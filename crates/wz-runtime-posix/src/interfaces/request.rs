// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the kernel is asked of one interface on a socket the asker holds: the length of the prefix
//! of an address of it.

use core::net::Ipv4Addr;

/// `struct ifreq` as the requests here read it: a name, then what the request is of at the front
/// of the rest: the index, the flags or an address.
#[derive(Clone, Copy)]
#[repr(C)]
pub(crate) struct InterfaceRequest {
    pub(super) name: [u8; libc::IFNAMSIZ],
    pub(super) data: [u8; 24],
}

impl InterfaceRequest {
    /// Ask of the IPv4 address `address`: `struct sockaddr_in`, the family, the port, the address.
    pub(super) fn ask_of(&mut self, address: Ipv4Addr) {
        self.data[..2].copy_from_slice(&(libc::AF_INET as libc::sa_family_t).to_ne_bytes());
        self.data[4..8].copy_from_slice(&address.octets());
    }
}

/// The length of the prefix of `address` on the interface of index `index` (`SIOCGIFNETMASK`),
/// asked on the IPv4 socket `socket`; `None` where the interface is gone or the kernel does not say.
pub(crate) fn prefix_v4(socket: core::ffi::c_int, index: u32, address: Ipv4Addr) -> Option<u8> {
    let mut request = InterfaceRequest {
        name: [0; libc::IFNAMSIZ],
        data: [0; 24],
    };
    // SAFETY: the name is writable for the `IF_NAMESIZE` bytes the call writes at most, which is
    // `IFNAMSIZ`.
    if unsafe { libc::if_indextoname(index, request.name.as_mut_ptr().cast()) }.is_null() {
        return None;
    }
    request.ask_of(address);
    // SAFETY: `request` is a whole `struct ifreq` the call reads the name and the address from and
    // writes the mask into, live for the call.
    let answered = unsafe { libc::ioctl(socket, libc::SIOCGIFNETMASK as _, &mut request) } == 0;
    let [_, _, _, _, a, b, c, d, ..] = request.data;
    answered.then(|| u32::from_be_bytes([a, b, c, d]).leading_ones() as u8)
}
