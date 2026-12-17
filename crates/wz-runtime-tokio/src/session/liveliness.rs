// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Liveliness handle cluster split out of `session/mod.rs` (pure
//! refactor): [`LivelinessOptions`], the RAII [`LivelinessToken`]
//! handle, [`LivelinessAliasError`], [`LivelinessSubscriberOptions`],
//! the RAII [`LivelinessSubscriber`] handle, and
//! [`LivelinessSubscriberAliasError`]. The parent module re-exports
//! these via `pub use liveliness::*;` so the public paths
//! `wz_runtime_tokio::session::LivelinessToken` etc. are unchanged.

use super::*;

/// R248 — options bundle for [`Session::declare_token`] /
/// [`Session::declare_token_aliased`]. Mirrors zenoh-pico's
/// `z_liveliness_token_options_t` which carries only a single
/// `uint8_t __dummy` placeholder field today
/// (`vendor/zenoh-pico/include/zenoh-pico/api/liveliness.h:44-46`)
/// — the struct exists in the C ABI as a forward-compatible
/// placeholder for future per-token options that the upstream Zenoh
/// protocol has not yet defined.
///
/// `#[non_exhaustive]` with private fields, so per-token options are added
/// without breaking external callers. Construct via [`Self::default`] /
/// [`Self::new`]. The one option it carries is not a C option at all but a
/// choice between the two reference libraries' retractions; see
/// [`Self::with_retraction_naming_the_key`].
///
/// R311o — type-ungated per `feedback_signature_stability` MEMORY
/// anchor. Always defined regardless of the `liveliness-token`
/// feature so consumer-side declare_token call-sites can compile
/// unconditionally; the wire-emit path is gated inside
/// [`Session::declare_token`] which returns
/// `Err(LivelinessAliasError::FeatureDisabled)` when off.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct LivelinessOptions {
    /// Whether the retraction names the key the token was declared on.
    retraction_names_the_key: bool,
    /// The links the entity is limited to: see [`Self::with_links`].
    links: wz_session_core::link_restriction::RowLinks,
}

impl LivelinessOptions {
    /// Default options — no key handed to the retraction.
    pub fn new() -> Self {
        Self::default()
    }

    /// Limit the token to the links `links` admits: a session that several faces open over one
    /// shared half lets it reach, and be told to, a peer only through a face whose link it names
    /// ([`crate::session::Session::set_face_link`]). Every link by default.
    pub fn with_links(mut self, links: wz_session_core::link_restriction::RowLinks) -> Self {
        self.links = links;
        self
    }

    /// The links the token is limited to ([`Self::with_links`]).
    pub fn links(&self) -> wz_session_core::link_restriction::RowLinks {
        self.links
    }

    /// Hand the token's `UndeclareToken` the key it was declared on, in the
    /// wire form it was declared with, to name beside its id as the session's
    /// `retraction-naming` gives it: not at all under `none`, this form under
    /// `declared`, the whole key under `whole`.
    ///
    /// Off by default because zenoh's session retracts by id alone
    /// (`zenoh/src/api/session.rs` @ `ext_wire_expr: WireExprType::null(),`);
    /// zenoh-pico attaches the key
    /// (`vendor/zenoh-pico/src/net/liveliness.c` @
    /// `_z_declaration_t declaration = _z_make_undecl_token(id, &wireexpr);`).
    /// Which key there is to name is a declaring ABI's; how a retraction names
    /// it is the session's policy.
    pub fn with_retraction_naming_the_key(mut self, on: bool) -> Self {
        self.retraction_names_the_key = on;
        self
    }

    /// See [`Self::with_retraction_naming_the_key`].
    pub fn retraction_names_the_key(&self) -> bool {
        self.retraction_names_the_key
    }
}

/// A place the session's held-token registry
/// ([`LocalTokenRegistry`](wz_session_core::declare::local_token::LocalTokenRegistry))
/// admitted for a token about to be announced. The registry is asked BEFORE the
/// `Declare(DeclToken)` leaves, so a token it refuses (its creator's
/// `MAX_LOCAL_TOKENS` quota, or the fixed table's capacity) is announced to no
/// one, as a subscriber the session's table refuses is not; zenoh-pico instead
/// announces first and retracts with an `UndeclToken` when its insert fails
/// (`vendor/zenoh-pico/src/net/liveliness.c` @
/// `_z_liveliness_send_undeclare_token(_Z_RC_IN_VAL(zn), id, &ke);`). A place dropped before it
/// becomes a [`LivelinessToken`] (the announce failed) releases what it took.
#[cfg(feature = "liveliness-token")]
#[must_use = "a place not made a token is released when dropped"]
pub(super) struct TokenPlace<'s, R: SessionRuntime, T: TimeSource> {
    session: &'s Session<R, T, Unicast>,
    token_id: u64,
    keyexpr: String,
    armed: bool,
}

#[cfg(feature = "liveliness-token")]
impl<'s, R: SessionRuntime, T: TimeSource> TokenPlace<'s, R, T> {
    /// Take a place for token `token_id` on the resolved `keyexpr`, or the
    /// registry's refusal.
    pub(super) fn take(
        session: &'s Session<R, T, Unicast>,
        token_id: u64,
        keyexpr: String,
    ) -> Result<Self, RegisterError> {
        // R283 — the held token answers an inbound non-final liveliness Interest
        // (the CURRENT-replay state for peers that subscribe LATER; the
        // proactive declare covers peers subscribed at declare time).
        R::with_mutex_mut(&session.observer, |observer| {
            observer.with_app(|app| app.local_tokens.register(token_id, &keyexpr))
        })?;
        Ok(Self {
            session,
            token_id,
            keyexpr,
            armed: true,
        })
    }
}

#[cfg(feature = "liveliness-token")]
impl<R: SessionRuntime, T: TimeSource> Drop for TokenPlace<'_, R, T> {
    fn drop(&mut self) {
        if self.armed {
            R::with_mutex_mut(&self.session.observer, |observer| {
                observer.with_app(|app| app.local_tokens.unregister(self.token_id));
            });
        }
    }
}

/// R248 — handle for a liveliness token declared through
/// [`Session::declare_token`] / [`Session::declare_token_aliased`].
/// Holds the `token_id` allocated by
/// [`SessionLinkActions::alloc_next_token_id`] so `Drop` can emit
/// the matching `Declare(UndeclToken)` retraction on the outbound
/// link.
///
/// ## Lifetime + wire emit on Drop
///
/// The token stays declared on the peer for as long as this handle
/// is alive on the local session. `Drop` emits
/// `Declare(UndeclToken)` so the peer's liveliness subscribers
/// receive the DELETE sample at retraction time — that is the
/// whole purpose of the liveliness signal. A routed [`Subscriber`] /
/// [`Queryable`] `Drop` likewise emits a wire retraction
/// (`UndeclSubscriber` / `UndeclQueryable`, R311ou / R311ow), but to
/// WITHDRAW ROUTING INTEREST from the router so it stops routing
/// matching Pushes / Queries here; the liveliness token's
/// `UndeclToken` instead DRIVES the DELETE liveliness sample to
/// intersecting subscribers. The retraction's MEANING differs, not
/// whether it emits (R311pb — the prior "subscriber/queryable Drop
/// only unregister locally" claim predated the R311ou/ow routed
/// declares).
///
/// `!Clone` by construction — the underlying `token_id` is a
/// unique handle; cloning would let two drops race to emit
/// `UndeclToken` for the same id, and the peer would treat the
/// second as a no-op against a now-absent entry (zenoh-pico
/// `_z_liveliness_handle_undecl_token` ignores absent ids). Code
/// wanting "the same liveliness keyexpr from two places" should
/// call [`Session::declare_token`] twice and accept two distinct
/// token ids — that matches zenoh-pico semantics, where each
/// `z_liveliness_declare_token` call allocates a fresh entity id.
///
/// ## Panic semantics on Drop
///
/// [`SessionLinkActions::send_undeclare_token`] runs the encode +
/// `driver.send_blocking` chain without taking any wz-level
/// `Mutex::lock` that could be poison-recovered the way
/// [`Subscriber::drop`] handles the observer mutex. The
/// `driver.send_blocking` path is panic-free under normal AP MVP
/// operation, so this `Drop` does not wrap the call in
/// `catch_unwind`. If a future round surfaces a panic from the
/// driver path (e.g. a poisoned internal mutex on a TLS / lwIP
/// driver), wrapping this call defensively is the textbook
/// follow-up — carry note on the audit ledger.
///
/// `#[non_exhaustive]`. Construct only through
/// [`Session::declare_token`] / [`Session::declare_token_aliased`].
///
/// R311o — type-ungated per `feedback_signature_stability` MEMORY
/// anchor. Struct + impl + Drop always defined; the wire-emit at
/// declare time is gated inside [`Session::declare_token`] (returns
/// `Err(LivelinessAliasError::FeatureDisabled)` when
/// `liveliness-token` is off so no handle ever exists in that build),
/// and the [`Drop`] wire-emit calls into
/// [`crate::session_glue::SessionLinkActions::send_undeclare_token`]
/// which is itself signature-stable (silent no-op when the underlying
/// declare-* gate is off).
// R311cu — R267 helper cascade. `!Clone`; Drop body touches only
// session.actions (concrete Arc<SessionLinkActions>, R-independent)
// so Drop is generic over R without needing R::with_mutex_mut.
// R311mz — fields are PRIVATE (not `pub(super)`): the only constructor is
// [`Self::new_held`], which takes the [`TokenPlace`] the declarer-side
// `LocalTokenRegistry` admitted. With the fields sealed, the literal `declare_token`
// and aliased `declare_token_aliased` paths cannot build a held token without
// that registration, so the prior asymmetry (aliased skipped it) is
// unrepresentable rather than test-guarded.
/// R2544b — upstream's attribute, re-derived at the CURRENT pin
/// (`zenoh/src/api/liveliness.rs` @ `pub struct LivelinessToken`, which carries
/// `#[must_use]` with this same warning). It was this atom's remaining residual
/// and the reason recorded it as "not re-read"; reading 1.10.1 directly settled
/// it — upstream has the attribute, wz did not.
///
/// It matters more here than the usual `#[must_use]` does, because dropping the
/// value is not merely wasteful: [`Drop`] RETRACTS the token, so
/// `session.declare_token(..)` without a binding announces presence and
/// withdraws it in the same expression, and the node ends up asserting nothing
/// while the code reads as though it asserts something.
#[must_use = "a liveliness token is dropped and UNDECLARED immediately if it is not bound to a variable, so an unbound declare asserts presence and retracts it in the same expression"]
#[non_exhaustive]
pub struct LivelinessToken<R: SessionRuntime = TokioRuntime, T: TimeSource = TokioTime> {
    /// R2544b — the session, held WEAKLY, which is upstream's shape
    /// (`zenoh/src/api/liveliness.rs` @ `session: WeakSession`).
    ///
    /// This was a STRONG clone, and that was the atom's last residual: a token
    /// is an application-held handle, so a strong clone means a token the
    /// application forgets to drop keeps its whole session — links, observer,
    /// drive task — alive for as long as it lives. The presence assertion then
    /// outlives the thing whose presence it asserts, which is the defect
    /// stated in protocol terms rather than in refcount terms.
    ///
    /// R2543 made this expressible: a `Session` is one `Arc` now, so there is
    /// something for a `Weak` to point at.
    session: WeakSession<R, T, Unicast>,
    id: u64,
    keyexpr: String,
    /// The wire form the token was DECLARED with — `(mapping_id, suffix)`,
    /// `mapping_id == 0` for a literal — kept so a retraction that names the
    /// key names it the same way ([`LivelinessOptions::retraction_names_the_key`]).
    declared_on: (wz_session_core::wire_id::ExprId, String),
    options: LivelinessOptions,
    /// R311lo — RAII disarm flag. [`Self::undeclare`] emits the
    /// `Declare(UndeclToken)` once and clears this so the natural
    /// [`Drop`] frees the owned fields (keyexpr String, the Session Arc
    /// clone) instead of the prior `mem::forget(self)` leaking them, and
    /// so no duplicate `UndeclToken` is emitted. `true` at construction;
    /// `false` once teardown has run.
    armed: bool,
}

