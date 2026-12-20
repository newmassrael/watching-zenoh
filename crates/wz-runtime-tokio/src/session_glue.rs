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
// consumers that drive a session (wz-e2e-harness, wz-ap-demo) reach the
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

/// R3b — draw a fresh per-handshake nonce from OS-backed cryptographic
/// entropy. The wz mirror of zenoh drawing `prng.gen::<u64>()` per accepted
/// handshake (its `PseudoRng` is OS-entropy seeded at transport-manager build).
/// Pulls 8 bytes from `getrandom` (the same source as
/// `signing_key_from_os_entropy`) and little-endian-decodes them to a `u64`.
///
/// The no_std session core cannot draw entropy (`getrandom` has no bare-metal
/// backend), so the AP layer draws here and supplies the value to whichever
/// core-side slot needs it. It consumed two, for the same replay reason on two
/// different secrets:
///
/// - the usrpwd / pubkey responder challenge, where a reused nonce lets a
///   captured OpenSyn `{user, hmac}` replay against the responder. Since R2779
///   the session draws those itself, one per method at every InitAck, through
///   the installed [`OsEntropy`] port — the seam's single draw was one value
///   shared by every method (open-debt item 803).
/// - `SessionLinkActions::refresh_cookie_nonce` — the anti-amplification cookie
///   (R311y813). A reused nonce lets a captured OpenSyn cookie echo replay.
///
/// **Ungated as of R311y813** (it was `session-extauth`-only). The cookie
/// consumer is not behind any feature — every acceptor mints a cookie — and
/// `new_session_actions` calls this in every build, so widening the gate adds
/// no dead code to any subset.
///
/// The fallible surface returns `getrandom::Error` for the same
/// sandbox-without-entropy reason as the signing-key draw.
///
/// R2783 — the last in-tree caller, the multilink accept seam's one draw per
/// bundle, is gone: the session draws that challenge at InitAck through the
/// installed [`OsEntropy`] port too. This stays as the public one-shot draw a
/// host can still call; nothing in this tree does.
pub fn nonce_from_os_entropy() -> Result<u64, getrandom::Error> {
    let mut buf = [0u8; 8];
    getrandom::getrandom(&mut buf)?;
    Ok(u64::from_le_bytes(buf))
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
/// The type of [`SessionInitParams::key_gate`], named where the bundle is.
pub use wz_session_core::session_init_params::OutboundKeyGate;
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
// inbound_peer_init_caps slot, the InitSyn dispatch arm, and the
// session_fsm_accepting_path tests) resolve unchanged. The live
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
    // Declare this profile's reassembly budget to the TX side, so an
    // oversize send is refused where the caller can see it instead of being
    // fragmented into a chain this host's own dispatcher would drop
    // mid-stage. The value is the SAME constant `TokioReassembly` stages
    // against — a TX bound that merely agreed with the RX bound would drift
    // the first time one of them moved. The AP build has no bound of its own
    // (`crate::reassembly::REASSEMBLY_CHAIN_CAP`), so nothing is refused here.
    #[cfg(feature = "transport-fragmentation")]
    actions.set_max_reassembly_bytes(crate::reassembly::REASSEMBLY_CHAIN_CAP);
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
    build_declare_kexpr, build_declare_queryable, build_declare_queryable_nonlocal,
    build_declare_subscriber, build_declare_subscriber_nonlocal, build_declare_token,
    build_declare_token_nonlocal, build_undeclare_kexpr, build_undeclare_queryable,
    build_undeclare_subscriber, build_undeclare_token,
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

// InboundFrame + parse_inbound + inbound_to_fsm_event + the
// decode_ext_chain helper moved to wz-session-core::inbound (the MCU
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
use wz_session_core::face_read::{FaceRead, FaceRx, HandedRx};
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

    // Holds nothing past a unit: each unit is a take of its own.
    fn runs_on(&mut self) -> bool {
        false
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
                now_ms,
            });
            read.walk_handed(LentDatagram::frame(&frame.bytes), now_ms, hand);
        }
        LinkEvent::Ready => {
            let outcome = wz_session_core::drive::dispatch_link_ready(engine);
            hand.event(IterationEvent::Poll(&outcome));
        }
        LinkEvent::Lost { cause } => {
            let outcome = wz_session_core::drive::dispatch_link_lost(engine, cause);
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
/// is the keepalive one — baseline + `adopted_lease_ms / 3`, i.e. ~3333 ms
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

    // Holds nothing past a unit: each unit is a take of its own.
    fn runs_on(&mut self) -> bool {
        false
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
    /// The reading of the clock the read was handed.
    now_ms: u64,
}

impl<Router: RxReassembly> FaceRx for PushedRx<'_, Router> {
    fn take_held<F: EventSink>(&mut self, _now_ms: u64, _sink: &mut F) -> bool {
        false
    }

    fn serve<F: EventSink>(&mut self, _now_ms: u64, _sink: &mut F) -> bool {
        false
    }

    fn time_now(&mut self) -> (u64, bool) {
        (self.now_ms, false)
    }

    fn holds_input(&self) -> bool {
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
/// the receive hands a frame (`deliver_frame_at_for_test`). Built where a test that hands
/// frames is: the gate is the union of its callers' gates (a Push delivered, a subscriber's or a
/// queryable's declaration or interest, a query answered, a liveliness token, a reconnect's
/// interest), so that no feature set builds it without a caller, nor a caller without it.
#[cfg(all(
    test,
    any(
        all(feature = "codec-push", feature = "pubsub-put"),
        feature = "declare-subscriber",
        all(feature = "query-queryable", feature = "codec-response-final"),
        all(feature = "liveliness-subscriber", feature = "liveliness-token"),
        all(
            feature = "query-queryable",
            feature = "declare-queryable",
            feature = "declare-final",
            feature = "liveliness-token"
        ),
        all(
            feature = "session-matching",
            feature = "query-queryable",
            feature = "declare-queryable"
        ),
        all(feature = "session-reconnect", feature = "declare-interest"),
        all(
            feature = "transport-multicast",
            feature = "codec-push",
            feature = "declare-interest",
            feature = "liveliness-token"
        ),
        all(
            feature = "transport-multicast",
            feature = "transport-unicast",
            feature = "codec-push",
            feature = "query-get",
            feature = "codec-response-final"
        )
    )
))]
pub(crate) fn deliver_frame_for_test(
    messages: &[NetworkMessage],
    on_event: impl FnMut(IterationEvent<'_, '_>),
) {
    deliver_frame_at_for_test(messages, true, 0, on_event);
}

