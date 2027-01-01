// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The host profile's stream seam: TCP over the kernel's own sockets.
//!
//! [`PosixTcpSocket`] is the socket `wz_runtime_coop::stream_link` is written against
//! ([`StreamSocket`]), and [`PosixTcpDial`] the dial a stack opens it with ([`StreamDial`]); the
//! session's link over it is that module's `StreamFlow`. [`PosixTcpListener`] is the other
//! direction ([`StreamListen`]): the port a node accepts connections on, yielding the same
//! socket. Nothing here allocates: the socket is a file descriptor and its two ends.
//!
//! The socket never blocks once it is connected or accepted: a write takes what the kernel has
//! room for ([`StreamSocket::WRITES_NOW`], `EAGAIN` being nothing taken) and a read what is
//! queued, the waits being the `poll` of [`StreamSocket::wait_readable`] and of
//! [`StreamSocket::wait_writable`]. The descriptor's `O_NONBLOCK` says so, and not a flag of each
//! send: Darwin's send(2) names no `MSG_DONTWAIT`, and XNU waits for room on a socket not marked
//! non-blocking whatever the send passed (`bsd/kern/uipc_socket.c` @
//! `if ((so->so_state & SS_NBIO) || (flags & MSG_NBIO) ||`), so a send on a blocking descriptor
//! there waited for as long as the peer did not read. `TCP_NODELAY` is set, as zenoh and
//! zenoh-pico set it on every TCP link: a batch is written whole, and holding it back for the next
//! would only delay it.
//!
//! With `stream-socket-buffers` the dial and the listener size each socket's two buffers as the
//! endpoint's `#config` states (`so_sndbuf`, `so_rcvbuf`) over the layer of its link kind the dial
//! holds, before it connects or binds, as upstream's tcp link sizes its socket at its making. With
//! `link-socket-place` they place it as the endpoint states too (`SocketPlace`), in upstream's order
//! (`io/zenoh-link-commons/src/tcp.rs` @
//! `fn socket_with_config(&self, addr: &SocketAddr) -> ZResult<TcpSocket> {`): its device, its
//! buffers, its mark, and then the address a dial leaves from.

use core::ffi::c_int;
use core::net::{IpAddr, Ipv4Addr, SocketAddr};

use wz_runtime_coop::session_drive::LinkProto;
use wz_session_core::link::LinkCause;
use wz_session_core::transport_refusal::LinkOpenError;
// Compiled where the runtime declares the heap profile's seams (`with_heap_link_seams!`), as every
// implementation of them below is.
wz_runtime_coop::with_heap_link_seams! {
    use wz_runtime_coop::session_drive::WaitOn;
}
use wz_runtime_coop::socket_place::SocketPlace;
#[cfg(feature = "stream-socket-buffers")]
use wz_runtime_coop::stream_link::endpoint_buffers;
use wz_runtime_coop::stream_link::{
    DialPeer, StreamDial, StreamEnds, StreamListen, StreamSocket, Taken, WriteWake,
};
use wz_runtime_coop::ClockSource;
use wz_session_core::locator_grammar::StreamBuffers;
use wz_session_core::policy::TcpKeepalive;
use wz_session_core::policy_binding::PolicyValue;

#[cfg(target_os = "macos")]
use crate::net::set_no_sigpipe;
use crate::net::{
    accept_on_port, bound_at, call_at, errno, family_of, name_of, open_socket, poll_writable,
    set_close_on_exec, set_flag, set_nonblocking, set_option, PosixNetError, ACCEPT_SETS_FLAGS,
};

/// One connected TCP socket on the host, of the family of the address it connected to.
pub struct PosixTcpSocket {
    fd: c_int,
    local: SocketAddr,
    peer: SocketAddr,
}

/// A TCP socket of `at`'s family: the descriptor, or the `errno` of the refusal.
fn stream_socket(at: &SocketAddr) -> Result<c_int, PosixNetError> {
    open_socket(family_of(at), libc::SOCK_STREAM).map_err(PosixNetError::Socket)
}

/// Size `fd`'s two buffers as `buffers` states, the send buffer first, before the socket binds or
/// connects, as upstream's tcp link sizes its socket
/// (`io/zenoh-link-commons/src/tcp.rs` @ `socket.set_send_buffer_size(size)?;`). A size past a C
/// `int` is asked as the widest one, which the kernel caps at its own maximum as it caps any. A
/// datagram socket is sized by it too (`crate::net::PosixUdpSocket`).
pub(crate) fn size_buffers(fd: c_int, buffers: StreamBuffers) -> Result<(), PosixNetError> {
    for (name, size) in [
        (libc::SO_SNDBUF, buffers.send),
        (libc::SO_RCVBUF, buffers.receive),
    ] {
        if let Some(size) = size {
            let bytes = c_int::try_from(size).unwrap_or(c_int::MAX);
            set_option(fd, libc::SOL_SOCKET, name, &bytes).map_err(PosixNetError::Buffer)?;
            #[cfg(feature = "stream-socket-buffers")]
            tell_capped(fd, name, bytes);
        }
    }
    Ok(())
}

/// Tell the process's diagnostics where the kernel holds fewer than the `asked` bytes in the buffer
/// `name` of `fd`: it caps a size at its own maximum (`net.core.rmem_max`, `net.core.wmem_max`) and
/// answers success, and what is lost past the smaller buffer is lost with nothing said.
#[cfg(feature = "stream-socket-buffers")]
fn tell_capped(fd: c_int, name: c_int, asked: c_int) {
    let held = crate::net::buffer_held(fd, name).and_then(|reported| capped(asked, reported));
    if let Some(held) = held {
        let key = if name == libc::SO_RCVBUF {
            wz_session_core::locator_grammar::SO_RCVBUF_KEY
        } else {
            wz_session_core::locator_grammar::SO_SNDBUF_KEY
        };
        wz_session_core::diag_warn!(
            "`{key}` asks for {asked} bytes and the system gave the socket {held}, its own maximum"
        );
    }
}

