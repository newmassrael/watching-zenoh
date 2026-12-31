// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer that states its own port and restarts dials a `udp/` listener from the address its old link
//! still stands on: no datagram tells the listener that the old one is gone. It is linked at once, and
//! what anyone sends again of what opened a link ends none. The sessions run in the simulated world
//! (`tests::sim`), read on the test's own thread.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use wz_capi_port::{SessionApi, SessionDrive, SubscriberSink, WireKey};
use wz_runtime_coop::ClockSource;
use wz_session_core::face::{FaceEventKind, FaceEventSink, FaceSnapshot};
use wz_session_core::link_step::Message;
use wz_session_core::locality::Locality;
#[cfg(feature = "liveliness")]
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::session_timeouts::SessionTimeouts;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::sim::{each_seed, IpEngine, KeptDatagram, Sim, StandIn, SESSION_HOST};
#[cfg(feature = "liveliness")]
use crate::tests::Command;
use crate::{CoopConfig, EngineHold};

const LISTENER: SocketAddr = SocketAddr::new(SESSION_HOST, 7447);
const PEER_HOST: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));
const PEER_ZID: u8 = 0xc1;
/// The peer's zid once it restarted: a node draws one at each start.
const NEW_ZID: u8 = 0xc3;
const KEY: &str = "demo/restarted";

/// What the program was told of a link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Told {
    Up,
    Gone,
    /// A token its peer declared came, or went.
    #[cfg(feature = "liveliness")]
    Alive(bool),
}

/// A session listening on a port, what its program took on [`KEY`], how many links it was told it
/// lost, and what it was told of its links in the order it was told.
struct Listening {
    engine: EngineHold<IpEngine>,
    taken: Arc<Mutex<Vec<u8>>>,
    lost: Arc<Mutex<usize>>,
    told: Arc<Mutex<Vec<Told>>>,
}

impl Listening {
    fn on(sim: &Sim) -> Self {
        Self::over(sim, "udp", |config| config)
    }

    /// Listening over `scheme` with the config `stated` makes of the test's.
    fn over(sim: &Sim, scheme: &str, stated: fn(CoopConfig) -> CoopConfig) -> Self {
        let config = super::client_config()
            .with(|config| {
                stated(CoopConfig {
                    whatami: WhatAmI::Peer,
                    ..config
                })
            })
            .listen(vec![format!("{scheme}/{LISTENER}")]);
        let policy = crate::engine::resolve_policy(&config);
        let engine = sim
            .open_ip_keyed(SESSION_HOST, config, policy, crate::OpenKeyIds::none())
            .expect("the session opens");
        let taken: Arc<Mutex<Vec<u8>>> = Arc::default();
        let into = Arc::clone(&taken);
        engine
            .declare_entity_on_wire(
                KEY,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        into.lock().unwrap().push(sample.payload[0]);
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        let lost: Arc<Mutex<usize>> = Arc::default();
        let told: Arc<Mutex<Vec<Told>>> = Arc::default();
        let (into, order) = (Arc::clone(&lost), Arc::clone(&told));
        SessionApi::watch_faces(
            &*engine,
            FaceEventSink::of_arc(Arc::new(move |kind: FaceEventKind, _: &FaceSnapshot| {
                if !kind.of_face() {
                    return;
                }
                if kind.is_arrival() {
                    order.lock().unwrap().push(Told::Up);
                } else {
                    order.lock().unwrap().push(Told::Gone);
                    *into.lock().unwrap() += 1;
                }
            })),
        )
        .expect("an open session watches its faces");
        Self {
            engine,
            taken,
            lost,
            told,
        }
    }

    /// Have the program told of each token on [`KEY`], among what it is told of its links.
    #[cfg(feature = "liveliness")]
    fn watches_tokens(&self) {
        use wz_session_core::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind};
        let order = Arc::clone(&self.told);
        self.engine
            .declare_entity_on_wire(
                KEY,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::liveliness_subscriber(
                    false,
                    wz_capi_port::LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
                        let came = sample.kind == LivelinessSampleKind::Put;
                        order.lock().unwrap().push(Told::Alive(came));
                    }),
                ),
            )
            .expect("the session declares the subscriber");
    }

    /// The peer, which dials the session from [`PEER_HOST`] and is linked.
    fn dialled(&self, sim: &Sim) -> StandIn {
        let peer = sim.udp_stand_in_dialling(PEER_HOST, LISTENER, PEER_ZID, WhatAmI::Client);
        sim.reads_until(&self.engine, "the peer's link", || {
            peer.established() && self.engine.faces_up() == 1
        });
        sim.rest(&self.engine);
        peer
    }

    /// Step the session with no clock moved until nothing of it is due: a step that took a link leaves
    /// the next due at once, which a rest of the world does not read.
    fn settle(&self, sim: &Sim) {
        for _ in 0..8 {
            sim.rest(&self.engine);
        }
    }

    /// `peer` puts `value`, which the program takes with no clock moved.
    fn takes(&self, sim: &Sim, peer: &StandIn, value: &'static [u8; 1]) {
        peer.push(KEY, value);
        sim.rest(&self.engine);
        assert_eq!(self.taken.lock().unwrap().pop(), Some(value[0]));
    }
}

