// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The host's interface list read from the kernel's routing socket (rtnetlink) into a buffer of
//! the walk's own, so the walk takes nothing from any heap. `getifaddrs` reads the same two dumps
//! and builds its list on the C library's heap; a link made after a session opens asks this walk
//! which interfaces its address sits on, and a session allocates nothing after its open.
//!
//! The entries are those `getifaddrs` lists, in its order: one per interface with no address,
//! from the link dump, then one per address, from the address dump. An address is named by its
//! label where the kernel gives one (an IPv4 alias) and by its interface's name otherwise, carries
//! its interface's flags, and is its local address where the kernel gives one, its address
//! otherwise, as `getifaddrs` reads them.

use core::mem::size_of;
use core::net::IpAddr;

use super::Entry;

/// The bytes one read of a dump takes. The kernel fills a datagram of a dump to the larger of a
/// page (at most 8 KiB) and the largest read the socket was given, so one this size is never cut
/// short; a datagram that was is refused as unreadable rather than read in part.
const BUFFER_BYTES: usize = 8192;

/// The buffer a dump is read into, aligned for the headers read out of it.
#[repr(C, align(8))]
struct Buffer([u8; BUFFER_BYTES]);

/// The bytes of a dump request: the message header and `struct rtgenmsg` asking of every family,
/// padded to the header's alignment.
const REQUEST_BYTES: usize = size_of::<libc::nlmsghdr>() + 4;

/// `struct ifinfomsg`: its bytes, and where the index and the flags lie in them.
const LINK_HEAD: usize = 16;
const LINK_INDEX: usize = 4;
const LINK_FLAGS: usize = 8;

/// `struct ifaddrmsg`: its bytes, and where the family and the index lie in them.
const ADDRESS_HEAD: usize = 8;
const ADDRESS_FAMILY: usize = 0;
const ADDRESS_INDEX: usize = 4;

/// `struct rtattr`: its bytes; its length is its first two, its kind the next two.
const ATTRIBUTE_HEAD: usize = 4;

/// The `N` bytes of `bytes` at `at`, or `None` past their end.
fn bytes_at<const N: usize>(bytes: &[u8], at: usize) -> Option<[u8; N]> {
    bytes.get(at..at.checked_add(N)?)?.try_into().ok()
}

/// `struct ifreq` as the two requests read it: a name, then the index or the flags at the front
/// of the rest.
#[repr(C)]
struct InterfaceRequest {
    name: [u8; libc::IFNAMSIZ],
    data: [u8; 24],
}

/// Rounds `len` up to the four bytes every message and attribute is aligned to.
const fn aligned(len: usize) -> usize {
    (len + 3) & !3
}

/// The attributes after a message head of `head_len` bytes, each as its kind and its payload.
fn attributes(body: &[u8], head_len: usize) -> impl Iterator<Item = (u16, &[u8])> {
    let mut rest = body.get(aligned(head_len)..).unwrap_or_default();
    core::iter::from_fn(move || {
        let len = usize::from(u16::from_ne_bytes(bytes_at(rest, 0)?));
        let kind = u16::from_ne_bytes(bytes_at(rest, 2)?);
        let payload = rest.get(ATTRIBUTE_HEAD..len)?;
        rest = rest.get(aligned(len)..).unwrap_or_default();
        Some((kind, payload))
    })
}

/// The text of a NUL-terminated name, without its NUL.
fn name_of(bytes: &[u8]) -> &[u8] {
    bytes.split(|byte| *byte == 0).next().unwrap_or_default()
}

/// A socket the walk opens and closes.
struct Socket(libc::c_int);

impl Socket {
    /// A socket of `domain`, `kind` and `protocol`, or `None` when the system gave none.
    fn open(domain: libc::c_int, kind: libc::c_int, protocol: libc::c_int) -> Option<Self> {
        // SAFETY: `socket` takes three integers and returns a descriptor or -1.
        let fd = unsafe { libc::socket(domain, kind | libc::SOCK_CLOEXEC, protocol) };
        (fd >= 0).then_some(Self(fd))
    }

