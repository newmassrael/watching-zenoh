// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A stand-in node that answers every Scout on a group with the Hello of a zid and a locator the
//! test chooses, which the scouting files use to pin the finding half of a session alone: a Hello
//! may name a node that is not the one at its locator, or a locator nothing listens at, which no
//! real node can be made to send. It runs on a thread of its own over the host's sockets, with no
//! engine: the decision is the session core's pure one (`answer_scout_from`), the socket the one
//! a multicast link of either engine joins its group with (`wz_host_net::multicast::bind_joined`).
//!
//! It is not an oracle. What a real library answers in the same shapes is read in
//! `wz-integration-tests/tests/zenoh_c_scouting_twice_and_diff.rs`.

use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use wz_host_net::multicast::{bind_joined, RxBind, SocketConfig};
use wz_session_core::scout_responder::{answer_scout_from, ResponderIdentity, ScoutDecision};
use wz_session_core::WhatAmI;

/// How long a read waits before the thread looks whether it is to stop.
const STOP_POLL: Duration = Duration::from_millis(50);

/// The stand-in, answering until dropped.
pub(crate) struct Responder {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Responder {
    /// Answer every Scout on `group`:`port` that asks for a peer with the Hello of the peer `zid`
    /// listening at `locator`. The group is joined when this returns, so a Scout sent from then on
    /// is heard.
    pub(crate) fn start(group: Ipv4Addr, port: u16, zid: Vec<u8>, locator: String) -> Self {
        let identity = ResponderIdentity::try_new(WhatAmI::Peer, zid, vec![locator])
            .expect("a responder identity");
        let bound = bind_joined(
            IpAddr::V4(group),
            port,
            &SocketConfig::default(),
            RxBind::Wildcard,
        )
        .expect("the responder joins its group");
        let socket = UdpSocket::from(bound.socket);
        // Built non-blocking for a runtime to adopt; this thread blocks on it, a while at a time.
        socket
            .set_nonblocking(false)
            .expect("a blocking responder socket");
        socket
            .set_read_timeout(Some(STOP_POLL))
            .expect("a read timeout on the responder socket");
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let thread = std::thread::spawn(move || {
            let mut datagram = vec![0u8; usize::from(u16::MAX)];
            while !stopped.load(Ordering::Acquire) {
                // A read that timed out, or failed, is a turn of the loop: the stand-in answers
                // until it is dropped, as a node answers whatever else arrives on its group.
                let Ok((len, asker)) = socket.recv_from(&mut datagram) else {
                    continue;
                };
                if let ScoutDecision::Answer(hello) =
                    answer_scout_from(&identity, &datagram[..len], Some(asker.ip()))
                {
                    let _ = socket.send_to(&hello, asker);
                }
            }
        });
        Self {
            stop,
            thread: Some(thread),
        }
    }
}

impl Drop for Responder {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
