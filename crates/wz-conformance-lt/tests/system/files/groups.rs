// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The multicast group a link of the lower tester is a member of. A group here is a test's own, on
//! a port the kernel picked and the test holds, joined on the loopback interface alone. The tests
//! are Linux's, whose loopback carries a group.

use std::io;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sce_rust_runtime::json::Value;
use sce_rust_runtime::test::{Crossing, Instant, Message, SystemAdapter};
use wz_conformance_lt::adapter::{AdapterControl, Asked, LinkEnd};
use wz_conformance_lt::cancel::Cancel;
use wz_conformance_lt::clock::{Clock, WallClock};
use wz_conformance_lt::fault::{Opening, Unmade};
use wz_conformance_lt::group_link::GroupLink;
use wz_conformance_lt::pixit::{ComponentEnd, Group, TestLinkPixit};
use wz_conformance_lt::stream_link::{Heard, HeardBy, LinkEvent, Split, WriteRefused};
use wz_conformance_lt::tap::{Carrier, Direction, LinkTap, Tap, TappedLink};
use wz_host_test_support::stall::until;

use crate::world::{closed, environment, octets, said, started, KEY};

const ADDRESS: Ipv4Addr = Ipv4Addr::new(239, 255, 77, 37);
const ON: Ipv4Addr = Ipv4Addr::LOCALHOST;

/// A tap that keeps what it is told, and of which link.
#[derive(Default)]
struct Told(Mutex<Vec<(TappedLink, Direction, Vec<u8>)>>);

impl Tap for Told {
    fn octets(
        &self,
        link: &TappedLink,
        direction: Direction,
        _at: Duration,
        octets: &[u8],
    ) -> io::Result<()> {
        let mut told = self.0.lock().expect("a tap that did not panic");
        told.push((link.clone(), direction, octets.to_vec()));
        Ok(())
    }
}

/// The implementation's membership of a group of the test's own.
struct Implementation {
    /// The group's port on the address of the interface, which a member of the group binds none of.
    _held: UdpSocket,
    group: SocketAddrV4,
    /// The socket it writes to the group from.
    writer: UdpSocket,
    /// Another member, which hears what the lower tester writes.
    member: GroupLink,
    heard: Receiver<Heard>,
}

fn member(group: &Group, tap: Option<LinkTap>) -> (GroupLink, Receiver<Heard>) {
    member_on(Arc::new(WallClock::starting_now()), group, tap)
}

/// The member of [`member`], timed by `clock`.
fn member_on(
    clock: Arc<dyn Clock>,
    group: &Group,
    tap: Option<LinkTap>,
) -> (GroupLink, Receiver<Heard>) {
    let (events, heard) = mpsc::channel();
    let to = HeardBy {
        key: KEY,
        events,
        most: usize::MAX,
    };
    let link = GroupLink::joined(group, clock, to, tap, &Cancel::default());
    (link.expect("a member of the group"), heard)
}

impl Implementation {
    fn new() -> Self {
        let held = UdpSocket::bind((ON, 0)).expect("a port on the loopback");
        let port = held.local_addr().expect("the held address").port();
        let group = SocketAddrV4::new(ADDRESS, port);
        let writer = UdpSocket::bind((ON, 0)).expect("a socket on the loopback");
        let (member, heard) = member(
            &Group::V4 {
                group,
                interface: ON,
            },
            None,
        );
        Self {
            _held: held,
            group,
            writer,
            member,
            heard,
        }
    }

    fn group(&self) -> Group {
        Group::V4 {
            group: self.group,
            interface: ON,
        }
    }

    fn writes(&self, message: &[u8]) {
        let sent = self.writer.send_to(message, self.group);
        assert_eq!(sent.expect("a datagram to the group"), message.len());
    }
}

/// The next message a link heard, and the count of its datagram.
fn next(heard: &Receiver<Heard>) -> (Vec<u8>, u64) {
    let said = until("a datagram of the group", || heard.try_recv().ok());
    let Heard::Link(arrival) = said else {
        panic!("{said:?} is no arrival");
    };
    assert_eq!(arrival.key, KEY);
    let LinkEvent::Message { octets, pieces } = arrival.event else {
        panic!("{:?} is no message", arrival.event);
    };
    assert_eq!(pieces.start(), pieces.end(), "a datagram is read whole");
    (octets, *pieces.start())
}

