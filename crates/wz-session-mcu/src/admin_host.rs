// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R2828 (§5.23 `adminspace-write`) — an MCU node HOSTS upstream's
//! `connect/endpoints` config write.
//!
//! `wz_admin::admin_connect` decides a write; this module is where a
//! running node receives one. It registers, on the node's application-layer
//! observer (`crate::app_layer`), a subscriber for the node's own config
//! space, `@/<zid>/<whatami>/config/**` — the key upstream's admin space
//! subscribes to — and applies each verdict to a
//! [`crate::admin_host::ConnectControl`] the rest of
//! the firmware reads: the dial layer takes the endpoint list from it, and a
//! host can change the permit on it.
//!
//! ## Why the control is `'static`
//!
//! A subscriber callback must be `Send` (the observer's registry is shared
//! with the AP, where it is), and the MCU session bundle is `Rc` because
//! `alloc::sync::Arc` does not exist on ARMv6-M. A node's connection control
//! lives as long as the firmware does, so it is a `&'static` behind a
//! `wz_runtime_coop::cs::Mutex`: `Send + Sync` on every target, no `Arc`, and the
//! same primitive the cooperative runtime already locks with, entered through its
//! `cs::with` so a host build takes the runtime's host lock and an image its own
//! critical section.
//!
//! ## What a refused write changes: nothing
//!
//! The verdict is decided into scratch storage, and only `Replace` or `Remove`
//! touches the live list. A denied, malformed or over-long write leaves the
//! node holding exactly the sessions it held;
//! [`crate::admin_host::ConnectControl::last_outcome`] is where the refusal
//! can be read, since upstream only logs it.

#[cfg(not(feature = "session-slot"))]
use alloc::string::String;
use core::cell::RefCell;

use wz_admin::admin_config_space::write_config_space_pattern;
use wz_admin::admin_connect::{
    parse_connect_endpoints_write, ConnectEndpoints, ConnectWriteOutcome,
};
use wz_runtime_coop::cs::Mutex;
use wz_session_core::lifecycle_monitor::{Asker, Monitor, Request, WritePermission};

use crate::decision_log::{DecisionLog, DECISION_ROWS};

/// The write as it arrived, which [`ConnectControl::apply`] takes: named here as well as in
/// `wz_admin::admin_connect`, so a host that drives this module names the types of its
/// signatures through it.
pub use wz_admin::admin_connect::ConfigWriteBody;
use wz_session_core::locality::Locality;
#[cfg(not(feature = "session-slot"))]
use wz_session_core::observer::ApplicationLayerObserver;
use wz_session_core::registry_error::RegisterError;
use wz_session_core::sample_kind::SampleKind;
#[cfg(not(feature = "session-slot"))]
use wz_session_core::sink::BoxedSink;
#[cfg(feature = "session-slot")]
use wz_session_core::sink::FnSink;
use wz_session_core::sink::SampleRef;
#[cfg(feature = "session-slot")]
use wz_session_core::text_out::FixedText;
#[cfg(any(feature = "adminspace-fixed", feature = "session-slot"))]
use wz_session_core::text_out::TextOut;

struct State {
    permit_write: bool,
    live: ConnectEndpoints,
    generation: u32,
    last: Option<ConnectWriteOutcome>,
    /// R2851 — how many writes this control has RECEIVED, applied
    /// or refused. `generation` moves only on an applied one; this moves on
    /// every one, which is what lets a host tell its own verdict from an
    /// earlier one that reads the same.
    writes: u32,
}

/// A node's runtime connection control: the endpoints it should hold
/// sessions with, and whether a remote config write may change them.
///
/// A write is a request of the verb `Configure` to the node's reference monitor
/// (decision D16 of `docs/session-lifecycle-intent.md`), decided before its
/// value is read and kept in [`Self::decisions`]. The policy is the write
/// permission the control is made with, a grant of the verb to anyone
/// (`WritePermission`): a write arrives as a sample, which proves no writer.
pub struct ConnectControl {
    state: Mutex<RefCell<State>>,
    record: DecisionLog<DECISION_ROWS>,
}

impl ConnectControl {
    /// A control with no endpoints yet. `permit_write` is the node's
    /// `adminspace.permissions.write`; upstream's default is `false`.
    ///
    /// `const`, so firmware can place it in a `static`.
    pub const fn new(permit_write: bool) -> Self {
        Self {
            state: Mutex::new(RefCell::new(State {
                permit_write,
                live: ConnectEndpoints::new(),
                generation: 0,
                last: None,
                writes: 0,
            })),
            record: DecisionLog::new(),
        }
    }