/// Hand `messages`, the records of a frame a test wrote owned, `reliable` and at `sn`, to
/// `on_event` as the receive hands a frame: encoded, and each record lent where the frame lies
/// (`driver_loop::lend_batch`). Gated as `deliver_frame_for_test`, which calls it; every test
/// that names a reliability or an SN is under that gate too.
#[cfg(all(
    test,
    any(
        all(feature = "codec-push", feature = "pubsub-put"),
        feature = "declare-subscriber",
        all(feature = "query-queryable", feature = "codec-response-final"),
        all(feature = "liveliness-subscriber", feature = "liveliness-token"),
        all(
            feature = "query-queryable",
            feature = "declare-queryable",
            feature = "declare-final",
            feature = "liveliness-token"
        ),
        all(
            feature = "session-matching",
            feature = "query-queryable",
            feature = "declare-queryable"
        ),
        all(feature = "session-reconnect", feature = "declare-interest"),
        all(
            feature = "transport-multicast",
            feature = "codec-push",
            feature = "declare-interest",
            feature = "liveliness-token"
        ),
        all(
            feature = "transport-multicast",
            feature = "transport-unicast",
            feature = "codec-push",
            feature = "query-get",
            feature = "codec-response-final"
        )
    )
))]
pub(crate) fn deliver_frame_at_for_test(
    messages: &[NetworkMessage],
    reliable: bool,
    sn: u64,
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
        reliable,
        sn,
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

    fn runs_on(&mut self) -> bool {
        self.host.runs_on()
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
        if wz_session_core::drive::check_out_of_band(actions, engine) {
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
                wz_session_core::drive::step_session(engine, event);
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

#[cfg(test)]
mod turn_tests {
    use super::{Turn, TURN_UNIT_BUDGET};
    use core::future::Future;
    // What the charging tests read, each a Push's frame.
    #[cfg(feature = "codec-push")]
    use {
        super::DriveSink,
        wz_session_core::driver_loop::{DriverLoopOutcome, EventSink, IterationEvent},
        wz_session_core::link::LostCause,
        wz_session_core::network_message::NetworkMessage,
        wz_session_core::qos::Priority,
    };

    /// How many times charging `units` to `turn` suspends the task before it returns, which
    /// is how many rounds the other tasks of the thread get.
    fn yields(turn: &mut Turn, units: u32) -> usize {
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        let mut charged = core::pin::pin!(turn.after_event(units));
        let mut suspended = 0;
        while charged.as_mut().poll(&mut cx).is_pending() {
            suspended += 1;
            assert!(suspended < 1_000_000, "a charge never ends");
        }
        suspended
    }

    /// A turn is bounded: the events before the budget's last go through without
    /// suspending, the one that spends it yields the thread once, and the next turn starts
    /// from zero. Without the yield one session with a backlog keeps its thread until the
    /// backlog is gone (see [`TURN_UNIT_BUDGET`]).
    #[test]
    fn a_turn_yields_the_thread_once_per_budget_of_units() {
        let mut turn = Turn::default();
        for taken in 1..TURN_UNIT_BUDGET {
            assert_eq!(
                yields(&mut turn, 1),
                0,
                "unit {taken} of {TURN_UNIT_BUDGET} must not suspend"
            );
        }
        assert_eq!(
            yields(&mut turn, 1),
            1,
            "the unit that spends the budget yields"
        );
        assert_eq!(yields(&mut turn, 1), 0, "the next turn starts from zero");
    }

    /// An event that costs more than a turn pays the excess in rounds, as deficit round
    /// robin does: it yields once for each whole quantum it overdrew, and what is left of a
    /// quantum is charged to the event after it.
    #[test]
    fn an_event_larger_than_the_turn_yields_the_rounds_it_overdrew() {
        let mut turn = Turn::default();
        let big = 3 * TURN_UNIT_BUDGET + 2;
        assert_eq!(yields(&mut turn, big), 3, "three whole quanta");
        // Two units are left over: five more make seven, one short of a quantum, and one
        // more completes it.
        assert_eq!(yields(&mut turn, TURN_UNIT_BUDGET - 3), 0, "one short");
        assert_eq!(
            yields(&mut turn, 1),
            1,
            "the carried two and these make eight"
        );
    }

    /// The units a read of frames of `records` Pushes each costs its sink: the sink charges the
    /// records the frames' walks lend it.
    #[cfg(feature = "codec-push")]
    fn charged(frames: &[usize]) -> u32 {
        let push = NetworkMessage::Push(Box::new(
            wz_session_core::push_build::build_push_literal("k", b"v").expect("a literal put"),
        ))
        .encode_to_vec()
        .expect("a put encodes");
        let mut on_event = |_: IterationEvent<'_, '_>| {};
        let mut intake = ();
        let mut host = super::HostSink::new(&mut on_event, &mut intake);
        let mut sink = DriveSink::new(&mut host);
        for &records in frames {
            let batch = push.repeat(records);
            wz_session_core::driver_loop::lend_batch(
                wz_session_core::ext_admit::ChainRules::BUILD,
                &batch,
                true,
                0,
                Priority::DEFAULT,
                &mut sink,
            )
            .expect("the frame walks");
        }
        sink.units()
    }

    /// A read is charged for the records its frames' walks lend, and a read that lends none, or
    /// whose events are not frames at all, is charged one. Red on a sink that charges per event,
    /// or that charges a read with no record nothing.
    #[cfg(feature = "codec-push")]
    #[test]
    fn an_event_is_charged_the_records_it_carries() {
        assert_eq!(charged(&[0]), 1, "an empty frame still costs a read");
        assert_eq!(charged(&[1]), 1);
        assert_eq!(charged(&[37]), 37);
        assert_eq!(
            charged(&[3, 4]),
            7,
            "a read of two frames is charged the records of both"
        );
        let mut on_event = |_: IterationEvent<'_, '_>| {};
        let mut intake = ();
        let mut host = super::HostSink::new(&mut on_event, &mut intake);
        let mut sink = DriveSink::new(&mut host);
        sink.event(IterationEvent::Poll(&DriverLoopOutcome::LinkLost(
            LostCause::PeerClosed,
        )));
        assert_eq!(sink.units(), 1, "an event that is not a frame costs one");
    }
}

// init_cbyte / pack_sn_res moved to wz-session-core::handshake_encode
// alongside encode_init (their sole production caller). The orphaned
// decode_ext_chain doc that had drifted onto init_cbyte was dropped —
// decode_ext_chain itself lives in wz-session-core::inbound.

// R311il — the Lua-binding helpers (`bind_close_reason`, `bind_bool`, the
// `bind_unit` / `bind_guard` imports, the `dispatch_script` test shim, and
// the build-audited `REGISTERED_SCRIPT_NAMES` mirror) were retired with
// the engine-free migration. The 18 actions are now native trait methods
// on `SessionActionsBinding` (above) and the 3 accept guards are
// `SessionLinkActions` methods (`cookie_valid` / `half_open_cap_available`
// / `accept_rate_token`); the compiler enforces the action set via the
// generated `SessionFsmUnicastActions` trait, so the build-time script
// name audit (`build.rs::audit_script_names`) is no longer needed and was
// removed with the crate's build.rs.

#[cfg(test)]
mod tests {
    use super::*;
    // The builder + frame coverage tests moved to wz-session-core's
    // *_build / frame_encode modules (co-located with the code they test),
    // so the wz-codecs types they named (PushOwnedVariant / DeclareOwnedVariant
    // / Wireexpr* / Push) left with them. The only remaining session_glue
    // test users are the action-layer tests: wire_const → send_close wire
    // bytes + reassembly Fragment tests; TestWire `.wire()` → send_request /
    // send_push wire-byte + reassembly tests.
    #[cfg(any(feature = "codec-close", feature = "reassembly"))]
    use wz_codecs::wire_const;
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "reassembly"
    ))]
    use wz_codecs_test_support::TestWire;

    /// A driver that records what it is asked to send, after one real await on
    /// the runtime that drives it.
    struct RecordingDriver(Arc<std::sync::Mutex<Vec<Vec<u8>>>>);

    impl LinkDriver for RecordingDriver {
        async fn open(&mut self) -> std::io::Result<()> {
            Ok(())
        }

        async fn send(&mut self, frame: &TxFrame<'_>, _: Reliability) -> std::io::Result<()> {
            tokio::task::yield_now().await;
            self.0.lock().unwrap().push(frame.bytes.to_vec());
            Ok(())
        }

        async fn close(&mut self) -> std::io::Result<()> {
            Ok(())
        }

        async fn poll_event(&mut self) -> crate::LinkEvent {
            core::future::pending().await
        }
    }

    /// The adapter's blocking calls work from a runtime WORKER, which is where
    /// a script action fired by a session loop runs. A bare
    /// `Handle::block_on` there panics ("Cannot start a runtime from within a
    /// runtime"); the bridge releases the worker instead.
    ///
    /// CONTROL: put `self.handle.block_on` back in `send_blocking` and this
    /// panics on the first send.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_link_adapter_sends_from_a_runtime_worker() {
        let sent = Arc::new(std::sync::Mutex::new(Vec::new()));
        let adapter = TokioLinkDriverAdapter::new(
            RecordingDriver(Arc::clone(&sent)),
            tokio::runtime::Handle::current(),
        );
        adapter.open_blocking();
        assert!(matches!(
            adapter.send_blocking(b"frame", Reliability::Reliable),
            LinkSendOutcome::Sent
        ));
        adapter.close(wz_session_core::link::CloseWait::Room);
        assert_eq!(*sent.lock().unwrap(), vec![b"frame".to_vec()]);
    }

    /// A session is not made over a link an end of whose locator is past the build's bound, the
    /// refusal naming its length, and is over one whose locators are of the bound (the CONTROL).
    /// Turned red by a bundle made without asking the link for its ends
    /// (`new_session_actions`'s `ends_held_whole`), whose readers would be told an end that is not
    /// the link's.
    #[test]
    fn a_link_whose_end_is_past_the_bound_makes_no_session() {
        struct Piped(String);
        impl BoxedLinkDriver for Piped {
            fn send_blocking(&self, _: &[u8], _: Reliability) -> LinkSendOutcome {
                LinkSendOutcome::Sent
            }
            fn open_blocking(&self) {}
            fn close(&self, _: wz_session_core::link::CloseWait) {}
            fn link_ends(&self) -> Option<wz_session_core::link::LinkEnds<'_>> {
                Some(wz_session_core::link::LinkEnds::named(
                    LinkKind::Unixpipe,
                    "/tmp/p",
                    &self.0,
                ))
            }
        }
        let bound = wz_session_core::caps::MAX_LOCATOR_LEN;
        let made = |locator: usize| {
            new_session_actions(
                Arc::new(Piped("p".repeat(locator - "unixpipe/".len()))),
                wz_runtime_tokio_test_support::fixture_session_init_params(),
                TokioTime::new(),
            )
            .map(|_| ())
        };
        assert_eq!(made(bound), Ok(()), "CONTROL");
        assert_eq!(
            made(bound + 1),
            Err(SessionNotMade::LocatorTooLong(
                wz_session_core::link::LocatorTooLong { len: bound + 1 }
            ))
        );
    }

    /// A session whose `datagram-fragment-pacing` policy is on is not made while its limits leave
    /// the burst or the gap at 0, which states none, the refusal naming that limit; it is made once
    /// both are stated (the CONTROL), and with the policy off whatever they hold. Turned red by a
    /// bundle made without asking `fragment_pacing::admit` (`new_session_actions`), whose links
    /// would pace on a number nobody stated. A build whose domains leave a value out skips it.
    #[test]
    fn a_session_under_pacing_that_states_no_burst_or_gap_is_not_made() {
        use wz_session_core::fragment_pacing::PacingUnstated;
        use wz_session_core::policy::DatagramFragmentPacing;
        let made = |pacing, burst: usize, gap_us: usize| {
            let mut params = wz_runtime_tokio_test_support::fixture_session_init_params();
            params.policy.select_datagram_fragment_pacing(pacing).ok()?;
            params.limits.select_datagram_fragment_burst(burst).ok()?;
            params.limits.select_datagram_fragment_gap_us(gap_us).ok()?;
            Some(
                new_session_actions(
                    Arc::new(wz_runtime_tokio_test_support::NoopOutboundDriver::default()),
                    params,
                    TokioTime::new(),
                )
                .map(|_| ()),
            )
        };
        let on = DatagramFragmentPacing::On;
        let Some(control) = made(on, 4, 1_000) else {
            return;
        };
        assert_eq!(control, Ok(()), "CONTROL: both stated");
        assert_eq!(
            made(on, 0, 1_000),
            Some(Err(SessionNotMade::FragmentPacing(PacingUnstated::Burst)))
        );
        assert_eq!(
            made(on, 4, 0),
            Some(Err(SessionNotMade::FragmentPacing(PacingUnstated::Gap)))
        );
        if let Some(off) = made(DatagramFragmentPacing::Off, 0, 0) {
            assert_eq!(off, Ok(()), "the policy off reads neither");
        }
    }

    /// A loop head reads the clock once: the reassembly sweep and the deadline are decided at one
    /// reading, which a sweep that evicted nothing leaves standing. Counted through the `now` the
    /// head is lent, so no clock decides the count.
    #[cfg(feature = "reassembly")]
    #[test]
    fn a_loop_head_reads_the_clock_once() {
        let outbound: Arc<dyn BoxedLinkDriver + Send + Sync> =
            Arc::new(wz_runtime_tokio_test_support::NoopOutboundDriver::default());
        let actions = new_session_actions(
            outbound,
            wz_runtime_tokio_test_support::fixture_session_init_params(),
            TokioTime::new(),
        )
        .expect("the heap has room");
        let mut engine = new_session_engine(&actions);
        engine.initialize().unwrap_or_else(|never| match never {});
        let mut drive = SessionDrive::new(&SessionTimeouts::spec_defaults(), &actions, None, false);
        let reads = core::cell::Cell::new(0u32);
        let now = || {
            reads.set(reads.get() + 1);
            0
        };
        let mut hooks = DriveClosures {
            on_event: |_: IterationEvent<'_, '_>| {},
            next_extra_deadline: || -> Option<u64> { None },
            intake: (),
            after_dispatch: || None::<core::future::Ready<()>>,
        };
        let _ = drive.head(&actions, &mut engine, &now, &mut hooks.lend());
        assert_eq!(reads.get(), 1, "a head reads the clock once");
    }

    /// A link that returns `frame` once and then has nothing more to read.
    #[cfg(any(feature = "codec-keep-alive", feature = "codec-push"))]
    struct OneFrame(Option<Vec<u8>>);

    #[cfg(any(feature = "codec-keep-alive", feature = "codec-push"))]
    impl LinkDriver for OneFrame {
        async fn open(&mut self) -> std::io::Result<()> {
            Ok(())
        }

        async fn send(&mut self, _: &TxFrame<'_>, _: Reliability) -> std::io::Result<()> {
            Ok(())
        }

        async fn close(&mut self) -> std::io::Result<()> {
            Ok(())
        }

        async fn poll_event(&mut self) -> crate::LinkEvent {
            match self.0.take() {
                Some(bytes) => crate::LinkEvent::Rx(crate::RxFrame::new(bytes)),
                None => core::future::pending().await,
            }
        }
    }

    /// A turn of the loop reads the clock once, when the link has returned what it read
    /// (`next_input`), and hands that reading back for the loop's own use and its read. A control message the receive reads where it lies
    /// (a KeepAlive here) is stamped at the session's own clock, as the in-place read of every
    /// message that is not a `Frame` stamps it, and not at the turn's reading, which is far from
    /// that clock. A link takes a KeepAlive only once its session is open (the link's step,
    /// `wz_session_core::link_step`), so the session is stood open first. Turned red by a turn
    /// that reads the clock twice, or by a control read that carries the turn's time down to its
    /// stamp.
    #[cfg(feature = "codec-keep-alive")]
    #[tokio::test]
    async fn a_turn_reads_the_clock_once_and_a_control_message_keeps_the_sessions_clock() {
        const TURN_MS: u64 = 7_000_000;
        let outbound: Arc<dyn BoxedLinkDriver + Send + Sync> =
            Arc::new(wz_runtime_tokio_test_support::NoopOutboundDriver::default());
        let actions = new_session_actions(
            outbound,
            wz_runtime_tokio_test_support::fixture_session_init_params(),
            TokioTime::new(),
        )
        .expect("the heap has room");
        let mut engine = new_session_engine(&actions);
        engine.initialize().unwrap_or_else(|never| match never {});
        wz_runtime_tokio_test_support::drive_to_established(&mut engine);
        assert_eq!(
            actions.link.fact_last_inbound_at(|stamp| *stamp),
            None,
            "CONTROL: the session's establishment by its machine received nothing"
        );
        let mut link = OneFrame(Some(vec![wz_codecs::wire_const::T_MID_KEEP_ALIVE]));
        let reads = core::cell::Cell::new(0u32);
        let (input, at) = next_input(&mut link, || {
            reads.set(reads.get() + 1);
            TURN_MS
        })
        .await;
        read_event(
            &mut drive_rx(&actions),
            input,
            &actions,
            &mut engine,
            at,
            &mut FirstOutcome(None),
        );
        assert_eq!(
            (reads.get(), at),
            (1, TURN_MS),
            "the turn reads the clock once and hands the reading back"
        );
        let stamp = actions.link.fact_last_inbound_at(|stamp| *stamp);
        assert!(stamp.is_some(), "the KeepAlive is a receipt");
        assert_ne!(
            stamp,
            Some(TURN_MS),
            "a control message is stamped at the session's clock, not the turn's reading"
        );
    }

    /// A link's opening and its loss, read through the one read every read of a tokio link goes by
    /// (`read_event`), reach the session's machine and are handed as outcomes, beside the walk a
    /// datagram takes: the opening is the machine's `LinkOpened`, which the handshake's answers
    /// then move on to `Established` (the CONTROL that the opening was told), and the loss of the
    /// established link ends its session, the cause handed with it. Turned red by a read that
    /// hands either event to the walk or drops it: no outcome, the handshake stalled before
    /// `Established`, or a session still up after its link was lost.
    #[tokio::test]
    async fn a_links_opening_and_loss_reach_the_session_through_the_one_read() {
        use crate::session_fsm_unicast::{
            SessionFsmUnicastEvent as E, SessionFsmUnicastState as S,
        };
        use wz_session_core::link::LostCause;
        let outbound: Arc<dyn BoxedLinkDriver + Send + Sync> =
            Arc::new(wz_runtime_tokio_test_support::NoopOutboundDriver::default());
        let actions = new_session_actions(
            outbound,
            wz_runtime_tokio_test_support::fixture_session_init_params(),
            TokioTime::new(),
        )
        .expect("the heap has room");
        let mut engine = new_session_engine(&actions);
        engine.initialize().unwrap_or_else(|never| match never {});
        engine.process_event(E::OutboundStart);
        let mut rx = drive_rx(&actions);
        let mut opened = FirstOutcome(None);
        read_event(
            &mut rx,
            LinkEvent::Ready,
            &actions,
            &mut engine,
            0,
            &mut opened,
        );
        assert!(
            matches!(opened.0, Some(DriverLoopOutcome::AdvancedFsm)),
            "the opening is handed as an outcome; got {:?}",
            opened.0
        );
        for event in [E::InitAckReceived, E::OpenAckReceived] {
            engine.process_event(event);
        }
        assert_eq!(
            engine.get_current_state(),
            S::Established,
            "CONTROL: the opening moved the machine on to its handshake"
        );
        let mut lost = FirstOutcome(None);
        read_event(
            &mut rx,
            LinkEvent::Lost {
                cause: LostCause::PeerClosed,
            },
            &actions,
            &mut engine,
            0,
            &mut lost,
        );
        assert!(
            matches!(
                lost.0,
                Some(DriverLoopOutcome::LinkLost(LostCause::PeerClosed))
            ),
            "the loss is handed as an outcome with its cause; got {:?}",
            lost.0
        );
        assert_ne!(
            engine.get_current_state(),
            S::Established,
            "the loss of the link ends its session"
        );
    }

    /// The Pushes one reliable frame carrying one Push hands the observer of an established
    /// session's drive loop, driven with `intake`, lent where the frame lies.
    #[cfg(feature = "codec-push")]
    async fn pushes_handed<H: RecordIntake>(intake: H) -> usize {
        pushes_handed_on(intake, |_, wire| wire).await
    }

    /// [`pushes_handed`], the session and the frame's wire made by `prepare` first: the wire
    /// the link returns is what `prepare` answers for the established session and the frame.
    #[cfg(feature = "codec-push")]
    async fn pushes_handed_on<H: RecordIntake>(
        intake: H,
        prepare: impl FnOnce(&Arc<SessionLinkActions>, Vec<u8>) -> Vec<u8>,
    ) -> usize {
        use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;
        let outbound: Arc<dyn BoxedLinkDriver + Send + Sync> =
            Arc::new(wz_runtime_tokio_test_support::NoopOutboundDriver::default());
        let actions = new_session_actions(
            outbound,
            wz_runtime_tokio_test_support::fixture_session_init_params(),
            TokioTime::new(),
        )
        .expect("the heap has room");
        let mut engine = new_session_engine(&actions);
        engine.initialize().unwrap_or_else(|never| match never {});
        for event in [
            E::OutboundStart,
            E::LinkOpened,
            E::InitAckReceived,
            E::OpenAckReceived,
        ] {
            engine.process_event(event);
        }
        let push = wz_codecs_test_support::with_empty_inline_put(wz_codecs::lent::Push {
            header: 0x1D,
            ..wz_codecs::lent::Push::default()
        })
        .encode_to_vec();
        let mut wire = vec![0x25, 0x01];
        wire.extend(push);
        let wire = prepare(&actions, wire);
        let mut link = OneFrame(Some(wire));
        let mut lent = 0usize;
        let _ = drive_session_until_terminal_with_extra_deadline(
            &mut link,
            &actions,
            &mut engine,
            Some(1),
            &TokioTime::new(),
            &SessionTimeouts::spec_defaults(),
            |event: IterationEvent<'_, '_>| {
                if event.delivers_push() {
                    lent += 1;
                }
            },
            ExtraDeadline {
                next_ms: || None,
                revised: None,
            },
            LoopStages {
                intake,
                after_dispatch: || core::future::ready(()),
            },
        )
        .await;
        lent
    }

    /// A session that compresses its batches reads a frame out of the batch inflated where the
    /// inflate put it: its Push is lent as an uncompressed frame's is. Red on a receive that hands
    /// nothing out of a compressed batch.
    #[cfg(all(feature = "codec-push", feature = "session-extcompression"))]
    #[tokio::test]
    async fn a_compressed_batch_is_read_where_it_is_inflated() {
        let handed = pushes_handed_on((), |actions, wire| {
            actions.set_compression_offer(true);
            actions.negotiate_compression_against_peer(true);
            actions.enter_established();
            assert!(actions.compresses_batches(), "CONTROL: the link compresses");
            wz_session_core::compression::compress_batch(&wire)
        })
        .await;
        assert_eq!(handed, 1, "the Push is lent out of the inflated batch");
    }

    /// The drive loop reads a frame where the link returned it: its Push is lent to the observer,
    /// whatever host reads it; and a host whose ingress refuses it is asked once and hands nothing
    /// on. Red on a loop that hands the Push nowhere, and on one that asks no ingress.
    #[cfg(feature = "codec-push")]
    #[tokio::test]
    async fn the_drive_loop_lends_a_frames_push_and_asks_its_ingress() {
        /// An ingress that refuses every record, counting the records it is asked about.
        struct Refuses<'a>(&'a core::cell::Cell<usize>);
        impl RecordIntake for Refuses<'_> {
            fn judges(&self) -> bool {
                true
            }
            fn admit(&mut self, _facts: &JudgedFacts<'_>) -> Admission {
                self.0.set(self.0.get() + 1);
                Admission::Drop
            }
        }
        assert_eq!(
            pushes_handed(()).await,
            1,
            "the Push is lent where its frame lies"
        );
        let asked = core::cell::Cell::new(0);
        assert_eq!(
            pushes_handed(Refuses(&asked)).await,
            0,
            "a record its ingress refuses is handed nowhere"
        );
        assert_eq!(
            asked.get(),
            1,
            "the ingress is asked once for the one record"
        );
    }

    /// A host whose intake hands a hand of its own to each read (a router's run of its tables) is
    /// handed each record of a frame through that hand's `record`, read where the frame lies by the
    /// face's walk, and nothing of it as an event; the observer, which that hand does not pass on
    /// to, sees none. CONTROL: the default hand passes the Push on (`pushes_handed(())`). Turned
    /// red by a read that hands the intake's hand records as events, or hands the records to a
    /// sink of its own around the intake's (`SessionDrive::read`).
    #[cfg(feature = "codec-push")]
    #[tokio::test]
    async fn an_intakes_own_hand_is_handed_each_record_of_a_frame() {
        /// What the intake's hand was handed: records, and events that carry one.
        #[derive(Default)]
        struct Seen {
            records: usize,
            carried: usize,
        }
        /// An intake that hands each read a hand of its own, which keeps what it is handed.
        struct OwnHand<'a>(&'a core::cell::RefCell<Seen>);
        struct Keeps<'a>(&'a core::cell::RefCell<Seen>);
        impl EventSink for Keeps<'_> {
            fn record(&mut self, _record: wz_session_core::driver_loop::InPlaceRecord<'_, '_>) {
                self.0.borrow_mut().records += 1;
            }
            fn event(&mut self, event: IterationEvent<'_, '_>) {
                if matches!(event, IterationEvent::InPlace(_)) {
                    self.0.borrow_mut().carried += 1;
                }
            }

            // A test hand: each unit is a take of its own.
            fn runs_on(&mut self) -> bool {
                false
            }

            fn takes_units(&mut self, _begun: bool) {}
        }
        impl RecordIntake for OwnHand<'_> {
            fn read_unit(
                &mut self,
                _on_event: &mut dyn FnMut(IterationEvent<'_, '_>),
                read: &mut dyn FnMut(&mut dyn EventSink),
            ) {
                read(&mut Keeps(self.0));
            }
        }
        assert_eq!(pushes_handed(()).await, 1, "CONTROL: the default hand");
        let seen = core::cell::RefCell::new(Seen::default());
        assert_eq!(
            pushes_handed(OwnHand(&seen)).await,
            0,
            "the observer sees what the intake's hand passes on, here nothing"
        );
        let seen = seen.into_inner();
        assert_eq!(
            (seen.records, seen.carried),
            (1, 0),
            "the frame's one Push handed as a record"
        );
    }

    /// R69 / R311ei — `signing_key_from_os_entropy` yields a 32-byte
    /// key (satisfies the >= 32 invariant by construction) and two
    /// successive calls produce distinct material with overwhelming
    /// probability (collision space = 2^256, never observed in
    /// practice). The test asserts both surfaces: length (via the
    /// public `len()`) AND distinctness — observed through the cookie
    /// MAC since the raw key bytes are private to wz-session-core. A
    /// regression that wires a constant entropy source (zero-fill,
    /// counter, etc.) fires loud on the distinctness assertion.
    #[test]
    fn signing_key_from_os_entropy_yields_distinct_32_byte_keys() {
        let a = signing_key_from_os_entropy().expect("AP entropy available");
        let b = signing_key_from_os_entropy().expect("AP entropy available");
        assert_eq!(a.len(), 32, "OS-entropy key must be 32 bytes");
        assert_eq!(b.len(), 32);
        // Distinctness is observed through the cookie MAC (the raw key
        // bytes are not publicly readable): distinct keys over the same
        // peer_zid produce distinct cookies.
        let peer_zid = vec![0x01, 0x02, 0x03, 0x04];
        assert_ne!(
            generate_cookie_hmac_sha256(&a, &peer_zid, 0),
            generate_cookie_hmac_sha256(&b, &peer_zid, 0),
            "two OS-entropy keys must produce distinct cookies (2^256 space)"
        );
    }

    /// R311y813 — the AP's one source draws a fresh cookie nonce for each handshake of each
    /// bundle. A bundle holds no source, so no nonce before its first InitAck; the binding's
    /// source draws one there, and two draws, on one bundle or on two, are not one value. A
    /// regression that hoists the draw to a process-wide constant fails on distinctness.
    #[test]
    fn the_ap_source_draws_a_distinct_cookie_nonce_per_handshake() {
        use crate::session_glue::OsEntropy;
        let mk = || {
            let outbound: Arc<dyn BoxedLinkDriver + Send + Sync> =
                Arc::new(wz_runtime_tokio_test_support::NoopOutboundDriver::default());
            new_session_actions(
                outbound,
                wz_runtime_tokio_test_support::fixture_session_init_params(),
                TokioTime::new(),
            )
            .expect("the heap has room")
        };
        let (a, b) = (mk(), mk());
        assert_eq!(
            a.cookie_nonce(),
            None,
            "a bundle keeps no source, so it holds no nonce before its first InitAck"
        );
        assert!(a.draw_cookie_nonce(&mut OsEntropy) && b.draw_cookie_nonce(&mut OsEntropy));
        let first = a.cookie_nonce();
        assert_ne!(
            first,
            b.cookie_nonce(),
            "each bundle's handshake draws its OWN nonce -- a shared one makes every \
             acceptor on this node mint the same cookie for a given peer"
        );
        assert!(a.draw_cookie_nonce(&mut OsEntropy));
        assert_ne!(
            first,
            a.cookie_nonce(),
            "a second handshake on one bundle draws its own"
        );
    }

    // init_cbyte / pack_sn_res unit tests moved to
    // wz-session-core::handshake_encode (co-located with the fns).

    // ── R121e — outbound Push/Frame builder coverage ──

    /// R121j-5c-e2e — `SessionLinkActions::send_response` emits the
    /// exact same wire bytes as the underlying
    /// `encode_frame_with_response` helper with the SN drawn from
    /// `next_outbound_frame_sn`. The action layer must not silently
    /// transform the Response between the builder and the wire.
    #[cfg(feature = "codec-response")]
    #[test]
    fn send_response_emits_reliable_frame_with_seeded_sn() {
        // The wire-byte assertion depends on initial_sn (it seeds the
        // Frame SN), so override only that field on the
        // `fixture_session_init_params()` SSOT.
        let mut params = wz_runtime_tokio_test_support::fixture_session_init_params();
        params.initial_sn = 100;
        let (actions, driver) = crate::test_fixtures::recording_actions_with_params(params);

        let response = ResponseReplyBuilder::new(
            42,
            wz_session_core::wire_key::WireKey::literal("home/temp").expect("a literal key"),
            b"21.0",
        )
        .build()
        .unwrap();
        let expected_wire = encode_frame_with_response(
            100,
            ResponseReplyBuilder::new(
                42,
                wz_session_core::wire_key::WireKey::literal("home/temp").expect("a literal key"),
                b"21.0",
            )
            .build()
            .unwrap(),
            /*reliable=*/ true,
        );
        actions.send_response(response);

        assert_eq!(
            driver.frame_count(),
            1,
            "exactly one send_blocking call per send_response"
        );
        assert_eq!(
            driver.frame_bytes(0),
            expected_wire,
            "wire bytes must match encode_frame_with_response output byte-for-byte"
        );
        assert_eq!(
            driver.frame_reliability(0),
            Reliability::Reliable,
            "Reply data delivery pinned reliable at the action layer"
        );
    }

    /// R284 — `send_close_with_reason` is the Rust-side counterpart of
    /// the Lua-bound `send_close_frame_with_reason` action. The two
    /// must produce byte-identical wire frames for the same
    /// `CloseReason`, otherwise a signal-cancellation path that uses
    /// the Rust primitive would emit a Close the peer cannot decode
    /// against the same zenoh-pico `_z_close_decode` reference the
    /// FSM-driven Close goes through.
    ///
    /// Eight-vector check across all `CloseReason` variants pins the
    /// reason discriminator byte. R311y839 — the header byte is
    /// invariant HERE because the fixture is a single-link
    /// session, not because the flag is hard-set: `_Z_FLAG_T_CLOSE_S`
    /// is derived per emit from the link set now, and this fixture's
    /// set is empty, which is the "this link IS the session" answer.
    /// The aggregate case is `close_link_scope.rs`. Reliable channel
    /// is hard-pinned too (zenoh-pico drops Close on best-effort).
    ///
    /// R2389 — that "this link IS the session" reading was only half
    /// the question, and this fixture is on the other half: the scope is
    /// now derived from the PHASE first and the link set second, and
    /// `handshaking_actions_with_params` stands a bundle mid-handshake, so
    /// its session was never Established. The expected header is therefore the
    /// LINK-scoped one — which is what zenoh puts on every
    /// pre-Established Close (`unicast/link.rs:103-114`). The
    /// vectors and this test's subject are untouched: the reason
    /// discriminator is what varies here, and the header is pinned so a
    /// silent change to it still has to be written down.
    ///
    /// The trace counter for Close emits bumps once per call so a
    /// downstream test counting Close emits across the script + Rust
    /// paths sees the unified count.
    #[cfg(feature = "codec-close")]
    #[test]
    fn send_close_with_reason_emits_zenoh_pico_compatible_wire_bytes() {
        // The byte on the wire is upstream's `close::reason` value
        // (`commons/zenoh-protocol/src/transport/close.rs` @
        // `pub const UNRESPONSIVE`), written out as a literal: a vector built
        // from `variant as u8` would pass whatever the enum said, which is how
        // the old 1/2/3 numbering went unseen (see `close_reason.rs`).
        for (variant, reason_byte) in [
            (CloseReason::Generic, 0u8),
            (CloseReason::Unsupported, 1u8),
            (CloseReason::Invalid, 2u8),
            (CloseReason::MaxSessions, 3u8),
            (CloseReason::MaxLinks, 4u8),
            (CloseReason::Expired, 5u8),
            (CloseReason::Unresponsive, 6u8),
            (CloseReason::ConnectionToSelf, 7u8),
        ] {
            // Close is a fixed 2-byte frame (no SN field), so the
            // fixture's SSOT params are used verbatim.
            let (actions, driver) = crate::test_fixtures::handshaking_actions_with_params(
                wz_runtime_tokio_test_support::fixture_session_init_params(),
            );
            assert_eq!(
                actions.trace_snapshot().send_close_frame_with_reason,
                0,
                "trace counter starts at zero",
            );

            actions.send_close_with_reason(variant);

            assert_eq!(
                driver.frame_count(),
                1,
                "exactly one wire emit per send_close_with_reason ({variant:?})",
            );
            // Outer header = T_MID_CLOSE, S CLEAR. Body = reason byte.
            // Total 2 bytes — Close has no other body fields (the Close
            // codec is a fixed single-byte discriminator). S is clear
            // because this fixture never established: R2389 derives
            // the scope from the phase before the link set.
            let expected = vec![wire_const::T_MID_CLOSE, reason_byte];
            assert_eq!(
                driver.frame_bytes(0),
                expected,
                "wire bytes must match encode_close output for {variant:?}",
            );
            assert_eq!(
                driver.frame_reliability(0),
                Reliability::Reliable,
                "Close pinned reliable — zenoh-pico drops Close on best-effort",
            );
            assert_eq!(
                actions.trace_snapshot().send_close_frame_with_reason,
                1,
                "trace counter bumps once per send_close_with_reason ({variant:?})",
            );
        }
    }

    /// R121j-5c-e2e — `send_response` and `send_response_final`
    /// advance the SN counter together so a `Reply` followed by its
    /// terminating `ResponseFinal` carry consecutive SNs on the
    /// reliable channel (zenoh-pico SN-window ordering depends on
    /// this; a Reply that races ahead of the Final out-of-order would
    /// stall the requester's z_get future).
    #[cfg(feature = "codec-response")]
    #[test]
    fn send_response_and_final_share_sn_counter() {
        // Asserts on the Frame SN byte, so override initial_sn on the
        // `fixture_session_init_params()` SSOT.
        let mut params = wz_runtime_tokio_test_support::fixture_session_init_params();
        params.initial_sn = 7;
        let (actions, driver) = crate::test_fixtures::recording_actions_with_params(params);

        actions.send_response(
            ResponseReplyBuilder::new(
                99,
                wz_session_core::wire_key::WireKey::literal("k").expect("a literal key"),
                b"v",
            )
            .build()
            .unwrap(),
        );
        actions.send_response_final(99, wz_session_core::sample::QosLevel::DEFAULT);

        assert_eq!(driver.frame_count(), 2);
        // Reply frame SN byte is at offset 1 (Frame header + VLE(sn)).
        assert_eq!(driver.frame_bytes(0)[1], 7, "first frame uses initial_sn=7");
        assert_eq!(
            driver.frame_bytes(1)[1],
            8,
            "second frame increments to 8 — Reply + ResponseFinal carry consecutive SNs",
        );
    }

    /// `SessionLinkActions::next_outbound_frame_sn` starts at
    /// `params.initial_sn` and walks the ring of the passed mask one
    /// step per call. This pairs the SN seed contract with the
    /// increment contract so a regression on either side (off-by-one
    /// seed, wrong stride) fires loud.
    #[test]
    fn next_outbound_frame_sn_seeds_at_initial_sn_then_increments() {
        // The SN counter seeds from initial_sn; the driver is unused
        // (we only read the counter), so the `recording_actions_with_params`
        // SSOT driver discards the never-emitted frames.
        let mask = wz_session_core::sn::mask_from_res(0x02);
        let mut params = wz_runtime_tokio_test_support::fixture_session_init_params();
        params.initial_sn = 42;
        let (actions, _driver) = crate::test_fixtures::recording_actions_with_params(params);
        assert_eq!(
            actions.next_outbound_frame_sn(wz_session_core::qos::Priority::DEFAULT, true, mask),
            42,
            "first SN must equal params.initial_sn"
        );
        assert_eq!(
            actions.next_outbound_frame_sn(wz_session_core::qos::Priority::DEFAULT, true, mask),
            43,
            "subsequent SNs must increment by 1"
        );
        assert_eq!(
            actions.next_outbound_frame_sn(wz_session_core::qos::Priority::DEFAULT, true, mask),
            44
        );
    }

    /// R311kb — the mint wraps at the ring seam: an `initial_sn` at the
    /// top of a 7-bit ring is followed by 0, not `mask + 1` (zenoh-pico
    /// `_z_sn_increment` parity; the R121e explicit-modulo carry).
    #[test]
    fn next_outbound_frame_sn_wraps_at_ring_seam() {
        let mask = wz_session_core::sn::mask_from_res(0x00); // 7-bit ring
        let mut params = wz_runtime_tokio_test_support::fixture_session_init_params();
        params.initial_sn = mask;
        let (actions, _driver) = crate::test_fixtures::recording_actions_with_params(params);
        assert_eq!(
            actions.next_outbound_frame_sn(wz_session_core::qos::Priority::DEFAULT, true, mask),
            mask
        );
        assert_eq!(
            actions.next_outbound_frame_sn(wz_session_core::qos::Priority::DEFAULT, true, mask),
            0,
            "the mint must wrap mask -> 0 on the negotiated ring"
        );
        assert_eq!(
            actions.next_outbound_frame_sn(wz_session_core::qos::Priority::DEFAULT, true, mask),
            1
        );
    }

    /// R311y214 — the reliable and best-effort channels are INDEPENDENT
    /// rings, each seeded from `params.initial_sn` (pico
    /// `_sn_tx_reliable` / `_sn_tx_best_effort` split, `common/tx.c:52-59`).
    /// A best-effort mint must NOT advance the reliable channel and vice
    /// versa — the prior single shared counter failed this (a best-effort
    /// Frame bumped the reliable SN, leaving a gap the peer's per-channel
    /// gate merely tolerated). This is the divergence slice-0 closes and
    /// the property the R311y215 per-priority conduits generalize.
    #[test]
    fn outbound_frame_sn_splits_reliable_and_best_effort_channels() {
        let mask = wz_session_core::sn::mask_from_res(0x02);
        let mut params = wz_runtime_tokio_test_support::fixture_session_init_params();
        params.initial_sn = 42;
        let (actions, _driver) = crate::test_fixtures::recording_actions_with_params(params);

        // Both channels start at the announced origin.
        assert_eq!(
            actions.next_outbound_frame_sn(wz_session_core::qos::Priority::DEFAULT, true, mask),
            42,
            "reliable #1"
        );
        assert_eq!(
            actions.next_outbound_frame_sn(wz_session_core::qos::Priority::DEFAULT, false, mask),
            42,
            "best-effort #1 is independent — starts at initial_sn, not 43"
        );
        // Interleave: each channel advances only itself.
        assert_eq!(
            actions.next_outbound_frame_sn(wz_session_core::qos::Priority::DEFAULT, true, mask),
            43,
            "reliable #2"
        );
        assert_eq!(
            actions.next_outbound_frame_sn(wz_session_core::qos::Priority::DEFAULT, true, mask),
            44,
            "reliable #3"
        );
        assert_eq!(
            actions.next_outbound_frame_sn(wz_session_core::qos::Priority::DEFAULT, false, mask),
            43,
            "best-effort #2 — a best-effort mint never advanced the reliable ring"
        );
    }

    /// R311y215 — the `is_qos` transport capability negotiates by AND of both
    /// sides (zenoh "either side NoQoS -> NoQoS"): a local offer ANDed with the
    /// peer's Init `ext_qos` offer. And it is mutually exclusive with
    /// `is_lowlatency` (zenoh `manager.rs:264`): a QoS offer staged after a
    /// lowlatency offer is refused at the offer-injection seam.
    ///
    /// R311y216 — the exclusivity is now SYMMETRIC and TOTAL (matching zenoh's
    /// order-independent `bail!`): the reciprocal guard also refuses a lowlatency
    /// offer staged after a QoS offer, so the both-on state is unrepresentable in
    /// EITHER staging order (first-staged wins).
    #[cfg(feature = "transport-qos")]
    #[test]
    fn is_qos_negotiates_by_and_and_is_lowlatency_exclusive() {
        let params = wz_runtime_tokio_test_support::fixture_session_init_params();
        let (actions, _driver) = crate::test_fixtures::recording_actions_with_params(params);
        assert!(!actions.is_qos(), "default: QoS not offered");
        assert!(actions.set_qos_offer(true), "offer applied");
        actions.negotiate_qos_against_peer(true);
        assert!(actions.is_qos(), "both sides QoS -> is_qos");
        actions.negotiate_qos_against_peer(false);
        assert!(
            !actions.is_qos(),
            "either side NoQoS -> NoQoS (the &= fold)"
        );

        // Exclusivity: a lowlatency offer refuses a later QoS offer.
        #[cfg(feature = "transport-lowlatency")]
        {
            let p2 = wz_runtime_tokio_test_support::fixture_session_init_params();
            let (a2, _d2) = crate::test_fixtures::recording_actions_with_params(p2);
            a2.set_lowlatency_offer(true);
            assert!(
                !a2.set_qos_offer(true),
                "is_qos && is_lowlatency incompatible -> the QoS offer is refused"
            );
            assert!(!a2.is_qos(), "the refused QoS offer left is_qos false");

            // R311y216 — the reciprocal direction: a QoS offer refuses a later
            // lowlatency offer, so the both-on state is unrepresentable in either
            // staging order (first-staged wins).
            let p3 = wz_runtime_tokio_test_support::fixture_session_init_params();
            let (a3, _d3) = crate::test_fixtures::recording_actions_with_params(p3);
            assert!(a3.set_qos_offer(true), "qos offer applies on fresh actions");
            assert!(
                !a3.set_lowlatency_offer(true),
                "is_lowlatency && is_qos incompatible -> the lowlatency offer is refused"
            );
            assert!(
                !a3.is_lowlatency(),
                "the refused lowlatency offer left is_lowlatency false"
            );
            assert!(a3.is_qos(), "the QoS offer (staged first) wins");
        }
    }

    /// R2774 — a REOPENED session negotiates from this node's OFFER, not from
    /// the outcome its previous link negotiated.
    ///
    /// Each negotiated capability is seeded from the offer and then merged
    /// against the peer IN THE SAME SLOT: `&=` for the flags, `min()` for the
    /// patch, a range merge for the QoS band. `reset_for_reopen` left all of
    /// them standing, so the last link's outcome became the next link's
    /// starting point, and every one of those merges moves only one way. A
    /// flag once cleared stayed cleared, a patch once lowered stayed lowered,
    /// and a band once narrowed REFUSED any later peer outside it. Upstream
    /// builds each link's state fresh from the manager's config
    /// (`io/zenoh-transport/src/unicast/establishment/open.rs` @ `ext::qos::StateOpen::new(manager.config.unicast.is_qos`).
    ///
    /// Every arm first drives its slot AWAY from the offer and asserts that it
    /// moved, because a slot the first link never moved passes the reopen
    /// assertion whether or not anything was reset.
    #[cfg(feature = "session-reconnect")]
    #[test]
    fn a_reopened_session_negotiates_from_the_offer_not_the_last_outcome() {
        use wz_session_core::extpatch::{CURRENT_PATCH, NO_PATCH};

        let params = wz_runtime_tokio_test_support::fixture_session_init_params();
        let (actions, _driver) = crate::test_fixtures::recording_actions_with_params(params);

        // A relation between two CONSTANTS is a compile-time fact, so it is
        // checked at compile time: a runtime assert on constants is folded
        // away, and a build in which the patch arm has no level to fall from
        // should fail to compile rather than pass a vacuous arm.
        const {
            assert!(
                CURRENT_PATCH > NO_PATCH,
                "ANTI-VACUITY: the patch arm needs a level above NO_PATCH to fall from"
            )
        };
        actions.negotiate_patch_against_peer(NO_PATCH);
        assert_eq!(
            actions.negotiated_patch(),
            NO_PATCH,
            "the first link met a peer at NO_PATCH"
        );
        #[cfg(feature = "transport-qos")]
        {
            assert!(actions.set_qos_offer(true), "qos offer applies");
            actions.negotiate_qos_against_peer(false);
            assert!(!actions.is_qos(), "the first link's peer offered no QoS");
        }
        #[cfg(feature = "session-extcompression")]
        {
            actions.set_compression_offer(true);
            actions.negotiate_compression_against_peer(false);
            assert!(
                !actions.is_compression(),
                "the first link's peer offered no compression"
            );
        }
        #[cfg(feature = "session-extshm")]
        {
            actions.set_shm_offer(true);
            actions.negotiate_shm_against_peer(false);
            assert!(!actions.is_shm(), "the first link's peer offered no SHM");
        }

        actions.reset_for_reopen(actions.kernel_peer());

        assert!(
            !actions.patch_was_negotiated(),
            "a reopened session has agreed no patch level yet"
        );
        actions.negotiate_patch_against_peer(CURRENT_PATCH);
        assert_eq!(
            actions.negotiated_patch(),
            CURRENT_PATCH,
            "the second link's peer is at our level, so that is the agreed level"
        );
        #[cfg(feature = "transport-qos")]
        assert!(actions.is_qos(), "the offer, not the first link's NoQoS");
        #[cfg(feature = "session-extcompression")]
        assert!(
            actions.is_compression(),
            "the offer, not the first link's refusal"
        );
        #[cfg(feature = "session-extshm")]
        assert!(actions.is_shm(), "the offer, not the first link's refusal");

        // Lowlatency excludes QoS, so it needs a bundle of its own.
        #[cfg(feature = "transport-lowlatency")]
        {
            let p = wz_runtime_tokio_test_support::fixture_session_init_params();
            let (l, _d) = crate::test_fixtures::recording_actions_with_params(p);
            assert!(l.set_lowlatency_offer(true), "lowlatency offer applies");
            l.negotiate_lowlatency_against_peer(false);
            assert!(
                !l.is_lowlatency(),
                "the first link's peer offered no lowlatency"
            );
            l.reset_for_reopen(l.kernel_peer());
            assert!(l.is_lowlatency(), "the offer, not the first link's refusal");
        }

        // The QoS band is the one whose stale value REFUSES rather than
        // degrades: the initiator's merge keeps its own band only while the
        // acceptor's covers it, so a band left over from the first link fails
        // a second acceptor that answers with a band elsewhere.
        #[cfg(all(feature = "session-extqos", feature = "codec-init-body"))]
        {
            use wz_session_core::extqos::{encode_qos_ext_for, QosLinkState};
            use wz_session_core::qos::Priority;
            use wz_session_core::session_actions::LinkPriorityRange;

            let band = |a, b| QosLinkState {
                priorities: Some(LinkPriorityRange::new(a, b)),
                reliability: None,
            };
            let first = band(Priority::InteractiveHigh, Priority::InteractiveLow);
            let second = band(Priority::DataHigh, Priority::Data);

            let p = wz_runtime_tokio_test_support::fixture_session_init_params();
            let (q, _d) = crate::test_fixtures::recording_actions_with_params(p);
            assert!(q.set_qos_offer(true), "qos offer applies");
            q.negotiate_qos_link_against_peer(true, &[encode_qos_ext_for(&first)])
                .expect("an unconfigured initiator takes the acceptor's band");
            assert_eq!(
                q.qos_link_metadata(),
                first,
                "the first link settled on the first acceptor's band"
            );
            q.reset_for_reopen(q.kernel_peer());
            q.negotiate_qos_link_against_peer(true, &[encode_qos_ext_for(&second)])
                .expect("a reopened initiator is unconfigured again, so it takes this band too");
            assert_eq!(q.qos_link_metadata(), second, "the second acceptor's band");
        }
    }

    /// The region a node names itself is part of what each of its sessions is opened with, and
    /// a session opened with none names none.
    #[test]
    fn a_session_names_the_region_it_was_opened_with() {
        use wz_session_core::extregion::RegionName;

        let north = RegionName::new("north").expect("a valid region name");
        let mut params = wz_runtime_tokio_test_support::fixture_session_init_params();
        params.region = Some(north.clone());
        let (named, _driver) = crate::test_fixtures::recording_actions_with_params(params);
        assert_eq!(named.local_region(), Some(&north));

        let params = wz_runtime_tokio_test_support::fixture_session_init_params();
        let (silent, _driver) = crate::test_fixtures::recording_actions_with_params(params);
        assert_eq!(silent.local_region(), None);
    }

    /// R2774 — the peer's region belongs to ONE peer: an Init without the
    /// entry announces "none", and a reopen forgets the last peer's.
    ///
    /// The same population as the reopen witness above — handshake-scoped
    /// state `reset_for_reopen` left standing — found by enumerating every
    /// session slot that reset does not touch, not by noticing this one. It
    /// differs in kind: this is what the PEER announced, and its extension
    /// is optional, so unlike the lease no later handshake is certain to
    /// overwrite it.
    #[test]
    fn a_peer_region_is_the_announcing_peers_alone() {
        use wz_session_core::extregion::{encode_region_name_ext, RegionName};

        let params = wz_runtime_tokio_test_support::fixture_session_init_params();
        let (actions, _driver) = crate::test_fixtures::recording_actions_with_params(params);
        let south = RegionName::new("south-1").expect("a valid region name");
        let announcing = [encode_region_name_ext(&south).expect("encodes")];

        assert!(actions.admit_peer_region(&announcing));
        assert_eq!(
            actions.peer_region(),
            Some(south.clone()),
            "ANTI-VACUITY: the slot must hold a region for either arm to clear"
        );
        assert!(actions.admit_peer_region(&[]), "an absent entry is benign");
        assert_eq!(
            actions.peer_region(),
            None,
            "an Init without the entry announces NO region -- upstream assigns"
        );

        #[cfg(feature = "session-reconnect")]
        {
            assert!(actions.admit_peer_region(&announcing));
            assert_eq!(actions.peer_region(), Some(south));
            actions.reset_for_reopen(actions.kernel_peer());
            assert_eq!(
                actions.peer_region(),
                None,
                "a reopened session has heard from no peer yet"
            );
        }
    }

    // ── R311hw / R311hx (R311hz refactor) — codec & declare behavioural
    // NEG / isolation ──
    //
    // Layer F (codec-footprint) proves a `codec-*` feature's minus-<codec>
    // lane SHRINKS the binary; it does NOT prove the consumer-side
    // signature-stable emit path BEHAVES correctly when off. The
    // `feedback_signature_stability` contract (R311j / R311g1) requires the
    // `SessionLinkActions` send method to keep its signature and return
    // `Err(..::FeatureDisabled)` — an honest typed reject that emits NO
    // wire bytes (see the `FeatureDisabled` variant docs in
    // wz-session-core). Each guard below pins BOTH halves: the typed `Err`
    // AND `driver.frame_count() == 0`. R311hw covers the two `codec-*`
    // send gates (codec-push / codec-request → SendWireError); R311hx the
    // five declare gates (declare-keyexpr / -subscriber / -queryable /
    // -token → SendDeclareError, declare-interest → SendWireError).
    //
    // R311hz moved the fixture onto the `recording_actions()` SSOT in
    // `wz-runtime-tokio-test-support` (was an inline `SessionInitParams` +
    // `DiscardDriver` duplicate that bypassed `fixture_session_init_params`
    // and forced a hand-synced `any(not, ..)` cfg gate; both removed). The
    // per-test `#[cfg(not(feature = ..))]` gates stay — they select which
    // off-build runs each guard — and ride the existing C1j subset lanes
    // (handshake-only / pubsub-only / queryable-only / zget-reply-only /
    // liveliness-* / declare-observer), so no new lane is needed.

    /// R311hw — with `codec-push` OFF, the signature-stable
    /// `send_push_literal` must fail-fast with the typed
    /// `SendWireError::FeatureDisabled` reject and emit no wire bytes.
    /// Complements Layer F's footprint proof with the behavioural half of
    /// the signature-stability contract: a regression that silently
    /// un-gated the emit body would return `Ok(())` (or panic) here.
    #[cfg(not(feature = "codec-push"))]
    #[test]
    fn send_push_literal_rejects_with_feature_disabled_when_codec_push_off() {
        let (actions, driver) = crate::test_fixtures::recording_actions();
        assert_eq!(
            actions.send_push_literal("home/temp", b"data", true),
            Err(SendWireError::FeatureDisabled),
            "codec-push OFF: send_push_literal must return the typed \
             FeatureDisabled reject, not a falsely-Ok no-op or a panic"
        );
        assert_eq!(
            driver.frame_count(),
            0,
            "codec-push OFF: the typed reject must leave no wire bytes"
        );
    }

    /// R311hw — with `codec-request` OFF, the signature-stable
    /// `send_request_query` must fail-fast with
    /// `SendWireError::FeatureDisabled`. The query initiator surface stays
    /// callable (signature stable) but emits nothing on the wire.
    #[cfg(not(feature = "codec-request"))]
    #[test]
    fn send_request_query_rejects_with_feature_disabled_when_codec_request_off() {
        let (actions, driver) = crate::test_fixtures::recording_actions();
        assert_eq!(
            actions.send_request_query(7, 0, Some("home/temp")),
            Err(SendWireError::FeatureDisabled),
            "codec-request OFF: send_request_query must return the typed \
             FeatureDisabled reject, not a falsely-Ok no-op or a panic"
        );
        assert_eq!(
            driver.frame_count(),
            0,
            "codec-request OFF: the typed reject must leave no wire bytes"
        );
    }

    /// R311hx — with `declare-keyexpr` OFF, `send_declare_keyexpr` must
    /// reject with `SendDeclareError::FeatureDisabled` and leave the
    /// outbound mapping table untouched (no wire bytes, no side effect).
    #[cfg(not(feature = "declare-keyexpr"))]
    #[test]
    fn send_declare_keyexpr_rejects_with_feature_disabled_when_declare_keyexpr_off() {
        let (actions, driver) = crate::test_fixtures::recording_actions();
        assert_eq!(
            actions.send_declare_keyexpr(1, "home/temp"),
            Err(SendDeclareError::FeatureDisabled),
            "declare-keyexpr OFF: send_declare_keyexpr must return the typed \
             FeatureDisabled reject, not a falsely-Ok no-op or a panic"
        );
        assert_eq!(
            driver.frame_count(),
            0,
            "declare-keyexpr OFF: the typed reject must leave no wire bytes"
        );
    }

    /// R311hx — with `declare-subscriber` OFF,
    /// `send_declare_subscriber` must reject with
    /// `SendDeclareError::FeatureDisabled`.
    #[cfg(not(feature = "declare-subscriber"))]
    #[test]
    fn send_declare_subscriber_rejects_with_feature_disabled_when_declare_subscriber_off() {
        let (actions, driver) = crate::test_fixtures::recording_actions();
        assert_eq!(
            actions.send_declare_subscriber(
                1,
                wz_session_core::named_key::NamedKey::literal("home/temp").expect("a key")
            ),
            Err(SendDeclareError::FeatureDisabled),
            "declare-subscriber OFF: send_declare_subscriber must return the \
             typed FeatureDisabled reject, not a falsely-Ok no-op or a panic"
        );
        assert_eq!(
            driver.frame_count(),
            0,
            "declare-subscriber OFF: the typed reject must leave no wire bytes"
        );
    }

    /// R311hx — with `declare-queryable` OFF, `send_declare_queryable`
    /// must reject with `SendDeclareError::FeatureDisabled`.
    #[cfg(not(feature = "declare-queryable"))]
    #[test]
    fn send_declare_queryable_rejects_with_feature_disabled_when_declare_queryable_off() {
        let (actions, driver) = crate::test_fixtures::recording_actions();
        assert_eq!(
            actions.send_declare_queryable(
                1,
                wz_session_core::named_key::NamedKey::literal("home/temp").expect("a key"),
                false
            ),
            Err(SendDeclareError::FeatureDisabled),
            "declare-queryable OFF: send_declare_queryable must return the \
             typed FeatureDisabled reject, not a falsely-Ok no-op or a panic"
        );
        assert_eq!(
            driver.frame_count(),
            0,
            "declare-queryable OFF: the typed reject must leave no wire bytes"
        );
    }

    /// R311hx — with `declare-token` OFF, `send_declare_token` must
    /// reject with `SendDeclareError::FeatureDisabled`.
    #[cfg(not(feature = "declare-token"))]
    #[test]
    fn send_declare_token_rejects_with_feature_disabled_when_declare_token_off() {
        let (actions, driver) = crate::test_fixtures::recording_actions();
        assert_eq!(
            actions.send_declare_token(
                1,
                wz_session_core::named_key::NamedKey::literal("home/temp").expect("a key")
            ),
            Err(SendDeclareError::FeatureDisabled),
            "declare-token OFF: send_declare_token must return the typed \
             FeatureDisabled reject, not a falsely-Ok no-op or a panic"
        );
        assert_eq!(
            driver.frame_count(),
            0,
            "declare-token OFF: the typed reject must leave no wire bytes"
        );
    }

    /// R311hx — with `declare-interest` OFF,
    /// `send_interest_liveliness_subscriber` must reject with
    /// `SendWireError::FeatureDisabled` (this surface returns the
    /// wire-error type, not the declare-error type). The liveliness
    /// subscription is silently inactive on such a build; the typed
    /// reject is the caller's feature-detect signal.
    #[cfg(not(feature = "declare-interest"))]
    #[test]
    fn send_interest_liveliness_subscriber_rejects_with_feature_disabled_when_declare_interest_off()
    {
        let (actions, driver) = crate::test_fixtures::recording_actions();
        assert_eq!(
            actions.send_interest_liveliness_subscriber(1, false, 0, Some("home/temp")),
            Err(SendWireError::FeatureDisabled),
            "declare-interest OFF: send_interest_liveliness_subscriber must \
             return the typed FeatureDisabled reject, not a falsely-Ok no-op \
             or a panic"
        );
        assert_eq!(
            driver.frame_count(),
            0,
            "declare-interest OFF: the typed reject must leave no wire bytes"
        );
    }

    /// R311jp — with `transport-batching` OFF, the signature-stable batch
    /// window controls must fail-fast with the typed
    /// `SendWireError::FeatureDisabled` reject (no silent falsely-Ok window
    /// that would buffer nothing). Rides the C1j subset lanes — the
    /// coherent-subset base omits `transport-batching`.
    #[cfg(not(feature = "transport-batching"))]
    #[test]
    fn batch_controls_reject_with_feature_disabled_when_transport_batching_off() {
        let (actions, driver) = crate::test_fixtures::recording_actions();
        assert_eq!(
            actions.batch_start(),
            Err(SendWireError::FeatureDisabled),
            "transport-batching OFF: batch_start must return the typed reject"
        );
        assert_eq!(actions.batch_flush(), Err(SendWireError::FeatureDisabled));
        assert_eq!(actions.batch_stop(), Err(SendWireError::FeatureDisabled));
        assert_eq!(
            driver.frame_count(),
            0,
            "transport-batching OFF: the typed rejects must leave no wire bytes"
        );
    }

    // QosLevel / SourceInfo remain named by the send_push_with_meta action
    // test; TimestampHint / EncodingHint left with the push-builder meta
    // coverage tests (now wz-session-core::push_build).
    #[cfg(feature = "codec-push")]
    use crate::sample::{QosLevel, SourceInfo};

    // build_msg_put_with_meta / build_msg_del_with_meta /
    // build_push_outer_extensions unit tests moved to
    // wz-session-core::push_build (co-located with the private helpers).

    #[cfg(feature = "codec-push")]
    #[test]
    fn send_push_with_meta_literal_dispatches_metadata_frame_to_driver() {
        // End-to-end via the action surface + recording driver: the
        // emitted wire bytes must decode back to a Push carrying the
        // caller-set metadata. Pins the integration between
        // PushMetadata, build_push_literal_with_meta, and
        // encode_frame_with_push.
        let (actions, driver) = crate::test_fixtures::recording_actions();
        let meta = PushMetadata {
            source_info: Some(SourceInfo::new(&[0xCA, 0xFE], 5, 7)),
            qos: Some(QosLevel::from_raw(0x10)),
            ..Default::default()
        };
        actions
            .send_push_with_meta_literal("home/temp", b"data", true, &meta)
            .unwrap();

        assert_eq!(driver.frame_count(), 1);
        // The frame is `Frame + Push`. We don't decode the outer Frame
        // here (the layer-3 integration tests cover that path); instead
        // we re-encode an equivalent Push via build_push_literal_with_meta
        // and assert the trailing Push bytes are byte-identical to the
        // bytes that follow the Frame envelope in the recorded buffer.
        let standalone_push = build_push_literal_with_meta("home/temp", b"data", &meta).unwrap();
        let standalone_bytes = standalone_push.wire();
        assert!(
            driver
                .frame_bytes(0)
                .windows(standalone_bytes.len())
                .any(|w| w == standalone_bytes),
            "recorded frame must contain the with-meta Push bytes verbatim"
        );
    }

    // R233/R234 wire-side tests use the `recording_actions()` SSOT in
    // `wz-runtime-tokio-test-support` for the (actions, recording driver)
    // pair. The former local `publish_meta_fixture_params` + `CaptureDriver`
    // duplicate (a re-spelling of `fixture_session_init_params` +
    // `RecordingLinkDriver`) was folded into it. None of these tests assert
    // on the SN / version fields, so the SSOT params are used verbatim.

    // ── R234 outbound mapping table ──

    /// A declaration is a barrier on the link's side as on the session's: the data the session
    /// had staged is handed over first, and only then does the link learn that what it holds is
    /// to leave before the declaration. Raised before that data was handed over, the fence would
    /// leave a put behind the control frame; raised after the declaration, it would hold
    /// nothing.
    #[cfg(all(feature = "declare-keyexpr", feature = "codec-push"))]
    #[test]
    fn a_declaration_raises_the_links_fence_after_the_data_before_it_and_before_itself() {
        let (actions, driver) = crate::test_fixtures::recording_actions();
        // A session that negotiated no QoS writes every frame on one lane, which keeps its own
        // order and needs no fence: the fence is the QoS session's, so that is the session tested.
        #[cfg(feature = "transport-qos")]
        assert!(actions.set_qos_offer(true), "qos offer applies");
        actions
            .send_push_literal("home/temp", b"21", true)
            .expect("a put");
        assert_eq!(driver.frame_count(), 1, "the put is on the link");
        assert!(driver.fences().is_empty(), "a put raises no fence");

        actions
            .send_declare_keyexpr(7, "home/temp")
            .expect("hardcoded canonical literal keyexpr");

        assert_eq!(
            driver.fences(),
            [1],
            "one fence, raised with the put handed over and the declaration not yet"
        );
        assert_eq!(
            driver.frame_count(),
            2,
            "the declaration followed the fence"
        );
    }

    /// A QoS session whose link's writer pulls what it stages, as a stream link's does, and the
    /// recorder of what it hands that link. Nothing leaves until a barrier drains a conduit or
    /// the test runs the writer's idle flush ([`SessionLinkActions::flush_staged`]).
    #[cfg(all(
        feature = "transport-batching",
        feature = "transport-qos",
        feature = "declare-keyexpr",
        feature = "codec-push"
    ))]
    fn pulled_qos_session() -> (
        Arc<SessionLinkActions>,
        Arc<crate::test_fixtures::RecordingLinkDriver>,
    ) {
        let (actions, driver) = crate::test_fixtures::recording_actions();
        assert!(actions.set_qos_offer(true), "qos offer applies");
        actions.set_auto_batching(true);
        (actions, driver)
    }

    /// Whether the frame holds `text`, as a keyexpr literal is written.
    #[cfg(all(
        feature = "transport-batching",
        feature = "transport-qos",
        feature = "declare-keyexpr",
        feature = "codec-push"
    ))]
    fn holds(frame: &[u8], text: &str) -> bool {
        frame
            .windows(text.len())
            .any(|window| window == text.as_bytes())
    }

    /// Declarations made one after the other share the Control conduit's open frame, as
    /// upstream's pipeline batches them, and that frame leaves ahead of the put staged after
    /// them: the put does not reach the peer before the declarations it may name.
    #[cfg(all(
        feature = "transport-batching",
        feature = "transport-qos",
        feature = "declare-keyexpr",
        feature = "codec-push"
    ))]
    #[test]
    fn declarations_in_a_row_share_one_frame_that_leaves_ahead_of_the_put_after_them() {
        use wz_session_core::qos::Priority;

        let (actions, driver) = pulled_qos_session();
        actions
            .send_declare_keyexpr(7, "home/a")
            .expect("declare home/a");
        actions
            .send_declare_keyexpr(8, "home/b")
            .expect("declare home/b");
        assert_eq!(
            driver.frame_count(),
            0,
            "the declarations wait in their conduit's open frame"
        );
        actions
            .send_push_literal("home/a", b"21", true)
            .expect("a put");
        assert_eq!(
            driver.frame_count(),
            1,
            "the declarations left before the put was staged, and the put waits in its own"
        );
        assert_eq!(driver.frame_priority(0), Priority::Control);
        let declarations = driver.frame_bytes(0);
        assert!(
            holds(&declarations, "home/a") && holds(&declarations, "home/b"),
            "both declarations are in the one frame"
        );
        actions.flush_staged();
        assert_eq!(
            driver.frame_count(),
            2,
            "the writer's idle flush sends the put"
        );
        assert_eq!(driver.frame_priority(1), Priority::DEFAULT);
    }

    /// A declaration still drains the data staged before it, and the link's fence is raised with
    /// that data handed over; the declaration itself waits for the writer.
    #[cfg(all(
        feature = "transport-batching",
        feature = "transport-qos",
        feature = "declare-keyexpr",
        feature = "codec-push"
    ))]
    #[test]
    fn a_declaration_leaves_behind_the_put_staged_before_it() {
        use wz_session_core::qos::Priority;

        let (actions, driver) = pulled_qos_session();
        actions
            .send_push_literal("home/a", b"21", true)
            .expect("a put");
        assert_eq!(driver.frame_count(), 0, "the put waits in its conduit");
        actions
            .send_declare_keyexpr(7, "home/a")
            .expect("declare home/a");
        assert_eq!(
            driver.frame_count(),
            1,
            "the put was handed over ahead of the declaration"
        );
        assert_eq!(driver.frame_priority(0), Priority::DEFAULT);
        assert_eq!(
            driver.fences(),
            [1],
            "the fence was raised with the put handed over"
        );
        actions.flush_staged();
        assert_eq!(driver.frame_count(), 2);
        assert_eq!(
            driver.frame_priority(1),
            Priority::Control,
            "the declaration left when the writer fell idle"
        );
    }

    /// A put between two declarations parts them: the first leaves ahead of the put, the put
    /// ahead of the second, each in a frame of its own.
    #[cfg(all(
        feature = "transport-batching",
        feature = "transport-qos",
        feature = "declare-keyexpr",
        feature = "codec-push"
    ))]
    #[test]
    fn a_put_between_two_declarations_leaves_between_them() {
        use wz_session_core::qos::Priority;

        let (actions, driver) = pulled_qos_session();
        actions
            .send_declare_keyexpr(7, "home/a")
            .expect("declare home/a");
        actions
            .send_push_literal("home/x", b"21", true)
            .expect("a put");
        actions
            .send_declare_keyexpr(8, "home/b")
            .expect("declare home/b");
        actions.flush_staged();
        assert_eq!(driver.frame_count(), 3);
        assert_eq!(
            [
                driver.frame_priority(0),
                driver.frame_priority(1),
                driver.frame_priority(2)
            ],
            [Priority::Control, Priority::DEFAULT, Priority::Control],
            "declaration, put, declaration, in the order they were made"
        );
        assert!(holds(&driver.frame_bytes(0), "home/a"));
        assert!(!holds(&driver.frame_bytes(0), "home/b"));
        assert!(holds(&driver.frame_bytes(1), "home/x"));
        assert!(holds(&driver.frame_bytes(2), "home/b"));
    }

    /// A session that negotiated no QoS has one conduit, whose frame keeps the order its
    /// messages were staged in: a declaration drains nothing there, and a put after it does not
    /// part it from the declarations before, so all of them leave in one frame.
    #[cfg(all(
        feature = "transport-batching",
        feature = "declare-keyexpr",
        feature = "codec-push"
    ))]
    #[test]
    fn on_one_conduit_declarations_and_puts_share_the_frame_in_their_order() {
        let (actions, driver) = crate::test_fixtures::recording_actions();
        actions.set_auto_batching(true);
        actions
            .send_declare_keyexpr(7, "home/a")
            .expect("declare home/a");
        actions
            .send_push_literal("home/a", b"21", true)
            .expect("a put");
        actions
            .send_declare_keyexpr(8, "home/b")
            .expect("declare home/b");
        assert_eq!(driver.frame_count(), 0, "nothing was drained");
        actions.flush_staged();
        assert_eq!(driver.frame_count(), 1, "one frame carries all three");
    }

    /// The drive loop keeps one wake across its iterations: a new one is armed for no wake, for an
    /// earlier deadline of a caller that recomputes it, and for a handshake deadline that is not
    /// the one armed, and for nothing else.
    #[test]
    fn a_wake_is_armed_anew_only_for_an_earlier_or_another_handshake_deadline() {
        assert!(wake_rearms(None, 100, false, false), "nothing armed");
        assert!(
            wake_rearms(None, 100, true, false),
            "nothing armed, handshake"
        );
        assert!(
            !wake_rearms(Some(100), 100, false, false),
            "the same deadline: the wake stands"
        );
        assert!(
            !wake_rearms(Some(100), 250, false, false),
            "the lease moved later: the wake stands, and wakes early to look"
        );
        assert!(
            wake_rearms(Some(100), 40, false, false),
            "the deadline moved earlier"
        );
        assert!(
            !wake_rearms(Some(100), 40, false, true),
            "a lazy caller's wake stands until its revision source drops it"
        );
        assert!(
            !wake_rearms(Some(100), 100, true, false),
            "the handshake deadline armed"
        );
        assert!(
            wake_rearms(Some(100), 250, true, false),
            "another handshake deadline, later"
        );
        assert!(
            wake_rearms(Some(100), 40, true, false),
            "another handshake deadline, earlier"
        );
    }

    #[cfg(feature = "declare-keyexpr")]
    #[test]
    fn send_declare_keyexpr_populates_outbound_mapping_table() {
        let (actions, _driver) = crate::test_fixtures::recording_actions();
        assert!(
            actions.resolve_outbound_mapping(7).is_none(),
            "fresh table empty"
        );

        actions
            .send_declare_keyexpr(7, "home/temp")
            .expect("hardcoded canonical literal keyexpr");
        assert_eq!(
            actions.resolve_outbound_mapping(7).as_deref(),
            Some("home/temp"),
            "send_declare_keyexpr must record the (id, suffix) pair"
        );
        // Multiple declarations on different ids accumulate.
        actions
            .send_declare_keyexpr(8, "home/humidity")
            .expect("hardcoded canonical literal keyexpr");
        assert_eq!(
            actions.resolve_outbound_mapping(7).as_deref(),
            Some("home/temp")
        );
        assert_eq!(
            actions.resolve_outbound_mapping(8).as_deref(),
            Some("home/humidity")
        );
    }

    #[cfg(feature = "declare-keyexpr")]
    #[test]
    fn send_declare_keyexpr_overwrites_existing_mapping_for_same_id() {
        // zenoh-pico's _z_register_resource OVERWRITES on
        // re-declaration with the same id (it's idempotent: same id,
        // possibly different suffix). The outbound table must mirror
        // that semantic so a caller re-declaring a mapping doesn't
        // see stale resolution for later publishes.
        let (actions, _driver) = crate::test_fixtures::recording_actions();
        actions
            .send_declare_keyexpr(7, "home/v1")
            .expect("hardcoded canonical literal keyexpr");
        actions
            .send_declare_keyexpr(7, "home/v2")
            .expect("hardcoded canonical literal keyexpr");
        assert_eq!(
            actions.resolve_outbound_mapping(7).as_deref(),
            Some("home/v2"),
            "re-declaring same id must replace the prior suffix"
        );
    }

    #[cfg(all(feature = "declare-keyexpr", feature = "declare-undeclare"))]
    #[test]
    fn send_undeclare_kexpr_removes_mapping_from_table() {
        let (actions, _driver) = crate::test_fixtures::recording_actions();
        actions
            .send_declare_keyexpr(7, "home/temp")
            .expect("hardcoded canonical literal keyexpr");
        assert!(actions.resolve_outbound_mapping(7).is_some());

        let _ = actions.send_undeclare_kexpr(7);
        assert!(
            actions.resolve_outbound_mapping(7).is_none(),
            "undeclare must drop the table entry so later publishes fail typed"
        );
    }

    #[cfg(feature = "codec-declare")]
    #[test]
    fn send_undeclare_kexpr_idempotent_on_unknown_id() {
        let (actions, _driver) = crate::test_fixtures::recording_actions();
        // Calling undeclare on an id that was never declared must not
        // panic — the HashMap::remove on absent key is a no-op.
        let _ = actions.send_undeclare_kexpr(42);
        assert!(actions.resolve_outbound_mapping(42).is_none());
    }

    // ── R300 — outbound DECLARE-side gate ─────────────────────

    /// The widest id the wire can hold, `ExprId::MAX`, is retractable: the id's
    /// type is the wire's, so there is no wider one to refuse.
    #[cfg(all(feature = "declare-keyexpr", feature = "declare-undeclare"))]
    #[test]
    fn send_undeclare_kexpr_emits_the_widest_id_the_wire_can_hold() {
        let (actions, driver) = crate::test_fixtures::recording_actions();
        let _ = actions.send_undeclare_kexpr(wz_session_core::wire_id::ExprId::MAX);
        assert_eq!(
            driver.frame_count(),
            1,
            "the widest legal id must still be retractable"
        );
    }

    /// The widest id both upstreams can hold, `ExprId::MAX`, registers like
    /// any other.
    #[cfg(feature = "declare-keyexpr")]
    #[test]
    fn send_declare_keyexpr_admits_the_widest_id_the_wire_can_hold() {
        let (actions, _driver) = crate::test_fixtures::recording_actions();
        let widest = wz_session_core::wire_id::ExprId::MAX;
        actions
            .send_declare_keyexpr(widest, "home/temp")
            .expect("u16::MAX is representable in both upstreams");
        assert_eq!(
            actions.resolve_outbound_mapping(widest),
            Some("home/temp".to_owned()),
            "the widest legal id must register like any other"
        );
    }

    #[cfg(feature = "declare-keyexpr")]
    #[test]
    fn send_declare_keyexpr_rejects_reserved_mapping_id_zero() {
        let (actions, driver) = crate::test_fixtures::recording_actions();
        let err = actions
            .send_declare_keyexpr(0, "home/temp")
            .expect_err("mapping_id 0 is reserved");
        assert_eq!(err, SendDeclareError::ReservedMappingIdZero);
        assert_eq!(
            driver.frame_count(),
            0,
            "gate must reject pre-emit — no wire frame leaves on Err"
        );
        assert!(
            actions.resolve_outbound_mapping(0).is_none(),
            "gate must reject pre-side-effect — mapping table untouched on Err"
        );
    }

    #[cfg(feature = "declare-keyexpr")]
    #[test]
    fn send_declare_keyexpr_rejects_pico_bug_three_pattern() {
        let (actions, driver) = crate::test_fixtures::recording_actions();
        let err = actions
            .send_declare_keyexpr(7, "**/c/*")
            .expect_err("R299 bug #3 pattern must reject");
        match err {
            SendDeclareError::Keyexpr(
                crate::keyexpr_canon::OutboundKeyexprError::PicoBugThreeFamily {
                    keyexpr,
                    offending_chunk,
                },
            ) => {
                assert_eq!(keyexpr, "**/c/*");
                assert_eq!(offending_chunk, "*");
            }
            other => panic!("expected Keyexpr(PicoBugThreeFamily), got {other:?}"),
        }
        assert_eq!(driver.frame_count(), 0);
        assert!(actions.resolve_outbound_mapping(7).is_none());
    }

    #[cfg(feature = "declare-keyexpr")]
    #[test]
    fn send_declare_keyexpr_rejects_structurally_invalid() {
        let (actions, _driver) = crate::test_fixtures::recording_actions();
        let err = actions
            .send_declare_keyexpr(7, "home//temp")
            .expect_err("empty chunk must reject");
        assert!(
            matches!(
                err,
                SendDeclareError::Keyexpr(
                    crate::keyexpr_canon::OutboundKeyexprError::NotCanonical(
                        crate::keyexpr_canon::KeyexprCanonError::EmptyChunk,
                    )
                ),
            ),
            "got {err:?}"
        );
    }

    #[cfg(all(feature = "declare-subscriber", feature = "declare-keyexpr"))]
    #[test]
    fn send_declare_subscriber_rejects_missing_keyexpr() {
        let (actions, driver) = crate::test_fixtures::recording_actions();
        // mapping_id = 0 + suffix = None → no keyexpr at all.
        let err = actions
            .with_outbound_key(0, None, |key| actions.send_declare_subscriber(1, key))
            .expect_err("MissingKeyexpr");
        assert_eq!(err, SendDeclareError::MissingKeyexpr);
        assert_eq!(driver.frame_count(), 0);
    }

    #[cfg(all(feature = "declare-subscriber", feature = "declare-keyexpr"))]
    #[test]
    fn send_declare_subscriber_rejects_unknown_mapping_id() {
        let (actions, driver) = crate::test_fixtures::recording_actions();
        // mapping_id != 0 but no prior send_declare_keyexpr.
        let err = actions
            .with_outbound_key(99, Some("/tail"), |key| {
                actions.send_declare_subscriber(1, key)
            })
            .expect_err("UnknownMappingId(99)");
        assert_eq!(err, SendDeclareError::UnknownMappingId(99));
        assert_eq!(driver.frame_count(), 0);
    }

    #[cfg(all(feature = "declare-subscriber", feature = "declare-keyexpr"))]
    #[test]
    fn send_declare_subscriber_rejects_cross_boundary_bug_three() {
        // This is the gate's raison d'etre: prefix=`**` registered
        // via send_declare_keyexpr, suffix=`/c/*` passed to
        // send_declare_subscriber — neither alone triggers bug #3,
        // but the reconstructed full keyexpr `**/c/*` does. A
        // suffix-only check would miss this.
        let (actions, driver) = crate::test_fixtures::recording_actions();
        actions
            .send_declare_keyexpr(7, "**")
            .expect("prefix `**` is canonical + pico-safe in isolation");
        // 1 frame from the keyexpr declare; clear the count.
        let frames_before = driver.frame_count();
        assert_eq!(frames_before, 1);

        let err = actions
            .with_outbound_key(7, Some("/c/*"), |key| {
                actions.send_declare_subscriber(1, key)
            })
            .expect_err("reconstructed `**/c/*` must trigger bug #3 reject");
        match err {
            SendDeclareError::Keyexpr(
                crate::keyexpr_canon::OutboundKeyexprError::PicoBugThreeFamily { keyexpr, .. },
            ) => {
                assert_eq!(
                    keyexpr, "**/c/*",
                    "the gate must report the RECONSTRUCTED full keyexpr"
                );
            }
            other => panic!("expected cross-boundary PicoBugThreeFamily, got {other:?}"),
        }
        // No additional wire frame leaked — only the prior keyexpr
        // declare's frame is present.
        assert_eq!(driver.frame_count(), 1);
    }

    #[cfg(all(feature = "declare-subscriber", feature = "declare-keyexpr"))]
    #[test]
    fn send_declare_subscriber_accepts_safe_alias_form() {
        let (actions, _driver) = crate::test_fixtures::recording_actions();
        actions
            .send_declare_keyexpr(7, "home")
            .expect("safe prefix");
        // Pure alias mode: mapping_id=7 + suffix=None → "home"
        actions
            .with_outbound_key(7, None, |key| actions.send_declare_subscriber(1, key))
            .expect("alias to safe prefix");
        // Composite mode: mapping_id=7 + suffix=`/sensor` → "home/sensor"
        actions
            .with_outbound_key(7, Some("/sensor"), |key| {
                actions.send_declare_subscriber(2, key)
            })
            .expect("composite to safe full keyexpr");
        // Literal mode: mapping_id=0 + suffix=Some("home/temp")
        actions
            .send_declare_subscriber(
                3,
                wz_session_core::named_key::NamedKey::literal("home/temp").expect("a key"),
            )
            .expect("literal-mode safe keyexpr");
    }

    /// The link names a key by the declaration it holds while the declaration begins the key: the
    /// declaration's id and the rest of the key, or the id alone for the whole of it. A key the
    /// declaration does not begin, an id the link never declared and the id 0 are named whole; an
    /// empty key is no key.
    #[cfg(feature = "declare-keyexpr")]
    #[test]
    fn a_link_names_a_key_by_the_declaration_it_holds() {
        let (actions, _driver) = crate::test_fixtures::recording_actions();
        actions.send_declare_keyexpr(7, "home").expect("declared");
        let named = actions.named_by("home/temp", 7).expect("a key");
        assert_eq!(named.text(), "home/temp");
        assert_eq!(
            (named.wire().id(), named.wire().suffix()),
            (7, Some("/temp"))
        );
        let whole = actions.named_by("home", 7).expect("a key");
        assert_eq!((whole.wire().id(), whole.wire().suffix()), (7, None));
        for (key, id) in [("away/temp", 7), ("home/temp", 99), ("home/temp", 0)] {
            let named = actions.named_by(key, id).expect("a key");
            assert_eq!(
                (named.text(), named.wire().id(), named.wire().suffix()),
                (key, 0, Some(key)),
                "{key} by {id}"
            );
        }
        assert_eq!(actions.named_by("", 7), None);
    }

    #[cfg(all(feature = "declare-queryable", feature = "declare-keyexpr"))]
    #[test]
    fn send_declare_queryable_inherits_gate() {
        let (actions, driver) = crate::test_fixtures::recording_actions();
        // Direct literal bug-three pattern.
        let err = actions
            // R311y544 — was `**/foo/*`, which a real pico canonizes
            // to itself. The gate-inheritance claim needs a string that
            // actually aborts.
            .send_declare_queryable(
                1,
                wz_session_core::named_key::NamedKey::literal("**/c/*").expect("a key"),
                false,
            )
            .expect_err("queryable inherits the same gate");
        assert!(matches!(
            err,
            SendDeclareError::Keyexpr(
                crate::keyexpr_canon::OutboundKeyexprError::PicoBugThreeFamily { .. }
            )
        ));
        assert_eq!(driver.frame_count(), 0);
    }

    #[cfg(all(feature = "declare-token", feature = "declare-keyexpr"))]
    #[test]
    fn send_declare_token_inherits_gate() {
        let (actions, driver) = crate::test_fixtures::recording_actions();
        let err = actions
            // R311y544 — was `**/abc/*/def`; see the queryable test.
            .send_declare_token(
                1,
                wz_session_core::named_key::NamedKey::literal("**/a/b/*").expect("a key"),
            )
            .expect_err("token inherits the same gate");
        assert!(matches!(
            err,
            SendDeclareError::Keyexpr(
                crate::keyexpr_canon::OutboundKeyexprError::PicoBugThreeFamily { .. }
            )
        ));
        assert_eq!(driver.frame_count(), 0);
    }

    #[cfg(feature = "declare-keyexpr")]
    #[test]
    fn reconstruct_outbound_keyexpr_shape_table() {
        // `reconstruct_outbound_keyexpr` is a *private* method; the
        // crate-local `test_fixtures::recording_actions()` SSOT builds a
        // local-version `SessionLinkActions`, so the private call is in
        // scope here (the test-support sibling's copy would be the
        // dev-dependency cycle's second crate, out of scope — see the
        // `test_fixtures` module docs). The driver is unused (the test
        // reads the mapping table, never the wire).
        let (actions, _driver) = crate::test_fixtures::recording_actions();
        actions
            .send_declare_keyexpr(7, "home")
            .expect("safe prefix registration");

        // (0, None) — protocol error
        assert_eq!(
            actions.reconstruct_outbound_keyexpr(0, None),
            Err(SendDeclareError::MissingKeyexpr),
        );
        // (0, Some(s)) — literal mode
        assert_eq!(
            actions.reconstruct_outbound_keyexpr(0, Some("a/b")),
            Ok("a/b".to_string()),
        );
        // (id, None) registered — pure alias
        assert_eq!(
            actions.reconstruct_outbound_keyexpr(7, None),
            Ok("home".to_string()),
        );
        // (id, Some(tail)) registered — composite (no separator inj.)
        assert_eq!(
            actions.reconstruct_outbound_keyexpr(7, Some("/sensor")),
            Ok("home/sensor".to_string()),
        );
        // (id, None) unregistered
        assert_eq!(
            actions.reconstruct_outbound_keyexpr(99, None),
            Err(SendDeclareError::UnknownMappingId(99)),
        );
        // (id, Some(tail)) unregistered
        assert_eq!(
            actions.reconstruct_outbound_keyexpr(99, Some("/tail")),
            Err(SendDeclareError::UnknownMappingId(99)),
        );
    }

    #[cfg(feature = "declare-keyexpr")]
    #[test]
    fn resolve_outbound_mapping_returns_owned_string_independent_of_table() {
        // The returned String must be a clone — a caller holding it
        // across a later send_undeclare_kexpr must still see the
        // value they originally fetched. This pins the contract
        // that callers don't accidentally borrow the table slot.
        let (actions, _driver) = crate::test_fixtures::recording_actions();
        actions
            .send_declare_keyexpr(7, "home/temp")
            .expect("hardcoded canonical literal keyexpr");
        let resolved = actions.resolve_outbound_mapping(7).unwrap();
        let _ = actions.send_undeclare_kexpr(7);
        assert_eq!(resolved, "home/temp", "owned clone survives table mutation");
        assert!(actions.resolve_outbound_mapping(7).is_none());
    }

    // ── R240 wire-side QueryOptions propagation ──

    #[cfg(feature = "codec-request")]
    #[test]
    fn send_request_query_with_meta_empty_emits_same_bytes_as_no_meta() {
        // R240 short-circuit invariant: empty QueryMetadata MUST
        // produce the same wire frame as the no-metadata
        // send_request_query path, so a caller that states nothing
        // through either action sends the bare Request. A default
        // QueryOptions is not such a caller: it states the request QoS.
        let (actions_a, driver_a) = crate::test_fixtures::recording_actions();
        actions_a
            .send_request_query_with_meta(42, 0, Some("home/temp"), &QueryMetadata::default())
            .unwrap();
        let with_meta = driver_a.frame_bytes(0);

        let (actions_b, driver_b) = crate::test_fixtures::recording_actions();
        actions_b
            .send_request_query(42, 0, Some("home/temp"))
            .unwrap();
        let no_meta = driver_b.frame_bytes(0);

        assert_eq!(
            with_meta, no_meta,
            "empty QueryMetadata must produce byte-stable parity with the no-meta path"
        );
    }

    #[cfg(feature = "codec-request")]
    #[test]
    fn send_request_query_with_meta_target_emits_request_with_target_ext() {
        // build_request_query_with_target standalone re-encode
        // produces the same wire shape the action surface threads
        // when meta.target = Some(target). Pins the
        // QueryMetadata::target → RequestQueryBuilder::request_target
        // wiring.
        let (actions, driver) = crate::test_fixtures::recording_actions();
        let meta = QueryMetadata {
            target: Some(QueryTarget::All),
            ..Default::default()
        };
        actions
            .send_request_query_with_meta(42, 0, Some("home/temp"), &meta)
            .unwrap();

        let standalone = build_request_query_with_target(
            42,
            wz_session_core::wire_key::WireKey::literal("home/temp").expect("a literal key"),
            QueryTarget::All,
        )
        .unwrap();
        let standalone_bytes = standalone.wire();
        let frame = driver.frame_bytes(0);
        assert!(
            frame
                .windows(standalone_bytes.len())
                .any(|w| w == standalone_bytes),
            "frame must contain the with-target Request bytes verbatim"
        );
    }

    #[cfg(feature = "codec-request")]
    #[test]
    fn send_request_query_with_meta_consolidation_emits_query_with_q_c_flag() {
        let (actions, driver) = crate::test_fixtures::recording_actions();
        let meta = QueryMetadata {
            consolidation: Some(ConsolidationMode::Latest),
            ..Default::default()
        };
        actions
            .send_request_query_with_meta(42, 0, Some("home/temp"), &meta)
            .unwrap();

        let standalone = build_request_query_with_consolidation(
            42,
            wz_session_core::wire_key::WireKey::literal("home/temp").expect("a literal key"),
            ConsolidationMode::Latest,
        )
        .unwrap();
        let standalone_bytes = standalone.wire();
        let frame = driver.frame_bytes(0);
        assert!(
            frame
                .windows(standalone_bytes.len())
                .any(|w| w == standalone_bytes),
            "frame must contain the with-consolidation Request bytes verbatim"
        );
    }

    #[cfg(all(feature = "codec-request", feature = "query-attachment"))]
    #[test]
    fn send_request_query_with_meta_attachment_emits_query_with_attachment_ext() {
        let (actions, driver) = crate::test_fixtures::recording_actions();
        let meta = QueryMetadata {
            attachment: Some(b"q-att".to_vec()),
            ..Default::default()
        };
        actions
            .send_request_query_with_meta(42, 0, Some("home/temp"), &meta)
            .unwrap();

        let standalone = build_request_query_with_attachment(
            42,
            wz_session_core::wire_key::WireKey::literal("home/temp").expect("a literal key"),
            b"q-att",
        )
        .unwrap();
        let standalone_bytes = standalone.wire();
        let frame = driver.frame_bytes(0);
        assert!(
            frame
                .windows(standalone_bytes.len())
                .any(|w| w == standalone_bytes),
            "frame must contain the with-attachment Request bytes verbatim"
        );
    }

    #[cfg(all(feature = "codec-request", feature = "query-source-info"))]
    #[test]
    fn send_request_query_with_meta_source_info_emits_query_with_source_info_ext() {
        // The querier stamps its source-info on the outbound Query body
        // (ext 0x01 ZBUF). The meta-threading path and a standalone
        // RequestQueryBuilder::query_source_info build the same wire, so
        // the emitted frame must contain the standalone bytes verbatim.
        let (actions, driver) = crate::test_fixtures::recording_actions();
        let si = wz_session_core::sample::SourceInfo::new(&[0xAA, 0xBB, 0xCC, 0xDD], 7, 42);
        let meta = QueryMetadata {
            source_info: Some(si.clone()),
            ..Default::default()
        };
        actions
            .send_request_query_with_meta(42, 0, Some("home/temp"), &meta)
            .unwrap();

        let standalone = RequestQueryBuilder::new(
            42,
            wz_session_core::wire_key::WireKey::literal("home/temp").expect("a literal key"),
        )
        .query_source_info(si)
        .build()
        .unwrap();
        let standalone_bytes = standalone.wire();
        let frame = driver.frame_bytes(0);
        assert!(
            frame
                .windows(standalone_bytes.len())
                .any(|w| w == standalone_bytes),
            "frame must contain the with-source-info Request bytes verbatim"
        );
    }

    #[cfg(all(feature = "codec-request", feature = "query-attachment"))]
    #[test]
    fn send_request_query_with_meta_empty_attachment_slice_skips_ext_without_panic() {
        // QueryOptions::with_attachment(empty Vec) → meta.attachment
        // = Some(empty) — RequestQueryBuilder::query_attachment
        // asserts non-empty, but the meta-threading path must guard
        // against the panic by skipping the attach call on an empty
        // inner slice. Wire frame ends up matching the
        // no-attachment shape.
        let (actions, driver) = crate::test_fixtures::recording_actions();
        let meta = QueryMetadata {
            attachment: Some(Vec::new()),
            ..Default::default()
        };
        actions
            .send_request_query_with_meta(42, 0, Some("home/temp"), &meta)
            .unwrap();

        // No panic; frame ends up matching the no-meta baseline (meta
        // is not empty for is_empty() because attachment.is_some(),
        // but the wire emission elides the ext because the inner
        // slice is empty).
        let baseline = build_request_query(
            42,
            wz_session_core::wire_key::WireKey::literal("home/temp").expect("a literal key"),
        )
        .unwrap();
        let baseline_bytes = baseline.wire();
        let frame = driver.frame_bytes(0);
        assert!(
            frame
                .windows(baseline_bytes.len())
                .any(|w| w == baseline_bytes),
            "empty-inner attachment must not change the wire bytes"
        );
    }

    #[cfg(feature = "codec-request")]
    #[test]
    fn send_request_query_with_meta_timeout_ms_emits_request_with_timeout_ext() {
        let (actions, driver) = crate::test_fixtures::recording_actions();
        let meta = QueryMetadata {
            timeout_ms: 5_000,
            ..Default::default()
        };
        actions
            .send_request_query_with_meta(42, 0, Some("home/temp"), &meta)
            .unwrap();

        let standalone = build_request_query_with_timeout_ms(
            42,
            wz_session_core::wire_key::WireKey::literal("home/temp").expect("a literal key"),
            5_000,
        )
        .unwrap();
        let standalone_bytes = standalone.wire();
        let frame = driver.frame_bytes(0);
        assert!(
            frame
                .windows(standalone_bytes.len())
                .any(|w| w == standalone_bytes),
            "frame must contain the with-timeout Request bytes verbatim"
        );
    }
}

