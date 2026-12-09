// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R2829 (§5.23 `adminspace-core`) — an MCU node ANSWERS upstream's admin GET.
//!
//! A host reads a zenoh node's state with a GET on `@/<zid>/<whatami>`: the
//! reply is the node's `local_data` JSON, whose `sessions` array lists the
//! peers it holds a session with
//! (`zenoh/src/net/runtime/adminspace.rs` @ `transports.push(transport_unicast_to_json(&transport));`,
//! each entry of the array the reply carries as `sessions`).
//! That is how a host reads back the
//! effect of a `connect/endpoints` write, and how it tells a node that is
//! alive and refused from one that did not answer at all.
//!
//! Nothing new answers it. `crate::admin_status::host_admin_queryable`
//! registers, on the node's application-layer observer, a queryable for
//! `@/<zid>/<whatami>/**` — the key upstream declares its admin queryable
//! on — and hands every query to `wz_admin::adminspace::
//! answer_admin_query`, the answerer the AP's Session and routing hosts
//! already share, so an MCU's reply is byte-for-byte what theirs would be for
//! the same state. The MCU runs with a heap, so there is no reason to write a
//! second emitter for it.
//!
//! What the node supplies is its state: `crate::admin_status::NodeStatus`
//! holds the sessions (the dial layer updates them) and the read permit, and a
//! [`crate::admin_status::ConfigView`] — the connection control, when the node
//! hosts the write surface — supplies the `config` leg, so a host can GET
//! `@/<zid>/<whatami>/config` and read back the endpoint list it wrote.

#[cfg(not(feature = "session-slot"))]
use alloc::string::String;
#[cfg(not(feature = "session-slot"))]
use alloc::vec::Vec;
#[cfg(not(feature = "session-slot"))]
use core::cell::RefCell;

#[cfg(not(feature = "session-slot"))]
use wz_admin::adminspace::{admin_queryable_key, answer_admin_query, AdminAnswerCtx, AdminSession};
#[cfg(not(feature = "session-slot"))]
use wz_runtime_coop::cs::Mutex;
#[cfg(not(feature = "session-slot"))]
use wz_session_core::locality::Locality;
#[cfg(not(feature = "session-slot"))]
use wz_session_core::observer::ApplicationLayerObserver;
#[cfg(not(feature = "session-slot"))]
use wz_session_core::query_sink::BoxedQuerySink;
#[cfg(not(feature = "session-slot"))]
use wz_session_core::registry_error::RegisterError;
use wz_session_core::text_out::TextOut;

// What is here on EVERY profile is the part that holds no `String` or `Vec`: the
// views the document is written from ([`ConfigView`], [`ConnectStatusSource`]), a
// row's state ([`DialStatus`]) and the document writer ([`write_connect_status`]).
// The `String`-and-`Vec` node state (`NodeIdentity`, `EndpointStatus`, `NodeStatus`,
// `host_admin_queryable`) is the growable profile's, and its slot-profile twin is
// `crate::admin_fixed` (fixed-memory step S9c: this crate links no `alloc` there).

/// What the `config` leg of the admin GET answers from. The node's
/// connection control implements it when the write surface is compiled in;
/// a node without one answers an empty object.
pub trait ConfigView {
    /// Write this node's config document, as JSON, into `out`: a `String` on the
    /// growable profile, a fixed buffer that refuses what does not fit on the slot
    /// profile (S9b), through the one [`TextOut`] seam.
    fn write_config_json(&self, out: &mut dyn TextOut);
}

/// Who the node is, as the `local_data` leg reports it.
#[cfg(not(feature = "session-slot"))]
pub struct NodeIdentity {
    /// The node's zid in zenoh hex form.
    pub zid_hex: String,
    /// The node's role string (`WhatAmI::to_str`).
    pub whatami: &'static str,
    /// The version string the node reports.
    pub version: String,
    /// The locators the node listens on.
    pub locators: Vec<String>,
}

/// R2846 — where one written endpoint stands, as the node reports
/// it at `@/<zid>/<whatami>/status/connect`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DialStatus {
    /// A session is held (or being opened) towards it.
    Live {
        /// Whether its handshake has finished.
        established: bool,
    },
    /// Waiting to dial it again, this long from the moment of the report.
    Waiting {
        /// Milliseconds until the next dial.
        retry_in_ms: u64,
    },
    /// This node will not dial it until the list is written again.
    Refused {
        /// Why, in the node's own word.
        reason: &'static str,
    },
}

