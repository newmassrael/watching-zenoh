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

/// The most bytes a read of a dump takes: a dump's datagram is never longer than the larger of
/// `NLMSG_GOODSIZE`, a page less the buffer's overhead up to 8 KiB (`include/linux/netlink.h` @
/// `SKB_WITH_OVERHEAD(8192UL)`), and the largest read the socket was given
/// (`net/netlink/af_netlink.c` @ `alloc_min_size = max_t(int, cb->min_dump_alloc, NLMSG_GOODSIZE);`);
/// a link dump asks for no more where its request names no extension mask, as this walk's does not
/// (`net/core/rtnetlink.c` @ `if (!ext_filter_mask)`).
const MOST_BYTES: usize = 8192;

/// The bytes a read of a dump takes on a host of 4 KiB pages, the room a page's `NLMSG_GOODSIZE`
/// fits in.
const PAGE_BYTES: usize = 4096;

/// The buffer a dump is read into, aligned for the headers read out of it.
#[repr(C, align(8))]
struct Buffer<const N: usize>([u8; N]);

/// The bytes a read of a dump takes on this host: the smaller of its page and 8 KiB, which every
/// datagram of the two dumps fits in where every read is given that many (`MOST_BYTES`). A page
/// the system does not tell is read as the most.
fn room_bytes() -> usize {
    // SAFETY: `sysconf` takes a name and returns its value or -1.
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    usize::try_from(page).map_or(MOST_BYTES, |page| page.min(MOST_BYTES))
}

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
        Self::of(fd)
    }

    /// The socket `fd` names, or none where the call that made it failed (`fd` below zero). A
    /// socket is made only of a descriptor that was made: one made of a failure and let go of would
    /// close a descriptor no one owns, and leave `errno` naming that close and not the failure.
    fn of(fd: libc::c_int) -> Option<Self> {
        if fd < 0 {
            None
        } else {
            Some(Self(fd))
        }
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
        buffer: &mut [u8],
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
            // SAFETY: `buffer` is writable for its length; `MSG_TRUNC` makes the answer the
            // datagram's whole length, so one longer than the buffer is told apart.
            let read = unsafe {
                libc::recv(
                    self.0,
                    buffer.as_mut_ptr().cast(),
                    buffer.len(),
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
            let Some(mut rest) = buffer.get(..read) else {
                return false;
            };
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
/// when the list could not be read whole, `visit` called for what was read before. Its dumps are
/// read into a buffer of this host's room (`room_bytes`), of the frame of the one of two holders
/// that fits it, so a host of 4 KiB pages holds 4 KiB for the walk and not 8.
pub(super) fn each_entry(visit: &mut dyn FnMut(Entry<'_>)) -> bool {
    if room_bytes() <= PAGE_BYTES {
        each_entry_held::<PAGE_BYTES>(visit)
    } else {
        each_entry_held::<MOST_BYTES>(visit)
    }
}

/// [`each_entry`] over a buffer of `N` bytes held on its own frame: out of line, so the walk's
/// frame holds no buffer and only the holder that runs is on the stack.
#[inline(never)]
fn each_entry_held<const N: usize>(visit: &mut dyn FnMut(Entry<'_>)) -> bool {
    let mut buffer = Buffer([0; N]);
    each_entry_in(&mut buffer.0, visit)
}

/// [`each_entry`] with its dumps read into `buffer`: a datagram longer than it is refused as
/// unreadable rather than read in part.
#[inline(never)]
fn each_entry_in(buffer: &mut [u8], visit: &mut dyn FnMut(Entry<'_>)) -> bool {
    let Some(route) = Socket::open(libc::AF_NETLINK, libc::SOCK_RAW, libc::NETLINK_ROUTE) else {
        return false;
    };
    let Some(probe) = Socket::open(libc::AF_INET, libc::SOCK_DGRAM, 0) else {
        return false;
    };
    let links = route.dump(libc::RTM_GETLINK, 1, buffer, &mut |kind, body| {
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
    route.dump(libc::RTM_GETADDR, 2, buffer, &mut |kind, body| {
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

#[cfg(test)]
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

    /// The room is the smaller of the host's page, asked of the system another way, and 8 KiB.
    /// Turned red by a room of the most on a host of 4 KiB pages.
    #[test]
    fn a_room_is_the_smaller_of_a_page_and_8_kib() {
        // SAFETY: `getauxval` takes a key and returns the kernel's value for it, 0 for none.
        let page = usize::try_from(unsafe { libc::getauxval(libc::AT_PAGESZ) }).expect("a page");
        assert_eq!(room_bytes(), page.min(MOST_BYTES));
        assert!(room_bytes() <= MOST_BYTES);
    }

    /// A walk whose dumps are read into a buffer of this host's room lists every entry one of the
    /// most bytes lists, so no datagram of either dump is longer than the room. Turned red by a
    /// room shorter than the kernel's datagram of a dump.
    #[test]
    fn a_walk_in_this_hosts_room_reads_the_whole_list() {
        let mut most = Buffer([0; MOST_BYTES]);
        let mut whole = 0usize;
        assert!(each_entry_in(&mut most.0, &mut |_| whole += 1));
        assert!(whole > 0, "the loopback is listed");
        let mut room = Buffer([0; MOST_BYTES]);
        let mut read = 0usize;
        let held = room
            .0
            .get_mut(..room_bytes())
            .expect("the room is at most the most");
        assert!(each_entry_in(held, &mut |_| read += 1));
        assert_eq!(read, whole);
        let mut chosen = 0usize;
        assert!(each_entry(&mut |_| chosen += 1));
        assert_eq!(chosen, whole);
    }

    /// A buffer shorter than a dump's datagram is refused as unreadable, not read in part.
    /// Turned red by a read that parses the head of a datagram the kernel cut short.
    #[test]
    fn a_datagram_longer_than_the_buffer_is_refused() {
        let mut short = Buffer([0; 64]);
        assert!(!each_entry_in(&mut short.0, &mut |_| {}));
    }
}
