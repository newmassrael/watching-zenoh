// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311gh — the switchboard: a zenoh-keyexpr -> SCXML-domain-event inbound
//! adapter (the Anti-Corruption Layer of the statechart-injection seam).
//!
//! ## Position (R311gh gc-2 structure ratify, ledger Round 311gh)
//!
//! The statechart [`Engine`](https://docs.rs/sce-rust-runtime) is the
//! behaviour SSOT (W3C SCXML), portable across the AP and MCU profiles.
//! It is driven by *named* external events through one inbound port,
//! [`EventInjector`] — a Dependency-Inversion seam over the SCE runtime's
//! `Engine::raise_external_by_name` (a `&str` name + `&str` data, W3C
//! SCXML 6.4.6). The switchboard is the inbound adapter that turns a
//! keyexpr-matched inbound sample into a port call: wz owns the zenoh
//! keyexpr demux — chunk wildcards (`*` / `**` / `$*`) and the peer
//! DECLARE alias table, already resolved into `SampleRef::keyexpr` by
//! the time a sample reaches here — then injects a *domain* event
//! (`"temp_update"`, not the keyexpr literal) so the SCXML core never
//! learns the vendor wire naming (Ports-and-Adapters / ACL boundary).
//!
//! ## Why this is its own adapter (not a [`crate::sink::SampleSink`])
//!
//! Statechart injection and application data callbacks are two distinct
//! inbound adapters that merely *share* the keyexpr matcher:
//!  - a data callback is self-contained — the closure IS the behaviour;
//!  - statechart injection has no behaviour of its own, only a target
//!    event name plus the port; it needs the Engine.
//!
//! Storing an Engine handle inside a [`crate::sink::SampleSink`] (to make
//! it fit the [`crate::pubsub::SubscriberRegistry`]) would either alias
//! the driver-owned Engine behind a lock or interpose a second event
//! queue in front of the engine's own external queue — both smells.
//! Instead the switchboard *threads* the port: `SwitchboardRegistry::dispatch`
//! takes `&mut dyn EventInjector`, so the session driver — which owns the
//! Engine — passes it in at dispatch time. This is the SAME control-flow
//! shape the MCU static switchboard (the gc-3 generated closed `match`)
//! uses, so AP and MCU share one ingress shape with no per-profile
//! divergence. The keyexpr matcher ([`crate::keyexpr_match`]) is reused,
//! so matching is never duplicated.
//!
//! ## Profiles (ARCHITECTURE.md §2.4 static-first, dynamic-opt-in)
//!  - **AP / dynamic** — `SwitchboardRegistry` is populated at runtime
//!    from the per-machine `wz-switchboard.yaml` sidecar; `dispatch`
//!    matches each inbound sample and injects the mapped event.
//!  - **MCU / static** — the gc-3 generator emits a closed `keyexpr ->
//!    event` `match` over the same [`EventInjector`] port (no registry,
//!    no heap), the event names validated at build time against the
//!    machine's `external_ingress_events` set (forge-ast.v1).
//!
//! Both the **signal** path (empty `_event.data`, [`EventInjector::inject`])
//! and the **value** path (typed `_event.data` decoded from the sample bytes,
//! [`EventInjector::inject_value`]) flow through the one [`EventInjector`]
//! port. The signal path is engine-agnostic (any `&mut Engine<P>` view via the
//! bridge `EngineInjector`); the value path needs the machine's codec ↔
//! `EventSchema` field map, so its concrete impl is *generated* per machine by
//! `wz-switchboard-codegen` (the same decode + `raise_<event>` logic the MCU
//! static `dispatch_switchboard` emits — one SSOT, two profiles).

/// Dependency-Inversion seam over the statechart engine's external-event
/// ingress. Mirrors the SCE-generated typed-inject seams; the concrete impls
/// wrapping a real engine live outside this crate (the generic signal-only
/// `EngineInjector` in `wz-statechart-bridge`, the per-machine value injector
/// emitted by `wz-switchboard-codegen`) so this crate stays free of an
/// `sce-rust-runtime` dependency. See the [module docs](self) for the
/// Anti-Corruption-Layer rationale.
///
/// One cohesive port, two shapes — *not* two ports. The statechart's external
/// ingress is a single responsibility, and the signal/value methods are two
/// shapes of it; a value injector necessarily also owns the one `&mut Engine`
/// borrow the signal path would need, so the borrow checker forbids splitting
/// them across two simultaneously-held objects. A signal-only injector takes
/// the defaulted [`inject_value`](EventInjector::inject_value) (no value
/// bindings → nothing to decode), so adding the value shape ripples no existing
/// impl.
///
/// Unconditional and `alloc`-free: the trait is the ingress contract both
/// the AP `SwitchboardRegistry` and the MCU generated `match` call, and
/// the no-heap profile must be able to name it.
pub trait EventInjector {
    /// Inject a named external SCXML event on the **signal** path: empty W3C
    /// `_event.data` (`raise_external_by_name`). An unknown name is the
    /// engine's concern to ignore (it graceful-ignores names not in the event
    /// enum); the switchboard's build-time `external_ingress_events`
    /// cross-check is what keeps an unknown name from ever reaching here.
    fn inject(&mut self, event_name: &str, event_data: &str);

    /// Inject a named external SCXML event on the **value** path: decode
    /// `payload` per the machine's build-time codec ↔ `EventSchema` binding for
    /// `event_name` and raise the typed `_event.data`
    /// (`raise_external_typed`, via the generated `<Machine>Inject` seam).
    /// Returns `true` iff an event was injected (the name has a value binding
    /// *and* the wire bytes decoded).
    ///
    /// Defaulted to `false`: a signal-only injector (e.g. the generic
    /// `EngineInjector`) carries no codec knowledge, so it has no value
    /// bindings to honour. Only the per-machine generated injector overrides
    /// this — keeping the codec/payload-union machinery encapsulated where the
    /// ACL puts it, never in this SCE-free port.
    fn inject_value(&mut self, _event_name: &str, _payload: &[u8]) -> bool {
        false
    }

