// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! `zephyr-sys` — hand-written FFI to the Zephyr kernel symbols the wz Zephyr
//! cooperative single-task profile calls.
//!
//! UNLIKE `freertos-sys`, which vendors + cross-compiles the FreeRTOS kernel
//! in a `build.rs` (the FreeRTOS deploy is cargo-driven, so cargo must produce
//! the kernel), the **Zephyr build system compiles the kernel** and links the
//! wz Rust static lib into the final image (the Z2 `deploy/` west/cmake build).
//! So this crate is PURE `extern "C"` declarations: no `build.rs`, no vendored
//! source, and crucially NO bindgen — the `__UINTxx_C` bindgen friction that
//! the zephyr-lang-rust path hits simply does not exist here. The symbols are
//! undefined in the rlib and resolve at the Zephyr image link.
//!
//! The declarations target REAL exported Zephyr symbols, never the inline /
//! syscall wrappers (verified by `arm-zephyr-eabi-nm libkernel.a | grep ' T '`):
//! - `sys_clock_tick_get` is the raw tick source. (`k_uptime_get` is a
//!   `static inline`; `k_uptime_ticks` is a `__syscall` whose real symbol is
//!   `z_impl_k_uptime_ticks` — neither is a stable hand-FFI target.)
//! - `k_malloc` / `k_free` are real extern fns. `k_malloc` is only compiled in
//!   when the deploy sets `CONFIG_HEAP_MEM_POOL_SIZE > 0` (the kernel heap).
//! - [`socket`] holds the network ones (R2916).
#![no_std]

#[cfg(test)]
use wz_test_panics as _;

/// Zephyr's BSD sockets, through its POSIX layer — the route zenoh-pico's
/// Zephyr port takes (`vendor/zenoh-pico/src/system/zephyr/network.c`).
///
/// The same rule as the kernel symbols above: these are REAL functions, not
/// the `zsock_*` names, which are `__syscall` wrappers whose link symbol
/// depends on `CONFIG_USERSPACE`. `socket` / `bind` / `getsockname` / `sendto`
/// / `recvfrom` / `setsockopt` are defined in
/// `subsys/portability/posix/options/net.c` (`CONFIG_POSIX_NETWORKING`); `poll` /
/// `close` in `device_io.c` (`CONFIG_POSIX_DEVICE_IO`). The group-membership
/// options below need the stack's IGMP (`CONFIG_NET_IPV4_IGMP`): a firmware that
/// joins a group turns it on, and a join without it fails at run time rather than
/// at link time.
///
/// ⚠ The CONSTANTS are Zephyr's, not Linux's: `AF_INET` is 1 there
/// (`NET_PF_INET`), and a value copied from a host `libc` would open the
/// wrong family.
pub mod socket {
    use core::ffi::{c_int, c_short, c_void};

