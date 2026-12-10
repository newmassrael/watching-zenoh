// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Which of this crate's capability features the reader of a document was built with, as the
//! metadata of `links = "wz_open_plan"` (`1` built, `0` not). Each gates the reader's handling of
//! the keys that capability owns: without it a document that states one of them is refused by the
//! key. Cargo unifies this crate's features across the graph, so the features of an engine that
//! opens from the plan cannot say which keys the reader it is built with reads; a direct dependent
//! reads each statement as `DEP_WZ_OPEN_PLAN_<KEY>`.

/// The features of this crate that gate the keys of a capability, and the metadata key each is
/// stated as.
const CAPABILITIES: [(&str, &str); 19] = [
    ("CARGO_FEATURE_ACCESS_ACL", "access_acl"),
    ("CARGO_FEATURE_ACCESS_DOWNSAMPLING", "access_downsampling"),
    (
        "CARGO_FEATURE_ACCESS_EXTAUTH_PUBKEY",
        "access_extauth_pubkey",
    ),
    (
        "CARGO_FEATURE_ACCESS_EXTAUTH_USRPWD",
        "access_extauth_usrpwd",
    ),
    ("CARGO_FEATURE_ACCESS_QOS_OVERWRITE", "access_qos_overwrite"),
    ("CARGO_FEATURE_ACCESS_QUOTA", "access_quota"),
    (
        "CARGO_FEATURE_ADMINSPACE_CONFIG_HOTRELOAD",
        "adminspace_config_hotreload",
    ),
    ("CARGO_FEATURE_ADMINSPACE_CORE", "adminspace_core"),
    ("CARGO_FEATURE_INTERCEPTORS", "interceptors"),
    (
        "CARGO_FEATURE_PLUGIN_DYNAMIC_LOADING",
        "plugin_dynamic_loading",
    ),
    ("CARGO_FEATURE_ROUTING_ROUTER_HAT", "routing_router_hat"),
    ("CARGO_FEATURE_RUNTIME_ZERO_COPY", "runtime_zero_copy"),
    ("CARGO_FEATURE_SHARED_KEY_IDS", "shared_key_ids"),
    ("CARGO_FEATURE_TRANSPORT_LINK_QUIC", "transport_link_quic"),
    ("CARGO_FEATURE_TRANSPORT_LINK_TLS", "transport_link_tls"),
    (
        "CARGO_FEATURE_TRANSPORT_LINK_UNIXPIPE",
        "transport_link_unixpipe",
    ),
    ("CARGO_FEATURE_TRANSPORT_MULTILINK", "transport_multilink"),
    ("CARGO_FEATURE_TRANSPORT_QOS", "transport_qos"),
    ("CARGO_FEATURE_TRANSPORT_STATS", "transport_stats"),
];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    for (feature, key) in CAPABILITIES {
        println!(
            "cargo:{key}={}",
            u8::from(std::env::var_os(feature).is_some())
        );
    }
}
