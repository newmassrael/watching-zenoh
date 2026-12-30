// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The cooperative engine's TCP stream over lwIP (`tcp` feature): [`LwipTcpStream`] is a
//! [`StreamSocket`] and [`LwipTcpDial`] a [`StreamDial`], so the stream link
//! ([`StreamFlow`](wz_runtime_coop::stream_link::StreamFlow)) and everything above it, written
//! once for every stack with sockets, runs over `crate::tcp::LwipTcpSocket`.
//!
//! ## Waiting on a stack that has no threads
//!
//! A write takes what the connection has room for and never waits
//! ([`StreamSocket::WRITES_NOW`]): the link owes the rest and waits for room outside the write,
//! within the session's lease. A wait, for bytes or for room, returns when what it waits for has
//! come or the time is out. lwIP here runs `NO_SYS`, on the one thread that drives the session,
//! and nothing happens in it until it is polled. So each wait is a loop that POLLS lwIP (its input
//! path and its timers, which are what move a TCP connection: acknowledgements, retransmission)
//! until the thing it waits for has happened or the time is out.
//! Time is the port's own millisecond clock, the one lwIP's timers run on
//! ([`LwipLink::now_ms`]), so a stalled peer ends a wait on the target as it does on the host.
//!
//! ## What a poll takes in
//!
//! lwIP's own input path moves the loopback interface's queue (`LwipLink::poll_loopback`). The
//! frames of an Ethernet interface arrive only when its MAC is polled, which is the image's: a
//! dial's SYN-ACK comes in through the MAC, so a wait that polled lwIP alone would never see it.
//! The image says what else a poll does with a [`Service`] (a plain function, so the stream, the
//! dial and the stack stay `Copy`), and each poll runs it first, as the node's own loop pumps its
//! ports before lwIP's timers. A host test over the loopback needs none.

use core::cell::RefCell;
use core::ffi::c_int;
use core::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};
use core::ops::Deref;

#[cfg(feature = "static-link-storage")]
use crate::tcp::TcpSocketPool;
use crate::tcp::{LwipTcpListener, LwipTcpSocket, TcpError, TcpState};
use crate::{ipv4_addr_from_octets, ipv4_octets, netif_names_of, route_source, LwipLink};
use lwip_sys::{
    err_enum_t_ERR_ABRT, err_enum_t_ERR_CLSD, err_enum_t_ERR_RST, err_enum_t_ERR_RTE,
    err_enum_t_ERR_TIMEOUT,
};
use wz_runtime_coop::session_drive::LinkProto;
use wz_runtime_coop::stream_link::{
    made_within, StreamDial, StreamEnds, StreamListen, StreamSocket, Taken,
};
use wz_session_core::link::{LinkCause, LinkCauseKind, LostCause};
use wz_session_core::policy::TcpKeepalive;
use wz_session_core::policy_binding::PolicyValue;
use wz_session_core::session_init_params::{TcpConnection, TcpMss};
use wz_session_core::transport_refusal::LinkOpenError;

/// How long a dial waits for the handshake before it gives the link up.
pub const DIAL_TIMEOUT_MS: u32 = 5_000;

/// What an image runs on every poll beyond lwIP's own: pump its MACs, so the frames they hold reach
/// lwIP. `None` where the only interface is the loopback.
pub type Service = Option<fn()>;

/// Poll lwIP once: what the image takes in, the loopback's queue, then the timers.
fn pump(link: &LwipLink, service: Service) {
    if let Some(service) = service {
        service();
    }
    link.poll_loopback();
    link.check_timeouts();
}

/// One connected IPv4 stream over lwIP, with a receive buffer of `RX` bytes (at least the port's
/// receive window: `LwipTcpSocket::connect` refuses less). The port's lwIP is built without IPv6,
/// so the peer is an IPv4 end.
pub struct LwipTcpStream<L, const RX: usize>
where
    L: Deref<Target = LwipLink> + Clone,
{
    socket: RefCell<LwipTcpSocket<RX>>,
    link: L,
    service: Service,
    peer: SocketAddrV4,
}

