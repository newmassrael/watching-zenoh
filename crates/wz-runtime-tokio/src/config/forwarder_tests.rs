// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The typed config and the config document driven onto the router this engine runs: what the
//! recording sinks of the config's own tests cannot show, that the live forwarder is moved. The
//! router is reached only as the accept loop reaches it, through [`FaceForwarder`].

use std::sync::Arc;

#[cfg(feature = "access-acl")]
use wz_access_control::{
    AclConfig, AclFlow, AclMessage, AclPolicy, AclRule, Permission, SubjectSelector,
};
use wz_codecs::linkstate_link::LinkstateLink;
use wz_session_core::declare_build::build_declare_subscriber;
use wz_session_core::driver_loop::IterationEvent;
use wz_session_core::linkstate_oam::build_linkstate_oam_owned;
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::qos::Priority;
use wz_session_core::transport_profile::owned::{LinkstateListOwned, LinkstateOwned};

use crate::accept_loop::{FaceForwarder, FaceId};
#[cfg(feature = "access-acl")]
use crate::interceptor::InterceptorConfig;
use crate::router_forward::{router_clock, TokioRouter};
use crate::session_glue::SessionLinkActions;
use crate::test_fixtures::{recording_actions, RecordingLinkDriver};
#[cfg(feature = "access-acl")]
use wz_routing_graph::WhatAmI;
use wz_routing_graph::Zid;

/// The forwarder of a peer node, with zenoh's own policies, the shipped `timestamping.enabled`
/// map and the build's limits.
#[cfg(feature = "access-acl")]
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

