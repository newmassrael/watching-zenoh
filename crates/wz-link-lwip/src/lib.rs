// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

#![no_std]
// R311az-3b-ii — crate-level real-build gate.
//
// The `lwip_real_build` cfg is set by this crate's build.rs based on
// `DEP_LWIP_LWIP_REAL_BUILD` (re-exposed by lwip-sys's `links =
// "lwip"` metadata). lwip-sys emits the value as:
//
//   - host build:                     lwip_real_build set (=1)
//   - cross + WZ_LWIP_PORT set:       lwip_real_build set (=1)
//   - cross + WZ_LWIP_PORT unset:     lwip_real_build NOT set (=0)
//
// When unset, the entire crate body collapses to an empty rlib so
// downstreams (wz facade with `runtime-coop`) can compile on bare-
// metal targets without a deploy port; the visible link tier on
// such builds is empty, but `cargo check` / `cargo build` succeed.
// When set, the real `LwipLink` + `LwipUdpSocket` are exposed and
// reference the real lwip-sys FFI symbols.
//
// Replaces R311az-3a's `cfg(not(target_os = "none"))` gate: cross +
// WZ_LWIP_PORT now exercises this crate end-to-end (preset-cortex-
// m4-default truthfulness full closure path).
#![cfg(lwip_real_build)]

//! wz-link-lwip — Phase W §5.C link tier; lwIP raw UDP API wrap.
//!
//! R311az-2 surface: [`LwipLink`] owns top-level `lwip_init` + the
//! loopback netif lifecycle; [`LwipUdpSocket`] wraps one `udp_pcb`
//! and bridges the raw-API recv callback into a bounded
//! `heapless::spsc::Queue<Datagram, 8>` per R311az-pre D4.
//!
//! ## Lifecycle expectations
//!
//! - `LwipLink::init()` calls `lwip_init` once per process. Multiple
//!   `LwipLink::init` calls are idempotent in the sense that
//!   `lwip_init` is safe to call twice (it re-runs the module inits;
//!   stats counters reset), but production deploys instantiate one
//!   `LwipLink` at boot and keep it alive for the lifetime of the
//!   binary.
//! - `LwipUdpSocket::bind(&link, port)` allocates a `Pin<Box<Inner>>`,
//!   creates the `udp_pcb`, binds to `IP_ADDR_ANY:port`, and registers
//!   the recv callback with the Inner's pinned address as the
//!   callback's `recv_arg`. Drop reverses the registration before
//!   removing the pcb so the dangling-arg window never opens.
//! - With `static-link-storage` (Round 3277, the MCU final binary's selector)
//!   the `Pin<Box<Inner>>` is a cell of a `static` pool the image declares
//!   ([`static_slots`], `LwipUdpSocket::bind_in`): the same address stability,
//!   a fixed capacity, a counted refusal when every cell is taken, and no heap.
//!
//! ## Callback safety (R311az-pre D4 + D5)
//!
//! The lwIP `udp_recv` callback runs in main-loop / ISR context on
//! the MCU; on the host smoke it runs synchronously inside
//! `netif_poll_all()` invoked from the test thread. In both cases
//! the model is single-threaded cooperative: the application thread
//! is not concurrently borrowing `&mut Inner` while the callback
//! mutates it. The unsafe cast `(arg as *mut Inner) -> &mut Inner`
//! is therefore well-formed under the NO_SYS=1 invariant.

// Round 3277 -- `static-link-storage` is the MCU final binary's selector: with it
// on, nothing this crate builds for a firmware reaches the heap, and the crate
// does not link `alloc` at all (a use that crept back is a compile error, not a
// silent allocation). The tests keep it: their MAC and cable doubles are host
// code and use `alloc::rc` and `alloc::collections`; so does the heap form of the
// cooperative engine's port (`alloc`), whose stack handle is an `Rc`.
#[cfg(any(not(feature = "static-link-storage"), feature = "alloc", test))]
extern crate alloc;

#[cfg(not(feature = "static-link-storage"))]
use alloc::boxed::Box;
use core::ffi::c_void;
use core::marker::PhantomPinned;
use core::pin::Pin;
use core::ptr::NonNull;
use heapless::spsc::Queue;
use heapless::Vec;

use lwip_sys::{
    err_enum_t_ERR_BUF, err_enum_t_ERR_MEM, err_enum_t_ERR_OK, igmp_joingroup, igmp_leavegroup,
    ip4_addr_t, ip_addr_t, lwip_init, netif_poll_all, pbuf, pbuf_alloc, pbuf_copy_partial,
    pbuf_free, pbuf_layer_PBUF_TRANSPORT, pbuf_take, pbuf_type_PBUF_RAM, sys_check_timeouts, u16_t,
    udp_bind, udp_new, udp_pcb, udp_recv, udp_remove, udp_sendto,
};

// ── R311ip — MCU rx buffer-pool SSOT consumers ──────────────────────
//
// The link tier's receive sockets size their per-datagram payload
// capacity (`N`) and rx-queue depth (`Q`) from the SCE-codegen'd
// buffer-pool SSOTs rather than hand-tuned constants — the link-tier
// sibling of `wz-runtime-coop`'s `reassembly_rx` consuming
// `reassembly_pool_mcu`. R311y22b: each `sce:kind="buffer-pool"` doc is
// codegen'd into the COMMITTED `out/wz-link-lwip/*.rs` by the `xtask` codegen
// SSOT (Layer B2 regen-diff gate) and `include!`-ed from there — build.rs no
// longer runs codegen (it only relays the lwip_real_build cfg); `rx_sockets`
// turns the emitted SLOT_COUNT / SLOT_SIZE into the `ScoutRxSocket` /
// `SessionRxSocket` typed aliases.

// The lint allows mirror wz-runtime-coop's reassembly_pool_mcu wrapper:
// the strip post-process drops the emit's file-head inner attributes, so
// they are restored here as outer attributes over the SCE pool API (the
// §5.E DMA slot lifecycle is dead code under the wz consumer, and the
// emitted `&'static str` consts trip clippy::redundant_static_lifetimes).

/// SCE-codegen'd MCU scout-rx buffer-pool SSOT — `sce:kind="buffer-pool"`
/// doc `sources/network/scout_rx_pool_mcu.scxml`. Exposes `SLOT_COUNT`
/// (rx-queue depth) and `SLOT_SIZE` (per-datagram payload cap).
#[allow(non_snake_case)]
#[allow(unused_imports)]
#[allow(dead_code)]
#[allow(unused_variables)]
#[allow(unused_mut)]
#[allow(clippy::all)]
pub mod scout_rx_pool_mcu {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-link-lwip",
        "/scout_rx_pool_mcu.rs"
    ));
}

/// SCE-codegen'd MCU session-rx buffer-pool SSOT — the default full-rate
/// profile `sources/network/session_rx_pool_mcu.scxml` (16 x 1536 ~=
/// 24.6 KB). Replaced by [`session_rx_pool_mcu_minimal`] under the
/// `buffer-pool-session-rx-slim` feature; both variants are committed under
/// `out/wz-link-lwip/`, and the `#[cfg]` here compiles exactly one.
#[cfg(not(feature = "buffer-pool-session-rx-slim"))]
#[allow(non_snake_case)]
#[allow(unused_imports)]
#[allow(dead_code)]
#[allow(unused_variables)]
#[allow(unused_mut)]
#[allow(clippy::all)]
pub mod session_rx_pool_mcu {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-link-lwip",
        "/session_rx_pool_mcu.rs"
    ));
}

/// SCE-codegen'd SLIM MCU session-rx buffer-pool SSOT — the constrained
/// nrf51-class profile `sources/network/session_rx_pool_mcu_minimal.scxml`
/// (4 x 256 ~= 1 KB). Selected over `session_rx_pool_mcu` by the
/// `buffer-pool-session-rx-slim` feature for Cortex-M0 / 16 KB-SRAM targets
/// (see the scxml header for the small-control-frame derivation).
#[cfg(feature = "buffer-pool-session-rx-slim")]
#[allow(non_snake_case)]
#[allow(unused_imports)]
#[allow(dead_code)]
#[allow(unused_variables)]
#[allow(unused_mut)]
#[allow(clippy::all)]
pub mod session_rx_pool_mcu_minimal {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-link-lwip",
        "/session_rx_pool_mcu_minimal.rs"
    ));
}

/// SCE-codegen'd MCU MULTICAST-session-rx buffer-pool SSOT
/// (`sources/network/session_rx_pool_mcu_multicast.scxml`, 32 x 1536 ~=
/// 49 KB) — the dims of the multicast transport receive socket
/// ([`rx_sockets::SessionMulticastRxSocket`]).
/// A DISTINCT pool from `session_rx_pool_mcu` (the unicast session pool):
/// a node can run a unicast session and a multicast group at once, each
/// with its own rx-queue, so the xtask always regenerates this committed pool
/// (independent of the `buffer-pool-session-rx-slim` toggle, which only selects
/// the unicast profile). 2x the unicast Q for the §3.1
/// multi-peer RxDispatch fan-in (see the scxml header).
#[allow(non_snake_case)]
#[allow(unused_imports)]
#[allow(dead_code)]
#[allow(unused_variables)]
#[allow(unused_mut)]
#[allow(clippy::all)]
pub mod session_rx_pool_mcu_multicast {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-link-lwip",
        "/session_rx_pool_mcu_multicast.rs"
    ));
}

/// SCE-codegen'd MCU session-TX buffer-pool SSOT
/// (`sources/network/session_tx_pool_mcu.scxml`, 8 x 1536 = 12 KiB): the slots
/// an outbound frame is encoded into and a MAC's DMA reads in place. Its
/// consumer is [`tx_pool`], and both exist only under the `tx-pool` feature, so
/// an image that does not install a pool carries neither.
#[cfg(feature = "tx-pool")]
#[allow(non_snake_case)]
#[allow(unused_imports)]
#[allow(dead_code)]
#[allow(unused_variables)]
#[allow(unused_mut)]
#[allow(clippy::all)]
pub mod session_tx_pool_mcu {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-link-lwip",
        "/session_tx_pool_mcu.rs"
    ));
}

/// SCE-codegen'd MCU Ethernet RECEIVE buffer-pool SSOT
/// (`sources/network/eth_rx_pool_mcu.scxml`, 16 x 1536 = 24 KiB): the slots a
/// descriptor-ring MAC's receive DMA writes frames into. Its consumer is
/// [`mac_rx_pool`], and both exist only under the `mac-rx-pool` feature, so an
/// image whose MAC owns its ring's buffers carries neither.
#[cfg(feature = "mac-rx-pool")]
#[allow(non_snake_case)]
#[allow(unused_imports)]
#[allow(dead_code)]
#[allow(unused_variables)]
#[allow(unused_mut)]
#[allow(clippy::all)]
pub mod eth_rx_pool_mcu {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-link-lwip",
        "/eth_rx_pool_mcu.rs"
    ));
}

