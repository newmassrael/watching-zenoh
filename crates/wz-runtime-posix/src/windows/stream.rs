// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The Windows host's stream seam: TCP over Winsock.
//!
//! [`WindowsTcpSocket`] is the socket `wz_runtime_coop::stream_link` is written against
//! ([`StreamSocket`]), and [`WindowsTcpDial`] the dial a stack opens it with ([`StreamDial`]);
//! [`WindowsTcpListener`] is the other direction ([`StreamListen`]), the port a node accepts
//! connections on, yielding the same socket. Nothing here allocates: the socket is a handle and
//! its two ends.
//!
//! The socket is non-blocking from its connect on, so a write does not wait
//! ([`StreamSocket::WRITES_NOW`]: one `WSASend`, and `WSAEWOULDBLOCK` is nothing taken), which
//! Winsock has no per-call flag for; a writer that must have every byte taken waits for room in
//! `WSAPoll` between writes ([`StreamSocket::write_all`]), as the POSIX half's does. A read is
//! one `recv` that does not wait, the loop's wait being the poll of
//! [`StreamSocket::wait_readable`]. On the heap profile a stream a session's waits hold
//! (`super::WindowsWaits`) keeps one overlapped receive standing on the session's completion
//! port instead ([`StreamSocket::COMPLETES_INTO_BUFFER`]): into the buffer its link owns, or of
//! no bytes behind a read in the call, and a listener keeps an `AcceptEx` standing there.
//! `TCP_NODELAY` is set, as zenoh and
//! zenoh-pico set it on every TCP link (`vendor/zenoh-pico/src/link/transport/tcp/tcp_windows.c` @
//! `IPPROTO_TCP, TCP_NODELAY`).
//!
//! With `stream-socket-buffers` the dial and the listener size each socket's two buffers as the
//! endpoint's `#config` states (`so_sndbuf`, `so_rcvbuf`) over the layer of its link kind the dial
//! holds, before it connects or binds, as the POSIX half's do.

use core::ffi::c_int;
use core::net::{IpAddr, Ipv4Addr, SocketAddr};

use windows_sys::Win32::Networking::WinSock as ws;
use wz_runtime_coop::session_drive::LinkProto;
#[cfg(feature = "stream-socket-buffers")]
use wz_runtime_coop::stream_link::endpoint_buffers;
use wz_runtime_coop::stream_link::{
    DialPeer, StreamDial, StreamEnds, StreamListen, StreamSocket, Taken,
};
use wz_runtime_coop::ClockSource;
use wz_session_core::locator_grammar::StreamBuffers;
use wz_session_core::policy::TcpKeepalive;
use wz_session_core::policy_binding::PolicyValue;
use wz_session_core::transport_refusal::LinkOpenError;

#[cfg(test)]
use super::close;
use super::{
    bound_at, close_as, keep_from_children, last_error, name_of, open_socket, poll_readable,
    set_flag, set_nonblocking, set_option, thread_id, RawAddr, WindowsNetError,
};

/// Size `socket`'s two buffers as `buffers` states, the send buffer first, before it binds or
/// connects, as upstream's tcp link sizes its socket
/// (`io/zenoh-link-commons/src/tcp.rs` @ `socket.set_send_buffer_size(size)?;`). A size past an
/// `int` is asked as the widest one.
fn size_buffers(socket: ws::SOCKET, buffers: StreamBuffers) -> Result<(), WindowsNetError> {
    for (name, size) in [
        (ws::SO_SNDBUF, buffers.send),
        (ws::SO_RCVBUF, buffers.receive),
    ] {
        if let Some(size) = size {
            let bytes = i32::try_from(size).unwrap_or(i32::MAX);
            set_option(socket, ws::SOL_SOCKET, name, &bytes).map_err(WindowsNetError::Buffer)?;
        }
    }
    Ok(())
}

/// Ask the system to probe `socket`'s connection while it idles (`SO_KEEPALIVE`) where
/// `keepalive` is `on`, as zenoh-pico's Windows port sets it on the socket it dials, the one it
/// listens on and each it accepts (`vendor/zenoh-pico/src/link/transport/tcp/tcp_windows.c` @
/// `if (setsockopt(con_socket, SOL_SOCKET, SO_KEEPALIVE, (void *)&flags, sizeof(flags)) < 0) {`);
/// `os-default` leaves the system's setting, as zenoh's TCP link does. Every TCP socket of this
/// host takes it here, as the POSIX half's take theirs.
fn keep_alive(socket: ws::SOCKET, keepalive: TcpKeepalive) -> Result<(), WindowsNetError> {
    match keepalive.in_build() {
        TcpKeepalive::On => {
            set_flag(socket, ws::SOL_SOCKET, ws::SO_KEEPALIVE).map_err(WindowsNetError::KeepAlive)
        }
        TcpKeepalive::OsDefault => Ok(()),
    }
}

/// One connected TCP socket on the host, of the family of the address it connected to.
pub struct WindowsTcpSocket {
    socket: ws::SOCKET,
    local: SocketAddr,
    peer: SocketAddr,
    /// The receive the stream keeps standing while a session's waits hold it.
    posted: super::Standing,
}

/// A failed open of a stream socket as the stack's refusal of the link: a family the system has
/// no socket of is permanent for the locator, no socket to give (or no Winsock yet) is worth a
/// later try, a port another socket holds is that, and anything else is the other end's or the
/// port's answer, as a retry would meet it.
fn open_refused(error: WindowsNetError) -> LinkOpenError {
    match error {
        WindowsNetError::Socket(ws::WSAEAFNOSUPPORT) => LinkOpenError::Unsupported,
        WindowsNetError::Socket(_) | WindowsNetError::Startup(_) => LinkOpenError::Exhausted,
        WindowsNetError::Bind(ws::WSAEADDRINUSE) => LinkOpenError::AddressInUse,
        // A size the system refuses is refused for every try of the endpoint.
        WindowsNetError::Buffer(_) => LinkOpenError::Unsupported,
        // As is an option the system does not have.
        WindowsNetError::KeepAlive(_) => LinkOpenError::Unsupported,
        _ => LinkOpenError::Refused,
    }
}

impl WindowsTcpSocket {
    /// Connect to `to`, blocking until the connection is made or refused.
    pub fn connect(to: SocketAddr) -> Result<Self, WindowsNetError> {
        Self::connect_sized(to, StreamBuffers::NONE)
    }

    /// [`Self::connect`] over a socket whose two buffers are sized as `buffers` states before it
    /// connects.
    pub fn connect_sized(to: SocketAddr, buffers: StreamBuffers) -> Result<Self, WindowsNetError> {
        Self::connect_with(to, buffers, TcpKeepalive::DEFAULT)
    }

    /// [`Self::connect_sized`] over a socket kept alive as `keepalive` says (`keep_alive`); the
    /// other forms keep the build's `tcp-keepalive`.
    pub fn connect_with(
        to: SocketAddr,
        buffers: StreamBuffers,
        keepalive: TcpKeepalive,
    ) -> Result<Self, WindowsNetError> {
        let socket = open_socket(&to, ws::SOCK_STREAM, ws::IPPROTO_TCP)?;
        // Owned from here, so an early return closes it.
        let mut this = Self {
            socket,
            local: to,
            peer: to,
            posted: super::Standing::stream(socket),
        };
        size_buffers(socket, buffers)?;
        set_flag(socket, ws::IPPROTO_TCP, ws::TCP_NODELAY).map_err(WindowsNetError::NoDelay)?;
        keep_alive(socket, keepalive)?;
        let peer = RawAddr::of(to);
        // SAFETY: `peer` is a live socket address of the length passed.
        if unsafe { ws::connect(socket, peer.as_ptr(), peer.size()) } != 0 {
            return Err(WindowsNetError::Connect(last_error()));
        }
        set_nonblocking(socket, true).map_err(WindowsNetError::NonBlocking)?;
        this.local = name_of(socket, ws::getsockname).map_err(WindowsNetError::SockName)?;
        this.peer = name_of(socket, ws::getpeername).map_err(WindowsNetError::PeerName)?;
        Ok(this)
    }

    /// Hold what the system keeps of this stream for its reader to `bytes` (`SO_RCVBUF`), where
    /// it grows that buffer as data arrives otherwise, as the POSIX half's stream does: a peer that
    /// writes to an end that stopped reading then finds the stream full after that much and what
    /// its own end holds. The Winsock code of a refusal.
    pub fn hold_receive_buffer(&self, bytes: i32) -> Result<(), i32> {
        super::set_option(self.socket, ws::SOL_SOCKET, ws::SO_RCVBUF, &bytes)
    }
}

impl WindowsTcpSocket {
    /// Begin a connection to `to` and return without waiting for it: the socket is non-blocking
    /// from here on, as a socket [`Self::connect`] made is once connected, and
    /// [`StreamSocket::connected`] tells when the connection is made. A refusal Winsock knows at
    /// once is the error here.
    pub fn connect_started(to: SocketAddr) -> Result<Self, WindowsNetError> {
        Self::connect_started_sized(to, StreamBuffers::NONE)
    }

    /// [`Self::connect_started`] over a socket whose two buffers are sized as `buffers` states
    /// before it connects.
    pub fn connect_started_sized(
        to: SocketAddr,
        buffers: StreamBuffers,
    ) -> Result<Self, WindowsNetError> {
        Self::connect_started_with(to, buffers, TcpKeepalive::DEFAULT)
    }

    /// [`Self::connect_started_sized`] over a socket kept alive as `keepalive` says.
    pub fn connect_started_with(
        to: SocketAddr,
        buffers: StreamBuffers,
        keepalive: TcpKeepalive,
    ) -> Result<Self, WindowsNetError> {
        let socket = open_socket(&to, ws::SOCK_STREAM, ws::IPPROTO_TCP)?;
        // Owned from here, so an early return closes it.
        let this = Self {
            socket,
            local: to,
            peer: to,
            posted: super::Standing::stream(socket),
        };
        size_buffers(socket, buffers)?;
        set_flag(socket, ws::IPPROTO_TCP, ws::TCP_NODELAY).map_err(WindowsNetError::NoDelay)?;
        keep_alive(socket, keepalive)?;
        set_nonblocking(socket, true).map_err(WindowsNetError::NonBlocking)?;
        let peer = RawAddr::of(to);
        // SAFETY: `peer` is a live socket address of the length passed.
        if unsafe { ws::connect(socket, peer.as_ptr(), peer.size()) } != 0 {
            match last_error() {
                // Under way, which `connected` reads.
                ws::WSAEWOULDBLOCK => {}
                refused => return Err(WindowsNetError::Connect(refused)),
            }
        }
        Ok(this)
    }

