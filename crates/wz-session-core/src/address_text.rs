// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The text of an address read into the address, as `core::net`'s `FromStr` reads it: a socket
//! address of either family (`a.b.c.d:port`, `[x:y::z%scope]:port`), a port, and a bare IPv4 or
//! IPv6 address. The one reader of address text in an image: the locators a session dials and
//! listens on (`wz_runtime_coop::locator_text`), the group a scouting window asks
//! (`scouting_host::parse_multicast_locator`) and a group's `#iface=` read through it, so none
//! links `core::net`'s reader, which is one parser for both families and every radix, and no
//! two of them hold a copy of the grammar.

use core::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};

/// A socket address's text read by its family's reader: IPv6's when it opens with a bracket and
/// IPv4's otherwise, as `SocketAddr`'s own reader tells them apart. `None` for anything else.
// Out of line, as each rule below is: the session reads an address's text at its open, its dials
// and its groups' joins (the group, its `#iface=`, its `#join=`, its `#bind=`), and a copy of
// the reader inlined at each of those callers was the grammar again in each of them.
#[inline(never)]
pub fn read_socket_addr(text: &[u8]) -> Option<SocketAddr> {
    if text.first() == Some(&b'[') {
        read_socket_addr_v6(text).map(SocketAddr::V6)
    } else {
        read_socket_addr_v4(text).map(SocketAddr::V4)
    }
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

/// The whole of `text` as an address of either family, as `IpAddr`'s `FromStr` reads it: an IPv4
/// address's text, or else an IPv6 one's.
// Out of line for the reason `read_socket_addr` is.
#[inline(never)]
pub fn read_ip_addr(text: &[u8]) -> Option<IpAddr> {
    read_ipv4_addr(text)
        .map(IpAddr::V4)
        .or_else(|| read_ipv6_addr(text).map(IpAddr::V6))
}

/// The whole of `text` as an IPv4 address, as `Ipv4Addr`'s `FromStr` reads it (`ipv4_address`).
// Out of line for the reason `read_socket_addr` is.
#[inline(never)]
pub fn read_ipv4_addr(text: &[u8]) -> Option<Ipv4Addr> {
    let mut text = Text(text);
    let octets = ipv4_address(&mut text)?;
    text.0.is_empty().then_some(Ipv4Addr::from(octets))
}

/// The whole of `text` as an IPv6 address, as `Ipv6Addr`'s `FromStr` reads it: no brackets and
/// no scope (`ipv6_address`).
// Out of line for the reason `read_socket_addr` is.
#[inline(never)]
pub fn read_ipv6_addr(text: &[u8]) -> Option<Ipv6Addr> {
    let mut text = Text(text);
    let groups = ipv6_address(&mut text)?;
    text.0.is_empty().then_some(Ipv6Addr::from(groups))
}

/// `a.b.c.d:port` read as `SocketAddrV4`'s `FromStr` reads it, in one pass over the bytes: four
/// decimal octets of one to three digits, none above 255 and none written with a leading zero (an
/// octet `010` is octal to C's `inet_aton`, so it is one text two readers would take for different
/// addresses), then `:` and a port of decimal digits, leading zeros taken, none above 65535.
/// `None` for anything else.
///
/// Written here rather than taken from `core::net`, whose reader is one parser for both families
/// and every radix, some 1.5 KB of an image's text; a stack without IPv6 needs this grammar alone.
/// `the_ipv4_reader_reads_what_core_reads` holds the two to the same answer for every text.
pub fn read_socket_addr_v4(text: &[u8]) -> Option<SocketAddrV4> {
    let mut text = Text(text);
    let octets = ipv4_address(&mut text)?;
    if !text.eat(b':') {
        return None;
    }
    Some(SocketAddrV4::new(Ipv4Addr::from(octets), text.port()?))
}

/// `[address%scope]:port` read as `SocketAddrV6`'s `FromStr` reads it: an IPv6 address in
/// brackets (`ipv6_address`), a scope of decimal digits after `%` inside them (leading zeros
/// taken, none above `u32::MAX`), then `:` and a port as the IPv4 reader reads one. `None` for
/// anything else.
///
/// Written here for the reason [`read_socket_addr_v4`] is: `core::net`'s reader of this text brings
/// its reader of every family and radix (some 3 KB of an image's text).
/// `the_ipv6_reader_reads_what_core_reads` holds the two to the same answer for every text.
pub fn read_socket_addr_v6(text: &[u8]) -> Option<SocketAddrV6> {
    let mut text = Text(text);
    if !text.eat(b'[') {
        return None;
    }
    let groups = ipv6_address(&mut text)?;
    let mut scope = 0;
    if text.eat(b'%') {
        let (digits, value) = text.number(10);
        if digits == 0 {
            return None;
        }
        scope = u32::try_from(value).ok()?;
    }
    if !(text.eat(b']') && text.eat(b':')) {
        return None;
    }
    Some(SocketAddrV6::new(
        Ipv6Addr::from(groups),
        text.port()?,
        0,
        scope,
    ))
}

/// The IPv6 address at the front of `text` as `core::net` reads one, taken from it: up to eight
/// groups, and when fewer, `::` and the rest, the groups `::` stands for being zeros. An
/// embedded IPv4 address closes the groups after `::`, or all eight without it.
///
/// Each rule of the grammar is out of line, as [`Text::number`] is: a reader inlined at each of
/// its callers, a socket address's, a bare address's or an `#iface=`'s, was a copy of the rule
/// there, and a link's `#iface=` reader beside the dialler's carried the grammar twice.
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
    fn port(mut self) -> Option<u16> {
        let (digits, value) = self.number(10);
        if digits == 0 || !self.0.is_empty() {
            return None;
        }
        u16::try_from(value).ok()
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

#[cfg(test)]
mod tests {
    use super::*;
    use core::str::FromStr;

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
