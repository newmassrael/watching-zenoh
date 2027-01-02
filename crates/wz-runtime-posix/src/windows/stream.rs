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
//! holds, before it connects or binds, as the POSIX half's do, and with `link-socket-place` they
//! place it as the endpoint states (`SocketPlace`): marked, and a dial's bound to the address it
//! leaves from. Winsock binds no socket to a device, so a NIC is passed over and told.

use core::ffi::c_int;
use core::net::{IpAddr, Ipv4Addr, SocketAddr};
use core::sync::atomic::{AtomicU32, Ordering};

use windows_sys::Win32::Networking::WinSock as ws;
use wz_runtime_coop::session_drive::LinkProto;
use wz_runtime_coop::socket_place::SocketPlace;
#[cfg(feature = "stream-socket-buffers")]
use wz_runtime_coop::stream_link::endpoint_buffers;
use wz_runtime_coop::stream_link::{
    DialPeer, StreamDial, StreamEnds, StreamListen, StreamSocket, Taken, WriteWake,
};
use wz_runtime_coop::ClockSource;
use wz_session_core::link::LinkCause;
use wz_session_core::locator_grammar::StreamBuffers;
use wz_session_core::policy::TcpKeepalive;
use wz_session_core::policy_binding::PolicyValue;
use wz_session_core::transport_refusal::LinkOpenError;

use crate::windows_arith::TakenByPeer;

use super::{
    bound_at, close_as, keep_from_children, last_error, name_of, open_socket, poll_readable,
    set_flag, set_nonblocking, set_option, thread_id, RawAddr, WindowsNetError,
};

/// Size `socket`'s two buffers as `buffers` states, the send buffer first, before it binds or
/// connects, as upstream's tcp link sizes its socket
/// (`io/zenoh-link-commons/src/tcp.rs` @ `socket.set_send_buffer_size(size)?;`). A size past an
/// `int` is asked as the widest one. A datagram socket is sized by it too
/// (`super::net::WindowsUdpSocket`).
pub(crate) fn size_buffers(
    socket: ws::SOCKET,
    buffers: StreamBuffers,
) -> Result<(), WindowsNetError> {
    for (name, size) in [
        (ws::SO_SNDBUF, buffers.send),
        (ws::SO_RCVBUF, buffers.receive),
    ] {
        if let Some(size) = size {
            let bytes = i32::try_from(size).unwrap_or(i32::MAX);
            set_option(socket, ws::SOL_SOCKET, name, &bytes).map_err(WindowsNetError::Buffer)?;
            #[cfg(feature = "stream-socket-buffers")]
            tell_capped(socket, name, bytes);
        }
    }
    Ok(())
}

/// Tell the process's diagnostics where Winsock holds fewer than the `asked` bytes in the buffer
/// `name` of `socket`, having answered success.
#[cfg(feature = "stream-socket-buffers")]
fn tell_capped(socket: ws::SOCKET, name: i32, asked: i32) {
    let mut held: i32 = 0;
    let mut len = core::mem::size_of::<i32>() as i32;
    // SAFETY: `held` and `len` are live and writable, and `len` is `held`'s size.
    let rc = unsafe {
        ws::getsockopt(
            socket,
            ws::SOL_SOCKET,
            name,
            (&mut held as *mut i32).cast(),
            &mut len,
        )
    };
    if rc == 0 && held < asked {
        let key = if name == ws::SO_RCVBUF {
            wz_session_core::locator_grammar::SO_RCVBUF_KEY
        } else {
            wz_session_core::locator_grammar::SO_SNDBUF_KEY
        };
        wz_session_core::diag_warn!(
            "`{key}` asks for {asked} bytes and the system gave the socket {held}"
        );
    }
}

