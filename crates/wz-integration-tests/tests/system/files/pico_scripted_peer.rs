// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The peer of a pico program that a test is itself: it holds the listener the program dials and
//! answers the handshake, so the session is up when the program's open returns and nothing is on the
//! link but what the test put there. One program is compiled once for each library.

use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, ExitStatus};

use wz_host_test_support::stall::until;
use wz_integration_tests::common::{compile_pico_source, zenoh_pico_include_dirs};
use wz_session_wire_fixtures::craft_initack_wire_with_caps;

/// The resolutions of a session's numbers and request ids (2 and 2, as an InitAck packs them) and
/// the batch size the peer states: no more than either library asks for, which both refuse.
const SN_RES: u8 = 2 | (2 << 2);
const BATCH: u16 = 1024;

/// Write `message` to a stream link behind its two bytes of length.
pub(super) fn send(link: &mut TcpStream, message: &[u8]) {
    let len = u16::try_from(message.len()).expect("a message of two bytes of length");
    let framed = [&len.to_le_bytes()[..], message].concat();
    link.write_all(&framed).expect("the message is written");
}

/// Read one message of a stream link and answer it with `reply`.
fn answer(link: &mut TcpStream, reply: &[u8]) {
    let mut len = [0; 2];
    link.read_exact(&mut len).expect("the length of a message");
    let mut message = vec![0; usize::from(u16::from_le_bytes(len))];
    link.read_exact(&mut message).expect("the message");
    send(link, reply);
}

/// The dial that has reached `listener`, blocking as the test reads and writes it, or none yet.
fn dialled(listener: &TcpListener) -> Option<TcpStream> {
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

/// The link of the session `program` opens to `listener`: its dial, its InitSyn answered, and its
/// OpenSyn answered with `open_ack`. The end of a program that never dialled is the error.
pub(super) fn session_of(
    program: &mut Child,
    listener: &TcpListener,
    open_ack: &[u8],
) -> Result<TcpStream, ExitStatus> {
    let mut link = until("the program's dial, or its end", || {
        dialled(listener).map(Ok).or_else(|| {
            let ended = program
                .try_wait()
                .expect("the program is this test's child");
            ended.map(Err)
        })
    })?;
    answer(
        &mut link,
        &craft_initack_wire_with_caps(&[0xC0, 0x01], SN_RES, BATCH),
    );
    answer(&mut link, open_ack);
    Ok(link)
}

/// The program `source`, named `name`, compiled against the library `library` of `libdir`, in a
/// directory of its own in `dir`.
pub(super) fn compiled(
    dir: &Path,
    name: &str,
    source: &str,
    libdir: &Path,
    library: &str,
) -> PathBuf {
    let dir = dir.join(library);
    std::fs::create_dir_all(&dir).expect("the build directory of one library");
    let src = dir.join(format!("{name}.c"));
    std::fs::write(&src, source).expect("write the program's source");
    compile_pico_source(&src, &dir, &zenoh_pico_include_dirs(), libdir, library)
        .unwrap_or_else(|diag| panic!("{name} does not link against {library}\n{diag}"))
}