/// An `AclPolicy` that DENIES `Put` on `keyexpr` for `flow`, allow-default,
/// parameterised on the flow so a test can gate ingress vs egress.
#[cfg(feature = "access-acl")]
fn deny_put_policy(keyexpr: &str, flow: AclFlow) -> AclPolicy {
    AclPolicy::new(AclConfig {
        default_permission: Permission::Allow,
        rules: vec![AclRule {
            subject: SubjectSelector::Any,
            key_exprs: vec![keyexpr.to_owned()],
            messages: vec![AclMessage::Put],
            flow,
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
#[cfg(feature = "access-acl")]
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
#[cfg(feature = "access-acl")]
fn put_on_demo_data(fwd: &TokioRouter) {
    let push =
        wz_session_core::push_build::build_push_literal("demo/data", b"x").expect("build push");
    forward_one(fwd, FaceId(0), NetworkMessage::Push(Box::new(push)));
}

// R311y39 — config-DRIVEN proof: a typed `WzConfig` mutation re-installs the
// interceptor chain on the LIVE forwarder, so the admit/deny verdict flips at
// runtime. The ON arm proves the drive; the inert arm (below) proves the
// `config-mutate-runtime` toggle is load-bearing (OFF = stored-but-not-applied).
#[cfg(all(feature = "config-mutate-runtime", feature = "access-acl"))]
#[test]
fn wzconfig_reconfigure_drives_the_live_forwarder() {
    let (fwd, sink) = typed_config_topology();
    // An empty (admit-all) typed config installed at setup — the same seam the
    // runtime reconfigure re-uses.
    let mut config = crate::config::WzConfig::new();
    config.install_interceptors(&fwd);

    // Phase 1 — no rule yet: the Put is admitted + relayed to the subscriber.
    put_on_demo_data(&fwd);
    assert_eq!(fwd.data_seen(), 1, "phase 1: admitted before any rule");
    assert_eq!(fwd.interceptor_dropped(), 0, "phase 1: nothing dropped");
    assert_eq!(sink.frame_count(), 1, "phase 1: relayed to the subscriber");

    // RUNTIME RECONFIGURE — mutate the typed config to DENY demo/**; under
    // config-mutate-runtime the live forwarder is re-driven.
    config.reconfigure_interceptors(
        InterceptorConfig::default().with_acl(deny_put_policy("demo/**", AclFlow::Ingress)),
        &fwd,
    );

    // Phase 2 — the SAME Put is now DROPPED (the live verdict flipped).
    sink.reset();
    put_on_demo_data(&fwd);
    assert_eq!(
        fwd.interceptor_dropped(),
        1,
        "phase 2: denied after the LIVE reconfigure"
    );
    assert_eq!(
        fwd.data_seen(),
        1,
        "phase 2: a denied Put is not counted as received data"
    );
    assert_eq!(
        sink.frame_count(),
        0,
        "phase 2: not relayed after the live reconfigure"
    );
}

// R311y48 (§5.23 Phase 3b) — the config-WRITE merge pattern the demo's
// adminspace handler drives: a partial write (set only the ACL slice) reads the
// LIVE interceptor config via `WzConfig::interceptors()`, clones it, swaps the
// one slice, and reconfigures the WHOLE — so the getter is the read leg of a
// read-modify-write that never drops the unrelated interceptors. Here the
// pre-write config already denies an UNRELATED key (`other/**`); the
// config-write swaps the ACL to deny `demo/**`; the forwarder's verdict flips
// to drop demo/data, proving the getter + clone-merge-reapply round-trips.
#[cfg(all(feature = "config-mutate-runtime", feature = "access-acl"))]
#[test]
fn wzconfig_interceptors_getter_backs_the_config_write_merge() {
    let (fwd, sink) = typed_config_topology();
    // Pre-write config denies an UNRELATED key; demo/data is admitted.
    let mut config = crate::config::WzConfig::new().with_interceptors(
        InterceptorConfig::default().with_acl(deny_put_policy("other/**", AclFlow::Ingress)),
    );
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
    merged.acl = Some(deny_put_policy("demo/**", AclFlow::Ingress));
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

// R311y49 (§5.23) — the admin config GET is OBSERVABLE under a runtime
// reconfigure: to_admin_json's acl_deny array is [] before any ACL, then
// carries the denied keyexpr after a config-write deny -> the read path
// witnesses the flip (the counterpart to the data-plane drop). Needs
// config-mutate-runtime (the reconfigure is the live drive) + access-acl (the
// ACL slice exists).
#[cfg(all(feature = "config-mutate-runtime", feature = "access-acl"))]
#[test]
fn wzconfig_to_admin_json_reflects_a_reconfigure() {
    let fwd = peer_node(zid(0x05));
    let mut config = crate::config::WzConfig::new();
    config.install_interceptors(&fwd);
    // Before any ACL: the deny list is empty (GET shows nothing denied).
    assert!(
        config.to_admin_json().contains(r#""acl_deny":[]"#),
        "pre-reconfigure admin JSON should carry an empty acl_deny: {}",
        config.to_admin_json()
    );
    // A config-write deny reconfigure -> the denied keyexpr now appears in
    // the GET view (observable on the SAME instance the forwarder drives).
    config.reconfigure_interceptors(
        InterceptorConfig::default().with_acl(deny_put_policy("demo/**", AclFlow::Ingress)),
        &fwd,
    );
    assert!(
        config.to_admin_json().contains(r#""acl_deny":["demo/**"]"#),
        "post-reconfigure admin JSON should carry the denied keyexpr: {}",
        config.to_admin_json()
    );
}

// R311y43 — §5.23 combined-node FOUNDATION proof (binding level): ONE WzConfig
// BINDING both DRIVES the live forwarder (the deny verdict flips, as in the
// test above) AND serves the admin read-at-open view (`to_admin_json`) — the
// same `config` value backs both surfaces. The read assertion checks the
// CONCRETE JSON (falsifiable on the serialization contract), not a
// from_init_params self-comparison; the ACL is in `to_admin_json` (the
// `acl_deny` array), so the read view OBSERVES the SAME reconfigure that drove
// the forwarder: the binding's two surfaces stay mutually consistent, while the
// handshake-fixed read-at-open fields (batch/lease/whatami) stay invariant.
#[cfg(all(feature = "config-mutate-runtime", feature = "access-acl"))]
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
    config.reconfigure_interceptors(
        InterceptorConfig::default().with_acl(deny_put_policy("demo/**", AclFlow::Ingress)),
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

#[cfg(all(not(feature = "config-mutate-runtime"), feature = "access-acl"))]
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
        InterceptorConfig::default().with_acl(deny_put_policy("demo/**", AclFlow::Ingress)),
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

// The config-document proofs. Each test drives a json5 document through the
// reader and `WzConfig::apply_zenoh_config`, installs what that compiled on a
// real forwarder with `install_interceptors`, and counts the frames a
// subscriber's face receives. Every key is shown by a PAIR over one fixed
// topology and one fixed traffic, differing only in the document, so a key
// that is parsed and stored but never reaches the forwarder cannot pass.

/// A peer publisher (face 0) and two client subscribers: face 1 on
/// `demo/data` and face 2 on `other/data`. The second subscriber is what
/// lets a test show that a key the document does NOT govern is still
/// delivered, which a lone `demo/data` subscriber could not tell apart from
/// "nobody subscribed". Both sinks start empty.
#[cfg(all(
    feature = "zenoh-config",
    any(
        feature = "access-acl",
        feature = "access-downsampling",
        feature = "access-quota"
    )
))]
fn document_topology() -> (
    TokioRouter,
    Arc<RecordingLinkDriver>,
    Arc<RecordingLinkDriver>,
) {
    let fwd = TokioRouter::with_clock(zid(0x01), router_clock());
    let (publisher, _sink_publisher) = face(zid(0xAA), WIRE_PEER);
    let (demo, sink_demo) = face(zid(0xCC), WIRE_CLIENT);
    let (other, sink_other) = face(zid(0xDD), WIRE_CLIENT);
    fwd.register(FaceId(0), &publisher);
    fwd.register(FaceId(1), &demo);
    fwd.register(FaceId(2), &other);
    advertise_link_back(&fwd, FaceId(0), 0x01, 0xAA, 5);
    fwd.tick();
    forward_one(&fwd, FaceId(1), declare_sub("demo/data"));
    forward_one(&fwd, FaceId(2), declare_sub("other/data"));
    sink_demo.reset();
    sink_other.reset();
    (fwd, sink_demo, sink_other)
}

/// Read `document`, apply it to a fresh `WzConfig` and install the compiled
/// interceptors on `fwd`, returning the keys the apply reports as landed. The
/// whole production join in one place, so no test installs a hand-built
/// config where the document should have produced it.
#[cfg(all(
    feature = "zenoh-config",
    any(
        feature = "access-acl",
        feature = "access-downsampling",
        feature = "access-quota"
    )
))]
fn install_document(fwd: &TokioRouter, document: &str) -> Vec<&'static str> {
    let ingest = crate::zenoh_config::ZenohNodeConfig::from_json5(document)
        .expect("a real zenohd starts on this document");
    let mut cfg = crate::config::WzConfig::new();
    let applied = cfg.apply_zenoh_config(&ingest);
    cfg.install_interceptors(fwd);
    applied
}

/// One Put from the publisher on `keyexpr`.
#[cfg(all(
    feature = "zenoh-config",
    any(
        feature = "access-acl",
        feature = "access-downsampling",
        feature = "access-quota"
    )
))]
fn forward_put(fwd: &TokioRouter, keyexpr: &str, payload: &[u8]) {
    let push =
        wz_session_core::push_build::build_push_literal(keyexpr, payload).expect("build push");
    forward_one(fwd, FaceId(0), NetworkMessage::Push(Box::new(push)));
}

