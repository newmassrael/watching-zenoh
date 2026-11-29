// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `LivelinessRegistry` — application-layer registry tracking the
//! peer's outbound `DeclToken` / `UndeclToken` records, i.e. the
//! liveliness layer in zenoh's protocol stack
//! (`_z_liveliness_process_token_declare` /
//! `_z_liveliness_process_token_undeclare` upstream).

// R311gb (Track 2) — the no-alloc control plane stores observers in a
// `BoundedVec` and fires through the borrowed `DeclView` seam. (No `declared`
// table / `has_matching` here — liveliness is a pure observer fan-out.)
// R311y739 — `String` / `HashMap` were here for the wire-dispatch params alone,
// which now take `impl Into<MappingSpaces>`; nothing in this file's own code
// names either type any more. The suite below imports both for itself.

#[cfg(all(feature = "codec-declare", feature = "alloc"))]
use crate::transport_profile::owned::DeclareOwnedVariant;
#[cfg(all(
    feature = "codec-declare",
    feature = "storage-profile",
    feature = "rx-lent-control"
))]
use wz_codecs::declare::DeclareViewVariant as DeclareVariant;

use crate::bounded::{Profile, Storage};
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
use crate::decl_sink::BorrowedDecl;
#[cfg(feature = "alloc")]
use crate::decl_sink::{BoxedDeclSink, BoxedUndeclSink};
use crate::decl_sink::{DeclObserverPair, DeclSink, DeclView, UndeclSink};
#[cfg(all(feature = "codec-declare", feature = "alloc"))]
use crate::driver_loop::DriverLoopOutcome;
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
use crate::driver_loop::IterationEvent;
#[cfg(all(feature = "codec-declare", feature = "alloc"))]
use crate::network_message::NetworkMessage;
use crate::registry_error::RegisterError;
#[cfg(all(feature = "codec-declare", feature = "alloc"))]
use crate::wireexpr_resolve::resolve_wireexpr_in;
#[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
use crate::wireexpr_resolve::MappingSpaces;
#[cfg(all(
    feature = "codec-declare",
    feature = "storage-profile",
    feature = "rx-lent-control"
))]
use crate::wireexpr_resolve::{resolve_wireexpr_viewed, KeyexprBuf};

/// Application-layer registry tracking the peer's outbound
/// `DeclToken` / `UndeclToken` records — the liveliness layer in
/// zenoh's protocol stack (`_z_liveliness_process_token_declare` /
/// `_z_liveliness_process_token_undeclare` upstream).
///
/// Why a separate registry rather than reusing the subscriber or
/// queryable Remote* registries: liveliness signals are a distinct
/// application surface from pub/sub topology — a consumer that wires
/// "process X is alive" logic does not (and should not) also fire on
/// "process X just subscribed to Y". Keeping the registries split
/// matches zenoh-pico's structural separation and lets consumers
/// reason about each surface independently.
///
/// `P` is the storage of the observer lists: the build's [`Profile`], or
/// [`Lent`](crate::bounded::Lent) for the lists a session's arena lent at its open
/// ([`SlotObserverOf::lent`](crate::slot_observer::SlotObserverOf::lent)).
pub struct LivelinessRegistry<D: DeclSink, U: UndeclSink, P: Storage = Profile> {
    /// R311gb (Track 2) — shared 2-list observer machinery composed from
    /// [`crate::decl_sink::DeclObserverPair`] (SSOT across the three
    /// `DeclSink` registries). `D = BoxedDeclSink` / `U = BoxedUndeclSink`
    /// on AP, consumer-supplied closed `enum`s on MCU.
    observers: DeclObserverPair<D, U, P>,
    /// How many token declarations were NOT announced because their keyexpr is
    /// longer than the bounded buffer the slot profile's receive path resolves
    /// into ([`Self::oversize`]). Stays zero on every build that reads the owned
    /// message, whose keyexpr is a `String`.
    oversize: u32,
}

impl<D: DeclSink, U: UndeclSink, P: Storage> Default for LivelinessRegistry<D, U, P> {
    fn default() -> Self {
        Self {
            observers: DeclObserverPair::default(),
            oversize: 0,
        }
    }
}

/// The lines a region's description holds for one [`LivelinessRegistry`] of the region policy: its
/// watchers'.
pub const LIVELINESS_REGISTRY_LINES: usize = crate::decl_sink::DECL_OBSERVER_LINES;

