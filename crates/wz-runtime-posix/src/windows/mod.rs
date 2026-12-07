// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The Windows host of the cooperative engine: the seams the POSIX half of this crate gives a
//! Linux process, over the system's own calls instead of a C library's.
//!
//! 1. [`WindowsClock`] -- a [`ClockSource`] over the performance counter
//!    (`QueryPerformanceCounter`), which never steps back, as the host's locks read it
//!    (`wz_host_sync::monotonic_ns`).
//! 2. [`WindowsEntropy`] -- the session core's `EntropySource`, over the process's generator
//!    (`ProcessPrng`).
//! 3. [`WindowsEpoch`] -- the session core's `EpochSource`, over the precise system time
//!    (`GetSystemTimePreciseAsFileTime`).
//! 4. [`net`] -- UDP over Winsock ([`net::WindowsUdpSocket`]), with the group membership a member
//!    of a multicast group asks for; [`stream`] -- TCP over Winsock
//!    ([`stream::WindowsTcpSocket`], its dial and its listener); [`links`](mod@links), the
//!    two as the session shell's links on the heap profile, which is what the pico C ABI's
//!    cooperative engine is opened over; under `session-slot`, the crate's `slot`
//!    holds the two as the stack the slot profile's session host is given
//!    (`slot::WindowsStack`), whose links take their buffers from the program's tables; and
//!    [`group`](mod@group), a multicast group's two sockets as the group transport the shared
//!    group drive loop runs on.
//! 5. [`completion`] -- the I/O completion port a read task is to wait on, a socket associated with
//!    it skipping the packet of a completion in place where its providers allow, a wake posted to it
//!    and a dequeue of every completion ready in one call; no read waits on it yet.
//!
//! A socket is made non-inheritable (a child the program starts holds none of them, as a
//! close-on-exec descriptor is not held by a program the process executes). A read never blocks,
//! a wait is bounded, and a write blocks until the stack has taken every byte, as the POSIX
//! sockets of this crate do; the owner of a session's links waits on the event objects their
//! sockets set (`SocketEvent`, one `WSAWaitForMultipleEvents` in `WindowsWaits`), and a thread's
//! own wait on one socket polls it (`WSAPoll`). A group's joined socket whose receive
//! was made to wait waits in that receive instead, bounded by its receive timeout ([`net`]), and a
//! read of it that must not wait still does not. Winsock is started on the first
//! socket the process asks for and stays started for the life of the process.
//!
//! What the POSIX half has and this one does not: the console and panic glue of a `#![no_std]`
//! `#![no_main]` program, the control line, the file reads, and the interface lookup a group
//! join falls back to. The first three serve a program built from this crate alone, a node of
//! the kit's kind, which a Windows process is not: what runs the slot profile here is a library a
//! program with its own entry point links. In place of the last, Winsock picks the interface when a
//! join names the unspecified one.

use core::mem::size_of;
use core::net::{Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};
use core::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use windows_sys::Win32::Networking::WinSock as winsock;
use wz_runtime_coop::ClockSource;

use crate::windows_arith;

wz_runtime_coop::with_heap_link_seams! {
    #[cfg(feature = "alloc")]
    pub mod links;
}
pub mod completion;
pub mod group;
// The readiness set a thread of a session's read team waits on the links it owns by
// (`LinkWaits::ready_set`).
pub mod net;
#[cfg(feature = "alloc")]
mod ready;
// The host's COM ports as the lines of the cooperative engine's serial links.
#[cfg(feature = "serial")]
pub mod serial;
pub mod stream;
// Winsock's TCP connections, the counter and the generator as what the cooperative engine's
// WebSocket links open with.
#[cfg(feature = "ws")]
pub mod ws;

/// Monotonic [`ClockSource`] over the performance counter.
///
/// Zero-sized and `Copy`: the clock is the system's. The counter never steps back and is not
/// the wall clock (see [`WindowsEpoch`]), so a date set by an administrator moves no timer of a
/// session. A reading is the host's monotonic clock (`wz_host_sync::monotonic_ns`), the one body
/// the process's locks and threads read the counter through: one call a reading, the counter's
/// frequency asked for once a process, since it is fixed at boot, and at the 10 MHz of current
/// Windows a tick scaled by one multiplication.
#[derive(Clone, Copy, Default)]
pub struct WindowsClock;

impl ClockSource for WindowsClock {
    fn now_us(&self) -> u64 {
        wz_host_sync::monotonic_ns() / 1_000
    }
}

/// The session core's [`EntropySource`](wz_session_core::entropy::EntropySource) over the
/// process's random number generator, `ProcessPrng` (`bcryptprimitives.dll`): the generator
/// `BCryptGenRandom` and `RtlGenRandom` draw from themselves, called with no layer between, so
/// the process loads no `bcrypt.dll` for it. A refusal fails the fill: the cookie nonce and the
/// signing key must never be made of whatever the buffer held.
#[derive(Clone, Copy, Default)]
pub struct WindowsEntropy;

impl wz_session_core::entropy::EntropySource for WindowsEntropy {
    fn try_fill_bytes(
        &mut self,
        buf: &mut [u8],
    ) -> Result<(), wz_session_core::entropy::EntropyUnavailable> {
        // SAFETY: `buf` is live and writable for the length passed, which is its own.
        let filled = unsafe {
            windows_sys::Win32::Security::Cryptography::ProcessPrng(buf.as_mut_ptr(), buf.len())
        };
        // Documented to return `TRUE` always; a `FALSE` is still a fill that did not happen.
        if filled == 0 {
            return Err(wz_session_core::entropy::EntropyUnavailable);
        }
        Ok(())
    }
}

/// The session core's [`EpochSource`](wz_session_core::epoch::EpochSource) over the precise
/// system time. A date before 1970 is refused rather than read as the epoch.
#[derive(Clone, Copy, Default)]
pub struct WindowsEpoch;

impl wz_session_core::epoch::EpochSource for WindowsEpoch {
    fn try_since_epoch(
        &self,
    ) -> Result<wz_session_core::epoch::SinceEpoch, wz_session_core::epoch::EpochUnavailable> {
        let mut now = windows_sys::Win32::Foundation::FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        // SAFETY: `now` is a live `FILETIME` the call writes; the call cannot fail.
        unsafe {
            windows_sys::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime(&mut now)
        };
        let intervals = windows_arith::filetime_intervals(now.dwLowDateTime, now.dwHighDateTime);
        let (secs, nanos) = windows_arith::filetime_since_unix_epoch(intervals)
            .ok_or(wz_session_core::epoch::EpochUnavailable)?;
        Ok(wz_session_core::epoch::SinceEpoch { secs, nanos })
    }
}

