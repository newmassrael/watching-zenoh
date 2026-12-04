// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The transmit state a group's holder keeps by value and lends the group's socket to for the
//! length of each call that sends ([`GroupTransmit`]): the group's `GroupTx` (`super::GroupTxCore`)
//! over a driver whose port is lent (`super::LentPort`), in a runtime whose link driver is that
//! driver's own type. The holder that owns the transport (the group's pump, a member a test plays)
//! steps the group and sends from inside its step, so nothing of the transport is shared: the
//! driver keeps no pointer past a call, and is placed where the runtime's sinks are, a cell of the
//! heap or, on the fixed-memory profile, a place of fixed size the holder declares
//! (`TransmitPlace`).
//!
//! Its sends wait for nothing ([`AtOnce`]): a socket with no room for a frame is a congestion drop,
//! counted, and with `multicast-send-hold` the frame is held and offered first at the next call,
//! as the shared stage's driver holds it.

use wz_runtime_coop::group_transport::GroupTransport;
#[cfg(not(feature = "session-slot"))]
use wz_runtime_coop::link_cells::{CellOwner, CellRc};
#[cfg(not(feature = "session-slot"))]
use wz_runtime_coop::owned_session::{place_held, TypedHold};
use wz_runtime_coop::{ClockSource, CoopRuntime};
use wz_session_core::limits::SessionLimits;
use wz_session_core::link::SessionRuntime;
use wz_session_core::multicast_params::MulticastParams;
#[cfg(feature = "transport-stats")]
use wz_session_core::multicast_stats::MulticastStatsRecorder;
#[cfg(any(
    feature = "codec-push",
    feature = "codec-response",
    feature = "codec-response-final",
    feature = "liveliness-token"
))]
use wz_session_core::multicast_tx::{multicast_tx_offer_encoded, MulticastTxOffer};
#[cfg(feature = "session-slot")]
use wz_session_core::session_slot::DriverSlot;
#[cfg(feature = "transport-stats")]
use wz_session_core::stats::TransportStats;

use super::driver::try_batch;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use super::driver::HEAP_SLOTS;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use super::HeapBytes;
#[cfg(not(all(feature = "alloc", not(feature = "session-slot"))))]
use super::{FixedBytes, FIXED_DATAGRAM_BYTES};
use super::{GroupLinkDriver, GroupSlots, GroupTxCore, GroupTxPace, LentPort};

/// The pace of a driver whose sends wait for nothing: its holder sends from inside its own step,
/// where nothing drains the socket until the step returns, so the driver is told nothing will
/// (`GroupTxPace::ended`) and never passes, waits or reads the clock.
pub struct AtOnce;

impl GroupTxPace for AtOnce {
    fn pass(&self) {}

    fn now_us(&self) -> u64 {
        0
    }

    fn wait_writable(&self, _wait_us: u64) -> bool {
        false
    }

    fn ended(&self) -> bool {
        true
    }
}

/// The bytes a lent driver's slots lie in: the heap's, once, where the build has one beside no
/// session slot; bytes of fixed size, by value in the driver, otherwise.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub type LentStore = HeapBytes;
/// See the heap form of this alias.
#[cfg(not(all(feature = "alloc", not(feature = "session-slot"))))]
pub type LentStore = FixedBytes;

/// The driver of a transmit state its holder lends the socket to.
pub type LentDriver = GroupLinkDriver<LentPort, AtOnce, LentStore>;

/// The runtime a [`GroupTransmit`] is made in: the cooperative runtime whose link driver is a
/// [`LentDriver`], so the walk calls the driver directly. No value of it is made: the transmit
/// state reads only its types.
pub type LentRuntime<C> = CoopRuntime<C, LentDriver>;

/// The sink a [`GroupTransmit`]'s walk sends through on the fixed-memory profile: a handle on the
/// driver's place. Elsewhere none is handed: the walk sends through the row the state's typed
/// hold keeps the driver in (`LentCore`).
pub type LentSink<C> = <LentRuntime<C> as SessionRuntime>::LinkSink;

/// The place of fixed size a [`GroupTransmit`]'s driver lies in on the fixed-memory profile: a
/// `static` of the image, or a field of one.
#[cfg(feature = "session-slot")]
pub type TransmitPlace = DriverSlot<LentDriver>;