// SAFETY: of the region policy, at all zero bytes: the watchers are a `DeclObserverPair` of the
// region policy (`ZeroEmpty`); the count of tokens not announced zero. Nothing drops a value, every list holding none.
unsafe impl<D: DeclSink, U: UndeclSink> crate::bounded::ZeroEmpty
    for LivelinessRegistry<D, U, crate::bounded::Region>
{
}

impl<D: DeclSink, U: UndeclSink, P: crate::bounded::LaidOut> LivelinessRegistry<D, U, P> {
    /// The description of a table at `at` and, in a region, its watchers'
    /// [`DeclObserverRows`](crate::decl_sink::DeclObserverRows) at `rows`: its pair's lines.
    pub const fn places(
        at: usize,
        rows: usize,
    ) -> crate::bounded::RegionLines<LIVELINESS_REGISTRY_LINES> {
        crate::bounded::RegionLines::EMPTY.with(
            &DeclObserverPair::<D, U, P>::places(
                at.wrapping_add(core::mem::offset_of!(Self, observers)),
                rows,
            ),
            0,
        )
    }
}

#[cfg(feature = "alloc")]
impl<D: DeclSink, U: UndeclSink> LivelinessRegistry<D, U, crate::bounded::OnUse> {
    /// A registry with no observer whose two observer lists hold at most `rows` rows each, taken
    /// at each list's first observer ([`DeclObserverPair::counted`]).
    pub fn counted(rows: usize) -> Self {
        Self {
            observers: DeclObserverPair::counted(rows),
            oversize: 0,
        }
    }
}

impl<D: DeclSink, U: UndeclSink> LivelinessRegistry<D, U, Profile> {
    /// New empty registry over explicit sink backings `D` / `U`. Both
    /// observer lists start empty; an empty registry processes inbound
    /// `Declare(Decl*Token)` records as no-ops.
    ///
    /// R311gb-3d — the generic constructor (no-`alloc` / MCU entry point,
    /// paired with the `*_sink` installers). AP callers use the inferring
    /// [`new`](LivelinessRegistry::new) shorthand.
    pub fn with_sink_backing() -> Self {
        Self {
            observers: DeclObserverPair::new(),
            oversize: 0,
        }
    }
}

impl<D: DeclSink, U: UndeclSink, P: Storage> LivelinessRegistry<D, U, P> {
    /// How many token declarations were refused for a keyexpr past the bounded
    /// buffer ([`crate::wireexpr_resolve::KeyexprBuf`]) and so not announced. Only
    /// the slot profile's receive path, which resolves into that buffer, can
    /// refuse; a refusal is counted, never a truncated keyexpr announced.
    pub fn oversize(&self) -> u32 {
        self.oversize
    }

    /// Hold each observer list to the `MAX_DECL_OBSERVERS` its creator resolved
    /// ([`DeclObserverPair::limit_to`]).
    pub fn limit_observers_to(&mut self, quota: crate::limits::MaxDeclObserversHeld) {
        self.observers.limit_to(quota);
    }

    /// R311gb-3d — install an explicit [`DeclSink`] observer (the
    /// seam-native entry point). The `alloc`-only
    /// [`on_token_declared`](LivelinessRegistry::on_token_declared)
    /// convenience wrapper funnels through here. R311lb — returns the
    /// registry-local observer id for
    /// [`remove_token_declared_sink`](Self::remove_token_declared_sink).
    pub fn on_token_declared_sink(&mut self, sink: D) -> Result<u64, RegisterError> {
        self.observers.install_decl(sink)
    }

    /// R311gb-3d — install an explicit [`UndeclSink`] observer. The
    /// `alloc`-only
    /// [`on_token_undeclared`](LivelinessRegistry::on_token_undeclared)
    /// convenience wrapper funnels through here. R311lb — returns the
    /// registry-local observer id for
    /// [`remove_token_undeclared_sink`](Self::remove_token_undeclared_sink).
    pub fn on_token_undeclared_sink(&mut self, sink: U) -> Result<u64, RegisterError> {
        self.observers.install_undecl(sink)
    }

    /// R311lb — remove the declaration observer keyed by `id` (the
    /// return of [`on_token_declared_sink`](Self::on_token_declared_sink)).
    /// Returns whether one was removed; double removal is a `false`
    /// no-op. The removal half of the Session-tier decl-listener
    /// surface (R311lc).
    pub fn remove_token_declared_sink(&mut self, id: u64) -> bool {
        self.observers.uninstall_decl(id)
    }

