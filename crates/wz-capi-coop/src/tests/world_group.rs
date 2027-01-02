// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A multicast group of the simulated world: the joiner that joins a session's group over the
//! world's datagram sockets, and the session it is given to. A member has the two sockets a host
//! gives one: a receiver on the group's port of its host, which the world's network hands each
//! datagram another host sends the group, and a sender on a port of its own, whose address a
//! member is known by. The session's links are otherwise the engine's own over the world's sockets,
//! so one session holds a face of a port it listens on beside its group, and its reads wait on both
//! as they do on a host.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use wz_capi_port::group::{GroupDeclarations, GroupJoin, GroupProfile};
use wz_runtime_coop::group_transport::{
    GroupBuffer, GroupHalves, GroupJoiner, GroupOptions, GroupReceive, GroupSocket, GroupTransport,
    InterfaceLook, JoinedGroup, LookedAt, OverGroup, RxBytes, SplitGroup,
};
use wz_runtime_coop::ip_stack::IpLinks;
use wz_runtime_coop::session_drive::{LinkWait, LinkWaits, WaitOn};
use wz_runtime_coop::stream_link::NoDial;
use wz_runtime_coop::udp_link::DatagramSocket;
use wz_session_core::group_locator::GroupLocator;
use wz_session_core::policy::SessionPolicy;
use wz_session_core::transport_refusal::LinkOpenError;
use wz_session_core::WhatAmI;

use super::redial_heap::unrefused;
use super::sim::{SeededEntropy, SetClock, Sim, SimTcpDial, SimUdpSocket, SimWaits};
use super::{client_config, config_zid};
use crate::{CoopConfig, EngineHold, Session};

#[cfg(all(
    feature = "filter-listeners",
    feature = "liveliness",
    feature = "multicast-beside-unicast",
    feature = "push",
    feature = "udp-listen"
))]
mod last_word;
// Members whose programs step them between the values they put, in both forms of the engine's calls.
#[cfg(all(
    feature = "connectivity",
    feature = "listen",
    feature = "multicast-beside-unicast",
    feature = "push",
    feature = "query",
    feature = "queryable",
    feature = "udp-listen"
))]
mod told_step;

/// The group every member of the world joins.
pub(super) const GROUP: &str = "udp/239.7.7.7:7447#iface=lan7";

/// Where the datagrams of [`GROUP`] are sent.
pub(super) const GROUP_AT: SocketAddr =
    SocketAddr::new(IpAddr::V4(Ipv4Addr::new(239, 7, 7, 7)), 7447);

/// The half that sends to the group.
pub(super) struct Sender {
    socket: SimUdpSocket,
    group: SocketAddr,
}

impl GroupTransport for Sender {
    fn open(&mut self) -> bool {
        true
    }

    fn close(&mut self) {}

    fn service(&self) {}

    fn carrier_up(&self) -> bool {
        true
    }

    fn send_to_group(&mut self, datagram: &[u8]) {
        let _ = self.socket.send_to(self.group, datagram);
    }

    // The world spends its clock by the hold, as a host's sender sleeps it.
    #[cfg(feature = "fragment-pacing")]
    fn hold_for(&self, timeout_us: u64) -> (bool, u64) {
        self.socket.hold_for(timeout_us)
    }

    // What a put that finds the session held waits on for the group's room: the socket, asked before
    // the group's link takes it and says what it does with a datagram it has no room for.
    fn room_wait(&self) -> Option<WaitOn> {
        self.socket.input_wait()
    }

    fn recv_with(&mut self, _f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
        false
    }

    fn group_addr(&self) -> Option<SocketAddr> {
        Some(self.group)
    }

    fn source_addr(&self) -> Option<SocketAddr> {
        Some(self.socket.local())
    }
}

impl GroupSocket<SimUdpSocket> for Sender {
    fn open_link<O: OverGroup<SimUdpSocket>>(self, over: O) -> Result<(), LinkOpenError> {
        self.socket.send_to_group_of(self.group);
        over.stack(self.socket, self.group)
    }
}

impl SplitGroup for Sender {
    type Receive = Receiver;
}

/// The address a link a half laid again sends from ([`Lan::lays_again`]).
const LAID_AGAIN_ON: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 77)), 7_700);

/// What a test holds of the interface a member's endpoint names: the names the member asked it
/// by, whether the name moved since, which the next ask finds once, whether the half then lays its
/// link again beneath the session, whether the interface is away, whether it returned since, which
/// the next ask finds once too, and how often the member joined by it.
#[derive(Debug, Default)]
struct Lan {
    asked: std::sync::Mutex<Vec<String>>,
    moved: std::sync::atomic::AtomicBool,
    lays_again: std::sync::atomic::AtomicBool,
    away: std::sync::atomic::AtomicBool,
    returned: std::sync::atomic::AtomicBool,
    joins: std::sync::atomic::AtomicUsize,
    /// Whether the host gave notice of a change of its interfaces, until the next ask.
    noticed: std::sync::atomic::AtomicBool,
    /// The one number each join's socket is waited on by, as a host gives a socket the number of
    /// one closed before it; 0 for the number the world gives.
    number: usize,
    /// The interfaces of the member's host that carry a group, as the host lists them, by which its
    /// joins are refused or not; `None` where a join is by whatever name.
    listed: std::sync::Mutex<Option<Vec<&'static str>>>,
    /// Whether each join is refused, whatever interface it names.
    busy: std::sync::atomic::AtomicBool,
    /// The interface each join named, the refused ones among them.
    tried: std::sync::Mutex<Vec<String>>,
}

impl Lan {
    /// The interfaces the host lists from here on.
    #[cfg(feature = "group-host")]
    fn list(&self, listed: &[&'static str]) {
        *self.listed.lock().unwrap() = Some(listed.to_vec());
    }

    /// Whether a join by `iface` stands, which is noted.
    fn takes(&self, iface: Option<&str>) -> bool {
        let iface = iface.unwrap_or_default();
        self.tried.lock().unwrap().push(iface.to_owned());
        let listed = self.listed.lock().unwrap();
        !self.busy.load(std::sync::atomic::Ordering::Relaxed)
            && listed.as_ref().is_none_or(|listed| listed.contains(&iface))
    }
}

/// The half that receives, its socket let go of at its close. It keeps the datagram it lent last
/// where it is told to, as a host's half does: in `buf`, whose bytes and source `lent` says.
pub(super) struct Receiver {
    socket: Option<SimUdpSocket>,
    buf: Vec<u8>,
    lent: Option<(usize, SocketAddr)>,
    kept: bool,
    lan: Option<&'static Lan>,
    gone: bool,
    /// Whether its receive itself waits, as a host's half's does ([`WorldGroups::waits`]).
    waits: bool,
}

impl GroupReceive for Receiver {
    fn failed(&self) -> bool {
        self.gone
    }

    fn look_at_interface(&mut self, look: InterfaceLook<'_>) -> LookedAt {
        use std::sync::atomic::Ordering::Relaxed;

        let Some(lan) = self.lan else {
            return LookedAt::Stands;
        };
        lan.noticed.store(false, Relaxed);
        let iface = look.group.and_then(|group| group.iface());
        (lan.asked.lock().unwrap()).push(iface.unwrap_or_default().to_owned());
        if lan.moved.swap(false, Relaxed) {
            if look.lays_again && lan.lays_again.load(Relaxed) {
                return LookedAt::LaidAgain(LAID_AGAIN_ON);
            }
            self.gone = true;
        }
        if lan.away.load(Relaxed) {
            LookedAt::Away
        } else if lan.returned.swap(false, Relaxed) {
            LookedAt::Returned
        } else {
            LookedAt::Stands
        }
    }

    fn interfaces_changed(&self) -> bool {
        (self.lan).is_some_and(|lan| lan.noticed.load(std::sync::atomic::Ordering::Relaxed))
    }

    fn recv_with(&mut self, f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
        if !core::mem::take(&mut self.kept) {
            let buf = &mut self.buf;
            let got = (self.socket.as_mut()).and_then(|socket| socket.try_recv(buf).ok().flatten());
            self.lent = got.map(|got| (got.len, got.from));
        }
        let Some((len, from)) = self.lent else {
            return false;
        };
        f(&self.buf[..len], from);
        true
    }

    fn keeps_input(&self) -> bool {
        true
    }

    fn keep(&mut self) {
        self.kept = self.lent.is_some();
    }

    fn holds_input(&self) -> bool {
        self.kept
    }

    fn input_wait(&self) -> Option<WaitOn> {
        let own = self.socket.as_ref().and_then(DatagramSocket::input_wait);
        let number = self.lan.map(|lan| lan.number).filter(|&number| number != 0);
        own.map(|on| number.map_or(on, WaitOn::Socket))
    }

    fn awaits_input(&self) -> bool {
        self.waits
    }

    // The wait is the world's, on the half's own input, so it spends the clock as any wait of the
    // session's does (`Sim::waits_block`).
    fn await_input(
        &mut self,
        timeout_us: u64,
        _since_us: u64,
        _now_us: &mut dyn FnMut() -> u64,
    ) -> bool {
        if !self.kept {
            let Some(on) = self.input_wait() else {
                return false;
            };
            let mut on = [LinkWait::input(on)];
            if SimWaits::default().wait_ready(&mut on, timeout_us) == 0 {
                return false;
            }
        }
        let got = self.recv_with(&mut |_, _| {});
        self.keep();
        got
    }

    fn close(&mut self) {
        self.socket = None;
        self.kept = false;
    }
}

/// Joins the groups of a session on `host`.
#[derive(Clone, Copy, Debug)]
pub(super) struct WorldGroups {
    host: IpAddr,
    lan: Option<&'static Lan>,
    /// Whether a read whose one input is the group's waits in the group's receive, as it does on a
    /// host, and not beside the session's links.
    waits: bool,
}

impl WorldGroups {
    /// Groups joined on `host`, by whatever name of an interface and waited on beside the links, but for
    /// what `tune` states. The one place a test's groups are made, so a test names what it is about and
    /// what is added here is no test's to state.
    fn on(host: IpAddr, tune: impl FnOnce(&mut Self)) -> Self {
        let mut groups = Self {
            host,
            lan: None,
            waits: false,
        };
        tune(&mut groups);
        groups
    }
}

impl<L: RxBytes> GroupJoiner<L> for WorldGroups {
    type Transport = Sender;

    #[cfg(feature = "fragment-pacing")]
    const HOLDS: bool = true;

    // The rule of a host's joiner, over the interfaces the test lists.
    fn choose_interface(&self, group: &mut wz_session_core::group_locator::UdpGroup) -> bool {
        let Some(lan) = self.lan else {
            return false;
        };
        let listed = lan.listed.lock().unwrap();
        let listed = listed.as_deref().unwrap_or_default();
        !listed.contains(&"auto") && listed.first().is_some_and(|name| group.name_iface(name))
    }

    fn join(
        &self,
        group: &GroupLocator,
        _options: GroupOptions,
        _rx: GroupBuffer<L>,
        joined: &JoinedGroup<'_>,
    ) -> Result<GroupHalves<Sender>, LinkOpenError> {
        let group = group.udp().ok_or(LinkOpenError::Unsupported)?;
        super::redial_heap::link_memory()?;
        if self.lan.is_some_and(|lan| !lan.takes(group.iface())) {
            return Err(LinkOpenError::Refused);
        }
        let group = group.group();
        if joined
            .port_of(wz_runtime_coop::group_transport::GroupsApart::ByNothing)?
            .is_none()
        {
            joined.keep(group.port());
        }
        let bound = |port| {
            SimUdpSocket::bind(SocketAddr::new(self.host, port))
                .map_err(|_| LinkOpenError::AddressInUse)
        };
        let receiver = bound(group.port())?;
        receiver.receive_group(group);
        if let Some(lan) = self.lan {
            lan.joins.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        Ok(GroupHalves {
            transport: Sender {
                socket: bound(0)?,
                group,
            },
            receive: Receiver {
                socket: Some(receiver),
                buf: unrefused(|| vec![0; usize::from(u16::MAX)]),
                lent: None,
                kept: false,
                lan: self.lan,
                gone: false,
                waits: self.waits,
            },
        })
    }
}

/// The engine's own IP links over the world's sockets (`Sim::ip_links`), joining groups there.
type MemberLinks = <<IpLinks<
    SimUdpSocket,
    SimTcpDial,
    NoDial,
    WorldGroups,
    crate::LinkCount,
> as crate::ComposedLinks>::Closed as crate::ComposedLinks>::Drawing<SeededEntropy>;

/// The engine of a session that joins the world's group.
pub(super) type MemberEngine = Session<MemberLinks, SetClock>;

/// A peer of id `id` on `host` of `sim` that dials nothing and joins [`GROUP`], beaconing a
/// second apart, its config tuned by `tune` before the open.
#[cfg(all(
    feature = "multicast-beside-unicast",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "threads",
    feature = "push"
))]
pub(super) fn open_member(
    sim: &Sim,
    host: IpAddr,
    id: u8,
    tune: impl FnOnce(&mut crate::tests::Stated),
) -> EngineHold<MemberEngine> {
    open_member_under(sim, host, id, tune, |_| {})
}

/// [`open_member`], the policies its config states changed by `select`.
pub(super) fn open_member_under(
    sim: &Sim,
    host: IpAddr,
    id: u8,
    tune: impl FnOnce(&mut crate::tests::Stated),
    select: impl FnOnce(&mut SessionPolicy),
) -> EngineHold<MemberEngine> {
    open_member_on(sim, WorldGroups::on(host, |_| {}), id, tune, select)
}

/// [`open_member_under`], the session holding `key_ids`.
#[cfg(all(
    feature = "group-key-form",
    wz_two_ways,
    feature = "app-transport",
    feature = "listen",
    feature = "liveliness",
    feature = "query",
    feature = "queryable"
))]
pub(super) fn open_member_holding(
    sim: &Sim,
    host: IpAddr,
    id: u8,
    tune: impl FnOnce(&mut crate::tests::Stated),
    select: impl FnOnce(&mut SessionPolicy),
    key_ids: crate::OpenKeyIds,
) -> EngineHold<MemberEngine> {
    open_member_by(
        sim,
        WorldGroups::on(host, |_| {}),
        id,
        tune,
        select,
        key_ids,
    )
}

/// [`open_member_under`], its group joined by `groups`.
fn open_member_on(
    sim: &Sim,
    groups: WorldGroups,
    id: u8,
    tune: impl FnOnce(&mut crate::tests::Stated),
    select: impl FnOnce(&mut SessionPolicy),
) -> EngineHold<MemberEngine> {
    open_member_by(sim, groups, id, tune, select, crate::OpenKeyIds::none())
}

