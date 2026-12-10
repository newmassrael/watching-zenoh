// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zenoh`, two peers through a router on the cooperative engine, held to two upstream peers
//! through an upstream router: the scenario is `routed/mod.rs`. Each peer dials the other once
//! its router's gossip tells it where the other listens, as zenoh's default has it.

#![cfg(target_os = "linux")]

mod routed;

#[test]
fn two_peers_through_a_router_exchange_as_through_an_upstream_router() {
    routed::held_to_upstream("peer", "1 routers and 1 peers");
}