    /// [`Self::connect_with`], waiting no longer than `wait_us` for the other end to answer: a
    /// connect it has not answered by then is given up as timed out (`WSAETIMEDOUT`, Winsock's
    /// own answer once its SYN retries run out), so a host that drops the SYN holds the caller
    /// that long and not for the system's own time to give up. The stream does not block from
    /// then on. Never inlined, so an image whose dials of every kind call it holds the wait once.
    #[inline(never)]
    pub fn connect_within(
        to: SocketAddr,
        buffers: StreamBuffers,
        keepalive: TcpKeepalive,
        wait_us: u64,
    ) -> Result<Self, WindowsNetError> {
        let mut this = Self::connect_started_with(to, buffers, keepalive)?;
        // `select` answers once the connect ends, made or refused, or once the wait is spent;
        // no signal cuts a Winsock wait short.
        this.connect_ended_within(wait_us);
        if this.connected()? {
            return Ok(this);
        }
        Err(WindowsNetError::Connect(ws::WSAETIMEDOUT))
    }

    /// Whether the connection begun without waiting has ended, made or refused: `select` with no
    /// wait, which names a refused connect in its exception set on every Windows (`WSAPoll`
    /// reports one only from Windows 10 2004 on).
    fn connect_ended(&self) -> (bool, bool) {
        self.connect_ended_within(0)
    }

    /// [`Self::connect_ended`], waiting up to `wait_us` for the connection to end; `u64::MAX`
    /// bounds no wait, which a `TIMEVAL` cannot say.
    fn connect_ended_within(&self, wait_us: u64) -> (bool, bool) {
        let mut made = ws::FD_SET {
            fd_count: 1,
            fd_array: [0; 64],
        };
        made.fd_array[0] = self.socket;
        let mut failed = ws::FD_SET {
            fd_count: 1,
            fd_array: [0; 64],
        };
        failed.fd_array[0] = self.socket;
        let wait = ws::TIMEVAL {
            tv_sec: i32::try_from(wait_us / 1_000_000).unwrap_or(i32::MAX),
            tv_usec: i32::try_from(wait_us % 1_000_000).unwrap_or(0),
        };
        let bound: *const ws::TIMEVAL = if wait_us == u64::MAX {
            core::ptr::null()
        } else {
            &wait
        };
        // SAFETY: two live sets of one socket each, and a live timeout or none; the first argument
        // is ignored by Winsock.
        let ready = unsafe { ws::select(0, core::ptr::null_mut(), &mut made, &mut failed, bound) };
        if ready <= 0 {
            return (false, false);
        }
        (made.fd_count > 0, failed.fd_count > 0)
    }

    /// The error a connection begun without waiting ended with (`SO_ERROR`), 0 when it was made.
    fn connect_error(&self) -> Result<i32, WindowsNetError> {
        let mut error: i32 = 0;
        let mut len = core::mem::size_of::<i32>() as i32;
        // SAFETY: `error` and `len` are live and writable, and `len` is `error`'s size.
        let rc = unsafe {
            ws::getsockopt(
                self.socket,
                ws::SOL_SOCKET,
                ws::SO_ERROR,
                (&mut error as *mut i32).cast(),
                &mut len,
            )
        };
        if rc != 0 {
            return Err(WindowsNetError::Connect(last_error()));
        }
        Ok(error)
    }
}

/// The host's TCP connect as a stack's dial: the stream a `tcp/` link runs over is a plain
/// connection. With `stream-socket-buffers` it holds the buffers of its link kind, which every
/// socket it opens is given beneath what that socket's endpoint states, as upstream lays an
/// endpoint's parameters over its kind's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowsTcpDial {
    #[cfg(feature = "stream-socket-buffers")]
    layer: StreamBuffers,
    /// Whether each socket it opens, and each port it listens on, is kept alive (`keep_alive`).
    keepalive: TcpKeepalive,
}

impl WindowsTcpDial {
    /// A dial whose sockets keep the kernel's own buffers where their endpoint states none, and
    /// the build's `tcp-keepalive`.
    pub const DEFAULT: Self = Self {
        #[cfg(feature = "stream-socket-buffers")]
        layer: StreamBuffers::NONE,
        keepalive: TcpKeepalive::DEFAULT,
    };

    /// A dial whose sockets are given `layer`, the buffers of its link kind
    /// (`transport/link/tcp`, or `transport/link/tls` for the dial a secure channel runs over),
    /// where their endpoint states none.
    #[cfg(feature = "stream-socket-buffers")]
    pub const fn of_layer(layer: StreamBuffers) -> Self {
        Self {
            layer,
            keepalive: TcpKeepalive::DEFAULT,
        }
    }

    /// This dial with its sockets and its ports kept alive as `keepalive` says: the value of
    /// `tcp-keepalive` in the snapshot of the session that opens them.
    pub const fn keeping_alive(mut self, keepalive: TcpKeepalive) -> Self {
        self.keepalive = keepalive;
        self
    }

    /// The buffers a socket of this dial is given where its endpoint states none.
    #[cfg(feature = "stream-socket-buffers")]
    fn layer(&self) -> StreamBuffers {
        self.layer
    }

    /// See the form of this function with `stream-socket-buffers`.
    #[cfg(not(feature = "stream-socket-buffers"))]
    fn layer(&self) -> StreamBuffers {
        StreamBuffers::NONE
    }

    /// The buffers a socket of this dial to `peer` is given: what its endpoint states over the
    /// kind's layer.
    #[cfg(feature = "stream-socket-buffers")]
    fn buffers_for(&self, peer: DialPeer<'_>) -> Result<StreamBuffers, LinkOpenError> {
        Ok(endpoint_buffers(peer.endpoint())?.over(self.layer))
    }

    /// See the form of this function with `stream-socket-buffers`: a build that sizes no socket
    /// reads no endpoint's buffers.
    #[cfg(not(feature = "stream-socket-buffers"))]
    fn buffers_for(&self, peer: DialPeer<'_>) -> Result<StreamBuffers, LinkOpenError> {
        let _ = peer;
        Ok(self.layer())
    }
}

impl StreamDial for WindowsTcpDial {
    type Stream = WindowsTcpSocket;

    fn dial(&self, to: SocketAddr) -> Result<WindowsTcpSocket, LinkOpenError> {
        WindowsTcpSocket::connect_with(to, self.layer(), self.keepalive).map_err(open_refused)
    }

    fn dial_started(&self, to: SocketAddr) -> Result<WindowsTcpSocket, LinkOpenError> {
        WindowsTcpSocket::connect_started_with(to, self.layer(), self.keepalive)
            .map_err(open_refused)
    }

    // The socket is sized as the endpoint states, over the kind's layer.
    // Winsock's blocking connect waits out its SYN retries; the connect is begun without waiting
    // and given up once the session's time for an endpoint is spent.
    fn dial_for(
        &self,
        to: SocketAddr,
        peer: DialPeer<'_>,
        wait: Option<u64>,
    ) -> Result<WindowsTcpSocket, LinkOpenError> {
        let buffers = self.buffers_for(peer)?;
        match wait {
            Some(ms) => WindowsTcpSocket::connect_within(
                to,
                buffers,
                self.keepalive,
                ms.saturating_mul(1_000),
            ),
            None => WindowsTcpSocket::connect_started_with(to, buffers, self.keepalive),
        }
        .map_err(open_refused)
    }

    wz_runtime_coop::with_heap_link_seams! {
        type Listener = WindowsTcpListener;

        fn listen(&self, at: SocketAddr) -> Result<WindowsTcpListener, LinkOpenError> {
            WindowsTcpListener::bind_with(at, self.layer(), self.keepalive).map_err(open_refused)
        }

        // The port's socket is sized as the endpoint states, and a connection it accepts takes the
        // listening socket's context.
        #[cfg(feature = "stream-socket-buffers")]
        fn listen_for(&self, at: SocketAddr, endpoint: &str) -> Result<WindowsTcpListener, LinkOpenError> {
            let buffers = endpoint_buffers(endpoint)?.over(self.layer);
            WindowsTcpListener::bind_with(at, buffers, self.keepalive).map_err(open_refused)
        }
    }
}

/// A TCP port the host listens on: the half of the seam [`WindowsTcpDial`] is not, handing the
/// stack the connections that arrive as the same [`WindowsTcpSocket`] a dial yields.
///
/// The listening socket never blocks (`accept` answers at once, and the node's loop is what
/// waits), and `SO_REUSEADDR` is set, as zenoh-pico's Windows listener sets it
/// (`vendor/zenoh-pico/src/link/transport/tcp/tcp_windows.c` @ `SOL_SOCKET, SO_REUSEADDR`), so a
/// node restarted on its port is not kept off it by the connections of the one before.
pub struct WindowsTcpListener {
    socket: ws::SOCKET,
    /// The `AcceptEx` the port keeps standing while a session's waits hold it.
    posted: super::Standing,
    /// Whether the port's socket and each connection it accepts are kept alive (`keep_alive`).
    keepalive: TcpKeepalive,
}

impl WindowsTcpListener {
    /// The connections that may queue on the port before the system refuses new ones: a node
    /// takes them off in its next loop pass, so a handful covers clients arriving together.
    const BACKLOG: i32 = 8;

    /// Listen on `at`, over a socket of its family (port 0: the system picks one, read back with
    /// [`StreamListen::local`]).
    pub fn bind(at: SocketAddr) -> Result<Self, WindowsNetError> {
        Self::bind_sized(at, StreamBuffers::NONE)
    }

    /// [`Self::bind`] over a socket whose two buffers are sized as `buffers` states before it
    /// binds.
    pub fn bind_sized(at: SocketAddr, buffers: StreamBuffers) -> Result<Self, WindowsNetError> {
        Self::bind_with(at, buffers, TcpKeepalive::DEFAULT)
    }

    /// [`Self::bind_sized`] over a socket kept alive as `keepalive` says, which each connection
    /// it accepts is kept alive as too; the other forms keep the build's `tcp-keepalive`.
    pub fn bind_with(
        at: SocketAddr,
        buffers: StreamBuffers,
        keepalive: TcpKeepalive,
    ) -> Result<Self, WindowsNetError> {
        let socket = open_socket(&at, ws::SOCK_STREAM, ws::IPPROTO_TCP)?;
        // Owned from here, so an early return closes it.
        let this = Self {
            socket,
            posted: super::Standing::listener(socket, at),
            keepalive,
        };
        size_buffers(socket, buffers)?;
        keep_alive(socket, keepalive)?;
        // The listener never waits: a pass of the node's loop asks, and nothing queued is an
        // answer.
        set_nonblocking(socket, true).map_err(WindowsNetError::NonBlocking)?;
        set_flag(socket, ws::SOL_SOCKET, ws::SO_REUSEADDR).map_err(WindowsNetError::ReuseAddr)?;
        let raw = RawAddr::of(at);
        // SAFETY: `raw` is a live socket address of the length passed.
        if unsafe { ws::bind(socket, raw.as_ptr(), raw.size()) } != 0 {
            return Err(WindowsNetError::Bind(last_error()));
        }
        // SAFETY: value arguments on this listener's own socket.
        if unsafe { ws::listen(socket, Self::BACKLOG) } != 0 {
            return Err(WindowsNetError::Listen(last_error()));
        }
        Ok(this)
    }
}

