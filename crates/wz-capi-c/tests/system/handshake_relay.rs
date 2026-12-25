// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A relay a node is pointed at in place of the listener it is to reach, which says of each connection
//! what the listener answered: an `OpenAck`, which admits the node, or the end of the link with none.
//! That a listener refuses is then an event of the link and no time in which nothing came.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};

use wz_host_test_support::dial_back::UpChild;
use wz_host_test_support::stall::until;

/// The id of an `Open` in the low bits of its header, and the flag of the one that answers.
const OPEN: u8 = 0x02;
const ANSWERS: u8 = 0x20;

/// The relay, which stands until the test program ends.
pub(crate) struct HandshakeRelay {
    locator: String,
    admitted: Receiver<bool>,
}

impl HandshakeRelay {
    /// A relay to the listener at the socket `listener`.
    pub(crate) fn to(listener: &Path) -> Self {
        let dialled = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a loopback listener");
        let locator = format!("tcp/{}", dialled.local_addr().expect("its address"));
        let (says, admitted) = channel();
        let listener = listener.to_owned();
        std::thread::spawn(move || relay(&dialled, &listener, &says));
        Self { locator, admitted }
    }

    /// Where the node dials.
    pub(crate) fn locator(&self) -> &str {
        &self.locator
    }

    /// Whether the listener admits the next connection of `dialler`, once it answered it. A dialler
    /// that ended first fails the test.
    #[track_caller]
    pub(crate) fn admits(&self, what: &str, dialler: &mut UpChild) -> bool {
        until(format_args!("the listener's answer to {what}"), || {
            let answer = self.admitted.try_recv().ok();
            if answer.is_none() {
                let ended = dialler.child_mut().try_wait().expect("the dialler's state");
                assert!(ended.is_none(), "{what} ended: {ended:?}");
            }
            answer
        })
    }

    /// As [`Self::admits`], of a connection whose dial is over.
    #[track_caller]
    pub(crate) fn admitted(&self, what: &str) -> bool {
        until(format_args!("the listener's answer to {what}"), || {
            self.admitted.try_recv().ok()
        })
    }
}

/// Carry each connection of `dialled` to `listener`, one after the other, until either is gone.
fn relay(dialled: &TcpListener, listener: &PathBuf, says: &Sender<bool>) {
    while let Ok((dialler, _)) = dialled.accept() {
        let Ok(listener) = UnixStream::connect(listener) else {
            return;
        };
        std::thread::scope(|scope| {
            scope.spawn(|| {
                // An end that is gone ends the copy, which the other end is told of.
                let _ = io::copy(&mut &dialler, &mut &listener);
                let _ = listener.shutdown(Shutdown::Write);
            });
            let mut admitted = false;
            let _ = carry(&mut &listener, &mut &dialler, |batch| {
                let opens = batch
                    .first()
                    .is_some_and(|header| header & 0x3f == OPEN | ANSWERS);
                if opens && !admitted {
                    admitted = true;
                    let _ = says.send(true);
                }
            });
            if !admitted {
                let _ = says.send(false);
            }
            let _ = listener.shutdown(Shutdown::Both);
            let _ = TcpStream::shutdown(&dialler, Shutdown::Both);
        });
    }
}

/// Carry the batches of `from` to `to`, each under its length, and hand each to `seen` first, until
/// either end is gone.
fn carry(from: &mut impl Read, to: &mut impl Write, mut seen: impl FnMut(&[u8])) -> io::Result<()> {
    loop {
        let mut len = [0; 2];
        from.read_exact(&mut len)?;
        let mut batch = vec![0; u16::from_le_bytes(len).into()];
        from.read_exact(&mut batch)?;
        seen(&batch);
        to.write_all(&len)?;
        to.write_all(&batch)?;
    }
}
