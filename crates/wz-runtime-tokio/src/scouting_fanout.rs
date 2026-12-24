// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R2611 — the ASK side of active scouting, over EVERY multicast-capable
//! interface rather than whichever one the kernel's default route picks.
//!
//! # The gap this closes
//!
//! Both references ask on every interface, and each does it with a socket per
//! interface:
//!
//! * zenoh builds one unicast socket per enumerated interface and sends the
//!   Scout on each — `zenoh/src/net/runtime/orchestrator.rs` @
//!   `let sockets: Vec<ScoutSocket> = ifaces`, whose members come from
//!   `bind_ucast_port` (family wildcard, port 0, egress pinned with
//!   `set_multicast_if_v4`). An interface that refuses is FILTERED OUT rather
//!   than fatal; all of them refusing is fatal.
//! * zenoh-pico opens a scout link per interface when the endpoint config names
//!   none — `vendor/zenoh-pico/src/session/scout.c` @
//!   `_z_udp_unicast_interface_iterator_next(&iter)` — and sends on all of them,
//!   succeeding when AT LEAST ONE sent (the same file's `bool sent`).
//!
//! wz bound ONE multicast socket, whose egress is the kernel's default route and
//! whose membership `INADDR_ANY` places on one interface. On a multi-homed host
//! a peer on any other interface never saw the Scout. wz's own two halves
//! disagreed about it: the RESPONDER has bound one reply socket per address
//! since R2219 ([`crate::scouting_responder::bind_reply_sockets`]).
//!
//! # Why the addresses are a PARAMETER and not a call to the enumerator
//!
//! The same reason the responder half takes `locals`: enumeration needs
//! `getifaddrs`, which lives behind `link-interfaces` (it owns the `libc`
//! dependency), and `scouting-active` does not pull it. Forcing it would put
//! libc in every scouting build for a capability an embedded profile cannot use
//! — the shape the kconfig footprint invariant exists to refuse.
//!
//! It also makes the population INJECTABLE: a test hands it the addresses it asks by, where one
//! that asked by "this machine's interfaces" would report green by emptiness on a host with one
//! NIC.
//!
//! # What this module does NOT change
//!
//! The group-joined socket stays in the set as a RECEIVE member. Dropping it
//! would lose a Hello sent to the GROUP rather than unicast to the asker —
//! neither reference's responder sends one ([`UdpDriver::send_datagram_to`]
//! records why upstream replies unicast), but wz sees one today, and a round
//! that widened the ask must not narrow the listen. It does not ASK, because a
//! second Scout out the default route would make one responder answer twice and
//! a survey count one peer as two.

use std::io;
use std::net::IpAddr;
use std::pin::Pin;
use std::task::Poll;

use wz_session_core::link::{LinkEvent, LostCause, TxFrame};
use wz_session_core::reliability::Reliability;

use crate::policy::SessionPolicy;
use crate::{LinkDriver, McastSocketConfig, UdpDriver};

/// Every multicast-capable interface's address, or `None` when this build
/// cannot ask.
///
/// `None` and `Some(vec![])` are DIFFERENT and the distinction is R2219's:
/// "the resolution could not run" versus "it ran and nothing qualified".
/// Reporting the first as an empty set would let [`ScoutFanOut`] describe a
/// host as single-homed on the strength of a feature flag.
///
/// # Why it takes TWO features, measured
///
/// `link-interfaces` is the one that ENUMERATES (it owns the `getifaddrs`
/// dependency). `locator-iface` is the one that PINS: without it the `#iface=`
/// honour is not compiled and its selector warns and returns "unpinned"
/// instead. MEASURED while writing this module — with `locator-iface` off, two
/// ask sockets pinned to two different addresses both bind and both egress by
/// the kernel's default route.
///
/// A fan-out built on an unpinned pin is not a wider ask, it is the SAME ask
/// sent N times: no interface gains reach, and every responder that hears it
/// answers N times, so a survey counts one peer as N. That is worse than the
/// single socket it replaces, which is why this reports `None` rather than
/// offering addresses a build cannot honour.
pub fn scout_interface_addresses() -> Option<Vec<IpAddr>> {
    #[cfg(all(feature = "link-interfaces", feature = "locator-iface"))]
    {
        crate::link_interfaces::multicast_interface_addresses()
    }
    #[cfg(not(all(feature = "link-interfaces", feature = "locator-iface")))]
    {
        None
    }
}