impl<R: SessionRuntime, T: TimeSource> LivelinessToken<R, T> {
    /// R311mz — the SOLE constructor for a held liveliness token. The
    /// declarer-side registration lives here, not at the call site, so the
    /// literal [`Session::declare_token`] and aliased
    /// [`Session::declare_token_aliased`] paths register IDENTICALLY by
    /// construction: with the fields private, a `LivelinessToken` cannot be
    /// built without registering the token in the
    /// [`LocalTokenRegistry`](wz_session_core::declare::local_token::LocalTokenRegistry),
    /// so the prior asymmetry — `declare_token_aliased` silently skipped the
    /// register, leaving an aliased token un-replayable to a peer that
    /// subscribed LATER (its inbound non-final liveliness Interest got no
    /// `Declare(DeclToken)` reply) — is unrepresentable, not merely tested.
    ///
    /// pico parity: `_z_declare_liveliness_token` always inserts the token into
    /// `_local_tokens` (`vendor/zenoh-pico/src/net/liveliness.c:77`), with the
    /// keyexpr resolved before the call, regardless of literal/alias form.
    /// The keyexpr the place holds is that RESOLVED literal — registered for
    /// inbound-Interest matching AND stored on the handle for `keyexpr()`
    /// introspection. The matching `local_tokens.unregister` runs in
    /// [`Self::teardown`].
    ///
    /// It takes the [`TokenPlace`] the registry admitted, which is how "every
    /// token is registered" stays true by construction now that the
    /// registration is taken before the token is announced.
    #[cfg(feature = "liveliness-token")]
    pub(super) fn new_held(
        mut place: TokenPlace<'_, R, T>,
        declared_on: (wz_session_core::wire_id::ExprId, String),
        options: LivelinessOptions,
    ) -> Self {
        // The place becomes the token's: its teardown releases it from here on.
        place.armed = false;
        Self {
            // R2544b — the handle keeps a WEAK reference, so the strong count
            // is what it was before the declare.
            session: place.session.downgrade(),
            id: place.token_id,
            keyexpr: core::mem::take(&mut place.keyexpr),
            declared_on,
            options,
            // R311lo — armed: Drop/undeclare teardown frees this handle.
            armed: true,
        }
    }
    /// The stable token id allocated at declare time by
    /// [`SessionLinkActions::alloc_next_token_id`]. Exposed for
    /// diagnostics; callers should not rely on the exact value
    /// across runs since the counter is session-scoped + Relaxed
    /// ordering.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// The keyexpr the token was declared against. For
    /// [`Session::declare_token_aliased`] this is the resolved
    /// literal form (the alias was resolved at declare time via
    /// [`SessionLinkActions::resolve_outbound_mapping`] and the
    /// literal stored here for introspection symmetry with R245
    /// [`Subscriber::keyexpr`] / R246 [`Queryable::keyexpr`]). The
    /// wire frame may carry either the literal or the alias form
    /// depending on which constructor was used — see the
    /// [`Session::declare_token_aliased`] doc-comment for the wire
    /// shape detail.
    pub fn keyexpr(&self) -> &str {
        &self.keyexpr
    }

    /// Borrow the declared options.
    pub fn options(&self) -> &LivelinessOptions {
        &self.options
    }

    /// Explicitly retract this liveliness token. Emits
    /// `Declare(UndeclToken)` on the outbound link
    /// (`SessionLinkActions::send_undeclare_token`) and consumes
    /// the handle so the [`Drop`] impl will not emit a second
    /// duplicate undeclare against an already-retracted id. Mirrors
    /// [`Subscriber::undeclare`] / [`Queryable::undeclare`].
    ///
    /// The disarm-flag teardown (R311lo) emits the `UndeclToken`
    /// exactly once: a second `UndeclToken` for the same id would be
    /// ignored by the peer anyway, but suppressing it matches the
    /// textbook RAII consume contract across the wz handle family and
    /// frees the owned fields rather than `mem::forget` leaking them.
    ///
    /// Round 2444 (open-debt item 675) — IT RETURNS THE VERDICT NOW, where it
    /// returned unit and discarded the wire result.
    ///
    /// The atom's reason has carried this since R311y440 and named upstream's
    /// shape: zenoh's `LivelinessToken::undeclare` is
    /// `impl Resolve<ZResult<()>>`, re-read at the pin this round. A retraction
    /// that did not reach the wire leaves every peer believing this node is
    /// still alive until the lease expires, and until now the one caller who
    /// could have acted on that was the one caller not told about it.
    ///
    /// `Result` is `#[must_use]`, so a caller ignoring it now has to say so.
    pub fn undeclare(mut self) -> Result<(), wz_session_core::send_wire_error::SendWireError> {
        self.teardown()
    }

    /// R2817 — keep this token declared until its session is dropped, with no
    /// handle left to retract it: the disarm, as in
    /// [`LivelinessSubscriber::background`].
    ///
    /// Crate-internal on purpose. Upstream's `LivelinessToken` has no
    /// background form; its one token that outlives its handle is the
    /// advanced subscriber's detection token, which upstream keeps in the
    /// subscriber's shared state (`zenoh-ext/src/advanced_subscriber.rs` @ `token: Option<LivelinessToken>,`)
    /// and so lives exactly as long as the subscriber's callbacks — until the
    /// session closes. A backgrounded [`crate::advanced_subscriber::AdvancedSubscriber`]
    /// reaches that same lifetime through this, and nothing else needs it.
    ///
    /// The registration stays, so an inbound liveliness Interest still
    /// replays the token; the handle keeps only a weak session, so the token
    /// does not hold its session alive.
    #[cfg(feature = "ext-pubsub-advanced-subscriber")]
    pub(crate) fn background(mut self) {
        self.armed = false;
    }

    /// R311lo — shared teardown for [`Self::undeclare`] + [`Drop`], the
    /// single source of the emit-then-unregister discipline (R248/R283
    /// previously kept the two bodies in lock-step by hand). Idempotent
    /// via `armed`: the first caller emits `Declare(UndeclToken)` so the
    /// peer's liveliness subscribers receive the DELETE sample, drops
    /// the declarer-side registration (so a later inbound Interest no
    /// longer replies with this now-undeclared token), and disarms; a
    /// second call is a no-op (no duplicate wire frame). R311o —
    /// `send_undeclare_token` is signature-stable (silent no-op when
    /// declare-* off); when `liveliness-token` is off no LivelinessToken
    /// is ever constructed so this never runs at runtime. The wire path
    /// is panic-free under normal operation; a poisoned driver path is a
    /// future-round carry.
    ///
    /// Round 2444 (open-debt item 675) — IT CARRIES THE SEND RESULT OUT. The
    /// emit's `let _ = ...` is gone: `with_mutex_mut` returns its closure's
    /// value, so the verdict reaches whichever of the two callers asked for it.
    /// `Ok(())` for an already-disarmed handle is the honest answer — nothing
    /// was sent because nothing was owed.
    fn teardown(&mut self) -> Result<(), wz_session_core::send_wire_error::SendWireError> {
        if !self.armed {
            return Ok(());
        }
        self.armed = false;
        // R311mw (B5b-2b-3) — route the `Declare(UndeclToken)` emit through the
        // [`Session::send_network_message`] send seam (build_undeclare_token +
        // the Declare arm) instead of
        // `self.session.actions().send_undeclare_token`, then prune the
        // reconnect-replay cache session-side. F2 — no error channel; a
        // transport-down reject drops the emit exactly as the dead link would.
        // Gated `all(declare-token, declare-undeclare)` (the same gate the
        // prior `send_undeclare_token` body used): the liveliness module is
        // `transport-unicast`-gated but NOT liveliness-token-gated, so a
        // transport-unicast build without `declare-undeclare` still compiles
        // this teardown. declare-token ⟹ codec-declare, so the seam's Declare
        // arm is present whenever this block is.
        //
        // R2290 (open-debt item 626) — the token is RETIRED before its
        // retraction leaves, both under the session's declaration order, and
        // the retraction is emitted after the observer is let go.
        // The drive loop answers a peer's tokens Interest from
        // `LocalTokenRegistry` and sends that answer under the same order. A
        // retraction that left while the table still held this token let the
        // drive loop announce it AFTER the `UndeclToken`, the subscriber
        // plane's measured defect on the liveliness plane. Under the order, the
        // drive loop either answered and sent before this retirement, or
        // answers after it and finds nothing.
        // The emit stays outside the observer because it may wait for room on
        // a full link, and a thread that waits for an event while it holds the
        // observer stops the drive thread that needs it (see
        // `Subscriber::teardown`).
        // R2544b — UPGRADE ONCE, here, before the observer lock. Everything
        // below needs the live session: the observer to lock, the link to emit
        // on, the registry to unregister from. A `None` means all three are
        // already gone with it.
        //
        // ⛔ THAT IS `Ok(())`, NOT `TransportUnavailable`, and the difference
        // is a promise rather than a shade of meaning. That variant documents
        // itself as "the caller retries after the session re-establishes" — a
        // TRANSIENT condition. A dropped session never re-establishes, so
        // answering with it would hand the caller a retry that can never
        // succeed. And nothing is owed: the peer saw the session close, which
        // already ended the presence this token asserted, so the retraction is
        // MOOT rather than failed. `Drop` has no failure to log for the same
        // reason.
        //
        // ⚠ This state cannot occur before this round: the token used to hold
        // a STRONG clone, so the session could not die first. It is new, which
        // is why it needs an answer written down rather than inferred.
        #[cfg(feature = "liveliness-token")]
        let Some(session) = self.session.upgrade() else {
            self.armed = false;
            return Ok(());
        };
        // Round 2444 — the send's verdict is carried out to the caller. The
        // UNREGISTER happens whatever the emit answers, and that is deliberate:
        // a token whose retraction failed to reach the wire must still stop
        // being replied to locally, or this node would keep answering interests
        // for a token it has given up. Both under the session's declaration
        // order, which the drive loop holds from resolving an interest reply
        // to sending it (`SessionInner::declaration_order`).
        #[cfg(feature = "liveliness-token")]
        let sent = R::with_mutex_mut(&*session.declaration_order, |_owed| {
            R::with_mutex_mut(&*session.observer, |obs| {
                obs.with_app(|app| app.local_tokens.unregister(self.id));
            });
            self.send_retraction(&session)
        });
        // R311mw / R2290 — `liveliness-token` implies `declare-token` +
        // `declare-undeclare`, and it is also what gates the CONSTRUCTOR, so a
        // build without it can hold no `LivelinessToken` and never reaches this
        // teardown. The discard keeps the field used there; it is the same
        // signature-stability shape the prior `send_undeclare_token` body had,
        // widened from the emit's gate to the block's because the emit now
        // lives inside the `liveliness-token` arm.
        #[cfg(not(feature = "liveliness-token"))]
        {
            // `declared_on` is read only by the retraction above, so a build
            // without the feature reads it here, as it does `session`.
            let _ = (&self.session, &self.declared_on);
            Ok(())
        }
        #[cfg(feature = "liveliness-token")]
        sent
    }

