// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The Zephyr profile's stream seam: TCP over Zephyr's own BSD sockets, the twin of [`net`]'s
//! UDP socket.
//!
//! [`ZephyrTcpSocket`] is the socket `wz_runtime_coop::stream_link` is written against
//! ([`StreamSocket`]), and [`ZephyrTcpDial`] the dial a stack opens it with ([`StreamDial`]);
//! [`ZephyrTcpListener`] is the port a node accepts them on ([`StreamListen`]). The
//! session's link over it is that module's `StreamFlow`, and a secure channel over it is a
//! stream over this one (`wz-tls-mbedtls`'s `TlsDial<ZephyrTcpDial>`, and
//! `TlsListener<ZephyrTcpListener>` for the accepting end). Nothing here allocates:
//! the socket is a descriptor and its two ends. The image needs `CONFIG_NET_TCP`; without it a
//! connect fails and the dial is refused.
//!
//! Neither a write nor a read blocks: each asks `poll` (with a zero timeout) whether the stack
//! takes bytes or holds some, rather than read `EAGAIN` off the call, because `errno` is out of
//! the FFI's reach, as [`net`] does for datagrams. A write takes what the stack has room for
//! and the link owes the rest, which it waits for room to write outside the write
//! ([`StreamSocket::wait_writable`]), so a peer that reads slowly holds up no read and no other
//! link of the thread. `TCP_NODELAY` is set, as zenoh and zenoh-pico
//! set it on every TCP link, and `SO_KEEPALIVE` as the build's `tcp-keepalive` states
//! where the image's stack has keep-alive (`keep_alive`).
//!
//! [`net`]: crate::net

use core::cell::Cell;
use core::ffi::{c_int, c_void};
use core::mem::size_of;
use core::net::SocketAddr;
use core::sync::atomic::{AtomicBool, Ordering};

use wz_runtime_coop::session_drive::LinkProto;
use wz_runtime_coop::stream_link::{
    refuse_stated_buffers, DialPeer, StreamDial, StreamEnds, StreamListen, StreamSocket, Taken,
};
use wz_session_core::policy::TcpKeepalive;
use wz_session_core::policy_binding::PolicyValue;
use wz_session_core::session_init_params::{TcpConnection, TcpMss};
use wz_session_core::transport_refusal::LinkOpenError;
use zephyr_sys::errno::EINPROGRESS;
use zephyr_sys::socket::{
    accept, bind, connect, getpeername, getsockname, getsockopt, listen, poll, recv, send,
    setsockopt, shutdown, PollFd, SockLen, IPPROTO_TCP, MSG_DONTWAIT, POLLIN, POLLOUT, SHUT_WR,
    SOCK_STREAM, SOL_SOCKET, SO_ERROR, SO_KEEPALIVE, SO_REUSEADDR, TCP_NODELAY,
};

use crate::net::{
    name_of, open_socket, wz_net_errno, wz_net_set_nonblocking, RawAddr, ZephyrNetError,
};

/// One connected TCP socket on Zephyr's net stack, of the family of the address it connected to
/// (an IPv6 one on an image built with `CONFIG_NET_IPV6`).
pub struct ZephyrTcpSocket {
    fd: c_int,
    local: SocketAddr,
    peer: SocketAddr,
    /// The last [`StreamSocket::wait_readable`] returned with bytes queued, and no read has taken
    /// them since: the next read needs no second `poll`. Only the one thread that drives the
    /// link touches it, so it orders nothing; it is atomic because a socket a session of several
    /// threads holds is shared with the waits made on it from another (`HoldsSocket`).
    readable: AtomicBool,
    /// The descriptor's close, shared with every wait made on it from another thread
    /// (`crate::fd`).
    _close: crate::fd::FdClose,
}

/// `TCP_NODELAY` on `fd`, as zenoh and zenoh-pico set it on every TCP link.
fn set_nodelay(fd: c_int) -> Result<(), ZephyrNetError> {
    let one: c_int = 1;
    // SAFETY: `one` is a live `c_int` and the length passed is its size.
    let rc = unsafe {
        setsockopt(
            fd,
            IPPROTO_TCP,
            TCP_NODELAY,
            &one as *const c_int as *const c_void,
            size_of::<c_int>() as SockLen,
        )
    };
    if rc != 0 {
        return Err(ZephyrNetError::NoDelay(rc));
    }
    Ok(())
}

