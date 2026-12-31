// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The POSIX hosts' reading of a datagram's destination: `IP_PKTINFO` (on macOS the value of
//! `IP_RECVPKTINFO`) and `IPV6_RECVPKTINFO`, read from `recvmsg`'s control messages.

use core::ffi::{c_int, c_uint};
use core::mem::size_of;
use core::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};

use crate::{Arrival, RawSocket, CONTROL_WORDS};

/// What reads a socket's datagrams with their destinations, once [`ask_destination`] asked the
/// host to tell them. On these hosts it holds nothing (the kernel keeps the ask on the socket), so
/// a socket type that does not keep the one the ask returned reads with `Receiver::default()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Receiver(());

/// Ask the host to tell, with every datagram `socket` reads from now on, the address it was sent
/// to and the interface it arrived on, and on Linux and Android to hand the socket only the
/// datagrams of the groups it joined itself, where the kernel knows the option (an IPv6 socket's
/// is of Linux 4.20): its reader keeps its own by their destination on every one.
/// `v6`: the socket is of the IPv6 family. Asked before
/// the socket joins any group, so none of a group's datagrams is read without it. The host's
/// error number when it refuses.
pub fn ask_destination(socket: RawSocket, v6: bool) -> Result<Receiver, c_int> {
    let (level, name) = if v6 {
        (libc::IPPROTO_IPV6, libc::IPV6_RECVPKTINFO)
    } else {
        (libc::IPPROTO_IP, libc::IP_PKTINFO)
    };
    set_int(socket, level, name, 1)?;
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        let (level, name) = if v6 {
            (libc::IPPROTO_IPV6, libc::IPV6_MULTICAST_ALL)
        } else {
            (libc::IPPROTO_IP, libc::IP_MULTICAST_ALL)
        };
        where_known(set_int(socket, level, name, 0))?;
    }
    Ok(Receiver(()))
}

/// What setting an option came to, one the kernel does not know read as set.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn where_known(set: Result<(), c_int>) -> Result<(), c_int> {
    match set {
        Err(libc::ENOPROTOOPT) => Ok(()),
        set => set,
    }
}

impl Receiver {
    /// Take one datagram of `socket` into `buf`, with its source and destination: `Ok(None)` when
    /// nothing is queued (or, for `wait`, when the socket's receive timeout ran out). `wait`: a
    /// receive that waits as the socket's mode and timeout say; otherwise one that does not
    /// (`MSG_DONTWAIT`). The host's error number when the receive fails.
    pub fn recv(
        &self,
        socket: RawSocket,
        buf: &mut [u8],
        wait: bool,
    ) -> Result<Option<Arrival>, c_int> {
        self.recv_within(socket, buf, wait, &mut [0u64; CONTROL_WORDS])
    }

    /// [`Self::recv`] into the control buffer `control`: a buffer too small for the destination's
    /// message has the host cut the messages short (`MSG_CTRUNC`), read as no destination, since
    /// the one kept may not be the one sent.
    pub fn recv_within(
        &self,
        socket: RawSocket,
        buf: &mut [u8],
        wait: bool,
        control: &mut [u64],
    ) -> Result<Option<Arrival>, c_int> {
        // SAFETY: an all-zero `sockaddr_storage` is a valid value of it.
        let mut name: libc::sockaddr_storage = unsafe { core::mem::zeroed() };
        let mut iov = libc::iovec {
            iov_base: buf.as_mut_ptr().cast(),
            iov_len: buf.len(),
        };
        // SAFETY: an all-zero `msghdr` is a valid value of it; its pointers are set below.
        let mut msg: libc::msghdr = unsafe { core::mem::zeroed() };
        msg.msg_name = (&mut name as *mut libc::sockaddr_storage).cast();
        msg.msg_namelen = size_of::<libc::sockaddr_storage>() as libc::socklen_t;
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;
        msg.msg_control = control.as_mut_ptr().cast();
        msg.msg_controllen = core::mem::size_of_val(control) as _;
        let flags = if wait { 0 } else { libc::MSG_DONTWAIT };
        // SAFETY: every buffer `msg` names is live and writable for the length it gives.
        let got = unsafe { libc::recvmsg(socket, &mut msg, flags) };
        if got < 0 {
            return match errno() {
                libc::EAGAIN | libc::EINTR => Ok(None),
                other => Err(other),
            };
        }
        let from = socket_addr_of(&name, msg.msg_namelen).ok_or(libc::EAFNOSUPPORT)?;
        // SAFETY: `msg` is the header the host filled, its control buffer still live.
        let (to, interface) = unsafe { destination_told(&msg) };
        Ok(Some(Arrival {
            len: wide(got),
            from,
            cut: msg.msg_flags & libc::MSG_TRUNC != 0,
            to,
            interface,
        }))
    }