/// The bytes a buffer holds where they are fewer than the `asked` ones, of what the kernel
/// `reported` of it: a Linux one reports twice the size it took, for the records it charges.
#[cfg(any(test, feature = "stream-socket-buffers"))]
fn capped(asked: c_int, reported: c_int) -> Option<c_int> {
    let held = if cfg!(any(target_os = "linux", target_os = "android")) {
        reported / 2
    } else {
        reported
    };
    (held < asked).then_some(held)
}

/// Give `fd`, a socket of `at`'s family, the options its endpoint and its kind state before it binds
/// or connects: the device `place` names, the two buffers (`size_buffers`) and `place`'s mark.
#[inline(always)]
fn stated_options(
    fd: c_int,
    at: &SocketAddr,
    buffers: StreamBuffers,
    place: &SocketPlace<'_>,
) -> Result<(), PosixNetError> {
    #[cfg(feature = "link-socket-place")]
    if let Some(iface) = place.iface() {
        crate::net::bind_device(fd, iface)?;
    }
    size_buffers(fd, buffers)?;
    #[cfg(feature = "link-socket-place")]
    if let Some(class) = place.mark() {
        if !crate::net::set_traffic_class(fd, at.is_ipv4(), class)? {
            wz_runtime_coop::socket_place::tell_unmarked(at.is_ipv4());
        }
    }
    #[cfg(not(feature = "link-socket-place"))]
    let _ = (at, place);
    Ok(())
}

/// Ask the kernel to probe `fd`'s connection while it idles (`SO_KEEPALIVE`) where `keepalive` is
/// `on`, as zenoh-pico sets it on the socket it dials, the one it listens on and each it accepts
/// (`vendor/zenoh-pico/src/link/transport/tcp/tcp_posix.c` @
/// `if (setsockopt(con_socket, SOL_SOCKET, SO_KEEPALIVE, (void *)&flags, sizeof(flags)) < 0) {`), so
/// a peer that vanished without closing is found below the lease too; `os-default` leaves the
/// kernel's setting, as zenoh's TCP link does. Every TCP socket of this host takes it here.
fn keep_alive(fd: c_int, keepalive: TcpKeepalive) -> Result<(), PosixNetError> {
    match keepalive.in_build() {
        TcpKeepalive::On => {
            set_flag(fd, libc::SOL_SOCKET, libc::SO_KEEPALIVE).map_err(PosixNetError::KeepAlive)
        }
        TcpKeepalive::OsDefault => Ok(()),
    }
}

/// Set the options every TCP connection of this host takes, dialled or accepted, in one row of
/// calls of one form (`set_flag`): Nagle off (`TCP_NODELAY`), then the kernel's probes where
/// `keepalive` is on (`keep_alive`), as zenoh-pico sets an accepted connection's options in a row
/// of `setsockopt`s (`vendor/zenoh-pico/src/link/transport/tcp/tcp_posix.c` @
/// `if (setsockopt(con_socket, IPPROTO_TCP, TCP_NODELAY, (void *)&flags, sizeof(flags)) < 0) {`).
/// Out of line: each dial and the accept set them by this one body.
#[inline(never)]
fn connection_options(fd: c_int, keepalive: TcpKeepalive) -> Result<(), PosixNetError> {
    set_flag(fd, libc::IPPROTO_TCP, libc::TCP_NODELAY).map_err(PosixNetError::NoDelay)?;
    keep_alive(fd, keepalive)
}

/// The flags of a stream's send: a peer that closed the stream is the send's `EPIPE` and not a
/// SIGPIPE (`MSG_NOSIGNAL`; on macOS the socket's `SO_NOSIGPIPE`, set when it is made or
/// accepted, says it instead). That the send does not wait is the descriptor's `O_NONBLOCK`.
#[cfg(not(target_os = "macos"))]
pub(crate) const SEND_FLAGS: c_int = libc::MSG_NOSIGNAL;
/// See the form of this constant for the other hosts.
#[cfg(target_os = "macos")]
pub(crate) const SEND_FLAGS: c_int = 0;

/// The most buffers one gathered write hands the stack, within every host's `IOV_MAX`: a link
/// whose ring has published more writes the rest with its next write.
const GATHER_PARTS: usize = 64;

/// A failed open of a stream socket as the stack's refusal of the link: a family the kernel has
/// no socket of is permanent for the locator, no descriptor left is worth a later try, a port
/// another socket holds is that, and anything else is the other end's or the port's answer, as a
/// retry would meet it.
fn open_refused(error: PosixNetError) -> LinkOpenError {
    match error {
        PosixNetError::Socket(libc::EAFNOSUPPORT) => LinkOpenError::Unsupported,
        PosixNetError::Socket(_) => LinkOpenError::Exhausted,
        PosixNetError::Bind(libc::EADDRINUSE) => LinkOpenError::AddressInUse,
        // A size the kernel refuses is refused for every try of the endpoint.
        PosixNetError::Buffer(_) => LinkOpenError::Unsupported,
        // As is an option the kernel does not have.
        PosixNetError::KeepAlive(_) => LinkOpenError::Unsupported,
        // As is a mark the kernel refuses.
        #[cfg(feature = "link-socket-place")]
        PosixNetError::MulticastOption(_) => LinkOpenError::Unsupported,
        _ => LinkOpenError::Refused,
    }
}

