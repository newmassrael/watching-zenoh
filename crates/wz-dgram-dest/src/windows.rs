// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Winsock's reading of a datagram's destination: `IP_PKTINFO` and `IPV6_PKTINFO`, read from the
//! control messages of `WSARecvMsg`, the extension function `WSAIoctl` hands; and the source of one
//! sent, written into those of `WSASendMsg`.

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
        // A datagram longer than the buffer fills it, and the receive says so with `WSAEMSGSIZE`. It
        // says so of messages it cut short too, whose datagram is whole unless the flags name both.
        let (got, cut) = if rc == ws::SOCKET_ERROR {
            match last_error() {
                ws::WSAEWOULDBLOCK | ws::WSAEINTR | ws::WSAETIMEDOUT => return Ok(None),
                ws::WSAEMSGSIZE
                    if msg.dwFlags & (ws::MSG_TRUNC | ws::MSG_CTRUNC) == ws::MSG_CTRUNC =>
                {
                    (got.min(data.len), false)
                }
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

/// One control message as Winsock reads it: its header, and the information right after it, at the
/// alignment `WSA_CMSG_DATA` gives it.
#[repr(C)]
struct Stated<I> {
    header: ws::CMSGHDR,
    info: I,
}

/// Send `bytes` to the address of `to_len` bytes at `to` from the address `own` of this host, on a
/// socket bound to every address of it: `WSASendMsg` with the source in `IP_PKTINFO` or
/// `IPV6_PKTINFO`, and no interface named, so the system's routes pick the way. The bytes sent, or
/// the Winsock error.
///
/// # Safety
/// `to` points to a live socket address of `to_len` bytes, of `own`'s family.
pub unsafe fn send_from(
    socket: RawSocket,
    own: IpAddr,
    to: *const ws::SOCKADDR,
    to_len: i32,
    bytes: &[u8],
) -> Result<usize, i32> {
    match own {
        IpAddr::V4(own) => {
            let info = ws::IN_PKTINFO {
                ipi_addr: ws::IN_ADDR {
                    S_un: ws::IN_ADDR_0 {
                        S_addr: u32::from_ne_bytes(own.octets()),
                    },
                },
                ipi_ifindex: 0,
            };
            // SAFETY: the caller's contract; `IP_PKTINFO` carries an `IN_PKTINFO`.
            unsafe {
                send_stating(
                    socket,
                    (ws::IPPROTO_IP, ws::IP_PKTINFO),
                    info,
                    to,
                    to_len,
                    bytes,
                )
            }
        }
        IpAddr::V6(own) => {
            let info = ws::IN6_PKTINFO {
                ipi6_addr: ws::IN6_ADDR {
                    u: ws::IN6_ADDR_0 { Byte: own.octets() },
                },
                ipi6_ifindex: 0,
            };
            let kind = (ws::IPPROTO_IPV6, ws::IPV6_PKTINFO);
            // SAFETY: the caller's contract; `IPV6_PKTINFO` carries an `IN6_PKTINFO`.
            unsafe { send_stating(socket, kind, info, to, to_len, bytes) }
        }
    }
}

/// [`send_from`] with the control message of level and type `kind` that carries `info`.
///
/// # Safety
/// `to` points to a live socket address of `to_len` bytes, and a message of `kind` carries an `I`.
unsafe fn send_stating<I>(
    socket: RawSocket,
    kind: (i32, i32),
    info: I,
    to: *const ws::SOCKADDR,
    to_len: i32,
    bytes: &[u8],
) -> Result<usize, i32> {
    let mut control = Stated {
        header: ws::CMSGHDR {
            cmsg_len: core::mem::offset_of!(Stated<I>, info)
                .saturating_add(core::mem::size_of::<I>()),
            cmsg_level: kind.0,
            cmsg_type: kind.1,
        },
        info,
    };
    let mut data = ws::WSABUF {
        len: u32::try_from(bytes.len()).map_err(|_| ws::WSAEMSGSIZE)?,
        buf: bytes.as_ptr().cast_mut(),
    };
    let msg = ws::WSAMSG {
        name: to.cast_mut(),
        namelen: to_len,
        lpBuffers: &mut data,
        dwBufferCount: 1,
        Control: ws::WSABUF {
            len: core::mem::size_of::<Stated<I>>() as u32,
            buf: (&mut control as *mut Stated<I>).cast(),
        },
        dwFlags: 0,
    };
    let mut sent: u32 = 0;
    // SAFETY: every buffer `msg` names is live for the call and of the length it gives, the caller
    // answering for `to`; no overlapped call, so Winsock keeps none past it, and it writes through
    // none of them.
    let rc = unsafe { ws::WSASendMsg(socket, &msg, 0, &mut sent, core::ptr::null_mut(), None) };
    if rc == 0 {
        Ok(sent as usize)
    } else {
        Err(last_error())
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
