// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311ez — canonical datagram session-open transport pipeline (UDP).
//!
//! The datagram sibling of [`crate::link_pipeline`] (TCP). The session FSM
//! needs the link in the same two shapes a stream does — an async
//! `&mut LinkDriver` for the inbound poll loop and a sync
//! `Arc<dyn BoxedLinkDriver>` for the `send_blocking` fired from Lua
//! script-action handlers — but a UDP socket is NOT split into owned
//! read/write halves the way [`tokio::net::TcpStream::into_split`] gives.
//! Instead the one `UdpSocket` is shared via `Arc`: `tokio::net::UdpSocket`
//! takes `&self` for both `recv_from` and `send_to`, so a clone backs the
//! inbound [`UdpReadDriver`] while the [`udp_writer_task`] holds another and
//! drains the outbound channel. This is the structural difference the
//! R311es dial-constructor round flagged: "uniform driver consumption shape
//! is contingent on the read/write-split decision — TCP session-open splits
//! the stream, UDP shares one socket — so the shape is fixed at the
//! orchestration round, not the dial constructor".
//!
//! ## Pieces
//!
//! - [`dial_udp`] — the raw-dial primitive: bind an ephemeral local socket
//!   whose address family mirrors `peer` (a v4-bound socket cannot reach a
//!   v6 peer) and `connect` it to that peer (R311y474), returning it unwrapped
//!   so the caller chooses its consumption shape. The session-open path wires
//!   it via [`wire_udp_socket`]; [`crate::UdpDriver::connect`] repeats the same
//!   BIND in the unified single-driver shape but does NOT connect, so the two
//!   seams diverge — see [`dial_udp`].
//! - [`wire_udp_socket`] — shares the bound socket into the cooperating
//!   `(UdpReadDriver, Arc<UdpWriteDriver>, writer-task handle)` triple.
//! - [`UdpReadDriver`] — impls [`LinkDriver`] with `poll_event` receiving one
//!   datagram, from either the link's own `Arc<UdpSocket>` (dial/scout) or the
//!   accept demux's per-src channel (see below). No framing prefix — UDP
//!   preserves message boundaries, so one datagram is exactly one wire
//!   message (contrast the TCP `crate::poll_framed` / `StreamEnvelope`
//!   length-prefix reassembly). Under `runtime-tokio-uring` on Linux a link
//!   whose socket is CONNECTED (a dialed one) reads through the node's
//!   `io_uring` reactor instead, attached with the datagram framing (one
//!   completion, one datagram, one frame); an accepted face and an unconnected
//!   socket stay on the tokio read, as upstream's unconnected udp link stays
//!   off its ring. `crate::uring_reactor`'s "Two framings" gives the rule.
//! - [`UdpWriteDriver`] — holds the channel sender; impls
//!   [`BoxedLinkDriver`] with a non-blocking enqueue, mirroring
//!   `crate::link_pipeline::TcpWriteDriver` so the sync-action /
//!   async-runtime boundary is decoupled the same way.
//! - [`udp_writer_task`] — holds the shared socket + peer; drains the
//!   channel and writes each payload as one datagram (no envelope encode).
//!
//! ## Multi-peer accept demux (R311y382)
//!
//! A `udp/..` ACCEPTOR has ONE bound socket but may serve N peers. UDP has no
//! `accept()` yielding a per-peer socket, so [`bind_udp_demux`] spawns a single
//! pump task (`udp_demux_task`) that is the SOLE `recv_from` owner of the
//! listener socket and routes each datagram to its SOURCE's face channel:
//!
//! - a datagram from a KNOWN src is forwarded to that src's bounded channel;
//! - a datagram from a NEW src opens a channel (its first datagram queued) and
//!   emits a [`NewUdpFace`] on the listener's new-face channel, which
//!   [`crate::session_open::BoundListener::accept_raw`] awaits.
//!
//! Each accepted face reads ONLY its own src's datagrams ([`wire_udp_demuxed`]
//! feeds [`UdpReadDriver`] from the channel, not a shared `recv_from`) — this
//! retires the R311y381 F1 CROSS-TALK (a second peer's datagram no longer lands
//! in the first face) and F2 PERPETUAL-THROTTLE (a second src is a real second
//! face, not the single-shot `Err` the mesh loop throttled on). The zenoh
//! `LinkManagerUnicastUdp` (`io/zenoh-links/zenoh-link-udp/src/unicast.rs`
//! `accept_read_task`) mirror; wz keys on `src` only where zenoh keys on
//! `(src,dst)` + `IP_PKTINFO` — equivalent for a concrete-IP `--listen
//! udp/HOST:P`, weaker only for a wildcard `0.0.0.0` bind (see
//! [`crate::session_open::BoundListener`] `Udp`).
//!
//! The pump must OUTLIVE the `BoundListener` on the one-shot `accept_bound`
//! path (which drops the listener before the accepted session is driven), so it
//! is kept alive by an `Arc<``UdpDemuxPump``>` shared between the listener and
//! every accepted face's read driver; it aborts only when the last holder
//! drops. A plain [`TokioJoinHandle`] does NOT abort on drop
//! (`runtime_impl.rs:209`), so the abort is explicit — the same RAII idiom as
//! the (private) `group.rs` `AbortOnDrop`.

use std::collections::{HashMap, VecDeque};
use std::io;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::net::UdpSocket;
use tokio::sync::{mpsc, watch, Notify};

use wz_runtime_core::Runtime;

use crate::runtime_impl::TokioJoinHandle;
use crate::runtime_pool::{PartitionedRuntime, WzRuntime};
use crate::writer_queue::{OutboundQueue, WriterHandle};
// R311mk — import `BoxedLinkDriver` from its SSOT home (the shared
// `wz_session_core::link` tier) rather than via the `crate::session_glue`
// re-export hop. The link pipeline is transport-agnostic (a multicast deploy
// binds a UDP multicast socket too), so it must not depend on the
// `transport-unicast`-gated `session_glue`.
use crate::link_interfaces::{ip_link_ends, ip_link_subject};
use crate::link_socket::LinkSocket;
use crate::{LinkDriver, LinkEvent, LostCause, Reliability, RxBytes, RxFrame, TxFrame};
use wz_session_core::link::BoxedLinkDriver;
use wz_session_core::link::{KeptLinkEnds, LinkKind, LinkSubject};
use wz_session_core::link::{LinkDropCause, LinkSendOutcome};

/// Maximum UDP payload (65535 IP datagram - 20 IPv4 header - 8 UDP header).
/// A larger frame is a wz-side encoder bug; the driver drops it loud rather
/// than handing `send_to` a buffer the kernel will reject. This is the OS
/// datagram ceiling, NOT the fragmentation budget — see [`UDP_LINK_MTU`].
pub(crate) const MAX_UDP_PAYLOAD: usize = 65507;

/// The UDP link MTU — the per-datagram frame budget the transport fragments
/// to, the wz analogue of zenoh-pico's `zl->_mtu` for a UDP link. pico's
/// `_z_get_link_mtu_udp_unicast` returns this exact `1450`
/// (`src/link/unicast/udp.c:97`; the multicast sibling `udp.c:106` matches,
/// though that path uses its own TX seam, not this driver), a payload that
/// fits inside one standard 1500-byte Ethernet frame so a zenoh fragment
/// never triggers kernel IP-layer fragmentation — best-effort UDP loses a
/// whole datagram if any one IP fragment drops, so the zenoh transport caps
/// the frame here rather than hand the kernel a 64 KB datagram to shred.
///
/// [`UdpWriteDriver::link_mtu`] reports this; `negotiated_batch_mtu` mins it
/// against the negotiated batch (`min(link mtu, batch)`, the wbuf size pico
/// computes at `transport/unicast/transport.c:47`), so a >1450 message
/// fragments into emittable datagrams. It binds BELOW the unbounded stream
/// `DEFAULT_LINK_MTU` (65535) the default would otherwise inherit — the same
/// way serial's `SERIAL_MTU` (1500) does — and below `MAX_UDP_PAYLOAD`, so
/// frames reaching [`UdpWriteDriver::send_blocking`] are pre-fragmented well
/// under the drop guard, leaving that guard a pure defensive backstop.
///
/// `pub` so the link-MTU-driven fragmentation e2e (`tests/udp_frag_e2e`) can
/// assert `negotiated_batch_mtu() == UDP_LINK_MTU` against the named constant
/// rather than a magic `1450`, the same way serial's e2e pins `SERIAL_MTU`.
pub const UDP_LINK_MTU: usize = wz_session_core::link::UDP_LINK_MTU;

/// Open-debt item 902 — the latch a datagram link's WRITER sets when a write
/// fails, and the READER reads as a lost link ([`DatagramWriteWatch`]).
///
/// Upstream ends a transport on the first failed write exactly as it does on the
/// first failed read: the TX task's error and the RX task's error both reach
/// `del_link` (`io/zenoh-transport/src/unicast/universal/link.rs` @
/// `tracing::debug!("TX task failed: {}", e);`), and the multicast TX task's
/// reaches `delete` (`io/zenoh-transport/src/multicast/link.rs` @
/// `c_transport.delete().await`). For a stream the two are one event, since a
/// connection that cannot be written cannot be read either. A datagram socket
/// has no connection. The kernel reports a send error and a receive that never
/// completes independently, and a link whose interface went away or whose
/// route was withdrawn does both at once: every `sendto` fails (`ENODEV`,
/// `ENETUNREACH`) and `recvfrom` has nothing to say. The one report that does
/// reach a connected socket, an ICMP refusal, is taken by whichever of the two
/// syscalls runs first, so a writer that takes it leaves a reader that waits
/// for ever.
///
/// The writer used to log the failure and return, and the session ran on until
/// its lease expired. The latch carries the failure to the one place a link's
/// loss is reported ([`LinkDriver::poll_event`]), so the session learns it is
/// down the way it learns of a failed read, and re-opens or re-joins on the same
/// footing.
///
/// Any write error counts, not a chosen few: the error the kernel gives for a
/// lost carrier differs by the stack's state (`ENODEV`, `ENETDOWN`,
/// `ENETUNREACH`, `EHOSTUNREACH`, `EPERM` from a filter), and upstream does not
/// pick among them either. One latch belongs to one link; the faces of an
/// accepting listener each carry their own, so a peer whose route went away
/// does not end its siblings.
#[derive(Clone, Debug)]
pub struct DatagramWriteFault {
    tripped: Arc<watch::Sender<bool>>,
}

/// The reading half of a [`DatagramWriteFault`], held by the link's read driver.
///
/// A receiver kept for the link's life rather than made at each poll: the poll
/// is the receive path, which `runtime-zero-copy` holds free of allocation, and
/// a receiver is made once.
#[derive(Debug, Clone)]
pub struct DatagramWriteWatch {
    tripped: watch::Receiver<bool>,
}

impl DatagramWriteFault {
    /// A latch that has not tripped, and the watch on it.
    pub fn channel() -> (Self, DatagramWriteWatch) {
        let (tripped, watched) = watch::channel(false);
        (
            Self {
                tripped: Arc::new(tripped),
            },
            DatagramWriteWatch { tripped: watched },
        )
    }

    /// Record that a write failed. Idempotent; the first call says why.
    pub fn trip(&self, error: &io::Error) {
        let first = self
            .tripped
            .send_if_modified(|tripped| !std::mem::replace(tripped, true));
        if first {
            log::warn!("wz-runtime-tokio: datagram link write failed: {error}; the link is lost");
        }
    }
}

impl DatagramWriteWatch {
    /// Whether a write on this link has failed: what a reader that does not await asks.
    pub fn has_tripped(&self) -> bool {
        *self.tripped.borrow()
    }