/// [`open_refused`] of a dial, told with the number the kernel refused it by.
fn dial_refused(error: PosixNetError) -> LinkOpenError {
    open_refused(error).told_by(|| cause_of(error))
}

/// Why a call that failed so came to no link, as a program is told it.
fn cause_of(error: PosixNetError) -> LinkCause {
    error
        .errno()
        .map_or(LinkCause::UNSTATED, LinkCause::of_os_error)
}

wz_runtime_coop::with_heap_link_seams! {
/// [`open_refused`] of a port listened on, with the code the system left for the log to tell.
fn listen_refused(error: PosixNetError) -> LinkOpenError {
    open_refused(error).with_code(error.errno())
}
}

impl PosixTcpSocket {
    /// Connect to `to`, blocking until the connection is made or refused; the stream does not
    /// block from then on.
    pub fn connect(to: SocketAddr) -> Result<Self, PosixNetError> {
        Self::connect_sized(to, StreamBuffers::NONE)
    }

    /// [`Self::connect`] over a socket whose two buffers are sized as `buffers` states before it
    /// connects.
    pub fn connect_sized(to: SocketAddr, buffers: StreamBuffers) -> Result<Self, PosixNetError> {
        Self::connect_with(to, buffers, TcpKeepalive::DEFAULT)
    }

    /// [`Self::connect_sized`] over a socket kept alive as `keepalive` says (`keep_alive`); the
    /// other forms keep the build's `tcp-keepalive`.
    pub fn connect_with(
        to: SocketAddr,
        buffers: StreamBuffers,
        keepalive: TcpKeepalive,
    ) -> Result<Self, PosixNetError> {
        let fd = stream_socket(&to)?;
        // Owned from here, so an early return closes it.
        let mut this = Self {
            fd,
            local: to,
            peer: to,
        };
        size_buffers(fd, buffers)?;
        connection_options(fd, keepalive)?;
        call_at(fd, to, libc::connect).map_err(PosixNetError::Connect)?;
        set_nonblocking(fd, true).map_err(PosixNetError::NonBlocking)?;
        this.learn_ends()?;
        Ok(this)
    }

    /// Read the connection's two ends from the kernel: the one way each connection here, dialled
    /// or accepted, learns them.
    fn learn_ends(&mut self) -> Result<(), PosixNetError> {
        name_of(self.fd, libc::getsockname, &mut self.local).map_err(PosixNetError::SockName)?;
        name_of(self.fd, libc::getpeername, &mut self.peer).map_err(PosixNetError::PeerName)
    }

    /// Hold what the kernel keeps of this stream for its reader to `bytes` (`SO_RCVBUF`, which
    /// the kernel may round up), where it grows that buffer to megabytes as data arrives
    /// otherwise: a peer that writes to an end that stopped reading then finds the stream full
    /// after that much and what its own end holds. The `errno` of a refusal.
    pub fn hold_receive_buffer(&self, bytes: c_int) -> Result<(), c_int> {
        set_option(self.fd, libc::SOL_SOCKET, libc::SO_RCVBUF, &bytes)
    }
}

impl PosixTcpSocket {
    /// Begin a connection to `to` and return without waiting for it: the socket is non-blocking
    /// from here on, as a socket [`Self::connect`] made is once connected, and
    /// [`StreamSocket::connected`] tells when the connection is made. A refusal the kernel knows at
    /// once is the error here.
    pub fn connect_started(to: SocketAddr) -> Result<Self, PosixNetError> {
        Self::connect_started_sized(to, StreamBuffers::NONE)
    }

    /// [`Self::connect_started`] over a socket whose two buffers are sized as `buffers` states
    /// before it connects.
    pub fn connect_started_sized(
        to: SocketAddr,
        buffers: StreamBuffers,
    ) -> Result<Self, PosixNetError> {
        Self::connect_started_with(to, buffers, TcpKeepalive::DEFAULT)
    }

    /// [`Self::connect_started_sized`] over a socket kept alive as `keepalive` says.
    pub fn connect_started_with(
        to: SocketAddr,
        buffers: StreamBuffers,
        keepalive: TcpKeepalive,
    ) -> Result<Self, PosixNetError> {
        Self::connect_started_placed(to, buffers, keepalive, SocketPlace::NONE)
    }

    /// [`Self::connect_started_with`] over a socket placed as `place` states: bound to its device,
    /// marked, and leaving from its address, each where it states one.
    pub fn connect_started_placed(
        to: SocketAddr,
        buffers: StreamBuffers,
        keepalive: TcpKeepalive,
        place: SocketPlace<'_>,
    ) -> Result<Self, PosixNetError> {
        let fd = stream_socket(&to)?;
        // Owned from here, so an early return closes it.
        let this = Self {
            fd,
            local: to,
            peer: to,
        };
        stated_options(fd, &to, buffers, &place)?;
        connection_options(fd, keepalive)?;
        set_nonblocking(fd, true).map_err(PosixNetError::NonBlocking)?;
        if let Some(local) = place.local() {
            call_at(fd, local, libc::bind).map_err(PosixNetError::Bind)?;
        }
        match call_at(fd, to, libc::connect) {
            // Under way, which `connected` reads; a signal does not stop it either.
            Ok(()) | Err(libc::EINPROGRESS | libc::EINTR) => {}
            Err(refused) => return Err(PosixNetError::Connect(refused)),
        }
        Ok(this)
    }

    /// The error a connection begun without waiting ended with (`SO_ERROR`), 0 when it was made.
    fn connect_error(&self) -> Result<c_int, PosixNetError> {
        let mut error: c_int = 0;
        let mut len = core::mem::size_of::<c_int>() as libc::socklen_t;
        // SAFETY: `error` and `len` are live and writable, and `len` is `error`'s size.
        let rc = unsafe {
            libc::getsockopt(
                self.fd,
                libc::SOL_SOCKET,
                libc::SO_ERROR,
                (&mut error as *mut c_int).cast(),
                &mut len,
            )
        };
        if rc != 0 {
            return Err(PosixNetError::Connect(errno()));
        }
        Ok(error)
    }
}

