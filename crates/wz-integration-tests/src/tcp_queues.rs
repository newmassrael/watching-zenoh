// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the kernel still holds of a TCP connection whose two ends are in this network: whether
//! octets one end wrote were never received by the other, or were received and never read. The
//! two look the same to whoever wrote them and waits for an answer.
//!
//! It is read of Linux's table of the network's sockets, so no end is asked and none is changed.

use std::fmt;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};

/// Linux's table of the IPv4 TCP sockets of the network this process is in.
pub const TABLE: &str = "/proc/net/tcp";

/// The octets one end of a connection wrote, as the kernel holds them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Held {
    /// The octets the writer's kernel keeps because the other end has not acknowledged them; none
    /// where the writer has no socket. An acknowledgement may be delayed, so octets counted here
    /// may have been received.
    pub unacknowledged: Option<u64>,
    /// The octets the reader's kernel received and its program has not read; none where the
    /// reader has no socket.
    pub unread: Option<u64>,
}

impl Held {
    /// What `table`, the text of [`TABLE`], holds of the octets written at `writer` to `reader`.
    ///
    /// # Panics
    ///
    /// Where a row is of another form than the kernel's.
    pub fn of(table: &str, writer: SocketAddr, reader: SocketAddr) -> Self {
        let rows: Vec<Row> = table.lines().skip(1).map(Row::read).collect();
        let row = |local, remote| {
            rows.iter()
                .find(|row| (row.local, row.remote) == (local, remote))
        };
        Held {
            unacknowledged: row(writer, reader).map(|row| row.to_send),
            unread: row(reader, writer).map(|row| row.to_read),
        }
    }
}

impl fmt::Display for Held {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let count = |octets: Option<u64>| {
            octets.map_or_else(|| "no socket".to_owned(), |octets| octets.to_string())
        };
        write!(
            f,
            "unacknowledged at the writer: {}, unread at the reader: {}",
            count(self.unacknowledged),
            count(self.unread)
        )
    }
}

struct Row {
    local: SocketAddr,
    remote: SocketAddr,
    to_send: u64,
    to_read: u64,
}

impl Row {
    /// `sl local_address rem_address st tx_queue:rx_queue ...`, the numbers in hexadecimal.
    fn read(line: &str) -> Self {
        let read = || {
            let mut fields = line.split_whitespace().skip(1);
            let (local, remote) = (address(fields.next()?)?, address(fields.next()?)?);
            let (to_send, to_read) = fields.nth(1)?.split_once(':')?;
            Some(Row {
                local,
                remote,
                to_send: u64::from_str_radix(to_send, 16).ok()?,
                to_read: u64::from_str_radix(to_read, 16).ok()?,
            })
        };
        read().unwrap_or_else(|| panic!("{line:?} is no row of {TABLE}"))
    }
}

/// An address of the table: the octets of the IPv4 address as this machine reads them as one
/// number, and the port.
fn address(text: &str) -> Option<SocketAddr> {
    let (ip, port) = text.split_once(':')?;
    let ip = Ipv4Addr::from(u32::from_str_radix(ip, 16).ok()?.to_ne_bytes());
    let port = u16::from_str_radix(port, 16).ok()?;
    Some(SocketAddrV4::new(ip, port).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str =
        "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt";

    /// 127.0.0.1 as the table of this machine writes it.
    fn loopback() -> String {
        format!("{:08X}", u32::from_ne_bytes([127, 0, 0, 1]))
    }

    fn at(port: u16) -> SocketAddr {
        SocketAddr::from((Ipv4Addr::LOCALHOST, port))
    }

    fn row(local: u16, remote: u16, queues: &str) -> String {
        let ip = loopback();
        format!("   0: {ip}:{local:04X} {ip}:{remote:04X} 01 {queues} 00:00000000 00000000")
    }

    #[test]
    fn each_direction_is_read_of_the_rows_of_its_two_ends() {
        let table = [
            HEAD.to_owned(),
            row(7447, 40000, "00000031:00000000"),
            row(40001, 7447, "00000007:00000009"),
            row(40000, 7447, "00000002:0000001F"),
        ]
        .join("\n");
        let to = Held::of(&table, at(7447), at(40000));
        assert_eq!((to.unacknowledged, to.unread), (Some(0x31), Some(0x1f)));
        let from = Held::of(&table, at(40000), at(7447));
        assert_eq!((from.unacknowledged, from.unread), (Some(2), Some(0)));
    }

    #[test]
    fn an_end_with_no_socket_is_told_apart_from_one_that_holds_nothing() {
        let table = [HEAD.to_owned(), row(7447, 40000, "00000000:00000000")].join("\n");
        let held = Held::of(&table, at(7447), at(40000));
        assert_eq!((held.unacknowledged, held.unread), (Some(0), None));
        assert_eq!(
            held.to_string(),
            "unacknowledged at the writer: 0, unread at the reader: no socket"
        );
    }

    #[test]
    #[should_panic(expected = "is no row of")]
    fn a_line_of_another_form_is_told() {
        Held::of("head\n 0: 0100007F:1D17", at(1), at(2));
    }
}
