// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Session-FSM ↔ LinkDriver glue with real codec-driven wire bytes.
//!
//! R57 entry. The R54 baseline used literal placeholder bytes
//! (`b"INIT_SYN"`, `b"OPEN_SYN"`, …) for the 7 outbound link calls;
//! the placeholder pattern was an explicit hack flagged in R56's
//! self-review. R57 swaps every outbound to the real wz-codecs
//! encode path:
//!
//! - `send_init_syn` / `send_init_ack_with_cookie` build a
//!   `wz_codecs::init_body::InitBody` and prepend the
//!   `_Z_MID_T_INIT` transport-message header byte plus the
//!   parent.S / parent.A flag pattern from
//!   `vendor/zenoh-pico/include/zenoh-pico/protocol/definitions/transport.h`.
//! - `send_open_syn` / `send_open_ack` build a
//!   `wz_codecs::open_body::OpenBody` with the lease + initial_sn
//!   carrier and the `_Z_FLAG_T_OPEN_A` / `_Z_FLAG_T_OPEN_T`
//!   discriminators.
//! - `send_close_frame_with_reason` builds a
//!   `wz_codecs::close::Close` (single reason byte) and prepends
//!   `_Z_MID_T_CLOSE | _Z_FLAG_T_CLOSE_S` for a graceful session
//!   close (vs. link-only close).
//!
//! Production-correctness sourcing. The codec output is verified
//! byte-identical against zenoh-pico's own `_z_init_encode` /
//! `_z_open_encode` / `_z_close_encode` by the Layer 3 wire-interop
//! tests (`crates/wz-integration-tests/tests/layer3_{init_body,open_body,close}.rs`).
//! Re-using those codecs here therefore inherits the same byte-equiv
//! guarantee — `dispatch_script("send_init_syn")` now produces the
//! exact bytes a zenoh-pico peer would generate from the equivalent
//! `_z_t_msg_init_t` input.
//!
//! Field values flow through `SessionInitParams`. A production
//! caller supplies the per-deploy zid / whatami / version /
//! seq_num_res / req_id_res / batch_size / lease / initial_sn from
//! `deploy.yaml` (the source of truth per
//! `docs/wire-spec-subset.md` §4.4 + ARCHITECTURE.md §3.5);
//! integration tests pass fixed values so the wire bytes are
//! reproducible.
//!
//! Cookie material is supplied by the caller. R57 ships the cookie
//! handling as a "caller-owned bytes" interface — the
//! `SessionInitParams::cookie` field carries whatever the
//! `Accepting` side wants to sign and the `Established`-side
//! initiator echoes. The HMAC-SHA256 generation per RFC §5.M is
//! the consumer's responsibility (production callers compose
//! `sce_intrinsics_runtime::hmac_sha256` with a deploy-supplied
//! secret); the integration test uses a fixed 8-byte cookie so
//! the assertion against zenoh-pico's reference is deterministic.

// R311di-pre-d — Mutex direct ref routes through wz_runtime_tokio::sync::Mutex
// (R311y alias = `pub type Mutex<T> = std::sync::Mutex<T>;`), uniformising
// the migration path with the rest of the wz-runtime-tokio src tree. The
// eventual SessionState<R: Runtime> reparam at R311di proper will lift these
// field types to R::Mutex<T> via the GAT (declared on the Runtime trait via
// R311ar). Arc stays on std::sync::Arc for now — std::sync::Arc and
// alloc::sync::Arc are the same type, and the zero-cost relabel is deferred
// to R311di proper where the file moves to wz-session-core (no_std + alloc)
// and the import line becomes `use alloc::sync::Arc;`.
use std::pin::Pin;
use std::sync::Arc;

use crate::sync::Mutex;

// R311ei — the HMAC-SHA256 cookie primitive + SigningKey newtype moved
// to wz-session-core::signing_key; only the OS-entropy constructor stays
// here (as a free fn), so this crate keeps just the `Zeroizing` wrapper +
// `getrandom` deps (hmac / sha2 moved out with the primitive).
use zeroize::Zeroizing;

// R311il — the engine-free session FSM's generated host-action trait.
// Aliased so the trait name does not collide with host-side identifiers;
// the `SessionActionsBinding` newtype below carries the impl (the orphan
// rule forbids impl'ing the foreign trait on `Arc<SessionLinkActions>`
// directly). The state/event enums + `SessionFsmUnicastPolicy<A>` are
// reached via the `crate::session_fsm_unicast` re-export (lib.rs) of the
// runtime-agnostic `wz_session_core::session_fsm_unicast` codegen.
use crate::session_fsm_unicast::SessionFsmUnicastMachine;
use wz_session_core::session_timeouts::HandshakeDeadlineTracker;
// Re-exported: `drive_session_until_terminal` takes `&SessionTimeouts`, so
// consumers that drive a session (wz-ap-demo) reach the
// type through this crate's session API without a direct wz-session-core dep.
pub use wz_session_core::session_timeouts::SessionTimeouts;

// chunk-5 — the outbound encoders that consumed CodecError / ExtZint /
// the `*Owned` codec mirrors (encode_init_with_role / encode_open_with_role
// / send_declare / send_response + the build_* helpers) moved with the
// `SessionLinkActions` impls to wz-session-core::session_actions, so those
// codec imports leave session_glue with them. The remaining session_glue
// surface (drive loop + lease/reassembly helpers + new_session_engine) does
// not name the codec owned types directly.
// `SessionRuntime` (imported below) extends `wz_runtime_core::Runtime`, so
// the `R::new_mutex` / `R::with_mutex_mut` calls in the generic
// `SessionLinkActions` impls resolve through the supertrait — no direct
// `Runtime` import is needed once the concrete `new` (Stage 2c) delegates
// to `new_generic` and stops calling `TokioRuntime::new_mutex` directly.
use wz_runtime_core::TimeSource;

use crate::runtime_impl::{TokioRuntime, TokioTime};

use crate::runtime_pool::block_in_place_on;
use crate::{LinkDriver, Reliability, TxFrame};

// R311ei — SigningKey + SigningKeyTooShort + the HMAC-SHA256 cookie
// primitive generate_cookie_hmac_sha256 moved to
// wz-session-core::signing_key (runtime-agnostic crypto/value
// construction). Re-exported so the crate::session_glue::{SigningKey,
// SigningKeyTooShort, generate_cookie_hmac_sha256} callsites
// (SessionInitParams.cookie_signing_key, the Accepting-side InitAck
// cookie path, wz-ap-demo, and the session_fsm_* tests) resolve
// unchanged across the reorg.
pub use wz_session_core::signing_key::{
    generate_cookie_hmac_sha256, SigningKey, SigningKeyTooShort,
};
// R311y820 — the §2.5 port travels with the key it now draws. Re-exported here
// rather than left to callers to reach through `wz_session_core` because every
// consumer of `SigningKey::from_entropy` on this profile already names this
// module for `SessionInitParams`, and a caller forced onto two crate paths for
// one construction is how the AP demo ended up writing a literal instead.
pub use wz_session_core::entropy::{EntropySource, EntropyUnavailable};
// R2769 — the accept COOKIE travels with the key that authenticates it, for
// the reason the note above gives about two crate paths for one
// construction. A consumer that reads an InitAck's cookie needs the decoder
// to get anything out of it, and the accepting-path tests are the first such
// consumer; `generate_cookie_hmac_sha256` above is no longer what the
// acceptor mints, though it stays exported because the initiator-side and
// key-separation tests still measure the primitive itself.
pub use wz_session_core::accept_cookie::{
    decode_accept_cookie, encode_accept_cookie, AcceptCookieState, CookieError,
    MultilinkAcceptState,
};
// The per-extension states the cookie is made of. Exported with it because a
// caller that builds an `AcceptCookieState` cannot name its members without
// them, which is the two-crate-paths problem the note above already refuses.
pub use wz_session_core::accept_state::{
    AcceptState, AuthAcceptState, CompressionAcceptState, LowlatencyAcceptState,
    NegotiatedExtensions, PatchAcceptState, QosAcceptState, RegionAcceptState, ShmAcceptState,
};

/// R69 / R311ei — construct a `SigningKey` from OS-backed cryptographic
/// entropy. Pulls 32 bytes from `getrandom::getrandom` (Linux
/// `getrandom(2)` fallback to `/dev/urandom`; macOS `getentropy`) — the
/// RustCrypto-ecosystem standard for AP-side secret-key material. Length
/// is fixed at 32 so the result always satisfies the `>= 32` invariant
/// the [`SigningKey::new`] constructor enforces.
///
/// The fallible surface returns `getrandom::Error` so a deploy that runs
/// in a sandbox without entropy access (e.g. container without
/// `/dev/urandom`) sees a typed error rather than a panic.
///
/// **Why a free fn, not `SigningKey::new_random`.** `getrandom` has no
/// bare-metal backend (thumbv6m-none-eabi et al.), so it cannot live in
/// the MCU-cross-compiled `wz-session-core` crate where `SigningKey` now
/// lives. The orphan rule forbids defining an inherent method on
/// `SigningKey` from this crate, so the former `new_random` inherent
/// method is demoted to this free function (R311ei). The MCU sibling
/// sources entropy via `sce_intrinsics_runtime::rng` per the §5.I
/// intrinsics tier instead.
pub fn signing_key_from_os_entropy() -> Result<SigningKey, getrandom::Error> {
    let mut buf = Zeroizing::new(vec![0u8; 32]);
    getrandom::getrandom(buf.as_mut_slice())?;
    // SigningKey::new re-wraps the bytes in its own Zeroizing; 32 bytes
    // always satisfies the >= 32 length contract, so the construct is
    // infallible here. std::mem::take leaves the source wrapper zeroed.
    Ok(SigningKey::new(std::mem::take(&mut *buf))
        .expect("32-byte entropy buffer always satisfies the >= 32 length contract"))
}

// The AP profile's entropy source is defined beside the profile's `SessionRuntime` binding,
// which names it as the session's `EntropyDraw` in every build whose session core declares
// that item, `transport-unicast` or not; this module is `transport-unicast`'s.
pub use crate::runtime_impl::OsEntropy;

// R311dl — the wire_const re-import moved into the test module: after the
// outbound builders (push/declare/interest/handshake) hoisted to
// wz-session-core, the only remaining session_glue references to
// wire_const::* are the builder coverage tests.

// R311ej — SessionInitParams moved to wz-session-core::session_init_params
// (pure owned value type, no codec coupling; unblocked by R311ei moving
// SigningKey there). Re-exported so the crate::session_glue::SessionInitParams
// callsites (SessionLinkActions::params field, session.rs, wz-ap-demo,
// the fixture_session_init_params test-support builder) resolve
// unchanged. DP3 leaf.
/// The type of [`TxQueueConf::allocation`], so a caller that fills the queue's configuration
/// names it where it names the configuration.
pub use wz_session_core::link::QueueAllocation;
/// The namespace a session is made in ([`new_session_actions_made_in`]).
pub use wz_session_core::session_actions::MadeIn;
/// The type of [`TxQueueConf::held_drop`], named where the configuration is.
pub use wz_session_core::session_init_params::HeldDrop;
pub use wz_session_core::session_init_params::SessionInitParams;
/// Why [`TxQueueConf::validate`] refuses a queue, named where the configuration is, for a
/// caller that fills one from its own input and reports the refusal in its own words.
pub use wz_session_core::session_init_params::TxQueueConfError;
/// R2924 — the outbound queue configuration a [`SessionInitParams`] carries.
pub use wz_session_core::session_init_params::{
    KeepAliveConf, LinkRxConf, TxQueueConf, WiderInitAckBatch,
};
/// The type of [`SessionInitParams::zid`], named where the bundle is.
pub use wz_session_core::session_zid::{SessionZid, ZidError};
// Re-exported alongside `SessionInitParams` so a caller naming the param
// bundle also names its `whatami` field type from one place.
pub use wz_session_core::WhatAmI;

// R311ed — CloseReason moved to wz-session-core::close_reason (a
// runtime-agnostic byte-valued discriminator, sibling of Reliability /
// qos). Re-exported so the `crate::session_glue::CloseReason` callsites
// (SessionLinkActions::send_close_with_reason, the Close codec tests,
// and wz-ap-demo::teardown) resolve unchanged. The wire encode
// (`reason as u8`) stays below next to the Close codec path. DP3 leaf.
pub use wz_session_core::close_reason::CloseReason;

// R311ef — ActionTrace moved to wz-session-core::action_trace (a pure
// no_std/no_alloc counter bag, sibling of qos / close_reason). The live
// `trace: R::Mutex<ActionTrace>` slot + the `trace_snapshot` accessor
// stay below (runtime-bound). Re-exported so the
// `crate::session_glue::ActionTrace` callsites resolve unchanged. DP3 leaf.
pub use wz_session_core::action_trace::ActionTrace;

