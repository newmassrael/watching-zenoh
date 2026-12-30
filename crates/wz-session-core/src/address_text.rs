// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The text of an address read into the address, as `core::net`'s `FromStr` reads it: a socket
//! address of either family (`a.b.c.d:port`, `[x:y::z%scope]:port`), a port, and a bare IPv4 or
//! IPv6 address. The one reader of address text in an image: the locators a session dials and
//! listens on (`wz_runtime_coop::locator_text`), the group a scouting window asks
//! (`group_locator::read_udp_endpoint`) and a group's `#iface=` read through it, so none
//! links `core::net`'s reader, which is one parser for both families and every radix, and no
//! two of them hold a copy of the grammar.
//!
//! An address itself (the text between the brackets, or before a port) is read by the host's C
//! library where the build names `host-address-text` (`inet_pton`, Winsock's on Windows), as
//! zenoh-pico reads one, and by the core's own reader otherwise; the brackets, a numeric scope and
//! the port are read here in either build, and a scope that names an interface by the library's
//! table of the host's interfaces (`if_nametoindex`) in the first alone. The library's writer,
//! `inet_ntop`, is the one [`crate::text_out::TextOut::push_ip`] calls in that build. The two forms are held to one
//! corpus (`corpus`, in the tests).

use core::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};

#[cfg(all(feature = "host-address-text", not(any(unix, windows))))]
compile_error!(
    "wz-session-core: `host-address-text` reads and writes an address's text with the host C \
     library's `inet_pton` and `inet_ntop`, which only a POSIX host or Windows has. A build \
     with no C library leaves the feature off and keeps the core's own reader and writer."
);

// The address reader the build links: the host library's, or the core's own.
#[cfg(any(not(feature = "host-address-text"), miri))]
use self::{own_ipv4_addr as ipv4_of, own_ipv6_addr as ipv6_of};
#[cfg(all(feature = "host-address-text", not(miri)))]
use host::{read_ipv4 as ipv4_of, read_ipv6 as ipv6_of};

/// A socket address's text read by its family's reader: IPv6's when it opens with a bracket and
/// IPv4's otherwise, as `SocketAddr`'s own reader tells them apart. `None` for anything else.
// Out of line, as each rule below is: the session reads an address's text at its open, its dials
// and its groups' joins (the group, its `#iface=`, its `#join=`, its `#bind=`), and a copy of
// the reader inlined at each of those callers was the grammar again in each of them.
#[inline(never)]
pub fn read_socket_addr(text: &[u8]) -> Option<SocketAddr> {
    let (host, bracketed, port) = cut_host_port(text)?;
    socket_addr_at(host, bracketed, read_port(port)?)
}

/// `text` cut at its last `:` into the host before it and the port's text after it, the host
/// taken out of a `[` and a `]` around it, which `bracketed` tells, as zenoh-pico's links cut
/// an address (`vendor/zenoh-pico/src/link/endpoint.c` @ `char *_z_endpoint_parse_host(`).
/// `None` for a text with no `:`.
// The one cut of a host from its port in an image: the readers of a socket address here and the
// reader of an endpoint's host and port (`crate::endpoint::EndpointView::address_parts`), which
// reads the port by the build's rule, cut alike and read apart only in the port's digits.
#[inline(never)]
pub fn cut_host_port(text: &[u8]) -> Option<(&[u8], bool, &[u8])> {
    let colon = text.iter().rposition(|&byte| byte == b':')?;
    let (host, port) = (text.get(..colon)?, text.get(colon.wrapping_add(1)..)?);
    Some(match host {
        [b'[', inside @ .., b']'] => (inside, true, port),
        _ => (host, false, port),
    })
}

/// The socket address of a host cut from its port ([`cut_host_port`]) and the port read: an IPv6
/// address with its scope where the host was in brackets ([`socket_addr_v6_at`]), an IPv4
/// address otherwise, as `SocketAddr`'s own reader tells the two apart. `None` for a host
/// that is no address of its family.
pub fn socket_addr_at(host: &[u8], bracketed: bool, port: u16) -> Option<SocketAddr> {
    if bracketed {
        socket_addr_v6_at(host, port).map(SocketAddr::V6)
    } else {
        socket_addr_v4_at(host, port).map(SocketAddr::V4)
    }
}

/// The IPv4 socket address of `host`, an address as [`read_ipv4_addr`] reads one, at `port`.
/// What a stack without IPv6 reads a host by, which links no reader of IPv6 text.
pub fn socket_addr_v4_at(host: &[u8], port: u16) -> Option<SocketAddrV4> {
    Some(SocketAddrV4::new(ipv4_of(host)?, port))
}

/// The IPv6 socket address of `inside`, the text between an address's brackets, at `port`: an
/// IPv6 address (as [`read_ipv6_addr`] reads one) and a scope after a `%` (`scope_of`).
pub fn socket_addr_v6_at(inside: &[u8], port: u16) -> Option<SocketAddrV6> {
    let (address, scope) = match inside.iter().position(|&byte| byte == b'%') {
        Some(percent) => {
            let address = ipv6_of(inside.get(..percent)?)?;
            let scope = scope_of(&address, inside.get(percent.wrapping_add(1)..)?)?;
            (address, scope)
        }
        None => (ipv6_of(inside)?, 0),
    };
    Some(SocketAddrV6::new(address, port, 0, scope))
}

/// Whether `host`, out of the brackets around it, may be found: whether `getaddrinfo`, which
/// zenoh-pico hands it to, reads it as an address, or a name may be written so. A text with a `:`
/// is an IPv6 address or nothing, no name holds a bracket or a `/`, and digits with a `.` among them are an
/// IPv4 address in one of the forms of C's `inet_aton` (`is_aton_address`) or nothing, for the last
/// label of a name is no number (RFC 3696 section 2). Any other text is left to the resolver, one
/// of digits alone among them, which may be a host's name in its own domain.
///
/// Judged by where a resolver reads the host, which looks a text up as a name for as long as it is
/// asked.
// Out of line: each reader of an endpoint's host judges it so.
#[inline(never)]
pub fn may_be_a_host(host: &[u8]) -> bool {
    let (mut colon, mut apart, mut dot, mut lettered) = (false, false, false, false);
    for byte in host {
        match byte {
            b':' => colon = true,
            b'[' | b']' | b'/' => apart = true,
            b'.' => dot = true,
            b'0'..=b'9' => {}
            _ => lettered = true,
        }
    }
    if colon {
        return is_scoped_ipv6(host);
    }
    !apart && (lettered || !dot || is_aton_address(host))
}

/// Whether an interface of a Unix host may be named `name`: one to 15 bytes, the kernel's `IFNAMSIZ`
/// less its NUL, that are neither `.` nor `..` and hold no `/` and no white space, as Linux judges
/// the name of a device it makes. An alias's label (`eth0:1`) is one, which a host lists as a name.
/// A name no interface may have is one no later try finds; one that names none now may come up.
pub fn may_be_an_interface(name: &[u8]) -> bool {
    const LONGEST: usize = 15;
    let apart = |byte: &u8| matches!(byte, b'/' | b' ' | b'\t'..=b'\r');
    (1..=LONGEST).contains(&name.len()) && !matches!(name, b"." | b"..") && !name.iter().any(apart)
}

