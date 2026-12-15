// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311et — canonical split-link session-open transport pipeline (TCP).
//!
//! The TCP instantiation of the transport-neutral byte-stream link machinery
//! in [`crate::stream_link`] (the read/write drivers + the StreamEnvelope
//! [`writer_task`]). This module carries only
//! the TCP-specific dial + split; the framing drivers are shared with TLS
//! ([`crate::tls_pipeline`]) so the StreamEnvelope wire shape has a single
//! source of truth. See the module-level doc on [`crate::link_pipeline`]
//! (lib.rs) for why the read/write split is forced by the `&mut LinkDriver` /
//! `Arc<dyn BoxedLinkDriver>` shape mismatch and why the non-blocking channel
//! — not `Handle::block_on` — is the textbook sync-action / async-runtime
//! decoupling.
//!
//! ## Pieces
//!
//! - [`dial_tcp`] / [`dial_tcp_host`] — the TCP raw-dial primitives: a NUMERIC
//!   `SocketAddr` and a DNS-capable `host:port` STRING respectively, both ->
//!   connected [`TcpStream`]. The mode-agnostic `dial_locator(AnyLocator)`
//!   dispatcher (R311eu) routes a numeric `LinkKind::Tcp` endpoint to `dial_tcp`
//!   and an `AnyLocator::Named` tcp endpoint to `dial_tcp_host` (R311ps).
//! - [`wire_tcp_stream`] — splits a connected stream into the cooperating
//!   `(TcpReadDriver, Arc<`[`StreamWriteDriver`]`>, writer-task handle)`
//!   triple, building on the shared [`crate::stream_link`] drivers.
//! - [`TcpReadDriver`] — a type alias for the shared
//!   [`StreamReadDriver`]`<TcpRead>` (the framing `LinkDriver` impl lives
//!   once in [`crate::stream_link`]).
//!
//! ## Candidate-walk contract (open-debt 732)
//!
//! A locator that names a host resolves to SEVERAL addresses, and every named
//! dial of every scheme (`tcp` through [`dial_tcp_host`], the rest through
//! [`resolve_locator_addrs`] and [`first_reachable`]) walks them in resolver
//! order. The walk is bounded PER CANDIDATE: a candidate that is not the last
//! and does not answer within [`CANDIDATE_DIAL_TIMEOUT`] is abandoned, named in
//! a warning, and the next one is tried. Without it, one unreachable address
//! family costs the whole upper-protocol timeout (thirty seconds for quic,
//! about two minutes for a dropped TCP SYN) before the listening address is
//! reached. The last candidate keeps the caller's patience, and a total failure
//! names every candidate it tried.

use std::io;
use std::net::SocketAddr;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{lookup_host, TcpListener, TcpSocket, TcpStream};

use crate::link_interfaces::{ip_link_ends, ip_link_subject};
use crate::link_socket::LinkSocket;
use crate::stream_link::{writer_task, StreamReadDriver, StreamWriteDriver};
use crate::writer_queue::WriterHandle;
use wz_session_core::link::LinkKind;
use wz_session_core::session_init_params::{LinkRxConf, TcpConnection, TcpMss};

/// Inbound read driver of a split `TcpStream` — the TCP instantiation of the
/// shared [`StreamReadDriver`]. The framing / [`crate::LinkDriver`] impl lives
/// once in [`crate::stream_link`]; this alias just pins the stream half to
/// TCP's [`TcpRead`]. [`crate::tls_pipeline::TlsReadDriver`] is the TLS
/// sibling over a `ReadHalf<TlsStream<TcpStream>>`.
pub type TcpReadDriver = StreamReadDriver<TcpRead>;

/// The read half of a TCP link: on unix the socket itself, whose registration is the reader's
/// alone (the writer holds one of its own that asks for writability only, `TcpWrite`), until
/// [`TcpRead::rebind_to_current_runtime`] gives it to the reactor of the thread that reads it.
/// A socket that could not be given two registrations is tokio's owned half, which shares one
/// with the writer, as every platform but unix does.
///
/// A stream is registered with the reactor of the runtime it was made in. A reader driven by
/// another thread (a face's own thread, which polls the read with `block_on`) is then woken
/// by the reactor's thread, which finds the socket readable and wakes it through a futex:
/// a thread hop on every message received, about two microseconds measured. A reader that
/// has its own reactor sleeps in `epoll_wait` itself and reads when the socket is, and the
/// reactor that made the link is woken by a received segment only while a registration that
/// asks for readability is still held there.
///
/// ## Receive busy-poll
///
/// With a budget set ([`set_rx_busy_poll`]), a read that would wait first keeps reading the
/// socket for up to that long and sleeps in the reactor only after it. A reply that comes back
/// inside the budget is then taken by a core that never went idle: no idle-state exit, no
/// wake through the reactor. The price is the budget's CPU time for every read that has to
/// wait, so it is a setting for a node that wants its round trip short, not a default.
pub struct TcpRead(
    TcpReadInner,
    // Read by `poll_fd` alone, which is unix: a field a platform never reads is dead code there,
    // and a warning is an error in this tree.
    #[cfg(unix)] Option<std::net::TcpStream>,
    // Whether the next wait should spin at all; see [`SpinGate`].
    #[cfg(unix)] SpinGate,
);

/// Whether a read that is about to wait should busy-poll first, learned from how the last
/// spins ended.
///
/// A spin pays when the reply comes back inside the budget and is pure waste when nothing does:
/// a subscriber that never sends would otherwise burn the whole budget before every sleep. So a
/// spin that finds nothing makes the next reads skip theirs, one, then three, seven, and so on up
/// to a thousand and twenty-three, and a spin that finds something starts over. A link in a
/// round trip spins every time; a link that only listens spins about once in a thousand waits.
#[cfg(unix)]
#[derive(Default)]
struct SpinGate {
    /// Spins in a row that found nothing, capped.
    misses: u32,
    /// Waits still to go without a spin.
    skip: u32,
}

#[cfg(unix)]
impl SpinGate {
    /// The most doublings of the skip; 2^10 - 1 waits.
    const MAX_MISSES: u32 = 10;

    /// Whether the wait now beginning spins first. A wait that does not is counted off.
    fn should_spin(&mut self) -> bool {
        if self.skip > 0 {
            self.skip -= 1;
            return false;
        }
        true
    }

    /// What the spin that `should_spin` allowed came to.
    fn spun(&mut self, found_something: bool) {
        if found_something {
            self.misses = 0;
            return;
        }
        self.misses = (self.misses + 1).min(Self::MAX_MISSES);
        self.skip = (1u32 << self.misses) - 1;
    }
}

enum TcpReadInner {
    /// The half `into_split` made, whose registration the write half shares.
    Half(OwnedReadHalf),
    /// The socket, registered for the reader alone: with the reactor of the runtime that made
    /// the link, or of the one that rebound it.
    #[cfg(unix)]
    Own(TcpStream),
}

impl TcpRead {
    fn of(inner: TcpReadInner) -> Self {
        Self(
            inner,
            #[cfg(unix)]
            None,
            #[cfg(unix)]
            SpinGate::default(),
        )
    }

    /// The socket read directly while busy-polling: a duplicate of the descriptor, made on the
    /// first wait that polls. A real `read` is the point (tokio's `try_read` answers at once
    /// while the reactor has not marked the socket ready, which a busy-polling reader is
    /// waiting for), and the duplicate shares the socket, so it is non-blocking as the
    /// stream is and what it reads is the stream's own bytes in order.
    // LINK-SOCKET-SEAM-NOT-APPLICABLE: the descriptor duplicated is the one the link was
    // wired with, whose options the seam already applied; a duplicate shares the socket.
    // TCP-TUNING-NOT-A-LINK: a second descriptor of the link's own socket, read from the thread
    // that polls it. It carries TCP_NODELAY and the buffer sizes the link's dial or accept set,
    // because they belong to the socket, and it is no link of its own.
    #[cfg(unix)]
    fn poll_fd(&mut self) -> Option<&std::net::TcpStream> {
        use std::os::fd::AsFd;
        if self.1.is_none() {
            let owned = match &self.0 {
                TcpReadInner::Half(half) => half.as_ref().as_fd().try_clone_to_owned(),
                TcpReadInner::Own(stream) => stream.as_fd().try_clone_to_owned(),
            };
            self.1 = owned.ok().map(std::net::TcpStream::from);
        }
        self.1.as_ref()
    }

    /// The socket as a std stream another thread reads: a duplicate of the descriptor, which
    /// shares the socket and so the bytes the kernel holds for it. The reader is left as it is,
    /// for a caller that lets it go once the duplicate is made.
    // LINK-SOCKET-SEAM-NOT-APPLICABLE: the descriptor duplicated is the one the link was
    // wired with, whose options the seam already applied; a duplicate shares the socket.
    // TCP-TUNING-NOT-A-LINK: a second descriptor of the link's own socket, read by the thread the
    // link's read is handed to. It carries TCP_NODELAY and the buffer sizes the link's dial or
    // accept set, because they belong to the socket, and it is no link of its own.
    #[cfg(unix)]
    pub(crate) fn std_stream(&self) -> io::Result<std::net::TcpStream> {
        use std::os::fd::AsFd;
        let owned = match &self.0 {
            TcpReadInner::Half(half) => half.as_ref().as_fd().try_clone_to_owned()?,
            TcpReadInner::Own(stream) => stream.as_fd().try_clone_to_owned()?,
        };
        Ok(std::net::TcpStream::from(owned))
    }

    /// Register this half's socket with the reactor of the runtime the caller runs in, so
    /// that a read polled by this thread is woken by this thread's own wait. A duplicate of
    /// the descriptor is registered and the old registration let go of, so a failure leaves
    /// the half as it was. Called from inside a runtime with I/O enabled.
    ///
    /// A reader that owned its registration drops it here, which takes the socket off the old
    /// reactor's wait set. A half of `into_split` cannot: its registration lives on in the
    /// write half, and the old reactor keeps being woken by what arrives.
    ///
    /// What was read and what is waiting in the socket are untouched: the driver's partial
    /// frame is its own, and the kernel's buffer is the socket's.
    // LINK-SOCKET-SEAM-NOT-APPLICABLE: the descriptor duplicated is the one the link was
    // wired with, whose options the seam already applied. A duplicate shares the socket,
    // and a socket option belongs to the socket, so every option is set on the copy and
    // there is nothing left to apply.
    #[cfg(unix)]
    pub fn rebind_to_current_runtime(&mut self) -> io::Result<()> {
        use std::os::fd::AsFd;
        let owned = match &self.0 {
            TcpReadInner::Half(half) => half.as_ref().as_fd().try_clone_to_owned()?,
            TcpReadInner::Own(stream) => stream.as_fd().try_clone_to_owned()?,
        };
        let std = std::net::TcpStream::from(owned);
        std.set_nonblocking(true)?;
        self.0 = TcpReadInner::Own(TcpStream::from_std(std)?);
        Ok(())
    }
}