    /// Send this token's retraction on `session`, the session [`Self::teardown`] upgraded, and
    /// answer what the send answered.
    #[cfg(feature = "liveliness-token")]
    fn send_retraction(
        &self,
        session: &Session<R, T, Unicast>,
    ) -> Result<(), wz_session_core::send_wire_error::SendWireError> {
        send_token_retraction(
            session,
            self.id,
            &self.declared_on,
            self.options.retraction_names_the_key(),
        )
    }
}

/// Send the retraction of token `id`, declared on `declared_on`, on `session`, and answer what
/// the send answered: the one retraction a [`LivelinessToken`] and a
/// [`LivelinessTokenAnnouncement`] send.
#[cfg(all(
    feature = "liveliness-token",
    feature = "declare-token",
    feature = "declare-undeclare"
))]
fn send_token_retraction<R: SessionRuntime, T: TimeSource>(
    session: &Session<R, T, Unicast>,
    id: u64,
    declared_on: &(wz_session_core::wire_id::ExprId, String),
    names_the_key: bool,
) -> Result<(), wz_session_core::send_wire_error::SendWireError> {
    // The key the declaring ABI hands, where it asks for one (see
    // `LivelinessOptions::with_retraction_naming_the_key` for why the two
    // reference libraries differ here), goes out as the session's
    // `retraction-naming` gives it, as every other retraction does.
    let form = session.actions().declare_form();
    let handed = names_the_key.then_some((declared_on.0, declared_on.1.as_str()));
    let mut whole = wz_session_core::wireexpr_resolve::KeyexprBuf::new();
    let named = session.actions().retraction_names(
        wz_session_core::declare_form::DeclaredKind::Token,
        handed,
        &mut whole,
    );
    let declare = match named {
        Some((mapping_id, suffix)) => {
            wz_session_core::declare_build::build_undeclare_token_on_wire(
                form, id, mapping_id, suffix,
            )
            .expect("the ext body rides the alloc carrier, which is unbounded")
        }
        None => wz_session_core::declare_build::build_undeclare_token(form, id),
    };
    // R2544b — through the UPGRADED handle, not the holder's weak one. Upgrading once in the
    // teardown and reusing it here is what keeps the emit and the prune on the SAME session:
    // upgrading twice could, in principle, answer `Some` and then `None` and leave the pair
    // straddling a drop.
    // R311nf — the session is a `Session<R, T, Unicast>`, so `actions()` is the infallible
    // unicast bundle borrow (a token cannot exist on a multicast session).
    //
    // The replay-cache entry is removed and the retraction sent as one step: a
    // token a paced replay had not yet reached was never told to the peer, so
    // nothing is sent and `Ok(())` is what happened.
    session
        .actions()
        .retract_token_recorded(id, named.is_some(), || {
            session.send_network_message(
                wz_session_core::network_message::NetworkMessage::Declare(Box::new(declare)),
                /*reliable=*/ true,
                /*express=*/ false,
            )
        })
        .unwrap_or(Ok(()))
}

/// A build without the declare pair emits nothing, so there is no wire
/// verdict to report and `Ok(())` is what happened.
#[cfg(all(
    feature = "liveliness-token",
    not(all(feature = "declare-token", feature = "declare-undeclare"))
))]
fn send_token_retraction<R: SessionRuntime, T: TimeSource>(
    session: &Session<R, T, Unicast>,
    id: u64,
    declared_on: &(wz_session_core::wire_id::ExprId, String),
    names_the_key: bool,
) -> Result<(), wz_session_core::send_wire_error::SendWireError> {
    let _ = (session, id, declared_on, names_the_key);
    Ok(())
}

impl<R: SessionRuntime, T: TimeSource> Drop for LivelinessToken<R, T> {
    fn drop(&mut self) {
        // R311lo — RAII teardown; disarmed after an explicit
        // `undeclare`, so this frees the owned fields without emitting a
        // duplicate UndeclToken.
        //
        // Round 2444 (open-debt item 675) — AND A FAILED RETRACTION IS LOGGED,
        // which is upstream's shape re-read at the pin
        // (`zenoh/src/api/liveliness.rs`
        // @ `impl Drop for LivelinessToken`, whose body is
        // `if let Err(error) = self.undeclare_impl() { error!(error) }`).
        //
        // Drop is the one caller with nowhere to return a verdict to, so the
        // choice is between saying it and swallowing it. Swallowing is what
        // this did, and the consequence is not local: a token whose UndeclToken
        // never reached the wire leaves every peer holding this node as alive
        // until the lease expires, and nothing anywhere said so.
        if let Err(error) = self.teardown() {
            log::error!(
                "wz: a liveliness token's retraction did not reach the wire \
                 (token id {}): {error:?}. Peers will hold this node as alive \
                 until the lease expires.",
                self.id
            );
        }
    }
}

/// The refusal a token's declaration answers for what preparing or sending it answered: the one
/// projection [`Session::declare_token_aliased`] and [`Session::announce_token_row`] share.
#[cfg(feature = "liveliness-token")]
pub(super) fn token_declare_error(e: SendDeclareError) -> LivelinessAliasError {
    match e {
        SendDeclareError::Keyexpr(inner) => LivelinessAliasError::InvalidKeyexpr(inner),
        // W3 — reconstructed keyexpr over MAX_KEYEXPR_BYTES is a
        // reachable caller-data condition projecting to the
        // typed public reject. The reassembly-cap refusal joins
        // it: both mean "too large to send; no wire bytes
        // emitted, and nothing cached".
        SendDeclareError::Codec(_) | SendDeclareError::ExceedsReassemblyCap => {
            LivelinessAliasError::ExceedsCapacity
        }
        // R2238 — NOT folded in above: that group's shared claim
        // includes "no wire bytes emitted", which this one breaks.
        SendDeclareError::FragmentTxBudgetExhausted => LivelinessAliasError::FragmentChainAbandoned,
        // F2 — reconnect-window reject, typed through.
        SendDeclareError::TransportUnavailable => LivelinessAliasError::TransportUnavailable,
        // B5b-2b — multicast-session declare reject (the send seam
        // returns UnsupportedVariant; SendDeclareError::from maps it
        // to RequiresUnicast), typed through to the declare surface.
        // R311nf — UNREACHABLE from the two callers: they live on `impl
        // Session<R, T, Unicast>`, so the seam takes the unicast arm
        // (which forwards to the actions bundle and never returns
        // RequiresUnicast); a multicast session is a distinct type
        // without them. The exhaustive arm is kept as an
        // honest typed projection (not `unreachable!`) so the
        // `From<SendDeclareError>` mapping stays total.
        SendDeclareError::RequiresUnicast => LivelinessAliasError::RequiresUnicast,
        SendDeclareError::UnknownMappingId(id) => {
            // A mapping the link does not know: retracted by a concurrent
            // send_undeclare_kexpr after the aliased declare's pre-check,
            // or never declared on the link an announcement names it to.
            LivelinessAliasError::UnknownMapping(id)
        }
        // A declaration is reliable and blocking by its QoS, so no queue
        // profile drops it at a held conduit, and no session of this crate
        // asks its sends to try for room.
        SendDeclareError::ReservedMappingIdZero
        | SendDeclareError::MissingKeyexpr
        | SendDeclareError::HeldConduit
        | SendDeclareError::NoRoom => {
            unreachable!(
                "a token declaration's prepare/seam \
             returned {e:?} unexpectedly"
            )
        }
        // R311g1 — `liveliness-token = ["declare-token", ...]`
        // Cargo implication: this branch is reachable only
        // when `liveliness-token` is ON, which forces
        // `declare-token` ON via the implication chain. The
        // signature-stability contract requires the variant
        // exist in the enum and be matched explicitly, but
        // the implication chain guarantees the runtime arm
        // is unreachable.
        SendDeclareError::FeatureDisabled => unreachable!(
            "declare-token feature must be ON whenever \
             liveliness-token is ON (Cargo implication chain); \
             prepare_declare_token returned FeatureDisabled despite \
             liveliness-token-gated caller"
        ),
    }
}

