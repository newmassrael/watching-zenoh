// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The role a forwarding node runs as, which every engine that runs one opens it as and the open
//! plan chooses (`open_plan::OpenPlan::node_role`).

use wz_session_core::WhatAmI;

/// What a forwarding node announces itself as, and which hats it builds: the pin builds a peer hat
/// in the north and a broker hat for the clients south of it for a peer, and a router hat in the
/// north with a peer hat and a broker hat south of it for a router
/// (`zenoh/src/net/routing/gateway.rs` @ `GatewaySouthConf::Preset(GatewayPresetConf::Auto) => match mode {`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeRole {
    /// A router.
    Router,
    /// A peer that forwards between the sessions it accepts and dials.
    Peer,
    /// A client that keeps a south apart (`gateway/south`): the gateway of the nodes that find it,
    /// which forwards between them and the router it dialled.
    Client,
}

impl NodeRole {
    /// The role as the handshake and the scouting answer name it.
    pub const fn whatami(self) -> WhatAmI {
        match self {
            Self::Router => WhatAmI::Router,
            Self::Peer => WhatAmI::Peer,
            Self::Client => WhatAmI::Client,
        }
    }
}