    /// Up to `N` datagrams of `socket` in one call of the host (`recvmmsg`): the `i`th into the
    /// `i`th of the slots of `width` bytes `buf` is cut into, and what [`Self::recv`] tells of
    /// it handed to `each` with `i`, in the order taken. How many were taken: 0 when nothing is
    /// queued (or, for `wait`, when the socket's receive timeout ran out before the first). `wait`:
    /// the first waits as the socket's mode and timeout say and the rest are taken only where they
    /// are queued already (`MSG_WAITFORONE`); otherwise none waits (`MSG_DONTWAIT`). `C`: the words
    /// of each datagram's control buffer, 0 for a socket whose destinations are not read, which is
    /// told none. The host's error number when the receive fails.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    pub fn recv_burst<const N: usize, const C: usize>(
        &self,
        socket: RawSocket,
        buf: &mut [u8],
        width: usize,
        wait: bool,
        mut each: impl FnMut(usize, Arrival),
    ) -> Result<usize, c_int> {
        if width == 0 {
            return Ok(0);
        }
        // Each address is written where it is read from, in the storage every family fits.
        // SAFETY: all-zero values of these are valid: no address, no buffer, no message.
        let mut names: [libc::sockaddr_storage; N] = unsafe { core::mem::zeroed() };
        let mut iovs: [libc::iovec; N] = unsafe { core::mem::zeroed() };
        let mut msgs: [libc::mmsghdr; N] = unsafe { core::mem::zeroed() };
        let mut controls = [[0u64; C]; N];
        let mut slots = 0usize;
        for ((((slot, msg), iov), name), control) in buf
            .chunks_exact_mut(width)
            .zip(msgs.iter_mut())
            .zip(iovs.iter_mut())
            .zip(names.iter_mut())
            .zip(controls.iter_mut())
        {
            iov.iov_base = slot.as_mut_ptr().cast();
            iov.iov_len = width;
            msg.msg_hdr.msg_name = (name as *mut libc::sockaddr_storage).cast();
            msg.msg_hdr.msg_namelen = size_of::<libc::sockaddr_storage>() as libc::socklen_t;
            msg.msg_hdr.msg_iov = iov;
            msg.msg_hdr.msg_iovlen = 1;
            if C > 0 {
                msg.msg_hdr.msg_control = control.as_mut_ptr().cast();
                msg.msg_hdr.msg_controllen = core::mem::size_of_val(control) as _;
            }
            slots += 1;
        }
        let flags = if wait {
            libc::MSG_WAITFORONE
        } else {
            libc::MSG_DONTWAIT
        };
        // SAFETY: the first `slots` headers name buffers that are live and writable for the lengths
        // they give, and the host writes no header past them.
        let taken = unsafe {
            libc::recvmmsg(
                socket,
                msgs.as_mut_ptr(),
                slots as c_uint,
                flags as _,
                core::ptr::null_mut(),
            )
        };
        if taken < 0 {
            return match errno() {
                libc::EAGAIN | libc::EINTR => Ok(0),
                other => Err(other),
            };
        }
        let taken = wide(taken).min(slots);
        for (i, (msg, name)) in msgs.iter().zip(&names).enumerate().take(taken) {
            let from = socket_addr_of(name, msg.msg_hdr.msg_namelen).ok_or(libc::EAFNOSUPPORT)?;
            let (to, interface) = if C == 0 {
                (None, None)
            } else {
                // SAFETY: `msg`'s header is one the host filled, its control buffer still live.
                unsafe { destination_told(&msg.msg_hdr) }
            };
            each(
                i,
                Arrival {
                    len: wide(msg.msg_len),
                    from,
                    cut: msg.msg_hdr.msg_flags & libc::MSG_TRUNC != 0,
                    to,
                    interface,
                },
            );
        }
        Ok(taken)
    }
}