/// Why a socket call failed: the call, and the Winsock error code it left (`WSAGetLastError`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowsNetError {
    /// `WSAStartup` failed with this code: the process has no Winsock to give a socket.
    Startup(i32),
    /// `WSASocketW` failed with this code (`WSAEAFNOSUPPORT`: the system has no socket of the
    /// family).
    Socket(i32),
    /// The report of an unreachable port could not be turned off on a datagram socket
    /// (`WSAIoctl(SIO_UDP_CONNRESET)`), with this code.
    ResetReport(i32),
    /// `bind` failed with this code.
    Bind(i32),
    /// `ioctlsocket(FIONBIO)` on a listening or an accepted socket failed with this code.
    NonBlocking(i32),
    /// `setsockopt(SO_REUSEADDR)` failed with this code.
    ReuseAddr(i32),
    /// `setsockopt(IP_ADD_MEMBERSHIP)` or `setsockopt(IPV6_ADD_MEMBERSHIP)` failed with this code:
    /// the group could not be joined on the interface asked for.
    Membership(i32),
    /// A multicast interface was named in the other family than the group's or the socket's (an
    /// IPv4 address for an IPv6 group, an index for an IPv4 one), so no system call was made.
    InterfaceFamily,
    /// `setsockopt` of a multicast egress option (`IP_MULTICAST_IF`, `IP_MULTICAST_TTL`) failed
    /// with this code.
    MulticastOption(i32),
    /// `listen` failed with this code.
    Listen(i32),
    /// `getsockname` failed with this code reading back the port a bind on port 0 was given.
    SockName(i32),
    /// A bind on port 0 succeeded and the system reported port 0 all the same, so there is no
    /// port for the link's locator to name.
    NoPortChosen,
    /// `sendto` took this many bytes (`SOCKET_ERROR`: refused, with the code in the second
    /// field) of a datagram.
    Send(i32, i32),
    /// `recvfrom` (or a stream's `recv`) failed with this code.
    Recv(i32),
    /// `connect` failed with this code.
    Connect(i32),
    /// `setsockopt(TCP_NODELAY)` failed with this code.
    NoDelay(i32),
    /// `setsockopt(SO_SNDBUF)` or `setsockopt(SO_RCVBUF)` of a stream socket, before it connects
    /// or listens, failed with this code.
    Buffer(i32),
    /// `getpeername` failed with this code.
    PeerName(i32),
    /// A stream's `WSASend` failed with this code.
    Write(i32),
}

impl WindowsNetError {
    /// The Winsock code the call left, for a failure of a call that left one.
    pub const fn code(&self) -> Option<i32> {
        match *self {
            Self::Startup(code)
            | Self::Socket(code)
            | Self::ResetReport(code)
            | Self::Bind(code)
            | Self::NonBlocking(code)
            | Self::ReuseAddr(code)
            | Self::Membership(code)
            | Self::MulticastOption(code)
            | Self::Listen(code)
            | Self::SockName(code)
            | Self::Send(_, code)
            | Self::Recv(code)
            | Self::Connect(code)
            | Self::NoDelay(code)
            | Self::Buffer(code)
            | Self::PeerName(code)
            | Self::Write(code) => Some(code),
            Self::InterfaceFamily | Self::NoPortChosen => None,
        }
    }
}

/// Whether this process has started Winsock. Set once the start succeeded; two threads that
/// both find it unset both start it, which Winsock counts and which is harmless.
static STARTED: AtomicBool = AtomicBool::new(false);

/// Start Winsock (version 2.2, which every Windows since 98 has) if this process has not. It is
/// never cleaned up: the process keeps its sockets until it ends, and the system releases them
/// then.
pub(crate) fn startup() -> Result<(), WindowsNetError> {
    if STARTED.load(Ordering::Acquire) {
        return Ok(());
    }
    let mut data = winsock::WSADATA::default();
    // SAFETY: `data` is a live `WSADATA` the call writes.
    let rc = unsafe { winsock::WSAStartup(0x0202, &mut data) };
    if rc != 0 {
        return Err(WindowsNetError::Startup(rc));
    }
    STARTED.store(true, Ordering::Release);
    Ok(())
}

/// The calling thread's last Winsock error.
pub(crate) fn last_error() -> i32 {
    // SAFETY: reads the calling thread's own error slot.
    unsafe { winsock::WSAGetLastError() }
}

/// The system's family number of `at`: `AF_INET` or `AF_INET6`.
pub(crate) fn family_of(at: &SocketAddr) -> i32 {
    match at {
        SocketAddr::V4(_) => i32::from(winsock::AF_INET),
        SocketAddr::V6(_) => i32::from(winsock::AF_INET6),
    }
}

/// A socket of `at`'s family, of `kind` and `protocol`, that no child process inherits, once
/// Winsock is started. Overlapped, as `socket` makes one, so that a blocking call on it behaves
/// as on any other socket of the process.
pub(crate) fn open_socket(
    at: &SocketAddr,
    kind: i32,
    protocol: i32,
) -> Result<winsock::SOCKET, WindowsNetError> {
    startup()?;
    // SAFETY: value arguments and no protocol description.
    let socket = unsafe {
        winsock::WSASocketW(
            family_of(at),
            kind,
            protocol,
            core::ptr::null(),
            0,
            winsock::WSA_FLAG_OVERLAPPED | winsock::WSA_FLAG_NO_HANDLE_INHERIT,
        )
    };
    if socket == winsock::INVALID_SOCKET {
        return Err(WindowsNetError::Socket(last_error()));
    }
    Ok(socket)
}

/// Close `socket`. A failure leaves nothing for the caller to do: the socket is gone either way.
pub(crate) fn close(socket: winsock::SOCKET) {
    // SAFETY: the caller's own socket, closed exactly once.
    unsafe { winsock::closesocket(socket) };
}

/// Set the socket option `name` of `level` on `socket` to `value`: the code when the system
/// refuses.
pub(crate) fn set_option<T>(
    socket: winsock::SOCKET,
    level: i32,
    name: i32,
    value: &T,
) -> Result<(), i32> {
    // SAFETY: `value` is a live `T` and the length passed is its size.
    let rc = unsafe {
        winsock::setsockopt(
            socket,
            level,
            name,
            (value as *const T).cast::<u8>(),
            size_of::<T>() as i32,
        )
    };
    if rc == 0 {
        Ok(())
    } else {
        Err(last_error())
    }
}

/// Switch the boolean socket option `name` of `level` on for `socket` (a `BOOL` of 1).
pub(crate) fn set_flag(socket: winsock::SOCKET, level: i32, name: i32) -> Result<(), i32> {
    set_option(socket, level, name, &1_i32)
}

/// Make `socket` non-blocking or blocking (`ioctlsocket(FIONBIO)`): the code when the system
/// refuses. A connection a non-blocking listener hands over is non-blocking on Windows, and is
/// made blocking here, as a dialled one is.
pub(crate) fn set_nonblocking(socket: winsock::SOCKET, on: bool) -> Result<(), i32> {
    let mut mode = u32::from(on);
    // SAFETY: `mode` is a live `u32` the call reads.
    if unsafe { winsock::ioctlsocket(socket, winsock::FIONBIO, &mut mode) } != 0 {
        return Err(last_error());
    }
    Ok(())
}

