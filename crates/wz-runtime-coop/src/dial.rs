// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one dial of an endpoint: its text read once, a host name resolved by the network's
//! resolver, and the walk over the host's addresses that passes from a refused address to the
//! next, at once or when the refusal comes later, answering one refusal
//! once none is left.
//!
//! Dialing is cold: it runs once per link, never per message. Its one body reads a [`LinkPlan`]
//! (the endpoint's text, as the open wrote it in the session's row, and whether the network
//! resolves names) and is generic over the stack's two calls alone: the stack begins a link at one
//! address as an address of the endpoint dialled (`SessionLinks::begin_initiator_for`, handed
//! the endpoint as a [`DialPeer`], so a secure channel checks the server by the host name written
//! and not by the address the name resolved to) and resolves a name (`SessionLinks::resolve`).
//! The faces take a dial's every step here where it lies in its face's row ([`Begun`],
//! [`DialOver`]): begun, asked, and passed on when the network refuses the address it is under way to
//! or its time there is spent, one body (`step`), every address begun by the one body of `walk_on`.

use core::net::{Ipv4Addr, SocketAddr, SocketAddrV4};

use crate::link_cells::CountKind;
use crate::locator_text::{dial_reader, DialReader, DialTarget, NamedHost, NamedLink};
use crate::session_drive::{BodyPlace, LinkProto, Locator, PendingDial, SessionLinks};
#[cfg(test)]
use crate::session_drive::{InCell, MadeHold, OpenedLink};
use crate::stream_link::DialPeer;
use wz_session_core::link::{LinkCause, LinkCauseKind};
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
/// when the network refuses the one it dials, at once or later (a connection
/// refused once under way, or not answered in its time); and those a port to listen on is bound at
/// in turn until one takes it. As zenoh-pico's open walks the resolver's answer
/// (`vendor/zenoh-pico/src/link/transport/tcp/tcp_posix.c` @ `it = it->ai_next`). None for an
/// address.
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
    // Out of line: a host's first address and each one after a refusal are read by this one body.
    #[inline(never)]
    pub(crate) fn next_locator(&mut self) -> Option<Locator> {
        if self.next >= self.count {
            return None;
        }
        let at = *self.addresses.get(usize::from(self.next))?;
        self.next = self.next.wrapping_add(1);
        Some(self.link.locator(at))
    }

    /// Have `resolve` write a host's addresses in the walk's room, each opened as a `link`, and pass
    /// to the first of them: a dial's host and a listener's (`TransportState::listen_row`) are
    /// resolved and walked by this one.
    #[inline(always)]
    pub(crate) fn begin(
        &mut self,
        link: NamedLink,
        resolve: impl FnOnce(&mut [SocketAddr]) -> usize,
    ) -> Option<Locator> {
        self.link = link;
        let found = resolve(&mut self.addresses);
        self.resolved(found);
        self.next_locator()
    }

    /// The resolver wrote `count` addresses at the front of the walk's room: those past the room
    /// are not kept, and the dial walks them from the first.
    fn resolved(&mut self, count: usize) {
        self.count = u8::try_from(count.min(HOST_ADDRESSES)).unwrap_or(0);
        self.next = 0;
    }
}

/// A dial as its holder keeps it, begun and passed on where it lies: the stack's dial of the
/// address it is under way to, and the addresses of its host it passes to when that one is
/// refused once under way. Room is made for it before it is begun, so neither part is moved once
/// it is written.
pub struct Begun<D> {
    /// The stack's dial, under way; none before the dial is begun, and for one whose link the
    /// stack made in the call that began it.
    pub(crate) pending: Option<D>,
    /// The addresses left after it.
    pub(crate) walk: HostWalk,
}

impl<D> Default for Begun<D> {
    /// The room of a dial not begun yet.
    fn default() -> Self {
        Self {
            pending: None,
            walk: HostWalk::NONE,
        }
    }
}

impl<D> Begun<D> {
    /// The dial of an address, with none to pass to.
    pub fn alone(pending: D) -> Self {
        Self {
            pending: Some(pending),
            walk: HostWalk::NONE,
        }
    }
}

