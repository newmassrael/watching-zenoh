// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one dial of an endpoint: its text read once, a host name resolved by the network's
//! resolver, and the walk over the host's addresses that passes from a refused address to the
//! next, at once or, with `dial-in-flight`, when the refusal comes later, answering one refusal
//! once none is left.
//!
//! Dialing is cold: it runs once per link, never per message. Its body is [`begin`]: the plan
//! ([`LinkPlan`], the endpoint's text as the open wrote it in the session's row and the reader
//! the network reads it by) is read once into what it names; an address is begun at once, and a
//! host is resolved into its [`HostWalk`], whose addresses are begun in the order the resolver
//! answered until the network does not refuse one, as zenoh-pico's open walks the resolver's
//! answer inside its one call (`vendor/zenoh-pico/src/link/transport/tcp/tcp_posix.c` @
//! `it = it->ai_next`). The stack begins a link at one address as an address of the endpoint
//! dialled (`SessionLinks::begin_initiator_for`, handed the endpoint as a [`DialPeer`], so a
//! secure channel checks the server by the host name written and not by the address the name
//! resolved to) and resolves a name (`SessionLinks::resolve`). The faces begin a dial here
//! (`LinkSupervisor::begin_dial`), hold the [`Begun`] dial and, with `dial-in-flight`, pass it on
//! with `HostWalk::pass_on` when the network refuses the address it is under way to. Without it
//! a begun dial keeps no address to pass to: the IP stack's dial is answered in the call that
//! begins it, so the walk of `begin` meets each refusal of it, and a dial another stack answers
//! later is refused by the refusal it answers.

use core::net::{Ipv4Addr, SocketAddr, SocketAddrV4};

use crate::link_cells::CountKind;
use crate::locator_text::{dial_reader, DialReader, DialTarget, NamedHost, NamedLink};
use crate::session_drive::{LinkProto, Locator, SessionLinks};
use crate::stream_link::DialPeer;
use wz_session_core::transport_refusal::DialRefused;
use wz_session_core::transport_refusal::LinkOpenError;
use wz_session_core::transport_refusal::Refusal;

/// How many of the addresses a host name resolves to a dial of it tries, one at a time, in the
/// order the resolver answered them (RFC 6724's, as `getaddrinfo` sorts them). Fixed, so a face
/// holds its dial's addresses in the room the session reserved for the face and the resolver's
/// own list is let go of as soon as it is read.
pub const HOST_ADDRESSES: usize = 4;

/// What a place for a resolved address holds until one is written there; never dialled.
const UNRESOLVED: SocketAddr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0));

/// What a dial of one endpoint is planned from, values of no type of the stack's: the endpoint's
/// text, as the open wrote it in the session's row of endpoints to dial, and whether the network
/// the dial runs on answers a host name with its addresses (`SessionLinks::resolves`), and
/// whether the dial reads an address with wz's reader (`SessionLinks::reads_dial_addresses`, the
/// session's `dial-address-reader` policy). The plan holds the reader of the text in their place
/// (`crate::locator_text::dial_reader`), picked where the plan is made from the stack's answers,
/// its constant for a stack of one network, so a build links the readers its stacks read with and
/// no other.
#[derive(Debug, Clone, Copy)]
pub struct LinkPlan<'a> {
    endpoint: &'a str,
    read: DialReader<'a>,
}

impl<'a> LinkPlan<'a> {
    /// The plan of a dial of `endpoint` over a network that `resolves` host names or not, read
    /// with wz's reader of addresses as `reads_addresses` says.
    // Always inlined, so the stack's constant picks the reader where the plan is made.
    #[inline(always)]
    pub fn new(endpoint: &'a str, resolves: bool, reads_addresses: bool) -> Self {
        Self {
            endpoint,
            read: dial_reader(resolves, reads_addresses),
        }
    }

    /// The endpoint dialled.
    pub fn endpoint(&self) -> &'a str {
        self.endpoint
    }

    /// What the endpoint's text names, read once and before any resolver is asked: an address to
    /// begin a link at, a host to resolve, or the endpoint's own refusal of a text no dial reaches.
    pub fn target(&self) -> Result<DialTarget<'a>, DialRefused> {
        (self.read)(self.endpoint)
    }
}