// ARCHITECTURE section 9.2 -- the receive pool: the generated
// [`eth_rx_pool_mcu`], installed over storage the firmware places, as the
// buffers a descriptor-ring MAC's receive ring draws from
// ([`wz_runtime_core::MacRxPool`]).
#[cfg(feature = "mac-rx-pool")]
pub mod mac_rx_pool;

// ARCHITECTURE section 9.1 -- the transmit pool: with one installed, a datagram
// a socket sends ([`LwipUdpSocket::send_to`]) is copied into a slot of
// [`session_tx_pool_mcu`] when it fits one, and the slot's generated lifecycle
// follows the frame to the MAC and back.
#[cfg(feature = "tx-pool")]
pub mod tx_pool;

pub mod rx_sockets;

// R311y599 — the receive SEAM over the buffer-pool emits: slots a reader
// borrows and returns, hiding whether the CPU copied the bytes in or a
// peripheral wrote them. `rx_sockets` consumes the same emits for their
// dims; this consumes their LIFECYCLE, which until now had no caller.
pub mod rx_pool;

// R311y606 — the same seam's ARMING half: slots a bus master fills through a
// published address. Split from `rx_pool` because a CPU-fill adapter must
// not have to implement arming, and because the two halves became buildable
// a pin apart — the address accessors this needs arrived in vendor/sce
// `62794d8c4b`.
pub mod rx_ring;

// R2835 — an Ethernet netif whose MAC is a Rust driver: the interface a
// node reaches anything outside its own process through.
pub mod ethernet;

// Round 3277 -- fixed-memory step S7: address-stable storage for what lwIP
// keeps a pointer to (a socket's state, a netif's MAC), claimed out of a
// `static` the image declares, so the link owns no heap.
pub mod static_slots;

// One TCP connection over lwIP's raw API as a non-blocking byte stream (`tcp::LwipTcpSocket`), the
// stream counterpart of `LwipUdpSocket`. Off by default (`tcp`). NO `///` HERE, DELIBERATELY: rustdoc
// resolves a module's own `//!` links in the PARENT scope when the `pub mod` also has `///` docs, and
// the module's docs name items of the module.
#[cfg(feature = "tcp")]
pub mod tcp;

// The cooperative engine's port over lwIP (`coop`): the implementations of its socket traits
// (`DatagramSocket`, `StreamSocket`, `StreamDial`, `StreamListen`, `GroupTransport`) that a
// host's links are made of, as Zephyr's sockets are `wz-runtime-zephyr`'s.
#[cfg(feature = "coop")]
pub mod datagram;
#[cfg(feature = "coop")]
pub mod group;
#[cfg(feature = "coop")]
pub mod links;
#[cfg(all(feature = "coop", feature = "tcp"))]
pub mod stream;

// The SMSC LAN9118 MAC (R2836) is no longer a module here: a chip's driver is a
// crate of its own, `wz-eth-mac-lan9118`, that implements the `EthernetMac`
// seam from the dependency-free trait tier. A firmware that drives that chip
// depends on it directly, next to this crate.

// R311lu — also under `test-support` so the exposed `lwip_test_link` harness
// (which uses `std::sync` for its Once / Mutex) compiles for sibling crates'
// tests, not only this crate's own `#[cfg(test)]` build.
#[cfg(any(test, feature = "test-support"))]
extern crate std;

/// Test-only lwIP harness handle. lwIP under NO_SYS=1 keeps process-global
/// static state (netif list + udp_pcb / pbuf MEMP pools) and `lwip_init`
/// is NOT re-entrant — a second call asserts "netif already added" and
/// aborts — while cargo runs a binary's `#[test]`s on parallel threads.
/// This helper (a) runs `lwip_init` exactly once per process via a
/// [`std::sync::Once`] and (b) serializes every lwIP-touching test behind
/// one mutex. Hold the returned guard for the test body; drive the input
/// path through the returned [`LwipLink`].
///
/// R311lu — `pub` behind the `test-support` feature (was `pub(crate)`,
/// `#[cfg(test)]`-only) so a sibling crate's test binary shares THIS single
/// process-global `lwip_init` + multicast-netif setup across all its
/// lwIP-touching tests (wz-session-lwip's session_drive + multicast_drive
/// loops). Enable via a dev-dependency feature; never in a production build.
#[cfg(any(test, feature = "test-support"))]
pub fn lwip_test_link() -> (std::sync::MutexGuard<'static, ()>, LwipLink) {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    static INIT: std::sync::Once = std::sync::Once::new();
    let guard = LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // Test-only FFI: netif_get_loopif is gated behind LWIP_TESTMODE
    // (host port only); ip4_set_default_multicast_netif routes multicast
    // TX over a chosen netif so the multicast-RX smoke can loop a Scout
    // datagram back into ip_input.
    use lwip_sys::{ip4_set_default_multicast_netif, netif_get_loopif};
    // SAFETY: exactly one `lwip_init` per process, before any socket bind,
    // honouring the NO_SYS=1 single-thread contract. `LwipLink::init`'s own
    // call path is bypassed here so the second test does not re-init.
    INIT.call_once(|| {
        // SAFETY: single lwip_init per process under the NO_SYS=1 contract.
        unsafe { lwip_init() };
        // Route multicast TX over the loopback netif (NETIF_FLAG_IGMP via
        // LWIP_LOOPIF_MULTICAST) so a multicast send loops back into
        // ip_input and is accepted on the joined group.
        // SAFETY: called once, single-threaded; netif_get_loopif returns
        // lwIP's static loop_netif, valid for the process lifetime.
        unsafe { ip4_set_default_multicast_netif(netif_get_loopif()) };
    });
    // The Ethernet shim keeps a table of the interfaces it added and the default
    // route, both process-global like the rest of lwIP's state, and an interface
    // added by an earlier test would still be in it. Each test starts from none.
    // SAFETY: the guard above serializes every lwIP-touching test, so nothing is
    // using an interface while it is taken out; a firmware never calls this.
    unsafe { lwip_sys::wz_ethif_remove_all() };
    (
        guard,
        LwipLink {
            _no_send_sync: core::marker::PhantomData,
        },
    )
}

/// Round 3277 -- the binders a host test uses, so that one test body runs on both
/// profiles.
///
/// On the default profile each is the constructor the test always called. With
/// `static-link-storage` those constructors do not exist, and each of these
/// claims its socket or interface out of a pool of one cell that it leaks, which
/// is what a test (host code, free to allocate) may do and a firmware may not. A
/// test that is ABOUT the fixed storage (its capacity, its refusals, that it
/// allocates nothing) declares a real pool and calls `bind_in` / `add_in`
/// itself; this is for the rest, which are about something else and need a socket.
#[cfg(any(test, feature = "test-support"))]
pub mod test_bind {
    use crate::ethernet::{EthernetIf, EthernetIfError, EthernetMac, Ipv4Config};
    use crate::{LinkError, LwipLink, LwipUdpSocket};

    #[cfg(feature = "static-link-storage")]
    fn leaked<T>(pool: T) -> &'static T {
        std::boxed::Box::leak(std::boxed::Box::new(pool))
    }

    /// A socket of the shape `N`, `Q`.
    pub fn bind<const N: usize, const Q: usize>(
        link: &LwipLink,
        port: u16,
    ) -> Result<LwipUdpSocket<N, Q>, LinkError> {
        #[cfg(not(feature = "static-link-storage"))]
        {
            LwipUdpSocket::bind(link, port)
        }
        #[cfg(feature = "static-link-storage")]
        {
            LwipUdpSocket::bind_in(link, port, leaked(crate::UdpSocketPool::<N, Q, 1>::new()))
        }
    }

    /// The session socket, as `rx_sockets::bind_session_rx` binds it.
    pub fn session_rx(
        link: &LwipLink,
        port: u16,
    ) -> Result<crate::rx_sockets::SessionRxSocket, LinkError> {
        bind(link, port)
    }

    /// The scout socket, with its group joined, as `rx_sockets::bind_scout_rx`
    /// binds it.
    pub fn scout_rx(
        link: &LwipLink,
        port: u16,
    ) -> Result<crate::rx_sockets::ScoutRxSocket, LinkError> {
        let socket = bind(link, port)?;
        link.join_multicast_group(crate::rx_sockets::SCOUT_MULTICAST_GROUP)?;
        Ok(socket)
    }

    /// The multicast session socket, with `group` joined, as
    /// `rx_sockets::bind_session_multicast_rx` binds it.
    pub fn session_multicast_rx(
        link: &LwipLink,
        group: u32,
        port: u16,
    ) -> Result<crate::rx_sockets::SessionMulticastRxSocket, LinkError> {
        let socket = bind(link, port)?;
        link.join_multicast_group(group)?;
        Ok(socket)
    }

    /// Where a link opener binds session sockets from, for a test of the opener
    /// (`static-link-storage`): a leaked pool of eight, more than any one test holds.
    #[cfg(feature = "static-link-storage")]
    pub fn session_sockets() -> &'static dyn crate::rx_sockets::SessionSocketSource {
        leaked(crate::rx_sockets::SessionRxPool::<8>::new())
    }

    /// An Ethernet interface over `mac`.
    pub fn add_netif<M: EthernetMac + 'static>(
        link: &LwipLink,
        mac: M,
        ip: Ipv4Config,
    ) -> Result<EthernetIf<M>, EthernetIfError> {
        #[cfg(not(feature = "static-link-storage"))]
        {
            EthernetIf::add(link, mac, ip)
        }
        #[cfg(feature = "static-link-storage")]
        {
            EthernetIf::add_in(
                link,
                mac,
                ip,
                leaked(crate::ethernet::EthernetPool::<M, 1>::new()),
            )
        }
    }

    /// A TCP connection to `addr:port`, as `LwipTcpSocket::connect` starts one.
    #[cfg(feature = "tcp")]
    pub fn tcp_connect<const RX: usize>(
        link: &LwipLink,
        addr: [u8; 4],
        port: u16,
    ) -> Result<crate::tcp::LwipTcpSocket<RX>, crate::tcp::TcpError> {
        #[cfg(not(feature = "static-link-storage"))]
        {
            crate::tcp::LwipTcpSocket::connect(link, addr, port)
        }
        #[cfg(feature = "static-link-storage")]
        {
            crate::tcp::LwipTcpSocket::connect_in(
                link,
                addr,
                port,
                leaked(crate::tcp::TcpSocketPool::<RX, 1>::new()),
            )
        }
    }

    /// `listener` listening on `port`, as `LwipTcpListener::listen` starts it. With
    /// `static-link-storage` its connections are made in a leaked pool of the `S` cells
    /// its type names, so a test listener names an `S` above the connections it holds.
    #[cfg(feature = "tcp")]
    pub fn tcp_listen<const RX: usize, const Q: usize, const S: usize>(
        listener: &'static crate::tcp::LwipTcpListener<RX, Q, S>,
        port: u16,
    ) -> Result<(), crate::tcp::TcpError> {
        #[cfg(not(feature = "static-link-storage"))]
        {
            listener.listen(port)
        }
        #[cfg(feature = "static-link-storage")]
        {
            listener.listen_in(port, leaked(crate::tcp::TcpSocketPool::<RX, S>::new()))
        }
    }
}