/// Whether a scouting window whose interface walk gave `walked` ([`scout_interface_addresses`])
/// asks on the family wildcard where it has no interface to ask on: always where the build could
/// not walk the interfaces (`None`), the wildcard standing in for the walk it cannot make; where
/// the walk ran, only where `asked`, the session's `scout-wildcard-ask` policy: on as zenoh's
/// scout asks on `[::]`, off as zenoh-pico's, which finds nobody with no interface.
pub fn asks_on_the_wildcard(walked: Option<&[IpAddr]>, asked: bool) -> bool {
    walked.is_none() || asked
}

/// Bind one ask socket per address in `locals`, and say which addresses
/// refused.
///
/// The refusals are RETURNED for the reason
/// [`crate::scouting_responder::bind_reply_sockets`] returns its own: an
/// address can be enumerated and be ungrabbable a moment later, and a helper
/// that quietly handed back the shorter list would turn a multi-homed node into
/// a single-homed one with nothing said.
///
/// Each socket is `bind_multicast_tx` — the family wildcard on port 0 with
/// egress pinned to the address and the hop limit applied, which is what
/// zenoh's `bind_ucast_port` is. The Hello comes back to the socket the Scout
/// left from, because both references' responders reply unicast to the asker.
///
/// ⚠ WHAT THE REFUSAL LIST DOES NOT CATCH, measured rather than assumed. A
/// same-family address this host does not hold BINDS: the kernel accepts
/// `IP_MULTICAST_IF` for 203.0.113.1 here and only fails, if at all, at send
/// time. So `refused` names the addresses that could not be set up, not the
/// interfaces that cannot carry a datagram, and a reader must not take an empty
/// list as "every ask socket works". Upstream is in the same position — its own
/// per-interface filter is the `ok()` of this same setsockopt — and the send
/// rule is what absorbs it: [`ScoutFanOut`] succeeds when at least one socket
/// sent.
///
/// `policy` is the snapshot of the node that scouts: each socket sets
/// `IP_MULTICAST_LOOP` as its `multicast-loopback` value says. `wildcard` says whether a window
/// with no address in `locals` asks on one socket bound to the family wildcard
/// ([`asks_on_the_wildcard`]); without it such a window has no ask socket.
pub async fn bind_scout_sockets(
    group: IpAddr,
    port: u16,
    locals: &[IpAddr],
    ttl: Option<u32>,
    policy: &SessionPolicy,
    wildcard: bool,
) -> (Vec<UdpDriver>, Vec<(IpAddr, io::Error)>) {
    let mut bound = Vec::new();
    let mut refused = Vec::new();
    for local in locals {
        // `#iface=` takes an address literal as well as a name (upstream's own
        // first arm), so an enumerated address needs no lookup to become a pin.
        let pinned = local.to_string();
        // R2791 — `bind` and `dscp` are `None` by JUDGEMENT, not by default.
        // These sockets are not built from a link locator: they come from an
        // enumerated interface list, so there is no endpoint config to carry
        // either key, and upstream's counterpart reads none either -- its
        // scouting sockets are the runtime orchestrator's, not a udp link's.
        // `bind` would also be the wrong knob here even if one arrived: this
        // loop pins each socket by address already, through `iface`.
        let cfg = McastSocketConfig {
            iface: Some(&pinned),
            ttl,
            extra_joins: &[],
            bind: None,
            dscp: None,
            loopback: policy.multicast_loopback(),
            // A scouting socket is not a link, which is all the policy governs.
            link_requires_iface: false,
        };
        match UdpDriver::bind_multicast_tx(group, port, cfg).await {
            Ok(driver) => bound.push(driver),
            Err(error) => refused.push((*local, error)),
        }
    }
    if locals.is_empty() && wildcard {
        // Upstream's floor: a host with no interface to name (Windows answers none, and so does a
        // host with no multicast interface up) scouts from ONE socket bound to the family
        // wildcard on an ephemeral port, its egress left to the kernel
        // (`zenoh/src/net/runtime/orchestrator.rs` @ `vec![Ipv6Addr::UNSPECIFIED.into()]`, then
        // `Runtime::bind_ucast_port(iface, multicast_ttl)`). The group socket must not be the one
        // that asks: its port is the group's, shared with every responder on the host, and where
        // a unicast datagram to a port several sockets hold goes to ONE of them (Windows: the
        // first bound) the Hello would come back to a responder and not to the asker.
        let cfg = McastSocketConfig {
            iface: None,
            ttl,
            extra_joins: &[],
            bind: None,
            dscp: None,
            loopback: policy.multicast_loopback(),
            // A scouting socket is not a link, which is all the policy governs.
            link_requires_iface: false,
        };
        match UdpDriver::bind_multicast_tx(group, port, cfg).await {
            Ok(driver) => bound.push(driver),
            Err(error) => refused.push((
                match group {
                    IpAddr::V4(_) => IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED),
                    IpAddr::V6(_) => IpAddr::V6(std::net::Ipv6Addr::UNSPECIFIED),
                },
                error,
            )),
        }
    }
    (bound, refused)
}

