// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zenoh`, a UDP multicast group on the cooperative engine: sessions of upstream's crate
//! (`up_zenoh`) and of wz's on the cooperative engine (`wz_zenoh`) in one process, members of
//! one group on the host's loopback, and what each is handed compared with what two upstream
//! members hand each other.
//!
//! * Two members put to each other, each way, for every pair of crates: each is handed the other's
//!   put, lists the other as one multicast transport, and counts no peer, since zenoh lists the
//!   peers of its unicast transports alone.
//! * A member heard only by its beacons, which then falls silent, as a member of either crate sees
//!   it: a multicast transport while it beacons, still one half a lease after its last beacon,
//!   and gone within two leases of it, as upstream's lease task drops a member that sent nothing
//!   for a whole tick (`io/zenoh-transport/src/multicast/transport.rs` @
//!   `if !c_is_active.swap(false, Ordering::AcqRel) {`). The silent member is no session: its
//!   beacon is an upstream member's own Join, read off the group and written again with upstream's
//!   codec under another id and a lease of a second, so both observers are handed the same bytes.
//!
//! Every scenario first asks the host, by the standard library's sockets alone, whether it
//! delivers a datagram sent to the group on its loopback to a socket joined there. A host that
//! does not fails the test with what its sockets answered: there the members of both crates would
//! be silent alike, and the comparison would measure the host.
//!
//! The scenarios wait on leases and beacons, so the tests of this binary take one lock.

#![cfg(target_os = "linux")]

use std::{
    net::{Ipv4Addr, SocketAddrV4, UdpSocket},
    sync::{mpsc::Receiver, Mutex, MutexGuard},
    time::{Duration, Instant},
};

static LOCK: Mutex<()> = Mutex::new(());

fn serial() -> MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// How long the members of a group have to find each other, by the beacons each sends every
/// `transport/multicast/join_interval` (2.5 s by default), and to hear a put: a guard against a
/// hang, by which no outcome is judged.
const WAIT: Duration = Duration::from_secs(10);

/// The lease the silent member states in its beacons.
const LEASE: Duration = Duration::from_secs(1);

/// How often the silent member beacons while it is heard, well inside its lease.
const BEACON: Duration = Duration::from_millis(200);

/// A member of a group of one of the two crates, as the scenarios drive it.
trait Member {
    /// The member's own id, as the crate writes it.
    fn zid(&self) -> String;
    /// For each transport the member holds to the session `zid` names, whether it is a multicast
    /// one, in the order the member lists them.
    fn transports_to(&self, zid: &str) -> Vec<bool>;
    /// The number of peers the member counts.
    fn peers(&self) -> usize;
    /// Subscribe to `key`, and the payload of each sample.
    fn subscribe(&mut self, key: &str) -> Receiver<Vec<u8>>;
    /// Put `body` on `key`.
    fn put(&self, key: &str, body: &[u8]);
}

macro_rules! member {
    ($name:ident, $z:ident) => {
        mod $name {
            use std::sync::{mpsc, Mutex};

            use $z::{Config, Session, Wait};

            pub struct Node {
                session: Session,
                /// The subscribers the scenario declared, held to its end.
                held: Vec<Box<dyn std::any::Any>>,
            }

            /// A peer that listens on the multicast group `group` alone, dials nothing and scouts
            /// for nobody.
            pub fn open(group: &str) -> Node {
                let config = Config::from_json5(&format!(
                    r#"{{ mode: "peer",
                          listen: {{ endpoints: ["{group}"] }},
                          connect: {{ endpoints: [] }},
                          scouting: {{ multicast: {{ enabled: false }} }} }}"#
                ))
                .expect("a configuration zenoh reads");
                Node {
                    session: $z::open(config).wait().expect("opens"),
                    held: Vec::new(),
                }
            }

            impl super::Member for Node {
                fn zid(&self) -> String {
                    self.session.zid().to_string()
                }

                fn transports_to(&self, zid: &str) -> Vec<bool> {
                    self.session
                        .info()
                        .transports()
                        .wait()
                        .filter(|transport| transport.zid().to_string() == zid)
                        .map(|transport| transport.is_multicast())
                        .collect()
                }

                fn peers(&self) -> usize {
                    self.session.info().peers_zid().wait().count()
                }

                fn subscribe(&mut self, key: &str) -> mpsc::Receiver<Vec<u8>> {
                    let (sender, told) = mpsc::channel();
                    let sender = Mutex::new(sender);
                    let subscriber = self
                        .session
                        .declare_subscriber(key)
                        .callback(move |sample| {
                            let _ = sender
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .send(sample.payload().to_bytes().into_owned());
                        })
                        .wait()
                        .expect("declares");
                    self.held.push(Box::new(subscriber));
                    told
                }

                fn put(&self, key: &str, body: &[u8]) {
                    self.session.put(key, body.to_vec()).wait().expect("puts");
                }
            }
        }
    };
}

