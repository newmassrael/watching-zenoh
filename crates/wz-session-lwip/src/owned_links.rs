// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! lwIP's links as a closed set whose links one owner holds ([`OwnedLwipLinks`]): each link is
//! the stack's own type ([`LwipOwnedLink`], the driver and the lwIP link it pumps, in one cell),
//! its session's sink owns it and its pump reads it through a reference that counts nothing, so
//! a session spawned over it (`wz_runtime_coop::owned_session`) counts nothing on the link and
//! sends through the driver's own type, no table between. [`LwipLinks`] is the open set: the
//! same link in the same cell, one owner's too, read and sent through behind the tables.

use core::mem::MaybeUninit;
use core::ops::Deref;
use core::ptr::addr_of_mut;

use wz_link_lwip::LwipLink;
use wz_runtime_coop::ip_link::{owned_link, OwnedLink};
use wz_runtime_coop::link_cells::{CellRc, OneTask};
use wz_runtime_coop::link_storage::{copied_receive, RxDrops};
use wz_runtime_coop::session_drive::{
    LinkOpenError, LinkProto, Locator, OpenedLink, SessionDatagramLink, SessionLinks,
};
use wz_session_core::link::{
    BoxedLinkDriver, LinkEnds, LinkSendOutcome, RxFrame, TxSlot, TxSlotGrant,
};
use wz_session_core::qos::Priority;
use wz_session_core::reliability::Reliability;

use crate::driver::{share_socket, LwipUdpDriver};
use crate::links::{LwipLinks, StackHandle};

/// One link of lwIP's closed set: the driver whose socket carries the session and the lwIP link
/// whose input path the drive loop pumps, in the one cell the link's owner holds. Read as the
/// drive loop reads [`crate::LwipSessionLink`], sent through as the driver.
pub struct LwipOwnedLink<L: Deref<Target = LwipLink>> {
    driver: LwipUdpDriver,
    link: L,
    /// The datagrams the copying receive let go of for want of heap room, until the loop takes
    /// them.
    rx_drops: RxDrops,
}

impl<L: Deref<Target = LwipLink>> SessionDatagramLink for LwipOwnedLink<L> {
    fn service(&self) {
        self.link.poll_loopback();
        self.link.check_timeouts();
    }

    fn try_recv(&self) -> Option<RxFrame> {
        copied_receive(self, &self.rx_drops)
    }

    fn take_rx_dropped(&self) -> usize {
        self.rx_drops.take()
    }

    fn recv_with(&self, f: &mut dyn FnMut(&[u8])) -> bool {
        self.driver.recv_with(f)
    }
}

impl<L: Deref<Target = LwipLink>> LwipOwnedLink<L> {
    /// A link in a cell of the heap of its own: the driver `make` writes in the place it is
    /// handed, where the link keeps it (`LwipUdpDriver::new_in`, `accepting_in`), beside `link`,
    /// the lwIP link it pumps. The cell is made just now, so its one handle is its owner's to take
    /// (`wz_runtime_coop::ip_link::owned_link`, `owned_behind_tables`). `None` when the heap
    /// refuses the cell, or when `make` lends back a driver other than the one in its place, the
    /// cell then given back unread.
    pub fn made(
        link: L,
        make: impl FnOnce(&mut MaybeUninit<LwipUdpDriver>) -> &mut LwipUdpDriver,
    ) -> Option<CellRc<Self>> {
        let claim = CellRc::<Self>::claim(None)?;
        // SAFETY: on `Ok` every field of the place is written once: the driver by `make`, checked
        // to be the one in its place, then the lwIP link and the drops. On `Err` nothing of the
        // place was written by this maker, and what `make` wrote elsewhere stays its own.
        let made = unsafe {
            claim.try_made(|place| {
                let at = place.as_mut_ptr();
                let driver = addr_of_mut!((*at).driver);
                let lent: *mut LwipUdpDriver =
                    make(&mut *driver.cast::<MaybeUninit<LwipUdpDriver>>());
                if !core::ptr::eq(lent, driver) {
                    return Err(());
                }
                addr_of_mut!((*at).link).write(link);
                addr_of_mut!((*at).rx_drops).write(RxDrops::new());
                Ok(())
            })
        };
        made.ok().map(|(whole, ())| whole)
    }
}