    /// Resolves once a write on this link has failed, at once if one already
    /// has. Cancel-safe.
    pub async fn tripped(&mut self) {
        // The latch is held by the writer side and by every clone of it; if all
        // are gone no write can fail any more, so the wait then never ends,
        // which is what a link that is still up should do.
        if self.tripped.wait_for(|tripped| *tripped).await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

/// Both halves of one link's write latch, for a driver that reads the link AND
/// hands its send half to a task of its own ([`crate::UdpDriver`]): the driver
/// keeps the watch for its [`LinkDriver::poll_event`] and gives each send half
/// a clone of the latch. The unicast links hold the two halves apart, in the
/// read driver and in the writer task, which are separate objects there.
#[derive(Debug)]
pub struct DatagramWriteLatch {
    fault: DatagramWriteFault,
    watch: DatagramWriteWatch,
}

impl Default for DatagramWriteLatch {
    fn default() -> Self {
        let (fault, watch) = DatagramWriteFault::channel();
        Self { fault, watch }
    }
}

impl DatagramWriteLatch {
    /// The latch a send half trips when its write fails.
    pub fn fault(&self) -> DatagramWriteFault {
        self.fault.clone()
    }

    /// Resolves once a write on this link has failed. See
    /// [`DatagramWriteWatch::tripped`].
    pub async fn tripped(&mut self) {
        self.watch.tripped().await
    }
}

/// Bind AND `connect` an outbound UDP socket targeting `peer` — the raw-dial
/// primitive for the datagram transport. Returns the socket unwrapped so the
/// caller can choose its consumption shape; the session-open path shares it via
/// [`wire_udp_socket`]. The local bind address family mirrors `peer` (a v4-bound
/// socket cannot reach a v6 peer); the ephemeral port (`:0`) lets the kernel
/// assign — the peer learns this Initiator port from the first datagram's
/// source address.
///
/// R311y474 — the `connect` is part of the contract, not an implementation
/// detail: it is what makes `local_addr` report the concrete egress address
/// rather than the wildcard the bind leaves, and it filters inbound datagrams to
/// this one peer. See the body for the upstream citation and the consequences.
/// [`crate::UdpDriver::connect`] performs the SAME bind but NOT the connect — it
/// is a separate unified-driver seam, so the two paths diverge here.
/// R311y524 — dial a UDP peer named by a DNS `host:port`, returning the
/// connected socket AND the address it resolved to (the caller needs the
/// concrete peer for `DialedLink::Udp`).
///
/// The named sibling of [`dial_udp`], and pico parity rather than a
/// convenience: pico resolves a UDP endpoint through
/// `getaddrinfo(s_address, s_port, ..)` with `SOCK_DGRAM` / `IPPROTO_UDP`
/// (`src/link/transport/udp/udp_posix.c:32-40`), so a `udp/hostname:port`
/// locator is an ordinary endpoint there. wz rejected it with a typed
/// `Unsupported` until this existed.
///
/// Walks the resolved addresses in order and keeps the first that dials,
/// mirroring [`crate::link_pipeline::dial_tcp_host`]'s walk and
/// `getaddrinfo`'s own ordered list. A UDP "dial" is a bind + `connect`, so a
/// failure here is a local socket error rather than a peer refusal — the walk
/// still matters, because the family of the resolved address decides the bind.
pub async fn dial_udp_host(
    host: &str,
    link_socket: &LinkSocket<'_>,
) -> io::Result<(UdpSocket, SocketAddr)> {
    let mut last_err: Option<io::Error> = None;
    for addr in tokio::net::lookup_host(host).await? {
        match dial_udp(addr, link_socket).await {
            Ok(socket) => return Ok((socket, addr)),
            Err(e) => last_err = Some(e),
        }
    }
    Err(last_err.unwrap_or_else(|| {
        io::Error::new(
            io::ErrorKind::AddrNotAvailable,
            format!("no addresses resolved for {host}"),
        )
    }))
}

pub async fn dial_udp(peer: SocketAddr, link_socket: &LinkSocket<'_>) -> io::Result<UdpSocket> {
    // R2590 — the local address is the locator's `#bind=` when it names one,
    // else the unspecified address of the peer's family, as upstream's
    // `new_link_inner` binds (`io/zenoh-links/zenoh-link-udp/src/unicast.rs`
    // @ `let socket = UdpSocket::bind(src_socket_addr).await.map_err(|e| {`).
    let bind_addr = link_socket.dial_local_addr(peer);
    let socket = UdpSocket::bind(bind_addr).await?;
    // R311y236 — honour the locator `#iface=` bind (SO_BINDTODEVICE). Unlike TCP
    // (where the device must precede connect), a UDP socket sets it after bind
    // and before the first send — both steer egress routing. Linux/Android only;
    // a warn-no-op off-platform (the shared `bind_socket_to_device` stub).
    // R2590 — the DSCP is set in the same step, on the family the socket was
    // bound for.
    link_socket.configure(&socket, bind_addr)?;
    // R311y474 — CONNECT the dial socket to its peer, as zenoh does
    // (`zenoh-link-udp/src/unicast.rs:311`, immediately after its identical
    // UNSPECIFIED:0 bind). Two consequences, and the second is why this is not
    // cosmetic:
    //
    // 1. The kernel resolves the ROUTE, so `local_addr` stops reporting the
    //    wildcard `0.0.0.0:<port>` the bind left and starts reporting the concrete
    //    address this link actually egresses from — which is what upstream's
    //    `src_addr` is (`unicast.rs:317`), and the only form the adminspace can
    //    publish as a DIALABLE locator.
    // 2. The socket receives ONLY this peer's datagrams. For a unicast dial face
    //    that is the correct filter and upstream's; it also means an off-path
    //    sender can no longer inject into an established dial link.
    //
    // Scoped to the DIAL path deliberately: the acceptor's socket is shared across
    // faces and must stay unconnected (see `bind_udp`), and the multicast /
    // scouting sockets have their own binds and never route through here.
    socket.connect(peer).await?;
    Ok(socket)
}

/// Bind a UDP socket on `listen` for the ACCEPTOR side — the datagram twin of
/// [`dial_udp`]'s ephemeral bind, but on a KNOWN address:port an Initiator can
/// target. Returns the bound socket unwrapped; [`bind_udp_demux`] wraps it in the
/// multi-peer [`UdpDemux`] (spawning the `udp_demux_task` pump that learns each
/// peer from its first datagram's source). `#iface=` is honoured the same as
/// [`dial_udp`] (SO_BINDTODEVICE, Linux/Android; a warn-no-op off-platform).
pub async fn bind_udp(listen: SocketAddr, link_socket: &LinkSocket<'_>) -> io::Result<UdpSocket> {
    let socket = UdpSocket::bind(listen).await?;
    link_socket.configure(&socket, listen)?;
    Ok(socket)
}

/// The bounded per-face inbound channel depth for the accept demux. The pump
/// `try_send`s each datagram to its face's channel; a FULL channel drops the
/// datagram (best-effort, exactly the kernel UDP receive buffer's behaviour when
/// the consumer falls behind — the demux moves that drop from the kernel buffer
/// to this bounded userspace queue rather than growing unbounded). Sized to
/// absorb scheduling jitter between the single pump and a face's read driver
/// (the 4-datagram handshake never fills it; bulk best-effort traffic that would
/// overrun it is dropped, not queued without bound).
pub(crate) const UDP_DEMUX_FACE_CHANNEL_CAP: usize = 256;

/// R3260 — the bounded queue between the demux pump and ONE accepted face: the
/// pump pushes this source's datagrams, the face's read driver takes them.
///
/// It replaces a tokio bounded `mpsc` channel, whose list of 32-entry blocks
/// grows on demand and frees an emptied block it cannot hand back within three
/// hops of the tail. A burst that let the pump run further ahead of the face's
/// reader than any earlier one did therefore allocated a block in the middle of
/// the receive, on the path `runtime-zero-copy` keeps free of allocation:
/// measured as one allocation in `tokio::sync::mpsc::block::Block::grow`, from
/// the pump's `try_send`, in 16 of 40 stressed runs of the accept bursts of
/// `tests/datagram_rx_pool_allocations.rs`. Here the entries are one
/// `VecDeque` that never shrinks, and under `runtime-zero-copy` it is sized to
/// [`UDP_DEMUX_FACE_CHANNEL_CAP`] when the face opens, so a push never grows it;
/// the receive pool's small class is sized to hold that whole queue (the
/// compile-time check in `link_rx_datagram`). Without the feature every
/// datagram is a copy into a vector of its own, and the queue grows to the
/// depth a face reaches rather than reserving it.
///
/// The read side waits on a [`Notify`], whose `notify_one` keeps a permit for a
/// reader that has not started waiting yet, so a push between the reader's look
/// and its wait is not lost; neither the push, the wake nor the wait allocates.
struct FaceQueue {
    state: Mutex<FaceQueueState>,
    ready: Notify,
}

struct FaceQueueState {
    entries: VecDeque<RxBytes>,
    /// The pump dropped this face's sender (the pump ended): the reader drains
    /// what is queued, then reports the end.
    sender_gone: bool,
    /// The face's reader is gone: the pump reaps this source.
    receiver_gone: bool,
}

impl FaceQueue {
    fn state(&self) -> std::sync::MutexGuard<'_, FaceQueueState> {
        // A panic while holding the lock leaves the deque consistent (every
        // operation on it is a single push, pop or clear), so the state is
        // still usable.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A new face's queue: the pump keeps the sender, the face's read driver the
/// receiver.
fn face_queue() -> (FaceSender, UdpFaceReceiver) {
    let reserved = if cfg!(feature = "runtime-zero-copy") {
        UDP_DEMUX_FACE_CHANNEL_CAP
    } else {
        0
    };
    let queue = Arc::new(FaceQueue {
        state: Mutex::new(FaceQueueState {
            entries: VecDeque::with_capacity(reserved),
            sender_gone: false,
            receiver_gone: false,
        }),
        ready: Notify::new(),
    });
    (
        FaceSender {
            queue: queue.clone(),
        },
        UdpFaceReceiver { queue },
    )
}

/// Why the pump could not queue a datagram for a face.
enum FacePushError {
    /// The queue holds [`UDP_DEMUX_FACE_CHANNEL_CAP`] datagrams: this one is
    /// dropped, as the kernel's receive buffer drops one when full.
    Full,
    /// The face's reader is gone.
    Closed,
}

/// The pump's end of one face's queue.
struct FaceSender {
    queue: Arc<FaceQueue>,
}

impl FaceSender {
    /// Queue `bytes` for the face, or say why not; never waits.
    fn try_push(&self, bytes: RxBytes) -> Result<(), FacePushError> {
        {
            let mut state = self.queue.state();
            if state.receiver_gone {
                return Err(FacePushError::Closed);
            }
            if state.entries.len() >= UDP_DEMUX_FACE_CHANNEL_CAP {
                return Err(FacePushError::Full);
            }
            state.entries.push_back(bytes);
        }
        self.queue.ready.notify_one();
        Ok(())
    }
}

impl Drop for FaceSender {
    fn drop(&mut self) {
        self.queue.state().sender_gone = true;
        self.queue.ready.notify_one();
    }
}

/// An accepted face's end of its queue from the demux pump: this source's
/// datagrams, in arrival order, at most `UDP_DEMUX_FACE_CHANNEL_CAP` waiting.
pub struct UdpFaceReceiver {
    queue: Arc<FaceQueue>,
}

impl UdpFaceReceiver {
    /// The next datagram, or `None` once the pump has ended and everything it
    /// queued has been taken. Cancel-safe: a datagram stays queued until a call
    /// returns it.
    pub async fn recv(&mut self) -> Option<RxBytes> {
        loop {
            // Made before the look, so a push after the look and before the
            // wait leaves a permit this wait takes.
            let ready = self.queue.ready.notified();
            {
                let mut state = self.queue.state();
                if let Some(bytes) = state.entries.pop_front() {
                    return Some(bytes);
                }
                if state.sender_gone {
                    return None;
                }
            }
            ready.await;
        }
    }
}

impl Drop for UdpFaceReceiver {
    fn drop(&mut self) {
        let mut state = self.queue.state();
        state.receiver_gone = true;
        // The queued datagrams hold receive-pool slots under
        // `runtime-zero-copy`; nobody will read them, so they go home now
        // rather than when the pump next reaps this source.
        state.entries.clear();
    }
}

/// Backoff after a demux `recv_from` error before re-arming the receive — zenoh's
/// `UDP_ACCEPT_THROTTLE_TIME` (`io/zenoh-links/zenoh-link-udp/src/unicast.rs`).
/// A transient error (e.g. an ICMP port-unreachable surfacing as ECONNREFUSED on
/// the unconnected listener socket) must not tear down the live faces, so the pump
/// throttles-and-continues rather than returning; the sleep both yields and bounds
/// a (pathological, socket-still-owned) persistent error to a slow loop, not a
/// full-CPU hot-spin.
const UDP_DEMUX_RECV_ERROR_THROTTLE_MS: u64 = 100;

/// RAII guard that aborts the demux pump task when the LAST holder drops. The
/// pump must outlive the [`crate::session_open::BoundListener`] on the one-shot
/// `accept_bound` path (which consumes-and-drops the listener before the
/// accepted session is driven), so this guard is shared `Arc`-wise between the
/// listener ([`UdpDemux`]) and every accepted face's [`UdpReadDriver`]; the pump
/// aborts (releasing its `Arc<UdpSocket>`) only when both are gone. A plain
/// [`TokioJoinHandle`] does NOT abort on drop (`runtime_impl.rs:209`), so the
/// abort is explicit — the same idiom as the (private) `group.rs` `AbortOnDrop`.
pub(crate) struct UdpDemuxPump(TokioJoinHandle<()>);

impl Drop for UdpDemuxPump {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// The datagrams a demux pump refused for their source: each one from a source the pump did not
/// know, read once no listener was left to accept it (the one-shot accept path drops the listener
/// and keeps the pump for the faces it accepted). The source is not kept, so each later datagram
/// from it is refused and counted again. Clones share the count, and a holder that took it from
/// the listener reads it after the listener is gone, as the holder of the accept loop's ceiling
/// reads that loop's refusals while it runs.
#[derive(Clone, Debug, Default)]
pub struct UdpSourceRefusals(Arc<AtomicU64>);

impl UdpSourceRefusals {
    /// The datagrams refused for their source since the listener was bound.
    pub fn count(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }

    fn note(&self) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}

/// A newly-observed unicast peer on a demux listener: the datagram SOURCE the
/// pump learned + the bounded inbound channel carrying ONLY this src's datagrams
/// (its first datagram — typically the InitSyn — is already queued). Emitted on
/// the listener's new-face channel;
/// [`crate::session_open::BoundListener::accept_raw`] awaits it and wires it into
/// an accepted face via [`wire_udp_demuxed`].
pub struct NewUdpFace {
    /// The datagram source — a REAL IP peer (contrast the unix/vsock/unixpipe
    /// families' anonymous accept), so a udp accept is `AcceptedPeer::Ip`.
    pub peer: SocketAddr,
    /// This src's demultiplexed inbound datagrams (first one pre-queued). R3255
    /// — each is the frame's bytes as the pump read them: under
    /// `runtime-zero-copy` a range of the receive-pool slot the datagram landed
    /// in, otherwise an owned copy (`RxBytes` moves either across the channel).
    pub inbound_rx: UdpFaceReceiver,
}

/// The multi-peer datagram listener a `udp/..` acceptor binds to — replaces the
/// R311y381 single-shot `Option<UdpSocket>`. One bound socket is shared: the
/// pump task (`udp_demux_task`, the sole `recv_from` owner) routes each
/// datagram to its src's face channel, and [`Self::recv_new_face`] awaits a NEW
/// src. Retires reviewer-C's F1 (cross-talk — each face reads only its own src)
/// and F2 (perpetual-throttle — a second src is a real second face, not an Err).
pub struct UdpDemux {
    new_face_rx: mpsc::UnboundedReceiver<NewUdpFace>,
    /// The listener socket, shared with the pump (`recv_from`) and cloned into
    /// each accepted face's writer task (`send_to(peer)`).
    send_socket: Arc<UdpSocket>,
    /// The bound listen address, cached at bind (the pump owns the socket, so
    /// the listener cannot read `local_addr` off it) — always available, unlike
    /// the single-shot model whose `local_addr` broke after the socket was taken.
    local_addr: SocketAddr,
    /// The shared pump keep-alive; cloned into every accepted face so the pump
    /// outlives the listener on the one-shot path (see `UdpDemuxPump`).
    pump: Arc<UdpDemuxPump>,
    /// What the pump refused for its source, shared with it.
    refusals: UdpSourceRefusals,
}

impl UdpDemux {
    /// The cached bound listen address (always `Ok` — the pump owns the socket).
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// Await the NEXT new-src face, or `None` when the pump has ended (a
    /// `recv_from` error killed the listener socket). The caller
    /// ([`crate::session_open::BoundListener::accept_raw`]) maps `None` to a
    /// PARK (never an `Err`), so a dead pump does not resurrect the F2 throttle.
    pub async fn recv_new_face(&mut self) -> Option<NewUdpFace> {
        self.new_face_rx.recv().await
    }

    /// The datagrams the pump refused for their source, counted on after this listener is
    /// dropped.
    pub fn source_refusals(&self) -> UdpSourceRefusals {
        self.refusals.clone()
    }

    /// Assemble the wire inputs for a face accepted from this listener: the src's
    /// inbound channel + a `send_socket` clone (egress `send_to(peer)`) + a pump
    /// keep-alive clone (so the pump outlives the listener while this face reads).
    pub fn wire_inputs(&self, inbound_rx: UdpFaceReceiver) -> UdpAcceptedInputs {
        UdpAcceptedInputs {
            inbound_rx,
            send_socket: self.send_socket.clone(),
            pump: self.pump.clone(),
        }
    }
}

/// The per-face wire inputs an accepted demux face carries through
/// `AcceptedLink`/`DialedLink` into [`wire_udp_demuxed`]: the src's inbound
/// channel, a shared `send_socket` clone, and the pump keep-alive. An OPAQUE
/// bundle — its fields are private (only [`UdpDemux::wire_inputs`] builds it and
/// only [`wire_udp_demuxed`] consumes it), so the accept path threads one value
/// through the `pub` `AcceptedLink`/`DialedLink` variants without exposing the
/// crate-private `UdpDemuxPump` guard type.
pub struct UdpAcceptedInputs {
    /// This src's demultiplexed inbound datagrams (from [`NewUdpFace`]).
    inbound_rx: UdpFaceReceiver,
    /// The shared listener socket (egress `send_to(peer)`).
    send_socket: Arc<UdpSocket>,
    /// The shared pump keep-alive — keeps the demux pump alive while this face
    /// reads, even after the listener is dropped (the one-shot path).
    pump: Arc<UdpDemuxPump>,
}

/// Register `socket` with the acceptor runtime's reactor, whichever runtime
/// created it.
///
/// A tokio socket is registered with the reactor of the runtime that was current
/// when it was made, and it works only while that runtime lives: once it has
/// ended, every read and write on the socket fails with "a Tokio 1.x context
/// was found, but it is being shutdown". The listener's socket is read by the
/// pump on the acceptor runtime and written by every accepted face from the
/// transmit runtime, and the acceptor runtime is the process-wide one that does
/// not end, so the socket has to be registered with that one and not with
/// whichever runtime the caller of [`bind_udp_demux`] happened to run on (a
/// short-lived one, for a caller that binds from a `block_on` of its own).
///
/// The hand-over is through a `std` socket, which belongs to no reactor:
/// `into_std` leaves the caller's registration, and `from_std` registers with
/// the runtime entered here. The guard is held across no await.
// LINK-SOCKET-SEAM-NOT-APPLICABLE: the socket is the one `bind_udp` made and
// configured through the options seam; this only moves its registration to
// another reactor, so it is the same descriptor with every option already set
// and there is nothing left to apply.
fn register_on_acceptor(socket: UdpSocket) -> io::Result<UdpSocket> {
    let socket = socket.into_std()?;
    let _acceptor = WzRuntime::Acceptor.handle().enter();
    UdpSocket::from_std(socket)
}

/// Bind a UDP demux LISTENER on `listen` and spawn its `udp_demux_task` pump —
/// the multi-peer datagram acceptor the scheme-keyed accept seam
/// ([`crate::session_open::bind_locator`]) wraps in `BoundListener::Udp`.
/// `#iface=` is honoured via [`bind_udp`]. The pump starts pumping at bind (like
/// zenoh's `accept_read_task`), buffering faces/datagrams until `accept_raw`
/// drains them.
pub async fn bind_udp_demux(
    listen: SocketAddr,
    link_socket: &LinkSocket<'_>,
) -> io::Result<UdpDemux> {
    let socket = register_on_acceptor(bind_udp(listen, link_socket).await?)?;
    let local_addr = socket.local_addr()?;
    let socket = Arc::new(socket);
    let (new_face_tx, new_face_rx) = mpsc::unbounded_channel::<NewUdpFace>();
    // The ACCEPTOR subsystem, which this function's own doc already named the
    // reason for: the pump is this listener's accept task, and zenoh spawns
    // every listener's accept task on `ZRuntime::Acceptor`
    // (`io/zenoh-link-commons/src/listener.rs`
    // @ `ZRuntime::Acceptor.spawn(task)`). It demuxes datagrams as
    // well as producing faces, but the face production is what its lifetime is
    // bound to — it starts at bind and ends when the listener does.
    let refusals = UdpSourceRefusals::default();
    let handle = PartitionedRuntime::ACCEPTOR.spawn(udp_demux_task(
        socket.clone(),
        new_face_tx,
        refusals.clone(),
    ));
    Ok(UdpDemux {
        new_face_rx,
        send_socket: socket,
        local_addr,
        pump: Arc::new(UdpDemuxPump(handle)),
        refusals,
    })
}

/// The demux pump: the sole `recv_from` owner of the listener socket, routing
/// each inbound datagram to its SOURCE's face channel. A KNOWN src's datagram is
/// `try_send`ed (FULL -> drop = best-effort; CLOSED -> the face is gone, reap the
/// entry); a NEW src opens a bounded channel (first datagram queued) and emits a
/// [`NewUdpFace`], keeping the src only if a listener is still there to accept it.
///
/// NEITHER error path returns: the pump's ONLY termination is the `UdpDemuxPump`
/// RAII abort (fired when the last listener/face holder drops). A `return` here
/// would drop the stack `faces` map and CLOSE every live face's channel — and on
/// the one-shot `accept_bound` path the listener is dropped while an accepted face
/// lives on via the shared pump guard, so a single stray datagram (a spoofable new
/// src) would otherwise tear down that established session. So a `recv_from` error
/// throttles-and-continues ([`UDP_DEMUX_RECV_ERROR_THROTTLE_MS`], zenoh's
/// `UDP_ACCEPT_THROTTLE_TIME` parity) and a new src arriving after the listener is
/// gone is simply not accepted (its channel dropped, its datagram counted in
/// `refusals`) while the already-accepted faces keep being served. The zenoh
/// `accept_read_task` (`io/zenoh-links/zenoh-link-udp/src/unicast.rs:518`) mirror.
async fn udp_demux_task(
    socket: Arc<UdpSocket>,
    new_face_tx: mpsc::UnboundedSender<NewUdpFace>,
    refusals: UdpSourceRefusals,
) {
    let mut faces: HashMap<SocketAddr, FaceSender> = HashMap::new();
    #[cfg(not(feature = "runtime-zero-copy"))]
    let mut buf = vec![0u8; MAX_UDP_PAYLOAD];
    loop {
        // R3255 — under `runtime-zero-copy` the datagram is received INTO a slot
        // of the node's receive pool and the face is handed that slot; a datagram
        // no slot was free for was consumed and counted by the pool (`Ok(None)`).
        // Otherwise the pump reads into its own buffer and copies the datagram
        // out, as it always has.
        #[cfg(not(feature = "runtime-zero-copy"))]
        let read = socket
            .recv_from(&mut buf)
            .await
            .map(|(n, src)| Some((RxBytes::from(buf[..n].to_vec()), src)));
        #[cfg(feature = "runtime-zero-copy")]
        let read = crate::link_rx_datagram::DatagramRxPool::node()
            .recv_from(&socket)
            .await
            .map(|read| match read {
                crate::link_rx_datagram::DatagramRead::Frame { bytes, src } => Some((bytes, src)),
                crate::link_rx_datagram::DatagramRead::Refused { .. } => None,
            });
        let (payload, src) = match read {
            Ok(Some(pair)) => pair,
            Ok(None) => continue,
            // Throttle-and-CONTINUE, never return: a transient recv error must not
            // close the live faces' channels (see the fn doc). The sleep bounds a
            // pathological persistent error to a slow loop, not a hot-spin.
            Err(e) => {
                log::warn!("wz-runtime-tokio: udp_demux_task recv_from error: {e}; throttling");
                tokio::time::sleep(Duration::from_millis(UDP_DEMUX_RECV_ERROR_THROTTLE_MS)).await;
                continue;
            }
        };
        if let Some(tx) = faces.get(&src) {
            match tx.try_push(payload) {
                Ok(()) => {}
                // Best-effort: the face consumer is behind, drop the datagram
                // exactly as the kernel UDP receive buffer would on overflow.
                Err(FacePushError::Full) => {}
                // The face was torn down (its read driver dropped the receiver);
                // reap the entry so a later datagram from the same src opens a
                // fresh face (a reconnect). NB: this triggering datagram is itself
                // dropped — a same-src reconnect's first (InitSyn) datagram is lost
                // and self-heals on FSM retransmit (the udp best-effort contract).
                Err(FacePushError::Closed) => {
                    faces.remove(&src);
                }
            }
        } else {
            let (tx, rx) = face_queue();
            // The first datagram always fits (the queue is empty), so the
            // InitSyn is never lost — it is queued for the face's first `recv`.
            let _ = tx.try_push(payload);
            // Keep the src ONLY if the listener accepted the new-face handoff. If
            // its receiver is gone (the one-shot path dropped the listener after
            // accepting), this src can never be accepted: drop its channel and keep
            // serving the already-accepted faces. Crucially do NOT return — the
            // still-live faces ride the shared pump guard, and a return would close
            // their channels (a stray-datagram teardown of an established session).
            if new_face_tx
                .send(NewUdpFace {
                    peer: src,
                    inbound_rx: rx,
                })
                .is_ok()
            {
                faces.insert(src, tx);
            } else {
                refusals.note();
            }
        }
    }
}

/// Share a bound [`UdpSocket`] into the cooperating drivers the session FSM
/// consumes: an inbound [`UdpReadDriver`] (`&mut LinkDriver` for the poll
/// loop), an outbound `Arc<`[`UdpWriteDriver`]`>` (`BoxedLinkDriver` for
/// `send_blocking`), and the [`udp_writer_task`] join handle.
///
/// Unlike [`crate::link_pipeline::wire_tcp_stream`], there is no owned
/// half-split: the single socket is wrapped in an `Arc` whose clones back
/// both directions (tokio's `UdpSocket` is `&self` for send and recv, so
/// concurrent send/recv on clones is sound). `peer` is the unicast target
/// every outbound datagram is addressed to. The handle is awaited during
/// teardown so a tail frame the FSM enqueued during its final transition
/// still reaches the peer before the socket drops. `policy` and `limits` are the
/// snapshots of the session the link is wired for, which the writer's pacing is
/// made of.
pub fn wire_udp_socket(
    socket: UdpSocket,
    peer: SocketAddr,
    policy: &wz_session_core::policy::SessionPolicy,
    limits: &wz_session_core::limits::SessionLimits,
) -> (UdpReadDriver, Arc<UdpWriteDriver>, WriterHandle) {
    let pacing = unicast_writer_pacing::<crate::datagram_pacing::OfBuild>(policy, limits);
    let socket = Arc::new(socket);
    // R311y453 — the §5.16 subject, off the socket this face owns.
    let subject = ip_link_subject(LinkKind::Udp, socket.local_addr().ok());
    // R311y474 — the adminspace `{src,dst}` pair. `peer` is the unicast target
    // every outbound datagram is addressed to, so the DST is known exactly; the
    // SRC is this face's own socket. Both ends known means no `None` arm here
    // beyond a failed `local_addr` syscall.
    let endpoints = ip_link_ends(LinkKind::Udp, socket.local_addr().ok(), Some(peer));
    // Item 902 — a write that fails is a lost link: the writer trips the latch,
    // the read driver reports it.
    let (fault, watch) = DatagramWriteFault::channel();
    let inbound = UdpReadDriver::from_socket(socket.clone(), watch);
    let (tx, rx) = crate::writer_queue::datagram_outbound_channel();
    #[cfg(unix)]
    if let Some(sink) = udp_inline_write(&socket, peer, &pacing) {
        tx.set_inline_write(sink);
    }
    let writer_handle = WriterHandle::spawn(rx, |queue| {
        udp_writer_task_paced(socket, peer, queue, fault, pacing)
    });
    let outbound = Arc::new(UdpWriteDriver::new(tx, subject, endpoints));
    (inbound, outbound, writer_handle)
}

/// Wire an ACCEPTED demux face into the cooperating drivers — the accept-side
/// twin of [`wire_udp_socket`]. Unlike the dial path (which owns its socket),
/// the face's RX is the demux pump's per-src channel (`inputs.inbound_rx`, only
/// this `peer`'s datagrams — F1 cross-talk retired) and its TX is a `send_to` on
/// the SHARED listener socket (`inputs.send_socket`, addressed to `peer`). The
/// pump keep-alive (`inputs.pump`) rides into the read driver so the pump lives
/// as long as this face reads, even after the listener drops (the one-shot
/// `accept_bound` path). The outbound + writer-task half is identical to
/// [`wire_udp_socket`]'s.
pub fn wire_udp_demuxed(
    inputs: UdpAcceptedInputs,
    peer: SocketAddr,
    policy: &wz_session_core::policy::SessionPolicy,
    limits: &wz_session_core::limits::SessionLimits,
) -> (UdpReadDriver, Arc<UdpWriteDriver>, WriterHandle) {
    let pacing = unicast_writer_pacing::<crate::datagram_pacing::OfBuild>(policy, limits);
    let UdpAcceptedInputs {
        inbound_rx,
        send_socket,
        pump,
    } = inputs;
    // R311y453 — the §5.16 subject: an accept-demux face shares the listener's
    // send socket, so the local address is that socket's.
    let subject = ip_link_subject(LinkKind::Udp, send_socket.local_addr().ok());
    // R311y474 — the adminspace `{src,dst}` pair. The SRC is the SHARED listener
    // socket's address (every demux face reports the same one, which is the truth:
    // they are one socket), and the DST is this face's own demultiplexed peer.
    let endpoints = ip_link_ends(LinkKind::Udp, send_socket.local_addr().ok(), Some(peer));
    // Item 902 — one latch per FACE, not per listener: the faces share a socket
    // and a pump, and a write that failed to this peer is this peer's loss.
    let (fault, watch) = DatagramWriteFault::channel();
    let inbound = UdpReadDriver::from_demux(inbound_rx, peer, pump, watch);
    let (tx, rx) = crate::writer_queue::datagram_outbound_channel();
    #[cfg(unix)]
    if let Some(sink) = udp_inline_write(&send_socket, peer, &pacing) {
        tx.set_inline_write(sink);
    }
    let writer_handle = WriterHandle::spawn(rx, |queue| {
        udp_writer_task_paced(send_socket, peer, queue, fault, pacing)
    });
    let outbound = Arc::new(UdpWriteDriver::new(tx, subject, endpoints));
    (inbound, outbound, writer_handle)
}

/// The RX source of a [`UdpReadDriver`] — the dial/scout path reads directly
/// from its own (unconnected) socket via `recv_from`; the accept-demux path
/// reads ONLY its src's datagrams from the pump's bounded channel. Keeping the
/// choice INSIDE `UdpReadDriver` (not a second `InboundLink` variant) means the
/// wire split is one type either way.
enum UdpRxSource {
    /// Dial/scout: this link owns the socket and `recv_from`s it (one peer;
    /// `recv_from` accepts any source, but a dialer only ever talks to its one
    /// target — the F1 cross-talk concern is the ACCEPT side, fixed by `Demux`).
    Socket(Arc<UdpSocket>),
    /// Accept-demux: this face's datagrams arrive on the pump's bounded channel,
    /// already demultiplexed to this `peer` (no cross-talk — F1 retired). `_pump`
    /// keeps the shared demux pump alive as long as this face reads (so the pump
    /// outlives the listener on the one-shot `accept_bound` path).
    Demux {
        rx: UdpFaceReceiver,
        peer: SocketAddr,
        _pump: Arc<UdpDemuxPump>,
    },
}

/// Inbound read side of a UDP link — impls [`LinkDriver`] with `poll_event`
/// receiving one datagram as one [`RxFrame`]. The RX comes from either the
/// link's own socket (dial/scout, `Self::from_socket`) or the accept demux's
/// per-src channel (`Self::from_demux`) — see `UdpRxSource`. The
/// send/open/close methods mirror [`crate::link_pipeline::TcpReadDriver`]: open
/// is a no-op (already bound/wired), close is a no-op (UDP has no teardown
/// handshake), and send fails loud (the FSM's outbound path is the sibling
/// [`UdpWriteDriver`]).
pub struct UdpReadDriver {
    /// Which read body this link uses, decided at its first read as
    /// `crate::stream_link::StreamReadDriver` decides it, and declared before
    /// `source` so the ring body, which borrows the socket's descriptor, is
    /// dropped before the socket.
    #[cfg(all(
        feature = "runtime-tokio-uring",
        feature = "transport-link-tcp",
        target_os = "linux"
    ))]
    ring: DatagramRing,
    /// Whose reactor `choose_ring` consults; `None` is the node's.
    #[cfg(all(
        feature = "runtime-tokio-uring",
        feature = "transport-link-tcp",
        target_os = "linux"
    ))]
    reactor: Option<Arc<crate::uring_reactor::UringReactor>>,
    source: UdpRxSource,
    /// Item 902 — the watch on this link's write latch: a write the link's
    /// writer could not make is reported here as the link's loss.
    write_fault: DatagramWriteWatch,
}