impl<L, const RX: usize> StreamSocket for LwipTcpStream<L, RX>
where
    L: Deref<Target = LwipLink> + Clone,
{
    type Error = TcpError;
    type Carried = wz_runtime_coop::erased_socket::Present;

    // lwIP's own numbers (`err_t`), told as the kinds of end they name.
    fn lost_cause_of(error: &TcpError) -> LostCause {
        let code = match *error {
            TcpError::Failed(err)
            | TcpError::Write(err)
            | TcpError::ConnectFailed(err)
            | TcpError::ListenFailed(err) => c_int::from(err),
            // The control block is gone and lwIP named no error for it: this end closed it.
            TcpError::NotOpen => return LostCause::ClosedHere,
            TcpError::PcbExhausted
            | TcpError::SlotsExhausted
            | TcpError::HeapRefused
            | TcpError::RxBelowWindow { .. }
            | TcpError::WouldBlock
            | TcpError::AlreadyListening => return LostCause::OsError(0),
        };
        let kind = match code {
            err_enum_t_ERR_RST | err_enum_t_ERR_ABRT => LinkCauseKind::Reset,
            err_enum_t_ERR_TIMEOUT => LinkCauseKind::Timeout,
            err_enum_t_ERR_RTE => LinkCauseKind::Unreachable,
            err_enum_t_ERR_CLSD => return LostCause::PeerClosed,
            _ => return LostCause::OsError(code),
        };
        LostCause::Stated(LinkCause::new(kind, code))
    }

    // This end is the address the stack routes to the peer from, on the port it picked.
    fn ends(&self) -> StreamEnds<'_> {
        let addr = route_source(ipv4_addr_from_octets(self.peer.ip().octets()))
            .map_or([0; 4], ipv4_octets);
        StreamEnds::Ip {
            proto: LinkProto::Tcp,
            local: SocketAddr::V4(SocketAddrV4::new(
                Ipv4Addr::from(addr),
                self.socket.borrow().local_port(),
            )),
            peer: SocketAddr::V4(self.peer),
        }
    }

    const WRITES_NOW: bool = true;

    // lwIP holds the MSS a socket's `TCP_MAXSEG` reads elsewhere, so the stream answers it as a
    // POSIX one does: an IPv4 connection, the port's lwIP having no IPv6, and its MSS, a read
    // that fails once the connection is gone.
    fn tcp_connection(&self) -> Option<TcpConnection> {
        let mss = self
            .socket
            .borrow()
            .mss()
            .map_or(TcpMss::Failed, |mss| TcpMss::Read(u32::from(mss)));
        Some(TcpConnection { v6: false, mss })
    }

    // The netifs lwIP lists that hold this end's address. The port's lwIP has no IPv6, so an IPv6
    // address is one it cannot say anything of.
    fn interfaces_of(&self, address: IpAddr, each: &mut dyn FnMut(&str)) -> bool {
        match address {
            IpAddr::V4(address) => netif_names_of(ipv4_addr_from_octets(address.octets()), each),
            IpAddr::V6(_) => false,
        }
    }

    // What the connection has room for, `0` when it has none: the link owes the rest, and a
    // peer that never makes room is ended by the session's lease, not by a bound of the write's.
    fn write(&self, bytes: &[u8]) -> Result<usize, TcpError> {
        self.socket.borrow_mut().send_some(bytes)
    }

    // The send buffer drains as the peer acknowledges, which lwIP learns only when it is polled:
    // the wait polls it until a write would take bytes or the connection has ended (the write
    // that follows reports which), or the time is out, on the port's millisecond clock.
    fn wait_writable(&self, timeout_us: u64) -> (bool, u64) {
        let started = self.link.now_ms();
        let bound_ms = timeout_us.div_ceil(1_000);
        loop {
            let spent_ms = u64::from(self.link.now_ms().wrapping_sub(started));
            {
                let socket = self.socket.borrow();
                let writable = matches!(socket.state(), TcpState::Open | TcpState::PeerClosed);
                if !writable || socket.write_room() > 0 {
                    return (true, spent_ms.saturating_mul(1_000));
                }
            }
            if spent_ms >= bound_ms {
                return (false, spent_ms.saturating_mul(1_000));
            }
            pump(&self.link, self.service);
        }
    }

    fn wait_readable(&self, timeout_ms: c_int) {
        let started = self.link.now_ms();
        loop {
            {
                let socket = self.socket.borrow();
                // Bytes queued, or a connection that has nothing more to give: a read that
                // follows reports which.
                if socket.readable() > 0 || socket.state() != TcpState::Open {
                    return;
                }
            }
            // A negative timeout waits for as long as it takes.
            if timeout_ms >= 0
                && self.link.now_ms().wrapping_sub(started) >= timeout_ms.unsigned_abs()
            {
                return;
            }
            pump(&self.link, self.service);
        }
    }

    fn try_read_by(
        &self,
        _right: wz_runtime_coop::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<usize>, TcpError> {
        pump(&self.link, self.service);
        self.socket.borrow_mut().try_read(buf)
    }

    /// A connection begun without waiting ([`StreamDial::dial_started`]) is made as lwIP is
    /// polled, so each ask polls it once and reads the connection's state: no ask waits for the
    /// handshake, and whoever asks gives the dial up.
    fn connected(&mut self) -> Result<bool, TcpError> {
        pump(&self.link, self.service);
        match self.socket.get_mut().state() {
            TcpState::Open => Ok(true),
            TcpState::Connecting => Ok(false),
            // Ended before it began: the peer closed it as it was made.
            TcpState::PeerClosed => Err(TcpError::Failed(err_enum_t_ERR_CLSD as i8)),
            // Refused (reset), or given up by lwIP's own retransmission.
            TcpState::Failed(why) => Err(TcpError::Failed(why)),
        }
    }

    // The handshake completes as lwIP is polled: the wait polls it until the connection is made or
    // has ended, or the time is out, on the port's millisecond clock.
    fn wait_opening(&self, timeout_us: u64) -> u64 {
        let started = self.link.now_ms();
        loop {
            let spent_us =
                u64::from(self.link.now_ms().wrapping_sub(started)).saturating_mul(1_000);
            if spent_us >= timeout_us || self.socket.borrow().state() != TcpState::Connecting {
                return spent_us;
            }
            pump(&self.link, self.service);
        }
    }

    fn shutdown(&self) {
        self.socket.borrow_mut().shutdown();
        // The FIN goes out with the next poll.
        pump(&self.link, self.service);
    }
}

/// How a node opens its `tcp/` links over lwIP: a value the stack holds, so the stack and the
/// stream link stay written once.
///
/// `Copy` when its link handle is (a `&'static LwipLink` is), and so is the `LwipTcpStack` built
/// on it: the admin node of the engine holds a stack as its host's and as its binder, which are
/// two copies of one value.
#[derive(Clone, Copy)]
pub struct LwipTcpDial<L, const RX: usize, const S: usize = 0>
where
    L: Deref<Target = LwipLink> + Clone,
{
    link: L,
    service: Service,
    /// Whether each connection it makes is kept alive.
    keepalive: TcpKeepalive,
    /// `static-link-storage`: the cells a connection is made in.
    #[cfg(feature = "static-link-storage")]
    pool: &'static TcpSocketPool<RX, S>,
}

