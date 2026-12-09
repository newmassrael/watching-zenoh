// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Winsock's reading of a datagram's destination: `IP_PKTINFO` and `IPV6_PKTINFO`, read from the
//! control messages of `WSARecvMsg`, the extension function `WSAIoctl` hands.

use core::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};

use windows_sys::Win32::Networking::WinSock as ws;
use windows_sys::Win32::System::IO::OVERLAPPED;

use crate::{Arrival, RawSocket, CONTROL_WORDS};

/// `WSARecvMsg`, as its provider hands it.
type RecvMsg = unsafe extern "system" fn(
    ws::SOCKET,
    *mut ws::WSAMSG,
    *mut u32,
    *mut OVERLAPPED,
    ws::LPWSAOVERLAPPED_COMPLETION_ROUTINE,
) -> i32;

/// What reads a socket's datagrams with their destinations: the `WSARecvMsg` the socket's
/// provider handed [`ask_destination`].
#[derive(Clone, Copy)]
pub struct Receiver(RecvMsg);

impl core::fmt::Debug for Receiver {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("Receiver(WSARecvMsg)")
    }
}

/// Ask Winsock to tell, with every datagram `socket` reads from now on, the address it was sent
/// to and the interface it arrived on, and take the function that reads them. `v6`: the socket is
/// of the IPv6 family. Asked before the socket joins any group. The Winsock error when it refuses.
pub fn ask_destination(socket: RawSocket, v6: bool) -> Result<Receiver, i32> {
    let (level, name) = if v6 {
        (ws::IPPROTO_IPV6, ws::IPV6_PKTINFO)
    } else {
        (ws::IPPROTO_IP, ws::IP_PKTINFO)
    };
    let on: i32 = 1;
    // SAFETY: `on` is a live `i32` and the length passed is its size.
    let rc = unsafe {
        ws::setsockopt(
            socket,
            level,
            name,
            (&on as *const i32).cast::<u8>(),
            core::mem::size_of::<i32>() as i32,
        )
    };
    if rc != 0 {
        return Err(last_error());
    }
    let mut function: ws::LPFN_WSARECVMSG = None;
    let id = ws::WSAID_WSARECVMSG;
    let mut returned: u32 = 0;
    // SAFETY: the input is a live GUID and the output a live function pointer, each of the length
    // passed; no overlapped call.
    let rc = unsafe {
        ws::WSAIoctl(
            socket,
            ws::SIO_GET_EXTENSION_FUNCTION_POINTER,
            (&id as *const windows_sys::core::GUID).cast(),
            core::mem::size_of_val(&id) as u32,
            (&mut function as *mut ws::LPFN_WSARECVMSG).cast(),
            core::mem::size_of::<ws::LPFN_WSARECVMSG>() as u32,
            &mut returned,
            core::ptr::null_mut(),
            None,
        )
    };
    match function {
        Some(function) if rc == 0 => Ok(Receiver(function)),
        _ => Err(last_error()),
    }
}

impl Receiver {
    /// The function as a word, for a socket type that keeps it in an atomic.
    pub fn word(self) -> usize {
        self.0 as usize
    }

    /// The receiver whose [`Self::word`] `word` is; `None` for 0.
    ///
    /// # Safety
    /// `word` is 0 or a word [`Self::word`] returned.
    pub unsafe fn from_word(word: usize) -> Option<Self> {
        if word == 0 {
            return None;
        }
        // SAFETY: the caller's contract: the word is a `RecvMsg` [`Self::word`] gave.
        Some(Self(unsafe {
            core::mem::transmute::<usize, RecvMsg>(word)
        }))
    }

    /// Take one datagram of `socket` into `buf`, with its source and destination: `Ok(None)` when
    /// nothing is queued. `wait` has no say: a socket made non-blocking never waits, one that
    /// blocks waits as its mode and timeout say, so a caller that must not wait asks the socket
    /// first. The Winsock error when the receive fails.
    pub fn recv(
        &self,
        socket: RawSocket,
        buf: &mut [u8],
        wait: bool,
    ) -> Result<Option<Arrival>, i32> {
        self.recv_within(socket, buf, wait, &mut [0u64; CONTROL_WORDS])
    }