/// The downsampling document for `demo/**` at `freq` Hz, on the ingress flow
/// only: the rate state is then consulted once per message at the top of
/// `forward`, so the number delivered is the rate's own answer and not also
/// a function of how many egress gates a relay passes.
#[cfg(all(feature = "zenoh-config", feature = "access-downsampling"))]
fn downsampling_document(freq: &str) -> String {
    r#"{ downsampling: [ { id: "ds1", messages: ["put"], flows: ["ingress"],
         rules: [ { key_expr: "demo/**", freq: @FREQ@ } ] } ] }"#
        .replace("@FREQ@", freq)
}

/// Three Puts on each subscriber's key under `document`; returns frames
/// delivered to the `demo/data` face, to the `other/data` face, the
/// forwarder's drop count and the keys the apply reports as landed.
#[cfg(all(feature = "zenoh-config", feature = "access-downsampling"))]
fn three_puts_each(document: &str) -> (usize, usize, usize, Vec<&'static str>) {
    let (fwd, sink_demo, sink_other) = document_topology();
    let applied = install_document(&fwd, document);
    for _ in 0..3 {
        forward_put(&fwd, "demo/data", b"payload");
    }
    for _ in 0..3 {
        forward_put(&fwd, "other/data", b"payload");
    }
    (
        sink_demo.frame_count(),
        sink_other.frame_count(),
        fwd.interceptor_dropped(),
        applied,
    )
}