    /// `NET_AF_INET` (`include/zephyr/net/net_ip.h`).
    pub const AF_INET: c_int = 1;
    /// `NET_AF_INET6` (`include/zephyr/net/net_ip.h`, `NET_PF_INET6`). A socket of it opens only
    /// on an image built with `CONFIG_NET_IPV6`; without it `socket` fails.
    pub const AF_INET6: c_int = 2;
    /// `NET_SOCK_STREAM`, the first value of `enum net_sock_type`.
    pub const SOCK_STREAM: c_int = 1;
    /// `NET_SOCK_DGRAM` — the second value of `enum net_sock_type`, which
    /// starts at `NET_SOCK_STREAM = 1`.
    pub const SOCK_DGRAM: c_int = 2;
    /// `NET_IPPROTO_TCP`.
    pub const IPPROTO_TCP: c_int = 6;
    /// `NET_IPPROTO_UDP`.
    pub const IPPROTO_UDP: c_int = 17;
    /// `ZSOCK_MSG_DONTWAIT` (`include/zephyr/net/socket.h`): a read that
    /// returns at once when nothing is queued, a send that takes only what the
    /// stack has room for.
    pub const MSG_DONTWAIT: c_int = 0x40;
    /// `ZSOCK_MSG_TRUNC` (`include/zephyr/net/socket.h`): a datagram socket's read answers the
    /// datagram's whole length, even where the buffer held only the head of it.
    pub const MSG_TRUNC: c_int = 0x20;
    /// `ZSOCK_SHUT_WR`: end a connection's sending direction.
    pub const SHUT_WR: c_int = 1;
    /// `ZSOCK_SHUT_RDWR`: end a connection in both directions.
    pub const SHUT_RDWR: c_int = 2;
    /// `ZSOCK_SOL_SOCKET`, the `level` of the socket-wide options below
    /// (`include/zephyr/net/socket.h`).
    pub const SOL_SOCKET: c_int = 1;
    /// `ZSOCK_SO_REUSEADDR`, at level [`SOL_SOCKET`]: bind an address a closed
    /// connection of an earlier listener still holds. The image needs
    /// `CONFIG_NET_CONTEXT_REUSEADDR`, which `NET_TCP` turns on by default.
    pub const SO_REUSEADDR: c_int = 2;
    /// `ZSOCK_SO_KEEPALIVE`, at level [`SOL_SOCKET`]: probe a connection while it idles. The
    /// image takes it only with `CONFIG_NET_TCP_KEEPALIVE`.
    pub const SO_KEEPALIVE: c_int = 9;
    /// `ZSOCK_SO_ERROR`, at level [`SOL_SOCKET`]: read (and clear) the error a socket's last
    /// call left under way ended with, the end of a connect begun without waiting.
    pub const SO_ERROR: c_int = 4;
    /// `ZSOCK_TCP_NODELAY`, at level [`IPPROTO_TCP`]: send a segment without
    /// waiting to join it with the next write.
    pub const TCP_NODELAY: c_int = 1;
    /// `ZSOCK_POLLIN` (`include/zephyr/net/socket.h`).
    pub const POLLIN: c_short = 1;
    /// `ZSOCK_POLLOUT` (`include/zephyr/net/socket.h`, beside `ZSOCK_POLLIN`): the socket
    /// takes bytes now.
    pub const POLLOUT: c_short = 4;
    /// `NET_IPPROTO_IP`, the `level` of the IPv4 socket options below
    /// (`include/zephyr/net/net_ip.h`).
    pub const IPPROTO_IP: c_int = 0;
    /// `ZSOCK_IP_ADD_MEMBERSHIP` (`include/zephyr/net/socket.h`): join an IPv4
    /// multicast group. Its payload is an [`IpMreqn`].
    pub const IP_ADD_MEMBERSHIP: c_int = 35;
    /// `ZSOCK_IP_DROP_MEMBERSHIP` (`include/zephyr/net/socket.h`): leave one.
    pub const IP_DROP_MEMBERSHIP: c_int = 36;
    /// `ZSOCK_IP_MULTICAST_TTL`, at level [`IPPROTO_IP`]: the hop limit of the IPv4 multicast
    /// datagrams a socket sends, an `int` the stack keeps as one byte.
    pub const IP_MULTICAST_TTL: c_int = 33;
    /// `NET_IPPROTO_IPV6` (`include/zephyr/net/net_ip.h`), the `level` of the IPv6 socket options
    /// below. They are taken only on an image built with `CONFIG_NET_IPV6`.
    pub const IPPROTO_IPV6: c_int = 41;
    /// `ZSOCK_IPV6_MULTICAST_IF`, at level [`IPPROTO_IPV6`]: the index (an `int`, 1 to 255, or 0
    /// for the stack's choice) of the interface a socket sends its IPv6 multicast datagrams out of.
    pub const IPV6_MULTICAST_IF: c_int = 17;
    /// `ZSOCK_IPV6_MULTICAST_HOPS`, at level [`IPPROTO_IPV6`]: the hop limit of the IPv6 multicast
    /// datagrams a socket sends, an `int`.
    pub const IPV6_MULTICAST_HOPS: c_int = 18;
    /// `ZSOCK_IPV6_ADD_MEMBERSHIP` (`ZSOCK_IPV6_JOIN_GROUP`), at level [`IPPROTO_IPV6`]: join an
    /// IPv6 multicast group with MLD. Its payload is an [`Ipv6Mreq`].
    pub const IPV6_ADD_MEMBERSHIP: c_int = 20;
    /// `ZSOCK_IPV6_DROP_MEMBERSHIP` (`ZSOCK_IPV6_LEAVE_GROUP`): leave one.
    pub const IPV6_DROP_MEMBERSHIP: c_int = 21;