/// The budget a group is framed by through a lent driver: the transport's, and on a store of
/// fixed size no more than one of its datagrams.
fn store_budget(transport_budget: Option<u16>) -> Option<u16> {
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    {
        transport_budget
    }
    #[cfg(not(all(feature = "alloc", not(feature = "session-slot"))))]
    {
        let fixed = u16::try_from(FIXED_DATAGRAM_BYTES).unwrap_or(u16::MAX);
        Some(transport_budget.map_or(fixed, |budget| budget.min(fixed)))
    }
}

/// The driver of a group framed by `framing`, or `None` where the heap refused its buffers.
fn lent_driver(framing: &MulticastParams) -> Option<LentDriver> {
    let batch = usize::from(framing.batch_size);
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    let slots = GroupSlots::try_heap(HEAP_SLOTS, batch)?;
    #[cfg(not(all(feature = "alloc", not(feature = "session-slot"))))]
    let slots = GroupSlots::fixed(batch);
    Some(GroupLinkDriver::over(LentPort::new(), AtOnce, slots))
}

/// A group's transmit state its holder keeps by value and lends the group's socket to for each
/// call that sends: the conduits, frame numbers and walk of `GroupTx`, the reply quota and the
/// JOIN that advertises the numbers, as the shared stage has them.
pub struct GroupTransmit<C: ClockSource> {
    core: LentCore<C>,
}

/// The transmit state a [`GroupTransmit`] keeps: on the heap, over the typed hold that owns the
/// driver's cell beside the row its walk sends through (`TypedHold`); on the fixed-memory profile,
/// over the sink on the driver's place.
#[cfg(not(feature = "session-slot"))]
pub type LentCore<C> =
    GroupTxCore<LentRuntime<C>, TypedHold<LentDriver, LentDriver, wz_runtime_coop::sync::Shared>>;
/// See the heap form of this alias.
#[cfg(feature = "session-slot")]
pub type LentCore<C> = GroupTxCore<LentRuntime<C>, LentSink<C>>;

impl<C: ClockSource> GroupTransmit<C> {
    /// The transmit state of the group `params` describes, framed by the transport's datagram
    /// `budget` (`GroupTransport::frame_budget`) while its JOIN states the group's batch, its
    /// replies held to `limits`, its driver in a cell of the heap placed on a gate of `gates`, the
    /// runtime's table. `None` where the heap refused the driver's buffers, its cell or a chunk of
    /// the table.
    #[cfg(not(feature = "session-slot"))]
    pub fn new(
        params: &MulticastParams,
        budget: Option<u16>,
        limits: &SessionLimits,
        gates: &wz_runtime_coop::gates::GatesRef,
    ) -> Option<Self> {
        let framed = params.framed_to(store_budget(budget));
        let framing = framed.as_ref().unwrap_or(params);
        let batch = try_batch(usize::from(framing.batch_size))?;
        let whole = CellRc::try_on_heap(lent_driver(framing)?)?;
        // Made just now, the cell has the one handle: the state's typed hold owns it, and its walk
        // sends through the row the hold keeps the driver in.
        let owner = CellOwner::of_only(whole).ok()?;
        // SAFETY: the reference goes to the typed hold beside its owner, which reads it while the
        // owner lives (`TypedHold`).
        let typed = unsafe { owner.reference() };
        // SAFETY: the place goes whole to the transmit state beside its typed hold, and the state
        // lets its transmit half, the place's one reader, go before the hold
        // (`GroupTxCore::placed`).
        let (place, driver) = unsafe {
            place_held::<LentDriver, LentDriver, wz_runtime_coop::sync::Shared>(
                (owner, typed),
                gates,
            )
        }?;
        Some(Self {
            // SAFETY: `driver` is the typed hold `place_held` answered beside `place`, which keeps
            // the place's gate until it is dropped.
            core: unsafe { GroupTxCore::placed(place, driver, batch, params, framing, limits) },
        })
    }

