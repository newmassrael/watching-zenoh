// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The in-memory group the tests of a group over a transport the program supplies share, in both
//! forms of the engine's calls: each member's datagram is handed to every other member with the
//! address the sender is known by, as a group socket hands it in.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use wz_capi_port::group::{GroupDeclarations, GroupJoin, GroupProfile};
use wz_runtime_posix::host;
use wz_session_core::app_link_table::{
    AppLinkKind, AppLinkTable, InboundRefusal, LinkHandle, ProgramOpen, ProgramSend,
};
use wz_session_core::app_transport::{AppPort, AppTransport, SessionTransport, TransportHold};
use wz_session_core::program_storage::Loose;
use wz_session_core::WhatAmI;

use super::{client_config, config_zid};
use crate::tests::{app_links, AppLinks};
use crate::EngineHold;
use crate::{CoopConfig, OpenError, Session};

pub(super) type Engine = Session<AppLinks, host::Clock>;

/// The group every member joins. Synthetic: no socket is opened for it.
pub(super) const GROUP: &str = "udp/239.7.7.7:7447#iface=lan7";

/// The address a member's datagrams come from.
pub(super) fn source(member: u8) -> String {
    format!("udp/192.0.2.{member}:7447")
}

/// The group as the members' stacks share it.
#[derive(Default)]
pub(super) struct Network {
    /// Each member's group link and its transport.
    pub(super) joined: Mutex<Vec<Joined>>,
    /// The members whose stacks join no group, each from its [`Network::cut_off`].
    pub(super) cut_off: Mutex<Vec<u8>>,
    /// The pairs of members of which the second takes nothing the first sends, while both stay
    /// joined: a stretch of lost datagrams, longer than a lease where a test holds it so.
    pub(super) unheard: Mutex<Vec<(u8, u8)>>,
    /// The members whose address went, each once for each time ([`Network::moves`]).
    pub(super) moved: Mutex<Vec<u8>>,
    /// The members whose stacks have no room for the next JOIN they send, each once per JOIN.
    pub(super) no_room: Mutex<Vec<u8>>,
    /// The members whose stacks take no datagram, as a socket whose send buffer is full.
    pub(super) full: Mutex<Vec<u8>>,
    /// How many of the joins the stacks are asked next they refuse.
    pub(super) refusals: AtomicUsize,
    /// How many times a member's stack was told to leave the group.
    pub(super) leaves: AtomicUsize,
    /// Each member whose stack was asked to join the group, once per join.
    pub(super) joins: Mutex<Vec<u8>>,
    /// Each member that sent a JOIN beacon on the group, once per beacon.
    pub(super) beacons: Mutex<Vec<u8>>,
    /// Each datagram a member sent on the group, with the member, in the order they were sent.
    pub(super) datagrams: Mutex<Vec<(u8, Vec<u8>)>>,
    /// What a member's stack asks as it sends each datagram, and the member it asks for: a test of
    /// what its session holds while it writes the group sets it.
    pub(super) probe: Mutex<Option<Probe>>,
    /// What the probe answered at each datagram its member sent, in order.
    pub(super) probed: Mutex<Vec<bool>>,
    /// Whether a member's stack keeps what its session's link has no room for and hands it in
    /// again once told the link was read down (`AppPort::drained`), as a socket's receive buffer
    /// keeps it; the stack drops it otherwise, as a socket whose buffer is full does. What a test
    /// whose sender writes more in one call than a link queues (`APP_LINK_QUEUE_BYTES`, one batch
    /// at zenoh-pico's limits) asks for.
    pub(super) keeps: AtomicBool,
    /// What the members' stacks keep, in the order it was sent.
    pub(super) kept: Mutex<Vec<Kept>>,
    /// The bytes of its receive buffer each stack that keeps holds datagrams in, each taking
    /// [`SOCKET_ROOM_BYTES`] at least: 0 for one without end.
    pub(super) socket_bytes: AtomicUsize,
    /// How many datagrams the stacks dropped for want of that room.
    pub(super) dropped: AtomicUsize,
    /// What the network does with each datagram, asked as it is sent; it carries each where a test
    /// says nothing.
    pub(super) fate: Mutex<Option<Fates>>,
    /// The datagrams that go behind the next one sent, with the member that sent each.
    late: Mutex<Vec<(u8, Vec<u8>)>>,
}

/// What the least datagram takes of a socket's receive buffer, as Linux counts its room.
const SOCKET_ROOM_BYTES: usize = 768;

/// Answers what becomes of a datagram a member sent ([`Network::fate`]).
pub(super) type Fates = Box<dyn FnMut(u8, &[u8]) -> Fate + Send>;