/// The addresses of a named host a dial has not tried yet, each at the port the name is dialled
/// at, and the link the dial opens at each: it begins the first, and passes to the next in turn
/// when the network refuses the one it dials, at once or, with `dial-in-flight`, later (a
/// connection refused once under way), as zenoh-pico's open walks the resolver's answer
/// (`vendor/zenoh-pico/src/link/transport/tcp/tcp_posix.c` @ `it = it->ai_next`). None for a
/// dial of an address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostWalk {
    addresses: [SocketAddr; HOST_ADDRESSES],
    count: u8,
    next: u8,
    link: NamedLink,
}

impl HostWalk {
    /// No address to pass to: a dial of an address, or of a host past its last one.
    pub const NONE: Self = Self {
        addresses: [UNRESOLVED; HOST_ADDRESSES],
        count: 0,
        next: 0,
        link: NamedLink::Ip(LinkProto::Udp),
    };

    /// The walk of the addresses of the host `name` names, which `resolve` writes at the front of
    /// the room it is handed and counts, from the first: those past the room are not kept, and
    /// each is dialled over the link the name names.
    pub(crate) fn of(
        name: &NamedHost<'_>,
        resolve: impl FnOnce(&mut [SocketAddr]) -> usize,
    ) -> Self {
        let mut walk = Self {
            link: name.link(),
            ..Self::NONE
        };
        let found = resolve(&mut walk.addresses);
        walk.count = u8::try_from(found.min(HOST_ADDRESSES)).unwrap_or(0);
        walk
    }

    /// How many addresses are left to dial.
    pub fn left(&self) -> usize {
        usize::from(self.count.saturating_sub(self.next))
    }

    /// The locator of the next address left, which is then passed: `None` once none is left.
    fn next_locator(&mut self) -> Option<Locator> {
        if self.next >= self.count {
            return None;
        }
        let at = *self.addresses.get(usize::from(self.next))?;
        self.next = self.next.wrapping_add(1);
        Some(self.link.locator(at))
    }

    /// Begin a dial over `links` of the next address the network begins, as an address of `peer`,
    /// the endpoint the dial reaches, passing over each one it refuses at once, on the stack that
    /// began `earlier`, the dial refused
    /// (`SessionLinks::begin_initiator_as`): the stack's dial, or the refusal of the last address
    /// tried, which is `refused` when none is left to try. Out of line: every dial a face passes
    /// on is begun by this one shell, and the walk itself is `next_locator`'s, generic over
    /// nothing.
    #[cfg(feature = "dial-in-flight")]
    #[inline(never)]
    pub(crate) fn pass_on<N: CountKind, L: SessionLinks<N>>(
        &mut self,
        links: &L,
        earlier: &L::Dial,
        refused: LinkOpenError,
        peer: DialPeer<'_>,
    ) -> Result<L::Dial, LinkOpenError> {
        let mut last = refused;
        while let Some(to) = self.next_locator() {
            match links.begin_initiator_as(earlier, to, peer) {
                Ok(pending) => return Ok(pending),
                Err(why) => last = why,
            }
        }
        Err(last)
    }
}

/// A dial begun: the stack's dial, and, with `dial-in-flight`, the addresses of its host it
/// passes to when that one is refused once under way.
pub struct Begun<D> {
    /// The stack's dial of the address it is under way to.
    pub pending: D,
    /// The addresses left after it.
    #[cfg(feature = "dial-in-flight")]
    pub walk: HostWalk,
}

impl<D> Begun<D> {
    /// The dial of an address, with none to pass to.
    pub fn alone(pending: D) -> Self {
        Self {
            pending,
            #[cfg(feature = "dial-in-flight")]
            walk: HostWalk::NONE,
        }
    }
}

