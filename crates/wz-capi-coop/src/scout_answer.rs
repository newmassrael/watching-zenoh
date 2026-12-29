// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A node that is found: each Scout of the session's scouting group that asks for its role is
//! answered with a Hello naming the session's zid, its role and where its listeners are reached,
//! as zenoh's node answers under `scouting/multicast/listen`. Whether a datagram is answered, and
//! with what, is the session core's (`wz_session_core::scout_responder`); this holds the sockets.
//!
//! The group's socket is bound and joined by the open (`ScoutAnswer::bind`), so a node that
//! cannot join its group fails its open, as upstream's does with the `?` on its multicast bind.
//! It is read by the session's own read, one more input its wait names beside the links
//! (`ScoutAnswer::input`), and a Scout it finds is answered under the session's lock
//! (`ScoutAnswer::answer_found`): no thread and no task of its own. The answering begins once the
//! open returns (`ScoutAnswer::arm`), as upstream's client answers only after it connected
//! (`zenoh/src/net/runtime/orchestrator.rs` @ `async fn start_client(&self) -> ZResult<()> {`).
//!
//! The Hello leaves by the socket bound to the address nearest the asker, as upstream's does
//! (`zenoh/src/net/runtime/orchestrator.rs` @ `fn get_best_match<'a>(`), one for each interface
//! the group is heard on, or by the group's socket where none was bound.

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::net::{IpAddr, Ipv4Addr, SocketAddr};

use wz_runtime_coop::session_drive::{LinkWait, PortLocator};
use wz_runtime_coop::udp_link::DatagramSocket;
use wz_runtime_posix::group::MulticastSocket;
use wz_runtime_posix::multicast::{bind_scout_answer, AnswerOn, Destinations};
use wz_session_core::scout_responder::{
    answer_scout_from, best_reply_source, ResponderIdentity, ScoutDecision,
};
use wz_session_core::WhatAmI;

/// The host's datagram socket, which the group is heard on and a Hello leaves by.
#[cfg(unix)]
type AnswerSocket = wz_runtime_posix::net::PosixUdpSocket;
/// The host's datagram socket, which the group is heard on and a Hello leaves by.
#[cfg(windows)]
type AnswerSocket = wz_runtime_posix::windows::net::WindowsUdpSocket;

/// What a session that answers Scouts asks of its open (`CoopConfig::scout_answer`): the group
/// it is found on, as its document's `scouting/multicast` keys state it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScoutAnswerAsk {
    /// The scouting group (`scouting/multicast/address`), of either family.
    pub group: IpAddr,
    /// Its port.
    pub port: u16,
    /// `scouting/multicast/interface`: the interfaces the group is heard on and a Hello leaves
    /// by, each comma-separated item an address or an interface's name; `None` for upstream's
    /// `auto`, every interface that is up and can carry multicast.
    pub interface: Option<String>,
    /// `scouting/multicast/ttl`: the hop limit of a Hello the group's socket sends, `None` for
    /// the system's. One past what the option holds is the system's as well.
    pub ttl: Option<u32>,
}

/// What a session's answering counted (`Session::scout_answers`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScoutAnswerCounts {
    /// The Scouts answered with a Hello that was sent.
    pub answered: u32,
    /// The datagrams read on the group that were not answered: a Scout for another role, the
    /// session's own Scout looped back, another node's Hello, bytes that do not decode.
    pub ignored: u32,
    /// The Hellos a socket refused to send.
    pub unsent: u32,
    /// The datagrams the group's socket was handed that were sent to no address of the group,
    /// read past unanswered: a socket bound to the wildcard (Windows binds no group) is handed
    /// every datagram of its port the host takes for it, another group's and one sent to an
    /// address of the host alike.
    pub foreign: u32,
}