/// R2846 — one endpoint of the written list and where it stands.
#[cfg(not(feature = "session-slot"))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndpointStatus {
    /// The endpoint text as written.
    pub endpoint: String,
    /// Where it stands.
    pub status: DialStatus,
}

/// R2846 — what the `status/connect` leg reads from the node's connection
/// control: the write permit and the verdict on the last write. The
/// connection control implements it when the write surface is compiled in.
pub trait ConnectStatusSource {
    /// `adminspace.permissions.write` as the node holds it now.
    fn write_permit(&self) -> bool;
    /// The verdict on the most recent write, as a JSON value; `null` before
    /// the first.
    fn write_last_write_json(&self, out: &mut dyn TextOut);
}

/// R2846 — the key of the connection status leg:
/// `@/<zid>/<whatami>/status/connect`.
///
/// A wz key, not an upstream one. Upstream refuses a config write by logging
/// it and nothing else, so a host that asks why its write did nothing has no
/// admin key to read the answer from. This one sits under `status/`, beside
/// upstream's `status/plugins`, and apart from the `config` leg, which keeps
/// upstream's shape exactly.
#[cfg(not(feature = "session-slot"))]
pub fn admin_connect_status_key(zid_hex: &str, whatami: &str) -> String {
    let mut key = wz_admin::adminspace::admin_root_key(zid_hex, whatami);
    key.push('/');
    key.push_str(CONNECT_STATUS_TAIL);
    key
}

/// The part of the connection status key after the node's admin root:
/// `status/connect`. One spelling, for the `String` key above and the fixed node's.
pub const CONNECT_STATUS_TAIL: &str = "status/connect";

/// R2846 — the `status/connect` document:
/// `{"permissions":{"write":…},"last_write":…,"endpoints":[{…},…]}`, each
/// endpoint `{"endpoint":…,"state":"live","established":…}`,
/// `{"endpoint":…,"state":"waiting","retry_in_ms":…}` or
/// `{"endpoint":…,"state":"refused","reason":…}`.
#[cfg(not(feature = "session-slot"))]
pub fn connect_status_json(
    source: &dyn ConnectStatusSource,
    endpoints: &[EndpointStatus],
    out: &mut dyn TextOut,
) {
    write_connect_status(
        source,
        endpoints.iter().map(|e| (e.endpoint.as_str(), &e.status)),
        out,
    );
}