    /// The record of the monitor's decisions on the writes this control received.
    pub fn decisions(&self) -> &DecisionLog<DECISION_ROWS> {
        &self.record
    }

    /// Whether a write is permitted now: the write permission, read under the lock.
    fn permits_writes(&self) -> bool {
        wz_runtime_coop::cs::with(|cs| self.state.borrow(cs).borrow().permit_write)
    }

    /// Change the write permit at runtime, as upstream's
    /// `adminspace/permissions/write` does.
    pub fn set_write_permit(&self, permit: bool) {
        wz_runtime_coop::cs::with(|cs| self.state.borrow(cs).borrow_mut().permit_write = permit);
    }

    /// The endpoint list and the generation it was written at. The generation
    /// moves on every applied write, so a dial layer that remembers the last
    /// one it acted on knows when to act again.
    pub fn endpoints(&self) -> (u32, ConnectEndpoints) {
        wz_runtime_coop::cs::with(|cs| {
            let s = self.state.borrow(cs).borrow();
            (s.generation, s.live.clone())
        })
    }

    /// The generation [`Self::endpoints`] would report, without copying the list: what a loop
    /// that only asks whether a write has landed reads on every pass, the list being read only
    /// when it has.
    pub fn generation(&self) -> u32 {
        wz_runtime_coop::cs::with(|cs| self.state.borrow(cs).borrow().generation)
    }

    /// The verdict on the most recent write this node received, applied or
    /// not. `None` before the first.
    pub fn last_outcome(&self) -> Option<ConnectWriteOutcome> {
        wz_runtime_coop::cs::with(|cs| self.state.borrow(cs).borrow().last.clone())
    }

    /// A permitted PUT of `payload` on this node's own key, for tests of the
    /// layers that read the control.
    #[cfg(test)]
    pub(crate) fn apply_for_test(&self, payload: &[u8]) {
        self.apply(
            "a1b2",
            "peer",
            "@/a1b2/peer/config/connect/endpoints",
            ConfigWriteBody::Put(payload),
        );
    }

    /// Decide one config write as the subscriber of `host_connect_writes` does and
    /// apply the verdict: the monitor first, then whether the key is this node's own
    /// config space, then the value. `zid_hex` and `whatami` name this node,
    /// `keyexpr` is the key the write arrived on.
    ///
    /// The monitor decides a `Configure` of `keyexpr` asked by nobody shown over
    /// the admin space (`Asker::admin_write`), and records it, before the lock
    /// that applies the write is taken: the policy and the record take the same
    /// critical section themselves. A refusal is the outcome `Denied`.
    ///
    /// Public so an image that learns its endpoints some other way than a remote
    /// write (a list it read from its own flash at boot) takes them through the SAME
    /// decision, permit and bounds included, and so a host test can write a node's
    /// list without a session to carry the write. The verdict is
    /// [`last_outcome`](Self::last_outcome).
    pub fn apply(&self, zid_hex: &str, whatami: &str, keyexpr: &str, body: ConfigWriteBody<'_>) {
        let policy = WritePermission(self.permits_writes());
        let permitted = Monitor::new(&policy, &self.record)
            .decide(true, &Request::configure(Asker::admin_write(keyexpr)))
            .permits();
        let mut scratch = ConnectEndpoints::new();
        wz_runtime_coop::cs::with(|cs| {
            let mut s = self.state.borrow(cs).borrow_mut();
            let outcome = parse_connect_endpoints_write(
                zid_hex,
                whatami,
                keyexpr,
                body,
                permitted,
                &mut scratch,
            );
            match outcome {
                ConnectWriteOutcome::Replace => {
                    s.live = scratch;
                    s.generation = s.generation.wrapping_add(1);
                }
                ConnectWriteOutcome::Remove => {
                    s.live.clear();
                    s.generation = s.generation.wrapping_add(1);
                }
                _ => {}
            }
            s.last = Some(outcome);
            s.writes = s.writes.wrapping_add(1);
        });
    }
}

/// What a host wrote is what the connection manager holds sessions with.
impl crate::connect_manager::EndpointSource for ConnectControl {
    fn generation(&self) -> u32 {
        ConnectControl::generation(self)
    }