/// The sockets a session answers Scouts by, and what they counted.
pub(crate) struct ScoutAnswer {
    /// The socket joined to the group, which the Scouts are read on.
    group: AnswerSocket,
    /// The datagrams of `group` that are the group's: every one where the socket is bound to the
    /// group, those sent to it where it is bound to the wildcard.
    keeps: Destinations,
    /// The sockets a Hello leaves by, each bound to the address of `sources` at its index.
    replies: Vec<AnswerSocket>,
    /// The address each of `replies` is bound to, which the election reads.
    sources: Vec<IpAddr>,
    /// Whether the open returned, so the read waits on the group and answers what it reads.
    armed: bool,
    /// What a Scout is read into: a datagram of any length UDP carries, as upstream reads one.
    buffer: Vec<u8>,
    counts: ScoutAnswerCounts,
    /// The addresses the session's own scouting asks by, whose Scouts are passed over
    /// ([`sent_by_own`]).
    own: Vec<SocketAddr>,
}

impl ScoutAnswer {
    /// Bind and join the group `ask` states, and a socket for a Hello on each interface it is
    /// heard on: `None` when the host refuses the group's socket. An interface's socket that
    /// cannot be bound a moment after the interface was listed leaves the node answering from the
    /// others, the election run on those that bound.
    pub(crate) fn bind(ask: &ScoutAnswerAsk) -> Option<Self> {
        let v6 = ask.group.is_ipv6();
        let named = ask.interface.as_deref();
        let interfaces = match named {
            Some(text) => crate::scout::named(text, v6),
            None => {
                let mut walked = Vec::new();
                // A host with no list to walk is heard on no interface: there is nothing to add.
                wz_runtime_posix::interfaces::walk_multicast_interfaces(v6, &mut |interface| {
                    walked.push(interface);
                });
                walked
            }
        };
        let sources: Vec<IpAddr> = interfaces.iter().map(|held| held.address).collect();
        let joins: Vec<Ipv4Addr> = sources
            .iter()
            .filter_map(|source| match source {
                IpAddr::V4(address) => Some(*address),
                IpAddr::V6(_) => None,
            })
            .collect();
        let on = if named.is_some() {
            AnswerOn::Named(&joins)
        } else {
            AnswerOn::Every(&joins)
        };
        let hops = ask.ttl.and_then(|ttl| u8::try_from(ttl).ok());
        let joined = bind_scout_answer::<AnswerSocket>(ask.group, ask.port, on, hops).ok()?;
        let (replies, sources) = sources
            .into_iter()
            .filter_map(|source| {
                <AnswerSocket as DatagramSocket>::bind(&(), SocketAddr::new(source, 0))
                    .ok()
                    .map(|socket| (socket, source))
            })
            .unzip();
        Some(Self {
            group: joined.socket,
            keeps: joined.keeps,
            replies,
            sources,
            armed: false,
            buffer: vec![0; crate::scout::DATAGRAM_BYTES],
            counts: ScoutAnswerCounts::default(),
            own: Vec::new(),
        })
    }

    /// Begin answering: the open returned.
    pub(crate) fn arm(&mut self) {
        self.armed = true;
    }

    /// What the session's read waits on for a Scout: the group's socket, once the answering
    /// began, read by the session's own turn (`LinkWait::for_turn`).
    pub(crate) fn input(&self) -> Option<LinkWait> {
        if !self.armed {
            return None;
        }
        self.group.input_wait().map(LinkWait::for_turn)
    }

    /// What the answering counted.
    pub(crate) fn counts(&self) -> ScoutAnswerCounts {
        self.counts
    }

    /// Pass over every Scout from `askers` from now on, in place of those passed over before: the
    /// addresses the session's own scouting asks by.
    #[cfg(feature = "scout-autoconnect")]
    pub(crate) fn pass_over(&mut self, askers: &[SocketAddr]) {
        self.own.clear();
        self.own.extend_from_slice(askers);
    }