/// Whether `text` is an IPv6 address and a scope of any text after a `%`: a host reads its scope as
/// it opens the link, when the interface it names may have come up.
fn is_scoped_ipv6(text: &[u8]) -> bool {
    let mut parts = text.splitn(2, |&byte| byte == b'%');
    let address = parts.next().is_some_and(|text| ipv6_of(text).is_some());
    address && parts.next().is_none_or(|scope| !scope.is_empty())
}

/// Whether `text`, digits and dots, is an IPv4 address as C's `inet_aton` reads one: up to four
/// numbers, each octal behind a `0`, all but the last of one octet, and the last of the octets the
/// others leave (`127.1` is `127.0.0.1`).
fn is_aton_address(text: &[u8]) -> bool {
    // The numbers the ones still to read may come to.
    let mut left = 1_u64 << 32;
    let mut parts = text.split(|&byte| byte == b'.').peekable();
    while let Some(part) = parts.next() {
        let radix = if part.starts_with(b"0") { 8 } else { 10 };
        let number = part.iter().try_fold(0_u64, |number, &byte| {
            let digit = u64::from(byte.wrapping_sub(b'0'));
            (digit < radix).then(|| number.saturating_mul(radix).saturating_add(digit))
        });
        let last = parts.peek().is_none();
        let most = if last { left } else { 1 << 8 };
        // A fifth number has no octet left it.
        if part.is_empty() || left == 1 || number.is_none_or(|number| number >= most) {
            return false;
        }
        left >>= 8;
    }
    true
}

/// The whole of `text` as a port, as a socket address's reader reads one: decimal digits only,
/// leading zeros taken, none above 65535.
///
/// Compiled into its caller's crate, as `Text::port` is: a dialler that reads a host's port and
/// no address (a client that resolves its endpoints) reads it at one place, and the rule is
/// inlined there rather than called across the crates.
#[inline]
pub fn read_port(text: &[u8]) -> Option<u16> {
    Text(text).port()
}

/// The whole of `text` as a decimal number, as a port is written: digits only, leading zeros taken,
/// held at `u64::MAX` once it passes it; what [`crate::integer_text`] reads an integer's digits by.
pub(crate) fn read_decimal(text: &[u8]) -> Option<u64> {
    Text(text).decimal()
}

/// The whole of `text` as an address of either family, as `IpAddr`'s `FromStr` reads it: an IPv4
/// address's text, or else an IPv6 one's.
// Out of line for the reason `read_socket_addr` is.
#[inline(never)]
pub fn read_ip_addr(text: &[u8]) -> Option<IpAddr> {
    ipv4_of(text)
        .map(IpAddr::V4)
        .or_else(|| ipv6_of(text).map(IpAddr::V6))
}

/// The whole of `text` as an IPv4 address, as `Ipv4Addr`'s `FromStr` reads it: four decimal
/// octets of one to three digits, none above 255 and none written with a leading zero (an octet
/// `010` is octal to C's `inet_aton`, so it is one text two readers would take for different
/// addresses).
// Out of line for the reason `read_socket_addr` is.
#[inline(never)]
pub fn read_ipv4_addr(text: &[u8]) -> Option<Ipv4Addr> {
    ipv4_of(text)
}

/// The whole of `text` as an IPv6 address, as `Ipv6Addr`'s `FromStr` reads it: no brackets and
/// no scope.
// Out of line for the reason `read_socket_addr` is.
#[inline(never)]
pub fn read_ipv6_addr(text: &[u8]) -> Option<Ipv6Addr> {
    ipv6_of(text)
}

/// `a.b.c.d:port` read as `SocketAddrV4`'s `FromStr` reads it: the address before the `:`
/// (as [`read_ipv4_addr`] reads one, so no address's text holds a colon), then a port of decimal
/// digits, leading zeros taken, none above 65535. `None` for anything else.
///
/// Written here rather than taken from `core::net`, whose reader is one parser for both families
/// and every radix, some 1.5 KB of an image's text; a stack without IPv6 needs this grammar alone.
/// `the_ipv4_reader_reads_what_core_reads` holds the two to the same answer for every text.
pub fn read_socket_addr_v4(text: &[u8]) -> Option<SocketAddrV4> {
    match cut_host_port(text)? {
        (host, false, port) => socket_addr_v4_at(host, read_port(port)?),
        (_, true, _) => None,
    }
}

/// `[address%scope]:port` read as `SocketAddrV6`'s `FromStr` reads it: an IPv6 address in
/// brackets (as [`read_ipv6_addr`] reads one), a scope after `%` inside them (`scope_of`),
/// then `:` and a port as the IPv4 reader reads one. `None` for anything else. A scope that
/// names one of the host's interfaces on a link-local address is read into its index, as the
/// resolver zenoh-pico hands an address to reads it (`scope_of`), where `core::net` reads digits
/// alone.
///
/// Written here for the reason [`read_socket_addr_v4`] is: `core::net`'s reader of this text brings
/// its reader of every family and radix (some 3 KB of an image's text).
/// `the_ipv6_reader_reads_what_core_reads` holds the two to the same answer for every text whose
/// scope names no interface.
pub fn read_socket_addr_v6(text: &[u8]) -> Option<SocketAddrV6> {
    match cut_host_port(text)? {
        (inside, true, port) => socket_addr_v6_at(inside, read_port(port)?),
        (_, false, _) => None,
    }
}

/// The scope written after `address`'s `%`, in a build without the host C library: its number in
/// decimal digits (leading zeros taken, none above `u32::MAX`). It has no table of the host's
/// interfaces to ask, and refuses a name.
#[cfg(any(not(feature = "host-address-text"), miri))]
fn scope_of(_address: &Ipv6Addr, text: &[u8]) -> Option<u32> {
    u32::try_from(Text(text).decimal()?).ok()
}

/// The scope written after `address`'s `%`, read as the resolver zenoh-pico hands the host to
/// reads it (`getaddrinfo`): on a link-local unicast address (`fe80::/10`) and a multicast one of
/// interface- or link-local scope, first the name of one of the host's interfaces, read into its
/// index by the host C library (`if_nametoindex`); then, on any address, its number in decimal
/// digits, none above `u32::MAX`. A name on an address of a wider scope is no scope: the
/// resolver reads the whole text as a host's name then, which no host has.
#[cfg(all(feature = "host-address-text", not(miri)))]
fn scope_of(address: &Ipv6Addr, text: &[u8]) -> Option<u32> {
    let [first, second, ..] = address.octets();
    let link_local = (first == 0xfe && second & 0xc0 == 0x80)
        || (first == 0xff && matches!(second & 0x0f, 1 | 2));
    if link_local {
        if let Some(index) = host::interface_index(text) {
            return Some(index);
        }
    }
    u32::try_from(Text(text).decimal()?).ok()
}

