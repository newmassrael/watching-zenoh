// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The port the kernel gave a listener of this process. No door of the library says it, so it is read
//! where the kernel lists it: a test listens on port 0 of an address of its own ([`address`]), and the
//! one listening socket of this process at that address is its session's.

use std::collections::HashSet;
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicU16, Ordering};

use wz_host_test_support::stall::until;

/// The state the kernel's table writes for a socket that listens (`TCP_LISTEN`).
const LISTENING: &str = "0A";

/// An address of the loopback network no other test of this process listens on.
pub(crate) fn address() -> Ipv4Addr {
    static TAKEN: AtomicU16 = AtomicU16::new(0);
    let [high, low] = TAKEN.fetch_add(1, Ordering::Relaxed).to_be_bytes();
    Ipv4Addr::new(127, 77, high, low)
}

/// The port of the listener a session of this process bound at `address` on TCP.
pub(crate) fn of_listener_at(address: Ipv4Addr) -> u16 {
    until(format_args!("a listener at {address}"), || {
        let table = std::fs::read_to_string("/proc/self/net/tcp").expect("the kernel's table");
        listening(&table, &own_sockets(), address)
    })
}

/// The inodes of the sockets this process holds.
fn own_sockets() -> HashSet<String> {
    let held = std::fs::read_dir("/proc/self/fd").expect("the descriptors of this process");
    // A descriptor another test closed since is of no socket this one asks for.
    let targets = held.filter_map(|entry| std::fs::read_link(entry.ok()?.path()).ok());
    targets
        .filter_map(|target| {
            let inode = target.to_str()?.strip_prefix("socket:[")?;
            Some(inode.strip_suffix(']')?.to_owned())
        })
        .collect()
}

/// The port of the listening socket at `address` in `table`, the kernel's list of the network's TCP
/// sockets, whose inode is among `own`. A row's second word is the local address, as the hexadecimal
/// of its bytes in the host's order and of its port, the fourth its state and the tenth its inode.
fn listening(table: &str, own: &HashSet<String>, address: Ipv4Addr) -> Option<u16> {
    let at = format!("{:08X}", u32::from_ne_bytes(address.octets()));
    table.lines().skip(1).find_map(|row| {
        let words: Vec<&str> = row.split_whitespace().collect();
        let (local, port) = words.get(1)?.split_once(':')?;
        let ours = local == at && words.get(3) == Some(&LISTENING) && own.contains(*words.get(9)?);
        ours.then(|| u16::from_str_radix(port, 16).ok()).flatten()
    })
}

/// The row that is this process's, listens and is at the address is read, and none beside it: not
/// another process's at the address, not a connection's of it, not a listener's elsewhere. Turned
/// red by a reading that leaves one of the three out.
#[test]
fn the_port_is_the_listeners_of_this_process_at_the_address() {
    let _program = crate::programs::admit();
    let address = Ipv4Addr::new(127, 77, 0, 1);
    let at = format!("{:08X}", u32::from_ne_bytes(address.octets()));
    let row = |local: &str, state: &str, inode: u32| {
        format!("  0: {local} 00000000:0000 {state} 00000000:00000000 00:00000000 00000000 0 0 {inode} 1\n")
    };
    let own = HashSet::from(["7".to_owned(), "8".to_owned(), "9".to_owned()]);
    let others = [
        row(&format!("{at}:0010"), LISTENING, 6),
        row(&format!("{at}:0011"), "01", 7),
        row("00000000:0012", LISTENING, 8),
    ];
    let table = format!("the names of the columns\n{}", others.concat());
    assert_eq!(listening(&table, &own, address), None);
    let table = table + &row(&format!("{at}:1D17"), LISTENING, 9);
    assert_eq!(listening(&table, &own, address), Some(7447));
}