/// Begin a dial of `peer`'s endpoint over `links`, which the network answers later: of the
/// address it names, or of the first address of the host it names that the network begins, the
/// rest kept for the dial to pass to with `dial-in-flight`. Each address is begun as an address
/// of `peer`, the endpoint and the row of the session's that holds it, so the stack makes the link
/// of that endpoint's material. Refused with why: the endpoint's own refusal for a text no dial
/// reaches, read before any resolver is asked; the network's otherwise, the refusal of the last
/// address tried, and [`LinkOpenError::Refused`] for a host that resolves to no address, an answer
/// of the network a later dial may not meet. The caller names the endpoint in the refusal it
/// makes of it.
#[cold]
#[inline(never)]
pub(crate) fn begin<N: CountKind, L: SessionLinks<N>>(
    peer: DialPeer<'_>,
    links: &L,
) -> Result<Begun<L::Dial>, Refusal> {
    #[cfg(feature = "dial-address-reader")]
    let reads_addresses = links.reads_dial_addresses();
    // A build without the reader holds the policy off alone.
    #[cfg(not(feature = "dial-address-reader"))]
    let reads_addresses = false;
    let plan = LinkPlan::new(peer.endpoint(), links.resolves(), reads_addresses);
    let mut walk = match plan.target().map_err(Refusal::Locator)? {
        DialTarget::At(to) => {
            return links
                .begin_initiator_for(to, peer)
                .map(Begun::alone)
                .map_err(Refusal::Link)
        }
        DialTarget::Named(name) => HostWalk::of(&name, |room| links.resolve(&name, room)),
    };
    let mut last = LinkOpenError::Refused;
    while let Some(to) = walk.next_locator() {
        match links.begin_initiator_for(to, peer) {
            Ok(pending) => {
                return Ok(Begun {
                    pending,
                    #[cfg(feature = "dial-in-flight")]
                    walk,
                })
            }
            Err(why) => last = why,
        }
    }
    Err(Refusal::Link(last))
}

#[cfg(test)]
mod tests {
    use core::net::SocketAddr;

    use super::{HostWalk, LinkPlan, HOST_ADDRESSES};
    use crate::locator_text::{DialTarget, NamedHost};
    use crate::session_drive::{LinkProto, Locator};
    use wz_session_core::transport_refusal::DialRefused;

    const HOST: &str = "tcp/router.example:7447";

    fn tcp(at: SocketAddr) -> Locator {
        Locator::ip(LinkProto::Tcp, at)
    }

    /// The host's addresses as a resolver answers them, at the name's port.
    fn addresses() -> [SocketAddr; 2] {
        [
            SocketAddr::from(([0u16, 0, 0, 0, 0, 0, 0, 1], 7447)),
            SocketAddr::from(([127, 0, 0, 1], 7447)),
        ]
    }