/// R2390 (transport-multicast) — drive every interface's CARRIER, the injector
/// [`LwipLink::any_link_is_up`] is read against.
///
/// Test-support and not product, on purpose, and the asymmetry is the point:
/// the carrier bit is written by the PORT's MAC/PHY driver
/// (`netif_set_link_up` / `netif_set_link_down`, `netif.h:488-489`) and read by
/// wz. A loopback netif has no PHY, so nothing in a host or QEMU run ever drops
/// its carrier — without an injector the link-loss arm of the multicast drive
/// loop would have no witness at all, which is the shape a gate cannot tell
/// from an unreachable arm.
///
/// A caller MUST restore the carrier before it can panic: lwIP's netif state is
/// process-global, [`lwip_test_link`] hands out its lock with
/// `PoisonError::into_inner`, and a test that dies with the link down leaves
/// every later test in the binary running against a dead stack. Take the
/// outcome, restore, THEN assert.
#[cfg(any(test, feature = "test-support"))]
pub fn set_all_netif_links(up: bool) {
    // SAFETY: single-threaded under the `lwip_test_link` lock. The shim walks
    // lwIP's own interface list through `NETIF_FOREACH` and calls
    // `netif_set_link_up` / `netif_set_link_down`, both unconditional lwIP
    // entry points (not behind `LWIP_NETIF_LINK_CALLBACK`, which gates only
    // callback registration).
    unsafe { lwip_sys::wz_lwip_set_all_links(i32::from(up)) }
}

/// Maximum UDP datagram payload captured per receive (R311az-pre D4
/// per-link bounded shape). Sized to the standard 1500-byte Ethernet
/// MTU minus IP+UDP overhead, rounded up to a power of two for
/// `heapless::Vec` alignment friendliness.
pub const MAX_DATAGRAM: usize = 1500;

/// Default per-socket receive queue depth (R311az-pre D4: overflow
/// drops with a counter on `LwipUdpSocket::rx_drop_count`). The
/// eight-slot depth matches the lwipopts.h `MEMP_NUM_PBUF` value so
/// the queue and the pbuf pool can't deadlock each other under
/// sustained back-pressure. R311bq promoted from private to public
/// so deploys with tighter SRAM budgets can instantiate
/// `LwipUdpSocket<N, Q>` with a smaller `Q`.
pub const RX_QUEUE_DEPTH: usize = 8;

/// A received UDP datagram captured by the recv callback and routed
/// to the application via `LwipUdpSocket::try_recv`.
///
/// R311bq made the payload capacity a const generic so deploys with a
/// 16 KB SRAM budget (microbit / nrf51-class) can shrink the in-queue
/// footprint by picking a smaller `N`. The default `N = MAX_DATAGRAM`
/// (1500) preserves the R311az-2 public surface for callers that do
/// not name the generic.
#[derive(Debug, Clone)]
pub struct Datagram<const N: usize = MAX_DATAGRAM> {
    /// Payload bytes (length up to `N`).
    pub data: Vec<u8, N>,
    /// Source IPv4 address as lwIP stores it (network byte order in
    /// memory; treat as opaque u32 + format via `Ipv4Addr::from(...)`
    /// or by manual byte extraction).
    pub src_addr: u32,
    /// Source UDP port in host byte order.
    pub src_port: u16,
}

/// Errors that surface from the link layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkError {
    /// `udp_new` returned NULL — out of `MEMP_NUM_UDP_PCB`.
    PcbExhausted,
    /// `udp_bind` returned a non-OK lwIP err_t.
    BindFailed(i8),
    /// A socket was asked to bind out of a netif it cannot: lwIP lists none of the name, it or
    /// its link is down, it holds no IPv4 address, or the stack is built to send no multicast
    /// out of a chosen netif ([`LwipUdpSocket::bind_to_netif`]).
    NoInterface,
    /// `udp_sendto` returned a non-OK lwIP err_t.
    SendFailed(i8),
    /// pbuf allocation failure on the TX path.
    PbufAlloc,
    /// A datagram longer than the socket sends (its `N`, or the 65,535 bytes a pbuf's length
    /// holds) was refused whole: cut short, it would reach its peer as a frame the peer cannot
    /// read. The socket's own refusal by length, not an lwIP `err_t`.
    TooLong,
    /// `igmp_joingroup` / `igmp_leavegroup` returned a non-OK lwIP
    /// err_t — no `NETIF_FLAG_IGMP` netif is up, or the IGMP group pool
    /// (`MEMP_NUM_IGMP_GROUP`) is exhausted.
    MulticastJoinFailed(i8),
    /// Round 3277 (`static-link-storage`) -- every cell of the static pool a
    /// socket is bound out of is taken. The pool counts it
    /// ([`static_slots::SlotPool::refusals`]); nothing is allocated instead.
    SlotsExhausted,
    /// The heap had no room for a socket's state; nothing was bound.
    HeapRefused,
    /// [`LwipLink::route_multicast_over_loopback`] was called in a build
    /// WITHOUT the `loopif-multicast` feature (the loopback multicast egress
    /// routing is compiled out). A typed no-op result — never a silent success —
    /// per the feature-toggle-independent-signature rule.
    FeatureDisabled,
}

impl LinkError {
    /// `udp_sendto`'s refusal for no memory (`ERR_MEM`): no pbuf to put UDP's header in, or a
    /// datagram too long to take it (`vendor/lwip/src/core/udp.c` @ `packet too large to add a
    /// UDP header`).
    pub const SEND_NO_MEMORY: Self = Self::SendFailed(err_enum_t_ERR_MEM as i8);
    /// IP's output refusal for a pbuf with no room in front for IP's header (`ERR_BUF`,
    /// `vendor/lwip/src/core/ipv4/ip4.c` @ `not enough room for IP header in pbuf`).
    pub const SEND_NO_HEADER_ROOM: Self = Self::SendFailed(err_enum_t_ERR_BUF as i8);
}

/// Top-level link handle. Owns the `lwip_init` + netif state for the
/// process; one instance per deploy. Drop is a no-op at R311az-2
/// because lwIP has no "deinit" entry point; the process exit reclaims.
pub struct LwipLink {
    _no_send_sync: core::marker::PhantomData<*mut ()>,
}

/// The `static` that [`LwipLink::init_static`] hands out a reference to.
struct StaticLink(LwipLink);

// SAFETY: `LwipLink` is a zero-sized witness (a `PhantomData<*mut ()>` that keeps it
// `!Send` and `!Sync` so an owned handle stays on the thread that owns the stack).
// This `static` holds no state a thread could race on; what the handle's methods do
// is call into lwIP, whose single-thread contract (NO_SYS=1) is the caller's, as for
// every handle, owned or shared. `Sync` is what a `static` needs.
unsafe impl Sync for StaticLink {}

static STATIC_LINK: StaticLink = StaticLink(LwipLink {
    _no_send_sync: core::marker::PhantomData,
});

/// Whether [`LwipLink::init_static`] has brought lwIP up.
static STACK_UP: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

impl LwipLink {
    /// Initialise lwIP. Calls `lwip_init` and lets `netif_init` set
    /// up the loopback netif (LWIP_HAVE_LOOPIF + LWIP_NETIF_LOOPBACK
    /// in lwipopts.h). After this returns, `127.0.0.1` is routable.
    ///
    /// # Safety / re-entry
    ///
    /// Calling `init()` twice from a single thread is safe (lwIP's
    /// `lwip_init` is idempotent in the sense that it re-runs each
    /// module's init; counters reset). Concurrent calls from
    /// different threads are NOT supported — the NO_SYS=1 build is
    /// single-threaded by contract.
    pub fn init() -> Self {
        // SAFETY: lwip_init is C-level idempotent under NO_SYS=1; the
        // call sequence has no external preconditions.
        unsafe { lwip_init() };
        Self {
            _no_send_sync: core::marker::PhantomData,
        }
    }