/// Keep `socket` from a child process the program starts: `false` when the system refuses. A
/// socket this module opens is made so; one `accept` hands over is asked again here, as the
/// POSIX half sets close-on-exec on an accepted descriptor.
pub(crate) fn keep_from_children(socket: winsock::SOCKET) -> bool {
    use windows_sys::Win32::Foundation::{SetHandleInformation, HANDLE, HANDLE_FLAG_INHERIT};
    // SAFETY: a socket is a kernel handle the call takes by value.
    unsafe { SetHandleInformation(socket as HANDLE, HANDLE_FLAG_INHERIT, 0) != 0 }
}

/// Whether `socket` has input (a datagram, bytes, the end of a stream, a connection on a
/// listener, or an error the next read reports) within `timeout_ms` milliseconds; at once when
/// it already has, and without waiting at 0. A failed wait is a quiet socket: the read that
/// follows reads and reports the error.
pub(crate) fn poll_readable(socket: winsock::SOCKET, timeout_ms: i32) -> bool {
    #[cfg(test)]
    READABLE_POLLS.with(|polls| polls.set(polls.get() + 1));
    let mut fd = winsock::WSAPOLLFD {
        fd: socket,
        events: winsock::POLLRDNORM,
        revents: 0,
    };
    // SAFETY: one live `WSAPOLLFD`; the timeout bounds the wait.
    let ready = unsafe { winsock::WSAPoll(&mut fd, 1, timeout_ms) };
    ready > 0 && fd.revents != 0
}

/// The `WSAPoll`s for input [`poll_readable`] made on this thread, which the tests of a read
/// count.
#[cfg(test)]
pub(crate) fn readable_polls() -> usize {
    READABLE_POLLS.with(core::cell::Cell::get)
}

