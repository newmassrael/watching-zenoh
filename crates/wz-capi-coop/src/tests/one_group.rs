// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A build that holds one group (no `multicast-beside-unicast`), over a transport the program
//! supplies, in both forms of the engine's calls: a session that names a second group is refused
//! by the second's row before its stack is asked to join either, as zenoh-pico's session holds one
//! transport. A build that holds its groups beside one another joins both (`tests/two_groups.rs`).

use std::sync::Arc;

use wz_session_core::link_restriction::LinkSlot;

use super::group_stack::{member_config, open_member, Network, GROUP};
use crate::{EndpointAt, EndpointRefusal, OpenError, Refusal};

/// A second group, on a port of its own and in a slot of its own, is refused as the second, by
/// its row, and neither group is asked of the stack. Turned red by an open that joins the first
/// and then refuses, joins both, or refuses the first.
#[test]
fn a_second_group_is_refused_before_either_is_joined() {
    let network = Arc::new(Network::default());
    let mut config = member_config(1, GROUP);
    let mut second = config.groups[0].clone();
    second.endpoint = "udp/239.7.7.8:7448#iface=lan7".to_owned();
    second.slot = LinkSlot::group(1);
    config.groups.push(second);
    assert_eq!(
        open_member(&network, 1, config).err(),
        Some(OpenError::Group(EndpointRefusal::new(
            EndpointAt::Group(1),
            Refusal::SecondGroup,
        )))
    );
    assert_eq!(network.joins_of(1), 0, "neither group was asked for");
}

/// The CONTROL of the refusal: the same session naming its first group alone joins it, over the
/// same kind of stack.
#[test]
fn a_session_naming_one_group_joins_it() {
    let network = Arc::new(Network::default());
    let engine = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
    assert_eq!(network.joins_of(1), 1, "its one group was asked for once");
    wz_capi_port::SessionDrive::close(&*engine);
}