    /// [`Self::recv`] into the control buffer `control`: a buffer too small for the destination's
    /// message has Winsock cut the messages short (`MSG_CTRUNC`), read as no destination, since
    /// the one kept may not be the one sent.
    pub fn recv_within(
        &self,
        socket: RawSocket,
        buf: &mut [u8],
        wait: bool,
        control: &mut [u64],
    ) -> Result<Option<Arrival>, i32> {
        let _ = wait;
        // SAFETY: an all-zero `SOCKADDR_STORAGE` is a valid value of it.
        let mut name: ws::SOCKADDR_STORAGE = unsafe { core::mem::zeroed() };
        let mut data = ws::WSABUF {
            len: u32::try_from(buf.len()).unwrap_or(u32::MAX),
            buf: buf.as_mut_ptr(),
        };
        let control_len = core::mem::size_of_val(control);
        let mut msg = ws::WSAMSG {
            name: (&mut name as *mut ws::SOCKADDR_STORAGE).cast(),
            namelen: core::mem::size_of::<ws::SOCKADDR_STORAGE>() as i32,
            lpBuffers: &mut data,
            dwBufferCount: 1,
            Control: ws::WSABUF {
                len: u32::try_from(control_len).unwrap_or(u32::MAX),
                buf: control.as_mut_ptr().cast(),
            },
            dwFlags: 0,
        };
        let mut got: u32 = 0;
        // SAFETY: every buffer `msg` names is live and writable for the length it gives; no
        // overlapped call.
        let rc = unsafe { (self.0)(socket, &mut msg, &mut got, core::ptr::null_mut(), None) };
        // A datagram longer than the buffer fills it, and the receive says so with `WSAEMSGSIZE`.
        let (got, cut) = if rc == ws::SOCKET_ERROR {
            match last_error() {
                ws::WSAEWOULDBLOCK | ws::WSAEINTR | ws::WSAETIMEDOUT => return Ok(None),
                ws::WSAEMSGSIZE => (data.len, true),
                other => return Err(other),
            }
        } else {
            (got, false)
        };
        let from = socket_addr_of(&name).ok_or(ws::WSAEAFNOSUPPORT)?;
        let written = usize::try_from(msg.Control.len)
            .unwrap_or(0)
            .min(control_len);
        let (to, interface) = if msg.dwFlags & ws::MSG_CTRUNC != 0 {
            (None, None)
        } else {
            // SAFETY: `control` is a live buffer of `control_len` bytes, of which Winsock wrote
            // the first `written`.
            destination_in(unsafe {
                core::slice::from_raw_parts(control.as_ptr().cast::<u8>(), written)
            })
        };
        Ok(Some(Arrival {
            len: usize::try_from(got).unwrap_or(usize::MAX),
            from,
            cut,
            to,
            interface,
        }))
    }
}

/// The calling thread's last Winsock error.
fn last_error() -> i32 {
    // SAFETY: no argument; reads the calling thread's error.
    unsafe { ws::WSAGetLastError() }
}

/// The address Winsock wrote into `name`, `None` for a family other than the two.
fn socket_addr_of(name: &ws::SOCKADDR_STORAGE) -> Option<SocketAddr> {
    match name.ss_family {
        ws::AF_INET => {
            // SAFETY: the storage holds a `SOCKADDR_IN` of its family, and is aligned for it.
            let sin: ws::SOCKADDR_IN =
                unsafe { core::ptr::read((name as *const ws::SOCKADDR_STORAGE).cast()) };
            // SAFETY: every view of the address union is the same four bytes.
            let addr = unsafe { sin.sin_addr.S_un.S_addr };
            Some(SocketAddr::V4(SocketAddrV4::new(
                Ipv4Addr::from(addr.to_ne_bytes()),
                u16::from_be(sin.sin_port),
            )))
        }
        ws::AF_INET6 => {
            // SAFETY: the storage holds a `SOCKADDR_IN6` of its family, and is aligned for it.
            let sin6: ws::SOCKADDR_IN6 =
                unsafe { core::ptr::read((name as *const ws::SOCKADDR_STORAGE).cast()) };
            // SAFETY: every view of each union is the same bytes.
            let (bytes, scope) = unsafe { (sin6.sin6_addr.u.Byte, sin6.Anonymous.sin6_scope_id) };
            Some(SocketAddr::V6(SocketAddrV6::new(
                Ipv6Addr::from(bytes),
                u16::from_be(sin6.sin6_port),
                sin6.sin6_flowinfo,
                scope,
            )))
        }
        _ => None,
    }
}

