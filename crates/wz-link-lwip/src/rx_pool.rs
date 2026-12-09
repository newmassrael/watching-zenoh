// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y599 — the MCU receive seam: slots the reader borrows and returns,
//! over the SCE-generated buffer-pool lifecycle FSM.
//!
//! ## Why this exists
//!
//! Until this module the four `out/wz-link-lwip/*_pool_mcu.rs` emits were
//! consumed for their CONSTANTS only — [`rx_sockets`](crate::rx_sockets)
//! turned `SLOT_COUNT` / `SLOT_SIZE` into `LwipUdpSocket<N, Q>` const
//! generics and the seven-state slot lifecycle had zero callers. The pool was
//! a dimension oracle, not a pool. [`RxSlots`] is the seam that makes it one.
//!
//! ## The seam's shape, and what it deliberately hides
//!
//! A reader asks for the bytes of a received datagram and says when it is
//! done. It does NOT learn how the bytes got into the slot. That is the whole
//! point: on the host / QEMU profile the CPU copies them out of an lwIP
//! `pbuf`, and on a descriptor-ring MAC the peripheral writes them directly.
//! Both end at the same place — a slot holding `len` bytes, borrowed then
//! returned — so both can sit behind this trait without the session tier
//! branching on which one it got.
//!
//! ## What this trait is NOT, stated so it is not stretched later
//!
//! It is the pool-facing half: reserve, fill, read, release. It does not
//! model the ARMING half (`link_arm_rx` -> `dma_start_rx` -> `rx_complete`),
//! because arming needs something this API does not give: the ADDRESS of a
//! slot that is armed but not yet filled, to hand to a MAC's buffer-request
//! callback.
//!
//! R311y606 — that used to read "cannot be built", measured against the emit
//! at vendor/sce `ef4c2fe4d5`, where `Slot<DmaArmedRx>` carried only `idx()`
//! and the pool's `storage` was private. It was sent upstream and answered:
//! `62794d8c4b` publishes the address and the reverse map, and the arm half
//! now lives in [`rx_ring`](crate::rx_ring). A CPU-fill adapter still needs
//! none of it, which is why the two halves are still two traits.
//!
//! Nor does it model a CIRCULAR-DMA source (zenoh-pico's serial port,
//! `vendor/zenoh-pico/src/system/threadx/stm32/network.c:4`), where the
//! peripheral writes a ring continuously and software reads behind it. That
//! shape has no reserve/release pair at all and must not be forced through
//! this one.
//!
//! ## The accounting gate
//!
//! [`RxSlots::free_count`] is the reason this seam is worth having beyond
//! tidiness: a reader that drops a slot instead of releasing it shows up as a
//! freelist that never returns to `SLOT_COUNT`. That is exactly the failure
//! SCE shipped and fixed at `4f31430001` — a pool whose arm edge had no
//! return path died on first use, and no consumer could see it because no
//! consumer counted. The tests below count.

#[cfg(not(feature = "static-link-storage"))]
use alloc::boxed::Box;

use core::ffi::c_void;
use core::marker::PhantomPinned;
use core::pin::Pin;
use core::ptr::NonNull;

use heapless::spsc::Queue;
use lwip_sys::{
    err_enum_t_ERR_OK, ip_addr_t, pbuf, pbuf_copy_partial, pbuf_free, u16_t, udp_bind, udp_new,
    udp_pcb, udp_recv, udp_remove,
};

use crate::{send_datagram, LinkError, LwipLink};

// R2737 — `RxSlots` and `impl_rx_slots` MOVED to `wz-runtime-core`, and the
// re-export below keeps every caller in this crate spelling them the same way.
//
// They were defined here because this was the only tier with a link-RX pool to
// see through them. The AP profile is getting one, and a second copy of the
// trait there would be a variant set split across a crate boundary — the shape
// where neither copy's tests can see the other drift.
//
// The destination is the trait-skeleton tier, not the protocol tier. The
// dependency list here is two entries long on purpose, and the protocol tier
// sits ABOVE the link tier, so sharing a trait through it would have run the
// layering backwards. `wz-runtime-core` declares nothing of its own, which is
// what makes it reachable from here at all.
use wz_runtime_core::impl_rx_slots;
pub use wz_runtime_core::rx_slots::RxSlots;