/// The read body a [`UdpReadDriver`] dispatched to, or the fact that it has
/// not asked yet; three states for the reason `stream_link`'s `RingChoice`
/// gives (a link that was answered no must not ask again on every datagram).
#[cfg(all(
    feature = "runtime-tokio-uring",
    feature = "transport-link-tcp",
    target_os = "linux"
))]
enum DatagramRing {
    Undecided,
    /// The tokio read of `UdpReadDriver::receive`.
    Socket,
    /// One datagram per ring completion.
    Ring(Box<crate::uring_reactor::UringRx>),
}

impl UdpReadDriver {
    /// The dial/scout read driver: `recv_from` this link's own socket.
    fn from_socket(socket: Arc<UdpSocket>, write_fault: DatagramWriteWatch) -> Self {
        Self {
            #[cfg(all(
                feature = "runtime-tokio-uring",
                feature = "transport-link-tcp",
                target_os = "linux"
            ))]
            ring: DatagramRing::Undecided,
            #[cfg(all(
                feature = "runtime-tokio-uring",
                feature = "transport-link-tcp",
                target_os = "linux"
            ))]
            reactor: None,
            source: UdpRxSource::Socket(socket),
            write_fault,
        }
    }

    /// The accept-demux read driver: read this src's datagrams from the pump's
    /// bounded channel, tagging each with the fixed `peer`. Holds a pump
    /// keep-alive clone so the demux pump lives as long as this face.
    fn from_demux(
        rx: UdpFaceReceiver,
        peer: SocketAddr,
        pump: Arc<UdpDemuxPump>,
        write_fault: DatagramWriteWatch,
    ) -> Self {
        Self {
            #[cfg(all(
                feature = "runtime-tokio-uring",
                feature = "transport-link-tcp",
                target_os = "linux"
            ))]
            ring: DatagramRing::Undecided,
            #[cfg(all(
                feature = "runtime-tokio-uring",
                feature = "transport-link-tcp",
                target_os = "linux"
            ))]
            reactor: None,
            source: UdpRxSource::Demux {
                rx,
                peer,
                _pump: pump,
            },
            write_fault,
        }
    }

    /// Give the link's read to a thread of its own (`crate::face_pump::DatagramLink`): its
    /// socket, a duplicate of the descriptor of the dial's connected socket, and the watch on
    /// its writer's latch, which that thread asks as this driver races it. An accepted link,
    /// whose datagrams come through the listener's demux, and one read through the ring are
    /// kept here (`None`); so is one whose descriptor cannot be duplicated. The driver is not
    /// polled again once its read is handed over, and is let go of with the session.
    // LINK-SOCKET-SEAM-NOT-APPLICABLE: the descriptor duplicated is the one the link was
    // wired with, whose options the seam already applied; a duplicate shares the socket.
    #[cfg(unix)]
    pub fn hand_over(&mut self) -> Option<(std::net::UdpSocket, DatagramWriteWatch)> {
        use std::os::fd::AsFd;
        #[cfg(all(
            feature = "runtime-tokio-uring",
            feature = "transport-link-tcp",
            target_os = "linux"
        ))]
        if matches!(self.ring, DatagramRing::Ring(_)) {
            return None;
        }
        let UdpRxSource::Socket(socket) = &self.source else {
            return None;
        };
        let owned = socket.as_fd().try_clone_to_owned().ok()?;
        Some((std::net::UdpSocket::from(owned), self.write_fault.clone()))
    }

    /// The same driver over a reactor the caller owns, for a witness that must
    /// not build the node's (`StreamReadDriver::on_reactor` gives the reason).
    /// Must be called before the first `poll_event`.
    #[cfg(all(
        test,
        feature = "runtime-tokio-uring",
        feature = "transport-link-tcp",
        target_os = "linux"
    ))]
    pub(crate) fn on_reactor(mut self, reactor: Arc<crate::uring_reactor::UringReactor>) -> Self {
        self.reactor = Some(reactor);
        self
    }

    /// Which body this link settled on; for a witness, as
    /// `StreamReadDriver::reads_through_ring` is.
    #[cfg(all(
        test,
        feature = "runtime-tokio-uring",
        feature = "transport-link-tcp",
        target_os = "linux"
    ))]
    pub(crate) fn reads_through_ring(&self) -> bool {
        matches!(self.ring, DatagramRing::Ring(_))
    }

    /// THE SELECTION POINT for a datagram link, asked once: upstream's
    /// conjuncts (`io/zenoh-transport/src/unicast/universal/link.rs` @
    /// `if transport.manager.state.uring.is_some() && link.link.get_fd().is_ok() {`)
    /// in the order `StreamReadDriver::choose_ring` asks them, the descriptor
    /// first because the reactor is built on first use.
    ///
    /// Only a link that owns its socket can answer. An accepted face reads the
    /// listener's shared socket through the demux pump, so it stays on the
    /// tokio read, as upstream's unconnected link does; and the socket must be
    /// connected (`RingReadable` for `UdpSocket`), since that is what makes its
    /// peer the source of every datagram the ring can read from it.
    #[cfg(all(
        feature = "runtime-tokio-uring",
        feature = "transport-link-tcp",
        target_os = "linux"
    ))]
    fn choose_ring(&self) -> DatagramRing {
        use crate::link_ring_fd::RingReadable;

        let UdpRxSource::Socket(socket) = &self.source else {
            return DatagramRing::Socket;
        };
        let Some(fd) = socket.ring_fd() else {
            return DatagramRing::Socket;
        };
        let Ok(peer) = socket.peer_addr() else {
            return DatagramRing::Socket;
        };
        let reactor = match self.reactor.as_deref() {
            Some(owned) => owned,
            None => match crate::uring_reactor::UringReactor::node() {
                Some(node) => node,
                None => return DatagramRing::Socket,
            },
        };
        match reactor.attach_datagram(fd, peer) {
            Ok(rx) => DatagramRing::Ring(Box::new(rx)),
            // A reactor whose worker stopped: the tokio read serves the same
            // socket, so the link loses the ring and not its session.
            Err(_) => DatagramRing::Socket,
        }
    }

    /// Receive one datagram from this link's source. Never returns while the
    /// link is idle; the write latch is [`LinkDriver::poll_event`]'s to race.
    async fn receive(source: &mut UdpRxSource) -> LinkEvent {
        // One datagram = one wire message (UDP preserves boundaries, so no
        // length-prefix reassembly).
        match source {
            // Dial/scout: read directly off the socket (single datagram cap =
            // MAX_UDP_PAYLOAD). The src is the datagram sender.
            #[cfg(not(feature = "runtime-zero-copy"))]
            UdpRxSource::Socket(socket) => {
                let mut buf = vec![0u8; MAX_UDP_PAYLOAD];
                match socket.recv_from(&mut buf).await {
                    Ok((n, src)) => {
                        buf.truncate(n);
                        LinkEvent::Rx(RxFrame::with_src(buf, src))
                    }
                    Err(error) => LinkEvent::Lost {
                        cause: crate::lost_of_io(&error),
                    },
                }
            }
            // R3255 — under `runtime-zero-copy` the datagram is received INTO a
            // slot of the node's receive pool and the session is handed that slot.
            #[cfg(feature = "runtime-zero-copy")]
            UdpRxSource::Socket(socket) => {
                match crate::link_rx_datagram::recv_frame(socket).await {
                    Ok(frame) => LinkEvent::Rx(frame),
                    Err(error) => LinkEvent::Lost {
                        cause: crate::lost_of_io(&error),
                    },
                }
            }
            // Accept-demux: the pump already demultiplexed this src's datagrams
            // to `rx` and tagged the face with `peer`. A closed channel means the
            // pump ended (the listener socket died), reported as `Lost` — the
            // datagram-side mirror of a stream read hitting EOF.
            UdpRxSource::Demux { rx, peer, .. } => match rx.recv().await {
                Some(bytes) => LinkEvent::Rx(RxFrame::with_src(bytes, *peer)),
                None => LinkEvent::Lost {
                    cause: LostCause::OsError(0),
                },
            },
        }
    }
}