/// A peer that restarts at its address, its old link never ended, is linked with no clock moved, and
/// carries; the program is told once that the old link went.
#[test]
fn a_peer_restarted_at_its_address_is_linked_at_once() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        sim.keep_datagrams();
        let listening = Listening::on(&sim);
        let old = listening.dialled(&sim);
        listening.takes(&sim, &old, &[1]);
        let at = sim.kept_datagrams()[0].from;
        old.freeze();
        drop(old);
        sim.rest(&listening.engine);
        assert_eq!(
            listening.engine.faces_up(),
            1,
            "CONTROL: nothing told the listener that the peer went (seed {seed:#x})"
        );
        let before = sim.kept_datagrams().len();
        sim.bind_next_at(at.port());
        let new = sim.udp_stand_in_dialling(PEER_HOST, LISTENER, PEER_ZID, WhatAmI::Client);
        listening.settle(&sim);
        assert_eq!(
            sim.kept_datagrams()[before].from,
            at,
            "CONTROL: it dials from the address it had (seed {seed:#x})"
        );
        let sent: Vec<_> = sim.kept_datagrams()[before..]
            .iter()
            .map(|kept| (kept.to, Message::of_header(kept.bytes.first().copied())))
            .collect();
        assert!(
            new.established(),
            "linked with no clock moved (seed {seed:#x}): {sent:?}, {} faces up, ended {}",
            listening.engine.faces_up(),
            new.ended()
        );
        assert_eq!(*listening.lost.lock().unwrap(), 1, "seed {seed:#x}");
        assert_eq!(listening.engine.faces_up(), 1, "seed {seed:#x}");
        assert_eq!(
            *listening.told.lock().unwrap(),
            [Told::Up, Told::Gone, Told::Up],
            "the old link's end is told before the new one is up (seed {seed:#x})"
        );
        listening.takes(&sim, &new, &[2]);
        assert_eq!(*listening.lost.lock().unwrap(), 1, "seed {seed:#x}");
    });
}

/// What a peer declared on its old link goes with that link, before what it declares on the new one,
/// under the same numbers, is told: the new one's stands, and the program hears the old link go
/// before the new one is up. The new one is sent what the program puts, and the old one's loss, read
/// after the new one was up, is told and counted once. Turned red by an old link lost under what its
/// peer declared on the new one, and by a face ended twice (`Session::end_beside`).
#[cfg(feature = "liveliness")]
#[test]
fn what_a_peer_declared_before_it_restarted_goes_before_what_it_declares_after() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        sim.keep_datagrams();
        let listening = Listening::on(&sim);
        listening.watches_tokens();
        let old = listening.dialled(&sim);
        let declares = |peer: &StandIn| {
            peer.send(Command::DeclareToken(1, KEY));
            listening.settle(&sim);
        };
        declares(&old);
        let at = sim.kept_datagrams()[0].from;
        old.freeze();
        drop(old);
        sim.bind_next_at(at.port());
        let new = sim.udp_stand_in_dialling(PEER_HOST, LISTENER, NEW_ZID, WhatAmI::Client);
        listening.settle(&sim);
        assert!(new.established(), "CONTROL: seed {seed:#x}");
        declares(&new);
        let told = listening.told.lock().unwrap().clone();
        let (tokens, links): (Vec<_>, Vec<_>) = told
            .iter()
            .copied()
            .partition(|told| matches!(told, Told::Alive(_)));
        assert_eq!(
            tokens,
            [Told::Alive(true), Told::Alive(false), Told::Alive(true)],
            "seed {seed:#x}: {told:?}"
        );
        assert_eq!(
            links,
            [Told::Up, Told::Gone, Told::Up],
            "seed {seed:#x}: {told:?}"
        );
        assert_eq!(told.last(), Some(&Told::Alive(true)), "seed {seed:#x}");
        assert_eq!(listening.engine.faces_up(), 1, "seed {seed:#x}");
        let puts = || new.seen(|seen| seen.pushes);
        let before = puts();
        listening
            .engine
            .publish_on_wire_all(
                KEY,
                &WireKey::literal(),
                b"v",
                &PublishOptions::put().with_locality(Locality::Remote),
            )
            .expect("a put the link carries");
        listening.settle(&sim);
        assert_eq!(puts(), before + 1, "seed {seed:#x}");
    });
}