impl_rx_slots!(crate::scout_rx_pool_mcu, ScoutRxPoolMcu);
impl_rx_slots!(
    crate::session_rx_pool_mcu_multicast,
    SessionRxPoolMcuMulticast
);

// The unicast session pool is ONE module under two names: the default emit or
// the slim one, never both (`lib.rs:116,136`). The impl carries the same gate
// as the module it names — a helper whose cfg is narrower than the item it
// calls is the G7 shape, and here it is the emit that is gated, so the impl
// must be too.
#[cfg(not(feature = "buffer-pool-session-rx-slim"))]
impl_rx_slots!(crate::session_rx_pool_mcu, SessionRxPoolMcu);
#[cfg(feature = "buffer-pool-session-rx-slim")]
impl_rx_slots!(crate::session_rx_pool_mcu_minimal, SessionRxPoolMcuMinimal);

// The Ethernet receive pool (`mac-rx-pool`), the same gate as its module.
#[cfg(feature = "mac-rx-pool")]
impl_rx_slots!(crate::eth_rx_pool_mcu, EthRxPoolMcu);

// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
// The CPU-fill adapter: an lwIP UDP socket whose received bytes land in
// pool slots instead of an inline `heapless::Vec` per queue entry.
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

/// One received datagram: the slot holding it, how much of the slot is
/// live, and who sent it.
///
/// Not public — a caller never holds this, because holding it would mean
/// holding a slot, and the borrow-then-return discipline exists precisely so
/// that cannot happen by accident. [`PooledUdpRx::recv_with`] lends the bytes
/// and takes the slot back before it returns.
struct Received<S> {
    slot: S,
    len: usize,
    src_addr: u32,
    src_port: u16,
}

struct PooledInner<P: RxSlots, const Q: usize> {
    pcb: NonNull<udp_pcb>,
    pool: P,
    queue: Queue<Received<P::Slot>, Q>,
    rx_drops: u32,
    rx_cut: u32,
    _pin: PhantomPinned,
}

impl<P: RxSlots, const Q: usize> PooledInner<P, Q> {
    /// A socket's state before its pcb exists: every slot free, nothing queued.
    fn new() -> Self {
        Self {
            pcb: NonNull::dangling(),
            pool: P::new(),
            queue: Queue::new(),
            rx_drops: 0,
            rx_cut: 0,
            _pin: PhantomPinned,
        }
    }
}

// Same rationale as `Inner`: referenced only under lwIP's NO_SYS=1
// cooperative model, and the raw pcb pointer is what rules out the automatic
// impl.
unsafe impl<P: RxSlots, const Q: usize> Send for PooledInner<P, Q> {}

/// A UDP receive socket that stages into an [`RxSlots`] pool.
///
/// The CPU-fill adapter named in this module's docs: the recv callback copies
/// the lwIP `pbuf` into a reserved slot, and [`recv_with`](Self::recv_with)
/// lends those bytes to a closure and returns the slot. A descriptor-ring
/// adapter would fill the slot by peripheral instead and expose the same
/// `recv_with`, which is the point of putting the closure at this boundary.
///
/// `Q` is the queue depth and must not exceed the pool's `SLOT_COUNT` — a
/// deeper queue than there are slots could never fill, and asserting it at
/// construction turns that into a startup failure rather than a permanent
/// under-run. Note `heapless::spsc::Queue<T, Q>` holds `Q - 1`, so the
/// pool always has at least one slot spare for the in-flight fill.
pub struct PooledUdpRx<P: RxSlots, const Q: usize> {
    inner: Pin<PooledBox<P, Q>>,
}

/// Where a pooled socket's state lives: a heap box by default, and with
/// `static-link-storage` a cell of the static pool it was bound out of
/// ([`PooledSocketPool`]). Pinned either way: lwIP holds its address.
#[cfg(not(feature = "static-link-storage"))]
type PooledBox<P, const Q: usize> = Box<PooledInner<P, Q>>;
#[cfg(feature = "static-link-storage")]
type PooledBox<P, const Q: usize> = crate::static_slots::Slot<PooledInner<P, Q>>;

