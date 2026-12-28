// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The typed config driven onto the router this engine runs, and changed while it runs: what the
//! recording sinks of the config's own tests cannot show, that the live forwarder is moved. The
//! router is reached only as the accept loop reaches it, through [`FaceForwarder`]. The
//! cooperative engine takes its rules at the open and changes none after it yet.

use std::sync::Arc;

use crate::owned_declare::build_declare_subscriber;
use wz_access_control::{
    AclConfig, AclFlow, AclMessage, AclPolicy, AclRule, Permission, SubjectSelector,
};
use wz_codecs::linkstate_link::LinkstateLink;
use wz_session_core::driver_loop::IterationEvent;
use wz_session_core::linkstate_oam::build_linkstate_oam_owned;
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::qos::Priority;
use wz_session_core::transport_profile::owned::{LinkstateListOwned, LinkstateOwned};

use crate::accept_loop::{FaceForwarder, FaceId};
use crate::interceptor::InterceptorConfig;
use crate::router_forward::{router_clock, TokioRouter};
use crate::session_glue::SessionLinkActions;
use crate::test_fixtures::{recording_actions, RecordingLinkDriver};
use wz_routing_graph::WhatAmI;
use wz_routing_graph::Zid;

/// The forwarder of a peer node, with zenoh's own policies, the shipped `timestamping.enabled`
/// map and the build's limits.
fn peer_node(self_zid: Zid) -> TokioRouter {
    TokioRouter::for_node_with_clock(
        WhatAmI::Peer,
        self_zid,
        router_clock(),
        wz_node_time::node_clock::TimestampingEnabled::default(),
        &wz_session_core::policy::SessionPolicy::of_original(
            wz_session_core::policy::Original::Zenoh,
        ),
        &wz_session_core::limits::RuntimeLimits::BUILD,
    )
}

const WIRE_PEER: u8 = 0b01;
const WIRE_CLIENT: u8 = 0b10;

fn zid(b: u8) -> Zid {
    Zid::from_slice(&[b, b, b, b])
}

/// A recording-actions face whose remote peer zid is `peer` and whose
/// handshake whatami is the 2-bit INIT wire form `wire_whatami`
/// (Router=0b00, Peer=0b01, Client=0b10), so `register` classifies it into
/// the matching tier. Returns the sink so a test can assert the frames the
/// face received.
fn face(peer: Zid, wire_whatami: u8) -> (Arc<SessionLinkActions>, Arc<RecordingLinkDriver>) {
    let (actions, sink) = recording_actions();
    actions.fact_remote_peer_zid(|s| {
        *s = Some(
            wz_session_core::session_zid::SessionZid::new(peer.as_slice())
                .expect("a 1 to 16 byte zid, not all zero"),
        )
    });
    actions.fact_peer_whatami(|s| *s = Some(wire_whatami));
    (actions, sink)
}

/// A literal `DeclareSubscriber` for `keyexpr` (id 0, no ext_nodeid — the
/// inbound neighbour is the source).
fn declare_sub(keyexpr: &str) -> NetworkMessage {
    NetworkMessage::Declare(Box::new(
        build_declare_subscriber(
            wz_session_core::policy::DeclareQosExt::Stamped,
            0,
            0,
            Some(keyexpr),
        )
        .expect("build declare"),
    ))
}

fn list(entries: Vec<LinkstateOwned>) -> LinkstateListOwned {
    LinkstateListOwned {
        num_link_states: entries.len() as u64,
        link_states: wz_session_core::held_list::held(entries)
            .expect("a fixture's entries are within the bound"),
    }
}