member!(up, up_zenoh);
member!(wz, wz_zenoh);

/// The crate a member of the scenario is of.
#[derive(Clone, Copy, Debug)]
enum Crate {
    Up,
    Wz,
}

fn open(of: Crate, group: &str) -> Box<dyn Member> {
    match of {
        Crate::Up => Box::new(up::open(group)),
        Crate::Wz => Box::new(wz::open(group)),
    }
}

/// Every pair of crates, the first member first.
const PAIRS: [(Crate, Crate); 4] = [
    (Crate::Up, Crate::Up),
    (Crate::Up, Crate::Wz),
    (Crate::Wz, Crate::Up),
    (Crate::Wz, Crate::Wz),
];

/// A UDP port nothing is bound to, that no call of this function gives twice (see
/// `../differential-shm/tests/zenoh_transport_shm.rs`).
fn free_group_port() -> u16 {
    use std::sync::atomic::{AtomicU16, Ordering};
    static NEXT: AtomicU16 = AtomicU16::new(0);
    loop {
        let offset = NEXT.fetch_add(1, Ordering::Relaxed);
        let port = 41_000 + ((std::process::id() % 4_000) as u16 + offset) % 9_000;
        if UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port)).is_ok() {
            return port;
        }
    }
}

/// A group of the scenario's own on the host's loopback interface, once the host is seen to
/// deliver a datagram sent to it there to a socket joined to it: the CONTROL that tells a host
/// that carries no multicast on its loopback from a member that hears nothing. On the loopback the
/// datagrams stay on the host, where a firewall that drops inbound multicast on a NIC never sees
/// them, and both crates' members bind to it by the endpoint's `iface`.
fn delivering_group() -> (String, SocketAddrV4) {
    let address = SocketAddrV4::new(Ipv4Addr::new(224, 0, 0, 233), free_group_port());
    let delivered = (|| -> std::io::Result<Vec<u8>> {
        let joined = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, address.port()))?;
        joined.join_multicast_v4(address.ip(), &Ipv4Addr::LOCALHOST)?;
        joined.set_read_timeout(Some(Duration::from_secs(2)))?;
        // Bound to the loopback's address, the datagram to the group leaves by the loopback.
        let sender = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
        sender.send_to(b"control", address)?;
        let mut read = [0u8; 16];
        let (len, _) = joined.recv_from(&mut read)?;
        Ok(read[..len].to_vec())
    })();
    match delivered {
        Ok(read) if read == b"control" => (format!("udp/{address}#iface=127.0.0.1"), address),
        other => panic!(
            "CONTROL: this host does not deliver a datagram sent to {address} on its loopback to \
             a socket joined there ({other:?}), so no member of a group on it can hear another"
        ),
    }
}