    /// R311lb — remove the undeclaration observer keyed by `id`. Same
    /// contract as
    /// [`remove_token_declared_sink`](Self::remove_token_declared_sink).
    pub fn remove_token_undeclared_sink(&mut self, id: u64) -> bool {
        self.observers.uninstall_undecl(id)
    }

    /// Number of installed `on_token_declared` callbacks.
    pub fn on_decl_len(&self) -> usize {
        self.observers.decl_len()
    }

    /// Number of installed `on_token_undeclared` callbacks.
    pub fn on_undecl_len(&self) -> usize {
        self.observers.undecl_len()
    }

    /// Route an inbound `Declare` envelope's inner body through the
    /// liveliness callbacks. Only `DeclToken` / `UndeclToken` arms
    /// route here; Subscriber, Queryable, Kexpr, and Final arms are
    /// handled by their own dedicated registries.
    /// R311gb (Track 2) — no-heap token-declaration fire: hand each
    /// installed `on_decl` observer the borrowed [`DeclView`]. The MCU
    /// no-heap fan-out SSOT; the wire path
    /// ([`dispatch_declare`](Self::dispatch_declare)) funnels through here.
    /// Returns the count fired.
    pub fn dispatch_declared_borrowed(&mut self, view: &dyn DeclView) -> usize {
        self.observers.fire_declared(view)
    }

    /// R311gb (Track 2) — no-heap token-undeclaration fire: hand each
    /// installed `on_undecl` observer the bare `id`. Returns the count
    /// fired.
    pub fn dispatch_undeclared(&mut self, id: u64) -> usize {
        self.observers.fire_undeclared(id)
    }