/// `SO_REUSEADDR` on the listening `fd`, as the POSIX listener sets it: a node restarted on its
/// port is not kept off it by the closed connections of the listener it replaces.
fn set_reuseaddr(fd: c_int) -> Result<(), ZephyrNetError> {
    let one: c_int = 1;
    // SAFETY: `one` is a live `c_int` and the length passed is its size.
    let rc = unsafe {
        setsockopt(
            fd,
            SOL_SOCKET,
            SO_REUSEADDR,
            &one as *const c_int as *const c_void,
            size_of::<c_int>() as SockLen,
        )
    };
    if rc != 0 {
        return Err(ZephyrNetError::ReuseAddr(rc));
    }
    Ok(())
}

/// `SO_KEEPALIVE` on `fd` where `keepalive` is `on`, as zenoh-pico's POSIX, Windows, lwIP and
/// ESP32 ports set it on the socket they dial, the one they listen on and each they accept
/// (`vendor/zenoh-pico/src/link/transport/tcp/tcp_posix.c` @
/// `if (setsockopt(con_socket, SOL_SOCKET, SO_KEEPALIVE, (void *)&flags, sizeof(flags)) < 0) {`);
/// `os-default` leaves the stack's setting, as zenoh's TCP link does. Zephyr takes the option
/// only on an image built with `CONFIG_NET_TCP_KEEPALIVE`
/// (`subsys/net/lib/sockets/sockets_inet.c` @ `case ZSOCK_SO_KEEPALIVE:`), which the board's
/// build hands this crate as `wz_net_tcp_keepalive`; an image without it has no keep-alive to turn on and every socket
/// keeps the stack's, as zenoh-pico's Zephyr port, which sets none, leaves them.
fn keep_alive(fd: c_int, keepalive: TcpKeepalive) -> Result<(), ZephyrNetError> {
    if wz_session_core::policy_binding::in_build(keepalive) == TcpKeepalive::OsDefault
        || !cfg!(any(wz_net_tcp_keepalive, test))
    {
        return Ok(());
    }
    let one: c_int = 1;
    // SAFETY: `one` is a live `c_int` and the length passed is its size.
    let rc = unsafe {
        setsockopt(
            fd,
            SOL_SOCKET,
            SO_KEEPALIVE,
            &one as *const c_int as *const c_void,
            size_of::<c_int>() as SockLen,
        )
    };
    if rc != 0 {
        return Err(ZephyrNetError::KeepAlive(rc));
    }
    Ok(())
}

/// A TCP socket of `at`'s family: the descriptor, or the stack's refusal.
fn stream_socket(at: &SocketAddr) -> Result<c_int, ZephyrNetError> {
    open_socket(at, SOCK_STREAM, IPPROTO_TCP)
}

impl ZephyrTcpSocket {
    /// Connect to `to`, blocking until the connection is made or refused, over a socket that
    /// keeps the build's `tcp-keepalive`.
    pub fn connect(to: SocketAddr) -> Result<Self, ZephyrNetError> {
        Self::connect_with(to, TcpKeepalive::DEFAULT)
    }

    /// [`Self::connect`] over a socket kept alive as `keepalive` says (`keep_alive`). The
    /// connect waits as long as the stack's does (`CONFIG_NET_SOCKETS_CONNECT_TIMEOUT`).
    pub fn connect_with(to: SocketAddr, keepalive: TcpKeepalive) -> Result<Self, ZephyrNetError> {
        let peer = RawAddr::of(to)?;
        let mut this = Self::unconnected(to, keepalive)?;
        // SAFETY: `peer` is a live socket address of the length passed.
        let rc = unsafe { connect(this.fd, peer.as_ptr(), peer.size()) };
        if rc != 0 {
            return Err(ZephyrNetError::Connect(rc));
        }
        this.name_ends()?;
        Ok(this)
    }

    /// [`Self::connect_with`], the connection waited for at most `wait_ms` (`c_int::MAX` at
    /// most): the connect is begun without waiting and given up once that time is spent
    /// ([`ZephyrNetError::ConnectTimedOut`]), rather than waited for as long as the stack's own
    /// connect waits. The socket waits in its calls again once connected, as one
    /// [`Self::connect_with`] makes does.
    pub fn connect_within(
        to: SocketAddr,
        keepalive: TcpKeepalive,
        wait_ms: u64,
    ) -> Result<Self, ZephyrNetError> {
        let peer = RawAddr::of(to)?;
        let mut this = Self::unconnected(to, keepalive)?;
        set_nonblocking(this.fd, true)?;
        // SAFETY: `peer` is a live socket address of the length passed.
        let rc = unsafe { connect(this.fd, peer.as_ptr(), peer.size()) };
        if rc != 0 {
            // SAFETY: reads the calling thread's `errno`, set by the `connect` above.
            if unsafe { wz_net_errno() } != EINPROGRESS {
                return Err(ZephyrNetError::Connect(rc));
            }
            connect_ended(this.fd, wait_ms)?;
        }
        set_nonblocking(this.fd, false)?;
        this.name_ends()?;
        Ok(this)
    }