/// R311jm — TX-side fragmentation end-to-end: a publisher PUT whose serialized
/// FRAME exceeds the negotiated `batch_size` (MTU) is split into a
/// `T_MID_FRAGMENT` chain by the action layer (`dispatch_frame_or_fragment`),
/// and that chain reassembles — through the same `parse_inbound` +
/// `ReassemblyDispatcher` the AP drive loop runs — back to the byte-identical
/// network-message body a single (non-fragmented) PUT produces. The TX
/// counterpart of `tests/layer3_reassembly_rx.rs` (which proved the RX half),
/// closing zenoh-pico `_z_transport_tx_send_fragment` parity for the AP push
/// data plane.
#[cfg(all(test, feature = "transport-fragmentation", feature = "codec-push"))]
mod fragment_tx_tests {
    use super::{parse_inbound, InboundFrame, SessionInitParams};
    use wz_runtime_tokio_test_support::fixture_session_init_params;
    use wz_session_core::reassembly_dispatch::{Fragment, ReassemblyConfig, ReassemblyDispatcher};

    #[test]
    fn oversize_push_fragments_and_reassembles_to_single_frame_body() {
        let mtu = 64u16;
        let keyexpr = "home/sensor/bulk";
        // 200 bytes: well over the 64-byte MTU, within the MsgPut payload
        // codec bound (`msg_put.scxml` max-size = 256).
        let value: Vec<u8> = (0..200u32).map(|i| (i * 3) as u8).collect();

        // Oversize send: a small negotiated batch_size forces fragmentation of
        // the ~200-byte PUT.
        let frag_params = SessionInitParams {
            batch_size: mtu,
            ..fixture_session_init_params()
        };
        let (actions, driver) = crate::test_fixtures::recording_actions_with_params(frag_params);
        actions
            .send_push_literal(keyexpr, &value, /*reliable=*/ true)
            .expect("send oversize push");

        let n = driver.frame_count();
        assert!(n > 1, "an oversize PUT must fragment, got {n} frame(s)");

        // Every emitted frame is a FRAGMENT within the MTU; reassemble through
        // the real RX path and check the SN/M-flag invariants the dispatcher
        // relies on.
        // R311y578 — markers ARMED, the contract a patch-1 peer (which every
        // wz session is) actually runs under. Before this round the Router had
        // no such mode at all and this same chain reassembled with the `0x2
        // First` byte unread on the wire.
        let mut reasm: ReassemblyDispatcher<4, 4096> = ReassemblyDispatcher::new(
            ReassemblyConfig::new(2, 5_000).with_fragmentation_markers(true),
        );
        let zid: &[u8] = &[0x09; 16];
        let mut reassembled: Option<Vec<u8>> = None;
        let mut prev_sn: Option<u64> = None;
        for i in 0..n {
            let frame = driver.frame_bytes(i);
            assert!(
                frame.len() <= mtu as usize,
                "fragment {i} is {} bytes, exceeds MTU {mtu}",
                frame.len()
            );
            let InboundFrame::Fragment {
                reliable,
                sn,
                more,
                payload,
                markers,
                ..
            } = parse_inbound(&frame).expect("parse emitted fragment")
            else {
                panic!("emitted frame {i} is not a Fragment");
            };
            assert!(reliable, "a reliable PUT keeps the R bit on every fragment");
            // R311y578 — the TX side has written the `0x2 First` marker onto
            // fragment 0 since R311y206; this asserts the DECODE half reads it
            // back off wz's own wire, and reads it back on that fragment only.
            // The dispatcher below runs with the markers ARMED, so the chain
            // completing at all is the end-to-end proof: with the projector
            // blind, fragment 0 would refuse as a marker-less chain start and
            // `reassembled` would stay `None`.
            assert_eq!(
                markers.first,
                i == 0,
                "the 0x2 First marker rides fragment 0 and no other (fragment {i})"
            );
            assert!(!markers.dropped, "a completed chain carries no 0x3 Drop");
            if let Some(p) = prev_sn {
                assert_eq!(sn, p + 1, "fragment SNs must be consecutive");
            }
            prev_sn = Some(sn);
            assert_eq!(
                more,
                i + 1 != n,
                "M (more) is set on every fragment but the final one",
            );
            reasm.ingest(
                Fragment {
                    peer_key: zid,
                    reliable,
                    sn,
                    more: u8::from(more),
                    payload: &payload,
                    priority: wz_session_core::qos::Priority::DEFAULT,
                    markers,
                },
                wz_session_core::sn::mask_from_res(0x02),
                0,
                |msg| reassembled = Some(msg.to_vec()),
            );
        }
        let reassembled = reassembled.expect("the fragment chain completes");

        // Reference: the same PUT with the default MTU is a single FRAME; its
        // body (after the 1-byte header + 1-byte VLE sn=0) is the serialized
        // Push the fragments must reproduce byte-for-byte.
        let ref_params = SessionInitParams {
            batch_size: 0,
            ..fixture_session_init_params()
        };
        let (ref_actions, ref_driver) =
            crate::test_fixtures::recording_actions_with_params(ref_params);
        ref_actions
            .send_push_literal(keyexpr, &value, true)
            .expect("send reference push");
        assert_eq!(
            ref_driver.frame_count(),
            1,
            "the default-MTU PUT must be a single frame"
        );
        let single = ref_driver.frame_bytes(0);
        assert_eq!(single[1], 0x00, "fixture initial_sn = 0 -> 1-byte VLE sn");
        let expected_body = single[2..].to_vec();

        assert_eq!(
            reassembled, expected_body,
            "reassembled fragments must reproduce the non-fragmented Push body byte-for-byte",
        );
    }
}

/// R311kf — TX serialization parity: SN mint order == wire order under
/// concurrent senders. pico holds its TX mutex across mint + write
/// (common/tx.c:273-305); wz's conduit TX lock (R2920; `tx_mutex` before) covers the immediate
/// path's mint + emit too, so the recorded wire SN sequence of N
/// concurrent frame-per-message sends is exactly the mint sequence. Any
/// regression that re-opens the mint→emit window surfaces here as an
/// out-of-order SN (a peer's half-window RX gate would drop that frame).
#[cfg(all(test, feature = "codec-push", feature = "codec-frame"))]
mod tx_order_tests {
    use super::{parse_inbound, InboundFrame};
    use wz_runtime_tokio_test_support::fixture_session_init_params;

    #[test]
    fn concurrent_sends_keep_mint_order_on_the_wire() {
        // 4 threads x 25 sends = 100 frames, inside the fixture's 7-bit
        // ring (seq_num_res=0 -> mask 127), so the expected wire sequence
        // is exactly 0..100 with no wrap arithmetic.
        let (actions, driver) =
            crate::test_fixtures::recording_actions_with_params(fixture_session_init_params());
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| {
                    for _ in 0..25 {
                        actions
                            .send_push_literal("home/t", b"v", /*reliable=*/ true)
                            .expect("send");
                    }
                });
            }
        });
        assert_eq!(driver.frame_count(), 100);
        let mut sns = Vec::with_capacity(100);
        for i in 0..100 {
            let bytes = driver.frame_bytes(i);
            let InboundFrame::Frame { sn, .. } =
                parse_inbound(&bytes).expect("parse emitted frame")
            else {
                panic!("frame {i} is not a T_MID_FRAME");
            };
            sns.push(sn);
        }
        let expected: Vec<u64> = (0..100).collect();
        assert_eq!(
            sns, expected,
            "wire SN order must equal mint order (single mint+emit lock hold)"
        );
    }
}

/// R311kd — negotiated-min MTU: the outbound frame budget is
/// `min(own batch_size, peer-advertised batch_size)` with `0` as the
/// unset/65535 sentinel on either side (zenoh-pico sizes its TX wbuf to
/// `min(link MTU, negotiated batch_size)`, unicast/transport.c:47-49 —
/// the R311jm "honor the peer's advertised batch_size" carry).
/// Feature-independent since R311kl (the peer projection honors the
/// advertisement in every build); `codec-init-body` is needed to
/// capture the caps off a crafted InitAck through the production
/// `handle_inbound` path.
#[cfg(all(test, feature = "codec-init-body"))]
mod negotiated_mtu_tests {
    use super::SessionInitParams;
    use wz_runtime_tokio_test_support::fixture_session_init_params;
    use wz_session_wire_fixtures::craft_initack_wire_with_caps;