/// The write half of a TCP link, the one its [`writer_task`] writes on.
enum TcpWrite {
    /// The half `into_split` made, whose registration the read half shares.
    Half(OwnedWriteHalf),
    /// A duplicate of the socket, registered for writability alone.
    #[cfg(unix)]
    Writable(WritableSocket),
}

/// A duplicate of a link's socket, registered with the reactor of the runtime that made the link
/// for writability alone. The kernel wakes a wait set for an event its registration asks for,
/// and an arriving segment is an event of readability, so this registration wakes its reactor
/// when the send buffer has room again after a write that found none, and not for each message
/// the link receives.
#[cfg(unix)]
struct WritableSocket(
    tokio::io::unix::AsyncFd<std::net::TcpStream>,
    /// The interest the registration was made with, for a test to read.
    #[cfg(test)]
    tokio::io::Interest,
);

#[cfg(unix)]
impl WritableSocket {
    /// The writable registration of `stream`'s socket, in the runtime the caller runs in.
    // LINK-SOCKET-SEAM-NOT-APPLICABLE: the descriptor duplicated is the one the link was
    // wired with, whose options the seam already applied; a duplicate shares the socket.
    // TCP-TUNING-NOT-A-LINK: a second descriptor of the link's own socket, written by the
    // link's writer. It carries TCP_NODELAY and the buffer sizes the link's dial or accept set,
    // because they belong to the socket, and it is no link of its own.
    fn of(stream: &TcpStream) -> io::Result<Self> {
        use std::os::fd::AsFd;
        let duplicate = std::net::TcpStream::from(stream.as_fd().try_clone_to_owned()?);
        let interest = tokio::io::Interest::WRITABLE;
        // SAFETY: `duplicate` owns the descriptor `try_clone_to_owned` made, so it stays open and
        // names the same socket until the `AsyncFd` drops it, and `TcpStream::as_raw_fd` returns
        // that one descriptor on every call.
        let registered =
            unsafe { tokio::io::unix::AsyncFd::register_with_interest(duplicate, interest) }
                .map_err(|refused| refused.into_parts().1)?;
        Ok(Self(
            registered,
            #[cfg(test)]
            interest,
        ))
    }

    fn poll_write(
        &self,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<io::Result<usize>> {
        loop {
            let mut ready = std::task::ready!(self.0.poll_write_ready(cx))?;
            if let Ok(written) = ready.try_io(|socket| io::Write::write(&mut socket.get_ref(), buf))
            {
                return std::task::Poll::Ready(written);
            }
        }
    }

    fn shutdown(&self) -> io::Result<()> {
        self.0.get_ref().shutdown(std::net::Shutdown::Write)
    }
}

/// The stream's write side ends with its writer, as tokio's write half's does, so the peer
/// reads the end of the stream from a writer that stopped without shutting it.
#[cfg(unix)]
impl Drop for WritableSocket {
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}

impl tokio::io::AsyncWrite for TcpWrite {
    fn poll_write(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<io::Result<usize>> {
        match self.get_mut() {
            TcpWrite::Half(half) => {
                tokio::io::AsyncWrite::poll_write(std::pin::Pin::new(half), cx, buf)
            }
            #[cfg(unix)]
            TcpWrite::Writable(socket) => socket.poll_write(cx, buf),
        }
    }

    fn poll_flush(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<io::Result<()>> {
        match self.get_mut() {
            TcpWrite::Half(half) => tokio::io::AsyncWrite::poll_flush(std::pin::Pin::new(half), cx),
            // A write to the socket keeps nothing in the process to flush.
            #[cfg(unix)]
            TcpWrite::Writable(_) => std::task::Poll::Ready(Ok(())),
        }
    }

    fn poll_shutdown(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<io::Result<()>> {
        match self.get_mut() {
            TcpWrite::Half(half) => {
                tokio::io::AsyncWrite::poll_shutdown(std::pin::Pin::new(half), cx)
            }
            #[cfg(unix)]
            TcpWrite::Writable(socket) => std::task::Poll::Ready(socket.shutdown()),
        }
    }
}

/// The two halves of a connected TCP link. On unix each has a registration of its own, so a
/// received segment wakes the reactor of the reader alone, wherever the reader is taken; a socket
/// that cannot be duplicated, or whose duplicate cannot be registered, is split as tokio splits
/// it, its halves sharing one registration, as they do on every other platform.
fn split_tcp(stream: TcpStream) -> (TcpRead, TcpWrite) {
    #[cfg(unix)]
    if let Ok(writer) = WritableSocket::of(&stream) {
        return (
            TcpRead::of(TcpReadInner::Own(stream)),
            TcpWrite::Writable(writer),
        );
    }
    let (reader, writer) = stream.into_split();
    (
        TcpRead::of(TcpReadInner::Half(reader)),
        TcpWrite::Half(writer),
    )
}

impl tokio::io::AsyncRead for TcpRead {
    fn poll_read(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<io::Result<()>> {
        let this = self.get_mut();
        let polled = match &mut this.0 {
            TcpReadInner::Half(half) => std::pin::Pin::new(half).poll_read(cx, buf),
            #[cfg(unix)]
            TcpReadInner::Own(stream) => std::pin::Pin::new(stream).poll_read(cx, buf),
        };
        #[cfg(unix)]
        if polled.is_pending() {
            let budget = rx_busy_poll();
            if !budget.is_zero() && this.2.should_spin() {
                let read = this.poll_fd().and_then(|raw| busy_read(raw, buf, budget));
                this.2.spun(read.is_some());
                if let Some(read) = read {
                    return std::task::Poll::Ready(read);
                }
            }
        }
        polled
    }
}

/// How long a TCP read that would wait keeps reading the socket before it sleeps in the
/// reactor, in nanoseconds; zero (the default) is no busy-polling. One value for the process,
/// as the drive model it belongs to is.
static RX_BUSY_POLL_NS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Set the receive busy-poll budget of every TCP link read from now on (see [`TcpRead`]).
/// Zero turns it off.
pub fn set_rx_busy_poll(budget: std::time::Duration) {
    let ns = u64::try_from(budget.as_nanos()).unwrap_or(u64::MAX);
    RX_BUSY_POLL_NS.store(ns, std::sync::atomic::Ordering::Relaxed);
}

/// The receive busy-poll budget now in force.
pub fn rx_busy_poll() -> std::time::Duration {
    std::time::Duration::from_nanos(RX_BUSY_POLL_NS.load(std::sync::atomic::Ordering::Relaxed))
}

/// Read `raw` into `buf` until something arrives or `budget` has passed. `Some` is a finished
/// read (bytes, end of stream or an error), `None` is a budget spent with nothing to read:
/// the caller then waits on the reactor, which it registered with before this ran.
#[cfg(unix)]
fn busy_read<R>(
    raw: &R,
    buf: &mut tokio::io::ReadBuf<'_>,
    budget: std::time::Duration,
) -> Option<io::Result<()>>
where
    for<'a> &'a R: io::Read,
{
    // An empty buffer would read zero bytes, which a caller takes for the end of the stream.
    if buf.remaining() == 0 {
        return None;
    }
    let began = std::time::Instant::now();
    let mut tries = 0u32;
    loop {
        match io::Read::read(&mut &*raw, buf.initialize_unfilled()) {
            Ok(n) => {
                buf.advance(n);
                return Some(Ok(()));
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Some(Err(e)),
        }
        if began.elapsed() >= budget {
            return None;
        }
        // The first reads are the reply arriving; after them the core may be wanted by another
        // thread of this process (a writer, a pacer), which must not wait out the budget.
        tries = tries.saturating_add(1);
        if tries > 8 {
            std::thread::yield_now();
        } else {
            std::hint::spin_loop();
        }
    }
}

impl crate::link_ring_fd::RingReadable for TcpRead {
    #[cfg(all(
        feature = "runtime-tokio-uring",
        feature = "transport-link-tcp",
        target_os = "linux"
    ))]
    fn ring_fd(&self) -> Option<std::os::fd::RawFd> {
        use std::os::fd::AsRawFd;
        let fd = match &self.0 {
            TcpReadInner::Half(half) => half.as_ref().as_raw_fd(),
            TcpReadInner::Own(stream) => stream.as_raw_fd(),
        };
        (fd >= 0).then_some(fd)
    }
}

/// Dial an outbound TCP connection to a NUMERIC endpoint — the raw-dial
/// primitive the mode-agnostic `dial_locator(LinkKind::Tcp)` dispatcher (R311eu)
/// routes a parsed [`SocketAddr`] to. Returns the connected [`TcpStream`]
/// unwrapped so the caller can choose its consumption shape: the session-open
/// path splits it via [`wire_tcp_stream`], while [`crate::TcpDriver::connect`]
/// wraps it in a unified driver. Connect-timeout / retry tuning is the
/// caller's concern (compose a `tokio::time::timeout`); the kernel default
/// applies otherwise.
///
/// Numeric only by construction: the no_std locator parser
/// ([`wz_session_core::locator`]) resolves a locator to a [`SocketAddr`],
/// deferring DNS to the std layer. [`dial_tcp_host`] is the DNS-capable
/// sibling for a `host:port` STRING.
pub async fn dial_tcp(addr: SocketAddr, link_socket: &LinkSocket<'_>) -> io::Result<TcpStream> {
    // R311y236 — the `#iface=` connect helper lives in the ungated
    // [`crate::iface_bind`] module (NOT here) so `ws_pipeline` (which does NOT
    // pull `transport-link-tcp`) can also reach it without dragging in the whole
    // TCP stream pipeline.
    // R2355 — no `configure_tcp_stream` call here any more: the primitive tunes
    // the stream it returns, so tcp/ws/tls are tuned by the SAME step instead of
    // by three remembered ones (two of which were not taken).
    crate::iface_bind::connect_tcp_bound(addr, link_socket).await
}

/// Dial an outbound TCP connection to a `host:port` STRING — the DNS-capable
/// sibling of [`dial_tcp`]. This is the std-layer home of the DNS resolution
/// the no_std locator parser ([`wz_session_core::locator`]) deliberately
/// defers (a hostname is not a numeric [`SocketAddr`]): `TcpStream::connect`
/// takes `ToSocketAddrs`, so a DNS name is resolved by the std resolver and
/// every resolved address is tried in order until one connects. A purely
/// numeric string (`"127.0.0.1:7447"`, `"[::1]:7447"`) routes through the
/// same call without touching the resolver.
///
/// Used by the session-open dial seam ([`crate::session_open::dial_endpoint`])
/// for a scheme-less `--connect HOST:PORT` and a `tcp/HOST` with a DNS
/// hostname; the numeric [`dial_tcp`] handles a parsed `tcp/` locator.
pub async fn dial_tcp_host(host: &str, link_socket: &LinkSocket<'_>) -> io::Result<TcpStream> {
    // R311y236 — a device-bound named dial must resolve first, then connect each
    // candidate through a device-bound `TcpSocket` (the bind precedes connect);
    // `lookup_host` is the std resolver `TcpStream::connect` otherwise uses
    // internally, made explicit so each attempt can carry the bind. Tries in
    // resolved order until one connects.
    //
    // R2355 — the unbound arm walks the SAME resolved list through the SAME
    // primitive instead of handing the string to `TcpStream::connect`. That call
    // was the one remaining dial-side `TcpStream` producer outside
    // [`crate::iface_bind::connect_tcp_bound`], and it was reachable on the
    // DEFAULT path (`--connect HOST:PORT` with no `#iface=`) — so the tuning the
    // primitive now applies would have had a hole precisely where most dials go.
    // Behaviour is preserved: this is the resolver `TcpStream::connect` calls
    // internally, walked in the same order, which is the equivalence the
    // `Some(iface)` arm has relied on since R311y236.
    //
    // Open-debt 732 — the walk is [`first_reachable`], the same one every
    // other named scheme takes, and not a loop of its own. This arm was the one
    // named dial left outside it, and it is the one that matters most: a
    // candidate whose SYN is dropped (a filtered route, a full accept queue)
    // does not answer RST the way a dead port does, so `connect` waits out the
    // kernel's retransmit schedule — about two minutes on Linux — before the
    // reachable address behind it is tried.
    let addrs = only_unicast(lookup_host(host).await?.collect())?;
    dial_tcp_candidates(addrs, host, link_socket).await
}

/// The candidates of a `tcp` or `tls` name that a link can be made to: the unicast ones.
///
/// zenoh 1.10.2 drops the multicast addresses a `tcp` or `tls` name resolves to before it
/// dials, listens or binds, and a name left with none is an error
/// (`io/zenoh-link-commons/src/tcp.rs` @ `.filter(|x| !x.ip().is_multicast()))`, and
/// `io/zenoh-link-commons/src/tcp.rs` @ `errs.push(zerror!("No unicast addresses available").into());`).
/// The error is [`io::ErrorKind::AddrNotAvailable`], the kind [`resolve_locator_addrs`] gives a
/// name that resolves to nothing, and it carries upstream's words.
pub fn only_unicast(addrs: Vec<SocketAddr>) -> io::Result<Vec<SocketAddr>> {
    let unicast: Vec<SocketAddr> = addrs
        .into_iter()
        .filter(|addr| !addr.ip().is_multicast())
        .collect();
    if unicast.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::AddrNotAvailable,
            "No unicast addresses available",
        ));
    }
    Ok(unicast)
}