    /// Inject a named external event for a **command** row: one whose arriving
    /// KEYEXPR is part of the request rather than only its address, so the port
    /// is handed the resolved keyexpr beside the name. Returns `true` iff the
    /// command was carried out.
    ///
    /// The third shape of the one port, for the reason the second one exists: a
    /// value row needs the payload, a command row needs the key. It is NOT a
    /// hole in the Anti-Corruption Layer. The boundary's rule is that the
    /// STATECHART never sees a keyexpr, and it still does not — an impl that
    /// reads the key here answers a question about the REQUEST (which session,
    /// and may it) and injects a domain event, exactly as the value shape reads
    /// bytes here and injects a typed one.
    ///
    /// ⛔ Defaulted to `false`, and the default is the SAFE direction rather
    /// than a convenience. A command row is how a DESTRUCTIVE verb arrives, so
    /// an injector that does not implement this shape must decline it rather
    /// than fall back to the name-only path — a fallback would make every
    /// command reachable by any caller that never asked whether it may run.
    fn inject_command(&mut self, _event_name: &str, _keyexpr: &str) -> bool {
        false
    }
}

// Reference transparency: a `&mut` to an injector is still an injector, so
// a caller holding the engine handle by mutable borrow can pass it through
// without re-wrapping. Mirrors the blanket impls on
// [`crate::response_sink::ResponseSink`].
impl<I: EventInjector + ?Sized> EventInjector for &mut I {
    fn inject(&mut self, event_name: &str, event_data: &str) {
        (**self).inject(event_name, event_data)
    }

    fn inject_value(&mut self, event_name: &str, payload: &[u8]) -> bool {
        (**self).inject_value(event_name, payload)
    }

    fn inject_command(&mut self, event_name: &str, keyexpr: &str) -> bool {
        (**self).inject_command(event_name, keyexpr)
    }
}

#[cfg(all(feature = "alloc", feature = "switchboard"))]
pub use alloc_impl::{SwitchboardEntry, SwitchboardRegistry, SwitchboardRowKind};

#[cfg(all(feature = "alloc", feature = "switchboard"))]
mod alloc_impl {
    use super::EventInjector;
    use crate::driver_loop::IterationEvent;
    // R2662 — the one-sided matcher is gone from this module: `dispatch` was
    // its last caller, so a literal read of an arriving key cannot return here
    // without the import being re-added on purpose.
    use crate::keyexpr_match::keyexpr_intersects;
    use crate::reliability::Reliability;
    use crate::sample_kind::SampleKind;
    use crate::sink::SampleRef;
    use crate::wireexpr_resolve::{resolve_wireexpr_in, MappingSpaces};
    use alloc::string::String;
    use alloc::vec::Vec;
    use wz_codecs::push::PushOwnedVariant;

    /// One `keyexpr-pattern -> domain-event` row of the AP dynamic
    /// switchboard. `event_name` is an owned `String` (not `&'static str`)
    /// because the AP table is populated from the runtime
    /// `wz-switchboard.yaml` sidecar; the [`EventInjector`] port takes
    /// `&str`, so the same dispatch serves the MCU `&'static` case.
    pub struct SwitchboardEntry {
        /// Canonicalized pattern text — same stored form as
        /// [`crate::pubsub::SubscriberRegistry`], so a wz subscriber and a
        /// switchboard entry on the same keyexpr agree byte-for-byte with
        /// the peer's `Declare(DeclKexpr)` wire form.
        pattern: String,
        /// The SCXML domain event injected when an inbound sample's
        /// resolved keyexpr matches `pattern`.
        event_name: String,
        /// Routing kind. The registry stores only the *kind* — the codec ↔
        /// event binding lives in the generated value injector (ACL boundary),
        /// never here, and so does whatever a command row's target means.
        kind: SwitchboardRowKind,
    }

    /// Which shape of [`EventInjector`] a row is dispatched through.
    ///
    /// An enum rather than a second `bool` beside `is_value`: two booleans
    /// admit a fourth state nobody means (`is_value && is_command`), and the
    /// three kinds are exclusive by construction here.
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub enum SwitchboardRowKind {
        /// Empty `_event.data` — [`EventInjector::inject`]. Always counted:
        /// the port cannot report a signal injection failing.
        Signal,
        /// Payload decoded into a typed `_event.data` —
        /// [`EventInjector::inject_value`]. Mirrors a `wz-switchboard.yaml`
        /// `Binding` carrying a `codec`. Counted only on a successful decode.
        Value,
        /// The arriving KEYEXPR travels with the name —
        /// [`EventInjector::inject_command`]. Counted only when the injector
        /// reports the command carried out, so a REFUSED command reads as
        /// nothing having happened, which is the only observable a port that
        /// answers nothing can offer.
        Command,
    }

    /// AP / dynamic switchboard table: `keyexpr-pattern -> domain-event`
    /// rows consulted on each inbound sample. Not a
    /// [`crate::sink::SampleSink`] — it threads the [`EventInjector`] port
    /// through [`dispatch`](SwitchboardRegistry::dispatch) rather than
    /// storing an engine handle (see the [module docs](super)). `!Sync` by
    /// construction; a cross-task caller wraps it in `Arc<Mutex<…>>`,
    /// mirroring [`crate::pubsub::SubscriberRegistry`].
    #[derive(Default)]
    pub struct SwitchboardRegistry {
        entries: Vec<SwitchboardEntry>,
    }

    impl SwitchboardRegistry {
        /// New empty switchboard.
        pub fn new() -> Self {
            Self::default()
        }

        /// Map a keyexpr pattern to a **signal** domain event (empty
        /// `_event.data`). Pattern syntax matches zenoh chunk wildcards (`*`
        /// single chunk, `**` zero-or-more chunks, `$*` intra-chunk substring);
        /// the pattern is canonicalized (so the stored text agrees with the
        /// wire form a peer emits) before being stored. A structurally invalid
        /// pattern is stored raw with a warning (`diag_warn!`), matching
        /// [`crate::pubsub::SubscriberTable::register_sink`] — the
        /// matcher still operates, the build-time cross-check is the
        /// authoritative guard.
        pub fn register(
            &mut self,
            keyexpr_pattern: impl Into<String>,
            event_name: impl Into<String>,
        ) {
            self.push_entry(keyexpr_pattern, event_name, SwitchboardRowKind::Signal);
        }

