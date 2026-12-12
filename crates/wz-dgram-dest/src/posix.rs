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
/// datagrams of the groups it joined itself. `v6`: the socket is of the IPv6 family. Asked before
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
        set_int(socket, level, name, 0)?;
    }
    Ok(Receiver(()))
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
        let (to, interface) = if msg.msg_flags & libc::MSG_CTRUNC != 0 {
            (None, None)
        } else {
            // SAFETY: `msg` is the header the host filled, its control buffer still live.
            unsafe { destination_of(&msg) }
        };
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
    /// one into `got[i]`. How many were taken: 0 when nothing is queued (or, for `wait`, when the
    /// socket's receive timeout ran out before the first). `wait`: the first waits as the
    /// socket's mode and timeout say and the rest are taken only where they are queued already
    /// (`MSG_WAITFORONE`); otherwise none waits (`MSG_DONTWAIT`). `C`: the words of each
    /// datagram's control buffer, 0 for a socket whose destinations are not read, which is told
    /// none. The host's error number when the receive fails.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    pub fn recv_burst<const N: usize, const C: usize>(
        &self,
        socket: RawSocket,
        buf: &mut [u8],
        width: usize,
        got: &mut [Arrival; N],
        wait: bool,
    ) -> Result<usize, c_int> {
        if width == 0 {
            return Ok(0);
        }
        // Either family's address fits the IPv6 one, which is all the socket's two can name.
        // SAFETY: all-zero values of these are valid: no address, no buffer, no message.
        let mut names: [libc::sockaddr_in6; N] = unsafe { core::mem::zeroed() };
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
            msg.msg_hdr.msg_name = (name as *mut libc::sockaddr_in6).cast();
            msg.msg_hdr.msg_namelen = size_of::<libc::sockaddr_in6>() as libc::socklen_t;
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
        for (msg, arrival) in msgs.iter().zip(got.iter_mut()).take(taken) {
            // SAFETY: an all-zero `sockaddr_storage` is a valid value of it.
            let mut name: libc::sockaddr_storage = unsafe { core::mem::zeroed() };
            let held = wide(msg.msg_hdr.msg_namelen).min(size_of::<libc::sockaddr_in6>());
            // SAFETY: the header names an address of `sockaddr_in6`'s size, of which the host
            // wrote `held` bytes, copied into the larger storage, which does not overlap it.
            unsafe {
                core::ptr::copy_nonoverlapping(
                    msg.msg_hdr.msg_name.cast::<u8>(),
                    (&mut name as *mut libc::sockaddr_storage).cast::<u8>(),
                    held,
                );
            }
            let from = socket_addr_of(&name, msg.msg_hdr.msg_namelen).ok_or(libc::EAFNOSUPPORT)?;
            let (to, interface) = if C == 0 || msg.msg_hdr.msg_flags & libc::MSG_CTRUNC != 0 {
                (None, None)
            } else {
                // SAFETY: `msg`'s header is one the host filled, its control buffer still live.
                unsafe { destination_of(&msg.msg_hdr) }
            };
            *arrival = Arrival {
                len: wide(msg.msg_len),
                from,
                cut: msg.msg_hdr.msg_flags & libc::MSG_TRUNC != 0,
                to,
                interface,
            };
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

/// The destination address and arrival interface the control messages of `msg` give, `None` for
/// either a message does not give.
///
/// # Safety
/// `msg` is a header `recvmsg` filled, whose control buffer is live.
unsafe fn destination_of(msg: &libc::msghdr) -> (Option<IpAddr>, Option<u32>) {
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
            return (
                Some(IpAddr::V4(Ipv4Addr::from(
                    info.ipi_addr.s_addr.to_ne_bytes(),
                ))),
                index_of(info.ipi_ifindex),
            );
        }
        if level == libc::IPPROTO_IPV6
            && kind == libc::IPV6_PKTINFO
            && holds(size_of::<libc::in6_pktinfo>())
        {
            // SAFETY: the message holds a whole `in6_pktinfo`, read where it lies, unaligned.
            let info: libc::in6_pktinfo = unsafe { core::ptr::read_unaligned(data.cast()) };
            return (
                Some(IpAddr::V6(Ipv6Addr::from(info.ipi6_addr.s6_addr))),
                index_of(info.ipi6_ifindex),
            );
        }
        // SAFETY: `cmsg` is a header of `msg`'s buffer.
        cmsg = unsafe { libc::CMSG_NXTHDR(msg, cmsg) };
    }
    (None, None)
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::fd::AsRawFd;

    /// A datagram longer than the buffer is read as the buffer's length and told cut, by the
    /// `MSG_TRUNC` the kernel sets in the header's flags; one that fits is whole. Over the loopback
    /// address, which needs no multicast route. Red when the cut is read from anything but the
    /// header's flags, or not read.
    #[test]
    fn a_datagram_longer_than_the_buffer_is_told_cut() {
        let read = std::net::UdpSocket::bind("127.0.0.1:0").expect("a reading socket");
        let socket = read.as_raw_fd();
        let receiver = ask_destination(socket, false).expect("the destination asked");
        let write = std::net::UdpSocket::bind("127.0.0.1:0").expect("a sending socket");
        let to = read.local_addr().expect("its address");
        write.send_to(b"where", to).expect("sent");
        write.send_to(b"who", to).expect("sent");
        let mut buf = [0u8; 3];
        let long = receiver
            .recv(socket, &mut buf, true)
            .expect("a datagram longer than the buffer is no failed receive")
            .expect("the first datagram");
        assert_eq!(
            (long.len, long.cut),
            (3, true),
            "cut to the buffer, and told so"
        );
        assert_eq!(long.to, Some(IpAddr::V4(Ipv4Addr::LOCALHOST)));
        let fits = receiver
            .recv(socket, &mut buf, true)
            .expect("a receive")
            .expect("the second datagram");
        assert_eq!(
            (fits.len, fits.cut),
            (3, false),
            "as long as the buffer, whole"
        );
    }

    /// One receive takes every datagram queued, up to its slots, each in its own slot in the order
    /// sent, with its source, its destination where the control buffers ask it and none where
    /// they do not, and one longer than its slot told cut; with nothing queued it takes none and
    /// does not wait. Over the loopback address. Red when a burst writes two datagrams into one
    /// slot, reads them out of order, loses the cut, or reads a destination with no control.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    #[test]
    fn a_burst_takes_each_queued_datagram_into_its_own_slot() {
        let read = std::net::UdpSocket::bind("127.0.0.1:0").expect("a reading socket");
        let socket = read.as_raw_fd();
        let receiver = ask_destination(socket, false).expect("the destination asked");
        let write = std::net::UdpSocket::bind("127.0.0.1:0").expect("a sending socket");
        let to = read.local_addr().expect("its address");
        let sent: [&[u8]; 3] = [b"one", b"two!", b"three"];
        let send = |datagrams: &[&[u8]]| {
            for datagram in datagrams {
                write.send_to(datagram, to).expect("sent");
            }
        };
        let blank = Arrival::untold(0, to, false);
        let mut buf = [0u8; 4 * 4];
        let mut got = [blank; 4];
        assert_eq!(
            receiver.recv_burst::<4, CONTROL_WORDS>(socket, &mut buf, 4, &mut got, false),
            Ok(0),
            "CONTROL: nothing queued, nothing taken"
        );
        send(&sent);
        let taken = receiver
            .recv_burst::<4, CONTROL_WORDS>(socket, &mut buf, 4, &mut got, true)
            .expect("a burst");
        assert_eq!(taken, 3, "the three queued");
        let from = write.local_addr().expect("its address");
        for (i, (arrival, datagram)) in got.iter().zip(sent).enumerate() {
            let cut = datagram.len() > 4;
            let len = datagram.len().min(4);
            assert_eq!((arrival.len, arrival.cut), (len, cut), "datagram {i}");
            assert_eq!(arrival.from, from);
            assert_eq!(arrival.to, Some(IpAddr::V4(Ipv4Addr::LOCALHOST)));
            assert_eq!(&buf[i * 4..i * 4 + len], &datagram[..len], "slot {i}");
        }
        send(&sent[..2]);
        let mut untold = [blank; 4];
        let taken = receiver
            .recv_burst::<4, 0>(socket, &mut buf, 4, &mut untold, true)
            .expect("a burst");
        assert_eq!(taken, 2);
        assert!(untold[..2].iter().all(|arrival| arrival.to.is_none()));
        assert_eq!(&buf[..3], b"one");
        assert_eq!(&buf[4..8], b"two!");
    }
}
