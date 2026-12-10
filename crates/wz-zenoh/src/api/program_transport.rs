//
// Copyright (c) 2023 ZettaScale Technology
//
// This program and the accompanying materials are made available under the
// terms of the Eclipse Public License 2.0 which is available at
// http://www.eclipse.org/legal/epl-2.0, or the Apache License, Version 2.0
// which is available at https://www.apache.org/licenses/LICENSE-2.0.
//
// SPDX-License-Identifier: EPL-2.0 OR Apache-2.0
//
// Contributors:
//   ZettaScale Zenoh Team, <zenoh@zettascale.tech>
//
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh 1.10.2, file
// src/api/session.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one: what is here is the transport a program supplies to a
// session in place of the system's sockets, a wz-only door; upstream has no file of
// it, and none of it is upstream's.

//! The transport a program supplies to a session in place of the system's sockets
//! (`app-transport`, a wz-only door): the program's calls (`AppPort`), which the session makes
//! to open, write and close each of its links, and the calls the program makes into the transport
//! as its own stack reports each link ([`ProgramTransport`]). A configuration hands it to the
//! open (`Config::set_transport`), and every link of the session is then one of the program's.
//!
//! The transport is the one every ABI makes (`wz_capi_coop::program_port`): the pico ABI's
//! `zext_transport_*` and the zenoh-c ABI's `wz_capi_c_transport_*` make it of a C program's
//! function pointers, and this of a Rust program's port, under the same lock and table.

use std::{fmt, sync::Arc};

use wz_session_core::app_link_table::DatagramFacts;
pub use wz_session_core::app_link_table::{
    AppLinkKind, InboundRefusal, LinkHandle, ProgramEvent, ProgramOpen, ProgramSend,
};
pub use wz_session_core::app_transport::AppPort;
use wz_session_core::app_transport::AppTransport;

/// A transport the program supplies: its port, which the session calls, and the table of its
/// links. A clone is the same transport, so one may carry the links of several sessions, each
/// link held to its own session's bound.
///
/// The session calls the port with no lock of the transport held, from whichever thread turns
/// the session; a call of the program's into the transport copies what it hands in and never
/// waits on the session, so the program may make one from inside a call of its port.
#[derive(Clone)]
pub struct ProgramTransport(Arc<AppTransport>);

impl ProgramTransport {
    /// A transport over `port`, with no link yet. The links it carries are streams: a group or
    /// a datagram locator over it refuses the open by its locator.
    pub fn new(port: impl AppPort + 'static) -> Self {
        Self(Arc::new(wz_capi_coop::program_port::transport_over(
            Box::new(port),
            DatagramFacts::default(),
            None,
        )))
    }

    /// The program hands in `bytes` that arrived on `link`, copied before this returns. A
    /// link that already queues its bound of unread bytes takes none
    /// ([`InboundRefusal::Full`]): the program hands them in again once the port is told the
    /// link was read down (`AppPort::drained`).
    pub fn received(&self, link: LinkHandle, bytes: &[u8]) -> Result<(), InboundRefusal> {
        self.0.received(link, bytes, None)
    }

    /// The program says `event` happened to `link`: the open it was asked for is up, the link
    /// is gone, or a link whose write would block takes bytes again.
    pub fn event(&self, link: LinkHandle, event: ProgramEvent) -> Result<(), InboundRefusal> {
        self.0.event(link, event)
    }

    /// The program accepted a stream on `listener`, whose remote end it names `remote`: the
    /// handle of the new link, which names the stream from here on.
    pub fn accepted(
        &self,
        listener: LinkHandle,
        remote: &str,
    ) -> Result<LinkHandle, InboundRefusal> {
        self.0.accepted(listener, remote)
    }

    /// The transport the session's links are made over, by the engine that carries it.
    #[cfg(all(feature = "engine-coop", not(feature = "engine-tokio")))]
    pub(crate) fn shared(&self) -> &Arc<AppTransport> {
        &self.0
    }
}

impl fmt::Debug for ProgramTransport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProgramTransport").finish_non_exhaustive()
    }
}

/// Two transports are equal when they are the same one: a configuration that hands its clone's
/// transport states the same as the configuration it was cloned from.
impl PartialEq for ProgramTransport {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