impl LinkDriver for UdpReadDriver {
    async fn open(&mut self) -> io::Result<()> {
        // The socket is already bound (from a live UdpSocket); open is
        // unconditionally Ok, mirroring UdpDriver::from_socket.
        Ok(())
    }

    async fn send(&mut self, _frame: &TxFrame<'_>, _reliability: Reliability) -> io::Result<()> {
        // The read side never sends — outbound goes via UdpWriteDriver.
        // Surface NotConnected so an accidental call fails loud rather
        // than silently dropping the datagram.
        Err(io::Error::new(
            io::ErrorKind::NotConnected,
            "UdpReadDriver does not send; outbound goes via UdpWriteDriver",
        ))
    }

    async fn close(&mut self) -> io::Result<()> {
        // UDP has no kernel-level close handshake; dropping the Arc clones
        // releases the FD. No explicit shutdown needed.
        Ok(())
    }

    async fn poll_event(&mut self) -> LinkEvent {
        #[cfg(all(
            feature = "runtime-tokio-uring",
            feature = "transport-link-tcp",
            target_os = "linux"
        ))]
        {
            if matches!(self.ring, DatagramRing::Undecided) {
                self.ring = self.choose_ring();
            }
            if let DatagramRing::Ring(rx) = &mut self.ring {
                // The write latch is raced against the ring read exactly as it
                // is against the tokio read below, and for the same reason.
                return tokio::select! {
                    biased;
                    () = self.write_fault.tripped() => LinkEvent::Lost {
                        cause: LostCause::OsError(0),
                    },
                    event = rx.poll_event() => event,
                };
            }
        }
        // Item 902 — a failed write is reported here, as a failed read is. The
        // latch is read FIRST (`biased`): a link that could not write is lost
        // whatever else is waiting on it, as upstream deletes the transport at
        // the TX task's error without draining the RX side.
        tokio::select! {
            biased;
            () = self.write_fault.tripped() => LinkEvent::Lost {
                cause: LostCause::OsError(0),
            },
            event = Self::receive(&mut self.source) => event,
        }
    }
}

/// Outbound write side — holds an `OutboundTx` (R2919: priority lanes) whose
/// receiver is owned by the [`udp_writer_task`]. Impls [`BoxedLinkDriver`]
/// with a NON-blocking enqueue, the same sync-from-async decoupling
/// `crate::link_pipeline::TcpWriteDriver` uses: the sync Lua
/// script-action handlers fire from inside a future the same runtime drives,
/// where a nested `block_on` would trip the reentrancy check. The channel
/// crosses that boundary cleanly.
pub struct UdpWriteDriver {
    tx: crate::writer_queue::OutboundTx,
    /// R311y453 — the §5.16 link-derived subject, resolved once at open.
    subject: LinkSubject,
    /// R311y474 — the adminspace `{src,dst}` locator pair, resolved once at open.
    endpoints: Option<KeptLinkEnds>,
    /// R3240 — the slots of the link's transmit pool lent to the session, under
    /// `runtime-zero-copy` (ARCHITECTURE section 9.1: the session encodes a
    /// datagram straight into the slot the writer sends).
    #[cfg(feature = "runtime-zero-copy")]
    lent: crate::writer_queue::LendTable,
}