/// A restarted peer the session has no face for beside its old link is left out, the old link going on,
/// and is linked once that one's lease ended it: what a full table of links costs it.
#[test]
fn a_restarted_peer_with_no_face_free_is_linked_once_its_old_lease_ends() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        sim.keep_datagrams();
        let listening = Listening::over(&sim, "udp", |config| CoopConfig {
            max_faces: 1,
            ..config
        });
        let old = listening.dialled(&sim);
        let at = sim.kept_datagrams()[0].from;
        old.freeze();
        drop(old);
        let again = || {
            sim.bind_next_at(at.port());
            let new = sim.udp_stand_in_dialling(PEER_HOST, LISTENER, PEER_ZID, WhatAmI::Client);
            listening.settle(&sim);
            new
        };
        let refused = again();
        assert!(!refused.established(), "seed {seed:#x}: no face is free");
        assert_eq!(listening.engine.faces_up(), 1, "seed {seed:#x}");
        assert_eq!(*listening.lost.lock().unwrap(), 0, "seed {seed:#x}");
        refused.freeze();
        drop(refused);
        sim.steps_with_time(&listening.engine, 100, "the old link's lease", || {
            listening.engine.faces_up() == 0
        });
        let new = again();
        assert!(new.established(), "seed {seed:#x}: the old link is gone");
        assert_eq!(
            *listening.told.lock().unwrap(),
            [Told::Up, Told::Gone, Told::Up],
            "seed {seed:#x}"
        );
    });
}

/// A peer that restarts and dials over TCP comes on a stream of its own, whatever became of its old
/// one: both links stand, and the old one is its lease's to end.
#[test]
fn a_restarted_peers_stream_is_no_other_links() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let listening = Listening::over(&sim, "tcp", |config| config);
        let dialled = || {
            let peer = sim.tcp_stand_in_dialling(PEER_HOST, LISTENER, PEER_ZID, WhatAmI::Client);
            listening.settle(&sim);
            peer
        };
        let old = dialled();
        assert!(old.established(), "CONTROL: seed {seed:#x}");
        old.freeze();
        let new = dialled();
        assert!(new.established(), "seed {seed:#x}");
        assert_eq!(
            *listening.told.lock().unwrap(),
            [Told::Up, Told::Up],
            "seed {seed:#x}"
        );
        listening.takes(&sim, &new, &[2]);
    });
}

/// A node that dials from the address of a session of before, whose InitSyn was lost, hears that
/// session's KeepAlive where its InitAck is due. It ends that session by its Close and dials once more
/// within the open: a link in less than the time a dial waits before it asks again. CONTROL: a
/// KeepAlive came to it. Turned red by a dial that ends the open at the first message of another
/// session (`HandshakeLoss::answers_anew`).
#[test]
fn a_dial_that_hears_a_session_of_before_ends_it_and_is_linked() {
    const LEASE_MS: u64 = 900;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        sim.keep_datagrams();
        let listening = Listening::on(&sim);
        let old =
            sim.dialler()
                .leasing(LEASE_MS)
                .udp(PEER_HOST, LISTENER, PEER_ZID, WhatAmI::Client);
        listening.settle(&sim);
        assert!(old.established(), "CONTROL: seed {seed:#x}");
        let at = sim.kept_datagrams()[0].from;
        old.freeze();
        drop(old);
        listening.settle(&sim);
        let read = listening.engine.clone();
        let turned = sim.beside_stepping(
            &listening.engine,
            Rc::new(move || {
                for _ in 0..8 {
                    match read.step_reported(0) {
                        Ok(report) if report.next_due_ms == 0 => {}
                        _ => return,
                    }
                }
            }),
        );
        sim.spend_idle_waits();
        sim.waits_block();
        let before = sim.kept_datagrams().len();
        let from_us = sim.clock().now_us();
        sim.bind_next_at(at.port());
        sim.lose_datagram(0);
        let engine = sim.open_ip_on(
            PEER_HOST,
            super::client_config()
                .asking(|asks| crate::OpenAsks {
                    zid: super::config_zid(NEW_ZID),
                    ..asks
                })
                .dial(vec![format!("udp/{LISTENER}")]),
        );
        let spent_ms = (sim.clock().now_us() - from_us) / 1_000;
        assert!(
            sim.kept_datagrams()[before..].iter().any(|kept| {
                kept.to == at
                    && Message::of_header(kept.bytes.first().copied()) == Message::KeepAlive
            }),
            "CONTROL: seed {seed:#x}"
        );
        assert_eq!(engine.faces_up(), 1, "seed {seed:#x}");
        assert!(spent_ms < LEASE_MS, "seed {seed:#x}: {spent_ms} ms");
        drop(turned);
        listening.settle(&sim);
        assert_eq!(
            *listening.told.lock().unwrap(),
            [Told::Up, Told::Gone, Told::Up],
            "seed {seed:#x}"
        );
        SessionDrive::close(&*engine);
    });
}

