// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The lower tester's system adapter on a live run: the SUT's side of the mapped ports
//! (docs/SCE_TEST_PROFILE.md section 12.2 of SCE; docs/design/conformance-adapter-control.md).
//!
//! It holds three kinds of system port:
//!
//! - a test link, whose batches cross as the octets of their codec type;
//! - the channel of the test management protocol, whose messages cross the same way;
//! - the adapter control port of a test link, whose messages cross as values.
//!
//! The values of the adapter control port are records the SCE units of `conformance/suite/ac/`
//! declare, so the adapter is given the two functions that read and make them
//! ([`AdapterControl`]).
//!
//! The run asks for its inputs on its logical clock. When no input is held, [`LiveAdapter`]
//! waits for one for at most a tick and then answers with its clock's instant ([`Clock`], the
//! host's [`WallClock`](crate::clock::WallClock) or one the test system gives). So the run's
//! `NOW` never runs ahead of that clock, and a timer of the run expires no earlier than the time
//! it stands for, within a tick.
//!
//! What the adapter cannot carry out, or a link that fails, is no message of any port. Each such
//! event is a [`Fault`] in the adapter's faults ([`LiveAdapter::faults`]), which the executor
//! reads beside the test case's result.
//!
//! Nothing the adapter waits on outlasts a cancel of its run ([`Cancel`]): the wait for an input,
//! a dial, the gap of a split and a write the other end does not read each end at once. A
//! cancelled adapter hands no input and carries no send.

use std::cell::RefCell;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream};
use std::ops::RangeInclusive;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use sce_rust_runtime::test::{Crossing, Instant, Message, SystemAdapter};
use socket2::{Domain, Protocol, SockRef, Socket, Type};

use crate::cancel::{Cancel, Wake};
use crate::clock::{instant_of, Clock};
use crate::fault::{Ended, Fault, Faults, HostError, Opening, Unmade, Unopened, Unsent};
use crate::group_link::GroupLink;
use crate::pixit::{ComponentEnd, Group, TestLinkPixit};
use crate::stream_link::{
    Arrival, Closed, Framing, Heard, HeardBy, LinkEvent, Split, StreamLink, WriteRefused,
};
use crate::tap::{Crossed, Crossings, Direction, LinkTap, Tap, TapSpan};

/// How long a dial waits on the host before it looks at its clock and its cancel again.
const DIAL_STEP: Duration = Duration::from_millis(5);

/// What an adapter runs in: its clock, its tap, its cancel and the bounds of its waits.
#[derive(Clone)]
pub struct Environment {
    /// The clock the run is timed by.
    pub clock: Arc<dyn Clock>,
    /// What is told of the octets of every link and channel.
    pub tap: Option<Arc<dyn Tap>>,
    /// What cancels the run.
    pub cancel: Cancel,
    /// How long the adapter waits for an input, on the host's clock, before it answers the run
    /// with the clock's instant.
    pub tick: Duration,
    /// How long a dial may take, on `clock`.
    pub dial_within: Duration,
    /// The most octets the run is handed of one link ([`HeardBy::most`]).
    pub most: usize,
}

impl Environment {
    /// An environment on `clock` with no tap, a cancel of its own, and no bound of what the run is
    /// handed.
    pub fn on(clock: impl Clock + 'static, tick: Duration, dial_within: Duration) -> Self {
        Environment {
            clock: Arc::new(clock),
            tap: None,
            cancel: Cancel::default(),
            tick,
            dial_within,
            most: usize::MAX,
        }
    }

    /// The tap of a link on `port` over `interface`, if there is a tap.
    fn link_tap(&self, port: &str, interface: Option<&str>) -> Option<LinkTap> {
        self.tap.as_ref().map(|tap| LinkTap {
            tap: Arc::clone(tap),
            port: port.to_string(),
            interface: interface.map(str::to_string),
        })
    }

    /// A connection to `to`, from `from` if it is given.
    fn dial(&self, to: SocketAddr, from: Option<SocketAddr>) -> Result<TcpStream, Unmade> {
        let since = self.clock.elapsed();
        let undialled = |error: io::Error| Unmade::Undialled {
            to,
            from,
            error: HostError::from(error),
        };
        let socket = Socket::new(Domain::for_address(to), Type::STREAM, Some(Protocol::TCP))
            .map_err(undialled)?;
        if let Some(from) = from {
            socket.bind(&from.into()).map_err(undialled)?;
        }
        match socket.connect_timeout(&to.into(), DIAL_STEP) {
            Ok(()) => return Ok(socket.into()),
            // socket2 says its own time is over by a bare kind; a time-out of the host's has the
            // host's number, and the dial has failed.
            Err(error)
                if error.kind() == io::ErrorKind::TimedOut && error.raw_os_error().is_none() => {}
            Err(error) => return Err(undialled(error)),
        }
        let connected = || match socket.take_error()? {
            Some(error) => Err(error),
            None => Ok(socket.peer_addr().is_ok()),
        };
        match self.await_dial(since, connected) {
            Ok(()) => Ok(socket.into()),
            Err(Undone::Failed(error)) => Err(undialled(error)),
            Err(Undone::Unanswered) => Err(Unmade::Unanswered {
                to,
                within: self.dial_within,
            }),
            Err(Undone::Cancelled) => Err(Unmade::Cancelled { to }),
        }
    }

    /// Wait until `connected` says a dial begun at `since` is done.
    fn await_dial(
        &self,
        since: Duration,
        mut connected: impl FnMut() -> io::Result<bool>,
    ) -> Result<(), Undone> {
        loop {
            if connected().map_err(Undone::Failed)? {
                return Ok(());
            }
            if self.cancel.wait(DIAL_STEP) {
                return Err(Undone::Cancelled);
            }
            if self.clock.elapsed().saturating_sub(since) >= self.dial_within {
                return Err(Undone::Unanswered);
            }
        }
    }
}

/// Why a dial's wait ended with no connection.
#[derive(Debug)]
enum Undone {
    Failed(io::Error),
    Unanswered,
    Cancelled,
}

/// How the lower tester's end of a test link is made.
pub enum LinkEnd {
    /// The implementation dials this listener (`end = "accepts"` or `"accepts-narrow"` in
    /// `configurations.toml`).
    Accept(TcpListener),
    /// The lower tester dials the implementation at `to`, at the first send on the link
    /// (`end = "dials"`), from the source address `from` if one is given, which chooses the
    /// route.
    Dial {
        /// The implementation's address.
        to: SocketAddr,
        /// The lower tester's source address; none leaves the choice to the host.
        from: Option<SocketAddr>,
    },
    /// The lower tester is a member of this multicast group, from the moment the link is added
    /// (`end = "group"`). Nobody ends a group, so no `link-closed` comes of it, and a datagram
    /// is not split.
    Group(Group),
}