/// Round 3277 (`static-link-storage`) -- the static storage for `S` pooled
/// sockets, declared by the image, as [`crate::UdpSocketPool`] is for the
/// heapless-queue sockets. A cell holds the socket's whole [`RxSlots`] pool
/// beside its queue.
#[cfg(feature = "static-link-storage")]
pub struct PooledSocketPool<P: RxSlots, const Q: usize, const S: usize>(
    crate::static_slots::SlotPool<PooledInner<P, Q>, S>,
);

#[cfg(feature = "static-link-storage")]
impl<P: RxSlots, const Q: usize, const S: usize> PooledSocketPool<P, Q, S> {
    /// An empty pool, for a `static`.
    pub const fn new() -> Self {
        Self(crate::static_slots::SlotPool::new())
    }

    /// How many sockets the pool holds at once.
    pub const fn capacity(&self) -> usize {
        S
    }

    /// How many of them are bound now.
    pub fn in_use(&self) -> usize {
        self.0.in_use()
    }

    /// How many binds found every cell taken, since boot.
    pub fn refusals(&self) -> u32 {
        self.0.refusals()
    }
}

#[cfg(feature = "static-link-storage")]
impl<P: RxSlots, const Q: usize, const S: usize> Default for PooledSocketPool<P, Q, S> {
    fn default() -> Self {
        Self::new()
    }
}

unsafe extern "C" fn pooled_recv_thunk<P: RxSlots, const Q: usize>(
    arg: *mut c_void,
    _pcb: *mut udp_pcb,
    p: *mut pbuf,
    addr: *const ip_addr_t,
    port: u16_t,
) {
    // SAFETY: `arg` is the `*mut PooledInner<P, Q>` handed to udp_recv at
    // bind; the Pin<Box<..>> keeps it at a stable address and NO_SYS=1 means
    // no concurrent borrow. Each (P, Q) gets its own monomorphisation.
    let inner = unsafe { &mut *(arg as *mut PooledInner<P, Q>) };

    if p.is_null() {
        return;
    }

    // Read the source before the pbuf is freed: lwIP may point `addr` into
    // the chain itself.
    let src_addr = if addr.is_null() {
        0
    } else {
        // SAFETY: non-null and valid while `p` is live; copied by value.
        unsafe { (*addr).addr }
    };
    // SAFETY: the callback owns `p` per the lwIP contract.
    let len = unsafe { (*p).tot_len as usize };

    // A datagram longer than a slot is dropped whole and counted as cut, apart from
    // back-pressure: cut to a slot, it would reach the reader as a frame the reader cannot read.
    if len > P::SLOT_SIZE {
        inner.rx_cut = inner.rx_cut.saturating_add(1);
        // SAFETY: caller-owned pbuf, freed exactly once on this path.
        unsafe { pbuf_free(p) };
        return;
    }

    // Reserve BEFORE copying. A pool with nothing free is back-pressure, and
    // the datagram is dropped with a count rather than partially staged.
    let Some(mut slot) = inner.pool.reserve() else {
        inner.rx_drops = inner.rx_drops.saturating_add(1);
        // SAFETY: caller-owned pbuf, freed exactly once on this path.
        unsafe { pbuf_free(p) };
        return;
    };

    {
        let buf = inner.pool.buf(&mut slot);
        // SAFETY: `buf` is SLOT_SIZE bytes and `len <= SLOT_SIZE`;
        // pbuf_copy_partial writes exactly `len`.
        unsafe {
            pbuf_copy_partial(p, buf.as_mut_ptr() as *mut c_void, len as u16, 0);
        }
    }
    // SAFETY: caller-owned pbuf, freed exactly once.
    unsafe {
        pbuf_free(p);
    }

    let received = Received {
        slot,
        len,
        src_addr,
        src_port: port,
    };
    if let Err(rejected) = inner.queue.enqueue(received) {
        // THE LEAK THAT WOULD OTHERWISE HIDE: a full queue must give the slot
        // back, or a burst permanently shrinks the freelist and the socket
        // goes quiet with no error anywhere. `free_count` is what makes this
        // visible, and `a_full_queue_returns_the_slot_it_could_not_hold`
        // is what proves it.
        inner.pool.release(rejected.slot);
        inner.rx_drops = inner.rx_drops.saturating_add(1);
    }
}