/// Every send is the driver's, each entry it answers passed on to it.
impl<L: Deref<Target = LwipLink>> BoxedLinkDriver for LwipOwnedLink<L> {
    fn send_blocking(&self, bytes: &[u8], reliability: Reliability) -> LinkSendOutcome {
        self.driver.send_blocking(bytes, reliability)
    }

    fn tx_slot_acquire(&self, want: usize, priority: Priority) -> Option<TxSlotGrant> {
        self.driver.tx_slot_acquire(want, priority)
    }

    fn tx_slot_storage(&self, slot: TxSlot) -> (*mut u8, usize) {
        self.driver.tx_slot_storage(slot)
    }

    fn tx_slot_send(
        &self,
        slot: TxSlot,
        start: usize,
        len: usize,
        reliability: Reliability,
        priority: Priority,
    ) -> LinkSendOutcome {
        self.driver
            .tx_slot_send(slot, start, len, reliability, priority)
    }

    fn tx_slot_abort(&self, slot: TxSlot) {
        self.driver.tx_slot_abort(slot);
    }

    fn open_blocking(&self) {
        self.driver.open_blocking();
    }

    fn close_blocking(&self) {
        self.driver.close_blocking();
    }

    fn link_ends(&self) -> Option<LinkEnds<'_>> {
        self.driver.link_ends()
    }

    fn link_mtu(&self) -> usize {
        self.driver.link_mtu()
    }

    fn link_rx_capacity(&self) -> usize {
        self.driver.link_rx_capacity()
    }
}

/// lwIP's links as a closed set whose links one owner holds ([`LwipLinks::owned`]).
pub struct OwnedLwipLinks<L: Deref<Target = LwipLink> + Clone = StackHandle>(LwipLinks<L>);

impl<L: Deref<Target = LwipLink> + Clone> LwipLinks<L> {
    /// The same links as a closed set whose links one owner holds: the form a session spawned
    /// with `wz_runtime_coop::owned_session::spawn_owned_session` opens over.
    pub fn owned(self) -> OwnedLwipLinks<L> {
        OwnedLwipLinks(self)
    }
}

impl<L: Deref<Target = LwipLink> + Clone + 'static> OwnedLwipLinks<L> {
    /// The links as their open set.
    pub fn links(&self) -> &LwipLinks<L> {
        &self.0
    }

    /// A link over the driver `make` writes in the cell the link is kept in
    /// ([`LwipOwnedLink::made`]), beside the lwIP link these pump: its owner the session's sink,
    /// its pump a reference.
    fn opened(
        &self,
        make: impl FnOnce(&mut MaybeUninit<LwipUdpDriver>) -> &mut LwipUdpDriver,
    ) -> Result<OpenedLink<<Self as SessionLinks>::Pump>, LinkOpenError> {
        let whole =
            LwipOwnedLink::made(self.0.link().clone(), make).ok_or(LinkOpenError::Exhausted)?;
        // A cell made just now has no handle but this one, so it is its owner's alone.
        owned_link(whole).map_err(|_| LinkOpenError::Exhausted)
    }
}