    /// Initialise lwIP and hand back the one handle to it as a `&'static`: the
    /// handle of a node that has no heap to put an `Rc` of it in (fixed-memory
    /// step S9c). `LwipLink` holds nothing (it is the witness that `lwip_init` ran),
    /// so the handle is a zero-sized `static` and this allocates nothing.
    ///
    /// The first call runs `lwip_init`; a later call returns the same reference and
    /// runs nothing, because there is one stack and one handle to it, and bringing
    /// lwIP up a second time under a live loopback interface is not something the
    /// stack survives (it asserts that the interface is already added). It is
    /// called from the one thread that owns the stack, so the flag is read and
    /// written, not compare-exchanged: a target without atomic compare-exchange
    /// (ARMv6-M) has nothing more to offer a single thread.
    pub fn init_static() -> &'static LwipLink {
        if !STACK_UP.load(core::sync::atomic::Ordering::Acquire) {
            // SAFETY: as `init`: `lwip_init` has no preconditions under NO_SYS=1.
            unsafe { lwip_init() };
            STACK_UP.store(true, core::sync::atomic::Ordering::Release);
        }
        &STATIC_LINK.0
    }

    /// Drain the loopback netif's output queue into the ip_input
    /// path. Required after every TX to localhost for the recv
    /// callback to actually fire (LWIP_NETIF_LOOPBACK_MULTITHREADING=0
    /// defers the input on the sender thread).
    pub fn poll_loopback(&self) {
        // SAFETY: netif_poll_all walks lwIP's static loop_netif state;
        // no aliasing borrow exists in this single-thread model.
        unsafe { netif_poll_all() };
    }

    /// R311y190 — route multicast TX egress over the loopback netif so a
    /// bare-metal multicast build (QEMU / a real Cortex-M with a loop netif) runs
    /// a real IGMP-join + multicast-loopback roundtrip ON-TARGET. This is the
    /// no_std, deploy-callable promotion of the routing that was previously
    /// `test-support`-only in [`lwip_test_link`] — the exact
    /// `ip4_set_default_multicast_netif(netif_get_loopif())` call, minus the std
    /// `Mutex`/`Once` test scaffolding.
    ///
    /// Gated on `loopif-multicast`: the FFI symbols are emitted by bindgen ONLY
    /// when the port sets `LWIP_TESTMODE` (`netif_get_loopif` is
    /// `#if LWIP_TESTMODE && LWIP_HAVE_LOOPIF`), so the feature and a testmode
    /// port (e.g. `port/cross-test-mcast`) are coupled BY CONSTRUCTION — a
    /// `loopif-multicast` build against a non-testmode port fails to compile
    /// (fail-fast, self-guarding). NOTE the compile-coupling enforces
    /// `LWIP_TESTMODE` (for `netif_get_loopif`); the group JOIN additionally needs
    /// `LWIP_LOOPIF_MULTICAST` on the port, which is NOT compile-enforced — a
    /// testmode-but-non-loopif port would compile yet fail the join at runtime
    /// (the caller's FAIL path catches it, never a false success). So
    /// full-roundtrip correctness = this compile-coupling PLUS the runtime
    /// assertion, not the coupling alone.
    /// Signature-stable: the method is always present; with the feature off it is
    /// a typed [`LinkError::FeatureDisabled`] no-op, never a silent success.
    pub fn route_multicast_over_loopback(&self) -> Result<(), LinkError> {
        #[cfg(feature = "loopif-multicast")]
        {
            use lwip_sys::{ip4_set_default_multicast_netif, netif_get_loopif};
            // SAFETY: single-threaded NO_SYS=1 contract; netif_get_loopif returns
            // lwIP's static loop_netif (valid for the process lifetime) and this
            // is idempotent — the same call lwip_test_link runs on the host.
            unsafe { ip4_set_default_multicast_netif(netif_get_loopif()) };
            Ok(())
        }
        #[cfg(not(feature = "loopif-multicast"))]
        {
            Err(LinkError::FeatureDisabled)
        }
    }

    /// R2390 (transport-multicast) — does this node still have a network
    /// interface whose CARRIER is up?
    ///
    /// The MCU link-loss seam. lwIP's contract is that the port's MAC/PHY
    /// driver reports a carrier change by calling `netif_set_link_up` /
    /// `netif_set_link_down` (`netif.h:488-489`); the state it writes is the
    /// `NETIF_FLAG_LINK_UP` bit of each interface's `flags`, and
    /// `netif_is_link_up` is a MACRO over exactly that bit (`netif.h:491`), so
    /// there is no function to call — the flag is read off the struct. wz only
    /// READS it: writing it is the port's job, and a wz that wrote it would be
    /// claiming a carrier it cannot observe.
    ///
    /// `false` means EVERY interface is down, which is the condition a
    /// multicast group member experiences as link loss: no datagram can leave
    /// and none can arrive. It is deliberately a disjunction over the whole
    /// list rather than a check on one deploy-chosen netif — a node with a
    /// second live interface has not lost its link, and this way the reader
    /// needs no handle the deploy would have to thread down to it.
    ///
    /// An EMPTY interface list is `false` too, for the same reason: a node with
    /// no netif at all has no carrier. That is not the shape a booted deploy is
    /// in — `netif_init()` adds and link-ups the loop netif under
    /// `LWIP_HAVE_LOOPIF` (`vendor/lwip/src/core/netif.c:188-215`), which every
    /// port in this tree sets — so it is the vacuous arm, named rather than
    /// left to be discovered.
    /// R2390 — this walks the list in C (`lwip-sys/shim.c`) rather than in
    /// Rust, and the reason is a MEASUREMENT rather than taste: the first
    /// version read `netif.flags` and `netif.next` through the bindgen struct,
    /// and in the port a non-default feature build selects, bindgen emits
    /// `netif` as an OPAQUE type whose only field is `_address` — so those
    /// reads did not compile there. `netif_is_link_up` and `NETIF_FOREACH` are
    /// both C macros, so C is where the walk belongs, and lwIP's own macro is
    /// then the SSOT for the carrier bit instead of a literal duplicated here.
    pub fn any_link_is_up(&self) -> bool {
        // SAFETY: single-threaded NO_SYS=1 contract. The shim only walks lwIP's
        // own interface list through `NETIF_FOREACH` and reads each carrier
        // through `netif_is_link_up`; it takes no argument and stores nothing.
        unsafe { lwip_sys::wz_lwip_any_link_up() != 0 }
    }

    /// Pump expired lwIP timers (ARP retransmit, TCP slow timer, etc.).
    /// UDP-only configurations still need this if any timer-driven
    /// module is enabled (LWIP_ARP + LWIP_ICMP in our lwipopts).
    pub fn check_timeouts(&self) {
        // SAFETY: sys_check_timeouts walks lwIP's static timer list.
        unsafe { sys_check_timeouts() };
    }

    /// The port's millisecond clock, the one lwIP's own timers run on (`sys_now`). It wraps at
    /// `u32::MAX`: compare two readings with `wrapping_sub`.
    pub fn now_ms(&self) -> u32 {
        // SAFETY: reads the port's clock; no state.
        unsafe { lwip_sys::wz_lwip_now_ms() }
    }

    /// Join the IPv4 multicast `group` (network-byte-order u32, e.g.
    /// [`rx_sockets::SCOUT_MULTICAST_GROUP`]) on every IGMP-capable
    /// netif. After this, a [`LwipUdpSocket`] bound to the matching port
    /// receives datagrams addressed to the group — the mechanism zenoh
    /// multicast scouting (`udp/224.0.0.224:7446`) relies on.
    ///
    /// IGMP membership is a netif-level property in lwIP, independent of
    /// any single pcb; the deploy must have brought up a
    /// `NETIF_FLAG_IGMP` netif first (the host smoke uses the loopback
    /// netif, gated on `LWIP_LOOPIF_MULTICAST`).
    ///
    /// # Errors
    ///
    /// [`LinkError::MulticastJoinFailed`] if `igmp_joingroup` returns a
    /// non-OK `err_t` (no IGMP netif is up, or the group pool is full).
    pub fn join_multicast_group(&self, group: u32) -> Result<(), LinkError> {
        // IP4_ADDR_ANY (0.0.0.0) as the interface selector joins on
        // every IGMP-capable netif.
        let any: ip4_addr_t = ip4_addr_t { addr: 0 };
        let grp: ip4_addr_t = ip4_addr_t { addr: group };
        // SAFETY: both pointers are valid for the duration of the call;
        // igmp_joingroup only reads them. Under NO_SYS=1 the internal
        // LWIP_ASSERT_CORE_LOCKED is a no-op.
        let err = unsafe { igmp_joingroup(&any, &grp) };
        if err as core::ffi::c_int != err_enum_t_ERR_OK {
            return Err(LinkError::MulticastJoinFailed(err));
        }
        Ok(())
    }

    /// Leave the IPv4 multicast `group` previously joined via
    /// [`join_multicast_group`](LwipLink::join_multicast_group).
    /// Symmetric teardown; deploys that keep the link alive for the
    /// process lifetime rarely need it.
    ///
    /// # Errors
    ///
    /// [`LinkError::MulticastJoinFailed`] if `igmp_leavegroup` returns a
    /// non-OK `err_t` (the group was not joined).
    pub fn leave_multicast_group(&self, group: u32) -> Result<(), LinkError> {
        let any: ip4_addr_t = ip4_addr_t { addr: 0 };
        let grp: ip4_addr_t = ip4_addr_t { addr: group };
        // SAFETY: see join_multicast_group.
        let err = unsafe { igmp_leavegroup(&any, &grp) };
        if err as core::ffi::c_int != err_enum_t_ERR_OK {
            return Err(LinkError::MulticastJoinFailed(err));
        }
        Ok(())
    }
}

// Inner state shared between the recv callback and the application
// thread. Pinned via Pin<Box<Inner<N, Q>>> on the LwipUdpSocket; the
// callback receives a `*mut Inner<N, Q>` as the udp_pcb's `recv_arg`.
// R311bq: const-generic over the datagram payload capacity `N` and the
// rx queue slot count `Q` so deploys can shrink the in-queue footprint
// when SRAM is tight (microbit 16 KB picks `<128, 2>` ~= 280 bytes
// versus the default `<1500, 8>` ~= 12 KB).
struct Inner<const N: usize, const Q: usize> {
    pcb: NonNull<udp_pcb>,
    rx_queue: Queue<Queued<N>, Q>,
    rx_drops: u32,
    rx_cut: u32,
    /// `rx-hold`: whether a frame a MAC lent in place is held in the queue as
    /// the pbuf it arrived in ([`LwipUdpSocket::hold_lent_rx`]).
    #[cfg(feature = "rx-hold")]
    hold_lent: bool,
    _pin: PhantomPinned,
}

impl<const N: usize, const Q: usize> Inner<N, Q> {
    /// A socket's state before its pcb exists (nothing queued, nothing dropped), in a
    /// new heap box and pinned, written where it stays; `None` when the heap has no room.
    ///
    /// There is no by-value constructor: the state is the receive queue's size (24.7 KB
    /// for a session socket), and a value of that size is a local of whoever builds it.
    /// A heap build that went through one needed a stack that big (the FreeRTOS demo's
    /// task, 16 KiB, did not boot). A socket in a static cell is written by
    /// [`Self::init_in_place`] as well.
    #[cfg(not(feature = "static-link-storage"))]
    fn try_boxed() -> Option<Pin<Box<Self>>> {
        let layout = core::alloc::Layout::new::<Self>();
        // SAFETY: the layout is not zero-sized (the queue is in it); `init_in_place`
        // writes every field of the allocation, and an allocation it got from the
        // global allocator with this layout is what `Box::from_raw` takes back.
        unsafe {
            let at = alloc::alloc::alloc(layout).cast::<Self>();
            if at.is_null() {
                return None;
            }
            Self::init_in_place(at);
            Some(Box::into_pin(Box::from_raw(at)))
        }
    }

    /// Write a socket's state before its pcb exists at `at`, field by field, so the
    /// state is never a value of its own on any stack. The single list of fields.
    ///
    /// # Safety
    ///
    /// `at` must be aligned and valid for a write of `Self`; what it held is not dropped.
    // Not inlined, so the queue's size is not part of the frame of the caller, which is
    // the node's loop on the dial path.
    #[inline(never)]
    unsafe fn init_in_place(at: *mut Self) {
        use core::ptr::{self, addr_of_mut};
        // A field added to `Inner` and not written below would be read uninitialised. This
        // names every field with no `..`, so adding one without naming it here (and so without
        // writing it below) does not compile.
        let _every_field_is_written = |inner: &Self| {
            let Self {
                pcb: _,
                rx_queue: _,
                rx_drops: _,
                rx_cut: _,
                #[cfg(feature = "rx-hold")]
                    hold_lent: _,
                _pin: _,
            } = inner;
        };
        // Each gated statement opens with the path `ptr::write(`, not the macro: the
        // feature-public-surface census reads a gated line that starts with a macro
        // call as one that may expand to a public item.
        // SAFETY: the caller's; each field the list above names is written once through a
        // pointer to it.
        unsafe {
            ptr::write(addr_of_mut!((*at).pcb), NonNull::dangling());
            ptr::write(addr_of_mut!((*at).rx_queue), Queue::new());
            ptr::write(addr_of_mut!((*at).rx_drops), 0);
            ptr::write(addr_of_mut!((*at).rx_cut), 0);
            #[cfg(feature = "rx-hold")]
            ptr::write(addr_of_mut!((*at).hold_lent), false);
            ptr::write(addr_of_mut!((*at)._pin), PhantomPinned);
        }
    }
}

/// Where a socket's [`Inner`] lives: a heap box by default, and with
/// `static-link-storage` a cell of the static pool the socket was bound out of.
/// Either way it is pinned, because lwIP holds its address as the receive
/// callback's argument.
#[cfg(not(feature = "static-link-storage"))]
type InnerBox<const N: usize, const Q: usize> = Box<Inner<N, Q>>;
#[cfg(feature = "static-link-storage")]
type InnerBox<const N: usize, const Q: usize> = static_slots::Slot<Inner<N, Q>>;

