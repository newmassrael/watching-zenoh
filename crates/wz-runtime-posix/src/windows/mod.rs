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
//! 5. [`completion`] -- the I/O completion port a session's links are waited on by, a socket
//!    associated with it skipping the packet of a completion in place where its providers allow, a
//!    wake posted to it and a dequeue of every completion ready in one call; `posted`, on the heap
//!    profile, the overlapped operation each socket keeps standing on it and the wait over it.
//!
//! A socket is made non-inheritable (a child the program starts holds none of them, as a
//! close-on-exec descriptor is not held by a program the process executes). A read never blocks,
//! a wait is bounded, and a write blocks until the stack has taken every byte, as the POSIX
//! sockets of this crate do. On the heap profile the owner of a session's links waits on the
//! completion port of its session (one dequeue in `WindowsWaits`, whatever the count of sockets),
//! each socket keeping one overlapped receive standing into the buffer its link owns, and a
//! thread's own wait on one socket polls it (`WSAPoll`). With `owner-ports` each owner of the
//! process's pool waits on a port of its own, its faces' sockets moved there from their sessions'.
//! Winsock is started on the first socket the process asks for and stays started for the life of
//! the process.
//!
//! What the POSIX half has and this one does not: the console and panic glue of a `#![no_std]`
//! `#![no_main]` program, the control line, the file reads, and the interface lookup a group
//! join falls back to. The first three serve a program built from this crate alone, a node of
//! the kit's kind, which a Windows process is not: what runs the slot profile here is a library a
//! program with its own entry point links. In place of the last, Winsock picks the interface when a
//! join names the unspecified one.

use core::mem::size_of;
use core::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};
use core::sync::atomic::{AtomicBool, Ordering};

use windows_sys::Win32::Networking::WinSock as winsock;
use wz_runtime_coop::ClockSource;

use crate::windows_arith;

wz_runtime_coop::with_heap_link_seams! {
    #[cfg(feature = "alloc")]
    pub mod links;
}
pub mod completion;
pub mod group;
pub mod net;
wz_runtime_coop::with_heap_link_seams! {
    // The overlapped operations a socket keeps standing on its session's port, and the wait over
    // it.
    #[cfg(feature = "alloc")]
    mod posted;
    /// What a socket keeps for its session's waits.
    #[cfg(feature = "alloc")]
    pub(crate) type Standing = posted::Posted;
}
wz_runtime_coop::without_heap_link_seams! {
    /// What a socket keeps for its session's waits.
    pub(crate) type Standing = Unheld;
}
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
    // Out of line, as `PosixClock`'s: the session's readers call this one body, not a copy of
    // the reading and its division each.
    #[inline(never)]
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
        self.fill(buf)
    }
}

/// The process's generator keeps no state of the caller's and is drawn by threads at once: a
/// session's handles hold it with no lock and, of no bytes, in no cell.
impl wz_session_core::entropy::EntropyHolding for WindowsEntropy {
    const SHARED: Option<wz_session_core::entropy::SharedDraw<Self>> =
        Some(wz_session_core::entropy::SharedDraw::new(Self::fill));
}

impl WindowsEntropy {
    /// Fill `buf` whole from the process's generator, through a shared reference.
    fn fill(&self, buf: &mut [u8]) -> Result<(), wz_session_core::entropy::EntropyUnavailable> {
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
    /// `getsockname` failed with this code reading the address a connection, or a datagram to a
    /// group, leaves from.
    SockName(i32),
    /// `sendto` took this many bytes (`SOCKET_ERROR`: refused, with the code in the second
    /// field) of a datagram.
    Send(i32, i32),
    /// `recvfrom` (or a stream's `recv`) failed with this code.
    Recv(i32),
    /// `connect` failed with this code.
    Connect(i32),
    /// `setsockopt(TCP_NODELAY)` failed with this code.
    NoDelay(i32),
    /// `getpeername` failed with this code.
    PeerName(i32),
    /// A stream's `WSASend` failed with this code.
    Write(i32),
    /// `setsockopt(SO_SNDBUF)` or `setsockopt(SO_RCVBUF)` of a buffer an endpoint states failed
    /// with this code.
    Buffer(i32),
    /// `setsockopt(SO_KEEPALIVE)` failed with this code.
    KeepAlive(i32),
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
            | Self::PeerName(code)
            | Self::Write(code)
            | Self::Buffer(code)
            | Self::KeepAlive(code) => Some(code),
            Self::InterfaceFamily => None,
        }
    }
}

impl crate::group::CallFailure for WindowsNetError {
    fn call(&self) -> &'static str {
        match self {
            Self::Startup(_) => "Startup",
            Self::Socket(_) => "Socket",
            Self::ResetReport(_) => "ResetReport",
            Self::Bind(_) => "Bind",
            Self::NonBlocking(_) => "NonBlocking",
            Self::ReuseAddr(_) => "ReuseAddr",
            Self::Membership(_) => "Membership",
            Self::InterfaceFamily => "InterfaceFamily",
            Self::MulticastOption(_) => "MulticastOption",
            Self::Listen(_) => "Listen",
            Self::SockName(_) => "SockName",
            Self::Send(..) => "Send",
            Self::Recv(_) => "Recv",
            Self::Connect(_) => "Connect",
            Self::NoDelay(_) => "NoDelay",
            Self::PeerName(_) => "PeerName",
            Self::Write(_) => "Write",
            Self::Buffer(_) => "Buffer",
            Self::KeepAlive(_) => "KeepAlive",
        }
    }

    fn code(&self) -> Option<i32> {
        WindowsNetError::code(self)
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
    // Told as its close is (`close_as`): the system gives a closed handle's value to the next
    // socket it opens, so which socket a value names at a moment is read off these records.
    wz_session_core::diag_debug!(
        target: wz_session_core::diag::LINK_TARGET,
        "socket {socket:#x} opened on thread {}",
        thread_id()
    );
    Ok(socket)
}