impl LinkEnd {
    /// The end of the test link a lower tester component that takes `end` makes, where `pixit`
    /// places it: a listener bound to the lower tester's locator, a dial of the implementation's
    /// locator from `pixit.source`, or the group on the lower tester's interface to it.
    ///
    /// Refused: the locator the end needs not stated or not read ([`TestLinkPixit::address`],
    /// [`TestLinkPixit::group`]), and a bind or a narrowing the host refuses.
    pub fn of_pixit(end: ComponentEnd, pixit: &TestLinkPixit) -> Result<LinkEnd, Unmade> {
        let unplaced = |error: io::Error| Unmade::Unplaced(error.to_string());
        match end {
            ComponentEnd::Accepts | ComponentEnd::AcceptsNarrow => {
                let at = pixit.address(end).map_err(unplaced)?;
                TcpListener::bind(at)
                    .and_then(|listener| {
                        if end == ComponentEnd::AcceptsNarrow {
                            narrow(&listener)?;
                        }
                        Ok(LinkEnd::Accept(listener))
                    })
                    .map_err(|error| Unmade::Unbound {
                        at,
                        error: HostError::from(error),
                    })
            }
            ComponentEnd::Dials => Ok(LinkEnd::Dial {
                to: pixit.address(end).map_err(unplaced)?,
                from: pixit.source,
            }),
            ComponentEnd::Group => pixit.group().map(LinkEnd::Group).map_err(unplaced),
        }
    }
}

/// Make the links `listener` accepts narrow: what the implementation writes and the lower tester does
/// not read soon fills them.
///
/// The host of the implementation takes from its writer some segments' worth before the lower
/// tester has room for them, so the segment is what bounds it. An accepted socket has the options of
/// its listener, and states them as the implementation dials.
fn narrow(listener: &TcpListener) -> io::Result<()> {
    /// The octets the lower tester's host is asked to hold.
    const HELD: usize = 4096;
    let socket = SockRef::from(listener);
    socket.set_recv_buffer_size(HELD)?;
    // A host of no such option only takes more to fill.
    #[cfg(unix)]
    {
        /// The segment every host takes (RFC 9293, 3.7.1).
        const SEGMENT: u32 = 536;
        socket.set_tcp_mss(SEGMENT)?;
    }
    Ok(())
}

/// What a component asks of its link on its adapter control port.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    /// A `split-next-write`.
    Split(Split),
    /// A `join-next-write`: how many messages after the next one leave in its write.
    Join(u8),
    /// A `hold-reads`: whether the link's reading is held from here on.
    Hold(bool),
    /// A `close-link`: the lower tester ends the link, with no message on it.
    Close,
}

/// The adapter control port of a test link, and the readers and makers of its values, which
/// the SCE units of `conformance/suite/ac/` declare.
#[derive(Clone)]
pub struct AdapterControl {
    /// The system port's name.
    pub port: String,
    /// The `link-closed` value of how the implementation ended the link.
    pub link_closed: fn(Closed) -> Message,
    /// What a message of the port asks for; none for one that asks nothing.
    pub asked_of: fn(&Message) -> Option<Asked>,
}

/// Where a port's connection is.
enum Connection {
    /// The implementation has not dialled yet: the thread that waits for it, which hands the link
    /// it made, and the address that wakes it.
    Accepting {
        link: Receiver<StreamLink>,
        waker: SocketAddr,
        thread: Option<JoinHandle<()>>,
    },
    /// The implementation is dialled at the first send.
    Dial {
        to: SocketAddr,
        from: Option<SocketAddr>,
    },
    /// The link is up.
    Up(Link),
    /// The implementation ended the link.
    Closed,
    /// The lower tester ended the link, as the run asked.
    Ended,
    /// The link could not be made, or brought a frame or more in all past its bound.
    Failed,
}

/// A link that is up.
enum Link {
    Stream(StreamLink),
    Group(GroupLink),
}

impl Link {
    fn write(
        &mut self,
        message: &[u8],
        split: Option<Split>,
    ) -> Result<RangeInclusive<u64>, WriteRefused> {
        match self {
            Link::Stream(link) => link.write(message, split),
            Link::Group(link) => link.write(message, split),
        }
    }
}

/// How the next send on a link leaves.
#[derive(Debug, Default, PartialEq, Eq)]
enum Next {
    /// As a write of its own.
    #[default]
    Whole,
    /// As the two writes of a split.
    Split(Split),
    /// Behind those `held`, in the one write they leave in once `more` came after it.
    Joined { held: Vec<Vec<u8>>, more: u8 },
}

impl Next {
    /// Whether messages were sent that no write carried yet.
    fn holds(&self) -> bool {
        matches!(self, Next::Joined { held, .. } if !held.is_empty())
    }
}

/// One system port of a link or of the TMP channel.
struct Slot {
    name: String,
    /// What the connection is, where it cannot be made.
    what: Opening,
    /// The implementation's interface the link runs over, a label for the tap.
    interface: Option<String>,
    /// The codec type of what arrives on it.
    inbound: String,
    connection: Connection,
    control: Option<AdapterControl>,
    /// How the next send on it leaves.
    next: Next,
}

/// The lower tester's system adapter on a live run.
pub struct LiveAdapter {
    environment: Environment,
    events: Sender<Heard>,
    arrivals: Receiver<Heard>,
    /// What the links saw and the run has not taken; behind a cell because the run asks for the
    /// next instant through a shared reference.
    held: RefCell<Vec<Arrival>>,
    /// The earliest instant an input not taken yet can have: past that of the last send, however
    /// little the clock moved between the two. The record of a run holds its inputs and its sends
    /// apart, each with its instant alone, and a replay that found an answer at the instant of what
    /// it answers would hand it to the run first.
    inputs_from: Instant,
    slots: Vec<Slot>,
    faults: Faults,
    crossings: Crossings,
    _heard_by_cancel: Wake,
}

impl LiveAdapter {
    /// An adapter of no port, in `environment`.
    pub fn new(environment: Environment) -> Self {
        let (events, arrivals) = mpsc::channel();
        let woken = events.clone();
        let heard_by_cancel = environment.cancel.on_cancel(move || {
            let _ = woken.send(Heard::Cancelled);
        });
        LiveAdapter {
            environment,
            events,
            arrivals,
            held: RefCell::new(Vec::new()),
            inputs_from: Instant::MIN,
            slots: Vec::new(),
            faults: Faults::default(),
            crossings: Crossings::default(),
            _heard_by_cancel: heard_by_cancel,
        }
    }

    /// What the adapter could not carry out: a handle that outlives the run, which owns the
    /// adapter. What a link's threads saw last is in it once the adapter is dropped.
    pub fn faults(&self) -> Faults {
        Arc::clone(&self.faults)
    }

    /// The messages that crossed the adapter, each with the reads or writes of its link it
    /// crossed as: one per send the run made on a system port, carried or not, and one per input
    /// the run took. A handle that outlives the run.
    pub fn crossings(&self) -> Crossings {
        Arc::clone(&self.crossings)
    }

    /// The test link on the system port `port`, made as `end` says, whose batches are of the
    /// codec type `inbound`, and its adapter control port, if the configuration maps one.
    pub fn link(
        &mut self,
        port: impl Into<String>,
        end: LinkEnd,
        inbound: impl Into<String>,
        control: Option<AdapterControl>,
    ) -> Result<(), Unopened> {
        self.add_link(port.into(), end, None, inbound.into(), control)
    }