fn entry(psid: u64, sn: u64, node: u8, links: &[u64]) -> LinkstateOwned {
    const OPT_P: u8 = 0x01; // zid present (wz_routing_graph OPT_P)
    const OPT_W: u8 = 0x02; // whatami present (wz_routing_graph OPT_W)
    LinkstateOwned {
        options: OPT_P | OPT_W,
        psid,
        sn,
        zid_len: Some(4).into(),
        zid: Some(wz_session_core::codec_owned::owned_bytes(zid(node).as_slice()).unwrap()).into(),
        whatami: Some(2).into(),
        num_locators: Default::default(),
        locators: Default::default(),
        links_len: links.len() as u64,
        options_h: wz_codecs::linkstate::LinkstateOptionsH::NotH {
            links: wz_session_core::held_list::held(
                links
                    .iter()
                    .map(|&psid| LinkstateLink { psid })
                    .collect::<Vec<_>>(),
            )
            .expect("a fixture's links are within the bound"),
        },
    }
}

/// An `AclPolicy` that DENIES a `Put` received on `keyexpr`, allow-default.
fn deny_put_policy(keyexpr: &str) -> AclPolicy {
    AclPolicy::new(AclConfig {
        default_permission: Permission::Allow,
        rules: vec![AclRule {
            subject: SubjectSelector::Any,
            key_exprs: vec![keyexpr.to_owned()],
            messages: vec![AclMessage::Put],
            flow: AclFlow::Ingress,
            permission: Permission::Deny,
            link_protocols: Vec::new(),
            interfaces: Vec::new(),
            usernames: Vec::new(),
            cert_common_names: Vec::new(),
        }],
    })
}

/// Route `message` as one reliable frame `face` received, lent through the face's read
/// as the accept loop lends a frame's records.
fn forward_one(fwd: &TokioRouter, face: FaceId, message: NetworkMessage) {
    let batch = message
        .encode_to_vec()
        .expect("a message a test writes encodes");
    let mut host = |_: IterationEvent<'_, '_>| {};
    FaceForwarder::read_unit(fwd, face, &mut host, &mut |hand| {
        wz_session_core::driver_loop::lend_batch(
            wz_session_core::ext_admit::ChainRules::BUILD,
            &batch,
            true,
            0,
            Priority::DEFAULT,
            hand,
        )
        .expect("the frame walks");
    });
}

/// Make `neighbour` (on `face`) advertise a link back to self, forming the
/// mutual graph edge. Fed through the face's read; the caller `tick()`s to flush
/// the coalesced recompute. The tests here watch only the subscribers' faces, so the
/// neighbour asks for nothing.
fn advertise_link_back(fwd: &TokioRouter, face: FaceId, self_z: u8, neighbour: u8, sn: u64) {
    let oam = build_linkstate_oam_owned(&list(vec![
        entry(0, 1, self_z, &[]),      // self mapping (stale-gated)
        entry(1, sn, neighbour, &[0]), // neighbour -> self
    ]))
    .expect("build oam");
    forward_one(fwd, face, NetworkMessage::Oam(oam));
}

// The typed-config proofs of the peer node: a `WzConfig` drives the LIVE forwarder through
// the `InterceptorSink` seam. They moved here from the retired single-net peer forwarder
// with the peer node (item 751 step 7), over the same topology: a peer publisher (face 0)
// and a client subscribed to `demo/data` (face 1).

/// A peer node `S`, a peer publisher on face 0 and a client subscriber on face 1 holding
/// `demo/data`, with the sink of the client emptied.
fn typed_config_topology() -> (TokioRouter, Arc<RecordingLinkDriver>) {
    let fwd = peer_node(zid(0x05));
    let (publisher, _sink_publisher) = face(zid(0x0A), WIRE_PEER);
    let (subscriber, sink) = face(zid(0x0B), WIRE_CLIENT);
    fwd.register(FaceId(0), &publisher);
    fwd.register(FaceId(1), &subscriber);
    advertise_link_back(&fwd, FaceId(0), 0x05, 0x0A, 5);
    fwd.tick();
    forward_one(&fwd, FaceId(1), declare_sub("demo/data"));
    sink.reset();
    (fwd, sink)
}

/// One Put on `demo/data` from the publisher.
fn put_on_demo_data(fwd: &TokioRouter) {
    let push =
        wz_session_core::push_build::build_push_literal("demo/data", b"x").expect("build push");
    forward_one(fwd, FaceId(0), NetworkMessage::Push(Box::new(push)));
}