// BoxedLinkDriver trait moved to wz-session-core::link (shared link-write
// seam for the tokio AP + lwIP MCU profiles). Re-exported so the
// TokioLinkDriverAdapter / UdpWriteDriver / TcpWriteDriver impls + external
// callers keep naming crate::session_glue::BoxedLinkDriver.
pub use wz_session_core::link::{BoxedLinkDriver, CloseWait};
// R2371 — the driver-level drop hook. Re-exported alongside the trait because a
// downstream that implements `BoxedLinkDriver` through this facade needs the
// outcome type to name its return.
pub use wz_session_core::link::{LinkDropCause, LinkSendOutcome};
// R2259 (open-debt item 593) — the two link facts the C link-events plane
// reports, beside the trait that produces them. `routing_policy` also
// re-exports `InterceptorLink`, but it is a ROUTING module and a consumer that
// needs the link's protocol has no business depending on the routing tier; the
// pair belongs where `BoxedLinkDriver::link_ends` is named.
// R2794 — plus `LinkKind`, which is what the C plane actually reads: its
// streamed and reliability answers are the link's own, not the rule protocol.
pub use wz_session_core::link::{InterceptorLink, LinkEndpoints, LinkKind, LinkSubject};
// chunk-5 — `SessionRuntime` (the runtime-tier extension owning `R::LinkSink`)
// is named only by the `SessionLinkActions` impls, which moved to
// wz-session-core::session_actions; the import left session_glue with them.

/// Tokio multi-thread runtime adapter for a `LinkDriver`
/// implementation.
///
/// Each blocking call crosses into the runtime through
/// [`block_in_place_on`], the bridge
/// [`WzRuntime::block_in_place`](crate::runtime_pool::WzRuntime::block_in_place)
/// is, so a script action fired on a runtime worker releases that worker
/// rather than nesting a runtime inside it, and the bridge's guards are the
/// ones every sync-over-async crossing in wz has.
pub struct TokioLinkDriverAdapter<D: LinkDriver + Send + 'static> {
    driver: Mutex<D>,
    handle: tokio::runtime::Handle,
}

impl<D: LinkDriver + Send + 'static> TokioLinkDriverAdapter<D> {
    /// Wrap a driver + Tokio handle. The handle MUST point at a
    /// multi-thread runtime; using a current-thread runtime here
    /// would deadlock on the first script-action dispatch because
    /// `block_on` from inside the runtime's own worker thread
    /// requires another worker to make progress. The constructor
    /// panics fast on a current-thread runtime so the misuse is
    /// caught at construction site, not at the first dispatch.
    pub fn new(driver: D, handle: tokio::runtime::Handle) -> Self {
        assert_eq!(
            handle.runtime_flavor(),
            tokio::runtime::RuntimeFlavor::MultiThread,
            "TokioLinkDriverAdapter requires a multi-thread runtime; \
             block_on on a current-thread runtime worker would deadlock"
        );
        Self {
            driver: Mutex::new(driver),
            handle,
        }
    }
}

impl<D: LinkDriver + Send + 'static> BoxedLinkDriver for TokioLinkDriverAdapter<D> {
    fn send_blocking(&self, bytes: &[u8], reliability: Reliability) -> LinkSendOutcome {
        let frame = TxFrame { bytes };
        let mut driver = self.driver.lock().unwrap();
        // R2371 — the async `LinkDriver::send` reports failure as an `Err`, and
        // a frame the driver could not accept never reaches the wire, which is
        // the same event `LinkSendOutcome::Dropped` names. `WriterGone` is the
        // honest cause here: this adapter cannot tell an oversize refusal from
        // any other driver error, and guessing `Oversize` would put a wrong
        // reason on a real drop.
        match block_in_place_on(&self.handle, driver.send(&frame, reliability)) {
            Ok(()) => LinkSendOutcome::Sent,
            Err(_) => LinkSendOutcome::Dropped(LinkDropCause::WriterGone),
        }
    }

    fn open_blocking(&self) {
        let mut driver = self.driver.lock().unwrap();
        let _ = block_in_place_on(&self.handle, driver.open());
    }

    fn close(&self, _: wz_session_core::link::CloseWait) {
        let mut driver = self.driver.lock().unwrap();
        let _ = block_in_place_on(&self.handle, driver.close());
    }
}

// R311ee — ExtChainRole moved to wz-session-core::ext_chain_role.
pub use wz_session_core::ext_chain_role::ExtChainRole;

// R311di-10 — SendDeclareError moved to wz-session-core::send_declare_error.
pub use wz_session_core::send_declare_error::SendDeclareError;

// W3 — shared typed reject for the non-DECLARE outbound wire-emit
// actions (push / request / interest).
pub use wz_session_core::send_wire_error::SendWireError;

// chunk-5 — the SessionLinkActions bundle + SessionActionsBinding newtype
// + the default Init patch-ext seed moved to
// wz-session-core::session_actions (the runtime-agnostic struct + every
// inherent impl + the engine-free SessionFsmUnicastActions trait impl), so
// the lwIP MCU profile composes the same session machinery. Re-exported so
// the crate::session_glue::{SessionLinkActions, SessionActionsBinding,
// default_init_patch_ext_entry} callsites (session.rs, session_open.rs,
// new_session_engine below, wz-ap-demo, the test fixtures) resolve
// unchanged. The concrete R = TokioRuntime constructor
// (new_session_actions) + the Engine-bound new_session_engine factory stay
// below (AP-only — they name tokio / sce-rust-runtime types).
/// Why a session told its peer nothing again (`SessionLinkActions::replay_declarations`), named
/// here so a facade over this crate can name it too.
pub use wz_session_core::reconnect::ReplayDeclarationsError;
pub use wz_session_core::session_actions::default_init_patch_ext_entry;
// chunk-5 — re-aliased with the AP default type params restored. The
// session-core struct dropped its `= TokioRuntime` / `= TokioTime` defaults
// (those names are foreign to the no_std core), so the AP shell
// re-introduces them here; every `crate::session_glue::SessionLinkActions`
// / `SessionActionsBinding` usage stays turbofish-free across the reorg.
pub type SessionLinkActions<R = TokioRuntime, T = TokioTime> =
    wz_session_core::session_actions::SessionLinkActions<R, T>;
pub type SessionActionsBinding<R = TokioRuntime, T = TokioTime> =
    wz_session_core::session_actions::SessionActionsBinding<R, T>;

// R311eg — PeerInitCaps + its from_init_body decoder moved to
// wz-session-core::peer_init_caps (pure no_std/no_alloc; the decoder is
// feature-independent since R311kl). Re-exported so the
// `crate::session_glue::PeerInitCaps` callsites (the
// inbound_peer_init_caps slot and the InitSyn dispatch arm) resolve
// unchanged. The live
// `R::Mutex<Option<PeerInitCaps>>` slot stays below (runtime-bound). DP3 leaf.
pub use wz_session_core::peer_init_caps::PeerInitCaps;

/// Why [`new_session_actions`] made no bundle over the link it was handed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionNotMade {
    /// The runtime had no room for the bundle.
    HeapRefused,
    /// An end of the link has a locator longer than the readers of a session's links hold
    /// ([`wz_session_core::link::LinkEnds::held_whole`]).
    LocatorTooLong(wz_session_core::link::LocatorTooLong),
    /// The session's `datagram-fragment-pacing` policy is on and its limits leave the burst or
    /// the gap unstated ([`wz_session_core::fragment_pacing::admit`]): its links would pace on a
    /// number nobody stated.
    FragmentPacing(wz_session_core::fragment_pacing::PacingUnstated),
}

impl From<wz_session_core::link::HeapRefused> for SessionNotMade {
    fn from(_: wz_session_core::link::HeapRefused) -> Self {
        Self::HeapRefused
    }
}

impl From<wz_session_core::link::LocatorTooLong> for SessionNotMade {
    fn from(refused: wz_session_core::link::LocatorTooLong) -> Self {
        Self::LocatorTooLong(refused)
    }
}

impl From<wz_session_core::fragment_pacing::PacingUnstated> for SessionNotMade {
    fn from(refused: wz_session_core::fragment_pacing::PacingUnstated) -> Self {
        Self::FragmentPacing(refused)
    }
}

/// chunk-5 — concrete `R = TokioRuntime` constructor for the session action
/// bundle. The struct + its generic `new_generic` factory now live in
/// `wz-session-core::session_actions`; an inherent `impl
/// SessionLinkActions<TokioRuntime, _>` cannot sit in this crate (orphan
/// rule — the type is foreign here), so the former `SessionLinkActions::new`
/// inherent method is demoted to this free fn (mirrors the
/// `signing_key_from_os_entropy` demotion at R311ei).
///
/// Production AP callers + the test fixtures call
/// `new_session_actions(driver, params, clock)`; a generic-`R` profile (the
/// lwIP MCU) calls `SessionLinkActions::new_generic` directly. `driver` is
/// the tokio `R::LinkSink` (`Arc<dyn BoxedLinkDriver + Send + Sync>`);
/// `clock` is the shared monotonic clock (R263 + R294) that
/// `drive_session_until_terminal` also receives, so the lease comparator's
/// `now_ms` and the recorded `keepalive_ms` / `established_ms` share an epoch.
///
/// The per-handshake COOKIE NONCE is not this seam's: every engine's binding holds the AP's one
/// source ([`OsEntropy`], [`new_session_engine`]) and draws it at each InitAck, so no accept
/// path can forget it.
///
/// [`SessionNotMade`] when the runtime has no room for the bundle, as every runtime answers
/// ([`wz_session_core::link::WrapsActions::wrap_actions`]), or when an end of `driver`'s link has
/// a locator past the build's bound, which no reader of the session's links could be told, or when
/// the session's `datagram-fragment-pacing` policy is on and its limits state no burst or no gap:
/// the open that asked is refused.
pub fn new_session_actions<T: TimeSource>(
    driver: Arc<dyn BoxedLinkDriver + Send + Sync>,
    params: SessionInitParams,
    clock: T,
) -> Result<Arc<SessionLinkActions<TokioRuntime, T>>, SessionNotMade> {
    new_session_actions_made_in(driver, params, clock, MadeIn::default())
}

/// [`new_session_actions`] of a session made in `made_in`: the keys it originates are written
/// under its namespace and what it receives is read out of it from its first byte, as upstream's
/// session takes its namespace from its config at open. `MadeIn::default()` makes it in none.
pub fn new_session_actions_made_in<T: TimeSource>(
    driver: Arc<dyn BoxedLinkDriver + Send + Sync>,
    params: SessionInitParams,
    clock: T,
    made_in: MadeIn,
) -> Result<Arc<SessionLinkActions<TokioRuntime, T>>, SessionNotMade> {
    wz_session_core::fragment_pacing::admit(&params.policy, &params.limits)?;
    wz_session_core::link::LinkEndsText::ends_held_whole(&*driver)?;
    // R311ja — annotate `R = TokioRuntime` explicitly: `new_generic_made_in` returns the
    // non-injective `R::ActionsHandle<T>` (this profile's `Arc`), so neither the `Arc<dyn _>`
    // driver arg nor the declared return type can back-infer `R`.
    let actions =
        SessionLinkActions::<TokioRuntime, T>::new_generic_made_in(driver, params, clock, made_in)?;
    if let Some(link) = actions.link.tx.hold() {
        offer_idle_flush(&actions, &*link);
    }
    Ok(actions)
}

/// Offer `link`, the link placed or about to be placed under `actions`, the session's idle flush,
/// and open the session's batch window for good where the link takes it, shut it where it does
/// not. Made of the first link where the bundle is made, and of each link a reconnect places.
///
/// A link whose writer pulls what the session stages (a stream link's) takes it: the data plane
/// stages into one open frame per priority and the writer flushes it when it has nothing else to
/// write. A link that refuses it writes on the sender's thread, and the session sends each
/// message as a frame of its own there. The hook holds the session weakly, because the link
/// outlives nothing it needs to keep alive and the session holds the link. A session configured
/// without batching (`transport/link/tx/queue/batching/enabled`) offers nothing and leaves the
/// window shut.
pub fn offer_idle_flush<T: TimeSource>(
    actions: &Arc<SessionLinkActions<TokioRuntime, T>>,
    link: &dyn BoxedLinkDriver,
) {
    #[cfg(feature = "transport-batching")]
    if actions.params.tx_queue.batching {
        let staged = Arc::downgrade(actions);
        let flush: Arc<dyn Fn() -> wz_session_core::link::IdleFlush + Send + Sync> =
            Arc::new(move || match staged.upgrade() {
                Some(actions) => actions.flush_staged(),
                None => wz_session_core::link::IdleFlush::Drained,
            });
        actions.set_auto_batching(link.set_idle_flush(flush));
    }
    #[cfg(not(feature = "transport-batching"))]
    let _ = (actions, link);
}

/// Place `next`, a link a reconnect dialled, under `actions` in place of its link: the link is
/// vacated (`SessionLinkActions::vacate_link`: the send gate closed, a frame open in a slot it
/// lent moved off it), `next` is offered the idle flush ([`offer_idle_flush`]), the link is
/// retired and, once no send holds it, dropped and `next` placed in its row, and the placement is
/// reported, which writes the facts of `next` from the row (`SessionLinkActions::link_placed`). `Err` with `next` handed
/// back while a send still holds the retired link: the caller asks again, and no send reaches
/// either link meanwhile.
pub fn place_next_link<T: TimeSource>(
    actions: &Arc<SessionLinkActions<TokioRuntime, T>>,
    next: Arc<dyn BoxedLinkDriver + Send + Sync>,
) -> Result<(), Arc<dyn BoxedLinkDriver + Send + Sync>> {
    actions.vacate_link();
    offer_idle_flush(actions, &*next);
    actions.link.tx.place().try_replace(next)?;
    actions.link_placed();
    Ok(())
}

