// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Sessions over the `tls/` links of the simulated world, the build's secure channel over the
//! world's streams (`HostTls` of `SimTcpDial`): which certificate each of a session's listeners
//! presents, and when a link told to end at its peer's expiry ends. A handshake is a function of the
//! world's turns, and no verdict reads the host's clock or its keys' bytes.

use std::net::{IpAddr, Ipv4Addr};

use wz_platform::tls_material::{CapiTlsConfig, EndpointTls, SessionTls, TlsRole};
use wz_runtime_coop::group_transport::NoGroups;
use wz_runtime_coop::ip_stack::IpLinks;
use wz_runtime_coop::stream_link::NoDial;
use wz_session_core::WhatAmI;

use super::sim::{SeededEntropy, SetClock, Sim, SimTcpDial, SimUdpSocket, SESSION_HOST};
use super::{client_config, config_zid, tls_material};
use crate::tls::HostTls;
use crate::{ComposedLinks, CoopConfig, EngineHold, OpenError, Session};

/// The world's IP links with their `tls/` links over the secure channel of the build.
type Links = <<<IpLinks<SimUdpSocket, SimTcpDial, NoDial, NoGroups, crate::LinkCount> as ComposedLinks>::WithTls<
    HostTls<SimTcpDial, SetClock>,
> as ComposedLinks>::Closed as ComposedLinks>::Drawing<SeededEntropy>;

type Engine = Session<Links, SetClock>;

/// The host the listeners are on: the address the certificate of [`tls_material`] names.
const LISTENER: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

/// The endpoint of a port the system picks.
const ANY: &str = "tls/127.0.0.1:0";

/// The session `config` opens on `host` of the world over its links and its `tls/` links of `tls`.
fn open(
    sim: &Sim,
    host: IpAddr,
    config: super::Stated,
    tls: &SessionTls,
) -> Result<EngineHold<Engine>, OpenError> {
    let policy = crate::engine::resolve_policy(&config);
    let tls = HostTls::from_session(SimTcpDial::on(host), tls, 10_000, &sim.clock())
        .unwrap_or_else(|_| panic!("the session's TLS"));
    let links = IpLinks::new(host, SimTcpDial::on(host))
        .counted_by::<crate::LinkCount>()
        .with_tls(tls)
        .closed()
        .waited_by_owner()
        .drawing();
    sim.open_over(links, host, config, policy, crate::OpenKeyIds::none())
}

/// A session on [`LISTENER`] that listens on [`ANY`] once for each of `own`, each of its own
/// material, and the endpoints it bound in the order of those rows.
fn listening(sim: &Sim, own: &[&CapiTlsConfig]) -> (EngineHold<Engine>, Vec<String>) {
    let config = client_config()
        .with(|config| CoopConfig {
            whatami: WhatAmI::Peer,
            lease_ms: 60_000,
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(0xa1),
            ..asks
        })
        .listen(vec![ANY.to_owned(); own.len()]);
    let endpoints = own
        .iter()
        .enumerate()
        .map(|(row, tls)| EndpointTls {
            role: TlsRole::Listen,
            row,
            endpoint: ANY.to_owned(),
            tls: tls.try_clone().expect("the heap has room"),
            dials: true,
            handshake_timeout_ms: None,
        })
        .collect();
    let tls = SessionTls {
        session: CapiTlsConfig::default(),
        endpoints,
        ..SessionTls::default()
    };
    let listener = open(sim, LISTENER, config, &tls)
        .unwrap_or_else(|refused| panic!("the listeners open: {refused:?}"));
    let bound = super::listened(&listener);
    assert_eq!(bound.len(), own.len());
    (listener, bound)
}

/// A client named `zid` whose one dial is `endpoint` under `material`.
fn dialling(
    sim: &Sim,
    zid: u8,
    endpoint: &str,
    material: &CapiTlsConfig,
) -> Result<EngineHold<Engine>, OpenError> {
    let config = client_config()
        .with(|config| CoopConfig {
            lease_ms: 60_000,
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(zid),
            ..asks
        })
        .dial(vec![endpoint.to_owned()]);
    let tls = SessionTls {
        session: material.try_clone().expect("the heap has room"),
        ..SessionTls::default()
    };
    open(sim, SESSION_HOST, config, &tls)
}

/// Two listeners of one session at one address, the port of each the system's to pick, each present
/// the certificate of their own row: a dial that trusts one of them opens its link to that one and
/// is refused by the other.
#[test]
fn two_listeners_asked_for_at_port_0_each_present_their_own_certificate() {
    let own = [tls_material(), tls_material()];
    super::sim::each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, bound) = listening(&sim, &[&own[0], &own[1]]);
        let _beside = sim.beside(&listener);
        for (row, endpoint) in bound.iter().enumerate() {
            for (of, material) in own.iter().enumerate() {
                let zid = 0xc0 + u8::try_from(2 * row + of).expect("four dials");
                let opened = dialling(&sim, zid, endpoint, material);
                assert_eq!(
                    opened.is_ok(),
                    of == row,
                    "the listener of row {row}, a dial that trusts {of}"
                );
            }
        }
    });
}

/// A dial whose config closes its links at their peer's expiry
/// (`CapiTlsConfig::close_link_on_expiration`) ends its `tls/` link once the certificate the
/// listener presented is no longer valid, and not before, and its session, which dials no other,
/// ends with it. CONTROL: a dial of the same listener under the same material that was not told
/// outlives the certificate, as upstream's does by default. The wall clock is the simulation's, which
/// moves by the sleep the test makes beside each move of the world's clock.
#[cfg(all(
    feature = "link-expiry",
    feature = "model",
    not(feature = "tls-mbedtls")
))]
#[test]
fn a_dial_told_to_close_at_expiry_ends_its_tls_link_when_the_listeners_chain_does() {
    use wz_capi_port::SessionDrive;

    /// How long the certificate is still valid as the links open, in seconds.
    const LEFT_SECS: u64 = 30;

    wz_host_sync::model::simulate(|| {
        super::sim::each_seed(|seed| {
            let now_secs = || {
                wz_host_sync::wall_clock()
                    .expect("the simulation's wall clock")
                    .0
            };
            let ends_at = now_secs() + LEFT_SECS;
            let material = super::tls_material_ending(Some(ends_at));
            let closing = CapiTlsConfig {
                close_link_on_expiration: true,
                ..material.try_clone().expect("the heap has room")
            };
            let sim = Sim::new(seed);
            let (listener, bound) = listening(&sim, &[&material]);
            let _listens = sim.beside(&listener);
            let dial = |zid, material| {
                dialling(&sim, zid, &bound[0], material)
                    .unwrap_or_else(|refused| panic!("the dial opens: {refused:?}"))
            };
            let (kept, told) = (dial(0xc1, &material), dial(0xc2, &closing));
            let _steps = (sim.beside(&kept), sim.beside(&told));
            loop {
                sim.turns_to_rest();
                let ended = SessionDrive::is_closed(&*told);
                assert_eq!(
                    ended,
                    now_secs() >= ends_at,
                    "at {} of {ends_at}",
                    now_secs()
                );
                assert!(!SessionDrive::is_closed(&*kept), "CONTROL");
                if ended {
                    break;
                }
                wz_host_sync::sleep_ms(1_000);
                sim.advance_ms(1_000);
            }
        });
    });
}
