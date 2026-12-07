// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The transmit state a group's holder keeps by value and lends the group's socket to for the
//! length of each call that sends ([`GroupTransmit`]): the group's send place
//! (`super::GroupTxCore`) over a driver whose port is lent (`super::LentPort`). The holder that
//! owns the transport (the group's pump, a member a test plays) steps the group and sends from
//! inside its step, so nothing of the transport is shared: the driver keeps no pointer past a
//! call. The batch lies on the heap or, on the fixed-memory profile, in a place of fixed size the
//! holder declares ([`TransmitPlace`]).
//!
//! Its sends wait for nothing ([`AtOnce`]): a socket with no room for a datagram is a congestion
//! drop, counted, and with `multicast-send-hold` the datagram is kept and offered first at the
//! next call, as the shared stage keeps it.

use wz_runtime_coop::group_transport::GroupTransport;
use wz_runtime_coop::{ClockSource, CoopRuntime};
use wz_session_core::limits::SessionLimits;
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
#[cfg(feature = "transport-stats")]
use wz_session_core::stats::TransportStats;

#[cfg(not(feature = "session-slot"))]
use super::driver::try_batch;
use super::driver::GroupBatch;
#[cfg(feature = "session-slot")]
use super::FIXED_DATAGRAM_BYTES;
use super::{GroupLinkDriver, GroupTxCore, GroupTxPace, LentPort};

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

/// The driver of a transmit state its holder lends the socket to.
pub type LentDriver = GroupLinkDriver<LentPort, AtOnce>;

/// The runtime whose cells a [`GroupTransmit`]'s send place and counts are made of: the
/// cooperative runtime. No value of it is made: the transmit state reads only its types.
pub type LentRuntime<C> = CoopRuntime<C>;

/// The transmit state a [`GroupTransmit`] keeps.
pub type LentCore<C> = GroupTxCore<LentRuntime<C>, LentDriver>;

/// Whether a lent transmit state keeps a datagram the socket refused for its next call: where the
/// build keeps one, since its sends wait for nothing ([`AtOnce`]) and a refused datagram would
/// otherwise be lost.
const LENT_HOLDS: bool = cfg!(feature = "multicast-send-hold");

/// The place of fixed size a [`GroupTransmit`]'s batch lies in on the fixed-memory profile: a
/// `static` of the image, or a field of one, which one transmit state holds at a time.
#[cfg(feature = "session-slot")]
pub struct TransmitPlace {
    bytes: core::cell::UnsafeCell<[u8; FIXED_DATAGRAM_BYTES]>,
    taken: core::cell::Cell<bool>,
}

// SAFETY: the profile's rule (one cooperative task on one core drives a group): `taken` is set and
// cleared inside a critical section, and the bytes are reached only through the one
// `PlacedBatch` a claim handed out.
#[cfg(feature = "session-slot")]
unsafe impl Sync for TransmitPlace {}

#[cfg(feature = "session-slot")]
impl TransmitPlace {
    /// A place no transmit state holds.
    pub const fn new() -> Self {
        Self {
            bytes: core::cell::UnsafeCell::new([0; FIXED_DATAGRAM_BYTES]),
            taken: core::cell::Cell::new(false),
        }
    }

    /// The place's bytes, held until the handle is dropped: `None` while another holds them.
    fn claim(&'static self) -> Option<PlacedBatch> {
        let free = wz_runtime_coop::cs::with(|_| !self.taken.replace(true));
        free.then_some(PlacedBatch(self))
    }
}

#[cfg(feature = "session-slot")]
impl Default for TransmitPlace {
    fn default() -> Self {
        Self::new()
    }
}