    #[test]
    fn negotiated_batch_mtu_takes_min_of_own_and_peer() {
        let params = SessionInitParams {
            batch_size: 1024,
            ..fixture_session_init_params()
        };
        let (actions, _driver) = crate::test_fixtures::handshaking_actions_with_params(params);
        assert_eq!(
            actions.negotiated_batch_mtu(),
            1024,
            "no peer caps yet -> own advertisement"
        );
        // Peer InitAck advertises 512 — a conforming reduction (< own 1024).
        let wire = craft_initack_wire_with_caps(&[0xC0], 0x00, 512);
        actions.admit_init(
            &actions
                .handle_inbound(&wire)
                .expect("parse InitAck")
                .control_facts(),
        );
        actions.enter_established();
        assert_eq!(
            actions.negotiated_batch_mtu(),
            512,
            "peer reduction must bound the TX budget (negotiated min)"
        );
    }

    #[test]
    fn negotiated_batch_mtu_zero_is_unset_sentinel() {
        // Own unset (0) -> 65535 wire ceiling, not a zero budget.
        let (actions, _driver) =
            crate::test_fixtures::handshaking_actions_with_params(fixture_session_init_params());
        assert_eq!(actions.negotiated_batch_mtu(), 65_535);
        // Peer 0 (an unconfigured wz peer advertises its params verbatim)
        // is the same sentinel: contributes the ceiling, not 0.
        let wire = craft_initack_wire_with_caps(&[0xC0], 0x00, 0);
        actions.admit_init(
            &actions
                .handle_inbound(&wire)
                .expect("parse InitAck")
                .control_facts(),
        );
        actions.enter_established();
        assert_eq!(
            actions.negotiated_batch_mtu(),
            65_535,
            "peer batch_size 0 = unset sentinel, not a zero budget"
        );
    }

    /// Behavioral: the peer's reduction — not the local advertisement —
    /// decides when a PUT fragments. Own side is unset (65535 ceiling);
    /// the peer's 64-byte budget must split the ~200-byte PUT into a
    /// fragment chain whose every frame fits the peer budget.
    #[cfg(all(feature = "transport-fragmentation", feature = "codec-push"))]
    #[test]
    fn peer_batch_reduction_fragments_oversize_put() {
        let (actions, driver) =
            crate::test_fixtures::handshaking_actions_with_params(fixture_session_init_params());
        let wire = craft_initack_wire_with_caps(&[0xC0], 0x00, 64);
        actions.admit_init(
            &actions
                .handle_inbound(&wire)
                .expect("parse InitAck")
                .control_facts(),
        );
        actions.enter_established();

        let value: Vec<u8> = (0..200u32).map(|i| (i * 3) as u8).collect();
        actions
            .send_push_literal("home/sensor/bulk", &value, /*reliable=*/ true)
            .expect("send oversize push");

        let n = driver.frame_count();
        assert!(
            n > 1,
            "the peer's 64-byte budget must fragment the ~200-byte PUT, got {n} frame(s)"
        );
        for i in 0..n {
            assert!(
                driver.frame_bytes(i).len() <= 64,
                "fragment {i} exceeds the peer-advertised 64-byte budget"
            );
        }
    }

    /// On a streamed link the batch carries the 2-byte length as well as the
    /// frame, and zenoh and zenoh-pico size the batch, both to write it and to
    /// read it, at the negotiated batch size with the length inside it. A frame
    /// that filled the whole batch left a batch two bytes past what the peer
    /// accepts: a device that advertised 2048 never received the 2047- and
    /// 2048-byte frames a put sent whole.
    ///
    /// Puts sized across the point where one frame would fill the batch: no
    /// frame leaves less than the length's room, and the largest takes exactly
    /// the rest, so a budget short of it, which fragments what zenoh sends
    /// whole, fails too.
    #[cfg(all(feature = "transport-fragmentation", feature = "codec-push"))]
    #[test]
    fn a_streamed_link_keeps_the_length_inside_the_negotiated_batch() {
        const BATCH: usize = 128;
        let length = wz_session_core::link::STREAM_BATCH_LENGTH_BYTES;
        let (actions, driver) =
            crate::test_fixtures::recording_actions_length_prefixed(fixture_session_init_params());
        let wire = craft_initack_wire_with_caps(&[0xC0], 0x00, BATCH as u16);
        actions.admit_init(
            &actions
                .handle_inbound(&wire)
                .expect("parse InitAck")
                .control_facts(),
        );
        actions.enter_established();
        assert_eq!(actions.negotiated_batch_mtu(), BATCH);
        assert_eq!(actions.batch_envelope_bytes(), length);

        let mut longest = 0;
        for size in BATCH / 2..=BATCH {
            let before = driver.frame_count();
            actions
                .send_push_literal("home/sensor/bulk", &vec![0x5A; size], true)
                .expect("send push");
            for i in before..driver.frame_count() {
                let frame = driver.frame_bytes(i).len();
                assert!(
                    frame + length <= BATCH,
                    "a {size}-byte value left a {frame}-byte frame: behind its {length}-byte \
                     length the batch is {} bytes, past the negotiated {BATCH}",
                    frame + length
                );
                longest = longest.max(frame);
            }
        }
        assert_eq!(
            longest,
            BATCH - length,
            "the largest frame must fill the batch up to the length's room"
        );
    }

    /// On a link that carries its best-effort frames on a datagram companion,
    /// each class is sized by its own carriage: a reliable frame fills the
    /// negotiated batch up to the stream's length, a best-effort frame fills the
    /// companion's bound with no length in front and fragments past it. A link
    /// without a companion sizes both classes the same.
    #[cfg(all(feature = "transport-fragmentation", feature = "codec-push"))]
    #[test]
    fn a_datagram_companion_bounds_the_best_effort_frames_alone() {
        use crate::Reliability;
        const BATCH: usize = 512;
        const COMPANION: usize = 100;
        let length = wz_session_core::link::STREAM_BATCH_LENGTH_BYTES;
        let (actions, driver) = crate::test_fixtures::recording_actions_with_datagram_companion(
            fixture_session_init_params(),
            COMPANION,
        );
        let wire = craft_initack_wire_with_caps(&[0xC0], 0x00, BATCH as u16);
        actions.admit_init(
            &actions
                .handle_inbound(&wire)
                .expect("parse InitAck")
                .control_facts(),
        );
        actions.enter_established();
        assert_eq!(
            actions
                .negotiated_tx_limits_for(Reliability::Reliable)
                .map(|(budget, _)| budget),
            Some(BATCH - length)
        );
        assert_eq!(
            actions
                .negotiated_tx_limits_for(Reliability::BestEffort)
                .map(|(budget, _)| budget),
            Some(COMPANION)
        );
        assert_eq!(actions.batch_envelope_bytes_for(Reliability::BestEffort), 0);
        assert_eq!(actions.batch_envelope_bytes(), length);

        let mut longest = [0usize; 2];
        for size in 40..=300 {
            for reliable in [true, false] {
                let before = driver.frame_count();
                actions
                    .send_push_literal("home/sensor/bulk", &vec![0x5A; size], reliable)
                    .expect("send push");
                let (class, bound) = if reliable {
                    (Reliability::Reliable, BATCH - length)
                } else {
                    (Reliability::BestEffort, COMPANION)
                };
                for i in before..driver.frame_count() {
                    let frame = driver.frame_bytes(i).len();
                    assert_eq!(driver.frame_reliability(i), class, "a {size}-byte value");
                    assert!(
                        frame <= bound,
                        "a {size}-byte {class:?} value left a {frame}-byte frame, past {bound}"
                    );
                    longest[usize::from(reliable)] = longest[usize::from(reliable)].max(frame);
                }
            }
        }
        assert_eq!(
            longest[0], COMPANION,
            "a best-effort frame fills the companion"
        );
        assert!(
            longest[1] > COMPANION,
            "a reliable frame is not held to the companion's bound"
        );

        let (plain, _) =
            crate::test_fixtures::recording_actions_length_prefixed(fixture_session_init_params());
        plain.admit_init(
            &plain
                .handle_inbound(&wire)
                .expect("parse InitAck")
                .control_facts(),
        );
        plain.enter_established();
        let reliable = plain.negotiated_tx_limits_for(Reliability::Reliable);
        assert!(reliable.is_some(), "established, the limits are settled");
        assert_eq!(
            plain.negotiated_tx_limits_for(Reliability::BestEffort),
            reliable,
            "a link without a companion sizes both classes the same"
        );
    }
}

/// R311ke — unicast RX SN gate: handshake seeding + the reassembly
/// chain-clear a channel-gate rejection triggers. The half-window admit
/// logic itself is unit-tested in `wz_session_core::sn` (RxSn) and the
/// dispatcher wiring in `tests/session_fsm_driver_loop.rs`; these pin
/// the two stateful seams — OpenAck `initial_sn` seeds the gate through
/// the production `handle_inbound` path (peer.c:212-214 parity), and a
/// `RxSnRejected` outcome clears the channel's in-progress chain through
/// `dispatch_datagram_reassembling` (rx.c dbuf-clear parity).
/// R311y816 — the Open body's `initial_sn` is DERIVED at the encode seam
/// (zenoh's `compute_sn`, `io/zenoh-transport/src/unicast/establishment/mod.rs` @
/// `pub(super) fn compute_sn(`, at both Open seams),
/// not carried from `SessionInitParams`. These pin the WIRING that
/// `wz_session_core::initial_sn`'s own unit tests cannot see: that the
/// announced origin is the derived one rather than the literal `0` every wz
/// host constructs with, that both handshake roles derive it, and that the
/// TX conduits are seeded from the SAME value so the first Frame wz emits is
/// the SN it just told the peer to expect.
#[cfg(all(test, feature = "codec-open-body", feature = "codec-init-body"))]
mod derived_initial_sn_tests {
    use wz_runtime_tokio_test_support::fixture_session_init_params;
    use wz_session_core::ext_chain_role::ExtChainRole;
    use wz_session_core::inbound::{parse_inbound, InboundFrame};
    use wz_session_core::initial_sn::derive_initial_sn;
    use wz_session_wire_fixtures::{
        craft_initack_wire_with_caps, craft_initsyn_wire, FIXTURE_LISTENER_ZID, FIXTURE_PEER_ZID,
    };

    /// The packed `sn_res` the crafted peer advertises: `seq_num_res = 2`
    /// (the 28-bit ring `mask_from_res(2)`), `req_id_res = 2` — the shipped
    /// demo / capi advertisement, so the ring under test is the one
    /// production negotiates rather than the fixture's degenerate 7-bit one.
    const SN_RES_SEQ2_REQ2: u8 = 0x0A;

    fn params_with_res2() -> wz_session_core::session_init_params::SessionInitParams {
        let mut params = fixture_session_init_params();
        params.seq_num_res = crate::policy::SnResolution::Bits32;
        params
    }

    /// The `initial_sn` an encoded Open frame carries, read back through the
    /// production decoder rather than by byte offset (the body is
    /// `lease` + `initial_sn` VLE and the lease compaction moves the offset).
    fn announced_initial_sn(wire: &[u8]) -> u64 {
        match parse_inbound(wire).expect("encoded Open re-parses") {
            InboundFrame::Open { body, .. } => body.initial_sn,
            other => panic!("expected Open, got {other:?}"),
        }
    }

    /// THE DEFECT, on the INITIATOR: before this every OpenSyn wz emitted
    /// announced the literal `0` its `SessionInitParams` was built with.
    #[test]
    fn opensyn_announces_the_derived_origin_not_zero() {
        let (actions, _driver) =
            crate::test_fixtures::handshaking_actions_with_params(params_with_res2());
        actions.admit_init(
            &actions
                .handle_inbound(&craft_initack_wire_with_caps(&[], SN_RES_SEQ2_REQ2, 1024))
                .expect("parse InitAck")
                .control_facts(),
        );

        let wire = actions
            .encode_open_with_role(false, None, ExtChainRole::OpenSyn)
            .expect("encode OpenSyn");
        let announced = announced_initial_sn(&wire);

        assert_eq!(
            announced,
            wz_session_core::sn::to_wire(derive_initial_sn(
                &[0x01; 4],
                &FIXTURE_LISTENER_ZID,
                wz_session_core::sn::mask_from_res(2)
            )),
            "OpenSyn must announce compute_sn(own, peer, negotiated mask)"
        );
        assert_ne!(announced, 0, "the pre-R311y816 constant origin");
    }

    /// The ACCEPTOR twin — zenoh derives at BOTH Open seams, and a fix wired
    /// only into the initiator would leave every wz acceptor on the constant.
    /// The peer here is the InitSyn's zid, which is a DIFFERENT fixture
    /// constant, so this cannot pass by accidentally reusing the arm above.
    #[test]
    fn openack_announces_the_derived_origin_not_zero() {
        let (actions, _driver) =
            crate::test_fixtures::handshaking_actions_with_params(params_with_res2());
        actions.admit_init(
            &actions
                .handle_inbound(&craft_initsyn_wire())
                .expect("parse InitSyn")
                .control_facts(),
        );

        let wire = actions
            .encode_open_with_role(true, None, ExtChainRole::OpenAck)
            .expect("encode OpenAck");
        let announced = announced_initial_sn(&wire);

        assert_eq!(
            announced,
            wz_session_core::sn::to_wire(derive_initial_sn(
                &[0x01; 4],
                &FIXTURE_PEER_ZID,
                // The crafted InitSyn advertises sn_res 0, so the negotiated
                // ring is min(2, 0) = 0 — the mask this arm must use, and a
                // seam that masked with its OWN advertisement would fail here.
                wz_session_core::sn::mask_from_res(0)
            )),
            "OpenAck must announce compute_sn(own, peer, negotiated mask)"
        );
        assert_ne!(announced, 0, "the pre-R311y816 constant origin");
    }

    /// The announced origin and the first minted Frame SN are ONE fact. A
    /// derivation that reached the wire without re-seeding the conduits
    /// would announce one origin and then emit a Frame at `0`, which the
    /// peer's freshly seeded RX gate reads as far-stale and drops.
    #[cfg(feature = "codec-frame")]
    #[test]
    fn the_announced_origin_is_the_first_minted_frame_sn() {
        let (actions, _driver) =
            crate::test_fixtures::handshaking_actions_with_params(params_with_res2());
        actions.admit_init(
            &actions
                .handle_inbound(&craft_initack_wire_with_caps(&[], SN_RES_SEQ2_REQ2, 1024))
                .expect("parse InitAck")
                .control_facts(),
        );

        let wire = actions
            .encode_open_with_role(false, None, ExtChainRole::OpenSyn)
            .expect("encode OpenSyn");
        let announced = announced_initial_sn(&wire);

        let mask = actions.negotiated_sn_mask();
        assert_eq!(
            actions.next_outbound_frame_sn(wz_session_core::qos::Priority::DEFAULT, true, mask),
            announced,
            "the first reliable Frame must carry the announced origin"
        );
        assert_eq!(
            actions.next_outbound_frame_sn(wz_session_core::qos::Priority::DEFAULT, false, mask),
            announced,
            "the best-effort conduit was seeded from the same origin"
        );
    }

    /// The property the constant destroyed: one node's sessions to two
    /// different peers no longer start from the same ring position. This is
    /// the arm that a derivation ignoring the PEER zid would fail while
    /// every assertion above still passed.
    #[test]
    fn two_peers_get_two_origins() {
        let announce_to = |peer_zid: &[u8]| {
            let (actions, _driver) =
                crate::test_fixtures::handshaking_actions_with_params(params_with_res2());
            let mut wire = craft_initack_wire_with_caps(&[], SN_RES_SEQ2_REQ2, 1024);
            // Overwrite the crafted InitAck's 4-byte zid in place (offset 3:
            // header, version, cbyte, then the zid).
            wire[3..7].copy_from_slice(peer_zid);
            actions.admit_init(
                &actions
                    .handle_inbound(&wire)
                    .expect("parse InitAck")
                    .control_facts(),
            );
            announced_initial_sn(
                &actions
                    .encode_open_with_role(false, None, ExtChainRole::OpenSyn)
                    .expect("encode OpenSyn"),
            )
        };
        assert_ne!(
            announce_to(&[0xA0, 0xA1, 0xA2, 0xA3]),
            announce_to(&[0xA0, 0xA1, 0xA2, 0xA4]),
            "the origin must be a function of the peer, not of this node alone"
        );
    }

    /// A redial re-derives the SAME origin with nothing persisted between
    /// attempts — zenoh's stated reason for hashing rather than drawing
    /// entropy ("in case of multilink it's important that the same
    /// initial_sn is used for every connection attempt"). Two INDEPENDENT
    /// action bundles stand in for the two attempts; a random draw would
    /// fail here and a per-attempt counter would too.
    #[test]
    fn a_second_attempt_at_the_same_peer_derives_the_same_origin() {
        let attempt = || {
            let (actions, _driver) =
                crate::test_fixtures::handshaking_actions_with_params(params_with_res2());
            actions.admit_init(
                &actions
                    .handle_inbound(&craft_initack_wire_with_caps(&[], SN_RES_SEQ2_REQ2, 1024))
                    .expect("parse InitAck")
                    .control_facts(),
            );
            announced_initial_sn(
                &actions
                    .encode_open_with_role(false, None, ExtChainRole::OpenSyn)
                    .expect("encode OpenSyn"),
            )
        };
        assert_eq!(attempt(), attempt());
    }

    /// Before any INIT lands there is no peer zid to hash, and the seam says
    /// so instead of hashing an empty slice: the construction-time
    /// `params.initial_sn` still encodes. Pins that the substitution is
    /// scoped to a NEGOTIATED session — the arm every test that drives
    /// `encode_open_with_role` without a handshake rides.
    #[test]
    fn without_a_peer_zid_the_constructed_origin_still_encodes() {
        let mut params = params_with_res2();
        params.initial_sn = 41;
        let (actions, _driver) = crate::test_fixtures::handshaking_actions_with_params(params);
        let wire = actions
            .encode_open_with_role(false, None, ExtChainRole::OpenSyn)
            .expect("encode OpenSyn");
        assert_eq!(announced_initial_sn(&wire), 41);
    }
}

#[cfg(all(test, feature = "codec-open-body", feature = "codec-frame"))]
mod rx_sn_gate_tests {
    use wz_runtime_tokio_test_support::fixture_session_init_params;
    use wz_session_wire_fixtures::craft_openack_wire;

    /// R2782 — driven through the initiator's own handshake, not a bare
    /// parse. The seed is the ADMITTED OpenAck's (`admit_open_ack`), and an
    /// OpenAck is admitted only while the initiator awaits one -- after its
    /// OpenSyn is out -- so a parse alone no longer seeds anything, which is
    /// the fix: a replayed OpenAck after `Established` used to.
    ///
    /// Through the session core's receive (`dispatch_datagram`), because inside this crate's own
    /// tests the test-support driver implements the OTHER copy of `LinkDriver` (the support crate
    /// depends on this one, so the graph holds two); the receive takes the bytes themselves.
    #[cfg(all(feature = "session-unicast-open", feature = "codec-init-body"))]
    #[test]
    fn openack_initial_sn_seeds_rx_gate() {
        use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;
        use wz_session_wire_fixtures::craft_initack_wire;

        let (actions, _driver) =
            crate::test_fixtures::handshaking_actions_with_params(fixture_session_init_params());
        let mut engine = super::new_session_engine(&actions);
        engine.initialize().unwrap_or_else(|never| match never {});
        engine.process_event(E::OutboundStart);
        engine.process_event(E::LinkOpened);
        let mut handshake = wz_session_core::drive::DatagramReader::new();
        for wire in [craft_initack_wire(&[0x11; 8]), craft_openack_wire(5)] {
            let _ = wz_session_core::drive::dispatch_datagram(
                &wire,
                wz_session_core::drive::ReadFor::new(&actions, actions.kernel_peer()),
                &mut engine,
                &mut handshake,
                0,
                &mut |_: wz_session_core::driver_loop::IterationEvent<'_, '_>| {},
            );
        }
        assert_eq!(
            engine.get_current_state(),
            crate::session_fsm_unicast::SessionFsmUnicastState::Established,
            "the handshake completed, so the OpenAck was the admitted one"
        );
        assert!(
            !actions.admit_rx_frame_sn(
                actions.kernel_peer(),
                wz_session_core::qos::Priority::DEFAULT,
                true,
                4
            ),
            "a frame BEFORE the announced initial_sn is stale"
        );
        assert!(
            actions.admit_rx_frame_sn(
                actions.kernel_peer(),
                wz_session_core::qos::Priority::DEFAULT,
                true,
                5
            ),
            "the first frame at exactly initial_sn passes (decrement seed)"
        );
        assert!(
            !actions.admit_rx_frame_sn(
                actions.kernel_peer(),
                wz_session_core::qos::Priority::DEFAULT,
                true,
                5
            ),
            "and the duplicate of it is stale"
        );
        assert!(
            actions.admit_rx_frame_sn(
                actions.kernel_peer(),
                wz_session_core::qos::Priority::DEFAULT,
                false,
                5
            ),
            "the best-effort channel was seeded too and gates independently"
        );
    }

    /// The receive in place that reassembles ends the chain of a channel whose `Frame` or
    /// `Fragment` the SN gate drops, where the gate drops it, and reports each drop once.
    #[cfg(feature = "reassembly")]
    #[test]
    fn the_reassembling_receive_in_place_ends_the_chain_of_a_dropped_head() {
        use wz_session_core::drive::{dispatch_datagram_reassembling, DatagramReader};
        use wz_session_core::driver_loop::{DriverLoopOutcome, IterationEvent};
        use wz_session_core::policy::StaleSnChain;
        use wz_session_core::reassembly_dispatch::{ReassemblyConfig, ReassemblyDispatcher};

        let mut read = 0;
        for (value, expected) in [
            (StaleSnChain::End, [1usize, 0, 1, 0]),
            (StaleSnChain::Keep, [1, 1, 1, 1]),
        ] {
            let mut params = fixture_session_init_params();
            if params.policy.select_stale_sn_chain(value).is_err() {
                continue;
            }
            read += 1;
            let (actions, _driver) = crate::test_fixtures::recording_actions_with_params(params);
            actions.fact_remote_peer_zid(|slot| *slot = Some([0x0A; 4].into()));
            let mut engine = super::new_session_engine(&actions);
            engine.initialize().unwrap_or_else(|never| match never {});
            wz_runtime_tokio_test_support::drive_to_established(&mut engine);
            let mut reasm: ReassemblyDispatcher<4, 4096> =
                ReassemblyDispatcher::new(ReassemblyConfig::new(2, 5_000));
            let mut reader = DatagramReader::new();
            // A reliable Fragment with more to come (`0x06 | R | M`) of one payload byte, and a
            // reliable Frame with no record (`0x05 | R`), each at a one-byte SN.
            let fragment = |sn: u8| vec![0x66, sn, 0x01];
            let frame = |sn: u8| vec![0x25, sn];
            let mut rejected = 0usize;
            let mut chains = Vec::new();
            for unit in [fragment(10), frame(9), fragment(11), fragment(9)] {
                let mut sink = |e: IterationEvent<'_, '_>| {
                    if matches!(
                        e,
                        IterationEvent::Poll(DriverLoopOutcome::RxSnRejected { .. })
                    ) {
                        rejected += 1;
                    }
                };
                dispatch_datagram_reassembling(
                    &unit,
                    wz_session_core::drive::ReadFor::new(&actions, actions.kernel_peer()),
                    &mut engine,
                    &mut reader,
                    &mut reasm,
                    0,
                    &mut sink,
                );
                chains.push(reasm.active_chains());
            }
            // Under `end`: a chain begun, ended by the dropped Frame, begun again, ended by the
            // dropped Fragment. Under `keep`: one chain, which neither drop ends.
            assert_eq!(chains, expected, "{value:?}");
            assert_eq!(rejected, 2, "{value:?}: each drop reported once");
        }
        assert!(
            read >= 1,
            "the build's domain holds a value of stale-sn-chain"
        );
    }

    /// The clear a dropped head makes is its own channel's: a best-effort `Frame` the SN gate drops
    /// leaves the reliable chain staged. CONTROL: the best-effort frame was dropped. Turned red by
    /// a clear that ends every chain of the session (`drive::abort_rejected_channel`).
    #[cfg(feature = "reassembly")]
    #[test]
    fn a_dropped_best_effort_head_leaves_the_reliable_chain_staged() {
        use wz_session_core::drive::{dispatch_datagram_reassembling, DatagramReader};
        use wz_session_core::driver_loop::{DriverLoopOutcome, IterationEvent};
        use wz_session_core::reassembly_dispatch::{ReassemblyConfig, ReassemblyDispatcher};

        let (actions, _driver) =
            crate::test_fixtures::recording_actions_with_params(fixture_session_init_params());
        actions.fact_remote_peer_zid(|slot| *slot = Some([0x0A; 4].into()));
        let mut engine = super::new_session_engine(&actions);
        engine.initialize().unwrap_or_else(|never| match never {});
        wz_runtime_tokio_test_support::drive_to_established(&mut engine);
        let mut reasm: ReassemblyDispatcher<4, 4096> =
            ReassemblyDispatcher::new(ReassemblyConfig::new(2, 5_000));
        let mut reader = DatagramReader::new();
        // A reliable Fragment with more to come (`0x06 | R | M`), then a best-effort Frame with no
        // record (`0x05`) twice at one SN: the second is stale on its own channel.
        let mut rejected = Vec::new();
        for unit in [vec![0x66u8, 10, 0x01], vec![0x05, 9], vec![0x05, 9]] {
            let mut sink = |e: IterationEvent<'_, '_>| {
                if let IterationEvent::Poll(DriverLoopOutcome::RxSnRejected { reliable, .. }) = e {
                    rejected.push(*reliable);
                }
            };
            dispatch_datagram_reassembling(
                &unit,
                wz_session_core::drive::ReadFor::new(&actions, actions.kernel_peer()),
                &mut engine,
                &mut reader,
                &mut reasm,
                0,
                &mut sink,
            );
        }
        assert_eq!(
            rejected,
            [false],
            "CONTROL: the best-effort frame was dropped"
        );
        assert_eq!(
            reasm.active_chains(),
            1,
            "the reliable chain is still staged"
        );
    }

    /// The reassembling receive raises the chain an ingest evicted, beside the fragment's own
    /// staging: under oldest-wins a one-slot pool gives the slot of the open chain to the next
    /// chain start, and the sink is told of the ended chain once, as `Evicted`. Turned red by a
    /// stage that drops the Router's displaced chain unreported (`driver_loop::rejoin_fragment`).
    #[cfg(feature = "reassembly")]
    #[test]
    fn the_reassembling_receive_raises_a_chain_evicted_for_a_new_one() {
        use wz_session_core::drive::{dispatch_datagram_reassembling, DatagramReader};
        use wz_session_core::driver_loop::{IterationEvent, ReassemblyDropReason};
        use wz_session_core::reassembly_dispatch::{
            PoolOverflow, ReassemblyConfig, ReassemblyDispatcher,
        };

        let (actions, _driver) =
            crate::test_fixtures::recording_actions_with_params(fixture_session_init_params());
        actions.fact_remote_peer_zid(|slot| *slot = Some([0x0A; 4].into()));
        let mut engine = super::new_session_engine(&actions);
        engine.initialize().unwrap_or_else(|never| match never {});
        wz_runtime_tokio_test_support::drive_to_established(&mut engine);
        let mut reasm: ReassemblyDispatcher<1, 4096> = ReassemblyDispatcher::new(
            ReassemblyConfig::new(2, 5_000).with_pool_overflow(PoolOverflow::OldestWins),
        );
        let mut reader = DatagramReader::new();
        // Two chain starts of one peer, a reliable one (`0x06 | R | M`) and a best-effort one
        // (`0x06 | M`): the second finds the one slot held by the first.
        let mut drops: Vec<ReassemblyDropReason> = Vec::new();
        for unit in [[0x66u8, 30, 0x01], [0x46, 30, 0x01]] {
            let mut sink = |e: IterationEvent<'_, '_>| {
                if let IterationEvent::ReassemblyDropped(reason) = e {
                    drops.push(reason);
                }
            };
            dispatch_datagram_reassembling(
                &unit,
                wz_session_core::drive::ReadFor::new(&actions, actions.kernel_peer()),
                &mut engine,
                &mut reader,
                &mut reasm,
                0,
                &mut sink,
            );
        }
        assert_eq!(drops, [ReassemblyDropReason::Evicted]);
        assert_eq!(reasm.active_chains(), 1, "the new chain holds the slot");
    }

    /// A Fragment on a receive with no Router passes the gates a staged one passes and is then
    /// dropped: its SN moves its channel's gate, so a later Frame at a lower SN is stale, and it
    /// is told as a step with nothing to hand on. Turned red by a receive that drops the fragment
    /// before its gates (`drive::fragment_without_router`).
    #[cfg(feature = "reassembly")]
    #[test]
    fn a_fragment_with_no_router_passes_its_gates_and_is_dropped() {
        use wz_session_core::drive::{dispatch_datagram, DatagramPath, DatagramReader};
        use wz_session_core::driver_loop::{DriverLoopOutcome, IterationEvent};

        let (actions, _driver) =
            crate::test_fixtures::recording_actions_with_params(fixture_session_init_params());
        let mut engine = super::new_session_engine(&actions);
        engine.initialize().unwrap_or_else(|never| match never {});
        wz_runtime_tokio_test_support::drive_to_established(&mut engine);
        let mut reader = DatagramReader::new();
        let mut dropped = 0usize;
        let mut sink = |e: IterationEvent<'_, '_>| {
            if matches!(e, IterationEvent::Poll(DriverLoopOutcome::SideEffectOnly)) {
                dropped += 1;
            }
        };
        // A final reliable Fragment (`0x06 | R`) at SN 10 with one payload byte.
        let path = dispatch_datagram(
            &[0x26, 10, 0x01],
            wz_session_core::drive::ReadFor::new(&actions, actions.kernel_peer()),
            &mut engine,
            &mut reader,
            0,
            &mut sink,
        );
        assert_eq!(path, DatagramPath::FragmentUnstaged);
        assert_eq!(dropped, 1, "told once, with nothing handed on");
        let mut rejected = 0usize;
        let mut sink = |e: IterationEvent<'_, '_>| {
            if matches!(
                e,
                IterationEvent::Poll(DriverLoopOutcome::RxSnRejected { .. })
            ) {
                rejected += 1;
            }
        };
        // A reliable Frame with no record (`0x05 | R`) at SN 9, behind the fragment's.
        dispatch_datagram(
            &[0x25, 9],
            wz_session_core::drive::ReadFor::new(&actions, actions.kernel_peer()),
            &mut engine,
            &mut reader,
            0,
            &mut sink,
        );
        assert_eq!(rejected, 1, "the fragment's SN moved the reliable gate");
    }

    /// A link's receive keys its chains by no peer in a Router whose links' chains are each one
    /// link's (`FacePeers`, a face's own Router where a face may be a group's): it reads no zid for
    /// the chain, so the empty key names the chain and the session's zid does not. CONTROL: the
    /// same receive into a Router the links of several peers share (`ManyPeers`) keys its chain by
    /// the zid. Turned red by `drive::fragment_in_place` keying a chain by the zid where the
    /// Router's `ChainPeers::LINK_KEYED` is false.
    #[cfg(feature = "reassembly")]
    #[test]
    fn a_face_routers_link_chain_is_keyed_by_no_peer() {
        use wz_session_core::chain_staging::HeapStaging;
        use wz_session_core::drive::{dispatch_datagram_reassembling, DatagramReader};
        use wz_session_core::driver_loop::IterationEvent;
        use wz_session_core::reassembly_dispatch::{
            FacePeers, ManyPeers, ReassemblyConfig, ReassemblyDispatcher,
        };

        let (actions, _driver) =
            crate::test_fixtures::recording_actions_with_params(fixture_session_init_params());
        let zid = [0x0A; 4];
        actions.fact_remote_peer_zid(|slot| *slot = Some(zid.into()));
        let mut engine = super::new_session_engine(&actions);
        engine.initialize().unwrap_or_else(|never| match never {});
        wz_runtime_tokio_test_support::drive_to_established(&mut engine);
        let mut face: ReassemblyDispatcher<4, 4096, HeapStaging<4, 4096>, FacePeers> =
            ReassemblyDispatcher::new(ReassemblyConfig::new(2, 5_000));
        let mut shared: ReassemblyDispatcher<4, 4096, HeapStaging<4, 4096>, ManyPeers> =
            ReassemblyDispatcher::new(ReassemblyConfig::new(2, 5_000));
        let mut reader = DatagramReader::new();
        let mut sink = |_e: IterationEvent<'_, '_>| {};
        // A reliable Fragment with more to come (`0x06 | R | M`) of one payload byte at a one-byte
        // SN; the two SNs follow each other, so the channel's gate admits both.
        dispatch_datagram_reassembling(
            &[0x66, 10, 0x01],
            wz_session_core::drive::ReadFor::new(&actions, actions.kernel_peer()),
            &mut engine,
            &mut reader,
            &mut face,
            0,
            &mut sink,
        );
        dispatch_datagram_reassembling(
            &[0x66, 11, 0x01],
            wz_session_core::drive::ReadFor::new(&actions, actions.kernel_peer()),
            &mut engine,
            &mut reader,
            &mut shared,
            0,
            &mut sink,
        );
        assert_eq!(
            (face.active_chains(), shared.active_chains()),
            (1, 1),
            "CONTROL: each Router staged its chain"
        );
        assert_eq!(
            face.abort_peer(&zid),
            0,
            "the zid names no chain of the face"
        );
        assert_eq!(
            shared.abort_peer(&[]),
            0,
            "CONTROL: the empty key names no chain of the shared Router"
        );
        assert_eq!(
            face.abort_peer(&[]),
            1,
            "the empty key names the link's chain"
        );
        assert_eq!(
            shared.abort_peer(&zid),
            1,
            "CONTROL: the zid names the shared Router's chain"
        );
    }