/// Build a production session engine: the compiled [`SessionFsmUnicastMachine`] over the
/// generated engine-free [`crate::session_fsm_unicast::SessionFsmUnicastPolicy`],
/// parameterised over a [`SessionActionsBinding`] wrapping a clone of
/// `actions`. The caller retains `actions` (to read trace / observe link
/// state) and drives the engine with [`drive_session_until_terminal`].
///
/// Stage 4b — the construction body moved to the runtime-agnostic
/// [`wz_session_core::drive::new_session_engine`] so the AP profile + the
/// lwIP MCU sync loop build the FSM engine through one SSOT; this concrete
/// `R = TokioRuntime` entry delegates (the engine return type fixes `R`, no
/// call-site ambiguity).
pub fn new_session_engine<T: TimeSource>(
    actions: &Arc<SessionLinkActions<TokioRuntime, T>>,
) -> SessionFsmUnicastMachine<SessionActionsBinding<TokioRuntime, T>> {
    wz_session_core::drive::new_session_engine(actions, OsEntropy)
}

// ─────────────────────────── codec wiring ───────────────────────────

// chunk-5 — the encode_init / encode_open / encode_close handshake
// encoders are consumed only by the wire-emit action bodies, which moved
// to wz-session-core::session_actions; their `use` left session_glue with
// them. The `pub use` re-exports below stay (public API surface for the
// crate::session_glue::* builder paths external callers + tests still name).

// build_push_literal / build_push_aliased / build_push_del_literal /
// build_push_del_aliased moved to wz-session-core::push_build (shared
// Push builders for the tokio AP + lwIP MCU profiles). Re-exported so
// the action methods + the crate::session_glue::* paths keep the bare
// names.
#[cfg(feature = "codec-push")]
pub use wz_session_core::push_build::{
    build_push_aliased, build_push_del_aliased, build_push_del_literal, build_push_literal,
};

/// R233 — caller-supplied metadata for a publish wire branch. Owns
/// every field by value (`Option<…>`) so the
/// `SessionLinkActions::send_push_with_meta_*` surface can take an
/// already-constructed bundle without binding the caller to a
/// borrow lifetime. `PushMetadata::default()` (every field `None`)
/// reduces the wire shape to the metadata-stripped baseline that
/// [`build_push_literal`] / [`build_push_aliased`] /
/// [`build_push_del_literal`] / [`build_push_del_aliased`] emit.
///
/// Mirrors a subset of [`crate::session::PublishOptions`] — the
/// dispatch-time fields (locality / reliability / kind) live on
/// `PublishOptions`, the wire-encode-time metadata lives here. The
/// split keeps the wire encoder boundary clean: `session_glue`
/// stays oblivious to publisher locality predicates, and the
/// `session` module owns the conversion via
/// `PublishOptions::push_metadata`.
// R311di-9 — PushMetadata moved to wz-session-core::metadata.
pub use wz_session_core::metadata::PushMetadata;

/// R240 — Query-side counterpart of [`PushMetadata`]. Bundles the
/// caller-set [`crate::session::QueryOptions`] fields that route
/// through the layered [`RequestQueryBuilder`] so a
/// [`crate::session::Session::query`] call can hand them to
/// [`SessionLinkActions::send_request_query_with_meta`] without the
/// glue layer learning about `QueryOptions` directly.
///
/// Field coverage vs [`crate::session::QueryOptions`] (R311y250 — every
/// wire-propagatable field now threads; `QueryOptions::allowed_destination`
/// stays a dispatch-time knob, not a wire field, so it is the only excluded
/// slot):
///
/// | QueryOptions field | Wire propagation slot |
/// |--------------------|-----------------------|
/// | `target`           | [`RequestQueryBuilder::request_target`] |
/// | `consolidation`    | [`RequestQueryBuilder::consolidation`] |
/// | `attachment`       | [`RequestQueryBuilder::query_attachment`] |
/// | `parameters`       | [`RequestQueryBuilder::parameters`] |
/// | `source_info`      | [`RequestQueryBuilder::query_source_info`] |
/// | `timeout_ms`       | [`RequestQueryBuilder::request_timeout_ms`] |
/// | `payload`+`encoding` | [`RequestQueryBuilder::query_value`] (value ext 0x03), via the `value` slot (threaded R311y250) |
///
/// R311y250 closed the last gap: `QueryOptions`' `payload` / `encoding`
/// collapse into the `QueryMetadata::value` unit (an `(encoding, payload)`
/// pair — the wire `_z_value_t` shape) that
/// `build_request_query_with_meta` threads onto
/// [`RequestQueryBuilder::query_value`] behind the `query-value` gate. The
/// Q_B / Q_E codec extension itself landed R311y248 (the value ext `0x03` via
/// `wz_session_core::query_value_ext`).
///
/// `#[derive(Default)]` makes the empty bundle trivially constructable
/// for the no-metadata fast path; `Self::is_empty` mirrors
/// [`PushMetadata::is_empty`] so callers can short-circuit the
/// builder allocation.
// R311di-9 — QueryMetadata moved to wz-session-core::metadata.
pub use wz_session_core::metadata::QueryMetadata;

// build_push_*_with_meta moved to wz-session-core::push_build alongside
// the private build_body_extensions / apply_chain_z_bits /
// build_push_outer_extensions / gated_* / build_msg_*_with_meta helpers
// (+ their co-located unit tests). Re-exported so callers keep the bare
// names.
#[cfg(feature = "codec-push")]
pub use wz_session_core::push_build::{
    build_push_aliased_with_meta, build_push_del_aliased_with_meta,
    build_push_del_literal_with_meta, build_push_literal_with_meta,
};

// The engine's own declaration builders (`crate::owned_declare`), re-exported so the action
// methods and the crate::session_glue::* paths keep the bare names.
#[cfg(feature = "codec-declare")]
pub use crate::owned_declare::{
    build_declare_kexpr, build_declare_queryable, build_declare_subscriber, build_declare_token,
    build_undeclare_kexpr, build_undeclare_queryable, build_undeclare_subscriber,
    build_undeclare_token,
};
// R2702 — `build_declare_final` carries its OWN gate upstream of here
// (`owned_declare.rs` @ `#[cfg(feature = "declare-final")]`) and was being
// re-exported under `codec-declare` alone. That held only because every build
// reaching this line happened to enable both: `declare-final` rides
// `routing-peer`, and until this round `access-acl` did too. Decomposing that
// implication made `codec-declare`-without-`declare-final` reachable for the
// first time, and the import stopped resolving — the gap was always here, and
// the feature combination that shows it is new.
#[cfg(all(feature = "codec-declare", feature = "declare-final"))]
pub use crate::owned_declare::build_declare_final;

// build_interest_* moved to wz-session-core::interest_build (shared
// INTEREST builders for the tokio AP + lwIP MCU profiles; the private
// body-header SSOT, now build_interest_asked, moved with them).
// Re-exported so the action methods + crate::session_glue::* paths keep
// the bare names.
pub use wz_session_core::interest_build::{
    build_interest_final, build_interest_liveliness_get, build_interest_liveliness_subscriber,
};

// R311eh — the Request-builder cluster (build_request_query + the five
// build_request_query_with_{consolidation,parameters,attachment,
// timeout_ms,target} layered variants + RequestQueryBuilder + the two
// size-bound consts) moved to wz-session-core::request_build
// (runtime-agnostic wire-record construction, the mirror of R311dv's
// response_build). Re-exported here so crate::session_glue::* callers
// (session.rs z_get + the session_glue byte-stable regression tests)
// resolve unchanged across the reorg.
#[cfg(feature = "codec-request")]
pub use wz_session_core::request_build::{
    build_request_query, build_request_query_with_consolidation,
    build_request_query_with_parameters, build_request_query_with_target,
    build_request_query_with_timeout_ms, RequestQueryBuilder, QUERY_EXT_ZBUF_MAX_LEN,
    REQUEST_QUERY_PARAMETERS_MAX_LEN,
};
// build_request_query_with_attachment + the RequestQueryBuilder::query_attachment
// setter gate on query-attachment (the Query attachment encode vertical), so the
// re-export of the helper is split out under that combined gate.
#[cfg(all(feature = "codec-request", feature = "query-attachment"))]
pub use wz_session_core::request_build::build_request_query_with_attachment;

// R311ec — Priority + CongestionControl moved to wz-session-core::qos
// (the QoS packed-byte value types, runtime-agnostic siblings of
// Reliability / ConsolidationMode). Re-exported so the
// `crate::session_glue::{Priority, CongestionControl}` callsites
// (RequestQueryBuilder::request_qos_typed + the session_glue qos tests)
// resolve unchanged across the reorg. First DP3 leaf out of session_glue.
pub use wz_session_core::qos::{CongestionControl, Priority};

// R311di-8 — ConsolidationMode moved to wz-session-core::query_mode.
pub use wz_session_core::query_mode::ConsolidationMode;

// R311dv — the Response-builder cluster (build_response_{reply,err}
// + ResponseReplyBuilder + ResponseErrBuilder) moved to
// wz-session-core::response_build (runtime-agnostic wire-record
// construction). Re-exported here so crate::session_glue::* callers
// (query.rs into_response + the session_glue regression tests) resolve
// unchanged across the reorg.
#[cfg(feature = "codec-response")]
pub use wz_session_core::response_build::{
    build_response_err, build_response_reply, encode_responder_ext_body, ResponseErrBuilder,
    ResponseReplyBuilder,
};
// R311ek — `encode_source_info_ext_body` is also consumed by the
// `codec-push` body-extension path (`build_body_extensions`), so it
// re-exports from the codec-feature-agnostic `source_info_ext` module
// under the union gate rather than from the `codec-response`-only
// `response_build` cluster above. This is what unblocks a
// `codec-push`-only subset (north-star arbitrary-composition mechanism ①).
#[cfg(any(feature = "codec-push", feature = "codec-response"))]
pub use wz_session_core::source_info_ext::encode_source_info_ext_body;

// R311di-8 — QueryTarget moved to wz-session-core::query_mode.
pub use wz_session_core::query_mode::QueryTarget;

// build_response_final moved to wz-session-core::response_final_build
// (its own codec-response-final vertical, distinct from the
// codec-response response_build cluster). Re-exported so callers keep
// the bare name.
#[cfg(feature = "codec-response-final")]
pub use wz_session_core::response_final_build::build_response_final;

// encode_frame_envelope + the encode_frame_with_* family moved to
// wz-session-core::frame_encode (shared outbound encode SSOT for the tokio
// AP + lwIP MCU profiles). Re-exported so the action methods below + the
// external wz-ap-demo callsites keep naming
// crate::session_glue::encode_frame_with_*.
#[cfg(feature = "codec-declare")]
pub use wz_session_core::frame_encode::encode_frame_with_declare;
pub use wz_session_core::frame_encode::encode_frame_with_interest;
#[cfg(feature = "codec-push")]
pub use wz_session_core::frame_encode::encode_frame_with_push;
#[cfg(feature = "codec-request")]
pub use wz_session_core::frame_encode::encode_frame_with_request;
#[cfg(feature = "codec-response")]
pub use wz_session_core::frame_encode::encode_frame_with_response;
#[cfg(feature = "codec-response-final")]
pub use wz_session_core::frame_encode::encode_frame_with_response_final;

// ─────────────────────────── inbound parser ───────────────────────────

// InboundFrame + parse_inbound + inbound_to_fsm_event moved to
// wz-session-core::inbound (the MCU
// no_std profile needs the decode SSOT; the surrounding parse_error /
// network_message / driver_loop types were migrated in prior rounds).
// Re-exported so every callsite
// (`crate::session_glue::{InboundFrame, parse_inbound, inbound_to_fsm_event}`
// + the external `wz_runtime_tokio::session_glue::…`) keeps compiling unchanged.
#[cfg(feature = "transport-unicast")]
pub use wz_session_core::inbound::inbound_to_fsm_event;
pub use wz_session_core::inbound::{parse_inbound, InboundFrame};

// R311di-6 — InboundParseError moved to wz-session-core::parse_error. The
// re-export keeps every callsite (session_glue.rs internal +
// wz-runtime-tokio external) working verbatim across the migration.
pub use wz_session_core::parse_error::InboundParseError;

// R74 / R311di-11 — NetworkMessage + parse_frame_payload extracted to
// wz-session-core::network_message. Re-exported here so all callsite
// paths (`crate::session_glue::NetworkMessage`, the `parse_frame_payload`
// integration tests, the query / declare inbound-batch consumers) keep
// compiling unchanged. The 4 envelope MID constants (REQUEST / RESPONSE
// / RESPONSE_FINAL / OAM) that only the parse dispatcher consumed went
// with the move; PUSH / DECLARE / INTEREST remain in `wire_const` below
// because the outbound encode helpers (`build_push_*` / `build_declare_*`
// / `build_interest_*`) still reference them.
#[cfg(feature = "codec-frame")]
pub use wz_session_core::network_message::parse_frame_payload;
pub use wz_session_core::network_message::NetworkMessage;
// R311y578 (G4) — the BEST-EFFORT twin, re-exported beside the strict one so a
// consumer reaches both through the same path rather than discovering that the
// observer contract exists only in the lower crate.
//
// R311y580 — GATED, as its strict twin four lines above always was. All three
// items are `#[cfg(feature = "codec-frame")]` in wz-session-core
// (network_message.rs:209/251/287), so an ungated re-export is an E0432 in
// every subset that omits the feature — Layer C1w (`--features
// routing-accept`) is the one that reds. This is R311y578's OWN G7 rule
// mirrored: there, a helper's cfg had to cover every module that CALLS it;
// here, a re-export's cfg has to cover the item it re-exports. `NetworkMessage`
// above stays ungated because the enum itself carries no cfg — only its
// variants do.
#[cfg(feature = "codec-frame")]
pub use wz_session_core::network_message::{
    parse_frame_payload_best_effort, BatchHalt, BatchParse,
};