impl UdpWriteDriver {
    /// A write half over `tx`, the sending side of the queue its
    /// [`udp_writer_task`] drains (built by
    /// [`crate::writer_queue::datagram_outbound_channel`]).
    pub fn new(
        tx: crate::writer_queue::OutboundTx,
        subject: LinkSubject,
        endpoints: Option<KeptLinkEnds>,
    ) -> Self {
        Self {
            tx,
            subject,
            endpoints,
            #[cfg(feature = "runtime-zero-copy")]
            lent: Default::default(),
        }
    }
}

impl BoxedLinkDriver for UdpWriteDriver {
    // R311y453 — the §5.16 subject resolved at open. A field read, not a syscall.
    fn link_subject(&self) -> Option<&LinkSubject> {
        Some(&self.subject)
    }

    // R311y474 — the adminspace `{src,dst}` pair resolved at open. A field read.
    fn link_ends(&self) -> Option<wz_session_core::link::LinkEnds<'_>> {
        self.endpoints
            .as_ref()
            .map(wz_session_core::link::KeptLinkEnds::ends)
    }

    // The writer queue stamps the end of every write; see the stream driver.
    fn reports_wire_writes(&self) -> bool {
        true
    }

    fn ms_since_wire_write(&self) -> Option<u64> {
        self.tx.ms_since_wire_write()
    }

    fn send_blocking(&self, bytes: &[u8], reliability: Reliability) -> LinkSendOutcome {
        self.send_prioritized(bytes, reliability, wz_session_core::qos::Priority::DEFAULT)
    }

    fn wait_for_room(
        &self,
        priority: wz_session_core::qos::Priority,
        wait: wz_session_core::link::RoomWait,
    ) -> wz_session_core::link::RoomAnswer {
        self.tx.link_room(priority, wait)
    }

    fn try_reserve_room(
        &self,
        priority: wz_session_core::qos::Priority,
    ) -> Option<wz_session_core::link::RoomPermit> {
        self.tx.try_reserve_room(priority)
    }

    fn shape_tx_queue(&self, shape: wz_session_core::link::TxQueueShape) {
        self.tx.reshape(shape)
    }

    fn watch_room(&self, waker: Option<std::sync::Arc<dyn Fn() + Send + Sync>>) {
        self.tx.watch_room(waker)
    }

    fn tx_fence(&self) {
        self.tx.fence()
    }

    // A datagram that lands is otherwise written by the thread that lands it.
    fn tx_writer_only(&self) {
        self.tx.set_writer_only()
    }

    // R2952 — the block-first slot lives on this link's outbound queue.
    fn block_first_acquire(&self, priority: wz_session_core::qos::Priority, wait_us: u64) -> bool {
        self.tx.block_first_acquire(priority, wait_us)
    }

    fn block_first_release(&self, priority: wz_session_core::qos::Priority) {
        self.tx.block_first_release(priority)
    }

    fn send_prioritized(
        &self,
        bytes: &[u8],
        _reliability: Reliability,
        priority: wz_session_core::qos::Priority,
    ) -> LinkSendOutcome {
        // UDP link layer is best-effort by definition; the Reliability hint
        // is the session FSM's concern. The transport TX path now caps its
        // fragment budget to THIS link's MTU ([`Self::link_mtu`] feeds
        // `SessionLinkActions::negotiated_batch_mtu`, which mins it against
        // the negotiated batch), so a well-formed session fragments an
        // oversize message to <= UDP_LINK_MTU datagrams before reaching this
        // seam. The MAX_UDP_PAYLOAD guard stays as a loud defensive backstop:
        // a caller that bypassed the negotiated budget drops here rather than
        // hand `send_to` a datagram the kernel will reject.
        if bytes.len() > MAX_UDP_PAYLOAD {
            log::warn!(
                "wz-runtime-tokio: outbound datagram {} bytes > {MAX_UDP_PAYLOAD}; dropping",
                bytes.len()
            );
            return LinkSendOutcome::Dropped(LinkDropCause::Oversize);
        }
        // R3240 — a pooled queue takes the datagram by COPYING it into a slot of
        // its own (one copy, which a byte door cannot avoid, and no allocation).
        #[cfg(feature = "runtime-zero-copy")]
        if self.tx.is_pooled() {
            return match self.tx.send_framed(priority, &[], bytes) {
                Ok(()) => LinkSendOutcome::Sent,
                Err(crate::writer_queue::PooledSendError::TooLarge) => {
                    LinkSendOutcome::Dropped(LinkDropCause::Oversize)
                }
                Err(e) => {
                    log::warn!(
                        "wz-runtime-tokio: outbound channel closed; dropping datagram ({e})"
                    );
                    LinkSendOutcome::Dropped(LinkDropCause::WriterGone)
                }
            };
        }
        if let Err(e) = self.tx.send(priority, bytes.to_vec()) {
            log::warn!("wz-runtime-tokio: outbound channel closed; dropping datagram ({e})");
            return LinkSendOutcome::Dropped(LinkDropCause::WriterGone);
        }
        LinkSendOutcome::Sent
    }

    // R3240 — ARCHITECTURE section 9.1: lend the session a slot of the link's
    // transmit pool to encode one datagram into, with no headroom (a datagram's
    // boundary is its framing), and queue that very slot.
    #[cfg(feature = "runtime-zero-copy")]
    fn tx_slot_acquire(
        &self,
        want: usize,
        priority: wz_session_core::qos::Priority,
    ) -> Option<wz_session_core::link::TxSlotGrant> {
        self.lent.acquire(&self.tx, want, MAX_UDP_PAYLOAD, priority)
    }

    #[cfg(feature = "runtime-zero-copy")]
    fn tx_slot_storage(&self, slot: wz_session_core::link::TxSlot) -> (*mut u8, usize) {
        self.lent.storage(slot)
    }

    #[cfg(feature = "runtime-zero-copy")]
    fn tx_slot_send(
        &self,
        slot: wz_session_core::link::TxSlot,
        start: usize,
        len: usize,
        _reliability: Reliability,
        _priority: wz_session_core::qos::Priority,
    ) -> LinkSendOutcome {
        self.lent.send(&self.tx, slot, start, len, MAX_UDP_PAYLOAD)
    }

    #[cfg(feature = "runtime-zero-copy")]
    fn tx_slot_abort(&self, slot: wz_session_core::link::TxSlot) {
        self.lent.abort(&self.tx, slot)
    }

    fn open_blocking(&self) {
        // The socket is already bound; open is a no-op on this shape.
    }

    fn close_blocking(&self) {
        // The writer task exits when every sender clone drops (after the
        // owning scope releases the Arc). Letting the receiver-drop signal
        // terminate the task is the textbook channel idiom (mirrors
        // TcpWriteDriver::close_blocking).
    }

    fn link_mtu(&self) -> usize {
        // The UDP link's per-datagram frame budget — zenoh-pico's
        // `_z_get_link_mtu_udp_unicast` returns this same `1450`
        // (`src/link/unicast/udp.c:97`). The transport reads it through
        // `negotiated_batch_mtu` to bound its TX fragment budget
        // (`min(link mtu, negotiated batch)`, transport/unicast/transport.c:47),
        // so a >1450 message splits into datagrams that each fit one Ethernet
        // frame instead of relying on kernel IP fragmentation. TCP inherits
        // the unbounded `DEFAULT_LINK_MTU`; serial caps at SERIAL_MTU (1500).
        UDP_LINK_MTU
    }

    fn link_rx_capacity(&self) -> usize {
        // Every read path takes a whole datagram, not the 1450 this link sends:
        // the dial read and the accept demux read into `MAX_UDP_PAYLOAD`, and
        // the zero-copy pool's large class holds it (`link_rx_datagram`). So
        // the advertisement is capped by the datagram ceiling, as zenoh's UDP
        // link caps it by its own (`UDP_MAX_MTU`), and a peer is not made to
        // fragment to this side's send budget.
        MAX_UDP_PAYLOAD
    }
}

/// Async writer task. Holds the shared `Arc<UdpSocket>` + the unicast `peer`
/// and drains the outbound channel one frame at a time, writing each payload
/// as one datagram via `send_to`. No envelope encode — UDP datagram
/// boundaries are the framing (contrast `crate::link_pipeline::writer_task`,
/// which length-prefixes each payload through `StreamEnvelope`). Exits when
/// the queue is SEALED and drained, when every [`UdpWriteDriver`] clone has
/// dropped, or when a `send_to` fails / stalls past
/// [`WRITER_STALL_MS`](crate::writer_queue::WRITER_STALL_MS) on a sealed queue
/// (logged + bail) — see [`crate::writer_queue`] for why the seal, and not
/// sender liveness alone, is the teardown signal. UDP has no write-half
/// shutdown, so the task just returns.
///
/// Item 902 — a failed `send` trips `fault` before the task returns: the link's
/// read driver reports it as the link's loss ([`DatagramWriteFault`]), where the
/// task's own exit used to be heard by nobody.
///
/// `policy` and `limits` are the snapshots of the session the link is wired for:
/// its `datagram-fragment-pacing` decides whether the writer paces its fragments,
/// and its `DATAGRAM_FRAGMENT_BURST` and `DATAGRAM_FRAGMENT_GAP_US` how. The
/// pacing is made before the task is, so the task holds neither snapshot.
pub fn udp_writer_task(
    socket: Arc<UdpSocket>,
    peer: SocketAddr,
    queue: OutboundQueue,
    fault: DatagramWriteFault,
    policy: &wz_session_core::policy::SessionPolicy,
    limits: &wz_session_core::limits::SessionLimits,
) -> impl core::future::Future<Output = ()> + Send + 'static {
    let pacing = unicast_writer_pacing::<crate::datagram_pacing::OfBuild>(policy, limits);
    udp_writer_task_paced(socket, peer, queue, fault, pacing)
}

/// The pacing of a unicast UDP link's writer: `P`'s, for the `datagram-fragment-pacing` value of
/// `policy` and the burst and gap of `limits`, the snapshots of the session the link is wired
/// for. [`OfBuild`](crate::datagram_pacing::OfBuild) is the writer's in production; a test names
/// the pacing it observes.
fn unicast_writer_pacing<P: crate::datagram_pacing::Pacing>(
    policy: &wz_session_core::policy::SessionPolicy,
    limits: &wz_session_core::limits::SessionLimits,
) -> P {
    P::of_snapshot(policy, limits)
}

/// A duplicate of a UDP link's socket that a sender writes its own datagram through, from its
/// own thread, without waking the link's writer ([`crate::writer_queue::InlineWrite`]). A
/// duplicate shares the socket's open file description, so it is non-blocking as tokio made
/// the socket; it addresses each datagram as [`udp_writer_task_paced`] does, by the socket's
/// own connectedness.
#[cfg(unix)]
struct UdpInlineSocket {
    socket: std::net::UdpSocket,
    peer: SocketAddr,
    connected: bool,
}

#[cfg(unix)]
impl crate::writer_queue::InlineWrite for UdpInlineSocket {
    fn try_write(&self, buf: &[u8]) -> io::Result<usize> {
        if self.connected {
            self.socket.send(buf)
        } else {
            self.socket.send_to(buf, self.peer)
        }
    }

    fn datagrams(&self) -> bool {
        true
    }
}

/// The inline write of a UDP link over `socket` to `peer`, or `None`: when the link's writer
/// paces its fragments (`datagram-fragment-pacing`), whose wait is the writer's own and which a
/// datagram written from another thread would pass, and when the socket cannot be duplicated.
/// With `None` every datagram goes through the writer, as it always did.
#[cfg(unix)]
fn udp_inline_write(
    socket: &UdpSocket,
    peer: SocketAddr,
    pacing: &impl crate::datagram_pacing::Pacing,
) -> Option<Arc<dyn crate::writer_queue::InlineWrite>> {
    if pacing.paces() {
        return None;
    }
    udp_inline_socket(socket, peer)
}

/// A duplicate of `socket` a sender writes one datagram to `peer` through
/// ([`UdpInlineSocket`]), or `None` when the socket cannot be duplicated. Whether the writer of
/// the link paces is its caller's to ask first (see [`udp_inline_write`]).
// LINK-SOCKET-SEAM-NOT-APPLICABLE: `socket` is the socket the link was wired with, whose
// options the seam already applied. A duplicate shares the socket, and a socket option belongs
// to the socket, so every option is set on the copy and there is nothing left to apply.
#[cfg(unix)]
pub(crate) fn udp_inline_socket(
    socket: &UdpSocket,
    peer: SocketAddr,
) -> Option<Arc<dyn crate::writer_queue::InlineWrite>> {
    use std::os::fd::AsFd;
    let connected = socket.peer_addr().is_ok();
    let duplicate = socket.as_fd().try_clone_to_owned().ok()?;
    Some(Arc::new(UdpInlineSocket {
        socket: std::net::UdpSocket::from(duplicate),
        peer,
        connected,
    }))
}