#[cfg(all(feature = "zenoh-config", feature = "access-downsampling"))]
#[test]
fn a_downsampling_document_at_zero_frequency_drops_every_matching_put() {
    // Upstream leaves the threshold at `Duration::MAX` for `freq: 0` without
    // the shift that makes the first message due, so even the FIRST Put on a
    // governed key is dropped. The key the rule does not govern is untouched.
    let (demo, other, dropped, applied) = three_puts_each(&downsampling_document("0"));
    assert_eq!(applied, vec!["downsampling"], "the key landed");
    assert_eq!(demo, 0, "all three Puts on the governed key are dropped");
    assert_eq!(other, 3, "the key outside `demo/**` is delivered in full");
    assert_eq!(dropped, 3, "each drop is the downsampler's, at ingress");

    // Control: the same traffic with the key absent from the document.
    let (demo, other, dropped, applied) = three_puts_each("{}");
    assert!(applied.is_empty(), "an empty document applies nothing");
    assert_eq!(demo, 3, "without `downsampling` every Put is delivered");
    assert_eq!(other, 3);
    assert_eq!(dropped, 0, "and nothing is dropped");
}

#[cfg(all(feature = "zenoh-config", feature = "access-downsampling"))]
#[test]
fn a_downsampling_document_at_a_slow_rate_delivers_only_the_first_put() {
    // A rate is not a drop-all: 0.001 Hz is a 1000 s interval, so the first
    // Put is due and the next two arrive far inside the interval. The pair
    // with the zero-frequency test is what tells the two rules apart, and the
    // `{}` run is the unset control (3 of 3).
    let (demo, other, dropped, applied) = three_puts_each(&downsampling_document("0.001"));
    assert_eq!(applied, vec!["downsampling"], "the key landed");
    assert_eq!(demo, 1, "one of three Puts on the governed key");
    assert_eq!(other, 3, "the ungoverned key is delivered in full");
    assert_eq!(dropped, 2, "the two Puts inside the interval are dropped");

    let (demo, _other, dropped, _applied) = three_puts_each("{}");
    assert_eq!(demo, 3, "unset: all three delivered");
    assert_eq!(dropped, 0);
}

/// A router with a publisher face (the peer, face 0), a second publisher (a client, face 3)
/// and two client subscribers of `demo/data` (faces 1 and 4), with `document` installed after
/// every face is up; the sinks of the two subscribers, empty.
#[cfg(all(feature = "zenoh-config", feature = "access-downsampling"))]
fn rate_topology(
    document: &str,
) -> (
    TokioRouter,
    Arc<RecordingLinkDriver>,
    Arc<RecordingLinkDriver>,
) {
    let fwd = TokioRouter::with_clock(zid(0x01), router_clock());
    let (publisher, _sink_publisher) = face(zid(0xAA), WIRE_PEER);
    let (second, _sink_second) = face(zid(0xBB), WIRE_CLIENT);
    let (first_sub, sink_first) = face(zid(0xCC), WIRE_CLIENT);
    let (second_sub, sink_second) = face(zid(0xEE), WIRE_CLIENT);
    fwd.register(FaceId(0), &publisher);
    fwd.register(FaceId(1), &first_sub);
    fwd.register(FaceId(3), &second);
    fwd.register(FaceId(4), &second_sub);
    advertise_link_back(&fwd, FaceId(0), 0x01, 0xAA, 5);
    fwd.tick();
    forward_one(&fwd, FaceId(1), declare_sub("demo/data"));
    forward_one(&fwd, FaceId(4), declare_sub("demo/data"));
    assert_eq!(
        install_document(&fwd, document),
        vec!["downsampling"],
        "the key landed"
    );
    sink_first.reset();
    sink_second.reset();
    (fwd, sink_first, sink_second)
}