/// Set the integer socket option `name` of `level` on `socket` to `value`.
fn set_int(socket: RawSocket, level: c_int, name: c_int, value: c_int) -> Result<(), c_int> {
    // SAFETY: `value` is a live `c_int` and the length passed is its size.
    let rc = unsafe {
        libc::setsockopt(
            socket,
            level,
            name,
            (&value as *const c_int).cast(),
            size_of::<c_int>() as libc::socklen_t,
        )
    };
    if rc == 0 {
        Ok(())
    } else {
        Err(errno())
    }
}

/// The calling thread's `errno`.
fn errno() -> c_int {
    // SAFETY: each function returns the address of the calling thread's `errno`, valid for the
    // thread's life.
    unsafe {
        #[cfg(target_os = "linux")]
        {
            *libc::__errno_location()
        }
        #[cfg(target_os = "android")]
        {
            *libc::__errno()
        }
        #[cfg(target_os = "macos")]
        {
            *libc::__error()
        }
    }
}

/// The address the host wrote into `name`, `len` bytes long, `None` for a family other than
/// the two.
fn socket_addr_of(name: &libc::sockaddr_storage, len: libc::socklen_t) -> Option<SocketAddr> {
    let len = wide(len);
    match c_int::from(name.ss_family) {
        libc::AF_INET if len >= size_of::<libc::sockaddr_in>() => {
            // SAFETY: the storage holds a whole `sockaddr_in` the host wrote, and is aligned for it.
            let sin: libc::sockaddr_in =
                unsafe { core::ptr::read((name as *const libc::sockaddr_storage).cast()) };
            Some(SocketAddr::V4(SocketAddrV4::new(
                Ipv4Addr::from(sin.sin_addr.s_addr.to_ne_bytes()),
                u16::from_be(sin.sin_port),
            )))
        }
        libc::AF_INET6 if len >= size_of::<libc::sockaddr_in6>() => {
            // SAFETY: the storage holds a whole `sockaddr_in6` the host wrote, and is aligned for it.
            let sin6: libc::sockaddr_in6 =
                unsafe { core::ptr::read((name as *const libc::sockaddr_storage).cast()) };
            Some(SocketAddr::V6(SocketAddrV6::new(
                Ipv6Addr::from(sin6.sin6_addr.s6_addr),
                u16::from_be(sin6.sin6_port),
                sin6.sin6_flowinfo,
                sin6.sin6_scope_id,
            )))
        }
        _ => None,
    }
}

/// The words of the control buffer the destination of one datagram fills, of either family: what a
/// reader that asked for nothing beside it gives its receive.
pub const DESTINATION_WORDS: usize =
    // SAFETY: `CMSG_SPACE` only computes.
    (unsafe { libc::CMSG_SPACE(size_of::<libc::in6_pktinfo>() as c_uint) } as usize)
            .div_ceil(size_of::<u64>());

/// The destination address and arrival interface `msg` tells of its datagram, `None` for either
/// not told: neither where the host cut its control messages short, since the one kept may not be
/// the one sent, or where the socket asked for none ([`ask_destination`]).
///
/// # Safety
/// `msg` is a header `recvmsg` filled, whose control buffer is live.
pub unsafe fn destination_told(msg: &libc::msghdr) -> (Option<IpAddr>, Option<u32>) {
    if msg.msg_flags & libc::MSG_CTRUNC != 0 {
        return (None, None);
    }
    // SAFETY: the caller's contract.
    unsafe { told_of(msg) }.map_or((None, None), |told| (Some(told.to), told.interface))
}