    /// A link this node dialled keys its chains in a Router several peers' links share by its
    /// peer's zid, the one the InitAck carried, as a link it accepted does: the handshake runs
    /// whole, so the key is what the admission recorded and not a slot the test wrote. Turned red
    /// by an admission that records an InitAck's zid where the chains do not read it
    /// (`SessionLinkActions::record_init`, `drive::chain_peer`), which leaves them the empty key.
    #[cfg(all(
        feature = "reassembly",
        feature = "session-unicast-open",
        feature = "codec-init-body"
    ))]
    #[test]
    fn a_dialled_links_chain_in_a_shared_router_is_keyed_by_its_peer() {
        use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;
        use wz_session_core::chain_staging::HeapStaging;
        use wz_session_core::drive::{dispatch_datagram_reassembling, DatagramReader};
        use wz_session_core::driver_loop::IterationEvent;
        use wz_session_core::reassembly_dispatch::{
            ManyPeers, ReassemblyConfig, ReassemblyDispatcher,
        };
        use wz_session_wire_fixtures::{craft_initack_wire, FIXTURE_LISTENER_ZID};

        let (actions, _driver) =
            crate::test_fixtures::handshaking_actions_with_params(fixture_session_init_params());
        let mut engine = super::new_session_engine(&actions);
        engine.initialize().unwrap_or_else(|never| match never {});
        engine.process_event(E::OutboundStart);
        engine.process_event(E::LinkOpened);
        let mut shared: ReassemblyDispatcher<4, 4096, HeapStaging<4, 4096>, ManyPeers> =
            ReassemblyDispatcher::new(ReassemblyConfig::new(2, 5_000));
        let mut reader = DatagramReader::new();
        // The InitAck and the OpenAck of the peer, then a reliable Fragment with more to come
        // (`0x06 | R | M`) at the SN the OpenAck announced.
        for wire in [
            craft_initack_wire(&[0x11; 8]),
            craft_openack_wire(5),
            vec![0x66, 5, 0xAB],
        ] {
            dispatch_datagram_reassembling(
                &wire,
                wz_session_core::drive::ReadFor::new(&actions, actions.kernel_peer()),
                &mut engine,
                &mut reader,
                &mut shared,
                0,
                &mut |_: IterationEvent<'_, '_>| {},
            );
        }
        assert_eq!(shared.active_chains(), 1, "CONTROL: the chain was staged");
        assert_eq!(
            shared.abort_peer(&[]),
            0,
            "the empty key names no chain of a dialled link"
        );
        assert_eq!(
            shared.abort_peer(&FIXTURE_LISTENER_ZID),
            1,
            "the zid the InitAck carried names it"
        );
    }

    /// A Fragment the reassembling receive in place stages is told to its sink once, through the
    /// sink's fragment door and not as an event: a sink that answers the door itself is handed no
    /// `InPlaceFragment` event, and a sink that keeps the door's default is handed exactly one.
    /// CONTROL: each fragment was staged. Turned red by a staging that tells the fragment through
    /// `event` (`drive::fragment_in_place`), or a door whose default tells nothing.
    #[cfg(feature = "reassembly")]
    #[test]
    fn a_fragment_staged_in_place_is_told_through_the_sinks_fragment_door() {
        use wz_session_core::drive::{dispatch_datagram_reassembling, DatagramReader};
        use wz_session_core::driver_loop::{EventSink, InPlaceFragment, IterationEvent};
        use wz_session_core::reassembly_dispatch::{ReassemblyConfig, ReassemblyDispatcher};

        /// A sink that answers the fragment door itself.
        #[derive(Default)]
        struct Door {
            told: Vec<(u64, Vec<u8>)>,
            events: usize,
        }
        impl EventSink for Door {
            fn event(&mut self, event: IterationEvent<'_, '_>) {
                if matches!(event, IterationEvent::InPlaceFragment(_)) {
                    self.events += 1;
                }
            }
            fn fragment(&mut self, fragment: InPlaceFragment<'_>) {
                self.told.push((fragment.sn(), fragment.payload().to_vec()));
            }

            // A test hand: each unit is a take of its own.
            fn runs_on(&mut self) -> bool {
                false
            }

            fn takes_units(&mut self, _begun: bool) {}
        }

        let (actions, _driver) =
            crate::test_fixtures::recording_actions_with_params(fixture_session_init_params());
        actions.fact_remote_peer_zid(|slot| *slot = Some([0x0A; 4].into()));
        let mut engine = super::new_session_engine(&actions);
        engine.initialize().unwrap_or_else(|never| match never {});
        wz_runtime_tokio_test_support::drive_to_established(&mut engine);
        let mut reasm: ReassemblyDispatcher<4, 4096> =
            ReassemblyDispatcher::new(ReassemblyConfig::new(2, 5_000));
        let mut reader = DatagramReader::new();
        // Reliable Fragments with more to come (`0x06 | R | M`) at one-byte SNs 10 and 11.
        let mut door = Door::default();
        dispatch_datagram_reassembling(
            &[0x66, 10, 0xAB, 0xCD],
            wz_session_core::drive::ReadFor::new(&actions, actions.kernel_peer()),
            &mut engine,
            &mut reader,
            &mut reasm,
            0,
            &mut door,
        );
        assert_eq!(
            door.told,
            [(10, vec![0xAB, 0xCD])],
            "told once, through the door"
        );
        assert_eq!(door.events, 0, "and not as an event");
        assert_eq!(reasm.active_chains(), 1, "CONTROL: the fragment was staged");
        let mut events = 0usize;
        let mut sink = |e: IterationEvent<'_, '_>| {
            if matches!(e, IterationEvent::InPlaceFragment(_)) {
                events += 1;
            }
        };
        dispatch_datagram_reassembling(
            &[0x66, 11, 0xEF],
            wz_session_core::drive::ReadFor::new(&actions, actions.kernel_peer()),
            &mut engine,
            &mut reader,
            &mut reasm,
            0,
            &mut sink,
        );
        assert_eq!(
            events, 1,
            "the door's default tells the fragment as its event"
        );
        assert_eq!(reasm.active_chains(), 1, "CONTROL: the chain goes on");
    }

    /// A Fragment is staged under the chain-boundary rule its session's admitted Open settled,
    /// read off the receive state and not off the facts: a session whose InitAck carried no patch
    /// level settles no markers, and a marker-less chain start is staged even once its facts are
    /// moved to a level with markers after the Open, into a Router built armed. CONTROL: the
    /// facts do say markers. Turned red by a staging that reads the level off the facts again
    /// (`drive::fragment_in_place`), which refuses the start as one missing its marker.
    #[cfg(all(
        feature = "reassembly",
        feature = "session-unicast-open",
        feature = "codec-init-body"
    ))]
    #[test]
    fn a_fragment_is_staged_under_the_rule_its_open_settled() {
        use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;
        use wz_session_core::drive::{dispatch_datagram_reassembling, DatagramReader};
        use wz_session_core::driver_loop::IterationEvent;
        use wz_session_core::reassembly_dispatch::{ReassemblyConfig, ReassemblyDispatcher};
        use wz_session_wire_fixtures::craft_initack_wire;

        let (actions, _driver) =
            crate::test_fixtures::handshaking_actions_with_params(fixture_session_init_params());
        let mut engine = super::new_session_engine(&actions);
        engine.initialize().unwrap_or_else(|never| match never {});
        engine.process_event(E::OutboundStart);
        engine.process_event(E::LinkOpened);
        let mut handshake = wz_session_core::drive::DatagramReader::new();
        for wire in [craft_initack_wire(&[0x11; 8]), craft_openack_wire(5)] {
            let _ = wz_session_core::drive::dispatch_datagram(
                &wire,
                wz_session_core::drive::ReadFor::new(&actions, actions.kernel_peer()),
                &mut engine,
                &mut handshake,
                0,
                &mut |_: wz_session_core::driver_loop::IterationEvent<'_, '_>| {},
            );
        }
        assert_eq!(
            engine.get_current_state(),
            crate::session_fsm_unicast::SessionFsmUnicastState::Established,
            "the Open was admitted"
        );
        assert!(
            !actions.fragmentation_markers_negotiated(),
            "CONTROL: an InitAck with no patch level settles no markers"
        );
        actions
            .fact_negotiated_patch(|slot| *slot = Some(wz_session_core::extpatch::CURRENT_PATCH));
        assert!(
            actions.fragmentation_markers_negotiated(),
            "CONTROL: the facts now say markers"
        );
        let mut reasm: ReassemblyDispatcher<4, 4096> = ReassemblyDispatcher::new(
            ReassemblyConfig::new(2, 5_000).with_fragmentation_markers(true),
        );
        let mut reader = DatagramReader::new();
        let mut sink = |_e: IterationEvent<'_, '_>| {};
        // A reliable Fragment with more to come (`0x06 | R | M`) at the announced SN 5, unmarked.
        dispatch_datagram_reassembling(
            &[0x66, 5, 0xAB],
            wz_session_core::drive::ReadFor::new(&actions, actions.kernel_peer()),
            &mut engine,
            &mut reader,
            &mut reasm,
            0,
            &mut sink,
        );
        assert!(
            !reasm.fragmentation_markers(),
            "the receive state's rule is the one written into the Router"
        );
        assert_eq!(
            reasm.active_chains(),
            1,
            "an unmarked start is staged under a rule of no markers"
        );
    }
}

/// R311jp — TX batching end-to-end: a `batch_start` window coalesces N
/// network messages into ONE outbound `T_MID_FRAME` (header + `VLE(sn)` + N
/// message bodies), bounded by the `batch_size` byte budget, drained by
/// `batch_flush` / `batch_stop` / overflow / express / pre-CLOSE. The TX
/// counterpart of the RX multi-message loop `parse_frame_payload` already
/// runs on every inbound frame — each test round-trips the emitted frame
/// through that same RX SSOT. zenoh-pico `Z_FEATURE_BATCHING` parity
/// (`zp_batch_start/flush/stop` + `src/transport/common/tx.c`).
#[cfg(all(
    test,
    feature = "transport-batching",
    feature = "codec-push",
    feature = "codec-frame"
))]
mod batch_tx_tests {
    use super::{parse_inbound, InboundFrame, SessionInitParams};
    use wz_codecs::wire_const;
    use wz_runtime_tokio_test_support::fixture_session_init_params;
    use wz_session_core::network_message::{parse_frame_payload, NetworkMessage};

    /// Decode an emitted FRAME into its network-message list through the
    /// real RX path (`parse_inbound` + `parse_frame_payload`), returning
    /// `(sn, messages)`.
    fn decode_frame(frame: &[u8]) -> (u64, Vec<NetworkMessage>) {
        let InboundFrame::Frame { sn, payload, .. } =
            parse_inbound(frame).expect("parse emitted frame")
        else {
            panic!("emitted bytes are not a T_MID_FRAME");
        };
        let messages = parse_frame_payload(&payload).expect("parse frame payload");
        (sn, messages)
    }

    /// R311y222 — a batch frame is ONE (priority, reliability) conduit: a
    /// RELIABILITY change inside an open window flushes the open frame and
    /// reopens on the other reliability conduit, instead of absorbing a
    /// best-effort message into a reliable frame (or vice versa). This mod is
    /// gated on `transport-batching` but NOT `transport-qos`, so the assertion
    /// runs on a NON-QoS build too — the crux: the reliability conduit split is
    /// real without QoS (two Frame-SN rings), so the fix must be ungated. A
    /// deliberate wz divergence from zenoh-pico's blind mixed-reliability append,
    /// matching zenoh's per-frame reliability boundary.
    #[test]
    fn batch_reliability_change_flushes_open_frame() {
        let (actions, driver) = crate::test_fixtures::recording_actions();
        actions.batch_start().expect("batch_start");

        // Open a RELIABLE frame in the window.
        actions
            .send_push_literal("home/batch", b"R", /*reliable=*/ true)
            .expect("reliable push opens the frame");
        assert_eq!(
            driver.frame_count(),
            0,
            "the reliable frame sits open in the batch window"
        );

        // A BEST-EFFORT message is a DIFFERENT (reliability) conduit — it must
        // flush the open reliable frame before opening its own, never ride it.
        actions
            .send_push_literal("home/batch", b"B", /*reliable=*/ false)
            .expect("best-effort push forces the reliability-change flush");
        assert_eq!(
            driver.frame_count(),
            1,
            "the reliability change flushed the open reliable frame (pre-y222 the \
             best-effort message was wrongly absorbed into the reliable frame)"
        );

        actions
            .batch_flush()
            .expect("batch_flush drains the open best-effort frame");
        assert_eq!(
            driver.frame_count(),
            2,
            "flush drains the open best-effort frame"
        );

        // Frame 0 is reliable (R flag set) + carries ONLY the reliable message;
        // frame 1 is best-effort (R clear) + carries ONLY the best-effort one.
        let f0 = driver.frame_bytes(0);
        let f1 = driver.frame_bytes(1);
        assert_ne!(
            f0[0] & wire_const::FLAG_T_FRAME_R,
            0,
            "frame 0 is the reliable frame (R set)"
        );
        assert_eq!(
            f1[0] & wire_const::FLAG_T_FRAME_R,
            0,
            "frame 1 is the best-effort frame (R clear)"
        );
        let (sn0, m0) = decode_frame(&f0);
        let (sn1, m1) = decode_frame(&f1);
        assert_eq!(
            m0.len(),
            1,
            "the best-effort message did NOT ride the reliable frame"
        );
        assert_eq!(
            m1.len(),
            1,
            "the best-effort frame carries only its own message"
        );
        // Each conduit's OWN SN ring seeds at the initial SN independently: if the
        // best-effort message had shared the reliable ring it would read sn=1.
        assert_eq!(sn0, 0, "reliable ring's first frame SN");
        assert_eq!(
            sn1, 0,
            "best-effort ring's first frame SN (independent ring)"
        );
    }

    /// Three batched PUTs coalesce into one frame whose body is the
    /// byte-exact concatenation of the three per-message frame bodies the
    /// unbatched path emits — and the RX loop yields all three messages.
    #[test]
    fn batched_pushes_coalesce_into_one_frame_with_concatenated_bodies() {
        let (actions, driver) = crate::test_fixtures::recording_actions();
        actions.batch_start().expect("batch_start");
        for i in 0..3u8 {
            actions
                .send_push_literal("home/batch", &[i, i, i], /*reliable=*/ true)
                .expect("batched push");
        }
        assert_eq!(
            driver.frame_count(),
            0,
            "an open batch window must defer every wire emit"
        );
        actions.batch_flush().expect("batch_flush");
        assert_eq!(
            driver.frame_count(),
            1,
            "flush drains the window as exactly one frame"
        );

        let frame = driver.frame_bytes(0);
        let (sn, messages) = decode_frame(&frame);
        assert_eq!(sn, 0, "the frame keeps the OPENING message's SN");
        assert_eq!(messages.len(), 3, "RX loop must yield all batched messages");
        assert!(messages
            .iter()
            .all(|m| matches!(m, NetworkMessage::Push(_))));

        // Byte-exactness: the batched frame == the first unbatched frame +
        // the 2nd/3rd unbatched frames' bodies (header + VLE(sn) stripped;
        // fixture SNs 0..=2 are all 1-byte VLE).
        let (ref_actions, ref_driver) = crate::test_fixtures::recording_actions();
        for i in 0..3u8 {
            ref_actions
                .send_push_literal("home/batch", &[i, i, i], true)
                .expect("reference push");
        }
        assert_eq!(ref_driver.frame_count(), 3);
        let mut expected = ref_driver.frame_bytes(0);
        expected.extend_from_slice(&ref_driver.frame_bytes(1)[2..]);
        expected.extend_from_slice(&ref_driver.frame_bytes(2)[2..]);
        assert_eq!(
            frame, expected,
            "batched frame must be the unbatched frame + appended message bodies, byte-for-byte"
        );

        // R311jq pin — the 3-message batch consumed exactly ONE frame SN:
        // the next frame after the window is sn=1, gap-free (frame-scoped
        // SN; see batch_stop_drains_and_deactivates for the half-window
        // rationale).
        actions.batch_stop().expect("batch_stop");
        actions
            .send_push_literal("home/batch", b"after", true)
            .expect("post-window push");
        let (next_sn, _) = decode_frame(&driver.frame_bytes(1));
        assert_eq!(
            next_sn, 1,
            "a 3-message batch must consume exactly one frame SN"
        );
    }

    /// Overflow parity (`_z_transport_tx_batch_overflow`): when the next
    /// message would push the open frame past `batch_size`, the open frame
    /// flushes and the message re-opens a fresh frame — each emitted frame
    /// is byte-identical to its unbatched twin.
    #[test]
    fn batch_overflow_flushes_open_frame_and_reopens() {
        // Measure the single-PUT frame length first; budget exactly one.
        let (probe_actions, probe_driver) = crate::test_fixtures::recording_actions();
        probe_actions
            .send_push_literal("home/batch", &[0xAA; 8], true)
            .expect("probe push");
        let single_len = probe_driver.frame_bytes(0).len() as u16;

        let params = SessionInitParams {
            batch_size: single_len,
            ..fixture_session_init_params()
        };
        let (actions, driver) = crate::test_fixtures::recording_actions_with_params(params);
        actions.batch_start().expect("batch_start");
        actions
            .send_push_literal("home/batch", &[0xAA; 8], true)
            .expect("first push opens the frame");
        assert_eq!(driver.frame_count(), 0, "first message fits the budget");
        actions
            .send_push_literal("home/batch", &[0xAA; 8], true)
            .expect("second push overflows");
        assert_eq!(
            driver.frame_count(),
            1,
            "overflow must flush the open frame before re-opening"
        );
        actions.batch_stop().expect("batch_stop");
        assert_eq!(driver.frame_count(), 2, "stop drains the re-opened frame");

        for i in 0..2 {
            let (sn, messages) = decode_frame(&driver.frame_bytes(i));
            assert_eq!(messages.len(), 1, "each frame carries one message");
            assert_eq!(
                sn, i as u64,
                "frame SNs stay monotonic across the overflow re-open"
            );
        }
    }

    /// `batch_stop` drains AND deactivates: a send after stop flushes per
    /// message again (the pre-A3 behavior).
    #[test]
    fn batch_stop_drains_and_deactivates() {
        let (actions, driver) = crate::test_fixtures::recording_actions();
        actions.batch_start().expect("batch_start");
        actions
            .send_push_literal("home/batch", b"a", true)
            .expect("batched push");
        actions.batch_stop().expect("batch_stop");
        assert_eq!(driver.frame_count(), 1, "stop drains the open frame");
        actions
            .send_push_literal("home/batch", b"b", true)
            .expect("direct push");
        assert_eq!(
            driver.frame_count(),
            2,
            "after stop, sends flush per message again"
        );
        // R311jq pin — SNs are FRAME-scoped: batching never burns an SN on
        // an appended message, so consecutive frames carry consecutive SNs
        // whatever the batch length. (The R311jp message-scoped mint left
        // gaps that could exceed the peer's `_z_sn_precedes` HALF-WINDOW —
        // zenoh-pico `src/transport/utils.c:80` — at small `seq_num_res`;
        // an equality assert here fires loud if per-message minting ever
        // creeps back.)
        let (sn0, _) = decode_frame(&driver.frame_bytes(0));
        let (sn1, _) = decode_frame(&driver.frame_bytes(1));
        assert_eq!(
            sn1,
            sn0 + 1,
            "frame SNs must be consecutive — appended messages mint no SN"
        );
    }

    /// The open frame's message count is readable per conduit: two pushes
    /// staged on the data conduit read 2 there, and the drain that sends the
    /// frame brings it back to 0. CONTROL: return a constant from
    /// `batch_staged_messages` and one of the three readings is wrong.
    #[test]
    fn the_open_frames_message_count_is_read_per_conduit() {
        use wz_session_core::qos::Priority;

        let (actions, driver) = crate::test_fixtures::recording_actions();
        actions.batch_start().expect("batch_start");
        assert_eq!(actions.batch_staged_messages(Priority::DEFAULT), 0);
        actions
            .send_push_literal("home/batch", b"a", true)
            .expect("batched push");
        actions
            .send_push_literal("home/batch", b"b", true)
            .expect("batched push");
        assert_eq!(driver.frame_count(), 0, "both wait in the open frame");
        assert_eq!(actions.batch_staged_messages(Priority::DEFAULT), 2);
        actions.batch_stop().expect("batch_stop");
        assert_eq!(driver.frame_count(), 1);
        assert_eq!(
            actions.batch_staged_messages(Priority::DEFAULT),
            0,
            "the frame left, so nothing waits in it"
        );
    }

    /// Express parity (`_z_transport_tx_get_express_status` arm): an
    /// express-flagged publish is absorbed into the open frame and the
    /// whole frame flushes immediately.
    #[test]
    fn express_publish_flushes_the_open_batch_immediately() {
        use wz_session_core::metadata::PushMetadata;
        use wz_session_core::sample::QosLevel;

        let (actions, driver) = crate::test_fixtures::recording_actions();
        actions.batch_start().expect("batch_start");
        actions
            .send_push_literal("home/batch", b"plain", true)
            .expect("batched push");
        assert_eq!(driver.frame_count(), 0);

        let express_meta = PushMetadata {
            // `_Z_N_QOS_IS_EXPRESS_FLAG = 1 << 4` (zenoh-pico network.h:82).
            qos: Some(QosLevel::from_raw(1 << 4)),
            ..PushMetadata::default()
        };
        actions
            .send_push_with_meta_literal("home/batch", b"urgent", true, &express_meta)
            .expect("express push");
        assert_eq!(
            driver.frame_count(),
            1,
            "an express message drains the open frame immediately"
        );
        let (_, messages) = decode_frame(&driver.frame_bytes(0));
        assert_eq!(
            messages.len(),
            2,
            "the express message rides the same frame as the batched one"
        );
    }

    /// CLOSE pre-drain parity (`_z_transport_tx_send_t_msg_inner` flushes
    /// an active batch before any transport message): the batched data
    /// frame leaves BEFORE the CLOSE bytes.
    #[cfg(feature = "codec-close")]
    #[test]
    fn close_drains_the_open_batch_before_the_close_bytes() {
        use wz_session_core::close_reason::CloseReason;

        let (actions, driver) = crate::test_fixtures::recording_actions();
        actions.batch_start().expect("batch_start");
        actions
            .send_push_literal("home/batch", b"pending", true)
            .expect("batched push");
        actions.send_close_with_reason(CloseReason::Generic);
        assert_eq!(driver.frame_count(), 2, "open frame + CLOSE");
        assert_eq!(
            driver.frame_bytes(0)[0] & 0x1F,
            wire_const::T_MID_FRAME,
            "the batched data frame must leave first"
        );
        assert_eq!(
            driver.frame_bytes(1)[0] & 0x1F,
            wire_const::T_MID_CLOSE,
            "the CLOSE follows the drained batch"
        );
    }

    /// Oversize-while-batching parity (`tx.c` oversize fallback): the open
    /// frame drains first, then the oversize message takes the fragment
    /// path — wire order preserved.
    #[cfg(feature = "transport-fragmentation")]
    #[test]
    fn oversize_publish_drains_open_frame_then_fragments() {
        let params = SessionInitParams {
            batch_size: 64,
            ..fixture_session_init_params()
        };
        let (actions, driver) = crate::test_fixtures::recording_actions_with_params(params);
        actions.batch_start().expect("batch_start");
        actions
            .send_push_literal("home/batch", b"small", true)
            .expect("batched push");
        let oversize: Vec<u8> = (0..200u32).map(|i| i as u8).collect();
        actions
            .send_push_literal("home/batch", &oversize, true)
            .expect("oversize push");
        let n = driver.frame_count();
        assert!(n > 2, "open frame + a multi-chunk fragment chain, got {n}");
        assert_eq!(
            driver.frame_bytes(0)[0] & 0x1F,
            wire_const::T_MID_FRAME,
            "the drained batch frame must leave before the fragment chain"
        );
        for i in 1..n {
            assert_eq!(
                driver.frame_bytes(i)[0] & 0x1F,
                wire_const::T_MID_FRAGMENT,
                "every subsequent emit is a fragment chunk"
            );
        }
    }

    /// Decode an emitted FRAME into its `(priority, message count, payload
    /// bytes)` — the three things the R311y835 scheduling assertions read. The
    /// payload comes back so a test can prove WHICH message rode WHICH band
    /// rather than only how many did.
    #[cfg(feature = "transport-qos")]
    fn frame_band(frame: &[u8]) -> (wz_session_core::qos::Priority, usize, Vec<u8>) {
        let InboundFrame::Frame {
            payload, priority, ..
        } = parse_inbound(frame).expect("parse emitted frame")
        else {
            panic!("emitted bytes are not a T_MID_FRAME");
        };
        let count = parse_frame_payload(&payload)
            .expect("parse frame payload")
            .len();
        (priority, count, payload.to_vec())
    }

    /// R311y835 — the batch window drains ASCENDING BY PRIORITY, so a RealTime
    /// message staged SECOND leaves the link BEFORE a Background message staged
    /// FIRST. This is zenoh's strict-priority pull over its per-priority
    /// `stage_in` (`io/zenoh-transport/src/common/pipeline.rs`), and wz had none
    /// of it: measured on the unperturbed tree, this exact body put
    /// `["Background", "RealTime"]` on the wire — arrival order, with the ext_qos
    /// band carried faithfully and then ignored by the schedule.
    ///
    /// The CONTROL rides in the same test: each frame must still carry its OWN
    /// single message, so an implementation that reaches the asserted order by
    /// dropping or merging the Background message cannot pass.
    #[cfg(feature = "transport-qos")]
    #[test]
    fn batch_drains_conduits_in_ascending_priority_order() {
        use wz_session_core::qos::Priority;
        let (actions, driver) = crate::test_fixtures::recording_actions();
        assert!(actions.set_qos_offer(true), "qos offer applies");
        actions.batch_start().expect("batch_start");

        actions
            .send_push_literal_qos("home/bg", b"BGBGBGBG", true, Priority::Background)
            .expect("background push");
        actions
            .send_push_literal_qos("home/rt", b"RTRTRTRT", true, Priority::RealTime)
            .expect("realtime push");
        assert_eq!(
            driver.frame_count(),
            0,
            "the two conduits stage INDEPENDENTLY — pre-y835 the RealTime message \
             flushed the open Background frame on its way in"
        );

        actions.batch_flush().expect("batch_flush");
        assert_eq!(driver.frame_count(), 2, "one frame per staged conduit");

        let (p0, n0, body0) = frame_band(&driver.frame_bytes(0));
        let (p1, n1, body1) = frame_band(&driver.frame_bytes(1));
        assert_eq!(
            (p0, p1),
            (Priority::RealTime, Priority::Background),
            "the drain is ascending by priority, NOT arrival order"
        );
        assert_eq!((n0, n1), (1, 1), "each conduit carries its own message");
        assert!(
            body0.windows(8).any(|w| w == b"RTRTRTRT")
                && !body0.windows(8).any(|w| w == b"BGBGBGBG"),
            "the first frame carries the RealTime payload and only that"
        );
        assert!(
            body1.windows(8).any(|w| w == b"BGBGBGBG")
                && !body1.windows(8).any(|w| w == b"RTRTRTRT"),
            "the Background message was DEFERRED, not dropped"
        );
    }

    /// R311y835 — the other half of the per-priority stage: an interleaved
    /// higher-priority message no longer SPLITS a lower conduit's open frame.
    /// Two Data pushes with a RealTime push between them coalesce into ONE Data
    /// frame (pre-y835: three frames, because every priority change flushed and
    /// reopened). Distinct from the ordering assertion above — this is the
    /// batching efficiency zenoh gets from independent `stage_in`s, and it is
    /// what makes a mixed-priority session cost fewer frames, not more.
    #[cfg(feature = "transport-qos")]
    #[test]
    fn batch_keeps_a_conduit_open_across_a_higher_priority_interleave() {
        use wz_session_core::qos::Priority;
        let (actions, driver) = crate::test_fixtures::recording_actions();
        assert!(actions.set_qos_offer(true), "qos offer applies");
        actions.batch_start().expect("batch_start");

        actions
            .send_push_literal_qos("home/d", b"D1", true, Priority::Data)
            .expect("first data push");
        actions
            .send_push_literal_qos("home/rt", b"R1", true, Priority::RealTime)
            .expect("interleaved realtime push");
        actions
            .send_push_literal_qos("home/d", b"D2", true, Priority::Data)
            .expect("second data push");
        assert_eq!(
            driver.frame_count(),
            0,
            "no conduit change may flush another conduit's open frame"
        );

        actions.batch_flush().expect("batch_flush");
        assert_eq!(
            driver.frame_count(),
            2,
            "two conduits staged, so two frames — pre-y835 the interleave made three"
        );
        let (p0, n0, _) = frame_band(&driver.frame_bytes(0));
        let (p1, n1, _) = frame_band(&driver.frame_bytes(1));
        assert_eq!((p0, n0), (Priority::RealTime, 1), "RealTime drains first");
        assert_eq!(
            (p1, n1),
            (Priority::Data, 2),
            "BOTH Data messages rode ONE frame across the interleave"
        );
    }

    /// R311y835 — the no-regression control for every session that did NOT
    /// negotiate QoS, which is the shape a `transport-qos` build still spends
    /// most of its life in. `dispatch_network_message` forces `Priority::DEFAULT`
    /// there before the stage lookup, so all eight bands collapse onto one
    /// conduit and the window drains as the single coalesced frame it always
    /// did — the per-priority stages must not split a non-QoS session's wire.
    #[cfg(feature = "transport-qos")]
    #[test]
    fn a_non_qos_session_stages_every_band_on_one_conduit() {
        use wz_session_core::qos::Priority;
        let (actions, driver) = crate::test_fixtures::recording_actions();
        assert!(!actions.is_qos(), "the fixture session negotiated no QoS");
        actions.batch_start().expect("batch_start");
        actions
            .send_push_literal_qos("home/bg", b"BG", true, Priority::Background)
            .expect("background push");
        actions
            .send_push_literal_qos("home/rt", b"RT", true, Priority::RealTime)
            .expect("realtime push");
        actions.batch_flush().expect("batch_flush");

        assert_eq!(
            driver.frame_count(),
            1,
            "a non-QoS session has ONE conduit; both bands share its frame"
        );
        let (priority, count, _) = frame_band(&driver.frame_bytes(0));
        assert_eq!(
            priority,
            Priority::DEFAULT,
            "a non-QoS frame carries no ext_qos, so it reads back as DEFAULT"
        );
        assert_eq!(count, 2, "both messages coalesced into the one frame");
    }

    /// An express message drains its own conduit and the more urgent ones, in
    /// ascending band, and leaves the less urgent conduits batching: zenoh
    /// moves out only the express message's own batch
    /// (`io/zenoh-transport/src/common/pipeline.rs` @
    /// `if !self.batching || $msg.is_express()`), and wz's ascending walk
    /// keeps the express Data message behind the RealTime one staged before it.
    /// A drain of every conduit sends the Background frame too (three frames);
    /// a drain of the express conduit alone lets Data overtake RealTime.
    #[cfg(feature = "transport-qos")]
    #[test]
    fn an_express_message_drains_through_its_own_band_and_no_further() {
        use wz_session_core::qos::Priority;
        let (actions, driver) = crate::test_fixtures::recording_actions();
        assert!(actions.set_qos_offer(true), "qos offer applies");
        actions.batch_start().expect("batch_start");

        actions
            .send_push_literal_qos("home/bg", b"BGBGBGBG", true, Priority::Background)
            .expect("background push");
        actions
            .send_push_literal_qos("home/rt", b"RTRTRTRT", true, Priority::RealTime)
            .expect("realtime push");
        assert_eq!(driver.frame_count(), 0, "both conduits are still open");

        actions
            .send_plain_put_qos(
                wz_session_core::named_key::NamedKey::literal("home/ex").expect("a key"),
                b"EXEXEXEX",
                None,
                wz_session_core::session_actions::SendAs {
                    reliable: true,
                    express: true,
                    priority: Priority::Data,
                },
            )
            .expect("a session with no namespace sends the plain put")
            .expect("express push");
        assert_eq!(
            driver.frame_count(),
            2,
            "the express message took its own conduit and the more urgent one"
        );
        let (p0, n0, body0) = frame_band(&driver.frame_bytes(0));
        let (p1, n1, body1) = frame_band(&driver.frame_bytes(1));
        assert_eq!(
            (p0, p1),
            (Priority::RealTime, Priority::Data),
            "the more urgent conduit leaves first"
        );
        assert_eq!((n0, n1), (1, 1));
        assert!(body0.windows(8).any(|w| w == b"RTRTRTRT"));
        assert!(body1.windows(8).any(|w| w == b"EXEXEXEX"));
        assert_eq!(
            actions.batch_staged_messages(Priority::Background),
            1,
            "the less urgent conduit keeps batching across the express message"
        );

        actions.batch_flush().expect("batch_flush");
        assert_eq!(driver.frame_count(), 3);
        let (p2, n2, body2) = frame_band(&driver.frame_bytes(2));
        assert_eq!((p2, n2), (Priority::Background, 1));
        assert!(body2.windows(8).any(|w| w == b"BGBGBGBG"));
    }

    /// A link whose writer pulls what the session stages: it keeps the flush the session
    /// installs, and runs it when the test says the writer fell idle.
    struct IdleFlushLink {
        frames: std::sync::Mutex<Vec<Vec<u8>>>,
        flush: std::sync::Mutex<
            Option<std::sync::Arc<dyn Fn() -> wz_session_core::link::IdleFlush + Send + Sync>>,
        >,
    }

    impl super::BoxedLinkDriver for IdleFlushLink {
        fn send_blocking(
            &self,
            bytes: &[u8],
            _reliability: crate::Reliability,
        ) -> super::LinkSendOutcome {
            self.frames.lock().expect("frames").push(bytes.to_vec());
            super::LinkSendOutcome::Sent
        }
        fn open_blocking(&self) {}
        fn close(&self, _: wz_session_core::link::CloseWait) {}
        fn set_idle_flush(
            &self,
            hook: std::sync::Arc<dyn Fn() -> wz_session_core::link::IdleFlush + Send + Sync>,
        ) -> bool {
            *self.flush.lock().expect("flush") = Some(hook);
            true
        }
    }

    /// Three puts over a link whose writer pulls, sent by a session built from `params`: the
    /// frames the link was handed, decoded, and whether the session installed a flush.
    fn three_puts_over_a_pulling_link(params: SessionInitParams) -> (Vec<usize>, bool) {
        use crate::runtime_impl::TokioTime;
        let link = std::sync::Arc::new(IdleFlushLink {
            frames: std::sync::Mutex::new(Vec::new()),
            flush: std::sync::Mutex::new(None),
        });
        let actions = super::new_session_actions(link.clone(), params, TokioTime::new())
            .expect("the heap has room");
        actions.enter_established();
        for i in 0..3u8 {
            actions
                .send_push_literal("home/batching", &[i], /*reliable=*/ true)
                .expect("push");
        }
        let flush = link.flush.lock().expect("flush").clone();
        if let Some(flush) = &flush {
            // The writer fell idle: what the session staged is owed a write now.
            let _ = flush();
        }
        let frames = link.frames.lock().expect("frames").clone();
        let per_frame = frames
            .iter()
            .map(|frame| decode_frame(frame).1.len())
            .collect();
        (per_frame, flush.is_some())
    }

    /// `transport/link/tx/queue/batching/enabled`, read off the frames the link is handed. With
    /// batching on (upstream's default), a burst staged before the writer falls idle leaves as
    /// one frame of three messages; with it off the session installs no flush and each message
    /// is a frame of its own, as upstream's pipeline moves each batch out at once when its
    /// batching is off.
    #[test]
    fn a_session_without_batching_sends_each_message_as_a_frame_of_its_own() {
        let on = fixture_session_init_params();
        assert!(
            on.tx_queue.batching,
            "batching is on unless the file says otherwise"
        );
        let (frames, flush_installed) = three_puts_over_a_pulling_link(on);
        assert!(
            flush_installed,
            "a batching session asks the writer to pull"
        );
        assert_eq!(frames, [3], "the burst left as one frame of three messages");

        let mut off = fixture_session_init_params();
        off.tx_queue.batching = false;
        let (frames, flush_installed) = three_puts_over_a_pulling_link(off);
        assert!(
            !flush_installed,
            "a session without batching stages nothing to pull"
        );
        assert_eq!(frames, [1, 1, 1], "each message left as a frame of its own");
    }

    /// A session batches as one over a plain link does on every link a reconnect places: each
    /// link placed is offered the session's flush (`super::offer_idle_flush`), so a burst staged
    /// on a link that pulls leaves as one frame, and over a link that refuses the flush the
    /// session's window is shut and each message leaves as a frame of its own on the sender's
    /// thread. Turned red by a placement that offers the next link no flush (the burst on the
    /// second link is never pulled), or by one that leaves the window open over a link that
    /// refused it (that link is handed nothing).
    #[test]
    fn a_session_batches_on_every_link_a_reconnect_places() {
        use crate::runtime_impl::TokioTime;

        fn pulling_link() -> std::sync::Arc<IdleFlushLink> {
            std::sync::Arc::new(IdleFlushLink {
                frames: std::sync::Mutex::new(Vec::new()),
                flush: std::sync::Mutex::new(None),
            })
        }

        /// The writer of `link` falls idle: the messages of each frame it was handed since.
        fn idle(link: &IdleFlushLink) -> Vec<usize> {
            let flush = link
                .flush
                .lock()
                .expect("flush")
                .clone()
                .expect("the placement offered the session's flush");
            let _ = flush();
            link.frames
                .lock()
                .expect("frames")
                .iter()
                .map(|frame| decode_frame(frame).1.len())
                .collect()
        }

        let first = pulling_link();
        let actions = super::new_session_actions(
            first.clone(),
            fixture_session_init_params(),
            TokioTime::new(),
        )
        .expect("the heap has room");
        actions.enter_established();
        let puts = || {
            for i in 0..3u8 {
                actions
                    .send_push_literal("home/batching", &[i], /*reliable=*/ true)
                    .expect("push");
            }
        };

        puts();
        assert!(
            first.frames.lock().expect("frames").is_empty(),
            "the session batches: the burst waits for the writer"
        );
        assert_eq!(
            idle(&first),
            [3],
            "the burst left as one frame of three messages"
        );

        let second = pulling_link();
        assert!(
            super::place_next_link(&actions, second.clone()).is_ok(),
            "no send holds the first link"
        );
        actions.enter_established();
        puts();
        assert_eq!(
            idle(&second),
            [3],
            "the link placed pulls the burst as one frame"
        );

        let refusing = crate::test_fixtures::recording_driver();
        assert!(
            super::place_next_link(&actions, refusing.clone()).is_ok(),
            "no send holds the second link"
        );
        actions.enter_established();
        puts();
        let per_frame: Vec<usize> = (0..refusing.frame_count())
            .map(|i| decode_frame(&refusing.frame_bytes(i)).1.len())
            .collect();
        assert_eq!(
            per_frame,
            [1, 1, 1],
            "over a link that refused the flush each message left on its own"
        );
        assert!(
            refusing.staged_requests().is_empty(),
            "a link that refused the flush is not asked to pull"
        );
        assert_eq!(
            first.frames.lock().expect("frames").len(),
            1,
            "a link placed before is handed nothing more"
        );
    }