    /// A TCP socket of `to`'s family to connect, with `TCP_NODELAY` and kept alive as
    /// `keepalive` says, owned from here so an early return closes it. Its ends are `to` until
    /// [`Self::name_ends`] reads them.
    fn unconnected(to: SocketAddr, keepalive: TcpKeepalive) -> Result<Self, ZephyrNetError> {
        let fd = stream_socket(&to)?;
        let this = Self {
            fd,
            local: to,
            peer: to,
            readable: AtomicBool::new(false),
            _close: crate::fd::FdClose::new(fd),
        };
        set_nodelay(fd)?;
        keep_alive(fd, keepalive)?;
        Ok(this)
    }

    /// Read the connected socket's two ends off the stack.
    fn name_ends(&mut self) -> Result<(), ZephyrNetError> {
        self.local = name_of(self.fd, getsockname).map_err(ZephyrNetError::SockName)?;
        self.peer = name_of(self.fd, getpeername).map_err(ZephyrNetError::PeerName)?;
        Ok(())
    }

    /// The socket of a connection a listener took: `fd` is its own descriptor, which this owns
    /// from here (an early return closes it), and the peer is the one `accept` named. The same
    /// stream a connect gives, because a connection is the same thing from either end.
    /// A peer `accept` wrote in a form this crate does not read is asked of `getpeername`. It is
    /// kept alive as its listener's `keepalive` says.
    fn accepted(
        fd: c_int,
        peer: Option<SocketAddr>,
        keepalive: TcpKeepalive,
    ) -> Result<Self, ZephyrNetError> {
        const UNNAMED: SocketAddr = SocketAddr::V4(core::net::SocketAddrV4::new(
            core::net::Ipv4Addr::UNSPECIFIED,
            0,
        ));
        let mut this = Self {
            fd,
            local: UNNAMED,
            peer: UNNAMED,
            readable: AtomicBool::new(false),
            _close: crate::fd::FdClose::new(fd),
        };
        set_nodelay(fd)?;
        keep_alive(fd, keepalive)?;
        this.local = name_of(fd, getsockname).map_err(ZephyrNetError::SockName)?;
        this.peer = match peer {
            Some(peer) => peer,
            None => name_of(fd, getpeername).map_err(ZephyrNetError::PeerName)?,
        };
        Ok(this)
    }

    /// Whether bytes are queued, or the stream has ended (a read then returns 0), within
    /// `timeout_ms`.
    fn poll_readable(&self, timeout_ms: c_int) -> Result<bool, ZephyrNetError> {
        poll_in(self.fd, timeout_ms)
    }
}

/// Have `fd` wait in no call (`on`), or wait again.
fn set_nonblocking(fd: c_int, on: bool) -> Result<(), ZephyrNetError> {
    // SAFETY: plain FFI with value arguments, on a descriptor the caller owns.
    let rc = unsafe { wz_net_set_nonblocking(fd, c_int::from(on)) };
    if rc != 0 {
        return Err(ZephyrNetError::Blocking(rc));
    }
    Ok(())
}

/// Wait up to `wait_ms` (`c_int::MAX` at most) for the connect begun on `fd` without waiting to
/// end: `Ok` once the connection is made, [`ZephyrNetError::ConnectTimedOut`] when the time ran
/// out first, and the error the stack ended it with (`SO_ERROR`) otherwise. A poll for room is
/// the wait, as Zephyr's stack reports a connect's end on it. Never inlined, so an image that dials
/// from several places holds the wait once.
#[inline(never)]
fn connect_ended(fd: c_int, wait_ms: u64) -> Result<(), ZephyrNetError> {
    connect_ended_by(fd, wait_ms, poll_out)
}

/// [`connect_ended`], the wait for room asked of `room` (`fd`, then the wait in milliseconds):
/// the seam a test reads the wait at, with no clock of the host's.
fn connect_ended_by(
    fd: c_int,
    wait_ms: u64,
    room: impl FnOnce(c_int, c_int) -> Result<bool, ZephyrNetError>,
) -> Result<(), ZephyrNetError> {
    if !room(fd, c_int::try_from(wait_ms).unwrap_or(c_int::MAX))? {
        return Err(ZephyrNetError::ConnectTimedOut);
    }
    let mut error: c_int = 0;
    let mut len = size_of::<c_int>() as SockLen;
    // SAFETY: `error` and `len` are live and writable, and `len` is `error`'s size.
    let rc = unsafe {
        getsockopt(
            fd,
            SOL_SOCKET,
            SO_ERROR,
            &mut error as *mut c_int as *mut c_void,
            &mut len,
        )
    };
    if rc != 0 {
        return Err(ZephyrNetError::ConnectEnded(rc));
    }
    if error != 0 {
        return Err(ZephyrNetError::ConnectEnded(error));
    }
    Ok(())
}

