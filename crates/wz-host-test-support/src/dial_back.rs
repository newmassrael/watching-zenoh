// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! When a stock zenohd has every listener open, read from an event of its own and no log line
//! (`docs/design/flake-zero.md`, section 3.5).
//!
//! zenohd takes no socket from its parent and signals no readiness, but it dials what it is told to
//! only once every listener it was told of is bound. So a test gives it one more peer to dial, a
//! socket of the test's ([`DialBack`]), and the dial that arrives there says that they are:
//!
//! - `zenoh/src/net/runtime/orchestrator.rs` @ `async fn start_router(&self) -> ZResult<()> {`
//!   THEN `self.bind_listeners(&listeners).await?;`
//!   THEN `self.connect_peers(&peers, false).await?;`
//!
//! - `zenoh/src/net/runtime/orchestrator.rs` @ `async fn start_peer(&self) -> ZResult<()> {`
//!   THEN `self.bind_listeners(&listeners).await?;`
//!   THEN `self.connect_peers(&peers, false).await?;`
//!
//! The citation gate holds that order at the pin, and
//! `zenohd_dials_no_peer_before_its_listeners_are_bound` holds the binary to it. It speaks of a
//! router or a peer whose `listen` has the default `exit_on_failure`: a listener retried behind
//! the start is bound after the dial. A client takes the first peer that answers, so it is given
//! none of these.
//!
//! The socket answers nothing, so zenohd gives each dial up after its open timeout and dials again
//! (`zenoh/src/net/runtime/orchestrator.rs` @ `async fn peers_connector_retry(`). [`Dialled`] keeps the
//! socket for as long as zenohd runs: a port let go could be taken by another test's listener, which
//! zenohd would then join.

use std::io::ErrorKind;
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::process::{Child, Command};

use crate::stall::until;

/// A socket for a child to dial once its own listeners are open.
pub struct DialBack {
    listener: TcpListener,
}

/// The socket a child dialled. Held until the child has ended: a field of what kills the child is
/// dropped after it.
#[must_use = "the child dials this socket again for as long as it runs"]
pub struct Dialled {
    _first: TcpStream,
    _listener: TcpListener,
}

impl DialBack {
    /// A listener of the loopback on a port the kernel chose.
    pub fn open() -> DialBack {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a loopback listener");
        listener
            .set_nonblocking(true)
            .expect("a listener that does not block");
        DialBack { listener }
    }

    /// The endpoint to hand the child as one more peer: zenohd's `-e`, which replaces the
    /// `connect/endpoints` of a `--config` file, so a file that names peers names this one too.
    pub fn locator(&self) -> String {
        let addr = self.listener.local_addr().expect("the listener's address");
        format!("tcp/{addr}")
    }

    /// Returns once `child` dialled. A child that ended without it fails the test with its exit
    /// status, and one that neither dials nor ends is a stall.
    #[track_caller]
    pub fn wait(self, label: &str, child: &mut Child) -> Dialled {
        let first = until(
            format!("{label} to dial back, its listeners open"),
            || match self.listener.accept() {
                Ok((stream, _)) => Some(stream),
                Err(e) if e.kind() == ErrorKind::WouldBlock => {
                    if let Some(status) = child.try_wait().expect("the child's state") {
                        panic!("{label} ended before its listeners were open: {status}");
                    }
                    None
                }
                Err(e) => panic!("the socket {label} dials: {e}"),
            },
        );
        Dialled {
            _first: first,
            _listener: self.listener,
        }
    }
}

/// A stock zenoh process whose listeners are open, killed when dropped.
pub struct UpChild {
    child: Child,
    // Dropped after the child is reaped, which `Drop` does before any field goes.
    _dialled: Option<Dialled>,
}

impl UpChild {
    /// The process, for a test that reads its state or its output.
    pub fn child_mut(&mut self) -> &mut Child {
        &mut self.child
    }
}

impl Drop for UpChild {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Start `command`, a zenohd or a stock example that takes its `-e`, and return once the listeners
/// it was told of are open. One that ends first, or never opens them, fails the test.
#[track_caller]
pub fn spawn_up(label: &str, command: &mut Command) -> UpChild {
    let back = DialBack::open();
    let child = command
        .arg("-e")
        .arg(back.locator())
        .spawn()
        .unwrap_or_else(|e| panic!("spawn {label}: {e}"));
    let mut up = UpChild {
        child,
        _dialled: None,
    };
    up._dialled = Some(back.wait(label, &mut up.child));
    up
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Stdio;

    /// This test binary, listing its tests: a program every host has, which ends at once.
    fn ends_at_once() -> Child {
        Command::new(std::env::current_exe().expect("this test binary"))
            .arg("--list")
            .stdout(Stdio::null())
            .spawn()
            .expect("the test binary starts")
    }

    #[test]
    fn a_dial_that_arrived_is_taken_though_the_child_has_ended() {
        let back = DialBack::open();
        let addr = back.listener.local_addr().unwrap();
        assert_eq!(back.locator(), format!("tcp/127.0.0.1:{}", addr.port()));
        let _dial = TcpStream::connect(addr).expect("the socket accepts");
        let mut child = ends_at_once();
        child.wait().expect("the child ends");
        let held = back.wait("the child", &mut child);
        // Held, the socket takes the next dial too.
        TcpStream::connect(addr).expect("the socket is kept");
        drop(held);
    }

    #[test]
    #[should_panic(expected = "the child ended before its listeners were open")]
    fn a_child_that_ends_without_a_dial_fails_the_wait() {
        let mut child = ends_at_once();
        let _ = DialBack::open().wait("the child", &mut child);
    }

    /// The test harness refuses the `-e` it is handed and ends, as a zenohd refused its port does.
    #[test]
    #[should_panic(expected = "the harness ended before its listeners were open")]
    fn a_process_that_ends_at_its_start_is_not_up() {
        let mut command = Command::new(std::env::current_exe().expect("this test binary"));
        command.stdout(Stdio::null()).stderr(Stdio::null());
        spawn_up("the harness", &mut command);
    }
}