/// Give `socket`, one of `at`'s family, the options its endpoint and its kind state before it binds or
/// connects: the two buffers (`size_buffers`) and `place`'s mark, its NIC passed over.
#[inline(always)]
fn stated_options(
    socket: ws::SOCKET,
    at: &SocketAddr,
    buffers: StreamBuffers,
    place: &SocketPlace<'_>,
) -> Result<(), WindowsNetError> {
    #[cfg(feature = "link-socket-place")]
    if let Some(iface) = place.iface() {
        wz_runtime_coop::socket_place::tell_unbound(iface);
    }
    size_buffers(socket, buffers)?;
    #[cfg(feature = "link-socket-place")]
    if let Some(class) = place.mark() {
        if !super::net::set_traffic_class(socket, at.is_ipv4(), class)? {
            wz_runtime_coop::socket_place::tell_unmarked(at.is_ipv4());
        }
    }
    #[cfg(not(feature = "link-socket-place"))]
    let _ = (at, place);
    Ok(())
}

/// Bind `socket` to `at`.
fn bind_at(socket: ws::SOCKET, at: SocketAddr) -> Result<(), WindowsNetError> {
    let raw = RawAddr::of(at);
    // SAFETY: `raw` is a live socket address of the length passed.
    if unsafe { ws::bind(socket, raw.as_ptr(), raw.size()) } != 0 {
        return Err(WindowsNetError::Bind(last_error()));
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
    /// The bytes the stack was handed, those of a send left standing among them: a count that wraps.
    handed: AtomicU32,
    /// What the peer took of them.
    taken: TakenByPeer,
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
        // As is a mark the system refuses.
        #[cfg(feature = "link-socket-place")]
        WindowsNetError::MulticastOption(_) => LinkOpenError::Unsupported,
        _ => LinkOpenError::Refused,
    }
}

/// [`open_refused`] of a dial, told with the number Winsock refused it by.
fn dial_refused(error: WindowsNetError) -> LinkOpenError {
    open_refused(error).told_by(|| cause_of(error))
}

/// Why a call that failed so came to no link, as a program is told it.
fn cause_of(error: WindowsNetError) -> LinkCause {
    crate::group::CallFailure::code(&error).map_or(LinkCause::UNSTATED, LinkCause::of_os_error)
}