/// One Put on `demo/data` from the face `id`.
#[cfg(all(feature = "zenoh-config", feature = "access-downsampling"))]
fn put_from(fwd: &TokioRouter, id: FaceId) {
    let push = wz_session_core::push_build::build_push_literal("demo/data", b"payload")
        .expect("build push");
    forward_one(fwd, id, NetworkMessage::Push(Box::new(push)));
}

/// A rate limit on the way in is each publishing face's own, as upstream's downsampler is a
/// transport's: two Puts from each of two faces inside the interval deliver the first of
/// each. The CONTROL is each face's second Put, dropped. Turned red by one downsampler for
/// every face (`RouterForwarder::face_rates`), under which the second face's first Put is
/// dropped too.
#[cfg(all(feature = "zenoh-config", feature = "access-downsampling"))]
#[test]
fn each_face_is_rate_limited_on_its_own_on_the_way_in() {
    let (fwd, sink_first, _sink_second) = rate_topology(&downsampling_document("0.001"));
    for id in [FaceId(0), FaceId(0), FaceId(3), FaceId(3)] {
        put_from(&fwd, id);
    }
    assert_eq!(
        sink_first.frame_count(),
        2,
        "the first Put of each publishing face"
    );
    assert_eq!(
        fwd.interceptor_dropped(),
        2,
        "CONTROL: each face's second Put, inside its interval"
    );
}

/// A rate limit on the way out is each destination face's own: two Puts inside the interval
/// reach each subscriber's face once. The CONTROL is the second Put, dropped for each face.
/// Turned red by one downsampler for every face, under which the first Put reaches one face
/// and is dropped for the other.
#[cfg(all(feature = "zenoh-config", feature = "access-downsampling"))]
#[test]
fn each_face_is_rate_limited_on_its_own_on_the_way_out() {
    let (fwd, sink_first, sink_second) = rate_topology(
        r#"{ downsampling: [ { id: "ds1", messages: ["put"], flows: ["egress"],
             rules: [ { key_expr: "demo/**", freq: 0.001 } ] } ] }"#,
    );
    put_from(&fwd, FaceId(0));
    put_from(&fwd, FaceId(0));
    assert_eq!(sink_first.frame_count(), 1, "the first subscriber's face");
    assert_eq!(sink_second.frame_count(), 1, "the second subscriber's face");
    assert_eq!(
        fwd.interceptor_dropped(),
        2,
        "CONTROL: the second Put, for each face"
    );
}

/// An item that leaves `flows` out governs BOTH directions, as upstream's `None`
/// does. Every other document in this module names `flows`, which is how a
/// compile that read the omission as "no flow" stayed hidden: the reader kept
/// the absent list empty, the rule then governed no flow, no interceptor was
/// installed, and the document did nothing while `apply_zenoh_config` reported
/// the key as landed.
#[cfg(all(feature = "zenoh-config", feature = "access-downsampling"))]
#[test]
fn a_downsampling_item_that_omits_flows_still_governs_the_traffic() {
    let (demo, other, dropped, applied) = three_puts_each(
        r#"{ downsampling: [ { id: "ds1", messages: ["put"],
             rules: [ { key_expr: "demo/**", freq: 0 } ] } ] }"#,
    );
    assert_eq!(applied, vec!["downsampling"], "the key landed");
    assert_eq!(demo, 0, "an omitted `flows` filters the governed key");
    assert_eq!(other, 3, "the ungoverned key is delivered in full");
    assert_eq!(dropped, 3, "the three drops are the downsampler's");
}

/// A 4-byte and a 37-byte Put on each subscriber's key under `document`;
/// returns frames delivered to the `demo/data` face, to the `other/data`
/// face, the forwarder's drop count and the keys the apply reports as
/// landed.
#[cfg(all(feature = "zenoh-config", feature = "access-quota"))]
fn short_and_long_puts_each(document: &str) -> (usize, usize, usize, Vec<&'static str>) {
    let (fwd, sink_demo, sink_other) = document_topology();
    let applied = install_document(&fwd, document);
    for key in ["demo/data", "other/data"] {
        forward_put(&fwd, key, b"tiny");
        forward_put(&fwd, key, b"this payload is longer than the limit");
    }
    (
        sink_demo.frame_count(),
        sink_other.frame_count(),
        fwd.interceptor_dropped(),
        applied,
    )
}