    /// On a link that pulls what the session stages, the caller's window asks the link for
    /// nothing while it is open, and its stop asks the link to pull before the session hands a
    /// frame over itself: the link can then write the window from the stopping thread, where a
    /// frame handed over is queued for its writer. A put inside the window asking for a pull
    /// is a flush of nothing, which on a real link stamps the link as just flushed and makes
    /// the stop's frame wait for the writer.
    #[test]
    fn a_callers_window_asks_a_pulling_link_for_its_flush_at_the_stop_alone() {
        let (actions, driver) = crate::test_fixtures::recording_actions();
        actions.set_auto_batching(true);
        actions.batch_start().expect("batch_start");
        for payload in [b"one".as_slice(), b"two"] {
            actions
                .send_push_literal("home/batch", payload, true)
                .expect("push");
        }
        assert_eq!(
            driver.staged_requests(),
            Vec::<usize>::new(),
            "a put inside the caller's window asks the link for no pull"
        );
        assert_eq!(driver.frame_count(), 0, "the window holds both puts");
        actions.batch_stop().expect("batch_stop");
        assert_eq!(
            driver.staged_requests(),
            [0],
            "the stop asked the link to pull once, before any frame was handed over"
        );
        assert_eq!(
            driver.frame_count(),
            1,
            "what the link did not pull, the stop's own drain handed over as one frame"
        );
        let (_, messages) = decode_frame(&driver.frame_bytes(0));
        assert_eq!(messages.len(), 2, "the frame carries both puts");
    }

    /// CONTROL for the test above: with only the link's window open, every put still asks the
    /// link to pull, because the link's flush is what sends it.
    #[test]
    fn without_a_callers_window_each_put_asks_a_pulling_link_to_pull() {
        let (actions, driver) = crate::test_fixtures::recording_actions();
        actions.set_auto_batching(true);
        for payload in [b"one".as_slice(), b"two"] {
            actions
                .send_push_literal("home/batch", payload, true)
                .expect("push");
        }
        assert_eq!(
            driver.staged_requests(),
            [0, 0],
            "each put asked the link to pull"
        );
        assert_eq!(driver.frame_count(), 0, "the link's window holds both puts");
    }

    /// A link that does not pull is asked for nothing by the caller's stop: the stop's drain is
    /// how its window leaves, as it always was.
    #[test]
    fn a_callers_stop_asks_a_link_that_does_not_pull_for_nothing() {
        let (actions, driver) = crate::test_fixtures::recording_actions();
        actions.batch_start().expect("batch_start");
        actions
            .send_push_literal("home/batch", b"one", true)
            .expect("push");
        actions.batch_stop().expect("batch_stop");
        assert_eq!(
            driver.staged_requests(),
            Vec::<usize>::new(),
            "no pull was asked of a link that does not pull"
        );
        assert_eq!(driver.frame_count(), 1, "the stop's drain sent the window");
    }
}

/// R2919 — every frame reaches the link seam carrying the priority its
/// writer queues it by (`BoxedLinkDriver::send_prioritized`), where the seam
/// used to receive bytes and a reliability only, so a frame's band could
/// decide its header byte and never when it left.
#[cfg(all(
    test,
    feature = "transport-qos",
    feature = "codec-push",
    feature = "codec-frame"
))]
mod link_priority_tests {
    use wz_session_core::qos::Priority;

    /// A data frame on a QoS session goes to the link at its OWN band.
    #[test]
    fn a_data_frame_reaches_the_link_at_its_band() {
        let (actions, driver) = crate::test_fixtures::recording_actions();
        assert!(actions.set_qos_offer(true), "qos offer applies");
        actions
            .send_push_literal_qos("home/rt", b"RT", true, Priority::RealTime)
            .expect("realtime push");
        actions
            .send_push_literal_qos("home/bg", b"BG", true, Priority::Background)
            .expect("background push");
        assert_eq!(driver.frame_count(), 2);
        assert_eq!(driver.frame_priority(0), Priority::RealTime);
        assert_eq!(driver.frame_priority(1), Priority::Background);
    }

    /// A session that negotiated no QoS sends its data at `Priority::DEFAULT`
    /// whatever band the caller named — one lane, FIFO, as zenoh's
    /// single-queue pipeline is for such a transport.
    #[test]
    fn a_non_qos_session_hands_every_data_frame_over_at_default() {
        let (actions, driver) = crate::test_fixtures::recording_actions();
        assert!(!actions.is_qos(), "the fixture session negotiated no QoS");
        actions
            .send_push_literal_qos("home/rt", b"RT", true, Priority::RealTime)
            .expect("realtime push");
        assert_eq!(driver.frame_priority(0), Priority::DEFAULT);
    }

    /// R3052 -- THE HANDSHAKE RIDES THE CONTROL LANE. The link's writer drains its
    /// lanes in strict ascending priority, so a message handed over at a lane that
    /// something else can outrank can be overtaken by it. The acceptor's OpenAck is
    /// the message that matters: once it is queued the session is open on this side,
    /// and the first thing a session sends is a Declare, which is handed over on the
    /// Control lane. An OpenAck at DEFAULT behind a Declare at Control is a Frame
    /// where the dialler is waiting for an OpenAck, and upstream's opener ends the
    /// transport on it (`io/zenoh-transport/src/unicast/establishment/open.rs`
    /// @ `Received an invalid message in response to an OpenSyn on`), which is how a C
    /// subscriber with a declaration to replay lost about one connection in twenty
    /// to a shared-memory publisher. Nothing outranks Control, and one lane is FIFO,
    /// so the handshake message queued first leaves first.
    #[cfg(all(
        feature = "codec-init-body",
        feature = "codec-open-body",
        feature = "session-unicast-accept"
    ))]
    #[test]
    fn every_handshake_message_reaches_the_link_on_the_control_lane() {
        use crate::runtime_impl::{TokioRuntime, TokioTime};
        use crate::session_fsm_unicast::SessionFsmUnicastActions;
        use crate::session_glue::SessionActionsBinding;

        let (actions, driver) = crate::test_fixtures::recording_actions();
        let mut binding = SessionActionsBinding::<TokioRuntime, TokioTime>::new(
            actions,
            crate::session_glue::OsEntropy,
        );
        binding.send_init_syn();
        binding.send_open_syn();
        binding.send_init_ack_with_cookie();
        binding.send_open_ack();
        assert_eq!(driver.frame_count(), 4, "one frame per handshake message");
        for (index, name) in ["InitSyn", "OpenSyn", "InitAck", "OpenAck"]
            .into_iter()
            .enumerate()
        {
            assert_eq!(
                driver.frame_priority(index),
                Priority::Control,
                "{name} left on a lane that a Declare on the Control lane can overtake"
            );
        }
    }

    /// A link write that STALLS on one band, and takes every other band at once.
    struct StallOneBand {
        stall: Priority,
        entered: std::sync::Mutex<std::sync::mpsc::Sender<()>>,
        release: std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
    }

    impl super::BoxedLinkDriver for StallOneBand {
        fn send_blocking(
            &self,
            bytes: &[u8],
            reliability: crate::Reliability,
        ) -> super::LinkSendOutcome {
            self.send_prioritized(bytes, reliability, Priority::DEFAULT)
        }
        fn send_prioritized(
            &self,
            _bytes: &[u8],
            _reliability: crate::Reliability,
            priority: Priority,
        ) -> super::LinkSendOutcome {
            if priority == self.stall {
                let _ = self.entered.lock().expect("entered").send(());
                let _ = self.release.lock().expect("release").recv();
            }
            super::LinkSendOutcome::Sent
        }
        fn open_blocking(&self) {}
        fn close(&self, _: wz_session_core::link::CloseWait) {}
    }

    /// R2920 — a sender held on one priority conduit does not hold a sender on
    /// another. The Background send stalls INSIDE its link write, which it
    /// reaches holding its conduit's TX lock; the RealTime send must still
    /// complete. With one TX lock for the whole session (the pre-R2920 shape)
    /// the RealTime sender waits behind the stalled Background one — and once
    /// a congested lane makes a sender wait for room, that wait would stall
    /// every priority, which is exactly what zenoh's per-priority stage lock
    /// exists to prevent.
    #[test]
    fn a_stalled_conduit_does_not_hold_another_priorities_send() {
        use std::sync::mpsc::channel;
        use std::sync::{Arc, Mutex};
        use std::time::Duration;

        let (entered_tx, entered_rx) = channel();
        let (release_tx, release_rx) = channel::<()>();
        let driver = Arc::new(StallOneBand {
            stall: Priority::Background,
            entered: Mutex::new(entered_tx),
            release: Mutex::new(release_rx),
        });
        let actions = super::new_session_actions(
            driver,
            wz_runtime_tokio_test_support::fixture_session_init_params(),
            crate::runtime_impl::TokioTime::new(),
        )
        .expect("the heap has room");
        assert!(actions.set_qos_offer(true), "qos offer applies");
        actions.enter_established();

        let bg_actions = actions.clone();
        let background = std::thread::spawn(move || {
            bg_actions.send_push_literal_qos("home/bg", b"BG", true, Priority::Background)
        });
        entered_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("the Background send reached its link write");

        let (done_tx, done_rx) = channel();
        let rt_actions = actions.clone();
        let realtime = std::thread::spawn(move || {
            let sent = rt_actions.send_push_literal_qos("home/rt", b"RT", true, Priority::RealTime);
            let _ = done_tx.send(());
            sent
        });
        let realtime_finished = done_rx.recv_timeout(Duration::from_secs(2)).is_ok();

        release_tx
            .send(())
            .expect("release the stalled Background send");
        background
            .join()
            .expect("background thread")
            .expect("background push");
        realtime
            .join()
            .expect("realtime thread")
            .expect("realtime push");
        assert!(
            realtime_finished,
            "the RealTime send waited for the stalled Background conduit: one TX \
             lock is serializing every priority"
        );
    }

    /// A keepalive goes at `Priority::Control`, ahead of queued data, as
    /// zenoh's tx task writes it; a close at `Priority::Background`, behind
    /// it, so data sent before a close leaves before the close does.
    #[cfg(all(feature = "transport-keepalive", feature = "codec-close"))]
    #[test]
    fn a_keepalive_goes_at_control_and_a_close_at_background() {
        use wz_session_core::close_reason::CloseReason;
        let (actions, driver) = crate::test_fixtures::recording_actions();
        let _ = actions.send_keep_alive();
        actions.send_close_with_reason(CloseReason::Generic);
        assert_eq!(driver.frame_count(), 2);
        assert_eq!(driver.frame_priority(0), Priority::Control);
        assert_eq!(driver.frame_priority(1), Priority::Background);
    }
}

/// R2923 — the session's CONGESTION decision (zenoh's `push_network_message`
/// and `handle_push_result`): before a data frame's sequence number is minted
/// the link is asked for room, a droppable message it has none for is dropped
/// with no sequence number spent, and a blocking one asks the drive loop to
/// close the session as unresponsive.
#[cfg(all(
    test,
    feature = "codec-push",
    feature = "codec-frame",
    feature = "declare-keyexpr"
))]
mod link_congestion_tests {
    use std::sync::{Arc, Mutex};

    use wz_session_core::link::{LinkRoom, RoomAnswer, RoomWait};
    use wz_session_core::qos::Priority;

    /// A link whose room is whatever the test says, recording what the session
    /// asked it and the frames it was handed.
    ///
    /// R2926 — `script` answers the next asks in order, each with the time it
    /// claims to have waited; once it runs dry, `room` answers at once.
    struct CongestibleLink {
        room: Mutex<LinkRoom>,
        script: Mutex<std::collections::VecDeque<RoomAnswer>>,
        asked: Mutex<Vec<RoomWait>>,
        frames: Mutex<Vec<Vec<u8>>>,
        shapes: Mutex<Vec<wz_session_core::link::TxQueueShape>>,
        /// R2952 — whether a block-first slot ask is granted, and every ask
        /// (`(priority, wait_us)`) and release the session made.
        grant_block_first: Mutex<bool>,
        block_first_asked: Mutex<Vec<(Priority, u64)>>,
        block_first_released: Mutex<Vec<Priority>>,
    }