/// Take a step of the dial in `begun`, of the endpoint `peer` answers, over `links`: with a stack
/// named by `begin`, begin it at its first address over that stack and ask it nothing; with none, ask
/// the network whether it answered the address under way. The link made, in the call or since,
/// written in `place`; the refusal; or `None` while an address is under way. It is asked here, in its
/// holder's own body: what an ask reads is the dial's place alone, and the endpoint is read only
/// where an address is begun ([`walk_on`]). `late` answers whether the address under way is out of
/// its time, to be given up for the host's next. The caller names the endpoint in the refusal it
/// makes of one.
#[inline(always)]
pub(crate) fn step<'a, N: CountKind, L: SessionLinks<N>>(
    peer: impl Fn() -> DialPeer<'a>,
    links: &L,
    begun: &mut Begun<L::Dial>,
    begin: Option<DialOver>,
    late: impl Fn() -> bool,
    place: &mut dyn BodyPlace<L::Body>,
) -> Option<Result<(), Refusal>> {
    step_over(
        begin,
        late,
        |dial, place| dial.poll_in(place),
        |begun, walk, place| walk_on::<N, L>(peer(), links, begun, walk, place),
        begun,
        place,
    )
}

/// Begin the dial of `peer`'s endpoint over `links` in `begun`, over the stack `over` names, asking
/// it nothing ([`step`]).
#[cfg(test)]
pub(crate) fn begin<N: CountKind, L: SessionLinks<N>>(
    peer: DialPeer<'_>,
    links: &L,
    begun: &mut Begun<L::Dial>,
    over: DialOver,
    place: &mut dyn BodyPlace<L::Body>,
) -> Result<(), Refusal> {
    step::<N, L>(|| peer, links, begun, Some(over), || false, place).unwrap_or(Ok(()))
}

/// Begin the next address of the dial in `begun`, of `peer`'s endpoint over `links`, as `walk` says
/// ([`walk_addresses`]). The one body that begins an address of any dial, by the stack's calls. Each
/// address is begun as an address of `peer`, the endpoint and the row of the session's that holds it,
/// so the stack makes the link of that endpoint's material.
#[cold]
#[inline(never)]
fn walk_on<N: CountKind, L: SessionLinks<N>>(
    peer: DialPeer<'_>,
    links: &L,
    begun: &mut Begun<L::Dial>,
    walk: Walk,
    place: &mut dyn BodyPlace<L::Body>,
) -> Result<(), Refusal> {
    walk_addresses(
        walk,
        |over| links.dial_plan(peer, over),
        |over, name, room| over.resolve::<N, L>(links, name, room),
        |over, dial, to, place| links.begin_initiator_as(dial, to, peer, over, place),
        begun,
        place,
    )
}

/// The stack of a session's links its dial of one endpoint is begun on: the one the endpoint's
/// link is stated to ride (`link-settings`), and the links' own choice in a build without
/// statements.
#[derive(Debug, Clone, Copy, Default)]
pub struct DialOver {
    /// The stack stated.
    #[cfg(feature = "link-settings")]
    pub carrier: wz_session_core::link_settings::LinkCarrier,
}