    /// Answer every datagram queued on the group, once the answering began and the read's wait
    /// found the group's socket ready (`found`), or the platform names it to no wait, each with
    /// what [`answer_scout_from`] decides of `identity`, made at the first datagram and only then.
    pub(crate) fn answer_found(
        &mut self,
        found: bool,
        identity: impl FnOnce() -> Option<ResponderIdentity>,
    ) {
        if !self.armed || (!found && self.group.input_wait().is_some()) {
            return;
        }
        let mut identity = Some(identity);
        let mut made: Option<ResponderIdentity> = None;
        // A failed read is a quiet socket here: the next wait finds what is queued.
        while let Ok(Some(arrival)) = self.group.try_recv_scouted(&mut self.buffer) {
            let Some(got) = self.keeps.judge(arrival) else {
                self.counts.foreign = self.counts.foreign.saturating_add(1);
                continue;
            };
            // A datagram longer than the buffer is no Scout this answers: none of it is read.
            if got.cut {
                self.counts.ignored = self.counts.ignored.saturating_add(1);
                continue;
            }
            let from = got.from;
            if sent_by_own(&self.own, &self.sources, from) {
                self.counts.ignored = self.counts.ignored.saturating_add(1);
                continue;
            }
            if let Some(make) = identity.take() {
                made = make();
            }
            let (Some(me), Some(datagram)) = (made.as_ref(), self.buffer.get(..got.len)) else {
                self.counts.ignored = self.counts.ignored.saturating_add(1);
                continue;
            };
            match answer_scout_from(me, datagram, Some(from.ip())) {
                ScoutDecision::Answer(hello) => {
                    let sent = match best_reply_source(from.ip(), &self.sources)
                        .and_then(|at| self.replies.get(at))
                    {
                        Some(reply) => reply.send_to(from, &hello),
                        None => self.group.send_to(from, &hello),
                    };
                    let count = if sent.is_ok() {
                        &mut self.counts.answered
                    } else {
                        &mut self.counts.unsent
                    };
                    *count = count.saturating_add(1);
                }
                ScoutDecision::Ignored(_) => {
                    self.counts.ignored = self.counts.ignored.saturating_add(1);
                }
            }
        }
    }
}

/// Whether a datagram from `from` is a Scout of the session's own scouting, which asks by the
/// sockets bound to `askers`: from one of them by its address and port or, for one bound to the
/// wildcard, by its port from an address the group is answered on (`sources`), which is where
/// such a socket's Scout leaves from. zenoh's node passes over what its own sockets sent
/// (`zenoh/src/net/runtime/orchestrator.rs` @ `if local_addrs.contains(&peer) {`), as its
/// autoconnect's Scout names no zid to tell it by.
fn sent_by_own(askers: &[SocketAddr], sources: &[IpAddr], from: SocketAddr) -> bool {
    askers.iter().any(|asker| {
        asker.port() == from.port()
            && (asker.ip() == from.ip()
                || (asker.ip().is_unspecified() && sources.contains(&from.ip())))
    })
}

/// Who the session is to a node that scouts: its role `whatami`, its zid `zid` in its wire
/// form, and the locators its ports in `listening` are reached at, read at each answer as
/// upstream reads its listeners' at each Hello, so a port bound since is named: listed with the
/// loopback ones for an asker on this host and without them for one beside it
/// ([`crate::advertised::Advertised`]). `None` for a zid no Hello carries, which a session's wire
/// form never is.
pub(crate) fn identity<'a>(
    whatami: WhatAmI,
    zid: &[u8],
    listening: impl Iterator<Item = PortLocator<'a>>,
) -> Option<ResponderIdentity> {
    let advertised = crate::advertised::Advertised::of(listening);
    ResponderIdentity::try_new(whatami, zid.to_vec(), advertised.local)
        .ok()
        .map(|identity| identity.with_noloopback_locators(advertised.remote))
}

#[cfg(test)]
mod tests {
    use super::*;
    use wz_runtime_coop::session_drive::{LinkProto, Locator};

    const ZID: [u8; 2] = [0x5a, 0x01];