// The open set's seam (`LwipLinks`), each link opened as the stack's own type.
impl<L: Deref<Target = LwipLink> + Clone + 'static> SessionLinks for OwnedLwipLinks<L> {
    type Pump = OwnedLink<LwipOwnedLink<L>, OneTask>;

    type Dial = wz_runtime_coop::session_drive::Dialled<Self::Pump>;

    // Its groups are the multicast drive's, over a transport of its own, and not these links'.
    type Group = wz_runtime_coop::group_transport::NoGroup;

    // Its port is the session host's acceptor, not a listener of these links.
    type Listener = wz_runtime_coop::session_drive::NoListener<Self::Pump>;

    // The port's lwIP has no IPv6 (`LwipLinks::bind_driver` refuses that family).
    const IPV6: bool = false;

    wz_runtime_coop::with_heap_link_seams! {
        // Its links name no handle a thread outside them could wait on.
        type Waits = wz_runtime_coop::session_drive::NoWaits;

        fn waits(&self) -> wz_runtime_coop::session_drive::NoWaits {
            wz_runtime_coop::session_drive::NoWaits
        }
    }

    fn open_acceptor(&self, port: u16) -> Result<OpenedLink<Self::Pump>, LinkOpenError> {
        // The peer is whoever opens a session first; the driver is bound by its InitSyn.
        let socket = share_socket(self.0.bind_socket(port)?);
        self.opened(|place| LwipUdpDriver::accepting_in(place, socket))
    }

    fn open_initiator(&self, to: Locator) -> Result<OpenedLink<Self::Pump>, LinkOpenError> {
        let Some(ip) = to.as_ip() else {
            return Err(LinkOpenError::Unsupported);
        };
        if ip.proto != LinkProto::Udp {
            return Err(LinkOpenError::Unsupported);
        }
        // Port 0 asks lwIP for a free one, one per initiator session.
        let (socket, addr, port) = self.0.bind_dialled(0, ip.at)?;
        self.opened(|place| LwipUdpDriver::new_in(place, socket, addr, port))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::rc::Rc;
    use wz_runtime_coop::link_cells::CellRef;

    /// A link of the owned set is held by its sink alone: the pump reads the link the sink owns,
    /// and the port is free again once the sink goes, the pump's reference holding nothing.
    /// CONTROL: a second bind of the port while the link stands is refused. Turned red by an
    /// owned set that counts its pump, or a sink that leaves its socket bound.
    #[test]
    fn an_owned_link_is_let_go_by_its_sink_and_frees_its_port() {
        let (_serial, link) = wz_link_lwip::lwip_test_link();
        let links = crate::links::test_links(Rc::new(link)).owned();
        let held = links.open_acceptor(7571).expect("the first bind");
        std::assert!(
            matches!(links.open_acceptor(7571), Err(LinkOpenError::Exhausted)),
            "CONTROL: a second bind of the same port"
        );
        // SAFETY: the copy is read while `held`, which holds its sink, lives.
        let pumped = unsafe { held.pump().reference() };
        std::assert!(
            core::ptr::eq(
                CellRef::as_ptr(&pumped),
                core::ptr::from_ref(&**held.sink())
            ),
            "the pump reads the link the sink owns"
        );
        // The pump, a reference, goes with the rest of the opened link here; the sink is kept.
        let sink = held.into_sink();
        std::assert!(
            matches!(links.open_acceptor(7571), Err(LinkOpenError::Exhausted)),
            "the pump's reference let nothing go"
        );
        drop(sink);
        std::assert!(
            links.open_acceptor(7571).is_ok(),
            "the port is free once the sink is dropped"
        );
    }

    /// The port's lwIP has no IPv6 and no stream: the owned set refuses an IPv6 dial and a TCP
    /// one as the open set does, before a cell is claimed or a socket bound. CONTROL: the port
    /// the refused dials named is free for an acceptor. Turned red by an owned set that opens
    /// what the stack never dials.
    #[test]
    fn an_owned_dial_of_ipv6_or_a_stream_is_unsupported_and_binds_nothing() {
        let (_serial, link) = wz_link_lwip::lwip_test_link();
        let links = crate::links::test_links(Rc::new(link)).owned();
        let v6 = core::net::SocketAddr::from((core::net::Ipv6Addr::LOCALHOST, 7572));
        std::assert!(matches!(
            links.open_initiator(Locator::udp(v6)),
            Err(LinkOpenError::Unsupported)
        ));
        let v4 = core::net::SocketAddr::from((core::net::Ipv4Addr::LOCALHOST, 7572));
        std::assert!(matches!(
            links.open_initiator(Locator::tcp(v4)),
            Err(LinkOpenError::Unsupported)
        ));
        std::assert!(
            links.open_acceptor(7572).is_ok(),
            "CONTROL: the refused dials bound nothing on the port"
        );
    }
}