#[cfg(test)]
std::thread_local! {
    static READABLE_POLLS: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

/// Whether `socket` takes more bytes (or has failed, which the write that follows reports) within
/// `timeout_ms` milliseconds; at once when it already does. A failed wait is a socket that did not
/// become writable.
pub(crate) fn poll_writable(socket: winsock::SOCKET, timeout_ms: i32) -> bool {
    let mut fd = winsock::WSAPOLLFD {
        fd: socket,
        events: winsock::POLLWRNORM,
        revents: 0,
    };
    // SAFETY: one live `WSAPOLLFD`; the timeout bounds the wait.
    let ready = unsafe { winsock::WSAPoll(&mut fd, 1, timeout_ms) };
    ready > 0 && fd.revents != 0
}

/// The address an IPv4 address is in Winsock's form.
pub(crate) fn in_addr(address: Ipv4Addr) -> winsock::IN_ADDR {
    winsock::IN_ADDR {
        S_un: winsock::IN_ADDR_0 {
            S_addr: u32::from_ne_bytes(address.octets()),
        },
    }
}

/// An IPv6 address in Winsock's form.
pub(crate) fn in6_addr(address: Ipv6Addr) -> winsock::IN6_ADDR {
    winsock::IN6_ADDR {
        u: winsock::IN6_ADDR_0 {
            Byte: address.octets(),
        },
    }
}

/// A socket address as Winsock reads and writes it, of either family: a `SOCKADDR_STORAGE`
/// holding a `SOCKADDR_IN` or a `SOCKADDR_IN6`, and the length of the one it holds. The one
/// conversion between it and [`SocketAddr`], both ways.
pub(crate) struct RawAddr {
    storage: winsock::SOCKADDR_STORAGE,
    len: i32,
}

impl RawAddr {
    /// `at` in Winsock's form, for a call that reads an address (`bind`, `connect`, `sendto`).
    pub(crate) fn of(at: SocketAddr) -> Self {
        let mut storage = winsock::SOCKADDR_STORAGE::default();
        let len = match at {
            SocketAddr::V4(v4) => {
                let sin = winsock::SOCKADDR_IN {
                    sin_family: winsock::AF_INET,
                    sin_port: v4.port().to_be(),
                    sin_addr: in_addr(*v4.ip()),
                    sin_zero: [0; 8],
                };
                // SAFETY: `SOCKADDR_STORAGE` is large and aligned enough for every socket address
                // Winsock has, so a `SOCKADDR_IN` written at its start is in bounds.
                unsafe {
                    core::ptr::write((&mut storage as *mut winsock::SOCKADDR_STORAGE).cast(), sin)
                };
                size_of::<winsock::SOCKADDR_IN>()
            }
            SocketAddr::V6(v6) => {
                let sin6 = winsock::SOCKADDR_IN6 {
                    sin6_family: winsock::AF_INET6,
                    sin6_port: v6.port().to_be(),
                    sin6_flowinfo: v6.flowinfo(),
                    sin6_addr: in6_addr(*v6.ip()),
                    Anonymous: winsock::SOCKADDR_IN6_0 {
                        sin6_scope_id: v6.scope_id(),
                    },
                };
                // SAFETY: as for the IPv4 form: the storage holds any socket address.
                unsafe {
                    core::ptr::write(
                        (&mut storage as *mut winsock::SOCKADDR_STORAGE).cast(),
                        sin6,
                    )
                };
                size_of::<winsock::SOCKADDR_IN6>()
            }
        };
        Self {
            storage,
            len: len as i32,
        }
    }

    /// Room for any address, for a call that writes one (`recvfrom`, `getsockname`, `accept`).
    pub(crate) fn empty() -> Self {
        Self {
            storage: winsock::SOCKADDR_STORAGE::default(),
            len: size_of::<winsock::SOCKADDR_STORAGE>() as i32,
        }
    }

    /// The address, for a call that reads it.
    pub(crate) fn as_ptr(&self) -> *const winsock::SOCKADDR {
        (&self.storage as *const winsock::SOCKADDR_STORAGE).cast()
    }

    /// The address, for a call that writes it.
    pub(crate) fn as_mut_ptr(&mut self) -> *mut winsock::SOCKADDR {
        (&mut self.storage as *mut winsock::SOCKADDR_STORAGE).cast()
    }

    /// The length a call reads.
    pub(crate) fn size(&self) -> i32 {
        self.len
    }

    /// The length a call that writes the address reads as the room it has and sets to the length
    /// it wrote.
    pub(crate) fn size_mut(&mut self) -> &mut i32 {
        &mut self.len
    }

    /// The address Winsock wrote, or `None` for a family other than the two. The flow label is
    /// left out, as the POSIX half leaves it: a link compares its peer by address, port and
    /// scope.
    pub(crate) fn to_socket_addr(&self) -> Option<SocketAddr> {
        let len = usize::try_from(self.len).unwrap_or(0);
        match self.storage.ss_family {
            winsock::AF_INET if len >= size_of::<winsock::SOCKADDR_IN>() => {
                // SAFETY: Winsock wrote an `AF_INET` address, which is a `SOCKADDR_IN`, and the
                // storage is aligned for it.
                let sin = unsafe { &*(self.as_ptr() as *const winsock::SOCKADDR_IN) };
                // SAFETY: every member of the address union is the same four bytes.
                let address = unsafe { sin.sin_addr.S_un.S_addr };
                Some(SocketAddr::V4(SocketAddrV4::new(
                    Ipv4Addr::from(address.to_ne_bytes()),
                    u16::from_be(sin.sin_port),
                )))
            }
            winsock::AF_INET6 if len >= size_of::<winsock::SOCKADDR_IN6>() => {
                // SAFETY: Winsock wrote an `AF_INET6` address, which is a `SOCKADDR_IN6`, and the
                // storage is aligned for it.
                let sin6 = unsafe { &*(self.as_ptr() as *const winsock::SOCKADDR_IN6) };
                // SAFETY: every member of the address union is the same sixteen bytes, and every
                // member of the scope union the same four.
                let (octets, scope) =
                    unsafe { (sin6.sin6_addr.u.Byte, sin6.Anonymous.sin6_scope_id) };
                Some(SocketAddr::V6(SocketAddrV6::new(
                    Ipv6Addr::from(octets),
                    u16::from_be(sin6.sin6_port),
                    0,
                    scope,
                )))
            }
            _ => None,
        }
    }
}

/// The address a `getsockname` or `getpeername` of `socket` reports: the code when the call
/// fails, `WSAEAFNOSUPPORT` when it names a family other than the two.
pub(crate) fn name_of(
    socket: winsock::SOCKET,
    call: unsafe extern "system" fn(winsock::SOCKET, *mut winsock::SOCKADDR, *mut i32) -> i32,
) -> Result<SocketAddr, i32> {
    let mut name = RawAddr::empty();
    // SAFETY: `name`'s storage and length are live and writable, and the length is its size.
    let rc = unsafe { call(socket, name.as_mut_ptr(), name.size_mut()) };
    if rc != 0 {
        return Err(last_error());
    }
    name.to_socket_addr().ok_or(winsock::WSAEAFNOSUPPORT)
}

/// The addresses Winsock's resolver (`getaddrinfo`, of `ws2_32`, whose sockets the process already
/// opens) answers for the host `name`, each at its port, written to the front of `found` in its
/// order: how many, `0` when it answers none, fails, or Winsock does not start. Asked as the POSIX
/// half asks it, of every family and the stream kind alone, as zenoh-pico asks it on Windows
/// (`vendor/zenoh-pico/src/link/transport/tcp/tcp_windows.c` @ `getaddrinfo(`), and walked as
/// that open walks the answer, in its order.
pub(crate) fn resolve(
    name: &wz_runtime_coop::locator_text::NamedHost<'_>,
    found: &mut [SocketAddr],
) -> usize {
    let text = crate::resolve::terminated(name);
    if startup().is_err() {
        return 0;
    }
    let hints = winsock::ADDRINFOA {
        ai_family: i32::from(winsock::AF_UNSPEC),
        ai_socktype: winsock::SOCK_STREAM,
        ..Default::default()
    };
    let mut answers: *mut winsock::ADDRINFOA = core::ptr::null_mut();
    // SAFETY: `text` ends in a 0 byte, `hints` is live for the call, and the call writes
    // `answers`, which is freed below once read.
    let failed =
        unsafe { winsock::getaddrinfo(text.as_ptr(), core::ptr::null(), &hints, &mut answers) }
            != 0;
    if failed {
        return 0;
    }
    let mut count: usize = 0;
    let mut next = answers.cast_const();
    // SAFETY: each answer of the list is the resolver's, live until the list is freed.
    while let (Some(answer), Some(place)) = (unsafe { next.as_ref() }, found.get_mut(count)) {
        next = answer.ai_next.cast_const();
        if let Some(at) = answered_address(answer, name.port()) {
            *place = at;
            // `count` names a place of `found`, so the sum does not wrap.
            count = count.wrapping_add(1);
        }
    }
    // SAFETY: `answers` is the list the call made, freed once, and nothing read of it is held.
    unsafe { winsock::freeaddrinfo(answers) };
    count
}

/// The address of one answer of the resolver, at `port`; `None` for a family other than the two.
fn answered_address(answer: &winsock::ADDRINFOA, port: u16) -> Option<SocketAddr> {
    if answer.ai_addr.is_null() {
        return None;
    }
    let mut raw = RawAddr::empty();
    let len = answer
        .ai_addrlen
        .min(size_of::<winsock::SOCKADDR_STORAGE>());
    // SAFETY: the answer's address holds `ai_addrlen` bytes, and `len` is no more than those nor
    // than the storage's room.
    unsafe {
        core::ptr::copy_nonoverlapping(
            answer.ai_addr.cast_const().cast::<u8>(),
            raw.as_mut_ptr().cast::<u8>(),
            len,
        );
    }
    *raw.size_mut() = i32::try_from(len).ok()?;
    let mut at = raw.to_socket_addr()?;
    at.set_port(port);
    Some(at)
}

/// The event object a socket's readiness sets once a wait names the socket (`WSAEventSelect`),
/// made and associated by that first naming and closed with the socket's value. Readiness stays
/// level, as a poll's is: Winsock records a network event once, and again only after its
/// re-enabling call (`recv`, `recvfrom`, `accept`, a send that found no room), which records it
/// again at once while the condition holds. So a read clears the event right before its call
/// ([`Self::before_read`]), and the event is set from then on exactly while input may be queued.
/// The end of a stream (`FD_CLOSE`) has no re-enabling call and is recorded once, often beside
/// bytes still queued: the clear reads it off the socket's record and keeps it (`ended`),
/// and the event stays set from then on, as a poll answers readable at an end until the socket
/// closes. A socket no wait names (the slot profile's) is never associated, and its reads clear
/// nothing.
pub(crate) struct SocketEvent {
    /// The event, 0 until the first naming makes it.
    event: AtomicIsize,
    /// Whether the event is associated with the socket now.
    selected: AtomicBool,
    /// Whether a clear found the end of the stream recorded, which Winsock records only once.
    ended: AtomicBool,
}

impl SocketEvent {
    /// No event yet.
    pub(crate) const fn new() -> Self {
        Self {
            event: AtomicIsize::new(0),
            selected: AtomicBool::new(false),
            ended: AtomicBool::new(false),
        }
    }

    /// Clear the event before a read of `socket`, where a wait named the socket, keeping it set
    /// once the end of the stream was recorded. The record is read and cleared with the event in
    /// one call (`WSAEnumNetworkEvents`): a reset of the event alone would lose an end recorded
    /// before it, which is never recorded again.
    #[inline]
    pub(crate) fn before_read(&self, socket: winsock::SOCKET) {
        if !self.selected.load(Ordering::Acquire) || self.ended.load(Ordering::SeqCst) {
            return;
        }
        let event = self.event.load(Ordering::Relaxed);
        let mut recorded = winsock::WSANETWORKEVENTS::default();
        // SAFETY: a socket the caller holds open, this value's event (made before `selected` was
        // set and closed only by its drop), and a record live and writable for the call.
        if unsafe { winsock::WSAEnumNetworkEvents(socket, event, &mut recorded) } != 0 {
            // Nothing was cleared: the wait stays as it was, and the read that follows answers.
            return;
        }
        if recorded.lNetworkEvents as u32 & winsock::FD_CLOSE != 0 {
            self.ended.store(true, Ordering::SeqCst);
        }
        // Read after the clear, so a clear on another thread that found the end first and set the
        // event before this one cleared it still leaves it set.
        if self.ended.load(Ordering::SeqCst) {
            // SAFETY: as above.
            unsafe { winsock::WSASetEvent(event) };
        }
    }

    /// End `socket`'s association, so it may be made blocking again: whether none is held now.
    /// The socket's next naming to a wait associates it again.
    pub(crate) fn let_go(&self, socket: winsock::SOCKET) -> bool {
        if !self.selected.load(Ordering::Acquire) {
            return true;
        }
        // SAFETY: value arguments on a socket the caller holds open; no event and no mask end the
        // association.
        if unsafe { winsock::WSAEventSelect(socket, 0, 0) } != 0 {
            return false;
        }
        self.selected.store(false, Ordering::Release);
        true
    }

    /// Associate `socket` with its event for `mask` again, where a wait named the socket before
    /// and [`Self::let_go`] ended the association: whether it is associated now. A socket no wait
    /// named has no event, and none is made here.
    #[cfg(feature = "host-multicast")]
    pub(crate) fn select_again(&self, socket: winsock::SOCKET, mask: u32) -> bool {
        let event = self.event.load(Ordering::Acquire);
        if event == 0 {
            return false;
        }
        if self.selected.load(Ordering::Acquire) {
            return true;
        }
        // SAFETY: value arguments on a socket the caller holds open and this value's event, made
        // by the naming that came before and closed only by this value's drop.
        if unsafe { winsock::WSAEventSelect(socket, event, mask as i32) } != 0 {
            return false;
        }
        self.selected.store(true, Ordering::Release);
        true
    }
}

impl Drop for SocketEvent {
    fn drop(&mut self) {
        let event = *self.event.get_mut();
        if event != 0 {
            // SAFETY: the event is this value's own and nothing waits on it once its socket's
            // value goes.
            unsafe { winsock::WSACloseEvent(event) };
        }
    }
}

wz_runtime_coop::with_heap_link_seams! {
impl SocketEvent {
    /// What a wait names `socket` by: its event, associated for the network events `mask`
    /// names (made and associated here the first time), or the socket itself when the system
    /// refuses either, which a wait of this platform's looks at within a millisecond.
    pub(crate) fn wait_on(
        &self,
        socket: winsock::SOCKET,
        mask: u32,
    ) -> wz_runtime_coop::session_drive::WaitOn {
        use wz_runtime_coop::session_drive::WaitOn;
        match self.selected(socket, mask) {
            Some(event) => WaitOn::Event(event as usize),
            None => WaitOn::Socket(socket),
        }
    }

    /// The event, associated with `socket` for `mask`; `None` when the system made none or
    /// refused the association. Two threads that name the socket at once keep one event, and
    /// associate it twice with the same mask, which is the same association.
    fn selected(&self, socket: winsock::SOCKET, mask: u32) -> Option<winsock::WSAEVENT> {
        let mut event = self.event.load(Ordering::Acquire);
        if event == 0 {
            // SAFETY: no argument; a manual-reset event, not set.
            let made = unsafe { winsock::WSACreateEvent() };
            if made == winsock::WSA_INVALID_EVENT {
                return None;
            }
            event = match self
                .event
                .compare_exchange(0, made, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => made,
                Err(kept) => {
                    // SAFETY: the event was made above and named nowhere else.
                    unsafe { winsock::WSACloseEvent(made) };
                    kept
                }
            };
        }
        if !self.selected.load(Ordering::Acquire) {
            // SAFETY: value arguments on a socket the caller holds open and this value's event.
            if unsafe { winsock::WSAEventSelect(socket, event, mask as i32) } != 0 {
                return None;
            }
            self.selected.store(true, Ordering::Release);
        }
        Some(event)
    }
}

/// The waits of this platform's sockets ([`LinkWaits`](wz_runtime_coop::session_drive::LinkWaits)):
/// one `WSAWaitForMultipleEvents` over the event objects the links name (`WaitOn::Event`,
/// [`SocketEvent`]) and the session's wake, an event of its own, made by a thread other than the
/// links' own with nothing of a session held. No socket is polled: a socket's readiness is its
/// event's. An event is named by its handle and nothing holds it open, a hint as every answer is,
/// and the step that follows looks again under the session's lock.
#[derive(Debug, Clone, Copy, Default)]
pub struct WindowsWaits;

// A wait set is waited on whole by one call, which takes at most this many events.
const _: () = assert!(crate::WAIT_SET_SOCKETS <= winsock::WSA_MAXIMUM_WAIT_EVENTS as usize);

/// Where the events of a wait past its wakes start, moved on by every wait: the system answers the
/// first set event of the array, so a link that is ready at every wait keeps no other behind it
/// for longer than a turn of the links.
static NEXT_FIRST: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

/// The events of one wait, on the waiting thread's stack, none written before the wait names it:
/// writing the set whole would write every entry of it on every wait.
type Handles = [core::mem::MaybeUninit<windows_sys::Win32::Foundation::HANDLE>; crate::WAIT_SET_SOCKETS];

/// A set of events none of which is written yet.
const NO_HANDLES: Handles = [core::mem::MaybeUninit::uninit(); crate::WAIT_SET_SOCKETS];

/// The first `count` events of `handles`.
///
/// # Safety
/// The first `count` entries of `handles` are written, and `count` is at most its length.
unsafe fn written(handles: &Handles, count: usize) -> &[windows_sys::Win32::Foundation::HANDLE] {
    // SAFETY: the caller's contract; `MaybeUninit<T>` is laid out as `T`.
    unsafe { core::slice::from_raw_parts(handles.as_ptr().cast(), count) }
}

/// The events one wait named to the system, distinct, its wakes first, and the one it found set.
struct Waited<'s> {
    named: &'s [windows_sys::Win32::Foundation::HANDLE],
    found: Option<usize>,
}

impl Waited<'_> {
    /// Whether the wait named `handle` to the system.
    fn named(&self, handle: usize) -> bool {
        self.named.iter().any(|at| *at as usize == handle)
    }
}