/// What a network does with a datagram, the same for each member that would hear it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fate {
    /// It is heard in its turn.
    Carried,
    /// None hears it.
    #[cfg_attr(
        not(all(feature = "liveliness", feature = "multicast-beside-unicast")),
        expect(
            dead_code,
            reason = "the groups of a crowd and of an advanced subscriber alone lose any"
        )
    )]
    Lost,
    /// It is heard after the one sent next.
    #[cfg_attr(
        not(all(
            feature = "liveliness",
            feature = "multicast-beside-unicast",
            any(
                all(feature = "push", feature = "session-counts"),
                all(
                    feature = "advanced",
                    feature = "query",
                    feature = "queryable",
                    feature = "ticker"
                )
            )
        )),
        expect(
            dead_code,
            reason = "the groups of an advanced subscriber and of a node's first Close alone hand any on late"
        )
    )]
    Late,
}

/// A datagram a member's stack keeps until its session reads `link` down ([`Network::keeps`]).
pub(super) struct Kept {
    member: u8,
    link: LinkHandle,
    from: String,
    bytes: Vec<u8>,
}

/// A member and what its stack asks as it sends each datagram ([`Network::probe`]).
pub(super) type Probe = (u8, Box<dyn Fn() -> bool + Send>);

impl Network {
    /// How many JOINs `member` sent on the group for the JOIN's own sake or a value's (`super::is_beacon`).
    pub(super) fn beacons_of(&self, member: u8) -> usize {
        self.beacons
            .lock()
            .unwrap()
            .iter()
            .filter(|sent| **sent == member)
            .count()
    }

    /// Have `member`'s stack say its group's link takes datagrams again.
    #[cfg(any(
        feature = "threads",
        all(feature = "push", feature = "session-counts"),
        all(
            feature = "liveliness",
            feature = "multicast-beside-unicast",
            feature = "push",
            feature = "query",
            feature = "queryable",
            wz_owes_answers
        )
    ))]
    pub(super) fn writable(&self, member: u8) {
        let held: Vec<_> = self
            .joined
            .lock()
            .unwrap()
            .iter()
            .filter(|joined| joined.member == member)
            // SAFETY: as in `MemberStack`'s send.
            .filter_map(|joined| Some((joined.link, unsafe { joined.transport.hold() }?)))
            .collect();
        for (link, transport) in held {
            let _ = transport.event(
                link,
                wz_session_core::app_link_table::ProgramEvent::Writable,
            );
        }
    }

    /// How many times `member`'s stack was asked to join the group.
    pub(super) fn joins_of(&self, member: u8) -> usize {
        self.joins
            .lock()
            .unwrap()
            .iter()
            .filter(|joined| **joined == member)
            .count()
    }

    /// [`Self::cut`], and `member`'s stack joins no group from then on, as one whose interface
    /// stays down: its session's joins again are refused.
    #[cfg(any(
        feature = "threads",
        all(feature = "push", feature = "session-counts"),
        all(
            feature = "atomic-tx",
            feature = "listen",
            any(feature = "multicast-beside-unicast", feature = "multicast-send-hold")
        )
    ))]
    pub(super) fn cut_off(&self, member: u8) {
        self.cut_off.lock().unwrap().push(member);
        self.cut(member);
    }

    /// [`Self::cut`], and `member`'s datagrams come from another address from then on, as those of
    /// one whose interface was taken away and made again.
    #[cfg(all(feature = "liveliness", feature = "multicast-beside-unicast"))]
    pub(super) fn moves(&self, member: u8) {
        self.moved.lock().unwrap().push(member);
        self.cut(member);
    }

    /// Hand `bytes`, which `sender` sent on the group, to every other member that hears it.
    fn carry(&self, sender: u8, bytes: &[u8]) {
        let unheard = self.unheard.lock().unwrap().clone();
        let others: Vec<(u8, LinkHandle, TransportHold)> = self
            .joined
            .lock()
            .unwrap()
            .iter()
            .filter(|joined| joined.member != sender && !unheard.contains(&(sender, joined.member)))
            // SAFETY: a row names a transport whose storage stands (`Joined::transport`), and it
            // is held before the lock that keeps the row is let go.
            .filter_map(|joined| {
                let transport = unsafe { joined.transport.hold() }?;
                Some((joined.member, joined.link, transport))
            })
            .collect();
        let from = self.source_of(sender);
        let keeps = self.keeps.load(Ordering::SeqCst);
        for (member, link, transport) in others {
            // Behind what the member's stack keeps already, or it would overtake it.
            let room = |bytes: &[u8]| bytes.len().max(SOCKET_ROOM_BYTES);
            let held: usize = (self.kept.lock().unwrap().iter())
                .filter(|kept| kept.member == member && kept.link == link)
                .map(|kept| room(&kept.bytes))
                .sum();
            let waits = held != 0;
            // Of a stack that keeps nothing, a member that cannot take it now drops it, as a group
            // socket does.
            let full = waits
                || transport.received(link, bytes, Some(from.as_str()))
                    == Err(InboundRefusal::Full);
            let most = self.socket_bytes.load(Ordering::SeqCst);
            if full && keeps && most != 0 && held + room(bytes) > most {
                self.dropped.fetch_add(1, Ordering::SeqCst);
            } else if full && keeps {
                self.kept.lock().unwrap().push(Kept {
                    member,
                    link,
                    from: from.clone(),
                    bytes: bytes.to_vec(),
                });
            }
        }
    }

    /// The address `member`'s datagrams come from now: [`source`]'s until it moves.
    fn source_of(&self, member: u8) -> String {
        let moved = self.moved.lock().unwrap();
        match moved.iter().filter(|moved| **moved == member).count() {
            0 => source(member),
            times => format!("udp/192.0.2.{member}:{}", 7447 + times),
        }
    }

    /// `member`'s stack loses its group link, as an interface that goes down loses it: the stack
    /// tells the session the link is closed.
    pub(super) fn cut(&self, member: u8) {
        let lost: Vec<(LinkHandle, TransportHold)> = {
            let mut joined = self.joined.lock().unwrap();
            let (lost, kept): (Vec<Joined>, Vec<Joined>) =
                joined.drain(..).partition(|j| j.member == member);
            *joined = kept;
            lost.into_iter()
                // SAFETY: a row names a transport whose storage stands (`Joined::transport`),
                // and it is held before the lock that keeps the row is let go.
                .filter_map(|j| Some((j.link, unsafe { j.transport.hold() }?)))
                .collect()
        };
        for (link, transport) in lost {
            let _ = transport.event(link, wz_session_core::app_link_table::ProgramEvent::Closed);
        }
    }
}