/// A liveliness token's row in the application half its session reaches, apart from what any
/// link was told of it ([`LivelinessTokenAnnouncement`]): the faces of one node that share a half
/// hold one row for a token and tell each link of it on their own. Made by
/// [`Session::register_token_row`], under the id the node issued the token.
///
/// Dropping the row takes the token out of the held-token registry, so that no interest is
/// answered with it from then on; it sends nothing. A holder drops the row before the
/// announcements made of it: a link's drive loop resolves an interest reply against the registry
/// and sends it under the declaration order the retraction waits for, so a reply resolved before
/// the row went leaves ahead of the retraction and one resolved after finds nothing.
#[must_use = "a token row is taken out of the registry when it is dropped"]
#[non_exhaustive]
pub struct LivelinessTokenRow<R: SessionRuntime = TokioRuntime> {
    observer: Arc<<R as Runtime>::Mutex<ApplicationLayerObserver>>,
    id: wz_session_core::wire_id::EntityId,
    keyexpr: String,
    options: LivelinessOptions,
}

impl<R: SessionRuntime> LivelinessTokenRow<R> {
    #[cfg(feature = "liveliness-token")]
    pub(super) fn new(
        observer: Arc<<R as Runtime>::Mutex<ApplicationLayerObserver>>,
        id: wz_session_core::wire_id::EntityId,
        keyexpr: String,
        options: LivelinessOptions,
    ) -> Self {
        Self {
            observer,
            id,
            keyexpr,
            options,
        }
    }

    /// The id the node issued the token, which every link is told it under.
    pub fn id(&self) -> wz_session_core::wire_id::EntityId {
        self.id
    }

    /// The literal key the token is held on.
    pub fn keyexpr(&self) -> &str {
        &self.keyexpr
    }

    /// The options the token was registered with.
    pub fn options(&self) -> &LivelinessOptions {
        &self.options
    }
}

impl<R: SessionRuntime> Drop for LivelinessTokenRow<R> {
    fn drop(&mut self) {
        #[cfg(feature = "liveliness-token")]
        R::with_mutex_mut(&*self.observer, |observer| {
            observer.with_app(|app| app.local_tokens.unregister(u64::from(self.id)));
        });
        // No row is made without the feature; the field is read here as the registry is above.
        #[cfg(not(feature = "liveliness-token"))]
        let _ = &self.observer;
    }
}

/// What one link was told of a [`LivelinessTokenRow`]: dropping it sends the link the token's
/// retraction, under the declaration order of the session that told it, and leaves the row
/// registered. It holds that session weakly, as a [`LivelinessToken`] does: once the session is
/// gone its peer has seen it close, which ended the presence the token asserted, and nothing is
/// sent. Made by [`Session::announce_token_row`].
#[must_use = "a token announcement retracts the token from its link when it is dropped"]
#[non_exhaustive]
pub struct LivelinessTokenAnnouncement<R: SessionRuntime = TokioRuntime, T: TimeSource = TokioTime>
{
    session: WeakSession<R, T, Unicast>,
    id: wz_session_core::wire_id::EntityId,
    declared_on: (wz_session_core::wire_id::ExprId, String),
    retraction_names_the_key: bool,
}

impl<R: SessionRuntime, T: TimeSource> LivelinessTokenAnnouncement<R, T> {
    #[cfg(feature = "liveliness-token")]
    pub(super) fn new(
        session: WeakSession<R, T, Unicast>,
        id: wz_session_core::wire_id::EntityId,
        declared_on: (wz_session_core::wire_id::ExprId, String),
        retraction_names_the_key: bool,
    ) -> Self {
        Self {
            session,
            id,
            declared_on,
            retraction_names_the_key,
        }
    }
}

impl<R: SessionRuntime, T: TimeSource> Drop for LivelinessTokenAnnouncement<R, T> {
    fn drop(&mut self) {
        #[cfg(feature = "liveliness-token")]
        {
            let Some(session) = self.session.upgrade() else {
                return;
            };
            let sent = R::with_mutex_mut(&*session.declaration_order, |_owed| {
                send_token_retraction(
                    &session,
                    u64::from(self.id),
                    &self.declared_on,
                    self.retraction_names_the_key,
                )
            });
            // As a token's drop does: nowhere to return the verdict to, so it is said.
            if let Err(error) = sent {
                log::error!(
                    "wz: a liveliness token's retraction did not reach its link \
                     (token id {}): {error:?}. The peer will hold this node as alive \
                     until the lease expires.",
                    self.id
                );
            }
        }
        // No announcement is made without the feature.
        #[cfg(not(feature = "liveliness-token"))]
        let _ = (
            &self.session,
            self.id,
            &self.declared_on,
            self.retraction_names_the_key,
        );
    }
}

/// R248 — typed error returned by [`Session::declare_token`] /
/// [`Session::declare_token_aliased`]. Mirror of
/// [`SubscribeAliasError`] / [`QueryableAliasError`] /
/// [`QueryAliasError`] / [`PublishAliasError`] on the liveliness
/// token side.
///
/// R311o — unified error for both literal and aliased declare paths.
/// Previously `declare_token` returned `Result<_, OutboundKeyexprError>`
/// directly; the aliased form already returned this enum. The
/// non-aliased form now wraps its keyexpr-gate rejection in
/// [`Self::InvalidKeyexpr`] for symmetry with the aliased form and so
/// the [`Self::FeatureDisabled`] variant (R311o type-ungating cascade)
/// covers both call sites uniformly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LivelinessAliasError {
    /// No prior `send_declare_keyexpr` registered this id on the
    /// outbound mapping table (or a later `send_undeclare_kexpr`
    /// retracted it before the declare_token_aliased call).
    UnknownMapping(wz_session_core::wire_id::ExprId),
    /// R300 — the keyexpr (literal for [`Session::declare_token`], or
    /// reconstructed `outbound_mapping[id] || inline_suffix` for
    /// [`Session::declare_token_aliased`]) failed the outbound
    /// pico-safety gate ([`OutboundKeyexprError`]). Either non-canonical
    /// per the zenoh keyexpr grammar OR matching the R299 bug #3 SIGABRT
    /// pattern family (`**` chunk + non-`*` chunk + `*`-shape chunk).
    /// The wire emit was suppressed pre-send.
    InvalidKeyexpr(OutboundKeyexprError),
    /// R311o — the `liveliness-token` feature was disabled at the
    /// `wz-runtime-tokio` crate level so no LivelinessToken instance
    /// can be constructed. Signature-stability per
    /// `feedback_signature_stability` MEMORY anchor: the declare_token
    /// surface stays callable from consumer code (no cfg cascade) but
    /// returns this variant instead of attempting a wire emit on a
    /// build whose declare-token / declare-undeclare runtime path is
    /// absent.
    FeatureDisabled,
    /// W3 (SCE pin 7a94d084a) — the resolved keyexpr exceeded the
    /// declared bounded-codec capacity (`MAX_KEYEXPR_BYTES`) while
    /// being copied into the no-alloc owned DECLARE mirror, so no wire
    /// bytes were emitted. Semantic projection of the codec-layer
    /// `CodecError` (the public surface stays free of the SCE codec
    /// type, mirroring how the other variants expose wz-level causes).
    ExceedsCapacity,
    /// F2 — the transport is not currently accepting data sends (link
    /// released or reconnecting; Established not re-entered). The
    /// DECLARE was not emitted; re-declare after the session
    /// re-establishes (zenoh-pico `_Z_ERR_TRANSPORT_NOT_AVAILABLE`).
    TransportUnavailable,
    /// B5b-2b (R311nc) — a liveliness-token declare was attempted on a
    /// session whose transport is not unicast. The declare family needs
    /// the per-peer `SessionLinkActions` handshake bundle, which a
    /// multicast session has no analogue of; the send seam rejects with
    /// `SendWireError::UnsupportedVariant`, projected here. No wire bytes
    /// were emitted.
    RequiresUnicast,
    /// R2238 (open-debt item 580) — the session's fragment TX budget ran out
    /// while this DECLARE's chain was being emitted, so it was abandoned.
    /// Unlike every variant above, wire bytes MAY have been emitted (followed
    /// by a `0x3 Drop` stop fragment); nothing was cached, so re-declaring
    /// once the budget is refilled is the repair.
    FragmentChainAbandoned,
    /// The session has handed out every `u32` token id
    /// (`commons/zenoh-protocol/src/network/declare.rs` @
    /// `pub type TokenId = u32;`), so the DECLARE was not emitted rather than
    /// carry an id a live token may still hold.
    IdsExhausted,
    /// The session's held-token registry refused the token ([`RegisterError`]):
    /// it holds the quota its creator stated (`MAX_LOCAL_TOKENS`) or its
    /// capacity, or the keyexpr is past the fixed table's bound. Nothing was
    /// held and the DECLARE was not emitted.
    Refused(RegisterError),
}

impl std::fmt::Display for LivelinessAliasError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LivelinessAliasError::UnknownMapping(id) => write!(
                f,
                "LivelinessAliasError: mapping id {id} not present in outbound table; \
                 call SessionLinkActions::send_declare_keyexpr({id}, …) first"
            ),
            LivelinessAliasError::InvalidKeyexpr(inner) => write!(
                f,
                "LivelinessAliasError: keyexpr failed outbound gate — {inner}"
            ),
            LivelinessAliasError::FeatureDisabled => write!(
                f,
                "LivelinessAliasError: `liveliness-token` feature is disabled \
                 on this wz-runtime-tokio build; rebuild with the feature \
                 enabled (or its preset) to obtain a LivelinessToken handle"
            ),
            LivelinessAliasError::ExceedsCapacity => write!(
                f,
                "LivelinessAliasError: keyexpr exceeded the declared codec \
                 capacity (MAX_KEYEXPR_BYTES); the DECLARE was not emitted"
            ),
            LivelinessAliasError::TransportUnavailable => write!(
                f,
                "LivelinessAliasError: transport not available (link released \
                 or reconnecting); the DECLARE was not emitted — re-declare \
                 after the session re-establishes"
            ),
            LivelinessAliasError::RequiresUnicast => write!(
                f,
                "LivelinessAliasError: liveliness-token declare requires a \
                 unicast transport; this session holds a multicast transport \
                 (no declare handshake bundle); the DECLARE was not emitted"
            ),
            LivelinessAliasError::FragmentChainAbandoned => write!(
                f,
                "LivelinessAliasError: the session's fragment TX budget ran out \
                 while emitting this DECLARE's chain, so it was abandoned (a 0x3 \
                 Drop stop fragment followed any fragments already sent); nothing \
                 was cached — re-declare once the budget is refilled"
            ),
            LivelinessAliasError::IdsExhausted => write!(
                f,
                "LivelinessAliasError: the session has handed out every 32-bit \
                 token id; the DECLARE was not emitted"
            ),
            LivelinessAliasError::Refused(refusal) => write!(
                f,
                "LivelinessAliasError: the session refused the token: {refusal}; \
                 the DECLARE was not emitted"
            ),
        }
    }
}

