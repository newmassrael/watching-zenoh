// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the kernel is asked of one interface, over a socket made for the question: whether it is
//! up and holds an address. A few hundred bytes of the caller's stack, nothing from any heap, and no
//! wait, so a session asks it while it runs; the whole list is `super::each_interface`'s.

#[cfg(target_os = "linux")]
use core::mem::size_of;
wz_runtime_coop::with_heap_link_seams! {
    #[cfg(all(target_os = "linux", feature = "host-multicast"))]
    use core::net::{IpAddr, Ipv4Addr, Ipv6Addr};

    #[cfg(all(target_os = "linux", feature = "host-multicast"))]
    use super::request::InterfaceRequest;
}

/// A descriptor of the kernel's that is closed with its holder: a socket a question opens, or what a
/// group's input is waited on by.
pub(super) struct Socket(pub(super) libc::c_int);

impl Socket {
    /// A socket of `domain`, `kind` and `protocol`, or `None` when the system gave none.
    #[cfg(target_os = "linux")]
    pub(super) fn open(
        domain: libc::c_int,
        kind: libc::c_int,
        protocol: libc::c_int,
    ) -> Option<Self> {
        // SAFETY: `socket` takes three integers and returns a descriptor or -1.
        let fd = unsafe { libc::socket(domain, kind | libc::SOCK_CLOEXEC, protocol) };
        Self::of(fd)
    }

    /// The socket `fd` names, or none where the call that made it failed (`fd` below zero). A
    /// socket is made only of a descriptor that was made: one made of a failure and let go of would
    /// close a descriptor no one owns, and leave `errno` naming that close and not the failure.
    pub(super) fn of(fd: libc::c_int) -> Option<Self> {
        if fd < 0 {
            None
        } else {
            Some(Self(fd))
        }
    }

    /// Send the kernel `request`, one whole message of the routing socket: whether it took it.
    #[cfg(target_os = "linux")]
    pub(super) fn asks_kernel(&self, request: &[u8]) -> bool {
        // SAFETY: an all-zero `sockaddr_nl` is the kernel's address but for its family.
        let mut kernel: libc::sockaddr_nl = unsafe { core::mem::zeroed() };
        kernel.nl_family = libc::AF_NETLINK as libc::sa_family_t;
        // SAFETY: `request` and `kernel` are whole and live for the call, their sizes given.
        let sent = unsafe {
            libc::sendto(
                self.0,
                request.as_ptr().cast(),
                request.len(),
                0,
                core::ptr::from_ref(&kernel).cast(),
                size_of::<libc::sockaddr_nl>() as libc::socklen_t,
            )
        };
        usize::try_from(sent).ok() == Some(request.len())
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        // SAFETY: the descriptor `open` returned, closed once.
        unsafe { libc::close(self.0) };
    }
}

