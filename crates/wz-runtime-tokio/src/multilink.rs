// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y205 (transport-multilink IMPL-1) — the AP-side ephemeral-RSA glue for
//! the §5.1 multi-link aggregation feature: the process-wide ephemeral keypair
//! plus the open / accept [`MultiLinkDispatch`] constructors.
//!
//! # Why the crypto lives here
//!
//! The 0x4 multilink handshake is the SAME mutual RSA challenge-response as the
//! pubkey auth method, and `rsa` requires std — so the concrete
//! [`PubKeyMethod`] (`wz_auth::pubkey`) is built only where std is,
//! not in the no_std session kernel. The kernel holds only the rsa-free
//! [`MultiLinkDispatch`] (the 0x4 envelope + the single-method driver); this
//! module INJECTS the concrete method into it, the wz analogue of zenoh's
//! `MultiLink::make` building an `AuthPubKey` and handing it to `MultiLinkFsm`.
//!
//! # Ephemeral, process-wide
//!
//! zenoh mints a fresh `KEY_SIZE = 512` RSA key inside each `MultiLink::make`
//! (`unicast/establishment/ext/multilink.rs`); wz mints ONE per process (the
//! node's aggregation identity, not a per-session secret) via a [`OnceLock`], so
//! every link this node opens / accepts presents a stable ephemeral pubkey — the
//! key by which a second link is bound to the same logical session (the
//! config-equality gate is IMPL-2). The responder disables key lookup
//! (`None` = accept any initiator key), mirroring zenoh's
//! `MultiLink::make` `auth.disable_lookup()`.
//!
//! # Scope
//!
//! IMPL-1 provides the keypair + the two dispatch constructors ONLY; they are
//! NOT yet wired into the live Init / Open establishment path (that transplant,
//! plus the `MultiLinkSink` aggregation core and the add-link decision, is
//! IMPL-2). Two links joined over the 0x4 exchange with real keys are the
//! cooperative engine's tests (wz-capi-coop `tests::multilink_join`).

use std::sync::Arc;
use std::sync::OnceLock;

use wz_auth::pubkey::rsa::RsaPrivateKey;

use wz_auth::pubkey::{generate_keypair, PubKeyMethod};
use wz_session_core::extmultilink::MultiLinkDispatch;

use crate::session_glue::SessionLinkActions;

/// The process-wide ephemeral RSA-512 multilink identity, minted once.
static MULTILINK_KEYPAIR: OnceLock<RsaPrivateKey> = OnceLock::new();

/// The RSA key size zenoh's multilink uses (`KEY_SIZE` in
/// `unicast/establishment/ext/multilink.rs`). Ephemeral + AP-only; the wire is
/// key-size-agnostic, so this stays byte-compatible with a zenohd peer that
/// mints its own 512-bit multilink key.
const MULTILINK_KEY_SIZE: usize = 512;

/// The process-wide ephemeral RSA-512 multilink keypair, minting it from OS
/// entropy on first access. Stable for the process lifetime: it is the node's
/// multi-link aggregation identity (the pubkey a peer's second link is matched
/// against), not a per-session secret.
///
/// # Panics
///
/// If RSA key generation fails (OS entropy unavailable) — an unrecoverable
/// environment fault at node bring-up, the wz analogue of zenoh's `?` in
/// `MultiLink::make`. It is drawn once, before any link is dialed.
pub fn multilink_keypair() -> &'static RsaPrivateKey {
    MULTILINK_KEYPAIR.get_or_init(|| {
        generate_keypair(MULTILINK_KEY_SIZE)
            .expect("ephemeral multilink RSA-512 keypair generation")
    })
}

/// Build the OPEN-side (initiator) [`MultiLinkDispatch`] over this node's
/// ephemeral keypair — it offers the node's pubkey on InitSyn and proves
/// possession by decrypting + relaying the responder's challenge. The wz mirror
/// of zenoh's `MultiLink::open` driving `pubkey::StateOpen`.
pub fn open_multilink_dispatch() -> MultiLinkDispatch {
    MultiLinkDispatch::new(Box::new(PubKeyMethod::initiator(
        multilink_keypair().clone(),
    )))
}

/// Build the ACCEPT-side (responder) [`MultiLinkDispatch`] over this node's
/// ephemeral keypair, with key lookup DISABLED (`None` = accept any initiator
/// key — zenoh's `MultiLink::make` `auth.disable_lookup()`). It challenges the
/// initiator and captures its ephemeral pubkey (the key IMPL-2 binds a second
/// link to the logical session by).
pub fn accept_multilink_dispatch() -> MultiLinkDispatch {
    MultiLinkDispatch::new(Box::new(PubKeyMethod::responder(
        multilink_keypair().clone(),
        None,
    )))
}