/// `connect_status_json` over endpoint rows given as `(endpoint, status)`, into
/// any sink: the document is written once, whether the node holds its rows as
/// `String`s or in fixed storage.
pub fn write_connect_status<'a>(
    source: &dyn ConnectStatusSource,
    endpoints: impl Iterator<Item = (&'a str, &'a DialStatus)>,
    out: &mut dyn TextOut,
) {
    use wz_session_core::json::escape_into;
    out.push_str(r#"{"permissions":{"write":"#);
    out.push_str(if source.write_permit() {
        "true"
    } else {
        "false"
    });
    out.push_str(r#"},"last_write":"#);
    source.write_last_write_json(out);
    out.push_str(r#","endpoints":["#);
    for (i, (endpoint, status)) in endpoints.enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(r#"{"endpoint":"#);
        escape_into(endpoint, out);
        match status {
            DialStatus::Live { established } => {
                out.push_str(r#","state":"live","established":"#);
                out.push_str(if *established { "true" } else { "false" });
            }
            DialStatus::Waiting { retry_in_ms } => {
                let _ = write!(out, r#","state":"waiting","retry_in_ms":{retry_in_ms}"#);
            }
            DialStatus::Refused { reason } => {
                out.push_str(r#","state":"refused","reason":"#);
                escape_into(reason, out);
            }
        }
        out.push('}');
    }
    out.push_str("]}");
}

#[cfg(not(feature = "session-slot"))]
struct StatusState {
    sessions: Vec<AdminSession>,
    endpoints: Vec<EndpointStatus>,
    permit_read: bool,
}

/// The node state its admin GET reports, kept where both the session layer
/// and the queryable reach it.
#[cfg(not(feature = "session-slot"))]
pub struct NodeStatus {
    state: Mutex<RefCell<StatusState>>,
}

#[cfg(not(feature = "session-slot"))]
impl NodeStatus {
    /// No sessions yet. `permit_read` is the node's
    /// `adminspace.permissions.read`; upstream's default is `true`.
    ///
    /// `const`, so firmware can place it in a `static`.
    pub const fn new(permit_read: bool) -> Self {
        Self {
            state: Mutex::new(RefCell::new(StatusState {
                sessions: Vec::new(),
                endpoints: Vec::new(),
                permit_read,
            })),
        }
    }

    /// Replace the sessions the node reports.
    pub fn set_sessions(&self, sessions: Vec<AdminSession>) {
        wz_runtime_coop::cs::with(|cs| self.state.borrow(cs).borrow_mut().sessions = sessions);
    }

    /// Change the read permit at runtime, as upstream's
    /// `adminspace/permissions/read` does.
    pub fn set_read_permit(&self, permit: bool) {
        wz_runtime_coop::cs::with(|cs| self.state.borrow(cs).borrow_mut().permit_read = permit);
    }

    /// R2837 — the sessions the node currently reports.
    pub fn sessions(&self) -> Vec<AdminSession> {
        self.snapshot().1
    }

    /// R2846 — replace the endpoint statuses the `status/connect` leg reports.
    pub fn set_endpoints(&self, endpoints: Vec<EndpointStatus>) {
        wz_runtime_coop::cs::with(|cs| self.state.borrow(cs).borrow_mut().endpoints = endpoints);
    }

    /// R2846 — the endpoint statuses the node currently reports.
    pub fn endpoints(&self) -> Vec<EndpointStatus> {
        wz_runtime_coop::cs::with(|cs| self.state.borrow(cs).borrow().endpoints.clone())
    }

    /// How many sessions the node reports, without copying them: what a loop that only asks
    /// whether the list changed reads on every pass.
    pub fn session_count(&self) -> usize {
        wz_runtime_coop::cs::with(|cs| self.state.borrow(cs).borrow().sessions.len())
    }

    /// Whether the node answers admin GETs (`adminspace.permissions.read`).
    fn read_permitted(&self) -> bool {
        wz_runtime_coop::cs::with(|cs| self.state.borrow(cs).borrow().permit_read)
    }

    fn snapshot(&self) -> (bool, Vec<AdminSession>) {
        wz_runtime_coop::cs::with(|cs| {
            let s = self.state.borrow(cs).borrow();
            (s.permit_read, s.sessions.clone())
        })
    }
}

/// The bytes of stack a `status/connect` document is first written into: the document of a node
/// with a handful of endpoints (about 65 bytes, and 80 for each endpoint) fits.
#[cfg(not(feature = "session-slot"))]
const STATUS_DOC_STACK: usize = 512;

/// Register the node's admin queryable on `observer`.
///
/// Every GET under `@/<zid>/<whatami>` is answered by `answer_admin_query`
/// from `status` and, for the `config` leg, from `config` (an empty object
/// when `None`). A denied read answers nothing, and the query is still
/// terminated, which is upstream's behaviour.
///
/// R2846 — with `connect`, a GET that reaches `@/<zid>/<whatami>/status/connect`
/// is also answered with the connection status document
/// ([`connect_status_json`]). It is gated by the READ permit alone, as every
/// admin leg is, so a node whose write permit is off still says so here —
/// which is how a host tells "writes are off" from "my write was lost".
///
/// `Err` when the observer's queryable table refuses the registration: full
/// at `caps::MAX_QUERYABLES`, or the key past `caps::MAX_KEYEXPR_BYTES`. Both
/// are reachable on the fixed backing (`bounded-heapless`), where the node
/// then answers no admin GET and must say so rather than run as if it did; on
/// the growable backing neither is ever returned.
#[cfg(not(feature = "session-slot"))]
pub fn host_admin_queryable(
    observer: &mut ApplicationLayerObserver,
    identity: NodeIdentity,
    status: &'static NodeStatus,
    config: Option<&'static (dyn ConfigView + Sync)>,
    connect: Option<&'static (dyn ConnectStatusSource + Sync)>,
) -> Result<(), RegisterError> {
    let pattern = admin_queryable_key(&identity.zid_hex, identity.whatami);
    let status_key = admin_connect_status_key(&identity.zid_hex, identity.whatami);
    // The two legs of the answer that cost something to prepare, each asked for by exactly one
    // key: the sessions are listed by the root document `@/<zid>/<whatami>` and by nothing else,
    // and the config is the one document of `@/<zid>/<whatami>/config`. A GET that names neither
    // (the `status/connect` one is the common) is answered without copying the session list or
    // rendering the config, which were done for every GET before.
    let mut root_key = String::new();
    wz_admin::adminspace::write_admin_root_key(&mut root_key, &identity.zid_hex, identity.whatami);
    let config_key = alloc::format!("{root_key}/config");
    let answer = BoxedQuerySink::new(move |query, out| {
        // The GET's keyexpr is looked at once for the three keys this closure asks about.
        let asked = wz_admin::adminspace::PreparedQuery::new(query.keyexpr);
        let wants_root = asked.intersects(&root_key);
        let wants_config = asked.intersects(&config_key);
        let (read, sessions) = if wants_root {
            status.snapshot()
        } else {
            (status.read_permitted(), Vec::new())
        };
        if read {
            if let Some(source) = connect {
                if asked.intersects(&status_key) {
                    let endpoints = status.endpoints();
                    // The document is written into a buffer on the stack; one that does not
                    // fit it (a node dialling many endpoints) is written again into a
                    // `String`, so no document is cut and the common one allocates nothing.
                    let mut stack: wz_session_core::text_out::FixedText<STATUS_DOC_STACK> =
                        wz_session_core::text_out::FixedText::new();
                    connect_status_json(source, &endpoints, &mut stack);
                    let heap;
                    let body: &str = match stack.finish() {
                        Ok(text) => text,
                        Err(_) => {
                            let mut grown = String::new();
                            connect_status_json(source, &endpoints, &mut grown);
                            heap = grown;
                            &heap
                        }
                    };
                    // A reply that cannot be sent is what upstream logs and
                    // moves past; this crate has no log channel, and there is
                    // nothing else to do with it, so it is dropped here.
                    let _ = out.send(wz_session_core::query_sink::AnswerParts::keyed_encoded(
                        &status_key,
                        body.as_bytes(),
                        Some((&wz_session_core::sample::EncodingHint::APPLICATION_JSON).into()),
                    ));
                }
            }
        }
        let mut config_json = String::new();
        if wants_config {
            match config {
                Some(view) => view.write_config_json(&mut config_json),
                None => config_json.push_str("{}"),
            }
        }
        let ctx = AdminAnswerCtx {
            zid_hex: &identity.zid_hex,
            whatami: identity.whatami,
            version: &identity.version,
            locators: &identity.locators,
            // §5.23 `adminspace-core` — this node's config is its connection
            // control, which holds `connect/endpoints` and nothing else, so no
            // document ever set `metadata` here: `null`, upstream's value for a
            // config that sets none.
            metadata_json: "null",
            read,
            stats: None,
            // This node holds unicast sessions only, so there is no group
            // member to list: upstream's answer for a node without one.
            multicast_peers: &[],
        };
        let _ = answer_admin_query(query, out, &ctx, &sessions, &[], &[], &config_json);
    });
    // `complete: false` is upstream's `QueryableInfoType::DEFAULT`, the value
    // the closure-taking `register` this replaced passed.
    observer
        .with_app(|app| {
            app.queryables
                .register_sink(&pattern, Locality::Any, false, answer)
        })
        .map(|_id| ())
}

// The tests drive the shell over the in-memory network and `Rc` handles, which
// the `session-slot` profile does not have (see the crate's `session-slot`).
#[cfg(all(test, feature = "held-sessions", not(feature = "session-slot")))]
mod tests {
    use super::*;
    use alloc::boxed::Box;
    use alloc::rc::Rc;
    use alloc::vec;

    use core::net::SocketAddr;
    use wz_codecs::lent::{
        Query, Request, RequestVariant, Wireexpr, WireexprNonlocal, WireexprVariant,
    };
    use wz_runtime_coop::ip_link::owned_link;
    use wz_runtime_coop::owned_session::owned_actions;
    use wz_runtime_coop::session_drive::SessionDatagramLink;
    use wz_runtime_coop::sync::Shared;
    use wz_runtime_coop::{ClockSource, CoopRuntime, CoopTime};
    use wz_session_core::driver_loop::IterationEvent;
    use wz_session_core::network_message::NetworkMessage;
    use wz_session_core::session_init_params::SessionInitParams;
    use wz_session_core::signing_key::SigningKey;
    use wz_session_core::WhatAmI;

    use crate::app_layer::dispatch_to;
    use crate::memory::{MemoryEnd, MemoryNetwork};

    #[derive(Clone, Default)]
    struct FrozenClock;
    impl ClockSource for FrozenClock {
        fn now_us(&self) -> u64 {
            0
        }
    }

    struct FixedConfig;
    impl ConfigView for FixedConfig {
        fn write_config_json(&self, out: &mut dyn TextOut) {
            out.push_str(r#"{"connect":{"endpoints":["tcp/10.0.0.9:7447"]}}"#);
        }
    }

    /// A control whose write permit is OFF and whose last write was refused
    /// for it: the state a host must be able to read.
    struct WritesOff;
    impl ConnectStatusSource for WritesOff {
        fn write_permit(&self) -> bool {
            false
        }
        fn write_last_write_json(&self, out: &mut dyn TextOut) {
            out.push_str(r#"{"verdict":"denied"}"#);
        }
    }

    /// R2846 — the document itself, every state and the escaping.
    #[test]
    fn the_connect_status_document_names_every_state() {
        let mut out = String::new();
        connect_status_json(
            &WritesOff,
            &[
                EndpointStatus {
                    endpoint: String::from("udp/10.0.0.1:7447"),
                    status: DialStatus::Live { established: true },
                },
                EndpointStatus {
                    endpoint: String::from("udp/10.0.0.2:7447"),
                    status: DialStatus::Waiting { retry_in_ms: 2000 },
                },
                EndpointStatus {
                    endpoint: String::from("udp/10.0.0.3:7447"),
                    status: DialStatus::Refused {
                        reason: "multi_link_group",
                    },
                },
            ],
            &mut out,
        );
        std::assert_eq!(
            out,
            concat!(
                r#"{"permissions":{"write":false},"last_write":{"verdict":"denied"},"endpoints":["#,
                r#"{"endpoint":"udp/10.0.0.1:7447","state":"live","established":true},"#,
                r#"{"endpoint":"udp/10.0.0.2:7447","state":"waiting","retry_in_ms":2000},"#,
                r#"{"endpoint":"udp/10.0.0.3:7447","state":"refused","reason":"multi_link_group"}]}"#
            )
        );
    }

    fn get(key: &str, rid: wz_session_core::wire_id::RequestId) -> Vec<NetworkMessage> {
        let request = Request {
            rid,
            keyexpr: Wireexpr {
                body: WireexprVariant::WireexprNonlocal(WireexprNonlocal {
                    id: 0,
                    suffix_len: Some(key.len() as u64).into(),
                    suffix: Some(wz_codecs::Text::try_from(key).unwrap()).into(),
                }),
            },
            body: RequestVariant::CodecZenohQuery(Query::default()),
            ..Request::default()
        };
        vec![NetworkMessage::Request(Box::new(
            request
                .try_into_owned_in::<wz_session_core::wire::WireStorage>()
                .unwrap(),
        ))]
    }

    /// The node answers upstream's admin GET over a link with the shared
    /// answerer: the root leg carries `sessions` and the peer the status
    /// holds, the `config` leg carries what the config view wrote, and a denied
    /// read puts neither on the wire. The CONTROL is the same GET before the
    /// queryable exists.
    #[test]
    fn the_admin_get_is_answered_from_the_nodes_status() {
        static STATUS: NodeStatus = NodeStatus::new(true);
        static CONFIG: FixedConfig = FixedConfig;
        static WRITES_OFF: WritesOff = WritesOff;

        let net = MemoryNetwork::new();
        let node_at = SocketAddr::from(([10, 0, 0, 1], 7481));
        let peer_at = SocketAddr::from(([10, 0, 0, 2], 7482));
        let driver = net.bind(node_at, Some(peer_at)).expect("bind node end");
        let peer = net.bind(peer_at, Some(node_at)).expect("bind peer end");
        let runtime = CoopRuntime::try_new(FrozenClock).expect("the heap has room");
        let clock = CoopTime::new(&runtime);
        let Ok(opened) = owned_link(driver) else {
            panic!("a link bound just now has one handle");
        };
        // The session owns the node's end; its parts keep the link while the answers leave.
        let (_key, link) = owned_actions::<FrozenClock, MemoryEnd, Shared, _>(
            opened,
            SessionInitParams {
                whatami: WhatAmI::Peer,
                zid: [0xa1, 0xb2].into(),
                seq_num_res: wz_session_core::policy::SnResolution::Bits32,
                req_id_res: 2,
                batch_size: 1024,
                lease_ms: 10_000,
                keep_alive: wz_session_core::session_init_params::KeepAliveConf::PICO,
                initial_sn: 0,
                cookie: vec![0u8; 16],
                tx_queue: wz_session_core::session_init_params::TxQueueConf::of_snapshot(
                    &wz_session_core::policy::SessionPolicy::defaults(),
                    &wz_session_core::limits::SessionLimits::BUILD,
                ),
                link_rx: wz_session_core::session_init_params::LinkRxConf::default(),
                policy: wz_session_core::policy::SessionPolicy::defaults(),
                limits: wz_session_core::limits::SessionLimits::BUILD,
                cookie_signing_key: SigningKey::new(vec![7u8; 32]).expect("key").into(),
                region: None,
                key_gate: wz_session_core::session_init_params::OutboundKeyGate::Canon,
            },
            clock,
        )
        .expect("the heap has room");
        // The session's own handle on the actions, as its pump and its event sink hold it.
        let actions = link.actions().clone();
        // The answers leave as data sends, which a session lets through only once established.
        actions.enter_established();
        let observer = Rc::new(RefCell::new(ApplicationLayerObserver::new()));
        let mut on_event = dispatch_to(observer.clone(), actions.clone());

        // Whether any datagram the peer received carries `needle`.
        let wire_has = |needle: &[u8]| {
            let mut seen = false;
            while peer.recv_with(&mut |bytes| {
                seen |= bytes.windows(needle.len()).any(|w| w == needle);
            }) {}
            seen
        };

        // CONTROL: no queryable, no local_data on the wire.
        crate::lend_frame(&get("@/b2a1/peer", 1), |event| {
            on_event(event);
        });
        std::assert!(!wire_has(b"\"sessions\""));

        STATUS.set_sessions(vec![AdminSession {
            peer_zid_hex: String::from("c3d4"),
            whatami: Some(String::from("router")),
            ..AdminSession::default()
        }]);
        host_admin_queryable(
            &mut observer.borrow_mut(),
            NodeIdentity {
                zid_hex: String::from("b2a1"),
                whatami: "peer",
                version: String::from("wz-test"),
                locators: vec![String::from("udp/127.0.0.1:7481")],
            },
            &STATUS,
            Some(&CONFIG),
            Some(&WRITES_OFF),
        )
        .expect("a fresh observer takes the admin queryable");

        crate::lend_frame(&get("@/b2a1/peer", 2), |event| {
            on_event(event);
        });
        std::assert!(wire_has(b"\"sessions\""), "local_data left on the wire");

        crate::lend_frame(&get("@/b2a1/peer", 3), |event| {
            on_event(event);
        });
        std::assert!(wire_has(b"c3d4"), "the status's peer is in sessions");

        crate::lend_frame(&get("@/b2a1/peer/config", 4), |event| {
            on_event(event);
        });
        std::assert!(wire_has(b"tcp/10.0.0.9:7447"), "the config leg read back");

        // R2846 — the connection status leg, readable with writes OFF, naming
        // the refusal in the node's words. The root GET is its CONTROL: the
        // leg is its own key and does not ride on upstream's `local_data`.
        STATUS.set_endpoints(vec![EndpointStatus {
            endpoint: String::from("udp/10.0.0.3:7447"),
            status: DialStatus::Refused {
                reason: "multi_link_group",
            },
        }]);
        crate::lend_frame(&get("@/b2a1/peer", 6), |event| {
            on_event(event);
        });
        std::assert!(
            !wire_has(b"multi_link_group"),
            "CONTROL: not on the root leg"
        );
        crate::lend_frame(&get("@/b2a1/peer/status/connect", 7), |event| {
            on_event(event);
        });
        std::assert!(wire_has(b"multi_link_group"), "the refusal's reason");
        crate::lend_frame(&get("@/b2a1/peer/status/connect", 8), |event| {
            on_event(event);
        });
        std::assert!(
            wire_has(b"\"verdict\":\"denied\""),
            "the last write's verdict"
        );
        crate::lend_frame(&get("@/b2a1/peer/**", 9), |event| {
            on_event(event);
        });
        std::assert!(wire_has(b"\"write\":false"), "a ** GET reaches it too");

        STATUS.set_read_permit(false);
        crate::lend_frame(&get("@/b2a1/peer", 5), |event| {
            on_event(event);
        });
        std::assert!(!wire_has(b"\"sessions\""), "a denied read answers nothing");
        crate::lend_frame(&get("@/b2a1/peer/status/connect", 10), |event| {
            on_event(event);
        });
        std::assert!(!wire_has(b"multi_link_group"), "nor the status leg");
    }

    /// The batch the rig's session announces.
    const RIG_BATCH: u16 = 1024;
    /// What a reply adds to the document it carries, at most: the frame and response headers, the
    /// key and the encoding.
    const REPLY_HEADROOM: usize = 128;

    /// The rig the two tests below share: a node with one session and one dialled endpoint, its
    /// admin queryable registered, a peer on the other end of an in-memory link.
    fn rig(
        status: &'static NodeStatus,
    ) -> (
        impl FnMut(IterationEvent<'_, '_>),
        wz_runtime_coop::link_cells::CellRc<crate::memory::MemoryEnd>,
    ) {
        static CONFIG: FixedConfig = FixedConfig;
        static WRITES_OFF: WritesOff = WritesOff;
        let net = MemoryNetwork::new();
        let node_at = SocketAddr::from(([10, 0, 0, 1], 7491));
        let peer_at = SocketAddr::from(([10, 0, 0, 2], 7492));
        let driver = net.bind(node_at, Some(peer_at)).expect("bind node end");
        let peer = net.bind(peer_at, Some(node_at)).expect("bind peer end");
        let runtime = CoopRuntime::try_new(FrozenClock).expect("the heap has room");
        let clock = CoopTime::new(&runtime);
        let Ok(opened) = owned_link(driver) else {
            panic!("a link bound just now has one handle");
        };
        // The session owns the node's end; its parts keep the link while the answers leave.
        let (_key, link) = owned_actions::<FrozenClock, MemoryEnd, Shared, _>(
            opened,
            SessionInitParams {
                whatami: WhatAmI::Peer,
                zid: [0xa1, 0xb2].into(),
                seq_num_res: wz_session_core::policy::SnResolution::Bits32,
                req_id_res: 2,
                batch_size: RIG_BATCH,
                lease_ms: 10_000,
                keep_alive: wz_session_core::session_init_params::KeepAliveConf::PICO,
                initial_sn: 0,
                cookie: vec![0u8; 16],
                tx_queue: wz_session_core::session_init_params::TxQueueConf::of_snapshot(
                    &wz_session_core::policy::SessionPolicy::defaults(),
                    &wz_session_core::limits::SessionLimits::BUILD,
                ),
                link_rx: wz_session_core::session_init_params::LinkRxConf::default(),
                policy: wz_session_core::policy::SessionPolicy::defaults(),
                limits: wz_session_core::limits::SessionLimits::BUILD,
                cookie_signing_key: SigningKey::new(vec![7u8; 32]).expect("key").into(),
                region: None,
                key_gate: wz_session_core::session_init_params::OutboundKeyGate::Canon,
            },
            clock,
        )
        .expect("the heap has room");
        // The session's own handle on the actions, as its pump and its event sink hold it.
        let actions = link.actions().clone();
        // The answers leave as data sends, which a session lets through only once established.
        actions.enter_established();
        let observer = Rc::new(RefCell::new(ApplicationLayerObserver::new()));
        let on_event = dispatch_to(observer.clone(), actions.clone());
        status.set_sessions(vec![AdminSession {
            peer_zid_hex: String::from("c3d4"),
            whatami: Some(String::from("router")),
            ..AdminSession::default()
        }]);
        host_admin_queryable(
            &mut observer.borrow_mut(),
            NodeIdentity {
                zid_hex: String::from("b2a1"),
                whatami: "peer",
                version: String::from("wz-test"),
                locators: vec![String::from("udp/127.0.0.1:7491")],
            },
            status,
            Some(&CONFIG),
            Some(&WRITES_OFF),
        )
        .expect("a fresh observer takes the admin queryable");
        // Keep the runtime and the link, which holds the actions, for as long as the rig is used.
        core::mem::forget(runtime);
        core::mem::forget(link);
        (on_event, peer)
    }

    /// What a GET names is what it is answered with, and nothing is prepared for a leg it does
    /// not name: the `**` GET reaches every leg (the sessions, the config, the status), a GET of
    /// the config key reaches the config and not the sessions, and a GET of the status key
    /// reaches neither. The lazy preparation of the sessions and the config must not take a
    /// document from a GET that asks for it.
    #[test]
    fn a_get_is_answered_with_exactly_the_legs_it_names() {
        static STATUS: NodeStatus = NodeStatus::new(true);
        let (mut on_event, peer) = rig(&STATUS);
        let mut wire = |key: &str, rid: wz_session_core::wire_id::RequestId| {
            crate::lend_frame(&get(key, rid), |event| {
                on_event(event);
            });
            let mut seen = Vec::new();
            while peer.recv_with(&mut |bytes| seen.extend_from_slice(bytes)) {}
            let has = |needle: &[u8]| seen.windows(needle.len()).any(|w| w == needle);
            (
                has(b"c3d4"),
                has(b"tcp/10.0.0.9:7447"),
                has(b"\"write\":false"),
            )
        };
        // (sessions, config, status): the status leg's `permissions` document.
        std::assert_eq!(
            wire("@/b2a1/peer/**", 1),
            (true, true, true),
            "** names every leg"
        );
        std::assert_eq!(
            wire("@/b2a1/peer", 2),
            (true, false, false),
            "the root names sessions"
        );
        std::assert_eq!(
            wire("@/b2a1/peer/config", 3),
            (false, true, false),
            "config names config"
        );
        std::assert_eq!(
            wire("@/b2a1/peer/status/connect", 4),
            (false, false, true),
            "status names the status"
        );
        std::assert_eq!(
            wire("@/b2a1/peer/*", 5),
            (false, true, false),
            "one chunk: config only"
        );
    }

    /// The `status/connect` document is written on the stack when it fits and into a `String`
    /// when it does not, and the two are the same document: a node dialling enough endpoints that
    /// the document passes the stack buffer still answers it whole, byte for byte. The larger
    /// document is kept inside the rig's batch, because what is held here is the document and
    /// not the transport: a build without transport fragmentation refuses a message past the
    /// batch, as zenoh-pico built without fragmentation does.
    #[test]
    fn a_status_document_larger_than_the_stack_buffer_is_answered_whole() {
        static STATUS: NodeStatus = NodeStatus::new(true);
        let (mut on_event, peer) = rig(&STATUS);
        let rows = |count: usize| {
            (0..count)
                .map(|i| EndpointStatus {
                    endpoint: alloc::format!("udp/10.0.{}.{}:7447", i / 200, i % 200 + 1),
                    status: DialStatus::Waiting { retry_in_ms: 2000 },
                })
                .collect::<Vec<_>>()
        };
        let document = |endpoints: &[EndpointStatus]| {
            let mut text = String::new();
            connect_status_json(&WritesOff, endpoints, &mut text);
            text
        };
        let mut wire_of = |rid: wz_session_core::wire_id::RequestId| {
            crate::lend_frame(&get("@/b2a1/peer/status/connect", rid), |event| {
                on_event(event);
            });
            let mut seen = Vec::new();
            while peer.recv_with(&mut |bytes| seen.extend_from_slice(bytes)) {}
            seen
        };
        let holds =
            |wire: &[u8], text: &str| wire.windows(text.len()).any(|w| w == text.as_bytes());
        let few = rows(3);
        let small = document(&few);
        std::assert!(
            small.len() <= STATUS_DOC_STACK,
            "three endpoints fit the stack"
        );
        STATUS.set_endpoints(few);
        std::assert!(holds(&wire_of(1), &small), "the stack's document, whole");
        // About 65 bytes and 70 for each endpoint: ten pass the stack and fit one batch.
        let many = rows(10);
        let large = document(&many);
        std::assert!(
            large.len() > STATUS_DOC_STACK,
            "ten endpoints pass the stack"
        );
        std::assert!(
            large.len() + REPLY_HEADROOM < usize::from(RIG_BATCH),
            "the reply carrying the document fits the rig's batch"
        );
        STATUS.set_endpoints(many);
        std::assert!(
            holds(&wire_of(2), &large),
            "the document the stack could not hold, whole, its last endpoint included"
        );
    }

    /// The admin GET the node answers most, repeated, for a profiler to run under: `valgrind
    /// --tool=callgrind` of this test says where the instructions of one answered GET go. It
    /// asserts that every GET was answered, which is what keeps it from profiling a no-op.
    #[test]
    #[ignore = "a profiling harness, not a check; run it with --ignored under callgrind"]
    fn profile_the_status_get_loop() {
        static STATUS: NodeStatus = NodeStatus::new(true);
        let (mut on_event, peer) = rig(&STATUS);
        let mut answered = 0u32;
        for rid in 0..2000 {
            crate::lend_frame(&get("@/b2a1/peer/status/connect", rid), |event| {
                on_event(event);
            });
            while peer.recv_with(&mut |_| {}) {
                answered += 1;
            }
        }
        // Two datagrams a GET: the reply, and the marker that ends the query.
        std::assert_eq!(answered, 4000);
    }
}