    /// The name and the flags of the interface `index` names, read into `name`: the name's
    /// length and the flags, or `None` when it no longer exists.
    fn interface(&self, index: u32, name: &mut [u8; libc::IFNAMSIZ]) -> Option<(usize, i32)> {
        let mut request = InterfaceRequest {
            name: [0; libc::IFNAMSIZ],
            data: [0; 24],
        };
        request.data[..4].copy_from_slice(&i32::try_from(index).ok()?.to_ne_bytes());
        // SAFETY: `request` is a whole `struct ifreq` the call reads the index from and writes
        // the name into, live for the call.
        if unsafe { libc::ioctl(self.0, libc::SIOCGIFNAME as _, &mut request) } != 0 {
            return None;
        }
        // SAFETY: as above; the call reads the name and writes the flags.
        if unsafe { libc::ioctl(self.0, libc::SIOCGIFFLAGS as _, &mut request) } != 0 {
            return None;
        }
        let len = name_of(&request.name).len();
        *name = request.name;
        Some((
            len,
            i32::from(i16::from_ne_bytes([request.data[0], request.data[1]])),
        ))
    }

    /// Asks the kernel for the dump of `kind` and hands each message's body to `each`, with the
    /// message's kind; `false` when the dump could not be read whole.
    fn dump(
        &self,
        kind: u16,
        seq: u32,
        buffer: &mut Buffer,
        each: &mut dyn FnMut(u16, &[u8]),
    ) -> bool {
        let mut request = [0u8; REQUEST_BYTES];
        request[0..4].copy_from_slice(&(REQUEST_BYTES as u32).to_ne_bytes());
        request[4..6].copy_from_slice(&kind.to_ne_bytes());
        let flags = (libc::NLM_F_REQUEST | libc::NLM_F_DUMP) as u16;
        request[6..8].copy_from_slice(&flags.to_ne_bytes());
        request[8..12].copy_from_slice(&seq.to_ne_bytes());
        // SAFETY: an all-zero `sockaddr_nl` is the kernel's address but for its family.
        let mut kernel: libc::sockaddr_nl = unsafe { core::mem::zeroed() };
        kernel.nl_family = libc::AF_NETLINK as libc::sa_family_t;
        // SAFETY: `request` and `kernel` are whole and live for the call, their sizes given.
        let sent = unsafe {
            libc::sendto(
                self.0,
                request.as_ptr().cast(),
                REQUEST_BYTES,
                0,
                core::ptr::from_ref(&kernel).cast(),
                size_of::<libc::sockaddr_nl>() as libc::socklen_t,
            )
        };
        if usize::try_from(sent).ok() != Some(REQUEST_BYTES) {
            return false;
        }
        loop {
            // SAFETY: `buffer` is writable for `BUFFER_BYTES`; `MSG_TRUNC` makes the answer the
            // datagram's whole length, so one longer than the buffer is told apart.
            let read = unsafe {
                libc::recv(
                    self.0,
                    buffer.0.as_mut_ptr().cast(),
                    BUFFER_BYTES,
                    libc::MSG_TRUNC,
                )
            };
            let Ok(read) = usize::try_from(read) else {
                // SAFETY: reads this thread's `errno`.
                if unsafe { *libc::__errno_location() } == libc::EINTR {
                    continue;
                }
                return false;
            };
            if read > BUFFER_BYTES {
                return false;
            }
            let mut rest = &buffer.0[..read];
            while let Some(len) = bytes_at(rest, 0).map(u32::from_ne_bytes) {
                let len = len as usize;
                let (Some(kind), Some(from)) = (
                    bytes_at(rest, 4).map(u16::from_ne_bytes),
                    bytes_at(rest, 8).map(u32::from_ne_bytes),
                ) else {
                    return false;
                };
                let Some(body) = rest.get(size_of::<libc::nlmsghdr>()..len) else {
                    return false;
                };
                if from == seq {
                    match libc::c_int::from(kind) {
                        libc::NLMSG_DONE => return true,
                        libc::NLMSG_ERROR => return false,
                        _ => each(kind, body),
                    }
                }
                rest = rest.get(aligned(len)..).unwrap_or_default();
            }
        }
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        // SAFETY: the descriptor `open` returned, closed once.
        unsafe { libc::close(self.0) };
    }
}