    /// `Self::new` on the fixed-memory profile: the driver in `place`, which keeps it until the
    /// transmit state goes. `None` while `place` holds the driver of another.
    #[cfg(feature = "session-slot")]
    pub fn placed(
        place: &'static TransmitPlace,
        params: &MulticastParams,
        budget: Option<u16>,
        limits: &SessionLimits,
    ) -> Option<Self> {
        let framed = params.framed_to(store_budget(budget));
        let framing = framed.as_ref().unwrap_or(params);
        let batch = try_batch(usize::from(framing.batch_size))?;
        let sink = place.place(lent_driver(framing)?).ok()?;
        Some(Self {
            core: GroupTxCore::new(sink.clone(), sink, batch, params, framing, limits),
        })
    }

    /// The driver the state sends through: the one in the cell (or, on the fixed-memory profile,
    /// the place) the state's sink holds, which no row retires and which lives as long as the
    /// state does.
    fn driver(&self) -> &LentDriver {
        #[cfg(not(feature = "session-slot"))]
        {
            self.core.driver()
        }
        #[cfg(feature = "session-slot")]
        {
            self.core.driver().driver()
        }
    }

    /// `f` handed the transmit state with `transport` lent to its driver: what `f` sends through
    /// it leaves on `transport`, and nothing of `transport` is kept after.
    pub fn lend<T: GroupTransport, U>(
        &self,
        transport: &mut T,
        f: impl FnOnce(&LentCore<C>) -> U,
    ) -> U {
        self.driver().port().lend(transport, || f(&self.core))
    }

    /// Send the group's JOIN on `transport` as the state states it now, the open frames of a batch
    /// window handed over first ([`GroupTxCore::write_join`]), by the stack's send, which leaves
    /// whatever room the socket has: whether it encoded. Counted where the build counts.
    pub fn beacon<T: GroupTransport>(&self, transport: &mut T) -> bool {
        let port = self.driver().port();
        port.lend(transport, || {
            self.core.write_join(&mut |join| {
                let sent = port.send_wait(join);
                #[cfg(feature = "transport-stats")]
                if sent {
                    self.core.stats().datagram_sent(join.len(), 1);
                }
                sent
            })
        })
    }

    /// Send `offer`, what a pull seam yields, on `transport` at once, as a reply is sent
    /// ([`GroupTxCore::admit_reply`]): admitted by the quota, or dropped and counted. A Put
    /// that does not encode is neither.
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "liveliness-token"
    ))]
    pub fn send<T: GroupTransport>(&self, transport: &mut T, offer: &MulticastTxOffer<'_>) {
        self.lend(transport, |core| {
            let _ = multicast_tx_offer_encoded(offer, |message| core.admit_reply(message));
        });
    }

    /// Offer the frame the driver holds to `transport` again, without waiting: whether it is still
    /// refused.
    pub fn offer_held<T: GroupTransport>(&self, transport: &mut T) -> bool {
        self.lend(transport, |core| core.offer_held())
    }

    /// Hand every conduit's open frame to `transport`, keeping the batch window open.
    #[cfg(feature = "transport-batching")]
    pub fn batch_flush<T: GroupTransport>(&self, transport: &mut T) {
        self.lend(transport, |core| core.batch_flush());
    }

    /// Whether the driver holds a frame the socket refused.
    pub fn holds(&self) -> bool {
        self.core.holds()
    }

    /// Whether a reply would be admitted now.
    pub fn has_reply_slot(&self) -> bool {
        self.core.has_reply_slot()
    }

    /// How many frames a send the stack failed lost.
    pub fn lost(&self) -> u32 {
        self.core.lost()
    }

    /// How many of what was sent at once were dropped for want of a slot or of room on the socket.
    pub fn dropped(&self) -> u32 {
        self.core.dropped()
    }

    /// The counters the group's sends are counted into.
    #[cfg(feature = "transport-stats")]
    pub fn stats(&self) -> &TransportStats {
        self.core.stats()
    }
}

#[cfg(all(
    test,
    feature = "alloc",
    not(feature = "session-slot"),
    feature = "codec-push"
))]
mod tests {
    use alloc::vec::Vec;
    use core::net::SocketAddr;