/// [`open_member_on`], the session holding `key_ids`.
fn open_member_by(
    sim: &Sim,
    groups: WorldGroups,
    id: u8,
    tune: impl FnOnce(&mut crate::tests::Stated),
    select: impl FnOnce(&mut SessionPolicy),
    key_ids: crate::OpenKeyIds,
) -> EngineHold<MemberEngine> {
    try_open_member_by(sim, groups, id, tune, select, key_ids)
        .expect("the member joins the world's group")
}

/// [`open_member_under`], its answer handed back.
#[cfg(all(
    feature = "c-library-form",
    feature = "link-dispatch",
    feature = "group",
    feature = "listen",
    feature = "udp-listen",
    feature = "push",
    wz_owners
))]
pub(super) fn try_open_member(
    sim: &Sim,
    host: IpAddr,
    id: u8,
    tune: impl FnOnce(&mut crate::tests::Stated),
    select: impl FnOnce(&mut SessionPolicy),
) -> Result<EngineHold<MemberEngine>, crate::OpenError> {
    let groups = WorldGroups::on(host, |_| {});
    try_open_member_by(sim, groups, id, tune, select, crate::OpenKeyIds::none())
}

/// [`open_member_by`], its answer handed back.
fn try_open_member_by(
    sim: &Sim,
    groups: WorldGroups,
    id: u8,
    tune: impl FnOnce(&mut crate::tests::Stated),
    select: impl FnOnce(&mut SessionPolicy),
    key_ids: crate::OpenKeyIds,
) -> Result<EngineHold<MemberEngine>, crate::OpenError> {
    let host = groups.host;
    // The test's own statements, which a heap that refuses the open refuses none of.
    let (config, policy) = unrefused(|| {
        let mut config = client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(id),
                ..asks
            })
            .joining(vec![GroupJoin {
                endpoint: GROUP.to_owned(),
                profile: GroupProfile {
                    lease_ms: 10_000,
                    join_interval_ms: 1_000,
                    max_sessions: None,
                    seq_num_res: wz_session_core::policy::SnResolution::Bits32,
                    req_id_res: 0x02,
                    batch_size: 2_048,
                    is_qos: false,
                    compression: false,
                },
                is_shm: false,
                declarations: GroupDeclarations::Entities,
                slot: wz_session_core::link_restriction::LinkSlot::group(0),
                loopback: None,
            }]);
        tune(&mut config);
        let mut policy = crate::engine::resolve_policy(&config);
        select(&mut policy);
        (config, policy)
    });
    let links: MemberLinks = IpLinks::new(host, SimTcpDial::on(host))
        .counted_by::<crate::LinkCount>()
        .waited_by_owner()
        .with_groups(groups)
        .closed()
        .drawing();
    sim.open_over(links, host, config, policy, key_ids)
}

/// This node's end of a member's link is the address its stack sends to the group from, as
/// upstream's multicast link names its source, and the link's group is told apart from it. Turned
/// red by a row that names the group as this node's end (`FaceLinkRow::of_group_peer` handed no
/// address), or the member's own.
#[cfg(all(
    feature = "connectivity",
    feature = "multicast-beside-unicast",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "threads",
    feature = "push"
))]
#[test]
fn a_members_link_is_told_from_the_address_the_group_is_sent_to_from() {
    use wz_capi_port::SessionDrive;

    use super::sim::{each_seed, SESSION_HOST};

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let other = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));
        let first = open_member(&sim, SESSION_HOST, 0xb2, |_| {});
        let second = open_member(&sim, other, 0xa1, |_| {});
        let ends = |member: &EngineHold<MemberEngine>| {
            let faces = member.face_snapshots();
            let link = faces.first()?.links.first()?;
            assert_eq!(
                link.group.as_ref().map(|group| group.endpoint.as_str()),
                Some(GROUP),
                "the link says which group it is of"
            );
            Some((link.src.to_string(), link.dst.to_string()))
        };
        // Each member beacons a second apart, so both are heard within a few.
        for _ in 0..8 {
            sim.advance_ms(1_000);
            for member in [&first, &second] {
                assert_eq!(SessionDrive::step_once(&**member, 0), Ok(()), "{seed:#x}");
            }
        }
        let (of_first, of_second) = ends(&first)
            .zip(ends(&second))
            .expect("each knows the other");
        assert!(
            of_first.0.starts_with(&format!("udp/{SESSION_HOST}:")),
            "{of_first:?}"
        );
        assert!(
            of_second.0.starts_with(&format!("udp/{other}:")),
            "{of_second:?}"
        );
        assert_eq!(
            of_first,
            (of_second.1, of_second.0),
            "one link, told from its two ends (seed {seed:#x})"
        );
        SessionDrive::close(&*first);
        SessionDrive::close(&*second);
    });
}

/// A session that sends from a port the host chose has no life before it at its address: it tells its
/// group no Close, and its JOINs close together at first, as any session does: one that lost the first
/// hears the next. The CONTROL is one whose port may be given again, which begins with a Close. Turned
/// red by a Close told whatever the joiner says (`JoinedGroup::sends_from_new_port`), or by JOINs that
/// come so behind a Close alone (`GroupTx::join_at_once`).
#[cfg(all(feature = "interest-answer", feature = "liveliness"))]
#[test]
fn a_session_from_a_port_of_its_own_tells_its_group_no_close() {
    use wz_capi_port::{ListenerAsk, SessionDrive, WireKey};
    use wz_session_core::wire_const::{T_MID_CLOSE, T_MID_FRAME};

    use super::sim::{each_seed, SESSION_HOST};

    each_seed(|seed| {
        for port_again in [false, true] {
            let sim = Sim::new(seed);
            let at = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 200));
            let mut ear = SimUdpSocket::bind(SocketAddr::new(at, GROUP_AT.port()))
                .expect("a host of its own");
            ear.receive_group(GROUP_AT);
            let _again = port_again.then(crate::engine::seams::ports_again);
            let member = open_member_under(&sim, SESSION_HOST, 0xb2, |_| {}, |_| {});
            member
                .declare_entity_on_wire(
                    "demo/alive/own",
                    WireKey::literal(),
                    None,
                    ListenerAsk::token(()),
                )
                .expect("the engine has liveliness");
            let (mut heard, mut joins) = (Vec::new(), 0);
            for _ in 0..190 {
                assert_eq!(SessionDrive::step_once(&*member, 0), Ok(()), "{seed:#x}");
                sim.advance_ms(10);
                let mut buf = [0; 2_048];
                while let Ok(Some(got)) = ear.try_recv(&mut buf) {
                    assert!(got.len > 0, "a datagram says something");
                    heard.push(buf[0] & 0x1f);
                    joins += usize::from(super::is_beacon(&buf[..got.len]));
                }
            }
            let many = |kind: u8| heard.iter().filter(|heard| **heard == kind).count();
            let told = (many(T_MID_CLOSE), joins, many(T_MID_FRAME));
            // Behind the first JOIN five, the last 1,550 ms on.
            let right = (usize::from(port_again), 6);
            assert_eq!((told.0, told.1), right, "{port_again}, {seed:#x}");
            assert!(told.2 >= 1, "CONTROL: {port_again}, {seed:#x}");
            SessionDrive::close(&*member);
        }
    });
}

/// A member asks for the interface its endpoint names once at each beacon, by that name, and joins
/// again once the name moved. CONTROL: a step with no beacon due asks nothing, a member whose name
/// stands is not joined again, and one whose endpoint names no interface asks nothing. Turned red
/// by a pump that asks at each step or at none (`GroupPump::look_at_interface`), and by a session
/// that runs on past a half that says its link ended.
#[test]
fn a_member_asks_for_its_interfaces_name_at_each_beacon() {
    use std::sync::atomic::Ordering::Relaxed;

    use wz_capi_port::SessionDrive;

    use super::sim::{each_seed, SESSION_HOST};

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let open = |endpoint: &str, id| {
            let lan: &'static Lan = Box::leak(Box::default());
            let groups = WorldGroups::on(SESSION_HOST, |groups| groups.lan = Some(lan));
            let named = |config: &mut crate::tests::Stated| {
                config.groups[0].endpoint = endpoint.to_owned();
            };
            (open_member_on(&sim, groups, id, named, |_| {}), lan)
        };
        let (member, lan) = open(GROUP, 0xb2);
        let step = || assert_eq!(SessionDrive::step_once(&*member, 0), Ok(()), "{seed:#x}");
        let asked = || lan.asked.lock().unwrap().len();
        step();
        let first = asked();
        for _ in 0..4 {
            step();
        }
        assert_eq!(asked(), first, "CONTROL: no beacon is due (seed {seed:#x})");
        for beacon in 1..=3 {
            sim.advance_ms(1_000);
            step();
            step();
            assert_eq!(asked(), first + beacon, "once a beacon (seed {seed:#x})");
        }
        let names = lan.asked.lock().unwrap().clone();
        assert!(names.iter().all(|name| name == "lan7"), "{names:?}");
        assert_eq!(lan.joins.load(Relaxed), 1, "CONTROL: the name stands");
        lan.moved.store(true, Relaxed);
        // No wait of the pace is longer, so a try is due after each.
        for _ in 0..4 {
            sim.advance_ms(1_000);
            step();
            step();
        }
        assert_eq!(lan.joins.load(Relaxed), 2, "joined again (seed {seed:#x})");
        assert!(
            member.has_transport(),
            "in the group again (seed {seed:#x})"
        );
        SessionDrive::close(&*member);
        drop(member);

        let (unnamed, lan) = open("udp/239.7.7.7:7447", 0xb3);
        for _ in 0..3 {
            sim.advance_ms(1_000);
            assert_eq!(SessionDrive::step_once(&*unnamed, 0), Ok(()), "{seed:#x}");
        }
        assert_eq!(lan.asked.lock().unwrap().len(), 0, "no name to ask for");
        SessionDrive::close(&*unnamed);
    });
}

/// A group whose endpoint leaves its interface to the host is joined on the first the host lists and
/// stays on it: joined again it is by the same name, though another is listed ahead of it by then,
/// and while the host has it no more it is that one the group waits for. What the group is asked
/// and told by is the interface's name. Turned red by a choice made at each join, by one the row does
/// not keep, or by a rejoin that moves to an interface it was not joined on.
#[cfg(feature = "group-interface-auto")]
#[test]
fn a_group_left_to_the_host_keeps_the_interface_it_was_first_joined_on() {
    use wz_capi_port::SessionDrive;

    use super::sim::{each_seed, SESSION_HOST};

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let lan: &'static Lan = Box::leak(Box::default());
        lan.list(&["lan1", "lan2"]);
        let groups = WorldGroups::on(SESSION_HOST, |groups| groups.lan = Some(lan));
        let member = open_member_on(&sim, groups, 0xb4, left_to_the_host, |_| {});
        let turns = |wanted: usize| {
            for _ in 0..wanted {
                sim.advance_ms(1_000);
                for _ in 0..4 {
                    assert_eq!(SessionDrive::step_once(&*member, 0), Ok(()), "{seed:#x}");
                }
            }
        };
        let tried = || lan.tried.lock().unwrap().clone();
        turns(1);
        assert_eq!(tried(), ["lan1"], "the first the host lists ({seed:#x})");
        #[cfg(feature = "connectivity")]
        assert_eq!(
            member.read_group(0, str::to_owned).as_deref(),
            Some("udp/239.7.7.7:7447#iface=lan1")
        );

        lan.list(&["lan0", "lan1"]);
        lan.moved.store(true, std::sync::atomic::Ordering::Relaxed);
        turns(4);
        assert_eq!(tried(), ["lan1", "lan1"], "joined again ({seed:#x})");
        let joins = || lan.joins.load(std::sync::atomic::Ordering::Relaxed);
        assert_eq!(joins(), 2, "CONTROL: {seed:#x}");

        lan.list(&["lan0"]);
        lan.moved.store(true, std::sync::atomic::Ordering::Relaxed);
        turns(4);
        assert!(tried().len() > 2, "CONTROL: joined meanwhile ({seed:#x})");
        assert_eq!(joins(), 2, "CONTROL: it is away ({seed:#x})");
        lan.list(&["lan0", "lan1"]);
        turns(4);
        assert_eq!(joins(), 3, "it is back ({seed:#x})");
        assert!(tried().iter().all(|name| name == "lan1"), "{:?}", tried());
        assert!(
            (lan.asked.lock().unwrap().iter()).all(|name| name == "lan1"),
            "asked for by its name ({seed:#x})"
        );
        SessionDrive::close(&*member);
    });
}

/// The config of a member whose group leaves its interface to the host, joined again a second after
/// each join that did not stand.
#[cfg(feature = "group-host")]
fn left_to_the_host(config: &mut crate::tests::Stated) {
    config.groups[0].endpoint = "udp/239.7.7.7:7447#iface=auto".to_owned();
    config.limits = crate::tests::rejoined_after(1_000);
}

/// In a build without `group-interface-auto` the word `auto` is the name of an interface as any other:
/// the host, asked to join by it, has none of that name though it lists one that is fit, and the open
/// is refused, naming the group. CONTROL: with one called so the group is joined. Turned red by an
/// interface chosen for the word, or by a join that leaves the interface out.
#[cfg(all(feature = "group-host", not(feature = "group-interface-auto")))]
#[test]
fn a_group_left_to_the_host_is_refused_by_the_word_in_a_build_that_leaves_none() {
    use wz_capi_port::SessionDrive;

    use super::sim::{each_seed, SESSION_HOST};

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let open = |listed: &[&'static str], id| {
            let lan: &'static Lan = Box::leak(Box::default());
            lan.list(listed);
            let groups = WorldGroups::on(SESSION_HOST, |groups| groups.lan = Some(lan));
            let none = crate::OpenKeyIds::none();
            let opened = try_open_member_by(&sim, groups, id, left_to_the_host, |_| {}, none);
            (opened, lan.tried.lock().unwrap().clone())
        };
        let (opened, tried) = open(&["lan1"], 0xb7);
        let why = opened.err().map(|why| format!("{why:?}"));
        assert_eq!(tried, ["auto"], "{seed:#x}");
        assert!(
            why.as_deref()
                .is_some_and(|why| why.contains("Group(0)") && why.contains("Refused")),
            "{why:?} ({seed:#x})"
        );

        let (opened, tried) = open(&["lan1", "auto"], 0xb8);
        let member = opened.expect("joined on the interface called so");
        assert_eq!(tried, ["auto"], "CONTROL: {seed:#x}");
        SessionDrive::close(&*member);
    });
}