/// The host's TCP connect as a stack's dial: the stream a `tcp/` link runs over is a plain
/// connection. With `stream-socket-buffers` it holds the buffers of its link kind, which every
/// socket it opens is given beneath what that socket's endpoint states, as upstream lays an
/// endpoint's parameters over its kind's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PosixTcpDial {
    #[cfg(feature = "stream-socket-buffers")]
    layer: StreamBuffers,
    /// Whether each socket it opens, and each port it listens on, is kept alive (`keep_alive`).
    keepalive: TcpKeepalive,
}

impl PosixTcpDial {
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

impl StreamDial for PosixTcpDial {
    type Stream = PosixTcpSocket;

    fn dial(&self, to: SocketAddr) -> Result<PosixTcpSocket, LinkOpenError> {
        PosixTcpSocket::connect_with(to, self.layer(), self.keepalive).map_err(dial_refused)
    }

    fn dial_started(&self, to: SocketAddr) -> Result<PosixTcpSocket, LinkOpenError> {
        PosixTcpSocket::connect_started_with(to, self.layer(), self.keepalive).map_err(dial_refused)
    }

    // The socket is sized as the endpoint states, over the kind's layer, and placed as it states.
    fn dial_for(
        &self,
        to: SocketAddr,
        peer: DialPeer<'_>,
    ) -> Result<PosixTcpSocket, LinkOpenError> {
        let buffers = self.buffers_for(peer.endpoint())?;
        let place = SocketPlace::dialled(peer.endpoint(), to, crate::net::resolve)?;
        PosixTcpSocket::connect_started_placed(to, buffers, self.keepalive, place)
            .map_err(dial_refused)
    }

    wz_runtime_coop::with_heap_link_seams! {
        type Listener = PosixTcpListener;

        fn listen(&self, at: SocketAddr) -> Result<PosixTcpListener, LinkOpenError> {
            PosixTcpListener::bind_with(at, self.layer(), self.keepalive).map_err(listen_refused)
        }

        // The port's socket is sized and placed as the endpoint states, and the kernel gives each
        // connection it accepts the listening socket's buffers, its device and its mark.
        #[cfg(any(feature = "stream-socket-buffers", feature = "link-socket-place"))]
        fn listen_for(
            &self,
            at: SocketAddr,
            endpoint: &str,
            _row: Option<usize>,
        ) -> Result<PosixTcpListener, LinkOpenError> {
            let buffers = self.buffers_for(endpoint)?;
            let place = SocketPlace::listened(endpoint, crate::net::resolve)?;
            PosixTcpListener::bind_placed(at, buffers, self.keepalive, place).map_err(listen_refused)
        }
    }
}

/// A TCP port the host listens on: the half of the seam [`PosixTcpDial`] is not, handing the stack
/// the connections that arrive as the same [`PosixTcpSocket`] a dial yields.
///
/// The listening descriptor never blocks (`accept` answers at once, and the node's loop is what
/// waits), and `SO_REUSEADDR` is set so that a node restarted on its port is not kept off it by
/// the closed connections the kernel still holds.
pub struct PosixTcpListener {
    fd: c_int,
    /// Whether the port's socket and each connection it accepts are kept alive (`keep_alive`).
    keepalive: TcpKeepalive,
}

impl PosixTcpListener {
    /// Listen on `at`, over a socket of its family (port 0: the kernel picks one, read back with
    /// [`StreamListen::local`]).
    pub fn bind(at: SocketAddr) -> Result<Self, PosixNetError> {
        Self::bind_sized(at, StreamBuffers::NONE)
    }

    /// [`Self::bind`] over a socket whose two buffers are sized as `buffers` states before it
    /// binds, which each connection it accepts takes from it.
    pub fn bind_sized(at: SocketAddr, buffers: StreamBuffers) -> Result<Self, PosixNetError> {
        Self::bind_with(at, buffers, TcpKeepalive::DEFAULT)
    }

    /// [`Self::bind_sized`] over a socket kept alive as `keepalive` says, which each connection
    /// it accepts is kept alive as too; the other forms keep the build's `tcp-keepalive`.
    pub fn bind_with(
        at: SocketAddr,
        buffers: StreamBuffers,
        keepalive: TcpKeepalive,
    ) -> Result<Self, PosixNetError> {
        Self::bind_placed(at, buffers, keepalive, SocketPlace::NONE)
    }