/// [`udp_writer_task`] with the pacing of its fragments named: the build's type
/// ([`crate::datagram_pacing::OfBuild`]) in production, the one a test chose otherwise. A
/// fragment past the burst waits in [`OutboundQueue::pause`], which a seal ends, so teardown
/// never waits on a pace.
pub async fn udp_writer_task_paced<P: crate::datagram_pacing::Pacing>(
    socket: Arc<UdpSocket>,
    peer: SocketAddr,
    mut queue: OutboundQueue,
    fault: DatagramWriteFault,
    mut pacing: P,
) {
    // R311y474 — a DIAL socket is `connect`ed to its one peer, so it emits with
    // `send`; the shared LISTENER socket serves N peers and must address each
    // datagram, so it emits with `send_to`. Reading the socket's own connectedness
    // (rather than taking a flag) means the two wire paths cannot disagree with the
    // socket they were handed: `peer_addr` succeeds exactly when `connect` ran.
    //
    // Not merely stylistic. `sendto(2)` on a CONNECTED socket is permitted on Linux
    // but returns EISCONN on macOS/BSD, so an unconditional `send_to` would make
    // every udp dial fail on a platform §5.20 carries as an atom.
    let connected = socket.peer_addr().is_ok();
    // R3240 — on a pooled queue each datagram is a slot of the link's transmit
    // pool: started as the send begins, home through the completion edge when
    // the send has returned (`recycle_wire`, or the drop on every other way out).
    while let Some(mut payload) = queue.next_wire().await {
        pacing.before(&payload, |wait| queue.pause(wait)).await;
        payload.begin_write();
        let send = async {
            if connected {
                socket.send(&payload).await
            } else {
                socket.send_to(&payload, peer).await
            }
        };
        match queue.guarded(send).await {
            Some(Ok(_)) => {
                pacing.wrote();
                queue.recycle_wire(payload);
            }
            Some(Err(e)) => {
                log::warn!("wz-runtime-tokio: udp_writer_task send failed: {e}; closing");
                fault.trip(&e);
                return;
            }
            None => {
                log::warn!(
                    "wz-runtime-tokio: udp_writer_task stalled past {} ms draining a sealed \
                     queue; closing with frames undelivered",
                    crate::writer_queue::WRITER_STALL_MS
                );
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The snapshot the links of these tests are wired for.
    const POLICY: wz_session_core::policy::SessionPolicy =
        wz_session_core::policy::SessionPolicy::defaults();

    /// The limits the links of these tests are wired for.
    const LIMITS: wz_session_core::limits::SessionLimits =
        wz_session_core::limits::SessionLimits::BUILD;

    /// The waits a unicast writer made for a session under `limits` asks before one fragment past
    /// `burst`, written back to back.
    fn unicast_waits(
        limits: &wz_session_core::limits::SessionLimits,
        burst: usize,
    ) -> Vec<Option<std::time::Duration>> {
        let mut pacing: crate::datagram_pacing::Paced = unicast_writer_pacing(&POLICY, limits);
        crate::datagram_pacing::fragment_waits(&mut pacing, burst + 1)
    }

    /// `DATAGRAM_FRAGMENT_BURST` with nothing stated: a unicast writer lets the build's burst
    /// through back to back and holds the next fragment the gap.
    #[tokio::test(start_paused = true)]
    async fn datagram_fragment_burst_with_nothing_stated_paces_a_unicast_writer_by_the_build() {
        let burst = wz_session_core::caps::DATAGRAM_FRAGMENT_BURST;
        assert_eq!(
            unicast_waits(&LIMITS, burst),
            crate::datagram_pacing::burst_then_gap(
                burst,
                wz_session_core::caps::DATAGRAM_FRAGMENT_GAP_US
            )
        );
    }

    /// `DATAGRAM_FRAGMENT_BURST` stated as two: a unicast writer of that session holds the third
    /// fragment the gap.
    #[tokio::test(start_paused = true)]
    async fn datagram_fragment_burst_stated_is_the_burst_a_unicast_writer_uses() {
        use wz_session_core::limit_binding::LimitSpec;
        let mut limits = LIMITS;
        let stated = limits.select_datagram_fragment_burst(2);
        if wz_session_core::limits::DatagramFragmentBurst::DOMAIN.is_singleton() {
            // A build that keeps the build's value alone refuses the statement itself.
            assert!(stated.is_err());
            return;
        }
        stated.expect("two is inside the domain");
        assert_eq!(
            unicast_waits(&limits, 2),
            crate::datagram_pacing::burst_then_gap(
                2,
                wz_session_core::caps::DATAGRAM_FRAGMENT_GAP_US
            )
        );
    }

    /// `DATAGRAM_FRAGMENT_GAP_US` with nothing stated: the fragment past the burst of a unicast
    /// writer waits the build's gap.
    #[tokio::test(start_paused = true)]
    async fn datagram_fragment_gap_us_with_nothing_stated_paces_a_unicast_writer_by_the_build() {
        let burst = wz_session_core::caps::DATAGRAM_FRAGMENT_BURST;
        let waits = unicast_waits(&LIMITS, burst);
        assert_eq!(
            waits.last().copied().flatten(),
            Some(std::time::Duration::from_micros(
                wz_session_core::caps::DATAGRAM_FRAGMENT_GAP_US as u64
            ))
        );
    }

    /// `DATAGRAM_FRAGMENT_GAP_US` stated as 500: the fragment past the burst of a unicast writer
    /// of that session waits 500 microseconds.
    #[tokio::test(start_paused = true)]
    async fn datagram_fragment_gap_us_stated_is_the_gap_a_unicast_writer_uses() {
        use wz_session_core::limit_binding::LimitSpec;
        let mut limits = LIMITS;
        let stated = limits.select_datagram_fragment_gap_us(500);
        if wz_session_core::limits::DatagramFragmentGapUs::DOMAIN.is_singleton() {
            // A build that keeps the build's value alone refuses the statement itself.
            assert!(stated.is_err());
            return;
        }
        stated.expect("500 is inside the domain");
        let burst = wz_session_core::caps::DATAGRAM_FRAGMENT_BURST;
        assert_eq!(
            unicast_waits(&limits, burst),
            crate::datagram_pacing::burst_then_gap(burst, 500)
        );
    }

    /// A fragment's datagram, by its header.
    const FRAGMENT: [u8; 2] = [0x46, 0];

    /// A UDP link's inline write is a datagram link's: it sends one datagram, whole, to the
    /// link's peer, from the calling thread and without waiting, through a duplicate of the
    /// link's own socket.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_udp_links_inline_write_sends_one_whole_datagram_to_its_peer() {
        let receiver = UdpSocket::bind("127.0.0.1:0").await.expect("bind receiver");
        let to = receiver.local_addr().expect("receiver addr");
        let sender = UdpSocket::bind("127.0.0.1:0").await.expect("bind sender");
        let sink = udp_inline_socket(&sender, to).expect("the socket duplicates");
        assert!(sink.datagrams(), "a datagram link's inline write");

        assert_eq!(sink.try_write(b"datagram").expect("sent"), 8);

        let mut buf = [0u8; 32];
        let (n, from) = receiver.recv_from(&mut buf).await.expect("received");
        assert_eq!(&buf[..n], b"datagram", "one whole datagram");
        assert_eq!(
            from,
            sender.local_addr().expect("sender addr"),
            "from the link's socket"
        );
    }

    /// Write `datagrams` through a paced UDP writer to a loopback receiver, and say how long
    /// after they were queued each arrived, on the real clock. Only a LOWER bound of such a
    /// time is a fact the test can state: a sleep never ends early, and a datagram that
    /// arrived cannot have left before its writer's wait was over. An upper bound would be a
    /// bet on the host's scheduling, and a paused clock cannot read it either, because a
    /// runtime idle on a socket advances a paused clock to the next timer before it sees the
    /// datagram that is already there.
    async fn arrivals(
        pacing: impl crate::datagram_pacing::Pacing,
        datagrams: &[[u8; 2]],
    ) -> Vec<std::time::Duration> {
        let receiver = UdpSocket::bind("127.0.0.1:0").await.expect("bind receiver");
        let to = receiver.local_addr().expect("receiver addr");
        let sender = dial_udp(to, &LinkSocket::NONE).await.expect("dial");
        let (fault, _watch) = DatagramWriteFault::channel();
        let (tx, rx) = crate::writer_queue::datagram_outbound_channel();
        let writer = WriterHandle::spawn(rx, |queue| {
            udp_writer_task_paced(Arc::new(sender), to, queue, fault, pacing)
        });
        let started = tokio::time::Instant::now();
        for datagram in datagrams {
            tx.send(wz_session_core::qos::Priority::DEFAULT, datagram.to_vec())
                .expect("queued");
        }
        let mut buffer = [0u8; 16];
        let mut at = Vec::new();
        for _ in datagrams {
            receiver.recv(&mut buffer).await.expect("received");
            at.push(started.elapsed());
        }
        drop(writer);
        at
    }

    fn paced(burst: u32, gap_us: u64) -> crate::datagram_pacing::Paced {
        crate::datagram_pacing::Paced::new(wz_session_core::fragment_pacing::FragmentPacer::new(
            burst, gap_us,
        ))
    }

    /// The policy on, at the writer: of six fragments with a burst of two, the third leaves no
    /// sooner than one gap after the queue was filled and the fifth no sooner than two, since
    /// each waits a gap after the write before it. (What is NOT delayed, and the run a datagram
    /// that is not a fragment ends, are the rule's own tests in `fragment_pacing`, and that a
    /// build with the policy off asks for no wait is `datagram_pacing`'s.)
    #[tokio::test]
    async fn with_pacing_on_the_writer_waits_a_gap_before_each_run_past_the_burst() {
        let gap = std::time::Duration::from_millis(80);
        let at = arrivals(paced(2, 80_000), &[FRAGMENT; 6]).await;
        assert!(at[2] >= gap, "the third waited a gap: {at:?}");
        assert!(at[4] >= 2 * gap, "the fifth waited two: {at:?}");
        assert!(at[5] >= 2 * gap, "and the sixth, in its run: {at:?}");
    }

    /// The same six datagrams with the policy off arrive, all of them: the writer that holds no
    /// pacer is the writer it was.
    #[tokio::test]
    async fn with_pacing_off_every_fragment_is_written() {
        let at = arrivals(crate::datagram_pacing::Unpaced, &[FRAGMENT; 6]).await;
        assert_eq!(at.len(), 6);
    }

    /// A seal ends a pace: teardown drains what is queued without waiting out a gap, so a pacing
    /// writer never holds a link's close for the length of its gap. Run on the real clock, with a
    /// gap far longer than the bound.
    #[tokio::test]
    async fn a_seal_does_not_wait_out_the_gap() {
        let receiver = UdpSocket::bind("127.0.0.1:0").await.expect("bind receiver");
        let to = receiver.local_addr().expect("receiver addr");
        let sender = dial_udp(to, &LinkSocket::NONE).await.expect("dial");
        let (fault, _watch) = DatagramWriteFault::channel();
        let (tx, rx) = crate::writer_queue::datagram_outbound_channel();
        let writer = WriterHandle::spawn(rx, |queue| {
            udp_writer_task_paced(Arc::new(sender), to, queue, fault, paced(1, 60_000_000))
        });
        for _ in 0..2 {
            tx.send(wz_session_core::qos::Priority::DEFAULT, FRAGMENT.to_vec())
                .expect("queued");
        }
        let mut buffer = [0u8; 16];
        receiver.recv(&mut buffer).await.expect("the first");
        // The writer is now waiting a minute for the second; sealing it must not wait, and the
        // bound is ten seconds, so only a writer that waited the gap out can miss it.
        let drained = tokio::time::timeout(std::time::Duration::from_secs(10), writer.drain());
        assert!(drained.await.is_ok(), "the seal ended the wait");
        receiver
            .recv(&mut buffer)
            .await
            .expect("the second, drained");
    }

    /// `dial_udp` binds an ephemeral local socket whose family mirrors the
    /// peer; the bound local addr is a concrete v4 ephemeral port.
    #[tokio::test]
    async fn dial_udp_binds_ephemeral_v4() {
        let peer: SocketAddr = "127.0.0.1:9".parse().expect("peer addr");
        let socket = dial_udp(peer, &LinkSocket::NONE)
            .await
            .expect("bind ephemeral");
        let local = socket.local_addr().expect("local addr");
        assert!(local.is_ipv4(), "v4 peer -> v4 bind");
        assert_ne!(local.port(), 0, "kernel assigned a concrete port");
    }

    /// The driver's reservation is its own queue's: a lane of one batch gives one permit that
    /// holds room until it drops and refuses the next.
    #[test]
    fn write_driver_reserves_room_on_its_own_queue() {
        let (tx, _rx) = crate::writer_queue::outbound_channel_with_capacity(
            [1; wz_session_core::qos::Priority::NUM],
            4,
        );
        let driver = UdpWriteDriver::new(tx, LinkSubject::UNKNOWN, None);
        let permit = driver
            .try_reserve_room(wz_session_core::qos::Priority::DEFAULT)
            .expect("the lane has room");
        assert!(permit.is_held());
        assert!(driver
            .try_reserve_room(wz_session_core::qos::Priority::DEFAULT)
            .is_none());
        drop(permit);
        assert!(driver
            .try_reserve_room(wz_session_core::qos::Priority::DEFAULT)
            .is_some());
    }

    /// Oversize datagrams are dropped by `send_blocking` rather than enqueued;
    /// the channel stays usable afterwards.
    #[tokio::test]
    async fn write_driver_drops_oversize_datagram() {
        let (tx, mut rx) = crate::writer_queue::outbound_channel();
        let driver = UdpWriteDriver::new(tx, LinkSubject::UNKNOWN, None);
        // R2371 — the drop is stated by the return value as well as inferred
        // from the channel; see the stream-link twin for why both are kept.
        assert_eq!(
            driver.send_blocking(&vec![0u8; MAX_UDP_PAYLOAD + 1], Reliability::BestEffort),
            LinkSendOutcome::Dropped(LinkDropCause::Oversize)
        );
        assert_eq!(
            driver.send_blocking(b"ok", Reliability::BestEffort),
            LinkSendOutcome::Sent
        );
        // Only the in-range datagram reached the channel.
        assert_eq!(rx.recv().await.as_deref(), Some(b"ok".as_slice()));
    }

    /// The UDP write driver reports the UDP link MTU (not the unbounded
    /// `DEFAULT_LINK_MTU` a stream link inherits), so the transport's
    /// `negotiated_batch_mtu` mins its TX fragment budget down to a datagram
    /// that fits one Ethernet frame — matching zenoh-pico's
    /// `_z_get_link_mtu_udp_unicast` (1450). This is the link-side half of
    /// the >MTU fragmentation wiring; the transport-agnostic split +
    /// reassembly is proved end-to-end by `layer3_reassembly_tx` (TCP) /
    /// `serial_link_e2e`.
    #[test]
    fn udp_write_driver_reports_udp_link_mtu() {
        // Static invariants: the UDP cap must bind BELOW the unbounded stream
        // default (else the `negotiated_batch_mtu` min term is inert and UDP
        // never fragments) AND below the `MAX_UDP_PAYLOAD` drop guard (so
        // frames arrive pre-fragmented and the guard is a pure backstop).
        // Const assertions so a constant regression fails the build.
        const _: () = assert!(UDP_LINK_MTU < wz_session_core::link::DEFAULT_LINK_MTU);
        const _: () = assert!(UDP_LINK_MTU < MAX_UDP_PAYLOAD);

        let (tx, _rx) = crate::writer_queue::outbound_channel();
        let driver = UdpWriteDriver::new(tx, LinkSubject::UNKNOWN, None);
        assert_eq!(driver.link_mtu(), UDP_LINK_MTU);
    }

    /// Two wired sockets exchange a raw datagram end to end: the writer task
    /// addresses `peer`, the read driver receives it as one `RxFrame` with no
    /// envelope strip (datagram boundary == message boundary).
    #[tokio::test]
    async fn wired_sockets_round_trip_one_datagram() {
        let a = UdpSocket::bind("127.0.0.1:0").await.expect("bind a");
        let b = UdpSocket::bind("127.0.0.1:0").await.expect("bind b");
        let a_addr = a.local_addr().expect("a addr");
        let b_addr = b.local_addr().expect("b addr");

        let (_a_in, a_out, a_writer) = wire_udp_socket(a, b_addr, &POLICY, &LIMITS);
        let (mut b_in, _b_out, _b_writer) = wire_udp_socket(b, a_addr, &POLICY, &LIMITS);

        assert_eq!(
            a_out.send_blocking(b"hello-datagram", Reliability::BestEffort),
            LinkSendOutcome::Sent
        );
        match b_in.poll_event().await {
            LinkEvent::Rx(frame) => assert_eq!(frame.bytes, b"hello-datagram"),
            other => panic!("expected Rx, got {other:?}"),
        }
        drop(a_out);
        let _ = a_writer.into_join().await;
    }

    /// A demux listener belongs to the process's acceptor runtime, not to the
    /// runtime that happened to call `bind_udp_demux`: the pump reads the socket
    /// there and every accepted face writes to it from the transmit runtime, so
    /// the socket has to be registered with a reactor that outlives both. Bound
    /// on the caller's runtime it died with it: every `recv_from` after that
    /// runtime ended failed with "a Tokio 1.x context was found, but it is being
    /// shutdown", the pump logged it and slept in a loop that never recovered,
    /// and the listener stayed bound to its port while accepting nothing.
    #[test]
    fn a_demux_listener_outlives_the_runtime_that_bound_it() {
        let listen: SocketAddr = "127.0.0.1:0".parse().expect("listen addr");
        let binder = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("the binding runtime");
        let mut demux = binder
            .block_on(bind_udp_demux(listen, &LinkSocket::NONE))
            .expect("bind on the short-lived runtime");
        drop(binder);

        let user = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("the using runtime");
        user.block_on(async {
            tokio::time::timeout(Duration::from_secs(10), async {
                let addr = demux.local_addr();
                let peer = UdpSocket::bind("127.0.0.1:0").await.expect("bind peer");
                let peer_addr = peer.local_addr().expect("peer addr");

                peer.send_to(b"after-the-binder-ended", addr)
                    .await
                    .expect("peer send");
                let face = demux.recv_new_face().await.expect("the pump ended");
                assert_eq!(face.peer, peer_addr, "the face is keyed on the peer");
                let mut inputs = demux.wire_inputs(face.inbound_rx);
                assert_eq!(
                    inputs.inbound_rx.recv().await.as_deref(),
                    Some(b"after-the-binder-ended".as_slice()),
                    "the face's first datagram is the one the peer sent"
                );

                // The way back: a face writes to the shared listener socket.
                inputs
                    .send_socket
                    .send_to(b"reply", peer_addr)
                    .await
                    .expect("the listener socket sends");
                let mut buf = [0u8; 16];
                let (n, from) = peer.recv_from(&mut buf).await.expect("peer receive");
                assert_eq!((&buf[..n], from), (b"reply".as_slice(), addr));
            })
            .await
            .expect("a demux listener keeps accepting after the runtime that bound it ended");
        });
    }

    /// R311y382 — the F1 DISCRIMINATOR: the demux keys faces by SOURCE, so two
    /// senders to one listener yield two DISTINCT face channels and each face
    /// receives ONLY its own src's datagrams (no cross-talk). Under the
    /// pre-demux shared-`recv_from` model (the single-shot `wire_udp_socket`
    /// path), both faces would read the same socket and sender-2's datagram
    /// would land in face-1 — so this asserts exactly what the demux fixes.
    /// RED-witnessed by wiring the faces through `wire_udp_socket` (shared
    /// recv_from) instead of the demux channel (the cross-talk foil).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn udp_demux_isolates_two_peers_by_src() {
        let listen: SocketAddr = "127.0.0.1:0".parse().expect("listen addr");
        let mut demux = bind_udp_demux(listen, &LinkSocket::NONE)
            .await
            .expect("bind demux");
        let addr = demux.local_addr();

        let s1 = UdpSocket::bind("127.0.0.1:0").await.expect("bind s1");
        let s2 = UdpSocket::bind("127.0.0.1:0").await.expect("bind s2");
        let s1_addr = s1.local_addr().expect("s1 addr");
        let s2_addr = s2.local_addr().expect("s2 addr");
        assert_ne!(s1_addr, s2_addr, "two distinct source ports");

        // First src -> first face (its first datagram queued on the channel).
        s1.send_to(b"from-s1-a", addr).await.expect("s1 send a");
        let face1 = demux.recv_new_face().await.expect("face1");
        assert_eq!(face1.peer, s1_addr, "face1 keyed on s1's source");

        // Second src -> a SECOND face (the F2 mechanism at the pipeline level:
        // not an Err, a real second face).
        s2.send_to(b"from-s2-a", addr).await.expect("s2 send a");
        let face2 = demux.recv_new_face().await.expect("face2");
        assert_eq!(face2.peer, s2_addr, "face2 keyed on s2's source");

        // A follow-up datagram from each src.
        s1.send_to(b"from-s1-b", addr).await.expect("s1 send b");
        s2.send_to(b"from-s2-b", addr).await.expect("s2 send b");

        let mut f1 = face1.inbound_rx;
        let mut f2 = face2.inbound_rx;
        // face1 sees ONLY s1's datagrams, in order (the queued first + the
        // follow-up) — never s2's (the cross-talk the demux kills).
        assert_eq!(f1.recv().await.as_deref(), Some(b"from-s1-a".as_slice()));
        assert_eq!(f1.recv().await.as_deref(), Some(b"from-s1-b".as_slice()));
        // face2 sees ONLY s2's datagrams.
        assert_eq!(f2.recv().await.as_deref(), Some(b"from-s2-a".as_slice()));
        assert_eq!(f2.recv().await.as_deref(), Some(b"from-s2-b".as_slice()));
    }

    /// R311y382 — a face whose read side is DROPPED is REAPED from the pump's
    /// face map on its next datagram (best-effort, no dead-sender retention),
    /// and a subsequent datagram from the SAME src opens a FRESH face (a
    /// reconnect). Guards the `TrySendError::Closed` reap arm of the pump.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn udp_demux_reaps_a_dropped_face_and_reaccepts_the_src() {
        let listen: SocketAddr = "127.0.0.1:0".parse().expect("listen addr");
        let mut demux = bind_udp_demux(listen, &LinkSocket::NONE)
            .await
            .expect("bind demux");
        let addr = demux.local_addr();

        let s1 = UdpSocket::bind("127.0.0.1:0").await.expect("bind s1");
        let s1_addr = s1.local_addr().expect("s1 addr");

        s1.send_to(b"hello-1", addr).await.expect("s1 send 1");
        let face1 = demux.recv_new_face().await.expect("face1");
        assert_eq!(face1.peer, s1_addr);
        // Drop the face's receiver — the read side is gone.
        drop(face1);

        // The next datagram to the dead face hits TrySendError::Closed -> the
        // pump reaps the entry, then the one AFTER it opens a fresh face for the
        // same src. Send two so the reap and the re-accept are distinct events.
        s1.send_to(b"reap-trigger", addr)
            .await
            .expect("s1 reap send");
        s1.send_to(b"hello-2", addr).await.expect("s1 send 2");
        let face1b = demux.recv_new_face().await.expect("re-accepted face");
        assert_eq!(face1b.peer, s1_addr, "same src re-accepted as a fresh face");
    }

    /// A datagram from a new source that arrives once the listener is gone is refused and
    /// counted, one count per datagram since the source is never kept, while the face accepted
    /// before goes on being served. Neither a known source's datagram nor a new source taken by a
    /// live listener is counted.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn udp_demux_counts_a_source_it_refuses_once_the_listener_is_gone() {
        let listen: SocketAddr = "127.0.0.1:0".parse().expect("listen addr");
        let mut demux = bind_udp_demux(listen, &LinkSocket::NONE)
            .await
            .expect("bind demux");
        let addr = demux.local_addr();
        let refusals = demux.source_refusals();

        let s1 = UdpSocket::bind("127.0.0.1:0").await.expect("bind s1");
        s1.send_to(b"one", addr).await.expect("s1 opens its face");
        let face = demux.recv_new_face().await.expect("face");
        // The accepted face's inputs hold the pump once the listener is dropped.
        let mut inputs = demux.wire_inputs(face.inbound_rx);
        assert_eq!(
            inputs.inbound_rx.recv().await.as_deref(),
            Some(b"one".as_slice())
        );
        assert_eq!(
            refusals.count(),
            0,
            "a source a listener took is no refusal"
        );
        drop(demux);

        let stray = UdpSocket::bind("127.0.0.1:0").await.expect("bind stray");
        for (sent, refused) in [(b"stray-1", 1), (b"stray-2", 2)] {
            stray.send_to(sent, addr).await.expect("stray send");
            tokio::time::timeout(Duration::from_secs(10), async {
                while refusals.count() < refused {
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
            })
            .await
            .expect("stalled waiting for the pump to refuse the stray source");
            assert_eq!(refusals.count(), refused, "one count per refused datagram");
        }

        s1.send_to(b"two", addr).await.expect("s1 again");
        assert_eq!(
            inputs.inbound_rx.recv().await.as_deref(),
            Some(b"two".as_slice()),
            "the accepted face is still served after the refusals"
        );
        assert_eq!(
            refusals.count(),
            2,
            "a known source's datagram is no refusal"
        );
    }

    fn item(n: u8) -> RxBytes {
        RxBytes::from(vec![n])
    }

    /// The queue holds [`UDP_DEMUX_FACE_CHANNEL_CAP`] datagrams: the one after
    /// is refused as `Full`, and nothing grows the deque, under
    /// `runtime-zero-copy` not even the first fill (it is sized when the face
    /// opens, which is what keeps the pump's push off the allocator).
    #[test]
    fn face_queue_is_bounded_at_the_cap_and_never_grows_there() {
        let (tx, _rx) = face_queue();
        let reserved = tx.queue.state().entries.capacity();
        if cfg!(feature = "runtime-zero-copy") {
            assert!(reserved >= UDP_DEMUX_FACE_CHANNEL_CAP, "sized at open");
        }
        for n in 0..UDP_DEMUX_FACE_CHANNEL_CAP {
            assert!(tx.try_push(item(n as u8)).is_ok(), "push {n} fits");
        }
        let full = tx.queue.state().entries.capacity();
        assert!(matches!(tx.try_push(item(0xFF)), Err(FacePushError::Full)));
        let state = tx.queue.state();
        assert_eq!(state.entries.len(), UDP_DEMUX_FACE_CHANNEL_CAP);
        assert_eq!(
            state.entries.capacity(),
            full,
            "a refused push grows nothing"
        );
        if cfg!(feature = "runtime-zero-copy") {
            assert_eq!(full, reserved, "filling to the cap grows nothing");
        }
    }

    /// Once the pump's sender is gone the reader still takes what was queued,
    /// in order, and only then sees the end.
    #[tokio::test]
    async fn face_queue_drains_what_was_queued_after_the_sender_drops() {
        let (tx, mut rx) = face_queue();
        for n in 0..3 {
            assert!(tx.try_push(item(n)).is_ok());
        }
        drop(tx);
        for n in 0..3 {
            assert_eq!(rx.recv().await, Some(item(n)));
        }
        assert_eq!(rx.recv().await, None);
    }

    /// A reader that is gone refuses the next push as `Closed` and releases
    /// what was queued for it at once.
    #[test]
    fn face_queue_receiver_drop_clears_and_closes() {
        let (tx, rx) = face_queue();
        assert!(tx.try_push(item(1)).is_ok());
        drop(rx);
        assert!(
            tx.queue.state().entries.is_empty(),
            "queued datagrams freed"
        );
        assert!(matches!(tx.try_push(item(2)), Err(FacePushError::Closed)));
    }

    /// A push between the reader's look at the queue and its wait is not
    /// lost: the `Notified` the reader made before the look takes the permit
    /// the push leaves, so the wait returns at once. This is the property the
    /// receive loop relies on (it creates the `Notified` before it looks).
    #[tokio::test]
    async fn face_queue_push_between_the_look_and_the_wait_is_not_lost() {
        let (tx, _rx) = face_queue();
        let ready = tx.queue.ready.notified();
        // The reader looked and found it empty ...
        assert!(tx.queue.state().entries.is_empty());
        // ... the pump pushes before the reader waits ...
        assert!(tx.try_push(item(7)).is_ok());
        // ... and the wait still completes.
        tokio::time::timeout(Duration::from_secs(5), ready)
            .await
            .expect("the permit the push left wakes the wait");
    }

    /// A reader parked on an empty queue is woken by a push, and by the
    /// sender dropping.
    #[tokio::test]
    async fn face_queue_wakes_a_parked_reader() {
        let (tx, mut rx) = face_queue();
        let reader = tokio::spawn(async move {
            let first = rx.recv().await;
            let end = rx.recv().await;
            (first, end)
        });
        // Let the reader park on the empty queue.
        for _ in 0..8 {
            tokio::task::yield_now().await;
        }
        assert!(tx.try_push(item(9)).is_ok());
        for _ in 0..8 {
            tokio::task::yield_now().await;
        }
        drop(tx);
        let (first, end) = tokio::time::timeout(Duration::from_secs(5), reader)
            .await
            .expect("the reader was woken")
            .expect("the reader task");
        assert_eq!(first, Some(item(9)));
        assert_eq!(end, None);
    }

    /// How long a link that has failed to write is given to say so. The report
    /// is immediate where it works; this is the bound on a test that waits for
    /// a report which never comes.
    const LOST_WITHIN: Duration = Duration::from_secs(5);

    /// A datagram the kernel refuses to write (one past what UDP carries, which
    /// `sendto(2)` answers with `EMSGSIZE`), put on the writer's queue the way
    /// the link's own `send_prioritized` would if its size guard were absent.
    fn an_unwritable_datagram(write: &UdpWriteDriver) {
        write
            .tx
            .send(
                wz_session_core::qos::Priority::DEFAULT,
                vec![0u8; MAX_UDP_PAYLOAD + 1],
            )
            .expect("the writer's queue is open");
    }

    /// Open-debt item 902 — a datagram link whose WRITE fails is a lost link.
    ///
    /// Upstream ends the transport on the first failed write exactly as it does
    /// on the first failed read (`io/zenoh-transport/src/unicast/universal/link.rs`
    /// @ `tracing::debug!("TX task failed: {}", e);` is followed by `del_link`,
    /// as the RX task's failure is). A stream link gets that for free, because a
    /// connection that cannot be written is one that cannot be read. A datagram
    /// socket has no connection: the kernel reports a send error and a receive
    /// timeout independently, so a link whose interface went away or whose route
    /// was withdrawn fails every send and receives nothing, with no receive
    /// error to turn into `Lost`. The writer task used to log that and return;
    /// the session then ran on until its lease expired.
    ///
    /// The refused write here is `EMSGSIZE`, which needs no privilege; the
    /// interface-removal case is the netns witness of the same mechanism.
    #[tokio::test]
    async fn a_dial_link_whose_write_fails_is_lost_not_left_to_the_lease() {
        let peer = UdpSocket::bind("127.0.0.1:0").await.expect("bind peer");
        let peer_addr = peer.local_addr().expect("peer addr");
        let socket = dial_udp(peer_addr, &LinkSocket::NONE).await.expect("dial");
        let (mut read, write, _writer) = wire_udp_socket(socket, peer_addr, &POLICY, &LIMITS);

        an_unwritable_datagram(&write);

        let event = tokio::time::timeout(LOST_WITHIN, read.poll_event()).await;
        assert!(
            matches!(
                event,
                Ok(LinkEvent::Lost {
                    cause: LostCause::OsError(_)
                })
            ),
            "a failed write must end the link; got {event:?}"
        );
    }

    /// A loopback UDP address that answers a datagram with an ICMP
    /// port-unreachable for as long as the returned socket is held.
    ///
    /// The number is HELD, not released: a released number belongs to nobody
    /// and the next `bind(:0)` in this binary may be handed it, which would
    /// swallow the datagram this test needs refused (the class
    /// `released_port_gate.py` exists for). `refusing_port` cannot serve a UDP
    /// dial: it holds a TCP number, and UDP numbers are a separate table, so a
    /// UDP bind could still take it. A bound UDP socket does not refuse by
    /// itself either, it queues. One that is CONNECTED to a peer which is not
    /// the sender is skipped by the kernel's lookup for any other source, so
    /// the number stays taken in the UDP table and a datagram from anyone else
    /// finds no socket and is refused.
    ///
    /// Observed on Linux and on macOS, and NOT on Windows: there the hosted run
    /// of the test below saw neither a failed send nor a failed receive in
    /// [`LOST_WITHIN`], so whatever the Windows stack does with a datagram that
    /// reaches a connected socket from a stranger, it did not hand the sender a
    /// refusal here. Both are gated off Windows with the test.
    #[cfg(not(windows))]
    fn a_held_udp_number_that_refuses() -> std::net::UdpSocket {
        let held = std::net::UdpSocket::bind("127.0.0.1:0").expect("bind");
        held.connect("127.0.0.1:1")
            .expect("connect to a peer that is not the sender");
        held
    }

    /// Open-debt item 902 — the one report a connected datagram socket does get,
    /// an ICMP refusal, is delivered ONCE and to whichever syscall runs first.
    ///
    /// The first datagram goes to a port nobody holds and the kernel answers it
    /// with an ICMP port-unreachable, which waits on the socket as a pending
    /// error while nothing is receiving. The writer's next `send` takes it
    /// (`ECONNREFUSED`), and a reader that starts after that has nothing left to
    /// be told: its `recv` simply waits. That reader was the whole of the link's
    /// loss reporting, so the session stayed up until its lease ran out.
    ///
    /// Not run on Windows, and that is a difference in what the platform shows,
    /// not a skip of what the product does. Microsoft documents the ICMP
    /// refusal of a UDP send as `WSAECONNRESET` on a LATER call of the sending
    /// socket, and the link treats any failed send and any failed receive as its
    /// loss, so a refusal that reaches either call ends it there too. What the
    /// hosted Windows run measured is narrower: with the datagrams sent from a
    /// socket that is not the held socket's peer, neither call failed within
    /// [`LOST_WITHIN`]. The portable form of the same ordering, a failure the
    /// writer took before the reader began to wait, is
    /// `a_write_failure_taken_before_the_reader_waits_still_ends_the_dial_link`.
    #[cfg(not(windows))]
    #[tokio::test]
    async fn a_refusal_taken_by_the_writer_still_ends_the_dial_link() {
        let refusing = a_held_udp_number_that_refuses();
        let closed_addr = refusing.local_addr().expect("addr");
        let socket = dial_udp(closed_addr, &LinkSocket::NONE)
            .await
            .expect("dial");
        let (mut read, write, _writer) = wire_udp_socket(socket, closed_addr, &POLICY, &LIMITS);

        assert_eq!(
            write.send_blocking(b"first", Reliability::BestEffort),
            LinkSendOutcome::Sent
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(
            write.send_blocking(b"second", Reliability::BestEffort),
            LinkSendOutcome::Sent
        );
        tokio::time::sleep(Duration::from_millis(200)).await;

        let event = tokio::time::timeout(LOST_WITHIN, read.poll_event()).await;
        assert!(
            matches!(
                event,
                Ok(LinkEvent::Lost {
                    cause: LostCause::OsError(_)
                })
            ),
            "a refusal the writer took must still end the link; got {event:?}"
        );
    }

    /// Open-debt item 902 — the ordering the refusal test above witnesses, on a
    /// failure every platform gives: the writer's send fails, and only AFTER that
    /// does the reader begin to wait. The failure is not delivered to the reader
    /// by any syscall of its own (its `recv` has nothing to be told), so the link
    /// is lost only because the writer's failure outlives the writer's task in the
    /// latch. The refused write is the one past what UDP carries, `EMSGSIZE` on
    /// Linux and macOS and `WSAEMSGSIZE` on Windows, where the hosted run
    /// measured it for the sibling tests that wait first.
    #[tokio::test]
    async fn a_write_failure_taken_before_the_reader_waits_still_ends_the_dial_link() {
        let peer = UdpSocket::bind("127.0.0.1:0").await.expect("bind peer");
        let peer_addr = peer.local_addr().expect("peer addr");
        let socket = dial_udp(peer_addr, &LinkSocket::NONE).await.expect("dial");
        let (mut read, write, writer) = wire_udp_socket(socket, peer_addr, &POLICY, &LIMITS);

        an_unwritable_datagram(&write);
        // The writer takes the refusal and returns; nobody is receiving yet.
        // `drain` seals the queue behind the one datagram and waits for the task.
        tokio::time::timeout(LOST_WITHIN, writer.drain())
            .await
            .expect("the writer ends on the failed send");

        let event = tokio::time::timeout(LOST_WITHIN, read.poll_event()).await;
        assert!(
            matches!(
                event,
                Ok(LinkEvent::Lost {
                    cause: LostCause::OsError(_)
                })
            ),
            "a write failure taken before the reader waited must still end the link; \
             got {event:?}"
        );
    }

    /// Open-debt item 902 — the same, for the face an ACCEPTING listener serves.
    /// Its writer sends from the shared listener socket, so this is the path a
    /// route withdrawn under one peer takes; the face's receive channel carries
    /// no error of its own to say so.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_accepted_face_whose_write_fails_is_lost_not_left_to_the_lease() {
        let listen: SocketAddr = "127.0.0.1:0".parse().expect("listen addr");
        let mut demux = bind_udp_demux(listen, &LinkSocket::NONE)
            .await
            .expect("bind demux");
        let addr = demux.local_addr();
        let src = UdpSocket::bind("127.0.0.1:0").await.expect("bind src");
        src.send_to(b"hello", addr).await.expect("first datagram");
        let face = demux.recv_new_face().await.expect("face");
        let (mut read, write, _writer) = wire_udp_demuxed(
            demux.wire_inputs(face.inbound_rx),
            face.peer,
            &POLICY,
            &LIMITS,
        );
        // The datagram that opened the face is queued for it; take it so the
        // next event is the link's own.
        assert!(matches!(read.poll_event().await, LinkEvent::Rx(_)));

        an_unwritable_datagram(&write);

        let event = tokio::time::timeout(LOST_WITHIN, read.poll_event()).await;
        assert!(
            matches!(
                event,
                Ok(LinkEvent::Lost {
                    cause: LostCause::OsError(_)
                })
            ),
            "a failed write must end the face; got {event:?}"
        );
    }

    /// Open-debt item 902 — a write that fails on one face of a listener ends
    /// THAT face. The faces share one socket and one pump; the failure belongs
    /// to the peer whose datagram it was, and a sibling that is being served
    /// keeps its link.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_write_failure_on_one_accepted_face_leaves_its_sibling_served() {
        let listen: SocketAddr = "127.0.0.1:0".parse().expect("listen addr");
        let mut demux = bind_udp_demux(listen, &LinkSocket::NONE)
            .await
            .expect("bind demux");
        let addr = demux.local_addr();
        let s1 = UdpSocket::bind("127.0.0.1:0").await.expect("bind s1");
        let s2 = UdpSocket::bind("127.0.0.1:0").await.expect("bind s2");
        s1.send_to(b"one", addr).await.expect("s1 opens its face");
        let face1 = demux.recv_new_face().await.expect("face1");
        s2.send_to(b"two", addr).await.expect("s2 opens its face");
        let face2 = demux.recv_new_face().await.expect("face2");
        let (mut read1, write1, _w1) = wire_udp_demuxed(
            demux.wire_inputs(face1.inbound_rx),
            face1.peer,
            &POLICY,
            &LIMITS,
        );
        let (mut read2, _write2, _w2) = wire_udp_demuxed(
            demux.wire_inputs(face2.inbound_rx),
            face2.peer,
            &POLICY,
            &LIMITS,
        );
        assert!(matches!(read1.poll_event().await, LinkEvent::Rx(_)));
        assert!(matches!(read2.poll_event().await, LinkEvent::Rx(_)));

        an_unwritable_datagram(&write1);
        let first = tokio::time::timeout(LOST_WITHIN, read1.poll_event()).await;
        assert!(
            matches!(first, Ok(LinkEvent::Lost { .. })),
            "the face that failed to write is lost; got {first:?}"
        );

        s2.send_to(b"still-served", addr).await.expect("s2 again");
        let second = tokio::time::timeout(LOST_WITHIN, read2.poll_event()).await;
        match second {
            Ok(LinkEvent::Rx(frame)) => assert_eq!(frame.bytes, b"still-served"),
            other => panic!("the sibling face must keep its link; got {other:?}"),
        }
    }
}

