// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A node that is found: each Scout of the session's scouting group that asks for its role is
//! answered with a Hello naming the session's zid, its role and where its listeners are reached,
//! as zenoh's node answers under `scouting/multicast/listen`. Whether a datagram is answered, and
//! with what, is the session core's (`wz_session_core::scout_responder`); this holds the sockets.
//!
//! The group's socket is bound and joined by the open ([`ScoutAnswer::bind`]), so a node that
//! cannot join its group fails its open, as upstream's does with the `?` on its multicast bind.
//! It is read by the session's own read, one more input its wait names beside the links
//! ([`ScoutAnswer::input`]), and a Scout it finds is answered under the session's lock
//! ([`ScoutAnswer::answer_found`]): no thread and no task of its own. The answering begins once the
//! open returns ([`ScoutAnswer::arm`]), as upstream's client answers only after it connected
//! (`zenoh/src/net/runtime/orchestrator.rs` @ `async fn start_client(&self) -> ZResult<()> {`).
//!
//! The Hello leaves by the socket bound to the address nearest the asker, as upstream's does
//! (`zenoh/src/net/runtime/orchestrator.rs` @ `fn get_best_match<'a>(`), one for each interface
//! the group is heard on, or by the group's socket where none was bound.

use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use core::net::{IpAddr, Ipv4Addr, SocketAddr};

use wz_runtime_coop::faces::IdleWait;
use wz_runtime_coop::session_drive::{LinkWait, Locator};
use wz_runtime_coop::udp_link::{DatagramSocket, UDP_RX_CAPACITY};
use wz_runtime_posix::multicast::{bind_scout_answer, AnswerOn};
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

/// What a session's answering counted (`CoopEngine::scout_answers`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScoutAnswerCounts {
    /// The Scouts answered with a Hello that was sent.
    pub answered: u32,
    /// The datagrams read on the group that were not answered: a Scout for another role, the
    /// session's own Scout looped back, another node's Hello, bytes that do not decode.
    pub ignored: u32,
    /// The Hellos a socket refused to send.
    pub unsent: u32,
}

/// The sockets a session answers Scouts by, and what they counted.
pub(crate) struct ScoutAnswer {
    /// The socket joined to the group, which the Scouts are read on.
    group: AnswerSocket,
    /// The sockets a Hello leaves by, each bound to the address of `sources` at its index.
    replies: Vec<AnswerSocket>,
    /// The address each of `replies` is bound to, which the election reads.
    sources: Vec<IpAddr>,
    /// Whether the open returned, so the read waits on the group and answers what it reads.
    armed: bool,
    /// What a Scout is read into: a datagram of any length UDP carries, as upstream reads one.
    buffer: Vec<u8>,
    counts: ScoutAnswerCounts,
}

impl ScoutAnswer {
    /// Bind and join the group `ask` states, and a socket for a Hello on each interface it is
    /// heard on: `None` when the host refuses the group's socket. An interface's socket that
    /// cannot be bound a moment after the interface was listed leaves the node answering from the
    /// others, the election run on those that bound.
    pub(crate) fn bind(ask: &ScoutAnswerAsk) -> Option<Self> {
        let named = ask.interface.as_deref().map(crate::scout::named);
        let sources = match &named {
            Some(named) => named.clone(),
            None => wz_runtime_posix::interfaces::walk_multicast_interface_addresses(|locals| {
                locals.map(IpAddr::V4).collect::<Vec<_>>()
            })
            .unwrap_or_default(),
        };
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
        let group = bind_scout_answer::<AnswerSocket>(ask.group, ask.port, on, hops)
            .ok()?
            .socket;
        let (replies, sources) = sources
            .into_iter()
            .filter_map(|source| {
                <AnswerSocket as DatagramSocket>::bind(&(), SocketAddr::new(source, 0))
                    .ok()
                    .map(|socket| (socket, source))
            })
            .unzip();
        Some(Self {
            group,
            replies,
            sources,
            armed: false,
            buffer: vec![0; UDP_RX_CAPACITY],
            counts: ScoutAnswerCounts::default(),
        })
    }

    /// Begin answering: the open returned.
    pub(crate) fn arm(&mut self) {
        self.armed = true;
    }

    /// What the session's read waits on for a Scout: the group's socket, once the answering
    /// began.
    pub(crate) fn input(&self) -> Option<LinkWait> {
        if !self.armed {
            return None;
        }
        self.group.input_wait().map(LinkWait::input)
    }

