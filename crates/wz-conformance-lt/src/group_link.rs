// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The lower tester's membership of a multicast group.
//!
//! The link is two sockets, as the implementations' are: one that is a member of the group and
//! reads, and one that writes to the group from an address of its own. A datagram is a whole
//! batch, without the length a stream link has before it. The group gives the lower tester its
//! own datagrams too; they are known by the address they come from, and are neither told to the
//! run nor to a tap. Whatever else arrives is taken for the implementation's, so the group is
//! joined by nobody but the two ends.
//!
//! The link is a member from the moment it is made. Nobody ends a group, so it has no close: a
//! read the host fails is the test system's failure ([`Heard::Unread`]). A datagram the network
//! or a full socket loses is not known to be lost.

use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV6, UdpSocket};
use std::ops::RangeInclusive;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use socket2::{Domain, Protocol, Socket, Type};

use crate::cancel::Cancel;
use crate::clock::Clock;
use crate::fault::HostError;
use crate::pixit::Group;
use crate::stream_link::{Arrival, Heard, LinkEvent, Split, Tapping, WriteRefused};
use crate::tap::{Carrier, Direction, LinkTap};

/// How long a read waits on the host before it looks whether the link is still held. No host lets
/// another thread end a read of a socket that has no connection.
const READ_STEP: Duration = Duration::from_millis(5);

/// The lower tester's end of a link that is a multicast group.
pub struct GroupLink {
    /// The socket that writes, connected to the group.
    writer: UdpSocket,
    clock: Arc<dyn Clock>,
    tapping: Option<Tapping>,
    /// How many datagrams were written.
    written: u64,
    dropped: Arc<AtomicBool>,
    reader: Option<JoinHandle<()>>,
}

impl GroupLink {
    /// A member of `group`, whose arrivals go to `events` tagged `key`, timed by `clock`, and
    /// whose datagrams `tap` is told of. It reads nothing more once `cancel` is given.
    pub fn joined(
        group: &Group,
        clock: Arc<dyn Clock>,
        key: usize,
        events: Sender<Heard>,
        tap: Option<LinkTap>,
        cancel: &Cancel,
    ) -> io::Result<Self> {
        let member = member_of(group)?;
        member.set_read_timeout(Some(READ_STEP))?;
        let writer = writer_to(group)?;
        let own = writer.local_addr()?;
        let to = group.address();
        let tapping = tap
            .clone()
            .map(|tap| Tapping::on(tap, Carrier::Udp, (own, to), key, events.clone()));
        let dropped = Arc::new(AtomicBool::new(false));
        let reading = Reading {
            member,
            own,
            group: to,
            clock: Arc::clone(&clock),
            tap,
            key,
            events,
            dropped: Arc::clone(&dropped),
            cancel: cancel.clone(),
        };
        let reader = thread::spawn(move || reading.read());
        Ok(GroupLink {
            writer,
            clock,
            tapping,
            written: 0,
            dropped,
            reader: Some(reader),
        })
    }

    /// Write `message` to the group as one datagram: the count of it, as one a tap of the link is
    /// told of. A split sends nothing.
    pub fn write(
        &mut self,
        message: &[u8],
        split: Option<Split>,
    ) -> Result<RangeInclusive<u64>, WriteRefused> {
        if split.is_some() {
            return Err(WriteRefused::Datagram);
        }
        let at = self.clock.elapsed();
        self.writer
            .send(message)
            .map_err(|error| WriteRefused::Ungrouped(HostError::from(error)))?;
        let count = self.written;
        self.written += 1;
        if let Some(tapping) = &self.tapping {
            tapping.hand(Direction::ToImplementation, at, message);
        }
        Ok(count..=count)
    }
}