/// What shape a [`ScoutFanOut`] actually took, as a value.
///
/// Returned rather than logged because a silent fallback is indistinguishable
/// from a fan-out that worked: a caller — and a test — must be able to ask how
/// many interfaces the Scout left by, not infer it.
#[derive(Debug)]
pub struct FanOutShape {
    /// How many sockets the Scout is sent on.
    pub asked_on: usize,
    /// Addresses that were offered and could not be bound.
    pub refused: Vec<(IpAddr, io::Error)>,
    /// The group socket is asking because nothing else could — the pre-R2611
    /// behaviour, kept as the last floor so a host that cannot bind even
    /// [`bind_scout_sockets`]'s one unpinned ask socket still scouts. NAMED
    /// because a fallback nobody can see is the shape this tree keeps paying for.
    pub fell_back_to_group: bool,
}

/// One member of the set: a driver, and whether the Scout goes out of it.
struct Member {
    driver: UdpDriver,
    asks: bool,
}

/// A [`LinkDriver`] over several sockets: the Scout leaves by every ask member,
/// and a datagram arriving at ANY member is the window's.
///
/// It is a `LinkDriver` and not a new seam because
/// [`crate::scouting_glue::drive_scouting_until_resolved`] is generic over the
/// driver, so the whole fan-out is an addition with no change to the loop that
/// consumes it.
pub struct ScoutFanOut {
    members: Vec<Member>,
    /// Where the next poll starts. A fixed start would let one continuously
    /// ready socket starve the others, and the group a scouting window listens
    /// on is one anybody can send to.
    cursor: usize,
}

impl ScoutFanOut {
    /// Compose the group socket with the ask sockets.
    ///
    /// `group` is the socket the window already had — joined, looping back, and
    /// bound on the group port. It receives; it asks only when there is nothing
    /// else to ask with.
    pub fn over(
        group: UdpDriver,
        ask: Vec<UdpDriver>,
        refused: Vec<(IpAddr, io::Error)>,
    ) -> (Self, FanOutShape) {
        Self::over_optional(Some(group), ask, refused)
            .expect("a set that holds the group socket has a member")
    }

    /// [`Self::over`] for a window that may have no group socket.
    ///
    /// Neither reference needs one to scout. Upstream's `scout` receives on the
    /// per-interface sockets alone (`zenoh/src/api/scouting.rs` @
    /// `Runtime::bind_ucast_port(iface, multicast_ttl).ok()`) and zenoh-pico opens a
    /// link per interface (`vendor/zenoh-pico/src/session/scout.c` @
    /// `_z_udp_unicast_interface_iterator_next(&iter)`): every Hello comes back to the
    /// socket the Scout left from. The group socket here is an extra RECEIVE member, and a
    /// window whose group socket could not be bound is still a window when an ask socket
    /// did. `None` is the set with nothing to ask or to listen with.
    pub fn over_optional(
        group: Option<UdpDriver>,
        ask: Vec<UdpDriver>,
        refused: Vec<(IpAddr, io::Error)>,
    ) -> Option<(Self, FanOutShape)> {
        if group.is_none() && ask.is_empty() {
            return None;
        }
        let fell_back_to_group = ask.is_empty();
        let mut members = Vec::with_capacity(ask.len() + 1);
        if let Some(driver) = group {
            members.push(Member {
                driver,
                asks: fell_back_to_group,
            });
        }
        for driver in ask {
            members.push(Member { driver, asks: true });
        }
        let asked_on = members.iter().filter(|m| m.asks).count();
        // Reported HERE, at the one place that knows it, rather than by each
        // caller: a consumer without a logger (the C-ABI crate is one) would
        // otherwise drop the observation, and then "the survey found nothing"
        // and "the Scout left by one interface of four" read the same from
        // outside.
        log::debug!(
            "scout fan-out: asking on {asked_on} socket(s); fell back to the group \
             socket: {fell_back_to_group}; {} address(es) refused",
            refused.len()
        );
        Some((
            Self { members, cursor: 0 },
            FanOutShape {
                asked_on,
                refused,
                fell_back_to_group,
            },
        ))
    }

