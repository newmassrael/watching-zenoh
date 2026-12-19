// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one dial of an endpoint: its text read once, a host name resolved by the network's
//! resolver, and the walk over the host's addresses that passes from a refused address to the
//! next, at once or, with `dial-in-flight`, when the refusal comes later, answering one refusal
//! once none is left.
//!
//! Dialing is cold: it runs once per link, never per message. Its one body reads a [`LinkPlan`]
//! (the endpoint's text, as the open wrote it in the session's row, and whether the network
//! resolves names) and is generic over the stack's two calls alone: the stack begins a link at one
//! address as an address of the endpoint dialled (`SessionLinks::begin_initiator_for`, handed
//! the endpoint as a [`DialPeer`], so a secure channel checks the server by the host name written
//! and not by the address the name resolved to) and resolves a name (`SessionLinks::resolve`).
//! The faces begin a dial here (`LinkSupervisor::begin_dial`), hold the [`Begun`] dial and, with
//! `dial-in-flight`, pass it on with `HostWalk::pass_on` when the network refuses the address it
//! is under way to, by the same walk. Without it a begun dial keeps no address to pass to: the IP
//! stack's dial is answered in the call that begins it, so the walk of `begin` meets each refusal
//! of it, as zenoh-pico's open walks the resolver's answer inside its one call, and a dial another
//! stack answers later is refused by the refusal it answers.

use core::net::{Ipv4Addr, SocketAddr, SocketAddrV4};

use crate::link_cells::CountKind;
use crate::link_cells::OneTask;
use crate::locator_text::{dial_reader, DialReader, DialTarget, NamedHost, NamedLink};
use crate::session_drive::{BodyPlace, DialBegun, LinkProto, Locator, MadeHold, SessionLinks};
#[cfg(test)]
use crate::session_drive::{InCell, OpenedLink};
use crate::stream_link::DialPeer;
use wz_session_core::transport_refusal::LinkOpenError;
use wz_session_core::transport_refusal::Refusal;

/// How many of the addresses a host name resolves to a dial of it tries, one at a time, in the
/// order the resolver answered them (RFC 6724's, as `getaddrinfo` sorts them). Fixed, so a face
/// holds its dial's addresses in the room the session reserved for the face and the resolver's
/// own list is let go of as soon as it is read.
pub const HOST_ADDRESSES: usize = 4;

/// What a place for a resolved address holds until one is written there; never dialled.
pub(crate) const UNRESOLVED: SocketAddr =
    SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0));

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

    /// The resolver wrote `count` addresses at the front of the walk's room: those past the room
    /// are not kept, and the dial walks them from the first.
    fn resolved(&mut self, count: usize) {
        self.count = u8::try_from(count.min(HOST_ADDRESSES)).unwrap_or(0);
        self.next = 0;
    }

    /// Begin a link by `begin_at` at each address left in turn, until one is not refused at once:
    /// what it began, or the refusal of the last address tried, which is `refused` when none is
    /// left to try. The one walk over a host's addresses, of a dial that begins and of one passed
    /// on once under way, over the call that begins a link rather than a stack, so a build that
    /// has both holds it once.
    #[cfg_attr(feature = "dial-in-flight", inline(never))]
    fn begin_next<D>(
        &mut self,
        refused: LinkOpenError,
        begin_at: &mut dyn FnMut(Locator) -> Result<D, LinkOpenError>,
    ) -> Result<D, LinkOpenError> {
        let mut last = refused;
        while let Some(to) = self.next_locator() {
            match begin_at(to) {
                Ok(begun) => return Ok(begun),
                Err(why) => last = why,
            }
        }
        Err(last)
    }

    /// Begin a dial over `links` of the next address the network begins, as an address of `peer`,
    /// the endpoint the dial reaches, on the stack that began `earlier`, the dial refused
    /// (`SessionLinks::begin_initiator_as`): the link made at once in `place`, the dial left
    /// under way, or the refusal of the last address tried, which is `refused` when none is left
    /// to try.
    #[cfg(feature = "dial-in-flight")]
    pub(crate) fn pass_on<N: CountKind, L: SessionLinks<N>>(
        &mut self,
        links: &L,
        earlier: &L::Dial,
        refused: LinkOpenError,
        peer: DialPeer<'_>,
        place: &mut dyn BodyPlace<L::Body>,
    ) -> Result<DialBegun<L::Dial>, LinkOpenError> {
        self.begin_next(refused, &mut |to| {
            links.begin_initiator_as(earlier, to, peer, &mut *place)
        })
    }
}