impl<P: RxSlots, const Q: usize> PooledUdpRx<P, Q> {
    /// Bind a fresh UDP pcb to `IP_ADDR_ANY:port` with a pool-backed receive
    /// path.
    ///
    /// # Panics
    ///
    /// If `Q > P::SLOT_COUNT` — a queue deeper than the pool can fill is a
    /// configuration error, and failing at bind is better than a socket that
    /// silently never reaches its declared depth.
    ///
    /// # Errors
    ///
    /// - [`LinkError::PcbExhausted`] if `udp_new` returns NULL.
    /// - [`LinkError::BindFailed`] if `udp_bind` rejects the port.
    #[cfg(not(feature = "static-link-storage"))]
    pub fn bind(link: &LwipLink, port: u16) -> Result<Self, LinkError> {
        assert!(
            Q <= P::SLOT_COUNT,
            "rx queue depth exceeds the pool's slot count"
        );
        Self::attach(link, Box::pin(PooledInner::new()), port)
    }

    /// Round 3277 (`static-link-storage`) -- `bind` over a cell of
    /// `pool`, a `static` the image declares, instead of a heap box. A bind that
    /// finds every cell taken is [`LinkError::SlotsExhausted`], counted in
    /// [`PooledSocketPool::refusals`]; the cell of a refused bind is given back.
    ///
    /// # Panics
    ///
    /// As `bind` does, if `Q > P::SLOT_COUNT`.
    #[cfg(feature = "static-link-storage")]
    pub fn bind_in<const S: usize>(
        link: &LwipLink,
        port: u16,
        pool: &'static PooledSocketPool<P, Q, S>,
    ) -> Result<Self, LinkError> {
        assert!(
            Q <= P::SLOT_COUNT,
            "rx queue depth exceeds the pool's slot count"
        );
        let slot = pool
            .0
            .claim_with(PooledInner::new)
            .ok_or(LinkError::SlotsExhausted)?;
        // SAFETY: a slot's value stays in its cell of a `static` until the slot
        // drops, and the cell is not reused before the value is dropped in place,
        // which is the pinning guarantee.
        Self::attach(link, unsafe { Pin::new_unchecked(slot) }, port)
    }

    /// Create the pcb, bind it, and hand lwIP the pinned state's address as the
    /// receive callback's argument; shared by both constructors.
    fn attach(
        _link: &LwipLink,
        mut inner: Pin<PooledBox<P, Q>>,
        port: u16,
    ) -> Result<Self, LinkError> {
        // SAFETY: no-arg allocator out of MEMP_NUM_UDP_PCB.
        let pcb_raw = unsafe { udp_new() };
        let Some(pcb) = NonNull::new(pcb_raw) else {
            return Err(LinkError::PcbExhausted);
        };

        let any: ip_addr_t = ip_addr_t { addr: 0 };
        // SAFETY: pcb valid, &any spans the call.
        let bind_err = unsafe { udp_bind(pcb.as_ptr(), &any, port) };
        if bind_err as core::ffi::c_int != err_enum_t_ERR_OK {
            // SAFETY: freshly allocated pcb; remove releases it.
            unsafe { udp_remove(pcb.as_ptr()) };
            return Err(LinkError::BindFailed(bind_err));
        }

        // SAFETY: pinned; only the pcb field is mutated, and the raw address
        // taken here stays valid for the socket's lifetime.
        let inner_mut = unsafe { Pin::get_unchecked_mut(inner.as_mut()) };
        inner_mut.pcb = pcb;
        let arg = inner_mut as *mut PooledInner<P, Q> as *mut c_void;
        // SAFETY: pcb + callback + arg all valid; the monomorphised thunk
        // matches the `PooledInner<P, Q>` cast inside it.
        unsafe { udp_recv(pcb.as_ptr(), Some(pooled_recv_thunk::<P, Q>), arg) };

        Ok(Self { inner })
    }