/// R311y205 (transport-multilink IMPL-2b-iii) — the outcome of aggregating a
/// SECOND (or later) established link into a `primary` link's logical session
/// (the multilink JOIN decision).
pub enum JoinOutcome {
    /// The link aggregated: drive its steady state with this "joined" actions
    /// handle — the transplant, re-homing the secondary link's `LinkState` onto
    /// the primary's SHARED `SessionCore` (so its RX admits against the shared
    /// per-channel rx-SN gate and its sends route across the shared link set),
    /// while keeping the secondary's own per-link lease / F2 state. No new
    /// forwarder face is registered; the link shares the primary's face.
    Joined(Arc<SessionLinkActions>),
    /// Rejected — the second link's captured ephemeral pubkey did NOT byte-match
    /// the session's bound identity (config-equality failure). An INVALID
    /// (0x02) link-only close was emitted on the secondary's own link.
    InvalidPubkey,
    /// Rejected — the session already holds `max_links` links. A MAX_LINKS
    /// (0x04) link-only close was emitted on the secondary's own link.
    OverLimit,
    /// Rejected — the runtime had no room for the joined binding
    /// ([`wz_session_core::link::HeapRefused`]). A GENERIC link-only close was emitted on the
    /// secondary's own link, and the session's link set is as it was.
    HeapRefused,
}

/// Emit the aggregation-reject link-only close on `secondary`'s own link, when
/// the close codec is present. A no-op stub otherwise (signature-stable).
fn reject_link(secondary: &Arc<SessionLinkActions>, reason: u8) {
    #[cfg(feature = "codec-close")]
    secondary.send_link_close(reason);
    #[cfg(not(feature = "codec-close"))]
    let _ = (secondary, reason);
}

/// R311y205 (transport-multilink IMPL-2b-iii) — the multilink JOIN: aggregate the
/// established `secondary` link into `primary`'s logical session. This is the wz
/// analogue of zenoh's `init_existing_transport_unicast` add-link path, and the
/// reusable core both a wz↔wz e2e and the accept-loop `Step::Opened` add-link
/// decision drive.
///
/// Steps (MF-D order — GATE before any mutation): (1) config-equality on the
/// captured ephemeral pubkey FIRST, minting the [`PubkeyBound`] witness (INVALID
/// reject on mismatch/absence) so a mismatched link is unrepresentable as an
/// `add_link` argument AND a rejected link leaves the primary's single-link send
/// path completely untouched (no `register_first_link` side effect); (2) register
/// the primary's OWN link into the shared set (idempotent — link 1 was driving
/// single-link until now); (3) enforce `max_links` room (MAX_LINKS reject when
/// full); (4) on success attach the secondary's `LinkState` to the shared core
/// and return the transplant handle. The caller drives the returned handle in
/// place of the secondary's own actions (whose throwaway `SessionCore` is then
/// discarded).
///
/// [`PubkeyBound`]: wz_session_core::session_actions::PubkeyBound
pub fn join_link(
    primary: &Arc<SessionLinkActions>,
    secondary: &Arc<SessionLinkActions>,
    max_links: usize,
) -> JoinOutcome {
    use wz_session_core::extmultilink::{CLOSE_REASON_INVALID, CLOSE_REASON_MAX_LINKS};

    // (1) config-equality gate FIRST (MF-D) — mint the PubkeyBound witness on the
    // captured ephemeral multilink pubkey BEFORE mutating the primary's link set,
    // so a REJECTED link (mismatched or uncaptured pubkey) leaves the primary's
    // single-link send path untouched (`register_first_link` is not reached).
    let candidate = match secondary.multilink_pubkey() {
        Some(k) => k,
        None => {
            reject_link(secondary, CLOSE_REASON_INVALID);
            return JoinOutcome::InvalidPubkey;
        }
    };
    let bound = match primary.authorize_link(&candidate) {
        Some(b) => b,
        None => {
            reject_link(secondary, CLOSE_REASON_INVALID);
            return JoinOutcome::InvalidPubkey;
        }
    };

    // (2) the primary's own link joins the aggregation set (idempotent) — only
    // now that the gate has passed.
    primary.register_first_link(primary.link.clone());

    // (3) max_links room — the primary's registered link counts toward the limit.
    if primary.link_count() >= max_links {
        reject_link(secondary, CLOSE_REASON_MAX_LINKS);
        return JoinOutcome::OverLimit;
    }

    // (4) the transplant handle bound to the shared core, made before the secondary's
    // LinkState joins the core's link set, so a binding the runtime has no room for leaves
    // the set as it was. R2952 — through the runtime's `wrap_actions`, so the joined binding
    // gets the same block-first hand-off the first one did.
    let Ok(joined) = SessionLinkActions::<crate::runtime_impl::TokioRuntime>::joined(
        primary.core.clone(),
        secondary.link.clone(),
    ) else {
        reject_link(
            secondary,
            wz_session_core::close_reason::CloseReason::Generic as u8,
        );
        return JoinOutcome::HeapRefused;
    };
    primary.add_link(secondary.link.clone(), bound);
    JoinOutcome::Joined(joined)
}