/// The whole of `text` as an IPv4 address, read by the core's own reader (`ipv4_address`).
#[cfg(any(test, any(not(feature = "host-address-text"), miri)))]
fn own_ipv4_addr(text: &[u8]) -> Option<Ipv4Addr> {
    let mut text = Text(text);
    let octets = ipv4_address(&mut text)?;
    text.0.is_empty().then_some(Ipv4Addr::from(octets))
}

/// The whole of `text` as an IPv6 address, read by the core's own reader (`ipv6_address`).
#[cfg(any(test, any(not(feature = "host-address-text"), miri)))]
fn own_ipv6_addr(text: &[u8]) -> Option<Ipv6Addr> {
    let mut text = Text(text);
    let groups = ipv6_address(&mut text)?;
    text.0.is_empty().then_some(Ipv6Addr::from(groups))
}

/// The host C library's text of an address, and its reading of one (`inet_ntop`, `inet_pton`;
/// on Windows Winsock's two of those names, in `ws2_32.dll`), as zenoh-pico's links write and
/// read theirs (`link/transport/common/address.c`, `udp_multicast_posix.c`), and the index of
/// the interface a scope names (`if_nametoindex`; on Windows the IP Helper's, in
/// `iphlpapi.dll`). The libraries are ones the host links already or a system DLL every Windows
/// holds, imported by name.
#[cfg(all(feature = "host-address-text", not(miri)))]
pub(crate) mod host {
    #[cfg(unix)]
    use core::ffi::c_uint;
    use core::ffi::{c_char, c_int, c_void};
    use core::net::{IpAddr, Ipv4Addr, Ipv6Addr};

    use crate::text_out::IP_TEXT_ROOM;

    #[cfg(unix)]
    const AF_INET: c_int = libc::AF_INET;
    #[cfg(unix)]
    const AF_INET6: c_int = libc::AF_INET6;
    // Winsock's family numbers (`ws2def.h`), the same on every Windows.
    #[cfg(windows)]
    const AF_INET: c_int = 2;
    #[cfg(windows)]
    const AF_INET6: c_int = 23;

    /// The length type `inet_ntop` takes its buffer's size in.
    #[cfg(unix)]
    type TextSize = libc::socklen_t;
    #[cfg(windows)]
    type TextSize = usize;

    #[cfg(unix)]
    extern "C" {
        fn inet_ntop(
            af: c_int,
            src: *const c_void,
            dst: *mut c_char,
            size: TextSize,
        ) -> *const c_char;
        fn inet_pton(af: c_int, src: *const c_char, dst: *mut c_void) -> c_int;
        fn if_nametoindex(ifname: *const c_char) -> c_uint;
    }

    // Imported by DLL name, as the host layer imports the C runtime's heap
    // (`wz-capi-pico/src/os/windows.rs`), so the link needs no import library. x86 decorates a
    // `system` name that the DLL's export has not, so the loader is told the bare name there.
    #[cfg(windows)]
    #[cfg_attr(
        target_arch = "x86",
        link(
            name = "ws2_32.dll",
            kind = "raw-dylib",
            modifiers = "+verbatim",
            import_name_type = "undecorated"
        )
    )]
    #[cfg_attr(
        not(target_arch = "x86"),
        link(name = "ws2_32.dll", kind = "raw-dylib", modifiers = "+verbatim")
    )]
    extern "system" {
        fn inet_ntop(
            af: c_int,
            src: *const c_void,
            dst: *mut c_char,
            size: TextSize,
        ) -> *const c_char;
        fn inet_pton(af: c_int, src: *const c_char, dst: *mut c_void) -> c_int;
    }

    // The IP Helper's reading of an interface's name, imported as Winsock's calls are.
    #[cfg(windows)]
    #[cfg_attr(
        target_arch = "x86",
        link(
            name = "iphlpapi.dll",
            kind = "raw-dylib",
            modifiers = "+verbatim",
            import_name_type = "undecorated"
        )
    )]
    #[cfg_attr(
        not(target_arch = "x86"),
        link(name = "iphlpapi.dll", kind = "raw-dylib", modifiers = "+verbatim")
    )]
    extern "system" {
        fn if_nametoindex(ifname: *const c_char) -> u32;
    }

    /// The index of the host's interface named `name`, as the library reads the name (on Windows
    /// the interface's own name, as `ethernet_32768`, not the one shown to a user); `None` for a
    /// name no interface has and one no C text of `IP_TEXT_ROOM` bytes carries, past any name a
    /// POSIX host gives an interface (`IF_NAMESIZE`).
    #[inline(never)]
    pub(super) fn interface_index(name: &[u8]) -> Option<u32> {
        let ended = c_text(name)?;
        // SAFETY: `ended` holds `name` and a NUL after it within its length. The call reads the
        // text up to the NUL and keeps no pointer; it answers 0 for a name no interface has.
        let index = unsafe { if_nametoindex(ended.as_ptr().cast()) };
        (index != 0).then_some(index)
    }

    /// `ip` as the library writes it, at the front of `text`: the text. Empty only if the
    /// library refused, which a buffer of `INET6_ADDRSTRLEN` bytes never makes it do.
    #[inline(never)]
    pub(crate) fn write_ip(ip: IpAddr, text: &mut [u8; IP_TEXT_ROOM]) -> &str {
        let written = match ip {
            IpAddr::V4(ip) => write(AF_INET, &ip.octets(), text),
            IpAddr::V6(ip) => write(AF_INET6, &ip.octets(), text),
        };
        // The text's length is the C library's `strlen`'s, as zenoh-pico measures the text
        // `inet_ntop` wrote: a search of the buffer's fixed length for its NUL was unrolled
        // into a test and a branch for each of its bytes.
        let len = if written {
            // SAFETY: the library wrote a NUL-ended text at the front of `text`.
            unsafe { core::ffi::CStr::from_ptr(text.as_ptr().cast()) }.count_bytes()
        } else {
            0
        };
        core::str::from_utf8(text.get(..len).unwrap_or_default()).unwrap_or_default()
    }

    /// `IP_TEXT_ROOM` in the type `inet_ntop` takes a buffer's size in.
    const TEXT_ROOM: TextSize = 46;
    const _: () = assert!(IP_TEXT_ROOM == 46);

    /// `address`, the bytes of an address of `family` in network order, written by `inet_ntop`
    /// into `text` and ended with a NUL; `false` if the library refused.
    fn write(family: c_int, address: &[u8], text: &mut [u8; IP_TEXT_ROOM]) -> bool {
        // SAFETY: `address` holds the 4 or 16 bytes of an address of `family` for the call;
        // `text` is writable for `TEXT_ROOM` bytes. The call writes a NUL-ended text into it or
        // answers NULL, and keeps no pointer.
        let written = unsafe {
            inet_ntop(
                family,
                address.as_ptr().cast(),
                text.as_mut_ptr().cast(),
                TEXT_ROOM,
            )
        };
        !written.is_null()
    }

    /// The whole of `text` as an IPv4 address, as the library reads one.
    pub(super) fn read_ipv4(text: &[u8]) -> Option<Ipv4Addr> {
        let mut octets = [0u8; 4];
        if read(AF_INET, text, octets.as_mut_ptr().cast()) {
            Some(Ipv4Addr::from(octets))
        } else {
            None
        }
    }

    /// The whole of `text` as an IPv6 address, as the library reads one.
    pub(super) fn read_ipv6(text: &[u8]) -> Option<Ipv6Addr> {
        let mut octets = [0u8; 16];
        if read(AF_INET6, text, octets.as_mut_ptr().cast()) {
            Some(Ipv6Addr::from(octets))
        } else {
            None
        }
    }

    /// `text` read by `inet_pton` into `address`, which holds an address of `family`. A text
    /// no C text carries ([`c_text`]) is refused before it is handed over.
    #[inline(never)]
    fn read(family: c_int, text: &[u8], address: *mut c_void) -> bool {
        let Some(ended) = c_text(text) else {
            return false;
        };
        // SAFETY: `ended` holds `text` and a NUL after it within its length; `address` is
        // writable for an address of `family`, which each caller passes with its own. The call
        // reads the text up to the NUL and keeps no pointer.
        unsafe { inet_pton(family, ended.as_ptr().cast(), address) == 1 }
    }

    /// `text` with a NUL after it, as the library reads a text; `None` for a text with a NUL in
    /// it, which the library would read short, and one of `IP_TEXT_ROOM` bytes or more, longer
    /// than any address's text.
    fn c_text(text: &[u8]) -> Option<[u8; IP_TEXT_ROOM]> {
        let mut ended = [0u8; IP_TEXT_ROOM];
        if text.len() >= ended.len() {
            return None;
        }
        // The copy looks for the NUL as it goes: a search of its own was the slice search's
        // word-at-a-time body, for a text of at most 45 bytes.
        for (place, &byte) in ended.iter_mut().zip(text) {
            if byte == 0 {
                return None;
            }
            *place = byte;
        }
        Some(ended)
    }
}