        /// Map a keyexpr pattern to a **value** domain event: a matched
        /// sample's payload is decoded into the typed `_event.data` via
        /// [`EventInjector::inject_value`]. Mirrors a `wz-switchboard.yaml`
        /// `Binding` carrying a `codec`. Same canonicalization and
        /// raw-fallback semantics as [`register`](Self::register); the
        /// codec ↔ event binding the decode needs lives in the generated
        /// value injector, not the registry.
        pub fn register_value(
            &mut self,
            keyexpr_pattern: impl Into<String>,
            event_name: impl Into<String>,
        ) {
            self.push_entry(keyexpr_pattern, event_name, SwitchboardRowKind::Value);
        }

        /// Map a keyexpr pattern to a **command** domain event: the resolved
        /// keyexpr of a matched sample travels to the port beside the name
        /// ([`EventInjector::inject_command`]), because a command's keyexpr
        /// carries WHICH object it acts on and not merely where it was sent.
        ///
        /// ⛔ This is the registration a DESTRUCTIVE verb needs, and the
        /// difference from [`register`](Self::register) is not decoration: a
        /// command row dispatched through the signal shape reaches an injector
        /// that was never told which object the request names, and an injector
        /// that cannot know that cannot refuse. The registry itself stays
        /// policy-free — it routes by kind and asks nothing — so who may run a
        /// command is the injector's question, asked with the key in hand.
        pub fn register_command(
            &mut self,
            keyexpr_pattern: impl Into<String>,
            event_name: impl Into<String>,
        ) {
            self.push_entry(keyexpr_pattern, event_name, SwitchboardRowKind::Command);
        }

        /// Shared row constructor: canonicalize (raw-fallback with a warn),
        /// push with the routing kind.
        fn push_entry(
            &mut self,
            keyexpr_pattern: impl Into<String>,
            event_name: impl Into<String>,
            kind: SwitchboardRowKind,
        ) {
            let raw = keyexpr_pattern.into();
            // R311gb — `canonize_keyexpr` returns a `BoundedString`; the row
            // owns its text as a `String` whichever arm is taken.
            let pattern = match crate::keyexpr_canon::canonize_keyexpr(&raw) {
                Ok(canon) => String::from(canon.as_str()),
                Err(err) => {
                    crate::diag_warn!(
                        "SwitchboardRegistry::register: keyexpr `{raw}` is not canonical \
                         ({err}); storing raw form. The matcher still operates but the \
                         stored chunks may drift from the canonical form a peer emits."
                    );
                    raw
                }
            };
            self.entries.push(SwitchboardEntry {
                pattern,
                event_name: event_name.into(),
                kind,
            });
        }

        /// R2714 — populate this registry from a parsed `wz-switchboard.yaml`.
        ///
        /// THE MAPPING FROM DECLARATION TO REGISTRATION LIVES HERE, and it is
        /// placed beside the hand-registration methods on purpose: the defect
        /// it repairs is hosts writing their own rows, so the cure has to sit
        /// where a host is already looking. MEASURED before it was written —
        /// `wz-switchboard-example` populated a registry with three literal
        /// `register*` calls under a comment reading "the SAME routing as
        /// wz-switchboard.yaml … in production the AP loader fills this by
        /// parsing the runtime sidecar", and there was no such loader in the
        /// tree. A comment is not a seam.
        ///
        /// The DESERIALIZE stays outside: the model pulls no format backend, so
        /// each consumer picks YAML or JSON at its own I/O boundary and hands
        /// the parsed value here. That split is the schema crate's own contract
        /// and is why this is `no_std`-clean.
        ///
        /// Rows are appended in document order — `bindings` first, then
        /// `lifecycle` — and `dispatch` fires every matching row in
        /// registration order, so the document's order is the dispatch order.
        /// The registry is not cleared: a host may apply several documents, and
        /// silently discarding rows it had already registered would be a
        /// surprise this method has no reason to spring.
        pub fn apply_spec(&mut self, spec: &wz_switchboard_schema::SwitchboardSpec) {
            for binding in &spec.bindings {
                // The document's kind discriminator, unchanged: a `codec` names
                // a decoder, its absence means an empty `_event.data`.
                match &binding.codec {
                    Some(_) => self.register_value(&*binding.keyexpr, &*binding.event),
                    None => self.register(&*binding.keyexpr, &*binding.event),
                }
            }
            for row in &spec.lifecycle {
                // ⛔ A lifecycle row is a COMMAND row, never a signal one. Its
                // verb acts on the peer its arriving keyexpr names, and the
                // signal shape carries no keyexpr — so registering one with
                // `register` would hand the injector a name it cannot
                // authorise, and R2713's fail-closed rule would (correctly)
                // refuse it forever. The document says which session may be
                // closed; this is the line that keeps that sentence true.
                self.register_command(&*row.keyexpr, &*row.event);
            }
        }

        /// Number of registered rows (diagnostic / test).
        pub fn len(&self) -> usize {
            self.entries.len()
        }

        /// Whether the switchboard has no rows.
        pub fn is_empty(&self) -> bool {
            self.entries.is_empty()
        }

        /// The rows' patterns, each once, in the order a row first named it: what a host that
        /// takes its samples from a session's subscribers declares one subscriber for, handing
        /// each subscriber's samples to [`dispatch_pattern`](Self::dispatch_pattern).
        pub fn patterns(&self) -> Vec<&str> {
            let mut patterns: Vec<&str> = Vec::new();
            for entry in &self.entries {
                if !patterns.contains(&entry.pattern.as_str()) {
                    patterns.push(&entry.pattern);
                }
            }
            patterns
        }