    impl CongestibleLink {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                room: Mutex::new(LinkRoom::Free),
                script: Mutex::new(std::collections::VecDeque::new()),
                asked: Mutex::new(Vec::new()),
                frames: Mutex::new(Vec::new()),
                shapes: Mutex::new(Vec::new()),
                grant_block_first: Mutex::new(true),
                block_first_asked: Mutex::new(Vec::new()),
                block_first_released: Mutex::new(Vec::new()),
            })
        }
        fn grant_block_first(&self, grant: bool) {
            *self.grant_block_first.lock().expect("grant") = grant;
        }
        fn block_first_asked(&self) -> Vec<(Priority, u64)> {
            self.block_first_asked.lock().expect("asked").clone()
        }
        fn block_first_released(&self) -> Vec<Priority> {
            self.block_first_released.lock().expect("released").clone()
        }
        fn set_room(&self, room: LinkRoom) {
            *self.room.lock().expect("room") = room;
        }
        #[cfg(feature = "transport-fragmentation")]
        fn script(&self, answers: impl IntoIterator<Item = RoomAnswer>) {
            self.script.lock().expect("script").extend(answers);
        }
        fn asked(&self) -> Vec<RoomWait> {
            self.asked.lock().expect("asked").clone()
        }
        fn frames(&self) -> Vec<Vec<u8>> {
            self.frames.lock().expect("frames").clone()
        }
        fn last_asked(&self) -> Option<RoomWait> {
            self.asked.lock().expect("asked").last().copied()
        }
    }

    impl super::BoxedLinkDriver for CongestibleLink {
        fn send_blocking(
            &self,
            bytes: &[u8],
            _reliability: crate::Reliability,
        ) -> super::LinkSendOutcome {
            self.frames.lock().expect("frames").push(bytes.to_vec());
            super::LinkSendOutcome::Sent
        }
        fn wait_for_room(&self, _priority: Priority, wait: RoomWait) -> RoomAnswer {
            self.asked.lock().expect("asked").push(wait);
            self.script
                .lock()
                .expect("script")
                .pop_front()
                .unwrap_or(RoomAnswer::at_once(*self.room.lock().expect("room")))
        }
        fn shape_tx_queue(&self, shape: wz_session_core::link::TxQueueShape) {
            self.shapes.lock().expect("shapes").push(shape);
        }
        fn block_first_acquire(&self, priority: Priority, wait_us: u64) -> bool {
            self.block_first_asked
                .lock()
                .expect("asked")
                .push((priority, wait_us));
            *self.grant_block_first.lock().expect("grant")
        }
        fn block_first_release(&self, priority: Priority) {
            self.block_first_released
                .lock()
                .expect("released")
                .push(priority);
        }
        fn open_blocking(&self) {}
        fn close(&self, _: wz_session_core::link::CloseWait) {}
    }

    /// R2952 — wait (bounded) for the background push to give its slot back.
    fn await_release(link: &CongestibleLink) -> Vec<Priority> {
        for _ in 0..500 {
            let released = link.block_first_released();
            if !released.is_empty() {
                return released;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        link.block_first_released()
    }

    /// R2952 (open-debt item 835) — a BLOCK-FIRST message is scheduled as
    /// upstream schedules it: the slot is asked for with `wait_before_drop`,
    /// and once granted the push is handed to the runtime — the SENDER asks the
    /// link for no room at all (that wait is the background push's, and it is
    /// a blocking one), and the slot is released when the push is done.
    #[test]
    fn a_block_first_message_takes_the_slot_and_is_pushed_off_the_sender() {
        use wz_session_core::qos::CongestionControl;
        use wz_session_core::sample::QosLevel;
        let link = CongestibleLink::new();
        let actions = session_with_queue(
            link.clone(),
            super::TxQueueConf {
                wait_before_drop_us: 42,
                wait_before_close_us: 4_242,
                ..super::TxQueueConf::of_snapshot(
                    &wz_session_core::policy::SessionPolicy::defaults(),
                    &wz_session_core::limits::SessionLimits::BUILD,
                )
            },
        );
        let meta = super::PushMetadata {
            qos: Some(QosLevel::DEFAULT.with_congestion(CongestionControl::BlockFirst)),
            ..super::PushMetadata::default()
        };
        actions
            .send_push_with_meta_literal("home/bf", b"A", true, &meta)
            .expect("a scheduled block-first push is not an error");
        assert_eq!(
            link.block_first_asked(),
            [(Priority::DEFAULT, 42)],
            "the slot is asked for once, at the message's priority, for wait_before_drop"
        );
        assert_eq!(
            await_release(&link),
            [Priority::DEFAULT],
            "released after the push"
        );
        assert_eq!(
            link.asked(),
            [RoomWait::Block { wait_us: 4_242 }],
            "the background push waits as a BLOCKING message does, and only it asks"
        );
        assert_eq!(link.frames().len(), 1, "and the message went out");
    }

    /// R2952 — the schedule is the dispatch chokepoint's, not the Push arm's:
    /// a block-first ResponseFinal (a reply inherits its query's QoS) takes
    /// its slot at its own priority and is pushed off the sender too.
    #[cfg(feature = "codec-response-final")]
    #[test]
    fn a_block_first_response_final_is_scheduled_like_a_push() {
        use wz_session_core::qos::CongestionControl;
        use wz_session_core::sample::QosLevel;
        let link = CongestibleLink::new();
        let actions = session(link.clone());
        let qos = QosLevel::DEFAULT
            .with_congestion(CongestionControl::BlockFirst)
            .with_priority(Priority::InteractiveHigh);
        actions.send_response_final(9, qos);
        assert_eq!(
            link.block_first_asked(),
            [(
                Priority::InteractiveHigh,
                super::TxQueueConf::of_snapshot(
                    &wz_session_core::policy::SessionPolicy::defaults(),
                    &wz_session_core::limits::SessionLimits::BUILD
                )
                .wait_before_drop_us
            )],
            "keyed by the reply's own priority"
        );
        assert_eq!(await_release(&link), [Priority::InteractiveHigh]);
        assert_eq!(link.frames().len(), 1, "and the reply went out");
    }

    /// R2952 — a block-first message whose slot stays taken is a congestion
    /// drop: nothing is pushed, no room is asked, nothing is released, and the
    /// session does not close (it was never a blocking push).
    #[test]
    fn a_block_first_message_whose_slot_stays_taken_is_dropped() {
        use wz_session_core::qos::CongestionControl;
        use wz_session_core::sample::QosLevel;
        let link = CongestibleLink::new();
        link.grant_block_first(false);
        let actions = session(link.clone());
        let meta = super::PushMetadata {
            qos: Some(QosLevel::DEFAULT.with_congestion(CongestionControl::BlockFirst)),
            ..super::PushMetadata::default()
        };
        actions
            .send_push_with_meta_literal("home/bf", b"A", true, &meta)
            .expect("a drop is not the caller's error");
        assert_eq!(link.block_first_asked().len(), 1);
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert!(
            link.frames().is_empty(),
            "a refused block-first message is not sent"
        );
        assert!(link.asked().is_empty(), "nor does it wait for room");
        assert!(
            link.block_first_released().is_empty(),
            "a slot never taken is not released"
        );
        assert!(!actions.take_congestion_close());
    }

    /// R2952 — the control: a BLOCK message never touches the slot and is
    /// pushed on the sender's own thread, as before.
    #[test]
    fn a_block_message_is_not_scheduled_block_first() {
        use wz_session_core::qos::CongestionControl;
        use wz_session_core::sample::QosLevel;
        let link = CongestibleLink::new();
        let actions = session(link.clone());
        let meta = super::PushMetadata {
            qos: Some(QosLevel::DEFAULT.with_congestion(CongestionControl::Block)),
            ..super::PushMetadata::default()
        };
        actions
            .send_push_with_meta_literal("home/b", b"A", true, &meta)
            .expect("push");
        assert!(link.block_first_asked().is_empty());
        assert_eq!(link.frames().len(), 1, "sent synchronously");
    }

    /// An established session over `link` whose first frame carries SN 7, so a
    /// frame's SN is its second byte.
    fn session(link: Arc<CongestibleLink>) -> Arc<super::SessionLinkActions> {
        session_with_queue(
            link,
            super::TxQueueConf::of_snapshot(
                &wz_session_core::policy::SessionPolicy::defaults(),
                &wz_session_core::limits::SessionLimits::BUILD,
            ),
        )
    }

    /// [`session`] whose queue closes the session at a blocking message's expiry, as upstream's
    /// does, `tx-expiry-keeps-session` off, named here as the build's default may be either
    /// (`io/zenoh-transport/src/unicast/universal/tx.rs` @ `if !pushed && !msg.is_droppable() {`).
    fn closing_session(link: Arc<CongestibleLink>) -> Arc<super::SessionLinkActions> {
        session_with_queue(
            link,
            super::TxQueueConf {
                expiry_keeps_session: false,
                ..super::TxQueueConf::of_snapshot(
                    &wz_session_core::policy::SessionPolicy::defaults(),
                    &wz_session_core::limits::SessionLimits::BUILD,
                )
            },
        )
    }

    /// [`session`] with the given outbound queue configuration.
    fn session_with_queue(
        link: Arc<CongestibleLink>,
        tx_queue: super::TxQueueConf,
    ) -> Arc<super::SessionLinkActions> {
        let actions = handshaking_session_with_queue(link, tx_queue);
        actions.enter_established();
        actions
    }

    /// [`session_with_queue`] before establishment, for a test that drives the
    /// handshake itself and reads the one queue shape its establishment hands the link.
    fn handshaking_session_with_queue(
        link: Arc<CongestibleLink>,
        tx_queue: super::TxQueueConf,
    ) -> Arc<super::SessionLinkActions> {
        let mut params = wz_runtime_tokio_test_support::fixture_session_init_params();
        params.initial_sn = 7;
        params.tx_queue = tx_queue;
        super::new_session_actions(link, params, crate::runtime_impl::TokioTime::new())
            .expect("the heap has room")
    }

    /// R2926 — an established session whose batches hold 64 bytes, so a
    /// 300-byte payload is a chain of fragments; its first frame carries SN 7.
    #[cfg(feature = "transport-fragmentation")]
    fn fragmenting_session(link: Arc<CongestibleLink>) -> Arc<super::SessionLinkActions> {
        let mut params = wz_runtime_tokio_test_support::fixture_session_init_params();
        params.initial_sn = 7;
        params.batch_size = 64;
        let actions =
            super::new_session_actions(link, params, crate::runtime_impl::TokioTime::new())
                .expect("the heap has room");
        actions.enter_established();
        actions
    }

    /// R2926 — a DROPPABLE chain asks for room before each fragment against
    /// ONE deadline, as upstream's does: `wait_before_drop` first, less what
    /// that ask waited, and each fragment on the wire extends it by an
    /// increment that doubles (upstream's `WaitTime::advance`).
    #[cfg(feature = "transport-fragmentation")]
    #[test]
    fn a_droppable_chain_asks_for_each_fragment_against_one_growing_deadline() {
        let link = CongestibleLink::new();
        link.script([RoomAnswer {
            room: LinkRoom::Free,
            waited_us: 400,
        }]);
        let actions = fragmenting_session(link.clone());
        actions
            .send_push_literal_qos("home/big", &[0x5A; 300], true, Priority::DEFAULT)
            .expect("push");
        let fragments = link.frames().len();
        assert!(
            fragments >= 4,
            "a 300-byte payload over 64-byte batches: {fragments}"
        );
        assert_eq!(
            link.asked().len(),
            fragments,
            "one ask per fragment, the first before its sequence number"
        );
        // 1000; then 1000 - 400 + 2000; + 4000; + 8000 (cap 50000 not reached).
        let waits: Vec<u64> = link.asked().iter().take(4).map(|w| w.wait_us()).collect();
        assert_eq!(waits, [1_000, 2_600, 6_600, 14_600]);
        assert!(link.asked().iter().all(|w| w.is_droppable()));
    }

    /// R2926 — a droppable chain that finds no room part-way is ABANDONED as
    /// upstream abandons it: the fragments already out are followed by a stop
    /// fragment carrying the Drop extension, on the next sequence number, and
    /// the message is a congestion drop, closing nothing.
    #[cfg(feature = "transport-fragmentation")]
    #[test]
    fn a_droppable_chain_that_runs_out_mid_way_ends_with_a_drop_stop_fragment() {
        let link = CongestibleLink::new();
        link.script([
            RoomAnswer::at_once(LinkRoom::Free),
            RoomAnswer::at_once(LinkRoom::Free),
            RoomAnswer::at_once(LinkRoom::Congested),
        ]);
        let actions = fragmenting_session(link.clone());
        actions
            .send_push_literal_qos("home/big", &[0x5A; 300], true, Priority::DEFAULT)
            .expect("a congestion drop is not the caller's error");
        let frames = link.frames();
        assert_eq!(frames.len(), 3, "two fragments, then the stop fragment");
        assert_eq!(
            frames[2],
            wz_session_core::frame_encode::build_fragment_drop_wire(9, true, None),
            "the stop fragment names the SN the third fragment would have had"
        );
        assert!(
            !actions.take_congestion_close(),
            "a droppable drop closes nothing"
        );

        link.set_room(LinkRoom::Free);
        actions
            .send_push_literal_qos("home/a", b"A", true, Priority::DEFAULT)
            .expect("push");
        assert_eq!(
            link.frames()[3][1],
            10,
            "the stop fragment spent SN 9; the next frame carries 10"
        );
    }

    /// R2926 — a BLOCKING chain shares one `wait_before_close` across its
    /// fragments (upstream's advance adds nothing without a cap), and one that
    /// runs out part-way is abandoned the same way AND closes the session.
    #[cfg(feature = "transport-fragmentation")]
    #[test]
    fn a_blocking_chain_shares_one_deadline_and_closes_the_session_when_it_runs_out() {
        use wz_session_core::qos::CongestionControl;
        use wz_session_core::sample::QosLevel;
        let link = CongestibleLink::new();
        link.script([
            RoomAnswer {
                room: LinkRoom::Free,
                waited_us: 1_000,
            },
            RoomAnswer {
                room: LinkRoom::Free,
                waited_us: 2_000,
            },
            RoomAnswer::at_once(LinkRoom::Congested),
        ]);
        let actions = fragmenting_session(link.clone());
        let meta = super::PushMetadata {
            qos: Some(QosLevel::DEFAULT.with_congestion(CongestionControl::Block)),
            ..super::PushMetadata::default()
        };
        actions
            .send_push_with_meta_literal("home/big", &[0x5A; 300], true, &meta)
            .expect("a congestion drop is not the caller's error");
        assert_eq!(
            link.asked(),
            [
                RoomWait::Block { wait_us: 5_000_000 },
                RoomWait::Block { wait_us: 4_999_000 },
                RoomWait::Block { wait_us: 4_997_000 },
            ]
        );
        assert_eq!(
            link.frames().len(),
            3,
            "two fragments, then the stop fragment"
        );
        assert!(
            actions.take_congestion_close(),
            "a blocking message that could not be pushed closes the session"
        );
    }

    /// R2924 — the waits a sender spends are the session's CONFIGURED ones
    /// (`transport/link/tx/queue/congestion_control/*`), not upstream's
    /// defaults baked in.
    #[test]
    fn a_sender_waits_the_configured_congestion_waits() {
        let link = CongestibleLink::new();
        let actions = session_with_queue(
            link.clone(),
            super::TxQueueConf {
                wait_before_drop_us: 42,
                wait_before_close_us: 4_242,
                ..super::TxQueueConf::of_snapshot(
                    &wz_session_core::policy::SessionPolicy::defaults(),
                    &wz_session_core::limits::SessionLimits::BUILD,
                )
            },
        );
        actions
            .send_push_literal_qos("home/a", b"A", true, Priority::DEFAULT)
            .expect("push");
        assert_eq!(link.last_asked(), Some(RoomWait::Drop { wait_us: 42 }));
        actions.send_declare_keyexpr(1, "home/k").expect("declare");
        assert_eq!(link.last_asked(), Some(RoomWait::Block { wait_us: 4_242 }));
    }

    /// R2924 — reaching Established hands the link the session's queue shape:
    /// its configured sizes, and the QoS it negotiated (none, for the fixture
    /// session) — zenoh building a link's pipeline when it joins an
    /// established transport. Nothing is shaped before.
    #[test]
    fn reaching_established_shapes_the_links_queue_as_configured() {
        use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;
        let link = CongestibleLink::new();
        let mut sizes = [2; Priority::NUM];
        sizes[Priority::RealTime.wire_byte() as usize] = 7;
        // R2925 — a batch size below the link's MTU, so the shape's batch is
        // the session's negotiated one and not a constant that happens to
        // equal it.
        let mut params = wz_runtime_tokio_test_support::fixture_session_init_params();
        params.batch_size = 1_024;
        params.tx_queue = super::TxQueueConf {
            sizes,
            ..super::TxQueueConf::of_snapshot(
                &wz_session_core::policy::SessionPolicy::defaults(),
                &wz_session_core::limits::SessionLimits::BUILD,
            )
        };
        let actions =
            super::new_session_actions(link.clone(), params, crate::runtime_impl::TokioTime::new())
                .expect("the heap has room");
        let mut engine = super::new_session_engine(&actions);
        engine.initialize().unwrap_or_else(|never| match never {});
        engine.process_event(E::OutboundStart);
        engine.process_event(E::LinkOpened);
        engine.process_event(E::InitAckReceived);
        assert!(
            link.shapes.lock().expect("shapes").is_empty(),
            "no shape before the session is established"
        );
        engine.process_event(E::OpenAckReceived);
        assert_eq!(
            *link.shapes.lock().expect("shapes"),
            [wz_session_core::link::TxQueueShape {
                sizes,
                qos: false,
                batch_bytes: 1_024,
                queue_unit_bytes: 1_024,
                pipeline: wz_session_core::link::TxPipeline {
                    close_wait_us: actions.keepalive_interval_ms() * 1_000,
                    ..wz_session_core::link::TxPipeline::DEFAULT
                },
            }]
        );
    }

    /// R2924 — a session that negotiated QoS gives its link one queue per
    /// priority.
    #[cfg(feature = "transport-qos")]
    #[test]
    fn a_qos_session_shapes_its_link_with_a_queue_per_priority() {
        use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;
        let link = CongestibleLink::new();
        let actions = handshaking_session_with_queue(
            link.clone(),
            super::TxQueueConf::of_snapshot(
                &wz_session_core::policy::SessionPolicy::defaults(),
                &wz_session_core::limits::SessionLimits::BUILD,
            ),
        );
        assert!(actions.set_qos_offer(true), "qos offer applies");
        actions.negotiate_qos_against_peer(true);
        let mut engine = super::new_session_engine(&actions);
        engine.initialize().unwrap_or_else(|never| match never {});
        for event in [
            E::OutboundStart,
            E::LinkOpened,
            E::InitAckReceived,
            E::OpenAckReceived,
        ] {
            engine.process_event(event);
        }
        assert_eq!(
            *link.shapes.lock().expect("shapes"),
            [super::TxQueueConf::of_snapshot(
                &wz_session_core::policy::SessionPolicy::defaults(),
                &wz_session_core::limits::SessionLimits::BUILD
            )
            .shape(
                true,
                65_535,
                65_535,
                actions.keepalive_interval_ms() * 1_000
            )]
        );
    }

    /// A droppable Push (its ext_qos says `Drop`, upstream's default for a put)
    /// that finds no room is DROPPED: nothing reaches the link, the caller is
    /// answered `Ok` as upstream's put is, and the next frame carries the very
    /// sequence number the dropped one would have — no gap for the peer's
    /// reliable channel to stall on. It asked for `wait_before_drop`.
    #[test]
    fn a_droppable_message_the_link_has_no_room_for_is_dropped_without_spending_a_sequence_number()
    {
        let link = CongestibleLink::new();
        let actions = session(link.clone());
        actions
            .send_push_literal_qos("home/a", b"A", true, Priority::DEFAULT)
            .expect("first push");
        assert_eq!(link.frames().len(), 1);
        assert_eq!(link.frames()[0][1], 7, "the first frame carries SN 7");

        link.set_room(LinkRoom::Congested);
        actions
            .send_push_literal_qos("home/b", b"B", true, Priority::DEFAULT)
            .expect("a congestion drop is not the caller's error");
        assert_eq!(
            link.last_asked(),
            Some(RoomWait::Drop {
                wait_us: wz_session_core::session_actions::WAIT_BEFORE_DROP_US
            }),
            "a droppable message waits `wait_before_drop` and may be dropped"
        );
        assert_eq!(
            link.frames().len(),
            1,
            "the dropped message reached no link"
        );
        assert!(
            !actions.take_congestion_close(),
            "dropping a droppable message closes nothing"
        );

        link.set_room(LinkRoom::Free);
        actions
            .send_push_literal_qos("home/c", b"C", true, Priority::DEFAULT)
            .expect("third push");
        assert_eq!(link.frames().len(), 2);
        assert_eq!(
            link.frames()[1][1],
            8,
            "the drop spent no sequence number: the next frame carries SN 8"
        );
    }

    /// A Declare may not be dropped (its ext_qos says `Block`, upstream's
    /// `QoSType::DECLARE`). One that finds no room in `wait_before_close`
    /// reaches no link either, and, on a session whose queue closes at the expiry
    /// (upstream's), stages its congestion close for the drive loop to raise — once.
    #[test]
    fn a_blocking_message_the_link_has_no_room_for_asks_the_loop_to_close_the_session() {
        let link = CongestibleLink::new();
        let actions = closing_session(link.clone());
        link.set_room(LinkRoom::Congested);
        actions
            .send_declare_keyexpr(1, "home/k")
            .expect("the declare is refused by no gate of its own");
        assert_eq!(
            link.last_asked(),
            Some(RoomWait::Block {
                wait_us: wz_session_core::session_actions::WAIT_BEFORE_CLOSE_US
            }),
            "a blocking message waits `wait_before_close`"
        );
        assert!(link.frames().is_empty(), "nothing reached the link");
        assert!(
            actions.take_congestion_close(),
            "the congestion close is staged for the loop"
        );
        assert!(!actions.take_congestion_close(), "and taken once");
    }

    /// A deferral the test turns on and off, counting the sends it was told were deferred.
    struct TestDeferral {
        defers: Arc<std::sync::atomic::AtomicBool>,
        deferred: Arc<std::sync::atomic::AtomicUsize>,
    }

    impl wz_session_core::send_deferral::SendDeferral for TestDeferral {
        fn defers(&self) -> bool {
            self.defers.load(std::sync::atomic::Ordering::SeqCst)
        }
        fn deferred(&self) {
            self.deferred
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    /// Install a [`TestDeferral`] on `actions`, deferring from now on, and hand back its two
    /// handles: whether it defers, and how many sends it was told were deferred.
    fn deferring(
        actions: &super::SessionLinkActions,
    ) -> (
        Arc<std::sync::atomic::AtomicBool>,
        Arc<std::sync::atomic::AtomicUsize>,
    ) {
        let defers = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let deferred = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        actions.install_send_deferral(Box::new(TestDeferral {
            defers: Arc::clone(&defers),
            deferred: Arc::clone(&deferred),
        }));
        (defers, deferred)
    }

    /// Whether `frame` carries the text `key`.
    fn names(frame: &[u8], key: &str) -> bool {
        frame
            .windows(key.len())
            .any(|bytes| bytes == key.as_bytes())
    }

    /// A declaration made while its thread defers asks the link for no room, so the thread
    /// waits for none however full the link is; it is written by the flush the thread owes once
    /// it defers no more, which waits for room as the declaration would have.
    #[test]
    fn a_send_its_thread_defers_waits_for_no_room_and_leaves_at_the_flush() {
        let link = CongestibleLink::new();
        let actions = session(link.clone());
        let (defers, deferred) = deferring(&actions);
        let (asked, framed) = (link.asked().len(), link.frames().len());
        link.set_room(LinkRoom::Congested);
        actions
            .send_declare_keyexpr(1, "home/k")
            .expect("a deferred declaration is accepted");
        assert_eq!(
            link.asked().len(),
            asked,
            "the link was asked for no room: the thread waited for none"
        );
        assert_eq!(link.frames().len(), framed, "nothing reached the link");
        assert_eq!(
            deferred.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "the owner is told the thread owes a flush"
        );

        defers.store(false, std::sync::atomic::Ordering::SeqCst);
        link.set_room(LinkRoom::Free);
        actions.flush_deferred_sends();
        assert_eq!(
            link.frames().len(),
            framed + 1,
            "the flush wrote the declaration"
        );
        assert_eq!(
            link.last_asked(),
            Some(RoomWait::Block {
                wait_us: wz_session_core::session_actions::WAIT_BEFORE_CLOSE_US
            }),
            "and waited for room as a declaration does"
        );
        assert!(!actions.take_congestion_close(), "nothing was closed");
    }

    /// A send of a thread that does not defer leaves after what is queued: a put made after a
    /// declaration was deferred goes out behind it, so a put on a key can never pass the
    /// declaration that names it. The flush owed for the declaration then finds nothing left.
    #[test]
    fn a_send_made_after_a_deferred_one_leaves_after_it() {
        let link = CongestibleLink::new();
        let actions = session(link.clone());
        let (defers, _) = deferring(&actions);
        let framed = link.frames().len();
        actions
            .send_declare_keyexpr(1, "home/k")
            .expect("a deferred declaration is accepted");
        defers.store(false, std::sync::atomic::Ordering::SeqCst);
        actions
            .send_push_literal_qos("home/c", b"C", true, Priority::DEFAULT)
            .expect("a put of a thread that does not defer");
        let frames = link.frames();
        let sent = frames.get(framed..).unwrap_or_default();
        assert_eq!(sent.len(), 2, "the declaration and the put, one frame each");
        assert!(
            names(&sent[0], "home/k") && names(&sent[1], "home/c"),
            "the deferred declaration leaves first, the put after it"
        );
        actions.flush_deferred_sends();
        assert_eq!(
            link.frames().len(),
            framed + 2,
            "the owed flush finds nothing left"
        );
    }

    /// A link whose blocking asks for room park the asking sender until the test lets it go (or
    /// [`PARKED_AT_MOST`] passes), so that sender holds its conduit meanwhile, as a sender waiting
    /// for a full lane does; a droppable ask is answered that the lane stayed congested for the
    /// whole of its wait.
    struct ParkingLink {
        parked: Mutex<std::sync::mpsc::Sender<()>>,
        release: Mutex<std::sync::mpsc::Receiver<()>>,
        asked: Mutex<Vec<RoomWait>>,
        frames: Mutex<Vec<Vec<u8>>>,
    }

    /// How long a parked blocking ask waits for the test before it finds room by itself: far
    /// longer than a droppable message may take, so one held behind it shows.
    const PARKED_AT_MOST: std::time::Duration = std::time::Duration::from_secs(3);

    impl super::BoxedLinkDriver for ParkingLink {
        fn send_blocking(
            &self,
            bytes: &[u8],
            _reliability: crate::Reliability,
        ) -> super::LinkSendOutcome {
            self.frames.lock().expect("frames").push(bytes.to_vec());
            super::LinkSendOutcome::Sent
        }
        fn wait_for_room(&self, _priority: Priority, wait: RoomWait) -> RoomAnswer {
            self.asked.lock().expect("asked").push(wait);
            match wait {
                RoomWait::Block { .. } => {
                    let _ = self.parked.lock().expect("parked").send(());
                    let _ = self
                        .release
                        .lock()
                        .expect("release")
                        .recv_timeout(PARKED_AT_MOST);
                    RoomAnswer::at_once(LinkRoom::Free)
                }
                RoomWait::Drop { wait_us } => RoomAnswer {
                    room: LinkRoom::Congested,
                    waited_us: wait_us,
                },
            }
        }
        fn open_blocking(&self) {}
        fn close(&self, _: wz_session_core::link::CloseWait) {}
    }

    /// What a droppable message did behind a blocking sender that holds its conduit, waiting for
    /// room: how long it took, what the link was asked, how many frames reached the link, and
    /// whether a close was staged.
    struct BehindABlockingSender {
        sent: Result<(), wz_session_core::send_wire_error::SendWireError>,
        took: std::time::Duration,
        asked: Vec<RoomWait>,
        frames: usize,
        closed: bool,
    }

    /// Send a droppable message while a blocking sender on another thread holds its conduit,
    /// parked in its wait for room, on a session whose queue is `tx_queue`; the blocking sender is
    /// let go once the droppable message has returned.
    fn drop_behind_a_blocking_sender(tx_queue: super::TxQueueConf) -> BehindABlockingSender {
        use std::time::{Duration, Instant};
        use wz_session_core::qos::CongestionControl;
        use wz_session_core::sample::QosLevel;
        let (parked_tx, parked_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let link = Arc::new(ParkingLink {
            parked: Mutex::new(parked_tx),
            release: Mutex::new(release_rx),
            asked: Mutex::new(Vec::new()),
            frames: Mutex::new(Vec::new()),
        });
        let mut params = wz_runtime_tokio_test_support::fixture_session_init_params();
        params.initial_sn = 7;
        params.tx_queue = tx_queue;
        let actions =
            super::new_session_actions(link.clone(), params, crate::runtime_impl::TokioTime::new())
                .expect("the heap has room");
        actions.enter_established();
        let blocking = {
            let actions = Arc::clone(&actions);
            std::thread::spawn(move || {
                let meta = super::PushMetadata {
                    qos: Some(QosLevel::DEFAULT.with_congestion(CongestionControl::Block)),
                    ..super::PushMetadata::default()
                };
                actions.send_push_with_meta_literal("home/block", b"B", true, &meta)
            })
        };
        parked_rx
            .recv_timeout(Duration::from_secs(10))
            .expect("the blocking sender waits for room, holding its conduit");
        let started = Instant::now();
        let sent = actions.send_push_literal_qos("home/drop", b"D", true, Priority::DEFAULT);
        let took = started.elapsed();
        let _ = release_tx.send(());
        blocking
            .join()
            .expect("the blocking sender's thread")
            .expect("the blocking message is sent once there is room");
        let asked = link.asked.lock().expect("asked").clone();
        let frames = link.frames.lock().expect("frames").len();
        BehindABlockingSender {
            sent,
            took,
            asked,
            frames,
            closed: actions.take_congestion_close(),
        }
    }

    /// A droppable message whose conduit is held by a blocking sender waiting for room is not
    /// queued behind that sender: it waits for room itself, out of its own `wait_before_drop`,
    /// finds none and is dropped, and returns long before the blocking sender's wait ends. The
    /// blocking message is sent once the link has room, and nothing is closed.
    #[test]
    fn a_droppable_message_behind_a_blocking_sender_is_dropped_within_its_own_wait() {
        let queue = wz_runtime_tokio_test_support::fixture_session_init_params().tx_queue;
        assert_eq!(
            queue.held_drop,
            super::HeldDrop::WaitForRoom,
            "CONTROL: zenoh's profile"
        );
        let seen = drop_behind_a_blocking_sender(queue);
        assert_eq!(
            seen.sent,
            Ok(()),
            "under zenoh's profile a congestion drop is not the caller's error"
        );
        assert!(
            seen.took < std::time::Duration::from_secs(1),
            "the droppable message took {:?}: it waited for the blocking sender's conduit \
             instead of being dropped within `wait_before_drop`",
            seen.took
        );
        assert!(
            seen.asked.contains(&RoomWait::Drop {
                wait_us: wz_session_core::session_actions::WAIT_BEFORE_DROP_US
            }),
            "the droppable message waited for room out of `wait_before_drop`"
        );
        assert_eq!(seen.frames, 1, "only the blocking message reached the link");
        assert!(!seen.closed, "dropping a droppable message closes nothing");
    }

    /// Under the pico profile a droppable message whose conduit is held is dropped at once, as
    /// pico's try-lock drops it: the link is asked for no room on its behalf, only the blocking
    /// sender's own ask is seen, nothing is closed, and the sender is told the message was
    /// dropped (`SendWireError::HeldConduit`), as pico's put fails.
    #[test]
    fn under_the_pico_profile_a_droppable_message_behind_a_held_conduit_asks_nothing() {
        let queue = super::TxQueueConf::pico_of_snapshot(
            &wz_session_core::policy::SessionPolicy::defaults(),
            &wz_session_core::limits::SessionLimits::BUILD,
        );
        let seen = drop_behind_a_blocking_sender(queue);
        assert_eq!(
            seen.sent,
            Err(wz_session_core::send_wire_error::SendWireError::HeldConduit)
        );
        assert!(
            seen.took < std::time::Duration::from_secs(1),
            "the droppable message took {:?} behind the held conduit",
            seen.took
        );
        assert_eq!(
            seen.asked
                .iter()
                .filter(|wait| matches!(wait, RoomWait::Drop { .. }))
                .count(),
            0,
            "the droppable message asked the link for room: {:?}",
            seen.asked
        );
        assert_eq!(seen.frames, 1, "only the blocking message reached the link");
        assert!(!seen.closed, "dropping a droppable message closes nothing");
    }

    /// zenoh 1.10.2 disables the transport's pipelines at the moment it decides to close an
    /// unresponsive transport, so that the next push fails at once and does not wait another
    /// `wait_before_close`. Here the decision is the staged congestion close of a session whose
    /// queue closes at the expiry (upstream's, [`closing_session`]), and the next send
    /// is refused before it asks the link for room: the loop that raises the close may be
    /// seconds away, and each message sent until then would wait the whole deadline.
    #[test]
    fn once_the_congestion_close_is_ordered_the_next_send_is_refused_without_waiting() {
        use wz_session_core::send_declare_error::SendDeclareError;
        let link = CongestibleLink::new();
        let actions = closing_session(link.clone());
        link.set_room(LinkRoom::Congested);
        assert!(!actions.congestion_close_ordered());
        actions
            .send_declare_keyexpr(1, "home/k")
            .expect("the first declare waits out its deadline");
        assert!(actions.congestion_close_ordered(), "and orders the close");
        let asked = link.last_asked();
        // The loop has not run: the request is still standing.
        let refused = actions.send_declare_keyexpr(2, "home/j");
        assert!(
            matches!(refused, Err(SendDeclareError::TransportUnavailable)),
            "the next send is refused at once"
        );
        assert_eq!(
            link.last_asked(),
            asked,
            "the link was not asked for room again"
        );
        // The loop takes the request; the order stays, as the session is on its way out.
        assert!(actions.take_congestion_close());
        assert!(actions.congestion_close_ordered(), "sticky");
    }

    /// A blocking push, the unicast sender's other caller of the expiry decision.
    fn blocking_push(
        actions: &super::SessionLinkActions,
    ) -> Result<wz_session_core::send_wire_error::SendWireError, ()> {
        use wz_session_core::qos::CongestionControl;
        use wz_session_core::sample::QosLevel;
        let meta = super::PushMetadata {
            qos: Some(QosLevel::DEFAULT.with_congestion(CongestionControl::Block)),
            ..super::PushMetadata::default()
        };
        match actions.send_push_with_meta_literal("home/a", b"A", true, &meta) {
            Ok(_) => Err(()),
            Err(refused) => Ok(refused),
        }
    }

    /// The `tx-expiry-keeps-session` policy: a blocking push that found no room is dropped, the
    /// sender is told it expired (`SendWireError::Expired`, not a link that is down), and no close
    /// is staged. The control below
    /// is the same push under upstream's behaviour.
    #[test]
    fn with_the_policy_on_an_expired_blocking_push_is_refused_and_the_session_stays() {
        use wz_session_core::send_wire_error::SendWireError;
        let link = CongestibleLink::new();
        let actions = session_with_queue(
            link.clone(),
            super::TxQueueConf {
                expiry_keeps_session: true,
                ..super::TxQueueConf::of_snapshot(
                    &wz_session_core::policy::SessionPolicy::defaults(),
                    &wz_session_core::limits::SessionLimits::BUILD,
                )
            },
        );
        link.set_room(LinkRoom::Congested);
        assert_eq!(
            blocking_push(&actions),
            Ok(SendWireError::Expired),
            "the sender is told, since the session is not going away to tell it"
        );
        assert!(link.frames().is_empty(), "nothing reached the link");
        assert!(
            !actions.take_congestion_close(),
            "the session is kept: no close is staged"
        );
    }

    /// `check` run on a session over `link` under the `tx-expiry-keeps-session` policy whose
    /// snapshot states `close_after` for `TX_EXPIRY_CLOSE_AFTER`. A build whose domain of the
    /// limit is one value refuses any other, so no creator could hand it, and that refusal is what
    /// such a build is checked for.
    fn kept_session(
        link: Arc<CongestibleLink>,
        close_after: wz_session_core::limit_binding::Quota,
        check: impl FnOnce(Arc<super::SessionLinkActions>),
    ) {
        let mut params = wz_runtime_tokio_test_support::fixture_session_init_params();
        if let Err(refused) = params.limits.select_tx_expiry_close_after(close_after) {
            assert!(
                refused.domain.is_singleton(),
                "{} refused {}",
                refused.limit,
                refused.value
            );
            return;
        }
        params.initial_sn = 7;
        params.tx_queue = super::TxQueueConf {
            expiry_keeps_session: true,
            ..super::TxQueueConf::of_snapshot(
                &wz_session_core::policy::SessionPolicy::defaults(),
                &wz_session_core::limits::SessionLimits::BUILD,
            )
        };
        let actions =
            super::new_session_actions(link, params, crate::runtime_impl::TokioTime::new())
                .expect("the heap has room");
        actions.enter_established();
        check(actions);
    }

    /// `TX_EXPIRY_CLOSE_AFTER` with nothing stated: the session keeps itself through as many
    /// expiries in a row as the build's value allows, every one of them while the build states
    /// none, and closes at the build's count where it states one.
    #[test]
    fn tx_expiry_close_after_with_nothing_stated_admits_what_the_build_admitted() {
        let link = CongestibleLink::new();
        let actions = session_with_queue(
            link.clone(),
            super::TxQueueConf {
                expiry_keeps_session: true,
                ..super::TxQueueConf::of_snapshot(
                    &wz_session_core::policy::SessionPolicy::defaults(),
                    &wz_session_core::limits::SessionLimits::BUILD,
                )
            },
        );
        link.set_room(LinkRoom::Congested);
        let build = wz_session_core::caps::TX_EXPIRY_CLOSE_AFTER;
        let kept = if build == 0 { 50 } else { build - 1 };
        for _ in 0..kept {
            assert!(blocking_push(&actions).is_ok(), "refused, not sent");
            assert!(
                !actions.take_congestion_close(),
                "kept, under the build's count"
            );
        }
        if build != 0 {
            assert!(blocking_push(&actions).is_ok());
            assert!(
                actions.take_congestion_close(),
                "the build's count closes the session"
            );
        }
    }

    /// `TX_EXPIRY_CLOSE_AFTER` stated as two: the first expiry is kept and the second closes
    /// the session, and the message that completes the run is still refused to its sender and
    /// never reaches the link.
    #[test]
    fn tx_expiry_close_after_stated_as_two_refuses_the_next() {
        use wz_session_core::send_wire_error::SendWireError;
        let link = CongestibleLink::new();
        kept_session(
            link.clone(),
            wz_session_core::limit_binding::Quota::at_most(2),
            |actions| {
                link.set_room(LinkRoom::Congested);
                assert_eq!(blocking_push(&actions), Ok(SendWireError::Expired));
                assert!(!actions.take_congestion_close(), "the first is kept");
                assert_eq!(
                    blocking_push(&actions),
                    Ok(SendWireError::Expired),
                    "the second is refused to its sender all the same"
                );
                assert!(link.frames().is_empty(), "nothing reached the link");
                assert!(actions.take_congestion_close(), "the second closes it");
            },
        );
    }

    /// `TX_EXPIRY_CLOSE_AFTER`: a link that stays blocked is kept for the first expiries and
    /// closed at the count-th, and the message that completes the run is still refused to its
    /// sender, since it was dropped.
    #[test]
    fn a_link_that_stays_blocked_is_closed_at_the_count_the_limit_states() {
        use wz_session_core::send_wire_error::SendWireError;
        let link = CongestibleLink::new();
        kept_session(
            link.clone(),
            wz_session_core::limit_binding::Quota::at_most(3),
            |actions| {
                link.set_room(LinkRoom::Congested);
                for _ in 0..2 {
                    assert_eq!(blocking_push(&actions), Ok(SendWireError::Expired));
                    assert!(!actions.take_congestion_close(), "kept, the run is short");
                }
                assert_eq!(
                    blocking_push(&actions),
                    Ok(SendWireError::Expired),
                    "the message that completes the run was dropped, and its sender is told"
                );
                assert!(
                    actions.take_congestion_close(),
                    "the third in a row closes the session"
                );
            },
        );
    }

    /// A link that blocks now and then is never closed: a push that finds room ends the run.
    #[test]
    fn a_push_that_finds_room_ends_the_run_of_expiries() {
        let link = CongestibleLink::new();
        kept_session(
            link.clone(),
            wz_session_core::limit_binding::Quota::at_most(2),
            |actions| {
                for _ in 0..4 {
                    link.set_room(LinkRoom::Congested);
                    assert!(blocking_push(&actions).is_ok(), "refused, not sent");
                    link.set_room(LinkRoom::Free);
                    actions
                        .send_push_literal_qos("home/a", b"A", true, Priority::DEFAULT)
                        .expect("room again");
                }
                assert!(
                    !actions.take_congestion_close(),
                    "four single expiries, each ended by a push, are four runs of one"
                );
            },
        );
    }

    /// With no bound the policy is as it was before the limit: no count of expiries closes it.
    #[test]
    fn with_no_count_stated_no_run_of_expiries_closes_the_session() {
        let link = CongestibleLink::new();
        kept_session(
            link.clone(),
            wz_session_core::limit_binding::Quota::UNBOUNDED,
            |actions| {
                link.set_room(LinkRoom::Congested);
                for _ in 0..50 {
                    assert!(blocking_push(&actions).is_ok());
                }
                assert!(!actions.take_congestion_close());
            },
        );
    }

    /// The control: upstream's behaviour, the policy off. The put succeeds from the caller's
    /// side and the close is staged for the loop.
    #[test]
    fn with_the_policy_off_an_expired_blocking_push_closes_the_session_and_the_sender_is_told_nothing(
    ) {
        let link = CongestibleLink::new();
        let actions = closing_session(link.clone());
        link.set_room(LinkRoom::Congested);
        assert_eq!(blocking_push(&actions), Err(()), "the put returned Ok");
        assert!(
            actions.take_congestion_close(),
            "the congestion close is staged"
        );
    }

    /// The policy touches only a message that may not be dropped: a droppable push that finds no
    /// room is a congestion drop and the put succeeds, policy or none.
    #[test]
    fn the_policy_does_not_change_what_a_droppable_push_costs() {
        let link = CongestibleLink::new();
        let actions = session_with_queue(
            link.clone(),
            super::TxQueueConf {
                expiry_keeps_session: true,
                ..super::TxQueueConf::of_snapshot(
                    &wz_session_core::policy::SessionPolicy::defaults(),
                    &wz_session_core::limits::SessionLimits::BUILD,
                )
            },
        );
        link.set_room(LinkRoom::Congested);
        actions
            .send_push_literal_qos("home/a", b"A", true, Priority::DEFAULT)
            .expect("a droppable message that found no room is a drop, not an error");
        assert!(!actions.take_congestion_close());
    }

    /// The counts are upstream's: a congestion drop is `n_dropped` and NOT
    /// `n_msgs`, which counts pushed messages only
    /// (`io/zenoh-transport/src/unicast/universal/tx.rs` @ `if pushed {`).
    #[cfg(feature = "transport-stats")]
    #[test]
    fn a_congestion_drop_counts_as_dropped_and_not_as_sent() {
        let link = CongestibleLink::new();
        let actions = session(link.clone());
        actions
            .send_push_literal_qos("home/a", b"A", true, Priority::DEFAULT)
            .expect("pushed");
        link.set_room(LinkRoom::Congested);
        actions
            .send_push_literal_qos("home/b", b"B", true, Priority::DEFAULT)
            .expect("dropped");
        let tx = actions.stats_report().tx;
        assert_eq!(tx.n_msgs.iter().sum::<usize>(), 1, "one message was pushed");
        assert_eq!(tx.n_dropped, 1, "one was dropped for congestion");
    }
}

/// A4 (session-reconnect) — declaration-cache + transport-replacement
/// behavioural guards. zenoh-pico `Z_FEATURE_AUTO_RECONNECT` parity at the
/// actions tier: declares append cache entries (`_z_cache_declaration`),
/// undeclares prune them (`_z_prune_declaration`), `reset_for_reopen`
/// clears exactly the handshake-scoped state (pico recreating
/// `_z_transport_t` while `_z_session_t` survives), and
/// `replay_declarations` re-emits the recorded entries byte-identically
/// onto the post-reset link (`_z_client_reopen_task_fn`'s cache walk). The
/// re-dial supervisor riding these seams is A4b.
#[cfg(all(
    test,
    feature = "session-reconnect",
    feature = "declare-keyexpr",
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "declare-token",
    feature = "declare-interest",
    feature = "declare-undeclare",
    feature = "codec-push"
))]
mod reconnect_tx_tests {
    use std::sync::Arc;

    use wz_session_core::reconnect::CachedDeclaration;

    /// F3 — the peer's `DeclFinal` terminating a liveliness get prunes
    /// exactly that get's cached Interest through the observer's
    /// `dispatch` prune: a finished one-shot snapshot must not
    /// replay on reconnect (the requester never emits an interest-FINAL
    /// for a get, so this drain is the entry's only prune; zenoh-pico
    /// keeps the stale entry). A live subscriber Interest sharing the
    /// cache survives untouched.
    #[cfg(feature = "liveliness-get")]
    #[test]
    fn inbound_decl_final_prunes_cached_liveliness_get_interest() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use wz_session_core::network_message::NetworkMessage;
        use wz_session_core::observer::ApplicationLayerObserver;

        let (actions, _driver) = crate::test_fixtures::recording_actions();
        actions
            .send_interest_liveliness_subscriber(13, /*history=*/ false, 0, Some("home/liv"))
            .expect("liveliness subscriber interest");
        actions
            .send_interest_liveliness_get(14, 0, Some("home/get"))
            .expect("liveliness get interest");
        assert_eq!(
            actions.declaration_cache_snapshot().len(),
            2,
            "both Interest forms cached"
        );

        let finals = Arc::new(AtomicUsize::new(0));
        let mut observer = ApplicationLayerObserver::new();
        {
            let finals = finals.clone();
            observer
                .face()
                .liveliness_gets
                .register_get(
                    14,
                    None,
                    |_reply| {},
                    move |_id| {
                        finals.fetch_add(1, Ordering::SeqCst);
                    },
                )
                .expect("register pending get");
        }

        // The peer's terminator arrives as a solicited Declare(DeclFinal)
        // tagged with the get's interest_id, inside a Frame payload.
        let declare = wz_codecs::declare::DeclareOwned {
            header: wz_codecs::wire_const::N_MID_DECLARE,
            interest_id: Some(14).into(),
            extensions: Default::default(),
            body: wz_codecs::declare::DeclareOwnedVariant::CodecZenohDeclFinal(
                wz_codecs::lent::DeclFinal::default()
                    .try_into_owned_in::<sce_forge_runtime::codec::Heap>()
                    .expect("DeclFinal::default owns no borrowed data"),
            ),
        };
        let outcome = vec![NetworkMessage::Declare(Box::new(declare))];
        crate::session_glue::deliver_frame_for_test(&outcome, |event| {
            observer.dispatch(event, &actions)
        });

        assert_eq!(finals.load(Ordering::SeqCst), 1, "the get terminated");
        let cache = actions.declaration_cache_snapshot();
        assert_eq!(
            cache.len(),
            1,
            "the finished get's Interest is pruned from the replay cache"
        );
        assert!(
            matches!(
                cache[0],
                CachedDeclaration::Interest {
                    interest_id: 13,
                    ..
                }
            ),
            "the live subscriber Interest survives"
        );
    }

    /// Every cached-kind declare appends one entry in emit order; each
    /// matching undeclare prunes exactly its own entry (first-match,
    /// pico `_z_prune_declaration` filter semantics).
    #[test]
    fn declares_populate_and_undeclares_prune_the_cache() {
        let (actions, _driver) = crate::test_fixtures::recording_actions();
        actions
            .send_declare_keyexpr(7, "home/base")
            .expect("declare keyexpr");
        actions
            .send_declare_subscriber(
                10,
                wz_session_core::named_key::NamedKey::literal("home/sub").expect("a key"),
            )
            .expect("declare subscriber");
        actions
            .send_declare_queryable(
                11,
                wz_session_core::named_key::NamedKey::literal("home/qry").expect("a key"),
                false,
            )
            .expect("declare queryable");
        actions
            .send_declare_token(
                12,
                wz_session_core::named_key::NamedKey::literal("home/tok").expect("a key"),
            )
            .expect("declare token");
        actions
            .send_interest_liveliness_subscriber(13, /*history=*/ false, 0, Some("home/liv"))
            .expect("liveliness subscriber interest");
        actions
            .send_interest_liveliness_get(14, 0, Some("home/get"))
            .expect("liveliness get interest");

        let cache = actions.declaration_cache_snapshot();
        assert_eq!(cache.len(), 6, "every cached-kind emit appends one entry");
        assert_eq!(
            cache[0],
            CachedDeclaration::Keyexpr {
                mapping_id: 7,
                suffix: "home/base".into()
            },
            "entries record in emit order (DeclKexpr first)"
        );

        // Prune one kind at a time; unrelated entries must survive.
        let _ = actions.send_undeclare_subscriber(10);
        assert_eq!(actions.declaration_cache_snapshot().len(), 5);
        let _ = actions.send_undeclare_queryable(11);
        let _ = actions.send_undeclare_token(12);
        let _ = actions.send_interest_final(13);
        let _ = actions.send_interest_final(14);
        let cache = actions.declaration_cache_snapshot();
        assert_eq!(
            cache,
            vec![CachedDeclaration::Keyexpr {
                mapping_id: 7,
                suffix: "home/base".into()
            }],
            "only the never-undeclared DeclKexpr entry survives"
        );
        let _ = actions.send_undeclare_kexpr(7);
        assert!(
            actions.declaration_cache_snapshot().is_empty(),
            "the final undeclare drains the cache"
        );

        // Unknown-id undeclare is a no-op prune (pico drop_first_filter
        // finding no match).
        let _ = actions.send_undeclare_subscriber(999);
        assert!(actions.declaration_cache_snapshot().is_empty());
    }

    /// R311up — a COMPLETE queryable stamps the QueryableInfo ext on the wire
    /// (the BestMatching producer signal) AND the reconnect-replay cache
    /// preserves the flag, so a complete queryable survives a reconnect without
    /// silently re-declaring as incomplete. An incomplete one OMITS the ext
    /// (DEFAULT, byte-identical to a plain declaration).
    #[test]
    fn a_complete_queryable_carries_completeness_on_the_wire_and_in_the_cache() {
        use super::{parse_inbound, InboundFrame};
        use wz_codecs::declare::DeclareOwnedVariant;
        use wz_session_core::network_message::{parse_frame_payload, NetworkMessage};
        use wz_session_core::queryable_info::read_queryable_info;

        let (actions, driver) = crate::test_fixtures::recording_actions();
        actions
            .send_declare_queryable(
                11,
                wz_session_core::named_key::NamedKey::literal("home/qry").expect("a key"),
                true,
            )
            .expect("complete queryable");
        actions
            .send_declare_queryable(
                12,
                wz_session_core::named_key::NamedKey::literal("home/inc").expect("a key"),
                false,
            )
            .expect("incomplete queryable");

        let info_of = |frame: &[u8]| {
            let InboundFrame::Frame { payload, .. } =
                parse_inbound(frame).expect("parse emitted frame")
            else {
                panic!("emitted bytes are not a Frame");
            };
            match parse_frame_payload(&payload)
                .expect("parse payload")
                .first()
            {
                Some(NetworkMessage::Declare(d)) => match &d.body {
                    DeclareOwnedVariant::CodecZenohDeclQueryable(q) => read_queryable_info(
                        wz_session_core::held_list::HeldList::entries(&q.extensions),
                    ),
                    _ => panic!("not a DeclareQueryable"),
                },
                other => panic!("expected a Declare, got {other:?}"),
            }
        };
        assert!(
            info_of(&driver.frame_bytes(0)).complete,
            "the complete queryable carries complete=true on the wire",
        );
        assert!(
            !info_of(&driver.frame_bytes(1)).complete,
            "the incomplete queryable omits the QueryableInfo ext (DEFAULT)",
        );

        // The reconnect-replay cache preserves each completeness.
        let cache = actions.declaration_cache_snapshot();
        assert!(
            cache.iter().any(|e| matches!(
                e,
                CachedDeclaration::Queryable {
                    queryable_id: 11,
                    complete: true,
                    ..
                }
            )),
            "the cached complete queryable preserves complete=true for replay",
        );
        assert!(
            cache.iter().any(|e| matches!(
                e,
                CachedDeclaration::Queryable {
                    queryable_id: 12,
                    complete: false,
                    ..
                }
            )),
            "the cached incomplete queryable preserves complete=false",
        );
    }

    /// `replay_declarations` after `reset_for_reopen` re-emits wire bytes
    /// byte-identical to the original declares: the SN re-seed makes the
    /// replayed frames repeat the original frame SNs, and the builders
    /// re-derive identical bodies from the cached argument tuples.
    #[test]
    fn replay_after_reset_re_emits_identical_wire_bytes() {
        let (actions, driver) = crate::test_fixtures::recording_actions();
        actions
            .send_declare_keyexpr(7, "home/base")
            .expect("declare keyexpr");
        actions
            .with_outbound_key(7, Some("/tail"), |key| {
                actions.send_declare_subscriber(10, key)
            })
            .expect("aliased subscriber declare");
        actions
            .send_interest_liveliness_subscriber(13, true, 0, Some("home/liv"))
            .expect("liveliness subscriber interest");
        let original: Vec<Vec<u8>> = (0..3).map(|i| driver.frame_bytes(i)).collect();

        actions.reset_for_reopen(actions.kernel_peer());
        // F2 — a send inside the post-reset window rejects typed: the
        // transport-availability gate stays closed until Established
        // re-entry (zenoh-pico `_Z_ERR_TRANSPORT_NOT_AVAILABLE`).
        assert_eq!(
            actions.send_declare_keyexpr(8, "home/blocked"),
            Err(wz_session_core::send_declare_error::SendDeclareError::TransportUnavailable),
            "reconnect-window declare must reject, not silently vanish"
        );
        assert_eq!(
            actions.declaration_cache_snapshot().len(),
            3,
            "a rejected declare caches nothing"
        );
        // The re-handshake reaches Established (the supervisor replays only after
        // `drive_open_loop`): through the one door that settles the send limits and opens the
        // gate, as a session does.
        actions.enter_established();
        let replayed = actions
            .replay_declarations()
            .expect("replay over validated cache entries cannot reject");
        assert_eq!(replayed, 3, "every cached entry replays");
        assert_eq!(driver.frame_count(), 6, "replay emits one frame per entry");
        for (i, expected) in original.iter().enumerate() {
            assert_eq!(
                &driver.frame_bytes(3 + i),
                expected,
                "replayed frame {i} must be byte-identical (same SN seed, \
                 same builder args, same alias order)"
            );
        }
        assert_eq!(
            actions.declaration_cache_snapshot().len(),
            3,
            "replay must not re-append (cache stays ready for the NEXT reconnect)"
        );
    }

    /// The declarations of the paced-replay tests: a key expression, a subscriber that names it by
    /// its mapping id (so it is valid only after the key expression), and plain subscribers, sent
    /// in this order. Returns the wire bytes of each frame as it was first sent.
    fn paced_fixture_declarations(
        actions: &super::SessionLinkActions,
        driver: &crate::test_fixtures::RecordingLinkDriver,
        plain_subscribers: u32,
    ) -> Vec<Vec<u8>> {
        actions
            .send_declare_keyexpr(7, "home/base")
            .expect("declare keyexpr");
        actions
            .with_outbound_key(7, Some("/tail"), |key| {
                actions.send_declare_subscriber(10, key)
            })
            .expect("aliased subscriber declare");
        for id in 0..plain_subscribers {
            actions
                .send_declare_subscriber(
                    11 + id,
                    wz_session_core::named_key::NamedKey::literal(&format!("home/s{id}"))
                        .expect("a key"),
                )
                .expect("plain subscriber declare");
        }
        (0..driver.frame_count())
            .map(|i| driver.frame_bytes(i))
            .collect()
    }

    /// The session after a link loss and a re-handshake: the gate is open, nothing of the old peer
    /// is held, and the declarations are in the cache and owed to the new peer.
    fn reopened(actions: &super::SessionLinkActions) {
        actions.reset_for_reopen(actions.kernel_peer());
        actions.enter_established();
    }

    /// The id `actions` names `key`, declared under `id`, by: 0 where it goes whole.
    fn named_id(
        actions: &super::SessionLinkActions,
        key: &str,
        id: wz_session_core::wire_id::ExprId,
    ) -> wz_session_core::wire_id::ExprId {
        actions.named_by(key, id).expect("a key").wire().id()
    }

    /// From the loss of the link to the end of the replay on the next one, a key goes whole and not
    /// by a declaration the new peer may not have been told: before the replay begins, while one
    /// owes a declaration, and for a declaration made meanwhile; each by its id once the replay
    /// ended. CONTROL: the first peer was sent it by its id. Turned red by a table of the
    /// session's declarations read for what the link's peer was told (`LinkKeyexprs::told_space`).
    #[test]
    fn a_key_goes_whole_until_the_replay_told_the_new_peer_its_declaration() {
        for paced in [false, true] {
            let (actions, driver) = crate::test_fixtures::recording_actions();
            paced_fixture_declarations(&actions, &driver, 1);
            assert_eq!(named_id(&actions, "home/base/x", 7), 7, "CONTROL");
            actions.reset_for_reopen(actions.kernel_peer());
            assert_eq!(
                named_id(&actions, "home/base/x", 7),
                0,
                "paced {paced}: the link is gone"
            );
            actions.enter_established();
            assert_eq!(
                named_id(&actions, "home/base/x", 7),
                0,
                "paced {paced}: no replay told the new peer"
            );
            if paced {
                actions.begin_paced_replay();
                assert_eq!(named_id(&actions, "home/base/x", 7), 0, "begun");
                assert_eq!(actions.replay_turn(1).expect("turn").emitted, 1);
                actions
                    .send_declare_keyexpr(8, "home/new")
                    .expect("a declaration made during the replay");
                assert_eq!(named_id(&actions, "home/new", 8), 0, "owed");
                while actions.paced_replay_running() {
                    actions.replay_turn(1).expect("turn");
                }
                assert_eq!(named_id(&actions, "home/new", 8), 8, "told in its turn");
            } else {
                assert_eq!(actions.replay_declarations().expect("replay"), 3);
            }
            assert_eq!(
                named_id(&actions, "home/base/x", 7),
                7,
                "paced {paced}: the replay ended"
            );
        }
    }

    /// A replay names a key by its declaration from the turn that sent it, while entries are still
    /// owed, and a declaration made after a replay that owed nothing is named at once. Turned red
    /// by a replayed declaration the link does not count told (`SessionLinkActions::told_if_sent`).
    #[test]
    fn a_replay_names_each_key_by_its_declaration_from_its_turn() {
        let (actions, driver) = crate::test_fixtures::recording_actions();
        paced_fixture_declarations(&actions, &driver, 1);
        reopened(&actions);
        actions.begin_paced_replay();
        assert_eq!(
            named_id(&actions, "home/base/x", 7),
            0,
            "CONTROL: not sent yet"
        );
        assert_eq!(actions.replay_turn(1).expect("turn").emitted, 1);
        assert!(
            actions.paced_replay_running(),
            "CONTROL: two entries are owed"
        );
        assert_eq!(named_id(&actions, "home/base/x", 7), 7, "told in its turn");

        for paced in [false, true] {
            let (actions, _driver) = crate::test_fixtures::recording_actions();
            reopened(&actions);
            if paced {
                actions.begin_paced_replay();
            } else {
                assert_eq!(actions.replay_declarations().expect("replay"), 0);
            }
            actions.send_declare_keyexpr(7, "home").expect("declared");
            assert_eq!(named_id(&actions, "home/temp", 7), 7, "paced {paced}");
        }
    }

    /// An unpaced replay its link refused is no replay under way, so a declaration after it is sent
    /// as it is made, and its keys go whole, as its peer was not told all of them. Turned red by a
    /// refused replay left running with nothing to turn it (`replay_declarations`).
    #[test]
    fn an_unpaced_replay_that_was_refused_is_left_to_the_next_link() {
        let (actions, driver) = crate::test_fixtures::recording_actions();
        paced_fixture_declarations(&actions, &driver, 1);
        reopened(&actions);
        actions.link.tx.transport_available.close();
        assert!(actions.replay_declarations().is_err(), "CONTROL: refused");
        assert!(!actions.paced_replay_running());
        assert_eq!(named_id(&actions, "home/base/x", 7), 0);
        reopened(&actions);
        assert_eq!(actions.replay_declarations().expect("replay"), 3);
        assert_eq!(named_id(&actions, "home/base/x", 7), 7);
    }

    /// With the policy off nothing is paced, and a paced replay that sends everything in one turn
    /// is that same replay: the bytes of the frames are the unpaced replay's, in its order.
    #[test]
    fn a_paced_replay_in_one_turn_sends_what_the_unpaced_replay_does() {
        let (unpaced, unpaced_driver) = crate::test_fixtures::recording_actions();
        let original = paced_fixture_declarations(&unpaced, &unpaced_driver, 2);
        reopened(&unpaced);
        assert_eq!(unpaced.replay_declarations().expect("replay"), 4);

        let (paced, paced_driver) = crate::test_fixtures::recording_actions();
        paced_fixture_declarations(&paced, &paced_driver, 2);
        reopened(&paced);
        paced.begin_paced_replay();
        assert!(paced.paced_replay_running());
        let turn = paced.replay_turn(usize::MAX).expect("one turn");
        assert_eq!(
            turn,
            wz_session_core::reconnect::ReplayTurn {
                emitted: 4,
                finished: true
            }
        );
        assert!(!paced.paced_replay_running(), "every entry is told");
        for (i, first_sent) in original.iter().enumerate() {
            assert_eq!(
                paced_driver.frame_bytes(4 + i),
                unpaced_driver.frame_bytes(4 + i),
                "replayed frame {i}: paced equals unpaced"
            );
            assert_eq!(&unpaced_driver.frame_bytes(4 + i), first_sent);
        }
    }

    /// A frame the peer sends that holds one `Declare(DeclFinal)` with the given interest id.
    fn final_outcome(
        interest_id: Option<u64>,
    ) -> Vec<wz_session_core::network_message::NetworkMessage> {
        use wz_session_core::network_message::NetworkMessage;
        let declare = wz_codecs::declare::DeclareOwned {
            header: wz_codecs::wire_const::N_MID_DECLARE,
            interest_id: interest_id.into(),
            extensions: Default::default(),
            body: wz_codecs::declare::DeclareOwnedVariant::CodecZenohDeclFinal(
                wz_codecs::lent::DeclFinal::default()
                    .try_into_owned_in::<sce_forge_runtime::codec::Heap>()
                    .expect("DeclFinal::default owns no borrowed data"),
            ),
        };
        vec![NetworkMessage::Declare(Box::new(declare))]
    }

    /// Hands the actions the frame the peer sent, as the inbound dispatch does.
    fn deliver(
        actions: &super::SessionLinkActions,
        outcome: &[wz_session_core::network_message::NetworkMessage],
    ) {
        super::deliver_frame_for_test(outcome, |event| actions.note_declare_finals_in(event));
    }

    /// A session that sent no interest and replays nothing has nothing to wait for.
    #[test]
    fn a_session_with_no_interest_sent_is_synced() {
        let (actions, _driver) = crate::test_fixtures::recording_actions();
        actions
            .send_declare_subscriber(
                10,
                wz_session_core::named_key::NamedKey::literal("home/sub").expect("a key"),
            )
            .expect("declare subscriber");
        assert!(actions.declarations_synced());
    }

    /// An interest that asks for what exists now is answered by a final, and until it arrives the
    /// node is not synced.
    #[test]
    fn a_get_interest_is_waited_for_until_its_final_arrives() {
        let (actions, _driver) = crate::test_fixtures::recording_actions();
        actions
            .send_interest_liveliness_get(14, 0, Some("home/get"))
            .expect("liveliness get interest");
        assert!(!actions.declarations_synced(), "the answer is owed");
        deliver(&actions, &final_outcome(Some(14)));
        assert!(actions.declarations_synced(), "the answer arrived");
    }

    /// A subscriber interest that asks for history is answered by a final; one that asks only for
    /// what is declared later has none, so it is not waited for.
    #[test]
    fn only_an_interest_that_asks_for_what_exists_is_waited_for() {
        let (actions, _driver) = crate::test_fixtures::recording_actions();
        actions
            .send_interest_liveliness_subscriber(13, /*history=*/ false, 0, Some("home/live"))
            .expect("future-only interest");
        assert!(actions.declarations_synced(), "no final is coming");
        actions
            .send_interest_liveliness_subscriber(15, /*history=*/ true, 0, Some("home/hist"))
            .expect("history interest");
        assert!(!actions.declarations_synced(), "the history is owed");
        deliver(&actions, &final_outcome(Some(15)));
        assert!(actions.declarations_synced());
    }

    /// A final answers the interest it names and no other, and one with no interest id is the
    /// peer's own and answers none.
    #[test]
    fn a_final_answers_only_the_interest_it_names() {
        let (actions, _driver) = crate::test_fixtures::recording_actions();
        actions
            .send_interest_liveliness_get(14, 0, Some("home/get"))
            .expect("liveliness get interest");
        deliver(&actions, &final_outcome(Some(99)));
        assert!(!actions.declarations_synced(), "another interest's final");
        deliver(&actions, &final_outcome(None));
        assert!(
            !actions.declarations_synced(),
            "a final that names no interest"
        );
        deliver(&actions, &final_outcome(Some(14)));
        assert!(actions.declarations_synced());
    }

    /// The peer's final of the initial interest is what the `reliable-gap-reconnect` policy waits
    /// for: another interest's final and a final that names none are not it, and a reopen starts
    /// the wait again for the next peer.
    #[test]
    fn the_peers_initial_final_is_noted_and_a_reopen_forgets_it() {
        let (actions, _driver) = crate::test_fixtures::recording_actions();
        assert!(!actions.peer_declarations_final_seen());
        deliver(&actions, &final_outcome(Some(99)));
        deliver(&actions, &final_outcome(None));
        assert!(
            !actions.peer_declarations_final_seen(),
            "neither final is the initial one"
        );
        deliver(
            &actions,
            &final_outcome(Some(wz_session_core::extbound::INITIAL_INTEREST_ID)),
        );
        assert!(actions.peer_declarations_final_seen());
        reopened(&actions);
        assert!(
            !actions.peer_declarations_final_seen(),
            "the next peer has sent none of its declarations"
        );
    }

    /// The node numbers its own interests from the id the peer's initial final carries, so a final
    /// that ended a wait the node was in is its interest's answer and not the peer's.
    #[test]
    fn a_final_that_answers_the_nodes_own_interest_is_not_the_peers_initial_final() {
        let (actions, _driver) = crate::test_fixtures::recording_actions();
        actions
            .send_interest_liveliness_get(
                wz_session_core::extbound::INITIAL_INTEREST_ID,
                0,
                Some("home/get"),
            )
            .expect("liveliness get interest");
        deliver(
            &actions,
            &final_outcome(Some(wz_session_core::extbound::INITIAL_INTEREST_ID)),
        );
        assert!(actions.declarations_synced(), "the node's interest ended");
        assert!(!actions.peer_declarations_final_seen());
        deliver(
            &actions,
            &final_outcome(Some(wz_session_core::extbound::INITIAL_INTEREST_ID)),
        );
        assert!(
            actions.peer_declarations_final_seen(),
            "a final with no wait left to end is the peer's"
        );
    }

    /// A peer that never answers is given up on after the timeout: the node is synced without it.
    #[test]
    fn an_interest_the_peer_never_answers_is_given_up_on_at_the_timeout() {
        let (actions, _driver) = crate::test_fixtures::recording_actions();
        actions
            .send_interest_liveliness_get(14, 0, Some("home/get"))
            .expect("liveliness get interest");
        assert!(!actions.declarations_synced_at(0), "just sent");
        assert!(
            actions.declarations_synced_at(u64::MAX / 2),
            "waited the whole timeout"
        );
    }

    /// A session over the recorder whose snapshot is `limits`, with one interest sent that asks
    /// for what exists, and the session's clock read before and after the send: the interest was
    /// sent between the two.
    fn waiting_on_one_interest(
        limits: wz_session_core::limits::SessionLimits,
    ) -> (Arc<super::SessionLinkActions>, u64, u64) {
        use wz_runtime_core::TimeSource;
        let mut params = wz_runtime_tokio_test_support::fixture_session_init_params();
        params.limits = limits;
        let (actions, _driver) = crate::test_fixtures::recording_actions_with_params(params);
        let before = actions.clock.now_monotonic_ms();
        actions
            .send_interest_liveliness_get(14, 0, Some("home/get"))
            .expect("liveliness get interest");
        let after = actions.clock.now_monotonic_ms();
        (actions, before, after)
    }

    /// `DECLARATION_SYNC_FINAL_TIMEOUT_MS` with nothing stated: an unanswered interest is waited
    /// for until the build's timeout has passed, and given up on from then.
    #[test]
    fn declaration_sync_final_timeout_ms_with_nothing_stated_is_the_builds_timeout() {
        let (actions, before, after) =
            waiting_on_one_interest(wz_session_core::limits::SessionLimits::defaults());
        let timeout = wz_session_core::caps::DECLARATION_SYNC_FINAL_TIMEOUT_MS as u64;
        assert!(
            !actions.declarations_synced_at(before + timeout - 1),
            "waited less than the build's timeout"
        );
        assert!(
            actions.declarations_synced_at(after + timeout),
            "waited the build's timeout"
        );
    }

    /// `DECLARATION_SYNC_FINAL_TIMEOUT_MS` stated as two milliseconds: the session gives the
    /// interest up once two have passed, whatever the build's own timeout is.
    #[test]
    fn declaration_sync_final_timeout_ms_stated_is_the_timeout_the_session_waits() {
        let mut limits = wz_session_core::limits::SessionLimits::defaults();
        if limits.select_declaration_sync_final_timeout_ms(2).is_err() {
            // A build of one value refuses another: there is no other snapshot to hand.
            return;
        }
        let (actions, before, after) = waiting_on_one_interest(limits);
        assert!(
            !actions.declarations_synced_at(before + 1),
            "waited less than the stated timeout"
        );
        assert!(
            actions.declarations_synced_at(after + 2),
            "waited the stated timeout"
        );
    }

    /// An interest the node withdrew is not answered, so it is not waited for.
    #[test]
    fn a_withdrawn_interest_is_not_waited_for() {
        let (actions, _driver) = crate::test_fixtures::recording_actions();
        actions
            .send_interest_liveliness_subscriber(15, /*history=*/ true, 0, Some("home/hist"))
            .expect("history interest");
        assert!(!actions.declarations_synced());
        let _ = actions.send_interest_final(15);
        assert!(actions.declarations_synced());
    }

    /// A replay that is still owed is not synced, and the interests it sends are waited for from
    /// the turn that sends them, not before: the new peer has been asked nothing until then.
    #[test]
    fn a_replay_still_owed_is_not_synced_and_its_interests_are_waited_for_when_sent() {
        let (actions, _driver) = crate::test_fixtures::recording_actions();
        actions
            .send_declare_subscriber(
                10,
                wz_session_core::named_key::NamedKey::literal("home/sub").expect("a key"),
            )
            .expect("declare subscriber");
        actions
            .send_interest_liveliness_get(14, 0, Some("home/get"))
            .expect("liveliness get interest");
        deliver(&actions, &final_outcome(Some(14)));
        assert!(actions.declarations_synced());

        reopened(&actions);
        assert!(actions.declarations_synced(), "nothing begun, nothing owed");
        actions.begin_paced_replay();
        assert!(!actions.declarations_synced(), "the replay is owed");
        assert_eq!(actions.replay_turn(1).expect("turn").emitted, 1);
        assert!(!actions.declarations_synced(), "one entry is still owed");
        assert_eq!(actions.replay_turn(1).expect("turn").emitted, 1);
        assert!(
            !actions.declarations_synced(),
            "the get interest was sent again and its final is awaited"
        );
        deliver(&actions, &final_outcome(Some(14)));
        assert!(actions.declarations_synced());
    }

    /// The generation moves with the set of declarations, which is what makes a wait for a stable
    /// state restart when a declaration is made or withdrawn.
    #[test]
    fn the_declaration_generation_moves_when_a_declaration_is_made_or_withdrawn() {
        let (actions, _driver) = crate::test_fixtures::recording_actions();
        let start = actions.declaration_generation();
        actions
            .send_declare_subscriber(
                10,
                wz_session_core::named_key::NamedKey::literal("home/sub").expect("a key"),
            )
            .expect("declare subscriber");
        let made = actions.declaration_generation();
        assert_ne!(made, start);
        let _ = actions.send_undeclare_subscriber(10);
        assert_ne!(actions.declaration_generation(), made);
    }

    /// A turn sends at most the burst and nothing else is sent between turns.
    #[test]
    fn a_paced_replay_sends_a_burst_a_turn_and_nothing_between() {
        let (actions, driver) = crate::test_fixtures::recording_actions();
        paced_fixture_declarations(&actions, &driver, 3);
        let sent_before = driver.frame_count();
        reopened(&actions);
        actions.begin_paced_replay();
        assert_eq!(driver.frame_count(), sent_before, "beginning sends nothing");

        let mut turns = Vec::new();
        while actions.paced_replay_running() {
            let before = driver.frame_count();
            let turn = actions.replay_turn(2).expect("turn");
            assert_eq!(driver.frame_count() - before, turn.emitted);
            turns.push((turn.emitted, turn.finished));
        }
        assert_eq!(turns, [(2, false), (2, false), (1, true)]);
        let after = driver.frame_count();
        assert_eq!(
            actions.replay_turn(2).expect("a turn with no replay"),
            wz_session_core::reconnect::ReplayTurn {
                emitted: 0,
                finished: true
            }
        );
        assert_eq!(
            driver.frame_count(),
            after,
            "a finished replay sends nothing"
        );
    }

    /// A declaration made while the replay runs is not sent ahead of what it depends on: it is
    /// recorded and goes out in its turn, after the key expression it names, and the peer is told
    /// exactly what an unpaced session that declared the same four things in order would tell it.
    #[test]
    fn a_declaration_made_during_a_paced_replay_is_sent_in_its_turn_after_what_it_depends_on() {
        let (reference, reference_driver) = crate::test_fixtures::recording_actions();
        paced_fixture_declarations(&reference, &reference_driver, 1);
        reference
            .with_outbound_key(7, Some("/new"), |key| {
                reference.send_declare_subscriber(12, key)
            })
            .expect("the same declaration, made with no replay running");
        let expected: Vec<Vec<u8>> = (0..4).map(|i| reference_driver.frame_bytes(i)).collect();

        let (actions, driver) = crate::test_fixtures::recording_actions();
        paced_fixture_declarations(&actions, &driver, 1);
        reopened(&actions);
        actions.begin_paced_replay();
        assert_eq!(actions.replay_turn(1).expect("turn").emitted, 1);
        let before = driver.frame_count();
        actions
            .with_outbound_key(7, Some("/new"), |key| {
                actions.send_declare_subscriber(12, key)
            })
            .expect("a live declaration during the replay succeeds from the caller's side");
        assert_eq!(
            driver.frame_count(),
            before,
            "it is recorded and owed, not sent ahead of what it depends on"
        );
        let turn = actions.replay_turn(10).expect("the rest");
        assert_eq!((turn.emitted, turn.finished), (3, true));
        for (i, want) in expected.iter().enumerate() {
            assert_eq!(
                &driver.frame_bytes(3 + i),
                want,
                "frame {i} of the replay is the reference's, in its order"
            );
        }
    }

    /// The retraction of a declaration the replay has not reached sends nothing: the peer was
    /// never told of it, and a Retract for an id it does not hold would be a protocol error. The
    /// entry is not replayed either.
    #[test]
    fn a_retraction_of_a_declaration_the_replay_has_not_reached_sends_nothing() {
        let (actions, driver) = crate::test_fixtures::recording_actions();
        paced_fixture_declarations(&actions, &driver, 2);
        reopened(&actions);
        actions.begin_paced_replay();
        assert_eq!(actions.replay_turn(1).expect("turn").emitted, 1);
        let before = driver.frame_count();
        // Subscriber 12 is the last entry and has not been told to this peer.
        let _ = actions.send_undeclare_subscriber(12);
        assert_eq!(
            driver.frame_count(),
            before,
            "nothing is sent to retract it"
        );
        assert_eq!(actions.declaration_cache_snapshot().len(), 3);
        let turn = actions.replay_turn(10).expect("the rest");
        assert_eq!(
            (turn.emitted, turn.finished),
            (2, true),
            "key expression, aliased and plain subscriber remain; the retracted one does not"
        );
        assert_eq!(driver.frame_count(), before + 2);
    }

    /// The retraction of a declaration the replay has told is sent: the peer holds it.
    #[test]
    fn a_retraction_of_a_declaration_the_replay_has_told_is_sent() {
        let (actions, driver) = crate::test_fixtures::recording_actions();
        paced_fixture_declarations(&actions, &driver, 2);
        reopened(&actions);
        actions.begin_paced_replay();
        assert_eq!(actions.replay_turn(2).expect("turn").emitted, 2);
        let before = driver.frame_count();
        // Subscriber 10 was told in the turn above.
        let _ = actions.send_undeclare_subscriber(10);
        assert_eq!(driver.frame_count(), before + 1, "the retraction is sent");
        let turn = actions.replay_turn(10).expect("the rest");
        assert_eq!(
            (turn.emitted, turn.finished),
            (2, true),
            "the two plain subscribers still owed are told, once"
        );
    }

    /// A refused send ends the turn with the error and the replay resumes AT the entry it failed
    /// on: the entries that went out are not sent again.
    #[test]
    fn a_refused_turn_resumes_at_the_entry_it_failed_on_and_not_at_the_beginning() {
        let (actions, driver) = crate::test_fixtures::recording_actions();
        let original = paced_fixture_declarations(&actions, &driver, 2);
        reopened(&actions);
        actions.begin_paced_replay();
        assert_eq!(actions.replay_turn(1).expect("turn").emitted, 1);
        // The link goes down again before the second entry.
        actions.link.tx.transport_available.close();
        assert!(
            actions.replay_turn(2).is_err(),
            "the send is refused and the turn says so"
        );
        assert!(actions.paced_replay_running(), "the replay is still owed");
        // The link is established again.
        actions.enter_established();
        let turn = actions.replay_turn(10).expect("the rest");
        assert_eq!(
            (turn.emitted, turn.finished),
            (3, true),
            "entries 1, 2 and 3, and not entry 0 again"
        );
        let first_replayed = original.len();
        for (i, want) in original.iter().enumerate() {
            assert_eq!(
                &driver.frame_bytes(first_replayed + i),
                want,
                "replayed frame {i}, each exactly once and in order"
            );
        }
    }

    /// A reopen that begins a replay while one is running discards it: the new peer holds nothing.
    #[test]
    fn beginning_a_paced_replay_discards_one_that_was_running() {
        let (actions, driver) = crate::test_fixtures::recording_actions();
        paced_fixture_declarations(&actions, &driver, 1);
        reopened(&actions);
        actions.begin_paced_replay();
        assert_eq!(actions.replay_turn(1).expect("turn").emitted, 1);
        reopened(&actions);
        actions.begin_paced_replay();
        let turn = actions.replay_turn(10).expect("a whole replay");
        assert_eq!(
            (turn.emitted, turn.finished),
            (3, true),
            "all three again, from the beginning"
        );
    }

    /// `reset_for_reopen` clears exactly the handshake-scoped state and
    /// preserves the session-scoped state (pico: new `_z_transport_t`,
    /// surviving `_z_session_t`).
    #[test]
    fn reset_for_reopen_clears_handshake_scoped_state_only() {
        let (actions, driver) = crate::test_fixtures::recording_actions();
        actions
            .send_declare_keyexpr(7, "home/base")
            .expect("declare keyexpr");

        // Stamp the handshake-scoped slots the open path would populate, the establishment as
        // the machine's `Established` entry makes it.
        actions.enter_established();
        actions.link.fact_last_inbound_at(|slot| *slot = Some(43));
        actions.fact_inbound_cookie(|slot| *slot = Some(vec![1, 2]));
        actions.fact_remote_peer_zid(|slot| *slot = Some([9; 4].into()));
        #[cfg(feature = "transport-keepalive")]
        actions.link.set_keepalive_armed(true);
        actions
            .link
            .set_close_reason(Some(wz_session_core::close_reason::CloseReason::Generic));
        assert!(actions.is_established());

        actions.reset_for_reopen(actions.kernel_peer());

        assert!(
            !actions.is_established(),
            "reset must drop Established so declare gates hold until re-handshake"
        );
        assert!(
            !actions.handshake_completed(),
            "the replacement transport has completed no handshake"
        );
        assert!(
            !actions.link.lease_armed(),
            "no lease monitor runs over the re-dial window"
        );
        #[cfg(feature = "transport-keepalive")]
        assert!(
            !actions.link.keepalive_armed(),
            "no keepalive worker runs over the re-dial window"
        );
        assert_eq!(
            actions.close_reason(),
            None,
            "the replaced transport's close reason must not be read as the new one's"
        );
        assert!(actions.link.fact_last_inbound_at(|slot| slot.is_none()));
        assert!(actions.fact_inbound_cookie(|slot| slot.is_none()));
        assert!(actions.fact_remote_peer_zid(|slot| slot.is_none()));
        // Session-scoped survivors.
        assert_eq!(
            actions.resolve_outbound_mapping(7).as_deref(),
            Some("home/base"),
            "outbound mapping table survives the reset (replay re-declares it \
             to the PEER; local resolution never lapsed)"
        );
        assert_eq!(
            actions.declaration_cache_snapshot().len(),
            1,
            "the declaration cache IS the replay source — must survive"
        );
        // SN re-seed: the next emitted frame repeats the initial SN. The
        // probe send happens post-re-handshake in production, so the link is
        // established again first, through the door a session takes.
        actions.enter_established();
        let pre_reset_first_frame = driver.frame_bytes(0);
        actions
            .send_push_literal("home/x", b"p", true)
            .expect("post-reset push");
        let post = driver.frame_bytes(driver.frame_count() - 1);
        assert_eq!(
            post[1], pre_reset_first_frame[1],
            "post-reset frame must restart at params.initial_sn (1-byte VLE \
             SN at offset 1 for the fixture params)"
        );
    }

    /// R2566 — the authenticated principal reaches SESSION state, and does not
    /// outlive the handshake that earned it.
    ///
    /// The clearing half is the one worth a test rather than a comment. The
    /// `auth` dispatch persists across `reset_for_reopen` (its methods keep
    /// their configured credentials), so had the identity been cached beside the
    /// method that learned it, a re-dial would have left the previous principal
    /// readable through a handshake that never happened — an ACL subject
    /// answering for a session that had not authenticated. Keeping the slot out
    /// here, cleared with the rest of the per-handshake state, is what makes
    /// that unreachable, and this pins it.
    #[cfg(feature = "session-extauth")]
    #[test]
    fn an_authenticated_identity_reaches_session_state_and_is_handshake_scoped() {
        use wz_session_core::auth_dispatch::AuthIdentity;

        let params = wz_runtime_tokio_test_support::fixture_session_init_params();
        let (actions, _driver) = crate::test_fixtures::recording_actions_with_params(params);

        // Nobody is authenticated before a handshake says so.
        assert_eq!(
            actions.peer_auth_id(),
            None,
            "no principal before the handshake"
        );

        actions.set_peer_auth_id(Some(AuthIdentity(b"alice".to_vec())));
        assert_eq!(
            actions.peer_auth_id(),
            Some(AuthIdentity(b"alice".to_vec())),
            "the accept stage's output must be readable as session state"
        );

        // A re-handshake window must not be able to read the previous principal.
        //
        // R2566 — gated, because `reset_for_reopen`'s ENTIRE body is
        // `#[cfg(feature = "session-reconnect")]`: without that feature it is a
        // no-op, so this assertion would fail for a reason that has nothing to
        // do with the identity slot. The set/read/clear arms above hold in both
        // configurations and stay ungated, so narrowing this one costs no
        // coverage where the behaviour exists.
        #[cfg(feature = "session-reconnect")]
        {
            actions.reset_for_reopen(actions.kernel_peer());
            assert_eq!(
                actions.peer_auth_id(),
                None,
                "an identity must not survive reset_for_reopen"
            );
        }

        // And a stage that authenticates nobody CLEARS rather than leaves the
        // old value standing -- which is why the setter takes an Option.
        actions.set_peer_auth_id(Some(AuthIdentity(b"bob".to_vec())));
        actions.set_peer_auth_id(None);
        assert_eq!(
            actions.peer_auth_id(),
            None,
            "None must overwrite, not skip"
        );
    }

    /// R311y211 — reconnect×multilink coherence: with the y205
    /// `transport-multilink` × `session-reconnect` compile_error removed,
    /// `reset_for_reopen` must PRESERVE the shared outbound SN while a link is
    /// live (a surviving aggregate member keeps its per-channel gate mid-
    /// stream — resetting it would corrupt the survivor) and re-seed it only
    /// once the aggregate is empty (the single-link / fresh-rebuild path). This
    /// pins the runtime invariant that replaced the compile-time XOR.
    #[cfg(all(feature = "transport-multilink", feature = "session-reconnect"))]
    #[test]
    fn reset_for_reopen_preserves_shared_sn_while_a_link_is_live() {
        let mask = wz_session_core::sn::mask_from_res(0x02);
        let mut params = wz_runtime_tokio_test_support::fixture_session_init_params();
        params.initial_sn = 42;
        let (actions, _driver) = crate::test_fixtures::recording_actions_with_params(params);

        // Register the bundle's own link into the aggregation set and mark it
        // live -> a surviving aggregate member (`live_link_count() == 1`).
        actions.register_first_link(actions.link.clone());
        actions.enter_established();
        assert_eq!(actions.live_link_count(), 1);

        // Advance the shared outbound SN mid-stream: 42, 43, 44 -> counter 45.
        assert_eq!(
            actions.next_outbound_frame_sn(wz_session_core::qos::Priority::DEFAULT, true, mask),
            42
        );
        assert_eq!(
            actions.next_outbound_frame_sn(wz_session_core::qos::Priority::DEFAULT, true, mask),
            43
        );
        assert_eq!(
            actions.next_outbound_frame_sn(wz_session_core::qos::Priority::DEFAULT, true, mask),
            44
        );

        // GUARD: a reset while a link is live is a no-op on the shared core ->
        // the SN continues from 45 (NOT re-seeded to 42) and the link stays
        // live (the F2 gate is not closed).
        actions.reset_for_reopen(actions.kernel_peer());
        assert_eq!(
            actions.live_link_count(),
            1,
            "the survivor stays live across a guarded reset"
        );
        assert_eq!(
            actions.next_outbound_frame_sn(wz_session_core::qos::Priority::DEFAULT, true, mask),
            45,
            "a live-link reset must PRESERVE the shared outbound SN (guard no-op)"
        );

        // The aggregate collapses: `del_link` empties the set. A subsequent
        // reset IS the legal fresh-rebuild path and DOES re-seed the SN.
        assert_eq!(actions.del_link(&actions.link), 0);
        assert_eq!(actions.live_link_count(), 0);
        actions.reset_for_reopen(actions.kernel_peer());
        assert_eq!(
            actions.next_outbound_frame_sn(wz_session_core::qos::Priority::DEFAULT, true, mask),
            42,
            "with the aggregate empty the reset re-seeds the SN (fresh-rebuild)"
        );
    }

    /// A reconnect's placement moves every send to the link placed: a declaration made before it
    /// lands on the first link, one made after on the next, and the first is let go of by the
    /// session. Turned red by a send that resolves anything but the generation the placement
    /// moved the session's row to.
    #[test]
    fn a_placed_link_takes_every_send_after_a_reconnect() {
        let first = crate::test_fixtures::recording_driver();
        let second = crate::test_fixtures::recording_driver();
        let actions = crate::test_fixtures::recording_actions_with_driver(first.clone());
        actions
            .send_declare_keyexpr(7, "home/base")
            .expect("declare over the first link");
        assert_eq!(first.frame_count(), 1, "the first link takes the send");

        actions.reset_for_reopen(actions.kernel_peer());
        assert!(
            super::place_next_link(&actions, second.clone()).is_ok(),
            "no send holds the first link"
        );
        actions.enter_established();
        actions
            .send_declare_subscriber(
                10,
                wz_session_core::named_key::NamedKey::literal("home/sub").expect("a key"),
            )
            .expect("declare after the placement");
        assert_eq!(
            first.frame_count(),
            1,
            "the link placed before takes nothing more"
        );
        assert_eq!(second.frame_count(), 1, "the link placed takes the send");
        assert_eq!(
            Arc::strong_count(&first),
            1,
            "the session let the first link go"
        );
    }
}

