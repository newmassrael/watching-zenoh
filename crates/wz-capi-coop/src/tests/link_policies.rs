// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session tells its links of the policies of its links it opened with: under each policy
//! on its links make their extension, and under the policy off they do as zenoh-pico's links do.
//! `dial-in-flight`: a stream dial is left under way, or connects and waits in the call that
//! begins it. `dial-address-reader`: a dial reads the address its endpoint writes with wz's reader,
//! or hands the resolver every host. `link-interfaces`: a link keeps no more of the interfaces its
//! stack names than the process's runtime lends. `handshake-sieve`: a stream link reads a handshake
//! message longer than its buffer through, or ends on it. And, under every policy, the time the
//! session gives one endpoint, which bounds a dial made in the call that begins it.

use std::sync::{Arc, Mutex};

use wz_runtime_coop::link_cells::CountKind;
use wz_runtime_coop::session_drive::{BodyPlace, Locator, SessionLinks};
use wz_runtime_posix::host;
#[cfg(feature = "dial-address-reader")]
use wz_session_core::policy::DialAddressReader;
#[cfg(feature = "dial-in-flight")]
use wz_session_core::policy::DialInFlight;
#[cfg(feature = "handshake-sieve")]
use wz_session_core::policy::HandshakeSieve;
use wz_session_core::policy::SessionPolicy;
use wz_session_core::transport_refusal::LinkOpenError;

use super::{client_config, host_links, HostLinks, LOOPBACK};
use crate::{CoopConfig, LinkCount, OpenError, Session};

/// What a session told its links of each policy, in the order told.
#[derive(Debug, Default, Clone)]
struct Heard {
    #[cfg(feature = "dial-in-flight")]
    dials_in_flight: Vec<bool>,
    #[cfg(feature = "dial-address-reader")]
    reads_dial_addresses: Vec<bool>,
    #[cfg(feature = "link-interfaces")]
    interfaces: Vec<wz_session_core::link::InterfaceBounds>,
    #[cfg(feature = "handshake-sieve")]
    reads_through: Vec<bool>,
    dial_waits: Vec<u64>,
}

/// The host's links, whose every dial is refused at once, keeping what the session tells them.
struct Told {
    inner: HostLinks,
    heard: Arc<Mutex<Heard>>,
}

impl crate::LinksEntropy for Told {
    type Source = <HostLinks as crate::LinksEntropy>::Source;
}

impl SessionLinks<LinkCount> for Told {
    type Body = <HostLinks as SessionLinks<LinkCount>>::Body;

    type Pump = <HostLinks as SessionLinks<LinkCount>>::Pump;

    type Dial = <HostLinks as SessionLinks<LinkCount>>::Dial;

    type Group = <HostLinks as SessionLinks<LinkCount>>::Group;

    type Listener = <HostLinks as SessionLinks<LinkCount>>::Listener;

    type Waits = <HostLinks as SessionLinks<LinkCount>>::Waits;

    fn waits(&self) -> Self::Waits {
        self.inner.waits()
    }

    fn open_acceptor_in(
        &self,
        port: u16,
        place: &mut dyn BodyPlace<Self::Body>,
    ) -> Result<(), LinkOpenError> {
        self.inner.open_acceptor_in(port, place)
    }

    fn lend_buffers(&mut self, tables: <LinkCount as CountKind>::Buffers) {
        self.inner.lend_buffers(tables);
    }

    const LINK_CELL_BYTES: usize = <HostLinks as SessionLinks<LinkCount>>::LINK_CELL_BYTES;

    const LINKS_TAKE_CELLS: bool = <HostLinks as SessionLinks<LinkCount>>::LINKS_TAKE_CELLS;

    fn link_cell_bytes(&self) -> usize {
        self.inner.link_cell_bytes()
    }

    fn lend_cells(&mut self, cells: <LinkCount as CountKind>::Cells) {
        self.inner.lend_cells(cells);
    }