impl std::error::Error for LivelinessAliasError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            LivelinessAliasError::InvalidKeyexpr(inner) => Some(inner),
            LivelinessAliasError::Refused(refusal) => Some(refusal),
            LivelinessAliasError::UnknownMapping(_)
            | LivelinessAliasError::FeatureDisabled
            | LivelinessAliasError::ExceedsCapacity
            | LivelinessAliasError::TransportUnavailable
            | LivelinessAliasError::RequiresUnicast
            | LivelinessAliasError::FragmentChainAbandoned
            | LivelinessAliasError::IdsExhausted => None,
        }
    }
}

/// R280 — options bundle for
/// [`Session::declare_liveliness_subscriber`]. Mirrors zenoh-pico's
/// `z_liveliness_subscriber_options_t`
/// (`vendor/zenoh-pico/include/zenoh-pico/api/liveliness.h:88-90`):
/// a single `history` boolean today; `#[non_exhaustive]` so a
/// future round can add fields without breaking external callers.
///
/// `history = true` instructs the peer to immediately replay the
/// matching liveliness-token snapshot through `Decl*Token` records
/// before any future-only signal arrives — sets the `CURRENT` bit
/// (`_Z_INTEREST_FLAG_CURRENT`) on the outbound Interest header per
/// `vendor/zenoh-pico/src/net/liveliness.c:198`. `history = false`
/// (default) only subscribes for future events.
///
/// R311o — type-ungated per `feedback_signature_stability` MEMORY
/// anchor. The struct + builder are always defined regardless of the
/// `liveliness-subscriber` feature so caller-side option construction
/// compiles unconditionally.
///
/// R311q closure — the prior carry ("deferred to a future round when
/// the observer.liveliness_subscribers field + declare::liveliness_subscriber
/// module become unconditional") is now closed: the
/// [`LivelinessSubscriber`] handle, the
/// `Session::declare_liveliness_subscriber{_aliased}` surface
/// (Result form with `FeatureDisabled` variant), the
/// `observer.liveliness_subscribers` field, and the
/// `declare::liveliness_subscriber` module are all type-ungated. The
/// only remaining feature gate is the BODY of the two declare entry
/// points + the dispatch fan-out in `ApplicationLayerObserver`.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct LivelinessSubscriberOptions {
    /// `true` to request a current-state replay from the peer at
    /// declare time, `false` to subscribe only to future events.
    pub history: bool,
    /// The links the entity is limited to: see [`Self::with_links`].
    links: wz_session_core::link_restriction::RowLinks,
}

impl LivelinessSubscriberOptions {
    /// Default options — `history = false`. Mirrors zenoh-pico's
    /// `z_liveliness_subscriber_options_default`.
    pub fn new() -> Self {
        Self::default()
    }

    /// Limit the liveliness subscriber to the links `links` admits: a session that several faces open over one
    /// shared half lets it reach, and be told to, a peer only through a face whose link it names
    /// ([`crate::session::Session::set_face_link`]). Every link by default.
    pub fn with_links(mut self, links: wz_session_core::link_restriction::RowLinks) -> Self {
        self.links = links;
        self
    }

    /// The links the liveliness subscriber is limited to ([`Self::with_links`]).
    pub fn links(&self) -> wz_session_core::link_restriction::RowLinks {
        self.links
    }

    /// Builder — set the `history` flag explicitly.
    pub fn with_history(mut self, history: bool) -> Self {
        self.history = history;
        self
    }

    /// R311y1 — the effective CURRENT-state-replay request: the SINGLE
    /// source of the `liveliness-history` per-call gate (R311cl's "per-call
    /// gate, not field gate"), consolidated here so both declare paths share
    /// it instead of each carrying a duplicated `#[cfg]` block. Returns
    /// `self.history` when the `liveliness-history` feature is on, forced
    /// `false` (future-only) when off; `history` / `with_history()` stay
    /// callable no-ops in the off build (signature-stable). Gated on
    /// `liveliness-subscriber`: its only callers are the subscriber-gated
    /// declare paths, so without the feature it would be dead code (R311y1
    /// full-run-ci handshake-only-subset catch).
    #[cfg(feature = "liveliness-subscriber")]
    pub(crate) fn effective_history(&self) -> bool {
        #[cfg(feature = "liveliness-history")]
        {
            self.history
        }
        #[cfg(not(feature = "liveliness-history"))]
        {
            false
        }
    }
}

/// R280 — handle for a liveliness subscriber declared through
/// [`Session::declare_liveliness_subscriber`]. Holds the
/// `interest_id` allocated by
/// [`crate::session_glue::SessionLinkActions::alloc_next_interest_id`]
/// so `Drop` can emit the matching `Interest(Final)` retraction on
/// the outbound link AND remove the slot from the local
/// [`crate::declare::LivelinessSubscriberRegistry`].
///
/// ## Lifetime + wire emit on Drop
///
/// The subscriber stays declared on the peer for as long as this
/// handle is alive on the local session. `Drop` emits
/// `Interest(Final)` so the peer's
/// `_z_interest_process_interest_final` removes our entry from its
/// remote-interests table — mirror of zenoh-pico's
/// `_z_undeclare_liveliness_subscriber` at
/// `vendor/zenoh-pico/src/net/liveliness.c:232-243`. Local slot
/// removal runs first so any inbound dispatch racing the wire emit
/// does not fire a callback against a slot that is about to
/// disappear from the registry.
///
/// `!Clone` by construction — the underlying `interest_id` is a
/// unique handle; cloning would let two drops race to emit
/// `InterestFinal` for the same id, and the peer would treat the
/// second as a no-op. Code wanting "the same liveliness subscription
/// from two places" should call
/// [`Session::declare_liveliness_subscriber`] twice and accept two
/// distinct interest ids — that matches zenoh-pico semantics.
///
/// ## Panic semantics on Drop
///
/// The wire-emit path (`send_interest_final`) is panic-free under
/// normal AP MVP operation, matching the [`LivelinessToken`]
/// contract. The observer mutex lock could in principle be poisoned
/// by an earlier callback panic; the Drop impl `map`s over the
/// `Result` so a poisoned mutex still produces an idempotent
/// no-op rather than a double panic (same shape as
/// `crate::pubsub::Subscriber::drop` guard).
///
/// `#[non_exhaustive]`. Construct only through
/// [`Session::declare_liveliness_subscriber`].
///
/// R311q — type-ungated. The struct, impl, and Drop are always defined
/// so the `Session::declare_liveliness_subscriber{_aliased}`
/// Result-form signature compiles regardless of feature state; a
/// feature-OFF call returns `Err(LivelinessSubscriberAliasError::FeatureDisabled)`
/// without ever constructing this handle (so the Drop-path wire emit
/// never fires from a stub). The Drop body calls `send_interest_final`
/// alongside `observer.liveliness_subscribers.unregister`, both of
/// which are unconditionally available after the R311g1 signature-
/// stability sweep + the R311q observer field ungate.
// R311cu — R267 helper cascade. `!Clone`; Drop is generic via
// R::with_mutex_mut so per-profile poison-recovery stays inside the
// runtime impl. Behavior tightens vs. prior `if let Ok(...)` form: a
// poisoned observer now also runs unregister (poison recovery via
// into_inner on AP; no poison concept on MCU). The peer-side
// Interest(Final) emit was already unconditional.
#[non_exhaustive]
/// R2369 — an OWNED liveliness sample, the form a sample takes once it has to
/// outlive the callback that received it.
///
/// [`LivelinessSample`](crate::declare::LivelinessSample) borrows its keyexpr
/// from the drive loop's staging buffer, which is what makes the callback form
/// allocation-free and is exactly what stops a sample being handed to anyone
/// else. A channel is the case where it must be: the receiver runs on another
/// task, after the buffer is gone. So this owns the one borrowed field and
/// copies the two that already were.
///
/// Deliberately in this crate rather than beside `LivelinessSample` in
/// `wz-session-core`: the borrowed type is the no_std core's, and an owned
/// keyexpr is an `alloc` obligation that only the AP-profile channel form
/// incurs. Putting it here keeps the core's shape unchanged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnedLivelinessSample {
    /// `Put` for a `DeclToken`, `Delete` for an `UndeclToken`.
    pub kind: crate::declare::LivelinessSampleKind,
    /// The resolved keyexpr, owned.
    pub keyexpr: String,
    /// The peer-side token id, stable across the `Put` / `Delete` pair so a
    /// receiver can correlate them without comparing keyexprs.
    pub token_id: u64,
}

impl OwnedLivelinessSample {
    /// Take ownership of a borrowed sample. The only allocation is the keyexpr.
    pub fn from_borrowed(sample: &crate::declare::LivelinessSample<'_>) -> Self {
        Self {
            kind: sample.kind,
            keyexpr: sample.keyexpr.to_owned(),
            token_id: sample.token_id,
        }
    }
}

pub struct LivelinessSubscriber<R: SessionRuntime = TokioRuntime, T: TimeSource = TokioTime> {
    pub(super) session: Session<R, T, Unicast>,
    pub(super) interest_id: u64,
    pub(super) keyexpr: String,
    pub(super) options: LivelinessSubscriberOptions,
    /// R311lg — the deferred-fire cell holding the user callback (the
    /// registry-installed sink only stages; the drive loop's drain
    /// fires through this cell outside the observer lock — the R311lf
    /// lock-free callback invariant on the liveliness-sample plane).
    /// Gated like the registry slot: the field exists iff a subscriber
    /// can be constructed.
    #[cfg(feature = "liveliness-subscriber")]
    pub(super) cell: LivelinessSampleCell<R>,
    /// R311lo — RAII disarm flag. [`Self::undeclare`] runs the teardown
    /// once and clears this so the natural [`Drop`] frees the owned
    /// fields (keyexpr String, the Session Arc clone, the cell Arc)
    /// instead of the prior `mem::forget(self)` leaking them, and so no
    /// duplicate `Interest(Final)` is emitted. `true` at construction;
    /// `false` once teardown has run.
    pub(super) armed: bool,
}