pub(super) struct Joined {
    pub(super) member: u8,
    pub(super) link: LinkHandle,
    /// The member's transport, which holds its stack: the stack removes the rows of it before it
    /// goes (`MemberStack`'s drop), so a row names a transport whose storage stands.
    pub(super) transport: Loose<AppTransport>,
}

/// One member's stack: it joins [`GROUP`]'s address on `lan7` on any port, with
/// whatever keys follow it, and refuses anything else, and hands what its session sends on a group
/// to every other member's every group, from [`source`].
pub(super) struct MemberStack {
    pub(super) network: Arc<Network>,
    pub(super) member: u8,
    /// Its own transport, given once the transport is made over this stack.
    pub(super) transport: Arc<Mutex<Option<Loose<AppTransport>>>>,
}

impl Drop for MemberStack {
    fn drop(&mut self) {
        // The transport is going: no row names it after this, though a test failed under a lock.
        let own = *self
            .transport
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        self.network
            .joined
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|joined| Some(joined.transport) != own);
    }
}

impl AppPort for MemberStack {
    fn open(&self, link: LinkHandle, kind: AppLinkKind, locator: &str) -> ProgramOpen {
        if kind != AppLinkKind::Group
            || !locator.starts_with("udp/239.7.7.7:")
            || !locator.contains("#iface=lan7")
            || self.network.cut_off.lock().unwrap().contains(&self.member)
        {
            return ProgramOpen::Refused;
        }
        let refuses = |left: usize| left.checked_sub(1);
        if self
            .network
            .refusals
            .try_update(Ordering::SeqCst, Ordering::SeqCst, refuses)
            .is_ok()
        {
            return ProgramOpen::Refused;
        }
        let Some(transport) = *self.transport.lock().unwrap() else {
            return ProgramOpen::Refused;
        };
        self.network.joins.lock().unwrap().push(self.member);
        self.network.joined.lock().unwrap().push(Joined {
            member: self.member,
            link,
            transport,
        });
        ProgramOpen::Up
    }