    /// Lend the next datagram's bytes to `f`, then return its slot.
    ///
    /// `None` when nothing has arrived since the last call. The closure — and
    /// not a returned value — is the seam: the bytes live in a pool slot, so
    /// handing them out by value would mean a copy and handing them out by
    /// reference would mean the caller holding a slot. This way the slot is
    /// back on the freelist before the call returns, on every path.
    pub fn recv_with<R>(&mut self, f: impl FnOnce(&[u8], u32, u16) -> R) -> Option<R> {
        // SAFETY: Pin<Box<..>> is address-stable; the borrow is scoped here.
        let inner = unsafe { Pin::get_unchecked_mut(self.inner.as_mut()) };
        let received = inner.queue.dequeue()?;
        let out = {
            let bytes = &inner.pool.bytes(&received.slot)[..received.len];
            f(bytes, received.src_addr, received.src_port)
        };
        inner.pool.release(received.slot);
        Some(out)
    }

    /// Send to `dst_addr:dst_port`; `dst_addr` is lwIP-native network byte
    /// order. A payload longer than the pool's slot width is refused whole
    /// ([`LinkError::TooLong`]): a socket does not send what a socket of its
    /// shape could not receive, and the receive side drops such a datagram whole,
    /// since a datagram cut to the slot reaches its reader as a frame the reader
    /// cannot read.
    pub fn send_to(
        &mut self,
        dst_addr: u32,
        dst_port: u16,
        payload: &[u8],
    ) -> Result<(), LinkError> {
        if payload.len() > P::SLOT_SIZE {
            return Err(LinkError::TooLong);
        }
        // SAFETY: pcb valid for the socket's life (Inner owns it).
        unsafe { send_datagram(self.inner.pcb.as_ptr(), dst_addr, dst_port, payload) }
    }

    /// Slots currently on the freelist — the accounting gate, exposed so a
    /// deploy can watch it rather than only the tests.
    pub fn free_slots(&self) -> usize {
        self.inner.pool.free_count()
    }

    /// Datagrams dropped on receipt for back-pressure: the pool was drained or
    /// the queue was full, told apart by reading [`free_slots`](Self::free_slots)
    /// alongside. A datagram longer than a slot counts in
    /// [`rx_cut_count`](Self::rx_cut_count) instead.
    pub fn rx_drop_count(&self) -> u32 {
        self.inner.rx_drops
    }

    /// Datagrams dropped whole on receipt because each was longer than a slot:
    /// read in part, each would be a frame its reader cannot read.
    pub fn rx_cut_count(&self) -> u32 {
        self.inner.rx_cut
    }
}