    use wz_runtime_coop::group_transport::GroupTransport;
    use wz_runtime_coop::ClockSource;
    use wz_session_core::limits::SessionLimits;
    use wz_session_core::multicast_params::{GroupJoinRule, MulticastParams};
    use wz_session_core::multicast_tx::multicast_tx_offer_put_literal;
    use wz_session_core::policy::SessionPolicy;
    use wz_session_core::session_init_params::{LinkRxConf, TxQueueConf};
    use wz_session_core::session_zid::SessionZid;
    use wz_session_core::sn::{mask_from_res, to_wire, MulticastTxConduits};

    use super::GroupTransmit;

    struct Frozen;

    impl ClockSource for Frozen {
        fn now_us(&self) -> u64 {
            0
        }
    }

    /// What the socket took, in order.
    #[derive(Default)]
    struct Wire {
        seen: Vec<Vec<u8>>,
    }

    impl GroupTransport for Wire {
        fn open(&mut self) -> bool {
            true
        }

        fn close(&mut self) {}

        fn service(&self) {}

        fn carrier_up(&self) -> bool {
            true
        }

        fn send_to_group(&mut self, datagram: &[u8]) {
            self.seen.push(datagram.to_vec());
        }

        fn recv_with(&mut self, _f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
            false
        }
    }

    fn params() -> MulticastParams {
        let policy = SessionPolicy::defaults();
        let limits = SessionLimits::BUILD;
        MulticastParams {
            whatami: wz_session_core::WhatAmI::Peer,
            zid: SessionZid::from_array([9, 8, 7, 6]),
            lease_ms: 5_000,
            join_interval_ms: 1_000,
            seq_num_res: 0x02,
            req_id_res: 0x02,
            batch_size: 1_024,
            is_qos: false,
            compression: false,
            tx_queue: TxQueueConf::of_snapshot(&policy, &limits),
            link_rx: LinkRxConf::default(),
            join_rule: GroupJoinRule::Pico,
            max_sessions: None,
            policy,
            limits,
        }
    }

    /// The transport message id of a datagram.
    fn mid(datagram: &[u8]) -> u8 {
        datagram.first().map_or(0, |header| header & 0x1f)
    }

    /// The next reliable number of the default conduit the state's JOIN advertises.
    fn advertised(transmit: &GroupTransmit<Frozen>, wire: &mut Wire) -> u64 {
        let params = params();
        let mut on = MulticastTxConduits::new(mask_from_res(params.seq_num_res));
        transmit.lend(wire, |core| core.advertised(&mut on));
        to_wire(on.advertise_default().next_reliable)
    }

    /// A transmit state its holder keeps by value sends what its pull seam yields through its
    /// `GroupTx` on the transport lent for the call: the first send takes the group's JOIN out
    /// ahead of it, the Put leaves as one frame, and the JOIN after advertises the number the walk
    /// handed over. Turned red by a send that frames outside the walk (the JOIN would advertise
    /// 0), one that leaves ahead of the group's first JOIN, or a beacon that is not a JOIN.
    #[test]
    fn a_transmit_state_kept_by_value_sends_through_its_group_tx() {
        let gates = wz_runtime_coop::gates::new_gates().expect("the heap has room");
        let transmit = GroupTransmit::<Frozen>::new(&params(), None, &SessionLimits::BUILD, &gates)
            .expect("the heap takes the driver");
        let mut wire = Wire::default();
        assert_eq!(advertised(&transmit, &mut wire), 0, "nothing sent yet");
        let offer = multicast_tx_offer_put_literal("demo/lent", b"v").expect("a put");
        transmit.send(&mut wire, &offer);
        let mids: Vec<u8> = wire.seen.iter().map(|datagram| mid(datagram)).collect();
        assert_eq!(
            mids,
            [
                wz_codecs::wire_const::T_MID_JOIN,
                wz_codecs::wire_const::T_MID_FRAME
            ],
            "the group's first JOIN, then the frame"
        );
        assert_eq!(advertised(&transmit, &mut wire), 1);
        assert!(transmit.beacon(&mut wire));
        assert_eq!(
            wire.seen.last().map(|datagram| mid(datagram)),
            Some(wz_codecs::wire_const::T_MID_JOIN)
        );
        assert_eq!((transmit.lost(), transmit.dropped()), (0, 0));
    }
}