/// R311lg — the type-erased user callback a deferred liveliness
/// subscriber's cell holds: erased at registration so the
/// [`LivelinessSubscriber`] handle has a nameable cell type (the
/// [`DeclListener`] / [`MatchingListener`] convention).
#[cfg(feature = "liveliness-subscriber")]
pub(super) type BoxedLivelinessSampleCallback =
    Box<dyn FnMut(LivelinessSample<'_>) + Send + 'static>;

/// R311lg — the per-subscriber deferred-fire cell (take-call-restore
/// with the lossless backlog; see [`wz_session_core::deferred_fire`]).
/// The registry-installed staging sink fires against it;
/// [`LivelinessSubscriber::undeclare`] / `Drop` kill it so a
/// staged-but-undrained sample is suppressed and self-undeclare from
/// inside the callback is safe.
#[cfg(feature = "liveliness-subscriber")]
pub(super) type LivelinessSampleCell<R> =
    wz_session_core::deferred_fire::DeferredListenerCell<R, BoxedLivelinessSampleCallback>;

impl<R: SessionRuntime, T: TimeSource, Tp: TransportState<R, T>> Session<R, T, Tp> {
    /// R311lg — build the deferred cell + the staging sink one
    /// `declare_liveliness_subscriber{_aliased}` call installs in the
    /// registry: the sink copies the borrowed [`LivelinessSample`] out
    /// to its owned fields (a deferred fire outlives the dispatch
    /// borrow) and stages one queue job per sample; the job
    /// reconstructs the borrowed sample over the owned copy when it
    /// invokes the user callback OUTSIDE the observer lock. The
    /// callback signature is unchanged — deferral is invisible at the
    /// type level.
    #[cfg(feature = "liveliness-subscriber")]
    pub(super) fn deferred_liveliness_sample_sink(
        &self,
        callback: impl FnMut(LivelinessSample<'_>) + Send + 'static,
    ) -> (LivelinessSampleCell<R>, BoxedLivelinessSampleSink) {
        let erased: BoxedLivelinessSampleCallback = Box::new(callback);
        let cell: LivelinessSampleCell<R> =
            wz_session_core::deferred_fire::DeferredListenerCell::new(erased);
        let queue = self.fires.clone();
        let cell_for_sink = cell.clone();
        let sink = BoxedLivelinessSampleSink::new(move |sample: LivelinessSample<'_>| {
            let kind = sample.kind;
            let keyexpr = sample.keyexpr.to_string();
            let token_id = sample.token_id;
            let cell = cell_for_sink.clone();
            cell.stage(&queue, move |cb| {
                cb(LivelinessSample {
                    kind,
                    keyexpr: &keyexpr,
                    token_id,
                })
            });
        });
        (cell, sink)
    }
}

impl<R: SessionRuntime, T: TimeSource> LivelinessSubscriber<R, T> {
    /// The stable interest id allocated at declare time by
    /// [`crate::session_glue::SessionLinkActions::alloc_next_interest_id`].
    /// Exposed for diagnostics; callers should not rely on the exact
    /// value across runs since the counter is session-scoped +
    /// Relaxed ordering.
    pub fn interest_id(&self) -> u64 {
        self.interest_id
    }

    /// The keyexpr pattern the subscriber was declared on. Useful
    /// for debug logging and matching the handle back to its
    /// originating call site.
    pub fn keyexpr(&self) -> &str {
        &self.keyexpr
    }

    /// Borrow the declared options.
    pub fn options(&self) -> &LivelinessSubscriberOptions {
        &self.options
    }

    /// `true` when the subscriber requested `history = true` AND the
    /// peer has signaled history-complete by emitting its terminating
    /// `Declare(DeclFinal)` for our `interest_id`. Returns `false` for a
    /// `history = false` subscriber (no replay was requested → the
    /// flag is meaningless and stays `false`) and for a
    /// history-enabled subscriber that has not yet observed its
    /// matching `Declare(DeclFinal)`.
    ///
    /// Mirrors zenoh-pico's `_z_interest_process_declare_final`
    /// post-condition (`vendor/zenoh-pico/src/session/interest.c:508`):
    /// the `DeclFinal` arrival marks the subscription's historical
    /// replay complete; subsequent `Decl*Token` records arrive as new
    /// (future) events. (R311xx corrected this from the no-op
    /// `_z_interest_process_interest_final` at interest.c:524 — the
    /// wrong terminator, which is why completion never fired before.)
    pub fn history_complete(&self) -> bool {
        // R311dh — observer access via R::with_mutex_mut closure form.
        // Per-profile poison-recovery lives inside the runtime impl; the
        // pre-R311dh code returned `false` on poisoned-lock via the
        // `.unwrap_or(false)` arm. The closure form propagates the
        // recovered guard so the inner closure always sees an exclusive
        // `&mut ApplicationLayerObserver` borrow.
        //
        // R311ek — the `observer.liveliness_subscribers` slot exists only
        // under `liveliness-subscriber`; on the feature-OFF build the
        // handle can never be constructed (`declare_liveliness_subscriber`
        // returns `Err(FeatureDisabled)`), so this dead-but-compiled path
        // returns the `false` default (signature-stability).
        #[cfg(feature = "liveliness-subscriber")]
        {
            R::with_mutex_mut(&self.session.observer, |observer| {
                observer.read_app(|app| {
                    app.liveliness_subscribers
                        .history_complete(self.interest_id)
                })
            })
        }
        #[cfg(not(feature = "liveliness-subscriber"))]
        {
            false
        }
    }

    /// Explicitly retract this liveliness subscriber. Emits
    /// `Interest(Final)` on the outbound link exactly once (R311lo
    /// disarm-flag teardown) and frees the owned fields rather than
    /// `mem::forget` leaking them. Mirror of
    /// [`LivelinessToken::undeclare`].
    pub fn undeclare(mut self) {
        self.teardown();
    }

    /// R2369 — run this subscriber in the BACKGROUND: it keeps delivering
    /// until the session is dropped, and no handle is returned to retract it.
    ///
    /// zenoh's own form and its own words — "Make subscriber run in background
    /// until the session is closed. The background builder doesn't return a
    /// `Subscriber` object anymore"
    /// (`zenoh/src/api/builders/liveliness.rs` @ `pub fn background`); pico
    /// spells it `z_liveliness_declare_background_subscriber`.
    ///
    /// It is the RAII disarm and nothing else, which is why it can be one
    /// line: clearing `armed` is exactly "do not run `teardown`", and teardown
    /// is the whole of what a
    /// retraction means here — kill the deferred cell, unregister the local
    /// slot, emit `Interest(Final)`, prune the replay cache. Suppress all four
    /// and the subscriber is simply still declared, on both sides of the wire.
    ///
    /// Dropping the handle afterwards is not a leak, and that is a property of
    /// R311lo rather than a claim made here: the disarmed `Drop` frees the
    /// handle's owned fields (the keyexpr `String`, the `Session` clone, the
    /// cell `Arc`) instead of the `mem::forget(self)` this type used before.
    /// The registry holds its own clone of the cell, so delivery is unaffected
    /// by the handle going away — which is the same reason `teardown` has to
    /// call `cell.kill()` explicitly rather than relying on the drop.
    pub fn background(mut self) {
        self.armed = false;
    }

    /// R311lo — shared teardown for [`Self::undeclare`] + [`Drop`], the
    /// single source of the kill-then-unregister-then-final discipline
    /// (R280/R311lg previously kept the two bodies in lock-step by
    /// hand). Idempotent via `armed`: the first caller kills the
    /// deferred cell FIRST (so a sample staged before this call but not
    /// yet drained is suppressed — the callback never observes a
    /// post-undeclare sample), unregisters the local slot so a racing
    /// inbound dispatch sees no slot, emits `Interest(Final)` so the
    /// peer drops its end, and disarms; a second call is a no-op (no
    /// duplicate wire frame). R311ek — the registry slot exists only
    /// under `liveliness-subscriber`; `send_interest_final` is
    /// signature-stable so the wire-retract stays unconditional.
    /// Per-profile poison-recovery lives inside the `R::with_mutex_mut`
    /// impl.
    fn teardown(&mut self) {
        if !self.armed {
            return;
        }
        self.armed = false;
        #[cfg(feature = "liveliness-subscriber")]
        {
            self.cell.kill();
            R::with_mutex_mut(&self.session.observer, |observer| {
                observer.with_app(|app| app.liveliness_subscribers.unregister(self.interest_id));
            });
        }
        // R311mx (B5b-2b-4) — route the `Interest(Final)` emit through the
        // [`Session::send_network_message`] send seam (build_interest_final +
        // the Interest arm) instead of
        // `self.session.actions().send_interest_final`, then prune the
        // reconnect-replay cache session-side. F2 — no error channel; a
        // transport-down reject drops the emit exactly as the dead link would.
        // Gated `declare-interest` (the gate the prior `send_interest_final`
        // body used): the liveliness module is `transport-unicast`-gated but
        // NOT liveliness-subscriber-gated, so a transport-unicast build without
        // `declare-interest` still compiles this teardown.
        #[cfg(feature = "declare-interest")]
        {
            let interest = wz_session_core::interest_build::build_interest_final(self.interest_id);
            // R311nf — the handle owns a `Session<R, T, Unicast>`, so
            // `actions()` is the infallible unicast bundle borrow (a
            // LivelinessSubscriber cannot exist on a multicast session).
            //
            // The replay-cache entry is removed and the final sent as one step: an interest a
            // paced replay had not yet reached was never told to the peer, so no final is sent.
            let _ = self
                .session
                .actions()
                .retract_interest_recorded(self.interest_id, || {
                    self.session.send_network_message(
                        wz_session_core::network_message::NetworkMessage::Interest(interest),
                        /*reliable=*/ true,
                        /*express=*/ false,
                    )
                });
        }
        // R311mx — when `declare-interest` is off (⟹ `liveliness-subscriber`
        // off, so the block above is also cfg'd out) nothing else reads
        // `self.session` in such a build; mark the handle intentionally-unused
        // so the dead-field lint stays quiet (the LivelinessSubscriber struct
        // still compiles there even though it can never be constructed — same
        // shape as the LivelinessToken teardown, R311mw).
        #[cfg(not(feature = "declare-interest"))]
        let _ = &self.session;
    }
}

impl<R: SessionRuntime, T: TimeSource> Drop for LivelinessSubscriber<R, T> {
    fn drop(&mut self) {
        // R311lo — RAII teardown; disarmed after an explicit
        // `undeclare`, so this frees the owned fields without emitting a
        // duplicate Interest(Final).
        self.teardown();
    }
}

/// A liveliness subscriber's row in the application half its session reaches, apart from what
/// any link was asked for it ([`LivelinessSubscriberAnnouncement`]): the faces of one node that
/// share a half hold one row for a subscriber and ask each link on their own. Made by
/// [`Session::register_liveliness_subscriber_row`], under the id the node issued it.
///
/// A token's news reaches the row by its key, from whichever link it came; each link's
/// `Interest` is under the row's id, so a link's `DeclFinal` names the row and marks its
/// `history_complete`.
///
/// Dropping the row kills its callback cell first, so a sample staged and not yet drained is
/// suppressed, and then takes the row out of the table; it sends nothing. A holder drops the row
/// before the announcements made of it, so that no sample is delivered after the subscriber was
/// retracted from any link.
#[must_use = "a liveliness subscriber row is taken out of the table when it is dropped"]
#[non_exhaustive]
pub struct LivelinessSubscriberRow<R: SessionRuntime = TokioRuntime> {
    observer: Arc<<R as Runtime>::Mutex<ApplicationLayerObserver>>,
    id: wz_session_core::wire_id::EntityId,
    keyexpr: String,
    options: LivelinessSubscriberOptions,
    #[cfg(feature = "liveliness-subscriber")]
    cell: LivelinessSampleCell<R>,
}

impl<R: SessionRuntime> LivelinessSubscriberRow<R> {
    #[cfg(feature = "liveliness-subscriber")]
    pub(super) fn new(
        observer: Arc<<R as Runtime>::Mutex<ApplicationLayerObserver>>,
        id: wz_session_core::wire_id::EntityId,
        keyexpr: String,
        options: LivelinessSubscriberOptions,
        cell: LivelinessSampleCell<R>,
    ) -> Self {
        Self {
            observer,
            id,
            keyexpr,
            options,
            cell,
        }
    }

    /// The id the node issued the subscriber, which the table holds the row by.
    pub fn id(&self) -> wz_session_core::wire_id::EntityId {
        self.id
    }

    /// The pattern the row matches tokens with.
    pub fn keyexpr(&self) -> &str {
        &self.keyexpr
    }

    /// The options the row was registered with.
    pub fn options(&self) -> &LivelinessSubscriberOptions {
        &self.options
    }
}

impl<R: SessionRuntime> Drop for LivelinessSubscriberRow<R> {
    fn drop(&mut self) {
        #[cfg(feature = "liveliness-subscriber")]
        {
            self.cell.kill();
            R::with_mutex_mut(&*self.observer, |observer| {
                observer.with_app(|app| app.liveliness_subscribers.unregister(u64::from(self.id)));
            });
        }
        // No row is made without the feature; the field is read here as the table is above.
        #[cfg(not(feature = "liveliness-subscriber"))]
        let _ = &self.observer;
    }
}

/// What one link was asked for a [`LivelinessSubscriberRow`]: an `Interest` under the row's id,
/// whose drop sends the link its `Interest(Final)` and leaves the row registered. It
/// holds its session weakly: once the session is gone its peer has seen it close, which ended
/// the interest, and nothing is sent. Made by [`Session::announce_liveliness_subscriber_row`].
#[must_use = "a liveliness subscriber announcement ends its interest when it is dropped"]
#[non_exhaustive]
pub struct LivelinessSubscriberAnnouncement<
    R: SessionRuntime = TokioRuntime,
    T: TimeSource = TokioTime,
> {
    session: WeakSession<R, T, Unicast>,
    interest_id: u64,
}

impl<R: SessionRuntime, T: TimeSource> LivelinessSubscriberAnnouncement<R, T> {
    #[cfg(feature = "liveliness-subscriber")]
    pub(super) fn new(session: WeakSession<R, T, Unicast>, interest_id: u64) -> Self {
        Self {
            session,
            interest_id,
        }
    }

    /// The id of the `Interest` the link was sent, which the link's `DeclFinal` names.
    pub fn interest_id(&self) -> u64 {
        self.interest_id
    }
}

impl<R: SessionRuntime, T: TimeSource> Drop for LivelinessSubscriberAnnouncement<R, T> {
    fn drop(&mut self) {
        #[cfg(all(feature = "liveliness-subscriber", feature = "declare-interest"))]
        {
            let Some(session) = self.session.upgrade() else {
                return;
            };
            let interest = wz_session_core::interest_build::build_interest_final(self.interest_id);
            // As the subscriber's teardown: the replay-cache entry is removed and the final sent
            // as one step, and an interest a paced replay had not yet reached is sent no final.
            let _ = session
                .actions()
                .retract_interest_recorded(self.interest_id, || {
                    session.send_network_message(
                        wz_session_core::network_message::NetworkMessage::Interest(interest),
                        /*reliable=*/ true,
                        /*express=*/ false,
                    )
                });
        }
        // No announcement is made without the feature.
        #[cfg(not(all(feature = "liveliness-subscriber", feature = "declare-interest")))]
        let _ = (&self.session, self.interest_id);
    }
}

/// A liveliness subscriber on a MULTICAST session: the registry slot that hears the tokens the
/// group's members declare, and nothing on the wire.
///
/// What the group is told, and asked, is the caller's: a group carries no handshake and no
/// router, so whether this subscriber's `Interest` goes out (and its `Interest(Final)` when it
/// is retracted) depends on the ABI that declares it, as the other group declarations do
#[cfg_attr(
    feature = "codec-push",
    doc = "([`Session::ask`] and [`Session::ask_final`])."
)]
#[cfg_attr(
    not(feature = "codec-push"),
    doc = "(`Session::ask` and `Session::ask_final`, which a build with `codec-push` has; this one \
           cannot ask)."
)]
/// The handle therefore depends on the observer alone, as [`Subscriber`] does, and not on a
/// typed session.
///
/// The slot hears a member's token whether or not the member was asked: a member announces a
/// token to the group when it declares it, and the registry keeps the tokens of its peers, so a
/// subscriber declared with `history` is replayed the ones announced before it.
///
/// It exists where its maker does: only a multicast session declares one
/// ([`Session::declare_group_liveliness_subscriber`]).
#[cfg(all(feature = "transport-multicast", feature = "liveliness-subscriber"))]
pub struct GroupLivelinessSubscriber<R: SessionRuntime = TokioRuntime> {
    observer: Arc<<R as Runtime>::Mutex<ApplicationLayerObserver>>,
    interest_id: u64,
    keyexpr: String,
    /// The deferred-fire cell holding the user callback, as [`LivelinessSubscriber`]'s.
    cell: LivelinessSampleCell<R>,
    /// Cleared by [`Self::undeclare`] so the natural [`Drop`] does not retract twice.
    armed: bool,
}