    /// `struct net_ipv6_mreq` (`include/zephyr/net/net_ip.h`): the group's sixteen bytes and the
    /// index of the interface, 0 for the socket's own or the default one. 20 bytes, 4-aligned (the
    /// address is a union with a `uint32_t[4]` member).
    ///
    /// ⚠ The handler of both membership options refuses any `optlen` but this struct's size
    /// (`subsys/net/lib/sockets/sockets_inet.c`, `ipv6_multicast_group`), and an unspecified
    /// group. The membership, as the IPv4 one, belongs to the interface (`net_ipv6_mld_join`).
    #[repr(C, align(4))]
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Ipv6Mreq {
        /// The group.
        pub ipv6mr_multiaddr: [u8; 16],
        /// The interface index, 0 for the socket's own or the default one.
        pub ipv6mr_ifindex: c_int,
    }

    const _: () = assert!(core::mem::size_of::<Ipv6Mreq>() == 20);

    /// `struct net_ip_mreqn` (`include/zephyr/net/net_ip.h`): the group, the
    /// local interface's address, and the interface index. 12 bytes.
    ///
    /// ⚠ The handler of both membership options refuses any `optlen` but this
    /// struct's own size (`subsys/net/lib/sockets/sockets_inet.c`,
    /// `ipv4_multicast_group`), so the shorter `struct net_ip_mreq` a Linux
    /// caller passes is an `EINVAL` here. A zero `imr_multiaddr` is refused too.
    /// With `imr_ifindex` 0 the interface is the one holding `imr_address`; and
    /// the membership belongs to that INTERFACE (`net_ipv4_igmp_join`), not to
    /// the socket, so closing the socket does not leave the group.
    #[repr(C)]
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct IpMreqn {
        /// The group, network order.
        pub imr_multiaddr: u32,
        /// An address of the local interface, network order.
        pub imr_address: u32,
        /// The interface index, 0 to name it by `imr_address` instead.
        pub imr_ifindex: c_int,
    }

    /// `struct net_sockaddr`: the family every socket address starts with, which is what the
    /// calls below take a pointer to. A caller passes a [`SockaddrIn`], a [`SockaddrIn6`] or a
    /// [`SockaddrStorage`] cast to it, with that one's length.
    #[repr(C)]
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Sockaddr {
        pub sa_family: u16,
    }

    /// `struct net_sockaddr_in`: family, port (network order), IPv4 address
    /// (network order). 8 bytes, 4-aligned (the address is a `uint32_t`).
    #[repr(C)]
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct SockaddrIn {
        pub sin_family: u16,
        pub sin_port: u16,
        pub sin_addr: u32,
    }

    /// `struct net_sockaddr_in6` (`include/zephyr/net/net_ip.h`): family, port (network order),
    /// the 16 address bytes, and the scope as ONE byte (`uint8_t sin6_scope_id`; Zephyr has no
    /// `sin6_flowinfo`). 24 bytes, 4-aligned: `struct net_in6_addr` is a union with a
    /// `uint32_t[4]` member, so the struct is padded to a multiple of four, and the stack refuses
    /// an `addrlen` below this size for an IPv6 socket.
    #[repr(C, align(4))]
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct SockaddrIn6 {
        pub sin6_family: u16,
        pub sin6_port: u16,
        pub sin6_addr: [u8; 16],
        pub sin6_scope_id: u8,
    }

    /// `struct net_sockaddr_storage` on an image with IPv6 (`NET_SOCKADDR_MAX_SIZE` is then
    /// `sizeof(struct net_sockaddr_in6)`): room for an address of either family, for a call that
    /// writes one (`recvfrom`, `getsockname`, `getpeername`, `accept`). The family is its first
    /// field, as in every socket address.
    #[repr(C, align(4))]
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct SockaddrStorage {
        pub ss_family: u16,
        pub data: [u8; 22],
    }

