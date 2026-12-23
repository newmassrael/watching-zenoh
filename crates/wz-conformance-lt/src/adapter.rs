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
//! event is written to the adapter's faults ([`LiveAdapter::faults`]), which the executor reads
//! beside the test case's result.

use std::cell::RefCell;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use sce_rust_runtime::test::{Crossing, Instant, Message, SystemAdapter};
use socket2::{Domain, Protocol, Socket, Type};

use crate::clock::{instant_of, Clock};
use crate::pixit::{ComponentEnd, TestLinkPixit};
use crate::stream_link::{Arrival, Closed, Framing, LinkEvent, Split, StreamLink, WriteRefused};
use crate::tap::{LinkTap, Tap};

/// What the adapter could not carry out, in the order it happened.
pub type Faults = Arc<Mutex<Vec<String>>>;

/// How the lower tester's end of a test link is made.
pub enum LinkEnd {
    /// The implementation dials this listener (`end = "accepts"` in `configurations.toml`).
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
}

impl LinkEnd {
    /// The end of the test link a lower tester component that takes `end` makes, where `pixit`
    /// places it: a listener bound to the lower tester's locator, or a dial of the
    /// implementation's locator from `pixit.source`.
    ///
    /// Refused: the locator the end needs not stated or not read ([`TestLinkPixit::address`]),
    /// and a bind the host refuses.
    pub fn of_pixit(end: ComponentEnd, pixit: &TestLinkPixit) -> io::Result<LinkEnd> {
        let address = pixit.address(end)?;
        match end {
            ComponentEnd::Accepts => TcpListener::bind(address).map(LinkEnd::Accept),
            ComponentEnd::Dials => Ok(LinkEnd::Dial {
                to: address,
                from: pixit.source,
            }),
        }
    }
}

/// A connection to `to`, from `from` if it is given.
fn dial(to: SocketAddr, from: Option<SocketAddr>) -> io::Result<TcpStream> {
    let Some(from) = from else {
        return TcpStream::connect(to);
    };
    let socket = Socket::new(Domain::for_address(to), Type::STREAM, Some(Protocol::TCP))?;
    socket.bind(&from.into())?;
    socket.connect(&to.into())?;
    Ok(socket.into())
}

/// The tap of a link on `port` over `interface`, if the adapter has a tap.
fn link_tap(tap: Option<&Arc<dyn Tap>>, port: &str, interface: Option<&str>) -> Option<LinkTap> {
    tap.map(|tap| LinkTap {
        tap: Arc::clone(tap),
        port: port.to_string(),
        interface: interface.map(str::to_string),
    })
}

/// The adapter control port of a test link, and the readers and makers of its values, which
/// the SCE units of `conformance/suite/ac/` declare.
pub struct AdapterControl {
    /// The system port's name.
    pub port: String,
    /// The `link-closed` value of how the implementation ended the link.
    pub link_closed: fn(Closed) -> Message,
    /// The split a `split-next-write` asks for; none for any other message.
    pub split_of: fn(&Message) -> Option<Split>,
}

/// Where a port's connection is.
enum Connection {
    /// The implementation has not dialled yet: the thread that waits for it, which hands the link
    /// it made, and the address that wakes it.
    Accepting {
        link: Receiver<io::Result<StreamLink>>,
        waker: SocketAddr,
        thread: Option<JoinHandle<()>>,
    },
    /// The implementation is dialled at the first send.
    Dial {
        to: SocketAddr,
        from: Option<SocketAddr>,
    },
    /// The link is up.
    Up(StreamLink),
    /// The implementation ended the link.
    Closed,
    /// The link could not be made, or read past its bound.
    Failed,
}

/// One system port of a link or of the TMP channel.
struct Slot {
    name: String,
    /// The implementation's interface the link runs over, a label for the tap.
    interface: Option<String>,
    framing: Framing,
    /// The codec type of what arrives on it.
    inbound: String,
    connection: Connection,
    control: Option<AdapterControl>,
    /// The split the next send on it is written with.
    split: Option<Split>,
}