#[cfg(all(feature = "transport-multicast", feature = "liveliness-subscriber"))]
impl<R: SessionRuntime> GroupLivelinessSubscriber<R> {
    /// The id the registry holds the slot by, which is the id of the `Interest` that asks the
    /// group for the tokens (the answer's `DeclFinal` names it).
    pub fn interest_id(&self) -> u64 {
        self.interest_id
    }

    /// The pattern the subscriber was declared on.
    pub fn keyexpr(&self) -> &str {
        &self.keyexpr
    }

    /// Retract the subscriber: the slot is killed first, so a sample staged and not yet drained
    /// is suppressed, and then unregistered. Idempotent.
    pub fn undeclare(mut self) {
        self.teardown();
    }

    fn teardown(&mut self) {
        if !self.armed {
            return;
        }
        self.armed = false;
        self.cell.kill();
        R::with_mutex_mut(&self.observer, |observer| {
            observer.with_app(|app| app.liveliness_subscribers.unregister(self.interest_id));
        });
    }
}

#[cfg(all(feature = "transport-multicast", feature = "liveliness-subscriber"))]
impl<R: SessionRuntime> Drop for GroupLivelinessSubscriber<R> {
    fn drop(&mut self) {
        self.teardown();
    }
}

#[cfg(all(feature = "transport-multicast", feature = "liveliness-subscriber"))]
impl<R: SessionRuntime, T: TimeSource> Session<R, T, Multicast> {
    /// Declare a liveliness subscriber on a MULTICAST session, under `interest_id`: registered
    /// in this session's registry, which hears the tokens the group's members declare and
    /// retract ([`Self::dispatch_multicast_iteration_event`]), and with `history` replayed
    /// the ones it already holds. It emits NO wire message, as [`Self::declare_subscriber`]
    /// emits none; asking the group is the caller's,
    #[cfg_attr(feature = "codec-push", doc = "by [`Self::ask`].")]
    #[cfg_attr(
        not(feature = "codec-push"),
        doc = "by `ask`, which a build with `codec-push` has."
    )]
    ///
    /// zenoh-pico does the same in this order: the replay of the tokens it holds, then the
    /// `Interest` (`vendor/zenoh-pico/src/net/liveliness.c` @
    /// `_z_liveliness_subscription_trigger_history(`).
    ///
    /// `interest_id` is the caller's for the reason `ask`'s is: the group's interests share one
    /// id space with the caller's other entities, which only the caller sees.
    ///
    /// A subscriber the session's table refuses (`MAX_LIVELINESS_SUBSCRIPTIONS`, as its creator
    /// stated it, or the fixed table's capacity) is returned as that refusal.
    pub fn declare_group_liveliness_subscriber(
        &self,
        interest_id: u64,
        keyexpr: impl Into<String>,
        options: LivelinessSubscriberOptions,
        callback: impl FnMut(LivelinessSample<'_>) + Send + 'static,
    ) -> Result<GroupLivelinessSubscriber<R>, RegisterError> {
        let keyexpr = keyexpr.into();
        let history = options.effective_history();
        let (cell, sink) = self.deferred_liveliness_sample_sink(callback);
        R::with_mutex_mut(&self.observer, |observer| {
            observer.with_parts(|app, face| {
                app.liveliness_subscribers.register(
                    face.remote.tokens(),
                    interest_id,
                    &keyexpr,
                    history,
                    sink,
                )
            })
        })?;
        Ok(GroupLivelinessSubscriber {
            observer: self.observer.clone(),
            interest_id,
            keyexpr,
            cell,
            armed: true,
        })
    }
}