/// The walk half of [`dial_tcp_host`], split from the resolve so a test can
/// hand it a candidate list the resolver would not produce on demand.
async fn dial_tcp_candidates(
    addrs: Vec<SocketAddr>,
    host: &str,
    link_socket: &LinkSocket<'_>,
) -> io::Result<TcpStream> {
    first_reachable(addrs, &format!("tcp/{host}"), |addr| {
        crate::iface_bind::connect_tcp_bound(addr, link_socket)
    })
    .await
}

/// Bind a TCP listener on a NUMERIC endpoint — the accept-side "listen half"
/// symmetric to dial's numeric [`dial_tcp`] (which connects). Returns the
/// bound [`TcpListener`] so the caller observes `local_addr()` (the OS-chosen
/// port for a `:0` bind) BEFORE the blocking accept — which is what lets the
/// accept path be unit-tested race-free, the same way the dial loopback unit
/// learns its port. Quiet, like the dial primitives: logging is the caller's
/// concern (the Acceptor's "listening on" line; the Initiator's "connected
/// to"). Numeric only by construction, mirroring [`dial_tcp`]; [`bind_tcp_host`]
/// is the DNS-capable sibling. Built through the `bind_listener` SSOT
/// (`TcpSocket` + backlog 1024, zenoh parity).
pub async fn bind_tcp(addr: SocketAddr, link_socket: &LinkSocket<'_>) -> io::Result<TcpListener> {
    bind_listener(addr, link_socket)
}

/// Bind a TCP listener on a `host:port` STRING — the DNS-capable sibling of
/// [`bind_tcp`], symmetric to [`dial_tcp_host`]. A hostname resolves via the std
/// resolver ([`lookup_host`]) and each resolved address is tried in order until
/// one binds (the listen-side mirror of how `TcpStream::connect` walks a
/// `ToSocketAddrs` set); a numeric string resolves to itself. Each candidate
/// goes through the same `bind_listener` SSOT, so the backlog / `SO_REUSEADDR`
/// posture holds whichever address binds. (Listen-side hostnames are unusual,
/// but `TcpSocket::bind` takes a single `SocketAddr`, so the resolve loop the
/// numeric path skips is hand-rolled here.)
pub async fn bind_tcp_host(host: &str, link_socket: &LinkSocket<'_>) -> io::Result<TcpListener> {
    let mut last_err: Option<io::Error> = None;
    // R3976 — the unicast addresses only, as zenoh 1.10.2's `tcp` listener takes them
    // (see [`only_unicast`]).
    for addr in only_unicast(lookup_host(host).await?.collect())? {
        match bind_listener(addr, link_socket) {
            Ok(listener) => return Ok(listener),
            Err(e) => last_err = Some(e),
        }
    }
    Err(last_err.unwrap_or_else(|| {
        io::Error::new(
            io::ErrorKind::AddrNotAvailable,
            format!("bind_tcp_host: no addresses resolved for {host:?}"),
        )
    }))
}

/// Resolve a `host:port` locator address to the candidate [`SocketAddr`]s a
/// non-TCP dial / bind should try, in resolver order.
///
/// The name-resolution SSOT for every scheme whose backend primitive takes a
/// `SocketAddr` and therefore cannot resolve for itself (`tls`, `ws`, `quic`,
/// `quic-datagram`, and the accept side of `udp`). TCP does not route through
/// here: [`dial_tcp_host`] / [`bind_tcp_host`] hand the whole string to
/// `TcpStream::connect` / their own bind walk, which already resolve.
///
/// ## Divergence from zenoh, stated because it is deliberate
///
/// zenoh 1.10.1 resolved the same addresses with `lookup_host(..).next()` and used the
/// FIRST result only — `get_tls_addr` (`io/zenoh-links/zenoh-link-tls/src/utils.rs:590`),
/// `get_ws_addr` (`io/zenoh-links/zenoh-link-ws/src/lib.rs:79`), `get_quic_addr`
/// (`io/zenoh-link-commons/src/quic/utils.rs` @ `pub async fn get_quic_addr`;
/// 1.10.0 moved it out of `zenoh-links/`) are the same four lines
/// three times. wz returns EVERY resolved address so the caller can walk them,
/// matching what wz's own `tcp` path has always done ([`dial_tcp_host`] walks
/// the `ToSocketAddrs` set) and what `TcpStream::connect` does for free. That is
/// a superset: on a host whose name resolves to one address the two are
/// identical, and on a dual-stack name whose first record is unreachable zenoh
/// fails where wz succeeds. It can never make wz fail where zenoh succeeds,
/// which is the property that makes the divergence safe to keep.
///
/// R3976 — zenoh 1.10.2 closed the divergence for three of the four schemes. `tcp` and `tls`
/// now dial every resolved address in order, after dropping the multicast ones
/// (`io/zenoh-link-commons/src/tcp.rs` @ `pub async fn new_link_first_reachable(`, and
/// `io/zenoh-link-commons/src/tcp.rs` @ `pub async fn get_tcp_addrs(`), and `ws` hands the host
/// name to tokio-tungstenite (`io/zenoh-links/zenoh-link-ws/src/lib.rs` @
/// `// Keep the hostname: tokio-tungstenite resolves it and tries every address.`), which tries
/// every address itself. `quic` still takes the first result (`get_quic_addr`, above), so for it
/// the paragraph stands as written. The multicast addresses a `tcp` or `tls` name resolves to
/// are dropped here as upstream drops them ([`only_unicast`]), so a name left with none is
/// refused with upstream's `No unicast addresses available`.
///
/// ⚠ R2606 (open-debt 732) — THAT LAST SENTENCE IS TRUE ABOUT OUTCOMES AND WAS
/// FALSE ABOUT TIME, which is why the bound on [`first_reachable`] exists. On
/// exactly the dual-stack name this paragraph calls wz's win, zenoh fails in no
/// time at all while wz used to spend the unreachable candidate's FULL upper
/// protocol timeout before trying the address that was listening — thirty
/// seconds for quic, measured. The divergence traded a fast failure for a slow
/// success, and the sentence above credited only the success half. It is kept
/// rather than rewritten because the outcome claim still holds; what it was
/// missing is named here.
///
/// # Errors
///
/// The resolver's own error, or [`io::ErrorKind::AddrNotAvailable`] when the
/// name resolves to an EMPTY set — which `lookup_host` reports as `Ok` with no
/// items, and which every caller would otherwise turn into a silent "no
/// candidates, nothing tried" success-shaped loop exit.
pub async fn resolve_locator_addrs(host: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
    let addrs: Vec<SocketAddr> = lookup_host((host, port)).await?.collect();
    if addrs.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::AddrNotAvailable,
            format!("no addresses resolved for {host}:{port}"),
        ));
    }
    Ok(addrs)
}