/// An interface called `auto` is the one `#iface=auto` names, and stays the one the group waits for
/// once it is gone, though the host lists another by then. Turned red by a choice made for a group
/// that was joined.
#[cfg(all(
    feature = "group-host",
    any(feature = "group-port-kept", feature = "app-transport")
))]
#[test]
fn a_group_on_an_interface_called_auto_stays_on_it() {
    use wz_capi_port::SessionDrive;

    use super::sim::{each_seed, SESSION_HOST};

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let lan: &'static Lan = Box::leak(Box::default());
        lan.list(&["lan1", "auto"]);
        let groups = WorldGroups::on(SESSION_HOST, |groups| groups.lan = Some(lan));
        let member = open_member_on(&sim, groups, 0xb5, left_to_the_host, |_| {});
        assert_eq!(SessionDrive::step_once(&*member, 0), Ok(()), "{seed:#x}");
        assert!(member.has_transport(), "CONTROL: joined ({seed:#x})");
        lan.list(&["lan1"]);
        lan.moved.store(true, std::sync::atomic::Ordering::Relaxed);
        for _ in 0..4 {
            sim.advance_ms(1_000);
            for _ in 0..4 {
                assert_eq!(SessionDrive::step_once(&*member, 0), Ok(()), "{seed:#x}");
            }
        }
        let tried = lan.tried.lock().unwrap().clone();
        assert!(tried.len() > 1, "CONTROL: joined again ({seed:#x})");
        assert!(tried.iter().all(|name| name == "auto"), "{tried:?}");
        SessionDrive::close(&*member);
    });
}

/// Under `listen-in-background` a group whose endpoint leaves its interface to the host waits while
/// the host lists none, as one whose interface is away, and is joined on the first that comes. An
/// interface whose join was refused is chosen anew at the next try. Turned red by a choice made once,
/// at the open, or by an interface kept that the group was never joined on.
#[cfg(all(
    feature = "group-interface-auto",
    feature = "multicast-beside-unicast",
    feature = "listen-in-background",
    feature = "query",
    feature = "queryable",
    feature = "threads",
    feature = "push"
))]
#[test]
fn a_group_left_to_the_host_waits_for_its_first_interface() {
    use wz_capi_port::SessionDrive;
    use wz_session_core::link_life::OpenRetry;
    use wz_session_core::policy::ListenInBackground;

    use super::sim::{each_seed, SESSION_HOST};
    use crate::OpenPersistence;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        sim.spend_idle_waits();
        sim.waits_block();
        let lan: &'static Lan = Box::leak(Box::default());
        lan.list(&[]);
        let groups = WorldGroups::on(SESSION_HOST, |groups| groups.lan = Some(lan));
        let member = open_member_on(
            &sim,
            groups,
            0xb6,
            |config| {
                left_to_the_host(config);
                config.persistence = OpenPersistence {
                    listen: OpenRetry::For { ms: 60_000 },
                    listen_required: false,
                    ..config.persistence
                };
            },
            |policy| {
                policy
                    .select_listen_in_background(ListenInBackground::On)
                    .expect("a build carrying listen-in-background admits it");
            },
        );
        let again = || {
            // No wait of the pace is longer, so a try is due after each.
            sim.advance_ms(1_000);
            for _ in 0..4 {
                assert_eq!(SessionDrive::step_once(&*member, 0), Ok(()), "{seed:#x}");
            }
            member.has_transport()
        };
        let last = || lan.tried.lock().unwrap().last().cloned();
        assert!(!again(), "CONTROL: the host has none ({seed:#x})");
        assert_eq!(last().as_deref(), Some("auto"), "{seed:#x}");
        lan.busy.store(true, std::sync::atomic::Ordering::Relaxed);
        lan.list(&["lan3"]);
        assert!(!again(), "CONTROL: its join is refused ({seed:#x})");
        assert_eq!(last().as_deref(), Some("lan3"), "{seed:#x}");
        lan.busy.store(false, std::sync::atomic::Ordering::Relaxed);
        lan.list(&["lan2", "lan3"]);
        assert!(again(), "joined on the first there is ({seed:#x})");
        assert_eq!(last().as_deref(), Some("lan2"), "{seed:#x}");
        SessionDrive::close(&*member);
    });
}

/// A member the host refused a send stays in its group while its interface is away, asks for it a
/// twentieth of a second apart for a second and then no more than its joins are tried, and tells the
/// group of itself as it comes back; it joins again where another took the interface's place. The
/// endpoint names no interface, so nothing but the refusal asks. CONTROLS: nothing is asked before
/// the refusal, nor again while no time passes, and nothing is sent of the asking. Turned red by a
/// refused send that ends the group's link, by one that has nothing asked
/// (`GroupPump::look_at_interface`), by a pace that does not slow (`Looks`), and by a return the
/// members hear of at the next beacon alone.
#[cfg(all(
    feature = "multicast-beside-unicast",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "threads",
    feature = "push",
    feature = "udp-listen"
))]
#[test]
fn a_refused_send_keeps_the_member_in_its_group_until_its_interface_is_back() {
    use std::sync::atomic::Ordering::Relaxed;

    use wz_capi_port::SessionDrive;

    use super::sim::{each_seed, SESSION_HOST};

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let lan: &'static Lan = Box::leak(Box::default());
        let groups = WorldGroups::on(SESSION_HOST, |groups| groups.lan = Some(lan));
        let unnamed = |config: &mut crate::tests::Stated| {
            config.groups[0].endpoint = "udp/239.7.7.7:7447".to_owned();
        };
        let member = open_member_on(&sim, groups, 0xb4, unnamed, |_| {});
        // A step that reads nothing twice, so what the first left due is made.
        let turn = |ms| {
            sim.advance_ms(ms);
            for _ in 0..3 {
                assert_eq!(SessionDrive::step_once(&*member, 0), Ok(()), "{seed:#x}");
            }
        };
        let asked = || lan.asked.lock().unwrap().len();
        turn(1_000);
        assert_eq!(asked(), 0, "CONTROL: nothing was refused ({seed:#x})");
        lan.away.store(true, Relaxed);
        sim.refuse_next_datagram_of(SESSION_HOST, 0, libc::ENETUNREACH);
        turn(1_000);
        assert_eq!(asked(), 1, "asked for once refused ({seed:#x})");
        turn(0);
        assert_eq!(asked(), 1, "CONTROL: no time passed ({seed:#x})");
        turn(50);
        turn(50);
        assert_eq!(asked(), 3, "asked for again soon ({seed:#x})");
        let sent = sim.sent_to_group(GROUP_AT);
        lan.away.store(false, Relaxed);
        turn(50);
        assert_eq!(asked(), 4, "found back ({seed:#x})");
        assert!(
            sim.sent_to_group(GROUP_AT) > sent,
            "the group is told at once ({seed:#x})"
        );
        turn(100);
        assert_eq!(asked(), 4, "it stands ({seed:#x})");

        lan.away.store(true, Relaxed);
        sim.refuse_next_datagram_of(SESSION_HOST, 0, libc::ENETUNREACH);
        turn(1_000);
        for _ in 0..20 {
            turn(50);
        }
        assert_eq!(asked(), 25, "a second of it ({seed:#x})");
        turn(900);
        assert_eq!(asked(), 25, "as far apart as the joins ({seed:#x})");
        assert!(member.has_transport(), "in the group still ({seed:#x})");
        assert_eq!(lan.joins.load(Relaxed), 1, "one join of it all ({seed:#x})");
        SessionDrive::close(&*member);
        drop(member);

        let lan: &'static Lan = Box::leak(Box::default());
        let groups = WorldGroups::on(SESSION_HOST, |groups| groups.lan = Some(lan));
        let member = open_member_on(&sim, groups, 0xb5, unnamed, |_| {});
        let turn = |ms| {
            sim.advance_ms(ms);
            for _ in 0..3 {
                assert_eq!(SessionDrive::step_once(&*member, 0), Ok(()), "{seed:#x}");
            }
        };
        turn(1_000);
        lan.moved.store(true, Relaxed);
        sim.refuse_next_datagram_of(SESSION_HOST, 0, libc::ENETUNREACH);
        turn(1_000);
        turn(0);
        assert_eq!(lan.joins.load(Relaxed), 2, "joined again ({seed:#x})");
        assert!(member.has_transport(), "in the group again ({seed:#x})");
        SessionDrive::close(&*member);
    });
}

/// A member that owes the group nothing for an hour asks for its interface at the host's notice of a
/// change, and lays its link again on the one it finds and tells the group so at once; a notice of a
/// change of another's asks once and changes nothing. CONTROL: the member asks nothing in the hour's
/// first minute, though the interface moved. Turned red by a member that asks at its beacon and its
/// refused sends alone (`GroupPump::interface_told`), and by a wait that does not end at a notice
/// (`GroupPump::due_us`).
#[cfg(all(
    feature = "multicast-beside-unicast",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "threads",
    feature = "push",
    feature = "udp-listen"
))]
#[test]
fn a_member_asks_for_its_interface_at_a_notice_of_the_host() {
    use std::sync::atomic::Ordering::Relaxed;

    use wz_capi_port::SessionDrive;

    use super::sim::{each_seed, SESSION_HOST};

    const HOUR_MS: u64 = 3_600_000;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let lan: &'static Lan = Box::leak(Box::default());
        let groups = WorldGroups::on(SESSION_HOST, |groups| groups.lan = Some(lan));
        let silent = |config: &mut crate::tests::Stated| {
            config.groups[0].profile.join_interval_ms = HOUR_MS;
            config.groups[0].profile.lease_ms = 4 * HOUR_MS;
        };
        let member = open_member_on(&sim, groups, 0xb7, silent, |_| {});
        let turn = |ms| {
            sim.advance_ms(ms);
            for _ in 0..3 {
                assert_eq!(SessionDrive::step_once(&*member, 0), Ok(()), "{seed:#x}");
            }
        };
        let asked = || lan.asked.lock().unwrap().len();
        turn(0);
        sim.opening_passes(|| turn(0));
        lan.lays_again.store(true, Relaxed);
        lan.moved.store(true, Relaxed);
        let (before, sent) = (asked(), sim.sent_to_group(GROUP_AT));
        for _ in 0..60 {
            turn(1_000);
        }
        assert_eq!(asked(), before, "CONTROL: nothing told ({seed:#x})");
        assert_eq!(sim.sent_to_group(GROUP_AT), sent, "CONTROL: ({seed:#x})");
        lan.noticed.store(true, Relaxed);
        turn(0);
        assert_eq!(asked(), before + 1, "asked at the notice ({seed:#x})");
        assert!(!lan.moved.load(Relaxed), "laid again ({seed:#x})");
        assert!(
            sim.sent_to_group(GROUP_AT) > sent,
            "the group is told at once ({seed:#x})"
        );
        assert_eq!(
            lan.joins.load(Relaxed),
            1,
            "its session goes on ({seed:#x})"
        );
        let sent = sim.sent_to_group(GROUP_AT);
        lan.noticed.store(true, Relaxed);
        turn(50);
        turn(50);
        assert_eq!(asked(), before + 2, "asked once more ({seed:#x})");
        assert_eq!(sim.sent_to_group(GROUP_AT), sent, "it stands ({seed:#x})");
        SessionDrive::close(&*member);
    });
}

/// A put that waits for the room of a full group, the session stepped and its leases turned at each
/// look of the wait as other threads do, has the host asked for the group's interface once for the
/// JOIN that came due meanwhile, and no more after it while the JOIN is owed. The CONTROLs are what
/// the put is told and that the group took nothing. Turned red by a step that finds the put at the
/// group's send place, or its socket full, and asks again for the same JOIN
/// (`GroupPump::look_at_interface`).
#[cfg(all(
    feature = "app-transport",
    feature = "multicast-beside-unicast",
    feature = "listen",
    feature = "push",
    feature = "query",
    feature = "queryable",
    feature = "threads",
    wz_face_places,
    wz_peer_progress
))]
#[test]
fn a_put_that_waits_for_its_group_has_the_interface_asked_for_once() {
    use wz_capi_port::{SessionDrive, WireKey};
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::CongestionControl;
    use wz_session_core::session_init_params::TxQueueConf;

    use super::sim::{each_seed, SESSION_HOST};

    /// How long the put waits for room, several JOINs' interval.
    const WAIT_US: u64 = 5_000_000;
    /// The most the socket is looked at meanwhile: a few times for each second of the wait.
    const LOOKS: usize = 20;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let lan: &'static Lan = Box::leak(Box::default());
        let groups = WorldGroups::on(SESSION_HOST, |groups| groups.lan = Some(lan));
        let waits = |config: &mut crate::tests::Stated| {
            config.groups[0].profile.lease_ms = 60_000;
            config.tx_queue = TxQueueConf {
                wait_before_close_us: WAIT_US,
                no_progress_us: None,
                ..client_config().tx_queue
            };
        };
        let member = open_member_on(&sim, groups, 0xb8, waits, |_| {});
        assert_eq!(SessionDrive::step_once(&*member, 0), Ok(()), "{seed:#x}");
        sim.fill_group_refusing(GROUP_AT, 0, u64::MAX);
        let (asked, sent) = (lan.asked.lock().unwrap().len(), sim.sent_to_group(GROUP_AT));
        let looks = sim.group_room_looks();
        {
            let beside = member.clone();
            let _steps = sim.beside_stepping(
                &member,
                std::rc::Rc::new(move || {
                    #[cfg(wz_own_lease_tests)]
                    let _ = beside.own_lease_turn();
                    let _ = beside.read_as_its_own(0);
                }),
            );
            let options = PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(CongestionControl::Block);
            let told =
                member.publish_on_wire_all("demo/waits", &WireKey::literal(), b"value", &options);
            assert!(told.is_err(), "CONTROL: no room for it ({seed:#x})");
        }
        assert_eq!(sim.sent_to_group(GROUP_AT), sent, "CONTROL ({seed:#x})");
        let asked = lan.asked.lock().unwrap().len() - asked;
        assert_eq!(asked, 1, "the one JOIN's ({seed:#x})");
        // The put's as its wait begins and ends, and the lease thread's at each due of its JOINs.
        let looks = sim.group_room_looks() - looks;
        assert!(
            looks <= LOOKS,
            "{looks} looks at the full socket ({seed:#x})"
        );
        SessionDrive::close(&*member);
    });
}