/// The lower tester's system adapter on a live run.
pub struct LiveAdapter {
    clock: Arc<dyn Clock>,
    tick: Duration,
    tap: Option<Arc<dyn Tap>>,
    events: Sender<Arrival>,
    arrivals: Receiver<Arrival>,
    /// What the links saw and the run has not taken; behind a cell because the run asks for the
    /// next instant through a shared reference.
    held: RefCell<Vec<Arrival>>,
    slots: Vec<Slot>,
    faults: Faults,
}

impl LiveAdapter {
    /// An adapter of no port, on `clock`, that waits at most `tick` for an input before it
    /// answers the run with the clock's instant.
    pub fn new(clock: impl Clock + 'static, tick: Duration) -> Self {
        Self::on(Arc::new(clock), tick, None)
    }

    /// [`Self::new`], with `tap` told of the octets of every link and channel it holds.
    pub fn with_tap(clock: impl Clock + 'static, tick: Duration, tap: impl Tap + 'static) -> Self {
        Self::on(Arc::new(clock), tick, Some(Arc::new(tap)))
    }

    fn on(clock: Arc<dyn Clock>, tick: Duration, tap: Option<Arc<dyn Tap>>) -> Self {
        let (events, arrivals) = mpsc::channel();
        LiveAdapter {
            clock,
            tick,
            tap,
            events,
            arrivals,
            held: RefCell::new(Vec::new()),
            slots: Vec::new(),
            faults: Faults::default(),
        }
    }

    /// What the adapter could not carry out: a handle that outlives the run, which owns the
    /// adapter.
    pub fn faults(&self) -> Faults {
        Arc::clone(&self.faults)
    }

    /// The test link on the system port `port`, made as `end` says, whose batches are of the
    /// codec type `inbound`, and its adapter control port, if the configuration maps one.
    pub fn link(
        &mut self,
        port: impl Into<String>,
        end: LinkEnd,
        inbound: impl Into<String>,
        control: Option<AdapterControl>,
    ) -> io::Result<()> {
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
    ) -> io::Result<()> {
        let port = port.into();
        self.not_held(&port)?;
        let link_end = LinkEnd::of_pixit(end, pixit)?;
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
    ) -> io::Result<()> {
        self.not_held(&port)?;
        if let Some(control) = &control {
            self.not_held(&control.port)?;
        }
        let connection = match end {
            LinkEnd::Dial { to, from } => Connection::Dial { to, from },
            LinkEnd::Accept(listener) => self.accepting(listener, &port, interface.as_deref())?,
        };
        self.slots.push(Slot {
            name: port,
            interface,
            framing: Framing::Batch,
            inbound,
            connection,
            control,
            split: None,
        });
        Ok(())
    }

    /// The channel of the test management protocol on the system port `port`, over the
    /// connected `stream`, whose messages are of the codec type `inbound` and at most `max`
    /// octets.
    pub fn tmp(
        &mut self,
        port: impl Into<String>,
        stream: TcpStream,
        inbound: impl Into<String>,
        max: u32,
    ) -> io::Result<()> {
        let port = port.into();
        self.not_held(&port)?;
        let framing = Framing::TmpFrame { max };
        let link = StreamLink::over(
            stream,
            framing,
            Arc::clone(&self.clock),
            self.slots.len(),
            self.events.clone(),
            link_tap(self.tap.as_ref(), &port, None),
        )?;
        self.slots.push(Slot {
            name: port,
            interface: None,
            framing,
            inbound: inbound.into(),
            connection: Connection::Up(link),
            control: None,
            split: None,
        });
        Ok(())
    }