    /// The host `plan` names, which a test of a name reads first.
    fn named<'a>(plan: &LinkPlan<'a>) -> NamedHost<'a> {
        let Ok(DialTarget::Named(name)) = plan.target() else {
            panic!("a host name is resolved");
        };
        name
    }

    /// The walk of `plan`'s host, the resolver having written `found`.
    fn resolved(plan: &LinkPlan<'_>, found: &[SocketAddr]) -> HostWalk {
        let name = named(plan);
        assert_eq!((name.host(), name.port()), ("router.example", 7447));
        HostWalk::of(&name, |room| {
            for (place, address) in room.iter_mut().zip(found) {
                *place = *address;
            }
            found.len()
        })
    }

    /// An address is the plan's target as written, read with no resolver asked, over a network
    /// without a resolver, whose dial reads an address with or without `dial-address-reader`.
    /// Turned red by an address read as a name.
    #[test]
    fn an_address_is_read_as_its_target_with_no_resolver() {
        let plan = LinkPlan::new("tcp/127.0.0.1:7447", false, false);
        assert_eq!(
            plan.target(),
            Ok(DialTarget::At(tcp(SocketAddr::from((
                [127, 0, 0, 1],
                7447
            )))))
        );
    }

    /// A host's addresses are walked in the order the resolver answered, each once and over the
    /// link the name names, and the walk ends when none is left. Turned red when the walk skips an
    /// address, dials out of order, dials one twice, or goes on past the last.
    #[test]
    fn a_hosts_addresses_are_walked_in_the_resolvers_order() {
        let plan = LinkPlan::new(HOST, true, false);
        let [v6, v4] = addresses();
        let mut walk = resolved(&plan, &[v6, v4]);
        assert_eq!(walk.left(), 2);
        assert_eq!(walk.next_locator(), Some(tcp(v6)));
        assert_eq!(walk.left(), 1);
        assert_eq!(walk.next_locator(), Some(tcp(v4)));
        assert_eq!(walk.left(), 0);
        assert_eq!(walk.next_locator(), None);
        assert_eq!(walk.left(), 0, "a walk past its last address stays there");
    }

    /// A host that resolves to no address has none to walk, so no link is begun for it. Turned red
    /// by a walk that hands a place no address was written in.
    #[test]
    fn a_host_of_no_address_has_none_to_walk() {
        let plan = LinkPlan::new(HOST, true, false);
        let mut walk = resolved(&plan, &[]);
        assert_eq!(walk.left(), 0);
        assert_eq!(walk.next_locator(), None);
        assert_eq!(HostWalk::NONE.left(), 0, "CONTROL: a dial of an address");
    }

    /// The resolver's addresses past the room are not kept. Turned red by a count past the room,
    /// which would walk addresses never written.
    #[test]
    fn addresses_past_the_room_are_not_kept() {
        let plan = LinkPlan::new(HOST, true, false);
        let walk = HostWalk::of(&named(&plan), |room| {
            assert_eq!(room.len(), HOST_ADDRESSES, "the room the walk holds");
            HOST_ADDRESSES + 3
        });
        assert_eq!(walk.left(), HOST_ADDRESSES);
    }

    /// A name is refused by its plan, before any resolver is asked, where no dial of it reaches the
    /// host written: on a platform without a resolver, whatever the link, a `tls/` one too. Over a
    /// network that resolves, a `tls/` name is a host to resolve as a `tcp/` one is, with the
    /// reader of addresses and without it, its channel being handed the name. Turned red by a host
    /// handed on where there is no resolver, or by a `tls/` name refused where there is one.
    #[test]
    fn a_name_no_dial_reaches_is_refused_before_the_resolver() {
        for text in [HOST, "tls/router.example:7447"] {
            assert_eq!(
                LinkPlan::new(text, false, false).target(),
                Err(DialRefused::NoResolver),
                "{text}"
            );
        }
        for reads_addresses in [false, cfg!(feature = "dial-address-reader")] {
            let name = named(&LinkPlan::new(
                "tls/router.example:7447",
                true,
                reads_addresses,
            ));
            assert_eq!((name.host(), name.port()), ("router.example", 7447));
        }
    }

    /// Under the `dial-address-reader` policy off, as in a build without it, an address over a
    /// network that resolves is its resolver's to read: the plan hands it on out of its brackets,
    /// and the address the resolver answers is the walk's one. Turned red by an address read by
    /// the reader of addresses over such a network (an `At` target).
    #[test]
    fn an_address_without_its_reader_is_the_resolvers_to_read() {
        let found = SocketAddr::from(([0u16, 0, 0, 0, 0, 0, 0, 1], 7447));
        let plan = LinkPlan::new("tcp/[::1]:7447", true, false);
        let name = named(&plan);
        assert_eq!((name.host(), name.port()), ("::1", 7447));
        let mut walk = HostWalk::of(&name, |room| {
            room[0] = found;
            1
        });
        assert_eq!(walk.next_locator(), Some(tcp(found)));
        assert_eq!(walk.left(), 0, "the one address is begun");
    }

    /// Under the `dial-address-reader` policy on an address over a network that resolves is read
    /// by wz's reader into its target, with no resolver asked; a name is still the resolver's.
    /// Turned red by a plan that hands the address to the resolver whatever the policy.
    #[cfg(feature = "dial-address-reader")]
    #[test]
    fn an_address_under_the_reader_is_begun_without_the_resolver() {
        assert_eq!(
            LinkPlan::new("tcp/[::1]:7447", true, true).target(),
            Ok(DialTarget::At(tcp(SocketAddr::from((
                [0u16, 0, 0, 0, 0, 0, 0, 1],
                7447
            )))))
        );
        assert!(
            matches!(
                LinkPlan::new(HOST, true, true).target(),
                Ok(DialTarget::Named(_))
            ),
            "CONTROL: a name is resolved"
        );
    }
}