    /// What the answering counted.
    pub(crate) fn counts(&self) -> ScoutAnswerCounts {
        self.counts
    }

    /// Answer every datagram queued on the group, once the answering began and `wait` found the
    /// group's socket ready (or the platform names it to no wait), each with what
    /// [`answer_scout_from`] decides of `identity`, made at the first datagram and only then.
    pub(crate) fn answer_found(
        &mut self,
        wait: &IdleWait,
        identity: impl FnOnce() -> Option<ResponderIdentity>,
    ) {
        if !self.armed {
            return;
        }
        if let Some(on) = self.group.input_wait() {
            if !wait.found().iter().any(|found| found.on == on) {
                return;
            }
        }
        let mut identity = Some(identity);
        let mut made: Option<ResponderIdentity> = None;
        // A failed read is a quiet socket here: the next wait finds what is queued.
        while let Ok(Some((len, from))) = self.group.try_recv(&mut self.buffer) {
            if let Some(make) = identity.take() {
                made = make();
            }
            let (Some(me), Some(datagram)) = (made.as_ref(), self.buffer.get(..len)) else {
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

/// Who the session is to a node that scouts: its role `whatami`, its zid `zid` in its wire
/// form, and the locators its ports in `listening` are reached at, read at each answer as
/// upstream reads its listeners' at each Hello, so a port bound since is named. A port bound to
/// the unspecified address stands for the host's addresses, listed with the loopback ones for an
/// asker on this host and without them for one beside it, as upstream lists them
/// ([`wz_host_net::link_interfaces::expand_unspecified`]); when the host's addresses cannot be
/// read it stands for none. A locator two ports expand to is listed once. `None` for a zid no
/// Hello carries, which a session's wire form never is.
pub(crate) fn identity(
    whatami: WhatAmI,
    zid: &[u8],
    listening: impl Iterator<Item = Locator>,
) -> Option<ResponderIdentity> {
    let listening: Vec<Locator> = listening.collect();
    let local = if listening
        .iter()
        .any(|locator| end_of(*locator).is_some_and(|at| at.ip().is_unspecified()))
    {
        wz_host_net::link_interfaces::local_addresses().unwrap_or_default()
    } else {
        Vec::new()
    };
    let advertised = |exclude_loopback: bool| {
        let mut texts: Vec<String> = Vec::new();
        for locator in &listening {
            for text in expanded(*locator, &local, exclude_loopback) {
                if !texts.contains(&text) {
                    texts.push(text);
                }
            }
        }
        texts
    };
    ResponderIdentity::try_new(whatami, zid.to_vec(), advertised(false))
        .ok()
        .map(|identity| identity.with_noloopback_locators(advertised(true)))
}

/// The socket address a locator of an IP end reaches, `None` for one of another kind.
fn end_of(locator: Locator) -> Option<SocketAddr> {
    if let Some(ip) = locator.as_ip() {
        return Some(ip.at);
    }
    #[cfg(feature = "quic")]
    if let Some(quic) = locator.as_quic() {
        return Some(quic.at);
    }
    None
}

/// The texts `locator` is reached at from a host whose addresses are `local`: one for each
/// address an unspecified end stands for, and the locator's own text otherwise.
fn expanded(locator: Locator, local: &[IpAddr], exclude_loopback: bool) -> Vec<String> {
    let Some(at) = end_of(locator).filter(|at| at.ip().is_unspecified()) else {
        return vec![locator.to_string()];
    };
    wz_host_net::link_interfaces::expand_unspecified(at, local, exclude_loopback)
        .into_iter()
        .map(|end| with_end(locator, end).to_string())
        .collect()
}

/// `locator` reaching `end` in place of its own end.
fn with_end(locator: Locator, end: SocketAddr) -> Locator {
    if let Some(ip) = locator.as_ip() {
        return Locator::Ip(wz_runtime_coop::session_drive::IpLocator { at: end, ..ip });
    }
    #[cfg(feature = "quic")]
    if let Some(quic) = locator.as_quic() {
        return Locator::Quic(wz_runtime_coop::session_drive::QuicLocator { at: end, ..quic });
    }
    locator
}

#[cfg(test)]
mod tests {
    use super::*;
    use wz_runtime_coop::session_drive::LinkProto;

    const ZID: [u8; 2] = [0x5a, 0x01];

    fn tcp(at: &str) -> Locator {
        Locator::ip(LinkProto::Tcp, at.parse().expect("a socket address"))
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