/// R2606 (open-debt 732) — how long a NON-FINAL candidate may take before the
/// walk moves on.
///
/// The walk was written assuming a dial that cannot reach its peer fails
/// quickly. That holds for the TCP-backed schemes (`ws`, `tls`): a dead port
/// answers RST and `connect` returns at once. It is FALSE for the UDP-backed
/// ones (`udp`, `quic`, `quic-datagram`), where nothing answers and the dial
/// waits out the upper protocol's own timeout — for quic that is quinn's
/// default `max_idle_timeout`, which wz does not override, of THIRTY SECONDS
/// (`quinn-proto-0.11.14/src/config/transport.rs` @ `max_idle_timeout: Some(VarInt(30_000)),`).
///
/// MEASURED, and this is what the constant is derived from rather than chosen:
/// hosted run 34800714184 on `de9808c0` failed both quic certificate-expiry
/// witnesses with a mint-to-handshake gap of 30, 30, 30, 30 seconds and then
/// 60. Those witnesses bind `127.0.0.1` and dial `localhost`; on a runner whose
/// resolver answers `::1` first, the `::1` candidate burned a full idle timeout
/// before the walk reached the address that was listening. Four identical
/// values to the second are a fixed cost, not the scheduler stall an earlier
/// round diagnosed.
///
/// Three seconds is an order of magnitude below the 30 it is racing and orders
/// of magnitude above what a reachable peer needs on loopback or a LAN. ⚠ THE
/// RESIDUE, stated rather than hidden: a non-final candidate that genuinely
/// needs longer than this is treated as dead and the walk moves on. That is the
/// trade the walk exists to make — an address that will not answer inside the
/// bound is indistinguishable from one that never will.
///
/// ## Why this is a constant and not a configured value
///
/// The only configured timeout upstream applies to link creation is
/// `transport/unicast/open_timeout` (`DEFAULT_CONFIG.json5` @ `open_timeout: 10000,`),
/// and it bounds the WHOLE `new_link` walk plus the handshake on one clock
/// (`io/zenoh-transport/src/unicast/manager.rs` @
/// `tokio::time::timeout(self.config.unicast.open_timeout, async {`). A
/// whole-walk clock cannot serve as a per-candidate bound: the first candidate
/// that never answers would consume the entire budget and the reachable one
/// behind it would never be tried, which is the outcome this bound exists to
/// avoid. wz honours that key as upstream does, around the whole open
/// (`session_open::open_within`), and this bound runs INSIDE it: a non-final
/// candidate gives way after this long, and the walk and the handshake together
/// still end at the open's bound. What the constant IS tied to is the link-open
/// window wz carries, `SessionTimeouts::spec_defaults().link_open_ms`: a single
/// candidate may not be granted as long as the whole link is, and a unit test
/// below pins that, so the two cannot drift into a bound that bounds nothing.
pub const CANDIDATE_DIAL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3);

/// Try `dial` against each candidate address in turn and return the first
/// success — the walk half of [`resolve_locator_addrs`], factored out so every
/// named scheme (tcp included, through [`dial_tcp_host`]) walks identically
/// instead of hand-rolling the loop.
///
/// # Contract
///
/// - Candidates are tried in the order given, one at a time.
/// - Every candidate but the last is held to [`CANDIDATE_DIAL_TIMEOUT`]; one
///   that does not answer inside it is abandoned and the walk MOVES ON, so a
///   single family or route that never answers cannot hold the walk for the
///   upper protocol's own timeout. The last candidate is not bounded here (see
///   the body): the caller's own deadline governs it.
/// - Every failed or abandoned candidate is NAMED: in a warning when it is
///   given up, and in the error when the whole walk fails.
/// - A walk over ONE candidate returns that candidate's error unchanged: a name
///   resolving to a single unreachable address must report that address's
///   `ConnectionRefused`. A walk over several returns an error of the LAST
///   attempt's kind (the one a caller can act on) whose message lists every
///   candidate and what became of it, as upstream's own walk does
///   (`io/zenoh-link-commons/src/tcp.rs` @ `bail!("{:?}", errs)`, which
///   `io/zenoh-links/zenoh-link-tcp/src/unicast.rs` @
///   `"Can not create a new TCP link bound to {}: {}"` wraps).
///
/// `addrs` is never empty by [`resolve_locator_addrs`]'s contract; the
/// `AddrNotAvailable` fallback exists only so a hand-built empty vector cannot
/// silently return a success-shaped error-free `None`.
pub async fn first_reachable<T, F, Fut>(
    addrs: Vec<SocketAddr>,
    what: &str,
    mut dial: F,
) -> io::Result<T>
where
    F: FnMut(SocketAddr) -> Fut,
    Fut: std::future::Future<Output = io::Result<T>>,
{
    let mut failures: Vec<(SocketAddr, io::Error)> = Vec::new();
    // The LAST candidate is deliberately UNBOUNDED. There is nothing to move on
    // to, so bounding it would only swap one failure for another, and it is the
    // single-candidate case — the overwhelmingly common one, and the only shape
    // a machine whose resolver answers one address ever sees — that must behave
    // exactly as it did before this bound existed.
    let last = addrs.len().saturating_sub(1);
    for (i, addr) in addrs.into_iter().enumerate() {
        let attempt = dial(addr);
        let outcome = if i == last {
            attempt.await
        } else {
            match tokio::time::timeout(CANDIDATE_DIAL_TIMEOUT, attempt).await {
                Ok(result) => result,
                Err(_) => Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!("no answer within {}s", CANDIDATE_DIAL_TIMEOUT.as_secs()),
                )),
            }
        };
        match outcome {
            Ok(link) => return Ok(link),
            Err(e) => {
                if i != last {
                    log::warn!(
                        "{what}: candidate {addr} failed ({e}); trying the next resolved address"
                    );
                }
                failures.push((addr, e));
            }
        }
    }
    match failures.len() {
        0 => Err(io::Error::new(
            io::ErrorKind::AddrNotAvailable,
            format!("no addresses resolved for {what}"),
        )),
        1 => Err(failures.remove(0).1),
        n => {
            let kind = failures
                .last()
                .map_or(io::ErrorKind::Other, |(_, e)| e.kind());
            let listed = failures
                .iter()
                .map(|(addr, e)| format!("{addr}: {e}"))
                .collect::<Vec<_>>()
                .join("; ");
            Err(io::Error::new(
                kind,
                format!("{what}: all {n} candidates failed ({listed})"),
            ))
        }
    }
}

/// Listen backlog wz applies to every TCP listener — zenoh's `socket.listen(1024)`
/// (`io/zenoh-link-commons/src/tcp.rs` `new_listener`), vs tokio/mio's hard-coded
/// default of 128 (`mio` `TcpListener::bind`). The backlog is the kernel's queue
/// of completed-but-not-yet-`accept`ed connections; it bites a MULTI-peer
/// acceptor taking a burst of simultaneous dials before its accept loop drains
/// them. [`crate::accept_loop`] (R311qa) is exactly that loop — a burst of
/// concurrent dials queues here until its `accept_tcp_on` drains them — so the
/// deeper backlog is now a present need, not just zenoh construction parity. (The
/// one-shot [`accept_tcp`] single-peer path is unaffected by the depth.)
const LISTEN_BACKLOG: u32 = 1024;

/// Build a listening [`TcpListener`] through `TcpSocket` — the SSOT both
/// [`bind_tcp`] and [`bind_tcp_host`] route their resolved [`SocketAddr`]
/// through. Mirrors zenoh's `new_listener` (`io/zenoh-link-commons/src/tcp.rs`:
/// `TcpSocket` -> `set_reuseaddr(true)` -> `bind` -> `listen(1024)`). The reason
/// for `TcpSocket` over the simpler `TcpListener::bind` is the [`LISTEN_BACKLOG`]:
/// `TcpListener::bind` hard-codes mio's 128, and `TcpSocket::listen(n)` is
/// tokio's only custom-backlog path.
///
/// `set_reuseaddr(true)` is NOT the R311pz "de-risk" (that claim was false and
/// reverted — `TcpListener::bind` already sets `SO_REUSEADDR` on Unix, so it was
/// a no-op there). It is here to PRESERVE that Unix behavior now that the
/// listener is built through `TcpSocket`, which — unlike `TcpListener::bind` —
/// does NOT default the option on; omitting it would silently regress the
/// reuseaddr posture this crate has always had. (It also aligns the Windows
/// case, where mio deliberately skips it; wz does not target Windows, so that is
/// a side benefit, not the motive.)
fn bind_listener(addr: SocketAddr, link_socket: &LinkSocket<'_>) -> io::Result<TcpListener> {
    let socket = match addr {
        SocketAddr::V4(_) => TcpSocket::new_v4()?,
        SocketAddr::V6(_) => TcpSocket::new_v6()?,
    };
    socket.set_reuseaddr(true)?;
    #[cfg(windows)]
    if let SocketAddr::V6(v6) = addr {
        if v6.ip().is_unspecified() {
            accept_ipv4_on_v6_wildcard(&socket)?;
        }
    }
    // R311y236 — honour a listen-side `#iface=` bind (SO_BINDTODEVICE) before
    // bind, so a listener can be pinned to a NIC (the accept-side mirror of the
    // dial-side connect bind). Feature/platform-gated in `bind_socket_to_device`.
    // R2590 — the DSCP rides the same step, as in upstream's
    // `TcpSocketConfig::socket_with_config`, and accepted streams inherit it. A
    // listen-side `LinkSocket` never carries a `bind`. R2591 — the buffer sizes
    // too; accepted streams inherit the listener's, as upstream's do.
    link_socket.configure_stream(&socket, addr)?;
    socket.bind(addr)?;
    socket.listen(LISTEN_BACKLOG)
}

/// Let a listener bound to the IPv6 wildcard (`[::]`, the default listen address of a zenoh
/// peer) take IPv4 connections as well, as every other platform does by default.
///
/// Windows keeps `IPV6_V6ONLY` on for an IPv6 socket, so a `[::]` listener there refuses an IPv4
/// connection (measured: `10061`, after about two seconds of retransmitted SYNs, where a dual-stack
/// socket accepts in 15 ms), while the locators a node tells its peers are the IPv4 and IPv6
/// addresses of its interfaces. A peer that was told of this node over gossip dialled the IPv4 one
/// first and waited the two seconds out; its open, which waits for the dials its gossip made, ran
/// out `scouting/delay` (`scouting_delay_regression`: 538 ms against a bound of 400, where the
/// same test on upstream's own library passes). Upstream builds its listener the same way
/// (`io/zenoh-link-commons/src/tcp.rs` @ `new_listener`) and leaves the option on; this is one of
/// the places the family goes past it.
///
/// `windows-sys` is an optional dependency of this crate and `socket2` another, so the one call is
/// declared here, against the `ws2_32` the standard library has already linked.
#[cfg(windows)]
fn accept_ipv4_on_v6_wildcard(socket: &TcpSocket) -> io::Result<()> {
    use std::os::windows::io::AsRawSocket;

    const IPPROTO_IPV6: i32 = 41;
    const IPV6_V6ONLY: i32 = 27;
    #[link(name = "ws2_32")]
    extern "system" {
        fn setsockopt(s: usize, level: i32, optname: i32, optval: *const u8, optlen: i32) -> i32;
        fn WSAGetLastError() -> i32;
    }

    let only_v6: u32 = 0;
    // SAFETY: `socket` owns an open SOCKET for the whole call, `only_v6` is a live 4-byte value and
    // its length is passed with it; the call reads the bytes and keeps no pointer.
    let rc = unsafe {
        setsockopt(
            socket.as_raw_socket() as usize,
            IPPROTO_IPV6,
            IPV6_V6ONLY,
            (&only_v6 as *const u32).cast(),
            std::mem::size_of::<u32>() as i32,
        )
    };
    if rc == 0 {
        Ok(())
    } else {
        // SAFETY: reads the calling thread's last Winsock error; no arguments.
        Err(io::Error::from_raw_os_error(unsafe { WSAGetLastError() }))
    }
}