/// The address of this host the sender of `msg`'s datagram reached, which an answer to it leaves
/// from ([`send_from`]): the one the datagram was sent to, and, for one sent to a broadcast address
/// or a group, the host's own on Linux and Android, whose kernel names it; `None` where
/// [`destination_told`] tells none.
///
/// # Safety
/// `msg` is a header `recvmsg` filled, whose control buffer is live.
pub unsafe fn answer_address(msg: &libc::msghdr) -> Option<IpAddr> {
    if msg.msg_flags & libc::MSG_CTRUNC != 0 {
        return None;
    }
    // SAFETY: the caller's contract.
    unsafe { told_of(msg) }.map(|told| told.answers)
}

/// Send `bytes` to the address of `to_len` bytes at `to` from the address `own` of this host, on a
/// socket bound to every address of it: `sendmsg` with the source in `IP_PKTINFO` or
/// `IPV6_PKTINFO`, and no interface named, so the kernel's routes pick the way. What `sendmsg`
/// answers: the bytes sent, or a negative count with the calling thread's `errno` set, `EAGAIN`
/// among them where the socket has no room: the call never waits for it.
///
/// # Safety
/// `to` points to a live socket address of `to_len` bytes, of `own`'s family.
pub unsafe fn send_from(
    socket: RawSocket,
    own: IpAddr,
    to: *const libc::sockaddr,
    to_len: libc::socklen_t,
    bytes: &[u8],
) -> isize {
    // Zero past the message, which the kernel reads no further than the length given.
    let mut control = [0u64; DESTINATION_WORDS];
    let mut iov = libc::iovec {
        iov_base: bytes.as_ptr().cast_mut().cast(),
        iov_len: bytes.len(),
    };
    // SAFETY: an all-zero `msghdr` is a valid value of it; its pointers are set below.
    let mut msg: libc::msghdr = unsafe { core::mem::zeroed() };
    msg.msg_name = to.cast_mut().cast();
    msg.msg_namelen = to_len;
    msg.msg_iov = &mut iov;
    msg.msg_iovlen = 1;
    msg.msg_control = control.as_mut_ptr().cast();
    // SAFETY: an all-zero `in_pktinfo` and `in6_pktinfo` are valid values of them, naming no
    // interface and no address.
    let (mut v4, mut v6): (libc::in_pktinfo, libc::in6_pktinfo) = unsafe { core::mem::zeroed() };
    let (level, kind, info, size) = match own {
        IpAddr::V4(own) => {
            v4.ipi_spec_dst.s_addr = u32::from_ne_bytes(own.octets());
            (
                libc::IPPROTO_IP,
                libc::IP_PKTINFO,
                (&v4 as *const libc::in_pktinfo).cast::<u8>(),
                size_of::<libc::in_pktinfo>(),
            )
        }
        IpAddr::V6(own) => {
            v6.ipi6_addr.s6_addr = own.octets();
            (
                libc::IPPROTO_IPV6,
                libc::IPV6_PKTINFO,
                (&v6 as *const libc::in6_pktinfo).cast::<u8>(),
                size_of::<libc::in6_pktinfo>(),
            )
        }
    };
    // SAFETY: `CMSG_SPACE` and `CMSG_LEN` only compute. The control buffer has the room of the larger
    // message, so the one header and its data lie in it, aligned as the buffer's words are; `info`
    // points to a live value of `size` bytes. The caller answers for `to`, and `sendmsg` writes
    // through none of the pointers.
    unsafe {
        msg.msg_controllen = libc::CMSG_SPACE(size as c_uint) as _;
        let cmsg = libc::CMSG_FIRSTHDR(&msg);
        (*cmsg).cmsg_level = level;
        (*cmsg).cmsg_type = kind;
        (*cmsg).cmsg_len = libc::CMSG_LEN(size as c_uint) as _;
        core::ptr::copy_nonoverlapping(info, libc::CMSG_DATA(cmsg), size);
        libc::sendmsg(socket, &msg, libc::MSG_DONTWAIT)
    }
}

