// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! lwIP's half of the multicast group session: [`LwipGroupTransport`] implements the engine's
//! [`GroupTransport`] (pump lwIP's input path, read the carrier, multicast through a
//! [`LwipMulticastDriver`], take a datagram from it with its source).

use core::borrow::BorrowMut;
use core::net::{IpAddr, Ipv4Addr, SocketAddr};
use core::ops::Deref;

use wz_runtime_coop::group_transport::{GroupSend, GroupTransport};
use wz_session_core::group_locator::sent_by_own;

use crate::datagram::LOSS_ROWS;
use crate::rx_sockets::{SessionMulticastRxSocket, SESSION_MULTICAST_RX_SLOT_SIZE};
use crate::{Datagram, LwipLink};

/// The MCU multicast I/O seam: a [`SessionMulticastRxSocket`] (joined to the
/// group at bind) plus the group `(addr, port)` the loop multicasts to. The
/// multicast counterpart of a unicast link's socket ([`crate::datagram::LwipDatagram`],
/// whose link carries the retargetable unicast peer): here the destination is the
/// fixed group, so the loop owns the socket exclusively (no `Rc<RefCell>` — single-task, one
/// consumer) and `send_to_group` / `try_recv` are direct `&mut` calls.
pub struct LwipMulticastDriver {
    socket: SessionMulticastRxSocket,
    group: u32,
    port: u16,
}

impl LwipMulticastDriver {
    /// Wrap a bound multicast socket with its group destination. `group` /
    /// `port` are the locator the JOIN beacon + data frames multicast to —
    /// the same `(group, port)` passed to
    /// `crate::rx_sockets::bind_session_multicast_rx` (or its `_in` form
    /// under `static-link-storage`) so TX and the joined RX membership match.
    pub fn new(socket: SessionMulticastRxSocket, group: u32, port: u16) -> Self {
        Self {
            socket,
            group,
            port,
        }
    }

    /// Multicast one datagram to the group. Best-effort like the AP loop's
    /// JOIN / data emit (a failed send is non-fatal — the next cadence
    /// retries); the `LinkError` is dropped.
    pub fn send_to_group(&mut self, bytes: &[u8]) {
        let _ = self.offer(bytes);
    }

    /// Multicast one datagram to the group, and what lwIP made of it.
    fn offer(&mut self, bytes: &[u8]) -> GroupSend {
        match self.socket.send_to(self.group, self.port, bytes) {
            Ok(()) => GroupSend::Sent,
            Err(refused) => GroupSend::from(LOSS_ROWS.lost(refused)),
        }
    }

    /// Non-blocking dequeue of one inbound multicast datagram (the caller must
    /// have driven the lwIP input path via `LwipLink::poll_loopback` / netif RX
    /// first). Carries the datagram's source address for §3.2 peer
    /// attribution.
    pub fn try_recv(&mut self) -> Option<Datagram<SESSION_MULTICAST_RX_SLOT_SIZE>> {
        self.socket.try_recv()
    }

    /// Whether a datagram from `src_addr`:`src_port` is one this member sent, come back on the
    /// group: from the port its socket is bound to and from the address lwIP sends the group's
    /// datagrams from, the address of the interface it routes the group through (`sent_by_own`).
    /// The route is looked up only for a datagram from the socket's own port.
    fn sent_this(&self, src_addr: u32, src_port: u16) -> bool {
        src_port == self.socket.local_port()
            && crate::route_source(self.group).is_some_and(|own| {
                sent_by_own(peer_key(own, src_port), peer_key(src_addr, src_port))
            })
    }
}

/// The §3.2 peer key for an inbound multicast datagram: its source address.
/// Frame / KeepAlive / Close carry no zid on the wire, so — exactly like
/// zenoh-pico `_z_find_peer_entry(addr)` — every inbound message is attributed
/// by `(src_addr, src_port)`. The `src_addr` is lwIP's network-order `u32`;
/// the exact dotted-quad interpretation is irrelevant here because the
/// [`SocketAddr`] is used only as an opaque equality key (a given peer's
/// datagrams always carry the same `src_addr`).
fn peer_key(src_addr: u32, src_port: u16) -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::from(src_addr)), src_port)
}