/// An entry of an interface with `flags`.
fn entry<'a>(name: &'a [u8], index: u32, flags: i32, address: Option<IpAddr>) -> Entry<'a> {
    Entry {
        name,
        index: Some(index),
        up: flags & libc::IFF_UP != 0,
        running: flags & libc::IFF_RUNNING != 0,
        multicast: flags & libc::IFF_MULTICAST != 0,
        address,
    }
}

/// The address of an address message's attribute of `family`.
fn address_of(family: u8, payload: &[u8]) -> Option<IpAddr> {
    match libc::c_int::from(family) {
        libc::AF_INET => <[u8; 4]>::try_from(payload).ok().map(IpAddr::from),
        libc::AF_INET6 => <[u8; 16]>::try_from(payload).ok().map(IpAddr::from),
        _ => None,
    }
}

/// Every entry of the host's interface list, handed to `visit` in `getifaddrs`' order; `false`
/// when the list could not be read whole, `visit` called for what was read before.
pub(super) fn each_entry(visit: &mut dyn FnMut(Entry<'_>)) -> bool {
    let Some(route) = Socket::open(libc::AF_NETLINK, libc::SOCK_RAW, libc::NETLINK_ROUTE) else {
        return false;
    };
    let Some(probe) = Socket::open(libc::AF_INET, libc::SOCK_DGRAM, 0) else {
        return false;
    };
    let mut buffer = Buffer([0; BUFFER_BYTES]);
    let links = route.dump(libc::RTM_GETLINK, 1, &mut buffer, &mut |kind, body| {
        if kind != libc::RTM_NEWLINK {
            return;
        }
        let (Some(index), Some(flags)) = (
            bytes_at(body, LINK_INDEX).map(u32::from_ne_bytes),
            bytes_at(body, LINK_FLAGS).map(u32::from_ne_bytes),
        ) else {
            return;
        };
        let name = attributes(body, LINK_HEAD)
            .find(|(kind, _)| *kind == libc::IFLA_IFNAME)
            .map(|(_, payload)| name_of(payload));
        if let Some(name) = name {
            visit(entry(name, index, flags as i32, None));
        }
    });
    if !links {
        return false;
    }
    route.dump(libc::RTM_GETADDR, 2, &mut buffer, &mut |kind, body| {
        if kind != libc::RTM_NEWADDR {
            return;
        }
        let (Some([family]), Some(index)) = (
            bytes_at::<1>(body, ADDRESS_FAMILY),
            bytes_at(body, ADDRESS_INDEX).map(u32::from_ne_bytes),
        ) else {
            return;
        };
        let (mut local, mut plain, mut label) = (None, None, None);
        for (kind, payload) in attributes(body, ADDRESS_HEAD) {
            match kind {
                libc::IFA_LOCAL => local = address_of(family, payload),
                libc::IFA_ADDRESS => plain = address_of(family, payload),
                libc::IFA_LABEL => label = Some(name_of(payload)),
                _ => {}
            }
        }
        let Some(ip) = local.or(plain) else {
            return;
        };
        let mut interface = [0; libc::IFNAMSIZ];
        let Some((len, flags)) = probe.interface(index, &mut interface) else {
            return;
        };
        let name = label.unwrap_or(&interface[..len]);
        visit(entry(name, index, flags, Some(ip)));
    })
}