    fn endpoints(&self) -> (u32, ConnectEndpoints) {
        ConnectControl::endpoints(self)
    }
}

/// R2829 — the control IS the config the `config` leg of the admin GET
/// reports, so a host that wrote `connect/endpoints` can read it back at
/// `@/<zid>/<whatami>/config`. Keys are spelled as upstream's config document
/// spells them; only the part this node holds is present.
#[cfg(feature = "adminspace-fixed")]
impl crate::admin_status::ConfigView for ConnectControl {
    fn write_config_json(&self, out: &mut dyn TextOut) {
        let (permit_write, list) = wz_runtime_coop::cs::with(|cs| {
            let s = self.state.borrow(cs).borrow();
            (s.permit_write, s.live.clone())
        });
        out.push_str(r#"{"connect":{"endpoints":"#);
        push_connect_endpoints(&list, out);
        out.push_str(r#"},"adminspace":{"permissions":{"write":"#);
        out.push_str(if permit_write { "true" } else { "false" });
        out.push_str("}}}");
    }
}

/// R2846 — the control is also what `status/connect` reads: the
/// write permit, and the verdict on the last write, so a refused write is
/// reported in the node's own words instead of only leaving the list as it
/// was. Each verdict is its variant's name; a malformed value adds where the
/// parse stopped and what it expected there.
#[cfg(feature = "adminspace-fixed")]
impl crate::admin_status::ConnectStatusSource for ConnectControl {
    fn write_permit(&self) -> bool {
        self.permits_writes()
    }

    /// R2851 — every verdict carries `seq`, the number of writes
    /// this node has received counting this one, so a host that reads `seq`
    /// before it writes (`null` reads as 0) knows a verdict with a HIGHER
    /// `seq` answers a write made after that read. Verdict and number are read
    /// under one lock, so they always belong to the same write.
    fn write_last_write_json(&self, out: &mut dyn TextOut) {
        let (last, seq) = wz_runtime_coop::cs::with(|cs| {
            let s = self.state.borrow(cs).borrow();
            (s.last.clone(), s.writes)
        });
        let verdict = match last {
            None => {
                out.push_str("null");
                return;
            }
            Some(ConnectWriteOutcome::Malformed(e)) => {
                let _ = write!(
                    out,
                    r#"{{"seq":{seq},"verdict":"malformed","offset":{}"#,
                    e.offset
                );
                out.push_str(r#","expected":"#);
                wz_session_core::json::escape_into(e.expected, out);
                out.push('}');
                return;
            }
            Some(ConnectWriteOutcome::NotThisSpace) => "not_this_space",
            Some(ConnectWriteOutcome::AmbiguousSpaceAddress) => "ambiguous_space_address",
            Some(ConnectWriteOutcome::Denied) => "denied",
            Some(ConnectWriteOutcome::OtherKey) => "other_key",
            Some(ConnectWriteOutcome::TooMany) => "too_many",
            Some(ConnectWriteOutcome::EndpointTooLong) => "endpoint_too_long",
            Some(ConnectWriteOutcome::NotAnEndpoint) => "not_an_endpoint",
            Some(ConnectWriteOutcome::Replace) => "replace",
            Some(ConnectWriteOutcome::Remove) => "remove",
        };
        let _ = write!(out, r#"{{"seq":{seq},"verdict":"#);
        wz_session_core::json::escape_into(verdict, out);
        out.push('}');
    }
}

/// R2841 — the endpoint list as upstream serializes its `EndPoints`: a bare
/// entry as a string, a group as `{"strategy":…,"locators":[…]}` (the derive on
/// its `Locators`, strategy in camelCase), so what was written reads back in
/// the form it was written, an empty group included.
#[cfg(feature = "adminspace-fixed")]
fn push_connect_endpoints(
    list: &[wz_session_core::connect_endpoints::ConnectEntry],
    out: &mut dyn TextOut,
) {
    // R2843 — the entry type is named HERE, not in the module's `use` list:
    // this function is its only user and exists only under `adminspace-core`,
    // so a module-scope import was unused in an `adminspace-write`-only build
    // and Layer C1m failed it under `-D warnings` (hosted run 35989144794).
    use wz_session_core::json::{escape_into, push_str_array};
    out.push('[');
    let mut rest = list;
    let mut first = true;
    while let Some((entry, after_entry)) = rest.split_first() {
        if !first {
            out.push(',');
        }
        first = false;
        match entry.group {
            None => {
                escape_into(entry.as_str(), out);
                rest = after_entry;
            }
            Some(group) => {
                out.push_str(r#"{"strategy":"#);
                escape_into(group.strategy.as_str(), out);
                out.push_str(r#","locators":"#);
                // The group is the run of entries that name it, this one first, so the run is
                // never empty and never longer than what is left.
                let run = rest
                    .iter()
                    .take_while(|e| e.group.map(|g| g.index) == Some(group.index))
                    .count();
                let (members, after_group) = rest.split_at_checked(run).unwrap_or((rest, &[]));
                push_str_array(
                    members.iter().map(|e| e.as_str()).filter(|s| !s.is_empty()),
                    out,
                );
                out.push('}');
                rest = after_group;
            }
        }
    }
    out.push(']');
}

/// Subscribe `observer` to the config space of the node `zid_hex` /
/// `whatami` and apply every write it receives to `control`.
///
/// A PUT is decided as a replace and a DEL as a remove, the two sample kinds
/// there are.
///
/// `Err` when the observer's subscriber table refuses the registration: full
/// at `caps::MAX_SUBSCRIPTIONS`, or the pattern past `caps::MAX_KEYEXPR_BYTES`.
/// Both are reachable on the fixed backing (`bounded-heapless`), where the
/// node then hosts no config writes and must say so rather than run as if it
/// did; on the growable backing neither is ever returned.
///
/// Absent under `session-slot` (fixed-memory step S9c), whose form is
/// `host_connect_writes_fixed`: the same registration on the process-wide
/// subscriber table of the slot observer, with the node's zid and role held in
/// fixed text and no `String`.
#[cfg(not(feature = "session-slot"))]
pub fn host_connect_writes(
    observer: &mut ApplicationLayerObserver,
    zid_hex: &str,
    whatami: &str,
    control: &'static ConnectControl,
) -> Result<(), RegisterError> {
    let mut pattern = String::new();
    // Writing into a `String` cannot fail.
    let _ = write_config_space_pattern(&mut pattern, zid_hex, whatami);
    let zid_hex = String::from(zid_hex);
    let whatami = String::from(whatami);
    observer
        .register_subscriber(
            &pattern,
            Locality::Any,
            BoxedSink::new(move |sample: &SampleRef<'_>| {
                if let Some(body) = body_of(sample) {
                    control.apply(&zid_hex, &whatami, sample.keyexpr, body);
                }
            }),
        )
        .map(|_id| ())
}

/// `host_connect_writes` for the slot profile: subscribe `subscribers`, the
/// application's table of the slot observer
/// (`wz_session_core::slot_observer::SlotObserver::subscribers`), to the config
/// space of the node `zid_hex` / `whatami` and apply every write it receives to
/// `control`.
///
/// The pattern is built in fixed text and the sink is a closed [`ConnectWriteSink`]
/// that keeps the zid in fixed text beside the control it applies to, so the
/// registration allocates nothing: the table is typed by the sink and holds it inline.
///
/// `Err` when the table refuses the registration: full, a pattern past
/// `caps::MAX_KEYEXPR_BYTES`, or a zid wider than a zenoh id (32 digits) that no
/// real node has, which is refused by the pattern's own overflow and not cut.
#[cfg(feature = "session-slot")]
pub fn host_connect_writes_fixed(
    subscribers: &mut wz_session_core::pubsub::SubscriberTable<ConnectWriteSink>,
    zid_hex: &str,
    whatami: &'static str,
    control: &'static ConnectControl,
) -> Result<(), RegisterError> {
    let mut pattern: FixedText<{ wz_session_core::caps::MAX_KEYEXPR_BYTES }> = FixedText::new();
    // A refusal is recorded by the text itself and read at `finish`.
    let _ = write_config_space_pattern(&mut pattern, zid_hex, whatami);
    let pattern = pattern
        .finish()
        .map_err(|_| RegisterError::KeyexprTooLong)?;
    let mut zid: FixedText<32> = FixedText::new();
    zid.push_str(zid_hex);
    if zid.overflowed() {
        return Err(RegisterError::KeyexprTooLong);
    }
    subscribers
        .register_sink(
            pattern,
            Locality::Any,
            FnSink::new(
                ConnectWriteState {
                    control,
                    zid,
                    whatami,
                },
                apply_connect_write,
            ),
        )
        .map(|_id| ())
}

/// What the config-write subscriber of the slot profile holds: the control a write
/// is applied to, and the node's identity, which is part of the key a write names.
#[cfg(feature = "session-slot")]
pub struct ConnectWriteState {
    control: &'static ConnectControl,
    zid: FixedText<32>,
    whatami: &'static str,
}

/// The sink of the slot profile's config-write subscriber ([`host_connect_writes_fixed`]).
#[cfg(feature = "session-slot")]
pub type ConnectWriteSink = FnSink<ConnectWriteState>;

#[cfg(feature = "session-slot")]
fn apply_connect_write(state: &mut ConnectWriteState, sample: &SampleRef<'_>) {
    if let Some(body) = body_of(sample) {
        state
            .control
            .apply(state.zid.prefix(), state.whatami, sample.keyexpr, body);
    }
}

/// The config write `sample` is, its payload read where it lies. `None` for a payload in
/// pieces, which the decoder, holding no memory to join them in, cannot read: a session of this
/// host neither puts one nor receives one, since only a C program's chained bytes are put in
/// pieces, so no write of it is passed over.
fn body_of<'a>(sample: &SampleRef<'a>) -> Option<ConfigWriteBody<'a>> {
    Some(match sample.kind {
        SampleKind::Put => ConfigWriteBody::Put(sample.payload.flat()?),
        SampleKind::Del => ConfigWriteBody::Del,
    })
}

// The tests drive an `ApplicationLayerObserver`, the growable profile's; the slot
// profile's registration is witnessed by `tests/admin_node_slot.rs`.
#[cfg(all(test, not(feature = "session-slot")))]
mod tests {
    use super::*;
    use alloc::boxed::Box;
    use alloc::vec;
    use alloc::vec::Vec;

    use wz_codecs::lent::{Push, PushVariant, Wireexpr, WireexprNonlocal, WireexprVariant};
    use wz_session_core::network_message::NetworkMessage;

    const ZID: &str = "a1b2";
    const KEY: &str = "@/a1b2/peer/config/connect/endpoints";

    /// A put in one slice is the write of its bytes and a delete the write of none; a put in
    /// pieces is no write the decoder reads. Turned red by a body read from the first piece alone.
    #[test]
    fn a_put_in_pieces_is_no_write_the_decoder_reads() {
        use wz_session_core::byte_run::{Rest, RunRef};
        let put = SampleRef::new(
            KEY,
            b"[]",
            SampleKind::Put,
            wz_session_core::reliability::Reliability::Reliable,
        );
        assert_eq!(body_of(&put), Some(ConfigWriteBody::Put(b"[]")));
        let del = SampleRef {
            kind: SampleKind::Del,
            ..put
        };
        assert_eq!(body_of(&del), Some(ConfigWriteBody::Del));
        let tail = RunRef::of(b"]");
        let rest = Rest::walked(&tail);
        let run = RunRef::along(b"[", &rest);
        assert_eq!(
            run.is_some(),
            RunRef::LENDS_REST,
            "a rest only where a run holds one"
        );
        let Some(payload) = run else {
            return;
        };
        assert_eq!(body_of(&SampleRef { payload, ..put }), None);
    }

    fn put(key: &str, payload: &[u8]) -> NetworkMessage {
        let mut push = Push {
            keyexpr: Wireexpr {
                body: WireexprVariant::WireexprNonlocal(WireexprNonlocal {
                    id: 0,
                    suffix_len: Some(key.len() as u64).into(),
                    suffix: Some(wz_codecs::Text::try_from(key).unwrap()).into(),
                }),
            },
            ..Push::default()
        };
        if let PushVariant::CodecZenohMsgPut(ref mut msg) = push.body {
            msg.payload_len = Some(payload.len() as u64).into();
            msg.extensions_has_0x12 = wz_codecs::msg_put::MsgPutExtensionsHas0x12::NotHas0x12 {
                extensions: None,
                payload: wz_codecs::Bytes::try_from(payload).unwrap(),
            };
        }
        NetworkMessage::Push(Box::new(
            push.try_into_owned_in::<wz_session_core::wire::WireStorage>()
                .unwrap(),
        ))
    }

    fn deliver(observer: &mut ApplicationLayerObserver, message: NetworkMessage) {
        let outcome = vec![message];
        crate::lend_frame(&outcome, |event| {
            observer.dispatch_event(event, &wz_session_core::declare_reply_sink::Unanswered);
        });
    }

    fn live(control: &ConnectControl) -> (u32, Vec<String>) {
        let (generation, list) = control.endpoints();
        (
            generation,
            list.iter().map(|e| String::from(e.as_str())).collect(),
        )
    }

    /// The node hosts the write exactly as upstream gates it: refused under the
    /// default permit (and the live list untouched), applied once granted, and a
    /// later refused write leaves the applied list standing.
    #[test]
    fn a_config_write_reaches_the_control_through_the_nodes_subscriber() {
        static CONTROL: ConnectControl = ConnectControl::new(false);
        let mut observer = ApplicationLayerObserver::new();
        host_connect_writes(&mut observer, ZID, "peer", &CONTROL)
            .expect("a fresh observer takes the config subscriber");

        // Default permit: denied, nothing moves.
        deliver(&mut observer, put(KEY, br#"["tcp/10.0.0.9:7447"]"#));
        std::assert_eq!(CONTROL.last_outcome(), Some(ConnectWriteOutcome::Denied));
        std::assert_eq!(live(&CONTROL), (0, Vec::new()));

        // Granted: the list is replaced and the generation moves.
        CONTROL.set_write_permit(true);
        deliver(&mut observer, put(KEY, br#"["tcp/10.0.0.9:7447"]"#));
        std::assert_eq!(CONTROL.last_outcome(), Some(ConnectWriteOutcome::Replace));
        std::assert_eq!(live(&CONTROL), (1, vec![String::from("tcp/10.0.0.9:7447")]));

        // A malformed write is refused and the applied list stands.
        deliver(&mut observer, put(KEY, b"[7]"));
        std::assert!(matches!(
            CONTROL.last_outcome(),
            Some(ConnectWriteOutcome::Malformed(_))
        ));
        std::assert_eq!(live(&CONTROL), (1, vec![String::from("tcp/10.0.0.9:7447")]));

        // Another node's config space never reaches this subscriber.
        deliver(
            &mut observer,
            put("@/ffff/peer/config/connect/endpoints", b"[]"),
        );
        std::assert!(matches!(
            CONTROL.last_outcome(),
            Some(ConnectWriteOutcome::Malformed(_))
        ));
    }

    /// A write is a `Configure` the monitor decides before the value is read, asked
    /// by nobody shown over the admin space, and every decision is kept: refused
    /// while the write permission is off, permitted as a grant to anyone once it is
    /// on, and the permission grants no other verb. Red if `apply` read the
    /// permit itself instead of the monitor's decision, or skipped the record.
    #[test]
    fn a_config_write_is_decided_by_the_monitor_and_recorded() {
        use wz_session_core::lifecycle_monitor::{
            decide, Channel, Decision, Grounds, Refusal, Subject,
        };
        use wz_session_core::lifecycle_node::{Commander, Verb};

        static CONTROL: ConnectControl = ConnectControl::new(false);
        let body = br#"["tcp/10.0.0.9:7447"]"#;
        CONTROL.apply(ZID, "peer", KEY, ConfigWriteBody::Put(body));
        std::assert_eq!(CONTROL.last_outcome(), Some(ConnectWriteOutcome::Denied));
        CONTROL.set_write_permit(true);
        CONTROL.apply(ZID, "peer", KEY, ConfigWriteBody::Put(body));
        std::assert_eq!(CONTROL.last_outcome(), Some(ConnectWriteOutcome::Replace));

        let node = wz_session_core::credential_identity::zid_from_key_text(ZID);
        let mut rows = Vec::new();
        CONTROL.decisions().each(|_, row| {
            rows.push((row.subject, row.verb, row.peer, row.channel, row.decision));
        });
        std::assert_eq!(
            rows,
            [
                (
                    Subject::Unproven,
                    Verb::Configure,
                    node,
                    Channel::AdminWrite,
                    Decision::Deny(Refusal::Unproven),
                ),
                (
                    Subject::Unproven,
                    Verb::Configure,
                    node,
                    Channel::AdminWrite,
                    Decision::Permit(Grounds::GrantedToAnyone),
                ),
            ]
        );
        std::assert_eq!(CONTROL.decisions().made(), 2);

        // The write permission is a grant of the configuration alone.
        let open = Request {
            verb: Verb::Open,
            ..Request::configure(Asker::admin_write(KEY))
        };
        std::assert_eq!(
            decide(&WritePermission(true), true, &open),
            Decision::Deny(Refusal::Unproven)
        );
        std::assert_eq!(open.subject, Commander::Unproven);
    }

    /// R2846 — the verdict on the last write, as `status/connect`
    /// reports it: `null` before the first, each refusal by its own name, a
    /// malformed value with where it stopped and what it expected.
    #[cfg(feature = "adminspace-core")]
    #[test]
    fn the_last_write_is_reported_in_the_nodes_words() {
        use crate::admin_status::ConnectStatusSource;

        static CONTROL: ConnectControl = ConnectControl::new(false);
        let mut observer = ApplicationLayerObserver::new();
        host_connect_writes(&mut observer, ZID, "peer", &CONTROL)
            .expect("a fresh observer takes the config subscriber");
        let last = || {
            let mut out = String::new();
            CONTROL.write_last_write_json(&mut out);
            out
        };

        // Before any write there is no verdict to report.
        std::assert_eq!(last(), "null");
        // Writes off: the refusal names itself, and the permit reads false.
        deliver(&mut observer, put(KEY, br#"["tcp/10.0.0.9:7447"]"#));
        std::assert_eq!(last(), r#"{"seq":1,"verdict":"denied"}"#);
        std::assert!(!CONTROL.write_permit());
        // R2851 — the SAME refusal again reads differently: its seq
        // moved, so a host that read seq 1 before writing knows seq 2 is its.
        deliver(&mut observer, put(KEY, br#"["tcp/10.0.0.9:7447"]"#));
        std::assert_eq!(last(), r#"{"seq":2,"verdict":"denied"}"#);
        // A malformed value says where the parse stopped and what it wanted.
        CONTROL.set_write_permit(true);
        deliver(&mut observer, put(KEY, b"[7]"));
        std::assert_eq!(
            last(),
            r#"{"seq":3,"verdict":"malformed","offset":1,"expected":"an endpoint string or a locators object"}"#
        );
        deliver(&mut observer, put(KEY, br#"["tcp/10.0.0.9:7447"]"#));
        std::assert_eq!(last(), r#"{"seq":4,"verdict":"replace"}"#);
        // A write for ANOTHER node never reaches this subscriber, so it moves
        // nothing: seq counts what this node received.
        deliver(
            &mut observer,
            put("@/ffff/peer/config/connect/endpoints", b"[]"),
        );
        std::assert_eq!(last(), r#"{"seq":4,"verdict":"replace"}"#);
    }

    /// R2829 — what the admin GET's `config` leg reads back is the list the
    /// control holds, in upstream's key spelling, and it follows a write.
    #[cfg(feature = "adminspace-core")]
    #[test]
    fn the_config_leg_reads_back_the_written_list() {
        use crate::admin_status::ConfigView;

        static CONTROL: ConnectControl = ConnectControl::new(true);
        let mut observer = ApplicationLayerObserver::new();
        host_connect_writes(&mut observer, ZID, "peer", &CONTROL)
            .expect("a fresh observer takes the config subscriber");

        let read = || {
            let mut out = String::new();
            CONTROL.write_config_json(&mut out);
            out
        };
        std::assert_eq!(
            read(),
            r#"{"connect":{"endpoints":[]},"adminspace":{"permissions":{"write":true}}}"#
        );
        deliver(&mut observer, put(KEY, br#"["tcp/10.0.0.9:7447"]"#));
        std::assert_eq!(
            read(),
            r#"{"connect":{"endpoints":["tcp/10.0.0.9:7447"]},"adminspace":{"permissions":{"write":true}}}"#
        );

        // R2841 — groups read back in upstream's object form, empty ones too.
        deliver(
            &mut observer,
            put(
                KEY,
                br#"["tcp/a:1", { strategy: "allOf", locators: ["tcp/b:1", "tcp/b:2"] },
                    { strategy: "oneOf", locators: [] }]"#,
            ),
        );
        std::assert_eq!(
            read(),
            r#"{"connect":{"endpoints":["tcp/a:1",{"strategy":"allOf","locators":["tcp/b:1","tcp/b:2"]},{"strategy":"oneOf","locators":[]}]},"adminspace":{"permissions":{"write":true}}}"#
        );
    }
}