/// R282 / R283 — typed error returned by
/// [`Session::declare_liveliness_subscriber_aliased`]. Two variants
/// cover the two declare-time pre-conditions:
///
/// - [`Self::UnknownMapping`] (R282) — the aliased mapping id is not
///   present in the outbound mapping table; resolution would emit a
///   wire frame the peer cannot decode.
/// - [`Self::NotEstablished`] (R283) — the session-FSM has not yet
///   entered `Established`; an outbound `Interest` emit before
///   handshake completion is silently discarded by the peer
///   (no `remote-interests` table entry yet).
///
/// Variant ordering at the call site is: `UnknownMapping` checked
/// first (mapping resolution is FSM-state-independent and cheaper),
/// then `NotEstablished`. So a pre-Established call with an unknown
/// mapping returns `UnknownMapping`, not `NotEstablished` — the
/// caller fixes the bug-class error before retrying the
/// session-state-dependent retry loop.
///
/// Mirror of [`SubscribeAliasError`] / [`QueryableAliasError`] /
/// [`QueryAliasError`] / [`PublishAliasError`] /
/// [`LivelinessAliasError`] on the liveliness subscriber side, plus
/// the R283 `NotEstablished` extension. The sibling errors do not yet
/// carry the `NotEstablished` variant — uniform extension to the rest
/// of the declare_* surface is a future-round carry (see
/// [`Session::declare_liveliness_subscriber`] doc-comment on the
/// asymmetric gate).
///
/// R311q — type-ungated + [`Self::FeatureDisabled`] variant added.
/// The enum is always defined so the
/// `Session::declare_liveliness_subscriber{_aliased}` Result-form
/// signature compiles regardless of feature state; a feature-OFF call
/// returns `Err(FeatureDisabled)` so caller code can branch on it
/// uniformly. Mirrors the `FeatureDisabled` variant pattern already
/// established on other declare_* AliasError families during the
/// R311 signature-stability sweep.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LivelinessSubscriberAliasError {
    /// R282 — no prior `send_declare_keyexpr` registered this id on
    /// the outbound mapping table (or a later `send_undeclare_kexpr`
    /// retracted it before the declare_liveliness_subscriber_aliased
    /// call).
    UnknownMapping(wz_session_core::wire_id::ExprId),
    /// R283 — the session-FSM has not yet entered `Established`. The
    /// outbound `Interest` frame would be emitted into a session that
    /// is mid-handshake (InitSyn / InitAck / OpenSyn / OpenAck) and
    /// the peer would discard it (no `remote-interests` table entry
    /// yet). Caller should wait for
    /// `crate::Session::is_established` (or the equivalent
    /// session-level signal in higher-tier wrappers) to flip to
    /// `true` before retrying the declare. Mirrors zenoh-pico's
    /// implicit "declare AFTER z_open returns Z_OK" sequencing
    /// contract.
    NotEstablished,
    /// R311q — the `liveliness-subscriber` feature is OFF at compile
    /// time. Returned by both
    /// [`Session::declare_liveliness_subscriber`] and
    /// [`Session::declare_liveliness_subscriber_aliased`] when the
    /// build elides the wire-emit + observer-dispatch path. Caller
    /// must feature-detect at the consumer-crate level (e.g. via a
    /// `#[cfg]` branch on the same feature) before relying on a
    /// liveliness subscription; the registry-side dispatch is also
    /// disabled so no callback would ever fire even if a stub handle
    /// were constructed.
    FeatureDisabled,
    /// W3 (SCE pin 7a94d084a) — the resolved keyexpr exceeded the
    /// declared bounded-codec capacity (`MAX_KEYEXPR_BYTES`) while
    /// being copied into the no-alloc owned `Interest` mirror, so no
    /// wire bytes were emitted. Semantic projection of the codec-layer
    /// reject.
    ExceedsCapacity,
    /// B5b-2b (R311nc) — an aliased liveliness-subscriber declare was
    /// attempted on a session whose transport is not unicast. The interest
    /// declare path needs the per-peer `SessionLinkActions` handshake
    /// bundle (and the outbound mapping table the alias resolves against),
    /// which a multicast session has no analogue of; the
    /// `Session::actions()` projection rejects with
    /// `SendWireError::UnsupportedVariant`. Distinct from `NotEstablished`
    /// (a unicast session still mid-handshake — that one resolves; this
    /// one never will on multicast). No wire bytes were emitted.
    RequiresUnicast,
    /// R2238 (open-debt item 580) — the session's fragment TX budget ran out
    /// while this Interest's chain was being emitted, so it was abandoned.
    /// Unlike every variant above, wire bytes MAY have been emitted (followed
    /// by a `0x3 Drop` stop fragment); retry once the budget is refilled.
    FragmentChainAbandoned,
    /// The session has handed out every `u32` interest id
    /// (`commons/zenoh-protocol/src/network/interest.rs` @
    /// `pub type InterestId = u32;`), so nothing was registered and the
    /// Interest was not emitted rather than carry an id a standing Interest
    /// may still hold.
    IdsExhausted,
    /// The Interest may be dropped, another sender held its conduit, and the session's queue
    /// profile drops it at once (`SendWireError::HeldConduit`). The Interest was not emitted.
    HeldConduit,
    /// The session's liveliness-subscriber table refused the subscriber
    /// ([`RegisterError`]): it holds the quota its creator stated
    /// (`MAX_LIVELINESS_SUBSCRIPTIONS`) or its capacity, or the keyexpr is past
    /// the fixed table's bound. Nothing was registered and the Interest was
    /// not emitted.
    Refused(RegisterError),
}

impl std::fmt::Display for LivelinessSubscriberAliasError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LivelinessSubscriberAliasError::UnknownMapping(id) => write!(
                f,
                "LivelinessSubscriberAliasError: mapping id {id} not present in outbound table; \
                 call SessionLinkActions::send_declare_keyexpr({id}, …) first"
            ),
            LivelinessSubscriberAliasError::NotEstablished => write!(
                f,
                "LivelinessSubscriberAliasError: session-FSM not yet Established; \
                 wait for Session::is_established() to flip to true (or for the \
                 session-layer Established signal) before retrying the declare"
            ),
            LivelinessSubscriberAliasError::FeatureDisabled => write!(
                f,
                "LivelinessSubscriberAliasError: liveliness-subscriber feature is OFF at \
                 compile time; the wire-emit and observer-dispatch paths are elided, \
                 so no subscription can be established on this build"
            ),
            LivelinessSubscriberAliasError::ExceedsCapacity => write!(
                f,
                "LivelinessSubscriberAliasError: keyexpr exceeded the declared codec \
                 capacity (MAX_KEYEXPR_BYTES); the Interest was not emitted"
            ),
            LivelinessSubscriberAliasError::RequiresUnicast => write!(
                f,
                "LivelinessSubscriberAliasError: aliased liveliness-subscriber declare \
                 requires a unicast transport; this session holds a multicast transport \
                 (no interest handshake bundle / outbound mapping table); the Interest \
                 was not emitted"
            ),
            LivelinessSubscriberAliasError::FragmentChainAbandoned => write!(
                f,
                "LivelinessSubscriberAliasError: the session's fragment TX budget \
                 ran out while emitting this Interest's chain, so it was abandoned \
                 (a 0x3 Drop stop fragment followed any fragments already sent); \
                 retry once the budget is refilled"
            ),
            LivelinessSubscriberAliasError::IdsExhausted => write!(
                f,
                "LivelinessSubscriberAliasError: the session has handed out every \
                 32-bit interest id; the Interest was not emitted"
            ),
            LivelinessSubscriberAliasError::HeldConduit => write!(
                f,
                "LivelinessSubscriberAliasError: another sender held this droppable \
                 Interest's conduit and the queue profile drops it at once; the \
                 Interest was not emitted"
            ),
            LivelinessSubscriberAliasError::Refused(refusal) => write!(
                f,
                "LivelinessSubscriberAliasError: the session refused the subscriber: \
                 {refusal}; the Interest was not emitted"
            ),
        }
    }
}

impl std::error::Error for LivelinessSubscriberAliasError {}

impl From<SendWireError> for LivelinessSubscriberAliasError {
    fn from(e: SendWireError) -> Self {
        match e {
            SendWireError::Codec(_) => LivelinessSubscriberAliasError::ExceedsCapacity,
            SendWireError::FeatureDisabled => LivelinessSubscriberAliasError::FeatureDisabled,
            // F2 — the reconnect window IS a not-yet-(re)Established
            // session; the existing variant names the same contract.
            SendWireError::TransportUnavailable => LivelinessSubscriberAliasError::NotEstablished,
            SendWireError::UnsupportedVariant => LivelinessSubscriberAliasError::RequiresUnicast,
            // Both mean "too large to send; no wire bytes emitted" — one
            // bound is the codec's, the other the reassembly slot's.
            SendWireError::ExceedsReassemblyCap => LivelinessSubscriberAliasError::ExceedsCapacity,
            // R2238 — NOT folded in above: that pair's shared claim includes
            // "no wire bytes emitted", which this one breaks.
            SendWireError::FragmentTxBudgetExhausted => {
                LivelinessSubscriberAliasError::FragmentChainAbandoned
            }
            SendWireError::HeldConduit => LivelinessSubscriberAliasError::HeldConduit,
            // An Interest its link did not take within its deadline, the session kept: the
            // transport did not take it now, as above.
            SendWireError::Expired => LivelinessSubscriberAliasError::NotEstablished,
            // Answered by a link's egress gate, which no session of this engine installs.
            SendWireError::EgressRefused => LivelinessSubscriberAliasError::NotEstablished,
            // Answered of a liveliness get alone, never of a subscriber's Interest.
            SendWireError::NotCarried => LivelinessSubscriberAliasError::NotEstablished,
            // A link that refuses a frame it lends no slot for exists only in a lend-only build,
            // which this crate refuses to be built in (`lib.rs`): the arm keeps the match whole
            // there, so the refusal stays the one error such a build reports.
            #[allow(unreachable_patterns)]
            _ => LivelinessSubscriberAliasError::ExceedsCapacity,
        }
    }
}

#[cfg(all(test, feature = "liveliness-subscriber"))]
mod effective_history_tests {
    use super::LivelinessSubscriberOptions;

    /// R311y1 — assert the `liveliness-history` per-call gate via the
    /// `effective_history` SSOT in BOTH feature arms: ON honors the
    /// requested `history`, OFF forces `false` (future-only) regardless of
    /// the field. The OFF assertion is exercised by the CI Layer C1ai
    /// `liveliness-history`-OFF cargo-test lane (the gap the prior
    /// clippy-only lane left); the ON assertion runs in the default
    /// (feature-ON) test build.
    #[test]
    fn effective_history_honors_the_feature_gate() {
        let opts = LivelinessSubscriberOptions::default().with_history(true);
        #[cfg(feature = "liveliness-history")]
        assert!(
            opts.effective_history(),
            "liveliness-history ON: the requested history=true must be honored",
        );
        #[cfg(not(feature = "liveliness-history"))]
        assert!(
            !opts.effective_history(),
            "liveliness-history OFF: history must be forced false (future-only)",
        );
    }
}