        /// Match `sample`'s resolved keyexpr against every row and inject
        /// the mapped domain event through `injector` for each match
        /// (registration order). Returns the number of events injected.
        ///
        /// The Engine is *not* stored: the caller (the session driver,
        /// which owns the Engine) threads `injector` in — the same shape
        /// the MCU generated `match` uses. A **signal** row injects an empty
        /// `_event.data` ([`EventInjector::inject`], always counted); a
        /// **value** row decodes `sample.payload()` into the typed
        /// `_event.data` ([`EventInjector::inject_value`]) and counts only on
        /// a successful decode — byte-for-byte the static
        /// `dispatch_switchboard`'s per-arm semantics, so the AP dynamic and
        /// MCU static paths agree (one guard semantics across profiles).
        pub fn dispatch(&self, sample: &SampleRef<'_>, injector: &mut dyn EventInjector) -> usize {
            self.dispatch_rows(None, sample, injector)
        }

        /// [`dispatch`](Self::dispatch) through the rows whose pattern is `pattern` alone, as
        /// one of [`patterns`](Self::patterns) names it. A sample whose key two patterns
        /// intersect reaches two subscribers, and each fires its own rows, so a row fires once
        /// for it, as it does through `dispatch`.
        pub fn dispatch_pattern(
            &self,
            pattern: &str,
            sample: &SampleRef<'_>,
            injector: &mut dyn EventInjector,
        ) -> usize {
            self.dispatch_rows(Some(pattern), sample, injector)
        }

        fn dispatch_rows(
            &self,
            pattern: Option<&str>,
            sample: &SampleRef<'_>,
            injector: &mut dyn EventInjector,
        ) -> usize {
            // R2662 (open-debt item 763) — INTERSECTION. A one-sided match that
            // reads the arriving key as a literal would never fire a row on
            // `demo/data` for a `demo/*` sample, even though such samples reach
            // this node (a real zenoh-pico `z_put` sends them, and the storage
            // plane applies them). The QUERY plane made this same move first —
            // `query.rs` @ `fn matches` — and its argument carries over
            // verbatim: for a CONCRETE arriving key intersection is the
            // one-sided match.
            let target = sample.keyexpr;
            let mut injected: usize = 0;
            for entry in &self.entries {
                if pattern.is_some_and(|pattern| pattern != entry.pattern)
                    || !keyexpr_intersects(&entry.pattern, target)
                {
                    continue;
                }
                match entry.kind {
                    SwitchboardRowKind::Value => {
                        // A decoder reads the value whole: a run of pieces is joined for it.
                        if injector.inject_value(&entry.event_name, &sample.payload.as_cow()) {
                            injected = injected.saturating_add(1);
                        }
                    }
                    // The resolved key, not the pattern: a command acts on the
                    // object the ARRIVING key names, and the row's pattern may
                    // be a wildcard that names many.
                    SwitchboardRowKind::Command => {
                        if injector.inject_command(&entry.event_name, sample.keyexpr) {
                            injected = injected.saturating_add(1);
                        }
                    }
                    SwitchboardRowKind::Signal => {
                        injector.inject(&entry.event_name, "");
                        injected = injected.saturating_add(1);
                    }
                }
            }
            injected
        }

        /// Fan an [`IterationEvent`] into the switchboard: for a Push the receive
        /// lends, resolve its keyexpr against `peer_table`
        /// (the shared `resolve_wireexpr` SSOT — the same resolver the
        /// data-callback / declare consumer registries use), then
        /// [`dispatch`](Self::dispatch) the resulting sample through
        /// `injector`. Returns the number of events injected.
        ///
        /// `peer_table` is the subscribers' single peer keyexpr table,
        /// passed in by the [`ApplicationLayerObserver`](crate::observer)
        /// fan-out so resolution is never duplicated. Only a lent Push
        /// drives injection; every other `IterationEvent`
        /// (Lease, non-Push records) is a no-op. This is the wire-inbound
        /// (ACL = wire -> domain) path; local self-publishes do not inject.
        pub fn dispatch_iteration_event<
            'a,
            PS: crate::bounded::Storage,
            OS: crate::bounded::Storage,
        >(
            &self,
            event: IterationEvent<'_, '_>,
            peer_table: impl Into<MappingSpaces<'a, PS, OS>>,
            injector: &mut dyn EventInjector,
        ) -> usize {
            let peer_table = peer_table.into();
            match event {
                // ARCHITECTURE section 9.2 — a Push the in-place receive path
                // lent. The switchboard is the AP's dynamic table and composes
                // its keyexpr on the heap anyway, so the lent Push is projected
                // into the owned form and takes the one body rule below: what
                // matters here is that the Put is not MISSED on that path.
                IterationEvent::InPlace(record) => {
                    let reliability = Reliability::from_reliable_bool(record.reliable());
                    // A lent Request or Response is not the switchboard's.
                    let Some(push) = record.push() else {
                        return 0;
                    };
                    match crate::wire::push_of_view(push) {
                        Ok(push) => self.dispatch_push(&push, reliability, peer_table, injector),
                        Err(_) => 0,
                    }
                }
                _ => 0,
            }
        }

        /// One received Push through the switchboard: its keyexpr resolved,
        /// its kind and payload projected, then [`Self::dispatch`].
        fn dispatch_push<PS: crate::bounded::Storage, OS: crate::bounded::Storage>(
            &self,
            push: &crate::wire::PushOwned,
            reliability: Reliability,
            peer_table: MappingSpaces<'_, PS, OS>,
            injector: &mut dyn EventInjector,
        ) -> usize {
            let Some(resolved) = resolve_wireexpr_in(&push.keyexpr.body, peer_table) else {
                return 0;
            };
            // kind + payload are extracted faithfully: a signal row reads
            // only the keyexpr, but a value row decodes the payload into a
            // typed `_event.data`, so the sample must already carry it.
            // Mirrors SubscriberRegistry::dispatch_push's body arm.
            let (kind, payload): (SampleKind, &[u8]) = match &push.body {
                // A sliced Put carries a shared-memory descriptor, not
                // bytes, and turning one into bytes needs the platform's
                // resolver, which this registry does not hold. Dropping it
                // is the same answer an ambiguous body gets below.
                PushOwnedVariant::CodecZenohMsgPut(put) => {
                    match crate::put_payload::inline_bytes(put) {
                        Some(bytes) => (SampleKind::Put, bytes),
                        None => return 0,
                    }
                }
                PushOwnedVariant::CodecZenohMsgDel(_) => (SampleKind::Del, &[]),
                // Unknown/Default body tag: neither a confirmed Put nor
                // Del — drop rather than inject on an ambiguous sample.
                _ => return 0,
            };
            let sample = SampleRef::new(resolved.as_str(), payload, kind, reliability);
            self.dispatch(&sample, injector)
        }
    }
}