    fn send(&self, _link: LinkHandle, bytes: &[u8]) -> ProgramSend {
        if self.network.full.lock().unwrap().contains(&self.member) {
            return ProgramSend::WouldBlock;
        }
        if super::is_beacon(bytes) {
            let mut no_room = self.network.no_room.lock().unwrap();
            if let Some(at) = no_room.iter().position(|member| *member == self.member) {
                no_room.remove(at);
                return ProgramSend::WouldBlock;
            }
            self.network.beacons.lock().unwrap().push(self.member);
        }
        #[cfg(all(feature = "liveliness", feature = "multicast-beside-unicast"))]
        if let Some(harm) = super::group_wire::harms(bytes) {
            panic!("member {}: {harm}", self.member);
        }
        self.network
            .datagrams
            .lock()
            .unwrap()
            .push((self.member, bytes.to_vec()));
        if let Some((member, probe)) = self.network.probe.lock().unwrap().as_ref() {
            if *member == self.member {
                let answer = probe();
                self.network.probed.lock().unwrap().push(answer);
            }
        }
        let fate = (self.network.fate.lock().unwrap().as_mut())
            .map_or(Fate::Carried, |of| of(self.member, bytes));
        match fate {
            Fate::Lost => return ProgramSend::Wrote(bytes.len()),
            Fate::Late => {
                let late = (self.member, bytes.to_vec());
                self.network.late.lock().unwrap().push(late);
                return ProgramSend::Wrote(bytes.len());
            }
            Fate::Carried => self.network.carry(self.member, bytes),
        }
        let late = core::mem::take(&mut *self.network.late.lock().unwrap());
        for (member, bytes) in late {
            self.network.carry(member, &bytes);
        }
        ProgramSend::Wrote(bytes.len())
    }

    fn close(&self, link: LinkHandle) {
        self.network
            .joined
            .lock()
            .unwrap()
            .retain(|joined| !(joined.member == self.member && joined.link == link));
        self.network.leaves.fetch_add(1, Ordering::SeqCst);
    }

    /// The session read `link` down after it refused a datagram: what the stack keeps for it is
    /// handed in, in its order, until the link is full again, which is told here again.
    fn drained(&self, link: LinkHandle) {
        // SAFETY: the transport calls its own port, so its storage stands.
        let own = (*self.transport.lock().unwrap()).and_then(|own| unsafe { own.hold() });
        let Some(transport) = own else {
            return;
        };
        loop {
            let next = {
                let mut kept = self.network.kept.lock().unwrap();
                let at = kept
                    .iter()
                    .position(|kept| kept.member == self.member && kept.link == link);
                at.map(|at| (at, kept.remove(at)))
            };
            let Some((at, next)) = next else {
                return;
            };
            let took = transport.received(link, &next.bytes, Some(next.from.as_str()));
            if took == Err(InboundRefusal::Full) {
                self.network.kept.lock().unwrap().insert(at, next);
                return;
            }
        }
    }
}

/// What every member's beacon advertises: zenoh-pico's terms, beaconed often so the members
/// learn each other within the test.
pub(super) fn profile() -> GroupProfile {
    GroupProfile {
        lease_ms: 10_000,
        join_interval_ms: 100,
        max_sessions: None,
        seq_num_res: wz_session_core::policy::SnResolution::Bits32,
        req_id_res: 0x02,
        batch_size: 2_048,
        is_qos: false,
        compression: false,
    }
}

/// A peer's config that dials nothing and joins `endpoint`.
pub(super) fn member_config(member: u8, endpoint: &str) -> crate::tests::Stated {
    joining(member, endpoint, profile())
}

/// [`member_config`], whose group states `max_sessions` as the members it holds at most.
#[cfg(all(feature = "host-pages", feature = "threads", feature = "push"))]
pub(super) fn capped_config(
    member: u8,
    endpoint: &str,
    max_sessions: Option<usize>,
) -> crate::tests::Stated {
    let profile = GroupProfile {
        max_sessions,
        ..profile()
    };
    joining(member, endpoint, profile)
}

/// A peer's config that dials nothing and joins `endpoint` under `profile`.
pub(super) fn joining(member: u8, endpoint: &str, profile: GroupProfile) -> crate::tests::Stated {
    client_config()
        .with(|config| CoopConfig {
            whatami: WhatAmI::Peer,
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(member),
            ..asks
        })
        .joining(vec![GroupJoin {
            endpoint: endpoint.to_owned(),
            profile,
            is_shm: false,
            declarations: GroupDeclarations::Entities,
            slot: wz_session_core::link_restriction::LinkSlot::group(0),
            loopback: None,
        }])
}

/// Open a session for `member` over a stack of `network`.
pub(super) fn open_member(
    network: &Arc<Network>,
    member: u8,
    config: crate::tests::Stated,
) -> Result<EngineHold<Engine>, OpenError> {
    let links = member_links(network, member, &config);
    Engine::open_stated(links, host::Clock, host::Entropy, config)
}