/// What the control messages of one datagram tell of it.
struct Told {
    /// The address it was sent to.
    to: IpAddr,
    /// The address of this host an answer to it leaves from.
    answers: IpAddr,
    /// The interface it arrived on.
    interface: Option<u32>,
}

/// What the control messages of `msg` tell, `None` where none tells a destination.
///
/// # Safety
/// `msg` is a header `recvmsg` filled, whose control buffer is live.
unsafe fn told_of(msg: &libc::msghdr) -> Option<Told> {
    // SAFETY: the caller's contract; each header the walk gives lies in the control buffer.
    let mut cmsg = unsafe { libc::CMSG_FIRSTHDR(msg) };
    while !cmsg.is_null() {
        // SAFETY: `cmsg` is a header of the buffer, which the host wrote.
        let (level, kind, len) =
            unsafe { ((*cmsg).cmsg_level, (*cmsg).cmsg_type, (*cmsg).cmsg_len) };
        // SAFETY: the data of a header lies right after it, in the buffer.
        let data = unsafe { libc::CMSG_DATA(cmsg) };
        let holds = |size: usize| {
            // SAFETY: `CMSG_LEN` only computes.
            let need = unsafe { libc::CMSG_LEN(size as c_uint) };
            wide(len) >= wide(need)
        };
        if level == libc::IPPROTO_IP
            && kind == libc::IP_PKTINFO
            && holds(size_of::<libc::in_pktinfo>())
        {
            // SAFETY: the message holds a whole `in_pktinfo`, read where it lies, unaligned.
            let info: libc::in_pktinfo = unsafe { core::ptr::read_unaligned(data.cast()) };
            let address = |at: libc::in_addr| IpAddr::V4(Ipv4Addr::from(at.s_addr.to_ne_bytes()));
            let to = address(info.ipi_addr);
            return Some(Told {
                to,
                answers: if cfg!(any(target_os = "linux", target_os = "android")) {
                    address(info.ipi_spec_dst)
                } else {
                    to
                },
                interface: index_of(info.ipi_ifindex),
            });
        }
        if level == libc::IPPROTO_IPV6
            && kind == libc::IPV6_PKTINFO
            && holds(size_of::<libc::in6_pktinfo>())
        {
            // SAFETY: the message holds a whole `in6_pktinfo`, read where it lies, unaligned.
            let info: libc::in6_pktinfo = unsafe { core::ptr::read_unaligned(data.cast()) };
            let to = IpAddr::V6(Ipv6Addr::from(info.ipi6_addr.s6_addr));
            return Some(Told {
                to,
                answers: to,
                interface: index_of(info.ipi6_ifindex),
            });
        }
        // SAFETY: `cmsg` is a header of `msg`'s buffer.
        cmsg = unsafe { libc::CMSG_NXTHDR(msg, cmsg) };
    }
    None
}

/// A length as the host's field gives it, of whichever integer type its header declares
/// (`cmsg_len` is a `size_t` on some hosts, a `socklen_t` on others); one that does not fit reads
/// as 0.
fn wide(length: impl TryInto<usize>) -> usize {
    length.try_into().unwrap_or(0)
}

/// An interface index as the host's field gives it, of whichever integer type its header declares;
/// zero names none.
fn index_of(index: impl TryInto<u32>) -> Option<u32> {
    index.try_into().ok().filter(|index| *index != 0)
}

#[cfg(all(test, any(target_os = "linux", target_os = "android")))]
mod tests {
    use super::*;

    /// An option the kernel does not know leaves the ask standing, as an IPv6 socket's on a Linux
    /// before 4.20 does, and any other refusal ends it. Turned red by an ask that fails on such a
    /// kernel, or one that passes over a refusal of an option the kernel knows.
    #[test]
    fn an_option_the_kernel_does_not_know_is_no_refusal() {
        assert_eq!(where_known(Err(libc::ENOPROTOOPT)), Ok(()));
        assert_eq!(where_known(Err(libc::EBADF)), Err(libc::EBADF));
        assert_eq!(where_known(Ok(())), Ok(()), "CONTROL");
    }
}