// R76 / R311di-12 — DriverLoopOutcome extracted to
// wz-session-core::driver_loop. Re-exported here so callsites
// (`crate::session_glue::DriverLoopOutcome` + the {Sub,Query,Live}able
// IterationEvent adapters in declare/* + query.rs + driver-loop tests)
// keep compiling unchanged.
pub use wz_session_core::driver_loop::DriverLoopOutcome;

// The receive of a unicast session is the session core's (`UnicastRx`): every loop here hands it
// what its link returned and the time, and it walks the unit where the link read it.
use wz_session_core::drive::LentDatagram;
use wz_session_core::driver_loop::{Admission, EventSink};
use wz_session_core::face_read::{FaceRead, FaceRx, HandedRx, TakeEnd};
use wz_session_core::judged::JudgedFacts;
use wz_session_core::link::LinkEvent;
use wz_session_core::unicast_rx::{RxReassembly, UnicastRx};

/// One input of `driver` read through the session's one receive, as every read of a tokio link
/// is (`read_event`), for a caller that acts on the first outcome of the unit alone (a
/// handshake's step, a link's loss): that outcome, or `SideEffectOnly` for a unit that reported
/// none. A record is no outcome: one a `Frame` carries is lent to a hand that reads none of it.
/// The time is read once, when the link has answered.
pub async fn poll_and_dispatch_one<D: LinkDriver>(
    driver: &mut D,
    actions: &Arc<SessionLinkActions>,
    engine: &mut crate::session_fsm_unicast::SessionFsmUnicastMachine<SessionActionsBinding>,
) -> DriverLoopOutcome {
    let (input, now_ms) = next_input(driver, || actions.clock.now_monotonic_ms()).await;
    let mut first = FirstOutcome(None);
    read_event(
        &mut UnicastRx::new(()),
        input,
        actions,
        engine,
        now_ms,
        &mut first,
    );
    first.0.unwrap_or(DriverLoopOutcome::SideEffectOnly)
}

/// The hand of a read that keeps the first outcome of its unit and none of its records
/// ([`poll_and_dispatch_one`]).
struct FirstOutcome(Option<DriverLoopOutcome>);

impl EventSink for FirstOutcome {
    fn event(&mut self, event: IterationEvent<'_, '_>) {
        if let IterationEvent::Poll(outcome) = event {
            self.0.get_or_insert_with(|| outcome.clone());
        }
    }

    fn takes_units(&mut self, _begun: bool) {}
}

/// One input of a tokio link, read at `now_ms` by the session's receive `rx` into `hand`: the
/// one body every read of such a link goes through. A datagram is a unit of the face's walk, as
/// every host's read of a face is (`FaceRead::walk` over [`PushedRx`]); the link's opening or
/// loss is told to the session's machine and its outcome handed to `hand` as an event.
fn read_event<Router: RxReassembly, H: EventSink>(
    rx: &mut UnicastRx<Router>,
    input: LinkEvent,
    actions: &SessionLinkActions,
    engine: &mut crate::session_fsm_unicast::SessionFsmUnicastMachine<SessionActionsBinding>,
    now_ms: u64,
    hand: &mut H,
) {
    match input {
        LinkEvent::Rx(frame) => {
            let mut read = FaceRead::over(PushedRx {
                rx,
                actions,
                engine,
            });
            read.walk_handed(LentDatagram::frame(&frame.bytes), now_ms, hand);
        }
        LinkEvent::Ready => {
            let outcome = wz_session_core::drive::dispatch_link_ready(engine);
            hand.event(IterationEvent::Poll(&outcome));
        }
        LinkEvent::Lost { cause } => {
            let outcome = wz_session_core::drive::dispatch_link_lost(
                engine,
                cause,
                &mut wz_session_core::driver_loop::Unread,
            );
            hand.event(IterationEvent::Poll(&outcome));
        }
    }
}

// R311di-7 — LeaseCheckOutcome moved to wz-session-core::lease.
pub use wz_session_core::lease::LeaseCheckOutcome;

// Stage 4b — check_lease_deadline hoisted to the runtime-agnostic
// wz_session_core::drive (generic over R: SessionRuntime, reading the two
// baseline stamps through R::with_mutex_mut) so the AP tokio loop and the
// lwIP MCU sync loop share one lease comparator. Re-exported so
// drive_session_until_terminal + the callsite tests keep the bare name; a
// `&Arc<SessionLinkActions>` argument deref-coerces to the generic's
// `&SessionLinkActions<R, T>` parameter (same pattern as the shared receive,
// dispatch_datagram_reassembling).
pub use wz_session_core::drive::check_lease_deadline;

// R311kx — loop wake-deadline SSOT + keepalive TX emitter check. The
// wake helpers live beside the comparators in wz-session-core::drive so
// "the wake fired" and "the window elapsed" share one arithmetic; the
// keepalive pair is transport-keepalive-gated at the producer while the
// IterationEvent::KeepAlive observer variant stays ungated.
pub use wz_session_core::drive::lease_wake_deadline;
#[cfg(feature = "transport-keepalive")]
pub use wz_session_core::drive::{check_keepalive_deadline, keepalive_wake_deadline};
pub use wz_session_core::lease::KeepAliveCheckOutcome;

// R83 / R311di-12 — IterationEvent extracted to
// wz-session-core::driver_loop. Re-exported here for callsites in
// declare/* IterationEvent adapters + drive_session test closures.
pub use wz_session_core::driver_loop::IterationEvent;

// Stage 4b — DriverOutcome hoisted to wz_session_core::driver_loop so the
// AP drive_session_until_terminal + the lwIP MCU run_session share one
// terminal-result SSOT. Re-exported so this crate's callers keep the bare name.
pub use wz_session_core::driver_loop::DriverOutcome;

// ── R311im — reassembly pool wiring for the steady-state drive loop ──

// R311mk — the `TokioReassembly` Router type + `reassembly_config` were
// hoisted to the transport-agnostic `crate::reassembly` SSOT module so a
// `transport-multicast`-only build (no `transport-unicast`, hence no
// `session_glue`) can still reach the AP pool config. The unicast drive loop
// below imports them back under their bare names.
#[cfg(feature = "reassembly")]
use crate::reassembly::{reassembly_config, TokioReassembly};

/// The Router the drive loop's receive stages a session's fragments in: the pool of
/// [`TokioReassembly`], or none in a build that rejoins no fragment.
#[cfg(feature = "reassembly")]
type DriveRouter = TokioReassembly;
#[cfg(not(feature = "reassembly"))]
type DriveRouter = ();

/// The receive of a session's drive loop, over the Router its session's policy configures.
fn drive_rx(actions: &Arc<SessionLinkActions>) -> UnicastRx<DriveRouter> {
    #[cfg(feature = "reassembly")]
    {
        UnicastRx::new(TokioReassembly::new(reassembly_config(
            &actions.params.policy,
        )))
    }
    #[cfg(not(feature = "reassembly"))]
    {
        let _ = actions;
        UnicastRx::new(())
    }
}

/// R76b — production driver loop. Composes `poll_and_dispatch_one`
/// (one LinkEvent per iteration) with a `tokio::select!` race
/// against a lease-deadline `tokio::time::sleep` so a peer that
/// stops sending KeepAlives reaches the lease's end (`link.failing` or
/// `link.lost`) without the driver poll blocking indefinitely.
///
/// Each iteration:
///   1. Returns `Terminated` if `engine.is_in_final_state()` already.
///   2. Returns `IterationLimit` if `max_iters` is exhausted.
///   3. Reads `last_inbound_at`. If `Some(stamp)`, computes
///      the remaining lease window via `stamp + lease - now`.
///   4. Selects between `poll_and_dispatch_one` and a sleep of the
///      remaining window. The first-to-complete branch's outcome is
///      applied (event dispatch or lease check); the other future
///      is cancelled.
///   5. Loop back to (1).
///
/// `max_iters = Some(n)` caps the iteration count for test
/// determinism. Production callers pass `None` for unlimited.
///
/// Cancel-safety. `tokio::select!` cancels the losing branch's
/// future. `poll_and_dispatch_one`'s only `.await` point is
/// `driver.poll_event()`; cancellation there is well-defined for
/// the in-tree `TcpDriver` / `UdpDriver` (tokio io futures are
/// cancel-safe at the read syscall boundary) and for the test
/// `QueueDriver` (synchronous pop). No bytes are lost across
/// cancellation.
///
/// Carry — the lease branch reads `Instant::now()` (std monotonic
/// clock) while the sleep uses `tokio::time` (which can be paused
/// via `tokio::time::pause` for test). Deterministic time-paused
/// testing of the lease branch requires a unified clock source;
/// this round trusts the R77 `check_lease_deadline` unit tests for
/// the leaf logic and uses wall-clock-short-lease integration
/// testing for the loop wiring.
///
/// R83 — `on_event` is the per-iteration observer callback. Each
/// time exactly one of the inner work paths completes (poll arm,
/// lease arm, or no-baseline await), the callback is invoked once
/// with the matching [`IterationEvent`] variant before the loop
/// continues. This is the textbook bridge between the producers
/// (R74 `FramePayload`, R76 `AdvancedFsm/LinkLost/ParseError`, R77
/// `LeaseCheckOutcome`) and downstream consumers (pub/sub topic
/// dispatcher, telemetry, logging) — without it the loop would
/// discard the outcomes silently. Test callers that do not care
/// about per-iteration events pass `|_| {}` as a no-op closure.
///
/// R260 + R294 — `clock: &T` (`T: TimeSource`) is the trait-mediated
/// clock used to race the lease deadline AND to read `now_ms` for
/// the lease comparator. The R260 round routed only the
/// `tokio::select!` sleep branch through `TimeSource::sleep`; R294
/// finished the migration by lifting the storage / comparator path
/// from `std::time::Instant` + `Duration::from_secs/from_millis`
/// to pure `u64` ms arithmetic. The lease deadline computation,
/// the remaining-window subtraction, and the
/// [`check_lease_deadline`] call now read `clock.now_monotonic_ms()`
/// directly; the `SessionLinkActions::clock` field carries a
/// value-copy of the same epoch so
/// [`SessionLinkActions::handle_inbound`] + the
/// `record_established_at` Lua action record `u64` ms stamps on
/// the same scale. Production AP callers pass `&TokioTime::new()`
/// (or any owned `TokioTime` reference); MCU callers will pass an
/// embassy / FreeRTOS impl once Phase W lwIP integration arrives.
///
/// R268 — the prior `on_tick: G` per-iteration tick parameter
/// (R262) was removed after R264 relocated the sole production
/// consumer ([`crate::reply::ReplyRegistry::sweep_timed_out`]) to
/// a dedicated peer task. Every remaining caller passed a no-op
/// closure, so the parameter was dead surface. That YAGNI removal
/// stands, and R268's own note that a hook may return "when an
/// actual consumer materialises" is the live clause.
///
/// R311y295 — but R268's stated REASON is now stale, and it was
/// actively misleading a round that needed the truth, so it is
/// corrected here rather than left to mislead the next one. R268
/// argued the hook "belongs in a peer task that does not race
/// `poll_and_dispatch_one` (which is not cancel-safe for
/// length-prefixed drivers — cancelling between the u16 length read
/// and the payload read drops captured bytes)". Two things falsify
/// that today:
///
/// - **The one length-prefixed driver was FIXED.** R311et hoisted
///   the partial-read buffers into `&mut self` (`crate::ReadState`)
///   over cancel-safe `AsyncReadExt::read`, precisely so a dropped
///   `poll_event` keeps its offset — and its doc names R264's
///   10x/s sweep cancellation as the fixture that surfaced it. So
///   the hazard R268 cites is the very hazard R311et closed.
/// - **No other driver is length-prefixed.** `udp_pipeline` /
///   `ws_pipeline` / `quic_datagram_pipeline` are datagram flows with
///   no reassembly, and `serial_pipeline::poll_event` documents its
///   own cancel-safety (its partial state lives in the framer / tty
///   buffer). The clause never applied to them.
///
/// Cancellation is also not hypothetical or new: this loop's own
/// `tokio::select!` below ALREADY drops an in-flight
/// `poll_and_dispatch_one` on every lease / keepalive wake. A finer
/// wake deadline changes that cancellation's FREQUENCY, not its
/// correctness.
///
/// So a future consumer needing a sub-second cadence (e.g. a C-ABI
/// binding whose callbacks are only sound on the drive thread, and
/// which therefore CANNOT sweep from a peer task) should fold its
/// deadline into this loop's existing wake `min` rather than route
/// around a hazard that no longer exists.
///
/// R311y296 — that consumer materialised (`wz-capi-pico`'s `z_get`),
/// and the hook R268 pre-authorised is
/// [`drive_session_until_terminal_with_extra_deadline`]. This function
/// is now its inert-source delegation, which is why its signature — and
/// every one of its ~97 call sites — is unchanged.
pub async fn drive_session_until_terminal<D, F, T>(
    driver: &mut D,
    actions: &Arc<SessionLinkActions>,
    engine: &mut crate::session_fsm_unicast::SessionFsmUnicastMachine<SessionActionsBinding>,
    max_iters: Option<usize>,
    clock: &T,
    timeouts: &SessionTimeouts,
    on_event: F,
) -> DriverOutcome
where
    D: LinkDriver,
    F: FnMut(IterationEvent<'_, '_>),
    T: TimeSource,
{
    // A constant-`None` deadline with no revision source: the wake `min` below
    // is unchanged and the re-arm branch is not even constructed, so this is
    // byte-identical to the pre-R311y296 loop at zero per-iteration cost.
    drive_session_until_terminal_with_extra_deadline(
        driver,
        actions,
        engine,
        max_iters,
        clock,
        timeouts,
        on_event,
        ExtraDeadline {
            next_ms: || None,
            revised: None,
        },
        // R2702/R2703 — no session-owned stages. A caller that wants one (the
        // §5.16 client-transport enforcement, or a buffered subscription's
        // drain) reaches for the full form, exactly as a caller wanting an extra
        // deadline does; this entry stays the inert-source delegation its ~97
        // call sites were written against. `ready(())` allocates nothing.
        LoopStages {
            intake: (),
            after_dispatch: || core::future::ready(()),
        },
    )
    .await
}