impl DialOver {
    /// Have the stack of `links` this names resolve `name` in `room`: how many addresses it wrote.
    // Always inlined: it is the call of the stack's own.
    #[inline(always)]
    fn resolve<N: CountKind, L: SessionLinks<N>>(
        self,
        links: &L,
        name: &NamedHost<'_>,
        room: &mut [SocketAddr],
    ) -> usize {
        #[cfg(feature = "link-settings")]
        {
            links.resolve_on(self.carrier, name, room)
        }
        #[cfg(not(feature = "link-settings"))]
        {
            links.resolve(name, room)
        }
    }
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

/// What a dial begins next ([`walk_addresses`]).
#[derive(Clone, Copy)]
enum Walk {
    /// Its first address, over the stack named: the endpoint is read.
    First(DialOver),
    /// The address after the one refused so, or out of its time.
    Past(LinkOpenError),
}

/// The step of the dial in `begun`, its holder's room for it: begun at its first address over the stack
/// `begin` names, and otherwise asked (`poll`), passing to the next address of its host where the one
/// it is at is refused, or `late` with another left, which is asked only then. Either address is begun
/// by `walk`, and asked at the next step. `None` for a dial left under way, and for an ask of no
/// dial. Over the calls rather than a stack, so its turns are held by tests that need no stack.
// Always inlined: a dial under way is asked at every read of its face until it answers, and a body
// of its own costs each ask more than the ask.
#[inline(always)]
fn step_over<D, P: ?Sized>(
    begin: Option<DialOver>,
    late: impl Fn() -> bool,
    poll: impl Fn(&mut D, &mut P) -> Option<Result<(), LinkOpenError>>,
    walk: impl Fn(&mut Begun<D>, Walk, &mut P) -> Result<(), Refusal>,
    begun: &mut Begun<D>,
    place: &mut P,
) -> Option<Result<(), Refusal>> {
    let to = match begin {
        Some(over) => Walk::First(over),
        None => Walk::Past(match poll(begun.pending.as_mut()?, place) {
            Some(Ok(())) => return Some(Ok(())),
            Some(Err(why)) => why,
            None if begun.walk.left() > 0 && late() => {
                LinkOpenError::Refused.told_by(|| LinkCause::new(LinkCauseKind::Timeout, 0))
            }
            None => return None,
        }),
    };
    let answer = walk(begun, to, place);
    (answer.is_err() || begun.pending.is_none()).then_some(answer)
}

/// Begin the next address of the dial in `begun` that `walk` names, over a stack's calls: the plan of
/// the endpoint (`plan`), the resolver's (`resolve`) and the begin of a link at one address in the
/// dial's place (`begin_at`), which leaves there the dial under way and none for a link made in the
/// call. An address refused at once passes to the next of its host. The endpoint's text is read once,
/// as the dial begins: an address it names has none to pass to, and a host it names is resolved and
/// walked. Refused with the endpoint's own refusal for a text no dial reaches, before any resolver is
/// asked, and the network's otherwise: the refusal of the last address tried, and
/// [`LinkOpenError::Refused`], told as a name with no address, for a host that resolves to no address, an answer a later dial may not
/// meet. Over the calls rather than a stack, so its walk is held by tests that need no stack.
// Always inlined: [`walk_on`] is its one caller in a build.
#[inline(always)]
fn walk_addresses<'a, D, P: ?Sized>(
    walk: Walk,
    plan: impl FnOnce(DialOver) -> LinkPlan<'a>,
    resolve: impl Fn(DialOver, &NamedHost<'_>, &mut [SocketAddr]) -> usize,
    begin_at: impl Fn(DialOver, &mut Option<D>, Locator, &mut P) -> Result<(), LinkOpenError>,
    begun: &mut Begun<D>,
    place: &mut P,
) -> Result<(), Refusal> {
    // An address passed to is begun on the stack of the dial refused before it, which lies in the
    // dial's place, so it names none.
    let (over, mut refused, mut to) = match walk {
        Walk::First(over) => {
            let plan = plan(over);
            let to = match (plan.read)(plan.endpoint) {
                Ok(DialTarget::At(to)) => Some(to),
                Ok(DialTarget::Named(name)) => {
                    let link = name.link();
                    begun.walk.begin(link, |found| resolve(over, &name, found))
                }
                Err(why) => return Err(Refusal::Locator(why)),
            };
            let nowhere =
                LinkOpenError::Refused.told_by(|| LinkCause::new(LinkCauseKind::NameNotFound, 0));
            (over, nowhere, to)
        }
        Walk::Past(why) => (DialOver::default(), why, begun.walk.next_locator()),
    };
    while let Some(at) = to {
        match begin_at(over, &mut begun.pending, at, place) {
            Ok(()) => return Ok(()),
            Err(why) => refused = why,
        }
        to = begun.walk.next_locator();
    }
    Err(Refusal::Link(refused))
}

/// A dial begun over `links` by a holder that keeps each link in a cell of its own: the dial, and
/// the link made in the call, held in a cell of `links`' ([`SessionLinks::link_cells`]).
#[cfg(test)]
#[allow(clippy::type_complexity)]
pub(crate) fn begin_held<N: CountKind, L: SessionLinks<N>>(
    peer: DialPeer<'_>,
    links: &L,
) -> Result<(Option<OpenedLink<L::Pump, N>>, Begun<L::Dial>), Refusal> {
    let mut begun = Begun::default();
    let (made, answer) = MadeHold::<L::Body, N>::open(&mut InCell, &links.link_cells(), |place| {
        let answer = begin::<N, L>(peer, links, &mut begun, DialOver::default(), place);
        Ok((answer.is_ok() && begun.pending.is_none(), answer))
    })
    .map_err(Refusal::Link)?;
    answer.map(|()| (made, begun))
}

#[cfg(test)]
mod tests {
    extern crate std;