/// The lower tester's own datagram comes back to it before the implementation's, which is the first
/// it hears, and the first of its count.
#[test]
fn a_datagram_crosses_whole_each_way_and_its_own_is_not_heard() {
    let implementation = Implementation::new();
    let told = Arc::new(Told::default());
    let tap = LinkTap {
        tap: told.clone(),
        port: "link".to_string(),
        interface: Some("lo".to_string()),
    };
    let (mut link, heard) = member(&implementation.group(), Some(tap));
    assert_eq!(link.write(&[1, 2, 3], None), Ok(0..=0));
    assert_eq!(link.write(&[4], None), Ok(1..=1));
    assert_eq!(next(&implementation.heard), (vec![1, 2, 3], 0));
    assert_eq!(next(&implementation.heard), (vec![4], 1));
    implementation.writes(&[5, 6]);
    implementation.writes(&[7]);
    assert_eq!(next(&heard), (vec![5, 6], 0));
    assert_eq!(next(&heard), (vec![7], 1));

    let told = told.0.lock().expect("a tap that did not panic");
    let crossed: Vec<(Direction, &[u8])> = told
        .iter()
        .map(|(_, way, octets)| (*way, &octets[..]))
        .collect();
    assert_eq!(
        crossed,
        [
            (Direction::ToImplementation, &[1, 2, 3][..]),
            (Direction::ToImplementation, &[4]),
            (Direction::FromImplementation, &[5, 6]),
            (Direction::FromImplementation, &[7]),
        ]
    );
    let group = SocketAddr::V4(implementation.group);
    let (to, from) = (&told[0].0, &told[2].0);
    assert_eq!(
        (to.port.as_str(), to.interface.as_deref()),
        ("link", Some("lo"))
    );
    assert_eq!((to.carrier, from.carrier), (Carrier::Udp, Carrier::Udp));
    assert_eq!((to.local.ip(), to.peer), (ON.into(), group));
    let writer = implementation.writer.local_addr().expect("its address");
    assert_eq!((from.local, from.peer), (group, writer));
}

#[test]
fn a_split_of_a_datagram_sends_nothing() {
    let mut implementation = Implementation::new();
    let split = Split {
        first_octets: 1,
        gap: Duration::ZERO,
    };
    let (_other, heard) = member(&implementation.group(), None);
    let refused = implementation.member.write(&[1, 2], Some(split));
    assert_eq!(refused, Err(WriteRefused::Datagram));
    assert_eq!(implementation.member.write(&[3], None), Ok(0..=0));
    assert_eq!(next(&heard), (vec![3], 0));
}

/// A clock that begins as it is asked a second time whether it has.
#[derive(Default)]
struct BegunAfterOne(AtomicBool);

impl Clock for BegunAfterOne {
    fn elapsed(&self) -> Duration {
        Duration::ZERO
    }

    fn begun(&self) -> Option<Duration> {
        let asked = self.0.swap(true, Ordering::SeqCst);
        asked.then_some(Duration::ZERO)
    }
}

/// The link reads the first datagram before its run has started and the second one after.
#[test]
fn a_datagram_of_before_the_start_is_told_to_nobody() {
    let implementation = Implementation::new();
    let told = Arc::new(Told::default());
    let tap = LinkTap {
        tap: told.clone(),
        port: "link".to_string(),
        interface: None,
    };
    let clock = Arc::new(BegunAfterOne::default());
    let (_link, heard) = member_on(clock, &implementation.group(), Some(tap));
    implementation.writes(&[1]);
    implementation.writes(&[2]);
    assert_eq!(next(&heard), (vec![2], 0));
    let told = told.0.lock().expect("a tap that did not panic");
    let octets: Vec<&[u8]> = told.iter().map(|(_, _, octets)| &octets[..]).collect();
    assert_eq!(octets, [[2]]);
}

/// The reading of a group is not held: the hold is a failure, and no link is asked for it.
#[test]
fn a_hold_of_a_group_is_a_failure() {
    struct Held;
    let implementation = Implementation::new();
    let mut adapter = started(environment(None));
    let control = AdapterControl {
        port: "ac".to_string(),
        link_closed: |_| panic!("nobody ends a group"),
        asked_of: |message| message.value_as::<Held>().map(|_| Asked::Hold(true)),
    };
    let end = LinkEnd::Group(implementation.group());
    adapter
        .link("link", end, "Batch", Some(control))
        .expect("the group is joined");
    let hold = Message::new("ac.hold", Held, "AcHold", |_| Value::Null);
    assert_eq!(
        said(adapter.send("ac", &Crossing::Value(hold), 0)),
        "adapter-failed: system port 'ac': a hold of the reading of a multicast group"
    );
}