/// The selection point's witnesses for a datagram link: which read body a
/// [`UdpReadDriver`] is given. A module of its own so the serialized uring lane
/// names it by path, as it names `stream_link::ring_selection`; every test here
/// registers a pool through its own reactor and none builds the node's.
#[cfg(all(
    test,
    feature = "runtime-tokio-uring",
    feature = "transport-link-tcp",
    target_os = "linux"
))]
mod ring_selection {
    use super::*;
    use crate::link_rx_arena::LinkRxArena;
    use crate::uring_reactor::UringReactor;

    /// Bounded so a defect reds instead of hanging the lane.
    async fn within<F: std::future::Future>(f: F) -> F::Output {
        tokio::time::timeout(Duration::from_secs(10), f)
            .await
            .expect("the link must answer")
    }

    /// A DIALED link reads through the ring, one datagram per frame, tagged
    /// with the peer it dialed.
    ///
    /// The first datagram begins with what a stream link reads as a two-byte
    /// length prefix, and both are sent before the link reads, so a body that
    /// cut datagrams by prefix would hand up `xy` here. CONTROL: answer `None`
    /// from the udp `ring_fd` and `reads_through_ring` reds while the frames
    /// still pass, which is what keeps the two halves of this test apart.
    #[tokio::test]
    async fn a_dialed_link_reads_its_datagrams_through_the_ring() {
        let reactor = Arc::new(UringReactor::start(LinkRxArena::new()).expect("a reactor"));
        let peer = UdpSocket::bind("127.0.0.1:0").await.expect("bind peer");
        let peer_addr = peer.local_addr().expect("peer address");
        let socket = dial_udp(peer_addr, &LinkSocket::NONE).await.expect("dial");
        let local = socket.local_addr().expect("local address");
        let policy = wz_session_core::policy::SessionPolicy::defaults();
        let (read, _write, _writer) = wire_udp_socket(
            socket,
            peer_addr,
            &policy,
            &wz_session_core::limits::SessionLimits::BUILD,
        );
        let mut read = read.on_reactor(Arc::clone(&reactor));

        let first = [0x02u8, 0x00, b'x', b'y', b'z'];
        peer.send_to(&first, local).await.expect("send");
        peer.send_to(b"second", local).await.expect("send");
        for want in [&first[..], &b"second"[..]] {
            match within(read.poll_event()).await {
                LinkEvent::Rx(frame) => {
                    assert_eq!(frame.bytes, want, "one datagram, one frame");
                    assert_eq!(frame.src, Some(peer_addr), "tagged with the peer");
                }
                other => panic!("expected a frame, got {other:?}"),
            }
        }
        assert!(
            read.reads_through_ring(),
            "a connected socket's link is read through the ring"
        );
    }