/// Whether `fd` has anything for a read or an accept to report within `timeout_ms`.
fn poll_in(fd: c_int, timeout_ms: c_int) -> Result<bool, ZephyrNetError> {
    poll_for(fd, POLLIN, timeout_ms)
}

/// Whether `fd` takes bytes, or has failed, which the write that follows reports, within
/// `timeout_ms`: the room of a stream, and of the waits made on it from another thread.
pub(crate) fn poll_out(fd: c_int, timeout_ms: c_int) -> Result<bool, ZephyrNetError> {
    poll_for(fd, POLLOUT, timeout_ms)
}

/// Whether `fd` has an event of `events` within `timeout_ms`.
fn poll_for(
    fd: c_int,
    events: core::ffi::c_short,
    timeout_ms: c_int,
) -> Result<bool, ZephyrNetError> {
    let mut pfd = PollFd {
        fd,
        events,
        revents: 0,
    };
    // SAFETY: one live `pollfd`; the timeout bounds the wait.
    let ready = unsafe { poll(&mut pfd, 1, timeout_ms) };
    if ready < 0 {
        return Err(ZephyrNetError::Poll(ready));
    }
    // Any event on the descriptor (the one asked, the end, an error) is something the call that
    // follows reports.
    Ok(ready > 0 && pfd.revents != 0)
}

impl StreamSocket for ZephyrTcpSocket {
    type Error = ZephyrNetError;
    type Carried = wz_runtime_coop::erased_socket::Present;

    fn ends(&self) -> StreamEnds<'_> {
        StreamEnds::Ip {
            proto: LinkProto::Tcp,
            local: self.local,
            peer: self.peer,
        }
    }

    const WRITES_NOW: bool = true;

    // Zephyr's sockets answer no MSS: the TCP options its `getsockopt` reads are
    // `ZSOCK_TCP_NODELAY` and the keepalive three (`include/zephyr/net/socket.h`;
    // `subsys/net/lib/sockets/sockets_inet.c` @ `zsock_getsockopt_ctx`), so the rule reads the
    // connection as zenoh reads one on a platform it asks no MSS of.
    fn tcp_connection(&self) -> Option<TcpConnection> {
        Some(TcpConnection {
            v6: self.local.is_ipv6(),
            mss: TcpMss::Unread,
        })
    }

    // What the stack has room for, and `0` when it has none: the link owes the rest and waits
    // for room outside the write. Room is asked of `poll` first, as a read's bytes are, so a send
    // that fails is a failure and never a stack with no room.
    fn write(&self, bytes: &[u8]) -> Result<usize, ZephyrNetError> {
        if bytes.is_empty() || !poll_out(self.fd, 0)? {
            return Ok(0);
        }
        // SAFETY: `bytes` is live and readable for its length; the send does not wait.
        let sent = unsafe {
            send(
                self.fd,
                bytes.as_ptr() as *const c_void,
                bytes.len(),
                MSG_DONTWAIT,
            )
        };
        if sent < 0 {
            return Err(ZephyrNetError::Send(sent));
        }
        Ok(sent.unsigned_abs())
    }

    // Timed by no clock of the socket's: room found counts as found at once, and none as the
    // whole wait. A poll that failed answers room, and the write that follows reports it.
    fn wait_writable(&self, timeout_us: u64) -> (bool, u64) {
        let timeout_ms = c_int::try_from(timeout_us.div_ceil(1_000)).unwrap_or(c_int::MAX);
        match poll_out(self.fd, timeout_ms) {
            Ok(false) => (false, timeout_us),
            Ok(true) | Err(_) => (true, 0),
        }
    }

    fn wait_readable(&self, timeout_ms: c_int) {
        // A failed wait is a quiet socket here: the read that follows reports the error.
        self.readable.store(
            self.poll_readable(timeout_ms).unwrap_or(false),
            Ordering::Relaxed,
        );
    }

    fn try_read_by(
        &self,
        _right: wz_runtime_coop::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<usize>, ZephyrNetError> {
        // A load and a store rather than a swap: one thread touches the flag, and a target with
        // no compare-and-swap has the two.
        let was_readable = self.readable.load(Ordering::Relaxed);
        self.readable.store(false, Ordering::Relaxed);
        if !was_readable && !self.poll_readable(0)? {
            return Ok(None);
        }
        // SAFETY: `buf` is live and writable for its length. `poll` said a read will not block.
        let got = unsafe { recv(self.fd, buf.as_mut_ptr() as *mut c_void, buf.len(), 0) };
        if got < 0 {
            return Err(ZephyrNetError::Recv(got));
        }
        // 0 is the end of the stream.
        Ok(Some(got as usize))
    }

    // The sending half alone: the peer reads what was sent, then the FIN.
    fn shutdown(&self) {
        // SAFETY: plain FFI on this socket's own descriptor. A stream already shut is not an
        // error worth reporting: the link is ending either way.
        unsafe { shutdown(self.fd, SHUT_WR) };
    }

    // Any thread may `poll` a descriptor, so the session's owner waits for this stream outside its
    // lock, as it waits for a datagram socket.
    wz_runtime_coop::with_heap_link_seams! {
        fn input_wait(&self) -> Option<wz_runtime_coop::session_drive::WaitOn> {
            self._close.wait_on()
        }

    }
}

