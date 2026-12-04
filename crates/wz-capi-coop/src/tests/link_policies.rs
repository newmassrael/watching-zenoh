// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session tells its links of the policies of its links it opened with: under each policy
//! on its links make their extension, and under the policy off they do as zenoh-pico's links do.
//! `tx-stream-owed`: a stream link keeps what its stream did not take, or writes each frame whole.
//! `dial-in-flight`: a stream dial is left under way, or connects and waits in the call that
//! begins it. `dial-address-reader`: a dial reads the address its endpoint writes with wz's reader,
//! or hands the resolver every host.

use std::sync::{Arc, Mutex};

use wz_runtime_coop::link_cells::CountKind;
use wz_runtime_coop::session_drive::{LinkOpenError, Locator, OpenedLink, SessionLinks};
use wz_runtime_posix::stream::PosixTcpDial;
use wz_runtime_posix::{PosixClock, PosixEntropy};
#[cfg(feature = "dial-address-reader")]
use wz_session_core::policy::DialAddressReader;
#[cfg(feature = "dial-in-flight")]
use wz_session_core::policy::DialInFlight;
use wz_session_core::policy::SessionPolicy;
#[cfg(feature = "tx-stream-owed")]
use wz_session_core::policy::TxStreamOwed;

use super::{client_config, host_links, PosixLinks, LOOPBACK};
use crate::{CoopConfig, CoopEngine, LinkCount, OpenError};

/// What a session told its links of each policy, in the order told.
#[derive(Debug, Default, Clone)]
struct Heard {
    #[cfg(feature = "tx-stream-owed")]
    owes_streams: Vec<bool>,
    #[cfg(feature = "dial-in-flight")]
    dials_in_flight: Vec<bool>,
    #[cfg(feature = "dial-address-reader")]
    reads_dial_addresses: Vec<bool>,
}

/// The host's links, whose every dial is refused at once, keeping what the session tells them.
struct Told {
    inner: PosixLinks,
    heard: Arc<Mutex<Heard>>,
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

    #[cfg(feature = "tx-stream-owed")]
    fn owe_streams(&mut self, owes: bool) {
        self.heard
            .lock()
            .expect("what was told")
            .owes_streams
            .push(owes);
        self.inner.owe_streams(owes);
    }

    #[cfg(feature = "dial-in-flight")]
    fn dial_in_flight(&mut self, in_flight: bool) {
        self.heard
            .lock()
            .expect("what was told")
            .dials_in_flight
            .push(in_flight);
        self.inner.dial_in_flight(in_flight);
    }

    #[cfg(feature = "dial-address-reader")]
    fn read_dial_addresses(&mut self, reads: bool) {
        self.heard
            .lock()
            .expect("what was told")
            .reads_dial_addresses
            .push(reads);
        self.inner.read_dial_addresses(reads);
    }

    #[cfg(feature = "dial-address-reader")]
    fn reads_dial_addresses(&self) -> bool {
        self.inner.reads_dial_addresses()
    }

    fn open_initiator(
        &self,
        _to: Locator,
    ) -> Result<OpenedLink<Self::Pump, LinkCount>, LinkOpenError> {
        Err(LinkOpenError::Refused)
    }
}

/// What a session opened under `policy` told its links; its one endpoint is refused, which ends
/// the open after the links were told.
fn told_under(policy: SessionPolicy) -> Heard {
    let heard = Arc::new(Mutex::new(Heard::default()));
    let links = Told {
        inner: host_links(LOOPBACK, PosixTcpDial).waited_by_owner(),
        heard: heard.clone(),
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
    let told = heard.lock().expect("what was told").clone();
    told
}

/// A session tells its links, once and before it dials, the `tx-stream-owed` policy it opened
/// with: on, its stream links keep what their streams did not take; off, the default, they write
/// each frame whole. The build carries the capability, so both values are selected. Turned red by
/// an open that tells its links nothing (the links keep what they owe whatever the policy), or
/// tells them anything but the policy.
#[cfg(feature = "tx-stream-owed")]
#[test]
fn a_session_tells_its_links_to_keep_what_their_streams_did_not_take_only_under_its_policy() {
    assert_eq!(
        told_under(SessionPolicy::defaults()).owes_streams,
        [SessionPolicy::defaults().tx_stream_owed()],
        "the build's default"
    );
    for (value, owes) in [(TxStreamOwed::On, true), (TxStreamOwed::Off, false)] {
        let mut policy = SessionPolicy::defaults();
        policy
            .select_tx_stream_owed(value)
            .expect("a build carrying tx-stream-owed admits both values");
        assert_eq!(told_under(policy).owes_streams, [owes], "{value:?}");
    }
}

/// A session tells its links, once and before it dials, the `dial-in-flight` policy it opened
/// with: on, a stream dial is left under way and asked at each step; off, the default, it
/// connects and waits in the call that begins it. The build carries the capability, so both
/// values are selected. Turned red by an open that tells its links nothing (the links leave every
/// dial under way whatever the policy), or tells them anything but the policy.
#[cfg(feature = "dial-in-flight")]
#[test]
fn a_session_tells_its_links_to_leave_their_dials_under_way_only_under_its_policy() {
    assert_eq!(
        told_under(SessionPolicy::defaults()).dials_in_flight,
        [SessionPolicy::defaults().dial_in_flight()],
        "the build's default"
    );
    for (value, in_flight) in [(DialInFlight::On, true), (DialInFlight::Off, false)] {
        let mut policy = SessionPolicy::defaults();
        policy
            .select_dial_in_flight(value)
            .expect("a build carrying dial-in-flight admits both values");
        assert_eq!(told_under(policy).dials_in_flight, [in_flight], "{value:?}");
    }
}

/// A session tells its links, once and before it dials, the `dial-address-reader` policy it
/// opened with: on, a dial reads the address its endpoint writes with wz's reader; off, the
/// default, it hands the resolver every host. The build carries the capability, so both values
/// are selected. Turned red by an open that tells its links nothing (the links read with wz's
/// reader whatever the policy), or tells them anything but the policy.
#[cfg(feature = "dial-address-reader")]
#[test]
fn a_session_tells_its_links_to_read_dial_addresses_only_under_its_policy() {
    assert_eq!(
        told_under(SessionPolicy::defaults()).reads_dial_addresses,
        [SessionPolicy::defaults().dial_address_reader()],
        "the build's default"
    );
    for (value, reads) in [
        (DialAddressReader::On, true),
        (DialAddressReader::Off, false),
    ] {
        let mut policy = SessionPolicy::defaults();
        policy
            .select_dial_address_reader(value)
            .expect("a build carrying dial-address-reader admits both values");
        assert_eq!(
            told_under(policy).reads_dial_addresses,
            [reads],
            "{value:?}"
        );
    }
}