/// The lwIP implementation of [`GroupTransport`]: the stack's link, whose input
/// path and timers are pumped and whose carrier is read, and the
/// [`LwipMulticastDriver`] that multicasts and receives.
///
/// Both halves are held by whatever the call site has: the synchronous entry points
/// of the drive loop borrow them off the caller's stack (`&LwipLink`, `&mut LwipMulticastDriver`),
/// while a spawned session must be `'static` and owns the driver outright and
/// shares the link (`Rc<LwipLink>`, or a `&'static LwipLink` on the slot profile).
/// A `Deref<Target = LwipLink>` bound on the link and a `BorrowMut` on the driver
/// admit all of them at no runtime cost, as `crate::links::LwipLinks` does for the
/// unicast links. A transport that OWNS its driver gives the group socket back (its PCB
/// returns to the pool) when the session releases its link, which the rejoining
/// entry point relies on before it binds the same port again.
pub struct LwipGroupTransport<L: Deref<Target = LwipLink>, D: BorrowMut<LwipMulticastDriver>> {
    link: L,
    /// `None` once the session has released its link.
    driver: Option<D>,
}

impl<L: Deref<Target = LwipLink>, D: BorrowMut<LwipMulticastDriver>> LwipGroupTransport<L, D> {
    /// Pair the lwIP link whose input path is pumped with the driver whose
    /// socket carries the group.
    pub fn new(link: L, driver: D) -> Self {
        Self {
            link,
            driver: Some(driver),
        }
    }
}

