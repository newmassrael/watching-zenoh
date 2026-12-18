// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session in one group on the host's sockets holds of the group: the bytes of each holder
//! of the group's state, and the endpoint the session reads its group by, as its admin space
//! reads it. The bytes are those of the form of one thread that reads its faces' changes
//! (`--no-default-features --features std,group-host,connectivity`), where each change of the
//! declarations is told at once: the line the group's state, held in one row, is held to.

use wz_capi_port::group::{GroupDeclarations, GroupJoin, GroupProfile};
use wz_session_core::policy::SessionPolicy;
use wz_session_core::WhatAmI;

use wz_runtime_coop::ip_stack::IpLinks;
use wz_runtime_coop::stream_link::NoDial;
use wz_runtime_posix::host;

use super::{client_config, config_zid};
use crate::host_group::HostGroups;
use crate::tests::host_links;
use crate::CoopConfig;
use crate::Session;

/// The host's links, joining groups on the host's sockets, as `tests::host_group` holds them.
type Links =
    IpLinks<host::UdpSocket, host::TcpDial, NoDial, HostGroups<host::UdpSocket>, crate::LinkCount>;

/// [`Links`] as the engine reads them.
type ClosedLinks = <Links as crate::ComposedLinks>::Closed;

type Engine = Session<ClosedLinks, host::Clock>;

/// A peer on the loopback's all-hosts group on port 0 reads the endpoint it joined its group by,
/// as written, at the group's row of its config, and none at a row past its groups or once it is
/// closed: what its admin space lists the group's transport by. Turned red by a read that names
/// another endpoint (`GroupEndpoints::endpoint`), one that reads a row the config states none
/// at, or one that reads a closed session.
#[test]
fn a_session_reads_the_endpoint_it_joined_its_group_by() {
    const ENDPOINT: &str = "udp/224.0.0.1:0#iface=lo";
    let policy = SessionPolicy::defaults();
    let config = CoopConfig {
        whatami: WhatAmI::Peer,
        zid: config_zid(1),
        groups: vec![GroupJoin {
            endpoint: ENDPOINT.to_owned(),
            profile: GroupProfile {
                lease_ms: 10_000,
                join_interval_ms: 100,
                max_sessions: None,
                seq_num_res: wz_session_core::policy::SnResolution::Bits32,
                req_id_res: 0x02,
                batch_size: 2_048,
                is_qos: false,
                compression: false,
            },
            is_shm: false,
            declarations: GroupDeclarations::Entities,
            slot: wz_session_core::link_restriction::LinkSlot::group(0),
            loopback: None,
        }],
        ..client_config()
    };
    let links = host_links([0, 0, 0, 0], host::TcpDial::DEFAULT)
        .waited_by_owner()
        .with_groups(HostGroups::<host::UdpSocket>::of_policy(&policy))
        .closed();
    let member = Engine::open_with_policy(links, host::Clock, host::Entropy, config, policy)
        .expect("the peer joins the group on the host's sockets");
    assert_eq!(
        member.read_group(0, str::to_owned).as_deref(),
        Some(ENDPOINT),
        "the endpoint as the config writes it"
    );
    assert_eq!(
        member.read_group(1, str::to_owned),
        None,
        "no group at a row past the config's"
    );
    wz_capi_port::SessionDrive::close(&*member);
    assert_eq!(
        member.read_group(0, str::to_owned),
        None,
        "none once the session is closed"
    );
}

/// The bytes each holder of a group's state takes, the three held apart first, and their sum:
/// the line the holders, folded into one row, are held to. Turned red by a holder that grows or
/// shrinks, which moves this line with the commit that moves it.
#[cfg(all(target_pointer_width = "64", not(feature = "threads")))]
#[test]
fn the_holders_of_a_groups_state_take_these_bytes() {
    let held = Engine::GROUP_HELD_BYTES;
    assert_eq!(
        held,
        [
            ("group row", 11_464),
            ("read slot", 64),
            ("send part", 24),
            ("join", 16),
            ("session place", 344),
            ("join row", 1_560),
            ("transmit state", 1_120),
            ("link cell", 296),
            ("join facts", 64),
            ("row cells", 72),
            ("member table", 9_088),
            ("member buffers", 88),
            ("plan", 352),
        ]
    );
    let apart: usize = held[..3].iter().map(|(_, bytes)| bytes).sum();
    assert_eq!(apart, 11_552, "the three held apart");
}