/// One `WSAWaitForMultipleEvents` over what `on` names, for at most `timeout_ms`, the events
/// written in `handles`: the events it named and the one it found set; `None` when the wait
/// failed. Wakes are named first, so a wake that is set ends the wait as soon as it is set, and the
/// wait that finds it resets it; an entry it cannot name (a link of the program's, a socket whose
/// event the system refused, one past the set) bounds the wait at a look of a millisecond. An event
/// named twice is named once, as the system takes each handle once.
fn wait_on_events<'s>(
    on: &[wz_runtime_coop::session_drive::LinkWait],
    timeout_ms: u32,
    handles: &'s mut Handles,
) -> Option<Waited<'s>> {
    use wz_runtime_coop::session_drive::WaitOn;
    let mut count = 0usize;
    let mut look = false;
    let mut entries = 0usize;
    let mut wakes = 0usize;
    for wakes_pass in [true, false] {
        for wait in on {
            let (handle, wake) = match wait.on {
                WaitOn::Wake(handle) => (handle, true),
                WaitOn::Event(handle) => (handle, false),
                WaitOn::Socket(_) | WaitOn::AppLink(_) => {
                    look |= !wakes_pass;
                    continue;
                }
            };
            if wake != wakes_pass {
                continue;
            }
            entries += 1;
            if entries > crate::WAIT_SET_SOCKETS {
                look = true;
                continue;
            }
            // SAFETY: the first `count` entries were written by this loop, below the length.
            if unsafe { written(handles, count) }
                .iter()
                .any(|at| *at as usize == handle)
            {
                continue;
            }
            if let Some(place) = handles.get_mut(count) {
                place.write(handle as windows_sys::Win32::Foundation::HANDLE);
                count += 1;
            }
        }
        if wakes_pass {
            wakes = count;
        }
    }
    let timeout_ms = if look {
        timeout_ms.min(1)
    } else {
        // Below the system's "for ever".
        timeout_ms.min(i32::MAX.unsigned_abs())
    };
    // SAFETY: the loop above wrote the first `count` entries, at most the set's length.
    let named: &'s mut [windows_sys::Win32::Foundation::HANDLE] =
        unsafe { core::slice::from_raw_parts_mut(handles.as_mut_ptr().cast(), count) };
    if named.is_empty() {
        // SAFETY: a plain system call with a value argument.
        unsafe { windows_sys::Win32::System::Threading::Sleep(timeout_ms) };
        return Some(Waited { named, found: None });
    }
    if let Some(links) = named.get_mut(wakes..).filter(|links| links.len() > 1) {
        links.rotate_left(
            NEXT_FIRST.fetch_add(1, core::sync::atomic::Ordering::Relaxed) % links.len(),
        );
    }
    #[cfg(test)]
    WAITED_EVENTS.with(|counted| counted.set(named.len()));
    // SAFETY: the handles are events the entries name, live for the call (each is held by the
    // link or the session that named it), distinct, at most the system's limit; the timeout
    // bounds the wait, and the wait is not alertable.
    let got = unsafe {
        winsock::WSAWaitForMultipleEvents(named.len() as u32, named.as_ptr(), 0, timeout_ms, 0)
    };
    if got == winsock::WSA_WAIT_FAILED {
        return None;
    }
    let at = got.wrapping_sub(winsock::WSA_WAIT_EVENT_0.unsigned_abs()) as usize;
    // A timeout's answer lies past the events named.
    let found = named.get(at).map(|&found| {
        if at < wakes {
            // SAFETY: a wake's event, live while its session names it.
            unsafe { winsock::WSAResetEvent(found as winsock::WSAEVENT) };
        }
        found as usize
    });
    Some(Waited {
        named: &*named,
        found,
    })
}