impl<L: Deref<Target = LwipLink>, D: BorrowMut<LwipMulticastDriver>> GroupTransport
    for LwipGroupTransport<L, D>
{
    fn open(&mut self) -> bool {
        self.driver.is_some()
    }

    fn close(&mut self) {
        self.driver = None;
    }

    fn service(&self) {
        // Drive the lwIP input path (loopback / QEMU shape). Real-NIC deploys
        // drive netif input from the RX ISR instead of poll_loopback.
        self.link.poll_loopback();
        self.link.check_timeouts();
    }

    fn carrier_up(&self) -> bool {
        self.link.any_link_is_up()
    }

    fn send_to_group(&mut self, datagram: &[u8]) {
        let _ = self.try_send_to_group(datagram);
    }

    fn try_send_to_group(&mut self, datagram: &[u8]) -> GroupSend {
        match &mut self.driver {
            Some(driver) => driver.borrow_mut().offer(datagram),
            None => GroupSend::Failed,
        }
    }

    fn recv_with(&mut self, f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
        let Some(driver) = &mut self.driver else {
            return false;
        };
        let driver: &mut LwipMulticastDriver = driver.borrow_mut();
        // Each datagram is read where the socket's queue holds it and taken off the queue after:
        // a datagram moved out of the queue is a slot's worth of bytes on the stack of the step
        // that reads it, twice over once moved again, and that step is the group task's deepest
        // frame. Nothing fills the queue meanwhile: lwIP's input, which does, runs only when the
        // transport is serviced, and this borrow of the transport rules that out.
        while let Some(dg) = driver.socket.peek_recv() {
            // What this member sends comes back on the group while multicast loops back, and is
            // dropped here, before the session reads or counts it: it is none of the group's
            // traffic.
            let own = driver.sent_this(dg.src_addr, dg.src_port);
            if !own {
                f(dg.data, peer_key(dg.src_addr, dg.src_port));
            }
            driver.socket.consume_recv();
            if !own {
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lwip_test_link;
    use crate::rx_sockets::SESSION_MULTICAST_GROUP_DEFAULT;
    use crate::test_bind::session_multicast_rx as bind_session_multicast_rx;

    /// Another member's socket on this host, on a port the stack picks: what it sends to the
    /// group comes from a source of its own, as a member on another node does. A group's link
    /// drops what came from its own socket.
    fn other_member(link: &LwipLink) -> crate::LwipUdpSocket {
        crate::test_bind::bind(link, 0).expect("bind another member's socket")
    }

    /// The §3.2 peer key is a stable, collision-free function of the datagram
    /// source: equal `(src_addr, src_port)` -> equal key (so a peer's
    /// successive datagrams attribute to one entry); a differing addr OR port
    /// -> a distinct key (so two peers never alias). lwIP-free (pure
    /// arithmetic), so it runs without the init-once link harness.
    #[test]
    fn peer_key_is_a_stable_collision_free_source_key() {
        let a = peer_key(0x7F00_0001, 7446);
        std::assert_eq!(a, peer_key(0x7F00_0001, 7446), "same source -> same key");
        std::assert_ne!(a, peer_key(0x7F00_0002, 7446), "differing addr -> distinct");
        std::assert_ne!(a, peer_key(0x7F00_0001, 7447), "differing port -> distinct");
    }

    /// What a member's socket sends to the group comes back to it while multicast
    /// loops back, and its link drops it and reads on to another member's datagram
    /// in the same receive. The CONTROL is that member's datagram, taken with its
    /// source. Turned red by a link that hands the session its own datagram, or one
    /// that drops another member's from the same address on another port. A
    /// distinct port (7463).
    #[test]
    fn a_group_link_drops_what_its_own_socket_sent() {
        let (_serial, link) = lwip_test_link();
        let group = SESSION_MULTICAST_GROUP_DEFAULT;
        let port: u16 = 7463;
        let socket = bind_session_multicast_rx(&link, group, port).expect("bind + join group");
        let other = other_member(&link);
        let mut transport =
            LwipGroupTransport::new(&link, LwipMulticastDriver::new(socket, group, port));

        transport.send_to_group(b"own");
        other.send_to(group, port, b"member").expect("sent");
        link.poll_loopback();

        let mut seen = None;
        std::assert!(transport.recv_with(&mut |bytes, from| seen = Some((bytes.to_vec(), from))));
        std::assert_eq!(
            seen,
            Some((
                b"member".to_vec(),
                peer_key(crate::ipv4_addr_loopback(), other.local_port())
            )),
            "the member's datagram, past the one our own socket sent"
        );
        std::assert!(
            !transport.recv_with(&mut |_, _| panic!("our own datagram was dropped")),
            "nothing else is queued"
        );

        drop(transport);
        link.leave_multicast_group(group).expect("leave group");
    }

    /// A group tells its sender what lwIP made of each datagram: one lwIP took is sent, one longer
    /// than the socket sends is lost and the next leaves, and one offered once the group's socket is
    /// gone is lost too. Turned red by the provided form, which answers that every datagram left
    /// (`GroupTransport::try_send_to_group`). A distinct port (7465).
    #[test]
    fn a_group_link_says_what_lwip_made_of_each_datagram() {
        let (_serial, link) = lwip_test_link();
        let group = SESSION_MULTICAST_GROUP_DEFAULT;
        let port: u16 = 7465;
        let socket = bind_session_multicast_rx(&link, group, port).expect("bind + join group");
        let mut transport =
            LwipGroupTransport::new(&link, LwipMulticastDriver::new(socket, group, port));
        let past = std::vec![0x5A_u8; SESSION_MULTICAST_RX_SLOT_SIZE + 1];

        std::assert_eq!(transport.try_send_to_group(b"first"), GroupSend::Sent);
        std::assert_eq!(transport.try_send_to_group(&past), GroupSend::Failed);
        std::assert_eq!(transport.try_send_to_group(b"next"), GroupSend::Sent);
        link.poll_loopback();
        transport.close();
        std::assert_eq!(transport.try_send_to_group(b"late"), GroupSend::Failed);

        drop(transport);
        link.leave_multicast_group(group).expect("leave group");
    }

    /// A group link hands the session a datagram where its socket's queue holds it, and takes it
    /// off the queue once read: the bytes the session reads are the ones `peek_recv` lends.
    /// Turned red by a receive that moves the datagram out of the queue first, which hands the
    /// session a copy, or by one that leaves it queued. A distinct port (7464).
    #[test]
    fn a_group_link_lends_a_datagram_where_its_queue_holds_it() {
        let (_serial, link) = lwip_test_link();
        let group = SESSION_MULTICAST_GROUP_DEFAULT;
        let port: u16 = 7464;
        let socket = bind_session_multicast_rx(&link, group, port).expect("bind + join group");
        let other = other_member(&link);
        let mut driver = LwipMulticastDriver::new(socket, group, port);
        other.send_to(group, port, b"member").expect("sent");
        link.poll_loopback();
        let queued = driver
            .socket
            .peek_recv()
            .expect("the member's datagram is queued")
            .data
            .as_ptr();

        let mut read = None;
        std::assert!(LwipGroupTransport::new(&link, &mut driver)
            .recv_with(&mut |bytes, _| read = Some((bytes.as_ptr(), bytes.to_vec()))));
        std::assert_eq!(
            read,
            Some((queued, b"member".to_vec())),
            "the queued bytes themselves"
        );
        std::assert!(
            driver.socket.peek_recv().is_none(),
            "taken off the queue once read"
        );

        drop(driver);
        link.leave_multicast_group(group).expect("leave group");
    }
}