/// [`open_member`] under `policy`, the session's policies in place of the build's defaults: what
/// the tests of a member whose reliable channel jumps open a member with (`tests/group.rs`).
#[cfg(feature = "threads")]
pub(super) fn open_member_under(
    network: &Arc<Network>,
    member: u8,
    config: crate::tests::Stated,
    policy: wz_session_core::policy::SessionPolicy,
) -> Result<EngineHold<Engine>, OpenError> {
    let links = member_links(network, member, &config);
    Engine::open_stated_under(links, host::Clock, host::Entropy, config, policy)
}

/// The links of `member`'s session over a stack of `network`, held to `config`'s limits.
fn member_links<E: wz_session_core::entropy::EntropyHolding + Send + 'static>(
    network: &Arc<Network>,
    member: u8,
    config: &crate::tests::Stated,
) -> AppLinks<E> {
    let own = Arc::new(Mutex::new(None));
    let transport = AppTransport::over_port(
        AppLinkTable::new(),
        MemberStack {
            network: Arc::clone(network),
            member,
            transport: Arc::clone(&own),
        },
        // As every ABI with threads gives one: with none, a call into the stack by a member's read
        // task is taken as the calling thread's own, and a put beside it is refused
        // (`AppTransport::calls_program_for`).
        Some(crate::calling_thread),
    );
    *own.lock().unwrap() = Some(TransportHold::loose(&transport));
    app_links(SessionTransport::new(transport, &config.limits))
}

// The world the turns step is read by the tests of a group's traffic policy (`interceptors`), of
// two groups held beside one another (`multicast-beside-unicast`), of a write filter's scope
// over a group (`listen`) and of the group's own members (`tests::group`, `threads`); a build
// with none of them reads no part of it.

/// A member of the group on the simulated world's clock and entropy, stepped by [`Turns`].
#[cfg(any(
    feature = "interceptors",
    feature = "multicast-beside-unicast",
    feature = "listen",
    feature = "threads"
))]
pub(super) type WorldMember = Session<AppLinks<super::sim::SeededEntropy>, super::sim::SetClock>;

/// Open a session for `member` over a stack of `network` on a simulated world's `clock` and
/// `entropy`, stepped by the test alone: what a test opens a member with where [`Turns`] cannot
/// be reached, inside a hook that must be `Send`.
#[cfg(all(feature = "query", feature = "queryable", feature = "threads"))]
pub(super) fn open_in_world(
    network: &Arc<Network>,
    member: u8,
    clock: super::sim::SetClock,
    entropy: super::sim::SeededEntropy,
) -> Result<EngineHold<WorldMember>, OpenError> {
    let config = member_config(member, GROUP);
    WorldMember::open_stated(
        member_links(network, member, &config),
        clock,
        entropy,
        config,
    )
}

/// How far the clock moves on at each turn of [`Turns`]: well inside a beacon interval
/// ([`profile`]), so the members beacon, and lose one another, as their terms say.
#[cfg(any(
    feature = "interceptors",
    feature = "multicast-beside-unicast",
    feature = "listen",
    feature = "threads"
))]
pub(super) const TURN_MS: u64 = 5;

/// The turns a wait of [`Turns`] takes before it names the run stalled: a guard against a hang,
/// never a verdict, past the members' lease ([`profile`]).
#[cfg(any(
    feature = "interceptors",
    feature = "multicast-beside-unicast",
    feature = "listen",
    feature = "threads"
))]
const TURNS: usize = 8_192;

/// The members of a group over in-memory stacks on the simulated world's clock and entropy,
/// stepped by the test's turns: each turn steps every member once, as its read would, and then
/// moves the clock on by [`TURN_MS`]. A run is a function of its seed and of the test's calls.
#[cfg(any(
    feature = "interceptors",
    feature = "multicast-beside-unicast",
    feature = "listen",
    feature = "threads"
))]
pub(super) struct Turns {
    sim: super::sim::Sim,
    /// Each member by the order it was opened in, none in the place of one a turn found closed.
    members: core::cell::RefCell<Vec<Option<EngineHold<WorldMember>>>>,
}

#[cfg(any(
    feature = "interceptors",
    feature = "multicast-beside-unicast",
    feature = "listen",
    feature = "threads"
))]
impl Turns {
    /// A world of no member yet, of `seed`.
    pub(super) fn new(seed: u64) -> Self {
        Self {
            sim: super::sim::Sim::new(seed),
            members: core::cell::RefCell::new(Vec::new()),
        }
    }