/// The count of events the last wait of this thread named to the system, which the tests of a
/// wait read.
#[cfg(test)]
pub(crate) fn waited_events() -> usize {
    WAITED_EVENTS.with(core::cell::Cell::get)
}

#[cfg(test)]
std::thread_local! {
    static WAITED_EVENTS: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

impl wz_runtime_coop::session_drive::LinkWaits for WindowsWaits {
    fn wait(&self, on: &[wz_runtime_coop::session_drive::LinkWait], timeout_ms: u32) {
        if on.is_empty() {
            return;
        }
        let mut handles = NO_HANDLES;
        let _ = wait_on_events(on, timeout_ms, &mut handles);
    }

    /// The entry whose event the wait found set, every entry it could not name, whose wait was
    /// the bounded look, and none else: an entry set beside the one found stays set and ends the
    /// next wait at once. A wait that failed tells nothing, so every entry is answered.
    fn wait_ready(
        &self,
        on: &mut [wz_runtime_coop::session_drive::LinkWait],
        timeout_ms: u32,
    ) -> usize {
        use wz_runtime_coop::session_drive::WaitOn;
        if on.is_empty() {
            return 0;
        }
        let mut handles = NO_HANDLES;
        let Some(waited) = wait_on_events(on, timeout_ms, &mut handles) else {
            return on.len();
        };
        crate::front_the_ready(on, |wait| match wait.on {
            WaitOn::Event(handle) | WaitOn::Wake(handle) => {
                waited.found == Some(handle) || !waited.named(handle)
            }
            WaitOn::Socket(_) | WaitOn::AppLink(_) => true,
        })
    }

    fn wait_room(&self, on: wz_runtime_coop::session_drive::WaitOn, timeout_us: u64) -> bool {
        match on {
            wz_runtime_coop::session_drive::WaitOn::Socket(socket) => poll_writable(
                socket,
                i32::try_from(timeout_us.div_ceil(1_000)).unwrap_or(i32::MAX),
            ),
            // Not a socket that takes bytes: the send that follows answers.
            wz_runtime_coop::session_drive::WaitOn::AppLink(_)
            | wz_runtime_coop::session_drive::WaitOn::Wake(_)
            | wz_runtime_coop::session_drive::WaitOn::Event(_) => true,
        }
    }

    // A manual-reset event a waker sets: a wait names it beside the links' events. Made once for
    // a session, and closed when the session lets go of it, after every holder of its waker.
    type Wake = EventWake;

    fn wake(&self) -> Option<EventWake> {
        EventWake::made()
    }

    // The links' events, held once for as long as their owner keeps them (`ready`).
    #[cfg(feature = "alloc")]
    fn ready_set(
        &self,
    ) -> Option<alloc::boxed::Box<dyn wz_runtime_coop::session_drive::ReadySet>> {
        ready::EventSet::made().map(|set| {
            alloc::boxed::Box::new(set)
                as alloc::boxed::Box<dyn wz_runtime_coop::session_drive::ReadySet>
        })
    }
}

/// A session's wake: an event of its own, set by a waker from any thread and reset by the wait
/// that finds it set. It owns the event and closes it when dropped; its waker is the event's handle
/// and counts nothing ([`EVENT_WAKER`]), so it takes no memory.
pub struct EventWake(winsock::WSAEVENT);

impl EventWake {
    /// A wake not set; `None` when the system made no event.
    fn made() -> Option<Self> {
        startup().ok()?;
        // SAFETY: no argument; a manual-reset event, not set.
        let event = unsafe { winsock::WSACreateEvent() };
        if event == winsock::WSA_INVALID_EVENT {
            return None;
        }
        Some(Self(event))
    }
}

/// Set the wake whose event is `event`.
fn set_wake(event: winsock::WSAEVENT) {
    // SAFETY: a wake's event, which its owner closes only after every waker of it is let go of
    // (`SessionWake::waker`).
    unsafe { winsock::WSASetEvent(event) };
}

/// The waker of an [`EventWake`]: its word is the event's handle, carried as the address of no
/// allocation. A clone copies the word and a drop does nothing, so there is no count to keep.
static EVENT_WAKER: core::task::RawWakerVTable = core::task::RawWakerVTable::new(
    event_waker_clone,
    event_waker_wake,
    event_waker_wake,
    event_waker_drop,
);

unsafe fn event_waker_clone(data: *const ()) -> core::task::RawWaker {
    core::task::RawWaker::new(data, &EVENT_WAKER)
}

unsafe fn event_waker_wake(data: *const ()) {
    set_wake(data as usize as winsock::WSAEVENT);
}

unsafe fn event_waker_drop(_data: *const ()) {}

impl wz_runtime_coop::session_drive::SessionWake for EventWake {
    fn on(&self) -> wz_runtime_coop::session_drive::WaitOn {
        wz_runtime_coop::session_drive::WaitOn::Wake(self.0 as usize)
    }

    fn wake(&self) {
        set_wake(self.0);
    }

    unsafe fn waker(&self) -> core::task::Waker {
        let word = core::ptr::null::<()>().wrapping_byte_add(self.0 as usize);
        // SAFETY: the vtable's functions take the word as the event's handle and touch no memory
        // through it; the caller lets go of every clone before this wake closes the event.
        unsafe { core::task::Waker::from_raw(core::task::RawWaker::new(word, &EVENT_WAKER)) }
    }
}

impl Drop for EventWake {
    fn drop(&mut self) {
        // SAFETY: the event is this wake's own, closed once, after the session that named it to
        // its waits let go of every waker of it.
        unsafe { winsock::WSACloseEvent(self.0) };
    }
}
}