// R311y48 (§5.23 Phase 3b) — the config-WRITE merge pattern the demo's
// adminspace handler drives: a partial write (set only the ACL slice) reads the
// LIVE interceptor config via `WzConfig::interceptors()`, clones it, swaps the
// one slice, and reconfigures the WHOLE — so the getter is the read leg of a
// read-modify-write that never drops the unrelated interceptors. Here the
// pre-write config already denies an UNRELATED key (`other/**`); the
// config-write swaps the ACL to deny `demo/**`; the forwarder's verdict flips
// to drop demo/data, proving the getter + clone-merge-reapply round-trips.
#[cfg(feature = "config-mutate-runtime")]
#[test]
fn wzconfig_interceptors_getter_backs_the_config_write_merge() {
    let (fwd, sink) = typed_config_topology();
    // Pre-write config denies an UNRELATED key; demo/data is admitted.
    let mut config = crate::config::WzConfig::new()
        .with_interceptors(InterceptorConfig::default().with_acl(deny_put_policy("other/**")));
    config.install_interceptors(&fwd);
    put_on_demo_data(&fwd);
    assert_eq!(
        fwd.data_seen(),
        1,
        "pre-write: demo/data admitted (only other/** denied)"
    );

    // CONFIG-WRITE merge: read the live config via the getter, clone, swap
    // ONLY the ACL slice, reconfigure the whole — the demo handler's pattern.
    let mut merged = config.interceptors().clone();
    merged.acl = Some(deny_put_policy("demo/**"));
    config.reconfigure_interceptors(merged, &fwd);

    sink.reset();
    put_on_demo_data(&fwd);
    assert_eq!(
        fwd.interceptor_dropped(),
        1,
        "post-write: demo/data denied after the getter-clone-merge-reapply"
    );
    assert_eq!(
        sink.frame_count(),
        0,
        "post-write: not relayed after the config-write merge"
    );
}