    /// Refuse a system port the adapter already holds.
    fn not_held(&self, port: &str) -> io::Result<()> {
        let held = self
            .slots
            .iter()
            .any(|slot| slot.name == port || slot.control.as_ref().is_some_and(|c| c.port == port));
        if held {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("the adapter already holds the system port {port}"),
            ));
        }
        Ok(())
    }

    /// A thread that waits for the implementation to dial `listener` and makes the link of the
    /// next slot, on `port` over `interface`, over it.
    fn accepting(
        &self,
        listener: TcpListener,
        port: &str,
        interface: Option<&str>,
    ) -> io::Result<Connection> {
        let mut waker = listener.local_addr()?;
        if waker.ip().is_unspecified() {
            let loopback = match waker.ip() {
                IpAddr::V4(_) => IpAddr::V4(Ipv4Addr::LOCALHOST),
                IpAddr::V6(_) => IpAddr::V6(Ipv6Addr::LOCALHOST),
            };
            waker.set_ip(loopback);
        }
        let (handed, link) = mpsc::channel();
        let clock = Arc::clone(&self.clock);
        let key = self.slots.len();
        let events = self.events.clone();
        let tap = link_tap(self.tap.as_ref(), port, interface);
        let thread = thread::spawn(move || {
            let made = listener.accept().and_then(|(stream, _)| {
                StreamLink::over(stream, Framing::Batch, clock, key, events, tap)
            });
            let _ = handed.send(made);
        });
        Ok(Connection::Accepting {
            link,
            waker,
            thread: Some(thread),
        })
    }

    fn fault(&self, fault: String) {
        self.faults
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(fault);
    }

    /// Bring the link of `key` up if it can be: take the link the implementation's dial made, or
    /// dial the implementation. Why it is not up, otherwise.
    fn settle(&mut self, key: usize) -> Result<(), String> {
        let clock = Arc::clone(&self.clock);
        let events = self.events.clone();
        let tap = self.tap.clone();
        let slot = &mut self.slots[key];
        let name = &slot.name;
        let next = match &mut slot.connection {
            Connection::Up(_) => return Ok(()),
            Connection::Closed => {
                return Err(format!(
                    "system port {name}: a send after the implementation ended the link"
                ))
            }
            Connection::Failed => {
                return Err(format!("system port {name}: a send on a link that failed"))
            }
            Connection::Accepting { link, .. } => match link.try_recv() {
                Ok(Ok(up)) => Ok(up),
                Err(TryRecvError::Empty) => {
                    return Err(format!(
                        "system port {name}: a send before the implementation dialled"
                    ))
                }
                Ok(Err(error)) => Err(format!(
                    "system port {name}: waiting for the implementation's dial failed: {error}"
                )),
                Err(TryRecvError::Disconnected) => Err(format!(
                    "system port {name}: the thread that waited for the implementation's dial ended"
                )),
            },
            Connection::Dial { to, from } => {
                let (to, from) = (*to, *from);
                let tap = link_tap(tap.as_ref(), name, slot.interface.as_deref());
                dial(to, from)
                    .and_then(|stream| {
                        StreamLink::over(stream, slot.framing, clock, key, events, tap)
                    })
                    .map_err(|error| match from {
                        None => format!("system port {name}: dialling {to} failed: {error}"),
                        Some(from) => {
                            format!("system port {name}: dialling {to} from {from} failed: {error}")
                        }
                    })
            }
        };
        match next {
            Ok(link) => {
                slot.connection = Connection::Up(link);
                Ok(())
            }
            Err(why) => {
                slot.connection = Connection::Failed;
                Err(why)
            }
        }
    }

    /// A message on the adapter control port of the link `key`.
    fn control(&mut self, key: usize, crossing: &Crossing) {
        let slot = &mut self.slots[key];
        let Some(control) = &slot.control else {
            return;
        };
        let port = &control.port;
        let fault = match crossing {
            Crossing::Octets { type_name, .. } => format!(
                "system port {port}: carries values, and octets of {type_name} were sent on it"
            ),
            Crossing::Value(message) => match (control.split_of)(message) {
                Some(split) => {
                    slot.split = Some(split);
                    return;
                }
                None => format!(
                    "system port {port}: {} is no message the adapter carries out",
                    message.type_name()
                ),
            },
        };
        self.fault(fault);
    }

    /// The message the run takes of `arrival`, if any.
    fn taken(&mut self, arrival: Arrival) -> Option<(String, Crossing)> {
        let slot = &mut self.slots[arrival.key];
        let fault = match arrival.event {
            LinkEvent::Message { octets } => {
                return Some((
                    slot.name.clone(),
                    Crossing::Octets {
                        type_name: slot.inbound.clone(),
                        octets,
                    },
                ))
            }
            LinkEvent::Closed { how } => {
                slot.connection = Connection::Closed;
                slot.split = None;
                match &slot.control {
                    Some(control) => {
                        return Some((
                            control.port.clone(),
                            Crossing::Value((control.link_closed)(how)),
                        ))
                    }
                    None => format!(
                        "system port {}: the implementation ended it ({how:?}), and no adapter \
                         control port reports it",
                        slot.name
                    ),
                }
            }
            LinkEvent::Overlong { length } => {
                slot.connection = Connection::Failed;
                format!(
                    "system port {}: a frame of {length} octets, past the channel's bound",
                    slot.name
                )
            }
        };
        self.fault(fault);
        None
    }
}