    /// [`Self::bind_with`] over a socket bound to the device `place` names and marked as it states,
    /// as each connection it accepts is.
    pub fn bind_placed(
        at: SocketAddr,
        buffers: StreamBuffers,
        keepalive: TcpKeepalive,
        place: SocketPlace<'_>,
    ) -> Result<Self, PosixNetError> {
        let fd = stream_socket(&at)?;
        // Owned from here, so an early return closes it.
        let this = Self { fd, keepalive };
        stated_options(fd, &at, buffers, &place)?;
        keep_alive(fd, keepalive)?;
        // The listener never waits: a pass of the node's loop asks, and nothing queued is an answer.
        set_nonblocking(fd, true).map_err(PosixNetError::NonBlocking)?;
        set_flag(fd, libc::SOL_SOCKET, libc::SO_REUSEADDR).map_err(PosixNetError::ReuseAddr)?;
        call_at(fd, at, libc::bind).map_err(PosixNetError::Bind)?;
        // SAFETY: plain system call with value arguments.
        if unsafe { libc::listen(fd, crate::LISTEN_BACKLOG) } != 0 {
            return Err(PosixNetError::Listen(errno()));
        }
        Ok(this)
    }
}

/// The errnos of a failed accept that leave nothing to take now: nothing waits, or the connection
/// gave up before it was taken; the accept(2) errors it lists for retrying "as for EAGAIN" are
/// connections the network dropped on the way, which leave nothing to take either.
const NOTHING_TO_TAKE: &[c_int] = &[
    libc::EAGAIN,
    libc::EINTR,
    libc::ECONNABORTED,
    libc::EPROTO,
    libc::ENETDOWN,
    libc::ENOPROTOOPT,
    libc::EHOSTDOWN,
    libc::EHOSTUNREACH,
    libc::EOPNOTSUPP,
    libc::ENETUNREACH,
];

/// Linux's name for a host off the network, which leaves nothing to take as the others do.
#[cfg(not(target_os = "macos"))]
const OFF_THE_NETWORK: &[c_int] = &[libc::ENONET];
/// Darwin has no such number.
#[cfg(target_os = "macos")]
const OFF_THE_NETWORK: &[c_int] = &[];

/// The errnos of an accept with no descriptor or memory to give the connection: it stays queued
/// and a later call tries again, as a full table is retried.
const NO_ROOM: &[c_int] = &[libc::EMFILE, libc::ENFILE, libc::ENOBUFS, libc::ENOMEM];

/// The words that hold the bit of every errno an accept tells apart.
const ACCEPT_ERRNO_WORDS: usize = errno_words(&[NOTHING_TO_TAKE, OFF_THE_NETWORK, NO_ROOM]);

/// The accept's errnos as sets of bits, tested by the number. A `match` over them is lowered to a
/// table of one entry for every number from the smallest to the largest (110 on Linux, `EINTR` to
/// `EHOSTUNREACH`), which the library would hold resident for three outcomes.
static NOTHING_TO_TAKE_BITS: [u64; ACCEPT_ERRNO_WORDS] =
    errno_bits(&[NOTHING_TO_TAKE, OFF_THE_NETWORK]);
static NO_ROOM_BITS: [u64; ACCEPT_ERRNO_WORDS] = errno_bits(&[NO_ROOM]);

/// How many 64-bit words a set of bits needs to hold every errno of `lists`. The numbers are the
/// C library's, which differ by system (QNX numbers its network errors past 230), so the count is
/// read from them; a negative one does not compile.
const fn errno_words(lists: &[&[c_int]]) -> usize {
    let mut largest = 0;
    let mut l = 0;
    while l < lists.len() {
        let list = lists[l];
        let mut i = 0;
        while i < list.len() {
            assert!(list[i] >= 0, "an errno is not negative");
            if list[i] as usize > largest {
                largest = list[i] as usize;
            }
            i += 1;
        }
        l += 1;
    }
    largest / 64 + 1
}

/// The errnos of `lists` as bits, the bit of `e` at `e % 64` of word `e / 64`; a number the
/// words cannot hold does not compile.
const fn errno_bits<const WORDS: usize>(lists: &[&[c_int]]) -> [u64; WORDS] {
    let mut bits = [0u64; WORDS];
    let mut l = 0;
    while l < lists.len() {
        let list = lists[l];
        let mut i = 0;
        while i < list.len() {
            assert!(
                list[i] >= 0 && (list[i] as usize) < WORDS * 64,
                "the words hold the errno"
            );
            let e = list[i] as usize;
            bits[e / 64] |= 1 << (e % 64);
            i += 1;
        }
        l += 1;
    }
    bits
}

/// Whether `errno` is one of the set `bits`; a negative number, or one past its words, is not.
fn holds(bits: &[u64], errno: c_int) -> bool {
    usize::try_from(errno).is_ok_and(|e| {
        bits.get(e / 64)
            .is_some_and(|word| word & (1 << (e % 64)) != 0)
    })
}

/// What an accept that failed with `errno` came to: nothing to take now, no descriptor or memory
/// to give the connection, or a bad descriptor, which no later call mends.
fn taken_by(errno: c_int) -> Taken {
    if holds(&NOTHING_TO_TAKE_BITS, errno) {
        Taken::Nothing
    } else if holds(&NO_ROOM_BITS, errno) {
        Taken::NoRoom
    } else {
        Taken::Gone
    }
}

impl StreamListen for PosixTcpListener {
    type Stream = PosixTcpSocket;

    fn local(&self) -> SocketAddr {
        bound_at(self.fd)
    }

    wz_runtime_coop::with_heap_link_seams! {
        // A listening descriptor polls readable while a connection is queued on it.
        fn input_wait(&self) -> Option<WaitOn> {
            crate::net::wait_on(self.fd)
        }

    }

    fn accept(&self, into: &mut Option<PosixTcpSocket>) -> Taken {
        let fd = accept_on_port(self.fd);
        if fd < 0 {
            return taken_by(errno());
        }
        // Owned by the caller's place from here, its ends learnt there, so a connection that gave
        // up is closed by emptying the place.
        let unlearnt = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0);
        let socket = into.insert(PosixTcpSocket {
            fd,
            local: unlearnt,
            peer: unlearnt,
        });
        // A connection reset between the accept and these calls is one that gave up: nothing to
        // take, and the close is the answer its peer already has. Where the accept takes no flags,
        // the accepted socket is made close-on-exec and non-blocking here, as a dialled one is, the
        // flag set, not inherited, since a BSD accept passes the listener's `O_NONBLOCK` on.
        let set = (ACCEPT_SETS_FLAGS
            || (set_close_on_exec(fd).is_ok() && set_nonblocking(fd, true).is_ok()))
            && connection_options(fd, self.keepalive).is_ok();
        // And on macOS kept from SIGPIPE as a dialled one is (`net::open_socket`), whatever the
        // listener's own setting passed on.
        #[cfg(target_os = "macos")]
        let set = set && set_no_sigpipe(fd).is_ok();
        if set && socket.learn_ends().is_ok() {
            return Taken::Link;
        }
        *into = None;
        Taken::Nothing
    }
}