/// Accept ONE inbound connection from a *borrowed* [`TcpListener`], applying the
/// per-link TCP tuning (`configure_tcp_stream`) and returning the accepted
/// [`TcpStream`] + its peer address. Quiet (no log): the caller owns the
/// "listening on" / "accepted peer" lines (the demo tags `wz accept:`, the e2e
/// harness tags its binary name) — the accept-side reason the dial primitives
/// are also log-free.
///
/// Borrowing (not consuming) the listener is what lets a multi-peer acceptor
/// call this in a loop: the listener stays bound across accepts. This is the
/// accept-side primitive the [`crate::accept_loop`] router/peer foundation
/// composes (R311qa) — the same shape zenoh's `accept_task`
/// (`io/zenoh-links/zenoh-link-tcp/src/unicast.rs`) runs: a per-listener task
/// looping `accept()` and registering each new link. [`accept_tcp`] is the
/// one-shot wrapper for the single-peer session-open contract.
pub async fn accept_tcp_on(listener: &TcpListener) -> io::Result<(TcpStream, SocketAddr)> {
    let (stream, peer) = listener.accept().await?;
    configure_tcp_stream(&stream);
    Ok((stream, peer))
}

/// Accept ONE inbound connection, *consuming* the [`TcpListener`] — the
/// one-shot session-open contract (the accept-side mirror of the single
/// [`TcpStream`] [`dial_tcp`] returns). Delegates to [`accept_tcp_on`], the SSOT
/// for the accept + per-link tuning; the by-value signature is the one-shot
/// marker (a single peer, then the listener drops). A multi-peer router holds
/// the listener and loops [`accept_tcp_on`] instead ([`crate::accept_loop`]).
pub async fn accept_tcp(listener: TcpListener) -> io::Result<(TcpStream, SocketAddr)> {
    accept_tcp_on(&listener).await
}

// R2355 — the per-link TCP tuning MOVED to `iface_bind::configure_tcp_stream`,
// next to the `connect_tcp_bound` primitive it now runs inside. This module is
// gated on `transport-link-tcp` and `transport-link-ws` does NOT pull tcp, so a
// tuning function that lived HERE was one the ws dial (and, through the same
// primitive, the tls dial) could not take — which is exactly what had happened.
// The accept half still applies it explicitly, because an accepted stream comes
// from a listener rather than from the dial primitive; the name is imported into
// this module's scope so `accept_tcp_on` reads unchanged.
//
// A `//` comment and not a `///` one: a doc comment on a `use` of a `pub(crate)`
// item spends Layer C1bz doc-link budget on links rustdoc cannot resolve, and
// this is a note about a move rather than API documentation.
use crate::iface_bind::configure_tcp_stream;

/// Split a connected [`TcpStream`] into the cooperating drivers the session
/// FSM consumes: an inbound [`TcpReadDriver`] (`&mut LinkDriver` for the poll
/// loop), an outbound `Arc<`[`StreamWriteDriver`]`>` (`BoxedLinkDriver` for
/// `send_blocking`), and the [`writer_task`]
/// join handle.
///
/// The `Arc` lets the FSM's `SessionLinkActions` keep the outbound side alive
/// while the writer task drains the channel; the handle is awaited during
/// teardown so a tail frame the FSM enqueued during its final transition still
/// reaches the peer before the socket closes.
pub fn wire_tcp_stream(stream: TcpStream) -> (TcpReadDriver, Arc<StreamWriteDriver>, WriterHandle) {
    // Universal framing: a fresh always-false lowlatency flag (the u16 batch
    // prefix). The lowlatency open helpers instead use the _with_lowlatency
    // variant to share a flag they flip at Established. No session parameters
    // reach this form, so the link takes upstream's default `transport/link/rx`;
    // its MTU rule is the session's.
    wire_tcp_stream_with_lowlatency(
        stream,
        Arc::new(AtomicBool::new(false)),
        LinkRxConf::default(),
    )
}

/// transport-lowlatency — [`wire_tcp_stream`] sharing the link's lowlatency-wire
/// flag with BOTH the read ([`StreamReadDriver`]) and write ([`writer_task`])
/// framing, so both switch to the 4-byte LE u32 prefix once the open helper flips
/// it at Established. The flag stays false through the handshake and for every
/// universal link, so those wires are byte-identical to before.
///
/// `link_rx` is the session's `transport/link/rx` section: `buffer_size` is the
/// read storage the link pools. The link names the connection it was made over
/// (`BoxedLinkDriver::tcp_connection`), and the session over it bounds its batch
/// by the MTU its own rule gives that connection
/// ([`TcpLinkMtu`](wz_session_core::session_init_params::TcpLinkMtu)).
pub fn wire_tcp_stream_with_lowlatency(
    stream: TcpStream,
    lowlatency: Arc<AtomicBool>,
    link_rx: LinkRxConf,
) -> (TcpReadDriver, Arc<StreamWriteDriver>, WriterHandle) {
    // Read off the socket before the split, as upstream sizes the link when it is made.
    let connection = tcp_connection_of(&stream);
    // R311y453 — the §5.16 subject is resolved BEFORE the split, while the
    // stream still owns its socket and can report its local address.
    let subject = ip_link_subject(LinkKind::Tcp, stream.local_addr().ok());
    // R311y473 — the adminspace `{src,dst}` pair, resolved in the same
    // before-the-split window and for the same reason: after `into_split` neither
    // half is the socket any more.
    let endpoints = ip_link_ends(
        LinkKind::Tcp,
        stream.local_addr().ok(),
        stream.peer_addr().ok(),
    );
    // A way for a sender to write a lone message of its own without waking the writer: a
    // duplicate of the socket, taken before the split while the stream still has its socket.
    #[cfg(unix)]
    let inline_write = crate::stream_link::inline_write_of(&stream);
    let (reader, writer) = split_tcp(stream);
    // What the reader takes off the wire, which tells a sender's own write a turn of a
    // conversation from a stream (`crate::writer_queue::LinkHearing`).
    let hearing = crate::writer_queue::LinkHearing::default();
    let inbound = StreamReadDriver::new(reader, lowlatency.clone(), link_rx.buffer_size)
        .hearing(hearing.clone());
    let (tx, rx) = crate::stream_link::stream_outbound_channel();
    tx.set_hearing(hearing);
    #[cfg(unix)]
    if let Some(sink) = inline_write {
        tx.set_inline_write(sink);
    }
    let writer_handle = WriterHandle::spawn(rx, |queue| writer_task(writer, queue));
    let outbound = Arc::new(
        StreamWriteDriver::new(tx, lowlatency, subject, endpoints)
            .settling_rx(inbound.rx_settler())
            .over_tcp(connection),
    );
    (inbound, outbound, writer_handle)
}