    /// R311gb (Track 2) — `all(codec-declare, alloc)`-gated wire dispatch;
    /// funnels through the no-heap fire SSOT.
    #[cfg(all(feature = "codec-declare", feature = "alloc"))]
    pub fn dispatch_declare<'a, PS: Storage, OS: Storage>(
        &mut self,
        body: &DeclareOwnedVariant,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
    ) {
        let peer_keyexpr_table = peer_keyexpr_table.into();
        match body {
            DeclareOwnedVariant::CodecZenohDeclToken(decl) => {
                let resolved = match resolve_wireexpr_in(&decl.keyexpr.body, peer_keyexpr_table) {
                    Some(s) => s,
                    None => return,
                };
                let view = BorrowedDecl {
                    id: decl.id,
                    keyexpr: &resolved,
                    held: None,
                };
                self.dispatch_declared_borrowed(&view);
            }
            DeclareOwnedVariant::CodecZenohUndeclToken(undecl) => {
                self.dispatch_undeclared(undecl.id);
            }
            // Other sub-variants do not reach this registry.
            _ => {}
        }
    }

    /// [`Self::dispatch_declare`] for a `Declare` the in-place receive path lends
    /// ([`IterationEvent::InPlace`]): the same two arms over the declaration as it
    /// is decoded where its frame lies, funnelled through the same no-heap fire
    /// SSOT. The keyexpr is resolved by [`resolve_wireexpr_viewed`] into a bounded
    /// buffer; one past it is counted ([`Self::oversize`]) and not announced.
    #[cfg(all(
        feature = "codec-declare",
        feature = "storage-profile",
        feature = "rx-lent-control"
    ))]
    pub fn dispatch_declare_view<'a, 'f, PS: Storage, OS: Storage>(
        &mut self,
        body: &DeclareVariant<'f>,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
    ) {
        let peer_keyexpr_table = peer_keyexpr_table.into();
        match body {
            DeclareVariant::CodecZenohDeclToken(decl) => {
                let mut composed = KeyexprBuf::new();
                let resolved = match resolve_wireexpr_viewed(
                    &decl.keyexpr.body,
                    peer_keyexpr_table,
                    &mut composed,
                ) {
                    Ok(Some(s)) => s,
                    Ok(None) => return,
                    Err(_) => {
                        self.oversize = self.oversize.saturating_add(1);
                        return;
                    }
                };
                let view = BorrowedDecl {
                    id: decl.id,
                    keyexpr: resolved,
                    held: None,
                };
                self.dispatch_declared_borrowed(&view);
            }
            DeclareVariant::CodecZenohUndeclToken(undecl) => {
                self.dispatch_undeclared(undecl.id);
            }
            // Other sub-variants do not reach this registry.
            _ => {}
        }
    }

    /// Drain a `Vec<NetworkMessage>` through [`Self::dispatch_declare`].
    #[cfg(all(feature = "codec-declare", feature = "alloc"))]
    pub fn dispatch_messages<'a, PS: Storage, OS: Storage>(
        &mut self,
        messages: &[NetworkMessage],
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
    ) {
        self.dispatch_messages_unclaimed(messages, peer_keyexpr_table, &|_| false);
    }

    /// [`Self::dispatch_messages`], skipping any `Declare` whose outer
    /// `interest_id` a caller CLAIMS.
    ///
    /// The claim is upstream's early return, expressed as a filter. zenoh
    /// answers a solicited `DeclareToken` into its pending liveliness query
    /// and `return`s before it ever reaches the token observers
    /// (`zenoh/src/api/session.rs:2609-2632`); wz's observer fans one message
    /// into every registry in sequence, so the registry has to be told which
    /// messages are not its business. `crate::declare::liveliness_get::
    /// LivelinessGetRegistry::has_pending` is the only production claimant.
    ///
    /// The two entry points share ONE body: `dispatch_messages` is this with a
    /// closure that claims nothing, so a build without `liveliness-get`
    /// cannot drift from a build with it.
    #[cfg(all(feature = "codec-declare", feature = "alloc"))]
    pub fn dispatch_messages_unclaimed<'a, PS: Storage, OS: Storage>(
        &mut self,
        messages: &[NetworkMessage],
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        claimed: &dyn Fn(u64) -> bool,
    ) {
        let peer_keyexpr_table = peer_keyexpr_table.into();
        for message in messages {
            if let NetworkMessage::Declare(decl) = message {
                if decl.interest_id.is_some_and(claimed) {
                    continue;
                }
                self.dispatch_declare(&decl.body, peer_keyexpr_table);
            }
        }
    }

    /// `IterationEvent` adapter; mirror of the other Remote* registries.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub fn dispatch_iteration_event<'a, PS: Storage, OS: Storage>(
        &mut self,
        event: IterationEvent<'_, '_>,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
    ) {
        self.dispatch_iteration_event_unclaimed(event, peer_keyexpr_table, &|_| false);
    }

    /// [`Self::dispatch_iteration_event`] with the claim filter of
    /// [`Self::dispatch_messages_unclaimed`].
    // Out of line, for the stack: the observer's fan (`SlotObserverOf::dispatch_event_among`)
    // calls each plane in turn, and each plane's temporaries stay in a frame of its own.
    #[inline(never)]
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub fn dispatch_iteration_event_unclaimed<'a, PS: Storage, OS: Storage>(
        &mut self,
        event: IterationEvent<'_, '_>,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        claimed: &dyn Fn(u64) -> bool,
    ) {
        let peer_keyexpr_table = peer_keyexpr_table.into();
        match event {
            #[cfg(feature = "alloc")]
            IterationEvent::Poll(DriverLoopOutcome::FramePayload { messages, .. }) => {
                if let Some(messages) = crate::driver_loop::owned_records(messages) {
                    self.dispatch_messages_unclaimed(messages, peer_keyexpr_table, claimed);
                }
            }
            #[cfg(feature = "rx-lent-control")]
            IterationEvent::InPlace(record) => {
                self.dispatch_record_unclaimed(&record, peer_keyexpr_table, claimed)
            }
            _ => {}
        }
    }

    /// One record lent where its frame lies: a Declare told to the listeners on a peer's tokens
    /// under the claim filter of [`Self::dispatch_messages_unclaimed`]; a record of any other kind
    /// is another plane's. What a dispatch that tells the record's kind hands a Declare to.
    // Out of line, for the stack, as `Self::dispatch_iteration_event_unclaimed` is.
    #[inline(never)]
    #[cfg(all(
        feature = "codec-declare",
        feature = "storage-profile",
        feature = "rx-lent-control"
    ))]
    pub fn dispatch_record_unclaimed<'a, PS: Storage, OS: Storage>(
        &mut self,
        record: &crate::driver_loop::InPlaceRecord<'_, '_>,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        claimed: &dyn Fn(u64) -> bool,
    ) {
        if let Some(declare) = record.declare() {
            if !declare.interest_id.is_some_and(claimed) {
                self.dispatch_declare_view(
                    &declare.body,
                    MappingSpaces::from_sender(peer_keyexpr_table.into(), record.sender()),
                );
            }
        }
    }
}