impl Drop for PosixTcpListener {
    fn drop(&mut self) {
        // SAFETY: `fd` is this listener's own descriptor, closed exactly once.
        unsafe { libc::close(self.fd) };
    }
}

impl StreamSocket for PosixTcpSocket {
    type Error = PosixNetError;
    type Carried = wz_runtime_coop::erased_socket::Present;

    fn open_refused(why: PosixNetError) -> LinkOpenError {
        LinkOpenError::Refused.told_by(|| cause_of(why))
    }

    fn lost_cause_of(error: &PosixNetError) -> wz_session_core::link::LostCause {
        wz_session_core::link::LostCause::OsError(error.errno().unwrap_or(0))
    }

    fn ends(&self) -> StreamEnds<'_> {
        StreamEnds::Ip {
            proto: LinkProto::Tcp,
            local: self.local,
            peer: self.peer,
        }
    }

    fn interfaces_of(&self, address: core::net::IpAddr, each: &mut dyn FnMut(&str)) -> bool {
        crate::interfaces::interface_names_of_address(address, each)
    }

    const WRITES_NOW: bool = true;

    // One `send` on the non-blocking descriptor, taken again when a signal interrupts it: the
    // stack takes what its buffer has room for at that moment, and a buffer with none is `EAGAIN`,
    // read as nothing taken. A peer that closed the stream is an error here, not a SIGPIPE.
    fn write(&self, bytes: &[u8]) -> Result<usize, PosixNetError> {
        loop {
            // SAFETY: `bytes` is live and readable for its length.
            let sent =
                unsafe { libc::send(self.fd, bytes.as_ptr().cast(), bytes.len(), SEND_FLAGS) };
            if sent >= 0 {
                return Ok(sent as usize);
            }
            match errno() {
                libc::EINTR => continue,
                libc::EAGAIN => return Ok(0),
                other => return Err(PosixNetError::Write(other)),
            }
        }
    }

    // One `sendmsg` of the parts, up to `GATHER_PARTS` of them, as `write`'s one `send`: the
    // stack takes what its buffer has room for of them in order, and the link hands the rest again.
    fn write_gather(&self, parts: &[&[u8]]) -> Result<usize, PosixNetError> {
        let mut iov = [libc::iovec {
            iov_base: core::ptr::null_mut(),
            iov_len: 0,
        }; GATHER_PARTS];
        let mut count = 0usize;
        for (slot, part) in iov.iter_mut().zip(parts) {
            slot.iov_base = part.as_ptr().cast_mut().cast();
            slot.iov_len = part.len();
            count = count.saturating_add(1);
        }
        // SAFETY: a `msghdr` of zeroes names no address, no control data and no buffer; the
        // buffers are set below.
        let mut message: libc::msghdr = unsafe { core::mem::zeroed() };
        message.msg_iov = iov.as_mut_ptr();
        // `size_t` or `int` by the host's C library; `count` is at most `GATHER_PARTS`.
        message.msg_iovlen = count as _;
        loop {
            // SAFETY: `message` names `count` live iovecs, each over a part that is live and
            // readable for its length; `sendmsg` only reads them.
            let sent = unsafe { libc::sendmsg(self.fd, &message, SEND_FLAGS) };
            if sent >= 0 {
                return Ok(sent as usize);
            }
            match errno() {
                libc::EINTR => continue,
                libc::EAGAIN => return Ok(0),
                other => return Err(PosixNetError::Write(other)),
            }
        }
    }

    // A connect under way reports room once it ends, made or refused, and `SO_ERROR` says which.
    fn connected(&mut self) -> Result<bool, PosixNetError> {
        if !poll_writable(self.fd, 0) {
            return Ok(false);
        }
        match self.connect_error()? {
            0 => {}
            refused => return Err(PosixNetError::Connect(refused)),
        }
        self.learn_ends()?;
        Ok(true)
    }

    fn wait_readable(&self, timeout_ms: c_int) {
        crate::net::poll_readable(self.fd, timeout_ms);
    }

    // Timed on the host's monotonic clock, as the session's timers are.
    fn wait_writable(&self, timeout_us: u64) -> (bool, u64) {
        let started = crate::PosixClock.now_us();
        let room = poll_writable(self.fd, timeout_us);
        (room, crate::PosixClock.now_us().saturating_sub(started))
    }

    fn wait_to_write(&self, timeout_us: u64, input: bool) -> (WriteWake, u64) {
        crate::net::wait_to_write(self.fd, timeout_us, input)
    }

    fn try_read_by(
        &self,
        _right: wz_runtime_coop::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<usize>, PosixNetError> {
        // SAFETY: `buf` is live and writable for its length.
        let got = unsafe {
            libc::recv(
                self.fd,
                buf.as_mut_ptr().cast(),
                buf.len(),
                libc::MSG_DONTWAIT,
            )
        };
        if got < 0 {
            return match errno() {
                libc::EAGAIN | libc::EINTR => Ok(None),
                other => Err(PosixNetError::Recv(other)),
            };
        }
        Ok(Some(got as usize))
    }

    // The MSS read off the socket as upstream's TCP link reads it on unix
    // (`io/zenoh-links/zenoh-link-tcp/src/unicast.rs` @ `let mss = socket.mss().unwrap_or(mtu as u32) / 2;`),
    // a failed read answered as the failure the rule reads it as.
    fn tcp_connection(&self) -> Option<wz_session_core::session_init_params::TcpConnection> {
        use wz_session_core::session_init_params::{TcpConnection, TcpMss};
        let mut mss: c_int = 0;
        let mut len = core::mem::size_of::<c_int>() as libc::socklen_t;
        // SAFETY: `mss` and `len` are live and writable, and `len` is `mss`'s size.
        let rc = unsafe {
            libc::getsockopt(
                self.fd,
                libc::IPPROTO_TCP,
                libc::TCP_MAXSEG,
                (&mut mss as *mut c_int).cast(),
                &mut len,
            )
        };
        let mss = match u32::try_from(mss) {
            Ok(mss) if rc == 0 => TcpMss::Read(mss),
            _ => TcpMss::Failed,
        };
        Some(TcpConnection {
            v6: self.local.is_ipv6(),
            mss,
        })
    }

    // The sending half alone: the peer reads what was sent, then the FIN, and what it still sends
    // is taken until the socket is let go of, as upstream's TCP link shuts its stream's writing
    // half (`io/zenoh-links/zenoh-link-tcp/src/unicast.rs` @
    // `self.get_mut_socket().shutdown().await`).
    fn shutdown(&self) {
        // SAFETY: plain system call on this socket's own descriptor. A stream already shut is
        // not an error worth reporting here: the link is ending either way.
        unsafe { libc::shutdown(self.fd, libc::SHUT_WR) };
    }

    // The bytes the peer's stack has not acknowledged, which Linux counts with the end of the stream
    // as one more: that one alone is no byte the peer could lose. A socket that tells no count is
    // read as holding some, as one of a platform asked nothing here is.
    fn holds_sent(&self) -> bool {
        #[cfg(any(target_os = "linux", target_os = "android"))]
        {
            let mut held: c_int = 0;
            // SAFETY: `held` is a live, writable `c_int`, which the request writes.
            let rc = unsafe { libc::ioctl(self.fd, libc::TIOCOUTQ, &mut held as *mut c_int) };
            rc != 0 || held > 1
        }
        #[cfg(target_os = "macos")]
        {
            let mut held: c_int = 0;
            let mut length = core::mem::size_of::<c_int>() as libc::socklen_t;
            // SAFETY: `held` and `length` are live and writable, and `length` is `held`'s size.
            let rc = unsafe {
                libc::getsockopt(
                    self.fd,
                    libc::SOL_SOCKET,
                    libc::SO_NWRITE,
                    (&mut held as *mut c_int).cast(),
                    &mut length,
                )
            };
            rc != 0 || held > 0
        }
        #[cfg(not(any(target_os = "linux", target_os = "android", target_os = "macos")))]
        {
            true
        }
    }

    // `tcpi_bytes_acked` and `tcpi_bytes_received`, which the `tcp_info` of a C library may not name:
    // the kernel's own layout of the structure, which it only ever adds to, has them in the sixteenth
    // and the seventeenth eight bytes. A kernel before 4.1 writes fewer. The end of the stream, which
    // `TIOCOUTQ` counts with the bytes as one more while it is unacknowledged, is taken off: the state
    // of the connection, the structure's first byte, says that it is.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    fn peer_counts(&self) -> Option<wz_runtime_coop::session_drive::PeerCounts> {
        // `TCP_FIN_WAIT1`, `TCP_LAST_ACK` and `TCP_CLOSING` of the kernel's `include/net/tcp_states.h`.
        const END_UNACKNOWLEDGED: [u8; 3] = [4, 9, 11];
        // `TCP_CLOSE`, which a reset brings: the count stays as it found it, and nothing tells whether
        // the end is in it. One alone is read as the end, and more as they are.
        const RESET: u8 = 7;
        let mut info = [0u64; 17];
        let size = core::mem::size_of_val(&info) as libc::socklen_t;
        let mut len = size;
        // SAFETY: `info` and `len` are live and writable, and `len` is `info`'s size.
        let rc = unsafe {
            libc::getsockopt(
                self.fd,
                libc::IPPROTO_TCP,
                libc::TCP_INFO,
                info.as_mut_ptr().cast(),
                &mut len,
            )
        };
        if rc != 0 || len < size {
            return None;
        }
        let mut held: c_int = 0;
        // SAFETY: `held` is a live, writable `c_int`, which the request writes.
        let rc = unsafe { libc::ioctl(self.fd, libc::TIOCOUTQ, &mut held as *mut c_int) };
        let [state, ..] = info[0].to_ne_bytes();
        let end = u32::from(END_UNACKNOWLEDGED.contains(&state) || (state == RESET && held == 1));
        Some(wz_runtime_coop::session_drive::PeerCounts {
            acked: info[15] as u32,
            came: info[16] as u32,
            held: if rc == 0 {
                u32::try_from(held).unwrap_or(0).saturating_sub(end)
            } else {
                0
            },
        })
    }

    wz_runtime_coop::with_heap_link_seams! {
        fn input_wait(&self) -> Option<WaitOn> {
            crate::net::wait_on(self.fd)
        }

        fn room_wait(&self) -> Option<WaitOn> {
            crate::net::wait_on(self.fd)
        }

        // A connect under way reports its end as room.
        fn opening_wait(&self) -> Option<wz_runtime_coop::session_drive::LinkWait> {
            self.room_wait().map(wz_runtime_coop::session_drive::LinkWait::room)
        }

        const NAMES_OPENING: bool = true;
    }
}