#[cfg(all(feature = "zenoh-config", feature = "access-quota"))]
#[test]
fn a_low_pass_document_delivers_the_short_payload_and_drops_the_long_one() {
    // The limit is 8 and the payloads are 4 and 37 bytes, so neither sits on
    // the boundary the comparison (`size <= limit` admits) would decide.
    let (demo, other, dropped, applied) = short_and_long_puts_each(
        r#"{ low_pass_filter: [ { id: "f1", messages: ["put"],
             key_exprs: ["demo/**"], size_limit: 8 } ] }"#,
    );
    assert_eq!(applied, vec!["low_pass_filter"], "the key landed");
    assert_eq!(demo, 1, "only the short payload reaches the governed key");
    assert_eq!(other, 2, "the key outside `demo/**` carries both payloads");
    assert_eq!(dropped, 1, "the one long payload on `demo/data` is dropped");

    // Control: the same four Puts with the key absent.
    let (demo, other, dropped, applied) = short_and_long_puts_each("{}");
    assert!(applied.is_empty(), "an empty document applies nothing");
    assert_eq!(demo, 2, "without `low_pass_filter` both payloads pass");
    assert_eq!(other, 2);
    assert_eq!(dropped, 0, "and nothing is dropped");
}

/// The `access_control` document the tests below vary one value of. Two rules
/// are always defined: `r_main` on `rule_key` and `r_decoy` on a key nobody
/// publishes, both ingress denials of Put; the one policy names
/// `policy_rule`, for the one subject, which names the publisher's zid as
/// `subject_zid`. The publisher's zid is four 0xAA bytes, whose upstream hex
/// spelling (little-endian, trailing zeros trimmed) is `aaaaaaaa`.
#[cfg(all(feature = "zenoh-config", feature = "access-acl"))]
fn acl_document(
    enabled: bool,
    default_permission: &str,
    rule_key: &str,
    subject_zid: &str,
    policy_rule: &str,
) -> String {
    r#"{ access_control: {
          enabled: @ENABLED@, default_permission: "@DEFAULT@",
          rules: [
            { id: "r_main", key_exprs: ["@RULE_KEY@"], messages: ["put"],
              flows: ["ingress"], permission: "deny" },
            { id: "r_decoy", key_exprs: ["decoy/**"], messages: ["put"],
              flows: ["ingress"], permission: "deny" } ],
          subjects: [ { id: "s_pub", zids: ["@ZID@"] } ],
          policies: [ { rules: ["@POLICY_RULE@"], subjects: ["s_pub"] } ] } }"#
        .replace("@ENABLED@", if enabled { "true" } else { "false" })
        .replace("@DEFAULT@", default_permission)
        .replace("@RULE_KEY@", rule_key)
        .replace("@ZID@", subject_zid)
        .replace("@POLICY_RULE@", policy_rule)
}

/// One Put from the publisher on each subscriber's key under `document`;
/// returns frames delivered to the `demo/data` face, to the `other/data`
/// face, and the forwarder's drop count. Asserts the five `access_control`
/// keys all landed, so a subtree the compile refused (which would deliver
/// everything and look like an allow) cannot pass as a pair's control.
#[cfg(all(feature = "zenoh-config", feature = "access-acl"))]
fn acl_outcome(document: &str) -> (usize, usize, usize) {
    let (fwd, sink_demo, sink_other) = document_topology();
    let applied = install_document(&fwd, document);
    for key in [
        "access_control/default_permission",
        "access_control/enabled",
        "access_control/policies",
        "access_control/rules",
        "access_control/subjects",
    ] {
        assert!(applied.contains(&key), "{key} landed in the live config");
    }
    forward_put(&fwd, "demo/data", b"payload");
    forward_put(&fwd, "other/data", b"payload");
    (
        sink_demo.frame_count(),
        sink_other.frame_count(),
        fwd.interceptor_dropped(),
    )
}

