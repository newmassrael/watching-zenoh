// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The end of a session's open, told to a test that plays the peer the session dials: a bare
//! listener that waits in `accept` for the session's dial.

use std::net::TcpStream;
use std::sync::mpsc::Sender;

use wz_capi_pico::{ZResult, Z_OK};

/// The end of an open, however it ends: what it answered, or none for a thread that panicked
/// before, told to the listening side as this is dropped, and then, for an open that did not
/// come up, a connection to the listener of its own, so an accept still waiting for the
/// session's dial returns and reads that the open ended rather than waiting on a dial that never
/// comes. An open that came up dialled, so the listener waits for nothing of its end.
pub struct OpenerEnd {
    pub told: Sender<Option<ZResult>>,
    /// The listener's port at `127.0.0.1`.
    pub port: u16,
    pub answer: Option<ZResult>,
}

impl Drop for OpenerEnd {
    fn drop(&mut self) {
        let _ = self.told.send(self.answer);
        if self.answer != Some(Z_OK) {
            // Refused once the listener is gone, after it read the handshake: nothing waits then.
            let _ = TcpStream::connect(("127.0.0.1", self.port));
        }
    }
}