/// The TCP connection `stream` is, as a session's MTU rule reads it: the family
/// of its local address, and its socket's MSS read where zenoh reads it, on unix.
pub(crate) fn tcp_connection_of(stream: &TcpStream) -> TcpConnection {
    let v6 = stream.local_addr().is_ok_and(|local| local.is_ipv6());
    #[cfg(unix)]
    let mss = match socket2::SockRef::from(stream).tcp_mss() {
        Ok(mss) => TcpMss::Read(mss),
        Err(_) => TcpMss::Failed,
    };
    #[cfg(not(unix))]
    let mss = TcpMss::Unread;
    TcpConnection { v6, mss }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A connected TCP pair of std streams: the client end, blocking, and the accepted end,
    /// non-blocking as a stream registered with a reactor must be.
    #[cfg(unix)]
    fn tcp_pair() -> (std::net::TcpStream, std::net::TcpStream) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let client =
            std::net::TcpStream::connect(listener.local_addr().expect("addr")).expect("connect");
        let (accepted, _) = listener.accept().expect("accept");
        accepted.set_nonblocking(true).expect("non-blocking");
        (client, accepted)
    }

    #[cfg(unix)]
    fn current_thread_runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime")
    }

    /// The write half asks its reactor for writability and nothing else. An arriving segment is
    /// an event of readability, so a registration that asked for it too would wake the reactor
    /// the link was made on for every segment, wherever the reader is read. Red on `split_tcp`
    /// falling back to tokio's split, or on `WritableSocket::of` asking for readability.
    #[cfg(unix)]
    #[test]
    fn the_write_half_of_a_tcp_link_is_registered_for_writability_alone() {
        let made_on = current_thread_runtime();
        let (_client, accepted) = tcp_pair();
        let _made_here = made_on.enter();
        let (reader, writer) = split_tcp(TcpStream::from_std(accepted).expect("register"));
        assert!(
            matches!(reader.0, TcpReadInner::Own(_)),
            "the read half owns the stream and its registration"
        );
        let TcpWrite::Writable(writer) = &writer else {
            panic!("the write half fell back to tokio's split, sharing the reader's registration");
        };
        assert_eq!(writer.1, tokio::io::Interest::WRITABLE);
    }

    /// A rebound reader waits on its own reactor and on no other: the runtime the link was made
    /// on is shut down after the rebind and before a byte is sent, and the reader still takes
    /// every byte. A read left registered there would end in tokio's error of a reactor gone.
    /// The writer, registered on a runtime that lives on, still writes and still ends the
    /// stream: the registration that asks for writability alone is a working write half. Red on
    /// `rebind_to_current_runtime` keeping the old registration, or on `split_tcp` falling back
    /// to halves that share the registration of the runtime shut down.
    #[cfg(unix)]
    #[test]
    fn a_rebound_reader_reads_on_after_the_runtime_that_made_the_link_is_gone() {
        use std::io::{Read as _, Write as _};
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

        const BYTES: usize = 40;
        let made_on = current_thread_runtime();
        let writes_on = current_thread_runtime();
        let (mut client, accepted) = tcp_pair();
        let stream = {
            let _made_here = made_on.enter();
            TcpStream::from_std(accepted).expect("register")
        };
        let (reader, mut writer) = {
            let _writes_here = writes_on.enter();
            split_tcp(stream)
        };
        let (rebound, is_rebound) = std::sync::mpsc::channel();
        let reading = std::thread::spawn(move || {
            current_thread_runtime().block_on(async move {
                let mut reader = reader;
                reader.rebind_to_current_runtime().expect("rebind");
                rebound.send(()).expect("rebound");
                let mut byte = [0u8; 1];
                for _ in 0..BYTES {
                    reader.read_exact(&mut byte).await.expect("a byte");
                }
            });
        });
        is_rebound.recv().expect("the reader was rebound");
        drop(made_on);
        for _ in 0..BYTES {
            client.write_all(&[7]).expect("send");
        }
        reading
            .join()
            .expect("the reader took every byte on its own reactor");

        writes_on.block_on(async {
            writer.write_all(b"ok").await.expect("write");
            writer.shutdown().await.expect("shutdown");
        });
        let mut back = Vec::new();
        client.read_to_end(&mut back).expect("read to the end");
        assert_eq!(back, b"ok");
    }

    /// A non-blocking connected pair: the reader (as `busy_read` is handed it) and the writer.
    /// A socket pair of the OS, not a TCP connection: the read is the same `read(2)` on a
    /// stream socket, and no port number is picked, held or released.
    #[cfg(unix)]
    fn loopback_pair() -> (
        std::os::unix::net::UnixStream,
        std::os::unix::net::UnixStream,
    ) {
        let (reader, writer) = std::os::unix::net::UnixStream::pair().expect("socket pair");
        reader.set_nonblocking(true).expect("non-blocking");
        (reader, writer)
    }

    /// A link in a round trip spins on every wait; a link that only listens backs off
    /// geometrically to one spin in a thousand and twenty-four; and the first spin that finds
    /// something starts the whole count over.
    #[cfg(unix)]
    #[test]
    fn the_spin_gate_backs_off_on_misses_and_resets_on_a_find() {
        let mut gate = SpinGate::default();
        // A round trip: every spin finds the reply, every wait spins.
        for _ in 0..1000 {
            assert!(gate.should_spin());
            gate.spun(true);
        }
        // A listener: the waits that spin are 1, 3, 7, ... apart, doubling each time.
        let mut waits_between = Vec::new();
        let mut since = 0u32;
        let mut spins = 0;
        while spins < 6 {
            if gate.should_spin() {
                gate.spun(false);
                waits_between.push(since);
                since = 0;
                spins += 1;
            } else {
                since += 1;
            }
        }
        assert_eq!(waits_between, [0, 1, 3, 7, 15, 31]);
        // The backoff is capped: after many misses a spin is still due every 1024th wait.
        for _ in 0..200 {
            while !gate.should_spin() {}
            gate.spun(false);
        }
        let mut skipped = 0u32;
        while !gate.should_spin() {
            skipped += 1;
        }
        assert_eq!(skipped, 1023);
        // One find ends the backoff at once.
        gate.spun(true);
        assert!(gate.should_spin(), "after a find the next wait spins");
    }

    /// The busy read takes what is in the socket when it reads, and only that: bytes written
    /// before the read are taken whole, and bytes written after it returned are left in the
    /// socket for the next read. Nothing written and the budget spent is `None`, an end of
    /// stream is a finished read of nothing, and an empty buffer is not read at all.
    ///
    /// Each leg is ordered by the test itself, not by a clock: the budget is never what ends
    /// a read that finds bytes, and the leg with nothing to read is given a spent budget.
    /// Red on a read that keeps reading past the first bytes, that answers `Some` with
    /// nothing read, or that reads into an empty buffer.
    #[cfg(unix)]
    #[test]
    fn busy_read_takes_what_arrives_inside_its_budget_and_nothing_else() {
        use std::io::Write;
        let budget = std::time::Duration::from_secs(5);
        let (reader, mut writer) = loopback_pair();

        // Nothing written and a spent budget: `None`, and nothing in the buffer.
        let mut storage = [0u8; 16];
        let mut buf = tokio::io::ReadBuf::new(&mut storage);
        assert!(busy_read(&reader, &mut buf, std::time::Duration::ZERO).is_none());
        assert!(buf.filled().is_empty());

        // Written before the read starts: the read takes exactly that.
        writer.write_all(b"ab").expect("write");
        let read = busy_read(&reader, &mut buf, budget).expect("the written bytes are read");
        assert!(read.is_ok());
        assert_eq!(buf.filled(), b"ab");

        // Written only after the read returned: left in the socket, and the next read's.
        writer.write_all(b"cd").expect("write");
        let mut later = [0u8; 16];
        let mut next = tokio::io::ReadBuf::new(&mut later);
        let read = busy_read(&reader, &mut next, budget).expect("the later bytes wait for a read");
        assert!(read.is_ok());
        assert_eq!(next.filled(), b"cd");

        // An empty buffer reads nothing and does not claim an end of stream.
        let mut none: [u8; 0] = [];
        let mut empty = tokio::io::ReadBuf::new(&mut none);
        assert!(busy_read(&reader, &mut empty, budget).is_none());

        // A closed peer is a finished read that added nothing.
        drop(writer);
        let mut storage = [0u8; 16];
        let mut buf = tokio::io::ReadBuf::new(&mut storage);
        let read = busy_read(&reader, &mut buf, budget).expect("the close is a finished read");
        assert!(read.is_ok());
        assert!(buf.filled().is_empty(), "an end of stream adds no bytes");
    }

    /// The budget is process-wide, zero by default, and what was set is what is read back.
    #[test]
    fn the_rx_busy_poll_budget_reads_back_what_was_set() {
        let before = rx_busy_poll();
        set_rx_busy_poll(std::time::Duration::from_micros(37));
        assert_eq!(rx_busy_poll(), std::time::Duration::from_micros(37));
        set_rx_busy_poll(before);
        assert_eq!(rx_busy_poll(), before);
    }

    /// `dial_tcp` surfaces a connect error rather than panicking when the
    /// target refuses.
    ///
    /// R2778 (open-debt item 806) — the target is HELD refusing. It used to be
    /// a port bound and dropped, and a freed number is one any concurrent test
    /// in this binary can bind next, at which point this dial succeeds.
    ///
    /// Linux only, and bounded. A held port refuses by RST on Linux: a socket that is
    /// bound and not listening is not a destination, and the stack answers a SYN
    /// to it as it answers a SYN to a closed port. The BSD stack macOS is built on
    /// drops the SYN of a bound socket in the closed state without answering, so the
    /// same dial waits out the kernel's connect timeout (75 s on macOS) before it
    /// errors: the hosted macOS leg of run 37915005371 stood in this test over 60 s and
    /// then passed. The refusal this arm needs is therefore a Linux property, and the
    /// error this test is about is held on every host by
    /// [`dial_tcp_to_an_unusable_port_surfaces_an_error_at_once`]. The dial is bounded
    /// either way, because `dial_tcp` leaves the bound to its caller by design (its own
    /// doc), and a test that waits on the kernel's schedule is a test with no bound.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn dial_tcp_surfaces_connect_error() {
        let dead = wz_runtime_tokio_test_support::refusing_port();
        let dialled = tokio::time::timeout(
            std::time::Duration::from_secs(20),
            dial_tcp(dead.addr(), &LinkSocket::NONE),
        )
        .await
        .expect("a dial to a held, non-listening port is refused within the bound");
        assert!(dialled.is_err(), "dial to closed port errors");
    }

    /// A `tcp` or `tls` name keeps the unicast addresses it resolves to and drops the
    /// multicast ones, in the order given, as zenoh 1.10.2 does; a name left with none is
    /// `AddrNotAvailable` carrying upstream's words, not an empty walk.
    #[test]
    fn only_unicast_drops_the_multicast_addresses_and_refuses_an_empty_remainder() {
        let unicast_v4: SocketAddr = "127.0.0.1:7447".parse().expect("unicast v4");
        let unicast_v6: SocketAddr = "[::1]:7447".parse().expect("unicast v6");
        let multicast_v4: SocketAddr = "224.0.0.1:7447".parse().expect("multicast v4");
        let multicast_v6: SocketAddr = "[ff02::1]:7447".parse().expect("multicast v6");

        let kept = only_unicast(vec![multicast_v4, unicast_v6, multicast_v6, unicast_v4])
            .expect("a name with unicast addresses keeps them");
        assert_eq!(
            kept,
            vec![unicast_v6, unicast_v4],
            "order is the resolver's"
        );

        for none_left in [vec![], vec![multicast_v4, multicast_v6]] {
            let refused = only_unicast(none_left).expect_err("nothing to dial");
            assert_eq!(refused.kind(), io::ErrorKind::AddrNotAvailable);
            assert!(
                refused
                    .to_string()
                    .contains("No unicast addresses available"),
                "{refused}"
            );
        }
    }

    /// The named `tcp` dial refuses a name that resolves to multicast alone before it opens
    /// a socket: the error comes back at once and is the unicast one, not a connect error.
    #[tokio::test]
    async fn dial_tcp_host_refuses_a_multicast_only_name() {
        let refused = tokio::time::timeout(
            std::time::Duration::from_secs(20),
            dial_tcp_host("224.0.0.1:7447", &LinkSocket::NONE),
        )
        .await
        .expect("nothing is dialled, so nothing waits");
        let err = refused.expect_err("a multicast address is not dialled");
        assert_eq!(err.kind(), io::ErrorKind::AddrNotAvailable);
        assert!(
            err.to_string().contains("No unicast addresses available"),
            "{err}"
        );
    }

    /// `dial_tcp` surfaces a connect error, at once and on every host, for a destination
    /// the kernel validates before it sends anything: port 0 is not a destination (Linux
    /// answers `ECONNREFUSED`, the BSDs `EADDRNOTAVAIL`), so no network behaviour, no
    /// held socket and no timeout enters into it. What it asserts is the half of
    /// [`dial_tcp_surfaces_connect_error`] that is wz's: a connect failure comes back as
    /// an `Err` and not a panic or a hang.
    #[tokio::test]
    async fn dial_tcp_to_an_unusable_port_surfaces_an_error_at_once() {
        let unusable: SocketAddr = "127.0.0.1:0".parse().expect("loopback, port 0");
        let dialled = tokio::time::timeout(
            std::time::Duration::from_secs(20),
            dial_tcp(unusable, &LinkSocket::NONE),
        )
        .await
        .expect("the kernel refuses port 0 without sending a SYN");
        assert!(dialled.is_err(), "a dial to port 0 errors");
    }

    /// `bind_tcp` + `accept_tcp` complete a loopback connection race-free: the
    /// test learns the OS-chosen port from the bound listener BEFORE the client
    /// connects, the accept-side mirror of session_open's dial loopback unit.
    /// Splitting bind from accept is what exposes `local_addr` and removes the
    /// port race the prior one-shot `accept_tcp(listen)` form could not avoid.
    #[tokio::test]
    async fn bind_tcp_then_accept_tcp_round_trip() {
        let listener = bind_tcp(
            "127.0.0.1:0".parse().expect("loopback addr"),
            &LinkSocket::NONE,
        )
        .await
        .expect("bind loopback");
        let addr = listener.local_addr().expect("local addr");
        let client = tokio::spawn(async move { TcpStream::connect(addr).await });
        let (server, peer) = accept_tcp(listener).await.expect("accept one peer");
        client.await.expect("client task").expect("client connect");
        assert_eq!(peer.ip(), addr.ip(), "accepted peer is the loopback client");
        assert!(server.peer_addr().is_ok(), "server stream is connected");
    }

    /// A wired TCP link names the connection it was made over, read off its own socket the way
    /// zenoh's rule reads it (each end its own), and leaves its batch to the session: its send and
    /// receive bounds are the widest batch, and the session over it advertises what its rule gives
    /// the connection, under zenoh's rule a multiple of half the MSS, under zenoh-pico's the widest
    /// batch. The same oracle as the session's own test over a link of no runtime
    /// (`a_tcp_link_bounds_the_advertised_batch_by_the_sessions_rule`). Turned red by the link
    /// answering no connection, or by a link that bounds its batch by a rule of its own.
    #[cfg(feature = "transport-unicast")]
    #[tokio::test]
    async fn a_wired_tcp_link_names_its_connection_and_its_session_bounds_the_batch() {
        use wz_session_core::link::{BoxedLinkDriver, DEFAULT_LINK_MTU};
        use wz_session_core::session_init_params::{TcpConnection, TcpLinkMtu};

        async fn pair() -> (TcpStream, TcpStream) {
            let listener = bind_tcp(
                "127.0.0.1:0".parse().expect("loopback addr"),
                &LinkSocket::NONE,
            )
            .await
            .expect("bind loopback");
            let addr = listener.local_addr().expect("local addr");
            let client = tokio::spawn(async move { TcpStream::connect(addr).await });
            let (server, _) = accept_tcp(listener).await.expect("accept one peer");
            let client = client.await.expect("client task").expect("client connect");
            (client, server)
        }
        fn read_off(stream: &TcpStream) -> TcpConnection {
            #[cfg(unix)]
            let mss = TcpMss::Read(
                socket2::SockRef::from(stream)
                    .tcp_mss()
                    .expect("a connected socket reads its MSS"),
            );
            // zenoh reads no MSS off a socket here, so the stream tells the rule nothing.
            #[cfg(not(unix))]
            let mss = {
                let _ = stream;
                TcpMss::Unread
            };
            TcpConnection { v6: false, mss }
        }

        for end in ["dialling", "accepting"] {
            let (client, server) = pair().await;
            let stream = if end == "dialling" { client } else { server };
            let connection = read_off(&stream);
            let (_inbound, outbound, _writer) = wire_tcp_stream(stream);
            assert_eq!(outbound.tcp_connection(), Some(connection), "{end} end");
            assert_eq!(
                outbound.link_mtu(),
                DEFAULT_LINK_MTU,
                "the send bound, {end} end"
            );
            assert_eq!(
                outbound.link_rx_capacity(),
                DEFAULT_LINK_MTU,
                "the receive bound, {end} end"
            );
            for rule in [TcpLinkMtu::HalfMssMultiple, TcpLinkMtu::Widest] {
                let mut params = wz_runtime_tokio_test_support::fixture_session_init_params();
                params.batch_size = u16::MAX;
                params.link_rx.tcp_mtu = rule;
                let link: Arc<dyn BoxedLinkDriver + Send + Sync> = outbound.clone();
                let actions = crate::session_glue::new_session_actions(
                    link,
                    params,
                    crate::runtime_impl::TokioTime::new(),
                )
                .expect("the heap has room");
                assert_eq!(
                    usize::from(actions.own_batch_advertisement()),
                    rule.mtu(connection.v6, connection.mss),
                    "{rule:?}, {end} end"
                );
            }
        }
    }

    /// `dial_tcp` + `accept_tcp` set `TCP_NODELAY` on both ends (zenoh per-link
    /// parity, `configure_tcp_stream`). NON-vacuous: tokio's `TcpStream`
    /// defaults to nodelay=OFF, so reading `nodelay()` back distinguishes
    /// set-from-unset — the R311pz lesson (its `SO_REUSEADDR` pin was vacuous
    /// because tokio already set that on Unix; nodelay is genuinely wz-set).
    /// `SO_LINGER` is intentionally NOT set (tokio deprecates it; see
    /// `configure_tcp_stream`), so there is nothing to assert for it.
    #[tokio::test]
    async fn dialed_and_accepted_streams_have_nodelay() {
        let listener = bind_tcp(
            "127.0.0.1:0".parse().expect("loopback addr"),
            &LinkSocket::NONE,
        )
        .await
        .expect("bind loopback");
        let addr = listener.local_addr().expect("local addr");
        let client = tokio::spawn(async move { dial_tcp(addr, &LinkSocket::NONE).await });
        let (server, _peer) = accept_tcp(listener).await.expect("accept one peer");
        let client_stream = client.await.expect("client task").expect("client dial");
        assert!(
            client_stream.nodelay().expect("read nodelay (dial side)"),
            "dial_tcp must set TCP_NODELAY (tokio default is off)"
        );
        assert!(
            server.nodelay().expect("read nodelay (accept side)"),
            "accept_tcp must set TCP_NODELAY (tokio default is off)"
        );
    }

    /// `tcp-keepalive` at each of its values, on the three sockets a `tcp/` link opens: `on` keeps
    /// the dialled stream, the listener and the stream it accepts alive, as zenoh-pico sets
    /// `SO_KEEPALIVE` on the three, and `os-default` leaves them as the kernel opens a socket,
    /// which keeps none alive. Options built without a value keep the build's. Turned red by a
    /// `configure_stream` that sets nothing, or one that sets the option at `os-default`.
    #[tokio::test]
    async fn dialed_and_accepted_streams_keep_alive_as_the_value_they_were_given() {
        use wz_session_core::policy::TcpKeepalive;
        use wz_session_core::policy_binding::PolicyValue;
        let keeps = |std: std::net::TcpStream| {
            socket2::Socket::from(std)
                .keepalive()
                .expect("read SO_KEEPALIVE")
        };
        let built = bind_tcp(
            "127.0.0.1:0".parse().expect("loopback addr"),
            &LinkSocket::NONE,
        )
        .await
        .expect("bind loopback");
        let listening = socket2::Socket::from(built.into_std().expect("into_std"));
        assert_eq!(
            listening.keepalive().expect("read SO_KEEPALIVE"),
            TcpKeepalive::DEFAULT == TcpKeepalive::On,
            "the build's value"
        );
        for (keepalive, on) in [(TcpKeepalive::On, true), (TcpKeepalive::OsDefault, false)] {
            let options = LinkSocket::NONE.keeping_alive(keepalive);
            let listener = bind_tcp("127.0.0.1:0".parse().expect("loopback addr"), &options)
                .await
                .expect("bind loopback");
            let addr = listener.local_addr().expect("local addr");
            let client = tokio::spawn(async move {
                dial_tcp(addr, &LinkSocket::NONE.keeping_alive(keepalive)).await
            });
            let (server, _peer) = accept_tcp_on(&listener).await.expect("accept one peer");
            let client_stream = client.await.expect("client task").expect("client dial");
            let listening = socket2::Socket::from(listener.into_std().expect("into_std"));
            assert_eq!(
                listening.keepalive().expect("read"),
                on,
                "{keepalive:?}: listener"
            );
            let dialled = keeps(client_stream.into_std().expect("into_std"));
            assert_eq!(dialled, on, "{keepalive:?}: dialled");
            assert_eq!(
                keeps(server.into_std().expect("into_std")),
                on,
                "{keepalive:?}: accepted"
            );
        }
    }

    /// `bind_tcp` sets `SO_REUSEADDR` on its listener. NON-vacuous HERE (unlike
    /// R311pz's reverted vacuous version): the listener is now built through
    /// `TcpSocket` for the custom [`LISTEN_BACKLOG`], and `TcpSocket` does NOT
    /// default `SO_REUSEADDR` on — so removing the explicit `set_reuseaddr(true)`
    /// from `bind_listener` (the realistic regression this TcpSocket switch
    /// introduces) flips this read to false. The backlog (1024) itself is not
    /// getsockopt-readable, so it carries no unit guard — only the explicit
    /// construction + code review.
    #[tokio::test]
    async fn bind_tcp_listener_sets_so_reuseaddr() {
        let listener = bind_tcp(
            "127.0.0.1:0".parse().expect("loopback addr"),
            &LinkSocket::NONE,
        )
        .await
        .expect("bind loopback");
        let std_listener = listener.into_std().expect("into_std");
        let sock = socket2::Socket::from(std_listener);
        assert!(
            sock.reuse_address().expect("read SO_REUSEADDR"),
            "bind_listener must explicitly set SO_REUSEADDR (TcpSocket does not default it on)"
        );
    }

    /// R311y236 — `connect_tcp_bound` with `Some(iface)` builds a `TcpSocket` and
    /// connects (the SO_BINDTODEVICE bind precedes connect). Gated on
    /// `not(locator-iface)` so the bind is the warn-NOOP stub (no `socket2`, no
    /// root-only syscall): this proves the device-bound socket-build + connect
    /// wiring connects, WITHOUT the root-gated real bind (which zenoh likewise
    /// does not unit-test). Under `locator-iface` on Linux the same call attempts
    /// the real `SO_BINDTODEVICE` (needs CAP_NET_RAW), so that path is covered by
    /// compilation + the wz-session-core parse tests, not a CI unit test.
    /// (R2590: there is one socket-building path now, device or not.)
    #[cfg(not(feature = "locator-iface"))]
    #[tokio::test]
    async fn connect_tcp_bound_some_iface_connects_via_noop_stub() {
        let listener = bind_tcp(
            "127.0.0.1:0".parse().expect("loopback addr"),
            &LinkSocket::NONE,
        )
        .await
        .expect("bind loopback");
        let addr = listener.local_addr().expect("local addr");
        let options = wz_session_core::locator::LinkSocketOptions {
            iface: Some("lo".to_string()),
            ..wz_session_core::locator::LinkSocketOptions::NONE
        };
        let client = tokio::spawn(async move {
            let link_socket = LinkSocket::resolve(
                &options,
                &wz_session_core::locator::LinkSocketOptions::NONE,
                wz_session_core::locator::Proto::Tcp,
                crate::link_socket::LinkSide::Dial,
            )
            .await?;
            crate::iface_bind::connect_tcp_bound(addr, &link_socket).await
        });
        let (_server, peer) = accept_tcp(listener).await.expect("accept one peer");
        let stream = client
            .await
            .expect("client task")
            .expect("Some(iface) arm connects on the noop stub");
        assert_eq!(
            peer.ip(),
            addr.ip(),
            "the Some(iface) arm reaches the loopback listener"
        );
        assert!(
            stream.peer_addr().is_ok(),
            "the device-bound-arm stream is connected"
        );
    }

    /// R2606 (open-debt 732) — a NON-FINAL candidate that never answers costs
    /// the walk [`CANDIDATE_DIAL_TIMEOUT`] and not the upper protocol's own
    /// timeout.
    ///
    /// This is the shape that redded hosted CI for four rounds: a witness
    /// binding `127.0.0.1` and dialing `localhost`, on a runner whose resolver
    /// answers `::1` first. The unreachable candidate held the walk for quinn's
    /// full 30-second default while the certificate under test expired.
    ///
    /// Virtual time (`start_paused`), so the bound is asserted rather than
    /// waited out: tokio advances the clock when every task is idle, which is
    /// exactly the state a candidate that never answers leaves it in.
    ///
    /// The walk is raced against an outer clock ten times the bound, so a walk
    /// that lost its bound FAILS here instead of waiting for a future that
    /// never resolves, and the virtual time it took is asserted too: reaching
    /// the second candidate is not enough if it took the long way round.
    #[tokio::test(start_paused = true)]
    async fn an_unreachable_candidate_does_not_hold_the_walk() {
        let first = "127.0.0.1:1".parse().expect("addr");
        let second = "127.0.0.1:2".parse().expect("addr");
        let started = tokio::time::Instant::now();
        let walk = first_reachable(vec![first, second], "probe", |addr| async move {
            if addr == first {
                // Never answers — a UDP-backed dial to an address nothing is
                // bound to, which returns no RST and simply waits.
                std::future::pending::<io::Result<SocketAddr>>().await
            } else {
                Ok(addr)
            }
        });
        let reached = tokio::time::timeout(CANDIDATE_DIAL_TIMEOUT * 10, walk)
            .await
            .expect("the walk must not outlast ten bounds")
            .expect("the walk moves past the candidate that never answers");
        assert_eq!(
            reached, second,
            "the walk must reach the second candidate, not hang on the first"
        );
        let spent = started.elapsed();
        assert!(
            spent >= CANDIDATE_DIAL_TIMEOUT && spent < CANDIDATE_DIAL_TIMEOUT * 2,
            "the silent candidate costs the per-candidate bound and no more, spent {spent:?}"
        );
    }

    /// Open-debt 732 — when the whole walk fails, the error NAMES the candidate
    /// that never answered and the one that refused, and keeps the kind of the
    /// LAST attempt so a caller can still act on it.
    ///
    /// The timed-out candidate used to be named only in the error built for it,
    /// and that error was always overwritten by the next candidate's outcome:
    /// the one place an operator could read which address had gone silent was
    /// unreachable.
    #[tokio::test(start_paused = true)]
    async fn a_failed_walk_names_every_candidate() {
        let silent: SocketAddr = "192.0.2.1:7447".parse().expect("addr");
        let refusing: SocketAddr = "127.0.0.1:7447".parse().expect("addr");
        let walk = first_reachable(
            vec![silent, refusing],
            "tcp/probe:7447",
            |addr| async move {
                if addr == silent {
                    std::future::pending::<io::Result<()>>().await
                } else {
                    Err(io::Error::from(io::ErrorKind::ConnectionRefused))
                }
            },
        );
        // Raced against an outer clock so a walk without its bound fails here
        // and does not wait on a future that never resolves.
        let err = tokio::time::timeout(CANDIDATE_DIAL_TIMEOUT * 10, walk)
            .await
            .expect("the walk must not outlast ten bounds")
            .expect_err("both candidates fail");
        assert_eq!(
            err.kind(),
            io::ErrorKind::ConnectionRefused,
            "the kind is the last attempt's, the one a caller can act on"
        );
        let text = err.to_string();
        assert!(
            text.contains("192.0.2.1:7447") && text.contains("no answer within 3s"),
            "the silent candidate is named with what became of it: {text}"
        );
        assert!(
            text.contains("127.0.0.1:7447") && text.contains("tcp/probe:7447"),
            "the refusing candidate and the locator are named: {text}"
        );
    }

    /// Open-debt 732 — a walk over ONE candidate hands back that candidate's
    /// error untouched, which is what lets a name resolving to a single dead
    /// address report `ConnectionRefused` and not a wrapped restatement.
    #[tokio::test]
    async fn a_single_candidates_error_is_not_rewritten() {
        let only: SocketAddr = "127.0.0.1:7447".parse().expect("addr");
        let err = first_reachable(vec![only], "tcp/probe:7447", |_| async move {
            Err::<(), _>(io::Error::new(io::ErrorKind::ConnectionRefused, "refused"))
        })
        .await
        .expect_err("the only candidate fails");
        assert_eq!(err.kind(), io::ErrorKind::ConnectionRefused);
        assert_eq!(err.to_string(), "refused");
    }

    /// Open-debt 732 — the per-candidate bound stays strictly inside the
    /// link-open window wz carries (`link.open_timeout`, docs/session-fsm.md
    /// section 2.5). A bound that reached the window would let one silent
    /// candidate spend the whole of what a link is allowed to take.
    #[test]
    fn the_candidate_bound_is_inside_the_link_open_window() {
        let window = std::time::Duration::from_millis(
            wz_session_core::session_timeouts::SessionTimeouts::spec_defaults().link_open_ms,
        );
        assert!(
            CANDIDATE_DIAL_TIMEOUT < window,
            "{CANDIDATE_DIAL_TIMEOUT:?} must stay below the {window:?} link-open window"
        );
    }

    /// Open-debt 732 — the TCP half, on a real socket. The first candidate is a
    /// listener whose accept queue is full, so the kernel DROPS every further
    /// SYN: nothing answers, not even a reset, and `connect` would wait out the
    /// retransmit schedule (about two minutes). The walk must give up on it
    /// after the bound and connect to the listener behind it.
    ///
    /// Real time, because the wait is on the kernel and not on a timer the
    /// runtime can fast-forward; the bound makes it three seconds.
    ///
    /// Linux only: "a full accept queue drops the SYN" is that kernel's
    /// behaviour, not a socket contract. On macOS a listener with backlog 0
    /// kept completing connections past sixteen and the queue never filled
    /// (hosted run 37915005371); no other host's full-queue behaviour has been
    /// measured, so the arm runs only where it was. The walk's own logic does
    /// not depend on any of that and is held on every host by the paused-clock
    /// arms above and below, which model the silent candidate directly.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_named_tcp_dial_moves_past_a_candidate_that_drops_its_syn() {
        let socket = TcpSocket::new_v4().expect("socket");
        socket
            .bind("127.0.0.1:0".parse().expect("addr"))
            .expect("bind");
        // Backlog 0: the queue holds one completed connection and then drops
        // SYNs. The fill loop does not assume that number; it connects until a
        // connect stops completing.
        let silent_listener = socket.listen(0).expect("listen");
        let silent = silent_listener.local_addr().expect("addr");
        let mut filler = Vec::new();
        loop {
            match tokio::time::timeout(
                std::time::Duration::from_millis(300),
                TcpStream::connect(silent),
            )
            .await
            {
                Ok(Ok(stream)) => filler.push(stream),
                _ => break,
            }
            assert!(filler.len() < 16, "the accept queue never filled");
        }

        let live_listener = TcpListener::bind("127.0.0.1:0").await.expect("bind live");
        let live = live_listener.local_addr().expect("addr");
        let accept = tokio::spawn(async move { live_listener.accept().await });

        let walk = dial_tcp_candidates(vec![silent, live], "probe", &LinkSocket::NONE);
        let stream = tokio::time::timeout(CANDIDATE_DIAL_TIMEOUT * 4, walk)
            .await
            .expect("the walk must not wait out the kernel's SYN retransmits")
            .expect("the walk reaches the candidate behind the silent one");
        assert_eq!(
            stream.peer_addr().expect("peer"),
            live,
            "the connection is to the live listener, not the one dropping SYNs"
        );
        accept.await.expect("task").expect("live listener accepted");
        drop(filler);
    }

    /// R2606 — the OTHER half of that design, and the arm that makes the first
    /// one mean something: the LAST candidate is deliberately NOT bounded.
    ///
    /// Without this a green above would also be produced by bounding every
    /// candidate, which is a different and worse design — it would cap the
    /// caller's patience on the single-address case that every machine with an
    /// ordinary resolver takes, turning a slow but real connect into a failure.
    #[tokio::test(start_paused = true)]
    async fn the_last_candidate_keeps_the_callers_patience() {
        let only = "127.0.0.1:1".parse().expect("addr");
        let walk = first_reachable(vec![only], "probe", |_| async move {
            std::future::pending::<io::Result<SocketAddr>>().await
        });
        // Far beyond the per-candidate bound. If the last candidate were
        // bounded too, the walk would have resolved with a TimedOut error.
        let outer = CANDIDATE_DIAL_TIMEOUT * 10;
        assert!(
            tokio::time::timeout(outer, walk).await.is_err(),
            "a single candidate must inherit the caller's patience, not the walk's bound"
        );
    }
}
