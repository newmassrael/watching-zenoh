// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session tells its links of the `tx-stream-owed` policy it opened with: its stream links
//! keep what their streams did not take only under the policy on, and write each frame whole, as
//! zenoh-pico's link write does, under the policy off.

use std::sync::{Arc, Mutex};

use wz_runtime_coop::link_cells::CountKind;
use wz_runtime_coop::session_drive::{LinkOpenError, Locator, OpenedLink, SessionLinks};
use wz_runtime_posix::stream::PosixTcpDial;
use wz_runtime_posix::{PosixClock, PosixEntropy};
use wz_session_core::policy::{SessionPolicy, TxStreamOwed};

use super::{client_config, host_links, PosixLinks, LOOPBACK};
use crate::{CoopConfig, CoopEngine, LinkCount, OpenError};

/// The host's links, whose every dial is refused at once, keeping each answer the session tells
/// them of their stream links.
struct Told {
    inner: PosixLinks,
    told: Arc<Mutex<Vec<bool>>>,
}

impl SessionLinks<LinkCount> for Told {
    type Pump = <PosixLinks as SessionLinks<LinkCount>>::Pump;

    type Dial = <PosixLinks as SessionLinks<LinkCount>>::Dial;

    type Group = <PosixLinks as SessionLinks<LinkCount>>::Group;

    type Listener = <PosixLinks as SessionLinks<LinkCount>>::Listener;

    type Waits = <PosixLinks as SessionLinks<LinkCount>>::Waits;

    fn waits(&self) -> Self::Waits {
        self.inner.waits()
    }

    fn open_acceptor(&self, port: u16) -> Result<OpenedLink<Self::Pump, LinkCount>, LinkOpenError> {
        self.inner.open_acceptor(port)
    }

    fn lend_buffers(&mut self, tables: <LinkCount as CountKind>::Buffers) {
        self.inner.lend_buffers(tables);
    }

    const LINK_CELL_BYTES: usize = <PosixLinks as SessionLinks<LinkCount>>::LINK_CELL_BYTES;

    fn link_cell_bytes(&self) -> usize {
        self.inner.link_cell_bytes()
    }

    fn lend_cells(&mut self, cells: <LinkCount as CountKind>::Cells) {
        self.inner.lend_cells(cells);
    }

    fn owe_streams(&mut self, owes: bool) {
        self.told.lock().expect("the answers told").push(owes);
        self.inner.owe_streams(owes);
    }

    fn open_initiator(
        &self,
        _to: Locator,
    ) -> Result<OpenedLink<Self::Pump, LinkCount>, LinkOpenError> {
        Err(LinkOpenError::Refused)
    }
}

/// What a session opened under `policy` told its links of their stream links, in order; its one
/// endpoint is refused, which ends the open after the links were told.
fn told_under(policy: SessionPolicy) -> Vec<bool> {
    let told = Arc::new(Mutex::new(Vec::new()));
    let links = Told {
        inner: host_links(LOOPBACK, PosixTcpDial).waited_by_owner(),
        told: told.clone(),
    };
    let refused = CoopEngine::open_with_policy(
        links,
        PosixClock,
        PosixEntropy,
        CoopConfig {
            endpoints: vec!["tcp/127.0.0.1:1".into()],
            ..client_config()
        },
        policy,
    )
    .err();
    assert!(
        matches!(refused, Some(OpenError::Unreachable(_))),
        "every dial is refused: {refused:?}"
    );
    let answers = told.lock().expect("the answers told").clone();
    answers
}

/// A session tells its links, once and before it dials, the `tx-stream-owed` policy it opened
/// with: on, its stream links keep what their streams did not take; off, the default, they write
/// each frame whole. A value outside the build's domain has nothing to select. Turned red by an
/// open that tells its links nothing (the links keep what they owe whatever the policy), or tells
/// them anything but the policy.
#[test]
fn a_session_tells_its_links_to_keep_what_their_streams_did_not_take_only_under_its_policy() {
    assert_eq!(
        told_under(SessionPolicy::defaults()),
        [SessionPolicy::defaults().tx_stream_owed()],
        "the build's default"
    );
    for (value, owes) in [(TxStreamOwed::On, true), (TxStreamOwed::Off, false)] {
        let mut policy = SessionPolicy::defaults();
        if policy.select_tx_stream_owed(value).is_err() {
            continue;
        }
        assert_eq!(told_under(policy), [owes], "{value:?}");
    }
}