/// A dial begun: the stack's dial (as `begin` answers it, its link made at once or the dial
/// under way, [`DialBegun`]), and, with `dial-in-flight`, the addresses of its host it passes to
/// when that one is refused once under way.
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

    /// The same dial, its stack's dial held as `side` makes it, the addresses left kept.
    pub fn map<E>(self, side: impl FnOnce(D) -> E) -> Begun<E> {
        Begun {
            pending: side(self.pending),
            #[cfg(feature = "dial-in-flight")]
            walk: self.walk,
        }
    }
}

/// Begin a dial of `peer`'s endpoint over `links`, which the network answers later: of the
/// address it names, or of the first address of the host it names that the network begins, the
/// rest kept for the dial to pass to with `dial-in-flight`. Each address is begun as an address
/// of `peer`, the endpoint and the row of the session's that holds it, so the stack makes the link
/// of that endpoint's material, a link made at once written in `place`. Refused with why
/// ([`begin_planned`]): the caller names the endpoint in the refusal it makes of it.
// The place is handed on as it is and not through the out-of-line body's closures, which would hide
// which place it is from every body below: the dial's one body is inlined here and this is the
// call.
#[cold]
#[inline(never)]
pub(crate) fn begin<N: CountKind, L: SessionLinks<N>>(
    peer: DialPeer<'_>,
    links: &L,
    place: &mut dyn BodyPlace<L::Body>,
) -> Result<Begun<DialBegun<L::Dial>>, Refusal> {
    begin_planned(
        &plan_over::<N, L>(peer, links),
        |name, room| links.resolve(name, room),
        |to| links.begin_initiator_for(to, peer, &mut *place),
    )
}

/// The plan of a dial of `peer`'s endpoint over `links`: how its text is read, by whether their
/// network resolves names and whether the session reads the addresses itself.
pub(crate) fn plan_over<'a, N: CountKind, L: SessionLinks<N>>(
    peer: DialPeer<'a>,
    links: &L,
) -> LinkPlan<'a> {
    #[cfg(feature = "dial-address-reader")]
    let reads_addresses = links.reads_dial_addresses();
    // A build without the reader holds the policy off alone.
    #[cfg(not(feature = "dial-address-reader"))]
    let reads_addresses = false;
    LinkPlan::new(peer.endpoint(), links.resolves(), reads_addresses)
}