    /// The test link on the system port `port` of a lower tester component that takes `end`,
    /// placed where the test environment's `pixit` says ([`LinkEnd::of_pixit`]), and labelled
    /// with the implementation's interface for the tap; otherwise as [`Self::link`].
    pub fn pixit_link(
        &mut self,
        port: impl Into<String>,
        end: ComponentEnd,
        pixit: &TestLinkPixit,
        inbound: impl Into<String>,
        control: Option<AdapterControl>,
    ) -> Result<(), Unopened> {
        let port = port.into();
        let link_end = self
            .not_held(&port)
            .and_then(|()| LinkEnd::of_pixit(end, pixit))
            .map_err(|why| Unopened {
                what: Opening::Link(port.clone()),
                why,
            })?;
        self.add_link(
            port,
            link_end,
            pixit.interface.clone(),
            inbound.into(),
            control,
        )
    }

    fn add_link(
        &mut self,
        port: String,
        end: LinkEnd,
        interface: Option<String>,
        inbound: String,
        control: Option<AdapterControl>,
    ) -> Result<(), Unopened> {
        let what = Opening::Link(port.clone());
        let held = self.not_held(&port).and_then(|()| match &control {
            Some(control) => self.not_held(&control.port),
            None => Ok(()),
        });
        let connection = held.and_then(|()| match end {
            LinkEnd::Dial { to, from } => Ok(Connection::Dial { to, from }),
            LinkEnd::Accept(listener) => self.accepting(listener, &port, interface.as_deref()),
            LinkEnd::Group(group) => self.joined(group, &port, interface.as_deref()),
        });
        let connection = connection.map_err(|why| Unopened {
            what: what.clone(),
            why,
        })?;
        self.slots.push(Slot {
            name: port,
            what,
            interface,
            inbound,
            connection,
            control,
            next: Next::Whole,
        });
        Ok(())
    }

    /// The channel of the test management protocol on the system port `port`, to the upper tester
    /// that listens at `to`, whose messages are of the codec type `inbound` and at most `max`
    /// octets. The upper tester is dialled once.
    pub fn dial_tmp(
        &mut self,
        port: impl Into<String>,
        to: SocketAddr,
        inbound: impl Into<String>,
        max: u32,
    ) -> Result<(), Unopened> {
        let port = port.into();
        let stream = self
            .not_held(&port)
            .and_then(|()| self.environment.dial(to, None))
            .map_err(|why| Unopened {
                what: Opening::UpperTester,
                why,
            })?;
        self.tmp(port, stream, inbound, max)
    }

    /// The channel of the test management protocol as [`Self::dial_tmp`] makes it, over the
    /// connected `stream`.
    pub fn tmp(
        &mut self,
        port: impl Into<String>,
        stream: TcpStream,
        inbound: impl Into<String>,
        max: u32,
    ) -> Result<(), Unopened> {
        let port = port.into();
        let link = self
            .not_held(&port)
            .and_then(|()| {
                StreamLink::over(
                    stream,
                    Framing::TmpFrame { max },
                    Arc::clone(&self.environment.clock),
                    self.heard_by(self.slots.len()),
                    self.environment.link_tap(&port, None),
                    &self.environment.cancel,
                )
                .map_err(|error| Unmade::Unusable(HostError::from(error)))
            })
            .map_err(|why| Unopened {
                what: Opening::UpperTester,
                why,
            })?;
        self.slots.push(Slot {
            name: port,
            what: Opening::UpperTester,
            interface: None,
            inbound: inbound.into(),
            connection: Connection::Up(Link::Stream(link)),
            control: None,
            next: Next::Whole,
        });
        Ok(())
    }

    /// This adapter, as what hears the link of `key`.
    fn heard_by(&self, key: usize) -> HeardBy {
        HeardBy {
            key,
            events: self.events.clone(),
            most: self.environment.most,
        }
    }

    /// Refuse a system port the adapter already holds.
    fn not_held(&self, port: &str) -> Result<(), Unmade> {
        let held = self
            .slots
            .iter()
            .any(|slot| slot.name == port || slot.control.as_ref().is_some_and(|c| c.port == port));
        if held {
            return Err(Unmade::Held {
                port: port.to_string(),
            });
        }
        Ok(())
    }

    /// The link of the next slot, on `port` over `interface`, that is a member of `group`.
    fn joined(
        &self,
        group: Group,
        port: &str,
        interface: Option<&str>,
    ) -> Result<Connection, Unmade> {
        GroupLink::joined(
            &group,
            Arc::clone(&self.environment.clock),
            self.heard_by(self.slots.len()),
            self.environment.link_tap(port, interface),
            &self.environment.cancel,
        )
        .map(|link| Connection::Up(Link::Group(link)))
        .map_err(|error| Unmade::Unjoined {
            group,
            error: HostError::from(error),
        })
    }

    /// A thread that waits for the implementation to dial `listener` and makes the link of the
    /// next slot, on `port` over `interface`, over it.
    fn accepting(
        &self,
        listener: TcpListener,
        port: &str,
        interface: Option<&str>,
    ) -> Result<Connection, Unmade> {
        let mut waker = listener
            .local_addr()
            .map_err(|error| Unmade::Unaccepted(HostError::from(error)))?;
        if waker.ip().is_unspecified() {
            let loopback = match waker.ip() {
                IpAddr::V4(_) => IpAddr::V4(Ipv4Addr::LOCALHOST),
                IpAddr::V6(_) => IpAddr::V6(Ipv6Addr::LOCALHOST),
            };
            waker.set_ip(loopback);
        }
        let (handed, link) = mpsc::channel();
        let clock = Arc::clone(&self.environment.clock);
        let cancel = self.environment.cancel.clone();
        let to = self.heard_by(self.slots.len());
        let tap = self.environment.link_tap(port, interface);
        let thread = thread::spawn(move || {
            let made = listener
                .accept()
                .map_err(|error| Unmade::Unaccepted(HostError::from(error)))
                .and_then(|(stream, _)| {
                    StreamLink::unread(stream, Framing::Batch, clock, to.clone(), tap, &cancel)
                        .map_err(|error| Unmade::Unusable(HostError::from(error)))
                });
            match made {
                // The run answers what it hears of the link at once, so it is handed the link first.
                Ok((link, unbegun)) => {
                    let _ = handed.send(link);
                    unbegun.begin();
                }
                Err(why) => {
                    let _ = to.events.send(Heard::Unmade(to.key, why));
                }
            }
        });
        Ok(Connection::Accepting {
            link,
            waker,
            thread: Some(thread),
        })
    }

    fn fault(&self, fault: Fault) {
        self.faults
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(fault);
    }

    /// Take in what was heard: an arrival is held for the run, and a failure is a fault.
    fn hear(&self, heard: Heard) {
        match heard {
            Heard::Link(arrival) => self.held.borrow_mut().push(arrival),
            Heard::Unmade(key, why) => self.fault(Fault::Unopened(Unopened {
                what: self.slots[key].what.clone(),
                why,
            })),
            Heard::Untapped(key, error) => self.fault(Fault::Untapped {
                port: self.slots[key].name.clone(),
                error,
            }),
            Heard::Unread(key, error) => self.fault(Fault::Ended {
                port: self.slots[key].name.clone(),
                how: Ended::Unread(error),
            }),
            Heard::Cancelled => {}
        }
    }

    /// Take in everything heard so far.
    fn hear_all(&self) {
        while let Ok(heard) = self.arrivals.try_recv() {
            self.hear(heard);
        }
    }