/// R311gb-3d — AP / `alloc`-profile convenience constructors (the
/// `BoxedDeclSink` / `BoxedUndeclSink` instantiation only). Mirror of the
/// subscriber / queryable blocks; the no-`alloc` profile installs
/// consumer-supplied sinks through the generic `*_sink` installers.
#[cfg(feature = "alloc")]
impl LivelinessRegistry<BoxedDeclSink, BoxedUndeclSink> {
    /// New empty AP registry backed by heap-boxed closures. Inferring
    /// shorthand for
    /// [`with_sink_backing`](LivelinessRegistry::with_sink_backing).
    pub fn new() -> Self {
        Self::with_sink_backing()
    }

    /// Install a closure fired on every inbound `Declare(DeclToken)` whose
    /// keyexpr resolves. The closure receives `&dyn DeclView` (the peer-
    /// declared `id` + resolved keyexpr) — the R311gb-3d seam contract
    /// replaces the prior `(&DeclTokenOwned, &str)`
    /// (`feedback_signature_stability` wire-data exemption). Heap-boxed
    /// via [`BoxedDeclSink`]. R311lb — returns the registry-local
    /// observer id (see [`Self::remove_token_declared_sink`]).
    ///
    /// Admission is a partial operation, so this returns what
    /// [`Self::on_token_declared_sink`] returns on every backing: a fixed
    /// list fills, and a growable one is held to the quota its creator
    /// stated ([`Self::limit_observers_to`]).
    pub fn on_token_declared(
        &mut self,
        callback: impl FnMut(&dyn crate::decl_sink::DeclView) + Send + 'static,
    ) -> Result<u64, RegisterError> {
        self.on_token_declared_sink(BoxedDeclSink::new(callback))
    }

    /// Install a closure fired on every inbound `Declare(UndeclToken)`.
    /// The closure receives the bare `id` (`u64`). Heap-boxed via
    /// [`BoxedUndeclSink`]. R311lb — returns the registry-local observer
    /// id (see [`Self::remove_token_undeclared_sink`]).
    ///
    /// It refuses as [`Self::on_token_declared`] does.
    pub fn on_token_undeclared(
        &mut self,
        callback: impl FnMut(u64) + Send + 'static,
    ) -> Result<u64, RegisterError> {
        self.on_token_undeclared_sink(BoxedUndeclSink::new(callback))
    }
}

// R311gb (Track 2) — test gate now explicit (was inherited from the
// module's `codec-declare` gate); exercises `dispatch_declare` (owned
// `DeclareOwnedVariant`), now `all(codec-declare, alloc)`-gated.
#[cfg(all(test, feature = "alloc", feature = "codec-declare"))]
mod tests {
    //! R311dm self-tests + R311ds wider behavioural tests for
    //! `LivelinessRegistry`.
    //!
    //! The R311dm thin tests exercise the callback-count surface
    //! without any fixture chain — pure no_std + alloc — so a
    //! `cargo test -p wz-session-core --features codec-declare`
    //! regression lands at the same seam where the production code
    //! lives. The R311ds tests (migrated from the wz-runtime-tokio
    //! `declare/liveliness.rs` shell, R311dr-wider-tests carry
    //! closure) add callback fan-out value capture + mixed-message
    //! dispatch via the shared fixture builders. Their
    //! `Arc<Mutex<…>>` capture cells use `std` under `#[cfg(test)]`
    //! per the wz-codecs sibling-crate convention; the production
    //! artifact stays strictly no_std.

    use super::*;
    use alloc::boxed::Box;
    use alloc::string::{String, ToString};
    use alloc::vec;
    use alloc::vec::Vec;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use crate::transport_profile::owned::DeclareOwnedVariant;
    use hashbrown::HashMap;
    use wz_session_core_test_support::*;

    use crate::lease::LeaseCheckOutcome;
    use crate::network_message::NetworkMessage;

    #[test]
    fn empty_registry_reports_zero_callback_counts() {
        let reg = LivelinessRegistry::new();
        assert_eq!(reg.on_decl_len(), 0);
        assert_eq!(reg.on_undecl_len(), 0);
    }