/// Round 3277 (`static-link-storage`) -- the static storage for `S` sockets of
/// one shape (`N`, `Q`), declared by the image that owns the capacity decision:
///
/// ```text
/// static SESSION_SOCKETS: UdpSocketPool<SESSION_RX_SLOT_SIZE, SESSION_RX_SLOTS, 2> =
///     UdpSocketPool::new();
/// let socket = LwipUdpSocket::bind_in(&link, 7447, &SESSION_SOCKETS)?;
/// ```
///
/// Each cell is one socket's whole state, receive queue included, which is why
/// it is large: about `Q * (N + 12)` bytes (a session socket of the default
/// profile is 16 cells of 1536 bytes, 24.7 KB). A socket that drops gives its
/// cell back; a bind that finds every cell taken is [`LinkError::SlotsExhausted`],
/// counted in [`refusals`](Self::refusals).
#[cfg(feature = "static-link-storage")]
pub struct UdpSocketPool<const N: usize, const Q: usize, const S: usize>(
    static_slots::SlotPool<Inner<N, Q>, S>,
);

#[cfg(feature = "static-link-storage")]
impl<const N: usize, const Q: usize, const S: usize> UdpSocketPool<N, Q, S> {
    /// An empty pool, for a `static`.
    pub const fn new() -> Self {
        Self(static_slots::SlotPool::new())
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
impl<const N: usize, const Q: usize, const S: usize> Default for UdpSocketPool<N, Q, S> {
    fn default() -> Self {
        Self::new()
    }
}

/// One received datagram in a socket's receive queue.
///
/// Without `rx-hold` this has one variant and is laid out as the [`Datagram`] it
/// carries.
enum Queued<const N: usize> {
    /// Copied out of the pbuf lwIP delivered it in.
    Copied(Datagram<N>),
    /// ARCHITECTURE section 9.2 (`rx-hold`) -- the pbuf itself, kept: a frame a
    /// MAC lent in place, in one piece, whose payload is the datagram where the
    /// controller wrote it. Freeing the pbuf is what gives the MAC its buffer back.
    #[cfg(feature = "rx-hold")]
    Held(HeldDatagram),
}

/// A datagram held as the lent pbuf it arrived in (`rx-hold`).
#[cfg(feature = "rx-hold")]
struct HeldDatagram {
    p: NonNull<pbuf>,
    src_addr: u32,
    src_port: u16,
}

#[cfg(feature = "rx-hold")]
impl HeldDatagram {
    /// The datagram's bytes, in the pbuf's one piece.
    fn bytes(&self) -> &[u8] {
        // SAFETY: the queue holds the pbuf's only reference until it frees it, and
        // a held pbuf is one piece (`len == tot_len`) of `len` payload bytes.
        unsafe {
            let p = self.p.as_ptr();
            core::slice::from_raw_parts((*p).payload as *const u8, usize::from((*p).len))
        }
    }
}

/// A received datagram borrowed where a socket's receive queue holds it
/// ([`LwipUdpSocket::peek_recv`]): in the queue's own copy, or, for a frame a MAC
/// lent and the socket holds (`rx-hold`), in the buffer the controller wrote it to.
#[derive(Debug, Clone, Copy)]
pub struct DatagramView<'a> {
    /// The payload bytes.
    pub data: &'a [u8],
    /// Source IPv4 address as lwIP stores it, as [`Datagram::src_addr`].
    pub src_addr: u32,
    /// Source UDP port in host byte order.
    pub src_port: u16,
}

/// What the sockets that hold lent frames ([`LwipUdpSocket::hold_lent_rx`]) have
/// done with the datagrams they received, process-wide: how many a reader took
/// where they lay, and how many were copied (by the receive callback, for a
/// datagram that was not a lent frame of one piece, or out of a held frame by an
/// owned receive). A socket that does not hold counts nothing here.
#[cfg(feature = "rx-hold")]
pub mod rx_hold {
    use core::sync::atomic::{AtomicU32, Ordering};

    static IN_PLACE: AtomicU32 = AtomicU32::new(0);
    static COPIED: AtomicU32 = AtomicU32::new(0);

    /// Count one more. lwIP runs `NO_SYS`, on one thread, and so does every
    /// caller, so a load and a store make the increment: a read-modify-write
    /// instruction does not exist on every target this crate builds for.
    fn bump(counter: &AtomicU32) {
        counter.store(
            counter.load(Ordering::Relaxed).wrapping_add(1),
            Ordering::Relaxed,
        );
    }

    pub(crate) fn in_place() {
        bump(&IN_PLACE);
    }

    pub(crate) fn copied() {
        bump(&COPIED);
    }

    /// `(read in place, copied)` since boot.
    pub fn counts() -> (u32, u32) {
        (
            IN_PLACE.load(Ordering::Relaxed),
            COPIED.load(Ordering::Relaxed),
        )
    }
}

// Inner is referenced only by the lwIP single-thread cooperative
// model; the raw-pointer field rules out automatic Send/Sync. We
// keep the marker explicit for clarity.
unsafe impl<const N: usize, const Q: usize> Send for Inner<N, Q> {}

/// A UDP socket wrapping a single lwIP `udp_pcb`. Owns its receive
/// queue via `Pin<Box<Inner<N, Q>>>`; Drop unregisters the callback
/// before removing the pcb.
///
/// R311bq parameters:
/// - `N` — per-datagram payload capacity in bytes. Default
///   [`MAX_DATAGRAM`] (1500 — Ethernet MTU minus IP+UDP). Slim deploys
///   pick a smaller `N` to match the application's known payload size.
/// - `Q` — receive queue slot count. Default [`RX_QUEUE_DEPTH`] (8 —
///   matches lwipopts.h `MEMP_NUM_PBUF`). Slim deploys with single-
///   inflight echo semantics pick `Q = 1` or `Q = 2`.
///
/// The default `LwipUdpSocket` (no turbofish) keeps the R311az-2 shape
/// for code that does not need to slim the footprint.
pub struct LwipUdpSocket<const N: usize = MAX_DATAGRAM, const Q: usize = RX_QUEUE_DEPTH> {
    inner: Pin<InnerBox<N, Q>>,
}

unsafe extern "C" fn recv_thunk<const N: usize, const Q: usize>(
    arg: *mut c_void,
    _pcb: *mut udp_pcb,
    p: *mut pbuf,
    addr: *const ip_addr_t,
    port: u16_t,
) {
    // SAFETY: `arg` is the same `*mut Inner<N, Q>` we passed to
    // udp_recv when binding; Inner is `Pin<Box<...>>`-stable and the
    // NO_SYS=1 cooperative model guarantees no concurrent borrow. Each
    // (N, Q) monomorphisation gets its own fn pointer; lwIP receives
    // the correct one because `bind` passes `recv_thunk::<N, Q>`.
    let inner = unsafe { &mut *(arg as *mut Inner<N, Q>) };

    if p.is_null() {
        return;
    }

    // lwIP doc note: `addr` may point into the pbuf chain, so read it
    // BEFORE we copy + free the pbuf. The IPv4 word is a plain u32
    // and is copied by value here.
    let src_addr = if addr.is_null() {
        0
    } else {
        // SAFETY: addr non-null and points to a valid ip_addr_t while
        // p is live; we copy the u32 by value.
        unsafe { (*addr).addr }
    };

    // SAFETY: pbuf 'p' is owned by the callback per lwIP contract;
    // tot_len is the total chained payload length in bytes.
    let len = unsafe { (*p).tot_len as usize };

    // A datagram longer than the socket takes is dropped whole and counted as cut, apart from
    // the queue's back-pressure: cut to `N`, it would reach the reader as a frame the reader
    // cannot read. `tot_len` is the whole datagram's length, so no read is needed to know it.
    if len > N {
        inner.rx_cut = inner.rx_cut.saturating_add(1);
        // SAFETY: caller-owned pbuf, freed exactly once on this path.
        unsafe { pbuf_free(p) };
        return;
    }

    // ARCHITECTURE section 9.2 (`rx-hold`) -- a frame a MAC lent in place, whose
    // datagram lies in one piece of it, is kept as it is: the queue takes the
    // callback's reference to the pbuf, and the bytes stay where the controller
    // wrote them until a reader has read them there. Everything else (a datagram
    // lwIP reassembled from fragments into a chain, a frame lwIP copied in) is
    // copied below, as without it.
    #[cfg(feature = "rx-hold")]
    if inner.hold_lent {
        // SAFETY: `p` is live and the callback's; the shim only compares its
        // custom free function with its own.
        let one_lent_piece =
            unsafe { usize::from((*p).len) == len && lwip_sys::wz_ethif_rx_is_lent(p) != 0 };
        if one_lent_piece {
            let held = Queued::Held(HeldDatagram {
                // SAFETY: checked non-null at the top.
                p: unsafe { NonNull::new_unchecked(p) },
                src_addr,
                src_port: port,
            });
            if inner.rx_queue.enqueue(held).is_err() {
                inner.rx_drops = inner.rx_drops.saturating_add(1);
                // SAFETY: the queue refused the reference, so it is freed here,
                // once, which gives the MAC its buffer back.
                unsafe { pbuf_free(p) };
            }
            return;
        }
        rx_hold::copied();
    }

    let mut data: Vec<u8, N> = Vec::new();
    if data.resize_default(len).is_ok() {
        // SAFETY: data has `len` initialised bytes;
        // pbuf_copy_partial writes exactly that many.
        unsafe {
            pbuf_copy_partial(p, data.as_mut_ptr() as *mut c_void, len as u16, 0);
        }
    }
    // SAFETY: caller-owned pbuf; we always free exactly once.
    unsafe {
        pbuf_free(p);
    }

    let datagram = Datagram::<N> {
        data,
        src_addr,
        src_port: port,
    };
    if inner.rx_queue.enqueue(Queued::Copied(datagram)).is_err() {
        inner.rx_drops = inner.rx_drops.saturating_add(1);
    }
}

impl<const N: usize, const Q: usize> LwipUdpSocket<N, Q> {
    /// Bind a fresh UDP pcb to `IP_ADDR_ANY:port`. Registers the recv
    /// callback so incoming datagrams enqueue into the per-socket
    /// receive queue.
    ///
    /// # Errors
    ///
    /// - [`LinkError::PcbExhausted`] if `udp_new` returns NULL
    ///   (`MEMP_NUM_UDP_PCB` exhausted; bump the pool in lwipopts.h).
    /// - [`LinkError::BindFailed`] if `udp_bind` rejects the port
    ///   (e.g. already in use within the lwIP stack).
    /// - [`LinkError::HeapRefused`] if the heap has no room for the socket's
    ///   state, before any pcb is taken.
    #[cfg(not(feature = "static-link-storage"))]
    pub fn bind(link: &LwipLink, port: u16) -> Result<Self, LinkError> {
        let inner = Inner::try_boxed().ok_or(LinkError::HeapRefused)?;
        Self::attach(link, inner, port)
    }