    /// Bring the link of `key` up if it can be: take the link the implementation's dial made, or
    /// dial the implementation. The fault, where it is not up.
    fn settle(&mut self, key: usize) -> Result<(), Fault> {
        let heard_by = self.heard_by(key);
        let slot = &mut self.slots[key];
        let name = &slot.name;
        let unsent = |why: Unsent| Fault::Unsent {
            port: name.clone(),
            why,
        };
        let next = match &mut slot.connection {
            Connection::Up(_) => return Ok(()),
            Connection::Closed => return Err(unsent(Unsent::AfterClose)),
            Connection::Ended => return Err(unsent(Unsent::AfterOwnEnd)),
            Connection::Failed => return Err(unsent(Unsent::AfterFailure)),
            Connection::Accepting { link, .. } => match link.try_recv() {
                Ok(up) => Ok(Link::Stream(up)),
                Err(TryRecvError::Empty) => return Err(unsent(Unsent::BeforeDial)),
                // The thread made no link, and said why where the adapter hears it.
                Err(TryRecvError::Disconnected) => Err(unsent(Unsent::AfterFailure)),
            },
            Connection::Dial { to, from } => self
                .environment
                .dial(*to, *from)
                .and_then(|stream| {
                    StreamLink::over(
                        stream,
                        Framing::Batch,
                        Arc::clone(&self.environment.clock),
                        heard_by,
                        self.environment.link_tap(name, slot.interface.as_deref()),
                        &self.environment.cancel,
                    )
                    .map(Link::Stream)
                    .map_err(|error| Unmade::Unusable(HostError::from(error)))
                })
                .map_err(|why| {
                    Fault::Unopened(Unopened {
                        what: slot.what.clone(),
                        why,
                    })
                }),
        };
        match next {
            Ok(link) => {
                slot.connection = Connection::Up(link);
                Ok(())
            }
            Err(fault) => {
                slot.connection = Connection::Failed;
                Err(fault)
            }
        }
    }

    /// Carry `crossing` on `system_port`: the counts of the writes it left as, none for a
    /// message of an adapter control port.
    fn carry(
        &mut self,
        system_port: &str,
        crossing: &Crossing,
    ) -> Result<Option<RangeInclusive<u64>>, Fault> {
        let unsent = |why: Unsent| Fault::Unsent {
            port: system_port.to_string(),
            why,
        };
        let controlled = self.slots.iter().position(|slot| {
            slot.control
                .as_ref()
                .is_some_and(|control| control.port == system_port)
        });
        if let Some(key) = controlled {
            return self.control(key, system_port, crossing).map(|()| None);
        }
        let Some(key) = self.slots.iter().position(|slot| slot.name == system_port) else {
            return Err(unsent(Unsent::NotHeld));
        };
        let Crossing::Octets { octets, .. } = crossing else {
            return Err(unsent(Unsent::Value(crossing.type_name().to_string())));
        };
        self.settle(key)?;
        let slot = &mut self.slots[key];
        let next = std::mem::take(&mut slot.next);
        let Connection::Up(link) = &mut slot.connection else {
            return Err(unsent(Unsent::AfterFailure));
        };
        let written = match next {
            Next::Whole => link.write(octets, None),
            Next::Split(split) => link.write(octets, Some(split)),
            Next::Joined { mut held, more } => {
                let Link::Stream(link) = link else {
                    return Err(unsent(Unsent::GroupJoined));
                };
                held.push(octets.clone());
                match more.checked_sub(1) {
                    None => link.write_joined(&held),
                    Some(more) => {
                        // Nothing else is written on the link before the write it waits for.
                        let write = link.next_write();
                        slot.next = Next::Joined { held, more };
                        Ok(write..=write)
                    }
                }
            }
        };
        written
            .map(Some)
            .map_err(|refused| unsent(Unsent::Refused(refused)))
    }

    /// A message on `port`, the adapter control port of the link `key`.
    fn control(&mut self, key: usize, port: &str, crossing: &Crossing) -> Result<(), Fault> {
        let unsent = |why: Unsent| Fault::Unsent {
            port: port.to_string(),
            why,
        };
        let slot = &mut self.slots[key];
        let asked = match crossing {
            Crossing::Octets { type_name, .. } => {
                return Err(unsent(Unsent::Octets(type_name.clone())))
            }
            Crossing::Value(message) => slot
                .control
                .as_ref()
                .and_then(|control| (control.asked_of)(message))
                .ok_or_else(|| unsent(Unsent::Unknown(message.type_name().to_string())))?,
        };
        // Another way out for the next send, or none, would lose those that wait for theirs.
        if slot.next.holds() && !matches!(asked, Asked::Hold(_)) {
            return Err(unsent(Unsent::Joining));
        }
        match asked {
            Asked::Split(split) => {
                slot.next = Next::Split(split);
                Ok(())
            }
            Asked::Join(0) => Err(unsent(Unsent::JoinOfOne)),
            Asked::Join(more) => {
                slot.next = Next::Joined {
                    held: Vec::new(),
                    more,
                };
                Ok(())
            }
            Asked::Hold(held) => {
                self.settle(key)?;
                match &self.slots[key].connection {
                    Connection::Up(Link::Stream(link)) => {
                        link.hold(held);
                        Ok(())
                    }
                    Connection::Up(Link::Group(_)) => Err(unsent(Unsent::GroupHeld)),
                    _ => Err(unsent(Unsent::AfterFailure)),
                }
            }
            Asked::Close => {
                self.settle(key)?;
                let slot = &mut self.slots[key];
                if let Connection::Up(Link::Group(_)) = &slot.connection {
                    return Err(unsent(Unsent::GroupEnded));
                }
                // The link goes, and with it its end of the stream and its reader.
                slot.connection = Connection::Ended;
                slot.next = Next::Whole;
                Ok(())
            }
        }
    }

    /// The message the run takes of `arrival`, if any.
    fn taken(&mut self, arrival: Arrival) -> Option<(String, Crossing)> {
        let slot = &mut self.slots[arrival.key];
        let how = match arrival.event {
            LinkEvent::Message { octets, pieces } => {
                let taken = Crossing::Octets {
                    type_name: slot.inbound.clone(),
                    octets,
                };
                let port = slot.name.clone();
                self.crossed(&port, Direction::FromImplementation, Some(pieces), None);
                return Some((port, taken));
            }
            // What its reader found as the lower tester ended the link is no word of the
            // implementation's.
            LinkEvent::Closed { .. } if matches!(slot.connection, Connection::Ended) => {
                return None
            }
            LinkEvent::Closed { how } => {
                slot.connection = Connection::Closed;
                slot.next = Next::Whole;
                if let Some(control) = &slot.control {
                    let port = control.port.clone();
                    let taken = Crossing::Value((control.link_closed)(how));
                    self.crossed(&port, Direction::FromImplementation, None, None);
                    return Some((port, taken));
                }
                Ended::Closed(how)
            }
            LinkEvent::Overlong { length } => {
                slot.connection = Connection::Failed;
                Ended::Overlong { length }
            }
            LinkEvent::Overrun { most } => {
                slot.connection = Connection::Failed;
                Ended::Overrun { most }
            }
        };
        let port = slot.name.clone();
        self.fault(Fault::Ended { port, how });
        None
    }