    /// How many members the set holds, ask and receive alike.
    pub fn members(&self) -> usize {
        self.members.len()
    }
}

impl LinkDriver for ScoutFanOut {
    async fn open(&mut self) -> io::Result<()> {
        for member in &mut self.members {
            member.driver.open().await?;
        }
        Ok(())
    }

    /// Send on every ask member; succeed when AT LEAST ONE did.
    ///
    /// That is pico's rule verbatim (`vendor/zenoh-pico/src/session/scout.c` @
    /// `return sent ? _Z_RES_OK : _Z_ERR_TRANSPORT_TX_FAILED;`) and zenoh's in
    /// its own vocabulary, which logs a per-interface failure and carries on.
    /// A node with one dead NIC among four must still discover.
    async fn send(&mut self, frame: &TxFrame<'_>, reliability: Reliability) -> io::Result<()> {
        let mut sent = false;
        let mut last: Option<io::Error> = None;
        for member in &mut self.members {
            if !member.asks {
                continue;
            }
            match member.driver.send(frame, reliability).await {
                Ok(()) => sent = true,
                Err(error) => last = Some(error),
            }
        }
        if sent {
            return Ok(());
        }
        Err(last.unwrap_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotConnected,
                "scout fan-out has no socket to ask with",
            )
        }))
    }

    async fn close(&mut self) -> io::Result<()> {
        for member in &mut self.members {
            member.driver.close().await?;
        }
        Ok(())
    }

    /// Poll every member, starting one past the last winner.
    ///
    /// A member reporting `Lost` is REMOVED and the poll continues: one
    /// interface going down must not end a window the other three can still
    /// answer on — the same class of defect R2610 fixed one layer up, where a
    /// single datagram ended a window. `Lost` is the set's verdict only when
    /// the set empties.
    ///
    /// The per-member futures are rebuilt on every call rather than held across
    /// them, which is sound because [`UdpDriver::poll_event`] is one `recv_from`
    /// on a fresh buffer: it carries no partial state, so dropping it — which
    /// the drive loop's `select!` does on every tick — loses nothing.
    /// `futures_util::select_all` would express this in one line and is
    /// deliberately not used: that dependency is optional in this crate and
    /// activated by exactly two other features, so reaching for it here would
    /// put it in every scouting build.
    async fn poll_event(&mut self) -> LinkEvent {
        loop {
            if self.members.is_empty() {
                return LinkEvent::Lost {
                    cause: LostCause::PeerClosed,
                };
            }
            let start = self.cursor % self.members.len();
            let (index, event) = {
                let mut pending: Vec<
                    Pin<Box<dyn core::future::Future<Output = LinkEvent> + Send>>,
                > = self
                    .members
                    .iter_mut()
                    .map(|m| {
                        Box::pin(m.driver.poll_event())
                            as Pin<Box<dyn core::future::Future<Output = LinkEvent> + Send>>
                    })
                    .collect();
                let count = pending.len();
                core::future::poll_fn(move |cx| {
                    for step in 0..count {
                        let index = (start + step) % count;
                        if let Poll::Ready(event) = pending[index].as_mut().poll(cx) {
                            return Poll::Ready((index, event));
                        }
                    }
                    Poll::Pending
                })
                .await
            };
            self.cursor = index + 1;
            match event {
                LinkEvent::Lost { .. } => {
                    self.members.remove(index);
                }
                other => return other,
            }
        }
    }
}