wz_runtime_coop::with_heap_link_seams! {
/// [`open_refused`] of a port listened on, with the code the system left for the log to tell.
fn listen_refused(error: WindowsNetError) -> LinkOpenError {
    open_refused(error).with_code(crate::group::CallFailure::code(&error))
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
            handed: AtomicU32::new(0),
            taken: TakenByPeer::new(),
        };
        size_buffers(socket, buffers)?;
        set_flag(socket, ws::IPPROTO_TCP, ws::TCP_NODELAY).map_err(WindowsNetError::NoDelay)?;
        keep_alive(socket, keepalive)?;
        let peer = RawAddr::of(to);
        // SAFETY: `peer` is a live socket address of the length passed.
        if unsafe { ws::connect(socket, peer.as_ptr(), peer.size()) } != 0 {
            return Err(WindowsNetError::Connect(last_error()));
        }
        set_nonblocking(socket).map_err(WindowsNetError::NonBlocking)?;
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
        Self::connect_started_placed(to, buffers, keepalive, SocketPlace::NONE)
    }

    /// [`Self::connect_started_with`] over a socket placed as `place` states: marked, and leaving
    /// from its address, each where it states one.
    pub fn connect_started_placed(
        to: SocketAddr,
        buffers: StreamBuffers,
        keepalive: TcpKeepalive,
        place: SocketPlace<'_>,
    ) -> Result<Self, WindowsNetError> {
        let socket = open_socket(&to, ws::SOCK_STREAM, ws::IPPROTO_TCP)?;
        // Owned from here, so an early return closes it.
        let this = Self {
            socket,
            local: to,
            peer: to,
            posted: super::Standing::stream(socket),
            handed: AtomicU32::new(0),
            taken: TakenByPeer::new(),
        };
        stated_options(socket, &to, buffers, &place)?;
        set_flag(socket, ws::IPPROTO_TCP, ws::TCP_NODELAY).map_err(WindowsNetError::NoDelay)?;
        keep_alive(socket, keepalive)?;
        set_nonblocking(socket).map_err(WindowsNetError::NonBlocking)?;
        if let Some(local) = place.local() {
            bind_at(socket, local)?;
        }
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

    /// Whether the connection begun without waiting has ended, made or refused: `select` with no
    /// wait, which names a refused connect in its exception set on every Windows (`WSAPoll`
    /// reports one only from Windows 10 2004 on).
    fn connect_ended(&self) -> (bool, bool) {
        self.connect_ended_within(0)
    }

    /// [`Self::connect_ended`], waiting up to `wait_us` for the connection to end; `u64::MAX`
    /// bounds no wait.
    fn connect_ended_within(&self, wait_us: u64) -> (bool, bool) {
        super::select_to_write(self.socket, wait_us)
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

    /// The buffers a socket of this dial for `endpoint` is given: what it states over the kind's
    /// layer.
    #[cfg(feature = "stream-socket-buffers")]
    fn buffers_for(&self, endpoint: &str) -> Result<StreamBuffers, LinkOpenError> {
        Ok(endpoint_buffers(endpoint)?.over(self.layer))
    }

    /// See the form of this function with `stream-socket-buffers`: a build that sizes no socket
    /// reads no endpoint's buffers.
    #[cfg(not(feature = "stream-socket-buffers"))]
    fn buffers_for(&self, endpoint: &str) -> Result<StreamBuffers, LinkOpenError> {
        let _ = endpoint;
        Ok(self.layer())
    }
}

impl StreamDial for WindowsTcpDial {
    type Stream = WindowsTcpSocket;

    fn dial(&self, to: SocketAddr) -> Result<WindowsTcpSocket, LinkOpenError> {
        WindowsTcpSocket::connect_with(to, self.layer(), self.keepalive).map_err(dial_refused)
    }

    fn dial_started(&self, to: SocketAddr) -> Result<WindowsTcpSocket, LinkOpenError> {
        WindowsTcpSocket::connect_started_with(to, self.layer(), self.keepalive)
            .map_err(dial_refused)
    }

    // The socket is sized as the endpoint states, over the kind's layer, and placed as it states.
    fn dial_for(
        &self,
        to: SocketAddr,
        peer: DialPeer<'_>,
    ) -> Result<WindowsTcpSocket, LinkOpenError> {
        let buffers = self.buffers_for(peer.endpoint())?;
        let place = SocketPlace::dialled(peer.endpoint(), to, super::resolve)?;
        WindowsTcpSocket::connect_started_placed(to, buffers, self.keepalive, place)
            .map_err(dial_refused)
    }

    wz_runtime_coop::with_heap_link_seams! {
        type Listener = WindowsTcpListener;

        fn listen(&self, at: SocketAddr) -> Result<WindowsTcpListener, LinkOpenError> {
            WindowsTcpListener::bind_with(at, self.layer(), self.keepalive).map_err(listen_refused)
        }

        // The port's socket is sized and marked as the endpoint states, and a connection it accepts
        // takes the listening socket's context.
        #[cfg(any(feature = "stream-socket-buffers", feature = "link-socket-place"))]
        fn listen_for(
            &self,
            at: SocketAddr,
            endpoint: &str,
            _row: Option<usize>,
        ) -> Result<WindowsTcpListener, LinkOpenError> {
            let buffers = self.buffers_for(endpoint)?;
            let place = SocketPlace::listened(endpoint, super::resolve)?;
            WindowsTcpListener::bind_placed(at, buffers, self.keepalive, place).map_err(listen_refused)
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
        Self::bind_placed(at, buffers, keepalive, SocketPlace::NONE)
    }

    /// [`Self::bind_with`] over a socket marked as `place` states.
    pub fn bind_placed(
        at: SocketAddr,
        buffers: StreamBuffers,
        keepalive: TcpKeepalive,
        place: SocketPlace<'_>,
    ) -> Result<Self, WindowsNetError> {
        let socket = open_socket(&at, ws::SOCK_STREAM, ws::IPPROTO_TCP)?;
        // Owned from here, so an early return closes it.
        let this = Self {
            socket,
            posted: super::Standing::listener(socket, at),
            keepalive,
        };
        stated_options(socket, &at, buffers, &place)?;
        keep_alive(socket, keepalive)?;
        // The listener never waits: a pass of the node's loop asks, and nothing queued is an
        // answer.
        set_nonblocking(socket).map_err(WindowsNetError::NonBlocking)?;
        set_flag(socket, ws::SOL_SOCKET, ws::SO_REUSEADDR).map_err(WindowsNetError::ReuseAddr)?;
        bind_at(socket, at)?;
        // SAFETY: value arguments on this listener's own socket.
        if unsafe { ws::listen(socket, crate::LISTEN_BACKLOG) } != 0 {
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
        // The start of Winsock its close lets go of (`super::open_socket` takes one for each
        // socket it makes), which this listener's own keeps from being the first.
        if super::startup().is_err() {
            // SAFETY: the socket made above, which nothing else holds, closed once.
            unsafe { ws::closesocket(socket) };
            return Taken::Nothing;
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
            handed: AtomicU32::new(0),
            taken: TakenByPeer::new(),
        });
        // A connection reset between the accept and these calls is one that gave up: nothing to
        // take, and the close is the answer its peer already has. A socket `accept` made inherits
        // the listener's non-blocking mode on Windows and one `AcceptEx` was handed does not, so
        // each is given the mode a dialled one is: its reads do not wait, and a write is tried
        // first.
        let set = keep_from_children(socket)
            && set_nonblocking(socket).is_ok()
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

    fn open_refused(why: WindowsNetError) -> LinkOpenError {
        LinkOpenError::Refused.told_by(|| cause_of(why))
    }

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
    // answers the part, and the next write meets it.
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
        self.count_handed(taken);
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

    // `select` answers once the connect ends, made or refused; a wait for room names a refused one
    // only from Windows 10 2004 on.
    fn wait_opening(&self, timeout_us: u64) -> u64 {
        let started = super::WindowsClock.now_us();
        self.connect_ended_within(timeout_us);
        super::WindowsClock.now_us().saturating_sub(started)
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

    // Timed on the host's monotonic clock, as the session's timers are.
    fn wait_writable(&self, timeout_us: u64) -> (bool, u64) {
        let started = super::WindowsClock.now_us();
        let room = super::wait_for_room(self.socket, timeout_us);
        (room, super::WindowsClock.now_us().saturating_sub(started))
    }

    fn wait_to_write(&self, timeout_us: u64, input: bool) -> (WriteWake, u64) {
        let started = super::WindowsClock.now_us();
        let woke = super::wait_to_write(self.socket, timeout_us, input);
        (woke, super::WindowsClock.now_us().saturating_sub(started))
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

    // The connection's state, which leaves FIN_WAIT_1 once the peer's stack acknowledged the end of
    // the stream and every byte before it. A system before Windows 10 1703 answers no such request
    // and is read as holding some.
    fn holds_sent(&self) -> bool {
        tcp_info(self.socket).is_none_or(|info| {
            !matches!(
                info.State,
                ws::TCPSTATE_FIN_WAIT_2 | ws::TCPSTATE_TIME_WAIT | ws::TCPSTATE_CLOSED
            )
        })
    }

    // What the stack sent less what of it is on its way, and less the probes of a shut window, which the
    // stack counts sent though the peer takes none. What is held is read off the stack's own count: more
    // than is left would name a count the peer never comes to. None of a connection that is gone, as its
    // end by a reset leaves what was on its way among what the peer's stack took.
    fn peer_counts(&self) -> Option<wz_runtime_coop::session_drive::PeerCounts> {
        let info = tcp_info(self.socket).filter(|info| info.State != ws::TCPSTATE_CLOSED);
        info.map(|info| {
            let sent = (info.BytesOut as u32).wrapping_sub(info.BytesInFlight);
            let held = self.handed.load(Ordering::Relaxed).wrapping_sub(sent);
            wz_runtime_coop::session_drive::PeerCounts {
                acked: self.taken.of(sent, info.SndWnd == 0),
                came: info.BytesIn as u32,
                // The stack's count may hold what it sent twice, and be ahead of what it was handed.
                held: if held > i32::MAX as u32 { 0 } else { held },
            }
        })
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

/// What the system reports of the connection of `socket`; `None` from one before Windows 10 1703, which
/// answers no such request.
fn tcp_info(socket: ws::SOCKET) -> Option<ws::TCP_INFO_v0> {
    let version: u32 = 0;
    let mut info = ws::TCP_INFO_v0::default();
    let mut returned: u32 = 0;
    // SAFETY: the input is a live `DWORD` and the output a live, writable structure, each of the
    // length passed; no overlapped call.
    let rc = unsafe {
        ws::WSAIoctl(
            socket,
            ws::SIO_TCP_INFO,
            (&version as *const u32).cast(),
            core::mem::size_of::<u32>() as u32,
            (&mut info as *mut ws::TCP_INFO_v0).cast(),
            core::mem::size_of::<ws::TCP_INFO_v0>() as u32,
            &mut returned,
            core::ptr::null_mut(),
            None,
        )
    };
    (rc == 0).then_some(info)
}

/// Whether the connection of `socket` is gone, reset or ended both ways, and not one whose peer ended
/// its half alone. A system that reports no state is read as saying so: the write that follows tells.
// Out of line: what a system reports is on no frame of a wait that asks of none.
#[inline(never)]
pub(super) fn is_gone(socket: ws::SOCKET) -> bool {
    tcp_info(socket).is_none_or(|info| info.State == ws::TCPSTATE_CLOSED)
}

impl WindowsTcpSocket {
    /// The stack was handed `bytes` more.
    fn count_handed(&self, bytes: usize) {
        self.handed.fetch_add(bytes as u32, Ordering::Relaxed);
    }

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

    use core::net::Ipv4Addr;
    use std::io::Write as _;
    use std::net::{TcpListener, TcpStream};

    const LOOPBACK: Ipv4Addr = Ipv4Addr::LOCALHOST;

    /// `port` on the IPv4 loopback.
    fn at(port: u16) -> SocketAddr {
        SocketAddr::from((LOOPBACK, port))
    }

    /// A connection: this module's socket, and the far end as std accepted it.
    fn pair() -> (WindowsTcpSocket, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a listener");
        let port = listener.local_addr().expect("its port").port();
        let near = WindowsTcpSocket::connect(at(port)).expect("a connection");
        let (far, _) = listener.accept().expect("the far end");
        (near, far)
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
        near.wait_readable(-1);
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

    wz_runtime_coop::with_heap_link_seams! {
        use core::time::Duration;
        use std::io::Read as _;
        use wz_host_test_support::stall::{lasted_at_least, until};
        use wz_runtime_coop::session_drive::{LinkWait, LinkWaits, WaitOn};

        /// A bound for a wait whose test says what ends it.
        const HOUR_US: u64 = 3_600_000_000;

        /// The pattern a stream is filled with: a whole count of its period, so the byte at each
        /// offset of the stream is that offset's place in the period, whichever part of the chunk a
        /// write starts at.
        const PERIOD: usize = 251;
        const CHUNK: usize = PERIOD * 4096;

        fn pattern() -> std::vec::Vec<u8> {
            (0..CHUNK).map(|at| (at % PERIOD) as u8).collect()
        }

        /// Write the pattern to `near`, of which it took `sent` bytes, until its stacks take no more:
        /// how many it took in all.
        fn fill(near: &WindowsTcpSocket, chunk: &[u8], mut sent: usize) -> usize {
            loop {
                let rest = &chunk[sent % CHUNK..];
                let taken = near.write(rest).expect("a sound stream");
                sent += taken;
                if taken < rest.len() {
                    return sent;
                }
                assert!(sent < 256 << 20, "the stream took {sent} bytes and never filled");
            }
        }

        /// Write the pattern to `near`, of which it took `sent` bytes, until its stacks take no more and
        /// `none` answers that no wait is told of room: how many it took in all. The stacks go on
        /// moving bytes from the near one to the far one for a while after a write found no room, so
        /// one look may find some again; the far end reads nothing, so they come to an end.
        #[track_caller]
        fn filled(
            near: &WindowsTcpSocket,
            chunk: &[u8],
            mut sent: usize,
            mut none: impl FnMut() -> bool,
        ) -> usize {
            until("a full stream, of whose room no wait is told", || {
                sent = fill(near, chunk, sent);
                none()
            });
            sent
        }

        /// Read `count` bytes off `far`, of which `read` were read before: whether each is the
        /// pattern's.
        fn drained(far: &mut TcpStream, read: usize, count: usize) -> bool {
            let mut got = std::vec![0u8; count];
            far.read_exact(&mut got).expect("the bytes");
            got.iter()
                .enumerate()
                .all(|(at, byte)| usize::from(*byte) == (read + at) % PERIOD)
        }

        /// A stream whose stacks are full is written on as its far end reads: each wait for room,
        /// asked for an hour, ends with the room and takes nothing off the session's port, so what
        /// came for the reader is there after it. CONTROL: a full stream has no room, and the
        /// reader's input came before the waits. Turned red by a wait for room that dequeues the
        /// port, or one a stream's room does not end.
        #[test]
        fn a_full_stream_is_written_on_with_nothing_taken_off_the_port() {
            let chunk = pattern();
            let (near, mut far) = pair();
            let waits = super::super::WindowsWaits::holding(8);
            let on = WaitOn::Socket(near.socket);
            waits.attach(on);
            let room = |within_us| waits.wait_ready(&mut [LinkWait::room(on)], within_us);
            // CONTROL: neither a look nor a wait finds room.
            let mut sent = filled(&near, &chunk, 0, || room(0) == 0 && room(1) == 0);
            let mut read = 0;
            let before = super::super::completion::dequeues();
            for _ in 0..4 {
                assert!(drained(&mut far, read, sent - read), "every byte, in order");
                read = sent;
                assert_eq!(room(HOUR_US), 1, "read, so there is room");
                sent = fill(&near, &chunk, sent);
                assert!(sent > read, "the room took more");
            }
            assert_eq!(
                super::super::completion::dequeues(),
                before,
                "the port is its reader's"
            );
            assert_eq!(
                waits.wait_ready(&mut [LinkWait::input(on)], HOUR_US),
                1,
                "the mark of the association is there for the reader"
            );
        }

        /// The reader's wait for its links' input and the room of one it owes is told of the room in
        /// its dequeue. CONTROL: with no room the wait ends at its time with neither. Turned red by a
        /// room the port is not told of.
        #[test]
        fn the_readers_wait_is_told_of_the_room_of_a_stream_it_owes() {
            let chunk = pattern();
            let (mut near, mut far) = pair();
            let waits = super::super::WindowsWaits::holding(8);
            let on = WaitOn::Socket(near.socket);
            waits.attach(on);
            assert_eq!(near.try_read(&mut [0u8; 16]), Ok(None), "nothing came");
            let wait = |within_us| {
                let mut both = [LinkWait::input(on), LinkWait::room(on)];
                let found = waits.wait_ready(&mut both, within_us);
                (found, both.first() == Some(&LinkWait::room(on)))
            };
            // CONTROL: neither input nor room.
            let sent = filled(&near, &chunk, 0, || wait(1).0 == 0);
            assert!(drained(&mut far, 0, sent), "every byte, in order");
            assert_eq!(wait(HOUR_US), (1, true), "the room alone");
        }

        /// A peer that ends its half of the stream makes no room on it: a wait for room goes on until
        /// the peer reads. CONTROL: a wait that asks for the peer's end is told of it. Turned red, as a
        /// hang, by a wait that takes the end of the peer's half for room, whose write takes nothing.
        #[test]
        fn a_peers_end_is_no_room() {
            let chunk = pattern();
            let (near, mut far) = pair();
            let waits = super::super::WindowsWaits::holding(8);
            let on = WaitOn::Socket(near.socket);
            waits.attach(on);
            far.shutdown(std::net::Shutdown::Write).expect("its half ended");
            // CONTROL: the end comes to a wait that asks for it, room having been used up first.
            let mut before = 0;
            until("the peer's end", || {
                before = fill(&near, &chunk, before);
                near.wait_to_write(HOUR_US, false).0 == WriteWake::PeerLeft
            });
            let room = |within_us| waits.wait_ready(&mut [LinkWait::room(on)], within_us);
            let sent = filled(&near, &chunk, before, || room(1) == 0);
            assert!(drained(&mut far, 0, sent), "every byte, in order");
            assert_eq!(room(HOUR_US), 1, "read, so there is room");
        }

        /// A wait for room on a full stream no session's port holds lasts its time though its peer ended
        /// its half, which a poll tells of at once. CONTROL: once the peer read, it has room. Turned red
        /// by a wait that ends with that poll, whose writer goes round for as long as the peer reads
        /// nothing.
        #[test]
        fn a_wait_beside_no_port_lasts_past_a_peers_end() {
            // Long beside what filling the stream takes, so a wait that ends with the poll ends short.
            const WAIT_US: u64 = 200_000;
            let chunk = pattern();
            let (near, mut far) = pair();
            far.shutdown(std::net::Shutdown::Write).expect("its half ended");
            let mut sent = 0;
            // Half of it: the host's clocks may round a wait down, by less than that. The stacks move
            // bytes on for a while after the stream was full, so a wait that finds room fills again.
            lasted_at_least(
                "a wait for no room",
                Duration::from_micros(WAIT_US / 2),
                || {
                    until("a wait that finds no room", || {
                        sent = fill(&near, &chunk, sent);
                        (!super::super::wait_for_room(near.socket, WAIT_US)).then_some(())
                    })
                },
            );
            assert!(drained(&mut far, 0, sent), "every byte, in order");
            assert!(super::super::wait_for_room(near.socket, HOUR_US), "read, so there is room");
        }

        /// What a thread wrote before it ended goes out whole: a write that ended in its call is the
        /// stack's, whatever becomes of the thread. Turned red by a write left standing as an operation of
        /// the thread's, which the system cancels as the thread ends.
        #[test]
        fn what_a_thread_wrote_before_it_ended_goes_out_whole() {
            let chunk = pattern();
            let (mut near, mut far) = pair();
            let waits = super::super::WindowsWaits::holding(8);
            waits.attach(WaitOn::Socket(near.socket));
            // The join is the thread's end, by which the system has cancelled what it cancels of
            // a thread that ends.
            let sent = std::thread::scope(|scope| {
                scope
                    .spawn(|| fill(&near, &chunk, 0))
                    .join()
                    .expect("the writer")
            });
            assert!(drained(&mut far, 0, sent), "every byte, in order");
            assert_eq!(near.try_read(&mut [0u8; 16]), Ok(None), "the connection stands");
        }

        /// The room of a stream an owner's set holds is told to the owner's wait and to a send's of its
        /// session, each on the port the stream is on now, and to the send again once the stream is
        /// back. CONTROL: full, neither is told. Turned red by a send that waits on its session's
        /// port alone, by a move that leaves the stream telling the port it left, or, as a hang, by a
        /// wait that answers a stream its own port does not hold with no look at it.
        #[cfg(feature = "owner-ports")]
        #[test]
        fn a_stream_an_owner_holds_tells_the_owner_and_the_sends_of_its_room() {
            use wz_runtime_coop::session_drive::ReadySet;
            const HOUR_MS: u32 = 3_600_000;
            const KEY: usize = 7;
            let chunk = pattern();
            let (mut near, mut far) = pair();
            let waits = super::super::WindowsWaits::holding(8);
            let on = WaitOn::Socket(near.socket);
            waits.attach(on);
            let set = super::super::posted::OwnerSet::made()
                .expect("this host moves sockets between ports");
            assert!(set.hold(on, KEY, true), "the set holds it");
            assert_eq!(near.try_read(&mut [0u8; 16]), Ok(None), "nothing came");
            let mut keys = [0usize; 4];
            let room = |within_us| waits.wait_ready(&mut [LinkWait::room(on)], within_us);
            // CONTROL: neither the owner nor a send is told.
            let mut sent = filled(&near, &chunk, 0, || set.wait(&mut keys, 0) == 0 && room(1) == 0);
            assert!(drained(&mut far, 0, sent), "every byte, in order");
            assert_eq!(set.wait(&mut keys, HOUR_MS), 1, "the owner is told");
            assert_eq!(keys.first(), Some(&KEY));
            assert_eq!(room(HOUR_US), 1, "and a send");
            let read = sent;
            sent = fill(&near, &chunk, sent);
            set.let_go(on);
            assert!(drained(&mut far, read, sent - read), "every byte, in order");
            assert_eq!(room(HOUR_US), 1, "and once it is back");
        }
    }
}