impl<L, const RX: usize, const S: usize> LwipTcpDial<L, RX, S>
where
    L: Deref<Target = LwipLink> + Clone,
{
    /// A dial over `link`, making each connection on the heap, kept alive as the build's
    /// `tcp-keepalive` states.
    #[cfg(not(feature = "static-link-storage"))]
    pub fn new(link: L) -> Self {
        Self {
            link,
            service: None,
            keepalive: TcpKeepalive::DEFAULT,
        }
    }

    /// A dial over `link`, making each connection in a cell of `pool`, kept alive as the build's
    /// `tcp-keepalive` states.
    #[cfg(feature = "static-link-storage")]
    pub fn new(link: L, pool: &'static TcpSocketPool<RX, S>) -> Self {
        Self {
            link,
            service: None,
            keepalive: TcpKeepalive::DEFAULT,
            pool,
        }
    }

    /// The same dial, each connection of which is kept alive as `keepalive` says: the value of
    /// `tcp-keepalive` in the snapshot of the session that dials.
    #[must_use]
    pub const fn keeping_alive(mut self, keepalive: TcpKeepalive) -> Self {
        self.keepalive = keepalive;
        self
    }

    /// The same dial, whose polls (and those of the streams it yields) run `service` first: how an
    /// image's MACs are pumped while a connect or a write waits.
    #[must_use]
    pub const fn with_service(mut self, service: fn()) -> Self {
        self.service = Some(service);
        self
    }

    /// A connection to `to` begun: its SYN handed to lwIP and the stream returned before the
    /// handshake completes, with nothing polled.
    fn begin(&self, to: SocketAddr) -> Result<LwipTcpStream<L, RX>, LinkOpenError> {
        // The port's lwIP has no IPv6: a locator of that family is not this stack's to dial.
        let SocketAddr::V4(to) = to else {
            return Err(LinkOpenError::Unsupported);
        };
        let (addr, port) = (to.ip().octets(), to.port());
        #[cfg(not(feature = "static-link-storage"))]
        let socket = LwipTcpSocket::<RX>::connect(&self.link, addr, port);
        #[cfg(feature = "static-link-storage")]
        let socket = LwipTcpSocket::<RX>::connect_in(&self.link, addr, port, self.pool);
        let socket = socket.map_err(open_error)?;
        socket.set_keep_alive(keeps_alive(self.keepalive));
        Ok(LwipTcpStream {
            socket: RefCell::new(socket),
            link: self.link.clone(),
            service: self.service,
            peer: to,
        })
    }
}

/// Whether lwIP is to probe a connection while it idles under `keepalive`: at `on`, as zenoh-pico's
/// lwIP port sets `SO_KEEPALIVE` on the socket it dials, the one it listens on and each it accepts
/// (`vendor/zenoh-pico/src/link/transport/tcp/tcp_lwip.c` @
/// `if (setsockopt(con_socket, SOL_SOCKET, SO_KEEPALIVE, (void *)&flags, sizeof(flags)) < 0) {`),
/// and not at `os-default`, where lwIP's own is none, as zenoh's TCP link sets none.
fn keeps_alive(keepalive: TcpKeepalive) -> bool {
    wz_session_core::policy_binding::in_build(keepalive) == TcpKeepalive::On
}

/// What a failed connect means to the stack: a table without room is worth a retry, a receive
/// buffer smaller than the window is a fault of the image's configuration and no retry cures it,
/// and anything else is the other end not taking the link.
fn open_error(why: TcpError) -> LinkOpenError {
    match why {
        TcpError::PcbExhausted | TcpError::SlotsExhausted | TcpError::HeapRefused => {
            LinkOpenError::Exhausted
        }
        TcpError::RxBelowWindow { .. } => LinkOpenError::Unsupported,
        _ => LinkOpenError::Refused,
    }
}

impl<L, const RX: usize, const S: usize> StreamDial for LwipTcpDial<L, RX, S>
where
    L: Deref<Target = LwipLink> + Clone,
{
    type Stream = LwipTcpStream<L, RX>;

    // The port a node accepts on is the image's static listener (`LwipTcpListen`), not one this
    // dial opens.
    wz_runtime_coop::with_heap_link_seams! {
        type Listener = wz_runtime_coop::stream_link::NoListen<LwipTcpStream<L, RX>>;
    }

    // The port's lwIP has no IPv6 (`dial` refuses that family).
    const IPV6: bool = false;

    fn dial(&self, to: SocketAddr) -> Result<Self::Stream, LinkOpenError> {
        // A dial refused or given up drops its socket, which frees its cell.
        made_within(self.begin(to)?, u64::from(DIAL_TIMEOUT_MS))
    }

    /// The connect handed to lwIP and the stream returned at once; its
    /// [`StreamSocket::connected`] polls lwIP once for each ask, so a session that asks between its
    /// steps is not held for the handshake, as it is for [`DIAL_TIMEOUT_MS`] by [`Self::dial`].
    fn dial_started(&self, to: SocketAddr) -> Result<Self::Stream, LinkOpenError> {
        self.begin(to)
    }
}

/// How a node takes the `tcp/` connections that arrive on the port it listens on: the other half of
/// [`LwipTcpDial`]. The connection it yields is the same [`LwipTcpStream`] a dial yields, so the
/// stream link over it has nothing to tell which end opened it.
///
/// The listener is a `static` the image declares and starts
/// (`LwipTcpListener::listen`, or `listen_in` on `static-link-storage`); this holds a
/// reference to it and the handle to lwIP that each accept polls.
pub struct LwipTcpListen<L, const RX: usize, const Q: usize, const S: usize = 0>
where
    L: Deref<Target = LwipLink> + Clone,
{
    link: L,
    service: Service,
    listener: &'static LwipTcpListener<RX, Q, S>,
    /// Whether the port and each connection it yields are kept alive.
    keepalive: TcpKeepalive,
}

impl<L, const RX: usize, const Q: usize, const S: usize> LwipTcpListen<L, RX, Q, S>
where
    L: Deref<Target = LwipLink> + Clone,
{
    /// Take the connections of `listener`, polling lwIP through `link`, the port and each
    /// connection kept alive as the build's `tcp-keepalive` states.
    pub fn new(link: L, listener: &'static LwipTcpListener<RX, Q, S>) -> Self {
        Self {
            link,
            service: None,
            listener,
            keepalive: TcpKeepalive::DEFAULT,
        }
        .keeping_alive(TcpKeepalive::DEFAULT)
    }

    /// The same listener, the port and each connection of which are kept alive as `keepalive`
    /// says: the value of `tcp-keepalive` in the snapshot of the session that listens.
    #[must_use]
    pub fn keeping_alive(mut self, keepalive: TcpKeepalive) -> Self {
        self.keepalive = keepalive;
        self.listener.set_keep_alive(keeps_alive(keepalive));
        self
    }

    /// The same listener, whose polls (and those of the streams it yields) run `service` first.
    #[must_use]
    pub const fn with_service(mut self, service: fn()) -> Self {
        self.service = Some(service);
        self
    }
}