#[cfg(all(feature = "zenoh-config", feature = "access-acl"))]
#[test]
fn an_access_control_document_denies_the_governed_key_and_delivers_the_rest() {
    // The baseline every pair below varies one value of: enabled, allow by
    // default, `r_main` denies Put on `demo/**` for the publisher's zid.
    let (demo, other, dropped) = acl_outcome(&acl_document(
        true, "allow", "demo/**", "aaaaaaaa", "r_main",
    ));
    assert_eq!(demo, 0, "the denied key is not delivered");
    assert_eq!(
        other, 1,
        "the key no rule governs falls to the allow default"
    );
    assert_eq!(dropped, 1, "the denial is witnessed once, at ingress");
}

#[cfg(all(feature = "zenoh-config", feature = "access-acl"))]
#[test]
fn access_control_enabled_decides_whether_the_rules_are_enforced() {
    let on = acl_document(true, "allow", "demo/**", "aaaaaaaa", "r_main");
    assert_eq!(acl_outcome(&on), (0, 1, 1), "enabled: the rule denies");

    // The same rules, rule ids and subject, with only the switch changed.
    let off = acl_document(false, "allow", "demo/**", "aaaaaaaa", "r_main");
    assert_eq!(
        acl_outcome(&off),
        (1, 1, 0),
        "disabled: no policy is installed and the denied key is delivered"
    );
}

#[cfg(all(feature = "zenoh-config", feature = "access-acl"))]
#[test]
fn access_control_default_permission_decides_what_no_rule_governs() {
    // Neither run's governing rule (`r_main` on `decoy/**`) matches either
    // published key, so the default alone decides both Puts.
    let allow = acl_document(true, "allow", "decoy/**", "aaaaaaaa", "r_main");
    assert_eq!(
        acl_outcome(&allow),
        (1, 1, 0),
        "allow by default: an unmatched Put is delivered"
    );

    let deny = acl_document(true, "deny", "decoy/**", "aaaaaaaa", "r_main");
    assert_eq!(
        acl_outcome(&deny),
        (0, 0, 2),
        "deny by default: both unmatched Puts are dropped at ingress"
    );
}

#[cfg(all(feature = "zenoh-config", feature = "access-acl"))]
#[test]
fn access_control_rules_decide_which_key_is_denied() {
    // Only the rule's `key_exprs` differ, and the denial follows it.
    let on_demo = acl_document(true, "allow", "demo/**", "aaaaaaaa", "r_main");
    assert_eq!(acl_outcome(&on_demo), (0, 1, 1), "demo/** is denied");

    let on_other = acl_document(true, "allow", "other/**", "aaaaaaaa", "r_main");
    assert_eq!(
        acl_outcome(&on_other),
        (1, 0, 1),
        "with the rule moved to other/**, demo/data is delivered and \
         other/data is the denied key"
    );
}

#[cfg(all(feature = "zenoh-config", feature = "access-acl"))]
#[test]
fn access_control_subjects_decide_which_peer_a_rule_governs() {
    // The subject names the publisher's own zid, so the rule reaches it.
    let matching = acl_document(true, "allow", "demo/**", "aaaaaaaa", "r_main");
    assert_eq!(
        acl_outcome(&matching),
        (0, 1, 1),
        "a subject naming the publisher's zid: its Put is denied"
    );

    // The identical rule and policy for a different zid (0xBB x4): the
    // publisher is not that subject, so the deny does not apply to it.
    let other_peer = acl_document(true, "allow", "demo/**", "bbbbbbbb", "r_main");
    assert_eq!(
        acl_outcome(&other_peer),
        (1, 1, 0),
        "a subject naming another zid: the publisher's Put is delivered"
    );
}

#[cfg(all(feature = "zenoh-config", feature = "access-acl"))]
#[test]
fn access_control_policies_decide_which_defined_rules_are_in_force() {
    // `r_main` is defined in both documents; only the policy's list differs.
    // A rule no policy names is not compiled.
    let names_main = acl_document(true, "allow", "demo/**", "aaaaaaaa", "r_main");
    assert_eq!(
        acl_outcome(&names_main),
        (0, 1, 1),
        "the policy names r_main: demo/data is denied"
    );

    let omits_main = acl_document(true, "allow", "demo/**", "aaaaaaaa", "r_decoy");
    assert_eq!(
        acl_outcome(&omits_main),
        (1, 1, 0),
        "the policy omits r_main: it is defined but not in force, so \
         demo/data is delivered"
    );
}