#[cfg(test)]
mod tests {
    use super::*;
    use wz_session_core::entropy::EntropySource;
    use wz_session_core::epoch::EpochSource;

    #[test]
    fn the_clock_does_not_step_back_and_moves() {
        let clock = WindowsClock;
        let first = clock.now_us();
        let mut last = first;
        for _ in 0..1000 {
            let now = clock.now_us();
            assert!(now >= last, "a monotonic clock does not step back");
            last = now;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert!(clock.now_us() >= first + 15_000, "twenty milliseconds pass");
    }

    #[test]
    fn entropy_fills_the_whole_buffer_and_differs_between_draws() {
        let mut entropy = WindowsEntropy;
        let mut a = [0u8; 64];
        let mut b = [0u8; 64];
        entropy
            .try_fill_bytes(&mut a)
            .expect("the system generator");
        entropy
            .try_fill_bytes(&mut b)
            .expect("the system generator");
        assert_ne!(a, [0u8; 64], "64 zero bytes from a CSPRNG is not a draw");
        assert_ne!(a, b, "two draws of 64 bytes are not the same");
        let mut big = [0u8; 4096];
        entropy.try_fill_bytes(&mut big).expect("a large fill");
        assert_ne!(
            &big[4032..],
            &[0u8; 64][..],
            "the end of a large fill is drawn too"
        );
    }

    #[test]
    fn the_wall_clock_is_after_2020() {
        let now = WindowsEpoch.try_since_epoch().expect("a date");
        assert!(now.secs > 1_577_836_800, "the host's date is after 2020");
        assert!(now.nanos < 1_000_000_000);
    }

    /// An address goes into Winsock's form and comes back as it was, on either family, with the
    /// scope of a link-local end and the length of the form it is; the flow label alone is left
    /// behind.
    #[test]
    fn an_address_round_trips_through_winsocks_form_on_either_family() {
        let scoped = SocketAddr::V6(SocketAddrV6::new(
            Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 1),
            7447,
            0,
            3,
        ));
        for at in [
            SocketAddr::from(([192, 168, 1, 50], 7447)),
            SocketAddr::from((Ipv6Addr::LOCALHOST, 7447)),
            scoped,
        ] {
            let raw = RawAddr::of(at);
            assert_eq!(raw.to_socket_addr(), Some(at));
            let (family, size) = match at {
                SocketAddr::V4(_) => (
                    i32::from(winsock::AF_INET),
                    size_of::<winsock::SOCKADDR_IN>(),
                ),
                SocketAddr::V6(_) => (
                    i32::from(winsock::AF_INET6),
                    size_of::<winsock::SOCKADDR_IN6>(),
                ),
            };
            assert_eq!(family_of(&at), family);
            assert_eq!(raw.size() as usize, size);
        }
        let labelled = SocketAddr::V6(SocketAddrV6::new(Ipv6Addr::LOCALHOST, 7447, 0x1234, 0));
        assert_eq!(
            RawAddr::of(labelled).to_socket_addr(),
            Some(SocketAddr::from((Ipv6Addr::LOCALHOST, 7447)))
        );
        assert_eq!(
            RawAddr::empty().to_socket_addr(),
            None,
            "an unspecified family names no end"
        );
    }