impl StreamListen for WindowsTcpListener {
    type Stream = WindowsTcpSocket;

    fn local(&self) -> SocketAddr {
        bound_at(self.socket)
    }

    wz_runtime_coop::with_heap_link_seams! {
        // The port's socket, whose `AcceptEx` completes on the session's port.
        fn input_wait(&self) -> Option<wz_runtime_coop::session_drive::WaitOn> {
            Some(wz_runtime_coop::session_drive::WaitOn::Socket(self.socket))
        }
    }

    fn accept(&self, into: &mut Option<WindowsTcpSocket>) -> Taken {
        match self.posted.accept() {
            Some(Ok(Some(socket))) => {
                // `AcceptEx` leaves the socket without the listener's context, which the calls
                // that read its names and shut it down need.
                let listener = self.socket;
                // SAFETY: the option's value is the listener's handle, of the length passed; both
                // sockets are live.
                let rc = unsafe {
                    ws::setsockopt(
                        socket,
                        ws::SOL_SOCKET,
                        ws::SO_UPDATE_ACCEPT_CONTEXT,
                        (&listener as *const ws::SOCKET).cast(),
                        core::mem::size_of::<ws::SOCKET>() as i32,
                    )
                };
                if rc != 0 {
                    close_as(socket, "an accepted socket its listener's context refused");
                    return Taken::Nothing;
                }
                return self.taken(socket, into);
            }
            Some(Ok(None)) => return Taken::Nothing,
            Some(Err(code)) => return accept_refused(code),
            None => {}
        }
        // SAFETY: a null address and length ask for no peer name; the socket is this listener's
        // own.
        let socket =
            unsafe { ws::accept(self.socket, core::ptr::null_mut(), core::ptr::null_mut()) };
        if socket == ws::INVALID_SOCKET {
            return accept_refused(last_error());
        }
        self.taken(socket, into)
    }
}

impl WindowsTcpListener {
    /// The stream a connection taken on `socket` is, written into `into` and set up there as a
    /// dialled one is; nothing to take where it was reset before the set-up.
    fn taken(&self, socket: ws::SOCKET, into: &mut Option<WindowsTcpSocket>) -> Taken {
        wz_session_core::diag_debug!(
            target: wz_session_core::diag::LINK_TARGET,
            "a connection accepted: socket {socket:#x} on listener {:#x} on thread {}",
            self.socket,
            thread_id()
        );
        // Owned by the caller's place from here, so a connection that gave up is closed by
        // emptying the place.
        let unlearnt = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0);
        let stream = into.insert(WindowsTcpSocket {
            socket,
            local: unlearnt,
            peer: unlearnt,
            posted: super::Standing::stream(socket),
        });
        // A connection reset between the accept and these calls is one that gave up: nothing to
        // take, and the close is the answer its peer already has. A socket `accept` made inherits
        // the listener's non-blocking mode on Windows and one `AcceptEx` was handed does not, so
        // each is given the mode a dialled one is: its reads do not wait, and a write is tried
        // first.
        let set = keep_from_children(socket)
            && set_nonblocking(socket, true).is_ok()
            && set_flag(socket, ws::IPPROTO_TCP, ws::TCP_NODELAY).is_ok()
            && keep_alive(socket, self.keepalive).is_ok();
        let named = set.then(|| {
            (
                name_of(socket, ws::getsockname),
                name_of(socket, ws::getpeername),
            )
        });
        if let Some((Ok(local), Ok(peer))) = named {
            stream.local = local;
            stream.peer = peer;
            return Taken::Link;
        }
        *into = None;
        Taken::Nothing
    }
}

/// What an accept that failed with `code` came to.
fn accept_refused(code: i32) -> Taken {
    match code {
        // Nothing waits, or the connection gave up or was lost on the way before it was taken,
        // which leaves nothing to take either.
        ws::WSAEWOULDBLOCK
        | ws::WSAEINTR
        | ws::WSAECONNRESET
        | ws::WSAECONNABORTED
        | ws::WSAENETDOWN
        | ws::WSAENETRESET
        | ws::WSAEHOSTDOWN
        | ws::WSAEHOSTUNREACH
        | ws::WSAENETUNREACH => Taken::Nothing,
        // No socket or buffer to give it: the connection stays queued and a later call tries
        // again, as a full table is retried.
        ws::WSAEMFILE | ws::WSAENOBUFS => Taken::NoRoom,
        // The listening socket itself is bad: no later call mends it.
        _ => Taken::Gone,
    }
}

impl Drop for WindowsTcpListener {
    fn drop(&mut self) {
        // Out of every wait and every look by its handle first: the close may give its value to the next socket.
        self.posted.end();
        close_as(self.socket, "a listener's drop");
    }
}

impl StreamSocket for WindowsTcpSocket {
    type Error = WindowsNetError;
    type Carried = wz_runtime_coop::erased_socket::Present;

    fn lost_cause_of(error: &WindowsNetError) -> wz_session_core::link::LostCause {
        wz_session_core::link::LostCause::OsError(error.code().unwrap_or(0))
    }