/// The `revised` wake of an [`ExtraDeadline`], or a future that never
/// completes when there is none.
///
/// The `None` arm is unreachable in [`drive_session_until_terminal_with_extra_deadline`]
/// (its `select!` precondition gates the call on `is_some`), but the helper
/// stays TOTAL rather than unwrapping: a future refactor that drops the
/// precondition then degrades to "never re-arm" — a late sweep — instead of a
/// panic on the data plane.
///
/// The `Notified` is the caller's to KEEP across iterations: constructing one per
/// iteration registers it with the `Notify` and deregisters it again when the `select!`
/// drops it, each under the `Notify`'s waiter lock, which on the data plane is once
/// per frame. A kept one stays registered while the loop works and is replaced only
/// after it has fired.
async fn wait_revised<'n>(
    slot: &mut Option<core::pin::Pin<Box<tokio::sync::futures::Notified<'n>>>>,
) {
    match slot {
        Some(notified) => notified.as_mut().await,
        None => std::future::pending().await,
    }
}

/// The next input of the link, with the time its turn read it, the receipt what it holds is
/// stamped with. Nothing is read here; the loop reads it ([`SessionDrive::read`]) once the wait
/// is over, so a wait another arm wins drops no read half done.
async fn next_input<D: LinkDriver>(driver: &mut D, now: impl Fn() -> u64) -> (LinkEvent, u64) {
    let event = driver.poll_event().await;
    (event, now())
}

/// Before the loop judges the peer silent, what the peer has already sent.
///
/// A deadline that passes while the loop was NOT reading (a callback that blocked, a host that
/// was stopped) says nothing about the peer: its frames are in the socket, unread. When the
/// loop wakes, that data and the expired deadline are both ready, and which the `select!`
/// polls first is chance, so a session whose callback blocked longer than the lease was
/// closed as often as not by the loop's own check, on a peer that had never gone quiet. One
/// look at the link, without waiting, settles it: the input found there is read before the
/// check, and a frame read stamps the inbound-activity time, so the check sees a live peer.
///
/// Nothing waiting costs one poll that returns pending; the check then runs as it always did.
fn input_waiting<D: LinkDriver>(driver: &mut D, now: impl Fn() -> u64) -> Option<(LinkEvent, u64)> {
    now_or_never(next_input(driver, now))
}

/// Poll `future` once with a waker that does nothing, and answer what it gave if it finished.
/// The future is dropped if it did not, which the link's reads allow (they are cancel-safe: a
/// `select!` drops them the same way whenever another arm wins). A waker of no consequence is
/// right because the loop polls the link again at once with its own, and a read registers the
/// latest waker it is polled with.
fn now_or_never<F: core::future::Future>(future: F) -> Option<F::Output> {
    let mut future = core::pin::pin!(future);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match future.as_mut().poll(&mut cx) {
        std::task::Poll::Ready(output) => Some(output),
        std::task::Poll::Pending => None,
    }
}

/// Whether the drive loop arms a new wake for `deadline_ms`, the wake armed for `armed_ms` (if any)
/// standing otherwise. A `handshake` deadline is armed exactly. A `lazy` caller's wake stands until
/// its revision source drops it. Any other caller recomputes its deadline every iteration, and its
/// wake stands while it is armed no later than that deadline (it may wake early, and the wake looks
/// before it acts); a deadline that moved earlier is armed anew.
fn wake_rearms(armed_ms: Option<u64>, deadline_ms: u64, handshake: bool, lazy: bool) -> bool {
    match armed_ms {
        None => true,
        Some(armed_ms) if handshake => armed_ms != deadline_ms,
        Some(armed_ms) => !lazy && deadline_ms < armed_ms,
    }
}

/// Wait for the armed timer, or never when there is none. The loop arms one before
/// every `select!` that waits on it, so the `None` case is not reached there; this
/// stays total for the same reason [`wait_revised`] does.
async fn wait_armed<S: core::future::Future<Output = ()>>(
    slot: &mut Option<core::pin::Pin<Box<S>>>,
) {
    match slot {
        Some(timer) => timer.as_mut().await,
        None => std::future::pending().await,
    }
}

/// R311y296 — a caller-owned deadline the drive loop folds into its
/// Established wake, for work that must happen ON the drive thread at a
/// time the loop cannot know by itself.
///
/// Both halves are load-bearing, and the second is the one that is easy
/// to miss:
///
/// - `next_ms` answers "when is your next deadline" and is polled once
///   per iteration, as the loop arms its wake.
/// - `revised` answers "your answer to that just changed". Without it
///   the deadline could only ever be READ at an iteration boundary — and
///   the loop is normally parked in `select!` on the PREVIOUS wake, up to
///   a full keepalive period (~3333 ms for a 10 s lease) away. A deadline
///   registered while it is parked would simply not be seen until then,
///   which is precisely the lateness the fold exists to remove. Notifying
///   makes the loop re-iterate and re-arm on the new, shorter deadline.
///
/// Use `Notify::notify_one` rather than `notify_waiters` to signal: the
/// loop is not always parked in the `revised` arm (it may be running a
/// callback), and `notify_one` stores a permit so a signal raised in that
/// window is honoured at the next arm instead of being lost. Waking
/// spuriously is always safe — the loop simply recomputes.
pub struct ExtraDeadline<'a, G> {
    /// Absolute monotonic-ms deadline on the drive loop's `clock` epoch,
    /// or `None` to impose no wake. Threading the SAME clock instance into
    /// both is the caller's contract, exactly as it already is for
    /// [`crate::session::Session::query`]'s own deadline arithmetic.
    pub next_ms: G,
    /// Notified when `next_ms` may have changed, or `None` for a caller
    /// whose deadline never changes asynchronously.
    ///
    /// `Option` rather than an always-present never-notified `Notify`, and
    /// that is a real cost rather than a style choice: the loop arms this
    /// once per ITERATION — i.e. once per inbound frame on the data plane —
    /// and `Notified::poll` takes the `Notify`'s internal waiter lock to
    /// register, then takes it again to deregister when the `select!` drops
    /// it. `None` makes the branch's `select!` precondition false, so tokio
    /// never constructs the future at all and the ~97 pre-existing callers
    /// of [`drive_session_until_terminal`] pay literally nothing — which is
    /// what lets that delegation claim to be free rather than merely cheap.
    pub revised: Option<&'a tokio::sync::Notify>,
}

/// R311y296 — [`drive_session_until_terminal`] plus a caller-owned
/// deadline source folded into the loop's Established wake `min`.
///
/// `next_extra_deadline` is polled once per iteration when the loop arms
/// its Established wake, and returns an ABSOLUTE monotonic-ms deadline on
/// `clock`'s epoch, or `None` to impose no wake. When it wins the `min`,
/// the loop wakes at that instant and reports the wake as the ordinary
/// lease / keepalive event (`kind = None`) — both of those checks are
/// deadline-self-guarded and truthfully report "within window", which is
/// the tolerance the arm was already built with. So the extra deadline
/// adds NO new [`IterationEvent`] variant and no new observer contract: a
/// caller reads its own state in `on_event`, which is where the work it
/// armed the wake for belongs.
///
/// ## Why a caller-owned deadline rather than a peer task
///
/// The consumer this exists for is `wz-capi-pico`: its C closure contexts
/// are only sound to invoke from the drive thread, so its pending-query
/// sweep — which FIRES those closures — cannot run on a task of its own.
/// The constraint is STRUCTURAL rather than conventional: this loop's
/// future is `!Send` (the SCE `Engine` owns bare `Box<dyn FnMut()>` with
/// no `+ Send`), so a per-face `tokio::spawn` does not compile, while a
/// sweep task would compile fine and be unsound.
///
/// Cadence is the whole point. In silent-Established the loop's own wake
/// is the keepalive one — baseline + `keepalive_interval_ms`, i.e. ~3333 ms
/// for capi-pico's 10 s lease — and a query timeout is by definition
/// traffic-free, so nothing else wakes the loop. Honouring a caller's
/// `timeout_ms = 100` off that cadence would be 33x late.
///
/// ## Scope, stated precisely
///
/// The fold is on the ESTABLISHED arm only — the branch where
/// [`HandshakeDeadlineTracker`] disarms. While a handshake deadline is
/// armed it still wins, so an extra deadline falling inside a handshake
/// phase is honoured at that phase's (short, spec-default) cadence
/// instead. That is not a gap in practice: both capi-pico paths register
/// their face only after the session is Established, so no query can be
/// pending during the initial handshake.
/// R2703 — the loop's SESSION-OWNED STAGES, bundled.
///
/// R2702 added the first of these as a bare parameter and R2703 needed a
/// second, which is the moment to stop adding them one at a time: a session
/// declares how its delivery behaves (`Session::with_local_delivery_drain`
/// states that policy is "a construction-time property of the host"), and a
/// loop that took one closure per property would make every caller name every
/// one. Two is where merging is cheap; at three it is a migration.
pub struct LoopStages<H, P> {
    /// What the host says of the records the receive reads ([`RecordIntake`]): its ingress,
    /// asked of each record before it is handed, and the form it reads them in. `()` for a host
    /// that judges nothing.
    pub intake: H,
    /// AWAITED after dispatch. This is the only point in the loop where a slow
    /// consumer can stop this session, which is what makes backpressure
    /// expressible at all: the callback that stages a sample runs inline and
    /// must not wait, so the waiting has to happen somewhere the stall costs
    /// only this session's progress.
    ///
    /// The future type is a parameter rather than a boxed trait object, so a
    /// caller with nothing to drain passes `|| core::future::ready(())` and the
    /// loop allocates nothing per iteration.
    pub after_dispatch: P,
}

/// R2703 — park the loop on `drain` WITHOUT parking the session.
///
/// Backpressure means this loop stops taking inbound work while a consumer is
/// behind, and THAT part is the point. What must not stop is the session's
/// liveness. Keepalive TX and lease expiry are emitted BY this loop and there
/// is no timer task to fall back on — the loop's future is `!Send`, which the
/// docs above record as a structural bar to spawning one — so awaiting a drain
/// straight through would let a slow consumer silence keepalive until the peer
/// dropped the session. That would trade one parity gap for a worse one:
/// upstream's blocking handler parks a single link's rx task while keepalive
/// runs on another, so a slow SSE client there costs throughput, never the
/// session.
///
/// So the drain is RACED against the same lease / keepalive wake the loop head
/// arms, and a deadline that fires runs the same two self-guarded checks in the
/// same order before going back to waiting. A lease that actually expires ends
/// the park: the engine has left Established and there is no session left to
/// deliver into.
///
/// ⚠ Deliberately NOT kept running here: the reassembly eviction sweep at the
/// loop head. It is memory hygiene rather than liveness, it is already only
/// iteration-granular, and the loop reaches it as soon as the park ends. Naming
/// it is the point — a park that silently widened its own remit would be the
/// next round's finding.
async fn park_on_drain<T, K>(
    drain: impl core::future::Future<Output = ()>,
    actions: &Arc<SessionLinkActions>,
    engine: &mut crate::session_fsm_unicast::SessionFsmUnicastMachine<SessionActionsBinding>,
    clock: &T,
    hooks: &mut K,
) where
    T: TimeSource,
    K: LoopHooks + ?Sized,
{
    tokio::pin!(drain);
    // THE FAST PATH, and it is a correctness-of-cost matter rather than a micro
    // optimisation. Almost every iteration has nothing staged, so the drain
    // completes on its first poll; arming the deadline race for those would
    // register and cancel a timer on EVERY iteration of EVERY session, doubling
    // this loop's timer churn on its hot path. `LoopStages::after_dispatch`
    // promises in its own docs that a caller with nothing to drain costs
    // nothing per iteration, and parking unconditionally would have broken that
    // promise for every caller including the ones that pass `ready(())`.
    //
    // `biased` is what makes "poll the drain first" a guarantee instead of a
    // coin flip — `writer_queue.rs`, the module whose wait-don't-drop doctrine
    // this seam is built on, uses it the same way. Reaching the loop below
    // therefore MEANS the drain is genuinely pending, which is exactly when a
    // timer is worth arming.
    tokio::select! {
        biased;
        _ = &mut drain => return,
        _ = core::future::ready(()) => {}
    }
    let now = || clock.now_monotonic_ms();
    loop {
        let Some(deadline_ms) = liveness_deadline(actions) else {
            // No liveness duty runs. Once this transport has been
            // established that means the machine has left Established and
            // released them: the session is closing, there is nothing left
            // to deliver into, and the park ends as it does on an expiry.
            if actions.is_established() {
                return;
            }
            // Before Established there is nothing to starve: the data plane
            // is not yet running and the loop head blocks on the link poll
            // for the same reason.
            (&mut drain).await;
            return;
        };
        let remaining_ms = deadline_ms.saturating_sub(now());
        tokio::select! {
            _ = &mut drain => return,
            _ = clock.sleep(remaining_ms) => {
                if park_wake_ends(actions, engine, &now, hooks.lend().on_event) {
                    return;
                }
            }
        }
    }
}