/// The IPv6 address at the front of `text` as `core::net` reads one, taken from it: up to eight
/// groups, and when fewer, `::` and the rest, the groups `::` stands for being zeros. An
/// embedded IPv4 address closes the groups after `::`, or all eight without it.
///
/// Each rule of the grammar is out of line, as [`Text::number`] is: a reader inlined at each of
/// its callers, a socket address's, a bare address's or an `#iface=`'s, was a copy of the rule
/// there, and a link's `#iface=` reader beside the dialler's carried the grammar twice.
#[cfg(any(test, any(not(feature = "host-address-text"), miri)))]
#[inline(never)]
fn ipv6_address(text: &mut Text<'_>) -> Option<[u16; 8]> {
    let mut head = [0u16; 8];
    let (head_size, head_ipv4) = ipv6_groups(text, &mut head);
    if head_size == head.len() {
        return Some(head);
    }
    if head_ipv4 || !(text.eat(b':') && text.eat(b':')) {
        return None;
    }
    // `::` stands for one group at least, so the groups after it are seven at most.
    let mut tail = [0u16; 7];
    let room = tail.len().saturating_sub(head_size);
    let (tail_size, _) = ipv6_groups(text, tail.get_mut(..room)?);
    let at = head.len().saturating_sub(tail_size);
    // One copy of the groups read, and not a step for each place they might take: `at` leaves as
    // many places at the end as there are groups.
    if let (Some(places), Some(groups)) = (head.get_mut(at..), tail.get(..tail_size)) {
        if places.len() == groups.len() {
            places.copy_from_slice(groups);
        }
    }
    Some(head)
}

/// One run of an IPv6 address's groups at the front of `text`, as `core::net` reads one, taken
/// from it: up to `groups.len()` groups of one to four hexadecimal digits, `:` between two, the
/// last two of which may be written as an IPv4 address. Answers how many groups it read and
/// whether an IPv4 address closed them; a separator that no group follows is not taken. Out of
/// line: [`ipv6_address`] reads the groups before `::` and after it.
#[cfg(any(test, any(not(feature = "host-address-text"), miri)))]
#[inline(never)]
fn ipv6_groups(text: &mut Text<'_>, groups: &mut [u16]) -> (usize, bool) {
    let limit = groups.len();
    for index in 0..limit {
        let mut group = *text;
        if index > 0 && !group.eat(b':') {
            return (index, false);
        }
        // `index` is below the groups' length, so neither sum wraps.
        let (next, after_pair) = (index.wrapping_add(1), index.wrapping_add(2));
        if next < limit {
            let mut embedded = group;
            if let (Some([a, b, c, d]), Some([high, low])) = (
                ipv4_address(&mut embedded),
                groups.get_mut(index..after_pair),
            ) {
                *high = u16::from_be_bytes([a, b]);
                *low = u16::from_be_bytes([c, d]);
                *text = embedded;
                return (after_pair, true);
            }
        }
        let (digits, value) = group.number(16);
        match (digits, u16::try_from(value), groups.get_mut(index)) {
            (1..=4, Ok(value), Some(slot)) => *slot = value,
            _ => return (index, false),
        }
        *text = group;
    }
    (limit, false)
}

/// The IPv4 address at the front of `text` as `core::net` reads one, taken from it: four octets
/// of one to three decimal digits, `.` between two, none above 255 and none written with a
/// leading zero. A fourth digit in an octet refuses the address, and so does a `.` after the
/// fourth octet, which no address's text has in either family. [`read_socket_addr_v4`] reads one
/// before its port and [`ipv6_groups`] one as an IPv6 address's last two groups, so it is out of
/// line.
#[cfg(any(test, any(not(feature = "host-address-text"), miri)))]
#[inline(never)]
fn ipv4_address(text: &mut Text<'_>) -> Option<[u8; 4]> {
    let mut octets = [0u8; 4];
    let mut read = 0usize;
    // Octets are read while a `.` follows one, and the address is four of them: the text ends the
    // loop, not a count of four, so the reader is one body and not one copy for each octet.
    loop {
        let leading_zero = text.0.first() == Some(&b'0');
        let (digits, value) = text.number(10);
        if digits == 0 || digits > 3 || (digits > 1 && leading_zero) {
            return None;
        }
        *octets.get_mut(read)? = u8::try_from(value).ok()?;
        read = read.wrapping_add(1);
        if !text.eat(b'.') {
            break;
        }
    }
    (read == octets.len()).then_some(octets)
}

/// The text of an address still to be read, which each reader above takes its part from. A
/// reader that may not take what it tried reads a copy and keeps it only when it reads.
///
/// One cursor over the bytes, so that no reader indexes the text: each step is a look at the
/// front, and none has a bound to check or a panic to carry.
#[derive(Clone, Copy)]
struct Text<'a>(&'a [u8]);