/// Zephyr's TCP connect as a stack's dial: the stream a `tcp/` link runs over is a plain
/// connection, kept alive as the session's `tcp-keepalive` says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ZephyrTcpDial {
    /// Whether each socket it opens is kept alive (`keep_alive`).
    keepalive: TcpKeepalive,
}

impl ZephyrTcpDial {
    /// A dial whose sockets keep the build's `tcp-keepalive`.
    pub const DEFAULT: Self = Self {
        keepalive: TcpKeepalive::DEFAULT,
    };

    /// This dial with its sockets kept alive as `keepalive` says: the value of `tcp-keepalive` in
    /// the snapshot of the session that opens them.
    #[must_use]
    pub const fn keeping_alive(mut self, keepalive: TcpKeepalive) -> Self {
        self.keepalive = keepalive;
        self
    }
}

impl Default for ZephyrTcpDial {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl StreamDial for ZephyrTcpDial {
    type Stream = ZephyrTcpSocket;

    // The port a node accepts on is the listener the deploy makes, not one this dial opens.
    wz_runtime_coop::with_heap_link_seams! {
        type Listener = wz_runtime_coop::stream_link::NoListen<ZephyrTcpSocket>;
    }

    // As the datagram socket's: Zephyr refuses an IPv6 socket on an image without it.
    const IPV6: bool = cfg!(wz_net_ipv6);

    fn dial(&self, to: SocketAddr) -> Result<ZephyrTcpSocket, LinkOpenError> {
        ZephyrTcpSocket::connect_with(to, self.keepalive).map_err(dial_refused)
    }

    // The stack's blocking connect waits out its own time (`CONFIG_NET_SOCKETS_CONNECT_TIMEOUT`),
    // not the session's: a dial given a bound begins the connect without waiting and gives it up
    // once that time is spent. `u64::MAX` is no bound, the stack's connect as `dial` makes it.
    fn dial_for(
        &self,
        to: SocketAddr,
        peer: DialPeer<'_>,
        wait: Option<u64>,
    ) -> Result<ZephyrTcpSocket, LinkOpenError> {
        refuse_stated_buffers(peer.endpoint())?;
        match wait {
            Some(ms) if ms != u64::MAX => {
                ZephyrTcpSocket::connect_within(to, self.keepalive, ms).map_err(dial_refused)
            }
            _ => self.dial(to),
        }
    }
}

/// What a dial answers for the connect that failed with `e`.
fn dial_refused(e: ZephyrNetError) -> LinkOpenError {
    match e {
        // The stack had no socket to give: worth a later try, as a full table is.
        ZephyrNetError::Socket(_) => LinkOpenError::Exhausted,
        // A family the image was built without, and an end the stack cannot name, stay so.
        ZephyrNetError::NoFamily | ZephyrNetError::ScopeTooWide(_) => LinkOpenError::Unsupported,
        // A connection not made in its time is one the other end did not take, worth a later try.
        _ => LinkOpenError::Refused,
    }
}

/// The port a node accepts `tcp/` connections on, over Zephyr's own sockets: the listening half
/// of [`ZephyrTcpDial`], and for the same reason a value the stack holds. A secure channel's
/// listener is this one wrapped (`wz-tls-mbedtls`'s `TlsListener<ZephyrTcpListener>`), so the
/// handshake runs between the accept and the link, as it runs after a connect for a dial.
///
/// An accept never blocks: the listener is asked by `poll` (with a zero timeout) whether a
/// connection waits, as a read is, because `errno` is out of the FFI's reach and a would-block
/// cannot be told from a failure by the return value alone.
pub struct ZephyrTcpListener {
    fd: c_int,
    local: SocketAddr,
    /// The last `accept` that failed although `poll` reported a connection waiting, for the deploy
    /// to report (the way `StreamFlow::error` keeps a link's last failure). Only the one thread
    /// that drives the node touches the listener.
    failed: Cell<Option<ZephyrNetError>>,
    /// Whether the port and each connection it takes are kept alive (`keep_alive`).
    keepalive: TcpKeepalive,
    /// The descriptor's close, shared with every wait made on it from another thread
    /// (`crate::fd`).
    _close: crate::fd::FdClose,
}

impl ZephyrTcpListener {
    /// Listen on `at`, over a socket of its family, for connections, up to `backlog` of them
    /// queued before one is taken; port 0 has the stack choose one, which
    /// [`StreamListen::local`] then names. The port keeps the build's `tcp-keepalive`.
    pub fn listen(at: SocketAddr, backlog: u8) -> Result<Self, ZephyrNetError> {
        Self::listen_with(at, backlog, TcpKeepalive::DEFAULT)
    }