    const _: () = assert!(core::mem::size_of::<SockaddrIn>() == 8);
    const _: () = assert!(core::mem::size_of::<SockaddrIn6>() == 24);
    const _: () = assert!(core::mem::size_of::<SockaddrStorage>() == 24);

    /// `struct zsock_pollfd`.
    #[repr(C)]
    #[derive(Clone, Copy, Debug, Default)]
    pub struct PollFd {
        pub fd: c_int,
        pub events: c_short,
        pub revents: c_short,
    }

    /// `socklen_t` (`uint32_t`, `include/zephyr/posix/sys/socket.h`).
    pub type SockLen = u32;

    extern "C" {
        pub fn socket(family: c_int, kind: c_int, proto: c_int) -> c_int;
        pub fn bind(sock: c_int, addr: *const Sockaddr, addrlen: SockLen) -> c_int;
        /// The address a socket is bound to. For a bind on port 0 this is where
        /// the stack's choice of port is read back (`options/net.c`, like the
        /// rest of the group).
        pub fn getsockname(sock: c_int, addr: *mut Sockaddr, addrlen: *mut SockLen) -> c_int;
        pub fn sendto(
            sock: c_int,
            buf: *const c_void,
            len: usize,
            flags: c_int,
            dest: *const Sockaddr,
            addrlen: SockLen,
        ) -> isize;
        pub fn recvfrom(
            sock: c_int,
            buf: *mut c_void,
            max_len: usize,
            flags: c_int,
            src: *mut Sockaddr,
            addrlen: *mut SockLen,
        ) -> isize;
        /// Set a socket option; defined in `subsys/portability/posix/options/net.c`
        /// beside the rest of the group. Here it carries [`IpMreqn`] at level
        /// [`IPPROTO_IP`] to join or leave a multicast group.
        pub fn setsockopt(
            sock: c_int,
            level: c_int,
            optname: c_int,
            optval: *const c_void,
            optlen: SockLen,
        ) -> c_int;
        /// Read a socket option, the other half of [`setsockopt`], defined beside it.
        pub fn getsockopt(
            sock: c_int,
            level: c_int,
            optname: c_int,
            optval: *mut c_void,
            optlen: *mut SockLen,
        ) -> c_int;
        pub fn poll(fds: *mut PollFd, nfds: c_int, timeout_ms: c_int) -> c_int;
        pub fn close(fd: c_int) -> c_int;
        /// The stream calls (`options/net.c`, beside the rest of the group):
        /// connect a `SOCK_STREAM` socket, write to and read from it, name its
        /// peer, and end it. A stream needs `CONFIG_NET_TCP`.
        pub fn connect(sock: c_int, addr: *const Sockaddr, addrlen: SockLen) -> c_int;
        pub fn send(sock: c_int, buf: *const c_void, len: usize, flags: c_int) -> isize;
        pub fn recv(sock: c_int, buf: *mut c_void, max_len: usize, flags: c_int) -> isize;
        pub fn getpeername(sock: c_int, addr: *mut Sockaddr, addrlen: *mut SockLen) -> c_int;
        pub fn shutdown(sock: c_int, how: c_int) -> c_int;
        /// The accepting half of the stream calls: mark a bound `SOCK_STREAM` socket as one that
        /// takes connections (`backlog` of them queued), and take the next connection off it,
        /// which is a new descriptor and names its peer in `addr`. A listener needs
        /// `CONFIG_NET_TCP`, as a connect does.
        pub fn listen(sock: c_int, backlog: c_int) -> c_int;
        pub fn accept(sock: c_int, addr: *mut Sockaddr, addrlen: *mut SockLen) -> c_int;
    }
}

/// The `errno` numbers of an image's C library, as the board reads a call's `errno` back
/// (`wz_net_errno`). Zephyr's minimal libc (`lib/libc/minimal/include/errno.h`) and picolibc
/// (`newlib/libc/include/sys/errno.h`) give each the same number, and the board's hooks file
/// holds the image's own C library to them when it is built (`wz_board_hooks.c`).
///
/// They are not a host's: `EMSGSIZE` is 90 on Linux and 122 here.
pub mod errno {
    use core::ffi::c_int;

