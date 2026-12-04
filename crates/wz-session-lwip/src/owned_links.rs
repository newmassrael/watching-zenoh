// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A link over lwIP's driver that one owner holds ([`LwipOwnedLink`]): the driver and the lwIP link
//! it pumps, in one cell, which a session's sink owns and its pump reads through a reference that
//! counts nothing. What a test that drives a session over the driver opens its link as; the links
//! a node opens are the engine's own (`crate::datagram::LwipIpLinks`).

use core::mem::MaybeUninit;
use core::ops::Deref;
use core::ptr::addr_of_mut;

use wz_link_lwip::LwipLink;
use wz_runtime_coop::link_cells::CellRc;
use wz_runtime_coop::session_drive::SessionDatagramLink;
use wz_session_core::link::{BoxedLinkDriver, LinkEnds, LinkSendOutcome, TxSlot, TxSlotGrant};
use wz_session_core::qos::Priority;
use wz_session_core::reliability::Reliability;

use crate::driver::LwipUdpDriver;

/// A link over lwIP's driver: the driver whose socket carries the session and the lwIP link whose
/// input path the drive loop pumps, in the one cell the link's owner holds. Read as the
/// drive loop reads [`crate::LwipSessionLink`], sent through as the driver.
pub struct LwipOwnedLink<L: Deref<Target = LwipLink>> {
    driver: LwipUdpDriver,
    link: L,
}

impl<L: Deref<Target = LwipLink>> SessionDatagramLink for LwipOwnedLink<L> {
    fn service(&self) {
        self.link.poll_loopback();
        self.link.check_timeouts();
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
        // to be the one in its place, then the lwIP link. On `Err` nothing of the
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