    /// Round 3277 (`static-link-storage`) -- `bind` over a cell of
    /// `pool`, a `static` the image declares, instead of a heap box.
    ///
    /// The cell is claimed first and given back if the bind fails, so a refused
    /// bind leaves the pool as it found it. A socket that drops frees its cell.
    ///
    /// # Errors
    ///
    /// - [`LinkError::SlotsExhausted`] if every cell of `pool` is taken, counted in
    ///   [`UdpSocketPool::refusals`]; nothing is allocated instead.
    /// - Otherwise as `bind` is on the default build: the pcb is lwIP's, so
    ///   [`LinkError::PcbExhausted`] and [`LinkError::BindFailed`] stay.
    #[cfg(feature = "static-link-storage")]
    pub fn bind_in<const S: usize>(
        link: &LwipLink,
        port: u16,
        pool: &'static UdpSocketPool<N, Q, S>,
    ) -> Result<Self, LinkError> {
        // In place: the socket's state is its receive queue, 24.7 KB for a session
        // socket, and the dial path runs this below the node's loop on a 32 KB stack.
        //
        // SAFETY: `init_in_place` writes every field of the state it is given.
        let slot = unsafe { pool.0.claim_in_place(|at| Inner::init_in_place(at)) }
            .ok_or(LinkError::SlotsExhausted)?;
        // SAFETY: a slot's value stays in its cell of a `static` until the slot
        // drops, and the cell is not reused before the value is dropped in place,
        // which is the pinning guarantee.
        Self::attach(link, unsafe { Pin::new_unchecked(slot) }, port)
    }

    /// Create the pcb, bind it, and hand lwIP the pinned state's address as the
    /// receive callback's argument. Shared by both constructors, so the order
    /// that keeps the callback from outliving its argument is written once.
    fn attach(
        _link: &LwipLink,
        mut inner: Pin<InnerBox<N, Q>>,
        port: u16,
    ) -> Result<Self, LinkError> {
        // SAFETY: udp_new is a no-arg allocator from MEMP_NUM_UDP_PCB.
        let pcb_raw = unsafe { udp_new() };
        let Some(pcb) = NonNull::new(pcb_raw) else {
            return Err(LinkError::PcbExhausted);
        };

        // IPv4 ANY = 0.0.0.0 (network order is the same all-zeros).
        let any: ip_addr_t = ip_addr_t { addr: 0 };
        // SAFETY: pcb is valid, &any lifetime spans the call.
        let bind_err = unsafe { udp_bind(pcb.as_ptr(), &any, port) };
        if bind_err as core::ffi::c_int != err_enum_t_ERR_OK {
            // SAFETY: pcb was freshly allocated; remove releases it.
            unsafe { udp_remove(pcb.as_ptr()) };
            return Err(LinkError::BindFailed(bind_err));
        }

        // Wire the recv callback. We pin the Inner first so the arg
        // ptr is stable, then take its raw address.
        // SAFETY: Inner is pinned; we mutate only the pcb field.
        let inner_mut = unsafe { Pin::get_unchecked_mut(inner.as_mut()) };
        inner_mut.pcb = pcb;
        let arg = inner_mut as *mut Inner<N, Q> as *mut c_void;
        // SAFETY: pcb valid, callback fn valid, arg valid for inner's
        // lifetime. The monomorphised `recv_thunk::<N, Q>` matches the
        // `Inner<N, Q>` cast inside the callback.
        unsafe { udp_recv(pcb.as_ptr(), Some(recv_thunk::<N, Q>), arg) };

        Ok(Self { inner })
    }

    /// ARCHITECTURE section 9.2 (`rx-hold`) -- keep a received frame a MAC lent
    /// in place in this socket's queue as the pbuf it arrived in, instead of
    /// copying the datagram out of it, when the datagram lies in one piece of it
    /// and fits. A reader then reads it where the controller wrote it
    /// ([`peek_recv`](Self::peek_recv)), and giving it back
    /// ([`consume_recv`](Self::consume_recv)) frees the pbuf, which returns the
    /// buffer to the MAC.
    ///
    /// For a reader that reads in place: an owned receive
    /// ([`try_recv`](Self::try_recv)) of a held frame copies it then, so holding
    /// buys such a reader nothing and keeps the MAC's buffer out longer. How many
    /// frames may be held at once is bounded by the lwIP shim, which lends at most
    /// `WZ_ETHIF_RX_HELD_MAX` and copies the rest in; a MAC whose ring owns its
    /// buffers keeps a descriptor out of its ring for each one held, which is why
    /// the frames a socket holds should be a pool's slots (the `mac_rx_pool`
    /// module, under `mac-rx-pool`). The counts are
    /// [`rx_hold::counts`].
    #[cfg(feature = "rx-hold")]
    pub fn hold_lent_rx(&mut self, hold: bool) {
        // SAFETY: Pin<Box<Inner>> stable; only a plain field is written.
        let inner = unsafe { Pin::get_unchecked_mut(self.inner.as_mut()) };
        inner.hold_lent = hold;
    }

    /// R2841 — the port this socket is bound to. For a socket bound to port
    /// 0 this is the port lwIP chose, which is what a peer sees it send from.
    pub fn local_port(&self) -> u16 {
        // SAFETY: the pcb is valid for the socket's life (removed in Drop).
        unsafe { lwip_sys::wz_lwip_udp_local_port(self.inner.pcb.as_ptr()) }
    }

    /// Bind this socket, at the port it holds, to the IPv4 address of the netif lwIP names
    /// `name` (its two letters and its number, `lo0`), and send its multicast out of that
    /// netif, as zenoh-pico's lwIP open does to a unicast UDP socket whose endpoint names an
    /// interface (`vendor/zenoh-pico/src/link/transport/udp/udp_lwip.c` @
    /// `static z_result_t _z_udp_lwip_configure_interface(`). Answers the address bound, in
    /// lwIP's word.
    ///
    /// # Errors
    ///
    /// - [`LinkError::NoInterface`] where pico refuses the interface: no netif is named so, it
    ///   or its link is down, it holds no IPv4 address, or the stack is built without multicast
    ///   send options (`LWIP_MULTICAST_TX_OPTIONS`).
    /// - [`LinkError::BindFailed`] if `udp_bind` refuses the address.
    pub fn bind_to_netif(&mut self, name: &str) -> Result<u32, LinkError> {
        // lwIP reads the name as a C string; one longer than the room a netif's name takes, or
        // that a NUL would cut, names none.
        let mut text = [0u8; lwip_sys::NETIF_NAMESIZE as usize];
        if name.len() >= text.len() || name.as_bytes().contains(&0) {
            return Err(LinkError::NoInterface);
        }
        text[..name.len()].copy_from_slice(name.as_bytes());
        let Some(([letter0, letter1], num)) = netif_key(&text) else {
            return Err(LinkError::NoInterface);
        };
        let mut bound = 0;
        // SAFETY: the pcb is valid for the socket's life (removed in Drop) and `bound` writable
        // for the call, under the NO_SYS single-thread contract every caller of this crate is
        // already bound by.
        let answer = unsafe {
            lwip_sys::wz_lwip_udp_bind_netif(
                self.inner.pcb.as_ptr(),
                letter0,
                letter1,
                num,
                &mut bound,
            )
        };
        match answer {
            0 => Ok(bound),
            1..=3 => Err(LinkError::NoInterface),
            err => Err(LinkError::BindFailed(err as i8)),
        }
    }

    /// Send a datagram to `dst_addr:dst_port`. `dst_addr` is treated
    /// as already in network byte order (matching lwIP's
    /// `ip4_addr_t::addr` shape). For convenience constructors see
    /// [`ipv4_addr_loopback`] and [`ipv4_addr_from_octets`].
    ///
    /// Takes `&self`: a send reads the pcb and touches nothing the socket
    /// owns, so it can run while a received datagram is lent out of the
    /// queue ([`peek_recv`](Self::peek_recv)).
    ///
    /// The bytes are copied once, into the buffer lwIP sends from. With a
    /// transmit pool installed ([`tx_pool`], the `tx-pool` feature) that buffer
    /// is a slot of the pool when the datagram fits one, so a MAC that reads in
    /// place reads it there: every datagram a session sends arrives here as the
    /// bytes it encoded into its link's own outbound slot, and costs the one copy
    /// here and no second one into the MAC's ring. A datagram past a slot, or a
    /// dry pool, or none, takes a pbuf of lwIP's heap.
    ///
    /// A datagram longer than `N` is refused whole ([`LinkError::TooLong`]) and never cut: a
    /// socket of the same shape drops it whole on receipt, and a cut one would reach the peer
    /// as a frame the peer cannot read.
    pub fn send_to(&self, dst_addr: u32, dst_port: u16, payload: &[u8]) -> Result<(), LinkError> {
        if payload.len() > N {
            return Err(LinkError::TooLong);
        }
        #[cfg(feature = "tx-pool")]
        if let Some(slot) = u16::try_from(payload.len())
            .ok()
            .filter(|len| *len > 0)
            .and_then(TxPayload::from_pool)
        {
            let (at, capacity) = slot.storage();
            debug_assert!(
                capacity == payload.len(),
                "a slot is lent at the length asked"
            );
            // SAFETY: the slot was lent for exactly `payload.len()` writable bytes
            // at `at`, which nothing else touches until it is sent or dropped, and
            // `payload` is a separate borrow.
            unsafe { core::ptr::copy_nonoverlapping(payload.as_ptr(), at, payload.len()) };
            return self.send_tx_payload(slot, payload.len(), dst_addr, dst_port);
        }
        // SAFETY: the pcb is valid for the socket's life (removed in Drop).
        unsafe { send_datagram(self.inner.pcb.as_ptr(), dst_addr, dst_port, payload) }
    }

    /// Send the first `len` bytes of the pool slot `payload` to
    /// `dst_addr:dst_port` and give the slot to lwIP. The datagram is exactly
    /// what was written into the slot: no copy is made here. `&self` for the
    /// reason [`send_to`](Self::send_to) gives.
    #[cfg(feature = "tx-pool")]
    pub(crate) fn send_tx_payload(
        &self,
        mut payload: TxPayload,
        len: usize,
        dst_addr: u32,
        dst_port: u16,
    ) -> Result<(), LinkError> {
        if len > payload.capacity {
            return Err(LinkError::PbufAlloc);
        }
        // The slot is the link's from here: the CPU has written the frame, and
        // what follows is the send. However it ends (read in place by a MAC,
        // copied, refused), the slot goes home when lwIP lets go of the pbuf.
        if let Some(lent) = payload.lent.take() {
            tx_pool::arm(lent);
        }
        // SAFETY: `payload` owns a live single pbuf of `capacity >= len` bytes;
        // shrinking a pbuf to a length no greater than its own is the documented
        // use of `pbuf_realloc`, and it releases the unused tail.
        unsafe { lwip_sys::pbuf_realloc(payload.p.as_ptr(), len as u16) };
        let dst: ip_addr_t = ip_addr_t { addr: dst_addr };
        // SAFETY: the pcb is valid for the socket's life; the pbuf is ours and
        // `udp_sendto` never takes it (`send_datagram`); it is released when
        // `payload` drops, after any chain lwIP or a MAC still reads in place has
        // taken its own reference.
        let sent =
            unsafe { udp_sendto(self.inner.pcb.as_ptr(), payload.p.as_ptr(), &dst, dst_port) };
        if sent as core::ffi::c_int != err_enum_t_ERR_OK {
            Err(LinkError::SendFailed(sent))
        } else {
            Ok(())
        }
    }

