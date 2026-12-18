// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The endpoint a session in a group reads its group by, as its admin space reads it, over a
//! group transport the program supplies (`tests::group_stack`), so no socket of the host is in it.

use std::sync::Arc;

use super::group_stack::{member_config, open_member, Network, GROUP};

/// A member reads the endpoint it joined its group by, as written, at the group's row of its
/// config, and none at a row past its groups or once it is closed: what its admin space lists the
/// group's transport by. Turned red by a read that names another endpoint
/// (`GroupEndpoints::endpoint`), one that reads a row the config states none at, or one that reads
/// a closed session.
#[test]
fn a_session_reads_the_endpoint_it_joined_its_group_by() {
    let network = Arc::new(Network::default());
    let member = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
    assert_eq!(
        member.read_group(0, str::to_owned).as_deref(),
        Some(GROUP),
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