wz_runtime_coop::with_heap_link_seams! {
/// Whether the interface of index `index` is up and holds `own`, where one is asked of it; yes where
/// the system could not be asked, as nothing says it lost either. The interface is asked by `name`,
/// one of that index, or by the name it has now.
#[cfg(all(target_os = "linux", feature = "host-multicast"))]
pub(super) fn stands(index: u32, name: Option<&[u8]>, own: Option<IpAddr>) -> bool {
    let mut text = [0u8; libc::IF_NAMESIZE];
    let name = match name {
        Some(name) => name,
        None => {
            // SAFETY: `text` is writable for the `IF_NAMESIZE` bytes the call writes at most.
            if unsafe { libc::if_indextoname(index, text.as_mut_ptr().cast()) }.is_null() {
                return false;
            }
            text.split(|&byte| byte == 0).next().unwrap_or_default()
        }
    };
    let Some(request) = InterfaceRequest::of(name) else {
        return false;
    };
    is_up(request)
        && own.is_none_or(|own| match own {
            IpAddr::V4(own) => holds_v4(request, own),
            IpAddr::V6(own) => holds_v6(index, own),
        })
}

#[cfg(all(target_os = "linux", feature = "host-multicast"))]
impl InterfaceRequest {
    /// A request of the interface `name`, of nothing yet; `None` for a name with no room for its
    /// end, which is no interface's.
    fn of(name: &[u8]) -> Option<Self> {
        let mut request = Self {
            name: [0; libc::IFNAMSIZ],
            data: [0; 24],
        };
        (request.name)
            .get_mut(..name.len())
            .filter(|into| into.len() < libc::IFNAMSIZ)?
            .copy_from_slice(name);
        Some(request)
    }
}

/// Whether the interface `request` names is up (`SIOCGIFFLAGS`).
#[cfg(all(target_os = "linux", feature = "host-multicast"))]
fn is_up(mut request: InterfaceRequest) -> bool {
    let Some(asked) = Socket::open(libc::AF_INET, libc::SOCK_DGRAM, 0) else {
        return true;
    };
    // SAFETY: `request` is a whole `struct ifreq` the call reads the name from and writes the flags
    // into, live for the call.
    let answered = unsafe { libc::ioctl(asked.0, libc::SIOCGIFFLAGS as _, &mut request) } == 0;
    let flags = i16::from_ne_bytes([request.data[0], request.data[1]]);
    answered && libc::c_int::from(flags) & libc::IFF_UP != 0
}

/// Whether the interface `request` names holds an IPv4 address: `SIOCGIFADDR` handed an address
/// answers with it where the interface holds it, and with the first it holds otherwise
/// (`net/ipv4/devinet.c` @ `if (tryaddrmatch) {`).
#[cfg(all(target_os = "linux", feature = "host-multicast"))]
fn holds_v4(mut request: InterfaceRequest, address: Ipv4Addr) -> bool {
    request.ask_of(address);
    let Some(asked) = Socket::open(libc::AF_INET, libc::SOCK_DGRAM, 0) else {
        return true;
    };
    // SAFETY: `request` is a whole `struct ifreq` the call reads the name and the address from and
    // writes the answer into, live for the call.
    let answered = unsafe { libc::ioctl(asked.0, libc::SIOCGIFADDR as _, &mut request) } == 0;
    answered && request.data[4..8] == address.octets()
}

/// The length of the prefix of `address` on the interface of index `index`; `None` where the kernel
/// does not say.
#[cfg(all(target_os = "linux", feature = "host-multicast"))]
pub(super) fn prefix_v4(index: u32, address: Ipv4Addr) -> Option<u8> {
    let asked = Socket::open(libc::AF_INET, libc::SOCK_DGRAM, 0)?;
    super::request::prefix_v4(asked.0, index, address)
}

/// Whether the interface of index `index` holds an IPv6 address: the routing socket asked for that one address of the interface,
/// which the kernel answers within the send, with it or with an error (`net/ipv6/addrconf.c` @
/// `ifa = ipv6_get_ifaddr(tgt_net, addr, dev, 1);`).
#[cfg(all(target_os = "linux", feature = "host-multicast"))]
fn holds_v6(index: u32, address: Ipv6Addr) -> bool {
    /// `struct nlmsghdr`, `struct ifaddrmsg`, then the address as one `struct rtattr`.
    const ADDRESS_AT: usize = size_of::<libc::nlmsghdr>() + 8;
    const BYTES: usize = ADDRESS_AT + 4 + 16;
    let mut request = [0u8; BYTES];
    request[0..4].copy_from_slice(&(BYTES as u32).to_ne_bytes());
    request[4..6].copy_from_slice(&libc::RTM_GETADDR.to_ne_bytes());
    request[6..8].copy_from_slice(&(libc::NLM_F_REQUEST as u16).to_ne_bytes());
    request[16] = libc::AF_INET6 as u8;
    request[20..24].copy_from_slice(&index.to_ne_bytes());
    request[ADDRESS_AT..ADDRESS_AT + 2].copy_from_slice(&20u16.to_ne_bytes());
    request[ADDRESS_AT + 2..ADDRESS_AT + 4].copy_from_slice(&libc::IFA_ADDRESS.to_ne_bytes());
    request[ADDRESS_AT + 4..].copy_from_slice(&address.octets());
    let route = Socket::open(libc::AF_NETLINK, libc::SOCK_RAW, libc::NETLINK_ROUTE);
    let Some(route) = route.filter(|route| route.asks_kernel(&request)) else {
        return true;
    };
    // The header of the answer and, of a refusal, its error: what the address's own message holds
    // past them is not read.
    let mut answer = [0u8; 20];
    // SAFETY: `answer` is writable for its length.
    let read = unsafe {
        libc::recv(
            route.0,
            answer.as_mut_ptr().cast(),
            answer.len(),
            libc::MSG_DONTWAIT,
        )
    };
    let [.., a, b, c, d] = answer;
    let refused = usize::try_from(read).ok() == Some(answer.len())
        && answer[4..6] == (libc::NLMSG_ERROR as u16).to_ne_bytes();
    !(refused && i32::from_ne_bytes([a, b, c, d]) == -libc::EADDRNOTAVAIL)
}
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    /// A socket the system refused is none, and closes nothing: `errno` still names what the
    /// failed call set. Turned red by a socket made of the failure and let go of, whose close of a
    /// descriptor below zero sets `EBADF`.
    #[test]
    fn a_socket_the_system_refused_closes_nothing() {
        // SAFETY: the calling thread's own `errno`, written once here.
        unsafe { *libc::__errno_location() = libc::EMFILE };
        assert!(Socket::of(-1).is_none());
        // SAFETY: the calling thread's own `errno`, read.
        let named = unsafe { *libc::__errno_location() };
        assert_eq!(named, libc::EMFILE, "the failure is what errno names");
        let made = Socket::open(libc::AF_INET, libc::SOCK_DGRAM, 0)
            .expect("CONTROL: the host makes a datagram socket");
        assert!(made.0 >= 0);
    }
}