    /// [`Self::listen`], the port and each connection it takes kept alive as `keepalive` says:
    /// the value of `tcp-keepalive` in the snapshot of the session that listens.
    pub fn listen_with(
        at: SocketAddr,
        backlog: u8,
        keepalive: TcpKeepalive,
    ) -> Result<Self, ZephyrNetError> {
        let local = RawAddr::of(at)?;
        let fd = stream_socket(&at)?;
        // Owned from here, so an early return closes it.
        let mut this = Self {
            fd,
            local: at,
            failed: Cell::new(None),
            keepalive,
            _close: crate::fd::FdClose::new(fd),
        };
        set_reuseaddr(fd)?;
        keep_alive(fd, keepalive)?;
        // SAFETY: `local` is a live socket address of the length passed.
        let rc = unsafe { bind(fd, local.as_ptr(), local.size()) };
        if rc != 0 {
            return Err(ZephyrNetError::Bind(rc));
        }
        // SAFETY: plain FFI with value arguments, on a bound socket.
        let rc = unsafe { listen(fd, c_int::from(backlog)) };
        if rc != 0 {
            return Err(ZephyrNetError::Listen(rc));
        }
        this.local = name_of(fd, getsockname).map_err(ZephyrNetError::SockName)?;
        if this.local.port() == 0 {
            return Err(ZephyrNetError::NoPortChosen);
        }
        Ok(this)
    }

    /// The last `accept` that failed with a connection waiting, if one has.
    pub fn last_failure(&self) -> Option<ZephyrNetError> {
        self.failed.get()
    }
}

impl StreamListen for ZephyrTcpListener {
    type Stream = ZephyrTcpSocket;

    fn local(&self) -> SocketAddr {
        self.local
    }

    /// The connection waiting, if one does. A connection the stack could not give a descriptor
    /// to, and one whose peer left before it was taken, fail the same way (`errno` is out of
    /// reach), and both are [`Taken::NoRoom`]: the first stays queued and the next call tries
    /// again, and the second is gone, so the next call finds the port quiet.
    fn accept(&self, into: &mut Option<ZephyrTcpSocket>) -> Taken {
        match poll_in(self.fd, 0) {
            Ok(true) => {}
            Ok(false) => return Taken::Nothing,
            // A listener `poll` cannot read is broken, and no later call mends it.
            Err(e) => {
                self.failed.set(Some(e));
                return Taken::Gone;
            }
        }
        let mut name = RawAddr::empty();
        // SAFETY: `name`'s storage and length are live and writable, and the length is its size.
        // `poll` said a connection waits, so the call does not block.
        let fd = unsafe { accept(self.fd, name.as_mut_ptr(), name.size_mut()) };
        if fd < 0 {
            self.failed.set(Some(ZephyrNetError::Accept(fd)));
            return Taken::NoRoom;
        }
        match ZephyrTcpSocket::accepted(fd, name.to_socket_addr(), self.keepalive) {
            Ok(socket) => {
                *into = Some(socket);
                Taken::Link
            }
            // The socket owns the descriptor from `accepted`'s first line, so it is closed.
            Err(e) => {
                self.failed.set(Some(e));
                Taken::NoRoom
            }
        }
    }