impl Drop for GroupLink {
    fn drop(&mut self) {
        self.dropped.store(true, Ordering::Relaxed);
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

/// The reading half of a link.
struct Reading {
    member: UdpSocket,
    /// The address the lower tester's own datagrams come from.
    own: SocketAddr,
    group: SocketAddr,
    clock: Arc<dyn Clock>,
    tap: Option<LinkTap>,
    key: usize,
    events: Sender<Heard>,
    dropped: Arc<AtomicBool>,
    cancel: Cancel,
}

impl Reading {
    /// Read datagrams into the events until the link is dropped or cancelled.
    fn read(self) {
        let mut buffer = vec![0u8; usize::from(u16::MAX)];
        let mut pieces = 0;
        while !self.dropped.load(Ordering::Relaxed) && !self.cancel.is_cancelled() {
            let (length, from) = match self.member.recv_from(&mut buffer) {
                Ok(read) => read,
                Err(error) if waits_on(&error) => continue,
                Err(error) => {
                    let _ = self
                        .events
                        .send(Heard::Unread(self.key, HostError::from(error)));
                    return;
                }
            };
            let at = self.clock.elapsed();
            // An IPv6 address the host gives may carry a scope the other does not.
            if (from.ip(), from.port()) == (self.own.ip(), self.own.port()) {
                continue;
            }
            let octets = &buffer[..length];
            if let Some(tap) = self.tap.clone() {
                let ends = (self.group, from);
                let events = self.events.clone();
                Tapping::on(tap, Carrier::Udp, ends, self.key, events).hand(
                    Direction::FromImplementation,
                    at,
                    octets,
                );
            }
            let arrival = Arrival {
                key: self.key,
                at,
                event: LinkEvent::Message {
                    octets: octets.to_vec(),
                    pieces: pieces..=pieces,
                },
            };
            if self.events.send(Heard::Link(arrival)).is_err() {
                return;
            }
            pieces += 1;
        }
    }
}

/// Whether a read that failed with `error` only found nothing within its step.
fn waits_on(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted
    )
}

fn udp(domain: Domain) -> io::Result<Socket> {
    Socket::new(domain, Type::DGRAM, Some(Protocol::UDP))
}

/// A socket that is a member of `group`, beside any other member of this host.
fn member_of(group: &Group) -> io::Result<UdpSocket> {
    let address = group.address();
    let member = udp(Domain::for_address(address))?;
    member.set_reuse_address(true)?;
    // Bound to the group, a socket reads no datagram of another on the same port. Windows binds
    // to no group.
    let at = match group {
        Group::V4 { group, .. } if cfg!(windows) => {
            SocketAddr::from((Ipv4Addr::UNSPECIFIED, group.port()))
        }
        Group::V6 { group, .. } if cfg!(windows) => {
            SocketAddr::from((Ipv6Addr::UNSPECIFIED, group.port()))
        }
        Group::V4 { .. } => address,
        Group::V6 { group, interface } => scoped(group, *interface),
    };
    member.bind(&at.into())?;
    match group {
        Group::V4 { group, interface } => member.join_multicast_v4(group.ip(), interface)?,
        Group::V6 { group, interface } => member.join_multicast_v6(group.ip(), *interface)?,
    }
    Ok(member.into())
}

/// A socket that writes to `group` from its interface. It is connected, so the host has chosen the
/// address its datagrams come from.
fn writer_to(group: &Group) -> io::Result<UdpSocket> {
    let writer = udp(Domain::for_address(group.address()))?;
    let to = match group {
        Group::V4 { interface, .. } => {
            writer.set_multicast_if_v4(interface)?;
            group.address()
        }
        Group::V6 { group, interface } => {
            writer.set_multicast_if_v6(*interface)?;
            scoped(group, *interface)
        }
    };
    writer.connect(&to.into())?;
    Ok(writer.into())
}

/// The address of `group` on the interface of the index `interface`.
fn scoped(group: &SocketAddrV6, interface: u32) -> SocketAddr {
    SocketAddrV6::new(*group.ip(), group.port(), 0, interface).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_read_that_found_nothing_goes_on_and_one_the_host_failed_does_not() {
        for kind in [io::ErrorKind::WouldBlock, io::ErrorKind::TimedOut] {
            assert!(waits_on(&io::Error::from(kind)), "{kind}");
        }
        assert!(!waits_on(&io::Error::from(io::ErrorKind::NetworkDown)));
    }

    #[test]
    fn an_ipv6_group_is_written_with_the_scope_of_its_interface() {
        let group = SocketAddrV6::new("ff02::224".parse().unwrap(), 7446, 0, 0);
        assert_eq!(scoped(&group, 2).to_string(), "[ff02::224%2]:7446");
    }
}