/// Close `socket`, told on the link diagnostics at debug level with `why`, its handle and the
/// thread: the system gives a closed handle's value to the next socket it opens, so a close that
/// ends a socket another holds is read from these records. A failure leaves nothing for the caller
/// to do: the socket is gone either way.
pub(crate) fn close_as(socket: winsock::SOCKET, why: &'static str) {
    wz_session_core::diag_debug!(
        target: wz_session_core::diag::LINK_TARGET,
        "{why}: socket {socket:#x} closed on thread {}",
        thread_id()
    );
    // SAFETY: the caller's own socket, closed exactly once.
    unsafe { winsock::closesocket(socket) };
}

/// [`close_as`] of a test's own socket.
#[cfg(test)]
pub(crate) fn close(socket: winsock::SOCKET) {
    close_as(socket, "a test's socket");
}

/// The calling thread's id, as the system's own records name it.
pub(crate) fn thread_id() -> u32 {
    // SAFETY: a plain system call with no argument.
    unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }
}

/// Set the socket option `name` of `level` on `socket` to `value`: the code when the system
/// refuses.
#[inline(always)]
pub(crate) fn set_option<T>(
    socket: winsock::SOCKET,
    level: i32,
    name: i32,
    value: &T,
) -> Result<(), i32> {
    let len = size_of::<T>() as i32;
    // SAFETY: `value` is a live `T` and the length passed is its size.
    unsafe { set_option_bytes(socket, level, name, (value as *const T).cast::<u8>(), len) }
}