/// The dial of `plan` over a stack's two calls, the resolver's (`resolve`) and the begin of a link
/// at one address (`begin_at`): the endpoint's text is read once, an address it names is begun with
/// none to pass to, and a host it names is resolved and walked ([`HostWalk::begin_next`]). Refused
/// with the endpoint's own refusal for a text no dial reaches, before any resolver is asked, and
/// the network's otherwise: the refusal of the last address tried, and [`LinkOpenError::Refused`]
/// for a host that resolves to no address, an answer a later dial may not meet. Over the calls
/// rather than a stack, so links that choose between two stacks read and walk by one copy of it
/// (`crate::either_links`).
#[inline(always)]
pub(crate) fn begin_planned<D>(
    plan: &LinkPlan<'_>,
    resolve: impl Fn(&NamedHost<'_>, &mut [SocketAddr]) -> usize,
    mut begin_at: impl FnMut(Locator) -> Result<D, LinkOpenError>,
) -> Result<Begun<D>, Refusal> {
    let mut walk = HostWalk::NONE;
    let begun = match (plan.read)(plan.endpoint).map_err(Refusal::Locator)? {
        DialTarget::At(to) => begin_at(to),
        DialTarget::Named(name) => {
            walk.link = name.link();
            let found = resolve(&name, &mut walk.addresses);
            walk.resolved(found);
            walk.begin_next(LinkOpenError::Refused, &mut begin_at)
        }
    };
    Ok(Begun {
        pending: begun.map_err(Refusal::Link)?,
        #[cfg(feature = "dial-in-flight")]
        walk,
    })
}

/// What a dial begun into a holder's place starts as ([`begin_in`]): the link the stack made in
/// the call that began it, owned as the holder owns a link written in its place
/// ([`MadeHold::Made`]), or the stack's dial under way.
pub enum DialStart<D, M> {
    /// The link, made at once.
    Made(M),
    /// The dial, under way.
    UnderWay(D),
}

/// A dial begun over the links `L` into a holder's place whose made link is owned by `M`
/// ([`begin_in`]), with the addresses of its host it passes to.
pub type BegunDial<L, M, N = OneTask> = Begun<DialStart<<L as SessionLinks<N>>::Dial, M>>;

/// A dial begun over the links `L` by a holder that keeps each link in a cell of its own
/// ([`begin_held`]).
#[cfg(test)]
pub(crate) type HeldBegun<L, N> = BegunDial<L, OpenedLink<<L as SessionLinks<N>>::Pump, N>, N>;

/// [`begin`] for a holder that keeps each link in a cell of its own: a link made in the call is
/// held in a cell of `links`' ([`SessionLinks::link_cells`]), claimed when the stack asks for its
/// place.
#[cfg(test)]
pub(crate) fn begin_held<N: CountKind, L: SessionLinks<N>>(
    peer: DialPeer<'_>,
    links: &L,
) -> Result<HeldBegun<L, N>, Refusal> {
    begin_in::<N, L, _>(peer, links, &mut InCell)
}

/// [`begin`] into the place `hold` hands: a link made in the call is written there and owned as
/// the holder owns it, the place asked for only once the stack has its link to write.
pub(crate) fn begin_in<N: CountKind, L: SessionLinks<N>, H: MadeHold<L::Body, N>>(
    peer: DialPeer<'_>,
    links: &L,
    hold: &mut H,
) -> Result<BegunDial<L, H::Made, N>, Refusal> {
    held::<N, L, H>(links, hold, |place| begin::<N, L>(peer, links, place))
}

/// The dial `begin` begins in the place `hold` hands, a cell of `links`' for a holder that keeps
/// each link in one: a link made in the call is held there, and a holder with no place left
/// refuses the dial as the memory does. Out of line: every dial a holder begins, over any stack
/// it rides, is held by this one body.
#[inline(never)]
pub(crate) fn held<N: CountKind, L: SessionLinks<N>, H: MadeHold<L::Body, N>>(
    links: &L,
    hold: &mut H,
    begin: impl FnOnce(&mut dyn BodyPlace<L::Body>) -> Result<Begun<DialBegun<L::Dial>>, Refusal>,
) -> Result<BegunDial<L, H::Made, N>, Refusal> {
    let (made, begun) = hold
        .open(&links.link_cells(), |place| {
            let begun = begin(place);
            let made = matches!(
                begun,
                Ok(Begun {
                    pending: DialBegun::Made,
                    ..
                })
            );
            Ok((made, begun))
        })
        .map_err(Refusal::Link)?;
    let begun = begun?;
    let pending = match (begun.pending, made) {
        (DialBegun::Pending(dial), _) => DialStart::UnderWay(dial),
        (DialBegun::Made, Some(made)) => DialStart::Made(made),
        // A stack that answers a link made wrote it in the place it asked for.
        (DialBegun::Made, None) => return Err(Refusal::Link(LinkOpenError::Exhausted)),
    };
    Ok(Begun {
        pending,
        #[cfg(feature = "dial-in-flight")]
        walk: begun.walk,
    })
}

#[cfg(test)]
mod tests {
    extern crate std;

    use core::cell::RefCell;
    use core::net::SocketAddr;
    use std::string::String;
    use std::vec::Vec;

    use super::{begin_planned, Begun, LinkPlan, HOST_ADDRESSES};
    use crate::session_drive::{LinkProto, Locator};
    use wz_session_core::transport_refusal::DialRefused;
    use wz_session_core::transport_refusal::LinkOpenError;
    use wz_session_core::transport_refusal::Refusal;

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

    /// What a network was asked by one dial: the hosts it resolved, and the addresses it was asked
    /// to begin a link at.
    #[derive(Default)]
    struct Asked {
        hosts: RefCell<Vec<(String, u16)>>,
        begun: RefCell<Vec<Locator>>,
    }

    /// The dial of `plan` over a network whose resolver answers `found` and tells `count`
    /// addresses, and which answers each link it is asked to begin with the next of `says`, the
    /// last again past them.
    fn dialled(
        plan: &LinkPlan<'_>,
        found: &[SocketAddr],
        count: usize,
        says: &[Result<(), LinkOpenError>],
    ) -> (Result<Begun<()>, Refusal>, Asked) {
        let asked = Asked::default();
        let begun = begin_planned(
            plan,
            |name, room| {
                asked
                    .hosts
                    .borrow_mut()
                    .push((name.host().into(), name.port()));
                for (place, address) in room.iter_mut().zip(found) {
                    *place = *address;
                }
                count
            },
            |to| {
                let mut begun = asked.begun.borrow_mut();
                let says = says[begun.len().min(says.len() - 1)];
                begun.push(to);
                says
            },
        );
        (begun, asked)
    }

    /// An address is begun at once, with no resolver asked and no address to pass to; its refusal
    /// is the dial's. Read over a network without a resolver, whose dial reads an address with or
    /// without `dial-address-reader`. Turned red by an address read as a name, or a refusal of
    /// the address that asks for another one.
    #[test]
    fn an_address_is_begun_at_once_and_its_refusal_is_the_dials() {
        let plan = LinkPlan::new("tcp/127.0.0.1:7447", false, false);
        let at = tcp(SocketAddr::from(([127, 0, 0, 1], 7447)));
        let (begun, asked) = dialled(&plan, &[], 0, &[Ok(())]);
        let Ok(begun) = begun else {
            panic!("the address is begun");
        };
        #[cfg(feature = "dial-in-flight")]
        assert_eq!(begun.walk.left(), 0, "an address has none to pass to");
        let () = begun.pending;
        assert_eq!(*asked.begun.borrow(), [at]);
        let (begun, asked) = dialled(&plan, &[], 0, &[Err(LinkOpenError::Unsupported)]);
        assert_eq!(begun.err(), Some(Refusal::Link(LinkOpenError::Unsupported)));
        assert_eq!(*asked.begun.borrow(), [at], "asked once");
        assert!(asked.hosts.borrow().is_empty(), "no resolver is asked");
    }

    /// A host whose first address the network refuses is dialled at its second, in the order the
    /// resolver answered, and one begun at the first keeps the second to pass to; the refusal of
    /// the last address tried is the dial's. Turned red when the walk stops at the first refusal,
    /// dials out of order, or answers an earlier refusal.
    #[test]
    fn an_endpoint_whose_first_address_refuses_dials_the_second() {
        let plan = LinkPlan::new(HOST, true, false);
        let [v6, v4] = addresses();
        for (says, tried, left) in [
            (&[Ok(())][..], &[tcp(v6)][..], 1),
            (
                &[Err(LinkOpenError::Refused), Ok(())],
                &[tcp(v6), tcp(v4)],
                0,
            ),
        ] {
            let (begun, asked) = dialled(&plan, &[v6, v4], 2, says);
            let Ok(begun) = begun else {
                panic!("an address is begun");
            };
            #[cfg(feature = "dial-in-flight")]
            assert_eq!(begun.walk.left(), left);
            #[cfg(not(feature = "dial-in-flight"))]
            let _ = left;
            let () = begun.pending;
            assert_eq!(*asked.begun.borrow(), tried);
            assert_eq!(*asked.hosts.borrow(), [("router.example".into(), 7447)]);
        }
        let says = [Err(LinkOpenError::Refused), Err(LinkOpenError::Exhausted)];
        let (begun, asked) = dialled(&plan, &[v6, v4], 2, &says);
        assert_eq!(begun.err(), Some(Refusal::Link(LinkOpenError::Exhausted)));
        assert_eq!(*asked.begun.borrow(), [tcp(v6), tcp(v4)]);
    }

    /// A host that resolves to no address is refused as a link the other end did not take, which
    /// a later dial may find. Turned red by a refusal for good, or a dial begun at a place no
    /// address was written in.
    #[test]
    fn a_host_of_no_address_is_refused_as_not_taken() {
        let plan = LinkPlan::new(HOST, true, false);
        let (begun, asked) = dialled(&plan, &[], 0, &[Ok(())]);
        assert_eq!(begun.err(), Some(Refusal::Link(LinkOpenError::Refused)));
        assert!(asked.begun.borrow().is_empty());
    }

    /// The resolver's addresses past the room are not kept. Turned red by a count past the room,
    /// which would walk addresses never written.
    #[test]
    fn addresses_past_the_room_are_not_kept() {
        let plan = LinkPlan::new(HOST, true, false);
        let found = [addresses()[0]; HOST_ADDRESSES];
        let refused = [Err(LinkOpenError::Refused)];
        let (begun, asked) = dialled(&plan, &found, HOST_ADDRESSES + 3, &refused);
        assert_eq!(begun.err(), Some(Refusal::Link(LinkOpenError::Refused)));
        assert_eq!(asked.begun.borrow().len(), HOST_ADDRESSES);
    }

    /// A name is refused before any resolver is asked, where no dial of it reaches the host
    /// written: on a platform without a resolver, whatever the link, a `tls/` one too. Over a
    /// network that resolves, a `tls/` name is resolved as a `tcp/` one is, with the reader of
    /// addresses and without it, its channel being handed the name. Turned red by a resolve asked
    /// where there is no resolver, or by a `tls/` name refused where there is one.
    #[test]
    fn a_name_no_dial_reaches_is_refused_before_the_resolver() {
        for text in [HOST, "tls/router.example:7447"] {
            let (begun, asked) = dialled(&LinkPlan::new(text, false, false), &[], 0, &[Ok(())]);
            assert_eq!(
                begun.err(),
                Some(Refusal::Locator(DialRefused::NoResolver)),
                "{text}"
            );
            assert!(asked.hosts.borrow().is_empty(), "{text}");
        }
        for reads_addresses in [false, cfg!(feature = "dial-address-reader")] {
            let plan = LinkPlan::new("tls/router.example:7447", true, reads_addresses);
            let (begun, asked) = dialled(&plan, &addresses(), 1, &[Ok(())]);
            assert!(begun.is_ok(), "a tls/ name is resolved");
            assert_eq!(*asked.hosts.borrow(), [("router.example".into(), 7447)]);
            assert_eq!(
                *asked.begun.borrow(),
                [Locator::ip(LinkProto::Tls, addresses()[0])]
            );
        }
    }

    /// Under the `dial-address-reader` policy off, as in a build without it, an address over a
    /// network that resolves is its resolver's to read: it is asked for it, out of its brackets,
    /// and the address the resolver answers is begun, with none left to pass to. Turned red by an
    /// address read by the reader of addresses over such a network (a link begun with no host
    /// asked for).
    #[test]
    fn an_address_without_its_reader_is_the_resolvers_to_read() {
        let found = SocketAddr::from(([0u16, 0, 0, 0, 0, 0, 0, 1], 7447));
        let plan = LinkPlan::new("tcp/[::1]:7447", true, false);
        let (begun, asked) = dialled(&plan, &[found], 1, &[Ok(())]);
        let Ok(begun) = begun else {
            panic!("the address the resolver answers is begun");
        };
        #[cfg(feature = "dial-in-flight")]
        assert_eq!(begun.walk.left(), 0, "the one address is begun");
        let () = begun.pending;
        assert_eq!(*asked.hosts.borrow(), [("::1".into(), 7447)]);
        assert_eq!(*asked.begun.borrow(), [tcp(found)]);
    }

    /// Under the `dial-address-reader` policy on an address over a network that resolves is read
    /// by wz's reader and begun at once, with no resolver asked; a name is still the resolver's.
    /// Turned red by a plan that hands the address to the resolver whatever the policy.
    #[cfg(feature = "dial-address-reader")]
    #[test]
    fn an_address_under_the_reader_is_begun_without_the_resolver() {
        let at = SocketAddr::from(([0u16, 0, 0, 0, 0, 0, 0, 1], 7447));
        let plan = LinkPlan::new("tcp/[::1]:7447", true, true);
        let (begun, asked) = dialled(&plan, &[], 0, &[Ok(())]);
        assert!(begun.is_ok(), "the address is begun");
        assert_eq!(*asked.begun.borrow(), [tcp(at)]);
        assert!(asked.hosts.borrow().is_empty(), "no resolver is asked");
        let (_, asked) = dialled(&LinkPlan::new(HOST, true, true), &[at], 1, &[Ok(())]);
        assert_eq!(asked.hosts.borrow().len(), 1, "CONTROL: a name is resolved");
    }
}