    /// Have a send that waits at rest for room spend its wait of the clock (`Sim::spend_idle_waits`).
    #[cfg(all(
        feature = "liveliness",
        feature = "multicast-beside-unicast",
        feature = "push",
        any(
            feature = "group-host",
            all(
                feature = "query",
                feature = "queryable",
                wz_owes_answers,
                any(
                    wz_group_tokens_first,
                    all(feature = "interest-answer", feature = "link-facts")
                )
            )
        )
    ))]
    pub(super) fn spend_idle_waits(&self) {
        self.sim.spend_idle_waits();
    }

    /// Open a session of `config` over `links`, stepped by each turn from here.
    #[cfg(any(
        feature = "interceptors",
        feature = "multicast-beside-unicast",
        feature = "threads"
    ))]
    pub(super) fn open_links(
        &self,
        links: AppLinks<super::sim::SeededEntropy>,
        config: crate::tests::Stated,
    ) -> Result<EngineHold<WorldMember>, OpenError> {
        let engine = WorldMember::open_stated(links, self.sim.clock(), self.sim.entropy(), config)?;
        self.members.borrow_mut().push(Some(engine.clone()));
        Ok(engine)
    }

    /// A session of `config` over `links` under `policy`, holding `key_ids`, stepped by each turn
    /// from here, its open taken only as far as its first dial is begun (`OpenUntil::DialBegun`):
    /// the turns, not the open, complete a handshake, as no other session is stepped while an open
    /// waits. What the tests of a node's group and of a write's fallback to one open
    /// (`tests/router_group.rs`, `tests/publish_fallback.rs`).
    #[cfg(any(
        all(
            feature = "router",
            feature = "app-transport",
            feature = "multicast-beside-unicast"
        ),
        all(
            unix,
            feature = "publish-fallback",
            feature = "listen",
            feature = "multicast-beside-unicast",
            feature = "threads"
        ),
        all(feature = "push", feature = "session-counts"),
        all(feature = "shared-key-ids", feature = "threads", feature = "push"),
        all(
            feature = "group-key-form",
            feature = "liveliness",
            feature = "multicast-beside-unicast"
        )
    ))]
    pub(super) fn open_links_begun(
        &self,
        links: AppLinks<super::sim::SeededEntropy>,
        config: crate::tests::Stated,
        policy: wz_session_core::policy::SessionPolicy,
        key_ids: crate::OpenKeyIds,
    ) -> Result<EngineHold<WorldMember>, OpenError> {
        use crate::open_source::OpenSource;
        let storage = crate::arena::OpenStorage {
            memory: crate::arena::AnyMemory::of(&crate::arena::AllocatorMemory),
            plan: crate::arena::PlanFrom::config(),
        };
        let engine = config
            .open_with(|input| {
                WorldMember::assemble(
                    links,
                    self.sim.clock(),
                    self.sim.entropy(),
                    input,
                    policy,
                    key_ids,
                    storage,
                )
            })
            .and_then(|engine| {
                WorldMember::open_assembled_until(engine, crate::OpenUntil::DialBegun)
            })?;
        self.members.borrow_mut().push(Some(engine.clone()));
        Ok(engine)
    }

    /// Open a session for `member` over a stack of `network`, stepped by each turn from here:
    /// what the tests of a group's traffic policy (`tests/group_rules.rs`), of its members
    /// (`tests/group.rs`), of members that open together (`tests/group_start.rs`) and of an
    /// advanced subscriber of theirs (`tests/advanced.rs`) open.
    #[cfg(any(
        feature = "interceptors",
        feature = "threads",
        all(feature = "liveliness", feature = "multicast-beside-unicast")
    ))]
    pub(super) fn open(
        &self,
        network: &Arc<Network>,
        member: u8,
        config: crate::tests::Stated,
    ) -> Result<EngineHold<WorldMember>, OpenError> {
        self.open_links(member_links(network, member, &config), config)
    }

    /// [`Self::open`] of a node that ran in this world before: its source gives other numbers than
    /// it gave the session before it, as no source gives one stream twice.
    #[cfg(all(
        feature = "liveliness",
        any(feature = "multicast-beside-unicast", feature = "threads")
    ))]
    pub(super) fn open_again(
        &self,
        network: &Arc<Network>,
        member: u8,
        config: crate::tests::Stated,
    ) -> Result<EngineHold<WorldMember>, OpenError> {
        let of_its_own = core::net::IpAddr::from([198, 51, 100, member]);
        let engine = WorldMember::open_stated(
            member_links(network, member, &config),
            self.sim.clock(),
            self.sim.entropy_on(of_its_own),
            config,
        )?;
        self.members.borrow_mut().push(Some(engine.clone()));
        Ok(engine)
    }

    /// [`Self::open`], the session holding `key_ids`.
    #[cfg(all(feature = "shared-key-ids", feature = "threads", feature = "push"))]
    pub(super) fn open_holding(
        &self,
        network: &Arc<Network>,
        member: u8,
        config: crate::tests::Stated,
        key_ids: crate::OpenKeyIds,
    ) -> Result<EngineHold<WorldMember>, OpenError> {
        let policy = crate::engine::resolve_policy(&config);
        self.open_holding_under(network, member, config, policy, key_ids)
    }

    /// [`Self::open`] under `policy`, the session holding `key_ids`.
    #[cfg(any(
        all(feature = "push", feature = "session-counts"),
        all(feature = "shared-key-ids", feature = "threads", feature = "push"),
        all(
            feature = "group-key-form",
            feature = "liveliness",
            feature = "multicast-beside-unicast"
        )
    ))]
    pub(super) fn open_holding_under(
        &self,
        network: &Arc<Network>,
        member: u8,
        config: crate::tests::Stated,
        policy: wz_session_core::policy::SessionPolicy,
        key_ids: crate::OpenKeyIds,
    ) -> Result<EngineHold<WorldMember>, OpenError> {
        self.open_links_begun(
            member_links(network, member, &config),
            config,
            policy,
            key_ids,
        )
    }

    /// [`Self::open`] under `policy`, the session's policies in place of the build's defaults.
    #[cfg(any(
        feature = "access-acl-multicast",
        feature = "listen",
        all(feature = "liveliness", feature = "multicast-beside-unicast"),
        feature = "threads"
    ))]
    pub(super) fn open_under(
        &self,
        network: &Arc<Network>,
        member: u8,
        config: crate::tests::Stated,
        policy: wz_session_core::policy::SessionPolicy,
    ) -> Result<EngineHold<WorldMember>, OpenError> {
        self.open_links_under(member_links(network, member, &config), config, policy)
    }

    /// Open a session of `config` over `links` under `policy`, stepped by each turn from here.
    #[cfg(any(
        feature = "access-acl-multicast",
        feature = "listen",
        all(
            feature = "multicast-beside-unicast",
            any(feature = "liveliness", feature = "multicast-send-hold")
        ),
        feature = "threads"
    ))]
    pub(super) fn open_links_under(
        &self,
        links: AppLinks<super::sim::SeededEntropy>,
        config: crate::tests::Stated,
        policy: wz_session_core::policy::SessionPolicy,
    ) -> Result<EngineHold<WorldMember>, OpenError> {
        let engine = WorldMember::open_stated_under(
            links,
            self.sim.clock(),
            self.sim.entropy(),
            config,
            policy,
        )?;
        self.members.borrow_mut().push(Some(engine.clone()));
        Ok(engine)
    }

    /// [`Self::open`], the session's block taken of `storage`.
    #[cfg(any(
        all(
            feature = "host-pages",
            feature = "threads",
            feature = "push",
            any(target_os = "linux", target_os = "android")
        ),
        all(
            wz_rows_late,
            feature = "memory-rows",
            unix,
            feature = "push",
            any(
                feature = "threads",
                all(feature = "liveliness", feature = "multicast-beside-unicast")
            )
        )
    ))]
    pub(super) fn open_over(
        &self,
        network: &Arc<Network>,
        member: u8,
        config: crate::tests::Stated,
        storage: crate::arena::OpenStorage<impl crate::arena::RegionSet + ?Sized>,
    ) -> Result<EngineHold<WorldMember>, OpenError> {
        let policy = crate::engine::resolve_policy(&config);
        let engine = WorldMember::open_made_in(
            member_links(network, member, &config),
            self.sim.clock(),
            self.sim.entropy(),
            config,
            policy,
            crate::OpenKeyIds::none(),
            storage,
        )?;
        self.members.borrow_mut().push(Some(engine.clone()));
        Ok(engine)
    }

    /// `turns` turns of every member, the read of the clock behind `reads` more in which finds `ms` gone:
    /// whether that read came (`Sim::stall_at_read`).
    #[cfg(all(
        any(feature = "router", all(wz_group_tokens_first, wz_owes_answers)),
        wz_group_beside,
        wz_keeps_between,
        feature = "keep-alive-after-send",
        feature = "push",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "query-replies-with-final",
        feature = "multicast-beside-unicast"
    ))]
    pub(super) fn turns_stalled(&self, turns: usize, reads: usize, ms: u64) -> bool {
        self.sim.stall_at_read(reads, ms, || {});
        (0..turns).for_each(|_| self.turn());
        self.sim.stalled()
    }

    /// The world's clock, which a callback that takes its time moves.
    #[cfg(all(wz_keeps_between, feature = "threads", feature = "app-transport"))]
    pub(super) fn clock(&self) -> super::sim::SetClock {
        self.sim.clock()
    }

    /// The world's clock: what an open that waited for nothing leaves where it was, and what a
    /// group's silence is measured by.
    #[cfg(any(
        all(feature = "multicast-beside-unicast", feature = "threads"),
        all(
            feature = "keep-alive-after-send",
            any(feature = "listen", feature = "threads")
        ),
        all(
            feature = "app-transport",
            feature = "multicast-send-hold",
            feature = "push",
            any(feature = "listen", feature = "threads")
        ),
        all(
            feature = "multicast-beside-unicast",
            feature = "push",
            wz_group_tokens_first
        )
    ))]
    pub(super) fn now_us(&self) -> u64 {
        wz_runtime_coop::ClockSource::now_us(&self.sim.clock())
    }

    /// Move the clock on by `ms`, no member stepped meanwhile.
    #[cfg(all(
        feature = "multicast-beside-unicast",
        any(feature = "liveliness", feature = "router")
    ))]
    pub(super) fn passes(&self, ms: u64) {
        self.sim.advance_ms(ms);
    }

    /// Move the clock on by `us`, no member stepped meanwhile.
    #[cfg(all(feature = "multicast-beside-unicast", feature = "liveliness"))]
    pub(super) fn passes_us(&self, us: u64) {
        self.sim.advance_us(us);
    }

    /// Have the next wait at rest last `us`, and member `member` of `network` have room again as it ends:
    /// what the last pass of a send finds that none before it did.
    #[cfg(all(
        feature = "multicast-beside-unicast",
        feature = "push",
        feature = "query",
        feature = "queryable",
        wz_group_tokens_first,
        wz_owes_answers
    ))]
    pub(super) fn room_comes_after(&self, us: u64, network: &Arc<Network>, member: u8) {
        let (clock, network) = (self.sim.clock(), Arc::clone(network));
        self.sim.beside_idle_wait(
            || true,
            move || {
                clock.advance_us(us);
                network.full.lock().unwrap().retain(|of| *of != member);
                network.writable(member);
            },
        );
    }

    /// Step every member once, a closed one not at all, and move the clock on.
    pub(super) fn turn(&self) {
        self.step_every();
        self.sim.advance_ms(TURN_MS);
    }

    /// Step every member `steps` times and then move the clock on by `ms`: what a member's
    /// answers bring by then waits for no time.
    #[cfg(all(
        feature = "liveliness",
        feature = "multicast-beside-unicast",
        any(feature = "push", all(feature = "query", feature = "queryable"))
    ))]
    pub(super) fn turn_of(&self, steps: usize, ms: u64) {
        for _ in 0..steps {
            self.step_every();
        }
        self.sim.advance_ms(ms);
    }

    /// Step every member once, a closed one not at all. A closed one is let go of: its memory is
    /// the test's to keep, so a world of many members holds that of those open at once.
    fn step_every(&self) {
        // A copy of the list: a member's callbacks run inside its step.
        let members = self.members.borrow().clone();
        for (nth, engine) in members.iter().enumerate() {
            let Some(engine) = engine else { continue };
            match wz_capi_port::SessionDrive::step_once(&**engine, 0) {
                Ok(()) => {}
                // The copy holds it to the end of this turn, so it goes with the list not borrowed.
                Err(wz_capi_port::StepRefused::Closed) => self.members.borrow_mut()[nth] = None,
                Err(refused) => panic!("a member the turns step runs no read task: {refused:?}"),
            }
        }
    }

    /// [`Self::for_ms`] while nothing steps the `nth` member opened, as where its process is stopped.
    #[cfg(all(feature = "liveliness", feature = "multicast-beside-unicast"))]
    pub(super) fn for_ms_without(&self, nth: usize, ms: u64) {
        let stopped = self.members.borrow_mut().remove(nth);
        self.for_ms(ms);
        self.members.borrow_mut().insert(nth, stopped);
    }

    /// Turn until `done`, named stalled past [`TURNS`].
    pub(super) fn until(&self, what: &str, mut done: impl FnMut() -> bool) {
        for _ in 0..TURNS {
            if done() {
                return;
            }
            self.turn();
        }
        assert!(done(), "STALL: {what} did not come within {TURNS} turns");
    }

    /// Turn for `ms` of the clock.
    #[cfg(any(
        feature = "interceptors",
        feature = "multicast-beside-unicast",
        all(feature = "push", feature = "listen"),
        feature = "threads"
    ))]
    pub(super) fn for_ms(&self, ms: u64) {
        for _ in 0..ms.div_ceil(TURN_MS) {
            self.turn();
        }
    }
}