    /// `EBADF`: the descriptor names nothing open.
    pub const EBADF: c_int = 9;
    /// `EAGAIN`, which `EWOULDBLOCK` is too: no buffer for the call now.
    pub const EAGAIN: c_int = 11;
    /// `ENODEV`: the device is no longer there.
    pub const ENODEV: c_int = 19;
    /// `EPIPE`: the socket was shut down for its sends.
    pub const EPIPE: c_int = 32;
    /// `ECONNRESET`: the peer reset the connection.
    pub const ECONNRESET: c_int = 104;
    /// `ENOBUFS`: no buffer space available.
    pub const ENOBUFS: c_int = 105;
    /// `ENOTSOCK`: the descriptor names no socket.
    pub const ENOTSOCK: c_int = 108;
    /// `ECONNREFUSED`: the far end refused the connection.
    pub const ECONNREFUSED: c_int = 111;
    /// `ECONNABORTED`: the connection was aborted.
    pub const ECONNABORTED: c_int = 113;
    /// `ENETUNREACH`: no route to the network.
    pub const ENETUNREACH: c_int = 114;
    /// `ENETDOWN`: the interface is down.
    pub const ENETDOWN: c_int = 115;
    /// `ETIMEDOUT`: the connection timed out.
    pub const ETIMEDOUT: c_int = 116;
    /// `EHOSTDOWN`: the host is down.
    pub const EHOSTDOWN: c_int = 117;
    /// `EHOSTUNREACH`: no route to the host.
    pub const EHOSTUNREACH: c_int = 118;
    /// `EMSGSIZE`: a message longer than the socket sends in one.
    pub const EMSGSIZE: c_int = 122;
    /// `EINPROGRESS`: a connect on a socket that does not wait was begun and goes on.
    pub const EINPROGRESS: c_int = 119;
    /// `ENETRESET`: the network dropped the connection.
    pub const ENETRESET: c_int = 126;
}

use core::ffi::c_void;

extern "C" {
    /// Absolute kernel tick count since boot (monotonic, non-decreasing).
    /// Convert to time with the deploy's `CONFIG_SYS_CLOCK_TICKS_PER_SEC`
    /// (the reference deploy pins 100).
    pub fn sys_clock_tick_get() -> i64;

    /// Allocate `size` bytes from the Zephyr kernel heap. Returns null on OOM.
    /// Requires `CONFIG_HEAP_MEM_POOL_SIZE > 0` in the deploy's prj.conf.
    pub fn k_malloc(size: usize) -> *mut c_void;

    /// Free a block previously returned by [`k_malloc`].
    pub fn k_free(ptr: *mut c_void);
}

// Host witnesses of what the declarations say about Zephyr's own definitions: they
// call no symbol, so they link without a kernel. They hold the numbers and the layout
// read from `include/zephyr/net/socket.h` (`ZSOCK_IP_ADD_MEMBERSHIP`,
// `ZSOCK_IP_DROP_MEMBERSHIP`) and `include/zephyr/net/net_ip.h` (`NET_IPPROTO_IP`,
// `struct net_ip_mreqn`), the only value the group-membership handler accepts being
// that struct's own size.
#[cfg(test)]
mod membership_layout_tests {
    use super::socket::{IpMreqn, IPPROTO_IP, IP_ADD_MEMBERSHIP, IP_DROP_MEMBERSHIP};
    use core::mem::{align_of, offset_of, size_of};

    #[test]
    fn the_membership_payload_is_zephyrs_twelve_byte_mreqn() {
        assert_eq!(
            size_of::<IpMreqn>(),
            12,
            "the handler refuses any other length"
        );
        assert_eq!(align_of::<IpMreqn>(), 4);
        assert_eq!(offset_of!(IpMreqn, imr_multiaddr), 0);
        assert_eq!(offset_of!(IpMreqn, imr_address), 4);
        assert_eq!(offset_of!(IpMreqn, imr_ifindex), 8);
    }

    #[test]
    fn the_membership_options_carry_zephyrs_numbers() {
        assert_eq!(IPPROTO_IP, 0);
        assert_eq!(IP_ADD_MEMBERSHIP, 35);
        assert_eq!(IP_DROP_MEMBERSHIP, 36);
    }
}