    // A listening descriptor polls readable while a connection is queued on it.
    wz_runtime_coop::with_heap_link_seams! {
        fn input_wait(&self) -> Option<wz_runtime_coop::session_drive::WaitOn> {
            self._close.wait_on()
        }

    }
}

// On a host the socket calls bind to the C library's of the same names, and its numbers for a
// poll's events and a send that does not wait are Zephyr's, so a stream is tested over a host
// connection's descriptor.
#[cfg(all(test, unix))]
mod tests {
    use super::*;

    use std::io::Read;
    use std::os::fd::IntoRawFd;
    use std::sync::mpsc;
    use std::time::Duration;

    /// A connection over the host's loopback: this crate's socket over the dialling end's
    /// descriptor, which it closes, and the accepted end.
    fn pair() -> (ZephyrTcpSocket, std::net::TcpStream) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
        let at = listener.local_addr().expect("bound");
        let dialled = std::net::TcpStream::connect(at).expect("a connection");
        let (accepted, _) = listener.accept().expect("accepted");
        let local = dialled.local_addr().expect("named");
        let fd = dialled.into_raw_fd();
        let socket = ZephyrTcpSocket {
            fd,
            local,
            peer: at,
            readable: AtomicBool::new(false),
            _close: crate::fd::FdClose::new(fd),
        };
        (socket, accepted)
    }

    /// Whether `SO_KEEPALIVE` is on for `fd`, as the stack reports it.
    fn keepalive_of(fd: c_int) -> bool {
        let mut on: c_int = 0;
        let mut len = size_of::<c_int>() as SockLen;
        // SAFETY: `on` and `len` are live and writable, and `len` is `on`'s size.
        let rc = unsafe {
            zephyr_sys::socket::getsockopt(
                fd,
                SOL_SOCKET,
                SO_KEEPALIVE,
                &mut on as *mut c_int as *mut c_void,
                &mut len,
            )
        };
        assert_eq!(rc, 0, "the stack reports the option");
        on != 0
    }

    /// `tcp-keepalive` at each of its values, on a stack that takes the option (a host's, as an
    /// image built with `CONFIG_NET_TCP_KEEPALIVE` is): `on` keeps the connection alive and
    /// `os-default` leaves the stack's own, which keeps none; a value the build's domain leaves
    /// out is read as the build's. Turned red by a `keep_alive` that sets nothing, or one that
    /// sets the option at `os-default`.
    #[test]
    fn a_stream_keeps_alive_as_the_value_it_was_given() {
        use wz_session_core::policy_binding::PolicyValue;
        for (keepalive, on) in [(TcpKeepalive::On, true), (TcpKeepalive::OsDefault, false)] {
            let on = if TcpKeepalive::DOMAIN.contains(keepalive) {
                on
            } else {
                TcpKeepalive::DEFAULT == TcpKeepalive::On
            };
            let (socket, _peer) = pair();
            assert_eq!(keep_alive(socket.fd, keepalive), Ok(()), "{keepalive:?}");
            assert_eq!(keepalive_of(socket.fd), on, "{keepalive:?}");
        }
    }

    /// A dial keeps the sockets it opens alive as the session's `tcp-keepalive` states, and a
    /// dial no session stated one for keeps the build's. The socket's own option, which a host's
    /// stack takes, is `a_stream_keeps_alive_as_the_value_it_was_given`'s; a dial cannot be made
    /// over a host's sockets, whose address families number otherwise than Zephyr's. Turned red
    /// by a dial that holds no value of its own (one that keeps the build's whatever the session
    /// states).
    #[test]
    fn a_dial_holds_the_keepalive_its_session_states() {
        assert_eq!(ZephyrTcpDial::default(), ZephyrTcpDial::DEFAULT);
        assert_eq!(ZephyrTcpDial::DEFAULT.keepalive, TcpKeepalive::DEFAULT);
        for keepalive in [TcpKeepalive::On, TcpKeepalive::OsDefault] {
            assert_eq!(
                ZephyrTcpDial::DEFAULT.keeping_alive(keepalive).keepalive,
                keepalive
            );
        }
    }

    /// A stream names the TCP connection it is by its own address's family, and reads no MSS:
    /// Zephyr's sockets answer no `TCP_MAXSEG`, so a session's rule reads it as zenoh reads a
    /// connection whose platform it asks none of. Turned red by a stream that answers no
    /// connection, or one that reports an MSS its stack never gave.
    #[test]
    fn a_stream_names_its_connection_with_no_mss_read() {
        let (socket, _peer) = pair();
        assert_eq!(
            socket.tcp_connection(),
            Some(TcpConnection {
                v6: false,
                mss: TcpMss::Unread,
            })
        );
    }