/// The earlier of the lease-expiry and keepalive deadlines, the duties a parked loop keeps
/// running ([`park_on_drain`]).
fn liveness_deadline(actions: &Arc<SessionLinkActions>) -> Option<u64> {
    let lease_dl = lease_wake_deadline(actions);
    #[cfg(feature = "transport-keepalive")]
    let ka_dl = keepalive_wake_deadline(actions);
    #[cfg(not(feature = "transport-keepalive"))]
    let ka_dl: Option<u64> = None;
    [lease_dl, ka_dl].into_iter().flatten().min()
}

/// A parked loop's liveness wake: the loop head's own deadline checks, unchanged and in their
/// order, and whether the park ends with them.
fn park_wake_ends(
    actions: &Arc<SessionLinkActions>,
    engine: &mut crate::session_fsm_unicast::SessionFsmUnicastMachine<SessionActionsBinding>,
    now: &dyn Fn() -> u64,
    on_event: &mut dyn FnMut(IterationEvent<'_, '_>),
) -> bool {
    // R311kx — the keepalive emit runs first so an Expired lease tearing the
    // session down in the same wake cannot starve it.
    #[cfg(feature = "transport-keepalive")]
    let ka_dormant = {
        let ka_outcome = crate::emission_cost::check_keepalive_timed(actions, now());
        on_event(IterationEvent::KeepAlive(ka_outcome));
        ka_outcome == KeepAliveCheckOutcome::Inactive
    };
    #[cfg(not(feature = "transport-keepalive"))]
    let ka_dormant = false;
    let lease_outcome = check_lease_deadline(actions, engine, now());
    on_event(IterationEvent::Lease(lease_outcome));
    // THE PARK ENDS WITH THE SESSION, and this is a correctness
    // condition before it is a termination one. Waiting for a
    // consumer is only justified while there is a session to
    // deliver into: once the lease has expired the FSM is in
    // Closing and the loop's job is to tear down, not to hold a
    // dead session open on a reader that may never read.
    //
    // It is also what keeps this from spinning. `Expired` moves the
    // FSM to Closing, which is NOT a final state; a check that
    // finds no monitor running (`NotMonitored`) or a dormant
    // keepalive emitter says the session has left Established, and
    // a build without `transport-keepalive` has only the lease
    // verdict to say it. MEASURED: the first draft returned on
    // `is_in_final_state()` alone and hung exactly there, burning a
    // ten-minute build, when a stale lease stamp still armed a
    // deadline in the past.
    ka_dormant
        || lease_outcome == LeaseCheckOutcome::Expired
        || lease_outcome == LeaseCheckOutcome::NotMonitored
        || engine.is_in_final_state()
}

/// The hooks a caller lends the drive loop for one decision: its observer, its extra deadline
/// and its intake ([`RecordIntake`]), each as a trait object. Lent per call and never held across a
/// wait, so the loop's decisions are compiled once for every caller, and the
/// loop's future keeps whatever `Send` the caller's hooks have.
pub struct DriveHooks<'h> {
    on_event: &'h mut dyn FnMut(IterationEvent<'_, '_>),
    next_extra_deadline: &'h mut dyn FnMut() -> Option<u64>,
    intake: &'h mut dyn RecordIntake,
}

/// What the host that drives a session says of the records its receive reads, besides the events
/// it is handed: whether it judges them and its answer for each (its ingress, asked once of every
/// record the one receive walk reads, before the record is handed), and the sink a read of its
/// link goes to. The default of each is the host that states nothing: every record handed as it
/// was read, where it lies.
pub trait RecordIntake {
    /// Whether the host judges records ([`EventSink::judges`]).
    fn judges(&self) -> bool {
        false
    }

    /// The host's answer for the record whose facts are `facts` ([`EventSink::admit`]).
    fn admit(&mut self, _facts: &JudgedFacts<'_>) -> Admission {
        Admission::Deliver
    }

    /// One read of the link: `read` is handed, once, the hand every record and event of the unit
    /// goes to. The default is the observer `on_event` with this intake's answers
    /// ([`HostSink`]); a host whose consumer keeps state over a frame's records (a router's one
    /// run of its tables for a frame) hands a hand of its own, made for the read, which lives no
    /// longer than the read.
    fn read_unit(
        &mut self,
        on_event: &mut dyn FnMut(IterationEvent<'_, '_>),
        read: &mut dyn FnMut(&mut dyn EventSink),
    ) {
        read(&mut HostSink::new(on_event, self));
    }
}

/// The sink of one read made of a host's observer and its intake ([`RecordIntake::read_unit`]):
/// each event to the observer, the intake answering for the records.
pub struct HostSink<'a, I: ?Sized> {
    on_event: &'a mut dyn FnMut(IterationEvent<'_, '_>),
    intake: &'a mut I,
}

impl<'a, I: RecordIntake + ?Sized> HostSink<'a, I> {
    /// The observer `on_event` with the answers of `intake`.
    pub fn new(on_event: &'a mut dyn FnMut(IterationEvent<'_, '_>), intake: &'a mut I) -> Self {
        Self { on_event, intake }
    }
}

impl<I: RecordIntake + ?Sized> EventSink for HostSink<'_, I> {
    fn record(&mut self, record: wz_session_core::driver_loop::InPlaceRecord<'_, '_>) {
        (self.on_event)(IterationEvent::InPlace(record));
    }

    fn event(&mut self, event: IterationEvent<'_, '_>) {
        (self.on_event)(event);
    }

    fn judges(&self) -> bool {
        self.intake.judges()
    }

    fn admit(&mut self, facts: &JudgedFacts<'_>) -> Admission {
        self.intake.admit(facts)
    }

    fn takes_units(&mut self, _begun: bool) {}
}

/// The host that states nothing of the records it is handed.
impl RecordIntake for () {}

/// The receive of a link that hands its datagrams up (`LinkEvent::Rx`), as the face's walk drives
/// it with the datagram the read task was handed (`FaceRead::walk_handed`): the session's receive lent
/// with its actions and engine. The link holds nothing for a take, and the loop's own deadlines
/// serve the session (`SessionDrive::fired`), so a walk of it serves nothing.
struct PushedRx<'a, Router> {
    rx: &'a mut UnicastRx<Router>,
    actions: &'a SessionLinkActions,
    engine: &'a mut crate::session_fsm_unicast::SessionFsmUnicastMachine<SessionActionsBinding>,
}

impl<Router: RxReassembly> FaceRx for PushedRx<'_, Router> {
    fn take<F: EventSink>(&mut self, _now_ms: u64, _on: bool, _sink: &mut F) -> TakeEnd {
        TakeEnd::Nothing
    }

    fn serve<F: EventSink>(&mut self, _now_ms: u64, _sink: &mut F) -> bool {
        false
    }

    fn over(&mut self) -> bool {
        false
    }

    fn established(&self) -> bool {
        self.actions.handshake_completed()
    }
}

impl<Router: RxReassembly> HandedRx for PushedRx<'_, Router> {
    fn walk_datagram<F: EventSink>(
        &mut self,
        datagram: LentDatagram<'_>,
        now_ms: u64,
        sink: &mut F,
    ) {
        self.rx.dispatch_datagram(
            datagram,
            self.actions,
            self.actions.kernel_peer(),
            self.engine,
            now_ms,
            sink,
        );
    }
}

/// The sink of one read of the drive loop: each event and record handed to the host's sink of the
/// read ([`RecordIntake::read_unit`]), which answers for the records, and the records handed
/// counted, which is the work the read cost the loop's turn ([`TURN_UNIT_BUDGET`]).
struct DriveSink<'s> {
    host: &'s mut dyn EventSink,
    records: usize,
}

impl<'s> DriveSink<'s> {
    fn new(host: &'s mut dyn EventSink) -> Self {
        Self { host, records: 0 }
    }

    /// The work the read cost, in the units of [`TURN_UNIT_BUDGET`]: the records it handed, and
    /// one for a read that handed none (a keepalive, a close, a lost link). Never more than the
    /// records a batch can hold: a batch is at most 65535 bytes, so the figure bounds the yields
    /// one read can owe.
    fn units(&self) -> u32 {
        u32::try_from(self.records)
            .unwrap_or(u32::MAX)
            .clamp(1, u32::from(u16::MAX))
    }
}

/// The records `event` hands: one for a record lent, none for an event that carries no record.
fn records_of(event: &IterationEvent<'_, '_>) -> usize {
    usize::from(matches!(event, IterationEvent::InPlace(_)))
}

/// Hand `messages`, the records of a reliable frame at SN 0 a test wrote owned, to `on_event` as
/// the receive hands a frame: encoded, and each record lent where the frame lies
/// (`driver_loop::lend_batch`). Gated as its caller, the shared-memory reply tests, is.
#[cfg(all(
    test,
    feature = "session-extshm",
    feature = "query-get",
    feature = "query-queryable",
    feature = "codec-response-final"
))]
pub(crate) fn deliver_frame_for_test(
    messages: &[NetworkMessage],
    mut on_event: impl FnMut(IterationEvent<'_, '_>),
) {
    let batch: Vec<u8> = messages
        .iter()
        .flat_map(|message| {
            message
                .encode_to_vec()
                .expect("a message a test writes encodes")
        })
        .collect();
    wz_session_core::driver_loop::lend_batch(
        wz_session_core::ext_admit::ChainRules::BUILD,
        &batch,
        true,
        0,
        wz_session_core::qos::Priority::DEFAULT,
        &mut |event: IterationEvent<'_, '_>| on_event(event),
    )
    .expect("the frame walks");
}

impl EventSink for DriveSink<'_> {
    fn event(&mut self, event: IterationEvent<'_, '_>) {
        self.records = self.records.saturating_add(records_of(&event));
        self.host.event(event);
    }

    fn record(&mut self, record: wz_session_core::driver_loop::InPlaceRecord<'_, '_>) {
        self.records = self.records.saturating_add(1);
        self.host.record(record);
    }

    fn end_records(&mut self) {
        self.host.end_records();
    }

    fn judges(&self) -> bool {
        self.host.judges()
    }

    fn admit(&mut self, facts: &JudgedFacts<'_>) -> Admission {
        self.host.admit(facts)
    }

    fn takes_units(&mut self, begun: bool) {
        self.host.takes_units(begun);
    }
}

/// What a caller drives a session with: its observer, its extra deadline, its intake
/// ([`RecordIntake`]) and the stage the loop awaits after each dispatch ([`LoopStages`] and [`ExtraDeadline`]
/// describe each). One trait object of it stands for any set of them, so a library that drives
/// sessions from several places compiles the loop once (`drive_session_dyn`).
/// [`DriveClosures`] is its one implementation.
pub trait LoopHooks {
    /// The stage awaited after a dispatch.
    type Stage: core::future::Future<Output = ()>;
    /// The hooks, lent for one decision.
    fn lend(&mut self) -> DriveHooks<'_>;
    /// The stage to await after a dispatch, or `None` when there is nothing to wait for: a
    /// type-erased stage is boxed, and `None` is what spares the box on the data plane.
    fn after_dispatch(&mut self) -> Option<Self::Stage>;
}

/// A [`LoopHooks`] made of closures.
pub struct DriveClosures<F, G, H, P> {
    /// Each event of the loop ([`IterationEvent`]).
    pub on_event: F,
    /// [`ExtraDeadline::next_ms`].
    pub next_extra_deadline: G,
    /// [`LoopStages::intake`].
    pub intake: H,
    /// [`LoopStages::after_dispatch`], or `None` for no stage this time.
    pub after_dispatch: P,
}

impl<F, G, H, P, S> LoopHooks for DriveClosures<F, G, H, P>
where
    F: FnMut(IterationEvent<'_, '_>),
    G: FnMut() -> Option<u64>,
    H: RecordIntake,
    P: FnMut() -> Option<S>,
    S: core::future::Future<Output = ()>,
{
    type Stage = S;

    fn lend(&mut self) -> DriveHooks<'_> {
        DriveHooks {
            on_event: &mut self.on_event,
            next_extra_deadline: &mut self.next_extra_deadline,
            intake: &mut self.intake,
        }
    }

    fn after_dispatch(&mut self) -> Option<S> {
        (self.after_dispatch)()
    }
}

/// What the drive loop does next, as [`SessionDrive::head`] decides it.
enum Head {
    /// The loop ends with this outcome.
    Done(DriverOutcome),
    /// A request from outside the loop was raised: decide again.
    Again,
    /// Wait for the next thing to happen.
    Wait(Wait),
}