    wz_runtime_coop::with_heap_link_seams! {
        use std::io::Write as _;
        use std::time::{Duration, Instant};
        use wz_runtime_coop::session_drive::{LinkWait, LinkWaits, SessionWake};
        use wz_runtime_coop::stream_link::{StreamListen, StreamSocket};

        /// A port on the loopback the system picked, named to a wait before any connection comes,
        /// and its port number.
        fn named_port() -> (stream::WindowsTcpListener, u16, LinkWait) {
            let listener =
                stream::WindowsTcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)), crate::SocketBuffers::DEFAULT)
                    .expect("a listener");
            let port = listener.local().port();
            let on = LinkWait::input(listener.input_wait().expect("a port names its event"));
            (listener, port, on)
        }

        /// The connection `listener` has waiting, asked until it comes.
        fn taken(listener: &stream::WindowsTcpListener) -> stream::WindowsTcpSocket {
            for _ in 0..200 {
                if let Some(face) = listener.accept().expect("a sound listener") {
                    return face;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            panic!("no connection came");
        }

        /// A face taken off a named port, named to a wait and read once, so the room its event
        /// records at its first naming is spent: the wait on it is quiet until something comes.
        fn quiet_face(
            listener: &stream::WindowsTcpListener,
            port: u16,
        ) -> (stream::WindowsTcpSocket, std::net::TcpStream, LinkWait) {
            let far = std::net::TcpStream::connect(("127.0.0.1", port)).expect("a connection");
            let face = taken(listener);
            let on = LinkWait::input(face.input_wait().expect("a stream names its event"));
            let mut buf = [0u8; 16];
            assert_eq!(face.try_read(&mut buf), Ok(None), "CONTROL: nothing was sent");
            (face, far, on)
        }

        /// A wait over a face, its port and the session's wake names three event objects to the
        /// system and no socket, and sleeps its time while none is set. Turned red by a wait that
        /// polls the sockets (`WaitOn::Socket` from `input_wait`) or a wake that is a socket.
        #[cfg(feature = "alloc")]
        #[test]
        fn a_wait_over_a_face_its_port_and_the_wake_names_three_events() {
            use wz_runtime_coop::session_drive::WaitOn;
            let waits = WindowsWaits;
            let (listener, port, port_on) = named_port();
            let (_face, _far, face_on) = quiet_face(&listener, port);
            let wake = waits.wake().expect("the system makes a wake");
            let mut set = [face_on, port_on, LinkWait::input(wake.on())];
            assert!(set
                .iter()
                .all(|wait| matches!(wait.on, WaitOn::Event(_) | WaitOn::Wake(_))));
            let started = Instant::now();
            assert_eq!(waits.wait_ready(&mut set, 50), 0, "nothing is set");
            assert!(
                started.elapsed() >= Duration::from_millis(40),
                "the wait slept its time"
            );
            assert_eq!(waited_events(), 3, "one event for each entry");
        }

        /// A wake from another thread ends a wait over a quiet face and its port at once, and is
        /// the one entry answered. CONTROL: the wait has slept 100 ms before the wake. Turned red
        /// by a wake the wait does not name, which leaves it to its 10 s bound.
        #[cfg(feature = "alloc")]
        #[test]
        fn a_wake_from_another_thread_ends_the_wait_at_once() {
            let waits = WindowsWaits;
            let (listener, port, port_on) = named_port();
            let (_face, _far, face_on) = quiet_face(&listener, port);
            let wake = waits.wake().expect("the system makes a wake");
            let wake_on = LinkWait::input(wake.on());
            let mut set = [face_on, port_on, wake_on];
            // SAFETY: the thread that takes the waker is joined before the wake is dropped.
            let waker = unsafe { wake.waker() };
            let waking = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(100));
                waker.wake();
            });
            let started = Instant::now();
            let found = waits.wait_ready(&mut set, 10_000);
            let waited = started.elapsed();
            waking.join().expect("the waking thread");
            assert!(waited >= Duration::from_millis(80), "CONTROL: {waited:?}");
            assert!(waited < Duration::from_secs(2), "the wake ended it: {waited:?}");
            assert_eq!(found, 1);
            assert_eq!(set.first(), Some(&wake_on));
        }

        /// A connection ends a wait on its port at once and is taken by the accept that follows,
        /// which leaves the port quiet. CONTROL: the wait has slept 100 ms before it came. Turned
        /// red by a port whose event is not set by a connection (an association without
        /// `FD_ACCEPT`), or an accept that leaves it set.
        #[test]
        fn a_connection_ends_the_wait_on_its_port_at_once_and_is_taken() {
            let waits = WindowsWaits;
            let (listener, port, port_on) = named_port();
            let dialing = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(100));
                std::net::TcpStream::connect(("127.0.0.1", port)).expect("a connection")
            });
            let started = Instant::now();
            let found = waits.wait_ready(&mut [port_on], 10_000);
            let waited = started.elapsed();
            let _far = dialing.join().expect("the dialing thread");
            assert!(waited >= Duration::from_millis(80), "CONTROL: {waited:?}");
            assert!(waited < Duration::from_secs(2), "the connection ended it: {waited:?}");
            assert_eq!(found, 1);
            assert!(
                listener.accept().expect("a sound listener").is_some(),
                "the connection is taken at once"
            );
            assert_eq!(waits.wait_ready(&mut [port_on], 50), 0, "the port is quiet again");
        }

        /// Bytes left after a read that took part of them keep the face ready, and a read that
        /// takes the last of them leaves it quiet: readiness is level, as a poll's was. Turned red
        /// by a read that does not reset the event first (quiet never comes back), or one that
        /// resets it after its `recv` (the bytes left are not seen).
        #[test]
        fn bytes_left_after_a_partial_read_keep_the_face_ready() {
            let waits = WindowsWaits;
            let (listener, port, _port_on) = named_port();
            let (face, mut far, face_on) = quiet_face(&listener, port);
            far.write_all(b"0123456789").expect("a write");
            assert_eq!(waits.wait_ready(&mut [face_on], 5_000), 1);
            let mut part = [0u8; 4];
            assert_eq!(face.try_read(&mut part), Ok(Some(4)));
            assert_eq!(waits.wait_ready(&mut [face_on], 0), 1, "six bytes are left");
            let mut rest = [0u8; 16];
            assert_eq!(face.try_read(&mut rest), Ok(Some(6)));
            assert_eq!(waits.wait_ready(&mut [face_on], 50), 0, "nothing is left");
        }

        /// The end of a stream that came behind its last bytes ends the wait after the read that
        /// takes those bytes, and the next read says so. Turned red by an end the read's reset
        /// takes away with the bytes' readiness, which would leave the end to the link's lease.
        #[test]
        fn the_end_of_a_stream_behind_its_bytes_ends_the_wait_after_them() {
            let waits = WindowsWaits;
            let (listener, port, _port_on) = named_port();
            let (face, mut far, face_on) = quiet_face(&listener, port);
            far.write_all(b"end").expect("a write");
            drop(far);
            assert_eq!(waits.wait_ready(&mut [face_on], 5_000), 1);
            let mut buf = [0u8; 16];
            assert_eq!(face.try_read(&mut buf), Ok(Some(3)));
            let started = Instant::now();
            assert_eq!(waits.wait_ready(&mut [face_on], 5_000), 1, "the end is told");
            assert!(started.elapsed() < Duration::from_secs(2));
            assert_eq!(face.try_read(&mut buf), Ok(Some(0)));
        }

        /// An end that comes after the bytes were read ends a quiet wait, and stays told after the
        /// read that says so, as a poll answers readable at an end. CONTROL: the face is quiet
        /// before the end. Turned red by a read's clear that takes the end away with the event
        /// (the wait after the read of the end runs out).
        #[test]
        fn an_end_after_the_bytes_were_read_is_told_and_stays_told() {
            let waits = WindowsWaits;
            let (listener, port, _port_on) = named_port();
            let (face, mut far, face_on) = quiet_face(&listener, port);
            far.write_all(b"bytes").expect("a write");
            assert_eq!(waits.wait_ready(&mut [face_on], 5_000), 1);
            let mut buf = [0u8; 16];
            assert_eq!(face.try_read(&mut buf), Ok(Some(5)));
            assert_eq!(waits.wait_ready(&mut [face_on], 50), 0, "CONTROL: quiet");
            drop(far);
            assert_eq!(waits.wait_ready(&mut [face_on], 5_000), 1, "the end is told");
            assert_eq!(face.try_read(&mut buf), Ok(Some(0)));
            assert_eq!(
                waits.wait_ready(&mut [face_on], 0),
                1,
                "the end stays told after its read"
            );
            assert_eq!(face.try_read(&mut buf), Ok(Some(0)));
        }
    }

    #[test]
    fn winsock_starts_once_and_a_second_start_is_no_change() {
        startup().expect("Winsock starts");
        startup().expect("a second start is the first one's");
        assert!(STARTED.load(Ordering::Acquire));
    }
}