impl SystemAdapter for LiveAdapter {
    fn send(&mut self, system_port: &str, crossing: &Crossing, _now: Instant) {
        let controlled = self.slots.iter().position(|slot| {
            slot.control
                .as_ref()
                .is_some_and(|control| control.port == system_port)
        });
        if let Some(key) = controlled {
            self.control(key, crossing);
            return;
        }
        let Some(key) = self.slots.iter().position(|slot| slot.name == system_port) else {
            self.fault(format!(
                "a send on the system port {system_port}, which the adapter does not hold"
            ));
            return;
        };
        let Crossing::Octets { octets, .. } = crossing else {
            self.fault(format!(
                "system port {system_port}: carries octets, and a value of {} was sent on it",
                crossing.type_name()
            ));
            return;
        };
        if let Err(why) = self.settle(key) {
            self.fault(why);
            return;
        }
        let slot = &mut self.slots[key];
        let split = slot.split.take();
        let Connection::Up(link) = &mut slot.connection else {
            return;
        };
        let refused = match link.write(octets, split) {
            Ok(()) => return,
            Err(WriteRefused::FirstWriteEmpty) => {
                "a split whose first write holds no octet".to_string()
            }
            Err(WriteRefused::SecondWriteEmpty {
                first_octets,
                octets,
            }) => format!(
                "a split after octet {first_octets} of a message of {octets} octets, whose second \
                 write holds no octet"
            ),
            Err(WriteRefused::Overlong { octets, max }) => {
                format!("a message of {octets} octets, past the channel's bound of {max}")
            }
            Err(WriteRefused::Io(error)) => format!("the write failed: {error}"),
        };
        self.fault(format!("system port {system_port}: {refused}"));
    }

    fn next_input(&self) -> Option<Instant> {
        let mut held = self.held.borrow_mut();
        held.extend(self.arrivals.try_iter());
        if held.is_empty() {
            match self.arrivals.recv_timeout(self.tick) {
                Ok(arrival) => held.push(arrival),
                // The adapter holds a sender, so the channel never disconnects.
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {}
            }
        }
        let earliest = held.iter().map(|arrival| arrival.at).min();
        Some(earliest.map_or_else(|| self.clock.now(), instant_of))
    }

    fn take_inputs_due(&mut self, now: Instant) -> Vec<(String, Crossing)> {
        let held = self.held.get_mut();
        held.extend(self.arrivals.try_iter());
        let (mut due, kept): (Vec<Arrival>, Vec<Arrival>) = held
            .drain(..)
            .partition(|arrival| instant_of(arrival.at) <= now);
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
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};

    use std::sync::atomic::{AtomicU64, Ordering};

    use sce_rust_runtime::json::Value;

    use super::*;
    use crate::clock::WallClock;
    use crate::tap::{Direction, TappedLink};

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

    fn split_of(message: &Message) -> Option<Split> {
        message.value_as::<SplitAsked>().map(|asked| asked.0)
    }