/// A group whose endpoint names its interface has the host asked for that interface once for a JOIN
/// that came due, however long its full socket refuses it and however often a step that tries it
/// again finds another sender at the group's send place; the JOIN leaves at the first step once there
/// is room, and the host is asked again at the next that comes due. A question is several calls of the
/// host's, made on the thread that reads the session. The CONTROLs are that the JOIN is refused and
/// that no step is kept from sending it at the end. Turned red by a question asked for a JOIN that is
/// owed at once and not by its cadence (`GroupStep::owes_beacon`), as one is that a step could not
/// send.
#[cfg(all(
    feature = "app-transport",
    feature = "multicast-beside-unicast",
    feature = "listen",
    feature = "push",
    feature = "threads",
    wz_face_places,
    wz_peer_progress
))]
#[test]
fn a_refused_join_has_its_interface_asked_for_once() {
    use wz_capi_port::SessionDrive;

    use super::sim::{each_seed, SESSION_HOST};

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let lan: &'static Lan = Box::leak(Box::default());
        let groups = WorldGroups::on(SESSION_HOST, |groups| groups.lan = Some(lan));
        // No tick of its KeepAlive ends within the test, so a JOIN alone is due.
        let quiet = |config: &mut crate::tests::Stated| {
            config.groups[0].profile.lease_ms = 60_000;
        };
        let member = open_member_on(&sim, groups, 0xb8, quiet, |_| {});
        let step = || assert_eq!(SessionDrive::step_once(&*member, 0), Ok(()), "{seed:#x}");
        let asked = || lan.asked.lock().unwrap().len();
        let sent = || sim.sent_to_group(GROUP_AT);
        step();
        sim.fill_group_refusing(GROUP_AT, 0, 5_000_000);
        let (asked_before, sent_before) = (asked(), sent());
        sim.advance_ms(1_000);
        step();
        assert_eq!(asked() - asked_before, 1, "the JOIN's ({seed:#x})");
        for _ in 0..3_900 {
            sim.advance_ms(1);
            member.holding_the_group_place(step).expect("a group");
            step();
        }
        assert_eq!(asked() - asked_before, 1, "no other's ({seed:#x})");
        assert_eq!(sent(), sent_before, "CONTROL: refused ({seed:#x})");
        sim.advance_ms(200);
        step();
        assert!(sent() > sent_before, "CONTROL: room for it ({seed:#x})");
        assert_eq!(asked() - asked_before, 1, "the same JOIN ({seed:#x})");
        sim.advance_ms(1_000);
        step();
        assert_eq!(asked() - asked_before, 2, "the next's ({seed:#x})");
        SessionDrive::close(&*member);
    });
}

/// A group an owner's turn joined again is no longer the owner's to wait on, whatever the number of
/// its socket: the new one goes back to the seat, which gives it to a set anew, and the set is asked
/// nothing of the socket the turn closed, whose number the new one has. CONTROL: a turn that joins
/// nothing keeps the row, and a row whose hold is of the link it has now is not held again. A link
/// laid again beneath its session has the set let go of the entry it was held by, once: a host whose
/// notices are waited on beside the socket holds both by one entry, which the socket's close leaves in
/// the set. Turned red by an owner that tells its row's socket by its number alone (`Owned::is_of`),
/// or that is not told of a link laid again (`GroupPump::take_laid_again`): it would wait on a
/// set that never finds the group ready, and read it at the group's own dues; and by one that gives
/// the row back with its entry left in the set, whose every wait would then end at input it holds no
/// row to read.
#[cfg(all(
    wz_owners,
    feature = "std",
    feature = "group-host",
    feature = "multicast-beside-unicast",
    target_os = "linux"
))]
#[test]
fn a_group_joined_again_on_a_socket_of_the_same_number_is_held_anew() {
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

    use wz_capi_port::SessionDrive;
    use wz_runtime_coop::session_drive::{AnySet, ReadySet};
    use wz_session_core::policy::ConcurrentReads;

    use super::sim::{each_seed, SESSION_HOST};
    use crate::engine::owners::{OwnedRun, PooledSession, RowOwner};

    const NUMBER: usize = 77;
    const MEMBER: usize = 0;
    // No read task was started, so the session's run of them is its first.
    const RUN: usize = 0;

    /// How often a set was made to hold a socket, and how often to let go of one.
    struct Counting(&'static [AtomicUsize; 2]);
    impl ReadySet for Counting {
        fn hold(&self, on: WaitOn, _key: usize, _room: bool) -> bool {
            assert_eq!(on, WaitOn::Socket(NUMBER), "each join's socket has it");
            self.0[0].fetch_add(1, Relaxed);
            true
        }
        fn let_go(&self, _on: WaitOn) {
            self.0[1].fetch_add(1, Relaxed);
        }
        fn wake(&self) {}
        fn wait(&self, _keys: &mut [usize], _timeout_ms: u32) -> usize {
            0
        }
    }

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let lan: &'static Lan = Box::leak(Box::new(Lan {
            number: NUMBER,
            ..Lan::default()
        }));
        let groups = WorldGroups::on(SESSION_HOST, |groups| groups.lan = Some(lan));
        let member = open_member_on(
            &sim,
            groups,
            0xb2,
            |_| {},
            |policy| {
                (policy.select_concurrent_reads(ConcurrentReads::On))
                    .expect("a build carrying concurrent-reads admits it on");
            },
        );
        let faces = member.groups_to_own();
        assert_eq!(faces.len(), 1, "the one group's row may go to an owner");
        let at = faces[0].at;
        PooledSession::owners(&*member).give(at, RowOwner::new(MEMBER, RUN));
        let counts: &'static [AtomicUsize; 2] = Box::leak(Box::default());
        let set = AnySet::try_new(Counting(counts)).expect("the heap has room");
        let mut mine = OwnedRun {
            faces,
            ..OwnedRun::default()
        };
        let mut turn = || {
            sim.advance_ms(1_000);
            let pass = PooledSession::own_pass(&*member, MEMBER, RUN, 0, &mut mine, &[at], &set);
            assert!(pass.wait_ms.is_some(), "the run goes on (seed {seed:#x})");
            (pass.gone.holds(at), mine.faces[0].on)
        };
        let held = Some(WaitOn::Socket(NUMBER));
        for _ in 0..2 {
            assert_eq!(turn(), (false, held), "CONTROL: nothing joined ({seed:#x})");
        }
        assert_eq!(counts[0].load(Relaxed), 0, "CONTROL: held already");
        lan.moved.store(true, Relaxed);
        assert_eq!(turn(), (true, None), "the socket is another ({seed:#x})");
        assert_eq!(lan.joins.load(Relaxed), 2, "CONTROL: joined in that turn");
        assert_eq!(turn(), (false, held), "held as given again ({seed:#x})");
        assert_eq!(counts[0].load(Relaxed), 1, "the new socket ({seed:#x})");
        assert_eq!(counts[1].load(Relaxed), 0, "the old one closed ({seed:#x})");
        lan.lays_again.store(true, Relaxed);
        lan.moved.store(true, Relaxed);
        assert_eq!(turn(), (true, None), "another under its number ({seed:#x})");
        assert_eq!(counts[1].load(Relaxed), 1, "left in no set ({seed:#x})");
        assert_eq!(lan.joins.load(Relaxed), 2, "CONTROL: joined in no turn");
        assert_eq!(turn(), (false, held), "held as given again ({seed:#x})");
        assert_eq!(turn(), (false, held), "CONTROL: told once ({seed:#x})");
        assert_eq!(counts[0].load(Relaxed), 2, "the socket laid ({seed:#x})");
        assert_eq!(counts[1].load(Relaxed), 1, "let go of once ({seed:#x})");
        SessionDrive::close(&*member);
    });
}

/// A send that holds the group's place as the read meets a member wakes that read as it lets go of it,
/// so the JOIN the member is owed leaves with no put behind it and no time spent. CONTROL: a hold no
/// read met wakes nothing. Turned red by a read that leaves what it owes and tells nobody
/// (`Session::answer_owed`), or by a holder that wakes the group's keeper alone
/// (`WireParts::reader_beside`). Run under each seed of `SEEDS`. Where the member's Interest is kept: a
/// build that keeps none waits for the place to answer it (`PlaceTake::Answer`).
#[cfg(all(
    wz_read_leaves,
    feature = "interest-answer",
    feature = "app-transport",
    feature = "multicast-beside-unicast",
    feature = "listen",
    feature = "push",
    feature = "query",
    feature = "queryable",
    feature = "std"
))]
#[test]
fn a_send_that_held_a_groups_place_from_its_read_wakes_it_as_it_lets_go() {
    use wz_capi_port::SessionDrive;

    use super::sim::{each_seed, wakes_rung, SESSION_HOST};

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let member = open_member(&sim, SESSION_HOST, 0xb7, |_| {});
        let step = || assert_eq!(SessionDrive::step_once(&*member, 0), Ok(()), "{seed:#x}");
        step();
        step();
        let rung = wakes_rung();
        member.holding_the_group_place(|| ());
        assert_eq!(wakes_rung(), rung, "CONTROL: {seed:#x}");
        let other = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));
        let peer = open_member(&sim, other, 0xa2, |_| {});
        let (rung, sent) = member
            .holding_the_group_place(|| {
                // The step is the reading thread's, the hold a sender's.
                let read = || {
                    let _bar = wz_runtime_coop::sync::NoFaceWait::enter();
                    step();
                };
                #[cfg(debug_assertions)]
                wz_runtime_coop::sync::RankHeld::on_another_thread(read);
                #[cfg(not(debug_assertions))]
                read();
                (wakes_rung(), sim.sent_to_group(GROUP_AT))
            })
            .expect("the group has its place");
        assert_eq!(wakes_rung(), rung + 1, "{seed:#x}");
        step();
        assert!(sim.sent_to_group(GROUP_AT) > sent, "{seed:#x}");
        SessionDrive::close(&*member);
        SessionDrive::close(&*peer);
    });
}

/// The seat wakes an owner for a group's row it gave once the row's read slot is free, as for a
/// face: the owner's one turn at the wake, made before the seat goes on, turns the group. Turned red
/// by a wake made while the seat's walk holds the row (`Session::lead`), and by none. Run under each
/// seed of `SEEDS`.
#[cfg(all(
    wz_owners,
    feature = "std",
    feature = "threads",
    feature = "driven-reader",
    feature = "group-host",
    feature = "multicast-beside-unicast",
    feature = "listen",
    feature = "push",
    feature = "query",
    feature = "queryable",
    target_os = "linux"
))]
#[test]
fn an_owner_woken_for_a_given_group_turns_it_in_that_turn() {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::atomic::Ordering::SeqCst;

    use wz_capi_port::{DrivenTurn, SessionDrive};
    use wz_session_core::policy::ConcurrentReads;

    use super::sim::{each_seed, owners_made_by, SESSION_HOST};
    use crate::engine::owners::PooledSession;

    /// The turns an owner that looks again with no wait is given.
    const ENOUGH: usize = 8;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let lan: &'static Lan = Box::leak(Box::new(Lan {
            number: 77,
            ..Lan::default()
        }));
        let groups = WorldGroups::on(SESSION_HOST, |groups| groups.lan = Some(lan));
        let member = open_member_on(
            &sim,
            groups,
            0xb2,
            |_| {},
            |policy| {
                (policy.select_concurrent_reads(ConcurrentReads::On))
                    .expect("a build carrying concurrent-reads admits it on");
            },
        );
        let faces = member.groups_to_own();
        assert_eq!(faces.len(), 1, "the one group's row may go to an owner");
        let at = faces[0].at;
        let pool = sim.team_pool(&member, 1);
        let run = member
            .arm_driven_team()
            .expect("a session with no read task arms a driven read");
        let mut owners = owners_made_by(pool);
        assert_eq!(owners.len(), 1, "CONTROL: the start made the one owner");
        // At each wake that finds the group an owner's: the turns until one leaves the owner a wait,
        // and whether the group was turned in them.
        let seen: Rc<RefCell<Vec<(usize, bool)>>> = Rc::default();
        let (session, note) = (member.clone(), Rc::clone(&seen));
        sim.beside_set_wakes(move || {
            let turned = || session.takes.group_row_turns.load(SeqCst);
            let before = turned();
            let mut turns = 0;
            while turns < ENOUGH {
                turns += 1;
                let turn = || owners[0].turn(&mut Vec::new());
                #[cfg(debug_assertions)]
                let waits = wz_runtime_coop::sync::RankHeld::on_another_thread(turn);
                #[cfg(not(debug_assertions))]
                let waits = turn();
                if !matches!(waits, DrivenTurn::Wait { ms: 0 }) {
                    break;
                }
            }
            if PooledSession::owners(&*session).owner_of(at).is_some() {
                note.borrow_mut().push((turns, turned() > before));
            }
        });
        let waits = member.driven_turn(run, u32::MAX, &mut Vec::new());
        // The owner is let go of with what ran it, so none holds the group as the close takes it back:
        // a failure below unwinds with nothing left to wait for.
        sim.beside_set_wakes(|| {});
        member.end_driven_reader(run);
        SessionDrive::close(&*member);
        assert!(matches!(waits, DrivenTurn::Wait { .. }), "the read goes on");
        assert_eq!(
            seen.borrow().first(),
            Some(&(1, true)),
            "the wake of the give (seed {seed:#x})"
        );
    });
}

/// A group the session's rules govern is joined again where another device took its interface's
/// place, by a half that would lay the link again too: the rules judge it by the interface it was
/// joined on, which is read at the join. CONTROL: the member whose group no rule governs is joined
/// once. Turned red by a pump that lets a governed group's link be laid again
/// (`GroupPump::look_at_interface`).
#[cfg(all(
    feature = "access-acl-multicast",
    feature = "multicast-beside-unicast",
    feature = "udp-listen"
))]
#[test]
fn a_governed_groups_link_is_joined_again_and_not_laid_again() {
    use std::sync::atomic::Ordering::Relaxed;

    use wz_capi_port::SessionDrive;
    use wz_session_core::policy::GovernMulticast;

    use super::sim::{each_seed, SESSION_HOST};

    each_seed(|seed| {
        for (govern, joins) in [(GovernMulticast::Off, 1), (GovernMulticast::On, 2)] {
            let sim = Sim::new(seed);
            let lan: &'static Lan = Box::leak(Box::default());
            let groups = WorldGroups::on(SESSION_HOST, |groups| groups.lan = Some(lan));
            let member = open_member_on(
                &sim,
                groups,
                0xb7,
                |_| {},
                |policy| {
                    policy
                        .select_govern_multicast(govern)
                        .expect("a build carrying access-acl-multicast admits either");
                },
            );
            lan.lays_again.store(true, Relaxed);
            lan.moved.store(true, Relaxed);
            for _ in 0..8 {
                sim.advance_ms(500);
                assert_eq!(SessionDrive::step_once(&*member, 0), Ok(()), "{seed:#x}");
            }
            assert!(!lan.moved.load(Relaxed), "CONTROL: asked ({seed:#x})");
            assert_eq!(lan.joins.load(Relaxed), joins, "{govern:?} ({seed:#x})");
            SessionDrive::close(&*member);
        }
    });
}