    fn tcp(at: &str) -> PortLocator<'static> {
        let at = Locator::ip(LinkProto::Tcp, at.parse().expect("a socket address"));
        PortLocator::of(at, "")
    }

    /// A port bound to an address is named by that address alone, to an asker on this host and
    /// one beside it. Turned red by an expansion that rewrites a bound address.
    #[test]
    fn a_port_bound_to_an_address_is_named_by_it() {
        let found = identity(WhatAmI::Peer, &ZID, [tcp("127.0.0.1:7447")].into_iter())
            .expect("a zid a Hello carries");
        let loopback = Some(IpAddr::V4(Ipv4Addr::LOCALHOST));
        let beside = Some(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 9)));
        assert_eq!(found.locators_for(loopback), ["tcp/127.0.0.1:7447"]);
        assert_eq!(found.locators_for(beside), ["tcp/127.0.0.1:7447"]);
        assert_eq!(found.whatami(), WhatAmI::Peer);
        assert_eq!(found.zid(), ZID);
    }

    /// A port bound to the unspecified address stands for the host's addresses: never for the
    /// unspecified one, whose text no node could dial. Turned red by a locator written as it was
    /// bound.
    #[test]
    fn an_unspecified_port_is_never_named_unspecified() {
        let found = identity(WhatAmI::Router, &ZID, [tcp("0.0.0.0:7447")].into_iter())
            .expect("a zid a Hello carries");
        let on_host = found.locators_for(Some(IpAddr::V4(Ipv4Addr::LOCALHOST)));
        let beside = found.locators_for(Some(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 9))));
        assert!(
            on_host.iter().any(|text| text == "tcp/127.0.0.1:7447"),
            "an asker on this host is told the loopback address: {on_host:?}"
        );
        assert!(
            beside.iter().all(|text| text != "tcp/127.0.0.1:7447"),
            "an asker beside it is not: {beside:?}"
        );
        for text in on_host.iter().chain(beside) {
            assert!(
                !text.contains("0.0.0.0") && text.ends_with(":7447"),
                "{text}"
            );
        }
    }

    /// A locator two ports name is listed once. Turned red by a list that appends each port's
    /// texts whole.
    #[test]
    fn a_locator_two_ports_name_is_listed_once() {
        let found = identity(
            WhatAmI::Peer,
            &ZID,
            [tcp("127.0.0.1:7447"), tcp("127.0.0.1:7447")].into_iter(),
        )
        .expect("a zid a Hello carries");
        assert_eq!(found.locators(), ["tcp/127.0.0.1:7447"]);
    }

    /// A Scout from a socket the session's own scouting asks by is its own: by the socket's address
    /// and port, or by its port from an address the group is answered on where the socket is
    /// bound to the wildcard. CONTROL: the same port from another address, another port from the
    /// same address, and any datagram while the session asks by nothing, are another node's.
    /// Turned red by a datagram passed over for its port alone, or an own Scout answered.
    #[test]
    fn a_scout_from_an_asker_of_the_session_is_its_own() {
        let on = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 7));
        let other = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 8));
        let bound = SocketAddr::new(on, 40_001);
        let wildcard = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 40_002);
        let askers = [bound, wildcard];
        let sources = [on];
        assert!(sent_by_own(&askers, &sources, bound));
        assert!(sent_by_own(&askers, &sources, SocketAddr::new(on, 40_002)));
        assert!(!sent_by_own(
            &askers,
            &sources,
            SocketAddr::new(other, 40_001)
        ));
        assert!(!sent_by_own(
            &askers,
            &sources,
            SocketAddr::new(other, 40_002)
        ));
        assert!(!sent_by_own(&askers, &sources, SocketAddr::new(on, 40_003)));
        assert!(!sent_by_own(&[], &sources, bound));
    }

    /// A session with no port is found and names nowhere to dial, as upstream's Hello of a node
    /// bound to nothing; an empty zid makes no identity. Turned red by an identity refused for an
    /// empty list.
    #[test]
    fn a_session_with_no_port_names_no_locator() {
        let found =
            identity(WhatAmI::Client, &ZID, core::iter::empty()).expect("a zid a Hello carries");
        assert!(found.locators().is_empty());
        assert!(identity(WhatAmI::Client, &[], core::iter::empty()).is_none());
    }
}