    use core::cell::RefCell;
    use core::net::SocketAddr;
    use std::string::String;
    use std::vec;
    use std::vec::Vec;

    use super::{step_over, walk_addresses, Walk};
    use super::{Begun, DialOver, LinkPlan, NamedHost, HOST_ADDRESSES};
    use crate::session_drive::{begin_in_place, KeepDial, LinkProto, Locator};
    use wz_session_core::link::{LinkCause, LinkCauseKind};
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
        let mut dial = Begun::default();
        let begun = walk_addresses(
            Walk::First(DialOver::default()),
            |_| *plan,
            |_, name, room| {
                asked
                    .hosts
                    .borrow_mut()
                    .push((name.host().into(), name.port()));
                for (place, address) in room.iter_mut().zip(found) {
                    *place = *address;
                }
                count
            },
            |_, dial, to, _| {
                let mut begun = asked.begun.borrow_mut();
                let says = says[begun.len().min(says.len() - 1)];
                begun.push(to);
                says.map(|()| *dial = Some(()))
            },
            &mut dial,
            &mut (),
        );
        (begun.map(|()| dial), asked)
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
        assert_eq!(begun.walk.left(), 0, "an address has none to pass to");
        assert!(begun.pending.is_some(), "under way");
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
            assert_eq!(begun.walk.left(), left);
            assert!(begun.pending.is_some(), "under way");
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
        let nameless =
            LinkOpenError::Refused.told_by(|| LinkCause::new(LinkCauseKind::NameNotFound, 0));
        assert_eq!(begun.err(), Some(Refusal::Link(nameless)));
        assert!(asked.begun.borrow().is_empty());
    }

    /// A dial begun over a refused one takes its place: the next one under way there, none where
    /// the link was made in the call, and the refused one as it was where the begin is refused.
    /// Turned red by a refused dial left beside a link made at once, which would be asked for a
    /// second one, or by a place emptied before the begin answered.
    #[test]
    fn a_dial_begun_in_place_of_a_refused_one_leaves_what_the_begin_answered() {
        for (said, begun, left) in [
            (Some(2), Ok(()), Some(2)),
            (None, Ok(()), None),
            (None, Err(LinkOpenError::Exhausted), Some(1)),
        ] {
            let mut dial = Some(1);
            let answer = begin_in_place(&mut dial, |room| {
                if let Some(next) = said {
                    room.keep(next);
                }
                begun
            });
            assert_eq!((answer, dial), (begun, left));
        }
    }

    /// What a network says of each address of a host: how its begin answers, whether it leaves a
    /// dial under way, and what that dial answers each time it is asked.
    struct Says {
        begins: Result<bool, LinkOpenError>,
        answers: Option<Result<(), LinkOpenError>>,
    }

    /// What a test does to a dial ([`stepped`]).
    enum Turn {
        /// Its first address is begun.
        Begin,
        /// It is asked, its address out of its time where the turn says so.
        Ask { late: bool },
    }

