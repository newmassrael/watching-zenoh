// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A scouting group a test answers Scouts on: the group's locator, a socket of the group joined on
//! the loopback interface, a peer's Hello in its wire form, and a socket that answers every Scout
//! it reads. The locator names the loopback interface (`#iface=lo`), where the test's socket joins
//! the group, so a Scout reaches it whatever route the host gives the group; a host whose loopback
//! carries no multicast is refused by name before anything is asked. Each test names a group no
//! other test of the crate scouts on.
#![cfg(all(feature = "scout", target_os = "linux"))]

use std::net::{Ipv4Addr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// The scouting locator of `group` at `port`, its Scout leaving by the loopback interface.
#[cfg(feature = "link-udp")]
pub(crate) fn group_at(group: Ipv4Addr, port: u16) -> String {
    format!("udp/{group}:{port}#iface=lo")
}

/// A socket of `group` at `port`, joined on the loopback interface, read with `timeout`. Before
/// it is handed out, a datagram sent to the group by the loopback interface must reach it: a host
/// whose loopback carries no multicast cannot hold what these tests read, and is refused by name
/// rather than read as a scout that sent no Scout.
pub(crate) fn group_socket(group: Ipv4Addr, port: u16, timeout: Duration) -> UdpSocket {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port)).expect("the group's port binds");
    socket
        .join_multicast_v4(&group, &Ipv4Addr::LOCALHOST)
        .expect("the group is joined on the loopback interface");
    // Linux sends a group's datagram from a socket bound to a local address out of that address's
    // interface when the socket names none (net/ipv4/route.c, `ip_route_output_key_hash_rcu`).
    let probe = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("the probe binds the loopback");
    probe
        .send_to(PROBE, (group, port))
        .expect("the probe is sent");
    socket
        .set_read_timeout(Some(Duration::from_millis(500)))
        .expect("a read timeout");
    let mut buffer = [0u8; 16];
    let carried = socket
        .recv_from(&mut buffer)
        .is_ok_and(|(read, _)| buffer.get(..read) == Some(PROBE));
    assert!(
        carried,
        "NOT-MEASURED: this host's loopback interface carries no multicast to a socket joined on it, \
         so a Scout that leaves by it cannot be read here"
    );
    socket
        .set_read_timeout(Some(timeout))
        .expect("a read timeout");
    socket
}

/// What the probe of [`group_socket`] sends, which no Scout begins with.
const PROBE: &[u8] = b"\0wz-probe";

/// The scouting message id of a Scout, in the low bits of its header.
pub(crate) const S_MID_SCOUT: u8 = 0x01;

/// A peer's Hello naming `zid` in its wire form and the one locator `locator`.
pub(crate) fn hello(zid: &[u8], locator: &str) -> Vec<u8> {
    const S_MID_HELLO: u8 = 0x02;
    const L_FLAG: u8 = 0x20;
    const PEER: u8 = 0b01;
    let zid_len = u8::try_from(zid.len() - 1).expect("a zid of at most sixteen bytes");
    let mut bytes = vec![S_MID_HELLO | L_FLAG, 0x09, PEER | (zid_len << 4)];
    bytes.extend_from_slice(zid);
    bytes.push(1);
    bytes.push(u8::try_from(locator.len()).expect("a short locator"));
    bytes.extend_from_slice(locator.as_bytes());
    bytes
}

/// A socket of the group at a port that answers every Scout it reads with the Hello it holds then,
/// sent to the socket that asked, and counts the Scouts, until it is dropped.
pub(crate) struct Answering {
    hello: Arc<Mutex<Vec<u8>>>,
    scouts: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Answering {
    pub(crate) fn on(group: Ipv4Addr, port: u16) -> Self {
        let socket = group_socket(group, port, Duration::from_millis(50));
        let hello = Arc::new(Mutex::new(Vec::new()));
        let scouts = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let thread = std::thread::spawn({
            let (hello, scouts, stop) = (hello.clone(), scouts.clone(), stop.clone());
            move || {
                let mut buffer = [0u8; 1024];
                while !stop.load(Ordering::SeqCst) {
                    let Ok((read, asker)) = socket.recv_from(&mut buffer) else {
                        continue;
                    };
                    if read != 0 && buffer[0] & 0x1f == S_MID_SCOUT {
                        scouts.fetch_add(1, Ordering::SeqCst);
                        let answer = hello.lock().expect("the hello").clone();
                        let _ = socket.send_to(&answer, asker);
                    }
                }
            }
        });
        Self {
            hello,
            scouts,
            stop,
            thread: Some(thread),
        }
    }

    /// Answer each Scout from now on with `hello`.
    pub(crate) fn answer_with(&self, hello: Vec<u8>) {
        *self.hello.lock().expect("the hello") = hello;
    }

    pub(crate) fn scouts(&self) -> usize {
        self.scouts.load(Ordering::SeqCst)
    }
}

impl Drop for Answering {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