    fn ends(&self) -> StreamEnds<'_> {
        StreamEnds::Ip {
            proto: LinkProto::Tcp,
            local: self.local,
            peer: self.peer,
        }
    }

    // Upstream reads the MSS on unix alone, so a Windows connection keeps to the header rule.
    fn tcp_connection(&self) -> Option<wz_session_core::session_init_params::TcpConnection> {
        Some(wz_session_core::session_init_params::TcpConnection {
            v6: self.local.is_ipv6(),
            mss: wz_session_core::session_init_params::TcpMss::Unread,
        })
    }

    // The adapter table is read where the host's interfaces are, a module of `host-multicast`;
    // without it the stream's NICs are undetermined.
    #[cfg(feature = "host-multicast")]
    fn interfaces_of(&self, address: core::net::IpAddr, each: &mut dyn FnMut(&str)) -> bool {
        crate::interfaces::interface_names_of_address(address, each)
    }

    const WRITES_NOW: bool = true;

    // `WSASend` on the non-blocking socket, which takes what Winsock has room for at that moment,
    // `WSAEWOULDBLOCK` being nothing taken: one call for a frame it takes whole. The rest of one
    // taken in part is offered again until Winsock takes it or says it has no room, so a link
    // that owes the rest waits for room only when the stack has none. A write longer than a `u32`
    // offers that much at a time, and what it took says so. A failure after a part was taken
    // answers the part, and the next write meets it. Out of line: the write in the call and a
    // posted write's first part are this one body.
    #[inline(never)]
    fn write(&self, bytes: &[u8]) -> Result<usize, WindowsNetError> {
        let mut taken = 0usize;
        while let Some(rest) = bytes.get(taken..).filter(|rest| !rest.is_empty()) {
            let buf = ws::WSABUF {
                len: u32::try_from(rest.len()).unwrap_or(u32::MAX),
                buf: rest.as_ptr().cast_mut(),
            };
            let mut sent: u32 = 0;
            // SAFETY: the one buffer names live bytes of `bytes` for its length. No overlapped
            // structure, and the socket is non-blocking, so the call returns at once.
            let rc = unsafe {
                ws::WSASend(
                    self.socket,
                    &buf,
                    1,
                    &mut sent,
                    0,
                    core::ptr::null_mut(),
                    None,
                )
            };
            if rc == 0 {
                if sent == 0 {
                    break;
                }
                taken = taken.saturating_add(sent as usize);
                continue;
            }
            match last_error() {
                ws::WSAEINTR => {}
                ws::WSAEWOULDBLOCK => break,
                other if taken == 0 => {
                    return Err(WindowsNetError::Write(self.failed("send", other)))
                }
                _ => break,
            }
        }
        Ok(taken)
    }

    fn connected(&mut self) -> Result<bool, WindowsNetError> {
        match self.connect_ended() {
            (_, true) => {
                let error = self.connect_error()?;
                Err(WindowsNetError::Connect(if error == 0 {
                    ws::WSAECONNREFUSED
                } else {
                    error
                }))
            }
            (false, false) => Ok(false),
            (true, false) => {
                self.local =
                    name_of(self.socket, ws::getsockname).map_err(WindowsNetError::SockName)?;
                self.peer =
                    name_of(self.socket, ws::getpeername).map_err(WindowsNetError::PeerName)?;
                Ok(true)
            }
        }
    }

    fn wait_readable(&self, timeout_ms: c_int) {
        poll_readable(self.socket, timeout_ms);
    }

    fn wait_readable_by(
        &self,
        right: wz_runtime_coop::read_right::ReadRight<'_>,
        timeout_ms: c_int,
    ) {
        // A receive standing into the link's buffer would take the bytes the poll waits for.
        if self.posted.settle_read(right) {
            return;
        }
        poll_readable(self.socket, timeout_ms);
    }

    // Timed on the host's monotonic clock, as the session's timers are. A send left standing is
    // the room: its completion on the session's port ends the wait, with no poll.
    fn wait_writable(&self, timeout_us: u64) -> (bool, u64) {
        let started = super::WindowsClock.now_us();
        let room = super::wait_for_room(self.socket, timeout_us);
        (room, super::WindowsClock.now_us().saturating_sub(started))
    }

    // Read in the call; on a socket a session's waits hold, a receive of no bytes then stands, so
    // the session's wait ends when more is queued.
    fn try_read_by(
        &self,
        right: wz_runtime_coop::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<usize>, WindowsNetError> {
        self.posted.read_in_call(right, || self.recv_now(buf))
    }

    const COMPLETES_INTO_BUFFER: bool = super::Standing::POSTS;

    unsafe fn read_posted_by(
        &self,
        mut right: wz_runtime_coop::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<usize>, WindowsNetError> {
        let room = buf.len();
        // SAFETY: the caller keeps the trait's contract for `buf`, which is what the receive
        // posted into it needs.
        match unsafe { self.posted.read(right.lend(), buf) } {
            Some(Ok(got)) => {
                if got == Some(0) {
                    self.read_end("posted receive (op READ)", room);
                }
                Ok(got)
            }
            Some(Err(code)) => Err(WindowsNetError::Recv(self.failed("posted receive", code))),
            None => self.try_read_by(right, buf),
        }
    }

    fn posted_read(&self) -> wz_runtime_coop::session_drive::PostedRead {
        self.posted.standing()
    }

    const COMPLETES_FROM_BUFFER: bool = super::Standing::POSTS;

    // As much as Winsock has room for is taken in the call (`Self::write`), and the rest is left
    // standing as an overlapped `WSASend` on the session's port, whose completion is the room a
    // wait for it ends on, so no wait polls for room while it stands
    // (docs/size/win-budget/win-io-structure.md section 4.2). A stack that refuses another
    // standing send (`WSAEWOULDBLOCK`) leaves the rest to the waits' look.
    unsafe fn write_posted(&self, bytes: &[u8]) -> Result<Option<usize>, WindowsNetError> {
        if let Some(stood) = self.posted.take_write() {
            return stood.map_err(|code| WindowsNetError::Write(self.failed("posted send", code)));
        }
        let taken = self.write(bytes)?;
        let Some(rest) = bytes.get(taken..).filter(|rest| !rest.is_empty()) else {
            return Ok(Some(taken));
        };
        // SAFETY: no send stands (`take_write` answered none), and the caller keeps the trait's
        // contract for `bytes`, of which `rest` is what the next call is handed.
        match unsafe { self.posted.post_write(rest) } {
            Some(Ok(None)) if taken == 0 => Ok(None),
            Some(Ok(sent)) => Ok(Some(taken.saturating_add(sent.unwrap_or(0)))),
            Some(Err(code)) if taken == 0 && code != ws::WSAEWOULDBLOCK => {
                Err(WindowsNetError::Write(self.failed("posted send", code)))
            }
            // A failure after a part was taken answers the part, as a write does, and the next
            // write meets it.
            Some(Err(_)) | None => Ok(Some(taken)),
        }
    }

    fn end_posted_write(&self) -> bool {
        self.posted.end_write()
    }

    // The sending half alone: the peer reads what was sent, then the FIN. Winsock resets a
    // connection whose receiving half is shut while input is queued on it or arrives after
    // (`SD_RECEIVE`), and a reset throws away what the stream had still to send.
    fn shutdown(&self) {
        // Told as a close is (`close_as`): the peer reads this as the end of the stream, so a
        // link lost on both ends is traced to the end whose close shut it.
        wz_session_core::diag_debug!(
            target: wz_session_core::diag::LINK_TARGET,
            "a link's close: socket {:#x} shut for sending on thread {}",
            self.socket,
            thread_id()
        );
        // SAFETY: value arguments on this socket's own handle. A stream already shut is not an
        // error worth reporting here: the link is ending either way.
        unsafe { ws::shutdown(self.socket, ws::SD_SEND) };
    }

    wz_runtime_coop::with_heap_link_seams! {
        // The socket itself, whose receive completes on the session's port.
        fn input_wait(&self) -> Option<wz_runtime_coop::session_drive::WaitOn> {
            Some(wz_runtime_coop::session_drive::WaitOn::Socket(self.socket))
        }

        // The socket itself: a wait for room asks the stack, as a send that waits does.
        fn room_wait(&self) -> Option<wz_runtime_coop::session_drive::WaitOn> {
            Some(wz_runtime_coop::session_drive::WaitOn::Socket(self.socket))
        }
    }
}

impl WindowsTcpSocket {
    // The socket does not block (it is made so at its connect and its accept), so the read is
    // asked at once and a stream with nothing queued answers `WSAEWOULDBLOCK`: one call, as the
    // POSIX half's `MSG_DONTWAIT` read is, where a poll first made a read of what is queued two.
    fn recv_now(&self, buf: &mut [u8]) -> Result<Option<usize>, WindowsNetError> {
        let room = i32::try_from(buf.len()).unwrap_or(i32::MAX);
        // SAFETY: `buf` is live and writable for the length passed; the socket does not block, so
        // the read does not wait.
        let got = unsafe { ws::recv(self.socket, buf.as_mut_ptr(), room, 0) };
        if got == ws::SOCKET_ERROR {
            return match last_error() {
                ws::WSAEWOULDBLOCK | ws::WSAEINTR => Ok(None),
                other => Err(WindowsNetError::Recv(self.failed("receive", other))),
            };
        }
        if got == 0 {
            self.read_end("receive in the call", buf.len());
        }
        Ok(Some(got as usize))
    }

    /// No bytes read by the stream's `what` into a room of `room` bytes, told on the link
    /// diagnostics at debug level with its handle and the thread: the peer's end where the room
    /// held any, which a link lost on both ends is traced to beside the close of the end that sent
    /// it, and a read of no room, which reads no bytes whatever its peer did.
    fn read_end(&self, what: &'static str, room: usize) {
        wz_session_core::diag_debug!(
            target: wz_session_core::diag::LINK_TARGET,
            "{what} read 0 into a room of {room} on socket {:#x} on thread {}",
            self.socket,
            thread_id()
        );
    }

    /// `code`, a failure of the stream's `what`, told on the link diagnostics at debug level
    /// with its handle and the thread, as its close is ([`close_as`]): the failure a link records
    /// as the cause it was lost for.
    fn failed(&self, what: &'static str, code: i32) -> i32 {
        wz_session_core::diag_debug!(
            target: wz_session_core::diag::LINK_TARGET,
            "{what} failed with {code}: socket {:#x} on thread {}",
            self.socket,
            thread_id()
        );
        code
    }
}

impl Drop for WindowsTcpSocket {
    fn drop(&mut self) {
        // Out of every wait and every look by its handle first: the close may give its value to the next socket.
        self.posted.end();
        close_as(self.socket, "a stream's drop");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// This end's address and the peer's, of a stream over IP.
    fn ip_ends(stream: &WindowsTcpSocket) -> (SocketAddr, SocketAddr) {
        stream.ends().ip().expect("a stream over IP")
    }
    use core::net::{Ipv4Addr, Ipv6Addr};
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};

    const LOOPBACK: Ipv4Addr = Ipv4Addr::LOCALHOST;

    /// `port` on the IPv4 loopback.
    fn at(port: u16) -> SocketAddr {
        SocketAddr::from((LOOPBACK, port))
    }

    /// A stream names its connection with no MSS read, as upstream's TCP link reads none off a
    /// Windows socket, and its own address's family. Turned red by a stream left at the provided
    /// answer.
    #[test]
    fn a_stream_names_its_connection_with_no_mss_read() {
        use wz_session_core::session_init_params::{TcpConnection, TcpMss};
        let (near, _far) = pair();
        assert_eq!(
            near.tcp_connection(),
            Some(TcpConnection {
                v6: false,
                mss: TcpMss::Unread,
            })
        );
    }

    /// A connection: this module's socket, and the far end as std accepted it.
    fn pair() -> (WindowsTcpSocket, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a listener");
        let port = listener.local_addr().expect("its port").port();
        let near = WindowsTcpSocket::connect(at(port)).expect("a connection");
        let (far, _) = listener.accept().expect("the far end");
        (near, far)
    }

    /// Read until `want` bytes have come, waiting on the socket between reads.
    fn read_exactly(socket: &mut WindowsTcpSocket, want: usize) -> std::vec::Vec<u8> {
        let mut out = std::vec::Vec::new();
        let mut buf = [0u8; 64];
        for _ in 0..200 {
            if out.len() >= want {
                break;
            }
            socket.wait_readable(10);
            if let Some(n) = socket.try_read(&mut buf).expect("no error") {
                assert_ne!(n, 0, "the stream ended early");
                out.extend_from_slice(&buf[..n]);
            }
        }
        out
    }

    /// Whether `SO_KEEPALIVE` is on for `socket`.
    fn keepalive_of(socket: ws::SOCKET) -> bool {
        let mut on: i32 = 0;
        let mut len = core::mem::size_of::<i32>() as i32;
        // SAFETY: `on` and `len` are live and writable, and `len` is `on`'s size.
        let rc = unsafe {
            ws::getsockopt(
                socket,
                ws::SOL_SOCKET,
                ws::SO_KEEPALIVE,
                (&mut on as *mut i32).cast(),
                &mut len,
            )
        };
        assert_eq!(rc, 0);
        on != 0
    }

    /// `tcp-keepalive` at each of its values, as the POSIX half's test reads it: `on` keeps a
    /// dialled stream, the port and the connection it accepts alive, and `os-default` leaves the
    /// three as Winsock opens a socket, with no keep-alive. Turned red by a dial or a listener
    /// that applies the build's value in place of the one it was given, or by an accept that does
    /// not apply its listener's (an `AcceptEx` socket takes nothing of the listener's options).
    #[test]
    fn a_dial_and_a_listener_keep_alive_as_the_value_they_were_given() {
        for (keepalive, on) in [(TcpKeepalive::On, true), (TcpKeepalive::OsDefault, false)] {
            let dial = WindowsTcpDial::DEFAULT.keeping_alive(keepalive);
            let listener = WindowsTcpListener::bind_with(at(0), StreamBuffers::NONE, keepalive)
                .expect("a listener");
            let port = listener.local().port();
            let near = dial.dial(at(port)).expect("a connection");
            let far = accepted(&listener);
            assert_eq!(keepalive_of(listener.socket), on, "{keepalive:?}: the port");
            assert_eq!(
                keepalive_of(near.socket),
                on,
                "{keepalive:?}: a dialled stream"
            );
            assert_eq!(
                keepalive_of(far.socket),
                on,
                "{keepalive:?}: an accepted one"
            );
        }
    }

    /// Whether `TCP_NODELAY` is on for `socket`.
    fn nodelay_of(socket: ws::SOCKET) -> bool {
        let mut on: i32 = 0;
        let mut len = core::mem::size_of::<i32>() as i32;
        // SAFETY: `on` and `len` are live and writable, and `len` is `on`'s size.
        let rc = unsafe {
            ws::getsockopt(
                socket,
                ws::IPPROTO_TCP,
                ws::TCP_NODELAY,
                (&mut on as *mut i32).cast(),
                &mut len,
            )
        };
        assert_eq!(rc, 0);
        on != 0
    }

    /// The socket buffer `option` (`SO_SNDBUF`, `SO_RCVBUF`) the system reports of `socket`.
    #[cfg(feature = "stream-socket-buffers")]
    fn buffer_of(socket: ws::SOCKET, option: i32) -> i32 {
        let mut bytes: i32 = 0;
        let mut len = core::mem::size_of::<i32>() as i32;
        // SAFETY: `bytes` and `len` are live and writable, and `len` is `bytes`'s size.
        let rc = unsafe {
            ws::getsockopt(
                socket,
                ws::SOL_SOCKET,
                option,
                (&mut bytes as *mut i32).cast(),
                &mut len,
            )
        };
        assert_eq!(rc, 0, "the system reports the buffer");
        bytes
    }

    /// A dial and a port size their sockets as the endpoint's `#config` states, the system
    /// reporting what it reports of a socket set to the same sizes directly; an endpoint that
    /// states none leaves the system's own, and a value the grammar refuses opens nothing. Turned
    /// red by a dial or a listener that drops the endpoint (`StreamDial::dial_for` and
    /// `listen_for` left to the provided forms, which refuse).
    #[cfg(feature = "stream-socket-buffers")]
    #[test]
    fn a_dial_and_a_port_size_their_sockets_as_the_endpoint_states() {
        const SEND: i32 = 8192;
        const RECEIVE: i32 = 16384;
        let control = open_socket(&at(0), ws::SOCK_STREAM, ws::IPPROTO_TCP).expect("a control");
        assert_eq!(
            set_option(control, ws::SOL_SOCKET, ws::SO_SNDBUF, &SEND),
            Ok(())
        );
        assert_eq!(
            set_option(control, ws::SOL_SOCKET, ws::SO_RCVBUF, &RECEIVE),
            Ok(())
        );
        let (send, receive) = (
            buffer_of(control, ws::SO_SNDBUF),
            buffer_of(control, ws::SO_RCVBUF),
        );
        close(control);

        let port = WindowsTcpListener::bind_sized(
            at(0),
            endpoint_buffers("tcp/127.0.0.1:0#so_sndbuf=8192;so_rcvbuf=16384")
                .expect("the endpoint's buffers"),
        )
        .expect("a sized port");
        assert_eq!(buffer_of(port.socket, ws::SO_RCVBUF), receive);
        let to = port.local();
        let text = std::format!("tcp/127.0.0.1:{}#so_rcvbuf=16384;so_sndbuf=8192", to.port());
        let near = WindowsTcpDial::DEFAULT
            .dial_for(to, DialPeer::of(&text), Some(u64::MAX))
            .expect("a sized dial");
        assert_eq!(buffer_of(near.socket, ws::SO_SNDBUF), send);
        assert_eq!(buffer_of(near.socket, ws::SO_RCVBUF), receive);
        let started = WindowsTcpDial::DEFAULT
            .dial_for(to, DialPeer::of(&text), None)
            .expect("a sized dial begun");
        assert_eq!(buffer_of(started.socket, ws::SO_RCVBUF), receive);
        let plain = WindowsTcpDial::DEFAULT
            .dial_for(to, DialPeer::of("tcp/127.0.0.1:1"), Some(u64::MAX))
            .expect("CONTROL: a dial of an endpoint that states no buffer");
        assert_ne!(
            buffer_of(plain.socket, ws::SO_RCVBUF),
            receive,
            "CONTROL: the system's own buffer differs"
        );
        assert_eq!(
            WindowsTcpDial::DEFAULT
                .dial_for(
                    to,
                    DialPeer::of("tcp/127.0.0.1:1#so_rcvbuf=big"),
                    Some(u64::MAX)
                )
                .err(),
            Some(LinkOpenError::Unsupported)
        );
        wz_runtime_coop::with_heap_link_seams! {
            #[cfg(feature = "alloc")]
            {
                let listened = WindowsTcpDial::DEFAULT
                    .listen_for(at(0), "tcp/127.0.0.1:0#so_rcvbuf=16384")
                    .expect("a sized port through the dial");
                assert_ne!(listened.local().port(), 0);
                assert!(WindowsTcpDial::DEFAULT
                    .listen_for(at(0), "tcp/127.0.0.1:0#so_sndbuf=-1")
                    .is_err());
            }
        }
        drop(port);
    }

    /// A dial of a kind's layer gives each socket it opens the layer where the endpoint states no
    /// buffer, the endpoint's own laid over it key by key, a dial no endpoint names and a port
    /// alike, each read back from the system against a socket set directly; the dial of no layer
    /// is the CONTROL. Turned red by a dial that drops its layer (`layer()` answering `NONE`) or
    /// lays it over the endpoint's own.
    #[cfg(feature = "stream-socket-buffers")]
    #[test]
    fn a_dial_of_a_kinds_layer_sizes_its_sockets_beneath_the_endpoints_own() {
        let systems = |option: i32, bytes: i32| {
            let probe = open_socket(&at(0), ws::SOCK_STREAM, ws::IPPROTO_TCP).expect("a probe");
            assert_eq!(set_option(probe, ws::SOL_SOCKET, option, &bytes), Ok(()));
            let size = buffer_of(probe, option);
            close(probe);
            size
        };
        let (send, receive, endpoints) = (
            systems(ws::SO_SNDBUF, 8192),
            systems(ws::SO_RCVBUF, 16384),
            systems(ws::SO_RCVBUF, 32768),
        );
        let layered = WindowsTcpDial::of_layer(StreamBuffers {
            send: Some(8192),
            receive: Some(16384),
        });
        assert_ne!(layered, WindowsTcpDial::DEFAULT);
        let port = WindowsTcpListener::bind(at(0)).expect("a port");
        let to = port.local();

        let plain = WindowsTcpDial::DEFAULT.dial(to).expect("CONTROL: a dial");
        assert_ne!(
            buffer_of(plain.socket, ws::SO_RCVBUF),
            receive,
            "CONTROL: the system's own buffer differs"
        );
        let near = layered.dial(to).expect("a dial of the layer");
        assert_eq!(buffer_of(near.socket, ws::SO_SNDBUF), send);
        assert_eq!(buffer_of(near.socket, ws::SO_RCVBUF), receive);
        let started = layered.dial_started(to).expect("a dial of the layer begun");
        assert_eq!(buffer_of(started.socket, ws::SO_RCVBUF), receive);
        let unnamed = layered
            .dial_for(to, DialPeer::NONE, Some(u64::MAX))
            .expect("a dial no endpoint names");
        assert_eq!(buffer_of(unnamed.socket, ws::SO_RCVBUF), receive);
        let text = std::format!("tcp/127.0.0.1:{}#so_rcvbuf=32768", to.port());
        let over = layered
            .dial_for(to, DialPeer::of(&text), Some(u64::MAX))
            .expect("a dial of the endpoint over the layer");
        assert_eq!(buffer_of(over.socket, ws::SO_SNDBUF), send, "the layer's");
        assert_eq!(
            buffer_of(over.socket, ws::SO_RCVBUF),
            endpoints,
            "the endpoint's own"
        );
        let over = layered
            .dial_for(to, DialPeer::of(&text), None)
            .expect("a dial of the endpoint over the layer begun");
        assert_eq!(buffer_of(over.socket, ws::SO_RCVBUF), endpoints);
        wz_runtime_coop::with_heap_link_seams! {
            #[cfg(feature = "alloc")]
            {
                let listened = layered.listen(at(0)).expect("a port of the layer");
                assert_ne!(listened.local().port(), 0);
                let listened = layered
                    .listen_for(at(0), "tcp/127.0.0.1:0#so_rcvbuf=32768")
                    .expect("a port of the endpoint over the layer");
                assert_ne!(listened.local().port(), 0);
            }
        }
        drop(port);
    }

    /// A listener on a port the system picked, and that port.
    fn listening() -> (WindowsTcpListener, u16) {
        let listener = WindowsTcpListener::bind(at(0)).expect("a listener");
        let local = listener.local();
        assert_eq!(local.ip(), LOOPBACK);
        assert_ne!(local.port(), 0, "the system's choice is read back");
        (listener, local.port())
    }

    /// The connection `listener` has waiting, polled until it comes.
    fn accepted(listener: &WindowsTcpListener) -> WindowsTcpSocket {
        for _ in 0..200 {
            if let Some(socket) = listener.accepted().expect("a sound listener") {
                return socket;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("no connection arrived");
    }

    /// A stream's receive buffer held small is the one the system reports, where it began larger.
    /// Turned red by a hold that sets another option or none.
    #[test]
    fn a_held_receive_buffer_is_the_one_the_system_reports() {
        const ASKED: i32 = 4096;
        let (near, _far) = pair();
        let reported = |stream: &WindowsTcpSocket| {
            let mut bytes: i32 = 0;
            let mut len = core::mem::size_of::<i32>() as i32;
            // SAFETY: `bytes` and `len` are live and writable, and `len` is `bytes`'s size.
            let rc = unsafe {
                ws::getsockopt(
                    stream.socket,
                    ws::SOL_SOCKET,
                    ws::SO_RCVBUF,
                    (&mut bytes as *mut i32).cast(),
                    &mut len,
                )
            };
            assert_eq!(rc, 0, "the system reports the buffer");
            bytes
        };
        assert!(
            reported(&near) > ASKED,
            "CONTROL: the stream began with a larger buffer"
        );
        assert_eq!(near.hold_receive_buffer(ASKED), Ok(()));
        let held = reported(&near);
        assert!(
            (1..=2 * ASKED).contains(&held),
            "the system holds {held} bytes for a buffer of {ASKED}"
        );
    }

    #[test]
    fn a_connection_names_both_its_ends_and_has_nagle_off() {
        let (near, far) = pair();
        assert_eq!(ip_ends(&near).1, far.local_addr().unwrap());
        assert_eq!(ip_ends(&near).0, far.peer_addr().unwrap());
        assert!(nodelay_of(near.socket));
    }

    /// Needs the host's IPv6 loopback.
    #[test]
    fn an_ipv6_connection_and_listener_name_their_ends_in_their_family() {
        let far = TcpListener::bind((Ipv6Addr::LOCALHOST, 0)).expect("an IPv6 listener");
        let near = WindowsTcpSocket::connect(far.local_addr().unwrap()).expect("a connection");
        let (_taken, from) = far.accept().expect("the far end");
        assert_eq!(ip_ends(&near).1, far.local_addr().unwrap());
        assert_eq!(ip_ends(&near).0, from);

        let listener = WindowsTcpListener::bind(SocketAddr::from((Ipv6Addr::LOCALHOST, 0)))
            .expect("a listener");
        assert!(listener.local().is_ipv6());
        let dialler = TcpStream::connect(listener.local()).expect("a connection");
        let accepted = accepted(&listener);
        assert_eq!(ip_ends(&accepted).1, dialler.local_addr().unwrap());
        assert_eq!(ip_ends(&accepted).0, listener.local());
    }

    #[test]
    fn a_family_the_system_lacks_is_unsupported_and_other_failures_are_not() {
        assert_eq!(
            open_refused(WindowsNetError::Socket(ws::WSAEAFNOSUPPORT)),
            LinkOpenError::Unsupported
        );
        assert_eq!(
            open_refused(WindowsNetError::Socket(ws::WSAEMFILE)),
            LinkOpenError::Exhausted
        );
        assert_eq!(
            open_refused(WindowsNetError::Startup(ws::WSAEINVAL)),
            LinkOpenError::Exhausted
        );
        assert_eq!(
            open_refused(WindowsNetError::Connect(ws::WSAECONNREFUSED)),
            LinkOpenError::Refused
        );
    }

    /// A loopback port that refuses every connect for as long as the value lives: a TCP socket
    /// bound and never listening, which holds the number so no other `bind(:0)` is handed it.
    /// The shape of `wz_runtime_tokio_test_support::refusing_port`, over this module's own Winsock
    /// calls: that crate pulls the tokio runtime, and with it `wz-session-core/alloc`, which feature
    /// unification would put into this crate's no-allocator test build.
    struct RefusingPort {
        socket: ws::SOCKET,
        port: u16,
    }

    impl RefusingPort {
        fn hold() -> Self {
            let socket =
                open_socket(&at(0), ws::SOCK_STREAM, ws::IPPROTO_TCP).expect("a TCP socket");
            let raw = RawAddr::of(at(0));
            // SAFETY: `raw` is a live socket address of the length passed.
            let rc = unsafe { ws::bind(socket, raw.as_ptr(), raw.size()) };
            assert_eq!(rc, 0, "bind without listen");
            let port = name_of(socket, ws::getsockname)
                .expect("the bound number")
                .port();
            Self { socket, port }
        }
    }

    impl Drop for RefusingPort {
        fn drop(&mut self) {
            close(self.socket);
        }
    }

    /// A connect begun without waiting is made once the listener has it, names both its ends from
    /// then on and carries bytes; one to a port nobody listens on is refused, at once or when it is
    /// asked: Windows retries a refused connect for a while, so the refusal comes late.
    #[test]
    fn a_connect_begun_without_waiting_is_made_or_refused_when_asked() {
        use std::time::{Duration, Instant};

        let listener = TcpListener::bind("127.0.0.1:0").expect("a listener");
        let port = listener.local_addr().expect("its port").port();
        let mut near = WindowsTcpSocket::connect_started(at(port)).expect("a connect begun");
        let until = Instant::now() + Duration::from_secs(5);
        while !near.connected().expect("the connect is not refused") {
            assert!(Instant::now() < until, "the connect was never made");
            std::thread::sleep(Duration::from_millis(1));
        }
        let (mut far, _) = listener.accept().expect("the far end");
        assert_eq!(ip_ends(&near).1, listener.local_addr().unwrap());
        assert_eq!(ip_ends(&near).0, far.peer_addr().unwrap());
        near.write_all(b"made")
            .expect("a made connection carries bytes");
        let mut got = [0u8; 4];
        far.read_exact(&mut got).expect("the bytes");
        assert_eq!(&got, b"made");

        let held = RefusingPort::hold();
        match WindowsTcpSocket::connect_started(at(held.port)) {
            Err(WindowsNetError::Connect(e)) => assert_eq!(e, ws::WSAECONNREFUSED),
            Err(other) => panic!("a different error: {other:?}"),
            Ok(mut refused) => {
                let until = Instant::now() + Duration::from_secs(15);
                loop {
                    match refused.connected() {
                        Ok(false) => {
                            assert!(Instant::now() < until, "the refusal never came");
                            std::thread::sleep(Duration::from_millis(1));
                        }
                        Err(WindowsNetError::Connect(e)) => {
                            assert_eq!(e, ws::WSAECONNREFUSED);
                            break;
                        }
                        other => panic!("a connect to a port nobody listens on: {other:?}"),
                    }
                }
            }
        }
    }

    #[test]
    fn a_connection_to_a_port_nobody_listens_on_is_refused() {
        let held = RefusingPort::hold();
        match WindowsTcpSocket::connect(at(held.port)) {
            Err(WindowsNetError::Connect(e)) => assert_eq!(e, ws::WSAECONNREFUSED),
            Err(other) => panic!("a different error: {other:?}"),
            Ok(_) => panic!("nothing listens there"),
        }
    }

    #[test]
    fn writes_arrive_in_order_as_one_stream() {
        let (near, mut far) = pair();
        let parts: [&[u8]; 4] = [b"\x03\x00", b"abc", b"", b"de"];
        for part in parts {
            near.write_all(part).expect("a send");
        }
        let mut got = [0u8; 7];
        far.read_exact(&mut got).expect("the bytes");
        assert_eq!(&got, b"\x03\x00abcde");
    }

    #[test]
    fn a_large_send_is_written_whole() {
        let (near, mut far) = pair();
        let big = std::vec![0x5au8; 4 << 20];
        let reader = std::thread::spawn(move || {
            let mut got = std::vec::Vec::new();
            far.read_to_end(&mut got).expect("the bytes");
            got.len()
        });
        near.write_all(&big[..1]).expect("a send of one byte");
        near.write_all(&big[1..])
            .expect("a send of the rest of four MiB, waiting for room");
        near.shutdown();
        assert_eq!(reader.join().expect("the reader"), big.len());
    }

    /// A write that does not wait takes what the stream has room for and says how much: all of a
    /// write to a stream with room, in order, and nothing once the peer has stopped reading and
    /// the stacks hold all they will (`WSAEWOULDBLOCK`), which it answers at once where the write
    /// that waits would wait for the peer.
    #[test]
    fn a_write_that_does_not_wait_takes_what_the_stream_has_room_for() {
        let (near, mut far) = pair();
        assert_eq!(
            near.write(b"hello"),
            Ok(5),
            "a stream with room takes it all"
        );
        let mut got = [0u8; 5];
        far.read_exact(&mut got).expect("the far end reads");
        assert_eq!(&got, b"hello");
        let chunk = [0x5au8; 1024];
        let mut written = 0usize;
        loop {
            match near.write(&chunk) {
                Ok(0) => break,
                Ok(n) => written += n,
                other => panic!("a write to a sound stream: {other:?}"),
            }
            assert!(
                written < 256 << 20,
                "the stream took {written} bytes and never filled"
            );
        }
        assert!(written > 0, "the stream took bytes before it filled");
    }

    #[test]
    fn a_read_takes_what_is_queued_and_says_nothing_yet_without_blocking() {
        let (mut near, mut far) = pair();
        let mut buf = [0u8; 16];
        assert_eq!(near.try_read(&mut buf), Ok(None));
        far.write_all(b"hello").expect("a write");
        assert_eq!(read_exactly(&mut near, 5), b"hello");
        assert_eq!(near.try_read(&mut buf), Ok(None), "and then nothing");
    }

    /// A read asks the stream once, with no poll before it: the socket does not block, so a read
    /// of nothing is the stream's own answer and a read of what is queued takes it in the one
    /// call. Two reads and a wait here make one poll, the wait's, where a poll before each read
    /// made three. The CONTROL is the wait, which polls.
    #[test]
    fn a_read_asks_the_stream_with_no_poll_before_it() {
        let (mut near, mut far) = pair();
        let mut buf = [0u8; 16];
        let polls = super::super::readable_polls();
        assert_eq!(near.try_read(&mut buf), Ok(None), "nothing queued yet");
        assert_eq!(
            super::super::readable_polls(),
            polls,
            "a read of nothing polls nothing"
        );
        far.write_all(b"hello").expect("a write");
        near.wait_readable(1000);
        assert_eq!(
            super::super::readable_polls(),
            polls + 1,
            "CONTROL: the wait polls"
        );
        let got = near
            .try_read(&mut buf)
            .expect("no error")
            .expect("the wait said bytes are queued");
        assert!(
            got > 0 && buf[..got] == b"hello"[..got],
            "{:?}",
            &buf[..got]
        );
        assert_eq!(
            super::super::readable_polls(),
            polls + 1,
            "the read of what is queued polls nothing"
        );
    }

    #[test]
    fn the_peer_closing_the_stream_is_a_read_of_nothing() {
        let (mut near, far) = pair();
        drop(far);
        near.wait_readable(1000);
        let mut buf = [0u8; 16];
        assert_eq!(near.try_read(&mut buf), Ok(Some(0)));
    }

    #[test]
    fn a_shutdown_is_the_end_of_the_stream_at_the_peer() {
        let (near, mut far) = pair();
        near.shutdown();
        let mut buf = [0u8; 16];
        assert_eq!(far.read(&mut buf).expect("a read"), 0);
    }

    #[test]
    fn an_accept_with_no_connection_waiting_answers_at_once() {
        let (listener, _) = listening();
        for _ in 0..3 {
            assert!(matches!(listener.accepted(), Ok(None)));
        }
    }

    /// An accepted socket inherits the listener's non-blocking mode on Windows and keeps it: its
    /// reads do not wait, and the write that waits still writes a MiB whole, waiting for room as
    /// the far end reads.
    #[test]
    fn an_accepted_connection_is_a_stream_in_both_directions_and_its_reads_do_not_block() {
        let (listener, port) = listening();
        let mut far = TcpStream::connect(("127.0.0.1", port)).expect("a connection");
        let mut near = accepted(&listener);
        assert_eq!(ip_ends(&near).0, at(port));
        assert_eq!(ip_ends(&near).1, far.local_addr().unwrap());
        assert!(nodelay_of(near.socket));
        let mut buf = [0u8; 16];
        assert_eq!(near.try_read(&mut buf), Ok(None));
        far.write_all(b"hello").expect("a write");
        assert_eq!(read_exactly(&mut near, 5), b"hello");
        let big = std::vec![0x17u8; 1 << 20];
        let reader = std::thread::spawn(move || {
            let mut got = std::vec![0u8; 1 << 20];
            far.read_exact(&mut got).expect("the bytes");
            got
        });
        near.write_all(&big)
            .expect("a send of one MiB that waits for room");
        assert_eq!(reader.join().expect("the reader"), big);
    }

    #[test]
    fn a_connection_closed_before_it_is_taken_still_comes_and_reads_as_ended() {
        let (listener, port) = listening();
        drop(TcpStream::connect(("127.0.0.1", port)).expect("a connection"));
        let mut near = accepted(&listener);
        near.wait_readable(1000);
        let mut buf = [0u8; 16];
        assert_eq!(near.try_read(&mut buf), Ok(Some(0)));
    }

    #[test]
    fn a_closed_listener_frees_its_port_for_the_next() {
        let (listener, port) = listening();
        let far = TcpStream::connect(("127.0.0.1", port)).expect("a connection");
        let near = accepted(&listener);
        drop(listener);
        drop(near);
        drop(far);
        WindowsTcpListener::bind(at(port)).expect("the closed connections do not hold the port");
    }

    wz_runtime_coop::with_heap_link_seams! {
        /// A wait for room on the handle the stream names answers as the socket's own wait does:
        /// it has room while the stream takes bytes, and none once the peer has stopped reading.
        #[test]
        fn a_wait_for_room_on_the_streams_handle_answers_as_the_socket_does() {
            use wz_runtime_coop::session_drive::LinkWaits;
            let (near, _far) = pair();
            let on = near.room_wait().expect("the stream's handle");
            let waits = super::super::WindowsWaits::holding(8);
            assert!(waits.wait_room(on, 1_000), "an empty stream takes bytes");
            let chunk = [0x5au8; 1024];
            let mut written = 0usize;
            while near.wait_writable(1_000).0 {
                written += near
                    .write(&chunk)
                    .expect("a write the stream said it would take");
                assert!(
                    written < 256 << 20,
                    "the stream took {written} bytes and never filled"
                );
            }
            assert!(
                !waits.wait_room(on, 1_000),
                "a wait on the handle sees the stream full as the socket does"
            );
        }

        /// A write to a stream the session's waits hold, once its stacks are full, stands for what
        /// Winsock has no room for; the waits for room end at its completion as the far end reads,
        /// and every byte arrives in order, with no poll for room on this thread. CONTROL: with no
        /// reader, a write stands within the bytes the stacks can hold. Turned red by a write that
        /// leaves nothing standing (`write_posted` answering in the call alone), which never stands,
        /// or whose waits poll for room.
        #[test]
        fn a_write_larger_than_the_send_buffer_completes_whole_with_no_poll() {
            use wz_runtime_coop::session_drive::{LinkWait, LinkWaits, WaitOn};
            // A whole count of the pattern's period, so the byte at each offset of the stream is
            // that offset's place in the period, whichever part of the chunk a write starts at.
            const PERIOD: usize = 251;
            const CHUNK: usize = PERIOD * 4096;
            // Declared before the stream, so it outlives any write standing on it.
            let chunk: std::vec::Vec<u8> = (0..CHUNK).map(|at| (at % PERIOD) as u8).collect();
            let (near, mut far) = pair();
            let waits = super::super::WindowsWaits::holding(8);
            waits.attach(WaitOn::Socket(near.socket));
            let polls = super::super::writable_polls();
            // Winsock takes a whole send in the call while its stacks have room: with no reader,
            // they fill, and the next write stands.
            let mut taken = 0usize;
            loop {
                // SAFETY: the rest of the chunk is handed again until the write standing for it
                // is taken, nothing else is written meanwhile, and the chunk outlives the stream.
                match unsafe { near.write_posted(&chunk[taken % CHUNK..]) }.expect("a sound stream")
                {
                    Some(n) if n > 0 => taken += n,
                    Some(_) => panic!("a write to a full stream left nothing standing"),
                    None => break,
                }
                assert!(
                    taken < 256 << 20,
                    "CONTROL: the stream took {taken} bytes and no write stood"
                );
            }
            let total = taken + (CHUNK - taken % CHUNK) + 8 * CHUNK;
            let reader = std::thread::spawn(move || {
                let mut got = std::vec![0u8; total];
                far.read_exact(&mut got).expect("the bytes");
                got.iter()
                    .enumerate()
                    .all(|(at, byte)| usize::from(*byte) == at % PERIOD)
            });
            while taken < total {
                // SAFETY: as above; `total` ends at the chunk's end, so each write's part of the
                // chunk lies within it.
                match unsafe { near.write_posted(&chunk[taken % CHUNK..]) }.expect("a sound stream")
                {
                    Some(n) if n > 0 => taken += n,
                    _ => {
                        waits.wait_ready(
                            &mut [LinkWait::room(WaitOn::Socket(near.socket))],
                            5_000_000,
                        );
                    }
                }
            }
            assert!(reader.join().expect("the reader"), "every byte, in order");
            assert_eq!(super::super::writable_polls(), polls, "no poll for room");
        }

        /// A wait for room on a stream whose write stands ends at that write's completion and not at
        /// a look: while the far end reads nothing it lasts the time it was asked for, and once the
        /// far end reads it ends with the room, which a wait for input alone does not take for input.
        /// Turned red by a wait that looks for room where a write stands (`WindowsWaits::waited`),
        /// which ends within a millisecond, or by a send's completion marked as input
        /// (`Port::mark_taken`).
        #[test]
        fn a_wait_for_room_ends_at_the_writes_completion_and_not_at_a_look() {
            use std::time::{Duration, Instant};
            use wz_runtime_coop::session_drive::{LinkWait, LinkWaits, WaitOn};
            let chunk = std::vec![0x3cu8; 1 << 20];
            let (mut near, mut far) = pair();
            let waits = super::super::WindowsWaits::holding(8);
            let on = WaitOn::Socket(near.socket);
            waits.attach(on);
            let mut at = 0usize;
            let mut sent = 0usize;
            loop {
                // SAFETY: as in the test above; `chunk` outlives every write, which the last
                // call below takes.
                match unsafe { near.write_posted(&chunk[at..]) }.expect("a sound stream") {
                    None => break,
                    Some(n) => {
                        sent += n;
                        at = (at + n) % chunk.len();
                    }
                }
                assert!(sent < 256 << 20, "the stream took {sent} bytes and never filled");
            }
            let room = |timeout_us| waits.wait_ready(&mut [LinkWait::room(on)], timeout_us);
            let started = Instant::now();
            assert_eq!(room(50_000), 0, "the far end reads nothing: no room");
            assert!(
                started.elapsed() >= Duration::from_millis(40),
                "the wait lasted its time, not a look: {:?}",
                started.elapsed()
            );
            let total = sent + (chunk.len() - at);
            // The far end is handed back, not closed: its close would end a receive of no bytes
            // here, which is input.
            let reader = std::thread::spawn(move || {
                let mut got = std::vec![0u8; total];
                far.read_exact(&mut got).expect("the bytes");
                (got.len(), far)
            });
            let started = Instant::now();
            assert_eq!(room(5_000_000), 1, "the write's completion is the room");
            assert!(started.elapsed() < Duration::from_secs(4));
            let mut buf = [0u8; 16];
            assert_eq!(near.try_read(&mut buf), Ok(None), "nothing came");
            assert_eq!(
                waits.wait_ready(&mut [LinkWait::input(on)], 20_000),
                0,
                "a completed write is not input"
            );
            // SAFETY: the bytes the write stood for, handed again.
            let taken = unsafe { near.write_posted(&chunk[at..]) };
            assert_eq!(taken, Ok(Some(chunk.len() - at)), "the write took what it stood for");
            let (read, _far) = reader.join().expect("the reader");
            assert_eq!(read, total);
        }

        /// A link closed on one thread while another reads it has one receive on its socket at a
        /// time: the close leaves the peer to the reader, which reads it to its end once the close
        /// is under way. A second reach of the socket's receive is refused before Winsock is
        /// called (`posted::reads_under_way`) and ends the test. CONTROL: the reader's first look
        /// leaves a receive standing before the close begins. Bounded whatever happens: 4 closes
        /// one after another, each of a listener and a connection's two ends, one port and one
        /// thread, and at most `LOOKS` looks of the reader; the socket holds one receive. Turned red
        /// by a close that reads its link's socket (`StreamFlow::close_turn`).
        #[cfg(feature = "ws")]
        #[test]
        fn a_close_beside_a_links_reader_leaves_one_receive_at_a_time() {
            use core::sync::atomic::{AtomicBool, Ordering};
            use std::sync::mpsc::sync_channel;
            use std::time::Duration;
            use wz_runtime_coop::link_body::LinkBody;
            use wz_runtime_coop::link_storage::{RxRegion, TxRegion};
            use wz_runtime_coop::session_drive::{
                CloseTurn, LinkWaits, PostedRead, SessionDatagramLink, WaitOn,
            };
            use wz_runtime_coop::stream_link::link_over;

            use super::super::posted::reads_under_way::refused;

            const CLOSES: usize = 4;
            const LOOKS: usize = 200;
            type Link = LinkBody<wz_runtime_coop::erased_socket::OneStream<WindowsTcpSocket>>;

            /// The link as its closer reaches it beside its reader.
            struct Closer<'a>(&'a Link);
            // SAFETY: the closer makes a close's turns alone, which reach the link's send half
            // under its hold and nothing of its read side, as a session's close does.
            unsafe impl Send for Closer<'_> {}

            impl Closer<'_> {
                fn turn(&self, now_us: u64) -> CloseTurn {
                    self.0.close_turn(now_us)
                }
            }

            /// Tells the reader to end as it drops, by a panic of the closer's too.
            struct Over<'a>(&'a AtomicBool);
            impl Drop for Over<'_> {
                fn drop(&mut self) {
                    self.0.store(true, Ordering::Release);
                }
            }

            let before = refused();
            for _ in 0..CLOSES {
                let (near, mut far) = pair();
                let socket = near.socket;
                let waits = super::super::WindowsWaits::holding(2);
                waits.attach(WaitOn::Socket(socket));
                let link: Link = link_over(
                    near,
                    RxRegion::own(std::vec![0u8; 4096]),
                    TxRegion::heap(2, 2048),
                )
                .expect("the place holds the socket's type")
                .into();
                let link = link.waited_by_owner();
                let over = AtomicBool::new(false);
                let (reads, reading) = sync_channel::<()>(1);
                std::thread::scope(|threads| {
                    let closer = Closer(&link);
                    let over = &over;
                    let closing = threads.spawn(move || {
                        let _over = Over(over);
                        reading
                            .recv_timeout(Duration::from_secs(5))
                            .expect("the reader reads");
                        for turn in 0..16 {
                            assert_ne!(closer.turn(turn), CloseTurn::Held);
                            std::thread::yield_now();
                        }
                    });
                    link.recv_with(&mut |_| panic!("the peer sent nothing"));
                    assert_eq!(
                        super::super::posted::Posted::stream(socket).standing(),
                        PostedRead::Pending,
                        "CONTROL"
                    );
                    reads.send(()).expect("the closer waits");
                    for _ in 0..LOOKS {
                        if over.load(Ordering::Acquire) || refused() != before {
                            break;
                        }
                        link.recv_with(&mut |_| panic!("the peer sent nothing"));
                    }
                    closing.join().expect("the closer");
                });
                assert_eq!(refused(), before, "one reader of the socket at a time");
                let mut end = [0u8; 16];
                far.set_read_timeout(Some(Duration::from_secs(5)))
                    .expect("a read timeout");
                assert_eq!(far.read(&mut end).expect("the link's end"), 0);
                drop(far);
                let ended = (16..16 + LOOKS as u64)
                    .any(|turn| link.read_out_turn(turn, true) == CloseTurn::Ended);
                assert!(ended, "the reader read the peer to its end");
            }
        }

        /// Write `chunk` round to `near` until a send stands: the bytes taken before it, and where
        /// in the chunk the bytes it stands for start.
        fn stand_a_send(near: &WindowsTcpSocket, chunk: &[u8]) -> (usize, usize) {
            let mut at = 0usize;
            let mut sent = 0usize;
            loop {
                // SAFETY: the bytes a send stands for are handed again by the caller's next write,
                // and `chunk` outlives the stream.
                match unsafe { near.write_posted(&chunk[at..]) }.expect("a sound stream") {
                    None => return (sent, at),
                    Some(n) => {
                        sent += n;
                        at = (at + n) % chunk.len();
                    }
                }
                assert!(sent < 256 << 20, "the stream took {sent} bytes and never filled");
            }
        }

        /// Read `total` bytes off `far` on a thread of its own, which hands back what the read
        /// ended with (the system's code of a failure) and the far end, not closed.
        fn read_on_a_thread(
            mut far: TcpStream,
            total: usize,
        ) -> std::thread::JoinHandle<(Result<(), Option<i32>>, TcpStream)> {
            far.set_read_timeout(Some(std::time::Duration::from_secs(10)))
                .expect("a read timeout");
            std::thread::spawn(move || {
                let mut got = std::vec![0u8; total];
                let read = far.read_exact(&mut got).map_err(|error| error.raw_os_error());
                (read, far)
            })
        }

        /// A send left standing completes whole once the far end reads, whichever thread posted
        /// it: one that lives on (CONTROL) or one that ended while it stood. The connection
        /// stands after, with no abort here (`WSAECONNABORTED`) and none at the far end. Turned
        /// red by a send that the end of the thread that posted it cancels, which completes as
        /// aborted (`WSA_OPERATION_ABORTED`) and aborts the connection.
        #[test]
        fn a_standing_send_outlives_the_thread_that_posted_it() {
            use wz_runtime_coop::session_drive::{LinkWait, LinkWaits, WaitOn};
            for ended in [false, true] {
                let chunk = std::vec![0x3cu8; 1 << 20];
                let (mut near, far) = pair();
                let waits = super::super::WindowsWaits::holding(8);
                let on = WaitOn::Socket(near.socket);
                waits.attach(on);
                let (sent, at) = if ended {
                    std::thread::scope(|scope| {
                        scope
                            .spawn(|| stand_a_send(&near, &chunk))
                            .join()
                            .expect("the writer")
                    })
                } else {
                    stand_a_send(&near, &chunk)
                };
                // Time for whatever the end of the writer's thread does to the send.
                std::thread::sleep(std::time::Duration::from_millis(200));
                let total = sent + (chunk.len() - at);
                let reader = read_on_a_thread(far, total);
                assert_eq!(
                    waits.wait_ready(&mut [LinkWait::room(on)], 5_000_000),
                    1,
                    "ended {ended}: the send's completion is the room"
                );
                // SAFETY: the bytes the send stood for, handed again.
                let taken = unsafe { near.write_posted(&chunk[at..]) };
                assert_eq!(
                    taken,
                    Ok(Some(chunk.len() - at)),
                    "ended {ended}: the send took what it stood for"
                );
                let (read, _far) = reader.join().expect("the reader");
                assert_eq!(read, Ok(()), "ended {ended}: every byte arrived");
                let mut buf = [0u8; 16];
                assert_eq!(
                    near.try_read(&mut buf),
                    Ok(None),
                    "ended {ended}: the connection stands"
                );
            }
        }

        /// A send left standing on a live connection and cancelled leaves the connection
        /// standing: the far end reads what the stack took, the bytes before the send at least,
        /// and then nothing, neither a reset nor the end of the stream, and nothing fails here.
        /// Turned red by a system that aborts the connection when a send is cancelled.
        #[test]
        fn a_cancelled_standing_send_leaves_the_connection_standing() {
            use wz_runtime_coop::session_drive::{LinkWaits, WaitOn};
            let chunk = std::vec![0x3cu8; 1 << 20];
            let (mut near, mut far) = pair();
            let waits = super::super::WindowsWaits::holding(8);
            waits.attach(WaitOn::Socket(near.socket));
            let (sent, _) = stand_a_send(&near, &chunk);
            assert!(near.end_posted_write(), "the cancelled send ended in time");
            far.set_read_timeout(Some(std::time::Duration::from_secs(2)))
                .expect("a read timeout");
            let mut buf = std::vec![0u8; 1 << 16];
            let mut read = 0usize;
            let far_saw = loop {
                match far.read(&mut buf) {
                    Ok(0) => break Ok(0),
                    Ok(n) => read += n,
                    Err(error) => break Err(error.raw_os_error()),
                }
            };
            let near_saw = (0..50)
                .find_map(|_| {
                    near.wait_readable(10);
                    near.try_read(&mut buf[..16]).err()
                })
                .map(|error| error.code());
            std::println!(
                "after the cancel: the far end read {read} of {sent} bytes, then {far_saw:?}; \
                 here {near_saw:?}"
            );
            assert!(read >= sent, "the far end read what was taken before the send");
            assert_eq!(
                far_saw,
                Err(Some(ws::WSAETIMEDOUT)),
                "neither a reset nor the end of the stream at the far end"
            );
            assert_eq!(near_saw, None, "nothing failed here");
        }

        /// A stream an owner's set let go of while a send of it stood stays on the owner's port
        /// until that send ended, which nothing cancels, and is back on its session's port at the
        /// session's first look after, with no write of the link: every byte arrives and the send
        /// is taken whole. CONTROL: the set moved it off the session's port, and while the far end
        /// reads nothing it is not back. Turned red by a let-go that leaves the stream on the
        /// owner's port for good when the move is refused for the send standing, or by a return
        /// that waits for the link's next write.
        #[cfg(feature = "owner-ports")]
        #[test]
        fn a_stream_let_go_of_while_its_send_stands_goes_back_to_its_sessions_port() {
            use std::time::{Duration, Instant};
            use wz_runtime_coop::session_drive::{LinkWait, LinkWaits, ReadySet, WaitOn};
            let chunk = std::vec![0x3cu8; 1 << 20];
            let (near, far) = pair();
            let waits = super::super::WindowsWaits::holding(8);
            let on = WaitOn::Socket(near.socket);
            waits.attach(on);
            let port = waits.port.as_ref().expect("a port");
            let set = super::super::posted::OwnerSet::made()
                .expect("this host moves sockets between ports");
            assert!(set.hold(on, 7, true), "CONTROL: the set holds it");
            assert!(!port.holds(near.socket), "CONTROL: off the session's port");
            let (sent, at) = stand_a_send(&near, &chunk);
            set.let_go(on);
            waits.wait(&[LinkWait::input(on)], 20_000);
            assert!(
                !port.holds(near.socket),
                "CONTROL: not back while the send stands"
            );
            let reader = read_on_a_thread(far, sent + (chunk.len() - at));
            let started = Instant::now();
            while !port.holds(near.socket) && started.elapsed() < Duration::from_secs(5) {
                waits.wait(&[LinkWait::input(on)], 10_000);
            }
            assert!(
                port.holds(near.socket),
                "back on the session's port once its send ended, with no write"
            );
            // SAFETY: the bytes the send stood for, handed again.
            let taken = unsafe { near.write_posted(&chunk[at..]) };
            assert_eq!(
                taken,
                Ok(Some(chunk.len() - at)),
                "the send was not cancelled"
            );
            let (read, _far) = reader.join().expect("the reader");
            assert_eq!(read, Ok(()), "every byte arrived");
        }

        /// A stream returning to its session's port reads what the far end sent meanwhile, in the
        /// call, with nothing lost: its session's wait looks at it and its read takes the bytes
        /// while its send still stands. CONTROL: it is off the session's port with its send
        /// standing. Turned red by a returning stream that posts its receive on the owner's port,
        /// which no wait of its session dequeues, so the bytes never reach its read.
        #[cfg(feature = "owner-ports")]
        #[test]
        fn a_returning_stream_reads_what_comes_meanwhile() {
            use std::time::{Duration, Instant};
            use wz_runtime_coop::session_drive::{LinkWait, LinkWaits, ReadySet, WaitOn};
            const SAID: &[u8] = b"meanwhile";
            // Declared before the stream, which may read into it until it goes.
            let mut buf = [0u8; 64];
            let chunk = std::vec![0x3cu8; 1 << 20];
            let (near, mut far) = pair();
            let waits = super::super::WindowsWaits::holding(8);
            let on = WaitOn::Socket(near.socket);
            waits.attach(on);
            let port = waits.port.as_ref().expect("a port");
            let set = super::super::posted::OwnerSet::made()
                .expect("this host moves sockets between ports");
            assert!(set.hold(on, 9, true), "CONTROL: the set holds it");
            let (sent, at) = stand_a_send(&near, &chunk);
            set.let_go(on);
            assert!(!port.holds(near.socket), "CONTROL: returning");
            far.write_all(SAID).expect("the far end writes");
            let mut got = std::vec::Vec::new();
            let started = Instant::now();
            while got.len() < SAID.len() && started.elapsed() < Duration::from_secs(5) {
                waits.wait(&[LinkWait::input(on)], 10_000);
                // SAFETY: `buf` is handed to every read and outlives the stream.
                match unsafe { near.read_posted_by(wz_runtime_coop::read_right::ReadRight::of_one_socket(), &mut buf) } {
                    Ok(Some(n)) => {
                        assert_ne!(n, 0, "the stream ended");
                        got.extend_from_slice(&buf[..n]);
                    }
                    Ok(None) => {}
                    Err(error) => panic!("the read failed: {error:?}"),
                }
            }
            assert_eq!(got, SAID, "what came meanwhile, whole");
            assert!(
                !port.holds(near.socket),
                "read while the send still stood"
            );
            let reader = read_on_a_thread(far, sent + (chunk.len() - at));
            let started = Instant::now();
            while !port.holds(near.socket) && started.elapsed() < Duration::from_secs(5) {
                waits.wait(&[LinkWait::input(on)], 10_000);
            }
            // SAFETY: the bytes the send stood for, handed again.
            let taken = unsafe { near.write_posted(&chunk[at..]) };
            assert_eq!(taken, Ok(Some(chunk.len() - at)), "the send went whole");
            let (read, _far) = reader.join().expect("the reader");
            assert_eq!(read, Ok(()), "every byte arrived");
        }
    }
}
