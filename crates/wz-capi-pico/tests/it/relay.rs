// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A relay between a peer and a listener, for the files that need a peer to VANISH.
//!
//! A session that closes, or drops a declaration, says goodbye on its link: the far side learns
//! through the ORDINARY undeclare path, and a test of what a dying face does would pass while
//! proving nothing about face death. A peer that reaches its listener through a [`Relay`] dies
//! when the relay is [cut](Relay::cut): both sockets shut at once, as a killed process or a pulled
//! cable leaves them, and the listener sees its link end with nothing said on it.

use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

/// A relay that carries one connection both ways until it is cut.
pub(crate) struct Relay {
    /// The port the peer dials.
    pub(crate) port: u16,
    ends: Arc<Mutex<Vec<TcpStream>>>,
}

impl Relay {
    /// A relay that takes one connection on a port of its own and carries it to `target` on the
    /// loopback.
    pub(crate) fn to(target: u16) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind the relay");
        let port = listener.local_addr().expect("the relay's port").port();
        let ends = Arc::new(Mutex::new(Vec::new()));
        let kept = ends.clone();
        std::thread::spawn(move || {
            let Ok((near, _)) = listener.accept() else {
                return;
            };
            let far = TcpStream::connect(("127.0.0.1", target)).expect("relay to the listener");
            let _ = near.set_nodelay(true);
            let _ = far.set_nodelay(true);
            {
                let mut ends = kept.lock().unwrap();
                ends.push(near.try_clone().expect("clone the near end"));
                ends.push(far.try_clone().expect("clone the far end"));
            }
            let near_in = near.try_clone().expect("clone the near end");
            let far_out = far.try_clone().expect("clone the far end");
            std::thread::spawn(move || carry(near_in, far_out));
            carry(far, near);
        });
        Self { port, ends }
    }

    /// Shut both sockets at once, with nothing said on either.
    pub(crate) fn cut(&self) {
        for end in self.ends.lock().unwrap().iter() {
            let _ = end.shutdown(Shutdown::Both);
        }
    }
}

/// Copy `from` into `to` until either ends.
fn carry(mut from: TcpStream, mut to: TcpStream) {
    let mut buffer = [0u8; 16 * 1024];
    loop {
        match from.read(&mut buffer) {
            Ok(0) | Err(_) => return,
            Ok(n) => {
                if to.write_all(&buffer[..n]).is_err() {
                    return;
                }
            }
        }
    }
}