    /// A write takes what the stack has room for and returns: against a peer that reads nothing
    /// the stack fills, a write then takes nothing and says so, and a wait for room runs its time.
    /// Once the peer reads, the wait finds room and a write takes bytes again. Turned red by a
    /// write that waits until the stack took every byte (`ZephyrTcpSocket::write`), which never
    /// returns here, and by a wait for room that answers room at once (`wait_writable`).
    #[test]
    fn a_write_takes_what_the_stack_has_room_for_and_waits_for_none() {
        let (socket, mut peer) = pair();
        let (done, filled) = mpsc::channel();
        std::thread::spawn(move || {
            let chunk = [0x5a_u8; 64 * 1024];
            let mut taken = 0usize;
            for _ in 0..4_096 {
                match socket.write(&chunk) {
                    Ok(0) => break,
                    Ok(n) => taken += n,
                    Err(e) => panic!("the write failed: {e:?}"),
                }
            }
            let full = socket.write(&chunk).expect("a full stack is no failure");
            let waited = socket.wait_writable(20_000);
            done.send((socket, taken, full, waited))
                .expect("the test waits");
        });
        let (socket, taken, full, waited) = filled
            .recv_timeout(Duration::from_secs(10))
            .expect("every write returned without waiting");
        assert!(taken > 0, "the stack took bytes before it filled");
        assert_eq!(full, 0, "a full stack takes nothing");
        assert_eq!(waited, (false, 20_000), "no room within the wait");

        let mut sink = std::vec![0u8; 256 * 1024];
        let mut read = 0usize;
        while read < taken {
            read += peer.read(&mut sink).expect("the peer reads");
        }
        assert!(socket.wait_writable(5_000_000).0, "room once the peer read");
        assert!(
            socket.write(b"after").expect("a write") > 0,
            "and a write takes bytes"
        );
    }

    /// The wait of a connect begun without waiting is one poll for room, asked for the time the
    /// dial was given (`c_int::MAX` ms at most): a poll that finds no room in it gives the connect
    /// up, a failed poll is the failure, and one that finds room ends it, `SO_ERROR` read clear on
    /// a connection made. The CONTROL is the host's own poll on a connected socket, which finds
    /// room. Turned red by a `connect_ended_by` that asks the poll another wait than `wait_ms` (none,
    /// or no bound), or that takes a poll with no room for a connection made.
    #[test]
    fn a_connect_begun_without_waiting_waits_the_time_its_dial_was_given() {
        let (socket, _peer) = pair();
        let asked = Cell::new(None);
        let none = |fd: c_int, ms: c_int| {
            asked.set(Some((fd, ms)));
            Ok(false)
        };
        assert_eq!(
            connect_ended_by(socket.fd, 300, none),
            Err(ZephyrNetError::ConnectTimedOut)
        );
        assert_eq!(asked.get(), Some((socket.fd, 300)), "the wait it was given");
        let room = |fd: c_int, ms: c_int| {
            asked.set(Some((fd, ms)));
            Ok(true)
        };
        assert_eq!(connect_ended_by(socket.fd, u64::MAX, room), Ok(()));
        assert_eq!(
            asked.get(),
            Some((socket.fd, c_int::MAX)),
            "a wait past the poll's is held to the longest it takes"
        );
        let failed = |_: c_int, _: c_int| Err(ZephyrNetError::Poll(-1));
        assert_eq!(
            connect_ended_by(socket.fd, 300, failed),
            Err(ZephyrNetError::Poll(-1))
        );
        assert_eq!(connect_ended(socket.fd, 5_000), Ok(()), "CONTROL");
    }

    /// A connect not made in its time is refused as one the other end did not take, worth a later
    /// try; a stack with no socket is exhausted, and a family the image lacks is unsupported.
    /// Turned red by a `dial_refused` that answers a timed-out connect otherwise.
    #[test]
    fn a_connect_given_up_is_refused_as_one_not_taken() {
        assert_eq!(
            dial_refused(ZephyrNetError::ConnectTimedOut),
            LinkOpenError::Refused
        );
        assert_eq!(
            dial_refused(ZephyrNetError::ConnectEnded(111)),
            LinkOpenError::Refused
        );
        assert_eq!(
            dial_refused(ZephyrNetError::Socket(-1)),
            LinkOpenError::Exhausted
        );
        assert_eq!(
            dial_refused(ZephyrNetError::NoFamily),
            LinkOpenError::Unsupported
        );
    }
}