/// Each message to a group is a datagram: the first of a join is a failure and is not sent, and the
/// next one would be sent as ever.
#[test]
fn a_join_of_messages_to_a_group_is_a_failure() {
    struct Join;
    let implementation = Implementation::new();
    let mut adapter = started(environment(None));
    let control = AdapterControl {
        port: "ac".to_string(),
        link_closed: |_| panic!("nobody ends a group"),
        asked_of: |message| message.value_as::<Join>().map(|_| Asked::Join(1)),
    };
    let end = LinkEnd::Group(implementation.group());
    adapter
        .link("link", end, "Batch", Some(control))
        .expect("the group is joined");
    let join = Message::new("ac.join", Join, "AcJoin", |_| Value::Null);
    assert_eq!(adapter.send("ac", &Crossing::Value(join), 0), Ok(()));
    assert_eq!(
        said(adapter.send("link", &octets("Batch", &[1]), 0)),
        "adapter-failed: system port 'link': a join of messages to a multicast group"
    );
    assert_eq!(adapter.send("link", &octets("Batch", &[2]), 0), Ok(()));
    assert_eq!(next(&implementation.heard), (vec![2], 0));
    assert_eq!(closed(adapter), Ok(()));
}

/// Nobody ends a group: the ask is a failure, and the link stands.
#[test]
fn an_end_of_a_group_is_a_failure() {
    struct End;
    let implementation = Implementation::new();
    let mut adapter = started(environment(None));
    let control = AdapterControl {
        port: "ac".to_string(),
        link_closed: |_| panic!("nobody ends a group"),
        asked_of: |message| message.value_as::<End>().map(|_| Asked::Close),
    };
    let end = LinkEnd::Group(implementation.group());
    adapter
        .link("link", end, "Batch", Some(control))
        .expect("the group is joined");
    let close = Message::new("ac.close", End, "AcClose", |_| Value::Null);
    assert_eq!(
        said(adapter.send("ac", &Crossing::Value(close), 0)),
        "adapter-failed: system port 'ac': an end of a multicast group"
    );
    assert_eq!(adapter.send("link", &octets("Batch", &[1]), 0), Ok(()));
}

#[test]
fn a_message_no_datagram_holds_is_not_sent() {
    let mut implementation = Implementation::new();
    let refused = implementation.member.write(&[0; 65536], None);
    assert!(
        matches!(refused, Err(WriteRefused::Ungrouped(_))),
        "{refused:?}"
    );
    assert_eq!(implementation.member.write(&[1], None), Ok(0..=0));
}

/// A run's link is a member of the group before the run sends or waits.
#[test]
fn an_adapter_s_group_link_is_placed_by_the_pixit() {
    let implementation = Implementation::new();
    let mut adapter = started(environment(None));
    let pixit = TestLinkPixit {
        group_locator: Some(format!("udp/{}#iface=lo", implementation.group)),
        group_interface: Some(ON.to_string()),
        ..TestLinkPixit::default()
    };
    adapter
        .pixit_link("link", ComponentEnd::Group, &pixit, "Batch", None)
        .expect("the group is joined");
    implementation.writes(&[1]);
    let taken = until("the input of the run", || {
        let due = adapter.take_inputs_due(Instant::MAX);
        due.expect("no failure").pop()
    });
    let (
        port,
        Crossing::Octets {
            type_name,
            octets: read,
        },
    ) = taken
    else {
        panic!("{taken:?} is no message of a codec");
    };
    assert_eq!((port.as_str(), type_name.as_str()), ("link", "Batch"));
    assert_eq!(read, [1]);
    assert_eq!(adapter.send("link", &octets("Batch", &[2]), 0), Ok(()));
    assert_eq!(next(&implementation.heard), (vec![1], 0));
    assert_eq!(next(&implementation.heard), (vec![2], 1));
    let why = said(adapter.send("link", &octets("Batch", &[0; 65536]), 0));
    assert!(
        why.starts_with("test-link-unavailable: system port 'link': "),
        "{why}"
    );
}

/// 192.0.2.1 is of a network of documentation, and no interface has it.
#[test]
fn a_group_on_no_interface_of_the_host_is_not_joined() {
    let group = Group::V4 {
        group: SocketAddrV4::new(ADDRESS, 0),
        interface: Ipv4Addr::new(192, 0, 2, 1),
    };
    let mut adapter = started(environment(None));
    let refused = adapter
        .link("link", LinkEnd::Group(group), "Batch", None)
        .expect_err("no interface has the address");
    assert_eq!(refused.what, Opening::Link("link".to_string()));
    assert!(
        matches!(refused.why, Unmade::Unjoined { group: of, .. } if of == group),
        "{refused:?}"
    );
}