    /// Non-blocking dequeue from the per-socket receive queue. Returns
    /// `None` if no datagram has arrived since the last call (callers
    /// must drive the lwIP input path via `LwipLink::poll_loopback`
    /// or — on the MCU — netif RX driver callbacks before re-trying).
    pub fn try_recv(&mut self) -> Option<Datagram<N>> {
        // SAFETY: Pin<Box<Inner<N, Q>>> stable; mutable borrow scoped
        // here.
        let inner = unsafe { Pin::get_unchecked_mut(self.inner.as_mut()) };
        match inner.rx_queue.dequeue()? {
            Queued::Copied(datagram) => Some(datagram),
            // An owned receive of a held frame copies it out now, and frees the
            // pbuf, which gives the MAC its buffer back.
            #[cfg(feature = "rx-hold")]
            Queued::Held(held) => {
                let mut data: Vec<u8, N> = Vec::new();
                // A held datagram was checked to fit `N` when it was queued.
                let _ = data.extend_from_slice(held.bytes());
                // SAFETY: the queue held the pbuf's only reference to it.
                unsafe { pbuf_free(held.p.as_ptr()) };
                rx_hold::copied();
                Some(Datagram {
                    data,
                    src_addr: held.src_addr,
                    src_port: held.src_port,
                })
            }
        }
    }

    /// The oldest received datagram, borrowed where the receive queue holds
    /// it and left queued: [`try_recv`](Self::try_recv) without the move out
    /// of the queue. `None` when nothing has arrived.
    ///
    /// The receive a reader makes that only needs the bytes for as long as it
    /// is reading them, and then gives the entry back with
    /// [`consume_recv`](Self::consume_recv). The entry stays in place while it
    /// is borrowed: the queue's producer, this socket's lwIP receive callback,
    /// fills only free entries, and it runs only inside lwIP's input
    /// processing (`NO_SYS=1`), which the reader drives itself and does not
    /// drive while it holds the borrow. A send is fine meanwhile: it takes
    /// `&self` and touches nothing the queue owns.
    ///
    /// For a frame the socket holds as a MAC lent it (`hold_lent_rx`, under
    /// `rx-hold`) the bytes are the frame's own, in
    /// the buffer the controller wrote them to.
    pub fn peek_recv(&self) -> Option<DatagramView<'_>> {
        Some(match self.inner.rx_queue.peek()? {
            Queued::Copied(datagram) => DatagramView {
                data: datagram.data.as_slice(),
                src_addr: datagram.src_addr,
                src_port: datagram.src_port,
            },
            #[cfg(feature = "rx-hold")]
            Queued::Held(held) => DatagramView {
                data: held.bytes(),
                src_addr: held.src_addr,
                src_port: held.src_port,
            },
        })
    }

    /// Remove the datagram [`peek_recv`](Self::peek_recv) lent. `false` when
    /// the queue was empty. A held frame's pbuf is freed, which gives the MAC its
    /// buffer back, and the frame counts as read in place (`rx_hold::counts`,
    /// under `rx-hold`).
    pub fn consume_recv(&mut self) -> bool {
        // SAFETY: Pin<Box<Inner<N, Q>>> stable; mutable borrow scoped here.
        let inner = unsafe { Pin::get_unchecked_mut(self.inner.as_mut()) };
        match inner.rx_queue.dequeue() {
            None => false,
            Some(Queued::Copied(_)) => true,
            #[cfg(feature = "rx-hold")]
            Some(Queued::Held(held)) => {
                // SAFETY: the queue held the pbuf's only reference to it.
                unsafe { pbuf_free(held.p.as_ptr()) };
                rx_hold::in_place();
                true
            }
        }
    }

    /// Number of datagrams dropped when the callback fired because the receive queue was
    /// full. R311az-pre D4 overflow accounting; a datagram too long for the socket is
    /// counted apart, by [`rx_cut_count`](Self::rx_cut_count).
    pub fn rx_drop_count(&self) -> u32 {
        self.inner.rx_drops
    }

    /// Number of datagrams dropped whole when the callback fired because each was longer
    /// than the socket takes (`N`): read in part, each would be a frame its reader cannot
    /// read.
    pub fn rx_cut_count(&self) -> u32 {
        self.inner.rx_cut
    }
}

/// R2851 — send one datagram from `pcb`, and give back the pbuf it took.
///
/// Every socket kind in this crate sends through here, so the pbuf's
/// ownership is decided in one place. `udp_sendto` never takes the caller's
/// pbuf, on success or on error (vendor/lwip/src/core/udp.c: "The pbuf is
/// not deallocated."). Both sends used to free it only on error, leaking
/// one pbuf per datagram: a fixed MCU heap ran dry within seconds, the node
/// stopped sending, and its peer's lease expired. The host port hid it,
/// because it allocates from libc malloc.
///
/// # Safety
/// `pcb` must be a live pcb from `udp_new`.
pub(crate) unsafe fn send_datagram(
    pcb: *mut udp_pcb,
    dst_addr: u32,
    dst_port: u16,
    payload: &[u8],
) -> Result<(), LinkError> {
    let len = u16::try_from(payload.len()).map_err(|_| LinkError::TooLong)?;
    // SAFETY: pbuf_alloc returns an owned pbuf chain or null.
    let p = unsafe { pbuf_alloc(pbuf_layer_PBUF_TRANSPORT, len, pbuf_type_PBUF_RAM) };
    if p.is_null() {
        return Err(LinkError::PbufAlloc);
    }
    // SAFETY: p has capacity `len`; payload is valid for `len` bytes.
    let take_err = unsafe { pbuf_take(p, payload.as_ptr() as *const c_void, len) };
    let result = if take_err as core::ffi::c_int != err_enum_t_ERR_OK {
        Err(LinkError::SendFailed(take_err))
    } else {
        let dst: ip_addr_t = ip_addr_t { addr: dst_addr };
        // SAFETY: the caller vouches for pcb; p is valid; &dst spans the call.
        let send_err = unsafe { udp_sendto(pcb, p, &dst, dst_port) };
        if send_err as core::ffi::c_int != err_enum_t_ERR_OK {
            Err(LinkError::SendFailed(send_err))
        } else {
            Ok(())
        }
    };
    // SAFETY: p is ours on every path above; the stack holds no reference.
    unsafe { pbuf_free(p) };
    result
}

/// A slot of the transmit pool lent as the pbuf one datagram is sent in
/// (ARCHITECTURE section 9.1): the pbuf's memory lies inside the slot, with room
/// in front of it for the headers lwIP puts there, so the headers and the payload
/// are contiguous and reach a MAC as one piece.
///
/// It owns the pbuf, and the slot until the slot is sent. Dropped unsent it gives
/// both back; sent through [`LwipUdpSocket::send_tx_payload`] the slot is armed,
/// and goes home when lwIP lets go of the pbuf, after a MAC that reads in place
/// has taken the reference of its own that keeps the frame alive.
#[cfg(feature = "tx-pool")]
pub(crate) struct TxPayload {
    p: NonNull<pbuf>,
    capacity: usize,
    /// The pool's handle while the slot is unsent, `None` once it was armed for
    /// the send (the free callback then takes it home).
    lent: Option<tx_pool::Lent>,
}

#[cfg(feature = "tx-pool")]
impl TxPayload {
    /// A slot of the installed transmit pool, as a payload of exactly `len`
    /// bytes, or `None` when no pool is installed, every slot is out, or `len`
    /// does not fit a slot.
    pub(crate) fn from_pool(len: u16) -> Option<Self> {
        let (p, lent) = tx_pool::lend(len)?;
        Some(Self {
            p,
            capacity: usize::from(len),
            lent: Some(lent),
        })
    }

    /// The first byte of the payload area and how many bytes it holds. Valid until
    /// this value is sent or dropped; the caller writes into it and nothing else
    /// touches it meanwhile.
    pub(crate) fn storage(&self) -> (*mut u8, usize) {
        // SAFETY: `p` is a live pbuf this value owns.
        let payload = unsafe { (*self.p.as_ptr()).payload } as *mut u8;
        (payload, self.capacity)
    }
}

#[cfg(feature = "tx-pool")]
impl Drop for TxPayload {
    fn drop(&mut self) {
        let unsent = self.lent.take();
        // SAFETY: `p` is ours. For a sent slot whoever still reads it holds a
        // reference of its own; the last one to go runs the free callback, which
        // takes the slot home. For an unsent one the callback leaves the slot to
        // the handle, given back just below.
        unsafe { pbuf_free(self.p.as_ptr()) };
        if let Some(lent) = unsent {
            tx_pool::abandon(lent);
        }
    }
}

impl<const N: usize, const Q: usize> Drop for LwipUdpSocket<N, Q> {
    fn drop(&mut self) {
        // Order: clear callback before removing pcb so a packet
        // arriving mid-drop doesn't dispatch into a free'd Inner.
        // SAFETY: pcb valid; clearing recv with None+null is the lwIP
        // documented teardown sequence.
        unsafe {
            udp_recv(self.inner.pcb.as_ptr(), None, core::ptr::null_mut());
            udp_remove(self.inner.pcb.as_ptr());
        }
        // A frame still held goes back to its MAC: its pbuf is freed, once.
        #[cfg(feature = "rx-hold")]
        {
            // SAFETY: Pin<Box<Inner>> stable; nothing else reaches the queue now
            // that the callback is gone.
            let inner = unsafe { Pin::get_unchecked_mut(self.inner.as_mut()) };
            while let Some(entry) = inner.rx_queue.dequeue() {
                if let Queued::Held(held) = entry {
                    // SAFETY: the queue held the pbuf's only reference to it.
                    unsafe { pbuf_free(held.p.as_ptr()) };
                }
            }
        }
    }
}

/// Build a lwIP `ip4_addr_t::addr` u32 from a `[a, b, c, d]` IPv4
/// dotted-quad. The output is in lwIP's network byte order so it can
/// be passed straight to `LwipUdpSocket::send_to`.
#[inline]
pub fn ipv4_addr_from_octets(octets: [u8; 4]) -> u32 {
    u32::from_le_bytes(octets)
}

/// 127.0.0.1 as a lwIP-native u32 word.
#[inline]
pub fn ipv4_addr_loopback() -> u32 {
    ipv4_addr_from_octets([127, 0, 0, 1])
}

/// The dotted quad of a lwIP-native u32 word; the inverse of
/// [`ipv4_addr_from_octets`].
#[inline]
pub fn ipv4_octets(addr: u32) -> [u8; 4] {
    addr.to_le_bytes()
}