impl Drop for PosixTcpSocket {
    fn drop(&mut self) {
        // SAFETY: `fd` is this socket's own descriptor, closed exactly once.
        unsafe { libc::close(self.fd) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A POSIX stream reads what is queued in the call that asks: its links post no read into
    /// their buffers and keep them as they did. Turned red (no build) by the constant set on this
    /// platform's stream.
    #[test]
    fn a_posix_stream_names_no_completion() {
        const { assert!(!<PosixTcpSocket as StreamSocket>::COMPLETES_INTO_BUFFER) };
    }

    /// A buffer the kernel capped is told by the bytes it holds, and one it gave whole, or raised to
    /// its least, is not. Turned red by a reading that takes a Linux kernel's doubled size for the
    /// size itself, which calls a halved buffer a whole one.
    #[test]
    fn a_capped_buffer_is_told_by_what_it_holds() {
        let reported = |held: c_int| {
            if cfg!(any(target_os = "linux", target_os = "android")) {
                2 * held
            } else {
                held
            }
        };
        assert_eq!(capped(1 << 20, reported(212_992)), Some(212_992));
        assert_eq!(capped(300_000, reported(212_992)), Some(212_992));
        assert_eq!(capped(212_992, reported(212_992)), None);
        assert_eq!(capped(1, reported(1_152)), None);
    }

    // A port listened on alone has a code to tell, which a build without the heap profile's seams
    // has none of.
    wz_runtime_coop::with_heap_link_seams! {
        /// A port the system refuses is refused with the code it left, one another socket holds as
        /// that. Turned red by a port refused as a dial is, its code dropped.
        #[test]
        fn a_port_refused_is_told_with_the_code_of_its_call() {
            assert_eq!(
                listen_refused(PosixNetError::Bind(libc::EACCES)),
                LinkOpenError::Refused.with_code(Some(libc::EACCES))
            );
            assert_eq!(
                listen_refused(PosixNetError::Bind(libc::EADDRINUSE)),
                LinkOpenError::AddressInUse
            );
            assert_eq!(
                <crate::net::PosixUdpSocket as wz_runtime_coop::udp_link::DatagramSocket>::error_code(
                    &PosixNetError::Bind(libc::EACCES)
                ),
                Some(libc::EACCES)
            );
        }
    }

    /// A dial the kernel has no socket family for is the stack's permanent refusal; a dial with no
    /// descriptor left is worth a later try, and a connection refused is the other end's answer.
    #[test]
    fn a_family_the_kernel_lacks_is_unsupported_and_other_failures_are_not() {
        assert_eq!(
            open_refused(PosixNetError::Socket(libc::EAFNOSUPPORT)),
            LinkOpenError::Unsupported
        );
        assert_eq!(
            open_refused(PosixNetError::Socket(libc::EMFILE)),
            LinkOpenError::Exhausted
        );
        assert_eq!(
            open_refused(PosixNetError::Connect(libc::ECONNREFUSED)),
            LinkOpenError::Refused
        );
    }

    /// A dial the kernel refuses is told by the kernel's own number, a network with no way to the
    /// address apart from a node that takes no connection there, as it began and as a later ask of it
    /// found. A build whose session core keeps no cause (`call-cause`) tells each as refused. Turned
    /// red by a dial that answers the refusal's word alone.
    #[test]
    fn a_refused_dial_is_told_by_the_kernels_number() {
        use wz_session_core::link::LinkCauseKind;
        for (errno, kind) in [
            (libc::ECONNREFUSED, LinkCauseKind::Refused),
            (libc::ENETUNREACH, LinkCauseKind::Unreachable),
            (libc::EHOSTUNREACH, LinkCauseKind::Unreachable),
            (libc::ETIMEDOUT, LinkCauseKind::Timeout),
        ] {
            let error = PosixNetError::Connect(errno);
            let told = LinkOpenError::Refused.told_by(|| LinkCause::new(kind, errno));
            assert_eq!(dial_refused(error), told);
            assert_eq!(PosixTcpSocket::open_refused(error), told);
        }
        assert_eq!(
            dial_refused(PosixNetError::Socket(libc::EMFILE)),
            LinkOpenError::Exhausted
                .told_by(|| LinkCause::new(LinkCauseKind::NoSocket, libc::EMFILE))
        );
    }

    /// A failed accept answers by its errno as the accept(2) groups them: every number that leaves
    /// nothing to take is `Nothing`, every one of no room is `NoRoom`, and any other, a negative
    /// one and one past the sets' words among them, is `Gone`. Turned red by a number left
    /// out of its set, by a set tested at the wrong bit, or by a word of the sets read past its end.
    #[test]
    fn a_failed_accept_answers_by_its_errnos_set() {
        for &e in NOTHING_TO_TAKE.iter().chain(OFF_THE_NETWORK) {
            assert_eq!(taken_by(e), Taken::Nothing, "errno {e}");
        }
        #[cfg(not(target_os = "macos"))]
        assert_eq!(taken_by(libc::ENONET), Taken::Nothing);
        for e in [libc::EMFILE, libc::ENFILE, libc::ENOBUFS, libc::ENOMEM] {
            assert_eq!(taken_by(e), Taken::NoRoom, "errno {e}");
        }
        let words = c_int::try_from(ACCEPT_ERRNO_WORDS * 64).expect("a few words");
        for e in [
            libc::EBADF,
            libc::EINVAL,
            libc::ENOTSOCK,
            0,
            -1,
            words,
            c_int::MAX,
        ] {
            assert_eq!(taken_by(e), Taken::Gone, "errno {e}");
        }
        // Each errno lies in one set, so the order the sets are asked in decides nothing.
        for e in 0..words {
            let both = holds(&NOTHING_TO_TAKE_BITS, e) && holds(&NO_ROOM_BITS, e);
            assert!(!both, "errno {e}");
        }
    }
}