#[cfg(all(test, feature = "alloc", feature = "switchboard"))]
mod tests {
    use super::*;
    use crate::reliability::Reliability;
    use crate::sample_kind::SampleKind;
    use crate::sink::SampleRef;

    use std::string::{String, ToString};
    use std::vec::Vec;

    // Records each injected (event_name, data) pair — the shape a real
    // engine bridge (wz-statechart-bridge::EngineInjector) replaces with
    // `Engine::raise_external_by_name`.
    #[derive(Default)]
    struct RecordingInjector {
        calls: Vec<(String, String)>,
    }

    impl EventInjector for RecordingInjector {
        fn inject(&mut self, event_name: &str, event_data: &str) {
            self.calls
                .push((event_name.to_string(), event_data.to_string()));
        }
    }

    // A value-capable injector standing in for the per-machine generated one:
    // `inject_value` records (event_name, payload) and reports success via
    // `decode_ok` (the generated impl returns false on a decode miss; here we
    // toggle it to exercise the registry's count-on-success-only semantics).
    // Signal `inject` falls through to the same `calls` log with a "" payload.
    struct ValueRecordingInjector {
        calls: Vec<(String, Vec<u8>)>,
        decode_ok: bool,
    }

    impl EventInjector for ValueRecordingInjector {
        fn inject(&mut self, event_name: &str, _event_data: &str) {
            self.calls.push((event_name.to_string(), Vec::new()));
        }

        fn inject_value(&mut self, event_name: &str, payload: &[u8]) -> bool {
            self.calls.push((event_name.to_string(), payload.to_vec()));
            self.decode_ok
        }
    }

    // R2714 — an injector that records WHICH SHAPE it was called through, which
    // is the only thing `apply_spec`'s mapping can get wrong. Counting
    // injections cannot see it: a lifecycle row mis-mapped to the signal shape
    // still fires and still counts, and only the shape says so.
    #[derive(Default)]
    struct ShapeRecordingInjector {
        signal: Vec<String>,
        command: Vec<(String, String)>,
    }

    impl EventInjector for ShapeRecordingInjector {
        fn inject(&mut self, event_name: &str, _event_data: &str) {
            self.signal.push(event_name.to_string());
        }

        fn inject_command(&mut self, event_name: &str, keyexpr: &str) -> bool {
            self.command
                .push((event_name.to_string(), keyexpr.to_string()));
            true
        }
    }