/// R2841 — the address a datagram to `dst` leaves from: the address of the
/// interface lwIP routes it through, or `None` when none does. A socket bound
/// to any address has no source of its own until it sends; this is it.
///
/// No link witness: before `lwip_init` there are no interfaces, the route
/// lookup finds none, and the answer is `None`, which is true.
pub fn route_source(dst: u32) -> Option<u32> {
    // SAFETY: a read of lwIP's routing table under the NO_SYS single-thread
    // contract every caller of this crate is already bound by.
    let src = unsafe { lwip_sys::wz_lwip_route_src(dst) };
    (src != 0).then_some(src)
}

/// The names lwIP gives the netifs that hold `addr` (a lwIP-native word), each handed to `each`
/// in the list's order, or of every netif for 0, the unspecified address, which a socket bound to
/// it is on every interface by. A netif is named as `netif_index_to_name` names it: its two
/// letters and its number (`lo0`, `en0`). `false` when a name is not text, which leaves the
/// answer undetermined rather than short of that netif.
///
/// No link witness, as [`route_source`]: before `lwip_init` there are no netifs and none is
/// named, which is true.
pub fn netif_names_of(addr: u32, each: &mut dyn FnMut(&str)) -> bool {
    let mut name = [0u8; lwip_sys::NETIF_NAMESIZE as usize];
    for nth in 0..=u8::MAX {
        // SAFETY: a read of lwIP's netif list under the NO_SYS single-thread contract every caller
        // of this crate is already bound by; `name` holds the NETIF_NAMESIZE bytes it writes.
        if unsafe { lwip_sys::wz_lwip_netif_name_of(addr, nth, name.as_mut_ptr()) } == 0 {
            return true;
        }
        match core::ffi::CStr::from_bytes_until_nul(&name).map(core::ffi::CStr::to_str) {
            Ok(Ok(text)) => each(text),
            _ => return false,
        }
    }
    true
}

/// The two letters and the number a netif's name says, as lwIP's `netif_find` reads them
/// (`num = (u8_t)atoi(&name[2]);`): its first two bytes, and the number C's `atoi` reads after
/// them cut to a byte; `None` where that number is 0 and the name does not say `0` there, which
/// `netif_find` answers with no netif. Read here, so the stack finds the netif by its own fields
/// and an image with no C library links none for a name.
fn netif_key(text: &[u8]) -> Option<([u8; 2], u8)> {
    let byte = |at: usize| text.get(at).copied().unwrap_or(0);
    let mut at = 2;
    while matches!(byte(at), b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r') {
        at += 1;
    }
    let negative = byte(at) == b'-';
    if matches!(byte(at), b'+' | b'-') {
        at += 1;
    }
    let mut value: u32 = 0;
    while byte(at).is_ascii_digit() {
        value = value
            .wrapping_mul(10)
            .wrapping_add(u32::from(byte(at) - b'0'));
        at += 1;
    }
    if negative {
        value = value.wrapping_neg();
    }
    let num = value as u8;
    if num == 0 && byte(2) != b'0' {
        return None;
    }
    Some(([byte(0), byte(1)], num))
}

#[cfg(test)]
mod netif_key_tests {
    use super::netif_key;

    /// A name is read as `netif_find` reads it: two letters and the number after them, past
    /// leading blanks and a sign, cut to a byte, and up to the first byte that is no digit. A name
    /// whose number reads 0 without saying `0` names no netif. Turned red by a number read past
    /// its digits, one not cut to a byte, or a refusal of `0` written out.
    #[test]
    fn a_netif_name_is_read_as_netif_find_reads_it() {
        std::assert_eq!(netif_key(b"lo0\0\0\0"), Some(([b'l', b'o'], 0)));
        std::assert_eq!(netif_key(b"en12"), Some(([b'e', b'n'], 12)));
        std::assert_eq!(netif_key(b"en0x"), Some(([b'e', b'n'], 0)));
        std::assert_eq!(netif_key(b"en 7"), Some(([b'e', b'n'], 7)));
        std::assert_eq!(netif_key(b"en+3"), Some(([b'e', b'n'], 3)));
        std::assert_eq!(netif_key(b"en-1"), Some(([b'e', b'n'], 255)));
        std::assert_eq!(netif_key(b"en257"), Some(([b'e', b'n'], 1)));
        std::assert_eq!(netif_key(b"en256"), None);
        std::assert_eq!(netif_key(b"en"), None);
        std::assert_eq!(netif_key(b"enx"), None);
        std::assert_eq!(netif_key(b""), None);
    }
}

#[cfg(test)]
mod smoke {
    //! R311az-2 host smoke: bind a UDP socket to a port, send a
    //! datagram to 127.0.0.1 on the same port, drain the loopback
    //! netif, and verify the recv callback delivers the datagram into
    //! the per-socket queue.
    //!
    //! This proves the four R311az-pre D-decisions that R311az-2
    //! lands: D2 raw udp_* API, D3 lwip-sys FFI surface, D4 mpsc
    //! bridge with overflow drop, D5 cooperative poll-driven recv.

    use super::*;

    /// The loop netif holds 127.0.0.1 and is named as lwIP names it, `lo0`; an address no netif
    /// holds names none, which is an answer; the unspecified address names every netif, the loop
    /// netif among them. Turned red by a walk that names a netif of an address it does not hold,
    /// or names none of the unspecified address.
    #[test]
    fn a_netif_is_named_by_the_address_it_holds() {
        let (_serial, _link) = crate::lwip_test_link();
        let names = |octets: [u8; 4]| {
            let mut named = std::vec::Vec::new();
            std::assert!(netif_names_of(
                ipv4_addr_from_octets(octets),
                &mut |name: &str| named.push(std::string::String::from(name)),
            ));
            named
        };
        std::assert_eq!(names([127, 0, 0, 1]), ["lo0"]);
        std::assert!(names([192, 0, 2, 1]).is_empty());
        std::assert!(names([0, 0, 0, 0]).iter().any(|name| name == "lo0"));
    }

    /// A name lwIP lists no netif by, one longer than a netif's name takes, and the loop netif
    /// with its link down are each refused as no interface, as zenoh-pico refuses them, and the
    /// socket stays bound where it was: a datagram to it on the loopback still arrives. The loop
    /// netif with its link up (the CONTROL) is bound, at its address. Turned red by a bind that
    /// passes over a netif it cannot send by, or a refusal that leaves the socket unbound.
    #[test]
    fn a_socket_is_refused_a_netif_it_cannot_bind_out_of() {
        let (_serial, link) = crate::lwip_test_link();
        let port: u16 = 47_621;
        let mut sock: LwipUdpSocket<64, 4> = crate::test_bind::bind(&link, port).expect("bind");
        std::assert_eq!(sock.bind_to_netif("zz9"), Err(LinkError::NoInterface));
        std::assert_eq!(sock.bind_to_netif("lo0lo0"), Err(LinkError::NoInterface));
        set_all_netif_links(false);
        let down = sock.bind_to_netif("lo0");
        set_all_netif_links(true);
        std::assert_eq!(down, Err(LinkError::NoInterface));

        sock.send_to(ipv4_addr_loopback(), port, b"kept")
            .expect("send");
        link.poll_loopback();
        std::assert_eq!(
            sock.try_recv().expect("still bound").data.as_slice(),
            b"kept"
        );
        std::assert_eq!(sock.bind_to_netif("lo0"), Ok(ipv4_addr_loopback()));
        std::assert_eq!(sock.local_port(), port);
    }

    #[test]
    fn loopback_echo_one_packet() {
        // R311ip — one-time lwIP init + serialize against the rx_sockets
        // lwIP test (lwIP's NO_SYS=1 global state is not concurrency-safe
        // and `lwip_init` is not re-entrant).
        let (_serial, link) = crate::lwip_test_link();
        let port: u16 = 12345;
        // R311bq: `LwipUdpSocket` (no turbofish) resolves to the
        // default generic args `<MAX_DATAGRAM, RX_QUEUE_DEPTH>`.
        let mut sock: LwipUdpSocket = crate::test_bind::bind(&link, port).expect("bind ANY:12345");

        let payload: &[u8] = b"hello-r311az-2";
        sock.send_to(ipv4_addr_loopback(), port, payload)
            .expect("send_to 127.0.0.1");
        // Drain the loopback netif's output queue into ip_input.
        link.poll_loopback();
        link.check_timeouts();

        let dg = sock.try_recv().expect("expected one datagram");
        std::assert_eq!(&dg.data[..], payload);
        std::assert_eq!(dg.src_port, port);
        std::assert_eq!(dg.src_addr, ipv4_addr_loopback());
        std::assert_eq!(sock.rx_drop_count(), 0);
        std::assert_eq!(sock.rx_cut_count(), 0);
    }

    /// A datagram longer than the socket takes is refused whole on the way out, and dropped
    /// whole and counted on the way in, never cut; one of exactly the socket's length leaves and
    /// arrives whole (the CONTROL). Turned red by a send that cuts the datagram to `N`, or a
    /// receive copy that queues the first `N` bytes of a longer one.
    #[test]
    fn a_datagram_past_the_socket_is_refused_and_dropped_whole_never_cut() {
        let (_serial, link) = crate::lwip_test_link();
        let (small_port, wide_port): (u16, u16) = (47_611, 47_612);
        let mut small: LwipUdpSocket<16, 4> =
            crate::test_bind::bind(&link, small_port).expect("bind the small socket");
        let mut wide: LwipUdpSocket<64, 4> =
            crate::test_bind::bind(&link, wide_port).expect("bind the wide socket");
        let to = ipv4_addr_loopback();

        std::assert_eq!(
            small.send_to(to, wide_port, &[7; 17]),
            Err(LinkError::TooLong)
        );
        wide.send_to(to, small_port, &[1; 17])
            .expect("17 bytes leave a socket of 64");
        link.poll_loopback();
        link.check_timeouts();
        std::assert!(small.try_recv().is_none(), "a cut datagram was queued");
        std::assert_eq!(small.rx_cut_count(), 1);
        std::assert_eq!(
            small.rx_drop_count(),
            0,
            "a long datagram is not back-pressure"
        );
        std::assert!(wide.try_recv().is_none(), "the refused send left");

        small
            .send_to(to, wide_port, &[3; 16])
            .expect("CONTROL: exactly N leaves");
        wide.send_to(to, small_port, &[2; 16])
            .expect("CONTROL: 16 bytes leave a socket of 64");
        link.poll_loopback();
        link.check_timeouts();
        let got = small.try_recv().expect("CONTROL: exactly N arrives");
        std::assert_eq!(&got.data[..], &[2; 16]);
        std::assert_eq!(small.rx_cut_count(), 1);
        std::assert_eq!(small.rx_drop_count(), 0);
        let got = wide.try_recv().expect("CONTROL: the 16 bytes sent arrive");
        std::assert_eq!(&got.data[..], &[3; 16]);
    }
}