/// A member whose interface another took the place of goes on in its group where its half lays the
/// link again: the group is told of it by a JOIN at once, it is joined by nothing, the peer it knew
/// is its peer still, on the link it was, and that link's row says the address the member sends from
/// now. CONTROL: before, the row says the address the member joined from. Turned red by a pump that
/// ends the session of a link laid again, or that tells the group at its next beacon alone
/// (`GroupPump::look_at_interface`), or a row that keeps the join's address
/// (`GroupPump::sent_from`).
#[cfg(all(
    feature = "connectivity",
    feature = "multicast-beside-unicast",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "threads",
    feature = "push",
    feature = "udp-listen"
))]
#[test]
fn a_link_laid_again_keeps_the_members_session_and_its_peers() {
    use std::sync::atomic::Ordering::Relaxed;

    use wz_capi_port::SessionDrive;

    use super::sim::{each_seed, SESSION_HOST};

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let lan: &'static Lan = Box::leak(Box::default());
        let groups = WorldGroups::on(SESSION_HOST, |groups| groups.lan = Some(lan));
        let member = open_member_on(&sim, groups, 0xb6, |_| {}, |_| {});
        let other = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));
        let peer = open_member(&sim, other, 0xa1, |_| {});
        let turn = |ms| {
            sim.advance_ms(ms);
            for _ in 0..3 {
                for session in [&member, &peer] {
                    assert_eq!(SessionDrive::step_once(&**session, 0), Ok(()), "{seed:#x}");
                }
            }
        };
        let link = || {
            let faces = member.face_snapshots();
            let link = faces.first()?.links.first()?;
            Some((link.src.to_string(), link.dst.to_string()))
        };
        for _ in 0..4 {
            turn(1_000);
        }
        let (from, to) = link().expect("CONTROL: the member knows its peer");
        assert!(from.starts_with(&format!("udp/{SESSION_HOST}:")), "{from}");
        lan.lays_again.store(true, Relaxed);
        lan.moved.store(true, Relaxed);
        turn(0);
        assert!(
            lan.moved.load(Relaxed),
            "CONTROL: nothing asked ({seed:#x})"
        );
        let sent = sim.sent_to_group(GROUP_AT);
        sim.refuse_next_datagram_of(SESSION_HOST, 0, libc::ENETUNREACH);
        // The member's next word is refused, and the one after is the JOIN of the link laid again.
        for _ in 0..4 {
            turn(500);
        }
        assert!(!lan.moved.load(Relaxed), "asked and laid ({seed:#x})");
        assert!(sim.sent_to_group(GROUP_AT) > sent, "it speaks ({seed:#x})");
        assert_eq!(lan.joins.load(Relaxed), 1, "joined once ({seed:#x})");
        assert_eq!(
            link(),
            Some((format!("udp/{LAID_AGAIN_ON}"), to)),
            "one peer, on one link (seed {seed:#x})"
        );
        SessionDrive::close(&*member);
        SessionDrive::close(&*peer);
    });
}

/// A member whose link is laid again beneath its session is heard from another address, its numbers
/// going on, and says its tokens again of itself: its peer is told none of them gone with the address it
/// left. Where what it says first is lost, with its JOIN or without, one told gone meanwhile is told there
/// again behind its next beacon, and none is told there twice. It is so too where the member hears nothing
/// of its peer from then on, and there it says each of itself behind a JOIN that is heard, which is all one
/// is told that asks for nothing and reads no life in a JOIN. The CONTROLs are the one join of the member,
/// and the address its peer knows it by. Turned red by a link laid again that owes no token
/// (`GroupNotes::owe_tokens`). Run under each seed of `SEEDS`.
#[cfg(all(
    feature = "app-transport",
    feature = "connectivity",
    feature = "interest-answer",
    feature = "liveliness",
    feature = "multicast-beside-unicast",
    feature = "push",
    feature = "query",
    feature = "queryable",
    feature = "udp-listen",
    any(feature = "link-facts", feature = "threads")
))]
#[test]
fn a_member_whose_link_is_laid_again_leaves_no_token_it_holds_told_gone() {
    use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed};
    use std::sync::{Arc, Mutex};

    use wz_capi_port::{ListenerAsk, LivelinessSink, SessionDrive, WireKey};
    use wz_codecs::wire_const;
    use wz_session_core::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind};

    use super::group_wire::says_behind_a_join;
    use super::sim::{each_seed, Carried, SESSION_HOST};

    const KEYS: [&str; 2] = ["demo/node/one", "demo/node/two"];
    /// What the network loses of what the member says.
    const NOTHING: u8 = 0;
    const ALL: u8 = 1;
    const ALL_BUT_JOINS: u8 = 2;

    each_seed(|seed| {
        let ways = [NOTHING, ALL, ALL_BUT_JOINS];
        for (first, asks_lost) in ways
            .into_iter()
            .flat_map(|first| [(first, false), (first, true)])
        {
            let case = format!("first {first}, asks lost {asks_lost}, seed {seed:#x}");
            let sim = Sim::new(seed);
            let lan: &'static Lan = Box::leak(Box::default());
            let groups = WorldGroups::on(SESSION_HOST, |groups| groups.lan = Some(lan));
            let short = |config: &mut crate::tests::Stated| {
                config.groups[0].profile.lease_ms = 1_000;
                config.groups[0].profile.join_interval_ms = 250;
            };
            let member = open_member_on(&sim, groups, 0xb6, short, |_| {});
            let other = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));
            let peer = open_member_on(&sim, WorldGroups::on(other, |_| {}), 0xa1, short, |_| {});
            let turns = |ms: u64| {
                for _ in 0..ms / 10 {
                    sim.advance_ms(10);
                    for session in [&member, &peer] {
                        assert_eq!(SessionDrive::step_once(&**session, 0), Ok(()), "{case}");
                    }
                }
            };
            let loses = Arc::new(AtomicU8::new(NOTHING));
            let now = Arc::clone(&loses);
            let deaf = Arc::new(AtomicBool::new(false));
            let hears_none = Arc::clone(&deaf);
            let heard: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
            let hears = Arc::clone(&heard);
            sim.carry_by(move |from, bytes| {
                if hears_none.load(Relaxed) && from.ip() == other {
                    return Carried::Lost;
                }
                let join = bytes.first().map(|head| head & 0x1f) == Some(wire_const::T_MID_JOIN);
                let lost = match now.load(Relaxed) {
                    ALL => true,
                    ALL_BUT_JOINS => !join,
                    _ => false,
                };
                if from.ip() != SESSION_HOST {
                    return Carried::Once;
                }
                if lost {
                    return Carried::Lost;
                }
                hears.lock().unwrap().push(bytes.to_vec());
                Carried::Once
            });
            turns(1_000);
            let told = KEYS.map(|key| {
                let told: Arc<Mutex<Vec<LivelinessSampleKind>>> = Arc::default();
                let into = Arc::clone(&told);
                let sink = LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
                    into.lock().unwrap().push(sample.kind);
                });
                let watch = ListenerAsk::liveliness_subscriber(false, sink);
                peer.declare_entity_on_wire(key, WireKey::literal(), None, watch)
                    .expect("the session declares it");
                told
            });
            turns(100);
            for key in KEYS {
                member
                    .declare_entity_on_wire(key, WireKey::literal(), None, ListenerAsk::token(()))
                    .expect("the session declares it");
            }
            turns(1_000);
            // Away for less than its lease, and back from another port.
            deaf.store(asks_lost, Relaxed);
            loses.store(ALL, Relaxed);
            turns(300);
            loses.store(first, Relaxed);
            heard.lock().unwrap().clear();
            lan.lays_again.store(true, Relaxed);
            lan.moved.store(true, Relaxed);
            sim.relay(SESSION_HOST, LAID_AGAIN_ON);
            sim.refuse_next_datagram_of(SESSION_HOST, 0, libc::ENETUNREACH);
            while lan.moved.load(Relaxed) {
                turns(10);
            }
            turns(200);
            loses.store(NOTHING, Relaxed);
            turns(16_000);
            use LivelinessSampleKind::{Delete, Put};
            for told in &told {
                let told = told.lock().unwrap().clone();
                if first == NOTHING {
                    assert_eq!(told, [Put], "{case}");
                } else {
                    let there: &[_] = &[Put, Delete, Put];
                    assert!(told == [Put] || told == there, "{case}: {told:?}");
                }
            }
            if asks_lost {
                let heard = heard.lock().unwrap();
                for key in KEYS {
                    let says = says_behind_a_join(heard.iter().map(Vec::as_slice), key);
                    assert!(says, "{key} to one that asks for none, {case}");
                }
            }
            assert_eq!(lan.joins.load(Relaxed), 1, "CONTROL: one join, {case}");
            let knows = peer.face_snapshots().iter().any(|face| {
                let mut links = face.links.iter();
                links.any(|link| link.dst.to_string() == format!("udp/{LAID_AGAIN_ON}"))
            });
            assert!(knows, "CONTROL: by its address, {case}");
            SessionDrive::close(&*member);
            SessionDrive::close(&*peer);
        }
    });
}

/// A member whose link is laid again beneath its session puts nothing from its new address ahead of the
/// tokens it holds, which go at once however slowly it tells its declarations: not where another holder
/// of its send place keeps its step from saying the JOIN, which the put behind that holder then says,
/// and not one laid down meanwhile, which goes behind them and ahead of it. Each token is said once so.
/// Where its link is laid again amid what it tells a peer that asked for nothing, the rest of that is
/// told behind them, each subscriber once. The CONTROLs are the JOIN
/// that leaves first and a member that holds no token. Turned red by a link laid again whose next JOIN
/// holds nothing back (`GroupPump::look_at_interface`), by tokens said at the pace
/// (`GroupTx::say_tokens_first`), or by a put laid down that goes ahead of them
/// (`GroupTx::send_laid`). Run under each seed of `SEEDS`.
#[cfg(all(
    feature = "app-transport",
    feature = "connectivity",
    feature = "interest-answer",
    feature = "liveliness",
    feature = "multicast-beside-unicast",
    feature = "push",
    feature = "udp-listen",
    wz_group_tokens_first
))]
#[test]
fn a_member_whose_link_is_laid_again_puts_nothing_ahead_of_the_tokens_it_holds() {
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    use std::sync::{Arc, Mutex};

    use wz_capi_port::{ListenerAsk, SessionDrive, SubscriberSink, WireKey};
    use wz_codecs::declare::DeclareVariantIn;
    use wz_session_core::join_decode::read_join;
    use wz_session_core::locality::Locality;
    use wz_session_core::network_message::NetworkMessage;
    use wz_session_core::policy::DeclarationSyncPacing;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::CongestionControl;
    use wz_session_core::replay_pacing::ReplayPacing;
    use wz_session_core::sink::SampleRef;
    use wz_session_core::wireexpr_resolve::id_and_suffix;

    use super::group_wire::walk_datagram;
    use super::sim::{each_seed, Carried, SESSION_HOST};

    const KEYS: [&str; 3] = ["demo/node/1", "demo/node/2", "demo/node/3"];
    const SUBSCRIBED: [&str; 3] = ["demo/heard/1", "demo/heard/2", "demo/heard/3"];
    const VALUE: &str = "demo/value";

    let mut cases = Vec::new();
    for paced in &[false, true][..1 + usize::from(ReplayPacing::REACHABLE)] {
        for kept_out in [false, true] {
            if kept_out && !cfg!(feature = "threads") {
                continue;
            }
            cases.extend([true, false].map(|holds| (*paced, kept_out, holds, false)));
        }
        if *paced {
            cases.push((*paced, false, true, true));
        }
    }
    each_seed(|seed| {
        for &(paced, kept_out, holds, amid) in &cases {
            let case = format!(
                "paced {paced}, kept out {kept_out}, holds {holds}, amid {amid}, seed {seed:#x}"
            );
            let sim = Sim::new(seed);
            let lan: &'static Lan = Box::leak(Box::default());
            let groups = WorldGroups::on(SESSION_HOST, |groups| groups.lan = Some(lan));
            let short = |config: &mut crate::tests::Stated| {
                config.groups[0].profile.join_interval_ms = 250;
                config.tx_queue.wait_before_drop_us = 10_000;
            };
            let sent: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
            let walks = Arc::new(AtomicBool::new(false));
            let (keep, walk) = (Arc::clone(&sent), Arc::clone(&walks));
            sim.carry_by(move |from, bytes| {
                if from.ip() != SESSION_HOST {
                    // A JOIN may go along with an ask, which is lost with it.
                    let says = read_join(bytes).map_or(0, |(_, len)| len) < bytes.len();
                    return if amid && says {
                        Carried::Lost
                    } else {
                        Carried::Once
                    };
                }
                if !lan.lays_again.load(Relaxed) {
                    let names = |key: &str| bytes.windows(key.len()).any(|at| at == key.as_bytes());
                    walk.fetch_or(SUBSCRIBED.into_iter().any(names), Relaxed);
                } else if !lan.moved.load(Relaxed) {
                    keep.lock().unwrap().push(bytes.to_vec());
                }
                Carried::Once
            });
            // One declaration a turn, and 300 ms between two.
            let stated = |config: &mut crate::tests::Stated| {
                short(config);
                if paced {
                    let limits = &mut config.limits;
                    let burst = limits.select_declaration_sync_burst_messages(1);
                    let apart = limits.select_declaration_sync_interval_ms(300);
                    assert!(burst.is_ok() && apart.is_ok(), "a test build takes both");
                }
            };
            let member = open_member_on(&sim, groups, 0xb6, stated, |policy| {
                if paced {
                    (policy.select_declaration_sync_pacing(DeclarationSyncPacing::On))
                        .expect("a build that reaches a pace takes one");
                }
            });
            for key in KEYS.iter().filter(|_| holds) {
                member
                    .declare_entity_on_wire(key, WireKey::literal(), None, ListenerAsk::token(()))
                    .expect("the session declares it");
            }
            for key in SUBSCRIBED.iter().filter(|_| amid) {
                let sink = SubscriberSink::shared(|_: &SampleRef<'_>| {});
                let ask = ListenerAsk::subscriber(Locality::Any, sink);
                member
                    .declare_entity_on_wire(key, WireKey::literal(), None, ask)
                    .expect("the session declares it");
            }
            for _ in 0..100 {
                sim.advance_ms(10);
                assert_eq!(SessionDrive::step_once(&*member, 0), Ok(()), "{case}");
            }
            walks.store(false, Relaxed);
            let other = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));
            let peer = open_member_on(&sim, WorldGroups::on(other, |_| {}), 0xa1, short, |_| {});
            let turns = |ms: u64| {
                for _ in 0..ms / 10 {
                    sim.advance_ms(10);
                    for session in [&member, &peer] {
                        assert_eq!(SessionDrive::step_once(&**session, 0), Ok(()), "{case}");
                    }
                }
            };
            let heard: Arc<Mutex<Vec<u8>>> = Arc::default();
            let into = Arc::clone(&heard);
            let sink = SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                into.lock().unwrap().extend_from_slice(sample.payload);
            });
            let ask = ListenerAsk::subscriber(Locality::Any, sink);
            peer.declare_entity_on_wire(VALUE, WireKey::literal(), None, ask)
                .expect("the session declares it");
            if amid {
                for _ in 0..500 {
                    if !walks.load(Relaxed) {
                        turns(10);
                    }
                }
                assert!(walks.load(Relaxed), "CONTROL: it tells the peer, {case}");
            } else {
                turns(1_000);
            }
            let put = |member: &MemberEngine, value: u8| {
                let options = PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_congestion_control(CongestionControl::Drop);
                let _ = member.publish_on_wire_all(VALUE, &WireKey::literal(), &[value], &options);
            };

            lan.lays_again.store(true, Relaxed);
            lan.moved.store(true, Relaxed);
            sim.relay(SESSION_HOST, LAID_AGAIN_ON);
            let mut value = 0;
            if kept_out {
                // Its beacon comes due while another keeps its place, and it finds the address gone.
                #[cfg(feature = "threads")]
                for _ in 0..100 {
                    if !lan.moved.load(Relaxed) {
                        break;
                    }
                    sim.advance_ms(10);
                    let stepped = member.holding_the_group_place_as_its_read(|| {
                        let stepped = SessionDrive::step_once(&*member, 0);
                        if !lan.moved.load(Relaxed) {
                            super::sim::as_another_thread(|| put(&member, value));
                        }
                        stepped
                    });
                    assert_eq!(stepped, Some(Ok(())), "{case}");
                    if lan.moved.load(Relaxed) {
                        // What that step left to the holder is said, and the next is kept out anew.
                        assert_eq!(SessionDrive::step_once(&*member, 0), Ok(()), "{case}");
                        assert_eq!(SessionDrive::step_once(&*peer, 0), Ok(()), "{case}");
                    }
                }
                value += 1;
            }
            while value < 40 {
                put(&member, value);
                value += 1;
                turns(10);
            }
            assert!(!lan.moved.load(Relaxed), "the link is laid again, {case}");
            turns(if amid { 4_000 } else { 1_000 });

            let mut said = Vec::new();
            for datagram in sent.lock().unwrap().iter() {
                walk_datagram(datagram, |message| match message {
                    None => said.push("join".to_owned()),
                    Some(NetworkMessage::Push(_)) => said.push("value".to_owned()),
                    Some(NetworkMessage::Declare(declare)) => {
                        let key = match &declare.body {
                            DeclareVariantIn::CodecZenohDeclToken(token) => &token.keyexpr.body,
                            DeclareVariantIn::CodecZenohDeclSubscriber(heard) => {
                                &heard.keyexpr.body
                            }
                            _ => return,
                        };
                        said.extend(id_and_suffix(key).1.map(str::to_owned));
                    }
                    _ => {}
                });
            }
            let first = said.iter().position(|said| said == "value");
            let first = first.unwrap_or_else(|| panic!("values leave, {case}: {said:?}"));
            let ahead = &said[..first];
            assert_eq!(
                ahead.first().map(String::as_str),
                Some("join"),
                "CONTROL: {case}"
            );
            let tokens = ahead.iter().map(String::as_str);
            let tokens = tokens.filter(|said| KEYS.contains(said));
            assert!(
                tokens.eq(KEYS.into_iter().filter(|_| holds)),
                "{case}: {said:?}"
            );
            for key in SUBSCRIBED {
                let times = said.iter().filter(|said| *said == key).count();
                assert_eq!(times, usize::from(amid), "{key}, {case}: {said:?}");
            }
            let heard = heard.lock().unwrap().clone();
            let from = heard.first().copied().unwrap_or(u8::MAX);
            assert!(heard.iter().copied().eq(from..40), "{case}: {heard:?}");
            assert!(
                !(kept_out && cfg!(wz_lays_on_groups)) || from == 0,
                "the one laid down goes, {case}: {heard:?} of {said:?}"
            );
            SessionDrive::close(&*member);
            SessionDrive::close(&*peer);
        }
    });
}