    #[test]
    fn on_token_declared_increments_declare_count() {
        let mut reg = LivelinessRegistry::new();
        reg.on_token_declared(|_d| {})
            .expect("no quota is stated on this table");
        reg.on_token_declared(|_d| {})
            .expect("no quota is stated on this table");
        assert_eq!(reg.on_decl_len(), 2);
        assert_eq!(reg.on_undecl_len(), 0);
    }

    /// R311y740 (N37) — the own-space WITNESS for the peer-DECLARE(Token)
    /// plane. Sibling of the declare-subscriber / declare-queryable pairs.
    ///
    /// THE DISCRIMINATOR is the collision: id 7 is in BOTH spaces under
    /// different literals, so a wrong-space read fires a confident wrong
    /// keyexpr rather than nothing.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    #[test]
    fn an_own_space_alias_resolves_in_our_space_on_the_liveliness_token_plane() {
        let mut reg = LivelinessRegistry::new();
        let captured: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let captured_for_cb = captured.clone();
        reg.on_token_declared(move |decl| {
            captured_for_cb
                .lock()
                .unwrap()
                .push(decl.keyexpr().to_string());
        })
        .expect("no quota is stated on this table");

        let mut peer = HashMap::new();
        peer.insert(7u64, "theirs/token".to_string());
        let mut own: HashMap<crate::wire_id::ExprId, String> = HashMap::new();
        own.insert(7, "ours/token".to_string());

        let body = DeclareOwnedVariant::CodecZenohDeclToken(decl_token_nonlocal(1, 7, None));
        reg.dispatch_declare(&body, MappingSpaces::with_own(&peer, &own));

        assert_eq!(
            *captured.lock().unwrap(),
            vec!["ours/token".to_string()],
            "an M=0 alias names OUR space; reading the peer's would have \
             resolved `theirs/token`",
        );
    }

    /// ANTI-VACUITY twin: with only the peer's space the same record refuses.
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    #[test]
    fn without_an_own_space_the_liveliness_token_plane_refuses_the_same_alias() {
        let mut reg = LivelinessRegistry::new();
        let fired = Arc::new(AtomicUsize::new(0));
        let fired_for_cb = fired.clone();
        reg.on_token_declared(move |_decl| {
            fired_for_cb.fetch_add(1, Ordering::SeqCst);
        })
        .expect("no quota is stated on this table");

        let mut peer = HashMap::new();
        peer.insert(7u64, "theirs/token".to_string());

        let body = DeclareOwnedVariant::CodecZenohDeclToken(decl_token_nonlocal(1, 7, None));
        reg.dispatch_declare(&body, &peer);

        assert_eq!(
            fired.load(Ordering::SeqCst),
            0,
            "with no own space an M=0 alias must refuse -- never fall back to \
             the peer's table",
        );
    }

    #[test]
    fn on_token_undeclared_increments_undeclare_count() {
        let mut reg = LivelinessRegistry::new();
        reg.on_token_undeclared(|_u| {})
            .expect("no quota is stated on this table");
        assert_eq!(reg.on_decl_len(), 0);
        assert_eq!(reg.on_undecl_len(), 1);
    }

    #[test]
    fn dispatch_iteration_event_lease_branch_is_noop() {
        // The Lease arm of IterationEvent does not produce a
        // FramePayload, so dispatch_iteration_event short-circuits
        // without touching the (empty) callback set.
        let mut reg = LivelinessRegistry::new();
        let event = IterationEvent::Lease(LeaseCheckOutcome::NoBaseline);
        reg.dispatch_iteration_event(event, &HashMap::new());
        assert_eq!(reg.on_decl_len(), 0);
        assert_eq!(reg.on_undecl_len(), 0);
    }

    // ── R311ds — wider behavioural tests (migrated from the
    // wz-runtime-tokio shell) ──

    #[test]
    fn liveliness_empty_registry_dispatch_is_noop() {
        let mut reg = LivelinessRegistry::new();
        let body = DeclareOwnedVariant::CodecZenohDeclToken(decl_token(7, 0, Some("liveliness/x")));
        reg.dispatch_declare(&body, &HashMap::new());
        assert_eq!(reg.on_decl_len(), 0);
        assert_eq!(reg.on_undecl_len(), 0);
    }

