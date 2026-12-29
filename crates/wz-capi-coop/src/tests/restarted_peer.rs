// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer that states its own port and restarts dials a `udp/` listener from the address its old link
//! still stands on: no datagram tells the listener that the old one is gone. It is linked at once, and
//! what anyone sends again of what opened a link ends none. The sessions run in the simulated world
//! (`tests::sim`), read on the test's own thread.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};

use wz_capi_port::{SessionApi, SubscriberSink, WireKey};
use wz_session_core::face::{FaceEventKind, FaceEventSink, FaceSnapshot};
use wz_session_core::link_step::Message;
use wz_session_core::locality::Locality;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::sim::{each_seed, IpEngine, KeptDatagram, Sim, StandIn, SESSION_HOST};
use crate::{CoopConfig, EngineHold};

const LISTENER: SocketAddr = SocketAddr::new(SESSION_HOST, 7447);
const PEER_HOST: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));
const PEER_ZID: u8 = 0xc1;
const KEY: &str = "demo/restarted";

/// What the program was told of a link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Told {
    Up,
    Gone,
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
                sim.send_again(datagram);
                listening.settle(&sim);
            }
            assert_eq!(*listening.lost.lock().unwrap(), 0, "seed {seed:#x}");
            assert_eq!(listening.engine.faces_up(), 1, "seed {seed:#x}");
            assert!(!peer.ended(), "seed {seed:#x}");
            listening.takes(&sim, &peer, &[2]);
        }
    });
}