/// A member whose interface goes and returns within its lease, once and again, is told gone by
/// nobody: neither its peer's listeners of its token nor its own of the peer's hear a DELETE, it
/// joins nothing anew. CONTROL: a half ended by the same return has the member told its peer went.
/// Turned red by a pump that ends the session of a half that joined again on its own sockets
/// (`GroupPump::look_at_interface`).
#[cfg(all(
    feature = "liveliness",
    feature = "multicast-beside-unicast",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "threads",
    feature = "push",
    feature = "udp-listen"
))]
#[test]
fn an_interface_that_returns_within_the_lease_has_nobody_told_that_a_member_is_gone() {
    use std::sync::atomic::Ordering::Relaxed;
    use std::sync::{Arc, Mutex};

    use wz_capi_port::{ListenerAsk, LivelinessSink, SessionDrive, WireKey};
    use wz_session_core::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind};
    use wz_session_core::policy::TokenEndOnLinkLoss;

    use super::sim::{each_seed, SESSION_HOST};

    /// What a node's listeners heard of the other's token.
    type Heard = Arc<Mutex<Vec<LivelinessSampleKind>>>;
    /// `node` holds a token on `own` and hears of the one on `theirs`.
    fn watched(node: &MemberEngine, own: &str, theirs: &str) -> Heard {
        let heard = Heard::default();
        let into = heard.clone();
        let sink = LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
            into.lock().unwrap().push(sample.kind);
        });
        for (key, ask) in [
            (own, ListenerAsk::token(())),
            (theirs, ListenerAsk::liveliness_subscriber(false, sink)),
        ] {
            node.declare_entity_on_wire(key, WireKey::literal(), None, ask)
                .expect("the session declares it");
        }
        heard
    }

    each_seed(|seed| {
        for ends in [false, true] {
            let sim = Sim::new(seed);
            let lan: &'static Lan = Box::leak(Box::default());
            let groups = WorldGroups::on(SESSION_HOST, |groups| groups.lan = Some(lan));
            // By the default policy the end of a half is told of by no listener.
            let at_once = |policy: &mut SessionPolicy| {
                policy
                    .select_token_end_on_link_loss(TokenEndOnLinkLoss::AtOnce)
                    .expect("a build that holds groups admits it");
            };
            let member = open_member_on(&sim, groups, 0xb6, |_| {}, at_once);
            let other = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));
            let peer = open_member(&sim, other, 0xa1, |_| {});
            let turn = |ms| {
                sim.advance_ms(ms);
                for _ in 0..3 {
                    for session in [&member, &peer] {
                        assert_eq!(SessionDrive::step_once(&**session, 0), Ok(()), "{seed:#x}");
                    }
                }
            };
            for _ in 0..4 {
                turn(1_000);
            }
            let heard = [
                watched(&member, "demo/node/b6", "demo/node/a1"),
                watched(&peer, "demo/node/a1", "demo/node/b6"),
            ];
            turn(1_000);
            turn(1_000);
            let told = || heard.each_ref().map(|heard| heard.lock().unwrap().clone());
            use LivelinessSampleKind::{Delete, Put};
            assert_eq!(told(), [[Put], [Put]], "CONTROL: both alive ({seed:#x})");
            for _ in 0..2 {
                lan.away.store(true, Relaxed);
                turn(1_000);
                turn(500);
                lan.away.store(false, Relaxed);
                (if ends { &lan.moved } else { &lan.returned }).store(true, Relaxed);
                for _ in 0..4 {
                    turn(500);
                }
                assert!(!lan.returned.load(Relaxed), "asked ({seed:#x})");
            }
            let joins = lan.joins.load(Relaxed);
            if ends {
                let own = &told()[0];
                assert!(own.contains(&Delete), "CONTROL: {own:?} ({seed:#x})");
                assert_eq!(joins, 3, "CONTROL: joined at each return ({seed:#x})");
            } else {
                assert_eq!(told(), [[Put], [Put]], "nobody told gone ({seed:#x})");
                assert_eq!(joins, 1, "joined once ({seed:#x})");
            }
            SessionDrive::close(&*member);
            SessionDrive::close(&*peer);
        }
    });
}

/// A member whose half joined its group again on the sockets it has sends the group its JOIN at
/// once, with no look that found the interface away before. CONTROL: a world that differs in the
/// return alone, whose member's word was refused too, sends none until its next beacon. Turned red by a
/// pump that leaves the members to its next beacon (`GroupPump::look_at_interface`).
#[cfg(all(
    feature = "connectivity",
    feature = "liveliness",
    feature = "multicast-beside-unicast",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "threads",
    feature = "push",
    feature = "udp-listen"
))]
#[test]
fn a_member_in_its_group_again_on_its_own_sockets_tells_it_at_once() {
    use std::sync::atomic::Ordering::Relaxed;

    use wz_capi_port::{ListenerAsk, SessionDrive, WireKey};
    use wz_codecs::wire_const;

    use super::sim::{each_seed, SESSION_HOST};

    each_seed(|seed| {
        let sent = [false, true].map(|returned| {
            let sim = Sim::new(seed);
            let lan: &'static Lan = Box::leak(Box::default());
            let groups = WorldGroups::on(SESSION_HOST, |groups| groups.lan = Some(lan));
            // The word the host refuses is said between two beacons.
            let unnamed = |config: &mut crate::tests::Stated| {
                config.groups[0].endpoint = "udp/239.7.7.7:7447".to_owned();
                config.groups[0].profile.join_interval_ms = 60_000;
            };
            let member = open_member_on(&sim, groups, 0xb7, unnamed, |_| {});
            // The network is given a group's datagram once for each host in it beside its sender's.
            let other = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));
            let peer = open_member(&sim, other, 0xa1, |_| {});
            let turn = || {
                sim.advance_ms(1_000);
                for _ in 0..3 {
                    assert_eq!(SessionDrive::step_once(&*member, 0), Ok(()), "{seed:#x}");
                }
            };
            sim.opening_passes(|| {
                assert_eq!(SessionDrive::step_once(&*member, 0), Ok(()), "{seed:#x}");
            });
            for _ in 0..3 {
                turn();
            }
            lan.returned.store(returned, Relaxed);
            sim.keep_datagrams();
            sim.refuse_next_datagram_of(SESSION_HOST, 0, libc::ENETUNREACH);
            let token = ListenerAsk::token(());
            (member.declare_entity_on_wire("demo/node/b7", WireKey::literal(), None, token))
                .expect("the session declares it");
            turn();
            assert_eq!(lan.asked.lock().unwrap().len(), 1, "asked ({seed:#x})");
            assert_eq!(lan.joins.load(Relaxed), 1, "joined once ({seed:#x})");
            let sent: Vec<u8> = (sim.kept_datagrams().iter())
                .filter(|sent| sent.from.ip() == SESSION_HOST)
                .map(|sent| sent.bytes[0] & 0x1f)
                .collect();
            SessionDrive::close(&*member);
            SessionDrive::close(&*peer);
            sent
        });
        let joins = sent.each_ref().map(|sent| {
            let joins = sent.iter().filter(|mid| **mid == wire_const::T_MID_JOIN);
            joins.count()
        });
        assert_eq!(joins, [0, 1], "a JOIN at once: {sent:?} ({seed:#x})");
    });
}

/// Under `listen-in-background` an open that requires no listen locator goes on past a group whose
/// port another socket holds, at once, as it goes on past a unicast port held so, and the group is
/// joined behind it once the port is free. CONTROL: the group is not joined as the open returns, nor
/// while the port stays held. Turned red by an open that waits for a group whose join is to be tried
/// again (`Groups::groups_open`), which ends only with the group's retry, a minute of the world's
/// clock here, or by a group let go of as the open goes on.
#[cfg(all(
    feature = "multicast-beside-unicast",
    feature = "listen-in-background",
    feature = "query",
    feature = "queryable",
    feature = "threads",
    feature = "push"
))]
#[test]
fn an_open_goes_on_past_a_group_whose_port_another_holds() {
    use wz_capi_port::SessionDrive;
    use wz_runtime_coop::ClockSource as _;
    use wz_session_core::link_life::OpenRetry;
    use wz_session_core::policy::ListenInBackground;

    use super::sim::{each_seed, SESSION_HOST};
    use crate::OpenPersistence;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        sim.spend_idle_waits();
        sim.waits_block();
        let holder = SimUdpSocket::bind(SocketAddr::new(SESSION_HOST, GROUP_AT.port()))
            .unwrap_or_else(|_| panic!("the port is free"));
        let began = sim.clock().now_us();
        let member = open_member_under(
            &sim,
            SESSION_HOST,
            0xa7,
            |config| {
                config.persistence = OpenPersistence {
                    listen: OpenRetry::For { ms: 60_000 },
                    listen_required: false,
                    ..config.persistence
                };
            },
            |policy| {
                policy
                    .select_listen_in_background(ListenInBackground::On)
                    .expect("a build carrying listen-in-background admits it");
            },
        );
        assert_eq!(
            sim.clock().now_us(),
            began,
            "the open waited for no group (seed {seed:#x})"
        );
        assert!(!member.has_transport(), "CONTROL: the port is held");
        let again = || {
            // No wait of the pace is longer, so a try is due after each.
            sim.advance_ms(1_000);
            for _ in 0..4 {
                assert_eq!(SessionDrive::step_once(&*member, 0), Ok(()), "{seed:#x}");
            }
            member.has_transport()
        };
        assert!(!again(), "CONTROL: still held, and the session goes on");
        drop(holder);
        assert!(again(), "joined once the port is free (seed {seed:#x})");
        SessionDrive::close(&*member);
    });
}