    /// Record that a message crossed `port` in the reads or writes `pieces`, or that `unsent` kept
    /// a send from it.
    fn crossed(
        &self,
        port: &str,
        direction: Direction,
        pieces: Option<RangeInclusive<u64>>,
        unsent: Option<Fault>,
    ) {
        let octets = pieces.map(|pieces| TapSpan {
            link: port.to_string(),
            direction,
            first: *pieces.start(),
            last: *pieces.end(),
        });
        self.crossings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Crossed {
                port: port.to_string(),
                direction,
                octets,
                unsent,
            });
    }
}

impl SystemAdapter for LiveAdapter {
    fn send(&mut self, system_port: &str, crossing: &Crossing, now: Instant) {
        self.inputs_from = now.saturating_add(1);
        if self.environment.cancel.is_cancelled() {
            return;
        }
        let (pieces, unsent) = match self.carry(system_port, crossing) {
            Ok(pieces) => (pieces, None),
            Err(fault) => {
                // What a cancel cut short is the cancel's, and no fault.
                if !self.environment.cancel.is_cancelled() {
                    self.fault(fault.clone());
                }
                (None, Some(fault))
            }
        };
        self.crossed(system_port, Direction::ToImplementation, pieces, unsent);
    }

    fn next_input(&self) -> Option<Instant> {
        self.hear_all();
        if self.held.borrow().is_empty() {
            if let Ok(heard) = self.arrivals.recv_timeout(self.environment.tick) {
                self.hear(heard);
            }
        }
        if self.environment.cancel.is_cancelled() {
            return None;
        }
        let earliest = self.held.borrow().iter().map(|arrival| arrival.at).min();
        Some(match earliest {
            Some(at) => instant_of(at).max(self.inputs_from),
            None => self.environment.clock.now(),
        })
    }

    fn take_inputs_due(&mut self, now: Instant) -> Vec<(String, Crossing)> {
        self.hear_all();
        if self.environment.cancel.is_cancelled() {
            return Vec::new();
        }
        let from = self.inputs_from;
        let held = self.held.get_mut();
        let (mut due, kept): (Vec<Arrival>, Vec<Arrival>) = held
            .drain(..)
            .partition(|arrival| instant_of(arrival.at).max(from) <= now);
        *held = kept;
        // A link's arrivals are in its order already; the stable sort puts the links' together.
        due.sort_by_key(|arrival| arrival.at);
        due.into_iter()
            .filter_map(|arrival| self.taken(arrival))
            .collect()
    }
}

