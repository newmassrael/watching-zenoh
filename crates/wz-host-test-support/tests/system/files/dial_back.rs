// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! When a process is read as up (`wz_host_test_support::dial_back`): the socket a child dials and
//! the child's end are the host's to answer. Every child here ends of itself.

use std::net::{SocketAddr, TcpStream};
use std::process::{Child, Command, Stdio};

use wz_host_test_support::dial_back::{spawn_up, DialBack};

/// This test binary: a program every host has.
fn this_binary() -> Command {
    let mut command = Command::new(std::env::current_exe().expect("this test binary"));
    command.stdout(Stdio::null()).stderr(Stdio::null());
    command
}

/// A child that lists the tests of this binary and ends at once.
fn ends_at_once() -> Child {
    let mut command = this_binary();
    command.arg("--list");
    command.spawn().expect("the test binary starts")
}

/// The dial is read before the child's end, so one that dialled and went is up. Turned red by a wait
/// that asks for the child first, or one that lets the socket go with the dial it took.
#[test]
fn a_dial_that_arrived_is_taken_though_the_child_has_ended() {
    let back = DialBack::open();
    let locator = back.locator();
    let addr = locator.strip_prefix("tcp/").expect("a tcp locator");
    let addr: SocketAddr = addr.parse().expect("an address in numbers");
    assert!(addr.ip().is_loopback(), "{locator}");
    let _dial = TcpStream::connect(addr).expect("the socket accepts");
    let mut child = ends_at_once();
    child.wait().expect("the child ends");
    let held = back.wait("the child", &mut child);
    TcpStream::connect(addr).expect("held, the socket takes the next dial too");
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
    spawn_up("the harness", &mut this_binary());
}