/// What the drive loop waits for.
enum Wait {
    /// The link, and a request from outside the loop: no deadline is armed.
    Link,
    /// The link raced against the wake for a deadline: a handshake phase's (`kind` is the event
    /// its expiry raises) or the Established lease / keepalive one (`kind` is `None`).
    /// `rearm` is the wait in ms of a wake to arm anew; `None` keeps the one armed.
    Deadline {
        kind: Option<crate::session_fsm_unicast::SessionFsmUnicastEvent>,
        rearm: Option<u64>,
    },
}

/// The drive loop's state from one wait to the next, and every decision it takes, apart from
/// the waiting ([`drive_session_until_terminal_with_extra_deadline`] is the waiting). The
/// sans-I/O form of the loop: each method is a function of this state, the session and the
/// hooks lent for the call, so one copy of it serves every caller, whatever closures they
/// drive the session with.
struct SessionDrive {
    // R311il — host-owned handshake deadline tracker (the arming-key
    // staleness logic lives once in wz-session-core; see
    // [`HandshakeDeadlineTracker`]). The engine-free FSM arms no
    // `<send delay>`, so this loop owns every handshake deadline; in
    // Established the keepalive-resetting lease deadline takes over.
    deadline_tracker: HandshakeDeadlineTracker,
    // The session's receive (`UnicastRx`): each unit the link returns is read where it lies,
    // record by record, and its fragments are staged into the receive's Router, the stateful slot
    // pool the engine-free slot FSM cannot own.
    rx: UnicastRx<DriveRouter>,
    // The deadline the wake the loop holds was armed for. Both Established
    // deadlines only move LATER while the session stands (every inbound frame
    // pushes the lease out, every outbound one the keepalive), so a wake armed
    // for an earlier moment is still correct: it wakes early, the loop finds
    // the real deadline still ahead, and re-arms. What it spares is the
    // per-frame cost of recomputing three deadlines (a dozen mutex reads and
    // two clock reads) and of registering and cancelling a timer entry, which
    // on a request/reply round trip is a measurable share of the thread's work.
    //
    // A caller WITHOUT a revision source gives no signal when its deadline
    // moves earlier, so its deadline is recomputed every iteration; the wake is
    // kept all the same while it is armed no later than that deadline, and
    // replaced when the deadline moves earlier. A handshake phase arms it for
    // its own deadline, exactly.
    armed_ms: Option<u64>,
    max_iters: Option<usize>,
    iter: usize,
    // Whether the caller signals its deadline's revisions (`ExtraDeadline::revised`).
    revisable: bool,
}

impl SessionDrive {
    fn new(
        timeouts: &SessionTimeouts,
        actions: &Arc<SessionLinkActions>,
        max_iters: Option<usize>,
        revisable: bool,
    ) -> Self {
        Self {
            deadline_tracker: HandshakeDeadlineTracker::new(*timeouts),
            rx: drive_rx(actions),
            armed_ms: None,
            max_iters,
            iter: 0,
            revisable,
        }
    }

    /// The loop head: whether the loop ends, decides again, or waits, and for what.
    fn head(
        &mut self,
        actions: &Arc<SessionLinkActions>,
        engine: &mut crate::session_fsm_unicast::SessionFsmUnicastMachine<SessionActionsBinding>,
        now: &dyn Fn() -> u64,
        hooks: &mut DriveHooks<'_>,
    ) -> Head {
        if engine.is_in_final_state() {
            return Head::Done(DriverOutcome::Terminated);
        }
        if let Some(limit) = self.max_iters {
            if self.iter >= limit {
                return Head::Done(DriverOutcome::IterationLimit);
            }
            self.iter += 1;
        }
        // R2922 — raise what the session was asked from OUTSIDE this loop (a
        // rail close) before anything else this iteration; the selects of the
        // wait wake on the same slot, so a request reaches a parked loop at once.
        if wz_session_core::drive::check_out_of_band(
            actions,
            engine,
            &mut wz_session_core::driver_loop::Unread,
        ) {
            return Head::Again;
        }
        // R311im — abort + reclaim any reassembly chain past its deadline.
        // Swept once per loop iteration (whenever an event or deadline
        // fires); in Established the lease deadline guarantees the loop
        // iterates well within the reassembly window. The receive's sweep (the
        // one every driver of the receive runs) raises a `ReassemblyTimeout`
        // event when an eviction occurs so the observer sees it.
        // The time of this head, read once for the reassembly sweep and the deadline below. A
        // sweep that reported an eviction ran the observer, whose callbacks take what time they
        // take, so the deadline is then decided at a reading of its own.
        #[cfg(feature = "reassembly")]
        let loop_now_ms = {
            let swept_at = now();
            let mut reported = false;
            let mut report = |event: IterationEvent<'_, '_>| {
                reported = true;
                (hooks.on_event)(event);
            };
            self.rx.sweep(swept_at, &mut report);
            if reported {
                now()
            } else {
                swept_at
            }
        };
        #[cfg(not(feature = "reassembly"))]
        let loop_now_ms = now();
        // This iteration's deadline. During the handshake phases the
        // tracker yields the host-owned handshake deadline; in Established
        // it disarms and the earlier of the lease-expiry deadline and the
        // keepalive TX deadline applies (R311kx — both via the
        // wz-session-core::drive wake helpers, so the arming shares the
        // comparators' arithmetic: baseline max(established_at, any-RX
        // `last_inbound_at` — R311la pico `_received` parity) + the
        // adopted min(local, peer) window; the prior arming read the
        // inbound stamp alone with the local window, so a silent peer
        // left the loop blocked on the link poll forever); in Init /
        // between there is none (block on
        // the link poll). `Some((abs_ms, Some(event)))` = handshake
        // timeout to raise; `Some((abs_ms, None))` = lease / keepalive
        // deadline (-> run both checks, each self-guarded).
        let deadline =
            match self
                .deadline_tracker
                .poll_link(engine.get_current_state(), loop_now_ms, actions)
            {
                Some((deadline_ms, event)) => {
                    // A handshake phase: the armed steady-state wake is not this
                    // iteration's wake and must not outlive the phase it was armed in.
                    self.armed_ms = None;
                    Some((deadline_ms, Some(event)))
                }
                None if self.revisable && self.armed_ms.is_some() => {
                    self.armed_ms.map(|armed_ms| (armed_ms, None))
                }
                // R311y296 — the caller's extra deadline joins the same `min`.
                // With the default `|| None` source this is the two-way `min` of
                // the lease and keepalive deadlines (and `None` when both are absent).
                None => [liveness_deadline(actions), (hooks.next_extra_deadline)()]
                    .into_iter()
                    .flatten()
                    .min()
                    .map(|d| (d, None)),
            };
        let Some((deadline_ms, kind)) = deadline else {
            return Head::Wait(Wait::Link);
        };
        // One wake, kept across iterations (see `armed_ms`). A caller with a revision
        // source keeps it until the source says the deadline moved. A caller without one
        // recomputes the deadline every iteration, and the wake stays while it is armed
        // no later than that deadline: it may wake early, and the wake looks before it
        // acts. A handshake deadline is armed exactly. Without this a timer entry was
        // registered and cancelled for every frame, as `select!` builds even a disabled
        // branch's future.
        let lazy = kind.is_none() && self.revisable;
        let rearm = if wake_rearms(self.armed_ms, deadline_ms, kind.is_some(), lazy) {
            self.armed_ms = Some(deadline_ms);
            Some(deadline_ms.saturating_sub(loop_now_ms))
        } else {
            None
        };
        Head::Wait(Wait::Deadline { kind, rearm })
    }

    /// The wake the loop holds was dropped: the caller revised its deadline.
    fn disarm(&mut self) {
        self.armed_ms = None;
    }

    /// One input of the link, read at `now_ms`, the time its turn read it: the event the link
    /// returned (a unit read where it lies by the session's receive, its records each asked of the
    /// caller's intake and handed to the observer as they are read; the link opened or lost). The
    /// namespace is stripped
    /// and the ingress asked inside the receive's one walk, in that order: a policy governs the
    /// key the strip made, which is also the key this session's own alias table holds. The value
    /// is the work it cost, in turn units ([`DriveSink::units`]).
    fn read(
        &mut self,
        input: LinkEvent,
        actions: &Arc<SessionLinkActions>,
        engine: &mut crate::session_fsm_unicast::SessionFsmUnicastMachine<SessionActionsBinding>,
        now_ms: u64,
        hooks: &mut DriveHooks<'_>,
    ) -> u32 {
        let rx = &mut self.rx;
        let mut input = Some(input);
        let mut units = 1;
        let DriveHooks {
            on_event, intake, ..
        } = hooks;
        intake.read_unit(&mut **on_event, &mut |host: &mut dyn EventSink| {
            let mut hand = DriveSink::new(host);
            if let Some(input) = input.take() {
                read_event(&mut *rx, input, actions, &mut *engine, now_ms, &mut hand);
            }
            units = hand.units();
        });
        units
    }

    /// The armed wake fired. A handshake deadline raises the event its arming state declared
    /// (`*.timeout -> Closing` / accept -> Closed); each of the 5 events has a handler in its
    /// arming state, so the raise always advances out of that state and the loop cannot hot-spin
    /// re-raising. An Established wake was armed for the deadline of some earlier iteration, so
    /// the real one may be further out: the value is whether it is due, and when it is not the
    /// loop arms again and runs no check (the early wake is not a deadline).
    fn fired(
        &mut self,
        kind: Option<crate::session_fsm_unicast::SessionFsmUnicastEvent>,
        actions: &Arc<SessionLinkActions>,
        engine: &mut crate::session_fsm_unicast::SessionFsmUnicastMachine<SessionActionsBinding>,
        now: &dyn Fn() -> u64,
        hooks: &mut DriveHooks<'_>,
    ) -> bool {
        self.armed_ms = None;
        match kind {
            Some(event) => {
                wz_session_core::drive::step_session(
                    engine,
                    event,
                    &mut wz_session_core::driver_loop::Unread,
                );
                false
            }
            None => ![liveness_deadline(actions), (hooks.next_extra_deadline)()]
                .into_iter()
                .flatten()
                .min()
                .is_some_and(|d| d > now()),
        }
    }

    /// The Established deadline is due. Both checks are deadline-self-guarded, so whichever
    /// armed the earlier wake fires and the other reports its within-window verdict truthfully
    /// (R311kx — the keepalive emit runs first: it is wire-side only and must not be starved by
    /// an Expired transition tearing the session down in the same wake).
    fn liveness_checks(
        &mut self,
        actions: &Arc<SessionLinkActions>,
        engine: &mut crate::session_fsm_unicast::SessionFsmUnicastMachine<SessionActionsBinding>,
        now: &dyn Fn() -> u64,
        hooks: &mut DriveHooks<'_>,
    ) {
        #[cfg(feature = "transport-keepalive")]
        {
            let ka_outcome = crate::emission_cost::check_keepalive_timed(actions, now());
            (hooks.on_event)(IterationEvent::KeepAlive(ka_outcome));
        }
        let lease_outcome = check_lease_deadline(actions, engine, now());
        (hooks.on_event)(IterationEvent::Lease(lease_outcome));
    }
}

/// R2702 — `stages.intake` is the loop's INGRESS seam ([`RecordIntake`]). A consumer handed a
/// record cannot withhold it from the others: by the time anything downstream sees it, the
/// decision has been made. So the decision is asked of the receive's one walk, of each record,
/// before the record is handed, whether the walk lends it or decodes it owned.
///
/// The loop strips the session's namespace by itself, inside the same walk, because it lives on
/// the `actions` handle the loop already holds. It cannot reach a policy that lives on the
/// SESSION — the loop has no session — which is exactly the §5.16 client-transport ingress case,
/// so the caller that built the session hands its intake in. `()` judges nothing and is what
/// [`drive_session_until_terminal`] passes.
#[allow(clippy::too_many_arguments)]
pub async fn drive_session_until_terminal_with_extra_deadline<D, F, T, G, H, P, Fut>(
    driver: &mut D,
    actions: &Arc<SessionLinkActions>,
    engine: &mut crate::session_fsm_unicast::SessionFsmUnicastMachine<SessionActionsBinding>,
    max_iters: Option<usize>,
    clock: &T,
    timeouts: &SessionTimeouts,
    on_event: F,
    extra: ExtraDeadline<'_, G>,
    stages: LoopStages<H, P>,
) -> DriverOutcome
where
    D: LinkDriver,
    F: FnMut(IterationEvent<'_, '_>),
    T: TimeSource,
    G: FnMut() -> Option<u64>,
    H: RecordIntake,
    P: FnMut() -> Fut,
    Fut: core::future::Future<Output = ()>,
{
    let LoopStages {
        intake,
        after_dispatch,
    } = stages;
    let mut hooks = DriveClosures {
        on_event,
        next_extra_deadline: extra.next_ms,
        intake,
        after_dispatch: {
            let mut after_dispatch = after_dispatch;
            move || Some(after_dispatch())
        },
    };
    // The loop's state is made once, on the heap: a session's drive runs for the session's life,
    // and held by value it made every future that awaits it (an initiator beside its peer in a
    // test, a demo's task) carry the loop's whole state, frame by frame. One allocation a session.
    Box::pin(drive_core(
        driver,
        actions,
        engine,
        max_iters,
        clock,
        timeouts,
        extra.revised,
        &mut hooks,
    ))
    .await
}

/// The stage a type-erased hook set hands the drive loop after a dispatch ([`LoopHooks`]).
pub type HostStage<'s> = Pin<Box<dyn core::future::Future<Output = ()> + 's>>;

