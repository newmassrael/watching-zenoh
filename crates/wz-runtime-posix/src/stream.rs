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
//! holds, before it connects or binds, as upstream's tcp link sizes its socket at its making.

use core::ffi::c_int;
use core::net::SocketAddr;

use wz_runtime_coop::session_drive::LinkProto;
use wz_session_core::transport_refusal::LinkOpenError;
// Compiled where the runtime declares the heap profile's seams (`with_heap_link_seams!`), as every
// implementation of them below is.
wz_runtime_coop::with_heap_link_seams! {
    use wz_runtime_coop::session_drive::WaitOn;
}
#[cfg(feature = "stream-socket-buffers")]
use wz_runtime_coop::stream_link::endpoint_buffers;
use wz_runtime_coop::stream_link::{
    DialPeer, StreamDial, StreamEnds, StreamListen, StreamSocket, Taken,
};
use wz_runtime_coop::ClockSource;
use wz_session_core::locator_grammar::StreamBuffers;
use wz_session_core::policy::TcpKeepalive;
use wz_session_core::policy_binding::PolicyValue;

#[cfg(not(target_os = "linux"))]
use crate::net::set_close_on_exec;
#[cfg(target_os = "macos")]
use crate::net::set_no_sigpipe;
use crate::net::{
    call_at, errno, family_of, name_of, open_socket, poll_writable, set_flag, set_nonblocking,
    set_option, PosixNetError,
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
/// `int` is asked as the widest one, which the kernel caps at its own maximum as it caps any.
fn size_buffers(fd: c_int, buffers: StreamBuffers) -> Result<(), PosixNetError> {
    for (name, size) in [
        (libc::SO_SNDBUF, buffers.send),
        (libc::SO_RCVBUF, buffers.receive),
    ] {
        if let Some(size) = size {
            let bytes = c_int::try_from(size).unwrap_or(c_int::MAX);
            set_option(fd, libc::SOL_SOCKET, name, &bytes).map_err(PosixNetError::Buffer)?;
        }
    }
    Ok(())
}

/// Ask the kernel to probe `fd`'s connection while it idles (`SO_KEEPALIVE`) where `keepalive` is
/// `on`, as zenoh-pico sets it on the socket it dials, the one it listens on and each it accepts
/// (`vendor/zenoh-pico/src/link/transport/tcp/tcp_posix.c` @
/// `if (setsockopt(con_socket, SOL_SOCKET, SO_KEEPALIVE, (void *)&flags, sizeof(flags)) < 0) {`), so
/// a peer that vanished without closing is found below the lease too; `os-default` leaves the
/// kernel's setting, as zenoh's TCP link does. Every TCP socket of this host takes it here.
fn keep_alive(fd: c_int, keepalive: TcpKeepalive) -> Result<(), PosixNetError> {
    match keepalive {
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
        _ => LinkOpenError::Refused,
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
        let fd = stream_socket(&to)?;
        // Owned from here, so an early return closes it.
        let this = Self {
            fd,
            local: to,
            peer: to,
        };
        size_buffers(fd, buffers)?;
        connection_options(fd, keepalive)?;
        set_nonblocking(fd, true).map_err(PosixNetError::NonBlocking)?;
        match call_at(fd, to, libc::connect) {
            // Under way, which `connected` reads; a signal does not stop it either.
            Ok(()) | Err(libc::EINPROGRESS | libc::EINTR) => {}
            Err(refused) => return Err(PosixNetError::Connect(refused)),
        }
        Ok(this)
    }

    /// [`Self::connect_with`], waiting no longer than `wait_us` for the other end to answer: a
    /// connect it has not answered by then is given up as timed out (`ETIMEDOUT`, the kernel's
    /// own answer once its SYN retries run out), so a host that drops the SYN holds the caller that
    /// long and not for the kernel's minutes. The stream does not block from then on. Never
    /// inlined, so an image whose dials of every kind call it holds the wait once.
    #[inline(never)]
    pub fn connect_within(
        to: SocketAddr,
        buffers: StreamBuffers,
        keepalive: TcpKeepalive,
        wait_us: u64,
    ) -> Result<Self, PosixNetError> {
        let mut this = Self::connect_started_with(to, buffers, keepalive)?;
        let started = crate::PosixClock.now_us();
        loop {
            if this.connected()? {
                return Ok(this);
            }
            let spent = crate::PosixClock.now_us().saturating_sub(started);
            match wait_us.checked_sub(spent) {
                Some(left) if left > 0 => {
                    poll_writable(this.fd, left);
                }
                _ => return Err(PosixNetError::Connect(libc::ETIMEDOUT)),
            }
        }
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

impl StreamDial for PosixTcpDial {
    type Stream = PosixTcpSocket;

    fn dial(&self, to: SocketAddr) -> Result<PosixTcpSocket, LinkOpenError> {
        PosixTcpSocket::connect_with(to, self.layer(), self.keepalive).map_err(open_refused)
    }

    fn dial_started(&self, to: SocketAddr) -> Result<PosixTcpSocket, LinkOpenError> {
        PosixTcpSocket::connect_started_with(to, self.layer(), self.keepalive).map_err(open_refused)
    }

    // The socket is sized as the endpoint states, over the kind's layer.
    #[cfg(feature = "stream-socket-buffers")]
    fn dial_for(
        &self,
        to: SocketAddr,
        peer: DialPeer<'_>,
    ) -> Result<PosixTcpSocket, LinkOpenError> {
        let buffers = endpoint_buffers(peer.endpoint())?.over(self.layer);
        PosixTcpSocket::connect_with(to, buffers, self.keepalive).map_err(open_refused)
    }

    #[cfg(feature = "stream-socket-buffers")]
    fn dial_started_for(
        &self,
        to: SocketAddr,
        peer: DialPeer<'_>,
    ) -> Result<PosixTcpSocket, LinkOpenError> {
        let buffers = endpoint_buffers(peer.endpoint())?.over(self.layer);
        PosixTcpSocket::connect_started_with(to, buffers, self.keepalive).map_err(open_refused)
    }

    // The kernel's blocking connect waits out its SYN retries, minutes; the connect is begun
    // without waiting and given up once the session's time for an endpoint is spent.
    fn dial_within_for(
        &self,
        to: SocketAddr,
        peer: DialPeer<'_>,
        wait_ms: u64,
    ) -> Result<PosixTcpSocket, LinkOpenError> {
        let buffers = self.buffers_for(peer)?;
        PosixTcpSocket::connect_within(to, buffers, self.keepalive, wait_ms.saturating_mul(1_000))
            .map_err(open_refused)
    }

    wz_runtime_coop::with_heap_link_seams! {
        type Listener = PosixTcpListener;

        fn listen(&self, at: SocketAddr) -> Result<PosixTcpListener, LinkOpenError> {
            PosixTcpListener::bind_with(at, self.layer(), self.keepalive).map_err(open_refused)
        }

        // The port's socket is sized as the endpoint states, and the kernel gives each connection
        // it accepts the listening socket's buffers.
        #[cfg(feature = "stream-socket-buffers")]
        fn listen_for(&self, at: SocketAddr, endpoint: &str) -> Result<PosixTcpListener, LinkOpenError> {
            let buffers = endpoint_buffers(endpoint)?.over(self.layer);
            PosixTcpListener::bind_with(at, buffers, self.keepalive).map_err(open_refused)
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
    local: SocketAddr,
    /// Whether the port's socket and each connection it accepts are kept alive (`keep_alive`).
    keepalive: TcpKeepalive,
}

impl PosixTcpListener {
    /// The connections that may queue on the port before the kernel refuses new ones: a node
    /// takes them off in its next loop pass, so a handful covers clients arriving together.
    const BACKLOG: c_int = 8;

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
        let fd = stream_socket(&at)?;
        // Owned from here, so an early return closes it.
        let mut this = Self {
            fd,
            local: at,
            keepalive,
        };
        size_buffers(fd, buffers)?;
        keep_alive(fd, keepalive)?;
        // The listener never waits: a pass of the node's loop asks, and nothing queued is an answer.
        set_nonblocking(fd, true).map_err(PosixNetError::NonBlocking)?;
        set_flag(fd, libc::SOL_SOCKET, libc::SO_REUSEADDR).map_err(PosixNetError::ReuseAddr)?;
        call_at(fd, at, libc::bind).map_err(PosixNetError::Bind)?;
        // SAFETY: plain system call with value arguments.
        if unsafe { libc::listen(fd, Self::BACKLOG) } != 0 {
            return Err(PosixNetError::Listen(errno()));
        }
        name_of(fd, libc::getsockname, &mut this.local).map_err(PosixNetError::SockName)?;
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
        self.local
    }

    wz_runtime_coop::with_heap_link_seams! {
        // A listening descriptor polls readable while a connection is queued on it.
        fn input_wait(&self) -> Option<WaitOn> {
            crate::net::wait_on(self.fd)
        }

    }

    fn accept(&self, into: &mut Option<PosixTcpSocket>) -> Taken {
        // Linux's accept makes the connection close-on-exec and non-blocking in the same call, as
        // a dialled socket is (`net::open_socket`, `set_nonblocking`).
        #[cfg(target_os = "linux")]
        // SAFETY: a null address and length ask for no peer name; the descriptor is this
        // listener's own.
        let fd = unsafe {
            libc::accept4(
                self.fd,
                core::ptr::null_mut(),
                core::ptr::null_mut(),
                libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK,
            )
        };
        #[cfg(not(target_os = "linux"))]
        // SAFETY: a null address and length ask for no peer name; the descriptor is this
        // listener's own.
        let fd = unsafe { libc::accept(self.fd, core::ptr::null_mut(), core::ptr::null_mut()) };
        if fd < 0 {
            return taken_by(errno());
        }
        // Owned by the caller's place from here, its ends learnt there, so a connection that gave
        // up is closed by emptying the place.
        let socket = into.insert(PosixTcpSocket {
            fd,
            local: self.local,
            peer: self.local,
        });
        // A connection reset between the accept and these calls is one that gave up: nothing to
        // take, and the close is the answer its peer already has. Where the accept takes no flags
        // (Neutrino's, the BSDs'), the accepted socket is made close-on-exec and non-blocking here,
        // the flag set, not inherited, since a BSD accept passes the listener's `O_NONBLOCK` on.
        #[cfg(not(target_os = "linux"))]
        let set = set_close_on_exec(fd).is_ok() && set_nonblocking(fd, true).is_ok();
        #[cfg(target_os = "linux")]
        let set = true;
        let set = set && connection_options(fd, self.keepalive).is_ok();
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
        let mut pfd = libc::pollfd {
            fd: self.fd,
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one live `pollfd`; the timeout bounds the wait. A failed or interrupted wait is
        // a quiet socket here: the read that follows reads and reports the error.
        unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
    }

    // Timed on the host's monotonic clock, as the session's timers are.
    fn wait_writable(&self, timeout_us: u64) -> (bool, u64) {
        let started = crate::PosixClock.now_us();
        let room = poll_writable(self.fd, timeout_us);
        (room, crate::PosixClock.now_us().saturating_sub(started))
    }

    fn try_read(&self, buf: &mut [u8]) -> Result<Option<usize>, PosixNetError> {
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

    wz_runtime_coop::with_heap_link_seams! {
        fn input_wait(&self) -> Option<WaitOn> {
            crate::net::wait_on(self.fd)
        }

        fn room_wait(&self) -> Option<WaitOn> {
            crate::net::wait_on(self.fd)
        }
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

    /// A stream over the loopback is on the host's loopback NIC, as its own end's address says.
    /// Turned red by a stream that leaves the question to the provided answer (undetermined).
    #[cfg(target_os = "linux")]
    #[test]
    fn a_loopback_stream_is_on_the_loopback_nic() {
        let (near, _far) = pair();
        let mut named = std::vec::Vec::new();
        assert!(
            near.interfaces_of(ip_ends(&near).0.ip(), &mut |name: &str| {
                named.push(std::string::String::from(name));
            }),
            "the host's list was read"
        );
        assert_eq!(named, ["lo"]);
    }

    /// A stream reads the MSS of its connection, as upstream's TCP link does on unix, and names its
    /// own address's family. Turned red by a stream left at the provided answer, or by one that
    /// does not read the option.
    #[test]
    fn a_stream_reads_the_mss_of_its_connection() {
        use wz_session_core::session_init_params::{TcpConnection, TcpMss};
        let (near, _far) = pair();
        let Some(TcpConnection {
            v6,
            mss: TcpMss::Read(mss),
        }) = near.tcp_connection()
        else {
            panic!("a read MSS, got {:?}", near.tcp_connection());
        };
        assert!(!v6, "a connection over the IPv4 loopback");
        assert!(mss > 0, "the stack's MSS, got {mss}");
    }

    /// The parts of a gathered write reach the peer as one run of bytes, in order, and the write
    /// answers every byte of them taken; no part answers none. Turned red by a write that sends
    /// the first part alone, or the parts out of order.
    #[test]
    fn a_gathered_write_sends_its_parts_in_order() {
        let (near, mut far) = pair();
        let parts: [&[u8]; 3] = [b"one", b"", b"three"];
        assert_eq!(near.write_gather(&parts), Ok(8));
        let mut got = [0u8; 8];
        far.read_exact(&mut got).expect("the peer reads both parts");
        assert_eq!(&got, b"onethree");
        assert_eq!(near.write_gather(&[]), Ok(0), "no part, no byte");
    }

    /// This end's address and the peer's, of a stream over IP.
    fn ip_ends(stream: &PosixTcpSocket) -> (SocketAddr, SocketAddr) {
        stream.ends().ip().expect("a stream over IP")
    }
    use core::mem::size_of;
    use core::net::{Ipv4Addr, Ipv6Addr};
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};

    const LOOPBACK: Ipv4Addr = Ipv4Addr::LOCALHOST;

    /// `port` on the IPv4 loopback.
    fn at(port: u16) -> SocketAddr {
        SocketAddr::from((LOOPBACK, port))
    }

    /// A receive buffer held small is what the kernel then reports for the stream, at most twice
    /// what was asked (Linux keeps double the value for its own bookkeeping); CONTROL: the buffer
    /// the kernel gave the stream before is larger than that.
    #[test]
    fn a_held_receive_buffer_is_the_one_the_kernel_reports() {
        const ASKED: c_int = 4096;
        let (near, _far) = pair();
        let reported = |stream: &PosixTcpSocket| {
            let mut bytes: c_int = 0;
            let mut len = size_of::<c_int>() as libc::socklen_t;
            // SAFETY: `bytes` and `len` are live and writable, and `len` is `bytes`'s size.
            let rc = unsafe {
                libc::getsockopt(
                    stream.fd,
                    libc::SOL_SOCKET,
                    libc::SO_RCVBUF,
                    (&mut bytes as *mut c_int).cast(),
                    &mut len,
                )
            };
            assert_eq!(rc, 0, "the kernel reports the buffer");
            bytes
        };
        assert!(
            reported(&near) > 2 * ASKED,
            "CONTROL: the stream began with a larger buffer"
        );
        assert_eq!(near.hold_receive_buffer(ASKED), Ok(()));
        let held = reported(&near);
        assert!(
            (1..=2 * ASKED).contains(&held),
            "the kernel holds {held} bytes for a buffer of {ASKED}"
        );
    }

    /// A connection: this crate's socket, and the far end as std accepted it.
    fn pair() -> (PosixTcpSocket, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a listener");
        let port = listener.local_addr().expect("its port").port();
        let near = PosixTcpSocket::connect(at(port)).expect("a connection");
        let (far, _) = listener.accept().expect("the far end");
        (near, far)
    }

    /// A write to a stream this end has shut is the system's refusal, reported as the stream's
    /// failure and not read as a full stream that took nothing; the write that waits for room
    /// reports it too, where it would wait for room that never comes. CONTROL: the same writes on
    /// an open stream deliver their bytes in order.
    #[test]
    fn a_write_to_a_shut_stream_is_refused_and_not_read_as_no_room() {
        let (near, mut far) = pair();
        assert_eq!(near.write(b"ab"), Ok(2), "CONTROL: an open stream takes it");
        near.write_all(b"cd")
            .expect("CONTROL: and every byte of a write that waits");
        let mut got = [0u8; 4];
        far.read_exact(&mut got).expect("the bytes");
        assert_eq!(&got, b"abcd");
        near.shutdown();
        assert_eq!(near.write(b"late"), Err(PosixNetError::Write(libc::EPIPE)));
        assert_eq!(
            near.write_all(b"late"),
            Err(PosixNetError::Write(libc::EPIPE))
        );
    }

    /// A connection to an IPv6 address is a socket of its family, both of whose ends the kernel
    /// names in it; a listener on one takes connections from it. Needs the host's IPv6 loopback.
    #[test]
    fn an_ipv6_connection_and_listener_name_their_ends_in_their_family() {
        let far = TcpListener::bind((Ipv6Addr::LOCALHOST, 0)).expect("an IPv6 listener");
        let near = PosixTcpSocket::connect(far.local_addr().unwrap()).expect("a connection");
        let (taken, from) = far.accept().expect("the far end");
        assert_eq!(ip_ends(&near).1, far.local_addr().unwrap());
        assert_eq!(ip_ends(&near).0, from);
        assert_eq!(taken.local_addr().unwrap(), ip_ends(&near).1);

        let listener =
            PosixTcpListener::bind(SocketAddr::from((Ipv6Addr::LOCALHOST, 0))).expect("a listener");
        assert!(listener.local().is_ipv6());
        assert_ne!(listener.local().port(), 0);
        let dialler = TcpStream::connect(listener.local()).expect("a connection");
        let accepted = accepted(&listener);
        assert_eq!(ip_ends(&accepted).1, dialler.local_addr().unwrap());
        assert_eq!(ip_ends(&accepted).0, listener.local());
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

    /// Read until `want` bytes have come, waiting on the socket between reads.
    fn read_exactly(socket: &PosixTcpSocket, want: usize) -> std::vec::Vec<u8> {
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

    /// A stream whose peer does not read stops being writable once the stacks hold all they
    /// will, and is writable again once the peer reads: the room a sender of the cooperative
    /// engine waits for. The writes are small enough that a stream that says it is writable takes
    /// each without blocking.
    #[test]
    fn a_stream_the_peer_does_not_read_stops_being_writable_until_it_reads() {
        let (near, mut far) = pair();
        assert!(near.wait_writable(1_000).0, "an empty stream takes bytes");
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
        let mut buf = [0u8; 64 * 1024];
        let mut read = 0usize;
        while !near.wait_writable(0).0 {
            let n = far.read(&mut buf).expect("the far end reads");
            assert_ne!(n, 0, "the stream ended");
            read += n;
            assert!(read <= written, "read more than was written");
        }
        assert!(
            near.wait_writable(1_000).0,
            "read down, the stream takes bytes again"
        );
    }

    /// A write that does not wait takes what the stream has room for and says how much: all of a
    /// write to a stream with room, in order, and nothing once the peer has stopped reading and
    /// the stacks hold all they will, which it answers at once where a write that waits would wait
    /// for the peer.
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

    /// Whether `fd` is non-blocking (its `O_NONBLOCK` read back).
    fn non_blocking(fd: c_int) -> bool {
        // SAFETY: plain system call with value arguments.
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        assert!(flags >= 0, "the kernel reads the flags back");
        flags & libc::O_NONBLOCK != 0
    }

    /// A stream is non-blocking once it carries bytes, dialled, made from a connect begun without
    /// waiting, or accepted: a send to a stream the peer does not read then answers nothing taken
    /// at once on every host, where macOS's send waits for room on a blocking descriptor whatever
    /// flag it passes. Turned red by a connect, a made connect or an accept that leaves the
    /// descriptor blocking.
    #[test]
    fn a_dialled_a_made_and_an_accepted_stream_never_block() {
        use std::time::{Duration, Instant};

        let (near, _far) = pair();
        assert!(non_blocking(near.fd), "a dialled stream");

        let listener = TcpListener::bind("127.0.0.1:0").expect("a listener");
        let mut made = PosixTcpSocket::connect_started(listener.local_addr().expect("its port"))
            .expect("a connect begun");
        let until = Instant::now() + Duration::from_secs(5);
        while !made.connected().expect("the connect is not refused") {
            assert!(Instant::now() < until, "the connect was never made");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(non_blocking(made.fd), "a stream made from a connect begun");

        let (listening, port) = listening();
        let _dialler = std_connect(port);
        assert!(non_blocking(accepted(&listening).fd), "an accepted stream");
    }

    /// A timed wait for room measures its time on the host's clock: room on an empty stream is
    /// found well inside the wait, and a stream the peer does not read is waited on for about the
    /// whole of it.
    #[test]
    fn a_timed_wait_for_room_reports_the_time_it_took() {
        use std::os::fd::AsRawFd;

        let (near, far) = pair();
        // Small buffers at both ends, so the stacks are full after a few writes: a loopback
        // connection grows them to megabytes otherwise, and keeps moving bytes into the far end's
        // buffer after a write was refused, which gives the near end room again.
        set_buffer(near.fd, libc::SO_SNDBUF, 4096);
        set_buffer(far.as_raw_fd(), libc::SO_RCVBUF, 4096);
        let (room, took_us) = near.wait_writable(2_000_000);
        assert!(room, "an empty stream takes bytes");
        assert!(took_us < 1_000_000, "found at once, not after {took_us} us");
        // Fill until a write that does not wait is refused, and again whenever the stacks have
        // since moved bytes on and made room, until a wait finds none.
        let chunk = [0x5au8; 1024];
        let mut waits = 0;
        let took_us = loop {
            loop {
                match near.write(&chunk) {
                    Ok(0) => break,
                    Ok(_) => {}
                    other => panic!("a write to a sound stream: {other:?}"),
                }
            }
            let (room, took_us) = near.wait_writable(50_000);
            if !room {
                break took_us;
            }
            waits += 1;
            assert!(waits < 1_000, "the stream never filled");
        };
        assert!(took_us >= 40_000, "the wait took its time: {took_us} us");
    }

    wz_runtime_coop::with_heap_link_seams! {
        /// A link its stack set to be waited on by its owner, over a TCP stream, names that
        /// stream's descriptor to its owner. Turned red by a stream of this type whose
        /// `input_wait` names nothing, whose link then stays waited for in its own loop.
        #[cfg(feature = "alloc")]
        #[test]
        fn a_stream_link_its_owner_waits_for_names_the_streams_wait() {
            use wz_runtime_coop::link_body::LinkBody;
            use wz_runtime_coop::link_storage::{RxRegion, TxRegion};
            use wz_runtime_coop::session_drive::SessionDatagramLink;
            use wz_runtime_coop::stream_link::link_over;

            let (near, _far) = pair();
            let named = crate::net::wait_on(near.fd);
            assert!(named.is_some(), "CONTROL: an opened stream names its descriptor");
            let tx: TxRegion = TxRegion::heap(2, 2048);
            let link: LinkBody<wz_runtime_coop::erased_socket::OneStream<PosixTcpSocket>> =
                link_over(near, RxRegion::own(std::vec![0u8; 4096]), tx).into();
            let link = link.waited_by_owner();
            assert_eq!(link.input_wait(), named);
        }
    }

    /// The socket buffer `option` (`SO_SNDBUF`, `SO_RCVBUF`) the kernel reports of `fd`.
    #[cfg(feature = "stream-socket-buffers")]
    fn buffer_of(fd: c_int, option: c_int) -> c_int {
        let mut bytes: c_int = 0;
        let mut len = size_of::<c_int>() as libc::socklen_t;
        // SAFETY: `bytes` and `len` are live and writable, and `len` is `bytes`'s size.
        let rc = unsafe {
            libc::getsockopt(
                fd,
                libc::SOL_SOCKET,
                option,
                (&mut bytes as *mut c_int).cast(),
                &mut len,
            )
        };
        assert_eq!(rc, 0, "the kernel reports the buffer");
        bytes
    }

    /// A dial and a port size their sockets as the endpoint's `#config` states, the kernel
    /// reporting what it reports of a socket set to the same sizes directly, and a connection the
    /// port accepts takes the port's; an endpoint that states none leaves the kernel's own, and a
    /// value the grammar refuses opens nothing. Turned red by a dial or a listener that drops the
    /// endpoint (`StreamDial::dial_for` and `listen_for` left to the provided forms, which refuse).
    #[cfg(feature = "stream-socket-buffers")]
    #[test]
    fn a_dial_and_a_port_size_their_sockets_as_the_endpoint_states() {
        use wz_runtime_coop::stream_link::DialPeer;
        const SEND: c_int = 8192;
        const RECEIVE: c_int = 16384;
        let control = stream_socket(&at(0)).expect("a control socket");
        set_buffer(control, libc::SO_SNDBUF, SEND);
        set_buffer(control, libc::SO_RCVBUF, RECEIVE);
        let (send, receive) = (
            buffer_of(control, libc::SO_SNDBUF),
            buffer_of(control, libc::SO_RCVBUF),
        );
        // SAFETY: the control socket is this test's own and closed once.
        unsafe { libc::close(control) };

        let port = PosixTcpListener::bind_sized(
            at(0),
            endpoint_buffers("tcp/127.0.0.1:0#so_sndbuf=8192;so_rcvbuf=16384")
                .expect("the endpoint's buffers"),
        )
        .expect("a sized port");
        assert_eq!(buffer_of(port.fd, libc::SO_RCVBUF), receive);
        let to = port.local();
        let text = std::format!("tcp/127.0.0.1:{}#so_rcvbuf=16384;so_sndbuf=8192", to.port());
        let near = PosixTcpDial::DEFAULT
            .dial_for(to, DialPeer::of(&text))
            .expect("a sized dial");
        assert_eq!(buffer_of(near.fd, libc::SO_SNDBUF), send);
        assert_eq!(buffer_of(near.fd, libc::SO_RCVBUF), receive);
        let far = accepted(&port);
        assert_eq!(
            buffer_of(far.fd, libc::SO_RCVBUF),
            receive,
            "an accepted connection takes the port's"
        );
        let started = PosixTcpDial::DEFAULT
            .dial_started_for(to, DialPeer::of(&text))
            .expect("a sized dial begun");
        assert_eq!(buffer_of(started.fd, libc::SO_RCVBUF), receive);

        let plain = PosixTcpDial::DEFAULT
            .dial_for(to, DialPeer::of("tcp/127.0.0.1:1"))
            .expect("CONTROL: a dial of an endpoint that states no buffer");
        assert_ne!(
            buffer_of(plain.fd, libc::SO_RCVBUF),
            receive,
            "CONTROL: the kernel's own buffer differs"
        );
        assert_eq!(
            PosixTcpDial::DEFAULT
                .dial_for(to, DialPeer::of("tcp/127.0.0.1:1#so_rcvbuf=big"))
                .err(),
            Some(LinkOpenError::Unsupported)
        );
        wz_runtime_coop::with_heap_link_seams! {
            #[cfg(feature = "alloc")]
            {
                let listened = PosixTcpDial::DEFAULT
                    .listen_for(at(0), "tcp/127.0.0.1:0#so_rcvbuf=16384")
                    .expect("a sized port through the dial");
                let to = listened.local();
                let _near = std_connect(to.port());
                let mut far = None;
                for _ in 0..200 {
                    far = listened.accepted().expect("a sound port");
                    if far.is_some() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                let far = far.expect("a connection arrived");
                assert_eq!(buffer_of(far.fd, libc::SO_RCVBUF), receive);
                assert!(PosixTcpDial::DEFAULT
                    .listen_for(at(0), "tcp/127.0.0.1:0#so_sndbuf=-1")
                    .is_err());
            }
        }
    }

    /// A dial of a kind's layer gives each socket it opens the layer where the endpoint states no
    /// buffer, the endpoint's own laid over it key by key, a dial no endpoint names and a port
    /// alike, each read back from the kernel against a socket set directly; the dial of no layer
    /// is the CONTROL. Turned red by a dial that drops its layer (`layer()` answering `NONE`) or
    /// lays it over the endpoint's own.
    #[cfg(feature = "stream-socket-buffers")]
    #[test]
    fn a_dial_of_a_kinds_layer_sizes_its_sockets_beneath_the_endpoints_own() {
        use wz_runtime_coop::stream_link::DialPeer;
        let kernels = |option: c_int, bytes: c_int| {
            let probe = stream_socket(&at(0)).expect("a probe socket");
            set_buffer(probe, option, bytes);
            let size = buffer_of(probe, option);
            // SAFETY: the probe socket is this test's own and closed once.
            unsafe { libc::close(probe) };
            size
        };
        let (send, receive, endpoints) = (
            kernels(libc::SO_SNDBUF, 8192),
            kernels(libc::SO_RCVBUF, 16384),
            kernels(libc::SO_RCVBUF, 32768),
        );
        let layered = PosixTcpDial::of_layer(StreamBuffers {
            send: Some(8192),
            receive: Some(16384),
        });
        assert_ne!(layered, PosixTcpDial::DEFAULT);
        let port = PosixTcpListener::bind(at(0)).expect("a port");
        let to = port.local();

        let plain = PosixTcpDial::DEFAULT.dial(to).expect("CONTROL: a dial");
        assert_ne!(
            buffer_of(plain.fd, libc::SO_RCVBUF),
            receive,
            "CONTROL: the kernel's own buffer differs"
        );
        let near = layered.dial(to).expect("a dial of the layer");
        assert_eq!(buffer_of(near.fd, libc::SO_SNDBUF), send);
        assert_eq!(buffer_of(near.fd, libc::SO_RCVBUF), receive);
        let started = layered.dial_started(to).expect("a dial of the layer begun");
        assert_eq!(buffer_of(started.fd, libc::SO_RCVBUF), receive);
        let unnamed = layered
            .dial_for(to, DialPeer::NONE)
            .expect("a dial no endpoint names");
        assert_eq!(buffer_of(unnamed.fd, libc::SO_RCVBUF), receive);
        let text = std::format!("tcp/127.0.0.1:{}#so_rcvbuf=32768", to.port());
        let over = layered
            .dial_for(to, DialPeer::of(&text))
            .expect("a dial of the endpoint over the layer");
        assert_eq!(buffer_of(over.fd, libc::SO_SNDBUF), send, "the layer's");
        assert_eq!(
            buffer_of(over.fd, libc::SO_RCVBUF),
            endpoints,
            "the endpoint's own"
        );
        let over = layered
            .dial_started_for(to, DialPeer::of(&text))
            .expect("a dial of the endpoint over the layer begun");
        assert_eq!(buffer_of(over.fd, libc::SO_RCVBUF), endpoints);
        wz_runtime_coop::with_heap_link_seams! {
            #[cfg(feature = "alloc")]
            {
                let listened = layered.listen(at(0)).expect("a port of the layer");
                let _near = std_connect(listened.local().port());
                let mut far = None;
                for _ in 0..200 {
                    far = listened.accepted().expect("a sound port");
                    if far.is_some() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                let far = far.expect("a connection arrived");
                assert_eq!(buffer_of(far.fd, libc::SO_RCVBUF), receive);
                let listened = layered
                    .listen_for(at(0), "tcp/127.0.0.1:0#so_rcvbuf=32768")
                    .expect("a port of the endpoint over the layer");
                let _near = std_connect(listened.local().port());
                let mut far = None;
                for _ in 0..200 {
                    far = listened.accepted().expect("a sound port");
                    if far.is_some() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                let far = far.expect("a connection arrived");
                assert_eq!(buffer_of(far.fd, libc::SO_RCVBUF), endpoints);
                assert_eq!(buffer_of(far.fd, libc::SO_SNDBUF), send);
            }
        }
    }

    /// Set the socket buffer `option` (`SO_SNDBUF`, `SO_RCVBUF`) of `fd` to `bytes`.
    fn set_buffer(fd: c_int, option: c_int, bytes: c_int) {
        // SAFETY: `bytes` is a live `c_int` and the length passed is its size.
        let rc = unsafe {
            libc::setsockopt(
                fd,
                libc::SOL_SOCKET,
                option,
                (&bytes as *const c_int).cast(),
                size_of::<c_int>() as libc::socklen_t,
            )
        };
        assert_eq!(rc, 0, "the kernel takes a buffer size");
    }

    wz_runtime_coop::with_heap_link_seams! {
        /// A link that took only part of a frame is woken by its stream's room alone: its owner's
        /// wait, made for room as well while the link owes the stream (`LinkWait::input_or_room`),
        /// ends once the far
        /// end reads, with no input and no send, and the one step it wakes writes the rest, every
        /// frame arriving whole and in order. CONTROL: the owner's wait for input alone, while
        /// nothing is owed and the stream has room, sleeps its whole time.
        #[cfg(feature = "alloc")]
        #[test]
        fn a_link_that_owes_the_stream_is_woken_by_room_and_writes_the_rest() {
            use std::time::{Duration, Instant};
            use wz_runtime_coop::link_body::LinkBody;
            use wz_runtime_coop::link_storage::TxRegion;
            use wz_runtime_coop::session_drive::{LinkWait, LinkWaits, SessionDatagramLink};
            use wz_runtime_coop::stream_link::StreamFlow;
            use wz_session_core::link::{BoxedLinkDriver, LinkSendOutcome};
            use wz_session_core::reliability::Reliability;

            let (near, mut far) = pair();
            let link: LinkBody<wz_runtime_coop::erased_socket::OneStream<PosixTcpSocket>> =
                StreamFlow::with_buffers(near, 4096, TxRegion::heap(2, 2048)).into();
            let link = link.waited_by_owner();
            let on = link.input_wait().expect("the owner's wait");
            let waits = crate::net::PosixWaits;

            assert!(!link.owes_write(), "CONTROL: nothing is owed");
            let started = Instant::now();
            waits.wait(&[LinkWait::input(on)], 200_000);
            assert!(
                started.elapsed() >= Duration::from_millis(150),
                "CONTROL: a wait for input alone is not woken by room"
            );

            let frame = [0x5au8; 1000];
            let mut frames = 0usize;
            while !link.owes_write() {
                assert_eq!(
                    link.send_blocking(&frame, Reliability::Reliable),
                    LinkSendOutcome::Sent
                );
                frames += 1;
                assert!(frames < 1 << 16, "the stream never filled");
            }
            let total = frames * (2 + frame.len());
            let reader = std::thread::spawn(move || {
                let mut got = std::vec![0u8; total];
                far.read_exact(&mut got).expect("every frame arrives");
                got
            });
            let mut wakes = 0;
            while link.owes_write() {
                let started = Instant::now();
                waits.wait(&[LinkWait::input_or_room(on)], 10_000_000);
                assert!(
                    started.elapsed() < Duration::from_secs(10),
                    "the stream's room ended the wait"
                );
                wakes += 1;
                link.service();
                assert!(wakes < 100, "the rest was never written");
            }
            assert_eq!(wakes, 1, "one wake, and its step wrote the rest");
            let got = reader.join().expect("the reader");
            for (i, written) in got.chunks(2 + frame.len()).enumerate() {
                assert_eq!(&written[..2], &1000u16.to_le_bytes(), "frame {i}'s length");
                assert!(written[2..].iter().all(|&b| b == 0x5a), "frame {i}'s bytes");
            }
        }

        /// A link closed while its stack still holds bytes its peer has not read, the peer sending
        /// once more before it reads them (a keep-alive, which a subscriber that has fallen behind
        /// still sends), loses none of them: the close ends the sending half behind the last byte
        /// and reads the peer to its end within its linger before it lets go of the socket, so
        /// the peer reads every frame and then the end of the stream. The peer starts reading
        /// well past the keep-alive interval the close is told, where a close that let go of the
        /// socket then left the stack's bytes to a connection the peer's send resets. Its two
        /// PRECONDITIONS fail it as a premise that does not hold, never pass it: the build's linger
        /// (`LINK_CLOSE_LINGER_US`) outlasts the peer's delay, and the stack held bytes for the
        /// peer when the close began. No step races another: the peer ends its stream only after
        /// it read this end's, and this end's close ends only at the peer's end. Turned red by a
        /// close that lets go of its peer at the keep-alive interval once all is written, or tells
        /// the loss as anything but its peer's end
        /// (`wz_runtime_coop::stream_link::StreamFlow::close_turn`).
        #[cfg(all(feature = "alloc", target_os = "linux"))]
        #[test]
        fn a_close_leaves_its_peer_every_byte_the_stack_held_for_it() {
            use std::os::fd::AsRawFd;
            use std::time::{Duration, Instant};
            use wz_runtime_coop::link_body::LinkBody;
            use wz_runtime_coop::link_storage::TxRegion;
            use wz_runtime_coop::session_drive::SessionDatagramLink;
            use wz_runtime_coop::stream_link::StreamFlow;
            use wz_session_core::link::{
                BoxedLinkDriver, LinkSendOutcome, LostCause, TxPipeline, TxQueueShape,
            };
            use wz_session_core::reliability::Reliability;

            const FRAMES: usize = 100;
            const PEER_DELAY: Duration = Duration::from_millis(600);
            let linger = Duration::from_micros(wz_session_core::caps::LINK_CLOSE_LINGER_US as u64);
            assert!(
                linger >= 4 * PEER_DELAY,
                "PRECONDITION: the build's linger ({linger:?}) outlasts the peer's delay with room"
            );
            let (near, mut far) = pair();
            // A peer whose stack holds little, so most of what is sent waits in this end's.
            set_buffer(far.as_raw_fd(), libc::SO_RCVBUF, 4096);
            set_buffer(near.fd, libc::SO_SNDBUF, 1 << 20);
            let fd = near.fd;
            let link: LinkBody<wz_runtime_coop::erased_socket::OneStream<PosixTcpSocket>> =
                StreamFlow::with_buffers(near, 4096, TxRegion::heap(2, 2048)).into();
            link.shape_tx_queue(TxQueueShape {
                sizes: [TxQueueShape::DEFAULT_SIZE; wz_session_core::qos::Priority::NUM],
                qos: false,
                batch_bytes: 1024,
                queue_unit_bytes: 1024,
                pipeline: TxPipeline {
                    close_wait_us: 50_000,
                    ..TxPipeline::DEFAULT
                },
            });
            let frame = [0x5au8; 1000];
            for _ in 0..FRAMES {
                assert_eq!(
                    link.send_blocking(&frame, Reliability::Reliable),
                    LinkSendOutcome::Sent
                );
            }
            assert!(!link.owes_write(), "every frame is in the stack");
            let mut queued: c_int = 0;
            // SAFETY: `queued` is a live, writable `c_int`, which the request writes.
            let rc = unsafe { libc::ioctl(fd, libc::TIOCOUTQ, &mut queued as *mut c_int) };
            assert_eq!(rc, 0, "the stack reports what it holds");
            assert!(
                queued > 0,
                "PRECONDITION: the stack holds bytes the peer has not read ({queued})"
            );

            let total = FRAMES * (2 + frame.len());
            let started = Instant::now();
            let peer = std::thread::spawn(move || {
                std::thread::sleep(PEER_DELAY);
                far.write_all(b"k").expect("the peer's send");
                far.set_read_timeout(Some(Duration::from_secs(20)))
                    .expect("a bounded read");
                let mut got = std::vec::Vec::with_capacity(total);
                let mut chunk = [0u8; 4096];
                loop {
                    match far.read(&mut chunk) {
                        Ok(0) => return Ok(got),
                        Ok(n) => got.extend_from_slice(&chunk[..n]),
                        Err(error) => return Err((got.len(), error.kind())),
                    }
                }
            });
            link.close(wz_session_core::link::CloseWait::PeerEnd);
            let took = started.elapsed();
            assert_eq!(link.lost(), Some(LostCause::PeerClosed), "the peer ended");
            drop(link);
            let got = peer
                .join()
                .expect("the peer")
                .expect("the peer read to the end of the stream, nothing reset");
            assert_eq!(got.len(), total, "every byte reached the peer");
            for (i, written) in got.chunks(2 + frame.len()).enumerate() {
                assert_eq!(&written[..2], &1000u16.to_le_bytes(), "frame {i}'s length");
                assert!(written[2..].iter().all(|&b| b == 0x5a), "frame {i}'s bytes");
            }
            assert!(
                took >= PEER_DELAY,
                "the close waited for its peer, past the keep-alive interval: {took:?}"
            );
        }

        /// A wait for room on the handle the stream names answers as the socket's own wait does:
        /// it has room while the stream takes bytes, and none once the peer has stopped reading.
        #[test]
        fn a_wait_for_room_on_the_streams_handle_answers_as_the_socket_does() {
            use wz_runtime_coop::session_drive::LinkWaits;
            let (near, _far) = pair();
            let on = near.room_wait().expect("the stream's descriptor");
            let waits = crate::net::PosixWaits;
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
    }

    #[test]
    fn a_connection_names_both_its_ends() {
        let (near, far) = pair();
        assert_eq!(ip_ends(&near).1, far.local_addr().unwrap());
        assert_eq!(ip_ends(&near).0, far.peer_addr().unwrap());
        assert_ne!(ip_ends(&near).0.port(), 0);
    }

    /// A loopback port that refuses every connect for as long as the value lives: this end's port
    /// of a connection held open, its listener gone. The connection holds the number, so no other
    /// `bind(:0)` is handed it, and no socket listens on it, so a SYN from any other end matches
    /// none and is answered with a reset on every host. A socket bound and never listening, which
    /// Linux answers so too, is no such port on macOS: XNU drops a SYN that finds a socket in the
    /// CLOSED state without a reset, as 4.4BSD did (`bsd/netinet/tcp_input.c` @
    /// `if (tp->t_state == TCPS_CLOSED) {`), and a connect to it waits out the kernel's time for
    /// an answer. Over this crate's own sockets, and not a guard of a crate that pulls the tokio
    /// runtime, and with it `wz-session-core/alloc`, which feature unification would put into this
    /// crate's no-allocator test build.
    struct RefusingPort {
        _held: (PosixTcpSocket, TcpStream),
        port: u16,
    }

    impl RefusingPort {
        fn hold() -> Self {
            let held = pair();
            let port = ip_ends(&held.0).0.port();
            Self { _held: held, port }
        }
    }

    /// A connect begun without waiting is made once the listener has it, names both its ends from
    /// then on and carries bytes; one to a port nobody listens on is refused, at once or when it is
    /// asked.
    #[test]
    fn a_connect_begun_without_waiting_is_made_or_refused_when_asked() {
        use std::time::{Duration, Instant};

        let listener = TcpListener::bind("127.0.0.1:0").expect("a listener");
        let port = listener.local_addr().expect("its port").port();
        let mut near = PosixTcpSocket::connect_started(at(port)).expect("a connect begun");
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
        match PosixTcpSocket::connect_started(at(held.port)) {
            Err(PosixNetError::Connect(e)) => assert_eq!(e, libc::ECONNREFUSED),
            Err(other) => panic!("a different error: {other:?}"),
            Ok(mut refused) => {
                let until = Instant::now() + Duration::from_secs(5);
                loop {
                    match refused.connected() {
                        Ok(false) => {
                            assert!(Instant::now() < until, "the refusal never came");
                            std::thread::sleep(Duration::from_millis(1));
                        }
                        Err(PosixNetError::Connect(e)) => {
                            assert_eq!(e, libc::ECONNREFUSED);
                            break;
                        }
                        other => panic!("a connect to a port nobody listens on: {other:?}"),
                    }
                }
            }
        }
    }

    /// A connect to a port nobody listens on is refused. CONTROL: the port is held, so the
    /// refusal is the port's answer and not that of a number another test was handed. Turned red
    /// on macOS by a port held by a socket bound and never listening, whose connect times out.
    #[test]
    fn a_connection_to_a_closed_port_is_refused() {
        let held = RefusingPort::hold();
        let other = open_socket(libc::AF_INET, libc::SOCK_STREAM).expect("a TCP socket");
        assert_eq!(
            call_at(other, at(held.port), libc::bind),
            Err(libc::EADDRINUSE),
            "CONTROL: the port is held"
        );
        // SAFETY: `other` is this test's own descriptor, closed exactly once.
        unsafe { libc::close(other) };
        match PosixTcpSocket::connect(at(held.port)) {
            Err(PosixNetError::Connect(e)) => assert_eq!(e, libc::ECONNREFUSED),
            Err(other) => panic!("a different error: {other:?}"),
            Ok(_) => panic!("nothing listens there"),
        }
    }

    /// A loopback port that answers no SYN for as long as the value lives, as a host that drops a
    /// dial: a listener of backlog 0 whose accept queue its own connections fill, after which Linux
    /// drops every SYN it is sent, with no reset. Linux only: on macOS a listener of backlog 0
    /// kept completing connections past sixteen, as the tokio crate's candidate walk test reads.
    #[cfg(target_os = "linux")]
    struct SilentPort {
        fd: c_int,
        _queued: std::vec::Vec<TcpStream>,
        at: SocketAddr,
    }

    #[cfg(target_os = "linux")]
    impl SilentPort {
        fn hold() -> Self {
            let fd = open_socket(libc::AF_INET, libc::SOCK_STREAM).expect("a TCP socket");
            call_at(fd, at(0), libc::bind).expect("bound");
            // SAFETY: `fd` is this value's own bound socket.
            assert_eq!(unsafe { libc::listen(fd, 0) }, 0, "listening");
            let mut port_at = at(0);
            name_of(fd, libc::getsockname, &mut port_at).expect("its port");
            let mut queued = std::vec::Vec::new();
            let fill = std::time::Duration::from_millis(300);
            while let Ok(stream) = TcpStream::connect_timeout(&port_at, fill) {
                queued.push(stream);
                assert!(queued.len() < 16, "the accept queue never filled");
            }
            Self {
                fd,
                _queued: queued,
                at: port_at,
            }
        }
    }

    #[cfg(target_os = "linux")]
    impl Drop for SilentPort {
        fn drop(&mut self) {
            // SAFETY: `fd` is this value's own descriptor, closed exactly once.
            unsafe { libc::close(self.fd) };
        }
    }

    /// A dial held to a bound gives up on a port that answers no SYN once the bound is spent,
    /// refused as a port that did not take it is, and a dial to a port that answers is made under
    /// the same bound. Turned red by `PosixTcpDial::dial_within_for` left at the provided form,
    /// a blocking connect that waits out the kernel's SYN retries, minutes.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_dial_held_to_a_bound_gives_up_on_a_port_that_answers_no_syn() {
        use std::time::{Duration, Instant};
        const BOUND_MS: u64 = 300;
        let silent = SilentPort::hold();
        let to = silent.at;
        let (told, heard) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let began = Instant::now();
            let dialled = PosixTcpDial::DEFAULT
                .dial_within_for(to, DialPeer::NONE, BOUND_MS)
                .map(|_| ());
            let _ = told.send((dialled, began.elapsed()));
        });
        let (dialled, took) = heard
            .recv_timeout(Duration::from_secs(10))
            .expect("the dial gave up at its bound, not after the kernel's SYN retries");
        assert_eq!(dialled, Err(LinkOpenError::Refused));
        assert!(
            took >= Duration::from_millis(BOUND_MS),
            "CONTROL: the bound was waited out, took {took:?}"
        );
        let live = TcpListener::bind("127.0.0.1:0").expect("a listener");
        let made = PosixTcpDial::DEFAULT
            .dial_within_for(
                live.local_addr().expect("its port"),
                DialPeer::NONE,
                BOUND_MS,
            )
            .expect("a port that answers is dialled under the bound");
        let (far, _) = live.accept().expect("the far end");
        assert_eq!(ip_ends(&made).0, far.peer_addr().expect("its peer"));
        drop(silent);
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

    #[test]
    fn a_read_takes_what_is_queued_and_says_nothing_yet_without_blocking() {
        let (near, mut far) = pair();
        let mut buf = [0u8; 16];
        assert_eq!(near.try_read(&mut buf), Ok(None));
        far.write_all(b"hello").expect("a write");
        assert_eq!(read_exactly(&near, 5), b"hello");
        assert_eq!(near.try_read(&mut buf), Ok(None), "and then nothing");
    }

    #[test]
    fn the_peer_closing_the_stream_is_a_read_of_nothing() {
        let (near, far) = pair();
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

    /// Whether `TCP_NODELAY` is on for `fd`: any value but 0, as Darwin reads the option back as
    /// the flag's own bit where Linux reads 1.
    fn nodelay_of(fd: c_int) -> bool {
        let mut on: c_int = 0;
        let mut len = size_of::<c_int>() as libc::socklen_t;
        // SAFETY: `on` and `len` are live and writable, and `len` is `on`'s size.
        let rc = unsafe {
            libc::getsockopt(
                fd,
                libc::IPPROTO_TCP,
                libc::TCP_NODELAY,
                (&mut on as *mut c_int).cast(),
                &mut len,
            )
        };
        assert_eq!(rc, 0);
        on != 0
    }

    /// On macOS a stream this crate holds, dialled or accepted, is kept from SIGPIPE
    /// (`SO_NOSIGPIPE`), Darwin's form of the `MSG_NOSIGNAL` a send passes elsewhere: a C program
    /// that loads the library and writes to a peer that left is told `EPIPE`, not ended. A test
    /// binary ignores SIGPIPE, so the option is read back rather than the signal awaited. Turned
    /// red by a dial that leaves the option off; the accepted half also by an accept that does,
    /// where the listener's own setting is not passed on.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_dialled_and_an_accepted_stream_raise_no_sigpipe_on_macos() {
        let no_sigpipe = |fd: c_int| -> bool {
            let mut on: c_int = 0;
            let mut len = size_of::<c_int>() as libc::socklen_t;
            // SAFETY: `on` and `len` are live and writable, and `len` is `on`'s size.
            let rc = unsafe {
                libc::getsockopt(
                    fd,
                    libc::SOL_SOCKET,
                    libc::SO_NOSIGPIPE,
                    (&mut on as *mut c_int).cast(),
                    &mut len,
                )
            };
            assert_eq!(rc, 0);
            on != 0
        };
        let (near, _far) = pair();
        assert!(no_sigpipe(near.fd), "a dialled stream");
        let (listener, port) = listening();
        let _dialler = std_connect(port);
        assert!(no_sigpipe(accepted(&listener).fd), "an accepted stream");
    }

    /// Whether `SO_KEEPALIVE` is on for `fd`: any value but 0, as for `nodelay_of`.
    fn keepalive_of(fd: c_int) -> bool {
        let mut on: c_int = 0;
        let mut len = size_of::<c_int>() as libc::socklen_t;
        // SAFETY: `on` and `len` are live and writable, and `len` is `on`'s size.
        let rc = unsafe {
            libc::getsockopt(
                fd,
                libc::SOL_SOCKET,
                libc::SO_KEEPALIVE,
                (&mut on as *mut c_int).cast(),
                &mut len,
            )
        };
        assert_eq!(rc, 0);
        on != 0
    }

    /// The socket a dial opens, the port a node listens on and each connection it accepts ask the
    /// kernel to probe an idle connection where the build's `tcp-keepalive` is `on`, as
    /// zenoh-pico's are, so a peer that vanished without closing is found below the lease too.
    /// Turned red by a dial, a listener or an accept that leaves `SO_KEEPALIVE` as the kernel had
    /// it.
    #[test]
    fn a_dialled_and_an_accepted_stream_keep_alive_as_the_build_states() {
        let on = TcpKeepalive::DEFAULT == TcpKeepalive::On;
        let listener = PosixTcpListener::bind(at(0)).expect("a listener");
        let near = PosixTcpDial::DEFAULT
            .dial(at(listener.local().port()))
            .expect("a connection");
        let far = accepted(&listener);
        assert_eq!(keepalive_of(listener.fd), on, "the listening socket");
        assert_eq!(keepalive_of(near.fd), on, "a dialled stream");
        assert_eq!(keepalive_of(far.fd), on, "an accepted stream");
    }

    /// `tcp-keepalive` at each of its values, as the session that opens the sockets selects it:
    /// `on` keeps a dialled stream, one dialled without waiting, the port and the connection it
    /// accepts alive, and `os-default` leaves the four as the kernel opens a socket, which on
    /// Linux, Darwin and the BSDs keeps no connection alive. Turned red by a dial or a listener
    /// that applies the build's value in place of the one it was given, or by an accept that does
    /// not apply its listener's.
    #[test]
    fn a_dial_and_a_listener_keep_alive_as_the_value_they_were_given() {
        for (keepalive, on) in [(TcpKeepalive::On, true), (TcpKeepalive::OsDefault, false)] {
            let dial = PosixTcpDial::DEFAULT.keeping_alive(keepalive);
            let listener = PosixTcpListener::bind_with(at(0), StreamBuffers::NONE, keepalive)
                .expect("a listener");
            let port = listener.local().port();
            let near = dial.dial(at(port)).expect("a connection");
            let started = dial.dial_started(at(port)).expect("a connection begun");
            let far = accepted(&listener);
            assert_eq!(keepalive_of(listener.fd), on, "{keepalive:?}: the port");
            assert_eq!(keepalive_of(near.fd), on, "{keepalive:?}: a dialled stream");
            assert_eq!(keepalive_of(started.fd), on, "{keepalive:?}: one begun");
            assert_eq!(keepalive_of(far.fd), on, "{keepalive:?}: an accepted one");
        }
    }

    #[test]
    fn nagle_is_off() {
        let (near, _far) = pair();
        assert!(nodelay_of(near.fd));
    }

    /// A connection std makes to the loopback `port`.
    fn std_connect(port: u16) -> TcpStream {
        TcpStream::connect(("127.0.0.1", port)).expect("a connection")
    }

    /// A listener on a port the kernel picked, and that port.
    fn listening() -> (PosixTcpListener, u16) {
        let listener = PosixTcpListener::bind(at(0)).expect("a listener");
        let local = listener.local();
        assert_eq!(local.ip(), LOOPBACK);
        assert_ne!(local.port(), 0, "the kernel's choice is read back");
        (listener, local.port())
    }

    /// The connection `listener` has waiting, polled until it comes: a connect completes in the
    /// kernel before the peer calls `accept`, but not before this thread's next instruction.
    fn accepted(listener: &PosixTcpListener) -> PosixTcpSocket {
        for _ in 0..200 {
            if let Some(socket) = listener.accepted().expect("a sound listener") {
                return socket;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("no connection arrived");
    }

    /// An accepted connection is close-on-exec and non-blocking, as a dialled one is, whichever
    /// call of the kernel's made it so (Linux's accept itself, the others' `fcntl`). Turned red by
    /// an accept that leaves either flag off (the `accept4` flags, or the calls where the accept
    /// takes none).
    #[test]
    fn an_accepted_connection_is_close_on_exec_and_non_blocking() {
        let (listener, port) = listening();
        let _far = std_connect(port);
        let near = accepted(&listener);
        // SAFETY: plain system calls on the accepted socket's own descriptor.
        let (fd_flags, status) = unsafe {
            (
                libc::fcntl(near.fd, libc::F_GETFD),
                libc::fcntl(near.fd, libc::F_GETFL),
            )
        };
        assert!(fd_flags & libc::FD_CLOEXEC != 0, "close-on-exec");
        assert!(status & libc::O_NONBLOCK != 0, "non-blocking");
    }

    #[test]
    fn an_accept_with_no_connection_waiting_answers_at_once() {
        let (listener, _) = listening();
        for _ in 0..3 {
            assert!(matches!(listener.accepted(), Ok(None)));
        }
    }

    #[test]
    fn an_accepted_connection_names_both_its_ends_and_has_nagle_off() {
        let (listener, port) = listening();
        let far = std_connect(port);
        let near = accepted(&listener);
        assert_eq!(ip_ends(&near).0, at(port));
        assert_eq!(ip_ends(&near).1, far.local_addr().unwrap());
        assert!(nodelay_of(near.fd));
    }

    #[test]
    fn an_accepted_connection_is_a_stream_in_both_directions_and_its_reads_do_not_block() {
        let (listener, port) = listening();
        let mut far = std_connect(port);
        let near = accepted(&listener);
        let mut buf = [0u8; 16];
        assert_eq!(
            near.try_read(&mut buf),
            Ok(None),
            "a read with nothing queued answers at once"
        );
        far.write_all(b"hello").expect("a write");
        assert_eq!(read_exactly(&near, 5), b"hello");
        near.write_all(b"\x02\x00ok").expect("a send");
        let mut got = [0u8; 4];
        far.read_exact(&mut got).expect("the bytes");
        assert_eq!(&got, b"\x02\x00ok");
    }

    #[test]
    fn connections_arrive_in_the_order_they_were_made() {
        let (listener, port) = listening();
        let first = std_connect(port);
        let second = std_connect(port);
        assert_eq!(ip_ends(&accepted(&listener)).1, first.local_addr().unwrap());
        assert_eq!(
            ip_ends(&accepted(&listener)).1,
            second.local_addr().unwrap()
        );
    }

    #[test]
    fn a_connection_closed_before_it_is_taken_still_comes_and_reads_as_ended() {
        let (listener, port) = listening();
        drop(std_connect(port));
        let near = accepted(&listener);
        near.wait_readable(1000);
        let mut buf = [0u8; 16];
        assert_eq!(near.try_read(&mut buf), Ok(Some(0)));
    }

    #[test]
    fn a_port_already_listened_on_is_a_bind_error_not_a_second_listener() {
        let (_held, port) = listening();
        match PosixTcpListener::bind(at(port)) {
            Err(PosixNetError::Bind(e)) => assert_eq!(e, libc::EADDRINUSE),
            Err(other) => panic!("a different error: {other:?}"),
            Ok(_) => panic!("the port is taken"),
        }
    }

    #[test]
    fn a_closed_listener_frees_its_port_for_the_next() {
        let (listener, port) = listening();
        let far = std_connect(port);
        let near = accepted(&listener);
        drop(listener);
        drop(near);
        drop(far);
        PosixTcpListener::bind(at(port))
            .expect("SO_REUSEADDR: the closed connections do not hold the port");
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