impl<P: RxSlots, const Q: usize> Drop for PooledUdpRx<P, Q> {
    fn drop(&mut self) {
        // Clear the callback before removing the pcb, so a datagram arriving
        // mid-drop cannot dispatch into a freed Inner. Same order as
        // `LwipUdpSocket`.
        // SAFETY: pcb valid; None + null is lwIP's documented teardown.
        unsafe {
            udp_recv(self.inner.pcb.as_ptr(), None, core::ptr::null_mut());
            udp_remove(self.inner.pcb.as_ptr());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pooled socket of the shape `P`, `Q`: the constructor itself on the default
    /// profile, and on `static-link-storage` a cell of a pool of one that the test
    /// leaks (a test is host code and may allocate; a firmware may not).
    fn bind_pooled<P: RxSlots + 'static, const Q: usize>(
        link: &LwipLink,
        port: u16,
    ) -> Result<PooledUdpRx<P, Q>, LinkError> {
        #[cfg(not(feature = "static-link-storage"))]
        {
            PooledUdpRx::bind(link, port)
        }
        #[cfg(feature = "static-link-storage")]
        {
            PooledUdpRx::bind_in(
                link,
                port,
                std::boxed::Box::leak(std::boxed::Box::new(PooledSocketPool::<P, Q, 1>::new())),
            )
        }
    }

    // The ACTIVE unicast session pool under either feature arm, so the slim
    // lane runs these tests too rather than compiling them out. A `#[cfg]` on
    // the tests themselves would leave the slim build asserting nothing about
    // the seam while still reporting green.
    #[cfg(not(feature = "buffer-pool-session-rx-slim"))]
    use crate::session_rx_pool_mcu::{SessionRxPoolMcu as ActiveSessionPool, SlotState};
    #[cfg(feature = "buffer-pool-session-rx-slim")]
    use crate::session_rx_pool_mcu_minimal::{
        SessionRxPoolMcuMinimal as ActiveSessionPool, SlotState,
    };

    /// The dims reaching the trait are the SSOT's. Asserted against
    /// [`crate::rx_sockets`]' constants rather than against literals, because
    /// those two are the pool's only consumers and the whole hazard is them
    /// disagreeing: `rx_sockets` sizes the socket, this seam sizes the slots,
    /// and a pool whose two readers picked different numbers would drop every
    /// datagram past the smaller of them.
    #[test]
    fn the_trait_carries_the_same_dims_the_socket_tier_reads() {
        std::assert_eq!(
            <ActiveSessionPool as RxSlots>::SLOT_COUNT,
            crate::rx_sockets::SESSION_RX_SLOTS
        );
        std::assert_eq!(
            <ActiveSessionPool as RxSlots>::SLOT_SIZE,
            crate::rx_sockets::SESSION_RX_SLOT_SIZE
        );
    }

    /// A full reserve -> fill -> read -> release cycle, driving the EMIT's
    /// lifecycle rather than this trait's bookkeeping: the slot's state is
    /// read back out of the generated `slot_state`, so a trait that "worked"
    /// while leaving the FSM untouched would fail here.
    #[test]
    fn one_cycle_moves_the_emitted_state_and_returns_the_slot() {
        let mut pool = <ActiveSessionPool as RxSlots>::new();
        std::assert_eq!(
            pool.free_count(),
            <ActiveSessionPool as RxSlots>::SLOT_COUNT
        );

        let mut slot = pool.reserve().expect("a fresh pool has a free slot");
        let idx = <ActiveSessionPool as RxSlots>::slot_idx(&slot);
        std::assert_eq!(pool.slot_state(idx), Some(SlotState::CpuMut));
        std::assert_eq!(
            pool.free_count(),
            <ActiveSessionPool as RxSlots>::SLOT_COUNT - 1
        );

        let payload: &[u8] = b"r311y599 cpu-filled slot";
        pool.buf(&mut slot)[..payload.len()].copy_from_slice(payload);
        std::assert_eq!(&pool.bytes(&slot)[..payload.len()], payload);

        pool.release(slot);
        std::assert_eq!(pool.slot_state(idx), Some(SlotState::Free));
        std::assert_eq!(
            pool.free_count(),
            <ActiveSessionPool as RxSlots>::SLOT_COUNT
        );
    }

    /// THE ACCOUNTING GATE. Cycle every slot in the pool several times over
    /// and require the freelist back at `SLOT_COUNT` each round.
    ///
    /// This is the shape of the defect SCE shipped and fixed at `4f31430001`:
    /// a pool whose slots left the freelist and had no path back died after
    /// `SLOT_COUNT` uses, silently, because nothing counted. Asserting only
    /// that `reserve` returned `Some` would pass on that pool for exactly one
    /// round and then wedge, so the loop runs three.
    #[test]
    fn the_freelist_returns_to_full_after_every_round() {
        let mut pool = <ActiveSessionPool as RxSlots>::new();
        let count = <ActiveSessionPool as RxSlots>::SLOT_COUNT;

        for round in 0..3 {
            let mut held = std::vec::Vec::new();
            for i in 0..count {
                let slot = pool
                    .reserve()
                    .unwrap_or_else(|| std::panic!("round {round}: slot {i} of {count} refused"));
                held.push(slot);
            }
            std::assert_eq!(
                pool.free_count(),
                0,
                "round {round}: pool should be drained"
            );
            std::assert!(
                pool.reserve().is_none(),
                "round {round}: a drained pool must refuse, not overcommit"
            );

            for slot in held {
                pool.release(slot);
            }
            std::assert_eq!(
                pool.free_count(),
                count,
                "round {round}: every slot must be back on the freelist"
            );
        }
    }

    /// Slots are distinct: filling one does not disturb another. Guards the
    /// index arithmetic the emit does on its `storage` array — an off-by-one
    /// there would alias two readers onto one buffer, which no state assertion
    /// would catch.
    #[test]
    fn two_slots_do_not_alias() {
        let mut pool = <ActiveSessionPool as RxSlots>::new();
        let mut a = pool.reserve().expect("slot a");
        let mut b = pool.reserve().expect("slot b");
        std::assert_ne!(
            <ActiveSessionPool as RxSlots>::slot_idx(&a),
            <ActiveSessionPool as RxSlots>::slot_idx(&b)
        );

        pool.buf(&mut a)[..4].copy_from_slice(b"AAAA");
        pool.buf(&mut b)[..4].copy_from_slice(b"BBBB");

        std::assert_eq!(&pool.bytes(&a)[..4], b"AAAA");
        std::assert_eq!(&pool.bytes(&b)[..4], b"BBBB");

        pool.release(a);
        pool.release(b);
        std::assert_eq!(
            pool.free_count(),
            <ActiveSessionPool as RxSlots>::SLOT_COUNT
        );
    }

    /// The CPU-fill adapter end to end: loop a datagram back to itself and
    /// take it through `recv_with`. Proves the recv callback staged into a
    /// POOL slot (not an inline buffer) and that the closure saw the bytes.
    #[test]
    fn pooled_socket_loopback_round_trip() {
        let (_serial, link) = crate::lwip_test_link();
        let port: u16 = 7451;
        let mut sock: PooledUdpRx<ActiveSessionPool, 4> =
            bind_pooled(&link, port).expect("bind pooled rx");
        let full = <ActiveSessionPool as RxSlots>::SLOT_COUNT;
        std::assert_eq!(sock.free_slots(), full);

        let payload: &[u8] = b"r311y599 pooled recv_with";
        sock.send_to(crate::ipv4_addr_loopback(), port, payload)
            .expect("send_to 127.0.0.1");
        link.poll_loopback();
        link.check_timeouts();

        // While the datagram sits in the queue its slot is OUT of the pool —
        // asserted so a "slot" that was never actually reserved would fail
        // here rather than pass the round trip by copying.
        std::assert_eq!(sock.free_slots(), full - 1);

        let seen = sock
            .recv_with(|bytes, _addr, src_port| (bytes.to_vec(), src_port))
            .expect("one datagram");
        std::assert_eq!(&seen.0[..], payload);
        std::assert_eq!(seen.1, port);

        // ...and back on the freelist the moment recv_with returned.
        std::assert_eq!(sock.free_slots(), full);
        std::assert_eq!(sock.rx_drop_count(), 0);
        std::assert!(sock.recv_with(|_, _, _| ()).is_none());
    }

    /// A datagram longer than a slot is refused whole on the way out, and dropped whole and
    /// counted on the way in, holding no slot; one of exactly a slot leaves and arrives whole (the
    /// CONTROL). Turned red by a send that cuts the datagram to a slot, or a receive copy that
    /// queues the first slot's worth of a longer one.
    #[test]
    fn a_datagram_past_a_slot_is_refused_and_dropped_whole_never_cut() {
        let (_serial, link) = crate::lwip_test_link();
        let (port, wide_port): (u16, u16) = (47_613, 47_614);
        let mut sock: PooledUdpRx<ActiveSessionPool, 4> =
            bind_pooled(&link, port).expect("bind pooled rx");
        let wide: crate::LwipUdpSocket<2048, 2> =
            crate::test_bind::bind(&link, wide_port).expect("bind the wide socket");
        let slot = <ActiveSessionPool as RxSlots>::SLOT_SIZE;
        let full = <ActiveSessionPool as RxSlots>::SLOT_COUNT;
        let to = crate::ipv4_addr_loopback();
        let past = std::vec![0x5Au8; slot + 1];

        std::assert_eq!(sock.send_to(to, port, &past), Err(LinkError::TooLong));
        wide.send_to(to, port, &past)
            .expect("a datagram past the slot leaves a wider socket");
        link.poll_loopback();
        link.check_timeouts();
        std::assert!(
            sock.recv_with(|_, _, _| ()).is_none(),
            "a cut datagram was queued"
        );
        std::assert_eq!(sock.rx_cut_count(), 1);
        std::assert_eq!(
            sock.rx_drop_count(),
            0,
            "a long datagram is not back-pressure"
        );
        std::assert_eq!(sock.free_slots(), full, "a dropped datagram holds no slot");

        sock.send_to(to, port, &past[..slot])
            .expect("CONTROL: exactly a slot leaves");
        link.poll_loopback();
        link.check_timeouts();
        let got = sock
            .recv_with(|bytes, _, _| bytes.len())
            .expect("CONTROL: exactly a slot arrives");
        std::assert_eq!(got, slot);
        std::assert_eq!(sock.rx_cut_count(), 1);
        std::assert_eq!(sock.rx_drop_count(), 0);
    }

    /// THE LEAK GUARD. Overflow the receive queue and require every slot back
    /// on the freelist afterwards.
    ///
    /// `heapless::spsc::Queue<T, Q>` holds `Q - 1`, so binding with `Q = 2`
    /// and sending four datagrams overflows it. The enqueue-failure path must
    /// hand its slot back; if it drops the slot instead, the socket loses one
    /// slot per overflowed datagram and eventually goes permanently silent
    /// with no error anywhere. That failure is invisible to a drop COUNTER —
    /// the count rises either way — which is why this asserts `free_slots`.
    #[test]
    fn a_full_queue_returns_the_slot_it_could_not_hold() {
        let (_serial, link) = crate::lwip_test_link();
        let port: u16 = 7452;
        let mut sock: PooledUdpRx<ActiveSessionPool, 2> =
            bind_pooled(&link, port).expect("bind pooled rx");
        let full = <ActiveSessionPool as RxSlots>::SLOT_COUNT;

        for i in 0..4u8 {
            sock.send_to(crate::ipv4_addr_loopback(), port, &[i; 8])
                .expect("send_to 127.0.0.1");
            link.poll_loopback();
            link.check_timeouts();
        }

        // Q = 2 holds one; the other three were refused by the queue.
        std::assert_eq!(
            sock.rx_drop_count(),
            3,
            "three datagrams should have overflowed"
        );
        std::assert_eq!(sock.rx_cut_count(), 0, "a full queue cuts nothing");
        // The one still queued holds a slot; the three refused must NOT.
        std::assert_eq!(
            sock.free_slots(),
            full - 1,
            "an overflowed datagram must give its slot back"
        );

        // Draining returns the last one too.
        std::assert!(sock.recv_with(|_, _, _| ()).is_some());
        std::assert_eq!(sock.free_slots(), full);
    }

    /// Each pool is a SEPARATE implementor with its own dims, so the scout
    /// pool's 8 / 256 cannot be mistaken for the session pool's 16 / 1536.
    /// The types being distinct is what stops a scout slot being released
    /// into the session pool; this only pins that the dims travel with them.
    #[test]
    fn each_pool_brings_its_own_dims() {
        use crate::scout_rx_pool_mcu::ScoutRxPoolMcu;
        use crate::session_rx_pool_mcu_multicast::SessionRxPoolMcuMulticast;

        std::assert_eq!(<ScoutRxPoolMcu as RxSlots>::SLOT_COUNT, 8);
        std::assert_eq!(<ScoutRxPoolMcu as RxSlots>::SLOT_SIZE, 256);
        std::assert_eq!(<SessionRxPoolMcuMulticast as RxSlots>::SLOT_COUNT, 32);
        std::assert_eq!(<SessionRxPoolMcuMulticast as RxSlots>::SLOT_SIZE, 1536);

        let mut scout = <ScoutRxPoolMcu as RxSlots>::new();
        let s = scout.reserve().expect("scout slot");
        std::assert_eq!(scout.free_count(), 7);
        scout.release(s);
        std::assert_eq!(scout.free_count(), 8);
    }
}