/// The bytes of a [`TransmitPlace`] a transmit state holds, given back when it is dropped.
#[cfg(feature = "session-slot")]
pub struct PlacedBatch(&'static TransmitPlace);

#[cfg(feature = "session-slot")]
impl AsRef<[u8]> for PlacedBatch {
    fn as_ref(&self) -> &[u8] {
        // SAFETY: the claim that made this handle is the place's one holder until it is dropped,
        // so nothing else reaches the bytes.
        unsafe { &*self.0.bytes.get() }
    }
}

#[cfg(feature = "session-slot")]
impl AsMut<[u8]> for PlacedBatch {
    fn as_mut(&mut self) -> &mut [u8] {
        // SAFETY: as for `as_ref`, and the handle is borrowed mutably.
        unsafe { &mut *self.0.bytes.get() }
    }
}

#[cfg(feature = "session-slot")]
impl Drop for PlacedBatch {
    fn drop(&mut self) {
        wz_runtime_coop::cs::with(|_| self.0.taken.set(false));
    }
}

/// The budget a group is framed by through a lent driver: the transport's, and on a batch of
/// fixed size no more than one of its datagrams.
fn store_budget(transport_budget: Option<u16>) -> Option<u16> {
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    {
        transport_budget
    }
    #[cfg(feature = "session-slot")]
    {
        let fixed = u16::try_from(FIXED_DATAGRAM_BYTES).unwrap_or(u16::MAX);
        Some(transport_budget.map_or(fixed, |budget| budget.min(fixed)))
    }
}

/// A group's transmit state its holder keeps by value and lends the group's socket to for each
/// call that sends: the group's send place (its batch, frame numbers and kept datagram), the reply quota and the
/// JOIN that advertises the numbers, as the shared stage has them.
pub struct GroupTransmit<C: ClockSource> {
    core: LentCore<C>,
}

impl<C: ClockSource> GroupTransmit<C> {
    /// The transmit state of the group `params` describes, framed by the transport's datagram
    /// `budget` (`GroupTransport::frame_budget`) while its JOIN states the group's batch, its
    /// replies held to `limits`. `None` where the heap refused the batch.
    #[cfg(not(feature = "session-slot"))]
    pub fn new(
        params: &MulticastParams,
        budget: Option<u16>,
        limits: &SessionLimits,
    ) -> Option<Self> {
        let framed = params.framed_to(store_budget(budget));
        let framing = framed.as_ref().unwrap_or(params);
        let batch = try_batch(usize::from(framing.batch_size))?;
        Some(Self::of(batch, params, framing, limits))
    }

    /// `Self::new` on the fixed-memory profile: the batch in `place`, which the state holds until
    /// it goes. `None` while `place` holds the batch of another.
    #[cfg(feature = "session-slot")]
    pub fn placed(
        place: &'static TransmitPlace,
        params: &MulticastParams,
        budget: Option<u16>,
        limits: &SessionLimits,
    ) -> Option<Self> {
        let framed = params.framed_to(store_budget(budget));
        let framing = framed.as_ref().unwrap_or(params);
        let batch = place.claim()?;
        Some(Self::of(batch, params, framing, limits))
    }

    /// The state over `batch`, framed by `framing`.
    fn of(
        batch: GroupBatch,
        params: &MulticastParams,
        framing: &MulticastParams,
        limits: &SessionLimits,
    ) -> Self {
        let driver = GroupLinkDriver::over(LentPort::new(), AtOnce);
        Self {
            core: GroupTxCore::new(driver, batch, LENT_HOLDS, params, framing, limits),
        }
    }

    /// The driver the state sends through.
    fn driver(&self) -> &LentDriver {
        self.core.driver()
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

    /// Send the group's JOIN on `transport` as the state states it now, what the batch holds sent
    /// first ([`GroupTxCore::write_join`]), by the stack's send, which leaves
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

    /// End the group's keep-alive tick on `transport` ([`GroupTxCore::end_keep_alive_tick`]): a
    /// KeepAlive sent where nothing of the group left in the tick. Whether the tick ended.
    pub fn end_keep_alive_tick<T: GroupTransport>(&self, transport: &mut T) -> bool {
        self.lend(transport, |core| core.end_keep_alive_tick())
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
            let _ = multicast_tx_offer_encoded(offer, core.declare_form(), |message| {
                core.admit_reply(message)
            });
        });
    }

    /// Offer the datagram the send place keeps to `transport` again, without waiting: whether it is
    /// still refused.
    pub fn offer_held<T: GroupTransport>(&self, transport: &mut T) -> bool {
        self.lend(transport, |core| core.offer_held())
    }

    /// Send what the batch holds on `transport`, keeping the batch window open.
    #[cfg(feature = "transport-batching")]
    pub fn batch_flush<T: GroupTransport>(&self, transport: &mut T) {
        self.lend(transport, |core| core.batch_flush());
    }

    /// Whether the send place keeps a datagram the socket refused.
    pub fn holds(&self) -> bool {
        self.core.holds()
    }

    /// Whether a reply would be admitted now.
    pub fn has_reply_slot(&self) -> bool {
        self.core.has_reply_slot()
    }

    /// How many datagrams a send the stack failed lost.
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
    /// send place on the transport lent for the call: the first send takes the group's JOIN out
    /// ahead of it, the Put leaves as one frame, and the JOIN after advertises the number the
    /// place handed out. Turned red by a send that frames outside the place (the JOIN would
    /// advertise 0), one that leaves ahead of the group's first JOIN, or a beacon that is not a
    /// JOIN.
    #[test]
    fn a_transmit_state_kept_by_value_sends_through_its_send_place() {
        let transmit = GroupTransmit::<Frozen>::new(&params(), None, &SessionLimits::BUILD)
            .expect("the heap takes the batch");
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

    /// A transmit state ends its keep-alive tick with a KeepAlive only where nothing of the group
    /// left in it: its JOIN by the holder's own send and a frame the socket took each speak in
    /// the tick, and a KeepAlive's own send is no speech in the next. The CONTROL is the tick the
    /// beacon spoke in. Turned red by a JOIN sent by the holder's send that marks nothing
    /// (`GroupTxCore::write_join`), a datagram the socket took that marks nothing
    /// (`TxWire::offer`), or a tick that ends with a KeepAlive whatever left in it.
    #[test]
    fn a_transmit_state_keeps_alive_only_a_tick_nothing_left_in() {
        let transmit = GroupTransmit::<Frozen>::new(&params(), None, &SessionLimits::BUILD)
            .expect("the heap takes the batch");
        let mut wire = Wire::default();
        let keep_alive = [wz_codecs::wire_const::T_MID_KEEP_ALIVE];
        let keep_alives = |wire: &Wire| {
            wire.seen
                .iter()
                .filter(|datagram| datagram.as_slice() == keep_alive)
                .count()
        };
        assert!(transmit.beacon(&mut wire));
        assert!(transmit.end_keep_alive_tick(&mut wire), "the tick ends");
        assert_eq!(
            keep_alives(&wire),
            0,
            "CONTROL: the beacon spoke in the tick"
        );
        assert!(transmit.end_keep_alive_tick(&mut wire));
        assert_eq!(keep_alives(&wire), 1, "a quiet tick ends with a KeepAlive");
        assert!(transmit.end_keep_alive_tick(&mut wire));
        assert_eq!(
            keep_alives(&wire),
            2,
            "the KeepAlive was no speech in the next"
        );
        let offer = multicast_tx_offer_put_literal("demo/lent", b"v").expect("a put");
        transmit.send(&mut wire, &offer);
        assert_eq!(
            wire.seen.last().map(|datagram| mid(datagram)),
            Some(wz_codecs::wire_const::T_MID_FRAME),
            "CONTROL: the frame left"
        );
        assert!(transmit.end_keep_alive_tick(&mut wire));
        assert_eq!(keep_alives(&wire), 2, "the frame spoke in the tick");
        assert!(transmit.end_keep_alive_tick(&mut wire));
        assert_eq!(keep_alives(&wire), 3);
    }
}

#[cfg(all(test, feature = "session-slot"))]
mod place_tests {
    use super::{TransmitPlace, FIXED_DATAGRAM_BYTES};

    static PLACE: TransmitPlace = TransmitPlace::new();

    /// A place's bytes are one datagram, held by one transmit state at a time and free again once
    /// it lets them go. Turned red by a place that hands its bytes to two holders, or keeps them
    /// after the holder went (`PlacedBatch`'s drop).
    #[test]
    fn a_transmit_place_holds_one_batch_until_it_is_let_go() {
        let mut held = PLACE.claim().expect("a free place");
        assert_eq!(held.as_ref().len(), FIXED_DATAGRAM_BYTES);
        if let Some(first) = held.as_mut().first_mut() {
            *first = 7;
        }
        assert!(PLACE.claim().is_none(), "held by the first");
        drop(held);
        let again = PLACE.claim().expect("let go");
        assert_eq!(again.as_ref().first(), Some(&7));
    }
}
