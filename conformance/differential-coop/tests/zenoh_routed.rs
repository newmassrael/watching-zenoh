// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zenoh`, two clients through a router on the cooperative engine, held to two upstream clients
//! through an upstream router: the scenario is `routed/mod.rs`. Two clients reach each other
//! only through the router.

#![cfg(target_os = "linux")]

mod routed;

#[test]
fn two_clients_through_a_router_exchange_as_through_an_upstream_router() {
    routed::held_to_upstream("client", "1 routers and 0 peers");
}