/// A step of a program's that waited in its group's receive ends with the callbacks it made there, as
/// one that waited beside the session's links does and as zenoh-pico's read of a group does
/// (`vendor/zenoh-pico/src/transport/multicast/read.c` @ `_zp_multicast_read`): at the instant its last
/// callback ran, whichever plane the callback is of (a value, a query, a reply and the end of its
/// get, a token told, a token of before the subscriber) and whichever call of the program's made it. A
/// program that steps its session does its next thing then, so a step that waited on for the group's next
/// datagram would hold it back for the whole bound of a wait. CONTROL: the same member whose waits are
/// beside its links, and that the other waited in the group's receive. Turned red by a run of waits in
/// the group's receive in a read no task makes (`Session::group_step`), which ends a wait's bound
/// later. Run under each seed of `SEEDS`.
#[cfg(all(
    feature = "liveliness",
    feature = "multicast-beside-unicast",
    feature = "push",
    feature = "query",
    feature = "queryable"
))]
#[test]
fn a_step_of_a_group_ends_with_the_callbacks_it_made() {
    use super::sim::{each_seed, SESSION_HOST};
    use std::sync::atomic::Ordering::Relaxed;
    use std::sync::{Arc, Mutex};
    use wz_capi_port::{
        GetOf, GetOrder, ListenerAsk, LivelinessSink, PeerLists, QueryableSink, ReplyCallback,
        SessionDrive, SubscriberSink, WireKey,
    };
    use wz_runtime_coop::ClockSource;
    use wz_session_core::declare::liveliness_sample::LivelinessSample;
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::reply_sink::ReplyRef;
    use wz_session_core::sink::SampleRef;

    const KEY: &str = "demo/step/door";
    /// More steps than any callback here is behind.
    const STEPS: usize = 64;

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Of {
        Value,
        Query,
        Reply,
        Token,
        History,
    }

    /// When each callback ran, and when the get's was let go of.
    #[derive(Clone)]
    struct Ran(SetClock, Arc<Mutex<Vec<u64>>>);

    impl Ran {
        fn note(&self) {
            let now_us = self.0.now_us();
            self.1.lock().unwrap().push(now_us);
        }

        fn times(&self) -> Vec<u64> {
            self.1.lock().unwrap().clone()
        }
    }

    struct Over(Ran);

    impl Drop for Over {
        fn drop(&mut self) {
            self.0.note();
        }
    }

    type Step = fn(&MemberEngine) -> bool;
    const BY: [(&str, Step); 4] = [
        ("spun", |own| SessionDrive::spin_once(own)),
        ("stepped", |own| SessionDrive::step_once(own, 100).is_ok()),
        ("read", |own| SessionDrive::read(own, false).is_ok()),
        ("read by one", |own| SessionDrive::read(own, true).is_ok()),
    ];

    let declare = |engine: &MemberEngine, ask: ListenerAsk<_>| {
        engine
            .declare_entity_on_wire(KEY, WireKey::literal(), None, ask)
            .expect("the session declares it");
    };
    let ask = |engine: &MemberEngine, callback: ReplyCallback| {
        let opts = super::get::remote_get();
        engine
            .issue_get(
                &GetOrder::plain(KEY, &WireKey::literal(), GetOf::Query(opts.ask())),
                None,
                callback,
            )
            .expect("the group is asked");
    };
    let watch = |engine: &MemberEngine, history: bool, ran: &Ran| {
        let ran = ran.clone();
        let sink = LivelinessSink::shared(move |_: LivelinessSample<'_>| ran.note());
        declare(engine, ListenerAsk::liveliness_subscriber(history, sink));
    };
    each_seed(|seed| {
        for of in [Of::Value, Of::Query, Of::Reply, Of::Token, Of::History] {
            for (by, step) in BY {
                for waits in [false, true] {
                    let case = format!(
                        "seed {seed:#x}, {of:?}, {by}, waits in the group's receive: {waits}"
                    );
                    let sim = Sim::new(seed);
                    let ran = Ran(sim.clock(), Arc::default());
                    let other = open_member_on(
                        &sim,
                        WorldGroups::on(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5)), |_| {}),
                        0xc5,
                        |config| config.max_faces = 0,
                        |_| {},
                    );
                    let _other_turned = sim.beside(&other);
                    if of == Of::History {
                        // Said before the member joins, so the group's answer alone tells it.
                        declare(&other, ListenerAsk::token(()));
                        sim.turns_to_rest();
                    }
                    let groups = WorldGroups::on(SESSION_HOST, |groups| groups.waits = waits);
                    let own =
                        open_member_on(&sim, groups, 0xa1, |config| config.max_faces = 0, |_| {});
                    match of {
                        Of::Value => {
                            let ran = ran.clone();
                            let sink = SubscriberSink::shared(move |_: &SampleRef<'_>| ran.note());
                            declare(&own, ListenerAsk::subscriber(Locality::Any, sink));
                        }
                        Of::Query => {
                            let ran = ran.clone();
                            let sink = QueryableSink::shared(move |_, _, _| ran.note());
                            let ask = ListenerAsk::queryable(Locality::Any, false, false, sink);
                            declare(&own, ask);
                        }
                        Of::Reply => {
                            let session = EngineHold::downgrade(&other);
                            let sink = QueryableSink::shared(move |query, row, _| {
                                let session = session.upgrade().expect("the session it answers on");
                                super::queryable::reply_own(&session, query, row, b"open")
                                    .expect("the group takes the reply");
                            });
                            let ask = ListenerAsk::queryable(Locality::Any, false, false, sink);
                            declare(&other, ask);
                        }
                        Of::Token => watch(&own, false, &ran),
                        Of::History => {}
                    }
                    let own_turned = sim.beside(&own);
                    sim.turns_with_time(5, "each to know the other", || {
                        own.group_member_zids().len() == 1 && other.group_member_zids().len() == 1
                    });
                    sim.turns_to_rest();
                    // The test's thread alone steps the member from here on, each wait of its steps
                    // one a host's thread makes.
                    drop(own_turned);
                    sim.waits_block();
                    assert_eq!(
                        ran.times(),
                        [] as [u64; 0],
                        "CONTROL: {case}: nothing asked yet"
                    );
                    let run_waits = own.takes.group_run_waits.load(Relaxed);
                    let awaited = match of {
                        Of::Value => {
                            let _ = other.publish_on_wire_all(
                                KEY,
                                &WireKey::literal(),
                                b"open",
                                &PublishOptions::put().with_locality(Locality::Remote),
                            );
                            1
                        }
                        Of::Query => {
                            ask(&other, ReplyCallback::shared(|_: &ReplyRef<'_>| {}));
                            1
                        }
                        Of::Reply => {
                            let over = Over(ran.clone());
                            let callback =
                                ReplyCallback::shared(move |_: &ReplyRef<'_>| over.0.note());
                            ask(&own, callback);
                            2
                        }
                        Of::Token => {
                            declare(&other, ListenerAsk::token(()));
                            1
                        }
                        Of::History => {
                            watch(&own, true, &ran);
                            1
                        }
                    };
                    for _ in 0..STEPS {
                        let before = ran.times().len();
                        assert!(step(&own), "{case}: the session is read");
                        let times = ran.times();
                        if times.len() > before {
                            assert_eq!(
                                Some(&sim.clock().now_us()),
                                times.last(),
                                "{case}: the step ends as its last callback returned"
                            );
                        }
                        if times.len() >= awaited {
                            break;
                        }
                    }
                    assert_eq!(ran.times().len(), awaited, "CONTROL: {case}: called");
                    assert_eq!(
                        own.takes.group_run_waits.load(Relaxed) > run_waits,
                        waits,
                        "CONTROL: {case}"
                    );
                    SessionDrive::close(&*own);
                    SessionDrive::close(&*other);
                }
            }
        }
    });
}

/// Each value a member puts as its link goes and is laid again beneath its session, at another address,
/// is handed to its peer, refused to the program, or counted by the peer among the frames it missed:
/// those its socket took and no network carried too. The CONTROLs are a member that lost none, and that
/// the peer meets it at the other address. Turned red by a count of what a JOIN passes over that is kept
/// to the address the JOIN came from (`MulticastDispatcher::frames_missed_by`). Run under each seed of
/// `SEEDS`.
#[cfg(all(
    feature = "connectivity",
    feature = "liveliness",
    feature = "multicast-beside-unicast",
    feature = "push",
    feature = "session-counts",
    feature = "udp-listen"
))]
#[test]
fn each_value_put_as_a_link_is_laid_again_is_heard_refused_or_counted() {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
    use std::sync::Arc;

    use wz_capi_port::{ListenerAsk, SessionApi, SessionDrive, SubscriberSink, WireKey};
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::sink::SampleRef;

    use super::sim::{each_seed, Carried, SESSION_HOST};

    const KEY: &str = "demo/told/each";

    each_seed(|seed| {
        for taken in [0, 1, 3] {
            let case = format!("{taken} taken by the socket and lost, seed {seed:#x}");
            let sim = Sim::new(seed);
            let lan: &'static Lan = Box::leak(Box::default());
            let groups = WorldGroups::on(SESSION_HOST, |groups| groups.lan = Some(lan));
            let member = open_member_on(&sim, groups, 0xb6, |_| {}, |_| {});
            let other = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));
            let peer = open_member_on(&sim, WorldGroups::on(other, |_| {}), 0xa1, |_| {}, |_| {});
            let turns = |ms: u64| {
                for _ in 0..ms / 10 {
                    sim.advance_ms(10);
                    for session in [&member, &peer] {
                        assert_eq!(SessionDrive::step_once(&**session, 0), Ok(()), "{case}");
                    }
                }
            };
            let heard = Arc::new(AtomicU64::new(0));
            let into = Arc::clone(&heard);
            let sink = SubscriberSink::shared(move |_: &SampleRef<'_>| {
                into.fetch_add(1, Relaxed);
            });
            peer.declare_entity_on_wire(
                KEY,
                WireKey::literal(),
                None,
                ListenerAsk::subscriber(Locality::Any, sink),
            )
            .expect("the session declares the subscriber");
            let away = Arc::new(AtomicBool::new(false));
            let now = Arc::clone(&away);
            sim.carry_by(move |from, _| {
                if now.load(Relaxed) && from.ip() == SESSION_HOST {
                    Carried::Lost
                } else {
                    Carried::Once
                }
            });
            turns(2_000);
            let (mut puts, mut refused) = (0_u64, 0_u64);
            let mut put = || {
                let put = member.publish_on_wire_all(
                    KEY,
                    &WireKey::literal(),
                    b"v",
                    &PublishOptions::put().with_locality(Locality::Remote),
                );
                puts += 1;
                refused += u64::from(put.is_err());
                turns(20);
            };
            for _ in 0..5 {
                put();
            }
            assert_eq!(heard.load(Relaxed), 5, "CONTROL: heard, {case}");
            away.store(true, Relaxed);
            for _ in 0..taken {
                put();
            }
            away.store(false, Relaxed);
            lan.lays_again.store(true, Relaxed);
            lan.moved.store(true, Relaxed);
            sim.relay(SESSION_HOST, LAID_AGAIN_ON);
            sim.refuse_next_datagram_of(SESSION_HOST, 0, libc::ENETUNREACH);
            for _ in 0..50 {
                put();
            }
            assert!(!lan.moved.load(Relaxed), "CONTROL: laid again, {case}");
            turns(3_000);
            let (heard, missed) = (
                heard.load(Relaxed),
                SessionApi::session_counts(&*peer)
                    .expect("an open session")
                    .frames_missed,
            );
            assert!(missed >= taken, "{missed} missed, {case}");
            assert_eq!(
                heard + refused + missed,
                puts,
                "{heard} heard, {refused} refused, {missed} missed, {case}"
            );
            SessionDrive::close(&*member);
            SessionDrive::close(&*peer);
        }
    });
}

/// A step that waited in its group's receive reads what the group holds by then, up to a step's
/// bound, as one that waited beside the session's links does: a burst that came at once is handed out
/// by the one step, and not a datagram a step. Turned red by a step whose one wait is read for one
/// datagram (`Session::group_step`). Run under each seed of `SEEDS`.
#[cfg(all(feature = "multicast-beside-unicast", feature = "push"))]
#[test]
fn a_step_that_waited_in_a_groups_receive_reads_the_burst_it_found() {
    use super::sim::{each_seed, SESSION_HOST};
    use std::sync::{Arc, Mutex};
    use wz_capi_port::{ListenerAsk, PeerLists, SessionDrive, SubscriberSink, WireKey};
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::sink::SampleRef;

    const KEY: &str = "demo/step/burst";
    const VALUES: u8 = 4;

    each_seed(|seed| {
        for waits in [false, true] {
            let sim = Sim::new(seed);
            let other = open_member_on(
                &sim,
                WorldGroups::on(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5)), |_| {}),
                0xc5,
                |config| config.max_faces = 0,
                |_| {},
            );
            let _other_turned = sim.beside(&other);
            let groups = WorldGroups::on(SESSION_HOST, |groups| groups.waits = waits);
            let own = open_member_on(&sim, groups, 0xa1, |config| config.max_faces = 0, |_| {});
            let heard: Arc<Mutex<Vec<u8>>> = Arc::default();
            let into = heard.clone();
            let sink = SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                into.lock().unwrap().extend_from_slice(sample.payload);
            });
            own.declare_entity_on_wire(
                KEY,
                WireKey::literal(),
                None,
                ListenerAsk::subscriber(Locality::Any, sink),
            )
            .expect("the session declares the subscriber");
            let own_turned = sim.beside(&own);
            sim.turns_with_time(5, "each to know the other", || {
                own.group_member_zids().len() == 1 && other.group_member_zids().len() == 1
            });
            sim.turns_to_rest();
            drop(own_turned);
            sim.waits_block();
            for value in 0..VALUES {
                let _ = other.publish_on_wire_all(
                    KEY,
                    &WireKey::literal(),
                    &[value],
                    &PublishOptions::put().with_locality(Locality::Remote),
                );
            }
            assert!(SessionDrive::spin_once(&*own));
            assert_eq!(
                *heard.lock().unwrap(),
                (0..VALUES).collect::<Vec<_>>(),
                "seed {seed:#x}, waits in the group's receive: {waits}"
            );
            SessionDrive::close(&*own);
            SessionDrive::close(&*other);
        }
    });
}

/// A session's unicast link beside its group is the node it was as another member comes: a value over it
/// says it came up no later than it did, by which an advanced subscriber asks a node that may still tell
/// what it declared once of that link, and not again for each member. The CONTROL is the member, counted
/// as a node that came. Turned red by a count read as the session's last where a group stands beside its
/// one link (`GetRoom::link_came`). Run under each seed of `SEEDS`.
#[cfg(all(
    feature = "advanced",
    feature = "multicast-beside-unicast",
    feature = "push",
    feature = "query"
))]
#[test]
fn a_member_that_comes_makes_the_link_beside_its_group_no_later_one() {
    use super::sim::{each_seed, SESSION_HOST, STAND_IN_AT};
    use super::CatchAll;
    use std::sync::{Arc, Mutex};
    use wz_capi_port::{ListenerAsk, PeerLists, SessionDrive, SubscriberSink, WireKey};
    use wz_session_core::locality::Locality;
    use wz_session_core::sink::SampleRef;

    const KEY: &str = "demo/beside";

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let peer = sim.stand_in_announcing(STAND_IN_AT, 0xc3, WhatAmI::Peer, CatchAll::None);
        let own = open_member_under(
            &sim,
            SESSION_HOST,
            0xa1,
            |config| {
                config.set_dial([format!("udp/{STAND_IN_AT}")]);
            },
            |_| {},
        );
        let links: Arc<Mutex<Vec<u32>>> = Arc::default();
        let into = links.clone();
        let sink = SubscriberSink::shared(move |sample: &SampleRef<'_>| {
            into.lock().unwrap().push(sample.stated_untold_link());
        });
        own.declare_entity_on_wire(
            KEY,
            WireKey::literal(),
            None,
            ListenerAsk::subscriber(Locality::Any, sink),
        )
        .expect("the session declares the subscriber");
        let _own_turned = sim.beside(&own);
        sim.turns_until("the link to be up", || own.faces_up() == 1);
        peer.push(KEY, b"first");
        sim.turns_until("the first value", || links.lock().unwrap().len() == 1);
        let came = own.nodes_came();

        let other = open_member_under(
            &sim,
            IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5)),
            0xc5,
            |_| {},
            |_| {},
        );
        let _other_turned = sim.beside(&other);
        sim.turns_with_time(5, "the member to be known", || {
            own.group_member_zids().len() == 1
        });
        assert!(own.nodes_came() != came, "CONTROL: seed {seed:#x}");
        peer.push(KEY, b"second");
        sim.turns_until("the second value", || links.lock().unwrap().len() == 2);
        let links = links.lock().unwrap();
        assert!(links[0] != 0, "CONTROL: seed {seed:#x}, told all of");
        assert_eq!(links[0], links[1], "seed {seed:#x}");
        SessionDrive::close(&*own);
        SessionDrive::close(&*other);
    });
}