/// A peer that comes while as many handshakes run as the session admits is taken in the step that
/// ends one, told by nothing but the times the session's steps report: its InitSyn is off the socket,
/// read by a link the port took before. CONTROL: none answered it before that. Turned red by a
/// port let go of that keeps the wait it was named by (`LinkSupervisor::tell_holds`).
#[test]
fn a_peer_past_the_handshakes_admitted_is_taken_as_one_ends() {
    const MOST_ADMITTED: usize = 3;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        sim.keep_datagrams();
        let listening = Listening::over(&sim, "udp", |config| CoopConfig {
            accept_pending: config.accept_pending.min(MOST_ADMITTED),
            ..config
        });
        let admitted = super::client_config().accept_pending.min(MOST_ADMITTED);
        let _peer = listening.dialled(&sim);
        let init = sim.kept_datagrams()[0].clone();
        assert_eq!(
            Message::of_header(init.bytes.first().copied()),
            Message::InitSyn,
            "CONTROL: what the peer sent first"
        );
        let from = |at: usize| SocketAddr::new(PEER_HOST, 100 + u16::try_from(at).unwrap());
        let answered = |to: SocketAddr| {
            sim.kept_datagrams().iter().any(|kept| {
                kept.to == to && Message::of_header(kept.bytes.first().copied()) == Message::InitAck
            })
        };
        for at in 0..=admitted {
            sim.arrive_again(&KeptDatagram {
                from: from(at),
                ..init.clone()
            });
            listening.settle(&sim);
            assert_eq!(answered(from(at)), at < admitted, "seed {seed:#x}: {at}");
        }
        let within_ms = SessionTimeouts::spec_defaults().accepting_inactivity_ms
            + SessionTimeouts::spec_defaults().closing_ms;
        let mut slept_ms = 0;
        loop {
            let due_ms = listening
                .engine
                .step_reported(0)
                .expect("the session stands")
                .next_due_ms;
            // What the step that answered is next due for is the newcomer's own handshake.
            if answered(from(admitted)) {
                break;
            }
            slept_ms += u64::from(due_ms);
            assert!(
                slept_ms <= within_ms + 10,
                "seed {seed:#x}: asleep for {slept_ms} ms"
            );
            sim.advance_ms(u64::from(due_ms));
        }
    });
}

/// The InitSyn and the OpenSyn a link began by, sent again under its peer's address by whoever kept
/// them, each alone and both in their order, end nothing: the link stands and carries.
#[test]
fn what_opened_a_link_sent_again_ends_nothing() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        sim.keep_datagrams();
        let listening = Listening::on(&sim);
        let peer = listening.dialled(&sim);
        listening.takes(&sim, &peer, &[1]);
        let kept = sim.kept_datagrams();
        let of = |message: Message| -> &KeptDatagram {
            kept.iter()
                .find(|kept| {
                    kept.to == LISTENER
                        && Message::of_header(kept.bytes.first().copied()) == message
                })
                .expect("the peer sent it")
        };
        let (init, open) = (of(Message::InitSyn), of(Message::OpenSyn));
        for again in [&[init][..], &[open], &[init, open], &[open, init, open]] {
            for datagram in again {
                sim.arrive_again(datagram);
                listening.settle(&sim);
            }
            assert_eq!(*listening.lost.lock().unwrap(), 0, "seed {seed:#x}");
            assert_eq!(listening.engine.faces_up(), 1, "seed {seed:#x}");
            assert!(!peer.ended(), "seed {seed:#x}");
            listening.takes(&sim, &peer, &[2]);
        }
    });
}