/// [`set_option`] of the `len` bytes at `value`. Out of line: the options are of many types, and
/// each would carry the call and the read of the code of its own.
///
/// # Safety
///
/// `value` points to `len` readable bytes.
#[inline(never)]
unsafe fn set_option_bytes(
    socket: winsock::SOCKET,
    level: i32,
    name: i32,
    value: *const u8,
    len: i32,
) -> Result<(), i32> {
    // SAFETY: the caller states the bytes, which the call only reads.
    if unsafe { winsock::setsockopt(socket, level, name, value, len) } == 0 {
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
    poll_one(socket, winsock::POLLRDNORM, timeout_ms)
}

/// Whether one `WSAPoll` of `socket` for `events` found one, or an error, within `timeout_ms`
/// milliseconds: the one body of the waits for input and for room.
#[inline(never)]
fn poll_one(socket: winsock::SOCKET, events: i16, timeout_ms: i32) -> bool {
    let mut fd = winsock::WSAPOLLFD {
        fd: socket,
        events,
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

/// The `WSAPoll`s for room [`poll_writable`] made on this thread, which the tests of a write
/// count.
#[cfg(test)]
pub(crate) fn writable_polls() -> usize {
    WRITABLE_POLLS.with(core::cell::Cell::get)
}

#[cfg(test)]
std::thread_local! {
    static WRITABLE_POLLS: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

/// The IPv4 address of this host's loopback adapter, found by its interface type in the system's
/// table of unicast addresses (`GetUnicastIpAddressTable`), not by its name, which Windows
/// translates: the adapter every Windows host has, which a group test joins on so that it does not
/// depend on the host's routing. `None` when the table cannot be read or holds no such address.
#[cfg(test)]
pub(crate) fn loopback_v4() -> Option<Ipv4Addr> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        FreeMibTable, GetUnicastIpAddressTable, IF_TYPE_SOFTWARE_LOOPBACK,
        MIB_UNICASTIPADDRESS_ROW, MIB_UNICASTIPADDRESS_TABLE,
    };

    let mut head: *mut MIB_UNICASTIPADDRESS_TABLE = core::ptr::null_mut();
    // SAFETY: the call writes the head of a table it allocates through the out-pointer and returns
    // 0 on success; on failure `head` is not read.
    if unsafe { GetUnicastIpAddressTable(winsock::AF_INET, &mut head) } != 0 || head.is_null() {
        return None;
    }
    // SAFETY: a successful call's table holds `NumEntries` rows from `Table`, live until it is
    // given back below, after the last read of them.
    let rows: &[MIB_UNICASTIPADDRESS_ROW] = unsafe {
        core::slice::from_raw_parts(
            core::ptr::addr_of!((*head).Table).cast(),
            (*head).NumEntries as usize,
        )
    };
    let found = rows.iter().find_map(|row| {
        // SAFETY: both members of the LUID are its one 64-bit value, whose top 16 bits are the
        // interface's type (`NET_LUID_LH.Info.IfType`).
        let if_type = unsafe { row.InterfaceLuid.Value } >> 48;
        // SAFETY: every row of a table asked of `AF_INET` holds an IPv4 address.
        let address = unsafe { row.Address.Ipv4.sin_addr.S_un.S_addr };
        (if_type == u64::from(IF_TYPE_SOFTWARE_LOOPBACK))
            .then(|| Ipv4Addr::from(address.to_ne_bytes()))
    });
    // SAFETY: the table the successful call returned, given back once; `rows` is not read after.
    unsafe { FreeMibTable(head.cast()) };
    found
}

/// Wait up to `timeout_us` for room on `socket`: whether it has room. Where a send the socket left
/// standing on its session's port stands, that send's completion (`Standing::wait_room`), with no
/// poll; else the stack's, looked at in a poll ([`poll_writable`]). Out of line: a stream's wait
/// for room and a session's are this one body.
#[inline(never)]
pub(crate) fn wait_for_room(socket: winsock::SOCKET, timeout_us: u64) -> bool {
    Standing::wait_room(socket, timeout_us).unwrap_or_else(|| {
        poll_writable(
            socket,
            i32::try_from(timeout_us.div_ceil(1_000)).unwrap_or(i32::MAX),
        )
    })
}

/// Whether `socket` takes more bytes (or has failed, which the write that follows reports) within
/// `timeout_ms` milliseconds; at once when it already does. A failed wait is a socket that did not
/// become writable.
pub(crate) fn poll_writable(socket: winsock::SOCKET, timeout_ms: i32) -> bool {
    #[cfg(test)]
    WRITABLE_POLLS.with(|polls| polls.set(polls.get() + 1));
    poll_one(socket, winsock::POLLWRNORM, timeout_ms)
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

/// The address `socket`, bound already and connected to no stream, is bound to, as the system keeps
/// it: `net::bound_at` of the POSIX half, asked where that is.
#[inline(never)]
pub(crate) fn bound_at(socket: winsock::SOCKET) -> SocketAddr {
    name_of(socket, winsock::getsockname)
        .unwrap_or(SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0))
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

wz_runtime_coop::without_heap_link_seams! {
/// What a socket of this module keeps for a session's waits in a build without the heap profile's
/// waits (the slot profile's): nothing, and every read is made in the call. The heap profile's form
/// is `posted::Posted`, the overlapped operation the socket keeps standing.
pub(crate) struct Unheld;

impl Unheld {
    /// Whether a socket's reads complete into the buffer they are given: none is posted here.
    pub(crate) const POSTS: bool = false;

    /// A connected stream's.
    pub(crate) fn stream(_socket: winsock::SOCKET) -> Self {
        Self
    }

    /// A datagram socket's.
    pub(crate) fn datagram(_socket: winsock::SOCKET) -> Self {
        Self
    }

    /// A listener's.
    pub(crate) fn listener(_socket: winsock::SOCKET, _at: SocketAddr) -> Self {
        Self
    }

    /// No receive is posted: the caller reads in the call.
    ///
    /// # Safety
    ///
    /// None here; the heap profile's form keeps `StreamSocket::read_posted`'s contract.
    pub(crate) unsafe fn read(
        &self,
        _right: wz_runtime_coop::read_right::ReadRight<'_>,
        _buf: &mut [u8],
    ) -> Option<Result<Option<usize>, i32>> {
        None
    }

    /// No receive completed here.
    pub(crate) fn source(&self) -> Option<SocketAddr> {
        None
    }

    /// No receive stands.
    pub(crate) fn standing(&self) -> wz_runtime_coop::session_drive::PostedRead {
        wz_runtime_coop::session_drive::PostedRead::None
    }

    /// No receive stands to end before a poll.
    pub(crate) fn settle_read(&self, _right: wz_runtime_coop::read_right::ReadRight<'_>) -> bool {
        false
    }

    /// The read in the call, and nothing armed.
    pub(crate) fn read_in_call<T, E>(
        &self,
        _right: wz_runtime_coop::read_right::ReadRight<'_>,
        mut read: impl FnMut() -> Result<Option<T>, E>,
    ) -> Result<Option<T>, E> {
        read()
    }

    /// No `AcceptEx` stands: the caller accepts in the call.
    pub(crate) fn accept(&self) -> Option<Result<Option<winsock::SOCKET>, i32>> {
        None
    }

    /// No send stands.
    pub(crate) fn take_write(&self) -> Option<Result<Option<usize>, i32>> {
        None
    }

    /// No send is left standing: the caller's waits look for the stream's room.
    ///
    /// # Safety
    ///
    /// None here; the heap profile's form keeps `StreamSocket::write_posted`'s contract.
    pub(crate) unsafe fn post_write(&self, _bytes: &[u8]) -> Option<Result<Option<usize>, i32>> {
        None
    }

    /// No send stands to wait for: the caller looks for the stack's room.
    pub(crate) fn wait_room(_socket: winsock::SOCKET, _timeout_us: u64) -> Option<bool> {
        None
    }

    /// No send stands to end.
    pub(crate) fn end_write(&self) -> bool {
        true
    }

    /// Nothing stands to end: the caller closes the handle.
    pub(crate) fn end(&self) -> bool {
        true
    }
}
}

wz_runtime_coop::with_heap_link_seams! {
#[cfg(feature = "alloc")]
/// The waits of this platform's sockets ([`LinkWaits`](wz_runtime_coop::session_drive::LinkWaits)):
/// the I/O completion port of one session ([`completion`]), made when the session's links are
/// asked for their waits, and one dequeue of it whatever the count of sockets. The session keeps, as
/// it opens, a slot of the port for each handle its links may hold at once (`LinkWaits::hold_links`).
/// Each socket a wait names is associated with the port once, in one of those slots and under its
/// key (as the session places its link, `LinkWaits::attach`, or at the first wait that names it),
/// and keeps one overlapped operation standing in it: a receive into the buffer its link owns, a
/// listener's `AcceptEx`, or a receive of no bytes for a reader that reads in the call. A completion's key stays ready until the
/// socket's next read finds its operation standing again, as a poll's readiness is level. The
/// session's wake is a packet posted to the port, one while one is queued. A second thread's wait on
/// the same port (a send that waits for a face's input with nothing held) is answered from what the
/// dequeuing thread took, never by taking it from that thread. Room on a link that owes its stack
/// the rest of a frame is the completion of the send its stream left standing for that rest
/// (`StreamSocket::write_posted`), which readies the socket's room until its write reads it. What
/// the port cannot tell (room on a socket no send of which stands, a link of the program's, a socket
/// the system refused to associate, one past the slots the session kept) bounds the wait at a look
/// of a millisecond. A wait ends at its time on the port's timer of high resolution, not at a tick of the
/// system's timer. A socket's completions go to
/// the one port it is associated with: with `owner-ports` each owner of the process's pool has a
/// port of its own (`LinkWaits::ready_set`, `posted::OwnerSet`), each face's socket moved onto it
/// from its session's port as the face is given and back as it leaves; without it, or on a system
/// that does not move a socket between ports, the stack makes no readiness set and the team's
/// threads wait on their links with the session's reader. A clone is the same port.
#[derive(Clone)]
pub struct WindowsWaits {
    /// The session's port, or the system's code where it made none, whose session is refused at
    /// its open (`LinkWaits::hold_links`).
    port: Result<alloc::sync::Arc<posted::Port>, u32>,
}

#[cfg(not(feature = "alloc"))]
compile_error!(
    "wz-runtime-posix: the Windows heap profile's waits hold a completion port the session's \
     wakers share, which needs this crate's `alloc`"
);

#[cfg(feature = "alloc")]
impl Default for WindowsWaits {
    fn default() -> Self {
        Self {
            port: posted::Port::made(),
        }
    }
}

#[cfg(feature = "alloc")]
impl core::fmt::Debug for WindowsWaits {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("WindowsWaits")
            .field("port", &self.port.is_ok())
            .finish()
    }
}

/// How many sockets a wait associates with its port that the port did not hold before it: those
/// past them are looked at by that wait and associated by the waits after it.
#[cfg(feature = "alloc")]
const FRESH_SOCKETS: usize = 8;

#[cfg(feature = "alloc")]
impl WindowsWaits {
    /// A session's waits that kept a slot for each of `links` handles, as an open keeps them.
    #[cfg(test)]
    pub(crate) fn holding(links: usize) -> Self {
        use wz_runtime_coop::session_drive::LinkWaits;
        let waits = Self::default();
        waits.hold_links(links).expect("the heap has room");
        waits
    }

    /// The key the port answers `wait` by: a socket it holds, or the wake of the port whose wake
    /// is named `wake`; `None` for an entry the port cannot tell of.
    fn key_of(
        port: &posted::Port,
        wake: usize,
        wait: &wz_runtime_coop::session_drive::LinkWait,
    ) -> Option<usize> {
        use wz_runtime_coop::session_drive::WaitOn;
        match wait.on {
            WaitOn::Socket(socket) => port.held_key(socket),
            WaitOn::Wake(id) if id == wake => Some(completion::WAKE_KEY),
            WaitOn::Wake(_) | WaitOn::AppLink(_) | WaitOn::Event(_) => None,
        }
    }

    /// Keep a slot of the port for each of `links` handles, once `keep` kept what the host's timed
    /// waits sleep on (`wz_host_sync::keep_timed_waits`): the system's code where it made no port
    /// or kept nothing, which refuses the open.
    #[cfg(feature = "alloc")]
    fn holds(
        &self,
        links: usize,
        keep: fn() -> Result<(), u32>,
    ) -> Result<(), wz_runtime_coop::session_drive::LinksRefused> {
        use wz_runtime_coop::session_drive::LinksRefused;
        let port = self
            .port
            .as_ref()
            .map_err(|code| LinksRefused::NoWait { code: *code })?;
        keep().map_err(|code| LinksRefused::NoWait { code })?;
        port.keep_slots(links)
    }

    /// Wait on `on` for at most `timeout_us`: the port, once the wait ended. The sockets of `on`
    /// the port does not hold yet are associated first, each marked ready by its association so its
    /// first read since is made at once; an entry the port cannot tell of bounds the wait at a look.
    /// `None`, and no wait, where the system made no port: no session waits on such waits, as
    /// its open was refused (`LinkWaits::hold_links`).
    fn waited(
        &self,
        on: &[wz_runtime_coop::session_drive::LinkWait],
        timeout_us: u64,
    ) -> Option<&alloc::sync::Arc<posted::Port>> {
        use wz_runtime_coop::session_drive::{WaitOn, LOOK_US};
        let port = self.port.as_ref().ok()?;
        let wake = port.wake_id();
        let mut fresh = [0usize; FRESH_SOCKETS];
        let mut fresh_count = 0usize;
        let mut look = false;
        for wait in on {
            // Room is a completion the port is told of only where a send of the socket stands.
            look |= wait.room
                && !matches!(wait.on, WaitOn::Socket(socket) if port.tells_room(socket));
            match wait.on {
                WaitOn::Socket(socket) if port.holds(socket) => {}
                WaitOn::Socket(socket) => match fresh.get_mut(fresh_count) {
                    Some(place) => {
                        *place = socket;
                        fresh_count += 1;
                    }
                    None => look = true,
                },
                WaitOn::Wake(id) if id == wake => {}
                WaitOn::Wake(_) | WaitOn::AppLink(_) | WaitOn::Event(_) => look = true,
            }
        }
        for socket in fresh.iter().take(fresh_count) {
            look |= !port.hold(*socket);
        }
        let timeout_us = if look {
            timeout_us.min(LOOK_US)
        } else {
            timeout_us
        };
        // A socket waited on for its room alone is not ended by its input, which its read leaves
        // where it lies: its key stays ready until that read, and would end every wait at once.
        port.wait_for(timeout_us, |state| {
            on.iter().any(|wait| {
                Self::key_of(port, wake, wait).is_some_and(|key| {
                    (wait.input && port.ready(state, key)) || (wait.room && port.room(state, key))
                })
            })
        });
        Some(port)
    }
}

#[cfg(feature = "alloc")]
impl wz_runtime_coop::session_drive::LinkWaits for WindowsWaits {
    fn wait(&self, on: &[wz_runtime_coop::session_drive::LinkWait], timeout_us: u64) {
        use wz_runtime_coop::session_drive::WaitOn;
        if on.is_empty() {
            return;
        }
        let Some(port) = self.waited(on, timeout_us) else {
            return;
        };
        // The wake is taken by the wait that names it, as the step after it reads what it woke for.
        let wake = port.wake_id();
        if on.iter().any(|wait| matches!(wait.on, WaitOn::Wake(id) if id == wake)) {
            port.with_state(posted::Ready::take_wake);
        }
    }

    /// The entries whose key the port found ready, an entry that asks for room as well and has it
    /// (its send completed, or, where none stands, a look finds it), and every entry the port cannot
    /// tell of, whose wait was the bounded look; none else. A
    /// socket's key stays ready for the wait after, until its read finds its operation standing.
    fn wait_ready(
        &self,
        on: &mut [wz_runtime_coop::session_drive::LinkWait],
        timeout_us: u64,
    ) -> usize {
        use wz_runtime_coop::session_drive::WaitOn;
        if on.is_empty() {
            return 0;
        }
        let Some(port) = self.waited(on, timeout_us) else {
            return on.len();
        };
        let wake = port.wake_id();
        port.with_state(|state| {
            let mut took_wake = false;
            let found = crate::front_the_ready(on, on.len(), |_, wait| {
                let Some(key) = Self::key_of(port, wake, wait) else {
                    return true;
                };
                let ready = wait.input && port.ready(state, key);
                took_wake |= ready && key == completion::WAKE_KEY;
                ready
                    || (wait.room
                        && (port.room(state, key)
                            || matches!(wait.on, WaitOn::Socket(socket)
                                if !port.tells_room(socket) && poll_writable(socket, 0))))
            });
            if took_wake {
                state.take_wake();
            }
            found
        })
    }

    fn attach(&self, on: wz_runtime_coop::session_drive::WaitOn) {
        use wz_runtime_coop::session_drive::WaitOn;
        if let (Ok(port), WaitOn::Socket(socket)) = (&self.port, on) {
            port.hold(socket);
        }
    }

    // A slot of the port for each handle, the overlapped operation of its socket standing in it,
    // kept as the session opens (`posted::Port::keep_slots`). A session the system made no port
    // for is refused here, its open with it: none of its waits could end at its time.
    fn hold_links(&self, links: usize) -> Result<(), wz_runtime_coop::session_drive::LinksRefused> {
        self.holds(links, wz_host_sync::keep_timed_waits)
    }

    // Where a send of the socket stands, its completion on the port is the room; elsewhere the
    // stack's.
    fn wait_room(&self, on: wz_runtime_coop::session_drive::WaitOn, timeout_us: u64) -> bool {
        match on {
            wz_runtime_coop::session_drive::WaitOn::Socket(socket) => {
                wait_for_room(socket, timeout_us)
            }
            // Not a socket that takes bytes: the send that follows answers.
            wz_runtime_coop::session_drive::WaitOn::AppLink(_)
            | wz_runtime_coop::session_drive::WaitOn::Wake(_)
            | wz_runtime_coop::session_drive::WaitOn::Event(_) => true,
        }
    }

    // A packet posted to the session's port, whose waker holds the port: a clone of it may outlive
    // the session's waits.
    type Wake = wz_runtime_coop::session_drive::StackWake;

    fn wake(&self) -> Option<wz_runtime_coop::session_drive::StackWake> {
        let port = self.port.as_ref().ok()?;
        Some(wz_runtime_coop::session_drive::StackWake {
            on: wz_runtime_coop::session_drive::WaitOn::Wake(port.wake_id()),
            waker: core::task::Waker::from(alloc::sync::Arc::clone(port)),
        })
    }

    // A port of its own for each owner of the process's pool, where the system moves a socket
    // between ports (docs/size/win-budget/win-io-structure.md section 4.5). A session with no port of
    // its own associates no socket, so none of its links could be moved to one.
    #[cfg(feature = "owner-ports")]
    fn ready_set(
        &self,
    ) -> Option<alloc::boxed::Box<dyn wz_runtime_coop::session_drive::ReadySet>> {
        self.port.as_ref().ok()?;
        posted::OwnerSet::made().map(|set| {
            alloc::boxed::Box::new(set)
                as alloc::boxed::Box<dyn wz_runtime_coop::session_drive::ReadySet>
        })
    }

    // Told without taking a place of the owners' ports: a set asked for once every place is held
    // is not made, and its face stays with its seat. A build without `owner-ports` makes none, so
    // its read team leads and follows on the seat.
    #[cfg(feature = "alloc")]
    fn makes_ready_sets(&self) -> bool {
        #[cfg(feature = "owner-ports")]
        {
            self.port.is_ok() && completion::moves_sockets()
        }
        #[cfg(not(feature = "owner-ports"))]
        {
            false
        }
    }
}
}

#[cfg(test)]
mod tests {
    use super::*;
    use wz_session_core::entropy::EntropySource;
    use wz_session_core::epoch::EpochSource;

    /// A socket call's failure is written by its call and its code, the text the derived `Debug`
    /// writes of an error of one code, and by its call alone where it left none: every variant's
    /// call is the name `Debug` gives it. Turned red by a call named otherwise than its variant,
    /// a code dropped or one written of a variant that left none.
    #[test]
    fn a_failed_call_is_written_by_its_call_and_its_code() {
        use crate::group::{CallFailure, CallText};
        let every = [
            WindowsNetError::Startup(1),
            WindowsNetError::Socket(1),
            WindowsNetError::ResetReport(1),
            WindowsNetError::Bind(1),
            WindowsNetError::NonBlocking(1),
            WindowsNetError::ReuseAddr(1),
            WindowsNetError::Membership(1),
            WindowsNetError::InterfaceFamily,
            WindowsNetError::MulticastOption(1),
            WindowsNetError::Listen(1),
            WindowsNetError::SockName(1),
            WindowsNetError::Send(-1, 2),
            WindowsNetError::Recv(1),
            WindowsNetError::Connect(1),
            WindowsNetError::NoDelay(1),
            WindowsNetError::PeerName(1),
            WindowsNetError::Write(1),
            WindowsNetError::Buffer(1),
            WindowsNetError::KeepAlive(1),
        ];
        for failure in every {
            let debug = std::format!("{failure:?}");
            let text = std::format!("{}", CallText(failure));
            assert!(
                debug.starts_with(failure.call()),
                "{debug} named {}",
                failure.call()
            );
            let rest = &debug[failure.call().len()..];
            assert!(rest.is_empty() || rest.starts_with('('), "{debug}");
            match failure.code() {
                Some(code) => assert_eq!(text, std::format!("{}({code})", failure.call())),
                None => assert_eq!(text, failure.call()),
            }
        }
        assert_eq!(
            std::format!("{}", CallText(WindowsNetError::Bind(10048))),
            "Bind(10048)"
        );
        assert_eq!(
            std::format!("{}", CallText(WindowsNetError::Send(-1, 7))),
            "Send(7)"
        );
        assert_eq!(
            std::format!("{}", CallText(WindowsNetError::InterfaceFamily)),
            "InterfaceFamily"
        );
    }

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
        use wz_runtime_coop::session_drive::{LinkWait, LinkWaits, PostedRead, SessionWake, WaitOn};
        use wz_runtime_coop::stream_link::{StreamListen, StreamSocket};

        /// A port on the loopback the system picked, its port number and its entry, held by
        /// `waits` and with an `AcceptEx` standing: the wait on it is quiet until a connection
        /// comes.
        fn held_port(waits: &WindowsWaits) -> (stream::WindowsTcpListener, u16, LinkWait) {
            let listener =
                stream::WindowsTcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
                    .expect("a listener");
            let port = listener.local().port();
            let on = LinkWait::input(listener.input_wait().expect("a port names its socket"));
            waits.attach(on.on);
            assert_eq!(
                waits.wait_ready(&mut [on], 0),
                1,
                "CONTROL: the association marks the port for its first accept"
            );
            assert!(
                listener.accepted().expect("a sound listener").is_none(),
                "CONTROL: no connection came"
            );
            (listener, port, on)
        }

        /// The connection `listener`, held by `waits`, has waiting, asked until it comes. The
        /// `AcceptEx` standing reads as complete only once a dequeue took its packet, so each turn
        /// waits on the port.
        fn taken(
            waits: &WindowsWaits,
            listener: &stream::WindowsTcpListener,
        ) -> stream::WindowsTcpSocket {
            let on = LinkWait::input(listener.input_wait().expect("a port names its socket"));
            for _ in 0..400 {
                if let Some(face) = listener.accepted().expect("a sound listener") {
                    return face;
                }
                waits.wait_ready(&mut [on], 5_000);
            }
            panic!("no connection came");
        }

        /// A face taken off `listener`, held by `waits` and read once in the call, so a receive of
        /// no bytes stands for it: the wait on it is quiet until something comes.
        fn quiet_face(
            waits: &WindowsWaits,
            listener: &stream::WindowsTcpListener,
            port: u16,
        ) -> (stream::WindowsTcpSocket, std::net::TcpStream, LinkWait) {
            let far = std::net::TcpStream::connect(("127.0.0.1", port)).expect("a connection");
            let mut face = taken(waits, listener);
            let on = LinkWait::input(face.input_wait().expect("a stream names its socket"));
            waits.attach(on.on);
            assert_eq!(
                waits.wait_ready(&mut [on], 0),
                1,
                "CONTROL: the association marks the face for its first read"
            );
            let mut buf = [0u8; 16];
            assert_eq!(face.try_read(&mut buf), Ok(None), "CONTROL: nothing was sent");
            (face, far, on)
        }

        /// A wait over a face, its port and the session's wake names two sockets and the port's
        /// wake, and sleeps its time in one dequeue asked for all of it while nothing completes.
        /// The system's timer may end that dequeue before the time has passed on the performance
        /// counter, by part of a tick, and the wait then dequeues once more for what is left: the
        /// second is counted as that and nothing else. Turned red by a wait that names an event
        /// object (`WaitOn::Event`), or one that wakes to look before its time (a dequeue bounded
        /// below the wait's, which the first is then asked for).
        #[test]
        fn a_quiet_wait_over_a_face_its_port_and_the_wake_is_one_dequeue() {
            let waits = WindowsWaits::holding(8);
            let (listener, port, port_on) = held_port(&waits);
            let (_face, _far, face_on) = quiet_face(&waits, &listener, port);
            let wake = waits.wake().expect("the system makes a port");
            let mut set = [face_on, port_on, LinkWait::input(wake.on())];
            assert!(set
                .iter()
                .all(|wait| matches!(wait.on, WaitOn::Socket(_) | WaitOn::Wake(_))));
            let before = completion::dequeues();
            let started = Instant::now();
            assert_eq!(waits.wait_ready(&mut set, 50_000), 0, "nothing completed");
            assert!(
                started.elapsed() >= Duration::from_millis(40),
                "the wait slept its time"
            );
            let asked = completion::asked_since(before);
            assert_eq!(
                asked.first(),
                Some(&50),
                "one dequeue asked for the wait's whole time: {asked:?}"
            );
            // The longest tick a host's timer runs at is 15.625 ms.
            assert!(
                asked.len() <= 2 && asked.iter().skip(1).all(|&left| left <= 16),
                "and at most one more, for the part of a tick the first ended early by: {asked:?}"
            );
        }

        /// A wake from another thread ends a wait over a quiet face and its port at once, is the
        /// one entry answered, and is taken by that wait. CONTROL: the wait has slept 100 ms before
        /// the wake. Turned red by a wake that posts no packet to the port (the wait runs to its
        /// 10 s bound), or one the wait leaves ready (the wait after it answers at once).
        #[test]
        fn a_wake_from_another_thread_ends_the_wait_at_once_and_is_taken() {
            let waits = WindowsWaits::holding(8);
            let (listener, port, port_on) = held_port(&waits);
            let (_face, _far, face_on) = quiet_face(&waits, &listener, port);
            let wake = waits.wake().expect("the system makes a port");
            let wake_on = LinkWait::input(wake.on());
            let mut set = [face_on, port_on, wake_on];
            // SAFETY: the thread that takes the waker is joined before the wake is dropped.
            let waker = unsafe { wake.waker() };
            let waking = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(100));
                waker.wake();
            });
            let started = Instant::now();
            let found = waits.wait_ready(&mut set, 10_000_000);
            let waited = started.elapsed();
            waking.join().expect("the waking thread");
            assert!(waited >= Duration::from_millis(80), "CONTROL: {waited:?}");
            assert!(waited < Duration::from_secs(2), "the wake ended it: {waited:?}");
            assert_eq!(found, 1);
            assert_eq!(set.first(), Some(&wake_on));
            assert_eq!(waits.wait_ready(&mut set, 50_000), 0, "the wake was taken");
        }

        /// A connection ends a wait on its port at once through the `AcceptEx` standing, is taken
        /// by the accept that follows, and leaves the port quiet with the next one standing.
        /// CONTROL: the wait has slept 100 ms before it came. Turned red by a listener that keeps
        /// no `AcceptEx` standing (the wait runs to its bound), or an accept that leaves the
        /// connection's socket without the listener's context (its peer is not read).
        #[test]
        fn a_connection_ends_the_wait_on_its_port_at_once_and_is_taken() {
            let waits = WindowsWaits::holding(8);
            let (listener, port, port_on) = held_port(&waits);
            let dialing = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(100));
                std::net::TcpStream::connect(("127.0.0.1", port)).expect("a connection")
            });
            let started = Instant::now();
            let found = waits.wait_ready(&mut [port_on], 10_000_000);
            let waited = started.elapsed();
            let far = dialing.join().expect("the dialing thread");
            assert!(waited >= Duration::from_millis(80), "CONTROL: {waited:?}");
            assert!(waited < Duration::from_secs(2), "the connection ended it: {waited:?}");
            assert_eq!(found, 1);
            let face = listener
                .accepted()
                .expect("a sound listener")
                .expect("the connection is taken at once");
            assert_eq!(
                face.ends().ip().expect("a stream over IP").1,
                far.local_addr().expect("the dialer's end"),
                "the taken socket knows its peer"
            );
            assert_eq!(waits.wait_ready(&mut [port_on], 50_000), 0, "the port is quiet again");
        }

        /// Bytes left after a read in the call that took part of them keep the face ready, and a
        /// read that takes the last of them leaves it quiet: readiness is level, as a poll's was.
        /// Turned red by a read that arms no receive after it (quiet never ends), or one that does
        /// not mark the face when its receive completes in the call (the bytes left are not told).
        #[test]
        fn bytes_left_after_a_partial_read_keep_the_face_ready() {
            let waits = WindowsWaits::holding(8);
            let (listener, port, _port_on) = held_port(&waits);
            let (mut face, mut far, face_on) = quiet_face(&waits, &listener, port);
            far.write_all(b"0123456789").expect("a write");
            assert_eq!(waits.wait_ready(&mut [face_on], 5_000_000), 1);
            let mut part = [0u8; 4];
            assert_eq!(face.try_read(&mut part), Ok(Some(4)));
            assert_eq!(waits.wait_ready(&mut [face_on], 0), 1, "six bytes are left");
            let mut rest = [0u8; 16];
            assert_eq!(face.try_read(&mut rest), Ok(Some(6)));
            assert_eq!(waits.wait_ready(&mut [face_on], 50_000), 0, "nothing is left");
        }

        /// An end that comes after the bytes were read ends a quiet wait, and stays told after the
        /// read that says so, as a poll answers readable at an end. CONTROL: the face is quiet
        /// before the end. Turned red by a read of the end that leaves no receive standing and
        /// marks nothing (the wait after it runs out).
        #[test]
        fn an_end_after_the_bytes_were_read_is_told_and_stays_told() {
            let waits = WindowsWaits::holding(8);
            let (listener, port, _port_on) = held_port(&waits);
            let (mut face, mut far, face_on) = quiet_face(&waits, &listener, port);
            far.write_all(b"bytes").expect("a write");
            assert_eq!(waits.wait_ready(&mut [face_on], 5_000_000), 1);
            let mut buf = [0u8; 16];
            assert_eq!(face.try_read(&mut buf), Ok(Some(5)));
            assert_eq!(waits.wait_ready(&mut [face_on], 50_000), 0, "CONTROL: quiet");
            drop(far);
            assert_eq!(waits.wait_ready(&mut [face_on], 5_000_000), 1, "the end is told");
            assert_eq!(face.try_read(&mut buf), Ok(Some(0)));
            assert_eq!(
                waits.wait_ready(&mut [face_on], 0),
                1,
                "the end stays told after its read"
            );
            assert_eq!(face.try_read(&mut buf), Ok(Some(0)));
        }

        /// A receive posted into the link's buffer stands until bytes come, ends the wait when
        /// they do, and hands them over in that buffer. CONTROL: the read posts and finds nothing.
        /// Turned red by a stream that reads in the call where a session holds it
        /// (`COMPLETES_INTO_BUFFER` false, or a read that posts nothing), or a completion whose
        /// key the wait does not answer.
        #[test]
        fn a_posted_read_completes_into_the_links_buffer_and_ends_the_wait() {
            const { assert!(stream::WindowsTcpSocket::COMPLETES_INTO_BUFFER) };
            let waits = WindowsWaits::holding(8);
            let (listener, port, _port_on) = held_port(&waits);
            let mut far = std::net::TcpStream::connect(("127.0.0.1", port)).expect("a connection");
            let face = taken(&waits, &listener);
            let face_on = LinkWait::input(face.input_wait().expect("a stream names its socket"));
            waits.attach(face_on.on);
            assert_eq!(waits.wait_ready(&mut [face_on], 0), 1, "CONTROL: the association");
            let mut buf = [0u8; 64];
            // SAFETY: the same buffer is handed again, untouched, and outlives the face.
            assert_eq!(unsafe { face.read_posted_by(
                wz_runtime_coop::read_right::ReadRight::of_one_socket(), &mut buf) }, Ok(None), "CONTROL");
            assert_eq!(face.posted_read(), PostedRead::Pending);
            far.write_all(b"posted").expect("a write");
            assert_eq!(waits.wait_ready(&mut [face_on], 5_000_000), 1);
            assert_eq!(face.posted_read(), PostedRead::Done);
            // SAFETY: as above.
            assert_eq!(unsafe { face.read_posted_by(
                wz_runtime_coop::read_right::ReadRight::of_one_socket(), &mut buf) }, Ok(Some(6)));
            assert_eq!(buf.get(..6), Some(&b"posted"[..]));
            drop(face);
        }

        /// A wait over more faces than one wait of event objects could name (64) is still one
        /// dequeue, and answers the one face that has input among them. Turned red by a wait set
        /// bounded at 64 sockets, past which the face is only looked at (the wait answers every
        /// entry) or never named (the wait runs out).
        #[test]
        fn a_wait_over_more_than_sixty_four_faces_answers_the_one_with_input() {
            let waits = WindowsWaits::holding(81);
            let (listener, port, port_on) = held_port(&waits);
            let mut faces = std::vec::Vec::new();
            let mut set = std::vec![port_on];
            for _ in 0..80 {
                let (face, far, on) = quiet_face(&waits, &listener, port);
                faces.push((face, far));
                set.push(on);
            }
            // Each association's mark was taken as its face was made: the set is quiet.
            assert_eq!(waits.wait_ready(&mut set, 0), 0, "CONTROL: quiet");
            let last = *set.last().expect("a face");
            let (_, far) = faces.last_mut().expect("a face");
            far.write_all(b"x").expect("a write");
            let before = completion::dequeues();
            let started = Instant::now();
            assert_eq!(waits.wait_ready(&mut set, 5_000_000), 1);
            assert!(started.elapsed() < Duration::from_secs(2));
            assert!(completion::dequeues() - before <= 2, "not a look per face");
            assert_eq!(set.first(), Some(&last));
        }

        /// A second thread's wait on the session's port is answered by what the dequeuing thread
        /// took for it: each of two threads waiting on its own face ends when its face's input
        /// comes. CONTROL: both waited 100 ms first. Turned red by a dequeue that keeps another
        /// thread's completion to itself (that thread runs to its 10 s bound).
        #[test]
        fn a_second_threads_wait_is_answered_by_what_the_first_took() {
            let waits = WindowsWaits::holding(8);
            let (listener, port, _port_on) = held_port(&waits);
            let (_one, mut far_one, one_on) = quiet_face(&waits, &listener, port);
            let (_two, mut far_two, two_on) = quiet_face(&waits, &listener, port);
            let other = waits.clone();
            let waiting = std::thread::spawn(move || {
                let started = Instant::now();
                let found = other.wait_ready(&mut [two_on], 10_000_000);
                (found, started.elapsed())
            });
            let writing = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(100));
                far_two.write_all(b"2").expect("a write");
                std::thread::sleep(Duration::from_millis(50));
                far_one.write_all(b"1").expect("a write");
                (far_one, far_two)
            });
            let started = Instant::now();
            let found = waits.wait_ready(&mut [one_on], 10_000_000);
            let waited = started.elapsed();
            let (other_found, other_waited) = waiting.join().expect("the waiting thread");
            let _fars = writing.join().expect("the writing thread");
            assert!(waited >= Duration::from_millis(80), "CONTROL: {waited:?}");
            assert!(other_waited >= Duration::from_millis(80), "CONTROL: {other_waited:?}");
            assert!(waited < Duration::from_secs(2), "{waited:?}");
            assert!(other_waited < Duration::from_secs(2), "{other_waited:?}");
            assert_eq!((found, other_found), (1, 1));
        }

        /// A socket no session's waits can hold (none of this module's) is looked at: the wait ends
        /// within the look and answers it, as the step after reads every link. Turned red by an
        /// entry the port cannot tell of that leaves the wait to its whole bound.
        #[test]
        fn a_socket_the_port_cannot_hold_is_looked_at() {
            let waits = WindowsWaits::holding(8);
            let mut set = [LinkWait::input(WaitOn::Socket(0x7fff_fff0))];
            let started = Instant::now();
            assert_eq!(waits.wait_ready(&mut set, 5_000_000), 1);
            assert!(started.elapsed() < Duration::from_secs(1));
        }

        /// The stack tells it makes readiness sets exactly where it makes one: with `owner-ports`
        /// on a system that moves a socket between ports, none in a build without it, whose read
        /// team then leads and follows on the seat. A session with no port of its own makes none.
        /// Turned red by a stack that tells of sets it never makes, which leaves every face of a
        /// read team with its seat.
        #[test]
        fn the_stack_makes_sets_where_it_tells_it_does() {
            let waits = WindowsWaits::holding(8);
            assert!(waits.port.is_ok(), "CONTROL: the system made a port");
            #[cfg(feature = "owner-ports")]
            let makes = completion::moves_sockets();
            #[cfg(not(feature = "owner-ports"))]
            let makes = false;
            assert_eq!(waits.makes_ready_sets(), makes);
            assert_eq!(waits.ready_set().is_some(), makes);
            let portless = WindowsWaits { port: Err(1) };
            assert!(!portless.makes_ready_sets());
            assert!(portless.ready_set().is_none());
        }

        /// Waits the system made no port for refuse the open they are kept at, with the system's
        /// code, where they would wait every time at a look of a tick. CONTROL: waits with a port
        /// keep their slots. Turned red by `hold_links` answering `Ok` for no port.
        #[test]
        fn waits_with_no_port_refuse_the_open() {
            use wz_runtime_coop::session_drive::LinksRefused;
            assert_eq!(WindowsWaits::default().hold_links(8), Ok(()), "CONTROL");
            let portless = WindowsWaits { port: Err(1450) };
            assert_eq!(
                portless.hold_links(8),
                Err(LinksRefused::NoWait { code: 1450 })
            );
        }

        /// The refusal of a quota the system ran out of.
        fn kept_none() -> Result<(), u32> {
            Err(1450)
        }

        /// Waits whose timed waits the system keeps nothing for (no event or timer for the host's
        /// waiters, `wz_host_sync::keep_timed_waits`) refuse the open they are kept at, with the
        /// system's code, where a timed wait would otherwise find none later. Turned red by an open
        /// that keeps its slots without asking.
        #[test]
        fn waits_whose_timed_waits_are_kept_nothing_refuse_the_open() {
            use wz_runtime_coop::session_drive::LinksRefused;
            let waits = WindowsWaits::default();
            assert_eq!(
                waits.holds(8, kept_none),
                Err(LinksRefused::NoWait { code: 1450 })
            );
        }

        /// A quiet wait shorter than a tick of the system's timer ends at its time, not at the
        /// tick: the middle of nine waits of 300 us and of 2 ms each ends within 3 ms past what
        /// was asked, and none before it. CONTROL: a wait of 50 ms sleeps its time. Turned red by
        /// a dequeue bounded by the system's wait alone (`CompletionPort::dequeue_until` arming
        /// no timer), whose waits end at a tick, 15.625 ms on a host whose processes ask for no
        /// finer one.
        #[test]
        fn a_quiet_wait_under_a_tick_ends_at_its_time() {
            let waits = WindowsWaits::holding(8);
            let (listener, port, _port_on) = held_port(&waits);
            let (_face, _far, face_on) = quiet_face(&waits, &listener, port);
            let started = Instant::now();
            assert_eq!(waits.wait_ready(&mut [face_on], 50_000), 0);
            assert!(started.elapsed() >= Duration::from_millis(49), "CONTROL");
            for asked_us in [300u64, 2_000] {
                let mut waited = [Duration::ZERO; 9];
                for one in &mut waited {
                    let started = Instant::now();
                    assert_eq!(waits.wait_ready(&mut [face_on], asked_us), 0, "nothing came");
                    *one = started.elapsed();
                }
                waited.sort_unstable();
                let asked = Duration::from_micros(asked_us);
                let middle = waited.get(waited.len() / 2).copied().unwrap_or_default();
                std::println!("a wait of {asked_us} us: {waited:?}");
                assert!(
                    waited.first().is_some_and(|&shortest| shortest >= asked),
                    "{asked_us} us ended before its time: {waited:?}"
                );
                assert!(
                    middle < asked + Duration::from_millis(3),
                    "{asked_us} us ended at a tick: {waited:?}"
                );
            }
        }
    }

    #[test]
    fn winsock_starts_once_and_a_second_start_is_no_change() {
        startup().expect("Winsock starts");
        startup().expect("a second start is the first one's");
        assert!(STARTED.load(Ordering::Acquire));
    }
}