    fn sample(keyexpr: &str) -> SampleRef<'_> {
        SampleRef::new(keyexpr, b"22.0", SampleKind::Put, Reliability::Reliable)
    }

    /// Each pattern once, in the order a row first named it, in its canonical form. Turned red
    /// by a list that repeats a pattern two rows share (two subscribers, each firing both rows)
    /// or that hands the text as it was registered.
    #[test]
    fn patterns_name_each_rows_pattern_once_in_registration_order() {
        let mut board = SwitchboardRegistry::new();
        board.register_value("demo/a", "a_value");
        board.register("demo/**/**", "any");
        board.register("demo/a", "a_signal");
        assert_eq!(board.patterns(), ["demo/a", "demo/**"]);
        assert!(SwitchboardRegistry::new().patterns().is_empty());
    }

    /// A pattern's rows fire and no other's, though the sample's key intersects them all; the
    /// two patterns' dispatches together fire what one `dispatch` fires. Turned red by a
    /// `dispatch_pattern` that ignores its pattern (each subscriber would fire every row) or
    /// that stops matching the sample's key against the row.
    #[test]
    fn a_patterns_dispatch_fires_its_own_rows_alone() {
        let mut board = SwitchboardRegistry::new();
        board.register_value("demo/a", "a_value");
        board.register("demo/*", "any");
        board.register("demo/a", "a_signal");
        let fired_by = |pattern: Option<&str>, key: &str| {
            let mut inj = ValueRecordingInjector {
                calls: Vec::new(),
                decode_ok: true,
            };
            let fired = match pattern {
                Some(pattern) => board.dispatch_pattern(pattern, &sample(key), &mut inj),
                None => board.dispatch(&sample(key), &mut inj),
            };
            let names: Vec<String> = inj.calls.into_iter().map(|(name, _)| name).collect();
            (fired, names)
        };
        assert_eq!(
            fired_by(Some("demo/a"), "demo/a"),
            (
                2,
                alloc::vec!["a_value".to_string(), "a_signal".to_string()]
            )
        );
        assert_eq!(
            fired_by(Some("demo/*"), "demo/a"),
            (1, alloc::vec!["any".to_string()])
        );
        assert_eq!(fired_by(None, "demo/a").0, 3);
        // The row's pattern still has to meet the sample's key.
        assert_eq!(fired_by(Some("demo/a"), "demo/b"), (0, Vec::new()));
        assert_eq!(fired_by(Some("demo/x"), "demo/a"), (0, Vec::new()));
    }

    #[test]
    fn matched_sample_injects_mapped_event_with_empty_data() {
        let mut board = SwitchboardRegistry::new();
        board.register("home/livingroom/temp", "temp_update");
        let mut inj = RecordingInjector::default();

        let fired = board.dispatch(&sample("home/livingroom/temp"), &mut inj);

        assert_eq!(fired, 1);
        assert_eq!(inj.calls.len(), 1);
        // ACL: the statechart sees the domain event, never the keyexpr
        // literal or the payload (signal path; value path is gc-3).
        assert_eq!(inj.calls[0].0, "temp_update");
        assert_eq!(inj.calls[0].1, "");
    }

    #[test]
    fn non_matching_keyexpr_injects_nothing() {
        let mut board = SwitchboardRegistry::new();
        board.register("home/livingroom/temp", "temp_update");
        let mut inj = RecordingInjector::default();

        let fired = board.dispatch(&sample("home/kitchen/humidity"), &mut inj);

        assert_eq!(fired, 0);
        assert!(inj.calls.is_empty());
    }

    #[test]
    fn wildcard_pattern_matches() {
        let mut board = SwitchboardRegistry::new();
        board.register("home/**/temp", "temp_update");
        let mut inj = RecordingInjector::default();

        assert_eq!(board.dispatch(&sample("home/livingroom/temp"), &mut inj), 1);
        assert_eq!(board.dispatch(&sample("home/a/b/c/temp"), &mut inj), 1);
        assert_eq!(board.dispatch(&sample("away/livingroom/temp"), &mut inj), 0);
        assert_eq!(inj.calls.len(), 2);
        assert!(inj
            .calls
            .iter()
            .all(|(n, d)| n == "temp_update" && d.is_empty()));
    }

    /// R2662 (open-debt item 763) — A WILDCARD-ADDRESSED SAMPLE FIRES A
    /// CONCRETE ROW, which is the mirror of `wildcard_pattern_matches` above.
    ///
    /// ⛔ THE PAIR IS THE EVIDENCE. That test puts the wildcard on the ROW
    /// (`home/**/temp`) and a concrete sample against it, and it has always
    /// passed — because the wildcard sat on the side a one-sided matcher treats
    /// as a pattern. Swap the sides and the old predicate answered NO: it
    /// compared the row `home/livingroom/temp` against the character sequence
    /// `home/*/temp`. A suite can therefore look like it "covers wildcards"
    /// while never testing the direction the wire actually uses, which is how
    /// this survived on every delivery plane at once.
    ///
    /// Such samples do arrive: `wz_storage_wildcard_update_pico_interop` fires
    /// `demo/**` from a real zenoh-pico `z_put` and the storage plane applies
    /// it, so the key crosses the node and only local delivery dropped it.
    #[test]
    fn a_wildcard_addressed_sample_fires_a_concrete_row() {
        let mut board = SwitchboardRegistry::new();
        board.register("home/livingroom/temp", "temp_update");
        let mut inj = RecordingInjector::default();

        assert_eq!(
            board.dispatch(&sample("home/*/temp"), &mut inj),
            1,
            "`home/*/temp` intersects the row `home/livingroom/temp`, so it must \
             inject; 0 here is the one-sided match this round replaced"
        );
        // ANTI-VACUITY — a wildcard that does not cover the row stays out.
        assert_eq!(
            board.dispatch(&sample("away/*/temp"), &mut inj),
            0,
            "intersection must not mean 'fires for any wildcard'"
        );
        assert_eq!(inj.calls.len(), 1);
        assert_eq!(inj.calls[0].0, "temp_update");
    }

    #[test]
    fn every_matching_row_fires_in_registration_order() {
        let mut board = SwitchboardRegistry::new();
        board.register("home/*/temp", "zone_temp");
        board.register("home/livingroom/temp", "living_temp");
        let mut inj = RecordingInjector::default();

        let fired = board.dispatch(&sample("home/livingroom/temp"), &mut inj);

        assert_eq!(fired, 2);
        assert_eq!(inj.calls[0].0, "zone_temp");
        assert_eq!(inj.calls[1].0, "living_temp");
    }

    // The `&mut I` blanket impl lets a borrowed injector thread through the
    // dispatch without re-wrapping (engine-handle-by-borrow ergonomics —
    // the wz-statechart-bridge EngineInjector is passed exactly this way).
    #[test]
    fn borrowed_injector_satisfies_the_port() {
        let mut board = SwitchboardRegistry::new();
        board.register("x", "evt");
        let mut inj = RecordingInjector::default();
        {
            let mut borrowed = &mut inj;
            board.dispatch(&sample("x"), &mut borrowed);
        }
        assert_eq!(inj.calls.len(), 1);
        assert_eq!(inj.calls[0].0, "evt");
    }

    #[test]
    fn value_row_routes_payload_to_inject_value() {
        let mut board = SwitchboardRegistry::new();
        board.register_value("home/livingroom/temp", "temp_update");
        let mut inj = ValueRecordingInjector {
            calls: Vec::new(),
            decode_ok: true,
        };

        let fired = board.dispatch(&sample("home/livingroom/temp"), &mut inj);

        assert_eq!(fired, 1);
        assert_eq!(inj.calls.len(), 1);
        // Value path: the typed decoder receives the raw sample bytes, not "".
        assert_eq!(inj.calls[0].0, "temp_update");
        assert_eq!(inj.calls[0].1, b"22.0".to_vec());
    }

    #[test]
    fn value_row_decode_miss_is_not_counted() {
        let mut board = SwitchboardRegistry::new();
        board.register_value("home/livingroom/temp", "temp_update");
        // The generated injector returns false when the wire bytes do not
        // decode; the registry must not count such a row (mirrors the static
        // arm's `if let Ok(decoded)` guard).
        let mut inj = ValueRecordingInjector {
            calls: Vec::new(),
            decode_ok: false,
        };

        let fired = board.dispatch(&sample("home/livingroom/temp"), &mut inj);

        assert_eq!(fired, 0, "a decode miss injects nothing");
        assert_eq!(inj.calls.len(), 1, "but inject_value was still attempted");
    }

    #[test]
    fn mixed_signal_and_value_rows_route_to_the_right_seam() {
        let mut board = SwitchboardRegistry::new();
        board.register_value("home/*/temp", "temp_update");
        board.register("home/*/reset", "reset");
        let mut inj = ValueRecordingInjector {
            calls: Vec::new(),
            decode_ok: true,
        };

        // A temp sample fires the value row only.
        assert_eq!(board.dispatch(&sample("home/livingroom/temp"), &mut inj), 1);
        // A reset sample fires the signal row only (empty payload recorded).
        assert_eq!(
            board.dispatch(&sample("home/livingroom/reset"), &mut inj),
            1
        );

        assert_eq!(inj.calls.len(), 2);
        assert_eq!(inj.calls[0], ("temp_update".to_string(), b"22.0".to_vec()));
        assert_eq!(inj.calls[1], ("reset".to_string(), Vec::new()));
    }

    // A signal-only injector inherits the defaulted `inject_value` (false), so
    // a value row dispatched at it injects nothing — the no-codec-knowledge
    // contract the default encodes.
    #[test]
    fn signal_only_injector_default_inject_value_is_inert() {
        let mut board = SwitchboardRegistry::new();
        board.register_value("home/livingroom/temp", "temp_update");
        let mut inj = RecordingInjector::default();

        let fired = board.dispatch(&sample("home/livingroom/temp"), &mut inj);

        assert_eq!(fired, 0);
        assert!(inj.calls.is_empty(), "default inject_value records nothing");
    }

    // Build a wire-inbound Put Push carrying a literal keyexpr (id=0 ⇒
    // resolve_wireexpr returns the suffix verbatim, no table lookup).
    #[cfg(all(
        feature = "codec-frame",
        feature = "session-unicast",
        feature = "codec-push",
        feature = "rx-push"
    ))]
    fn put_push(keyexpr: &str, payload: &[u8]) -> crate::wire::PushOwned {
        use wz_codecs::lent::{Push, Wireexpr, WireexprLocal, WireexprVariant};
        use wz_codecs::push::PushOwnedVariant;
        let mut push = Push {
            keyexpr: Wireexpr {
                body: WireexprVariant::WireexprLocal(WireexprLocal {
                    id: 0,
                    suffix_len: Some(keyexpr.len() as u64).into(),
                    suffix: Some(sce_forge_runtime::codec::Text::try_from(keyexpr).unwrap()).into(),
                }),
            },
            ..Push::default()
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap();
        if let PushOwnedVariant::CodecZenohMsgPut(ref mut put) = push.body {
            *put = crate::put_payload::inline(payload).unwrap();
        }
        push
    }

    /// What the switchboard injects of `push` arriving in a frame, lent as the receive lends it.
    #[cfg(all(
        feature = "codec-frame",
        feature = "session-unicast",
        feature = "codec-push",
        feature = "rx-push"
    ))]
    fn injected_by<'a, PS: crate::bounded::Storage + 'a, OS: crate::bounded::Storage + 'a>(
        board: &SwitchboardRegistry,
        push: crate::wire::PushOwned,
        spaces: impl Into<crate::wireexpr_resolve::MappingSpaces<'a, PS, OS>>,
        inj: &mut RecordingInjector,
    ) -> usize {
        let spaces = spaces.into();
        let wire = push.try_as_borrowed().expect("a view").encode_to_vec();
        let mut fired = 0usize;
        crate::driver_loop::lend_batch(
            crate::ext_admit::ChainRules::BUILD,
            &wire,
            true,
            0,
            crate::qos::Priority::DEFAULT,
            &mut |event: crate::driver_loop::IterationEvent<'_, '_>| {
                fired += board.dispatch_iteration_event(event, spaces, &mut *inj);
            },
        )
        .expect("the frame walks");
        fired
    }

    #[cfg(all(
        feature = "codec-frame",
        feature = "session-unicast",
        feature = "codec-push",
        feature = "rx-push"
    ))]
    #[test]
    fn wire_inbound_push_injects_mapped_event() {
        use hashbrown::HashMap;

        let mut board = SwitchboardRegistry::new();
        board.register("home/livingroom/temp", "temp_update");
        let mut inj = RecordingInjector::default();
        let table: HashMap<u64, String> = HashMap::new();

        let fired = injected_by(
            &board,
            put_push("home/livingroom/temp", b"22.0"),
            &table,
            &mut inj,
        );

        assert_eq!(fired, 1);
        assert_eq!(inj.calls.len(), 1);
        assert_eq!(inj.calls[0].0, "temp_update");
        // signal path: empty `_event.data` regardless of the Put payload.
        assert_eq!(inj.calls[0].1, "");
    }

    /// R311y740 (N37) — the `M=0` (`Mapping::Receiver`) twin of [`put_push`]:
    /// the mapping id names OUR space, not the peer's.
    #[cfg(all(
        feature = "codec-frame",
        feature = "session-unicast",
        feature = "codec-push",
        feature = "rx-push"
    ))]
    fn put_push_own_alias(
        mapping_id: crate::wire_id::ExprId,
        payload: &[u8],
    ) -> crate::wire::PushOwned {
        use wz_codecs::lent::{Push, Wireexpr, WireexprNonlocal, WireexprVariant};
        use wz_codecs::push::PushOwnedVariant;
        let mut push = Push {
            keyexpr: Wireexpr {
                body: WireexprVariant::WireexprNonlocal(WireexprNonlocal {
                    id: mapping_id,
                    suffix_len: Default::default(),
                    suffix: Default::default(),
                }),
            },
            ..Push::default()
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap();
        if let PushOwnedVariant::CodecZenohMsgPut(ref mut put) = push.body {
            *put = crate::put_payload::inline(payload).unwrap();
        }
        push
    }

    /// R311y740 (N37) — the own-space WITNESS for the SWITCHBOARD plane. This
    /// plane is fanned by a separate observer method
    /// (`dispatch_switchboard`, kept apart from `dispatch_event` because it
    /// threads the engine ingress port), so it needs its own measurement.
    ///
    /// THE DISCRIMINATOR is the collision plus two disjoint rows: id 7
    /// resolves `ours/temp` in our space and `theirs/temp` in the peer's, and
    /// a row is registered for each. A wrong-space read injects the OTHER
    /// domain event — the statechart takes a transition it was never asked
    /// for, which is the ACL boundary this registry exists to police.
    #[cfg(all(
        feature = "codec-frame",
        feature = "session-unicast",
        feature = "codec-push",
        feature = "rx-push"
    ))]
    #[test]
    fn an_own_space_alias_resolves_in_our_space_on_the_switchboard_plane() {
        use crate::wireexpr_resolve::MappingSpaces;
        use hashbrown::HashMap;

        let mut board = SwitchboardRegistry::new();
        board.register("ours/temp", "ours_update");
        board.register("theirs/temp", "theirs_update");
        let mut inj = RecordingInjector::default();

        let mut peer: HashMap<u64, String> = HashMap::new();
        peer.insert(7, "theirs/temp".to_string());
        let mut own: HashMap<crate::wire_id::ExprId, String> = HashMap::new();
        own.insert(7, "ours/temp".to_string());

        let fired = injected_by(
            &board,
            put_push_own_alias(7, b"22.0"),
            MappingSpaces::with_own(&peer, &own),
            &mut inj,
        );

        assert_eq!(fired, 1);
        assert_eq!(
            inj.calls[0].0, "ours_update",
            "an M=0 alias names OUR space; reading the peer's would have \
             injected `theirs_update` into the statechart",
        );
    }

    /// ANTI-VACUITY twin: with only the peer's space the same Push resolves
    /// nothing and NO event is injected.
    #[cfg(all(
        feature = "codec-frame",
        feature = "session-unicast",
        feature = "codec-push",
        feature = "rx-push"
    ))]
    #[test]
    fn without_an_own_space_the_switchboard_plane_refuses_the_same_alias() {
        use hashbrown::HashMap;

        let mut board = SwitchboardRegistry::new();
        board.register("ours/temp", "ours_update");
        board.register("theirs/temp", "theirs_update");
        let mut inj = RecordingInjector::default();

        let mut peer: HashMap<u64, String> = HashMap::new();
        peer.insert(7, "theirs/temp".to_string());

        let fired = injected_by(&board, put_push_own_alias(7, b"22.0"), &peer, &mut inj);

        assert_eq!(
            fired, 0,
            "with no own space an M=0 alias must refuse -- never fall back to \
             the peer's table",
        );
        assert!(inj.calls.is_empty());
    }

    #[cfg(all(
        feature = "codec-frame",
        feature = "session-unicast",
        feature = "codec-push",
        feature = "rx-push"
    ))]
    #[test]
    fn wire_inbound_push_non_matching_injects_nothing() {
        use hashbrown::HashMap;

        let mut board = SwitchboardRegistry::new();
        board.register("home/livingroom/temp", "temp_update");
        let mut inj = RecordingInjector::default();
        let table: HashMap<u64, String> = HashMap::new();

        let fired = injected_by(
            &board,
            put_push("home/kitchen/humidity", b"55"),
            &table,
            &mut inj,
        );

        assert_eq!(fired, 0);
        assert!(inj.calls.is_empty());
    }

    // R2714 — the document's rows reach the registry AS THE KIND THE DOCUMENT
    // SAYS. The assertion is the SHAPE each row dispatched through, not the
    // count: a `lifecycle` row mis-mapped to `register` still matches and still
    // counts, and only the shape tells the two apart.
    #[test]
    fn apply_spec_maps_each_section_to_its_row_kind() {
        use wz_switchboard_schema::{Binding, LifecycleBinding, SwitchboardSpec};

        let spec = SwitchboardSpec {
            machine: "sensor_monitor".into(),
            bindings: alloc::vec![
                Binding {
                    keyexpr: "home/*/reset".into(),
                    event: "reset".into(),
                    codec: None,
                },
                Binding {
                    keyexpr: "home/*/temp".into(),
                    event: "temp_update".into(),
                    codec: Some("temp_payload".into()),
                },
            ],
            lifecycle: alloc::vec![LifecycleBinding {
                keyexpr: "@/wz/session/close/*".into(),
                event: "session.close".into(),
            }],
            session: None,
        };

        let mut board = SwitchboardRegistry::new();
        board.apply_spec(&spec);
        assert_eq!(board.len(), 3, "every row in the document is registered");

        let mut inj = ShapeRecordingInjector::default();
        board.dispatch(&sample("@/wz/session/close/peer-a"), &mut inj);

        // THE CLAIM: the lifecycle row went through the COMMAND shape, carrying
        // the arriving key -- the only shape whose injector can authorise it.
        assert_eq!(
            inj.command,
            alloc::vec![(
                "session.close".to_string(),
                "@/wz/session/close/peer-a".to_string()
            )]
        );
        // ANTI-VACUITY in the other direction: nothing reached the signal shape,
        // so the assertion above is not passing because both were called.
        assert!(
            inj.signal.is_empty(),
            "a lifecycle row must not arrive on the signal path"
        );

        // And the ordinary sections still route by `codec` presence: the signal
        // row fires through `inject`, the value row through `inject_value`.
        let mut ordinary = ValueRecordingInjector {
            calls: Vec::new(),
            decode_ok: true,
        };
        board.dispatch(&sample("home/livingroom/temp"), &mut ordinary);
        assert_eq!(ordinary.calls.len(), 1);
        assert_eq!(ordinary.calls[0].0, "temp_update");
    }

    // A document written before the `lifecycle` section existed still parses,
    // and applying it registers no command row. The default is what keeps every
    // sidecar in the tree valid, so it is asserted rather than assumed.
    #[test]
    fn apply_spec_on_a_document_with_no_lifecycle_section_registers_no_command() {
        use wz_switchboard_schema::{Binding, SwitchboardSpec};

        let spec = SwitchboardSpec {
            machine: "thermostat".into(),
            bindings: alloc::vec![Binding {
                keyexpr: "home/*/reset".into(),
                event: "reset".into(),
                codec: None,
            }],
            lifecycle: Vec::new(),
            session: None,
        };

        let mut board = SwitchboardRegistry::new();
        board.apply_spec(&spec);
        assert_eq!(board.len(), 1);

        let mut inj = ShapeRecordingInjector::default();
        board.dispatch(&sample("home/livingroom/reset"), &mut inj);
        assert_eq!(inj.signal, alloc::vec!["reset".to_string()]);
        assert!(inj.command.is_empty());
    }
}