    /// The step `turn` of `begun`, a dial of [`HOST`] whose addresses answer as `says`, each
    /// found by its row: what the step came to, `None` for a dial left under way, the rows begun
    /// and the rows asked, in their order.
    #[allow(clippy::type_complexity)]
    fn stepped(
        begun: &mut Begun<usize>,
        turn: Turn,
        says: &[Says],
    ) -> (Option<Result<(), Refusal>>, Vec<usize>, Vec<usize>) {
        let (begins, asks) = (RefCell::new(Vec::new()), RefCell::new(Vec::new()));
        let row_of = |to: Locator| {
            addresses()
                .iter()
                .position(|at| tcp(*at) == to)
                .expect("an address the resolver answered")
        };
        let resolve = |_, _: &NamedHost<'_>, room: &mut [SocketAddr]| {
            for (place, address) in room.iter_mut().zip(addresses()) {
                *place = address;
            }
            says.len()
        };
        let begin_at = |_, dial: &mut Option<usize>, to, _: &mut ()| {
            let row = row_of(to);
            begins.borrow_mut().push(row);
            says[row].begins.map(|waits| *dial = waits.then_some(row))
        };
        let plan = |_| LinkPlan::new(HOST, true, false);
        let (begin, late) = match turn {
            Turn::Begin => (Some(DialOver::default()), false),
            Turn::Ask { late } => (None, late),
        };
        let answer = step_over(
            begin,
            || late,
            |row, _| {
                asks.borrow_mut().push(*row);
                says[*row].answers
            },
            |begun, walk, place| walk_addresses(walk, plan, resolve, begin_at, begun, place),
            begun,
            &mut (),
        );
        (answer, begins.into_inner(), asks.into_inner())
    }

    /// A dial is begun with nothing asked of it, and its ask asks the address it is at once: a link
    /// that address made is the ask's answer, one the stack made in the call is asked nothing, and
    /// an address that refuses as it is asked passes to the next, which is begun and left for the
    /// next ask. Turned red by a step that asks a dial it begins, or an address it passed
    /// to (`step_over`).
    #[test]
    fn a_dial_is_begun_unasked_and_its_ask_asks_one_address() {
        let waits = |answers| Says {
            begins: Ok(true),
            answers,
        };
        let made_in_call = Says {
            begins: Ok(false),
            answers: None,
        };
        let refused = Some(Err(LinkOpenError::Refused));
        let made = Some(Ok(()));
        for (says, came, answer, begun_rows, asked_rows, under_way) in [
            (
                [waits(made), waits(None)],
                None,
                made,
                &[][..],
                &[0][..],
                Some(0),
            ),
            (
                [made_in_call, waits(None)],
                Some(Ok(())),
                None,
                &[],
                &[],
                None,
            ),
            (
                [waits(refused), waits(refused)],
                None,
                None,
                &[1],
                &[0],
                Some(1),
            ),
            ([waits(None), waits(None)], None, None, &[], &[0], Some(0)),
        ] {
            let mut begun = Begun::default();
            assert_eq!(
                stepped(&mut begun, Turn::Begin, &says),
                (came, vec![0], vec![])
            );
            let (asked, begins, asks) = stepped(&mut begun, Turn::Ask { late: false }, &says);
            assert_eq!(asked, answer.map(|made| made.map_err(Refusal::Link)));
            assert_eq!((&begins[..], &asks[..]), (begun_rows, asked_rows));
            assert_eq!(begun.pending, under_way);
        }
    }

    /// A dial under way passes to its host's next address once the network refuses the one it is
    /// at or that one's time is spent, and an address out of time with none left stays asked: its
    /// time is the dial's own. A dial never begun is asked nothing. Turned red by a late address
    /// kept while another is left, by the last one given up here, or by an ask that begins one.
    #[test]
    fn a_dial_under_way_passes_on_when_it_is_refused_or_late() {
        let silent = || Says {
            begins: Ok(true),
            answers: None,
        };
        let refuses = || Says {
            begins: Ok(true),
            answers: Some(Err(LinkOpenError::Exhausted)),
        };
        let ask = |late| Turn::Ask { late };
        let mut begun = Begun::default();
        let says = [silent(), silent()];
        assert_eq!(
            stepped(&mut begun, ask(true), &says),
            (None, vec![], vec![])
        );
        assert_eq!(
            stepped(&mut begun, Turn::Begin, &says),
            (None, vec![0], vec![])
        );
        assert_eq!(
            stepped(&mut begun, ask(false), &says),
            (None, vec![], vec![0])
        );
        assert_eq!(
            stepped(&mut begun, ask(true), &says),
            (None, vec![1], vec![0])
        );
        assert_eq!(
            stepped(&mut begun, ask(true), &says),
            (None, vec![], vec![1])
        );
        assert_eq!(begun.pending, Some(1), "the last address stays under way");

        let mut begun = Begun::default();
        let says = [refuses(), refuses()];
        assert_eq!(
            stepped(&mut begun, Turn::Begin, &says),
            (None, vec![0], vec![])
        );
        assert_eq!(
            stepped(&mut begun, ask(false), &says),
            (None, vec![1], vec![0])
        );
        assert_eq!(
            stepped(&mut begun, ask(false), &says),
            (
                Some(Err(Refusal::Link(LinkOpenError::Exhausted))),
                vec![],
                vec![1]
            )
        );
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
        assert_eq!(begun.walk.left(), 0, "the one address is begun");
        assert!(begun.pending.is_some(), "under way");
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