    /// An UNCONNECTED socket's link stays on the tokio read: the ring cannot
    /// tell which peer a datagram on it came from. Its datagram still arrives.
    #[tokio::test]
    async fn an_unconnected_socket_stays_on_the_tokio_read() {
        let reactor = Arc::new(UringReactor::start(LinkRxArena::new()).expect("a reactor"));
        let a = UdpSocket::bind("127.0.0.1:0").await.expect("bind a");
        let b = UdpSocket::bind("127.0.0.1:0").await.expect("bind b");
        let a_addr = a.local_addr().expect("a address");
        let b_addr = b.local_addr().expect("b address");
        let policy = wz_session_core::policy::SessionPolicy::defaults();
        let (read, _write, _writer) = wire_udp_socket(
            a,
            b_addr,
            &policy,
            &wz_session_core::limits::SessionLimits::BUILD,
        );
        let mut read = read.on_reactor(reactor);

        b.send_to(b"hi", a_addr).await.expect("send");
        match within(read.poll_event()).await {
            LinkEvent::Rx(frame) => assert_eq!(frame.bytes, b"hi"),
            other => panic!("expected a frame, got {other:?}"),
        }
        assert!(
            !read.reads_through_ring(),
            "an unconnected socket is not handed to the ring"
        );
    }
}
