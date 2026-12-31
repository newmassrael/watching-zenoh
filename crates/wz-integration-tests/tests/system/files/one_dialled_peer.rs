// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A test as the one peer a program dials: it answers the handshake, so the session is up when the
//! program's open returns and nothing is on the link but what the test put there. What it waits for
//! is the program's own, its dial and its end.

use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, ExitStatus, Stdio};

use wz_host_test_support::stall::until;
use wz_session_wire_fixtures::{craft_initack_wire_with_caps, craft_openack_wire_with_lease};

/// The resolutions of a session's numbers and request ids (2 and 2, as an InitAck packs them) and
/// the batch size the peer states: no more than either library asks for, which both refuse.
pub const SN_RES: u8 = 2 | (2 << 2);
pub const BATCH: u16 = 1024;
/// The lease the peer states: longer than any run here is, so no session ends for its silence.
pub const LEASE_MS: u32 = 600_000;

/// Write `message` to a stream link behind its two bytes of length.
pub fn send(link: &mut TcpStream, message: &[u8]) {
    let len = u16::try_from(message.len()).expect("a message of two bytes of length");
    let framed = [&len.to_le_bytes()[..], message].concat();
    link.write_all(&framed).expect("the message is written");
}

/// Read one message of a stream link.
pub fn read_message(link: &mut TcpStream) -> Vec<u8> {
    let mut len = [0; 2];
    link.read_exact(&mut len).expect("the length of a message");
    let mut message = vec![0; usize::from(u16::from_le_bytes(len))];
    link.read_exact(&mut message).expect("the message");
    message
}

/// Read one message of a stream link and answer it with `reply`.
pub fn answer(link: &mut TcpStream, reply: &[u8]) {
    read_message(link);
    send(link, reply);
}

/// The dial that has reached `listener`, blocking as the test reads and writes it, or none yet.
pub fn dialled(listener: &TcpListener) -> Option<TcpStream> {
    listener
        .set_nonblocking(true)
        .expect("a listener that is asked");
    match listener.accept() {
        Ok((link, _)) => {
            link.set_nonblocking(false).expect("a link that blocks");
            Some(link)
        }
        Err(why) if why.kind() == ErrorKind::WouldBlock => None,
        Err(why) => panic!("the listener takes no dial: {why}"),
    }
}

/// The dial of `program` to `listener`; the end of a program that never dialled is the error.
pub fn dial_of(program: &mut Child, listener: &TcpListener) -> Result<TcpStream, ExitStatus> {
    until("the program's dial, or its end", || {
        dialled(listener).map(Ok).or_else(|| {
            let ended = program
                .try_wait()
                .expect("the program is this test's child");
            ended.map(Err)
        })
    })
}

/// The link of the session `program` opens to `listener`: its dial, and its handshake answered. The
/// end of a program that never dialled is the error.
pub fn session_of(program: &mut Child, listener: &TcpListener) -> Result<TcpStream, ExitStatus> {
    let mut link = dial_of(program, listener)?;
    answer(
        &mut link,
        &craft_initack_wire_with_caps(&[0xC0, 0x01], SN_RES, BATCH),
    );
    answer(&mut link, &craft_openack_wire_with_lease(0, LEASE_MS));
    Ok(link)
}

/// What the ended `program` printed.
pub fn printed(program: &mut Child) -> String {
    let mut stdout = String::new();
    program
        .stdout
        .take()
        .expect("its output is piped")
        .read_to_string(&mut stdout)
        .expect("its output is text");
    stdout
}

/// Run the program `dialling` makes of this test's address to its end, with this test as the peer it
/// dials, which answers the handshake and says nothing more: its exit, what it printed, and what its
/// session said to the peer once open. A program that ends without dialling fails here with what it
/// said.
pub fn run_dialling(dialling: impl FnOnce(&str) -> Command) -> (ExitStatus, String, Vec<u8>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a listener of the kernel's port");
    let address = listener.local_addr().expect("the port the kernel chose");
    let mut command = dialling(&address.to_string());
    let mut program = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap_or_else(|why| panic!("{command:?} did not run: {why}"));
    let mut link = session_of(&mut program, &listener).unwrap_or_else(|status| {
        panic!(
            "{command:?} ended ({status}) and never dialled, and said:\n{}",
            printed(&mut program)
        )
    });
    // The link is held to the program's end: one that closed first would leave the session no node.
    // The end is asked for before the link is read, so the last read has all the program said.
    link.set_nonblocking(true).expect("a link that is asked");
    let mut said = Vec::new();
    let status = until("the program's end", || {
        let ended = program
            .try_wait()
            .expect("the program is this test's child");
        // A program that is done may reset the link: what it said before is all there is.
        let _ = link.read_to_end(&mut said);
        ended
    });
    drop(link);
    (status, printed(&mut program), said)
}

/// A program that ends before it dials ends the wait for its dial and fails the run by name. Turned
/// red, as a run that says it waits and never ends, by a wait for the dial alone.
#[test]
#[should_panic(expected = "never dialled")]
fn a_program_that_ends_before_it_dials_fails_the_run() {
    run_dialling(|_| Command::new("false"));
}