    fn control() -> Option<AdapterControl> {
        Some(AdapterControl {
            port: "ac".to_string(),
            link_closed,
            split_of,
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

    fn listener() -> TcpListener {
        TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind loopback")
    }

    /// An adapter whose test link `link` the implementation has dialled, with its control port
    /// `ac`, and the implementation's end of the link.
    fn dialled() -> (LiveAdapter, TcpStream) {
        let listener = listener();
        let address = listener.local_addr().expect("the listener's address");
        let mut adapter = LiveAdapter::new(WallClock::starting_now(), TICK);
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
            let faults = adapter.faults().lock().unwrap().clone();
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
        let adapter = LiveAdapter::new(clock, TICK);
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
        assert_eq!(adapter.slots[0].split, None, "a split is used once");
        adapter.send("link", &octets(BATCH, &message), 0);
        let mut whole = vec![0u8; message.len()];
        peer.read_exact(&mut whole).expect("the next send, whole");
        assert_eq!(whole, message);
        assert_eq!(*adapter.faults().lock().unwrap(), Vec::<String>::new());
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
            *adapter.faults().lock().unwrap(),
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
            adapter.slots[0].split, None,
            "a split held at the close is dropped"
        );
        adapter.send("link", &octets(BATCH, &batch(&[1])), 0);
        assert_eq!(
            *adapter.faults().lock().unwrap(),
            ["system port link: a send after the implementation ended the link"]
        );
    }

    #[test]
    fn what_the_adapter_cannot_carry_out_is_a_fault() {
        let mut adapter = LiveAdapter::new(WallClock::starting_now(), TICK);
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
            *adapter.faults().lock().unwrap(),
            [
                "system port link: a send before the implementation dialled",
                "a send on the system port nowhere, which the adapter does not hold",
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
        let mut adapter = LiveAdapter::new(WallClock::starting_now(), TICK);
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
        let mut adapter = LiveAdapter::new(WallClock::starting_now(), TICK);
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
        let faults = adapter.faults().lock().unwrap().clone();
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
        let mut adapter = LiveAdapter::new(WallClock::starting_now(), TICK);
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
                "system port ut: the implementation ended it (Eof), and no adapter control port \
                 reports it",
            ]
        );
    }

    #[test]
    fn a_tmp_frame_past_the_bound_is_a_fault() {
        let channel = listener();
        let lower = TcpStream::connect(channel.local_addr().unwrap()).unwrap();
        let (mut peer, _) = channel.accept().unwrap();
        let mut adapter = LiveAdapter::new(WallClock::starting_now(), TICK);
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
        let mut adapter = LiveAdapter::new(WallClock::starting_now(), TICK);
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
            assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists);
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
            "the adapter already holds the system port ac"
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
        fn octets(&self, link: &TappedLink, direction: Direction, at: Duration, octets: &[u8]) {
            self.0
                .lock()
                .unwrap()
                .push((link.clone(), direction, at, octets.to_vec()));
        }
    }

    #[test]
    fn a_run_on_a_given_clock_is_answered_and_timed_by_it() {
        let clock = SetClock::default();
        clock.0.store(7_000, Ordering::SeqCst);
        let listener = listener();
        let address = listener.local_addr().unwrap();
        let mut adapter = LiveAdapter::new(clock.clone(), TICK);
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
    fn a_tap_is_told_of_a_link_placed_by_the_pixit_with_its_interface() {
        let implementation = listener();
        let address = implementation.local_addr().unwrap();
        let kept = Kept::default();
        let mut adapter = LiveAdapter::with_tap(WallClock::starting_now(), TICK, kept.clone());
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
        let mut adapter = LiveAdapter::new(WallClock::starting_now(), TICK);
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
        assert_eq!(*adapter.faults().lock().unwrap(), Vec::<String>::new());
        let (_peer, seen) = implementation.accept().expect("the dial");
        assert_eq!(seen, from);
    }

    #[test]
    fn a_held_port_is_refused_before_the_pixit_binds_anything() {
        let somewhere = listener().local_addr().unwrap();
        let mut adapter = LiveAdapter::new(WallClock::starting_now(), TICK);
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
        assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists);
    }
}