/// [`HostStage`] for a drive that runs on a worker thread.
pub type SendHostStage<'s> = Pin<Box<dyn core::future::Future<Output = ()> + Send + 's>>;

/// The session drive loop over a type-erased hook set, made on the heap: the form for a library
/// that drives sessions from more than one place. Every caller of it shares one compiled loop,
/// however its hooks are made, and the loop's code is not copied into its callers (a call
/// through the box cannot be inlined). Over the node's own link and clock, the ones its faces
/// are opened with. The loop is
/// [`drive_session_until_terminal_with_extra_deadline`]'s; `hooks` stands for its closures.
/// Compiled where the node's link is ([`crate::session_open`], `transport-link-tcp`).
#[cfg(feature = "transport-link-tcp")]
#[allow(clippy::too_many_arguments)]
pub fn drive_session_dyn<'a, 's: 'a>(
    driver: &'a mut crate::session_open::InboundLink,
    actions: &'a Arc<SessionLinkActions>,
    engine: &'a mut crate::session_fsm_unicast::SessionFsmUnicastMachine<SessionActionsBinding>,
    max_iters: Option<usize>,
    clock: &'a TokioTime,
    timeouts: &'a SessionTimeouts,
    revised: Option<&'a tokio::sync::Notify>,
    hooks: &'a mut (dyn LoopHooks<Stage = HostStage<'s>> + 's),
) -> Pin<Box<dyn core::future::Future<Output = DriverOutcome> + 'a>> {
    Box::pin(drive_core(
        driver, actions, engine, max_iters, clock, timeouts, revised, hooks,
    ))
}

/// [`drive_session_dyn`] for a drive that runs on a worker thread: its hooks, its stage and so
/// its loop are `Send`.
#[cfg(feature = "transport-link-tcp")]
#[allow(clippy::too_many_arguments)]
pub fn drive_session_dyn_send<'a, 's: 'a>(
    driver: &'a mut crate::session_open::InboundLink,
    actions: &'a Arc<SessionLinkActions>,
    engine: &'a mut crate::session_fsm_unicast::SessionFsmUnicastMachine<SessionActionsBinding>,
    max_iters: Option<usize>,
    clock: &'a TokioTime,
    timeouts: &'a SessionTimeouts,
    revised: Option<&'a tokio::sync::Notify>,
    hooks: &'a mut (dyn LoopHooks<Stage = SendHostStage<'s>> + Send + 's),
) -> Pin<Box<dyn core::future::Future<Output = DriverOutcome> + Send + 'a>> {
    Box::pin(drive_core(
        driver, actions, engine, max_iters, clock, timeouts, revised, hooks,
    ))
}

/// The session drive loop: [`drive_session_until_terminal_with_extra_deadline`] over a hook set.
/// Its decisions are [`SessionDrive`]'s; what is here is what waits.
#[allow(clippy::too_many_arguments)]
async fn drive_core<D, T, K>(
    driver: &mut D,
    actions: &Arc<SessionLinkActions>,
    engine: &mut crate::session_fsm_unicast::SessionFsmUnicastMachine<SessionActionsBinding>,
    max_iters: Option<usize>,
    clock: &T,
    timeouts: &SessionTimeouts,
    deadline_revised: Option<&tokio::sync::Notify>,
    hooks: &mut K,
) -> DriverOutcome
where
    D: LinkDriver,
    T: TimeSource,
    K: LoopHooks + ?Sized,
{
    // What the loop decides from one wait to the next ([`SessionDrive`]). Every decision is
    // taken there, against the caller's hooks lent for that one call; what stays here is
    // what waits.
    let mut drive = SessionDrive::new(timeouts, actions, max_iters, deadline_revised.is_some());
    let now = || clock.now_monotonic_ms();
    // The Established lease / keepalive wake, kept ARMED across iterations (see
    // [`SessionDrive::armed_ms`], which holds the deadline it was armed for).
    let mut steady_timer = None;
    // The caller's revision wake, kept registered across iterations (see
    // [`wait_revised`]).
    let mut revision = deadline_revised.map(|n| Box::pin(n.notified()));
    let mut turn = Turn::default();
    loop {
        // Decided first, in a statement of its own: a temporary of the `match` head would
        // live to the end of the `match`, across its waits, and hold the lent hooks there.
        let head = drive.head(actions, engine, &now, &mut hooks.lend());
        match head {
            Head::Done(outcome) => return outcome,
            Head::Again => continue,
            Head::Wait(Wait::Deadline { kind, rearm }) => {
                if let Some(remaining_ms) = rearm {
                    steady_timer = Some(Box::pin(clock.sleep(remaining_ms)));
                }
                tokio::select! {
                    // R311y296 — the caller revised its extra deadline while we
                    // were parked on the OLD one. Fall through with no work: the
                    // loop head recomputes `deadline` and re-arms on the new,
                    // possibly much shorter, wake. A spurious wake is harmless
                    // (it just recomputes), which is why the signal needs no
                    // payload and no exactly-once discipline.
                    //
                    // The precondition is what keeps this free for callers with
                    // no revision source: tokio evaluates the branch expression
                    // ONLY when the precondition holds, so `None` costs no
                    // `Notified` register/deregister per iteration.
                    //
                    // The revision may have moved the deadline EARLIER than the
                    // timer armed for the old one, so that timer is dropped and
                    // the loop head arms a new one.
                    _ = wait_revised(&mut revision), if revision.is_some() => {
                        steady_timer = None;
                        drive.disarm();
                        revision = deadline_revised.map(|n| Box::pin(n.notified()));
                    }
                    // R2922 — a request staged from outside the loop. Fall
                    // through: the loop head raises it.
                    _ = actions.out_of_band_signalled() => {}
                    taken = next_input(driver, now) => {
                        // The time the turn read it at, which its stamp takes too.
                        let (input, received_ms) = taken;
                        let units = drive.read(input, actions, engine, received_ms, &mut hooks.lend());
                        after_read(units, true, actions, engine, clock, hooks, &mut turn).await;
                    }
                    // The armed timer fired.
                    _ = wait_armed(&mut steady_timer) => {
                        steady_timer = None;
                        if drive.fired(kind, actions, engine, &now, &mut hooks.lend()) {
                            // Before the loop judges the peer silent, what it has already sent
                            // is read ([`input_waiting`]).
                            if let Some((input, received_ms)) = input_waiting(driver, now) {
                                let units =
                                    drive.read(input, actions, engine, received_ms, &mut hooks.lend());
                                after_read(units, true, actions, engine, clock, hooks, &mut turn)
                                    .await;
                            }
                            drive.liveness_checks(actions, engine, &now, &mut hooks.lend());
                        }
                    }
                }
            }
            Head::Wait(Wait::Link) => {
                // R2922 — the same out-of-band wake as the select arm above.
                let taken = tokio::select! {
                    _ = actions.out_of_band_signalled() => None,
                    taken = next_input(driver, now) => Some(taken),
                };
                let Some((input, received_ms)) = taken else {
                    continue;
                };
                let units = drive.read(input, actions, engine, received_ms, &mut hooks.lend());
                // R2703 — same placement and same park as the select arm; see `after_read`.
                // This arm arms no deadline, so the park finds nothing to keep alive and waits
                // plainly — but it goes through the same seam, because "which arm the loop
                // happened to take" is not a reason for delivery to behave differently.
                after_read(units, false, actions, engine, clock, hooks, &mut turn).await;
            }
        }
    }
}

/// What follows a read of the link that cost `units` of the turn: the session's own buffered
/// deliveries drained (`session_work`), then the caller's stage, both awaited behind the
/// session's liveness duties ([`park_on_drain`]), then the turn charged ([`Turn::after_event`]).
///
/// R2703 — AFTER dispatch, and awaited. A buffered subscription whose consumer is behind
/// suspends the loop right here instead of dropping the sample. It is after the observer because
/// a sample must be delivered before there is anything staged to drain. Through `park_on_drain`
/// rather than directly: the suspension must cost this session's THROUGHPUT and not its LIFE,
/// and keepalive is emitted by this same loop.
///
/// R2708 (open-debt item 785) — THE SESSION'S OWN WORK FIRST, AND WITHOUT BEING ASKED.
/// `actions.core` is the kernel this loop already holds, and its `iteration_work` is where a
/// buffered subscription registers; before it, delivery under backpressure depended on an
/// embedder having wired the host's `after_dispatch`, which most callers leave a no-op. The
/// host's stage still runs, after: an EXTRA rather than the only door. It is CALLED here and
/// awaited inside, rather than called inside: `after_dispatch` is an `FnMut` the loop owns for
/// its whole life, and moving it into a per-read future would move it away.
async fn after_read<T, K>(
    units: u32,
    session_work: bool,
    actions: &Arc<SessionLinkActions>,
    engine: &mut crate::session_fsm_unicast::SessionFsmUnicastMachine<SessionActionsBinding>,
    clock: &T,
    hooks: &mut K,
    turn: &mut Turn,
) where
    T: TimeSource,
    K: LoopHooks + ?Sized,
{
    let session_work = session_work.then(|| actions.core.iteration_work.clone());
    let host_stage = hooks.after_dispatch();
    park_on_drain(
        async move {
            if let Some(session_work) = session_work {
                session_work.drain_all().await;
            }
            if let Some(host_stage) = host_stage {
                host_stage.await;
            }
        },
        actions,
        engine,
        clock,
        hooks,
    )
    .await;
    turn.after_event(units).await;
}

/// How much work one session's loop does in a row before it lets the other tasks of its
/// thread run, in units of one record.
///
/// A loop that finds its link readable takes the next event with no await that suspends, and a
/// read that is served from bytes already buffered does not spend tokio's cooperative budget
/// either, so a session with a backlog kept the thread for as long as the backlog lasted. One
/// session's turn is then as long as its backlog, and a thread that serves N sessions comes
/// back to a session after the SUM of those turns: with 2048 sessions under load and a core
/// that is mostly someone else's, that was longer than the lease (10 s), so a peer's keepalive
/// was not written and the peer closed the session as expired, 1400 to 2000 of 2048 in one
/// run (Layer E7s, `wz_router_hat_keeps_its_links_when_overloaded_and_short_of_cpu`, which
/// failed five runs of five on a build host, and on the commit that was green on the hosted
/// runner).
///
/// Bounding the turn bounds the return. Count the work in UNITS, one unit for each record an
/// read hands ([`DriveSink::units`]); the turn is [`TURN_UNIT_BUDGET`] units, and a session
/// that has yielded comes back after every other task of the thread has had its turn, so it
/// waits for at most `tasks x TURN_UNIT_BUDGET x the cost of a unit / the share of the CPU
/// the thread has`.
///
/// The unit's cost is an UPPER bound that does not need the split of an event's cost between
/// what it pays once (the read, the sequence-number gate, the stamp) and what it pays for each
/// record: an event of k records costs `a + k b`, which is at most `k (a + b)` for k of one or
/// more, and `a + b` is what an event of one record costs. MEASURED on a build host with
/// four cores shared with the clients, Layer E7s, events of one record each: 6.5 to 11 us of
/// wall clock per event across five unloaded runs (the keepalive emission itself 4.5 us, the
/// small write behind it 4 to 11 us). At 11 us, 2048 sessions and a twentieth of a core the
/// bound is 3.6 s, at 6.5 us it is 2.1 s, against the 10 s lease. (Round 3473 wrote 0.7 s
/// from an assumed 2 us an event; the measurement above replaces it.)
///
/// MEASURED over the whole E7s binary at 4 cores, with the turn counted in events, which are
/// units in that workload: no bound lost 3 faces of 2048 and admitted 12 of 320 new sessions
/// to a starved router; a bound of 8 lost none and admitted 320 of 320, at 12.5 us a message
/// against 13.2 for no bound (2048 subscribers, unstarved), so the yield costs nothing that
/// shows; a bound of 32 and 128 also passed on that machine, at 20.3 and 16.3 us, and 128 has
/// a worst-case return about the length of the lease, which is a pass owed to a quiet machine.
///
/// This is deficit round robin (Shreedhar and Varghese, 1995) with the runtime's run queue as
/// the round: each yield is one round for the other tasks, a session is credited one quantum
/// a round, and an event that costs more than the quantum pays the excess in rounds, by
/// yielding as many times, so that whatever the size of its frames every session gets the same
/// share of the thread in the long run ([`Turn::after_event`]).
///
/// The value is `wz_session_core::capacity::LOOP_TURN_UNITS`, which the capacity bounds read too
/// (`docs/router-data-plane-scaling.md` section 7.4): the `q` the model assumes is this one.
const TURN_UNIT_BUDGET: u32 = wz_session_core::capacity::LOOP_TURN_UNITS;

/// What one loop has spent of its turn since it last yielded (see [`TURN_UNIT_BUDGET`]).
#[derive(Default)]
struct Turn {
    spent: u32,
}

impl Turn {
    /// Charge one event of `units` and yield the thread once for each whole quantum the turn
    /// has now spent: the task goes to the back of its runtime's queue, behind whatever woke
    /// while it ran, a timer that fired included. What is left of a quantum carries into the
    /// next event.
    async fn after_event(&mut self, units: u32) {
        self.spent = self.spent.saturating_add(units);
        while self.spent >= TURN_UNIT_BUDGET {
            self.spent -= TURN_UNIT_BUDGET;
            tokio::task::yield_now().await;
        }
    }
}