    fn link_cells(&self) -> <LinkCount as CountKind>::Cells {
        self.inner.link_cells()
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

    fn hold_dials_to(&mut self, wait_ms: u64) {
        self.heard
            .lock()
            .expect("what was told")
            .dial_waits
            .push(wait_ms);
        self.inner.hold_dials_to(wait_ms);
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

    #[cfg(feature = "handshake-sieve")]
    fn read_handshakes_through(&mut self, through: bool) {
        self.heard
            .lock()
            .expect("what was told")
            .reads_through
            .push(through);
        self.inner.read_handshakes_through(through);
    }

    #[cfg(feature = "link-interfaces")]
    fn hold_interfaces_to(&mut self, bounds: wz_session_core::link::InterfaceBounds) {
        self.heard
            .lock()
            .expect("what was told")
            .interfaces
            .push(bounds);
        self.inner.hold_interfaces_to(bounds);
    }

    fn open_initiator_in(
        &self,
        _to: Locator,
        _: &mut dyn BodyPlace<Self::Body>,
    ) -> Result<(), LinkOpenError> {
        Err(LinkOpenError::Refused)
    }
}

/// What a session opened under `policy` told its links; its one endpoint is refused, which ends
/// the open after the links were told.
fn told_under(policy: SessionPolicy) -> Heard {
    told_with(policy, client_config())
}

/// [`told_under`] for a session opened with `config`, its endpoints aside.
fn told_with(policy: SessionPolicy, config: crate::tests::Stated) -> Heard {
    let heard = Arc::new(Mutex::new(Heard::default()));
    let links = Told {
        inner: host_links(LOOPBACK, host::TcpDial::DEFAULT).waited_by_owner(),
        heard: heard.clone(),
    };
    let refused = Session::<_, _>::open_stated_under(
        links,
        host::Clock,
        host::Entropy,
        config.dial(["tcp/127.0.0.1:1"]),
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

/// A session tells its links, once and before it dials, the `handshake-sieve` policy it opened
/// with: on, a stream link reads a handshake message longer than its buffer through; off, the
/// default, it ends on one as zenoh-pico's link does. The build carries the capability, so both
/// values are selected. Turned red by an open that tells its links nothing (the links read every
/// long handshake through whatever the policy), or tells them anything but the policy.
#[cfg(feature = "handshake-sieve")]
#[test]
fn a_session_tells_its_links_to_read_long_handshakes_through_only_under_its_policy() {
    assert_eq!(
        told_under(SessionPolicy::defaults()).reads_through,
        [SessionPolicy::defaults().handshake_sieve()],
        "the build's default"
    );
    for (value, through) in [(HandshakeSieve::On, true), (HandshakeSieve::Off, false)] {
        let mut policy = SessionPolicy::defaults();
        policy
            .select_handshake_sieve(value)
            .expect("a build carrying handshake-sieve admits both values");
        assert_eq!(told_under(policy).reads_through, [through], "{value:?}");
    }
}

/// A session tells its links, once and before it dials, the bounds the process's runtime lends a
/// link of the interfaces its stack names (`CoopConfig::process_rows`): the build's for a session
/// whose process states none, and the lowered ones a process lends. Turned red by an open that
/// tells its links nothing (the links keep the build's bounds whatever the process lends), or
/// tells them the build's in place of its rows'.
#[cfg(feature = "link-interfaces")]
#[test]
fn a_session_tells_its_links_the_interface_bounds_its_process_lends() {
    use wz_session_core::link::InterfaceBounds;
    use wz_session_core::process_limits::ProcessRows;
    assert_eq!(
        told_under(SessionPolicy::defaults()).interfaces,
        [InterfaceBounds::BUILD],
        "a process that states none"
    );
    let lent = ProcessRows {
        link_interfaces: 1,
        link_interface_name_bytes: 8,
        ..ProcessRows::BUILD
    };
    let config = client_config().with(|config| CoopConfig {
        process_rows: lent,
        ..config
    });
    assert_eq!(
        told_with(SessionPolicy::defaults(), config).interfaces,
        [InterfaceBounds {
            count: 1,
            name_bytes: 8
        }]
    );
}

/// A session tells its links, once and before it dials, the time it gives one endpoint
/// (`CoopConfig::open_timeout_ms`), the longest a dial made in the call that begins it waits for
/// its connection, so a host that drops the dial holds the open that long and not for the stack's
/// own time to give up, minutes. Turned red by an open that tells its links nothing, or tells them
/// a time other than its own.
#[test]
fn a_session_holds_its_links_dials_to_the_time_it_gives_an_endpoint() {
    let given = client_config().open_timeout_ms;
    assert_eq!(
        told_under(SessionPolicy::defaults()).dial_waits,
        [given],
        "the open's own time"
    );
    let config = client_config().with(|config| CoopConfig {
        open_timeout_ms: given.saturating_add(1_234),
        ..config
    });
    assert_eq!(
        told_with(SessionPolicy::defaults(), config).dial_waits,
        [given.saturating_add(1_234)]
    );
}