impl Text<'_> {
    /// Take `byte` when the text begins with it.
    #[cfg(any(test, any(not(feature = "host-address-text"), miri)))]
    fn eat(&mut self, byte: u8) -> bool {
        match self.0 {
            [first, rest @ ..] if *first == byte => {
                self.0 = rest;
                true
            }
            _ => false,
        }
    }

    /// Take the run of digits of `radix` (10 or 16) at the front: how many there were, and their
    /// value, held at `u64::MAX` once it passes it, which every reader refuses. `str::parse`
    /// would also take a leading `+`, and is a copy of the integer reader for each width.
    ///
    /// Out of line: every octet, group, scope and port is read by it, and the loop inlined at each
    /// was a copy of it in every reader above, the four octets of an IPv4 address unrolled.
    #[inline(never)]
    fn number(&mut self, radix: u8) -> (usize, u64) {
        let (mut digits, mut value) = (0usize, 0u64);
        while let [first, rest @ ..] = self.0 {
            let Some(digit) = digit_of(*first, radix) else {
                break;
            };
            value = value
                .saturating_mul(u64::from(radix))
                .saturating_add(u64::from(digit));
            digits = digits.saturating_add(1);
            self.0 = rest;
        }
        (digits, value)
    }

    /// The whole of the rest as a port: decimal digits only, leading zeros taken, none above
    /// 65535. Inlined across crates for [`read_port`]; the digits are read by [`Self::number`].
    #[inline]
    fn port(self) -> Option<u16> {
        u16::try_from(self.decimal()?).ok()
    }

    /// The whole of the rest as a decimal number, as a port or a scope is written: digits only,
    /// leading zeros taken, held at `u64::MAX` once it passes it. `None` for no digits, or for a
    /// byte after them.
    #[inline]
    fn decimal(mut self) -> Option<u64> {
        let (digits, value) = self.number(10);
        (digits > 0 && self.0.is_empty()).then_some(value)
    }
}

/// The value of one ASCII digit of `radix` (10 or 16, either case), `None` for any other byte.
fn digit_of(byte: u8, radix: u8) -> Option<u8> {
    let value = match byte {
        // Each arm's byte is at or past the arm's first, and below it plus 16.
        b'0'..=b'9' => byte.wrapping_sub(b'0'),
        b'a'..=b'f' => byte.wrapping_sub(b'a').wrapping_add(10),
        b'A'..=b'F' => byte.wrapping_sub(b'A').wrapping_add(10),
        _ => return None,
    };
    (value < radix).then_some(value)
}