    #[test]
    fn liveliness_declare_callback_fires_on_literal_keyexpr() {
        let mut reg = LivelinessRegistry::new();
        let captured: Arc<Mutex<Vec<(u64, String)>>> = Arc::new(Mutex::new(Vec::new()));
        let captured_for_cb = captured.clone();
        reg.on_token_declared(move |decl| {
            captured_for_cb
                .lock()
                .unwrap()
                .push((decl.id(), decl.keyexpr().to_string()));
        })
        .expect("no quota is stated on this table");
        let body = DeclareOwnedVariant::CodecZenohDeclToken(decl_token(
            11,
            0,
            Some("liveliness/device42"),
        ));
        reg.dispatch_declare(&body, &HashMap::new());
        assert_eq!(
            *captured.lock().unwrap(),
            vec![(11, "liveliness/device42".to_string())]
        );
    }

    #[test]
    fn liveliness_undeclare_callback_fires() {
        let mut reg = LivelinessRegistry::new();
        let captured: Arc<Mutex<Vec<u64>>> = Arc::new(Mutex::new(Vec::new()));
        let captured_for_cb = captured.clone();
        reg.on_token_undeclared(move |id| {
            captured_for_cb.lock().unwrap().push(id);
        })
        .expect("no quota is stated on this table");
        let body = DeclareOwnedVariant::CodecZenohUndeclToken(undecl_token(11));
        reg.dispatch_declare(&body, &HashMap::new());
        assert_eq!(*captured.lock().unwrap(), vec![11]);
    }

    #[test]
    fn liveliness_callback_skipped_on_unresolvable_mapping_id() {
        let mut reg = LivelinessRegistry::new();
        let fired = Arc::new(AtomicUsize::new(0));
        let fired_for_cb = fired.clone();
        reg.on_token_declared(move |_d| {
            fired_for_cb.fetch_add(1, Ordering::SeqCst);
        })
        .expect("no quota is stated on this table");
        let body = DeclareOwnedVariant::CodecZenohDeclToken(decl_token(1, 55, None));
        reg.dispatch_declare(&body, &HashMap::new());
        assert_eq!(fired.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn liveliness_dispatch_messages_undecl_and_decl_route_independently() {
        // Mirror of the subscriber-side counterpart test: a stream
        // mixing DeclToken + UndeclToken envelopes fans into the two
        // callback paths in arrival order. Same liveliness signal as
        // the wire emits (peer's token came alive → went away).
        let mut reg = LivelinessRegistry::new();
        let decl_count = Arc::new(AtomicUsize::new(0));
        let undecl_count = Arc::new(AtomicUsize::new(0));
        let d = decl_count.clone();
        let u = undecl_count.clone();
        reg.on_token_declared(move |_d| {
            d.fetch_add(1, Ordering::SeqCst);
        })
        .expect("no quota is stated on this table");
        reg.on_token_undeclared(move |_u| {
            u.fetch_add(1, Ordering::SeqCst);
        })
        .expect("no quota is stated on this table");

        let messages = vec![
            NetworkMessage::Declare(Box::new(declare_envelope_decl_token(decl_token(
                1,
                0,
                Some("x"),
            )))),
            NetworkMessage::Declare(Box::new(declare_envelope_undecl_token(undecl_token(1)))),
            NetworkMessage::Declare(Box::new(declare_envelope_decl_token(decl_token(
                2,
                0,
                Some("y"),
            )))),
        ];
        reg.dispatch_messages(&messages, &HashMap::new());
        assert_eq!(decl_count.load(Ordering::SeqCst), 2);
        assert_eq!(undecl_count.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn liveliness_dispatch_messages_routes_only_token_arms() {
        let mut reg = LivelinessRegistry::new();
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_for_cb = counter.clone();
        reg.on_token_declared(move |_d| {
            counter_for_cb.fetch_add(1, Ordering::SeqCst);
        })
        .expect("no quota is stated on this table");

        // Subscriber + Queryable + Token mix — only Token arm routes.
        let messages =
            vec![
                NetworkMessage::Declare(Box::new(declare_envelope_decl_subscriber(
                    decl_subscriber(1, 0, Some("a")),
                ))),
                NetworkMessage::Declare(Box::new(declare_envelope_decl_queryable(decl_queryable(
                    2,
                    0,
                    Some("b"),
                )))),
                NetworkMessage::Declare(Box::new(declare_envelope_decl_token(decl_token(
                    3,
                    0,
                    Some("liveliness/c"),
                )))),
            ];
        reg.dispatch_messages(&messages, &HashMap::new());
        assert_eq!(
            counter.load(Ordering::SeqCst),
            1,
            "only DeclToken routes into LivelinessRegistry"
        );
    }
}