/// The answer of the node at the end of a session's unicast link is read as whole at its Final beside a
/// group whose member says nothing: an advanced subscriber hands on what that node keeps, and waits for no
/// other's answer first. The CONTROL is the member, which owes its own. Turned red by a link whose answer
/// is read in a build with a listener alone (`Session::node_answered`). Run under each seed of `SEEDS`.
#[cfg(all(
    feature = "advanced",
    feature = "multicast-beside-unicast",
    feature = "query"
))]
#[test]
fn the_answer_over_a_link_beside_a_group_waits_for_no_member() {
    use super::get::remote_get;
    use super::sim::{each_seed, SESSION_HOST, STAND_IN_AT};
    use super::{CatchAll, Command};
    use wz_capi_port::{GetsOwner, PeerLists, SessionDrive, WireKey};

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let peer = sim.stand_in_announcing(STAND_IN_AT, 0xc3, WhatAmI::Peer, CatchAll::None);
        let own = open_member_under(
            &sim,
            SESSION_HOST,
            0xa1,
            |config| {
                config.set_dial([format!("udp/{STAND_IN_AT}")]);
            },
            |_| {},
        );
        let _own_turned = sim.beside(&own);
        let other = open_member_under(
            &sim,
            IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5)),
            0xc5,
            |_| {},
            |_| {},
        );
        let other_turned = sim.beside(&other);
        sim.turns_with_time(5, "the link and the member", || {
            own.faces_up() == 1 && own.group_member_zids().len() == 1
        });
        drop(other_turned);
        peer.send(Command::Answer("demo/beside", b"kept"));
        let place: &'static u64 = Box::leak(Box::default());
        let owner = GetsOwner::of_place(place);
        let nodes = own.nodes_came();
        let issued = own.issue_get(
            &wz_capi_port::GetOrder::plain(
                "demo/beside",
                &WireKey::literal(),
                wz_capi_port::GetOf::Query(wz_session_core::query_parts::QueryAsk {
                    owner: Some(owner),
                    ..remote_get().ask()
                }),
            ),
            None,
            wz_capi_port::ReplyCallback::shared(|_: &wz_session_core::reply_sink::ReplyRef<'_>| {}),
        );
        assert!(issued.is_ok(), "seed {seed:#x}: {issued:?}");
        sim.turns_until("the answer over the link", || {
            own.node_answered(owner, &[0xc3; 4], Some(nodes))
        });
        assert!(
            !own.node_answered(owner, &[0xc5; 4], Some(nodes)),
            "CONTROL: seed {seed:#x}"
        );
        SessionDrive::close(&*own);
        SessionDrive::close(&*other);
    });
}

/// A get no member answers ends at its deadline in a read whose own wait is longer, one that waits in the
/// group's receive, where the session's wake does not reach it, as one that waits beside the session's
/// links: what the session knows to be due bounds either. Turned red by a wait in the receive bounded by
/// the read's time alone (`Session::seat_wait`). Run under each seed of `SEEDS`.
#[cfg(all(feature = "multicast-beside-unicast", feature = "query"))]
#[test]
fn a_get_ends_at_its_deadline_in_a_read_that_waits_in_its_groups_receive() {
    use super::sim::{each_seed, SESSION_HOST};
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    use std::sync::Arc;
    use wz_capi_port::{GetOf, GetOrder, PeerLists, ReplyCallback, SessionDrive, WireKey};
    use wz_runtime_coop::ClockSource;
    use wz_session_core::query_options::QueryOptions;

    /// Shorter than the session's wait for input, and than the interval of the group's beacons.
    const DEADLINE_MS: u32 = 30;
    /// When the get's callback is dropped, which is its end, in the world's microseconds.
    struct Ends(SetClock, Arc<AtomicU64>);
    impl Drop for Ends {
        fn drop(&mut self) {
            self.1.store(self.0.now_us(), Relaxed);
        }
    }

    each_seed(|seed| {
        for waits in [false, true] {
            let sim = Sim::new(seed);
            let silent = open_member_on(
                &sim,
                WorldGroups::on(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5)), |_| {}),
                0xc5,
                |config| config.max_faces = 0,
                |_| {},
            );
            let groups = WorldGroups::on(SESSION_HOST, |groups| groups.waits = waits);
            let own = open_member_on(&sim, groups, 0xa1, |config| config.max_faces = 0, |_| {});
            let turned = [sim.beside(&silent), sim.beside(&own)];
            sim.turns_with_time(5, "each to know the other", || {
                own.group_member_zids().len() == 1 && silent.group_member_zids().len() == 1
            });
            sim.turns_to_rest();
            drop(turned);
            sim.waits_block();
            let mut opts = QueryOptions::get();
            opts.timeout_ms = DEADLINE_MS;
            let ended = Arc::new(AtomicU64::new(0));
            let ends = Ends(sim.clock(), ended.clone());
            let asked = sim.clock().now_us();
            let issued = own.issue_get(
                &GetOrder::plain("demo/none", &WireKey::literal(), GetOf::Query(opts.ask())),
                None,
                ReplyCallback::shared(move |_| {
                    let _ = &ends;
                }),
            );
            assert_eq!(issued, Ok(1), "one leg: the group");
            let in_receive = own.takes.group_run_waits.load(Relaxed);
            for _ in 0..8 {
                assert!(SessionDrive::spin_once(&*own));
                if ended.load(Relaxed) != 0 {
                    break;
                }
            }
            let said = format!("seed {seed:#x}, waits in the group's receive: {waits}");
            assert_eq!(
                own.takes.group_run_waits.load(Relaxed) > in_receive,
                waits,
                "CONTROL: {said}"
            );
            let took = ended.load(Relaxed).saturating_sub(asked);
            let deadline = u64::from(DEADLINE_MS) * 1_000;
            assert!(
                (deadline..deadline + 2_000).contains(&took),
                "{took} us: {said}"
            );
            SessionDrive::close(&*own);
            SessionDrive::close(&*silent);
        }
    });
}

/// A step hands out all its group's socket holds as it reads, however far past the datagrams one pass of
/// the rows reads, and returns: whichever call of the program's makes it, whether it waits in the
/// group's receive, beside the session's rows, or for nothing, and with a link beside the group or none.
/// A program that steps its session between bursts would lose to a full socket what a step left there.
/// Where the callbacks run for longer than the step may wait and the member puts a value more at each, so
/// the socket never runs dry, the step returns within that time and the callback it ends in, and the
/// steps after it hand out the rest; one with no time ends with what was there and a socket's worth, and
/// the group hears its member all the while. A value on the link is handed out in the first
/// pass, though the group holds more than that pass reads. CONTROL: a read asked for one unit takes one
/// where the program alone reads the session. Turned red by a step of one pass
/// (`Session::read_what_is_there`), by passes that go on whatever the step's time, by a pass that reads one
/// row until it is dry, or by a run that ends by no time (`GroupTime::Within`). Run under each seed of
/// `SEEDS`.
#[cfg(all(
    feature = "listen",
    feature = "multicast-beside-unicast",
    feature = "push"
))]
#[test]
fn a_step_hands_out_all_its_group_holds_within_its_time() {
    use super::sim::{each_seed, SESSION_HOST};
    use std::sync::{Arc, Mutex};
    use wz_capi_port::{ListenerAsk, PeerLists, SessionDrive, SubscriberSink, WireKey};
    use wz_runtime_coop::ClockSource;
    use wz_session_core::caps::GROUP_READS_PER_MOVE;
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::sink::SampleRef;

    const KEY: &str = "demo/step/full";
    const VALUES: u8 = 100;
    const ON_THE_LINK: u8 = 200;
    /// What the member puts at each callback that takes its time: it is always ahead of its reader.
    const AHEAD: u8 = 201;
    /// What a step of no time takes of a socket that never runs dry at most: a socket's worth, the
    /// member's JOINs among them, the rest of its last pass and the link's value.
    const MOST: usize = 256 + GROUP_READS_PER_MOVE + 1;
    const {
        assert!(VALUES as usize > 2 * GROUP_READS_PER_MOVE);
    }
    /// How long a step waits for input at most, how long a callback runs that takes its time, and the
    /// lease the member tells its group, which the callbacks of all there is outlast.
    const WAIT_US: u64 = 100_000;
    const SLOW_US: u64 = 30_000;
    const LEASE_MS: u64 = 1_500;
    const {
        assert!(VALUES as u64 * SLOW_US > LEASE_MS * 1_000);
    }

    type Step = fn(&MemberEngine) -> bool;
    let by: [(&str, Step, Option<u64>, bool); 5] = [
        (
            "spun",
            |own| SessionDrive::spin_once(own),
            Some(WAIT_US),
            false,
        ),
        (
            "stepped",
            |own| SessionDrive::step_once(own, 100).is_ok(),
            Some(WAIT_US),
            false,
        ),
        (
            "stepped with no time",
            |own| SessionDrive::step_once(own, 0).is_ok(),
            None,
            false,
        ),
        (
            "read",
            |own| SessionDrive::read(own, false).is_ok(),
            Some(WAIT_US),
            false,
        ),
        (
            "read by one",
            |own| SessionDrive::read(own, true).is_ok(),
            Some(WAIT_US),
            cfg!(not(feature = "threads")),
        ),
    ];
    let put = |payload: u8, on: &dyn Fn(&[u8], &PublishOptions)| {
        let options = PublishOptions::put().with_locality(Locality::Remote);
        on(&[payload], &options);
    };
    // Whether the group's receive waits, and whether a link is up beside it.
    let beside = [(true, false), (false, false), (true, true), (false, true)];
    each_seed(|seed| {
        for (by, step, time_us, one) in by {
            for (waits, link) in beside {
                for slow in [false, true] {
                    let case = format!(
                        "seed {seed:#x}, {by}, waits in the group's receive: {waits}, a link: {link}, \
                         callbacks that take time: {slow}"
                    );
                    let sim = Sim::new(seed);
                    let other = open_member_on(
                        &sim,
                        WorldGroups::on(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5)), |_| {}),
                        0xc5,
                        |config| config.max_faces = 0,
                        |_| {},
                    );
                    let other_turned = sim.beside(&other);
                    let groups = WorldGroups::on(SESSION_HOST, |groups| groups.waits = waits);
                    let at = format!("tcp/{SESSION_HOST}:7447");
                    let own = open_member_on(
                        &sim,
                        groups,
                        0xa1,
                        |config| {
                            config.max_faces = usize::from(link);
                            config.groups[0].profile.lease_ms = LEASE_MS;
                            config.groups[0].profile.join_interval_ms = LEASE_MS / 3;
                            if link {
                                config.set_listen([at.as_str()]);
                            }
                        },
                        |_| {},
                    );
                    let heard: Arc<Mutex<Vec<u8>>> = Arc::default();
                    let own_turned = sim.beside(&own);
                    let peer = link.then(|| {
                        let config = client_config().dial([at.as_str()]);
                        let policy = crate::engine::resolve_policy(&config);
                        let host = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 6));
                        sim.open_ip_keyed(host, config, policy, crate::OpenKeyIds::none())
                            .expect("the peer's link comes up")
                    });
                    let peer_turned = peer.as_ref().map(|peer| sim.beside(peer));
                    let (into, clock) = (heard.clone(), sim.clock());
                    let hears = EngineHold::downgrade(&other);
                    let told = case.clone();
                    let sink = SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        into.lock().unwrap().extend_from_slice(sample.payload);
                        if slow {
                            clock.advance_us(SLOW_US);
                            let other = hears.upgrade().expect("the other member stands");
                            let _ = SessionDrive::step_once(&*other, 0);
                            assert_eq!(other.group_member_zids().len(), 1, "{told}: heard");
                            put(AHEAD, &|payload, options| {
                                let _ = other.publish_on_wire_all(
                                    KEY,
                                    &WireKey::literal(),
                                    payload,
                                    options,
                                );
                            });
                        }
                    });
                    own.declare_entity_on_wire(
                        KEY,
                        WireKey::literal(),
                        None,
                        ListenerAsk::subscriber(Locality::Any, sink),
                    )
                    .expect("the session declares the subscriber");
                    sim.turns_with_time(5, "each to know the other", || {
                        own.group_member_zids().len() == 1 && other.group_member_zids().len() == 1
                    });
                    sim.turns_to_rest();
                    // The test's thread alone steps the member from here on.
                    drop(own_turned);
                    for value in 0..VALUES {
                        put(value, &|payload, options| {
                            let _ = other.publish_on_wire_all(
                                KEY,
                                &WireKey::literal(),
                                payload,
                                options,
                            );
                        });
                    }
                    if let Some(peer) = &peer {
                        put(ON_THE_LINK, &|payload, options| {
                            let _ = peer.publish_on_wire_all(
                                KEY,
                                &WireKey::literal(),
                                payload,
                                options,
                            );
                        });
                    }
                    sim.turns_to_rest();
                    drop((other_turned, peer_turned));
                    sim.waits_block();
                    let all = usize::from(VALUES) + usize::from(link);
                    let began_us = sim.clock().now_us();
                    assert!(step(&own), "{case}");
                    let took_us = sim.clock().now_us() - began_us;
                    let first = heard.lock().unwrap().clone();
                    if let Some(time_us) = time_us {
                        // The link's row is turned behind the callback the group's reads ended in.
                        let ends_us = time_us + SLOW_US * (1 + u64::from(link));
                        assert!(took_us <= ends_us, "{case}: {took_us} us");
                    }
                    if one {
                        assert_eq!(first.len(), 1, "CONTROL: {case}");
                    } else if slow && time_us.is_some() {
                        assert!((1..all).contains(&first.len()), "{case}: {first:?}");
                    } else {
                        if slow {
                            let handed = first.len();
                            assert!(all < handed && handed <= MOST, "{case}: {handed}");
                            let held = first.iter().filter(|value| **value != AHEAD);
                            assert_eq!(held.count(), all, "{case}: {first:?}");
                        } else {
                            assert_eq!(first.len(), all, "{case}: {first:?}");
                        }
                        let on_the_link = first.iter().position(|value| *value == ON_THE_LINK);
                        assert!(
                            !link || on_the_link.is_some_and(|at| at <= GROUP_READS_PER_MOVE),
                            "{case}: {on_the_link:?}"
                        );
                    }
                    for _ in 0..all {
                        assert!(step(&own), "{case}");
                    }
                    let mut heard = heard.lock().unwrap().clone();
                    heard.retain(|value| *value < VALUES);
                    assert_eq!(heard, (0..VALUES).collect::<Vec<_>>(), "{case}: each once");
                    SessionDrive::close(&*own);
                    SessionDrive::close(&*other);
                    if let Some(peer) = &peer {
                        SessionDrive::close(&**peer);
                    }
                }
            }
        }
    });
}