/// The addresses every form of address text is held to, each with its text: the text the host C
/// library writes (read on the GNU C library), which the core's own writer writes too, and which
/// every reader reads back as the address. Every IPv4 class, every zero-run case of RFC 5952 (a
/// run first, last, two of equal length, a longer one later, a lone zero group), the IPv4-mapped
/// and -translated forms, a scope and the widest port.
#[cfg(test)]
pub(crate) mod corpus {
    use core::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};

    const fn v4(a: u8, b: u8, c: u8, d: u8) -> IpAddr {
        IpAddr::V4(Ipv4Addr::new(a, b, c, d))
    }

    const fn v6(g: [u16; 8]) -> IpAddr {
        IpAddr::V6(Ipv6Addr::new(
            g[0], g[1], g[2], g[3], g[4], g[5], g[6], g[7],
        ))
    }

    const WIDEST: [u16; 8] = [0xffff; 8];

    pub(crate) const ADDRESSES: &[(IpAddr, &str)] = &[
        (v4(0, 0, 0, 0), "0.0.0.0"),
        (v4(10, 0, 0, 1), "10.0.0.1"),
        (v4(127, 0, 0, 1), "127.0.0.1"),
        (v4(169, 254, 0, 1), "169.254.0.1"),
        (v4(172, 16, 0, 1), "172.16.0.1"),
        (v4(192, 168, 1, 50), "192.168.1.50"),
        (v4(224, 0, 0, 224), "224.0.0.224"),
        (v4(240, 0, 0, 1), "240.0.0.1"),
        (v4(255, 255, 255, 255), "255.255.255.255"),
        (v6([0, 0, 0, 0, 0, 0, 0, 0]), "::"),
        (v6([0, 0, 0, 0, 0, 0, 0, 1]), "::1"),
        (v6([0xff02, 0, 0, 0, 0, 0, 0, 1]), "ff02::1"),
        (
            v6([0xfe80, 0, 0, 0, 0x0211, 0x22ff, 0xfe33, 0x4455]),
            "fe80::211:22ff:fe33:4455",
        ),
        (v6([0x2001, 0xdb8, 0, 1, 0, 0, 0, 1]), "2001:db8:0:1::1"),
        (v6([0x2001, 0xdb8, 0, 0, 1, 0, 0, 1]), "2001:db8::1:0:0:1"),
        (v6([1, 0, 0, 0, 0, 0, 0, 0]), "1::"),
        (v6([1, 2, 3, 4, 5, 6, 0, 0]), "1:2:3:4:5:6::"),
        (v6([0, 0, 1, 2, 3, 4, 5, 6]), "::1:2:3:4:5:6"),
        (v6([0, 0, 0, 0, 0, 1, 0, 0]), "::1:0:0"),
        (v6([1, 0, 2, 3, 4, 5, 6, 7]), "1:0:2:3:4:5:6:7"),
        (v6([1, 0, 0, 2, 0, 0, 3, 4]), "1::2:0:0:3:4"),
        (v6([1, 0, 0, 2, 0, 0, 0, 3]), "1:0:0:2::3"),
        (
            v6([0, 0, 0, 0, 0, 0xffff, 0xc000, 0x0280]),
            "::ffff:192.0.2.128",
        ),
        (v6([0, 0, 0, 0, 0, 0xffff, 0, 0]), "::ffff:0.0.0.0"),
        (
            v6([0, 0, 0, 0, 0xffff, 0, 0xc000, 0x0280]),
            "::ffff:0:c000:280",
        ),
        (v6(WIDEST), "ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff"),
    ];

    pub(crate) const SOCKET_ADDRESSES: &[(SocketAddr, &str)] = &[
        (
            SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::new(0, 0, 0, 0), 0)),
            "0.0.0.0:0",
        ),
        (
            SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::new(192, 168, 1, 50), 7447)),
            "192.168.1.50:7447",
        ),
        (
            SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::new(255, 255, 255, 255), 65535)),
            "255.255.255.255:65535",
        ),
        (
            SocketAddr::V6(SocketAddrV6::new(Ipv6Addr::LOCALHOST, 7447, 0, 0)),
            "[::1]:7447",
        ),
        (
            SocketAddr::V6(SocketAddrV6::new(
                Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 1),
                7446,
                0,
                3,
            )),
            "[fe80::1%3]:7446",
        ),
        (
            SocketAddr::V6(SocketAddrV6::new(
                Ipv4Addr::new(10, 0, 0, 1).to_ipv6_mapped(),
                7447,
                0,
                0,
            )),
            "[::ffff:10.0.0.1]:7447",
        ),
        (
            SocketAddr::V6(SocketAddrV6::new(
                Ipv6Addr::new(
                    0xffff, 0xffff, 0xffff, 0xffff, 0xffff, 0xffff, 0xffff, 0xffff,
                ),
                65535,
                0,
                u32::MAX,
            )),
            "[ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff%4294967295]:65535",
        ),
    ];

    /// Other spellings of an address that every reader takes, each with the address.
    pub(crate) const SPELLINGS: &[(&str, IpAddr)] = &[
        ("0:0:0:0:0:0:0:1", v6([0, 0, 0, 0, 0, 0, 0, 1])),
        ("0000::", v6([0, 0, 0, 0, 0, 0, 0, 0])),
        ("FF02::1", v6([0xff02, 0, 0, 0, 0, 0, 0, 1])),
        ("2001:DB8::0001", v6([0x2001, 0xdb8, 0, 0, 0, 0, 0, 1])),
        ("::192.0.2.128", v6([0, 0, 0, 0, 0, 0, 0xc000, 0x0280])),
        ("::c000:280", v6([0, 0, 0, 0, 0, 0, 0xc000, 0x0280])),
        (
            "::ffff:c000:280",
            v6([0, 0, 0, 0, 0, 0xffff, 0xc000, 0x0280]),
        ),
        (
            "1:2:3:4:5:6:1.2.3.4",
            v6([1, 2, 3, 4, 5, 6, 0x0102, 0x0304]),
        ),
        ("1:2:3:4:5:6:7::", v6([1, 2, 3, 4, 5, 6, 7, 0])),
        ("::1:2:3:4:5:6:7", v6([0, 1, 2, 3, 4, 5, 6, 7])),
    ];

    /// Texts no reader takes as an address of either family.
    pub(crate) const MALFORMED: &[&str] = &[
        "",
        "01.2.3.4",
        "001.2.3.4",
        "1.2.3",
        "1.2.3.4.5",
        "1.2.3.4.",
        "256.1.1.1",
        "1.2.3.04",
        "0x1.2.3.4",
        " 1.2.3.4",
        "1.2.3.4 ",
        "+1.2.3.4",
        "\u{0661}.2.3.4",
        "1.2.3.4\0",
        "::1\0::2",
        "1:2:3:4:5:6:7",
        "1:2:3:4:5:6:7:8:9",
        "1:2:3:4:5:6:7:8::",
        "1::2::3",
        ":::",
        "1:::2",
        ":1::",
        "1:",
        "::1:",
        "00000::",
        "g::1",
        "::ffff:01.2.3.4",
        "::ffff:1.2.3.4.5",
        "1:2:3:4:5:6:7:1.2.3.4",
        "1.2.3.4::",
        "::1.2.3",
        "[::1]",
        "::1%3",
        "0000:0000:0000:0000:0000:0000:0000:0000:0000:0000",
    ];
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::str::FromStr;

    /// A reader of an address of either family.
    type Reader = fn(&[u8]) -> Option<IpAddr>;

    /// The core's own reader, of either family, as `read_ip_addr` reads in a build without
    /// `host-address-text`.
    fn own_ip_addr(text: &[u8]) -> Option<IpAddr> {
        own_ipv4_addr(text)
            .map(IpAddr::V4)
            .or_else(|| own_ipv6_addr(text).map(IpAddr::V6))
    }

    /// The host library's reader, of either family.
    #[cfg(all(feature = "host-address-text", not(miri)))]
    fn host_ip_addr(text: &[u8]) -> Option<IpAddr> {
        host::read_ipv4(text)
            .map(IpAddr::V4)
            .or_else(|| host::read_ipv6(text).map(IpAddr::V6))
    }

    /// `read` takes every text of the corpus as its address and refuses every malformed text,
    /// as `core::net` does.
    fn reads_the_corpus(form: &str, read: Reader) {
        for &(ip, text) in corpus::ADDRESSES {
            assert_eq!(read(text.as_bytes()), Some(ip), "{form}: {text:?}");
        }
        for &(text, ip) in corpus::SPELLINGS {
            assert_eq!(read(text.as_bytes()), Some(ip), "{form}: {text:?}");
            assert_eq!(IpAddr::from_str(text).ok(), Some(ip), "core::net: {text:?}");
        }
        for text in corpus::MALFORMED {
            assert_eq!(read(text.as_bytes()), None, "{form}: {text:?}");
            assert_eq!(IpAddr::from_str(text).ok(), None, "core::net: {text:?}");
        }
    }

    /// A host is cut from its port at the last `:`, out of a `[` and a `]` both written around it,
    /// and a text with no `:` names no port. Turned red by a cut at the first `:`, or by a host
    /// told bracketed with one bracket alone.
    #[test]
    fn a_host_is_cut_from_its_port_at_the_last_colon_out_of_its_brackets() {
        for (text, host, bracketed, port) in [
            ("[::1]:7447", "::1", true, "7447"),
            ("1.2.3.4:7447", "1.2.3.4", false, "7447"),
            ("a:b:7447", "a:b", false, "7447"),
            ("[]:", "", true, ""),
            ("[::1]", "[:", false, "1]"),
            ("[:7447", "[", false, "7447"),
        ] {
            assert_eq!(
                cut_host_port(text.as_bytes()),
                Some((host.as_bytes(), bracketed, port.as_bytes())),
                "{text:?}"
            );
        }
        assert_eq!(cut_host_port(b"1.2.3.4"), None);
    }

    /// A host may be found where `getaddrinfo` reads it as an address, the old forms of an IPv4 one
    /// among them, or a name may be written so. Turned red by a name refused, by a form `inet_aton`
    /// reads refused, or by a text no resolver finds taken.
    #[test]
    fn a_host_that_may_be_found_is_an_address_or_a_name() {
        for host in [
            "127.0.0.1",
            "127.1",
            "127.0.1",
            "127.0.65535",
            "127.16777215",
            "0177.0.0.01",
            "0.0",
            "0x7f.1",
            "::1",
            "fe80::1%eth0",
            "::ffff:127.0.0.1",
            "localhost",
            "router.example.",
            "4294967296",
            "20261229001234",
            "node.1",
            "1.node",
        ] {
            assert!(may_be_a_host(host.as_bytes()), "{host}");
        }
        for host in [
            "127.0.0.256",
            "256.1",
            "1.256.0",
            "127.0.65536",
            "127.16777216",
            "1.2.3.4.5",
            "1.2.3.4.0",
            "1..2",
            ".1",
            "1.",
            ".",
            "127.0.0.08",
            "99999999999999999999.1",
            "[::1",
            "::1]",
            "[router",
            "router]",
            "a:b",
            "::zz",
            "1::2::3",
            "fe80::1%",
            "a/b",
        ] {
            assert!(!may_be_a_host(host.as_bytes()), "{host}");
        }
    }

    /// An interface may have a name of 15 bytes and an alias's label, and none has a longer one, an
    /// empty one, a path's own two, or one that holds a `/` or white space. Turned red by a bound of
    /// the name with its NUL, or by any of those let through.
    #[test]
    fn a_name_an_interface_may_have_is_told_from_one_none_has() {
        for name in ["lo", "eth0:1", "a", "...", "enp0s31f6", "123456789012345"] {
            assert!(may_be_an_interface(name.as_bytes()), "{name:?}");
        }
        for name in [
            "",
            ".",
            "..",
            "1234567890123456",
            "a/b",
            "a b",
            "a\t",
            "\u{b}",
        ] {
            assert!(!may_be_an_interface(name.as_bytes()), "{name:?}");
        }
    }

    /// Every reader a build has reads the corpus as the corpus says: the one it links, the
    /// core's own and, where the build names `host-address-text`, the host library's. Turned red
    /// by a host reader handed the text without its NUL or past a NUL inside it, by one handed
    /// the wrong family, and by a core reader that takes an octet with a leading zero.
    #[test]
    fn every_reader_reads_the_corpus_as_the_corpus_says() {
        reads_the_corpus("linked", read_ip_addr);
        reads_the_corpus("own", own_ip_addr);
        #[cfg(all(feature = "host-address-text", not(miri)))]
        reads_the_corpus("host", host_ip_addr);
        for &(at, text) in corpus::SOCKET_ADDRESSES {
            assert_eq!(read_socket_addr(text.as_bytes()), Some(at), "{text:?}");
        }
    }

    /// A socket address of either family, a port and a bare address read as `core::net` reads
    /// them, the family told by the bracket. Turned red by a reader that takes a bare IPv6 address
    /// with a port, an address without its port, an address with a trailing byte, or a family's
    /// text as the other's.
    #[test]
    fn the_readers_of_either_family_read_what_core_reads() {
        for text in [
            "224.0.0.224:7446",
            "[ff05::231]:7446",
            "[fe80::1%3]:7447",
            "[::ffff:10.0.0.1]:7447",
            "ff05::231:7446",
            "224.0.0.224",
            "[ff05::231]",
            "224.0.0.224:7446 ",
            "[224.0.0.224]:7446",
            "",
        ] {
            std::assert_eq!(
                read_socket_addr(text.as_bytes()),
                SocketAddr::from_str(text).ok(),
                "{text:?}"
            );
        }
        for text in [
            "0.0.0.0",
            "255.255.255.255",
            "1.2.3.4",
            "01.2.3.4",
            "1.2.3",
            "1.2.3.4.5",
            "1.2.3.4.",
            "256.1.1.1",
            "1234.1.1.1",
            " 1.2.3.4",
            "1.2.3.4 ",
            "+1.2.3.4",
            "::",
            "::1",
            "ff05::231",
            "FFFF::",
            "1:2:3:4:5:6:7:8",
            "1:2:3:4:5:6:7:8:9",
            "1::2::3",
            "::ffff:1.2.3.4",
            "1:2:3:4:5:6:1.2.3.4",
            "[::1]",
            "::1%3",
            "g::1",
            "lo",
            "",
        ] {
            std::assert_eq!(
                read_ipv4_addr(text.as_bytes()),
                Ipv4Addr::from_str(text).ok(),
                "{text:?}"
            );
            std::assert_eq!(
                read_ipv6_addr(text.as_bytes()),
                Ipv6Addr::from_str(text).ok(),
                "{text:?}"
            );
            std::assert_eq!(
                read_ip_addr(text.as_bytes()),
                IpAddr::from_str(text).ok(),
                "{text:?}"
            );
        }
        std::assert_eq!(read_port(b"00080"), Some(80));
        std::assert_eq!(read_port(b"65536"), None);
        std::assert_eq!(read_port(b""), None);
        std::assert_eq!(read_port(b"+80"), None);
    }

    /// A scope by name is read into the index of the host's interface of that name where the build
    /// reads the host's table of them (`host-address-text`, here Linux's loopback, whose index the
    /// kernel lists under `/sys/class/net`), on a link-local address and a multicast one of
    /// interface- or link-local scope, the rows glibc's `getaddrinfo` reads for zenoh-pico; a name
    /// on an address of a wider scope, a name no interface has, one with a NUL, one past any C
    /// text of an address, and one after an IPv4 address are refused in every build, and every name
    /// in a build without the table. Turned red by a name read without the table, by one the table
    /// does not hold read as a scope, or by a name read on a site-local or global address.
    #[test]
    fn a_scope_by_name_is_its_interfaces_index_where_the_build_reads_the_table() {
        let loopback: Option<u32> = if cfg!(all(
            all(feature = "host-address-text", not(miri)),
            target_os = "linux"
        )) {
            let index = std::fs::read_to_string("/sys/class/net/lo/ifindex").expect("lo's index");
            Some(index.trim().parse().expect("a number"))
        } else {
            None
        };
        for (text, address) in [
            (
                "[fe80::1%lo]:7447",
                Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 1),
            ),
            (
                "[febf::1%lo]:7447",
                Ipv6Addr::new(0xfebf, 0, 0, 0, 0, 0, 0, 1),
            ),
            (
                "[ff02::1%lo]:7446",
                Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 1),
            ),
            (
                "[ff01::1%lo]:7446",
                Ipv6Addr::new(0xff01, 0, 0, 0, 0, 0, 0, 1),
            ),
            (
                "[ff32::1%lo]:7446",
                Ipv6Addr::new(0xff32, 0, 0, 0, 0, 0, 0, 1),
            ),
        ] {
            let read = loopback.map(|scope| {
                let port = if address.is_multicast() { 7446 } else { 7447 };
                SocketAddr::V6(SocketAddrV6::new(address, port, 0, scope))
            });
            assert_eq!(read_socket_addr(text.as_bytes()), read, "{text:?}");
        }
        let long = std::format!(
            "[fe80::1%{}]:7447",
            "l".repeat(crate::text_out::IP_TEXT_ROOM)
        );
        for text in [
            "[fe80::1%wz-no-such-if0]:7447",
            "[fe80::1%lo\0]:7447",
            long.as_str(),
            "[192.0.2.1%lo]:7447",
            "[2001:db8::1%lo]:7447",
            "[fec0::1%lo]:7447",
            "[ff05::1%lo]:7446",
            "[::ffff:192.0.2.1%lo]:7447",
        ] {
            assert_eq!(read_socket_addr(text.as_bytes()), None, "{text:?}");
        }
    }

    /// The IPv4 reader takes exactly the texts `SocketAddrV4`'s `FromStr` takes, as the same
    /// address and port. Each field is drawn from texts on either side of every rule of the grammar
    /// (a leading zero, the widest value and one past it, a fourth digit, a sign, a letter, nothing),
    /// every combination is read both ways, and so is each malformed shape of the whole text.
    #[test]
    fn the_ipv4_reader_reads_what_core_reads() {
        const OCTETS: [&str; 14] = [
            "0", "00", "01", "7", "10", "99", "100", "255", "256", "999", "1000", "", "+1", "a",
        ];
        const PORTS: [&str; 11] = [
            "0",
            "00080",
            "7447",
            "65535",
            "065535",
            "65536",
            "99999999999999999999",
            "",
            "+80",
            "-1",
            "80 ",
        ];
        let same = |text: &str| {
            let ours = read_socket_addr_v4(text.as_bytes());
            std::assert_eq!(ours, SocketAddrV4::from_str(text).ok(), "{text:?}");
            ours.is_some()
        };
        let (mut taken, mut refused) = (0usize, 0usize);
        let mut count = |was_taken: bool| {
            if was_taken {
                taken += 1;
            } else {
                refused += 1;
            }
        };
        for a in OCTETS {
            for b in ["0", "255", "01", ""] {
                for c in OCTETS {
                    for d in OCTETS {
                        for port in PORTS {
                            count(same(std::format!("{a}.{b}.{c}.{d}:{port}").as_str()));
                        }
                    }
                }
            }
        }
        for text in [
            "1.2.3.4",
            "1.2.3:80",
            "1.2.3.4.5:80",
            "1..3.4:80",
            ".1.2.3:80",
            "1.2.3.4.:80",
            "1.2.3.4:",
            ":80",
            "1.2.3.4:80:80",
            "[1.2.3.4]:80",
            " 1.2.3.4:80",
            "1.2.3.4 :80",
            "1.2.3.4:8a0",
            "",
            "\u{0661}.2.3.4:80",
            "1.2.3.\u{0664}:80",
        ] {
            count(same(text));
        }
        std::assert!(
            taken > 0 && refused > 0,
            "the corpus reaches both answers: {taken} taken, {refused} refused"
        );
    }

    /// The IPv6 reader takes exactly the texts `SocketAddrV6`'s `FromStr` takes, as the same
    /// address, port and scope. The addresses are built on either side of every rule of the
    /// grammar (each count of groups before and after `::`, `::` twice, a fifth digit, either
    /// case, an embedded IPv4 address in each place and malformed), each is read with scopes and
    /// ports on either side of theirs, and so is each malformed shape of the brackets.
    #[test]
    fn the_ipv6_reader_reads_what_core_reads() {
        use std::string::String;
        use std::vec::Vec;
        const GROUPS: [&str; 9] = ["0", "1", "ffff", "FFFF", "0000", "00000", "1a2B", "g", ""];
        const IPV4: [&str; 8] = [
            "1.2.3.4",
            "255.255.255.255",
            "01.2.3.4",
            "1.2.3",
            "1.2.3.4.5",
            "256.1.1.1",
            "1234.1.1.1",
            "1.2.3.04",
        ];
        const SCOPES: [&str; 8] = [
            "",
            "%0",
            "%3",
            "%0003",
            "%4294967295",
            "%4294967296",
            "%",
            "%x",
        ];
        const PORTS: [&str; 7] = [":7447", ":0", ":065535", ":65536", ":", "", ":+1"];
        let same = |text: &str| {
            let ours = read_socket_addr_v6(text.as_bytes());
            std::assert_eq!(ours, SocketAddrV6::from_str(text).ok(), "{text:?}");
            ours.is_some()
        };
        let run = |n: usize, from: usize| -> String {
            (from..from + n)
                .map(|g| std::format!("{g:x}"))
                .collect::<Vec<_>>()
                .join(":")
        };
        let mut addresses: Vec<String> = Vec::new();
        for head in 0..=8 {
            addresses.push(run(head, 1));
            for tail in 0..=8 {
                addresses.push(std::format!("{}::{}", run(head, 1), run(tail, 10)));
            }
        }
        addresses.push(String::from("1::2::3"));
        addresses.push(String::from("1:::2"));
        addresses.push(String::from(":1:2:3:4:5:6:7:8"));
        addresses.push(String::from("1:2:3:4:5:6:7:8:"));
        for group in GROUPS {
            addresses.push(std::format!("{group}::1"));
            addresses.push(std::format!("1::{group}"));
            addresses.push(std::format!("{group}:1:2:3:4:5:6:7"));
            addresses.push(std::format!("1:2:3:4:5:6:7:{group}"));
        }
        for v4 in IPV4 {
            for shape in [
                "::{}",
                "::ffff:{}",
                "1:2:3:4:5:6:{}",
                "1:2:3:4:5:6:7:{}",
                "1:2:3:4:5::{}",
                "1:2:3:4:5:6::{}",
                "{}::1",
                "1::2:3:4:5:6:{}",
                "1::2:3:4:5:{}",
                "{}",
            ] {
                addresses.push(shape.replace("{}", v4));
            }
        }
        let (mut taken, mut refused) = (0usize, 0usize);
        let mut count = |was_taken: bool| {
            if was_taken {
                taken += 1;
            } else {
                refused += 1;
            }
        };
        for address in &addresses {
            for scope in SCOPES {
                for port in PORTS {
                    count(same(std::format!("[{address}{scope}]{port}").as_str()));
                }
            }
        }
        for text in [
            "::1]:80",
            "[::1:80",
            "[::1]]:80",
            "[[::1]:80",
            "[::1] :80",
            " [::1]:80",
            "[::1]:80 ",
            "[ ::1]:80",
            "[::1%3%4]:80",
            "[::1]:80:80",
            "[]:80",
            "[",
            "",
            "[\u{0661}::1]:80",
            "[::\u{00e9}]:80",
            "[::1]:\u{0668}0",
        ] {
            count(same(text));
        }
        std::assert!(
            taken > 0 && refused > 0,
            "the corpus reaches both answers: {taken} taken, {refused} refused"
        );
    }

    /// The octet reader takes four octets and leaves what follows them, and refuses a `.` after
    /// the fourth, which no address's text has. Turned red by a reader that stops at the fourth
    /// octet whatever follows it, or one that takes fewer than four.
    #[test]
    fn the_octet_reader_takes_four_octets_and_refuses_a_fifth() {
        let mut text = Text(b"10.0.0.1:7447");
        std::assert_eq!(ipv4_address(&mut text), Some([10, 0, 0, 1]));
        std::assert_eq!(text.0, b":7447", "what follows the address is left");
        let mut text = Text(b"1.2.3.4]");
        std::assert_eq!(ipv4_address(&mut text), Some([1, 2, 3, 4]));
        std::assert_eq!(text.0, b"]");
        let refused: [&[u8]; 6] = [b"1.2.3.4.5", b"1.2.3.4.", b"1.2.3", b"1.2.3.", b"1", b""];
        for refused in refused {
            std::assert_eq!(
                ipv4_address(&mut Text(refused)),
                None,
                "{:?}",
                core::str::from_utf8(refused)
            );
        }
    }
}