impl<L, const RX: usize, const Q: usize, const S: usize> StreamListen for LwipTcpListen<L, RX, Q, S>
where
    L: Deref<Target = LwipLink> + Clone,
{
    type Stream = LwipTcpStream<L, RX>;

    fn local(&self) -> SocketAddr {
        // Bound to every address: the port is what names it.
        SocketAddr::V4(SocketAddrV4::new(
            Ipv4Addr::UNSPECIFIED,
            self.listener.local_port(),
        ))
    }

    fn accept(&self, into: &mut Option<Self::Stream>) -> Taken {
        // A connection arrives as its handshake is processed.
        pump(&self.link, self.service);
        let Some(socket) = self.listener.accept() else {
            return Taken::Nothing;
        };
        // Inherited from the port already; set again as zenoh-pico sets it on each accept.
        socket.set_keep_alive(keeps_alive(self.keepalive));
        let (addr, port) = socket.peer();
        let peer = SocketAddrV4::new(Ipv4Addr::from(addr), port);
        *into = Some(LwipTcpStream {
            socket: RefCell::new(socket),
            link: self.link.clone(),
            service: self.service,
            peer,
        });
        Taken::Link
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use core::ffi::c_void;
    use core::ptr;
    use std::sync::Mutex;
    use std::vec::Vec;

    use crate::lwip_test_link;
    use lwip_sys::{
        err_t, pbuf, pbuf_copy_partial, pbuf_free, tcp_accept, tcp_bind, tcp_close,
        tcp_listen_with_backlog, tcp_new, tcp_output, tcp_pcb, tcp_recv, tcp_recved, tcp_write,
    };
    #[cfg(all(not(feature = "static-link-storage"), not(feature = "session-slot")))]
    use wz_runtime_coop::erased_socket::OneStream;
    use wz_runtime_coop::session_drive::LinkProto;

    use super::*;

    const RX: usize = 4096;

    /// This end's address and the peer's, of a stream over IP.
    fn ip_ends<S: StreamSocket>(stream: &S) -> (SocketAddr, SocketAddr) {
        stream.ends().ip().expect("a stream over IP")
    }

    /// An echo server on `port` (raw API, the same stack): whatever arrives is written back, and
    /// `bye` ends the connection from the server's side.
    fn server(port: u16) {
        static MADE: Mutex<Vec<u16>> = Mutex::new(Vec::new());
        let mut made = MADE.lock().unwrap_or_else(|p| p.into_inner());
        if made.contains(&port) {
            return;
        }
        made.push(port);

        unsafe extern "C" fn accept(_: *mut c_void, new: *mut tcp_pcb, _: err_t) -> err_t {
            // SAFETY: a freshly accepted control block.
            unsafe { tcp_recv(new, Some(echo)) };
            0
        }
        unsafe extern "C" fn echo(
            _: *mut c_void,
            pcb: *mut tcp_pcb,
            p: *mut pbuf,
            _: err_t,
        ) -> err_t {
            // SAFETY: lwIP's callback contract: `pcb` live, `p` a chain or null.
            unsafe {
                if p.is_null() {
                    tcp_close(pcb);
                    return 0;
                }
                let len = (*p).tot_len;
                let mut bytes = [0u8; 4096];
                pbuf_copy_partial(p, bytes.as_mut_ptr().cast(), len, 0);
                tcp_recved(pcb, len);
                pbuf_free(p);
                if &bytes[..usize::from(len)] == b"bye" {
                    tcp_close(pcb);
                    return 0;
                }
                tcp_write(pcb, bytes.as_ptr().cast(), len, 1);
                tcp_output(pcb);
            }
            0
        }
        // SAFETY: a listener for the life of the process, on the one thread that drives lwIP.
        unsafe {
            let pcb = tcp_new();
            assert_eq!(tcp_bind(pcb, ptr::null(), port), 0);
            let listener = tcp_listen_with_backlog(pcb, 2);
            assert!(!listener.is_null());
            tcp_accept(listener, Some(accept));
        }
    }

    /// A dial over `link`, on either profile: with `static-link-storage` its connections are made
    /// in a leaked pool of two cells, more than a test holds at once (a test is host code, free to
    /// leak; a firmware declares the pool as a `static`).
    fn dial(link: &LwipLink) -> LwipTcpDial<&LwipLink, RX, 2> {
        #[cfg(not(feature = "static-link-storage"))]
        {
            LwipTcpDial::new(link)
        }
        #[cfg(feature = "static-link-storage")]
        {
            LwipTcpDial::new(
                link,
                std::boxed::Box::leak(std::boxed::Box::new(TcpSocketPool::new())),
            )
        }
    }

    /// The port's lwIP has no IPv6, so an IPv6 locator is refused as one this stack never dials,
    /// and the refusal is made before any connection is tried.
    #[test]
    fn an_ipv6_dial_is_not_this_stacks_to_make() {
        let (_gate, link) = lwip_test_link();
        assert!(matches!(
            dial(&link).dial(SocketAddr::from((core::net::Ipv6Addr::LOCALHOST, 47_301))),
            Err(LinkOpenError::Unsupported)
        ));
    }

    /// A stream names the TCP connection it is: an IPv4 one, the port's lwIP having no IPv6, and
    /// the MSS lwIP holds for it, read as a session's MTU rule reads a socket's. Both ends are this
    /// stack, whose port keeps lwIP's default MSS of 536 bytes and sends no timestamps, so that is
    /// the MSS each end agrees. Turned red by a stream that answers no connection, or one that
    /// answers the port's MSS without asking lwIP for the connection's.
    #[test]
    fn a_stream_names_its_connection_with_the_mss_lwip_holds() {
        let (_gate, link) = lwip_test_link();
        server(47_302);
        let stream = dial(&link)
            .dial(SocketAddr::from(([127, 0, 0, 1], 47_302)))
            .expect("dial");
        assert_eq!(
            stream.tcp_connection(),
            Some(TcpConnection {
                v6: false,
                mss: TcpMss::Read(536),
            })
        );
    }

    #[test]
    fn a_dial_yields_a_stream_that_writes_waits_and_reads_like_a_socket() {
        let (_gate, link) = lwip_test_link();
        server(47_301);
        let to = SocketAddr::from(([127, 0, 0, 1], 47_301));
        let mut stream = dial(&link).dial(to).expect("dial");
        assert_eq!(ip_ends(&stream).1, to);
        assert_ne!(
            ip_ends(&stream).0.port(),
            0,
            "the stack picked a local port"
        );
        assert!(matches!(
            stream.ends(),
            StreamEnds::Ip {
                proto: LinkProto::Tcp,
                ..
            }
        ));

        assert_eq!(stream.try_read(&mut [0; 8]), Ok(None), "nothing yet");
        assert_eq!(stream.write(b"hello"), Ok(5));
        stream.wait_readable(2_000);
        let mut got = [0u8; 8];
        assert_eq!(stream.try_read(&mut got), Ok(Some(5)));
        assert_eq!(&got[..5], b"hello");

        // A wait with nothing coming ends at its time and not before the time is up.
        let before = link.now_ms();
        stream.wait_readable(120);
        let waited = link.now_ms().wrapping_sub(before);
        assert!((100..2_000).contains(&waited), "waited {waited} ms");
    }

    /// The image's service runs on every poll a connect, a wait and a read make, which is how a
    /// node's MACs are pumped while it waits (a SYN-ACK comes in through a MAC): the dial and the
    /// stream it yields count it, and a dial given none runs nothing of the kind.
    #[cfg(not(feature = "static-link-storage"))]
    #[test]
    fn the_service_runs_on_every_poll_of_a_dial_and_of_its_stream() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static RAN: AtomicUsize = AtomicUsize::new(0);
        fn count() {
            RAN.fetch_add(1, Ordering::SeqCst);
        }

        let (_gate, link) = lwip_test_link();
        server(47_304);
        let mut stream = dial(&link)
            .with_service(count)
            .dial(SocketAddr::from(([127, 0, 0, 1], 47_304)))
            .expect("dial");
        let after_dial = RAN.load(Ordering::SeqCst);
        assert!(after_dial > 0, "the handshake polled through the service");

        stream.wait_readable(100);
        let after_wait = RAN.load(Ordering::SeqCst);
        assert!(after_wait > after_dial, "a wait polls through it too");
        let _ = stream.try_read(&mut [0; 4]);
        assert!(RAN.load(Ordering::SeqCst) > after_wait, "and a read");
    }

    #[test]
    fn a_peer_that_closes_reads_as_the_end_of_the_stream() {
        let (_gate, link) = lwip_test_link();
        server(47_302);
        let mut stream = dial(&link)
            .dial(SocketAddr::from(([127, 0, 0, 1], 47_302)))
            .expect("dial");
        assert_eq!(stream.write(b"bye"), Ok(3));
        stream.wait_readable(2_000);
        assert_eq!(stream.try_read(&mut [0; 8]), Ok(Some(0)));
        stream.shutdown();
    }

    #[test]
    fn a_dial_to_a_port_nobody_listens_on_is_refused() {
        let (_gate, link) = lwip_test_link();
        let refused = dial(&link).dial(SocketAddr::from(([127, 0, 0, 1], 47_399)));
        assert!(matches!(refused, Err(LinkOpenError::Refused)));
    }

    /// A dial begun without waiting returns before the handshake with nothing polled, and each ask
    /// polls lwIP exactly once: no ask waits for the SYN-ACK, as the waiting dial's loop does, and
    /// the stream once made carries bytes as a dialled one does.
    #[cfg(not(feature = "static-link-storage"))]
    #[test]
    fn a_begun_dial_polls_lwip_once_for_each_ask_and_never_waits() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static RAN: AtomicUsize = AtomicUsize::new(0);
        fn count() {
            RAN.fetch_add(1, Ordering::SeqCst);
        }

        let (_gate, link) = lwip_test_link();
        server(47_305);
        let to = SocketAddr::from(([127, 0, 0, 1], 47_305));
        let mut stream = dial(&link)
            .with_service(count)
            .dial_started(to)
            .expect("the connect is begun");
        assert_eq!(RAN.load(Ordering::SeqCst), 0, "beginning polled nothing");
        let mut asks = 0;
        while !stream.connected().expect("the server takes it") {
            asks += 1;
            assert!(asks < 4_000, "the handshake never completed");
        }
        assert_eq!(
            RAN.load(Ordering::SeqCst),
            asks + 1,
            "one poll for each ask, the one that found it made included"
        );
        assert_eq!(ip_ends(&stream).1, to);

        assert_eq!(stream.write(b"hi"), Ok(2));
        stream.wait_readable(2_000);
        let mut got = [0u8; 4];
        assert_eq!(stream.try_read(&mut got), Ok(Some(2)));
        assert_eq!(&got[..2], b"hi");
    }

    /// Each of lwIP's numbers is told as the kind of end it names, with the number: a reset and an
    /// abort, a timeout, no route, the peer's close, and another number as it is; a stream this end
    /// closed is lost for that, and what is no end of a connection's for no number. Turned red by a
    /// number read as another kind, or one dropped.
    #[test]
    fn a_stream_is_lost_for_the_cause_lwip_names() {
        let lost = |error| LwipTcpStream::<&LwipLink, RX>::lost_cause_of(&error);
        let stated = |kind, code| LostCause::Stated(LinkCause::new(kind, code));
        assert_eq!(
            lost(TcpError::Failed(-14)),
            stated(LinkCauseKind::Reset, -14)
        );
        assert_eq!(
            lost(TcpError::Write(-13)),
            stated(LinkCauseKind::Reset, -13)
        );
        assert_eq!(
            lost(TcpError::Failed(-3)),
            stated(LinkCauseKind::Timeout, -3)
        );
        assert_eq!(
            lost(TcpError::Write(-4)),
            stated(LinkCauseKind::Unreachable, -4)
        );
        assert_eq!(lost(TcpError::Failed(-15)), LostCause::PeerClosed);
        assert_eq!(lost(TcpError::Write(-11)), LostCause::OsError(-11));
        assert_eq!(lost(TcpError::NotOpen), LostCause::ClosedHere);
        assert_eq!(lost(TcpError::WouldBlock), LostCause::OsError(0));
    }

    /// A begun dial to a port nobody listens on is not refused when it begins, which would need
    /// the stack polled: the refusal is the answer of a later ask, and comes without a wait.
    #[test]
    fn a_begun_dial_to_a_port_nobody_listens_on_is_refused_by_a_later_ask() {
        let (_gate, link) = lwip_test_link();
        let mut stream = dial(&link)
            .dial_started(SocketAddr::from(([127, 0, 0, 1], 47_398)))
            .expect("the connect is begun");
        let mut asks = 0;
        let refused = loop {
            match stream.connected() {
                Ok(false) => {}
                Ok(true) => panic!("nobody listens on the port"),
                Err(why) => break why,
            }
            asks += 1;
            assert!(asks < 4_000, "the refusal never came");
        };
        assert!(matches!(refused, TcpError::Failed(_)), "{refused:?}");
        assert!(matches!(
            dial(&link).dial_started(SocketAddr::from((core::net::Ipv6Addr::LOCALHOST, 47_398))),
            Err(LinkOpenError::Unsupported)
        ));
    }

    /// The stream link over lwIP, end to end: the driver length-prefixes a batch, the echo sends
    /// the bytes back, and the driver hands the session the batch whole.
    #[cfg(all(not(feature = "static-link-storage"), not(feature = "session-slot")))]
    #[test]
    fn the_stream_link_frames_a_batch_over_lwip() {
        use wz_runtime_coop::link_body::LinkBody;
        use wz_runtime_coop::link_storage::TxRegion;
        use wz_runtime_coop::session_drive::SessionDatagramLink;
        use wz_runtime_coop::stream_link::StreamFlow;
        use wz_session_core::link::BoxedLinkDriver;
        use wz_session_core::reliability::Reliability;

        let (_gate, link) = lwip_test_link();
        // The link driver is `'static` (it is a slot's driver on a node), so its stream holds a
        // `'static` handle: the witness is a zero-sized value, leaked here.
        let link: &'static LwipLink = std::boxed::Box::leak(std::boxed::Box::new(link));
        server(47_303);
        let stream = dial(link)
            .dial(SocketAddr::from(([127, 0, 0, 1], 47_303)))
            .expect("dial");
        let driver: LinkBody<OneStream<LwipTcpStream<&'static LwipLink, RX>>> =
            StreamFlow::with_buffers(stream, 2_048, TxRegion::heap(2, 2_048))
                .expect("the place holds the socket's type")
                .into();

        let batch = [7u8; 300];
        assert!(matches!(
            driver.send_blocking(&batch, Reliability::Reliable),
            wz_session_core::link::LinkSendOutcome::Sent
        ));
        let mut got: Option<Vec<u8>> = None;
        for _ in 0..4_000 {
            driver.service();
            driver.recv_with(&mut |bytes| got = Some(bytes.to_vec()));
            if got.is_some() {
                break;
            }
        }
        assert_eq!(
            got.as_deref(),
            Some(&batch[..]),
            "the batch came back whole"
        );
        assert_eq!(driver.lost(), None);
    }

    #[cfg(all(not(feature = "static-link-storage"), not(feature = "session-slot")))]
    static KEPT_LISTENER: LwipTcpListener<RX, 2> = LwipTcpListener::new();

    #[cfg(all(not(feature = "static-link-storage"), not(feature = "session-slot")))]
    static UNKEPT_LISTENER: LwipTcpListener<RX, 2> = LwipTcpListener::new();

    /// `tcp-keepalive` at each of its values: `on` has lwIP keep a dialled connection, the port
    /// and the connection it accepts alive, as zenoh-pico's lwIP port sets `SO_KEEPALIVE` on the
    /// three, and `os-default` leaves the three as lwIP makes a control block, with none. The dial
    /// and the port built without a value keep the build's. Turned red by a dial or a listen that
    /// sets nothing (`LwipTcpDial::begin`, `LwipTcpListen::keeping_alive`), or by an accept that
    /// does not apply its listen's (`LwipTcpListen::accept`).
    #[cfg(all(not(feature = "static-link-storage"), not(feature = "session-slot")))]
    #[test]
    fn a_dialled_and_an_accepted_stream_keep_alive_as_the_value_they_were_given() {
        let (_gate, link) = lwip_test_link();
        let link: &'static LwipLink = std::boxed::Box::leak(std::boxed::Box::new(link));
        let build = TcpKeepalive::DEFAULT == TcpKeepalive::On;
        for (keepalive, on, listener, port) in [
            (TcpKeepalive::On, true, &KEPT_LISTENER, 47_521),
            (TcpKeepalive::OsDefault, false, &UNKEPT_LISTENER, 47_522),
        ] {
            // A value the build's domain leaves out is read as the build's.
            let on = if <TcpKeepalive as wz_session_core::policy_binding::PolicyValue>::DOMAIN
                .contains(keepalive)
            {
                on
            } else {
                build
            };
            listener.listen(port).unwrap();
            let listen = LwipTcpListen::new(link, listener);
            assert_eq!(listener.keeps_alive(), build, "a port of the build's value");
            let listen = listen.keeping_alive(keepalive);
            assert_eq!(listener.keeps_alive(), on, "{keepalive:?}: the port");
            let built = dial(link)
                .dial(SocketAddr::from(([127, 0, 0, 1], port)))
                .expect("dial");
            assert_eq!(
                built.socket.borrow().keeps_alive(),
                build,
                "the build's dial"
            );
            let dialled = dial(link)
                .keeping_alive(keepalive)
                .dial(SocketAddr::from(([127, 0, 0, 1], port)))
                .expect("dial");
            assert_eq!(
                dialled.socket.borrow().keeps_alive(),
                on,
                "{keepalive:?}: a dial"
            );
            let mut accepted = 0;
            for _ in 0..4_000 {
                if let Some(stream) = listen.accepted().expect("the listener is sound") {
                    assert_eq!(
                        stream.socket.borrow().keeps_alive(),
                        on,
                        "{keepalive:?}: accepted"
                    );
                    accepted += 1;
                    if accepted == 2 {
                        break;
                    }
                }
            }
            assert_eq!(accepted, 2, "both connections arrived");
        }
    }

    #[cfg(all(not(feature = "static-link-storage"), not(feature = "session-slot")))]
    static LISTENER: LwipTcpListener<RX, 2> = LwipTcpListener::new();

    #[cfg(all(not(feature = "static-link-storage"), not(feature = "session-slot")))]
    static QUIET_LISTENER: LwipTcpListener<RX, 2> = LwipTcpListener::new();

    /// A peer that never reads keeps the connection's send buffer full. The link writes what the
    /// connection takes, owes the rest and stands (the CONTROL), a frame behind the owed one
    /// published without a wait; once its ring holds no more, a send is answered at once with no
    /// slot and the link still stands: a link keeps no lease of its own, its session's lease of
    /// the peer ends it. Turned red by a write that waits inside itself for room
    /// (`LwipTcpStream::write`), whose bound ends the link with the write's error after seconds,
    /// or by a link that ends itself while its stream takes nothing. A link of the engine's that
    /// keeps the rest of a frame (`wz_runtime_link_owes`); one that writes each frame whole is
    /// the next test's.
    #[cfg(all(
        not(feature = "static-link-storage"),
        not(feature = "session-slot"),
        wz_runtime_link_owes
    ))]
    #[test]
    fn a_peer_that_never_reads_leaves_the_link_owing_and_standing() {
        use wz_runtime_coop::link_body::LinkBody;
        use wz_runtime_coop::link_storage::TxRegion;
        use wz_runtime_coop::session_drive::SessionDatagramLink;
        use wz_runtime_coop::stream_link::StreamFlow;
        use wz_session_core::link::{BoxedLinkDriver, LinkDropCause, LinkSendOutcome};
        use wz_session_core::reliability::Reliability;

        let (_gate, link) = lwip_test_link();
        let link: &'static LwipLink = std::boxed::Box::leak(std::boxed::Box::new(link));
        QUIET_LISTENER.listen(47_512).unwrap();
        let listen = LwipTcpListen::new(link, &QUIET_LISTENER);
        let dialled = dial(link)
            .dial(SocketAddr::from(([127, 0, 0, 1], 47_512)))
            .expect("dial");
        let mut accepted = None;
        for _ in 0..4_000 {
            if let Some(stream) = listen.accepted().expect("the listener is sound") {
                accepted = Some(stream);
                break;
            }
        }
        // Held and never read: its receive window closes, then the dialler's send buffer fills.
        let _accepted = accepted.expect("the connection that arrived");

        let client: LinkBody<OneStream<LwipTcpStream<&'static LwipLink, RX>>> =
            StreamFlow::with_buffers(dialled, 2_048, TxRegion::heap(4, 2_048))
                .expect("the place holds the socket's type")
                .into();
        let batch = [5u8; 1_000];
        let mut owed_and_standing = false;
        let mut refused = None;
        let started = link.now_ms();
        for _ in 0..100_000 {
            match client.send_blocking(&batch, Reliability::Reliable) {
                LinkSendOutcome::Sent => owed_and_standing |= client.owes_write(),
                other => {
                    refused = Some(other);
                    break;
                }
            }
        }
        let spent = link.now_ms().wrapping_sub(started);
        assert!(
            owed_and_standing,
            "CONTROL: the link owed a frame and stood"
        );
        assert_eq!(
            refused,
            Some(LinkSendOutcome::Dropped(LinkDropCause::NoTxSlot)),
            "a ring that holds no more"
        );
        assert_eq!(client.lost(), None, "the link stands");
        assert!(spent < 1_000, "no write waited for room: {spent} ms");
    }

    /// How long a send waits for the stream's room, in the test below.
    #[cfg(all(
        not(feature = "static-link-storage"),
        not(feature = "session-slot"),
        not(wz_runtime_link_owes)
    ))]
    const WRITE_WAIT_US: u64 = 50_000;

    /// A peer that never reads keeps the connection's send buffer full, and a link that writes
    /// each frame whole in the call that sends it (`wz_runtime_coop::stream_link::in_call`) waits
    /// for the stream's room no longer than its session's `wait_before_close`, as zenoh-pico's
    /// send does, once, and the link stands: a frame the stream took part of stays sent, and what
    /// finds no room behind it, or a frame the stream took none of, is let go. CONTROL: frames were
    /// sent before the stream filled. Turned red by a send that waits for room with no bound, by
    /// one that answers before its wait was spent, or by a link that ends for the wait's end.
    #[cfg(all(
        not(feature = "static-link-storage"),
        not(feature = "session-slot"),
        not(wz_runtime_link_owes)
    ))]
    #[test]
    fn a_peer_that_never_reads_holds_a_send_no_longer_than_its_wait() {
        use wz_runtime_coop::link_body::LinkBody;
        use wz_runtime_coop::link_storage::TxRegion;
        use wz_runtime_coop::session_drive::SessionDatagramLink;
        use wz_runtime_coop::stream_link::StreamFlow;
        use wz_session_core::link::{
            BoxedLinkDriver, LinkDropCause, LinkSendOutcome, TxPipeline, TxQueueShape,
        };
        use wz_session_core::reliability::Reliability;

        let (_gate, link) = lwip_test_link();
        let link: &'static LwipLink = std::boxed::Box::leak(std::boxed::Box::new(link));
        QUIET_LISTENER.listen(47_512).unwrap();
        let listen = LwipTcpListen::new(link, &QUIET_LISTENER);
        let dialled = dial(link)
            .dial(SocketAddr::from(([127, 0, 0, 1], 47_512)))
            .expect("dial");
        let mut accepted = None;
        for _ in 0..4_000 {
            if let Some(stream) = listen.accepted().expect("the listener is sound") {
                accepted = Some(stream);
                break;
            }
        }
        // Held and never read: its receive window closes, then the dialler's send buffer fills.
        let _accepted = accepted.expect("the connection that arrived");

        let client: LinkBody<OneStream<LwipTcpStream<&'static LwipLink, RX>>> =
            StreamFlow::with_buffers(dialled, 2_048, TxRegion::heap(4, 2_048))
                .expect("the place holds the socket's type")
                .into();
        client.shape_tx_queue(TxQueueShape {
            sizes: [TxQueueShape::DEFAULT_SIZE; wz_session_core::qos::Priority::NUM],
            qos: false,
            batch_bytes: 1_024,
            queue_unit_bytes: 1_024,
            pipeline: TxPipeline {
                write_wait_us: WRITE_WAIT_US,
                ..TxPipeline::DEFAULT
            },
        });
        let batch = [5u8; 1_000];
        let mut sent = 0usize;
        let mut waited_ms = 0;
        let mut dropped = None;
        for _ in 0..100_000 {
            let started = link.now_ms();
            let outcome = client.send_blocking(&batch, Reliability::Reliable);
            waited_ms = waited_ms.max(link.now_ms().wrapping_sub(started));
            match outcome {
                LinkSendOutcome::Sent => sent += 1,
                LinkSendOutcome::Dropped(cause) => {
                    dropped = Some(cause);
                    break;
                }
            }
        }
        assert!(sent > 0, "CONTROL: the stream took frames before it filled");
        let wait_ms = WRITE_WAIT_US / 1_000;
        assert!(
            u64::from(waited_ms) >= wait_ms,
            "the send waited for room ({waited_ms} ms of {wait_ms})"
        );
        assert!(
            u64::from(waited_ms) < 20 * wait_ms,
            "the send waited {waited_ms} ms, past its wait of {wait_ms}"
        );
        assert!(
            matches!(
                dropped,
                Some(LinkDropCause::NoRoom | LinkDropCause::NoTxSlot)
            ),
            "the frame of a full stream finds no room, not {dropped:?}"
        );
        assert_eq!(client.lost(), None, "the link stands");
    }

    /// Both ends of a connection are the same stream: a dial and an accept yield streams that the
    /// stream link frames alike, and a batch crosses each way, whole, with the accepted end
    /// knowing its peer.
    #[cfg(all(not(feature = "static-link-storage"), not(feature = "session-slot")))]
    #[test]
    fn a_dialled_and_an_accepted_stream_carry_batches_both_ways_through_the_stream_link() {
        use wz_runtime_coop::link_body::LinkBody;
        use wz_runtime_coop::link_storage::TxRegion;
        use wz_runtime_coop::session_drive::SessionDatagramLink;
        use wz_runtime_coop::stream_link::StreamFlow;
        use wz_session_core::link::{BoxedLinkDriver, LinkSendOutcome};
        use wz_session_core::reliability::Reliability;

        let (_gate, link) = lwip_test_link();
        let link: &'static LwipLink = std::boxed::Box::leak(std::boxed::Box::new(link));
        LISTENER.listen(47_501).unwrap();
        let listen = LwipTcpListen::new(link, &LISTENER);
        assert_eq!(listen.local(), SocketAddr::from(([0; 4], 47_501)));
        assert!(matches!(listen.accepted(), Ok(None)), "nothing has arrived");

        let dialled = dial(link)
            .dial(SocketAddr::from(([127, 0, 0, 1], 47_501)))
            .expect("dial");
        let dialled_port = ip_ends(&dialled).0.port();
        let mut accepted = None;
        for _ in 0..4_000 {
            if let Some(stream) = listen.accepted().expect("the listener is sound") {
                accepted = Some(stream);
                break;
            }
        }
        let accepted = accepted.expect("the connection that arrived");
        assert_eq!(
            ip_ends(&accepted).1,
            SocketAddr::from(([127, 0, 0, 1], dialled_port))
        );

        type Stream = LwipTcpStream<&'static LwipLink, RX>;
        let client: LinkBody<OneStream<Stream>> =
            StreamFlow::with_buffers(dialled, 2_048, TxRegion::heap(2, 2_048))
                .expect("the place holds the socket's type")
                .into();
        let server: LinkBody<OneStream<Stream>> =
            StreamFlow::with_buffers(accepted, 2_048, TxRegion::heap(2, 2_048))
                .expect("the place holds the socket's type")
                .into();

        fn carry(
            from: &impl BoxedLinkDriver,
            to: &impl SessionDatagramLink,
            batch: &[u8],
        ) -> Option<Vec<u8>> {
            assert!(matches!(
                from.send_blocking(batch, Reliability::Reliable),
                LinkSendOutcome::Sent
            ));
            let mut got = None;
            for _ in 0..4_000 {
                to.service();
                to.recv_with(&mut |bytes| got = Some(bytes.to_vec()));
                if got.is_some() {
                    break;
                }
            }
            got
        }
        assert_eq!(
            carry(&client, &server, &[1u8; 300]).as_deref(),
            Some(&[1u8; 300][..]),
            "client to server"
        );
        assert_eq!(
            carry(&server, &client, &[9u8; 500]).as_deref(),
            Some(&[9u8; 500][..]),
            "server to client"
        );
        assert_eq!(client.lost(), None);
        assert_eq!(server.lost(), None);
    }

    /// A connect the heap has no room for is worth a retry, as one the stack has no pcb for.
    /// Turned red by `open_error` reading `HeapRefused` as the other end refusing.
    #[test]
    fn a_connect_the_heap_refuses_is_read_as_an_exhausted_stack() {
        assert_eq!(open_error(TcpError::HeapRefused), LinkOpenError::Exhausted);
        assert_eq!(open_error(TcpError::PcbExhausted), LinkOpenError::Exhausted);
        assert_eq!(
            open_error(TcpError::ConnectFailed(-4)),
            LinkOpenError::Refused
        );
    }
}