/// Whether `holds` holds within `within`, asked every twentieth of a second.
fn within(within: Duration, holds: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + within;
    loop {
        if holds() {
            return true;
        }
        if Instant::now() > deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// What a put `from` makes on `key` hands a subscriber `to` declares on it, said in a way that
/// does not depend on the crates. A member hears nothing of another before it has heard its
/// beacon, so the put is made again each tenth of a second until one is heard.
fn heard(from: &dyn Member, to: &mut dyn Member, key: &str) -> &'static str {
    let told = to.subscribe(key);
    let deadline = Instant::now() + WAIT;
    while Instant::now() < deadline {
        from.put(key, key.as_bytes());
        if let Ok(payload) = told.recv_timeout(Duration::from_millis(100)) {
            return if payload == key.as_bytes() {
                "handed the put"
            } else {
                "handed other bytes"
            };
        }
    }
    "never handed the put"
}

/// The transports a member holds to another, said in a way that does not depend on the crates.
fn described(transports: &[bool]) -> String {
    if transports.is_empty() {
        return "no transport".to_owned();
    }
    transports
        .iter()
        .map(|&multicast| if multicast { "multicast" } else { "unicast" })
        .collect::<Vec<_>>()
        .join(", ")
}

/// A member of `first` and then one of `second` that join one group, putting to each other each
/// way; what each was handed and what each holds of the other, in order.
fn round_trip(first: Crate, second: Crate, tag: &str) -> Vec<String> {
    let (group, _) = delivering_group();
    let mut one = open(first, &group);
    let mut other = open(second, &group);
    let mut out = vec![
        format!(
            "the second, of the first's put: {}",
            heard(&*one, &mut *other, &format!("diff/coop/{tag}/there"))
        ),
        format!(
            "the first, of the second's put: {}",
            heard(&*other, &mut *one, &format!("diff/coop/{tag}/back"))
        ),
    ];
    for (name, holder, held) in [("first", &one, &other), ("second", &other, &one)] {
        let zid = held.zid();
        within(WAIT, || !holder.transports_to(&zid).is_empty());
        out.push(format!(
            "the {name} holds to the other: {}",
            described(&holder.transports_to(&zid))
        ));
        out.push(format!("the {name} counts {} peers", holder.peers()));
    }
    out
}

/// What two upstream members of a group do: the reference every pair of crates is held to.
const ROUND_TRIP: [&str; 6] = [
    "the second, of the first's put: handed the put",
    "the first, of the second's put: handed the put",
    "the first holds to the other: multicast",
    "the first counts 0 peers",
    "the second holds to the other: multicast",
    "the second counts 0 peers",
];

#[test]
fn two_members_of_a_group_hear_each_other_as_two_upstream_members_do() {
    let _g = serial();
    let reference = round_trip(Crate::Up, Crate::Up, "up-up");
    assert_eq!(
        reference, ROUND_TRIP,
        "two upstream members of a group on this host"
    );
    for (first, second) in &PAIRS[1..] {
        let tag = format!("{first:?}-{second:?}").to_lowercase();
        assert_eq!(
            round_trip(*first, *second, &tag),
            reference,
            "{first:?} joining first, {second:?} second"
        );
    }
}

/// A socket joined to `group` on the loopback beside the members on it, sharing its port with
/// them as upstream's member binds it (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @
/// `.set_reuse_port(true)`).
fn group_reader(group: SocketAddrV4) -> std::io::Result<UdpSocket> {
    use socket2::{Domain, Protocol, Socket, Type};

    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_reuse_address(true)?;
    socket.set_reuse_port(true)?;
    socket.bind(&std::net::SocketAddr::from((Ipv4Addr::UNSPECIFIED, group.port())).into())?;
    socket.join_multicast_v4(group.ip(), &Ipv4Addr::LOCALHOST)?;
    socket.set_read_timeout(Some(Duration::from_millis(200)))?;
    Ok(socket.into())
}

/// The Join an upstream member beacons on a group of the loopback, read off the group and decoded
/// with upstream's codec. A member's datagram holds its batch with no header (the group compresses
/// nothing by default) and a beacon is a batch of the one message.
fn upstream_beacon() -> up_protocol::transport::Join {
    use up_buffers::reader::HasReader;
    use up_codec::{RCodec, Zenoh080};
    use up_protocol::transport::{TransportBody, TransportMessage};

    let (group, address) = delivering_group();
    let reader = group_reader(address).expect("a socket joined to the group");
    let _member = up::open(&group);
    let deadline = Instant::now() + WAIT;
    let mut datagram = vec![0u8; 65_536];
    while Instant::now() < deadline {
        let Ok((len, _)) = reader.recv_from(&mut datagram) else {
            continue;
        };
        let read: Result<TransportMessage, _> =
            Zenoh080::new().read(&mut (&datagram[..len]).reader());
        if let Ok(TransportMessage {
            body: TransportBody::Join(join),
            ..
        }) = read
        {
            return join;
        }
    }
    panic!("an upstream member sent no Join on {group} within {WAIT:?}");
}

/// The beacon of the silent member, `template` under another id and a lease of [`LEASE`],
/// written with upstream's codec, and the id as a session writes it.
fn silent_beacon(template: up_protocol::transport::Join) -> (Vec<u8>, String) {
    use up_buffers::writer::HasWriter;
    use up_codec::{WCodec, Zenoh080};
    use up_protocol::{core::ZenohIdProto, transport::TransportMessage};

    let zid = ZenohIdProto::try_from([0xd5u8, 0xc0, 0x5e, 0x1e]).expect("an id");
    let written = zid.to_string();
    let join = up_protocol::transport::Join {
        zid,
        lease: LEASE,
        ..template
    };
    let mut beacon = Vec::new();
    Zenoh080::new()
        .write(&mut (&mut beacon).writer(), &TransportMessage::from(join))
        .expect("the codec writes a Join");
    (beacon, written)
}

/// A member of `observer` that joins a group, and what it holds of the silent member there: while
/// the silent member beacons, after two leases and a half of beacons (the CONTROL that a member
/// heard does not go), half a lease after its last beacon, and two leases and a second after it.
fn silent_member(observer: Crate, beacon: &[u8], zid: &str) -> Vec<String> {
    use socket2::{Domain, Protocol, Socket, Type};

    let (group, address) = delivering_group();
    let watching = open(observer, &group);
    let sender = (|| -> std::io::Result<Socket> {
        let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
        socket.set_multicast_if_v4(&Ipv4Addr::LOCALHOST)?;
        socket.bind(&std::net::SocketAddr::from((Ipv4Addr::LOCALHOST, 0)).into())?;
        Ok(socket)
    })()
    .expect("a socket that sends to the group by the loopback");
    let to = socket2::SockAddr::from(std::net::SocketAddr::from(address));
    let mut last = Instant::now();
    let mut send = || {
        sender.send_to(beacon, &to).expect("sends the beacon");
        last = Instant::now();
    };

    let deadline = Instant::now() + WAIT;
    while Instant::now() < deadline && watching.transports_to(zid).is_empty() {
        send();
        std::thread::sleep(BEACON);
    }
    let mut out = vec![format!(
        "while it beacons: {}",
        described(&watching.transports_to(zid))
    )];
    let beaconing = Instant::now() + LEASE * 5 / 2;
    while Instant::now() < beaconing {
        send();
        std::thread::sleep(BEACON);
    }
    out.push(format!(
        "after two leases and a half of beacons: {}",
        described(&watching.transports_to(zid))
    ));
    let last = last;
    std::thread::sleep((last + LEASE / 2).saturating_duration_since(Instant::now()));
    out.push(format!(
        "half a lease after its last beacon: {}",
        described(&watching.transports_to(zid))
    ));
    let bound = last + LEASE * 2 + Duration::from_secs(1);
    let gone = within(bound.saturating_duration_since(Instant::now()), || {
        watching.transports_to(zid).is_empty()
    });
    out.push(format!(
        "two leases and a second after its last beacon: {}",
        if gone { "gone" } else { "still held" }
    ));
    out
}

/// What an upstream member holds of the silent member: the reference each crate is held to.
const SILENT_MEMBER: [&str; 4] = [
    "while it beacons: multicast",
    "after two leases and a half of beacons: multicast",
    "half a lease after its last beacon: multicast",
    "two leases and a second after its last beacon: gone",
];

#[test]
fn a_member_that_falls_silent_leaves_by_its_lease_as_an_upstream_member_sees_it_leave() {
    let _g = serial();
    let (beacon, zid) = silent_beacon(upstream_beacon());
    let reference = silent_member(Crate::Up, &beacon, &zid);
    assert_eq!(
        reference, SILENT_MEMBER,
        "an upstream member watching a member that falls silent on this host"
    );
    assert_eq!(
        silent_member(Crate::Wz, &beacon, &zid),
        reference,
        "wz's member watching the same member"
    );
}