/// R311kj — the wire never carries the internal `batch_size = 0`
/// "unset" sentinel: `encode_init` advertises
/// `SessionInitParams::effective_batch_size()` (65535 when unset). A
/// zenoh-pico peer ADOPTS a literal 0 (unicast/transport.c:135-136) and
/// sizes a 0-byte TX wbuf from it (transport.c:47-49), so emitting 0
/// bricks interop — the R311kd zero-sentinel only patched the wz<->wz
/// MTU consult; this pins the wire emission itself.
#[cfg(all(test, feature = "codec-init-body"))]
mod init_advertisement_tests {
    use super::parse_inbound;
    use wz_runtime_tokio_test_support::fixture_session_init_params;
    use wz_session_core::handshake_encode::encode_init;
    use wz_session_core::inbound::InboundFrame;

    #[test]
    fn unset_batch_size_advertises_wire_ceiling_not_zero() {
        let params = fixture_session_init_params(); // batch_size: 0 (unset)
        let wire = encode_init(&params, /*is_ack=*/ false, &[], None).expect("encode InitSyn");
        let InboundFrame::Init { body, .. } = parse_inbound(&wire).expect("parse own InitSyn")
        else {
            panic!("encoded InitSyn must parse as Init");
        };
        assert_eq!(
            body.s.map(|s| s.batch_size),
            Some(65535),
            "the internal 0 sentinel must never reach the wire"
        );

        // A configured value passes through verbatim.
        let mut params = fixture_session_init_params();
        params.batch_size = 1024;
        let wire = encode_init(&params, false, &[], None).expect("encode InitSyn");
        let InboundFrame::Init { body, .. } = parse_inbound(&wire).expect("parse own InitSyn")
        else {
            panic!("encoded InitSyn must parse as Init");
        };
        assert_eq!(body.s.map(|s| s.batch_size), Some(1024));
    }

    /// The width a session's parameters carry is the width its InitSyn offers, for each of the
    /// four, with the request-id half of the byte left alone: what
    /// `transport/link/tx/sequence_number_resolution` reaches is this field, and before the key
    /// was read only the 32-bit code was ever put on the wire. The 32-bit width, beside the
    /// 32-bit request id and the default batch, is offered by leaving the sizes out (S clear),
    /// as both upstreams write an Init (`commons/zenoh-codec/src/transport/init.rs` @
    /// `if resolution != &Resolution::default() || batch_size != &batch_size::UNICAST {`, and
    /// `vendor/zenoh-pico/src/protocol/definitions/transport.c` @
    /// `if ((msg._body._init._batch_size != _Z_DEFAULT_UNICAST_BATCH_SIZE) ||`); every other
    /// width is written.
    #[test]
    fn an_initsyn_offers_each_width_its_params_carry() {
        let bits32 = crate::policy::SnResolution::Bits32.wire_code();
        for code in 0..=3u8 {
            let mut params = fixture_session_init_params();
            params.seq_num_res = crate::policy::SnResolution::from_wire_code(code);
            params.req_id_res = bits32;
            let wire = encode_init(&params, false, &[], None).expect("encode InitSyn");
            let InboundFrame::Init { body, .. } = parse_inbound(&wire).expect("parse own InitSyn")
            else {
                panic!("encoded InitSyn must parse as Init");
            };
            match body.s {
                None => assert_eq!(code, bits32, "only the default width leaves the sizes out"),
                Some(s) => {
                    assert_ne!(code, bits32, "the default width is not written");
                    assert_eq!(s.sn_res & 0x03, code, "the frame SN width");
                    assert_eq!(s.sn_res >> 2, bits32, "the request-id width is not moved");
                }
            }
        }
    }

    /// The batch a session advertises is capped by the largest frame its link
    /// receives, as zenoh caps it
    /// (`io/zenoh-transport/src/unicast/establishment/open.rs` @
    /// `.min(link_unicast.config.batch.mtu)`): a node
    /// configured for 1024 whose link takes 256 says 256 in its InitSyn and its
    /// InitAck, refuses (under zenoh-pico's rule) an InitAck that enlarges the 256
    /// it sent, and sends to the same 256. Before the cap the InitSyn said 1024 and a peer that
    /// believed it sent batches the node could not receive.
    #[test]
    fn the_advertised_batch_is_capped_by_what_the_link_receives() {
        use super::{
            new_session_actions, BoxedLinkDriver, ExtChainRole, LinkSendOutcome, PeerInitCaps,
            WiderInitAckBatch,
        };
        use crate::runtime_impl::TokioTime;
        use crate::Reliability;
        use std::sync::Arc;

        const RX_CAPACITY: u16 = 256;
        struct SmallSlots;
        impl BoxedLinkDriver for SmallSlots {
            fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
                LinkSendOutcome::Sent
            }
            fn open_blocking(&self) {}
            fn close(&self, _: wz_session_core::link::CloseWait) {}
            fn link_rx_capacity(&self) -> usize {
                usize::from(RX_CAPACITY)
            }
        }

        let mut params = fixture_session_init_params();
        params.batch_size = 1024;
        // zenoh-pico's rule, under which a wider InitAck batch is refused, so the last two
        // assertions read which size the refusal is measured against.
        params.link_rx.wider_init_ack_batch = WiderInitAckBatch::Refuse;
        let actions = new_session_actions(Arc::new(SmallSlots), params, TokioTime::new())
            .expect("the heap has room");
        let advertised = |is_ack: bool, role: ExtChainRole| {
            let wire = actions
                .encode_init_with_role(is_ack, None, role)
                .expect("encode Init");
            let InboundFrame::Init { body, .. } = parse_inbound(&wire).expect("parse own Init")
            else {
                panic!("an encoded Init must parse as Init");
            };
            body.s.map(|s| s.batch_size)
        };

        assert_eq!(actions.own_batch_advertisement(), RX_CAPACITY);
        assert_eq!(
            advertised(false, ExtChainRole::InitSyn),
            Some(RX_CAPACITY),
            "the InitSyn must not invite batches the link cannot receive"
        );
        assert_eq!(
            advertised(true, ExtChainRole::InitAck),
            Some(RX_CAPACITY),
            "an InitAck with no InitSyn parsed says the own, capped, size"
        );

        actions.set_peer_init_caps(Some(PeerInitCaps {
            seq_num_res: 0,
            req_id_res: 0,
            batch_size: 65535,
        }));
        assert_eq!(advertised(true, ExtChainRole::InitAck), Some(RX_CAPACITY));
        assert_eq!(actions.init_ack_params().batch_size, RX_CAPACITY);
        assert_eq!(actions.negotiated_batch_mtu(), usize::from(RX_CAPACITY));

        // The initiator holds a reply to what its InitSyn carried, not to the
        // configured size the wire never saw.
        assert!(actions.init_ack_caps_acceptable(Some(0), Some(RX_CAPACITY)));
        assert!(!actions.init_ack_caps_acceptable(Some(0), Some(RX_CAPACITY + 1)));
    }
}