// R311y43 — §5.23 combined-node FOUNDATION proof (binding level): ONE WzConfig
// BINDING both DRIVES the live forwarder (the deny verdict flips) AND serves the admin read-at-open view (`to_admin_json`) — the
// same `config` value backs both surfaces. The read assertion checks the
// CONCRETE JSON (falsifiable on the serialization contract), not a
// from_init_params self-comparison; the ACL is in `to_admin_json` (the
// `acl_deny` array), so the read view OBSERVES the SAME reconfigure that drove
// the forwarder: the binding's two surfaces stay mutually consistent, while the
// handshake-fixed read-at-open fields (batch/lease/whatami) stay invariant.
#[cfg(feature = "config-mutate-runtime")]
#[test]
fn wzconfig_one_instance_drives_forwarder_and_serves_admin_read() {
    use wz_runtime_tokio_test_support::fixture_session_init_params;

    let (fwd, sink) = typed_config_topology();
    // ONE typed config, populated from the handshake params (so to_admin_json
    // carries real read-at-open values) + an empty admit-all interceptor set.
    let params = fixture_session_init_params();
    let mut config = crate::config::WzConfig::from_init_params(&params)
        .with_interceptors(InterceptorConfig::default());
    config.install_interceptors(&fwd);

    // DRIVE surface — admit, then (after a deny reconfigure on the SAME
    // instance) drop: the live verdict flips.
    put_on_demo_data(&fwd);
    assert_eq!(fwd.data_seen(), 1, "admitted before any rule");
    assert_eq!(sink.frame_count(), 1, "and relayed to the subscriber");
    assert!(
        config.to_admin_json().contains(r#""acl_deny":[]"#),
        "the admin read shows nothing denied before any rule: {}",
        config.to_admin_json()
    );
    config.reconfigure_interceptors(
        InterceptorConfig::default().with_acl(deny_put_policy("demo/**")),
        &fwd,
    );
    sink.reset();
    put_on_demo_data(&fwd);
    assert_eq!(
        fwd.interceptor_dropped(),
        1,
        "denied after the live reconfigure"
    );
    assert_eq!(
        fwd.data_seen(),
        1,
        "a denied Put is not counted as received data"
    );
    assert_eq!(
        sink.frame_count(),
        0,
        "not relayed after the live reconfigure"
    );

    // READ surface — the SAME `config` binding that just drove the forwarder
    // serves the admin JSON. Assert the CONCRETE expected string (falsifiable:
    // catches key-order / whatami-string / numeric-format drift). The fixture
    // params resolve to batch_size 0 -> effective 65535, lease_ms 10000,
    // whatami Peer -> "peer". The string is ASSEMBLED from the same `#[cfg]`s
    // the renderer uses, in `to_admin_json`'s alphabetical key order, rather
    // than written out as one literal: a literal is right for one feature set
    // and wrong for another (`--all-features` renders four more keys).
    let mut expected = String::from(
        r#"{"acl_default":"allow","acl_deny":["demo/**"],"acl_rules":[{"flow":"ingress","key_exprs":["demo/**"],"messages":["put"],"permission":"deny","subject":"any"}],"batch_size":65535"#,
    );
    // The adminspace permit, behind the feature that owns the value; it sorts
    // between `acl_rules` and `batch_size`, so it is inserted into the literal.
    #[cfg(feature = "adminspace-core")]
    {
        let at = expected
            .find(r#","batch_size""#)
            .expect("the base literal carries batch_size, which the permit sorts before");
        expected.insert_str(
            at,
            r#","adminspace":{"permissions":{"read":true,"write":false}}"#,
        );
    }
    // The re-dial schedule is base config on both sides of the port (zenoh's
    // `connect.retry` sits outside any feature), and sorts between
    // `batch_size` and `downsampling`.
    expected.push_str(
        r#","connect_retry":{"period_increase_factor":2.0,"period_init_ms":1000,"period_max_ms":4000}"#,
    );
    #[cfg(all(feature = "routing-peer", feature = "access-downsampling"))]
    expected.push_str(r#","downsampling":[]"#);
    expected.push_str(r#","lease_ms":10000"#);
    #[cfg(all(feature = "routing-peer", feature = "access-quota"))]
    expected.push_str(r#","low_pass":[]"#);
    #[cfg(feature = "transport-multilink")]
    expected.push_str(r#","max_links":1"#);
    #[cfg(feature = "transport-qos")]
    expected.push_str(r#","qos":false"#);
    expected.push_str(r#","whatami":"peer"}"#);
    assert_eq!(
        config.to_admin_json(),
        expected,
        "one binding: the config that drove the forwarder's deny also SHOWS it \
         in the admin read view (acl_default + acl_deny summary + acl_rules detail)"
    );
}

#[cfg(not(feature = "config-mutate-runtime"))]
#[test]
fn wzconfig_reconfigure_is_inert_without_config_mutate_runtime() {
    // Same topology; WITHOUT config-mutate-runtime the reconfigure stores the
    // new typed value (the introspection SSOT updates) but does NOT re-drive
    // the forwarder — the deny never takes effect (the inert-mirror arm).
    let (fwd, sink) = typed_config_topology();
    let mut config = crate::config::WzConfig::new();
    config.install_interceptors(&fwd);

    put_on_demo_data(&fwd);
    // Store a DENY rule, but with the feature OFF it is not re-applied.
    config.reconfigure_interceptors(
        InterceptorConfig::default().with_acl(deny_put_policy("demo/**")),
        &fwd,
    );
    put_on_demo_data(&fwd);

    assert_eq!(
        fwd.interceptor_dropped(),
        0,
        "inert: the deny never takes effect without config-mutate-runtime"
    );
    assert_eq!(fwd.data_seen(), 2, "inert: both Puts admitted");
    assert_eq!(sink.frame_count(), 2, "inert: both Puts relayed");
}