/// The destination address and arrival interface the control messages in `control` give, walked
/// as `WSA_CMSG_FIRSTHDR` and `WSA_CMSG_NXTHDR` walk them, every read bounded by the bytes
/// Winsock wrote.
fn destination_in(control: &[u8]) -> (Option<IpAddr>, Option<u32>) {
    let header = core::mem::size_of::<ws::CMSGHDR>();
    let header_align = core::mem::align_of::<ws::CMSGHDR>();
    // `WSA_CMSGDATA_ALIGN`: the natural alignment of the host's widest word.
    let data_align = core::mem::align_of::<usize>();
    let round = |n: usize, to: usize| n.div_ceil(to).saturating_mul(to);
    let mut at = 0usize;
    while let Some(raw) = control.get(at..at.saturating_add(header)) {
        // SAFETY: `raw` is `size_of::<CMSGHDR>()` bytes, read unaligned.
        let cmsg: ws::CMSGHDR = unsafe { core::ptr::read_unaligned(raw.as_ptr().cast()) };
        if cmsg.cmsg_len < header {
            break;
        }
        let data_at = at.saturating_add(round(header, data_align));
        let data_len = cmsg.cmsg_len.saturating_sub(round(header, data_align));
        let data = control.get(data_at..data_at.saturating_add(data_len));
        match (cmsg.cmsg_level, cmsg.cmsg_type, data) {
            (ws::IPPROTO_IP, ws::IP_PKTINFO, Some(data))
                if data.len() >= core::mem::size_of::<ws::IN_PKTINFO>() =>
            {
                // SAFETY: `data` holds a whole `IN_PKTINFO`, read unaligned.
                let info: ws::IN_PKTINFO =
                    unsafe { core::ptr::read_unaligned(data.as_ptr().cast()) };
                // SAFETY: every view of the address union is the same four bytes.
                let addr = unsafe { info.ipi_addr.S_un.S_addr };
                return (
                    Some(IpAddr::V4(Ipv4Addr::from(addr.to_ne_bytes()))),
                    Some(info.ipi_ifindex).filter(|index| *index != 0),
                );
            }
            (ws::IPPROTO_IPV6, ws::IPV6_PKTINFO, Some(data))
                if data.len() >= core::mem::size_of::<ws::IN6_PKTINFO>() =>
            {
                // SAFETY: `data` holds a whole `IN6_PKTINFO`, read unaligned.
                let info: ws::IN6_PKTINFO =
                    unsafe { core::ptr::read_unaligned(data.as_ptr().cast()) };
                // SAFETY: every view of the address union is the same sixteen bytes.
                let bytes = unsafe { info.ipi6_addr.u.Byte };
                return (
                    Some(IpAddr::V6(Ipv6Addr::from(bytes))),
                    Some(info.ipi6_ifindex).filter(|index| *index != 0),
                );
            }
            _ => {}
        }
        at = at.saturating_add(round(cmsg.cmsg_len, header_align));
    }
    (None, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::io::AsRawSocket;

    /// A datagram is read with the address it was sent to and the interface it arrived on; a
    /// control buffer too small for that message has Winsock cut the messages short, and the
    /// destination is then none. Over the loopback address, which needs no multicast route. Red
    /// when a receive reads a destination out of messages Winsock cut short, or none from whole
    /// ones.
    #[test]
    fn a_datagram_is_read_with_its_destination_and_a_cut_message_gives_none() {
        let read = std::net::UdpSocket::bind("127.0.0.1:0").expect("a reading socket");
        read.set_nonblocking(true).expect("non-blocking");
        let socket = read.as_raw_socket() as RawSocket;
        let receiver = ask_destination(socket, false).expect("the destination asked");
        let write = std::net::UdpSocket::bind("127.0.0.1:0").expect("a sending socket");
        let to = read.local_addr().expect("its address");
        let mut buf = [0u8; 16];
        let mut take = |control: &mut [u64]| {
            write.send_to(b"where", to).expect("sent");
            for _ in 0..200 {
                if let Some(got) = receiver
                    .recv_within(socket, &mut buf, false, control)
                    .expect("a receive")
                {
                    return got;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            panic!("the datagram never arrived");
        };
        let whole = take(&mut [0u64; CONTROL_WORDS]);
        assert_eq!(whole.len, 5);
        assert_eq!(whole.to, Some(IpAddr::V4(Ipv4Addr::LOCALHOST)));
        assert!(whole.interface.is_some(), "the interface it arrived on");
        let cut = take(&mut [0u64; 1]);
        assert_eq!((cut.len, cut.cut), (5, false), "the bytes are whole");
        assert_eq!((cut.to, cut.interface), (None, None), "no destination");
        let mut short = [0u8; 3];
        write.send_to(b"where", to).expect("sent");
        let long = (0..200)
            .find_map(|_| {
                let got = receiver
                    .recv_within(socket, &mut short, false, &mut [0u64; CONTROL_WORDS])
                    .expect("a datagram longer than the buffer is no failed receive");
                if got.is_none() {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                got
            })
            .expect("the datagram arrived");
        assert_eq!(
            (long.len, long.cut),
            (3, true),
            "cut to the buffer, and told so"
        );
    }
}
