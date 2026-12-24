// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session of the test's own with a run of the demo, over the link one of the two dialled.
//!
//! It announces a lease of an hour, so a run that hears nothing from a test the host holds back
//! keeps the session: what ends one is what a test does.

use std::net::TcpStream;

use tokio::runtime::Runtime;
use wz::runtime_tokio::runtime_impl::TokioTime;
use wz::runtime_tokio::session_glue::{SessionInitParams, WhatAmI};
use wz::runtime_tokio::session_open::{
    accept_and_open_session, DialedLink, OpenError, OpenedSession, DEFAULT_OPEN_TICK_MS,
};
use wz_runtime_tokio_test_support::zenoh_interop_session_init_params;

const HOUR_MS: u64 = 60 * 60 * 1000;

/// An open session with the run.
pub(crate) struct Met {
    // Before the runtime, on which what it still sends goes out.
    opened: OpenedSession,
    runtime: Runtime,
}

fn node(whatami: WhatAmI, zid: u8) -> SessionInitParams {
    SessionInitParams {
        lease_ms: HOUR_MS,
        ..zenoh_interop_session_init_params(whatami, [zid])
    }
}

/// A runtime whose worker writes what a session sends while the test does something else.
fn runtime() -> Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .expect("a runtime for the session")
}

impl Met {
    /// The session a run opens over `link`, which it dialled, with a node of the kind `whatami`.
    pub(crate) fn taken_in(link: TcpStream, whatami: WhatAmI) -> Result<Met, OpenError> {
        let runtime = runtime();
        let opened = runtime.block_on(async {
            link.set_nonblocking(true).expect("a link of the runtime's");
            let link = tokio::net::TcpStream::from_std(link).expect("a link of the runtime's");
            accept_and_open_session(
                DialedLink::Tcp(link),
                node(whatami, 0xa1),
                TokioTime::new(),
                None,
                DEFAULT_OPEN_TICK_MS,
            )
            .await
        })?;
        Ok(Met { opened, runtime })
    }

    /// The session a client of zid `zid` opens with a run that listens, over `link`, which the
    /// test dialled.
    #[cfg(all(unix, feature = "unixsock"))]
    pub(crate) fn opened_over(link: std::os::unix::net::UnixStream, zid: u8) -> Met {
        use wz::runtime_tokio::session_open::initiate_and_open_session;

        let runtime = runtime();
        let opened = runtime.block_on(async {
            link.set_nonblocking(true).expect("a link of the runtime's");
            let link = tokio::net::UnixStream::from_std(link).expect("a link of the runtime's");
            initiate_and_open_session(
                DialedLink::Unixsock(link),
                node(WhatAmI::Client, zid),
                TokioTime::new(),
                None,
                DEFAULT_OPEN_TICK_MS,
            )
            .await
            .expect("the run takes the session in")
        });
        Met { opened, runtime }
    }

    /// Where the run told this node it stands: south of the run (1), north of it (0), or nothing.
    #[cfg(feature = "zenoh-config")]
    pub(crate) fn told_bound(&self) -> Option<u8> {
        self.opened
            .actions
            .peer_remote_bound()
            .map(|bound| bound as u8)
    }

    /// End the session, once all it sent has gone out.
    #[cfg(any(unix, feature = "time-hlc"))]
    pub(crate) fn part(self) {
        let Met { opened, runtime } = self;
        runtime.block_on(opened.drain_to_close());
    }

    /// Read the session from here on, with a publisher on `key`.
    #[cfg(feature = "routing-peer")]
    pub(crate) fn publishing(self, key: &str) -> Publishing {
        use std::sync::Arc;
        use wz::runtime_tokio::observer::ApplicationLayerObserver;
        use wz::runtime_tokio::session::{PublishOptions, TokioSession};
        use wz::runtime_tokio::session_glue::{drive_session_until_terminal, SessionTimeouts};
        use wz::runtime_tokio::sync::PlainMutex;

        let Met {
            mut opened,
            runtime,
        } = self;
        let session = TokioSession::new(
            opened.actions.clone(),
            Arc::new(PlainMutex::new(ApplicationLayerObserver::new())),
            Arc::new(opened.clock),
        );
        let publisher = session.declare_publisher(key, PublishOptions::put());
        runtime.spawn(async move {
            let clock = opened.clock;
            drive_session_until_terminal(
                &mut opened.inbound,
                &opened.actions,
                &mut opened.engine,
                None,
                &clock,
                &SessionTimeouts::spec_defaults(),
                |event| session.dispatch_iteration_event(event),
            )
            .await;
        });
        Publishing {
            publisher,
            _runtime: runtime,
        }
    }
}

/// A publisher on a session with a run.
#[cfg(feature = "routing-peer")]
pub(crate) struct Publishing {
    publisher: wz::runtime_tokio::session::Publisher,
    _runtime: Runtime,
}

#[cfg(feature = "routing-peer")]
impl Publishing {
    /// Some once the run declared a subscriber of the publisher's key.
    pub(crate) fn is_asked_for(&self) -> Option<()> {
        self.publisher.get_matching_status().matching.then_some(())
    }
}