impl Drop for LiveAdapter {
    fn drop(&mut self) {
        self.hear_all();
        // A case that sent fewer than it asked to join left what it sent unwritten.
        if !self.environment.cancel.is_cancelled() {
            let waiting = self
                .slots
                .iter()
                .filter(|slot| matches!(slot.connection, Connection::Up(_)) && slot.next.holds());
            for port in waiting.map(|slot| slot.name.clone()).collect::<Vec<_>>() {
                self.fault(Fault::Unsent {
                    port,
                    why: Unsent::Joining,
                });
            }
        }
        // A thread still waiting for the implementation's dial is woken by a dial of its own,
        // whose link it then drops.
        for slot in &mut self.slots {
            if let Connection::Accepting { waker, thread, .. } = &mut slot.connection {
                let _ = TcpStream::connect(*waker);
                if let Some(thread) = thread.take() {
                    let _ = thread.join();
                }
            }
        }
        // The links' threads are joined as the connections go. After that, only what a tap
        // refused is still a fault: the dial above may fail to make a link.
        for slot in &mut self.slots {
            slot.connection = Connection::Closed;
        }
        while let Ok(heard) = self.arrivals.try_recv() {
            if matches!(heard, Heard::Untapped(..)) {
                self.hear(heard);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Mutex;

    use sce_rust_runtime::json::Value;

    use super::*;
    use crate::clock::WallClock;
    use crate::tap::TappedLink;

    const TICK: Duration = Duration::from_millis(5);
    const WAIT: Duration = Duration::from_secs(10);
    const NOTHING_FOR: Duration = Duration::from_millis(100);
    const BATCH: &str = "StreamBatch";

    /// The value of a `split-next-write` in these tests.
    struct SplitAsked(Split);

    /// A value of a message the adapter does not carry out.
    struct Other;

    fn link_closed(how: Closed) -> Message {
        Message::new("ac.link_closed", how, "AcLinkClosed", |_| Value::Null)
    }

    fn asked_of(message: &Message) -> Option<Asked> {
        message
            .value_as::<SplitAsked>()
            .map(|asked| Asked::Split(asked.0))
    }

    fn control() -> Option<AdapterControl> {
        Some(AdapterControl {
            port: "ac".to_string(),
            link_closed,
            asked_of,
        })
    }

    fn asked(first_octets: u16, gap: Duration) -> Crossing {
        let split = Split { first_octets, gap };
        Crossing::Value(Message::new(
            "ac.split_next_write",
            SplitAsked(split),
            "AcSplitNextWrite",
            |_| Value::Null,
        ))
    }

    fn octets(type_name: &str, octets: &[u8]) -> Crossing {
        Crossing::Octets {
            type_name: type_name.to_string(),
            octets: octets.to_vec(),
        }
    }

    fn batch(body: &[u8]) -> Vec<u8> {
        let mut octets = u16::try_from(body.len()).unwrap().to_le_bytes().to_vec();
        octets.extend_from_slice(body);
        octets
    }

    /// An environment of these tests on `clock`.
    fn on(clock: impl Clock + 'static) -> Environment {
        Environment::on(clock, TICK, WAIT)
    }

    fn live() -> LiveAdapter {
        LiveAdapter::new(on(WallClock::starting_now()))
    }

    /// The faults of `adapter` in words.
    fn said(adapter: &LiveAdapter) -> Vec<String> {
        let faults = adapter.faults();
        let faults = faults.lock().unwrap();
        faults.iter().map(Fault::to_string).collect()
    }

    fn span(link: &str, direction: Direction, first: u64, last: u64) -> Option<TapSpan> {
        Some(TapSpan {
            link: link.to_string(),
            direction,
            first,
            last,
        })
    }

    fn listener() -> TcpListener {
        TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind loopback")
    }

    /// An adapter whose test link `link` the implementation has dialled, with its control port
    /// `ac`, and the implementation's end of the link.
    fn dialled() -> (LiveAdapter, TcpStream) {
        let listener = listener();
        let address = listener.local_addr().expect("the listener's address");
        let mut adapter = live();
        adapter
            .link("link", LinkEnd::Accept(listener), BATCH, control())
            .expect("the link");
        let peer = TcpStream::connect(address).expect("the implementation dials");
        peer.set_read_timeout(Some(WAIT)).expect("read timeout");
        for _ in 0..WAIT.as_millis() / TICK.as_millis() {
            if adapter.settle(0).is_ok() {
                return (adapter, peer);
            }
            thread::sleep(TICK);
        }
        panic!("the dial was not taken within {WAIT:?}");
    }

    /// The inputs of the first instant that has any, asked for as the run asks.
    fn next_inputs(adapter: &mut LiveAdapter) -> Vec<(String, Crossing)> {
        for _ in 0..WAIT.as_millis() / TICK.as_millis() {
            let at = adapter.next_input().expect("the adapter always answers");
            let inputs = adapter.take_inputs_due(at);
            if !inputs.is_empty() {
                return inputs;
            }
        }
        panic!("no input within {WAIT:?}");
    }

    /// Ask as the run asks until the adapter has written `count` faults.
    fn faults_after(adapter: &mut LiveAdapter, count: usize) -> Vec<String> {
        for _ in 0..WAIT.as_millis() / TICK.as_millis() {
            let at = adapter.next_input().expect("the adapter always answers");
            assert!(adapter.take_inputs_due(at).is_empty(), "no input");
            let faults = said(adapter);
            if faults.len() >= count {
                return faults;
            }
        }
        panic!("fewer than {count} faults within {WAIT:?}");
    }

    fn assert_nothing_to_read(peer: &mut TcpStream) {
        peer.set_read_timeout(Some(NOTHING_FOR))
            .expect("short timeout");
        let mut octet = [0u8; 1];
        let error = peer.read(&mut octet).expect_err("no octet");
        assert!(
            matches!(
                error.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
            ),
            "{error}"
        );
        peer.set_read_timeout(Some(WAIT)).expect("read timeout");
    }

    #[test]
    fn with_no_input_the_adapter_answers_the_wall_clock_after_a_tick() {
        let clock = WallClock::starting_now();
        let adapter = LiveAdapter::new(on(clock));
        let answered = adapter.next_input().expect("an instant");
        assert!(answered >= instant_of(TICK), "{answered}");
        assert!(answered <= clock.now(), "{answered}");
    }

    #[test]
    fn a_batch_the_implementation_writes_is_an_input_of_its_codec_type() {
        let (mut adapter, mut peer) = dialled();
        let message = batch(&[1, 2, 3]);
        peer.write_all(&message).expect("a batch");
        let inputs = next_inputs(&mut adapter);
        assert_eq!(inputs.len(), 1);
        let (port, crossing) = &inputs[0];
        assert_eq!(port, "link");
        match crossing {
            Crossing::Octets { type_name, octets } => {
                assert_eq!((type_name.as_str(), octets), (BATCH, &message));
            }
            Crossing::Value(message) => panic!("a value {message:?}"),
        }
    }

    #[test]
    fn a_send_is_written_on_the_link_cut_where_its_control_port_asked() {
        let (mut adapter, mut peer) = dialled();
        let message = batch(&(0u8..12).collect::<Vec<_>>());
        adapter.send("ac", &asked(5, Duration::from_secs(1)), 0);
        let sent = octets(BATCH, &message);
        let writer = thread::spawn(move || {
            adapter.send("link", &sent, 0);
            adapter
        });
        let mut first = [0u8; 5];
        peer.read_exact(&mut first).expect("the first write");
        assert_eq!(first, message[..5]);
        assert_nothing_to_read(&mut peer);
        let mut rest = vec![0u8; message.len() - 5];
        peer.read_exact(&mut rest).expect("the second write");
        assert_eq!(rest, message[5..]);

        let mut adapter = writer.join().expect("the writer");
        assert_eq!(adapter.slots[0].next, Next::Whole, "a split is used once");
        adapter.send("link", &octets(BATCH, &message), 0);
        let mut whole = vec![0u8; message.len()];
        peer.read_exact(&mut whole).expect("the next send, whole");
        assert_eq!(whole, message);
        assert_eq!(said(&adapter), Vec::<String>::new());
    }

    #[test]
    fn a_split_that_cannot_be_made_is_a_fault_and_sends_nothing() {
        let (mut adapter, mut peer) = dialled();
        let message = batch(&[9; 3]);
        adapter.send("ac", &asked(0, Duration::ZERO), 0);
        adapter.send("link", &octets(BATCH, &message), 0);
        adapter.send("ac", &asked(5, Duration::ZERO), 0);
        adapter.send("link", &octets(BATCH, &message), 0);
        assert_nothing_to_read(&mut peer);
        assert_eq!(
            said(&adapter),
            [
                "system port link: a split whose first write holds no octet",
                "system port link: a split after octet 5 of a message of 5 octets, whose second \
                 write holds no octet",
            ]
        );
    }

    #[test]
    fn the_implementation_ending_the_link_is_a_link_closed_on_its_control_port() {
        let (mut adapter, peer) = dialled();
        adapter.send("ac", &asked(1, Duration::ZERO), 0);
        drop(peer);
        let inputs = next_inputs(&mut adapter);
        assert_eq!(inputs.len(), 1);
        let (port, crossing) = &inputs[0];
        assert_eq!(port, "ac");
        match crossing {
            Crossing::Value(message) => {
                assert_eq!(message.value_as::<Closed>(), Some(&Closed::Eof));
            }
            Crossing::Octets { type_name, .. } => panic!("octets of {type_name}"),
        }
        assert_eq!(
            adapter.slots[0].next,
            Next::Whole,
            "a split held at the close is dropped"
        );
        adapter.send("link", &octets(BATCH, &batch(&[1])), 0);
        assert_eq!(
            said(&adapter),
            ["system port link: a send after the implementation ended the link"]
        );
    }

    #[test]
    fn what_the_adapter_cannot_carry_out_is_a_fault() {
        let mut adapter = live();
        adapter
            .link("link", LinkEnd::Accept(listener()), BATCH, control())
            .expect("the link");
        let other = Crossing::Value(Message::new("other", Other, "Other", |_| Value::Null));
        adapter.send("link", &octets(BATCH, &batch(&[1])), 0);
        adapter.send("nowhere", &octets(BATCH, &batch(&[1])), 0);
        adapter.send("link", &other, 0);
        adapter.send("ac", &octets(BATCH, &batch(&[1])), 0);
        adapter.send("ac", &other, 0);
        assert_eq!(
            said(&adapter),
            [
                "system port link: a send before the implementation dialled",
                "system port nowhere: a send on it, which the adapter does not hold",
                "system port link: carries octets, and a value of Other was sent on it",
                "system port ac: carries values, and octets of StreamBatch were sent on it",
                "system port ac: Other is no message the adapter carries out",
            ]
        );
    }

    #[test]
    fn a_link_the_lower_tester_dials_is_dialled_at_its_first_send() {
        let implementation = listener();
        let address = implementation.local_addr().unwrap();
        let mut adapter = live();
        adapter
            .link(
                "link",
                LinkEnd::Dial {
                    to: address,
                    from: None,
                },
                BATCH,
                None,
            )
            .expect("the link");
        let message = batch(&[4, 5]);
        adapter.send("link", &octets(BATCH, &message), 0);
        let (mut peer, _) = implementation.accept().expect("the dial");
        peer.set_read_timeout(Some(WAIT)).unwrap();
        let mut read = vec![0u8; message.len()];
        peer.read_exact(&mut read).expect("the send");
        assert_eq!(read, message);
    }

    #[test]
    fn a_dial_that_fails_is_a_fault_and_the_link_stays_failed() {
        let gone = listener().local_addr().unwrap();
        let mut adapter = live();
        adapter
            .link(
                "link",
                LinkEnd::Dial {
                    to: gone,
                    from: None,
                },
                BATCH,
                None,
            )
            .expect("the link");
        adapter.send("link", &octets(BATCH, &batch(&[1])), 0);
        adapter.send("link", &octets(BATCH, &batch(&[1])), 0);
        let first = adapter.faults().lock().unwrap()[0].clone();
        assert!(
            matches!(
                &first,
                Fault::Unopened(Unopened {
                    what: Opening::Link(port),
                    why: Unmade::Undialled { to, from: None, .. },
                }) if port == "link" && *to == gone
            ),
            "{first:?}"
        );
        let faults = said(&adapter);
        assert_eq!(faults.len(), 2, "{faults:?}");
        assert!(
            faults[0].starts_with(&format!("system port link: dialling {gone} failed: ")),
            "{faults:?}"
        );
        assert_eq!(faults[1], "system port link: a send on a link that failed");
    }

    #[test]
    fn the_tmp_channel_carries_messages_without_their_length() {
        let channel = listener();
        let lower = TcpStream::connect(channel.local_addr().unwrap()).unwrap();
        let (mut peer, _) = channel.accept().unwrap();
        peer.set_read_timeout(Some(WAIT)).unwrap();
        let mut adapter = live();
        adapter
            .tmp("ut", lower, "TmpUpper", 8)
            .expect("the channel");

        let mut frame = 2u32.to_be_bytes().to_vec();
        frame.extend_from_slice(&[0xa1, 0x00]);
        peer.write_all(&frame).unwrap();
        let inputs = next_inputs(&mut adapter);
        assert_eq!(inputs.len(), 1);
        match &inputs[0] {
            (port, Crossing::Octets { type_name, octets }) => {
                assert_eq!((port.as_str(), type_name.as_str()), ("ut", "TmpUpper"));
                assert_eq!(octets, &[0xa1, 0x00]);
            }
            (port, Crossing::Value(message)) => panic!("a value {message:?} on {port}"),
        }

        adapter.send("ut", &octets("TmpLower", &[0xa1, 0x01, 0x02]), 0);
        let mut written = [0u8; 7];
        peer.read_exact(&mut written).unwrap();
        assert_eq!(written, [0, 0, 0, 3, 0xa1, 0x01, 0x02]);
        adapter.send("ut", &octets("TmpLower", &[0; 9]), 0);
        assert_nothing_to_read(&mut peer);

        drop(peer);
        assert_eq!(
            faults_after(&mut adapter, 2),
            [
                "system port ut: a message of 9 octets, past the channel's bound of 8",
                "system port ut: the other end closed it (Eof), and no adapter control port \
                 reports it",
            ]
        );
    }

    #[test]
    fn a_tmp_frame_past_the_bound_is_a_fault() {
        let channel = listener();
        let lower = TcpStream::connect(channel.local_addr().unwrap()).unwrap();
        let (mut peer, _) = channel.accept().unwrap();
        let mut adapter = live();
        adapter
            .tmp("ut", lower, "TmpUpper", 8)
            .expect("the channel");
        peer.write_all(&9u32.to_be_bytes()).unwrap();
        assert_eq!(
            faults_after(&mut adapter, 1),
            ["system port ut: a frame of 9 octets, past the channel's bound"]
        );
    }

    #[test]
    fn a_system_port_held_twice_is_refused() {
        let somewhere = listener().local_addr().unwrap();
        let mut adapter = live();
        adapter
            .link(
                "link",
                LinkEnd::Dial {
                    to: somewhere,
                    from: None,
                },
                BATCH,
                control(),
            )
            .expect("the link");
        for port in ["link", "ac"] {
            let refused = adapter
                .link(
                    port,
                    LinkEnd::Dial {
                        to: somewhere,
                        from: None,
                    },
                    BATCH,
                    None,
                )
                .expect_err("held");
            assert_eq!(
                refused,
                Unopened {
                    what: Opening::Link(port.to_string()),
                    why: Unmade::Held {
                        port: port.to_string()
                    },
                }
            );
        }
        let refused = adapter
            .link(
                "other",
                LinkEnd::Dial {
                    to: somewhere,
                    from: None,
                },
                BATCH,
                control(),
            )
            .expect_err("its control port is held");
        assert_eq!(
            refused.to_string(),
            "system port other: the adapter already holds the system port ac"
        );
    }

    /// A clock the test sets, in microseconds.
    #[derive(Clone, Default)]
    struct SetClock(Arc<AtomicU64>);

    impl Clock for SetClock {
        fn elapsed(&self) -> Duration {
            Duration::from_micros(self.0.load(Ordering::SeqCst))
        }
    }

    /// What a tap was told, one piece at a time.
    type Told = Vec<(TappedLink, Direction, Duration, Vec<u8>)>;

    /// A tap that keeps what it is told.
    #[derive(Clone, Default)]
    struct Kept(Arc<Mutex<Told>>);

    impl Tap for Kept {
        fn octets(
            &self,
            link: &TappedLink,
            direction: Direction,
            at: Duration,
            octets: &[u8],
        ) -> io::Result<()> {
            self.0
                .lock()
                .unwrap()
                .push((link.clone(), direction, at, octets.to_vec()));
            Ok(())
        }
    }

    #[test]
    fn a_run_on_a_given_clock_is_answered_and_timed_by_it() {
        let clock = SetClock::default();
        clock.0.store(7_000, Ordering::SeqCst);
        let listener = listener();
        let address = listener.local_addr().unwrap();
        let mut adapter = LiveAdapter::new(on(clock.clone()));
        assert_eq!(
            adapter.next_input(),
            Some(7_000),
            "no input: the clock's instant"
        );
        adapter
            .link("link", LinkEnd::Accept(listener), BATCH, None)
            .expect("the link");
        let mut peer = TcpStream::connect(address).expect("the implementation dials");
        peer.write_all(&batch(&[1])).expect("a batch");
        for _ in 0..WAIT.as_millis() / TICK.as_millis() {
            assert_eq!(adapter.next_input(), Some(7_000));
            assert!(
                adapter.take_inputs_due(6_999).is_empty(),
                "the batch arrived at the clock's 7000"
            );
            if !adapter.take_inputs_due(7_000).is_empty() {
                return;
            }
        }
        panic!("no input within {WAIT:?}");
    }

    #[test]
    fn an_answer_on_a_clock_that_stands_still_comes_after_what_it_answers() {
        let clock = SetClock::default();
        clock.0.store(7_000, Ordering::SeqCst);
        let listener = listener();
        let address = listener.local_addr().unwrap();
        let mut adapter = LiveAdapter::new(on(clock));
        adapter
            .link("link", LinkEnd::Accept(listener), BATCH, None)
            .expect("the link");
        let mut peer = TcpStream::connect(address).expect("the implementation dials");
        let mut answered = |adapter: &mut LiveAdapter, at: Instant| {
            peer.write_all(&batch(&[1])).expect("a batch");
            for _ in 0..WAIT.as_millis() / TICK.as_millis() {
                assert!(adapter.take_inputs_due(at - 1).is_empty());
                if adapter.next_input() == Some(at) && !adapter.take_inputs_due(at).is_empty() {
                    return;
                }
            }
            panic!("no input at {at} within {WAIT:?}");
        };
        answered(&mut adapter, 7_000);
        adapter.send("link", &octets(BATCH, &batch(&[2])), 7_000);
        answered(&mut adapter, 7_001);
        adapter.send("link", &octets(BATCH, &batch(&[3])), 7_001);
        answered(&mut adapter, 7_002);
    }

    #[test]
    fn a_tap_is_told_of_a_link_placed_by_the_pixit_with_its_interface() {
        let implementation = listener();
        let address = implementation.local_addr().unwrap();
        let kept = Kept::default();
        let mut adapter = LiveAdapter::new(Environment {
            tap: Some(Arc::new(kept.clone())),
            ..on(WallClock::starting_now())
        });
        let pixit = TestLinkPixit {
            iut_locator: Some(format!("tcp/{address}")),
            interface: Some("eth-test".to_string()),
            ..TestLinkPixit::default()
        };
        adapter
            .pixit_link("link", ComponentEnd::Dials, &pixit, BATCH, control())
            .expect("the link");
        adapter.send("ac", &asked(2, Duration::ZERO), 0);
        let message = batch(&[4, 5, 6]);
        adapter.send("link", &octets(BATCH, &message), 0);
        let (mut peer, _) = implementation.accept().expect("the dial");
        peer.set_read_timeout(Some(WAIT)).unwrap();
        let mut read = vec![0u8; message.len()];
        peer.read_exact(&mut read).expect("the send");
        let answer = batch(&[7]);
        peer.write_all(&answer).expect("a batch");
        assert_eq!(next_inputs(&mut adapter).len(), 1);

        let kept = kept.0.lock().unwrap().clone();
        let ends = (peer.peer_addr().unwrap(), address);
        for (link, _, _, _) in &kept {
            assert_eq!(link.port, "link");
            assert_eq!(link.interface.as_deref(), Some("eth-test"));
            assert_eq!((link.local, link.peer), ends);
        }
        let to: Vec<Vec<u8>> = kept
            .iter()
            .filter(|(_, direction, _, _)| *direction == Direction::ToImplementation)
            .map(|(_, _, _, octets)| octets.clone())
            .collect();
        assert_eq!(to, [message[..2].to_vec(), message[2..].to_vec()]);
        let from: Vec<u8> = kept
            .iter()
            .filter(|(_, direction, _, _)| *direction == Direction::FromImplementation)
            .flat_map(|(_, _, _, octets)| octets.iter().copied())
            .collect();
        assert_eq!(from, answer);

        let reads = kept.len() as u64 - 2;
        let crossed = |port: &str, direction, octets| Crossed {
            port: port.to_string(),
            direction,
            octets,
            unsent: None,
        };
        assert_eq!(
            *adapter.crossings().lock().unwrap(),
            [
                crossed("ac", Direction::ToImplementation, None),
                crossed(
                    "link",
                    Direction::ToImplementation,
                    span("link", Direction::ToImplementation, 0, 1)
                ),
                crossed(
                    "link",
                    Direction::FromImplementation,
                    span("link", Direction::FromImplementation, 0, reads - 1)
                ),
            ]
        );
    }

    #[test]
    fn a_send_that_is_not_carried_crosses_as_no_octets() {
        let mut adapter = live();
        adapter.send("nowhere", &octets(BATCH, &batch(&[1])), 0);
        assert_eq!(
            *adapter.crossings().lock().unwrap(),
            [Crossed {
                port: "nowhere".to_string(),
                direction: Direction::ToImplementation,
                octets: None,
                unsent: Some(Fault::Unsent {
                    port: "nowhere".to_string(),
                    why: Unsent::NotHeld,
                }),
            }]
        );
    }

    /// The clock moves a second each time it is read, and the host's does not decide.
    #[derive(Default)]
    struct Leaping(AtomicU64);

    impl Clock for Leaping {
        fn elapsed(&self) -> Duration {
            Duration::from_secs(self.0.fetch_add(1, Ordering::SeqCst))
        }
    }

    #[test]
    fn a_dial_is_given_its_time_on_the_clock_of_the_run() {
        let environment = Environment::on(Leaping::default(), TICK, Duration::from_secs(4));
        let mut asked = 0;
        let undone = environment.await_dial(Duration::ZERO, || {
            asked += 1;
            Ok(false)
        });
        assert!(matches!(undone, Err(Undone::Unanswered)), "{undone:?}");
        assert_eq!(asked, 5, "the clock read 0, 1, 2, 3 and then 4 seconds");

        let done = environment.await_dial(Duration::ZERO, || Ok(true));
        assert!(done.is_ok(), "{done:?}");
        let failed =
            environment.await_dial(
                Duration::ZERO,
                || Err(io::ErrorKind::ConnectionReset.into()),
            );
        assert!(matches!(failed, Err(Undone::Failed(_))), "{failed:?}");
    }

    /// The clock of the run stands still, so only the cancel ends the wait.
    #[test]
    fn a_cancel_ends_a_dial_that_is_not_answered() {
        let environment = on(SetClock::default());
        let cancel = environment.cancel.clone();
        let undone = environment.await_dial(Duration::ZERO, || {
            cancel.cancel();
            Ok(false)
        });
        assert!(matches!(undone, Err(Undone::Cancelled)), "{undone:?}");
    }

    #[test]
    fn a_link_accepted_where_the_pixit_places_it_is_bound_there() {
        let pixit = TestLinkPixit {
            lt_locator: Some("tcp/127.0.0.1:0".to_string()),
            ..TestLinkPixit::default()
        };
        let LinkEnd::Accept(bound) =
            LinkEnd::of_pixit(ComponentEnd::Accepts, &pixit).expect("the listener")
        else {
            panic!("an accepting end is a listener");
        };
        assert_eq!(bound.local_addr().unwrap().ip(), Ipv4Addr::LOCALHOST);
        let refused = LinkEnd::of_pixit(ComponentEnd::Dials, &pixit)
            .err()
            .expect("no implementation's locator");
        assert_eq!(
            refused.to_string(),
            "the test environment states no X-IUT-LOCATORS"
        );
    }

    #[test]
    fn a_link_dialled_from_a_source_address_leaves_from_it() {
        let implementation = listener();
        let to = implementation.local_addr().unwrap();
        let from = listener().local_addr().unwrap();
        let mut adapter = live();
        adapter
            .link(
                "link",
                LinkEnd::Dial {
                    to,
                    from: Some(from),
                },
                BATCH,
                None,
            )
            .expect("the link");
        adapter.send("link", &octets(BATCH, &batch(&[1])), 0);
        assert_eq!(said(&adapter), Vec::<String>::new());
        let (_peer, seen) = implementation.accept().expect("the dial");
        assert_eq!(seen, from);
    }

    #[test]
    fn a_held_port_is_refused_before_the_pixit_binds_anything() {
        let somewhere = listener().local_addr().unwrap();
        let mut adapter = live();
        adapter
            .link(
                "link",
                LinkEnd::Dial {
                    to: somewhere,
                    from: None,
                },
                BATCH,
                None,
            )
            .expect("the link");
        let pixit = TestLinkPixit {
            lt_locator: Some("tcp/127.0.0.1:0".to_string()),
            ..TestLinkPixit::default()
        };
        let refused = adapter
            .pixit_link("link", ComponentEnd::Accepts, &pixit, BATCH, None)
            .expect_err("held");
        assert!(matches!(refused.why, Unmade::Held { .. }), "{refused:?}");
    }
}
