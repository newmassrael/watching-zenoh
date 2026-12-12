// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! chunk-5 — runtime-agnostic `SessionLinkActions` bundle + the
//! `SessionActionsBinding` newtype that carries the engine-free
//! `SessionFsmUnicastActions` trait impl.
//!
//! Hoisted verbatim from `wz-runtime-tokio::session_glue` (the AP shell)
//! so the lwIP MCU profile composes the same session machinery without
//! std / tokio. The struct + every inherent impl (the `new_generic`
//! constructor body, the action / accessor methods, the accept-side
//! admission guards) live here because an inherent impl must sit in the
//! type's defining crate; only the concrete `R = TokioRuntime` `new`
//! wrapper (`new_session_actions`) and the `Engine`-bound
//! `new_session_engine` factory stay AP-side (they name tokio /
//! sce-rust-runtime types).
//!
//! `R: SessionRuntime` threads the per-profile mutex + link-sink storage
//! (Stage 2b/2c); `T: TimeSource` the monotonic clock. The wire-emit
//! action bodies stay gated on their codec / handshake-role feature —
//! cfg-off is a documented no-emit no-op, not a build error.

#[cfg(feature = "alloc")]
use alloc::string::{String, ToString};
#[cfg(feature = "alloc")]
use alloc::vec::Vec;

// The `no_std` (MCU) profile's words: the 64-bit one of `atomic64` (the core's, or one critical
// section an access on a core with no 64-bit atomic), and portable-atomic's 32-bit one for a core
// with no compare-and-swap. The host profiles take the core's.
#[cfg(feature = "no_std")]
use crate::atomic64::AtomicU64;
use core::ops::Deref;
#[cfg(not(feature = "no_std"))]
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};
#[cfg(feature = "no_std")]
use portable_atomic::{AtomicU32, Ordering};
// The link's sync bits are set with `fetch_or`, a read-modify-write a core without compare-and-swap
// (a Cortex-M0) does not have natively, so a `no_std` build takes portable-atomic's, as above.
#[cfg(all(feature = "alloc", not(feature = "no_std")))]
use core::sync::atomic::AtomicU8;
#[cfg(all(feature = "alloc", feature = "no_std"))]
use portable_atomic::AtomicU8;

/// Take the next id of a `u32` id space whose counter is `counter`, or `None` once every id has
/// been taken. The counter is a `u64` so that it can stand one past `u32::MAX` and stay there:
/// an id space that wrapped would hand out an id a live declaration may still hold.
fn take_u32_id(counter: &AtomicU64) -> Option<u32> {
    crate::wire_id::u32_id_taken(counter.try_update(
        Ordering::Relaxed,
        Ordering::Relaxed,
        crate::wire_id::next_u32_id,
    ))
}

/// Take the next Interest id from `counter`, below the snapshots' ids
/// ([`crate::wire_id::SNAPSHOT_INTERESTS`]): `None` once those below are spent, the counter left
/// where it stands.
fn take_interest_id(counter: &AtomicU64) -> Option<crate::wire_id::InterestId> {
    crate::wire_id::u32_id_taken(counter.try_update(
        Ordering::Relaxed,
        Ordering::Relaxed,
        crate::wire_id::next_interest_id,
    ))
}

#[cfg(feature = "shared-application-half")]
use crate::entity_ids::NodeIds;

#[cfg(test)]
mod take_u32_id_tests {
    use super::*;

    #[test]
    fn a_u32_id_space_hands_out_its_last_id_and_then_nothing() {
        let counter = AtomicU64::new(u64::from(u32::MAX) - 1);
        assert_eq!(take_u32_id(&counter), Some(u32::MAX - 1));
        assert_eq!(take_u32_id(&counter), Some(u32::MAX));
        assert_eq!(take_u32_id(&counter), None);
        assert_eq!(take_u32_id(&counter), None, "a spent space stays spent");
        assert_eq!(counter.load(Ordering::Relaxed), u64::from(u32::MAX) + 1);
    }

    #[test]
    fn a_u32_id_space_counts_up_from_where_it_starts() {
        let counter = AtomicU64::new(1);
        assert_eq!(take_u32_id(&counter), Some(1));
        assert_eq!(take_u32_id(&counter), Some(2));
    }

    /// On one link, every Interest id the link's counter hands out lies below the snapshots' ids
    /// and every snapshot's lies in them, so a subscriber's Interest and a snapshot never share one;
    /// the counter hands out the last id below and then refuses, staying spent, and refuses a
    /// counter already in the snapshots' range. Red on an `alloc_next_interest_id` that takes
    /// through `take_u32_id`, which hands out `SNAPSHOT_INTERESTS` next.
    #[test]
    fn a_links_interests_and_its_snapshots_never_share_an_id() {
        use crate::wire_id::{request_id_at, snapshot_interest_id, SNAPSHOT_INTERESTS};
        let counter = AtomicU64::new(0);
        let first = take_interest_id(&counter).expect("the first id");
        counter.store(u64::from(SNAPSHOT_INTERESTS) - 1, Ordering::Relaxed);
        let last = take_interest_id(&counter).expect("the last id below the snapshots'");
        assert_eq!((first, last), (0, SNAPSHOT_INTERESTS - 1));
        assert_eq!(
            take_interest_id(&counter),
            None,
            "the snapshots' range is refused"
        );
        assert_eq!(take_interest_id(&counter), None, "and stays refused");
        assert_eq!(
            counter.load(Ordering::Relaxed),
            u64::from(SNAPSHOT_INTERESTS)
        );
        for rid in [0, request_id_at(1, 0), last, u32::MAX] {
            let snapshot = snapshot_interest_id(rid);
            assert!(snapshot != first && snapshot != last, "rid {rid:#x}");
        }
        counter.store(u64::from(u32::MAX), Ordering::Relaxed);
        assert_eq!(
            take_interest_id(&counter),
            None,
            "no id of the range is handed"
        );
    }
}

// R311y215 — Priority threads through the Frame SN mint / conduit select and
// the ext_qos wire. A cheap Copy value type from the unconditional `qos`
// module, so it is always in scope even when `transport-qos` does not compile
// (a non-qos build's one conduit ignores it — no cfg-skew on the
// mint/dispatch signatures).
use crate::qos::Priority;
#[cfg(wz_data_send)]
// `size_hint` is named by its path at each send: its senders' gates differ from this union.
use crate::transport_tx::{Conduit, SizeHint};

// R2763 — the §2.5 entropy port, held by the bundle so the acceptor can draw a
// fresh cookie nonce per handshake. Unconditional, like the `cookie_nonce`
// slot it refreshes: every build that carries the accept path carries it.
use crate::entropy::EntropySource;

// CodecError is the return type of `encode_init_with_role` /
// `encode_open_with_role` only; gate it on those encoders' codecs so a
// consumer-plane-only subset (no handshake-body codec) does not see it unused.
#[cfg(all(
    feature = "alloc",
    any(feature = "codec-init-body", feature = "codec-open-body")
))]
use sce_forge_runtime::codec::CodecError;
use wz_runtime_core::TimeSource;

// R311y536 — the same union as its ONE consumer, `send_declare`'s signature.
// `dispatch_declare` names the type through its full path, so this import
// serves exactly one item and must carry exactly that item's gate; carrying a
// narrower one is what turned a `declare-subscriber`-without-`liveliness-token`
// build into E0425 the moment the method's own gate was widened.
#[cfg(all(
    any(feature = "liveliness-token", feature = "declare-subscriber"),
    feature = "alloc"
))]
use crate::transport_profile::owned::DeclareOwned;
use crate::transport_profile::ExtEntryOwned;
#[cfg(all(feature = "codec-response", feature = "alloc"))]
use crate::wire::ResponseOwned;

use crate::action_trace::ActionTrace;
use crate::close_reason::CloseReason;
#[cfg(wz_ext_chains)]
use crate::ext_chain::ExtChainBuf;
// The union of its readers' gates: the lend-only control sends (`holds_answer`,
// `send_init_lent`, `send_open_lent`), the owned encoders (`encode_init_with_role`,
// `encode_open_with_role`) and the staged chains (`ext_chain_slot`, gated as
// `ExtChainBuf` is above). A lend-only, fixed-storage build that writes no handshake
// body reads none of them.
#[cfg(any(
    all(
        feature = "tx-lend-only",
        any(feature = "codec-init-body", feature = "codec-open-body"),
        any(feature = "session-unicast-open", feature = "session-unicast-accept")
    ),
    all(
        feature = "alloc",
        any(feature = "codec-init-body", feature = "codec-open-body")
    ),
    wz_ext_chains
))]
use crate::ext_chain_role::ExtChainRole;
use crate::link::{BoxedLinkDriver, SessionRuntime};
#[cfg(not(feature = "session-slot"))]
use crate::link::{HeapRefused, ShareValues, WrapsActions};
use crate::peer_init_caps::PeerInitCaps;
// A4 — the CachedDeclaration / ReplayDeclarationsError types stay ungated
// (the reconnect module rides this module's own alloc+session-unicast gate)
// so the signature-stable `replay_declarations` / `declaration_cache_snapshot`
// surface keeps its types when `session-reconnect` is off (R311g1).
#[cfg(feature = "session-reconnect")]
use crate::declaration_sync::DeclarationSync;
#[cfg(feature = "routing-namespace")]
use crate::keyexpr_prefix::OwnedNonWildKeyExpr;
#[cfg(feature = "routing-namespace")]
use crate::namespace::NamespaceIngress;
#[cfg(feature = "alloc")]
use crate::reconnect::{CachedDeclaration, ReplayDeclarationsError, ReplayTurn};
#[cfg(feature = "session-reconnect")]
use crate::reconnect::{DeclarationCache, Retraction};
#[cfg(feature = "session-reconnect")]
use crate::replay_cursor::Insertion;
use crate::response_sink::{DeclareReplySink, LivelinessGetPrune, ResponseSink};
// R311y739 — this bundle answers for the session's own declarations (`own_keyexprs`), so it IS
// the `M=0` id space an inbound resolver consults.
use crate::send_declare_error::SendDeclareError;
use crate::send_wire_error::SendWireError;
use crate::session_fsm_unicast::SessionFsmUnicastActions as SessionFsmUnicastActionsTrait;
use crate::session_init_params::{SessionBytes, SessionInitParams, SessionZid, COOKIE_MAX};
// R2769 — the accept cookie replaced the bare tag at both ends, so the mint
// reaches for the carrier's encoder here and the verify names
// `decode_accept_cookie` at its own site.
#[cfg(all(
    feature = "codec-init-body",
    feature = "session-unicast-accept",
    feature = "accept-cookie",
    not(feature = "tx-lend-only")
))]
use crate::accept_cookie::encode_accept_cookie;
use crate::wireexpr_resolve::OwnMappingSpace;

// inbound parse (handle_inbound)
use crate::inbound::InboundFrame;
use crate::parse_error::InboundParseError;

// metadata carriers for the *_with_meta action methods. Codec-agnostic on
// purpose: `send_push_with_meta_*` / `send_request_query_with_meta` are
// signature-stable (R311j) across every codec subset — only their bodies are
// codec-gated. They are heap-profile methods (the carriers own a `Vec` and a
// `String`), so the import and the methods share the `alloc` gate.
#[cfg(feature = "alloc")]
use crate::metadata::{PushMetadata, QueryMetadata};

// handshake encoders consumed by the wire-emit action bodies
// (`encode_close` is the heap form the lend-only profile replaces with
// `encode_close_into` over a lent slot, so it is named only where it is called.)
#[cfg(all(feature = "codec-close", not(feature = "tx-lend-only")))]
use crate::handshake_encode::encode_close;
#[cfg(all(feature = "alloc", feature = "codec-init-body"))]
use crate::handshake_encode::encode_init_with_caps;
#[cfg(all(feature = "alloc", feature = "codec-open-body"))]
use crate::handshake_encode::encode_open_chain;

// R3b — the Z_EXT_AUTH dispatch wired into the four handshake send/recv stages.
#[cfg(feature = "session-extauth")]
use crate::auth_dispatch::AuthDispatch;

// single-source borrowed reply builders (liveliness-token ResponseSink leg).
// R311y530 — `build_final_reply` dropped: the `DeclFinal` terminator now comes
// from the UNGATED `declare_build` twin so the same seam serves the
// session-local subscriber chain (which exists without `liveliness-token`).
#[cfg(all(feature = "liveliness-token", feature = "alloc"))]
use crate::declare::local_token::build_token_reply;

// Builder + frame-encode modules are imported by glob. The wire-emit action
// methods are signature-stable (R311j): their signatures are codec-agnostic
// and only the bodies are gated, so which builders a given subset actually
// calls varies by the fine declare-* / pubsub-* / query-* feature, not just
// the module-level codec. A glob import (exempt from the unused-import lint)
// absorbs that variation; a per-symbol cfg block would have to mirror every
// body gate and would silently break under the run-ci subset matrix (the
// documented hazard the move plan warns about). Each glob is gated only on its
// module's presence feature; the alloc-only `interest_build` / `frame_encode`
// modules are always present when this (alloc + session-unicast) module is.
// Each glob is gated on the union of features under which AT LEAST ONE of its
// symbols is used (a glob that brings in zero used names is itself flagged
// unused — the individual-name exemption does not cover an empty glob). The
// unions mirror the consuming method bodies' gates, NOT the module-presence
// codec, since a codec can be on while every method that calls the module is
// gated off (e.g. `liveliness-token` pulls `codec-declare` but uses none of
// the `declare_build` action builders).
// R311y350 — `declare-final` LEFT this list when R311y346 deleted
// `send_declare_final` (138f842), which was the only thing in this file that
// reached `declare_build` under that feature alone. The list names the features under
// which the glob IS used; a feature that no longer does belongs out of it, or the
// import is dead in exactly the subset the comment above predicts (C4c's
// `liveliness-sub-only` = codec-declare + declare-interest + liveliness-subscriber
// pulls `declare-final` and reaches no builder).
// R2386 — the SAME claim survived in this file's TWELVE OTHER `any(..)` gates,
// which R311y350 did not sweep: the send plumbing (`send_wire`, `emit_on_link`,
// `select_link`, `session_send_available`, `dispatch_network_message_at`,
// the frame-or-chain writer, `FrameEmit`, the fragment-credit taker and the two
// outbound `Declare` match arms) each listed `declare-final` as a feature that
// ORIGINATES an outbound message. None of them did after 138f842 — the deletion
// left the feature naming a send seam it can no longer reach, which is the same
// fossil `declare-final` had just been removed from four lines above. All twelve
// are gone. The consequence is confined to a build where `declare-final` is the
// SOLE list member (C4c `liveliness-sub-only`, whose only other declare plane is
// `declare-interest`): there the outbound `Declare` arm now falls to the no-emit
// catch arm, which is what the arm's own note already says a build with no
// origination feature does.
#[cfg(all(
    any(
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
    ),
    feature = "alloc"
))]
use crate::declare_build::*;
// A lend-only session writes every interest it originates from its parts (`lent_control`), so
// there the builders are named only by the reconnect replay.
#[cfg(all(
    feature = "declare-interest",
    any(
        not(all(feature = "alloc", feature = "tx-lend-only")),
        feature = "session-reconnect",
        feature = "routing-namespace"
    )
))]
use crate::interest_build::*;
// R311y771 — `InterestKinds` named explicitly, not left to the glob above.
// The glob is gated on `declare-interest`; the type appears in the SIGNATURE
// of `send_interest_kinds`, and a cfg'd import behind a signature gated on a
// DIFFERENT cfg compiles in every lane that happens to carry both and breaks
// the ones that do not. Layer C1bz caught it as `cannot find type
// InterestKinds` while building the docs of nine downstream crates, none of
// which name the type — the first lane in this tree to build that subset.
// `alloc` is the honest gate: `interest_build` carries exactly that one,
// because an Interest is an `InterestOwned`.
#[cfg(feature = "alloc")]
use crate::interest_build::InterestKinds;
#[cfg(all(feature = "codec-push", feature = "alloc"))]
use crate::push_build::*;
// The answers of the counting accessors, gated as each accessor is.
#[cfg(all(feature = "transport-batching", feature = "transport-tx-lend"))]
use crate::transport_tx::BatchLendCounts;
#[cfg(all(feature = "transport-fragmentation", feature = "transport-tx-lend"))]
use crate::transport_tx::FragmentLendCounts;
#[cfg(feature = "transport-tx-lend")]
use crate::transport_tx::FrameLendCounts;
#[cfg(feature = "tx-lend-only")]
use crate::transport_tx::TxRefusalCounts;

/// R2922 — what a session's drive loop is asked from OUTSIDE it, and the wake
/// that tells the loop to look.
///
/// The drive loop owns the FSM engine for the session's whole life, so a
/// party that is not the loop — a rail ingress closing the session, a sender
/// giving up on a congested link — cannot raise an FSM event itself. It
/// stages a request here, and the loop turns it into the event at the head of
/// its next iteration (`crate::drive::check_out_of_band`). A loop PARKED on
/// its link or a deadline must also be woken, or the request waits for the
/// next packet or the lease timer: [`Self::signalled`] is the future the loop
/// selects on for that.
///
/// The waker is a `core::task::Waker`, so the same slot wakes a tokio task on
/// the AP profile and a cooperative task on the MCU one.
pub struct OutOfBand<R: SessionRuntime> {
    /// Behind the runtime's local: a lock where the session's holders are threads, a cell where
    /// they are one task, whose drive loop and senders take turns.
    state: R::Local<OutOfBandState>,
    /// A close for congestion has been ORDERED of this session, ever: the sticky half of
    /// `tx_congested`, which the drive loop clears when it raises the event. zenoh 1.10.2 marks
    /// the transport's pipelines disabled at the moment it decides to close an unresponsive
    /// transport, so that every later push fails at once instead of waiting another
    /// `wait_before_close` (`io/zenoh-transport/src/unicast/universal/tx.rs` @
    /// `tl.pipeline.mark_disabled();`); this is what the send gate reads for it. Outside
    /// `state`, because every data send reads it and none needs the requests with it.
    congestion_close_ordered: crate::send_gate::Latch<R::Flag>,
    /// Whether a request is staged (`OutOfBandState::any`), written under `state`'s hold by every
    /// raise and take as it lets go, and read with no hold: what a drive loop asks at every step
    /// (`Self::staged`), which then takes no lock while nothing is staged.
    any: R::Flag,
}

/// The requests an [`OutOfBand`] can hold, and the waker of the loop parked on
/// it.
#[derive(Default)]
pub struct OutOfBandState {
    /// R2678 — close this session (`session.close`).
    #[cfg(feature = "session-close-ingress")]
    pub close: bool,
    /// A close has been ASKED of this session at least once, ever. `close` above
    /// is take-once (the drive loop clears it when it raises the event), so it
    /// cannot say whether a close was already ordered; this is the sticky half,
    /// set with it and never cleared. What a lifecycle query reads to tell a
    /// session it has just ordered closed from one already on its way out.
    #[cfg(feature = "session-close-ingress")]
    pub close_ordered: bool,
    /// R2923 — a message that could not wait out congestion found no room on
    /// its link in `wait_before_close`: end the session as unresponsive
    /// (`tx.congestion.exhaust`), as zenoh's `handle_push_result` deletes its
    /// transport, without a Close frame since 1.10.2.
    pub tx_congested: bool,
    /// The run of blocking messages that found no room, one after another: what the
    /// `TX_EXPIRY_CLOSE_AFTER` limit of `tx-expiry-keeps-session` counts. It is state of this
    /// lock and not a request, so it wakes no one and `Self::any` does not read it.
    #[cfg(feature = "tx-expiry-run")]
    pub expiry_run: crate::tx_deadline::ExpiryRun,
    /// The peer closed this session at session scope (a Close with
    /// `FLAG_T_CLOSE_S` set, on an established link): every link of the
    /// transport ends, not only the one the Close arrived on. Sticky, unlike the
    /// requests above, because it is owed to each link's loop once and not to
    /// the session once: the loops take it link by link
    /// ([`SessionLinkActions::take_transport_deleted`]).
    #[cfg(feature = "transport-multilink")]
    pub transport_deleted: bool,
    parked: ParkedLoops,
}

impl OutOfBandState {
    fn any(&self) -> bool {
        #[cfg(feature = "session-close-ingress")]
        if self.close {
            return true;
        }
        self.tx_congested
    }
}

/// The drive loops parked on an [`OutOfBand`], to be woken when a request is
/// staged. One loop on a session of one link; on an aggregated session every
/// link's loop parks on the shared core, and a request owed to each of them
/// (a transport the peer deleted) must reach each, so the set keeps a waker per
/// loop rather than the last one to park.
#[derive(Default)]
struct ParkedLoops {
    #[cfg(not(feature = "transport-multilink"))]
    one: Option<core::task::Waker>,
    #[cfg(feature = "transport-multilink")]
    every: alloc::vec::Vec<core::task::Waker>,
}

impl ParkedLoops {
    fn park(&mut self, waker: &core::task::Waker) {
        #[cfg(not(feature = "transport-multilink"))]
        {
            self.one = Some(waker.clone());
        }
        #[cfg(feature = "transport-multilink")]
        if !self.every.iter().any(|w| w.will_wake(waker)) {
            self.every.push(waker.clone());
        }
    }

    fn wake(self) {
        #[cfg(not(feature = "transport-multilink"))]
        if let Some(waker) = self.one {
            waker.wake();
        }
        #[cfg(feature = "transport-multilink")]
        for waker in self.every {
            waker.wake();
        }
    }
}

impl<R: SessionRuntime> OutOfBand<R> {
    fn new() -> Self {
        Self {
            state: R::new_local(OutOfBandState::default()),
            congestion_close_ordered: crate::send_gate::Latch::new(),
            any: <R::Flag as crate::runtime_cell::FlagCell>::new(false),
        }
    }

    /// Stage a request (`set` marks it) and wake the loops parked on it. An access of the state
    /// refused for being made from inside another of it stages nothing; none of these accesses
    /// makes one.
    fn raise(&self, set: impl FnOnce(&mut OutOfBandState)) {
        let staged = R::with_local(&self.state, |s| {
            set(s);
            self.left(s);
            core::mem::take(&mut s.parked)
        });
        if let Ok(parked) = staged {
            parked.wake();
        }
    }

    /// Wake every parked loop with nothing staged: each asks again and parks
    /// again. What a link leaving an aggregated session costs the loops that
    /// stay, so the wakers of loops that have ended do not pile up in the set.
    #[cfg(feature = "transport-multilink")]
    fn wake_parked(&self) {
        if let Ok(parked) = R::with_local(&self.state, |s| core::mem::take(&mut s.parked)) {
            parked.wake();
        }
    }

    /// Take a request (`take` reads and clears it); a refused access takes nothing.
    fn take<U: Default>(&self, take: impl FnOnce(&mut OutOfBandState) -> U) -> U {
        R::with_local(&self.state, |s| {
            let taken = take(s);
            self.left(s);
            taken
        })
        .unwrap_or_default()
    }

    /// Write whether `state`, held, stages a request, as the hold lets it go.
    #[inline]
    fn left(&self, state: &OutOfBandState) {
        crate::runtime_cell::FlagCell::store(&self.any, state.any(), Ordering::Release);
    }

    /// Whether any request is staged, read and left for the drive loop to take: one load, with
    /// no hold of the state, as its last raise or take left it.
    fn staged(&self) -> bool {
        crate::runtime_cell::FlagCell::load(&self.any, Ordering::Acquire)
    }

    /// Resolves once any request is staged — the branch a parked drive loop
    /// selects on so a request reaches it without waiting for the link.
    /// Taking the request stays the loop's job; this only says there is one.
    ///
    /// It does not count a transport the peer deleted, which is owed per link:
    /// a link's loop selects on [`SessionLinkActions::out_of_band_signalled`].
    pub fn signalled(&self) -> OutOfBandSignalled<'_, R> {
        OutOfBandSignalled {
            slot: self,
            #[cfg(feature = "transport-multilink")]
            deletion_owed: false,
        }
    }
}

/// The future [`OutOfBand::signalled`] returns.
pub struct OutOfBandSignalled<'a, R: SessionRuntime> {
    slot: &'a OutOfBand<R>,
    /// Whether the polling loop's link has yet to take a deleted transport. Read
    /// when the future is made: only that link's own loop takes it, and the loop
    /// is the one awaiting this future, so the value cannot move meanwhile.
    #[cfg(feature = "transport-multilink")]
    deletion_owed: bool,
}

impl<R: SessionRuntime> core::future::Future for OutOfBandSignalled<'_, R> {
    type Output = ();

    fn poll(
        self: core::pin::Pin<&mut Self>,
        cx: &mut core::task::Context<'_>,
    ) -> core::task::Poll<()> {
        #[cfg(feature = "transport-multilink")]
        let deletion_owed = self.deletion_owed;
        // A refused access parks nothing, so the loop is let go to ask again rather than left
        // with no waker to wake it.
        R::with_local(&self.slot.state, |s| {
            #[cfg(feature = "transport-multilink")]
            if deletion_owed && s.transport_deleted {
                return core::task::Poll::Ready(());
            }
            if s.any() {
                core::task::Poll::Ready(())
            } else {
                s.parked.park(cx.waker());
                core::task::Poll::Pending
            }
        })
        .unwrap_or(core::task::Poll::Ready(()))
    }
}

/// R3052 -- the lane the four handshake messages (InitSyn, InitAck, OpenSyn,
/// OpenAck) are handed to the link on.
///
/// The link's writer drains one FIFO lane per priority in strict ascending order, so
/// a message handed over on a lane that something else can outrank can be
/// overtaken. The acceptor's OpenAck is the one that was: once it is queued the
/// session is open on that side, a face replays its declarations at once, and a
/// Declare is handed over on `Control`, ahead of an OpenAck on `DEFAULT`. The dialler
/// then read a Frame where it waited for an OpenAck and ended the transport
/// (upstream's `io/zenoh-transport/src/unicast/establishment/open.rs`
/// @ `Received an invalid message in response to an OpenSyn on`). Establishment is not
/// session traffic upstream either: it is written to the link directly, before any
/// pipeline exists. Nothing outranks `Control` and a lane is FIFO, so the handshake
/// message queued first leaves first.
#[cfg(all(
    any(feature = "codec-init-body", feature = "codec-open-body"),
    any(feature = "session-unicast-open", feature = "session-unicast-accept")
))]
const HANDSHAKE_LANE: Priority = Priority::Control;

/// What the cookie-nonce slot holds under `handshake-cookie = fixed` between the InitAck and the
/// OpenSyn admitted after it: no nonce is minted there, and the slot says that an accept is
/// pending, so the configured cookie admits one OpenSyn per InitAck and none after the
/// establishment (the admission spends the slot as it spends a nonce).
#[cfg(feature = "session-unicast-accept")]
const FIXED_COOKIE_PENDING: u64 = 0;

/// `SessionLinkActions::peer_sync_bits`: this node accepted the link.
#[cfg(feature = "alloc")]
const SYNC_ACCEPTED: u8 = 1;
/// `SessionLinkActions::peer_sync_bits`: the peer began its initial declarations.
#[cfg(feature = "alloc")]
const SYNC_BEGUN: u8 = 2;
/// `SessionLinkActions::peer_sync_bits`: a quiet window settled the sync as empty.
#[cfg(feature = "alloc")]
const SYNC_QUIET: u8 = 4;

/// The longest establishment answer a `session-slot` session holds for
/// `handshake-stray-message = ignore-and-replay`: an InitAck with the widest cookie this node
/// issues and room for its extension chain, or an OpenSyn echoing a cookie of that width. There
/// an answer longer than this is not held, and the step it answers is then not replayed
/// (`HandshakeStrayNotReplayed`). Every other profile keeps the peer's cookie at any length
/// ([`crate::session_init_params::SessionBytes`]), so its hold grows to the answer, as long as
/// that is.
pub const HELD_ANSWER_MAX: usize = 256 + crate::session_init_params::COOKIE_MAX;

/// One held establishment answer, of the same profile as the cookie it may echo: in the
/// session's own storage of [`HELD_ANSWER_MAX`] bytes on `session-slot`, and growing to the
/// answer on every other profile.
#[cfg(all(wz_held_answer, feature = "session-slot"))]
type HeldAnswer = crate::bounded::BoundedVec<u8, HELD_ANSWER_MAX, crate::bounded::Static>;
/// See the `session-slot` form of this alias.
#[cfg(all(wz_held_answer, not(feature = "session-slot")))]
type HeldAnswer = crate::bounded::BoundedVec<u8, HELD_ANSWER_MAX, crate::bounded::Heap>;

/// How many establishment answers a session holds: one where the build's domain of
/// `handshake-stray-message` allows `ignore-and-replay`, and none where it leaves it out, so a
/// build that fixes the policy (an image with no operating system states only the default) holds
/// no byte for it.
pub const HELD_ANSWER_SLOTS: usize =
    if <crate::policy::HandshakeStrayMessage as crate::policy_binding::PolicyValue>::DOMAIN
        .contains_index(crate::policy::HandshakeStrayMessage::IgnoreAndReplay as usize)
    {
        1
    } else {
        0
    };

/// Whether the establishment message a lend-only writer writes as `role` is held for a replay:
/// the acceptor's InitAck and the initiator's OpenSyn, where the build's domain of
/// `handshake-stray-message` has a slot for one ([`HELD_ANSWER_SLOTS`]). A constant `false` where
/// it has none, so a writer that asks this before the hold keeps nothing of the message's place
/// (its start and the bounds check of its slice) across the encode, for a hold it never makes.
#[cfg(all(feature = "tx-lend-only", wz_held_answer))]
#[inline(always)]
const fn holds_answer(role: ExtChainRole) -> bool {
    HELD_ANSWER_SLOTS != 0 && matches!(role, ExtChainRole::InitAck | ExtChainRole::OpenSyn)
}

/// The message one lend-only control send writes into the slot its link lends
/// (`SessionLinkActions::send_control_lent`). The message is named and not handed over as a
/// writer, so the write is one body for every control send. `Copy`: the writer the lend calls
/// is a `Fn`, which reads its message without taking it.
#[cfg(all(
    feature = "tx-lend-only",
    any(feature = "codec-init-body", feature = "codec-open-body"),
    any(feature = "session-unicast-open", feature = "session-unicast-accept")
))]
#[derive(Clone, Copy)]
enum ControlBody<
    // Only the Init borrows (the cookie an InitAck carries), and a build without it has no use
    // for a lifetime.
    #[cfg(all(
        feature = "tx-lend-only",
        feature = "codec-init-body",
        any(feature = "session-unicast-open", feature = "session-unicast-accept")
    ))] 'c,
> {
    /// An InitSyn or InitAck: `caps` and `cookie_override` as
    /// [`encode_init_into`](crate::handshake_encode::encode_init_into) takes them, with the chain
    /// staged for `role`.
    #[cfg(all(
        feature = "tx-lend-only",
        feature = "codec-init-body",
        any(feature = "session-unicast-open", feature = "session-unicast-accept")
    ))]
    Init {
        caps: crate::handshake_encode::InitCaps,
        is_ack: bool,
        cookie_override: Option<&'c [u8]>,
        role: ExtChainRole,
    },
    /// An OpenSyn or OpenAck: its head, echoing the peer's cookie where it lies when
    /// `echo_inbound_cookie`, then the chain staged for `role`.
    #[cfg(all(
        feature = "tx-lend-only",
        feature = "codec-open-body",
        any(feature = "session-unicast-open", feature = "session-unicast-accept")
    ))]
    Open {
        initial_sn: u64,
        is_ack: bool,
        echo_inbound_cookie: bool,
        #[cfg(wz_ext_chains)]
        has_ext: bool,
        /// The bound announced for the peer, the one entry of the chain of a build that stages no
        /// handshake extension (`ext_chain`). A build without `handshake-regions` announces none,
        /// so its Open has no chain.
        #[cfg(all(not(wz_ext_chains), feature = "handshake-regions"))]
        bound: Option<crate::extbound::Bound>,
        role: ExtChainRole,
    },
    /// The establishment answer held for a replay, the very bytes that went out.
    // Sent by `resend_held_answer` alone, so under its condition and the lend-only send.
    #[cfg(all(
        feature = "tx-lend-only",
        wz_held_answer,
        any(
            wz_frame_admission,
            all(
                test,
                feature = "alloc",
                not(feature = "session-slot"),
                feature = "codec-init-body",
                feature = "codec-open-body",
                feature = "session-unicast-open"
            )
        )
    ))]
    HeldAnswer,
}

/// R2923 / R2924 — the outbound queue configuration and its upstream
/// defaults live with the per-session parameters that carry them
/// ([`crate::session_init_params::TxQueueConf`]).
pub use crate::session_init_params::{
    TxQueueConf, TxQueueSizeOutOfRange, WAIT_BEFORE_CLOSE_US, WAIT_BEFORE_DROP_US,
};

/// The frame budget and SN ring this link's sends are held to, one word for each reliability
/// class, settled when the link is established ([`SessionLinkActions::enter_established`]) and
/// read by every send without a lock. What they are computed from does not move while the link
/// is established (the peer's capabilities and the lowlatency and compression outcomes are the
/// handshake's), and a reconnect establishes the link again, which settles them again.
///
/// Before the first establishment, and from a reopen ([`SessionLinkActions::reset_for_reopen`],
/// which clears the capabilities they are computed from) until the next one, the limits are
/// unsettled and `get` answers `None`. That state is a bit of its own: every ring
/// resolution and every budget, `0` included, is a value a settled word can hold, so neither
/// can stand for "not settled".
///
/// A word holds the ring resolution in bits 0-7, the budget in bits 8-23 (at most 65535: the
/// batch advertisements are `u16`) and the settled bit (`SETTLED`) in bit 24. The three are stored and
/// loaded as one word, so a reader never sees a budget of one establishment with the ring or
/// the settled bit of another.
#[cfg(wz_data_send)]
#[derive(Debug)]
pub struct TxLimits {
    reliable: AtomicU32,
    best_effort: AtomicU32,
}

#[cfg(wz_data_send)]
impl TxLimits {
    /// The bit of a word that says the word was settled.
    const SETTLED: u32 = 1 << 24;

    /// Limits not settled yet.
    const fn new() -> Self {
        Self {
            reliable: AtomicU32::new(0),
            best_effort: AtomicU32::new(0),
        }
    }

    fn word(&self, class: crate::reliability::Reliability) -> &AtomicU32 {
        match class {
            crate::reliability::Reliability::Reliable => &self.reliable,
            crate::reliability::Reliability::BestEffort => &self.best_effort,
        }
    }

    /// Settle the limits of `class`.
    fn settle(&self, class: crate::reliability::Reliability, budget: usize, ring: u8) {
        let budget = u32::from(u16::try_from(budget).unwrap_or(u16::MAX));
        self.word(class).store(
            Self::SETTLED | (budget << 8) | u32::from(ring),
            Ordering::Release,
        );
    }

    /// Withdraw the limits of both classes: the link they were settled for is being opened
    /// again, and its next establishment settles them anew.
    #[cfg(feature = "session-reconnect")]
    fn unsettle(&self) {
        for class in [
            crate::reliability::Reliability::Reliable,
            crate::reliability::Reliability::BestEffort,
        ] {
            self.word(class).store(0, Ordering::Release);
        }
    }

    /// The settled `(budget, ring resolution)` of `class`, or `None` while it is unsettled.
    #[inline]
    fn get(&self, class: crate::reliability::Reliability) -> Option<(usize, u8)> {
        let word = self.word(class).load(Ordering::Acquire);
        ((word & Self::SETTLED) != 0)
            .then_some((((word >> 8) & 0xFFFF) as usize, (word & 0xFF) as u8))
    }
}

/// The link set an aggregated session routes by (`transport-multilink`), the one type its
/// session core holds and every transmit route borrows.
///
/// A `std::sync::Mutex`, NOT the runtime `R::Mutex<T>` GAT: the latter's `where T: Send`
/// naming-bound cannot be discharged for the opaque `R::Shared<LinkState>` element in
/// generic-`R` struct WF (coop's `LinkState` is genuinely `!Send` -- an `Rc` driver -- so no
/// unconditional bound is sound), whereas `std::sync::Mutex<T>` carries no naming-bound and is
/// `Send + Sync` structurally on the only runtime that enables this feature (std
/// `TokioRuntime`, `R::Shared = Arc`). AP-only + rsa-gated, so std is always present (see
/// `lib.rs`), and the cooperative C ABI's graph never selects the feature.
#[cfg(feature = "transport-multilink")]
pub type LinkSet<R> =
    std::sync::Mutex<alloc::vec::Vec<<R as SessionRuntime>::Shared<LinkState<R>>>>;

/// R311y205 (transport-multilink IMPL-2a) — the SHARED session kernel: the
/// ~30 fields that are one-per-logical-session regardless of how many physical
/// links carry it (SN generators, RX-SN gate, negotiated caps, peer identity,
/// id-spaces, declaration cache, namespace, the transmit state `tx`). Split out
/// of the former flat `SessionLinkActions` so a later multilink slice can share
/// ONE core across N per-link [`LinkState`]s on separate drive loops; the 5
/// per-link fields moved to [`LinkState`]. `SessionCore` holds NO reference to
/// a `LinkState`, so it is shareable independently of any one link. At N=1
/// (every build today) [`SessionLinkActions`] holds one `SessionCore` + one
/// `LinkState` behind the per-profile [`R::Shared`](crate::link::SessionRuntime::Shared)
/// pointer (Arc/Rc — see the `SessionLinkActions` doc): behavior / wire /
/// data-plane identical to the pre-split flat struct, though NOT
/// footprint-identical (the split adds two refcounted allocations per session —
/// a known MCU zero-cost debt, faithfulness-over-cost).
pub struct SessionCore<R: SessionRuntime, T: TimeSource> {
    /// `resource-snapshot` — the spacing of the transport messages this session
    /// receives. Per session, not per process: every reading is taken on this
    /// session's own clock, so the readings share one epoch, which readings of
    /// two sessions' clocks do not. Fed at the
    /// receive path's one counting seam, [`crate::drive`]'s
    /// `note_rx_transport_message`, whether or not `transport-stats` is on.
    #[cfg(feature = "resource-snapshot")]
    pub rx_intervals:
        crate::interval_meter::IntervalMeter<{ crate::caps::SNAPSHOT_HISTOGRAM_BUCKETS }>,
    /// R2678 (`session-close-ingress`) — a take-once request to close THIS
    /// session, raised by an ingress that cannot reach the FSM engine.
    ///
    /// It exists because the two halves of that sentence are owned by different
    /// things and never meet. The keyexpr matcher runs under the observer lock
    /// on the `Session` handle, which does not hold the engine; the engine is
    /// moved into the drive loop and borrowed `&mut` there for its whole life.
    /// Widening the loop's `on_event` hook to lend the engine out would hand
    /// every application callback the authority to drive the session's state
    /// machine, which is not that hook's subject — so the request travels as
    /// DATA and the raise stays where the engine already is
    /// ([`crate::drive::check_requested_close`], the peer of
    /// [`crate::drive::check_lease_deadline`]).
    ///
    /// Per SESSION rather than per link: a close ends the session, and an
    /// aggregated session's second link must not be able to survive it.
    ///
    /// Behind the runtime's local (`R::Local`) rather than an atomic: ARMv6-M has
    /// no `target_has_atomic = "ptr"`, and the requests are read and cleared
    /// together with the waker of the loop parked on them.
    ///
    /// R2922 — the request now lives in [`OutOfBand`], which also WAKES the
    /// drive loop. It used to be a bare flag that no production loop read:
    /// `crate::drive::check_requested_close` was called only by tests standing
    /// in for the loop, so a rail close staged its request and the running
    /// session never raised it.
    pub out_of_band: OutOfBand<R>,
    /// R2708 (open-debt item 785) — what this session owes its drive loop every
    /// iteration, opaque to this crate. See `SessionRuntime::IterationWork` for
    /// why it is an associated type rather than something named here.
    ///
    /// Per SESSION and not per link, for the reason `out_of_band` gives one
    /// field up: an aggregated session's second link must not be able to
    /// deliver while the first is stalled, and the consumer a buffered
    /// subscription feeds belongs to the session.
    ///
    /// ⚠ Code spans rather than links, both of them: an associated type does
    /// not resolve through that path form, and the field one up was
    /// `#[cfg]`-gated when this was written (`requested_close`, R2922 made it
    /// the ungated `out_of_band`), so a link to it broke in every build
    /// without that feature. C1bz counted one of them.
    pub iteration_work: R::IterationWork,
    pub params: SessionInitParams,
    /// R311kv — the lease window the peer advertised in its OPEN body
    /// (milliseconds; `parse_inbound` already projected the wire T-flag
    /// seconds form back, R311ku). Captured from BOTH OpenSyn (accepting
    /// side) and OpenAck (initiating side)
    /// — zenoh-pico adopts `min(advertised, Z_TRANSPORT_LEASE)` at the
    /// same two arrival points (unicast/transport.c:193/269) and expires
    /// the session by it (unicast/lease.c:147). wz stores the raw
    /// advertisement; the deadline comparator applies the local cap
    /// ([`crate::drive::check_lease_deadline`]: `min(this,
    /// params.lease_ms)`) — the same store-raw / cap-at-check split as
    /// the multicast per-peer sweep (R311ks). `None` pre-OPEN: the local
    /// window governs alone.
    ///
    /// R2782 — captured once the Open frame is ADMITTED
    /// (`SessionLinkActions::admit_open_syn` / `admit_open_ack`), no
    /// longer at parse time: a replayed Open frame after `Established` used
    /// to rewrite it.
    ///
    /// A word of the runtime's, as a link's stamps are, and not a fact of the row: the lease and
    /// keepalive deadlines read it at every step of the link, and a lock of the row there was a
    /// hold for each. Reached through [`Self::fact_peer_open_lease_ms`].
    peer_open_lease_ms: R::Word,
    /// R311ke — the inbound Frame/Fragment SN gates ([`crate::sn::RxConduitWords`]): the
    /// zenoh-pico `_z_transport_peer_unicast_t._sn_rx_reliable` / `_sn_rx_best_effort` pair of
    /// each conduit, and the ring they judge on, which the writer of the peer's capabilities keeps
    /// in step with them (`SessionLinkActions::write_peer_init_caps`). Seeded by the admitted
    /// OpenSyn/OpenAck's `initial_sn` (one before, so the first frame at exactly `initial_sn`
    /// passes — peer.c:212-214); consulted by `SessionLinkActions::admit_rx_frame_sn` before a
    /// Frame payload or Fragment reaches the application layer. Handshake-scoped: cleared by
    /// `reset_for_reopen` and seeded again by the reopen's handshake.
    ///
    /// Words of the runtime's, as the peer's lease is, and not a fact of the row: every inbound
    /// frame is judged here, and a hold of the row for each was a lock taken per message. Read
    /// whole through [`Self::rx_sn()`].
    ///
    /// They are the gates of the session's one peer row (`crate::peer_rx::PeerRx`), the row a group
    /// keeps for each member, beside the patch level its fragment chains are read under: written
    /// from the negotiated level with the gates' seed when an Open is admitted, cleared with them by
    /// a reopen, and read by a fragment under no lock. The peer's identity is in the facts, and its
    /// receipts are each link's ([`LinkStamps`]): a link that aggregates keeps its own lease, so the
    /// row's own instant and lease are left unread here.
    peer: crate::peer_rx::PeerRx<R::Word>,
    /// Every fact the session keeps under a lock, under ONE lock: [`SessionFacts`]. Reached
    /// through a door (`Self::fact_*`, [`Self::with_facts`]), never named by a caller. A lock of
    /// its own ([`crate::link::OwnLocked`]): the read's step judges a handshake and a frame by
    /// them, a publish's leg names its key by them, and the session's calls write them, each
    /// under the locks of its own path alone.
    facts: R::OwnLock<SessionFacts>,
    /// The largest message this profile can REASSEMBLE, in bytes — the TX
    /// twin of the RX reassembly slot `CAP`. A fragment chain longer than
    /// this is refused by the conduit's send place
    /// with [`SendWireError::ExceedsReassemblyCap`] instead of being emitted
    /// into a receiver that will drop it mid-stage.
    ///
    /// `usize::MAX` (the default) means "no cap", so a host that never calls
    /// [`set_max_reassembly_bytes`](SessionLinkActions::set_max_reassembly_bytes)
    /// keeps the pre-existing behavior byte for byte. The AP host sets it to
    /// its reassembly pool's slot size; the MCU hosts set theirs.
    ///
    /// An `AtomicU64`, read by every send and written once: it is the host's own
    /// bound, so no peer's handshake moves it. This file's `AtomicU64` is the
    /// native one on the host profiles and `atomic64`'s on `no_std`, one critical
    /// section an access where the core has no 64-bit atomic (which is why this
    /// slot was a mutex before: on such a core the two cost the same).
    /// `usize::MAX` is stored as `u64::MAX`.
    #[cfg(feature = "transport-fragmentation")]
    pub max_reassembly_bytes: AtomicU64,
    /// Whether a send of the caller's own asks its link for room once, with no wait
    /// ([`RoomAsk::Tries`] or [`RoomAsk::Spent`]): written by the session's owner
    /// ([`SessionLinkActions::set_room_ask`]) under the lock it makes every send of the session
    /// under, and read by each such send, which a session that waits answers from this flag
    /// alone. A flag of the runtime's, as the close ordered for congestion that every send also
    /// reads is: a cell where one task, or one owner's lock, holds the session, so a form whose
    /// target has no atomics keeps none.
    #[cfg(feature = "alloc")]
    room_once: R::Flag,
    /// Of a send that asks once, whether its wait was spent ([`RoomAsk::Spent`]), written and
    /// read as `room_once` is.
    #[cfg(feature = "alloc")]
    room_spent: R::Flag,
    /// Whether a send under [`RoomAsk::Tries`] was refused for want of room since the owner last
    /// asked ([`SessionLinkActions::take_room_refused`]), written and read as `room_once` is: a
    /// sender that answers no error of its own (a reply's) leaves its owner this to learn it by.
    #[cfg(feature = "alloc")]
    room_refused: R::Flag,
    /// The sender a send of the caller's own under [`RoomAsk::Tries`] or [`RoomAsk::Spent`] names
    /// ([`SessionLinkActions::set_chain_sender`]), zero for none: written and read as `room_once`
    /// is.
    #[cfg(feature = "tx-kept-chain")]
    chain_sender: R::Word,
    /// Whether a message that may be dropped is dropped where its link has no room, as zenoh's
    /// queue drops it, or sent as one that may not be ([`SessionLinkActions::set_drops_for_room`]):
    /// written and read as `room_once` is.
    #[cfg(feature = "alloc")]
    drops_for_room: R::Flag,
    /// The last answer this session sent in its establishment (the acceptor's InitAck, the
    /// initiator's OpenSyn), as the bytes that went out, for `handshake-stray-message =
    /// ignore-and-replay` to send again when the peer repeats the step it answers. The bytes and
    /// not the parameters, because the acceptor lets go of what it negotiated once its cookie
    /// carries it: an InitAck encoded again would carry another cookie. No slot at all in a build
    /// whose domain of the policy leaves the value out ([`HELD_ANSWER_SLOTS`]), and no field in
    /// a build that writes neither answer.
    #[cfg(wz_held_answer)]
    held_answer: [R::Mutex<HeldAnswer>; HELD_ANSWER_SLOTS],
    /// R294 — monotonic clock shared with the surrounding
    /// drive_session loop. `TokioTime` is `Copy + Clone` (R263), so
    /// every field that needs a `now_monotonic_ms()` read holds a
    /// value-copy; the epoch is shared because the runner.rs
    /// constructs one `TokioTime` and passes it to both
    /// `new_session_actions` and
    /// `drive_session_until_terminal`'s `clock` parameter (R263
    /// shared-epoch invariant). Tests that do not exercise the
    /// keepalive-or-lease comparator path may pass any fresh
    /// `TokioTime::new()`; the per-test isolated epoch is fine
    /// because there is no cross-test stamp comparison.
    pub clock: T,
    /// R68b — per-role ext chain slots. Indexed by `ExtChainRole`
    /// via `ext_chain_for`. Each slot lives behind its own `Mutex`
    /// so a setter can swap one chain without blocking the others
    /// (e.g. mid-handshake auth-step rotation can rewrite the
    /// OpenSyn chain without touching the InitSyn record).
    ///
    /// Absent from a build that stages no handshake extension (`ext_chain`): each of its
    /// handshake messages carries what its parameters and facts name, written from them.
    #[cfg(wz_ext_chains)]
    init_syn_ext: R::Mutex<ExtChainBuf>,
    #[cfg(wz_ext_chains)]
    init_ack_ext: R::Mutex<ExtChainBuf>,
    #[cfg(wz_ext_chains)]
    open_syn_ext: R::Mutex<ExtChainBuf>,
    #[cfg(wz_ext_chains)]
    open_ack_ext: R::Mutex<ExtChainBuf>,
    /// R3b — the Z_EXT_AUTH dispatch (`session-extauth`). Holds the negotiated
    /// auth methods (usrpwd, ...) and mux/demuxes their per-stage sub-exts into
    /// the four handshake ext chains above. Default empty (no auth ext, admits
    /// every stage = zenoh `Auth::default()`); the AP layer installs a
    /// configured dispatch via `Self::install_auth_dispatch`. Behind its own
    /// mutex so a send stage advances a method's state without blocking the role
    /// ext slots (the "mid-handshake auth-step rotation" the slot comment above
    /// anticipated).
    #[cfg(feature = "session-extauth")]
    pub auth: R::Mutex<AuthDispatch>,
    /// session-extshm (R311y507) — the SHM establishment CHALLENGE-RESPONSE
    /// state (`crate::extshm::ShmAuthDispatch`): this node's published auth
    /// segment plus the challenge read out of the peer's. Behind its own mutex
    /// for the same reason `auth` is — a send stage advances it without blocking
    /// the role ext slots.
    ///
    /// Default EMPTY, which emits nothing at all: a deploy opts in by installing
    /// an authenticator ([`SessionLinkActions::install_shm_auth`]), exactly as
    /// zenoh's `auth_shm` is `None` unless the manager was configured with SHM.
    ///
    /// A lock of its own ([`crate::link::OwnLocked`]): the handshake advances it from the read's
    /// step, and a send of a buffer asks it the peer's protocols from whichever holder sends, the
    /// face's send place or the session's lock, which share no lock where several threads drive
    /// the faces.
    #[cfg(feature = "session-extshm")]
    pub shm_auth: R::OwnLock<crate::extshm::ShmAuthDispatch>,
    /// Whether the peer's `DeclareFinal` of the initial interest has arrived on
    /// this session: the one fact the RX SN gate needs from the declaration
    /// plane, which sits after the gate and cannot be asked from it. Read by the
    /// `reliable-gap-reconnect` policy; set by
    /// [`SessionLinkActions::note_declare_finals_in`], cleared by
    /// [`SessionLinkActions::reset_for_reopen`] with the gate itself.
    peer_declarations_final: core::sync::atomic::AtomicBool,
    /// Why the session's link ended, the first cause told ([`SessionLinkActions::note_end_cause`]):
    /// a word of [`crate::link::LinkCause::to_bits`], `0` while none was told. What a face's
    /// departure tells a program of why its link went. Cleared by
    /// [`SessionLinkActions::reset_for_reopen`].
    end_cause: AtomicU64,
    /// How many replies handed to this session it could not write
    /// ([`SessionLinkActions::unwritable_replies`]). Kept across a reopen: the replies it counts
    /// were the queryables', not the link's.
    #[cfg(all(feature = "codec-response", feature = "storage-profile"))]
    unwritable_replies: AtomicU32,
    /// Whether the session's transport was closed whole rather than lost with its link
    /// ([`SessionLinkActions::note_closed_whole`]): which of upstream's two ends a face's
    /// departure is. Cleared by [`SessionLinkActions::reset_for_reopen`]. Only a build whose
    /// ABI tells the two ends apart (`transport-closed-whole`) keeps it.
    #[cfg(feature = "transport-closed-whole")]
    closed_whole: core::sync::atomic::AtomicBool,
    /// When the peer's last declaration arrived on this session, for the no-progress watch of its
    /// initial declarations (`DECLARATION_SYNC_RX_NO_PROGRESS_MS`): `0` while it has sent none,
    /// and `u64::MAX` while no engine has noted the session's inbound events
    /// ([`SessionLinkActions::note_declare_finals_in`]), so an engine that cannot see the peer's
    /// final never runs a watch that only the final could end. Reset with the flag above. Only a
    /// build with the watch (`declaration-sync-watch`) keeps it.
    #[cfg(feature = "declaration-sync-watch")]
    peer_declaration_progress_ms: AtomicU64,
    /// The facts `until-declarations-synced-when-begun` reads of this link's sync, as bits:
    /// [`SYNC_ACCEPTED`] this node answered the link's InitSyn (it accepted the link, where a
    /// dialled one sent it), [`SYNC_BEGUN`] the peer sent a declaration of its initial interest,
    /// [`SYNC_QUIET`] a quiet window passed on an accepted link whose peer began none, which
    /// settles the sync as one with nothing in it. Reset with the flag above.
    #[cfg(feature = "alloc")]
    peer_sync_bits: AtomicU8,
    /// What this session transmits with: the conduits its sends are framed in, whose locks are
    /// the order of those sends, and the sequence numbers its frames carry.
    pub tx: crate::transport_tx::TransportTx<R>,
    /// The egress admission of a REPLY: the §5.16 verdict the session that owns this bundle
    /// installs when it holds an egress policy, asked of every `Response`, and of every
    /// `Declare` that answers a peer's Interest, before it is sent.
    ///
    /// A query reply leaves through `Self::try_send_response` and not through the session's
    /// `send_network_message`, because it is staged by a handler and drained from three places
    /// (a deferred handler job, a query a handler kept, the observer's pending replies), none of
    /// which holds the session. An Interest's answer (the subscribers, queryables and tokens the
    /// session holds, then its `DeclareFinal`) is drained by the observer through
    /// `Self::send_declare` for the same reason. The one door they share is this bundle, so
    /// the verdict is asked here, the way the namespace's egress decoration is. `None` for a
    /// session with no policy, and then [`Self::set_egress_reply_gate`]'s flag keeps the test to
    /// one atomic read.
    #[cfg(all(
        feature = "reply-egress-gate",
        any(
            feature = "codec-response",
            feature = "liveliness-token",
            feature = "declare-subscriber"
        )
    ))]
    egress_reply_gate: R::Mutex<Option<ReplyEgressGate>>,
    /// Whether [`Self::egress_reply_gate`] holds a gate: the data path reads this and takes the
    /// lock only when it is set.
    #[cfg(all(
        feature = "reply-egress-gate",
        any(
            feature = "codec-response",
            feature = "liveliness-token",
            feature = "declare-subscriber"
        )
    ))]
    egress_reply_gate_set: core::sync::atomic::AtomicBool,
    /// The egress gate of everything this link sends, the link's owner's
    /// ([`Self::set_egress_gate`]): asked of each message the owner originates and, beside
    /// [`Self::egress_reply_gate`], of each reply and each answer to a peer's Interest.
    #[cfg(wz_egress_gate)]
    egress_gate: R::Mutex<Option<EgressGate<R, T>>>,
    /// Whether [`Self::egress_gate`] holds a gate: a send reads this and asks nothing when it is
    /// clear.
    #[cfg(wz_egress_gate)]
    egress_gate_set: core::sync::atomic::AtomicBool,
    /// A4 (session-reconnect) — declaration cache. Mirrors zenoh-pico's
    /// `_z_session_t._declaration_cache` slot
    /// (`include/zenoh-pico/net/session.h` under
    /// `Z_FEATURE_AUTO_RECONNECT`): every successful
    /// `send_declare_{keyexpr,subscriber,queryable,token}` /
    /// `send_interest_liveliness_{subscriber,get}` emit appends its
    /// argument tuple here (pico `_z_cache_declaration` at
    /// `_z_send_declare`, `src/net/primitives.c:52-63`); every successful
    /// `send_undeclare_*` / `send_interest_final` removes the first
    /// matching entry (pico `_z_prune_declaration` at
    /// `_z_send_undeclare`). After a transport re-open,
    /// [`Self::replay_declarations`] re-emits the entries in recorded
    /// order so the peer's declaration tables are rebuilt — entry order
    /// matters because an aliased declare must replay after the
    /// `DeclKexpr` that registered its `mapping_id`.
    ///
    /// Append/prune mirror pico's success-only discipline: a rejected
    /// emit caches nothing, and an undeclare whose emit path is
    /// feature-elided prunes nothing.
    ///
    /// The cache also holds the replay that is walking it, when a paced one runs
    /// ([`DeclarationCache`], `declaration-sync-pacing`), so a live declaration or
    /// retraction made between two turns changes the list and the cursor under one lock. Every
    /// live change goes through a per-kind method ([`Self::declare_subscriber_recorded`],
    /// [`Self::retract_subscriber_recorded`] and their siblings).
    ///
    /// A lock of its own ([`crate::link::OwnLocked`]): a declaration records into it and a
    /// retraction prunes it from whichever thread sends them, under that send's locks alone, and
    /// the keep-alives' turn takes the retractions owed under its own, so where several
    /// threads drive a session's faces its holders keep no lock in common.
    #[cfg(feature = "session-reconnect")]
    declaration_cache: R::OwnLock<DeclarationCache>,
    /// The interests this session sent whose final has not arrived, each with the time it was sent
    /// ([`DeclarationSync`]): what [`Self::declarations_synced`] waits for beside the replay in the
    /// cache. Noted where an interest is sent (live, or by the replay), answered by
    /// [`Self::note_declare_final`], cleared when the session is reset for a new peer. A lock of its
    /// own ([`crate::link::OwnLocked`]): an interest is noted from the thread that sends it and its
    /// final from the read, under the locks of their own paths alone. Taken inside the cache's hold
    /// where a replay's turn notes what it sends, and never the other way round.
    #[cfg(feature = "session-reconnect")]
    declaration_sync: R::OwnLock<DeclarationSync>,
    /// R239 — monotonic outbound `Request.request_id` allocator.
    /// Mirrors zenoh-pico's `_z_session_t._query_id` slot
    /// (`vendor/zenoh-pico/src/session/query.c:99` —
    /// `_z_zint_t qid = zn->_query_id++` post-increment from 0).
    /// Each `crate::session::Session::query` call (and any future
    /// caller emitting an outbound `Request(Query)` that registers
    /// a pending entry with [`crate::reply::ReplyRegistry`])
    /// reserves the next id through `Self::alloc_next_request_id`
    /// so wire and loopback branches see the same id without the
    /// caller threading an explicit counter.
    ///
    /// Starts at `0` matching the zenoh-pico convention so the first
    /// query emitted from this session uses `request_id = 0`; the
    /// peer's pending-table lookup is rid-keyed regardless of the
    /// starting value, so the choice is cosmetic. `Relaxed` ordering
    /// is sufficient — id uniqueness is the only invariant and
    /// `fetch_add` is atomic under every ordering.
    pub next_outbound_request_id: AtomicU32,
    /// The earliest moment the application layer needs the drive loop awake for, in this
    /// session's clock (`u64::MAX`: none). The layer owns deadlines the transport does not know
    /// (a pending query's), and a loop whose link sleeps while the session is idle must wake no
    /// later than the earliest of them or the query ends late by as much as the sleep. Written by
    /// the layer ([`Self::set_app_wake_deadline_ms`]), read by the pump when it budgets a wait.
    app_wake_deadline_ms: AtomicU64,
    /// R248 — monotonic outbound liveliness `token_id` allocator.
    /// Mirrors zenoh-pico's `_z_get_entity_id`
    /// (`vendor/zenoh-pico/src/net/liveliness.c:58` — the entity-id
    /// counter consumed by `_z_declare_liveliness_token`). Each
    /// `crate::session::Session::declare_token` /
    /// `crate::session::Session::declare_token_aliased` call reserves
    /// the next id through `Self::alloc_next_token_id` so the
    /// `crate::session::LivelinessToken` RAII handle holds the same
    /// id used in the outbound `Declare(DeclToken)` wire frame and
    /// later matches it on the `Declare(UndeclToken)` retraction emit
    /// triggered by `Drop` / `undeclare`.
    ///
    /// Starts at `1`, as pico's and upstream's counters do: the id `0`
    /// is the one a router propagates a token under
    /// (`Self::alloc_next_token_id`). The wire
    /// carries token ids as the `id` field of the inner
    /// `decl_token` / `undecl_token` codec, keyed independently from
    /// `subscriber_id`, `queryable_id`, and `request_id` on the peer
    /// (each entity type owns its own intmap on the receiver side per
    /// `zenoh-pico/src/net/liveliness.c:69` —
    /// `_local_tokens` vs `_remote_tokens` are distinct from
    /// `_remote_subscriptions` etc.), so a wz session that allocates
    /// `token_id = 1` while also having previously allocated
    /// `subscriber_id = 1` does not collide on the wire. `Relaxed`
    /// ordering matches the request-id rationale.
    pub next_outbound_token_id: AtomicU64,

    /// R279 — outbound liveliness-subscriber `interest_id` generator.
    /// Returns the next interest id and advances the internal counter
    /// by one. Consumed by
    /// `Self::send_interest_liveliness_subscriber` /
    /// `Self::send_interest_final` as the inner `Interest::interest_id`
    /// field, and kept on the
    /// `crate::session::LivelinessSubscriber` RAII handle so the
    /// `Drop` impl can emit the matching `InterestFinal` without the
    /// caller threading the id manually.
    ///
    /// Independent counter from the four sibling outbound id spaces
    /// (request / token / subscriber / queryable) so a wz session that
    /// allocates `interest_id = 0` while also having previously
    /// allocated `request_id = 0` does not collide on the wire — the
    /// peer indexes Interest acks via `_z_interest_t._id` which is a
    /// distinct table from the request / subscriber / queryable /
    /// token id spaces (`vendor/zenoh-pico/src/session/interest.c`:
    /// `_z_interests_local` list keyed by `_id`). Mirrors zenoh-pico's
    /// `_z_get_entity_id` consumed by
    /// `_z_register_liveliness_subscriber`
    /// (`vendor/zenoh-pico/src/net/liveliness.c:169-198`); first call
    /// returns `0` matching the post-increment-from-zero convention.
    /// `Relaxed` ordering — uniqueness is the only invariant.
    pub next_outbound_interest_id: AtomicU64,

    /// R311y72 — outbound ENTITY id generator for the `SourceInfo.eid` an
    /// entity (today the `ext-pubsub-advanced-publisher`) stamps onto its
    /// samples. zenoh-pico keeps ONE shared `_z_get_entity_id` for every
    /// entity (pub / sub / queryable / token); wz already split the wire
    /// id-spaces per purpose (request / token / interest above), so the
    /// SourceInfo entity id gets its own counter rather than borrowing the
    /// token-id space (R311y71 review: minting a publisher eid from
    /// `alloc_next_token_id` conflated two id namespaces).
    /// `SourceInfo.eid` is a `u32`; the counter is an `AtomicU64` only so that
    /// it can stand one past `u32::MAX`, which is how
    /// `Self::alloc_next_entity_id` knows every id is spent.
    /// `Relaxed`; first call returns `0`.
    pub next_outbound_entity_id: AtomicU64,

    /// The node's ids, for a link of a node whose faces share an application half: the token,
    /// interest and entity ids are taken from them in place of the three counters above, so every
    /// link of the node numbers from one space ([`NodeIds`]). `None` for a session alone, which
    /// numbers its own. Installed before the session declares or asks anything
    /// ([`SessionLinkActions::share_node_ids`]).
    #[cfg(feature = "shared-application-half")]
    node_ids: R::Mutex<Option<alloc::sync::Arc<NodeIds>>>,

    /// R311y205 (transport-multilink IMPL-2b-iii) — the aggregation link set: the
    /// `R::Shared<LinkState>` of every physical link that carries this ONE logical
    /// session (the wz mirror of zenoh's `TransportUnicastUniversal.links`). Each
    /// entry is the SAME pointer the link's own [`SessionLinkActions`] binding
    /// holds as `self.link`, so a per-link F2 / lease write through the binding is
    /// seen here, and vice-versa. EMPTY for a non-aggregating session (feature-off
    /// builds omit the field; feature-on single-link sessions never push into it)
    /// — `TxRoute::select_link` then returns `None` and `send_wire` keeps its
    /// single-link `self.link` path. The reliability-routed send selects a target
    /// from this set; the session-send gate is the OR over these links'
    /// `transport_available`, so the session survives until the set empties.
    ///
    /// Why the set is `std`'s lock and not the runtime's: [`LinkSet`].
    #[cfg(feature = "transport-multilink")]
    pub links: LinkSet<R>,
}

/// What the session's establishment learned of its peer and agreed with it, as one row of
/// [`SessionFacts`]: written as each handshake message is admitted, read together by the receive
/// and send paths that judge the next one.
pub struct HandshakeFacts {
    /// Cookie material captured from a peer's InitAck via
    /// `handle_inbound`. When populated this overrides
    /// `params.cookie` on the OpenSyn outbound, implementing the
    /// RFC §5.M echo contract on the Initiator side.
    pub inbound_cookie: Option<SessionBytes<COOKIE_MAX>>,
    /// R2782 — whether this initiator has sent its OpenSyn and not yet taken
    /// an OpenAck: the one window in which an OpenAck means anything.
    ///
    /// The initiator's twin of the acceptor's spent cookie nonce. Upstream's
    /// opener awaits exactly one OpenAck after its OpenSyn, inside one call,
    /// and a second has no reader. wz's parse step used to apply every
    /// OpenAck's `initial_sn` and lease, so a replay after `Established`
    /// was MEASURED to reset the RX SN baseline and re-deliver a frame the
    /// session had already delivered. Set by the OpenSyn send, read by the
    /// admission predicate, cleared by the admission it grants.
    pub awaiting_open_ack: bool,
    /// R86 — `zid` field captured from the most recent inbound
    /// `InitSyn` frame (`InboundFrame::Init { is_ack: false, .. }`).
    /// The Accepting side reads this slot inside
    /// `send_init_ack_with_cookie` to bind the outbound cookie's
    /// HMAC input to the peer's claimed identity per RFC §5.M
    /// anti-amplification: `cookie = HMAC-SHA256(cookie_signing_key,
    /// peer_zid)[..16]`. An absent slot means no InitSyn has
    /// arrived yet (handshake hasn't started) and the action falls
    /// back to `params.cookie` verbatim — callers that need strict
    /// HMAC-only behavior must validate the slot before signalling
    /// `inbound.start`. A zid by type: the parser refused an INIT whose zid
    /// is zero ([`crate::parse_error::InboundParseError::InvalidZid`]).
    pub inbound_peer_zid: Option<SessionZid>,
    /// R311qh — the remote peer's zid learned at handshake, captured for the
    /// ROUTING layer from BOTH the inbound InitSyn (Accepting side) and the
    /// inbound InitAck (Initiating side) — the remote peer's stable network
    /// identity, the key a peer-mesh routing graph keys faces on. Distinct from
    /// [`inbound_peer_zid`](Self::inbound_peer_zid) by design: that slot is the
    /// R86 Accepting-side cookie-HMAC capture (InitSyn only —
    /// `r86_handle_inbound_init_ack_does_not_overwrite_peer_zid` forbids InitAck
    /// touching it, to avoid cross-role confusion), whereas this slot is the
    /// role-agnostic remote identity a face exposes once Established. Reset on
    /// re-handshake alongside the other captured slots.
    pub remote_peer_zid: Option<SessionZid>,
    /// The zid of the node this session's dial was made for, or `None` for a
    /// dial made to a locator alone (decision D4 of
    /// `docs/session-lifecycle-intent.md`). Set by the opener before the
    /// handshake ([`SessionLinkActions::expect_peer_zid`]); read once, at the InitAck
    /// ([`SessionLinkActions::init_ack_zid_acceptable`]). An input of the dial, not a fact
    /// learned on the wire, so a re-handshake does not reset it: the same
    /// session dials again for the same node.
    pub(crate) expected_peer_zid: Option<[u8; crate::credential_identity::CREDENTIAL_ZID_BYTES]>,
    /// The first sequence number this link announces in its Open, stated for the link's endpoint
    /// in place of the origin derived from the two zids ([`SessionLinkActions::state_initial_sn`]);
    /// `None` announces the derived one. An input of the link, as `expected_peer_zid` is,
    /// so a re-handshake does not reset it: a redial announces the same origin.
    #[cfg(feature = "link-settings")]
    pub(crate) stated_initial_sn: Option<u64>,
    /// How a second link to this link's node, gone the other way, is judged against it, stated
    /// for the link's endpoint in place of the session's `crossing-links`
    /// ([`SessionLinkActions::state_crossing`]); `None` for the session's. An input of the link,
    /// as `stated_initial_sn` is, so a re-handshake does not reset it.
    #[cfg(feature = "link-settings")]
    pub(crate) stated_crossing: Option<crate::policy::CrossingLinks>,
    /// The statements made for nodes, by which this link, taken on a listener, answers the node
    /// its InitSyn names ([`SessionLinkActions::answer_nodes_with`]); empty for a link that answers
    /// every node alike. An input of the link, as `stated_initial_sn` is: a stateless acceptor
    /// reads it again when the cookie its OpenSyn echoes names the node once more.
    #[cfg(all(feature = "link-settings", feature = "session-unicast-accept"))]
    pub(crate) node_answers: crate::link_settings::NodeAnswers,
    /// The statement of the node this link answers, once its InitSyn, or the cookie its OpenSyn
    /// echoes, names a node one is made for: its lease, keep-alive, origin and crossing are read
    /// in place of the link's own, and its width and batch bound the caps its InitAck answers.
    /// Learned on the wire, so let go of with the peer's zid.
    #[cfg(all(feature = "link-settings", feature = "session-unicast-accept"))]
    pub(crate) answered_node: Option<crate::link_settings::LinkSettings>,
    /// R311td — the remote peer's WhatAmI role as the 2-bit INIT wire form
    /// (`InitBody::whatami()` = `cbyte & 0x03`: 0 Router, 1 Peer, 2 Client),
    /// captured at handshake from BOTH the inbound InitSyn (Accepting side) and
    /// the inbound InitAck (Initiating side), alongside
    /// [`remote_peer_zid`](Self::remote_peer_zid). Stored RAW — the 2-bit wire
    /// datum, NOT the API-form role byte: session-core is `#![no_std]` and
    /// routing-agnostic, so the routing boundary (the wz-runtime-tokio forwarder)
    /// maps it to the graph's API-form WHATAMI_* role, exactly as it maps the raw
    /// `peer_zid` bytes to a routing `Zid`. Reset on re-handshake alongside the
    /// other captured slots. The gossip-policy prerequisite ("F1"): the graph can
    /// record a neighbour's real role instead of assuming peer.
    pub peer_whatami: Option<u8>,
    /// R89 — `cookie` field captured from the most recent inbound
    /// `OpenSyn` frame (`InboundFrame::Open { is_ack: false, .. }`).
    /// Set by `handle_inbound` for the Accepting side; consumed by
    /// the `cookie_valid()` guard which re-computes the expected
    /// HMAC-SHA256(cookie_signing_key, inbound_peer_zid)[..16] and
    /// compares it against this slot. RFC §5.M anti-amplification
    /// closes the loop opened by R86: R86 mints the cookie on the
    /// outbound InitAck; R89 verifies the same cookie on the
    /// inbound OpenSyn echo.
    ///
    /// Distinct from `inbound_cookie` (R62) which captures the
    /// Initiator-side InitAck.body.cookie for OpenSyn echo. Those
    /// two slots model the same wire field on opposite sides of
    /// the handshake — one slot per role keeps the dispatch
    /// unambiguous.
    #[cfg(feature = "session-unicast-accept")]
    pub inbound_opensyn_cookie: Option<SessionBytes<COOKIE_MAX>>,
    /// R311y578 — the NEGOTIATED protocol patch level for this session
    /// (zenoh `TransportConfigUnicast::patch`). Seeded at
    /// [`crate::extpatch::CURRENT_PATCH`] (wz's own announcement, R121f1)
    /// and `min()`-capped against the peer's Init announcement by
    /// `SessionLinkActions::negotiate_patch_against_peer`, which is zenoh-pico's
    /// `if (iam._patch > tmsg._patch) iam._patch = tmsg._patch`
    /// (`transport.c:237-241`) on both sides.
    ///
    /// `None` until the first Init frame is admitted, and that is the point
    /// of the `Option` rather than a `u8` seeded at `CURRENT_PATCH`: before
    /// an exchange there IS no negotiated level, and a session that never
    /// saw an Init — a fixture, a mid-flow attach, a replay that starts
    /// after establishment — must not be handed wz's own announcement as
    /// though the peer had agreed to it. It reads back as
    /// [`crate::extpatch::NO_PATCH`], which keeps the markers off, which is
    /// the conservative direction: it reassembles chains a strict reader
    /// would refuse, rather than refusing chains a real peer is sending.
    ///
    /// Its one consumer today is
    /// `SessionLinkActions::fragmentation_markers_negotiated`, the gate on the Fragment
    /// `0x2 First` / `0x3 Drop` chain-boundary rules. Ungated by feature:
    /// the level is core establishment state that wz already puts on the
    /// wire in every build, and a session that cannot read it back would
    /// silently pin the markers off.
    pub negotiated_patch: Option<u8>,
    /// R2539 — the PEER's region identity, as announced on its Init
    /// (zenoh `State::other_region_name`, set by `recv_init_syn` on the
    /// acceptor and `recv_init_ack` on the initiator).
    ///
    /// `None` before any Init is admitted AND when the peer announced none;
    /// the two are not distinguished, exactly as upstream does not
    /// distinguish them — its state field starts `None` and a peer without a
    /// region leaves it `None`.
    pub peer_region: Option<crate::extregion::RegionName>,
    /// R2858 — the bound the PEER announced for us on its Open (zenoh
    /// `RecvOpenSynOut::other_bound` / `RecvOpenAckOut::other_bound`, which the
    /// transport keeps as `get_bound()`). `None` when it announced none, which
    /// is what every peer on the default gateway preset does. Written by every
    /// admitted Open, so a reconnect cannot inherit the last session's value.
    pub peer_remote_bound: Option<crate::extbound::Bound>,
    /// Item 751 — the bound this session announces for its peer, decided by
    /// [`SessionLinkActions::decide_local_remote_bound`](crate::session_actions::SessionLinkActions::decide_local_remote_bound)
    /// once the peer's facts are known and
    /// staged onto the Open it sends. `None` announces nothing.
    pub local_remote_bound: Option<crate::extbound::Bound>,
    /// R121d — sizing parameters parsed from the peer's inbound
    /// `InitSyn`. The Accepting side caps its outbound InitAck
    /// `seq_num_res / req_id_res / batch_size` to `min(own,
    /// peer)` per the wire-spec invariant
    /// `InitAck.size <= InitSyn.size`. The reference enforcement
    /// is in zenoh-pico/src/transport/unicast/transport.c:123-140
    /// (`_z_unicast_handshake_open`) where the initiator rejects
    /// an InitAck that announces values larger than its own
    /// InitSyn with `_Z_ERR_TRANSPORT_OPEN_SN_RESOLUTION`. Empty
    /// slot means no InitSyn has been parsed yet (handshake
    /// hasn't started) and `encode_init_with_role(is_ack=true)`
    /// falls back to this node's own advertisement — test paths that
    /// emit InitAck directly without an inbound parse cycle
    /// (R60, layer3_init_body) continue to work.
    pub inbound_peer_init_caps: Option<PeerInitCaps>,
}

impl HandshakeFacts {
    /// Whether the negotiated patch level has the peer mark its fragment chains' boundaries, read
    /// off this row by every reader that holds it already, so the rule is written once.
    pub(crate) fn fragmentation_markers(&self) -> bool {
        crate::extpatch::has_fragmentation_markers(
            self.negotiated_patch.unwrap_or(crate::extpatch::NO_PATCH),
        )
    }

    /// The first sequence number this link announces in place of the derived one: the statement's
    /// of the node it answers, else its endpoint's.
    #[cfg(feature = "link-settings")]
    pub(crate) fn stated_origin(&self) -> Option<u64> {
        #[cfg(feature = "session-unicast-accept")]
        if let Some(origin) = self.answered_node.and_then(|node| node.initial_sn) {
            return Some(origin);
        }
        self.stated_initial_sn
    }

    /// The crossing rule stated for this link: the statement's of the node it answers, else its
    /// endpoint's; `None` for the session's.
    #[cfg(feature = "link-settings")]
    pub(crate) fn stated_crossing_rule(&self) -> Option<crate::policy::CrossingLinks> {
        #[cfg(feature = "session-unicast-accept")]
        if let Some(crossing) = self.answered_node.and_then(|node| node.crossing) {
            return Some(crossing);
        }
        self.stated_crossing
    }

    /// Answer the node the InitSyn, or the cookie its OpenSyn echoes, named (the peer's zid this
    /// row holds) by the statement made for it, and `caps`, the peer's sizing caps, bounded by
    /// that statement's width and batch, so the InitAck answers within them and every reader of
    /// the negotiated ring and batch reads what it answered. A node no statement is made for is
    /// answered as the link's own statement says, `caps` as they are.
    // Read where an InitSyn is recorded or a cookie restored; a build that does neither names no
    // node to answer.
    #[cfg(all(
        feature = "link-settings",
        feature = "session-unicast-accept",
        any(feature = "codec-init-body", feature = "accept-cookie")
    ))]
    pub(crate) fn answer_node(&mut self, caps: PeerInitCaps) -> PeerInitCaps {
        let node = self
            .inbound_peer_zid
            .as_deref()
            .and_then(|zid| self.node_answers.of(zid));
        self.answered_node = node;
        let Some(node) = node else {
            return caps;
        };
        PeerInitCaps {
            seq_num_res: node.sn_resolution.map_or(caps.seq_num_res, |width| {
                width.wire_code().min(caps.seq_num_res)
            }),
            batch_size: node
                .batch_size
                .map_or(caps.batch_size, |batch| batch.min(caps.batch_size)),
            ..caps
        }
    }
}

/// What an OpenAck's admission answered (`SessionLinkActions::admit_open_ack`), under the
/// condition of the admission that returns it.
#[cfg(all(
    feature = "codec-open-body",
    any(
        wz_frame_admission,
        all(test, feature = "alloc", not(feature = "session-slot"))
    )
))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OpenAckAdmission {
    /// It was the one awaited, and the session took it.
    Taken,
    /// None was awaited: it is dropped and nothing of it is taken.
    NotAwaited,
    /// Its remote bound is present and invalid: the handshake is refused and nothing of it is
    /// taken.
    BoundRefused,
}

/// Every fact a session keeps under a lock, under its one lock (`SessionCore`'s `facts`), as
/// zenoh-pico keeps its transport under one mutex. A door lends it to a closure that takes no other
/// lock and calls nothing outside this crate, so the lock is a leaf: a holder of a conduit, of the
/// declaration log or of an authentication dispatch may take it, and a holder of it takes none of
/// them. What stays outside does so for that reason: the authentication dispatches and the egress
/// gate call code installed from outside, the declaration log is held across the sends of a replay
/// turn, and the handshake chains and the held answer are written in place where the session is
/// built.
pub struct SessionFacts {
    /// The handshake's row.
    pub handshake: HandshakeFacts,
    /// How many times each action of the machine ran ([`SessionLinkActions::trace_snapshot`]);
    /// held only by a build that keeps the counters (`action-trace`).
    #[cfg(feature = "action-trace")]
    pub trace: ActionTrace,
    /// R311y813 — the per-handshake nonce that binds the Accepting side's
    /// cookie to THIS handshake, the wz analogue of the `cookie_nonce` zenoh
    /// keeps in its own accept state and compares the OpenSyn echo against
    /// (`unicast/establishment/accept.rs:359-395` mints, `:500-503` rejects a
    /// mismatch as "Unknown cookie").
    ///
    /// Both the mint (`SessionActionsBinding::send_init_ack_with_cookie`)
    /// and the verify (`SessionLinkActions::cookie_valid`) read THIS slot, so the acceptor
    /// admits exactly the cookie it minted for the handshake it is in. Before
    /// this slot existed the two sides agreed on a value derived from
    /// `(deploy key, peer zid)` alone, which is constant for the life of the
    /// process — a captured OpenSyn echo replayed forever.
    ///
    /// `None` is FAIL-CLOSED and is the only default. The nonce is drawn INSIDE
    /// the InitAck path, once per handshake, as upstream draws it
    /// (`io/zenoh-transport/src/unicast/establishment/accept.rs` @ `let nonce: u64 = prng.gen();`)
    /// and rejects a mismatched echo
    /// (`io/zenoh-transport/src/unicast/establishment/accept.rs` @ `if input.cookie_nonce != cookie.nonce {`):
    /// a value drawn once per BUNDLE would hand two handshakes on one bundle the
    /// same sixteen cookie bytes. The source is the session's one source, which
    /// the session's handshake binding holds ([`SessionActionsBinding`], as the
    /// runtime's [`SessionRuntime::EntropyDraw`])
    /// and hands to [`SessionLinkActions::draw_cookie_nonce`]; this bundle, which is one link's,
    /// keeps none. A source that FAILS clears the nonce, so the acceptor mints no
    /// HMAC cookie and its `cookie_valid` denies every OpenSyn; it does NOT fall
    /// back to the un-bound derivation, because a fallback is indistinguishable
    /// from the defect this slot removes.
    ///
    /// Survives `SessionLinkActions::reset_for_reopen` alongside the ext-chain staging slots
    /// and the auth challenge nonce; the next InitAck draws over it.
    ///
    /// R2782 — and it is SPENT by the OpenSyn it admits
    /// (`SessionLinkActions::admit_open_syn`), so it binds exactly one:
    /// upstream's is a value its accept path carries from `send_init_ack` into
    /// `recv_open_syn` and then drops. A nonce that stayed let a replay of
    /// the admitting OpenSyn be admitted again after `Established`. The next
    /// handshake draws its own at InitAck.
    pub cookie_nonce: Option<u64>,
    /// R2566 — WHO the accept-side handshake authenticated, once it has.
    ///
    /// The wz analogue of the `UsrPwdId` zenoh puts on the transport
    /// (`io/zenoh-transport/src/unicast/authentication.rs` @ `set_username`).
    /// Until this slot existed there was nowhere for the value to go, which is
    /// why `UsrPwdMethod` decoded the username and dropped it and why the ACL
    /// username subject read as an ACL-layer deferral: the gap was the absence
    /// of this field, not a missing rule upstairs.
    ///
    /// It lives HERE rather than on the `auth` dispatch beside the method that
    /// learned it, because the dispatch persists across `reset_for_reopen` and
    /// an identity must not outlive the handshake that earned it. Cleared there
    /// with the rest of the per-handshake state, so a re-handshake that fails or
    /// authenticates a different principal cannot be read through a stale value.
    #[cfg(feature = "session-extauth")]
    pub peer_auth_id: Option<crate::auth_dispatch::AuthIdentity>,
    /// R2774 — what THIS node offers, kept APART from what was negotiated.
    ///
    /// Each negotiated capability below (`is_lowlatency`, `is_qos`,
    /// `qos_link`, `is_compression`, `is_shm`) is seeded from an offer and
    /// then merged against the peer IN ITS OWN SLOT, so once a link has
    /// negotiated, the slot can no longer say what was offered. Every merge
    /// moves one way — `&=`, `min()`, a band that only narrows — so a slot
    /// reused as the next handshake's starting point decays with each link.
    /// This is where the offer survives the merge, and `return_to_offer` is
    /// what reads it back at a handshake boundary.
    ///
    /// Upstream never needed the split: its node config is the manager's, and
    /// each link builds its establishment state from it and drops that state
    /// when the link is done
    /// (`io/zenoh-transport/src/unicast/establishment/open.rs` @ `ext::qos::StateOpen::new(manager.config.unicast.is_qos`).
    ///
    /// Written only by the `set_*_offer` setters (and `apply_offer`, through
    /// them) and `set_qos_link_metadata`; never by a merge.
    pub offer: crate::transport_mode::SessionOffer,
    /// transport-lowlatency — the negotiated lowlatency capability for THIS
    /// session (zenoh `TransportConfigUnicast::is_lowlatency`). Seeded with the
    /// local offer (`SessionLinkActions::set_lowlatency_offer`) at bring-up, then ANDed
    /// against the peer's InitSyn / InitAck offer
    /// (`SessionLinkActions::negotiate_lowlatency_against_peer`, zenoh
    /// `is_lowlatency &= other_ext.is_some()`). When true post-establishment,
    /// the lean tx / rx data path drops the Frame(sn) wrapper + fragmentation
    /// (the wz mirror of zenoh `TransportUnicastLowlatency`).
    #[cfg(feature = "transport-lowlatency")]
    pub is_lowlatency: bool,
    /// Item 751 — how THIS node's south is partitioned, which decides the bound
    /// this session announces for its peer on its own Open (zenoh's transport
    /// manager `bound_callback`, which the runtime builds from `gateway/south`).
    /// `Auto`, the pin's preset, announces nothing.
    pub south_partition: crate::region_partition::SouthPartition,
    /// transport-qos (R311y215) — the negotiated QoS-transport capability for
    /// THIS session (zenoh `TransportConfigUnicast::is_qos`). Seeded with the
    /// local offer (`SessionLinkActions::set_qos_offer`) at bring-up, then ANDed with the
    /// peer's Init `ext_qos` offer (`SessionLinkActions::negotiate_qos_against_peer`, zenoh
    /// "both sides QoS or NoQoS"). When true it selects `Priority::NUM`
    /// per-priority SN conduits (else 1) and lets a non-DEFAULT Frame carry the
    /// `ext_qos` priority. Mutually exclusive with `is_lowlatency` (guarded at
    /// `SessionLinkActions::set_qos_offer`).
    #[cfg(feature = "transport-qos")]
    pub is_qos: bool,
    /// session-extqos (R311y506) — the per-link QoS METADATA half of the
    /// establishment state (zenoh `State::QoS { priorities, reliability }`,
    /// seeded from the endpoint's `prio=` / `rel=` metadata by
    /// `StateOpen::new` / `StateAccept::new`). Seeded locally by
    /// [`SessionLinkActions::set_qos_link_metadata`] at bring-up, then REPLACED
    /// by the directional merge against the peer's `QoSLink` body
    /// ([`SessionLinkActions::negotiate_qos_link_against_peer`]). Both fields
    /// `None` — the default — is exactly the state the presence-only UNIT ext
    /// encodes, so an un-configured `session-extqos` build is byte-identical on
    /// the wire to a bare `transport-qos` one.
    #[cfg(feature = "session-extqos")]
    pub qos_link: crate::extqos::QosLinkState,
    /// transport-compression — the negotiated compression capability for THIS
    /// session (zenoh `TransportConfigUnicast::is_compression`). Seeded with the
    /// local offer (`SessionLinkActions::set_compression_offer`) at bring-up, then ANDed
    /// against the peer's InitSyn / InitAck offer
    /// (`SessionLinkActions::negotiate_compression_against_peer`, zenoh
    /// `is_compression &= other_ext.is_some()`). When true post-establishment,
    /// every outbound batch is lz4-wrapped at `TransportTx::emit_on_link` and every
    /// inbound batch is un-wrapped at `drive::dispatch_datagram`
    /// (the wz mirror of zenoh's per-batch compression).
    #[cfg(feature = "transport-compression")]
    pub is_compression: bool,
    /// transport-shm — the negotiated SHM capability for THIS session (zenoh
    /// `negotiated_to_use_shm`). R3a: always false (the inert data-path
    /// machinery never fires); R3b's Z_EXT_SHM 0x2 challenge-response handshake
    /// flips it, after which an SHM-backed Put sends a descriptor + the 0x2 body
    /// marker instead of the bytes.
    #[cfg(feature = "transport-shm")]
    pub is_shm: bool,
    /// The key expressions this node declared, by the id it gave each (zenoh-pico's
    /// `_z_session_t._local_resources`): what a later aliased publish, a loopback delivery and
    /// a received `M=0` alias resolve against. Either this link keeps them, recorded as
    /// `SessionLinkActions::send_declare_keyexpr` sends each and forgotten as `SessionLinkActions::send_undeclare_kexpr`
    /// retracts it, or the session keeps one table for all its links and this link keeps none
    /// and reads none (`SessionLinkActions::keep_no_keyexprs`).
    ///
    /// A mutex rather than a read-write lock: it is written when a key is declared (rare) and
    /// read one id at a time on the publish path, where a read-write lock's write penalty would
    /// outweigh the read parallelism it buys.
    #[cfg(feature = "alloc")]
    own_keyexprs: crate::declared_keyexprs::LinkKeyexprs,
    /// The key expressions this link declared while an egress gate judged it
    /// (`SessionLinkActions::set_egress_gate`), by the id it sent each under: what the gate reads a
    /// key named by one of those ids as. Kept here whoever keeps the session's own table, which a
    /// session of several links holds where no gate can read it; empty on a link with no gate.
    #[cfg(wz_egress_gate)]
    egress_keys: crate::declared_keyexprs::DeclaredKeyexprs<crate::bounded::Heap>,
    /// The link's key-wire form (`key-wire-forms`) and what it knows of the key ids every node of
    /// the deployment shares (`shared-key-ids`), installed by the engine that opened the link
    /// ([`SessionLinkActions::install_link_keys`]): the dictionary and the key form of the queries
    /// it is answering. An id the dictionary holds names its key in this node's space
    /// as well as the peer's, so [`SessionLinkActions::resolve_outbound_mapping`] answers it when no
    /// declaration of ours does, and a declaration or a message this node sends by such an id
    /// needs no `DeclareKeyExpr` first.
    #[cfg(feature = "key-wire-forms")]
    link_keys: crate::shared_key_ids::LinkKeys,
    /// §5.21 routing-namespace — the per-participant EGRESS prefix (the wz
    /// mirror of zenoh's `Namespace` decorator value). `None` until the AP
    /// layer installs it at session bring-up via `SessionLinkActions::set_namespace` (the
    /// `is_lowlatency` config-set-at-bringup pattern). A non-`None` value makes
    /// every LOCAL-ORIGIN send under this link relative to the namespace.
    /// Applied at the THREE local-origin emit paths: the unicast
    /// `Tp::send_network_message` arm (Push/Request/Declare/Interest) and the
    /// `send_response` reply seam — both ABOVE the shared `send_network_message`
    /// forwarder floor, so a router relay (which calls the floor directly) is
    /// never re-namespaced — plus the reconnect declaration replay
    /// (`SessionLinkActions::replay_one`), which re-decorates explicitly because it
    /// dispatches BELOW the floor (it cannot share the floor's decoration without
    /// also re-namespacing relays). Set once, but behind the runtime mutex
    /// because the bundle is shared `Arc` by install time.
    #[cfg(feature = "routing-namespace")]
    pub namespace_egress: Option<OwnedNonWildKeyExpr>,
    /// §5.21 routing-namespace — the stateful per-session INGRESS decorator
    /// (the `ENamespace` mirror): strips the namespace from inbound keyexprs,
    /// drops out-of-namespace messages, and correlates id-only undeclares
    /// against the declares it dropped. Its blocked-id / incomplete-alias state
    /// persists ACROSS frames for the session lifetime, so it lives in this
    /// per-unicast-link bundle (not a per-iteration local). `None` until
    /// `SessionLinkActions::set_namespace` installs it; asked of each record the receive
    /// walks where its frame lies (`NamespaceAdmit`).
    #[cfg(feature = "routing-namespace")]
    pub namespace_ingress: Option<NamespaceIngress>,
    /// R311y205 (transport-multilink IMPL-2b-ii) — the 0x4 Z_EXT_MULTILINK
    /// establishment dispatch, installed by the AP layer at session bring-up when
    /// `max_links > 1` (the `install_auth_dispatch` discipline). `None` = this
    /// session does not negotiate multilink (feature-on max_links=1, or a link
    /// whose deploy did not enable aggregation) → the handshake emits NO 0x4 ext,
    /// byte-identical to a non-multilink handshake. Holds the rsa-free
    /// [`MultiLinkDispatch`](crate::extmultilink::MultiLinkDispatch) driving one
    /// ephemeral-pubkey method injected from the AP crate.
    #[cfg(feature = "transport-multilink")]
    pub multilink: Option<crate::extmultilink::MultiLinkDispatch>,
    /// R311y205 (transport-multilink IMPL-2b-ii) — the peer's ephemeral multilink
    /// pubkey, captured (as its canonical encoded ZPublicKey bytes) from the 0x4
    /// handshake and bound into this session's identity. The join gate compares a
    /// second link's captured pubkey against this (byte-equality IS config-
    /// equality on the ephemeral key, the wz analogue of zenoh's
    /// `init_existing_transport_unicast` pubkey check); a mismatch is an INVALID
    /// close, a match authorizes `add_link`. `None` until the 0x4 handshake
    /// completes (or on a non-multilink session).
    #[cfg(feature = "transport-multilink")]
    pub multilink_pubkey: Option<alloc::vec::Vec<u8>>,
}

/// What the handshake told the session of its peer, read in one hold of the facts' lock
/// ([`SessionLinkActions::peer_facts`]): the reader of several of them, as the face a link brings
/// up is, takes the lock once where each fact's own door would take it once for each.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PeerFacts {
    /// As [`SessionLinkActions::peer_session_zid`].
    pub zid: Option<SessionZid>,
    /// As [`SessionLinkActions::peer_whatami_wire`].
    pub whatami: Option<u8>,
    /// As [`SessionLinkActions::peer_remote_bound`].
    pub remote_bound: Option<crate::extbound::Bound>,
    /// The capabilities the peer's INIT carried, which
    /// [`SessionLinkActions::negotiated_batch_mtu`] reads.
    pub init_caps: Option<PeerInitCaps>,
}

/// One door per fact the session keeps under its lock ([`SessionFacts`]): the fact, lent to `f` for
/// the length of the call. A caller names the fact and not the lock that guards it. `f` runs with
/// the lock held: it must not open another door, take another lock or call out of this crate.
macro_rules! fact_doors {
    ($( $(#[$m:meta])* $door:ident => $($path:ident).+: $ty:ty, )*) => {
        impl<R: SessionRuntime, T: TimeSource> SessionCore<R, T> {
            $(
                $(#[$m])*
                #[doc = concat!("The session's `", stringify!($($path).+), "`, lent to `f` under its lock.")]
                #[inline]
                pub fn $door<U>(&self, f: impl FnOnce(&mut $ty) -> U) -> U {
                    R::with_own_lock(&self.facts, |facts| f(&mut facts.$($path).+))
                }
            )*

            /// Every fact of the session, lent to `f` under its one lock: for a reader or a writer
            /// of several facts at once, which then takes the lock once.
            #[inline]
            pub fn with_facts<U>(&self, f: impl FnOnce(&mut SessionFacts) -> U) -> U {
                R::with_own_lock(&self.facts, f)
            }
        }
    };
}

fact_doors! {
    #[cfg(feature = "action-trace")]
    fact_trace => trace: ActionTrace,
    fact_inbound_cookie => handshake.inbound_cookie: Option<SessionBytes<COOKIE_MAX>>,
    fact_awaiting_open_ack => handshake.awaiting_open_ack: bool,
    fact_inbound_peer_zid => handshake.inbound_peer_zid: Option<SessionZid>,
    fact_remote_peer_zid => handshake.remote_peer_zid: Option<SessionZid>,
    fact_peer_whatami => handshake.peer_whatami: Option<u8>,
    #[cfg(feature = "session-unicast-accept")]
    fact_inbound_opensyn_cookie => handshake.inbound_opensyn_cookie: Option<SessionBytes<COOKIE_MAX>>,
    fact_cookie_nonce => cookie_nonce: Option<u64>,
    #[cfg(feature = "session-extauth")]
    fact_peer_auth_id => peer_auth_id: Option<crate::auth_dispatch::AuthIdentity>,
    fact_offer => offer: crate::transport_mode::SessionOffer,
    #[cfg(feature = "transport-lowlatency")]
    fact_is_lowlatency => is_lowlatency: bool,
    fact_negotiated_patch => handshake.negotiated_patch: Option<u8>,
    fact_peer_region => handshake.peer_region: Option<crate::extregion::RegionName>,
    fact_peer_remote_bound => handshake.peer_remote_bound: Option<crate::extbound::Bound>,
    fact_south_partition => south_partition: crate::region_partition::SouthPartition,
    fact_local_remote_bound => handshake.local_remote_bound: Option<crate::extbound::Bound>,
    #[cfg(feature = "transport-qos")]
    fact_is_qos => is_qos: bool,
    #[cfg(feature = "session-extqos")]
    fact_qos_link => qos_link: crate::extqos::QosLinkState,
    #[cfg(feature = "transport-compression")]
    fact_is_compression => is_compression: bool,
    #[cfg(feature = "transport-shm")]
    fact_is_shm => is_shm: bool,
    fact_inbound_peer_init_caps => handshake.inbound_peer_init_caps: Option<PeerInitCaps>,
    #[cfg(feature = "routing-namespace")]
    fact_namespace_egress => namespace_egress: Option<OwnedNonWildKeyExpr>,
    #[cfg(feature = "routing-namespace")]
    fact_namespace_ingress => namespace_ingress: Option<NamespaceIngress>,
    #[cfg(feature = "transport-multilink")]
    fact_multilink => multilink: Option<crate::extmultilink::MultiLinkDispatch>,
    #[cfg(feature = "transport-multilink")]
    fact_multilink_pubkey => multilink_pubkey: Option<alloc::vec::Vec<u8>>,
}

/// A link's time stamps: milliseconds on the session's clock, `None` until first taken. The link
/// keeps each in a word of its own and reads them into this row, which is a copy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LinkStamps {
    /// R311la — monotonic timestamp in milliseconds of the most recent
    /// successfully parsed inbound transport message of ANY kind
    /// (Frame, Fragment, KeepAlive, handshake, Close — everything but
    /// `Unknown`). Stamped once at the [`SessionLinkActions::handle_inbound`]
    /// success chokepoint, the zenoh-pico `_received` parity point
    /// (unicast/rx.c:88 marks the flag for every decoded message; the
    /// lease task expires only when nothing arrived in the window,
    /// lease.c:141-149). The former R72b shape
    /// (`last_inbound_keepalive_at`, stamped in the KeepAlive arm
    /// alone) expired a peer that sent only data frames — and the
    /// R311kx TX suppression guarantees a busy peer sends no
    /// KeepAlives, so a sustained data flow was killed after one lease
    /// window. Consumers reach this through the
    /// [`crate::drive::lease_wake_deadline`] baseline
    /// (`max(established_at, this)`); an absent stamp falls back to
    /// Established entry per session-fsm §2.5.
    ///
    /// Storage is `u64` milliseconds since the
    /// [`SessionCore::clock`] epoch (R294: migrated from
    /// `std::time::Instant`). The lease comparator becomes a pure
    /// `u64` subtract `now_ms.saturating_sub(stamp_ms) >= lease_ms`;
    /// no `Duration` arithmetic, MCU-friendly (16-byte Duration
    /// halved to 8-byte u64), and the storage form matches the
    /// [`TimeSource::now_monotonic_ms`] contract that wz callers
    /// will use across AP + Phase W targets.
    pub last_inbound_at: Option<u64>,
    /// R84 — monotonic timestamp in milliseconds captured when the
    /// session FSM enters the `Established` state. Populated by the
    /// `record_established_at()` Lua action wired to the
    /// `Established.onentry` block in `session_fsm_unicast.scxml`.
    /// Consumers (specifically `check_lease_deadline`) fall back to
    /// this stamp when `last_inbound_at` is `None` so a peer that
    /// never sends anything after handshake still reaches
    /// `lease.expired -> Closing` per session-fsm §2.5 ("lease counts
    /// from Established entry"); the prior R77 behaviour was
    /// `NoBaseline` indefinitely in that case.
    ///
    /// Storage form and clock semantics match
    /// `last_inbound_at` — both are `u64` ms since the
    /// shared [`SessionCore::clock`] epoch (R294 migration
    /// from `std::time::Instant`); the lease comparator subtracts
    /// them as pure `u64` arithmetic.
    pub established_at: Option<u64>,
    /// The instant the link's current keepalive tick began: `None` until the first tick ends,
    /// when the establishment stamp is the tick's start. A tick lasts the session's keepalive
    /// interval and ends at its judge (`crate::drive::check_keepalive_deadline`), which sends a
    /// KeepAlive only if the line did not speak in it, as zenoh-pico's keep-alive task does with
    /// its `_transmitted` flag (`src/transport/unicast/lease.c`), and starts the next tick at
    /// its own time. What a frame sets is the link's transmitted mark, not this stamp, so a frame
    /// takes neither the clock nor this stamp. Storage form and clock epoch match
    /// `last_inbound_at` (u64 ms).
    pub keepalive_tick_at: Option<u64>,
}

#[cfg(not(feature = "session-slot"))]
use crate::due_word::{DueLend, DueWord};

/// The word a link's due lies in, as the bundle's form makes the link: a slot's bundle is made in
/// place by its slot (`SessionLinkActions::build_in`) and lent no row's word, so it keeps the plain
/// word; halves made for a holder (`HalvesMaking`) take the row's word where it lends one.
#[cfg(feature = "session-slot")]
type LinkDue<W> = crate::due_word::OwnDue<W>;
#[cfg(not(feature = "session-slot"))]
type LinkDue<W> = DueWord<W>;

/// R311y205 (transport-multilink IMPL-2a) — the PER-LINK state: exactly the 5
/// fields that belong to ONE physical link, not the logical session. Split out
/// of the former flat `SessionLinkActions`: `tx` is the link's transmit half
/// (its write seam and its F2 send gate among it), and the three stamps are the
/// per-link lease + keepalive baselines (a shared stamp would let a live link
/// keep a dead standby link's lease fresh so it is never reaped). A later multilink slice
/// gives each physical link its own `LinkState` while N of them share ONE
/// [`SessionCore`]; at N=1 (every build today) one `LinkState` pairs with one
/// `SessionCore` inside [`SessionLinkActions`] (both behind the `R::Shared`
/// pointer), behavior / wire / data-plane identical to the pre-split struct.
/// Parameterised by `R` only — none of its fields name the clock `T`.
pub struct LinkState<R: SessionRuntime> {
    /// The link's transmit half ([`crate::transport_tx::LinkTx`]): its driver, its send gate,
    /// whether its line spoke in the keepalive tick, whether its batches are compressed, its
    /// registry cells, its shared-memory handoff as a sender and the slots it lent for open batch
    /// frames. A send reads nothing else of the link, so the walk borrows this half alone
    /// ([`crate::transport_tx::TxRoute::own`]).
    pub tx: crate::transport_tx::LinkTx<R>,
    /// The link's time stamps ([`LinkStamps`]), each a word of the runtime's and none under a
    /// lock: the receive stamps every message, and the lease and keepalive deadlines read them
    /// at every step of the link. Reached through [`Self::stamps()`], the `fact_*` doors and
    /// the deadlines' read while their duty is armed.
    stamps: StampWords<R::Word>,
    /// The link's lease and keep-alive due, the column a drive loop's one wait reads: the first
    /// instant either is to be judged, as the session's timers last read it
    /// (`TransportTimers::fire_due`), `u64::MAX` while neither duty is armed. A write that may
    /// bring a deadline earlier (a stamp changed through a door or cleared, a lease adopted, a duty
    /// armed or lowered, the watch of the peer's declarations begun) re-arms it to be read anew at
    /// the next step ([`Self::rearm`]); what moves a deadline only later (a receipt, a frame sent,
    /// a tick ended) writes nothing here and is found when the held due comes, which reads the
    /// deadlines again: the lazy re-arm of a deferred timer, so a receipt costs one store. The word
    /// is the row's of the driver's table of links where the driver lends one
    /// (`HalvesMaking::lend_due`, `crate::due_word`), so the table's wait reads it with nothing
    /// of the link held; the link's own elsewhere.
    due_ms: LinkDue<R::Word>,
    /// The send limits this link was established with.
    #[cfg(wz_data_send)]
    tx_limits: TxLimits,
    /// Whether this link's keepalive worker runs: set by the FSM's
    /// `start_keepalive_worker` on `Established` entry and cleared by
    /// `stop_keepalive_worker` on its exit (and by
    /// [`SessionLinkActions::reset_for_reopen`]). It is what the drive loops'
    /// [`crate::drive::keepalive_wake_deadline`] and
    /// [`crate::drive::check_keepalive_deadline`] read, so the duty the
    /// machine releases on leaving `Established` stops the emits with it: a
    /// session in `Closing` sends nothing after its Close frame.
    #[cfg(feature = "transport-keepalive")]
    keepalive_armed: core::sync::atomic::AtomicBool,
    /// Whether this link's lease monitor runs: set by the FSM's
    /// `start_lease_monitor` on `Established` entry and cleared by
    /// `stop_lease_monitor` on its exit (and by
    /// [`SessionLinkActions::reset_for_reopen`]). Unarmed, the link has no
    /// lease deadline ([`crate::drive::lease_wake_deadline`] is `None`) and
    /// [`crate::drive::check_lease_deadline`] raises nothing, so the machine
    /// is never told `lease.expired` outside the state that handles it.
    /// Raised and lowered through [`Self::set_lease_armed`] alone, which has the due read anew, as
    /// `keepalive_armed` is through `Self::set_keepalive_armed`.
    lease_armed: core::sync::atomic::AtomicBool,
    /// Where the link's session stands against its establishment, as the session machine's
    /// effects move it ([`EstablishPhase`]): the one answer to "is the session established"
    /// ([`SessionLinkActions::is_established`]) and to "did this transport reach a session" (the
    /// scope its Close names). The time the session was established at is `established_at`, a
    /// time that is never read as the phase.
    establish_phase: core::sync::atomic::AtomicU8,
    /// The reason this link's Close frame carries: written by the FSM's
    /// `set_close_reason_*` on the transition into `Closing`, read by
    /// `send_close_frame_with_reason` on its entry. `None` until a
    /// transition sets one, and again after
    /// [`SessionLinkActions::reset_for_reopen`], so a reader can tell a
    /// close this transport staged from none. Read it through
    /// [`SessionLinkActions::close_reason`]. A word of the runtime's
    /// ([`CloseReason::word_of`]) and not a lock: the step that stages it and a close of the
    /// program's, under another hold, each write it whole, and a read takes no lock, as the
    /// read of the link's facts at every step of its pump does.
    close_reason: R::Word,
    /// Whether this link's loop has taken the session's deleted transport
    /// ([`OutOfBandState::transport_deleted`]): set once the loop has raised it,
    /// and by the link the session-scope Close arrived on, which ends by that
    /// Close itself. Per link, because the deletion is owed to every link once.
    #[cfg(feature = "transport-multilink")]
    pub transport_deletion_taken: R::Mutex<bool>,
    /// The reliability class this link declared and negotiated, zenoh's `link.config.reliability`,
    /// and the priorities it carries, its `PriorityRange`: each `None` until a negotiation
    /// settles one. `TxRoute::select_link` pins a `(priority, reliability)` conduit to one link by
    /// them, on any link's sender, so they are words no lock guards ([`crate::link_class`]). A
    /// link that declared no class has its intrinsic one, as upstream's does
    /// (`io/zenoh-transport/src/unicast/universal/tx.rs`
    /// @ `.unwrap_or(Reliability::from(tl.link.link.is_reliable())),`), and one with no band is a
    /// candidate for its class at every priority.
    #[cfg(feature = "transport-multilink")]
    pub(crate) class: crate::link_class::LinkClass<R::Word>,
    /// R3123 (session-extshm) -- this link's handoff as a RECEIVER: the means of acknowledging the
    /// shared-memory slices its peer sends, opened from the counters the peer named in the Open
    /// message of THIS link. The other half of what
    /// `transport_tx::LinkTx::shm_tx` is, and for the same reason: the peer of a joined
    /// link names counters of its own, and a slice that arrives on the joined link is owed to that
    /// peer, not to the peer of the session's first link.
    #[cfg(feature = "session-extshm")]
    pub shm_rx: R::Mutex<crate::extshm::ShmRxSlot>,
    /// This link's place in its node's [`crate::link_admission::LinkAdmission`], which the node
    /// installs before the handshake ([`SessionLinkActions::install_link_admission`]) and asks while
    /// the link is still being established. `None` for a node that decides the question after the
    /// link is up, or that holds one link in any case. On the LINK, as the handshake it guards
    /// is. Only a build that admits its links (`link-admission`) has one.
    #[cfg(all(feature = "link-admission", target_has_atomic = "ptr"))]
    pub(crate) link_lease: R::Mutex<Option<crate::link_admission::LinkLease>>,
    /// What this link's machine asked of the link in the step under way: its open and its close,
    /// recorded by the action bodies and carried out by the holder after the step
    /// ([`SessionLinkActions::carry_link_intents`]).
    pub(crate) intents: crate::link_intent::LinkIntents<R::Word>,
}

/// R311y217 (transport-multilink + transport-qos) — the inclusive QoS-priority
/// band a physical link carries, so `TxRoute::select_link` can pin one
/// `(priority, reliability)` conduit to one link (the wz mirror of zenoh's
/// per-link `PriorityRange`, `commons/zenoh-protocol/src/core/mod.rs` @
/// `pub struct PriorityRange(RangeInclusive<Priority>);`).
/// Inclusive on both ends over the wire-order [`Priority`]
/// scale (0 = Control = highest ... 7 = Background = lowest); a link with band
/// `[start..=end]` covers priority `p` iff `start <= p <= end`. [`Self::width`]
/// (band size) is the selection tie-break — the SMALLEST covering band wins (the
/// most specific link, zenoh `tx.rs:56`). A `Copy` struct rather than zenoh's
/// `PriorityRange(RangeInclusive<Priority>)` newtype (ergonomic; identical
/// containment / width semantics), and [`Self::new`] orders its args so
/// `start <= end` always holds (zenoh's `len()` underflow-panics on a malformed
/// `start > end`; wz precludes it by construction).
///
/// R311y506 — the cfg gate WIDENED from `all(transport-multilink, transport-qos)`
/// to `transport-qos` alone. The band is zenoh's `PriorityRange`, and upstream
/// uses that ONE type for two consumers: per-link selection (the multilink tier)
/// AND the `init::ext::QoSLink` establishment body ([`crate::extqos`]). Gating it
/// on multilink made a `session-extqos` build without multilink unable to name
/// the range it negotiates — the widening keeps ONE range type rather than
/// growing a second, parallel definition. Pure widening: no build that had the
/// type loses it. The per-link band (`LinkState::class`) stays
/// multilink-gated (that one IS a link-selection input).
#[cfg(feature = "transport-qos")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkPriorityRange {
    start: crate::qos::Priority,
    end: crate::qos::Priority,
}

#[cfg(feature = "transport-qos")]
impl LinkPriorityRange {
    /// The inclusive band `[min(a,b) ..= max(a,b)]` — the two endpoints are
    /// ordered so the band is always valid regardless of which the caller passes
    /// first (no malformed `start > end`).
    pub fn new(a: crate::qos::Priority, b: crate::qos::Priority) -> Self {
        if a <= b {
            Self { start: a, end: b }
        } else {
            Self { start: b, end: a }
        }
    }

    /// Whether this band covers `priority` (inclusive both ends; the compare is
    /// [`Priority`]'s `Ord` = the 0..=7 wire order).
    pub fn contains(&self, priority: crate::qos::Priority) -> bool {
        self.start <= priority && priority <= self.end
    }

    /// The band size (count of priorities covered), the selection tie-break
    /// value: a narrower band is a more specific link and wins. Mirror of zenoh
    /// `PriorityRange::len` (`end - start + 1`; named `width` here to avoid the
    /// `len_without_is_empty` lint — a band is never empty, `width >= 1`).
    pub fn width(&self) -> usize {
        // A band's end is at or past its start.
        usize::from(self.end.wire_byte())
            .saturating_sub(usize::from(self.start.wire_byte()))
            .saturating_add(1)
    }

    /// The inclusive lower bound (the numerically SMALLEST wire priority, i.e.
    /// the highest-urgency end of the band). Needed by [`crate::extqos`] to pack
    /// the band into the `QoSLink` z64 body, where zenoh writes
    /// `*priorities.start()` at bit 3.
    pub fn start(&self) -> crate::qos::Priority {
        self.start
    }

    /// The inclusive upper bound (the numerically LARGEST wire priority).
    /// zenoh writes `*priorities.end()` at bit 11 of the `QoSLink` body.
    pub fn end(&self) -> crate::qos::Priority {
        self.end
    }

    /// `true` iff `self` is a SUPERSET of `other` — zenoh
    /// `PriorityRange::includes` (`commons/zenoh-protocol/src/core/mod.rs` @
    /// `pub fn includes(&self, other: &PriorityRange) -> bool {`,
    /// `self.start() <= other.start() && other.end() <= self.end()`). This is the
    /// containment the `QoSLink` negotiation applies in BOTH directions: the
    /// acceptor requires its own band to include the initiator's
    /// (`recv_init_syn`), the initiator requires the acceptor's to include its
    /// own (`recv_init_ack`).
    #[cfg(feature = "session-extqos")]
    pub fn includes(&self, other: &LinkPriorityRange) -> bool {
        self.start <= other.start && other.end <= self.end
    }
}

/// R311y205 (transport-multilink IMPL-2b-iii) — the illegal-state-unrepresentable
/// witness that a second link passed the aggregation config-equality gate. Its
/// single field is PRIVATE, so a `PubkeyBound` can be minted ONLY inside this
/// module — exclusively by [`SessionLinkActions::authorize_link`], which returns
/// `Some` only when the candidate link's captured ephemeral pubkey byte-matches
/// the session's bound pubkey. [`SessionLinkActions::add_link`] takes it by value,
/// so a link that failed (or skipped) the pubkey check cannot be attached to a
/// shared core: the type system, not a runtime assertion, forbids it.
#[cfg(feature = "transport-multilink")]
pub struct PubkeyBound(());

/// A stamp word that holds no stamp. No count of milliseconds on a monotonic clock reaches it; a
/// stamp written as that count is kept one below it ([`stamp_word`]).
const NO_STAMP: u64 = u64::MAX;

/// The word that holds `stamp`.
fn stamp_word(stamp: Option<u64>) -> u64 {
    stamp.map_or(NO_STAMP, |at| at.min(NO_STAMP - 1))
}

/// The stamp `word` holds.
fn word_stamp(word: u64) -> Option<u64> {
    (word != NO_STAMP).then_some(word)
}

/// Where a link's session stands against its establishment, as the session machine moves it: the
/// state questions about the establishment read this, and the stamp of its time
/// (`LinkStamps::established_at`) only answers when. Each value is two bits, whether the transport
/// reached a session and whether the machine is in `Established`, so each question reads one
/// load and one compare, and the exit of `Established` is the clearing of the second bit, which
/// leaves a transport that never reached one where it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum EstablishPhase {
    /// No session yet on this transport: the handshake, or a reopen's re-dial and re-handshake.
    Before = 0,
    /// The machine has left `Established` (closing or closed), until a reopen starts over.
    Ended = 0b10,
    /// The machine is in `Established`: entered on its entry, left on its exit.
    Established = 0b11,
}

/// A link's three stamps ([`LinkStamps`]), each a word of the runtime's (`SessionRuntime::Word`:
/// an atomic where threads hold the link, a cell where one task does), so the receive stamps a
/// message with one store and the deadlines read them with loads, under no lock.
///
/// Each stamp has one writer at a time: the receive for `last_inbound_at`, the machine's
/// `Established` entry for `established_at`, the keepalive judge for `keepalive_tick_at` (one
/// compare-and-swap, so two judges of one tick end it once), and a reopen for all three. A reader
/// that compares two of them reads them while the duty that compares them is armed
/// (`LinkState::stamps_while`): a reopen lowers both duties before it clears the stamps, so a
/// reader that saw a stamp cleared sees its duty lowered too and is answered with nothing.
pub(crate) struct StampWords<W: crate::runtime_cell::WordCell> {
    established_at: W,
    last_inbound_at: W,
    keepalive_tick_at: W,
}

impl<W: crate::runtime_cell::WordCell> StampWords<W> {
    fn new() -> Self {
        Self {
            established_at: W::new(NO_STAMP),
            last_inbound_at: W::new(NO_STAMP),
            keepalive_tick_at: W::new(NO_STAMP),
        }
    }

    #[inline]
    fn read(word: &W) -> Option<u64> {
        word_stamp(word.load(core::sync::atomic::Ordering::Acquire))
    }

    #[inline]
    fn row(&self) -> LinkStamps {
        LinkStamps {
            established_at: Self::read(&self.established_at),
            last_inbound_at: Self::read(&self.last_inbound_at),
            keepalive_tick_at: Self::read(&self.keepalive_tick_at),
        }
    }

    /// The stamp `word` holds, lent to `f`, and written back when `f` changed it.
    #[inline]
    fn lend<U>(word: &W, f: impl FnOnce(&mut Option<u64>) -> U) -> U {
        let before = Self::read(word);
        let mut stamp = before;
        let answer = f(&mut stamp);
        if stamp != before {
            word.store(stamp_word(stamp), core::sync::atomic::Ordering::Release);
        }
        answer
    }

    /// Clear the three, as a reopen does once it has lowered the duties that read them.
    #[cfg(feature = "session-reconnect")]
    fn clear(&self) {
        for word in [
            &self.established_at,
            &self.last_inbound_at,
            &self.keepalive_tick_at,
        ] {
            word.store(NO_STAMP, core::sync::atomic::Ordering::Release);
        }
    }

    /// End the keepalive tick that began at `read` by starting the next at `now_ms`: `false`,
    /// and nothing written, when the tick running is no longer that one.
    #[cfg(feature = "transport-keepalive")]
    fn end_tick(&self, read: Option<u64>, now_ms: u64) -> bool {
        self.keepalive_tick_at
            .compare_exchange(
                stamp_word(read),
                stamp_word(Some(now_ms)),
                core::sync::atomic::Ordering::AcqRel,
                core::sync::atomic::Ordering::Acquire,
            )
            .is_ok()
    }
}

/// One door per time stamp the link keeps ([`LinkStamps`]): the stamp, lent to `f` for the length
/// of the call and written back when `f` changed it. A caller names the stamp and not the word that
/// holds it. A stamp a door changed may stand earlier than it did, so the door counts a move of the
/// link's deadlines; the receive's stamp, which only moves later, takes `note_received_at`.
macro_rules! link_stamp_doors {
    ($( $door:ident => $field:ident, )*) => {
        impl<R: SessionRuntime> LinkState<R> {
            $(
                #[doc = concat!("The link's `", stringify!($field), "`, lent to `f`.")]
                #[inline]
                pub fn $door<U>(&self, f: impl FnOnce(&mut Option<u64>) -> U) -> U {
                    let mut changed = false;
                    let answer = StampWords::<R::Word>::lend(&self.stamps.$field, |stamp| {
                        let before = *stamp;
                        let answer = f(stamp);
                        changed = *stamp != before;
                        answer
                    });
                    if changed {
                        self.rearm();
                    }
                    answer
                }
            )*

            /// Every stamp of the link, each read once.
            #[inline]
            pub fn stamps(&self) -> LinkStamps {
                self.stamps.row()
            }

            /// Every stamp of the link, for a duty that runs while `armed` reads it raised
            /// ([`Self::lease_armed`], `Self::keepalive_armed`): `None` when it is lowered
            /// before the stamps are read or after. A reopen lowers the duties before it clears
            /// the stamps, so a row read in part after a clear is never answered.
            #[inline]
            pub(crate) fn stamps_while(
                &self,
                armed: impl Fn(&Self) -> bool,
            ) -> Option<LinkStamps> {
                if !armed(self) {
                    return None;
                }
                let stamps = self.stamps.row();
                armed(self).then_some(stamps)
            }

            /// End the keepalive tick a judge read as beginning at `read`, starting the next at
            /// `now_ms`: `false` when another judge ended it first.
            #[cfg(feature = "transport-keepalive")]
            #[inline]
            pub(crate) fn end_keepalive_tick(&self, read: Option<u64>, now_ms: u64) -> bool {
                self.stamps.end_tick(read, now_ms)
            }
        }
    };
}

link_stamp_doors! {
    fact_established_at => established_at,
    fact_last_inbound_at => last_inbound_at,
    fact_keepalive_tick_at => keepalive_tick_at,
}

impl<R: SessionRuntime, T: TimeSource> SessionCore<R, T> {
    /// The lease window the peer's admitted Open advertised, lent to `f` and written back when
    /// `f` changed it: a word of its own, in the form a link's stamps are.
    #[inline]
    pub fn fact_peer_open_lease_ms<U>(&self, f: impl FnOnce(&mut Option<u64>) -> U) -> U {
        StampWords::<R::Word>::lend(&self.peer_open_lease_ms, f)
    }

    /// The inbound SN gates as a row ([`crate::sn::RxConduits`]), each channel read once: a copy.
    pub fn rx_sn(&self) -> crate::sn::RxConduits {
        self.peer.gates().row()
    }

    /// The ring the inbound SN gates judge on, the one the peer's capabilities give: the ring a
    /// fragment's chain is judged on too.
    #[cfg(feature = "reassembly")]
    #[inline]
    pub(crate) fn rx_ring(&self) -> crate::sn::Sn {
        self.peer.gates().ring()
    }

    /// Whether the peer marks its fragment chains' boundaries, as the admitted Open settled it.
    #[cfg(feature = "reassembly")]
    #[inline]
    pub(crate) fn rx_fragment_markers(&self) -> bool {
        self.peer.honours_fragment_markers()
    }
}

impl<R: SessionRuntime> LinkState<R> {
    /// The reason staged for this link's Close frame (`Self::set_close_reason`), `None` while
    /// none is: one load of its word.
    #[inline]
    pub fn close_reason(&self) -> Option<CloseReason> {
        CloseReason::of_word(self.close_reason_word())
    }

    /// The reason staged for this link's Close as its word (`CloseReason::word_of`), zero while
    /// none is: what a holder that carries the reason on without reading it keeps.
    #[inline]
    pub fn close_reason_word(&self) -> u64 {
        crate::runtime_cell::WordCell::load(&self.close_reason, Ordering::Acquire)
    }

    /// Stage `reason` for this link's Close frame, `None` to stage none: one store of its word.
    #[inline]
    pub fn set_close_reason(&self, reason: Option<CloseReason>) {
        crate::runtime_cell::WordCell::store(
            &self.close_reason,
            CloseReason::word_of(reason),
            Ordering::Release,
        );
    }

    /// Have the link's due read anew at the next step, once a write that may have brought a
    /// deadline earlier is written: a reader that sees the re-arm sees the write.
    #[inline]
    pub(crate) fn rearm(&self) {
        self.due_ms.rearm();
    }

    /// The link's due as the timers last read it (`u64::MAX`: no duty armed), `None` where it is
    /// to be read anew: re-armed, or being read.
    #[inline]
    pub(crate) fn held_due_ms(&self) -> Option<u64> {
        self.due_ms.held()
    }

    /// The link's due as a reader of it reads it, which writes nothing: `0` where it is to be read
    /// anew by the next step, [`crate::due_word::NO_DUE`] where none is held.
    #[inline]
    pub(crate) fn wait_due_ms(&self) -> u64 {
        self.due_ms.wait_due_ms()
    }

    /// Mark the due as being read, before the deadlines are: a re-arm written while they are read
    /// takes the mark away, so [`Self::hold_due`] leaves the due to be read anew. The reads after
    /// it see every write a re-arm before it covered.
    pub(crate) fn begin_due_read(&self) {
        self.due_ms.begin_read();
    }

    /// Hold `due_ms` as the link's due, read since [`Self::begin_due_read`], unless a re-arm came
    /// in between.
    pub(crate) fn hold_due(&self, due_ms: u64) {
        self.due_ms.hold(due_ms);
    }

    /// The link's [`EstablishPhase`], as its value.
    #[inline]
    fn establish_bits(&self) -> u8 {
        self.establish_phase
            .load(core::sync::atomic::Ordering::Acquire)
    }

    /// Whether the machine is in `Established` ([`EstablishPhase::Established`]).
    #[inline]
    pub(crate) fn in_established(&self) -> bool {
        self.establish_bits() == EstablishPhase::Established as u8
    }

    /// Whether the transport reached a session: in `Established` or past it, until a reopen.
    #[inline]
    pub(crate) fn reached_session(&self) -> bool {
        self.establish_bits() != EstablishPhase::Before as u8
    }

    /// Move the link's session to `phase`: by the machine's `Established` entry, and by a reopen
    /// that starts the transport over. Written by the session's step alone.
    #[inline]
    pub(crate) fn set_establish_phase(&self, phase: EstablishPhase) {
        self.establish_phase
            .store(phase as u8, core::sync::atomic::Ordering::Release);
    }

    /// The session leaves `Established`: [`EstablishPhase::Ended`] for a session that was in it,
    /// and [`EstablishPhase::Before`] still for one that never was. Written by the session's step
    /// alone, so the read and the write need not be one.
    #[inline]
    pub(crate) fn leave_established(&self) {
        let left = self.establish_bits() & EstablishPhase::Ended as u8;
        self.establish_phase
            .store(left, core::sync::atomic::Ordering::Release);
    }

    /// Whether this link's lease monitor runs: what gives it a lease deadline.
    #[inline]
    pub fn lease_armed(&self) -> bool {
        self.lease_armed.load(core::sync::atomic::Ordering::SeqCst)
    }

    /// Arm or lower the link's lease monitor, and have the due read anew: either moves its
    /// deadline, from none to one or back.
    pub fn set_lease_armed(&self, armed: bool) {
        self.lease_armed
            .store(armed, core::sync::atomic::Ordering::SeqCst);
        self.rearm();
    }

    /// Whether this link's keepalive worker runs: what gives it a keepalive deadline.
    #[cfg(feature = "transport-keepalive")]
    #[inline]
    pub fn keepalive_armed(&self) -> bool {
        self.keepalive_armed
            .load(core::sync::atomic::Ordering::SeqCst)
    }

    /// Arm or lower the link's keepalive worker, and have the due read anew, as
    /// [`Self::set_lease_armed`] does.
    #[cfg(feature = "transport-keepalive")]
    pub fn set_keepalive_armed(&self, armed: bool) {
        self.keepalive_armed
            .store(armed, core::sync::atomic::Ordering::SeqCst);
        self.rearm();
    }

    /// Stamp the receipt of a transport message at `now_ms`, with one store. A receipt moves the
    /// lease's deadline only later, so it counts no move: the timers find the later deadline when
    /// the one they hold falls due.
    #[inline]
    pub(crate) fn note_received_at(&self, now_ms: u64) {
        crate::runtime_cell::WordCell::store(
            &self.stamps.last_inbound_at,
            stamp_word(Some(now_ms)),
            core::sync::atomic::Ordering::Release,
        );
    }

    /// Start this link's keepalive worker. Its first tick counts from the establishment, and
    /// nothing the link sent before (the handshake) is speech in it.
    #[cfg(feature = "transport-keepalive")]
    pub(crate) fn arm_keepalive(&self) {
        self.tx.transmitted.clear();
        self.set_keepalive_armed(true);
    }

    /// R2943 — the reliability class egress selection matches this link on:
    /// the class it declared and negotiated, else the link's INTRINSIC class,
    /// the one its protocol delivers (`io/zenoh-transport/src/unicast/universal/tx.rs`
    /// @ `.unwrap_or(Reliability::from(tl.link.link.is_reliable())),`).
    ///
    /// The intrinsic class is read off the driver's
    /// [`LinkSubject::kind`](crate::link::LinkSubject::kind) — the same fact
    /// zenoh-c's `z_link_reliability` answers from, so the two cannot disagree.
    /// A driver that names no kind (a test double) has no intrinsic class, and
    /// an undeclared link over it is `None`: it matches neither class and is
    /// only ever the any-tier fallback, which is fail-closed rather than a
    /// guess.
    ///
    /// Gated on the EXACT union of its sole caller, [`TxRoute::select_link`],
    /// and not on `transport-multilink` alone. The field it reads and the setter
    /// that writes it need only that feature, but this reader has one caller, and
    /// a `transport-multilink`-only build with no data-send codec omits that
    /// caller (see its own doc), which left this method dead under `-D warnings`
    /// and reddened Layer C1ba's standalone clippy leg. The two move together.
    #[cfg(all(
        feature = "transport-multilink",
        feature = "session-unicast",
        any(
            all(
                not(feature = "tx-lend-only"),
                any(feature = "codec-init-body", feature = "codec-open-body"),
                any(feature = "session-unicast-open", feature = "session-unicast-accept")
            ),
            wz_data_send
        )
    ))]
    pub(crate) fn reliability(&self) -> Option<crate::reliability::Reliability> {
        self.class.reliability().or_else(|| {
            self.tx.facts().kind().map(|kind| {
                if kind.is_reliable() {
                    crate::reliability::Reliability::Reliable
                } else {
                    crate::reliability::Reliability::BestEffort
                }
            })
        })
    }

    /// R3111 -- whether this link is reliable BY ITS PROTOCOL, which is the fact upstream hands
    /// the shared-memory extension's Open messages (`io/zenoh-transport/src/unicast/establishment/open.rs`
    /// @ `.send_open_syn(link.link.is_reliable().into())`) and not the class a multilink session
    /// declared for it, so it is read off the kind the link's subject named where it was placed
    /// ([`LinkSubject::kind`](crate::link::LinkSubject::kind)) as `reliability` reads it and does
    /// not consult that declaration.
    ///
    /// A driver that names no kind, which is a test double, answers `false`: declaring counters on
    /// a link nothing can be sure lowers them keeps chunks until the session ends, and declaring
    /// none costs only the case of a late reader, so the unknown is the one that cannot leak.
    #[cfg(feature = "session-extshm")]
    fn is_reliable_by_protocol(&self) -> bool {
        self.tx
            .facts()
            .kind()
            .is_some_and(|kind| kind.is_reliable())
    }
}

/// R311il / R311y205 — the runtime-agnostic session action bundle one logical
/// FSM instance drives. Consumers hold it as
/// [`R::ActionsHandle<T>`](crate::link::SessionRuntime::ActionsHandle) (tokio
/// `Arc<SessionLinkActions>`, lwIP MCU `Rc<SessionLinkActions>`).
///
/// Since the transport-multilink IMPL-2a struct-split it is the pairing of the
/// shared [`SessionCore`] and one [`LinkState`]; it [`Deref`]s to `SessionCore`
/// so the core-field accesses in the inherent methods (and in external
/// consumers, through the handle's own `Deref`) resolve transparently, while
/// the 5 per-link fields are reached explicitly through `self.link`.
///
/// R311y205 (transport-multilink IMPL-2b-i) — both halves are held behind the
/// per-profile [`R::Shared`](crate::link::SessionRuntime::Shared) pointer
/// (tokio `Arc`, lwIP `Rc`), NOT embedded by value. This is the core-sharing
/// mechanism the whole aggregation feature rests on: N physical links each hold
/// their own `SessionLinkActions` binding, all cloning ONE `R::Shared<SessionCore>`
/// (so they share the SN generator + per-channel rx-SN gate + peer identity +
/// caches) while each carries its own `R::Shared<LinkState>` (driver + per-link
/// lease stamps + F2 gate). The same one `R::Shared<LinkState>` is also placed
/// in the shared core's link set (`SessionCore::links`) so the reliability-routed
/// send seam can select it; cloning the pointer keeps the binding's view and the
/// core's view of a link IDENTICAL (a `del_link` / `transport_available` write
/// through either is seen by both). ONE type shape at every N — at N=1 (every
/// build today, and every MCU build always) both are refcount-1 pointers,
/// behavior / wire / data-plane identical to the pre-split flat struct.
///
/// Fixed-memory step S5 — under `session-slot` they are NOT behind a pointer
/// either: the bundle holds exactly one kernel and one link, so both are its own
/// fields and the whole session is one value, which a slot holds
/// (`crate::session_slot`). The aggregation of several links onto one kernel is
/// what the shared pointer is for, and a slot has no form of it.
pub struct SessionLinkActions<R: SessionRuntime, T: TimeSource> {
    /// Shared session kernel — SN/rx_sn/caps/identity/id-spaces/caches. Cloned
    /// (refcount) across every link that aggregates into this logical session.
    #[cfg(not(feature = "session-slot"))]
    pub core: R::Shared<SessionCore<R, T>>,
    /// The session kernel, the bundle's own field (`session-slot`).
    #[cfg(feature = "session-slot")]
    pub core: SessionCore<R, T>,
    /// This binding's physical link. The SAME `R::Shared<LinkState>` is held in
    /// `SessionCore::links` under the multilink feature, so the link's F2 gate
    /// / lease stamps are one instance the binding and the send router share.
    #[cfg(not(feature = "session-slot"))]
    pub link: R::Shared<LinkState<R>>,
    /// This binding's link state, the bundle's own field (`session-slot`).
    #[cfg(feature = "session-slot")]
    pub link: LinkState<R>,
    /// R2952 (open-debt item 835) — the runtime's block-first hand-off, if it
    /// has one. See [`SessionLinkActions::install_block_first_handoff`].
    ///
    /// The heap profile's: the hand-off is a boxed closure and the job it runs owns
    /// the encoded message. A session in a slot has no second thread to hand to, and
    /// sends a block-first message as a blocking one, which is what a session with
    /// no hand-off installed does. So does a lend-only session (`tx-lend-only`): the
    /// job's encoded copy of the message is a frame built on the heap, which that
    /// profile never builds, and its runtimes have no second thread to hand to.
    #[cfg(all(feature = "alloc", not(feature = "tx-lend-only")))]
    pub block_first_handoff: R::Mutex<Option<BlockFirstHandoff>>,
    /// The sends this session's owner deferred, and the deferral that decides which
    /// ([`SessionLinkActions::install_send_deferral`]). A build with no dispatch arm sends no
    /// network message, so it has nothing to defer.
    ///
    /// Every other heap build that sends has it, as it has the block-first hand-off, whichever
    /// atomics the build takes: the `no_std` feature selects those atomics and nothing else, and
    /// Cargo turns it on in a host build that also links `wz-runtime-coop` (which forwards it),
    /// so a deferral gated on its absence would leave such a build sending under its owner's lock.
    #[cfg(all(feature = "alloc", not(feature = "tx-lend-only"), wz_data_send))]
    deferred_sends: crate::send_deferral::DeferredSends<R, send_deferral::DeferredSend>,
}

/// R2952 (open-debt item 835) — one block-first message whose slot the core
/// granted, as it hands it to the runtime to push off the sending thread.
///
/// The body is ENCODED here, once, by the same encoder the synchronous send
/// would have run: the job is owned for the reason upstream owns its message
/// before `spawn_blocking` (`NetworkMessageExt::to_owned(&msg)`), and carrying
/// the bytes rather than a typed message keeps ONE chokepoint — the session's
/// private `dispatch_network_message_at` — for every kind a session
/// sends. Opaque to the runtime, which only passes it back to
/// [`SessionLinkActions::run_block_first_job`].
///
/// A build with no dispatch arm sends no network message, so nothing there
/// builds or reads one, and a lend-only build (`tx-lend-only`) schedules none.
#[cfg(all(feature = "alloc", not(feature = "tx-lend-only")))]
#[cfg_attr(not(wz_data_send), allow(dead_code))]
pub struct BlockFirstJob {
    /// The band the caller dispatched at, before the non-QoS clamp; the
    /// background push dispatches at it again.
    priority: Priority,
    /// The link the slot was taken on is the conduit link of this band (the
    /// clamped one), so the release goes back to the same link.
    route: Priority,
    reliable: bool,
    /// The message's own `ext_qos`: its congestion control and the priority
    /// its slot is keyed by.
    qos: crate::sample::QosLevel,
    /// What the counters take of the message once it is pushed.
    #[cfg(wz_data_send)]
    count: crate::transport_tx::TxCount,
    body: alloc::vec::Vec<u8>,
}

/// R2952 — which pass through [`SessionLinkActions::dispatch_network_message_at`]
/// a message is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg(wz_data_send)]
enum DispatchStage {
    /// The caller's own send: observed, and scheduled if it is block-first.
    Fresh,
    /// A block-first message's background push: already observed, already
    /// holding its slot, so it is pushed as it stands.
    #[cfg(all(feature = "alloc", not(feature = "tx-lend-only")))]
    Scheduled,
    /// A send that may not wait for room: every ask is made with a wait of zero, and a message
    /// that finds none is neither dropped nor the reason for a close, it is reported as
    /// `Dispatched::NoRoom` and stays the caller's.
    ///
    /// It does not wait for a lock that is held across a wait for room either. A blocking
    /// sender keeps its conduit's lock for as long as it waits (up to `wait_before_close`), so a
    /// probe that waited for that lock would wait for the room by another name; a conduit that is
    /// held is a lane with no room, and is answered `NoRoom` the same way.
    #[cfg(feature = "alloc")]
    Probe,
    /// The caller's own send after it waited for room with nothing of the session held and spent
    /// the wait: observed as `Self::Fresh` is, every ask is made with a wait of zero, and a
    /// message that finds none is its congestion past its wait (a drop, or a blocking message's
    /// expiry), as an ordinary send's is.
    #[cfg(feature = "alloc")]
    Spent,
    /// A send made under room its sender already holds ([`crate::link::RoomPermit`]): the
    /// reservation IS the room, so the ask for room is skipped and the frame is never counted as
    /// a congestion drop for want of it.
    ///
    /// It does wait for its conduit's lock, which a probe does not. The room is promised, and a
    /// promise that failed because another sender was holding the lock would break the
    /// atomicity the reservation was taken for. The wait is bounded by what the holder of the
    /// lock does: it is a sender that waits for room, whose own wait ends at its deadline, and it
    /// cannot be given the promised room, which its question counts as taken. A message that is a
    /// chain of fragments is sent with the ordinary deadline for the fragments after its first,
    /// which the reservation does not cover.
    #[cfg(all(feature = "alloc", feature = "codec-push"))]
    Reserved,
    /// [`Self::Reserved`] for a sender that holds the room of EVERY frame the message leaves in
    /// (`SessionLinkActions::try_reserve_wire_frames`): no fragment of the chain asks for room
    /// either, so none waits for room the sender's own promise occupies, and none is a
    /// congestion drop.
    #[cfg(all(feature = "alloc", feature = "codec-push"))]
    ReservedChain,
}

/// How a send enters the chokepoint (`SessionLinkActions::dispatch_network_message_in`): its
/// stage, and whether it may still be deferred (`SessionLinkActions::dispatch_deferrable`). Only a
/// `Fresh` send may be, and not the one a deferral let through, nor one that continues a send
/// which passed already. The two travel as one value, as small as the stage.
#[derive(Debug, Clone, Copy)]
#[cfg(wz_data_send)]
struct DispatchPass {
    stage: DispatchStage,
    deferrable: bool,
}

// Every declaration this session writes from its parts is one value of the one writer a group
// writes its declarations with too.
#[cfg(all(
    any(not(feature = "alloc"), feature = "tx-lend-only"),
    any(
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "liveliness-token"
    )
))]
use crate::lent_control::LentDeclaration;

/// Why [`SessionLinkActions::try_send_network_message_qos`] did not send the message it was lent,
/// which stays its caller's.
#[cfg(feature = "alloc")]
#[cfg(any(
    feature = "codec-push",
    feature = "codec-request",
    feature = "codec-declare",
    feature = "declare-interest",
    feature = "codec-linkstate",
    feature = "codec-response",
    feature = "codec-response-final"
))]
#[cfg(feature = "alloc")]
#[derive(Debug)]
pub enum Unsent {
    /// The link had no room, and the call did not wait for any: nothing was sent, counted as a
    /// drop, or closed.
    NoRoom,
    /// The message is a chain of fragments longer than the link's queue can hold, which a call
    /// that does not wait cannot send, and nothing was sent: it is to be sent with a wait.
    /// Sending it again without one gets the same answer however much room there is. A chain the
    /// queue can hold whole is not this: it is sent, or is `NoRoom`.
    Chain,
    /// The send failed for a reason that sending again will not change.
    Failed(SendWireError),
}

/// What [`SessionLinkActions::try_send_encoded_push_qos`] did not send. The caller still holds
/// the Push, so nothing is handed back.
#[cfg(all(feature = "codec-push", feature = "alloc"))]
#[derive(Debug)]
pub enum UnsentShared {
    /// The link had no room, and the call did not wait for any: nothing was sent, counted as a
    /// drop, or closed ([`Unsent::NoRoom`]).
    NoRoom,
    /// The message is a chain of fragments the link's queue cannot hold whole, and nothing was
    /// sent ([`Unsent::Chain`]).
    Chain,
    /// The send failed for a reason that sending again will not change.
    Failed(SendWireError),
    /// The Push carries a buffer of shared memory, which is mapped for each peer inside the
    /// transaction its message is built in: it is sent as a message, not as shared bytes.
    Unshareable,
}

/// How a pass through [`SessionLinkActions::dispatch_network_message_at`] ended, when it did not
/// fail: the message left, or (only on `DispatchStage::Probe`) its conduit had no room for it, or
/// it is a chain of fragments, and nothing was sent, counted or closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg(wz_data_send)]
enum Dispatched {
    /// The message was handed to the link, or dropped by a rule that is not congestion.
    Sent,
    /// A probe found no room, or found its lane held by a sender that waits for some.
    #[cfg(feature = "alloc")]
    NoRoom,
    /// A probe met a message that is a chain of fragments the lane cannot hold, and sent
    /// nothing: a sender that may not wait cannot send one
    /// (`crate::transport_tx::Pushed::ChainPutDown`).
    #[cfg(all(feature = "transport-fragmentation", feature = "alloc"))]
    Chain,
}

/// What an interest asks of its peer ([`SessionLinkActions::send_interest_kinds`]): which kinds
/// of declaration, whether those that stand now (`current`) and those to come (`future`), and
/// whether as one aggregated reply (R2962).
#[cfg(feature = "alloc")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InterestAsk {
    /// The kinds of declaration asked for.
    pub kinds: InterestKinds,
    /// The declarations that stand now.
    pub current: bool,
    /// The declarations to come.
    pub future: bool,
    /// Answered as one aggregated reply.
    pub aggregate: bool,
}

/// How a publication is sent ([`SessionLinkActions::send_plain_put_qos`] and its twins): on
/// the reliable or the best-effort channel of `priority`'s conduit, and flushed at once when
/// `express`, past the batching window.
#[cfg(all(feature = "codec-push", feature = "alloc"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SendAs {
    /// The reliable channel, or the best-effort one.
    pub reliable: bool,
    /// Sent at once, past the batching window.
    pub express: bool,
    /// The conduit's priority.
    pub priority: Priority,
}

/// What a send that does not wait for a slot did
/// ([`SessionLinkActions::try_send_push_qos`], [`SessionLinkActions::offer_push_qos`]).
#[cfg(all(feature = "codec-push", feature = "alloc"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Probed {
    /// The message was handed to the link, or dropped by a rule that is not congestion.
    Sent,
    /// Its link had no room for it now: nothing was sent, and the message is still the caller's.
    NoRoom,
    /// The message is a chain of fragments, which a send that may not wait does not begin:
    /// nothing was sent, and the caller sends it as its own send.
    Chain,
}

#[cfg(all(feature = "codec-push", feature = "alloc"))]
impl Probed {
    fn of(sent: Dispatched) -> Self {
        match sent {
            Dispatched::Sent => Self::Sent,
            Dispatched::NoRoom => Self::NoRoom,
            #[cfg(feature = "transport-fragmentation")]
            Dispatched::Chain => Self::Chain,
        }
    }
}

/// How a Push is asked of its link ([`SessionLinkActions::push_as`]): the stage it is sent at and
/// what its link's egress gate is asked of it.
#[cfg(all(feature = "codec-push", feature = "alloc"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PushAsk {
    /// The caller's own send, which waits for room as the session's queue profile says, the gate
    /// asked as the [`EgressAsk`] says.
    Send(EgressAsk),
    /// Offered with no wait for room of any kind, the gate asked as the [`EgressAsk`] says: a
    /// link with no room leaves it the caller's ([`Probed::NoRoom`]).
    Offer(EgressAsk),
    /// Offered with no wait for a slot, a want of room the link's own stack answers waited for as
    /// the caller's own send waits; the gate asked whether it leaves.
    Try,
    /// The caller's own send after it spent the message's wait for room with nothing of the
    /// session held: no wait again, and the gate asked its QoS alone.
    Spent,
}

/// How a send of the caller's own on a session asks its link for room
/// ([`SessionLinkActions::set_room_ask`]): every send that names no way of its own, the typed
/// senders of every kind of message among them.
#[cfg(feature = "alloc")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoomAsk {
    /// Wait for room up to the message's wait (`wait_before_drop`, or `wait_before_close` for a
    /// message that may not be dropped), and settle its congestion once the wait is spent. A
    /// session whose links cannot wait (`SessionRuntime::LINKS_WAIT_FOR_ROOM`) asks as
    /// [`Self::Tries`] instead: no wait was made, so none is spent.
    Waits,
    /// Ask once, with no wait, as [`SessionLinkActions::try_send_network_message_qos`] asks: a
    /// message that finds no room is refused as [`SendWireError::NoRoom`], with nothing sent,
    /// minted, counted as a drop or closed, and is its caller's to send again. For an owner that
    /// sends under a lock no wait for room may be made under, and waits for room with it let go.
    ///
    /// A chain of fragments the link cannot take whole is sent as under [`Self::Waits`]: a send
    /// that may not wait cannot send one however much room the link has (`Unsent::Chain`).
    Tries,
    /// Ask once, with no wait, for a send whose caller waited for room with nothing of the session
    /// held and spent the message's wait: a message that finds none is its congestion past its
    /// wait, a drop or a blocking message's expiry, as under [`Self::Waits`].
    Spent,
}

/// A reply written for a later send ([`SessionLinkActions::write_reply_parts`]): how many bytes it
/// is, the QoS of its query and the class its link's statistics count it under, which the send
/// reads as the first send would have ([`SessionLinkActions::send_written_reply`]).
#[cfg(all(feature = "codec-response", feature = "storage-profile"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WrittenReply {
    /// The bytes of the network message written.
    pub len: usize,
    /// The QoS of the query the reply answers.
    pub qos: crate::sample::QosLevel,
    /// What the link's statistics count it as.
    pub class: crate::stats::NetworkStatsClass,
}

/// What a Push is written from ([`SessionLinkActions::send_push_qos`]): its kind, its payload,
/// the metadata its publisher gave it, and the Put's head its publisher's plain way wrote at its
/// declare ([`crate::lent_push::PutHead`]), if it has one. Which form the link writes the Push
/// in is read from these parts here alone, so its sender hands them over and decides nothing of
/// the wire.
#[cfg(all(feature = "codec-push", feature = "alloc"))]
#[derive(Clone, Copy)]
pub struct PushParts<'a> {
    /// A Put or a Del.
    pub kind: crate::sample::SampleKind,
    /// The payload; a Del carries none.
    pub value: &'a [u8],
    /// What the publisher gave the publication beside its payload.
    pub meta: &'a crate::metadata::PushMetadata<'a>,
    /// The Put's head its publisher's plain way wrote, which a plain Put on the key it names is
    /// written from.
    pub head: Option<crate::lent_push::PutHead>,
}

/// The form a Push is written in ([`PushParts::form`]).
#[cfg(all(feature = "codec-push", feature = "alloc"))]
#[derive(Clone, Copy)]
enum PushForm<'a> {
    /// A plain Put written from its publisher's head.
    Head(&'a crate::lent_push::PutHead),
    /// A plain Put written from its key, its QoS and its payload.
    Plain,
    /// A Put or a Del written with its metadata's fields.
    #[cfg(feature = "transport-tx-lend")]
    Publication(
        crate::sample::SampleKind,
        &'a crate::metadata::PushMetadata<'a>,
    ),
}

#[cfg(all(feature = "codec-push", feature = "alloc"))]
impl PushParts<'_> {
    /// The form the Push is written in on `key`: from its publisher's head where the head names
    /// `key` by its declaration alone and carries the Put's QoS byte, from its key and its QoS for
    /// any other plain Put, and with its metadata's fields for the rest. `None` where the build
    /// writes no publication from its parts (no `transport-tx-lend`), which its sender then sends
    /// as the owned message.
    fn form(&self, key: crate::named_key::NamedKey<'_>) -> Option<PushForm<'_>> {
        if self.kind != crate::sample::SampleKind::Put || !self.meta.is_plain_apart_from_qos() {
            #[cfg(feature = "transport-tx-lend")]
            return Some(PushForm::Publication(self.kind, self.meta));
            #[cfg(not(feature = "transport-tx-lend"))]
            return None;
        }
        Some(match &self.head {
            Some(head) if head.names(key.wire()) && head.qos() == push_qos(self.meta.qos) => {
                PushForm::Head(head)
            }
            _ => PushForm::Plain,
        })
    }

    /// Whether the Push is written from its publisher's head on `key`
    /// ([`SessionLinkActions::send_push_qos`]).
    pub fn takes_head(&self, key: crate::named_key::NamedKey<'_>) -> bool {
        matches!(self.form(key), Some(PushForm::Head(_)))
    }
}

/// The QoS byte a Push is sent with: the one its sender gave, and the default one where it gave
/// none or the build carries none (`pubsub-qos`).
#[cfg(all(feature = "codec-push", feature = "alloc"))]
fn push_qos(qos: Option<crate::sample::QosLevel>) -> crate::sample::QosLevel {
    #[cfg(feature = "pubsub-qos")]
    {
        qos.unwrap_or(crate::sample::QosLevel::DEFAULT)
    }
    #[cfg(not(feature = "pubsub-qos"))]
    {
        let _ = qos;
        crate::sample::QosLevel::DEFAULT
    }
}

/// What a blocking message's wait for room on its link, made before its send
/// ([`SessionLinkActions::wait_for_wire_room`]), came to.
#[cfg(all(feature = "codec-push", feature = "alloc"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WireRoom {
    /// Send it: the link has room, or what it lacks is the send's own to answer (an outbound slot
    /// another link's frame holds, a link that is down, a close already ordered, a deferral).
    Send,
    /// No room within `wait_before_close`: the message is the congestion drop the send would
    /// have made, counted and its expiry settled as the send settles it, and is not sent.
    Expired,
}

/// How a message's encoder reaches [`SessionLinkActions::dispatch_network_message_at`]: a trait
/// object, so the dispatch (some 7 KB on a host, 1.3 KB on the slot profile) is one copy and not
/// one per kind of message sent, at the cost of one call through a pointer per message. The object
/// is a [`WireWrite`](crate::tx_buf::WireWrite) and not a `dyn Fn`, whose table would hold the
/// closure's `FnMut` and `FnOnce` shims beside its body.
///
/// The slot profile took the closure itself, so that the stack gate could follow the direct
/// calls from the dispatch down the image. The bound gate (`scripts/lib/stack_bound_gate.py`)
/// follows a call through a register now, by the rule that claims its site, so the profile pays
/// for one copy of the dispatch and not three (`stack_call_contracts.json`, `tx-encoder`).
#[cfg(wz_data_send)]
#[inline(always)]
/// `msg` with `qos` in place of its own QoS: a publication's or a query's, the two kinds a QoS
/// overwrite sets one of; any other message as it came.
#[cfg(wz_egress_qos)]
fn with_qos(
    mut msg: crate::network_message::NetworkMessage,
    qos: crate::sample::QosLevel,
) -> Result<crate::network_message::NetworkMessage, SendWireError> {
    match &mut msg {
        crate::network_message::NetworkMessage::Push(push) => {
            crate::declare_ext_qos::set_push_qos(push, qos).map_err(SendWireError::Codec)?;
        }
        #[cfg(feature = "codec-request")]
        crate::network_message::NetworkMessage::Request(request) => {
            crate::declare_ext_qos::set_request_qos(request, qos).map_err(SendWireError::Codec)?;
        }
        _ => {}
    }
    Ok(msg)
}

/// What a send of `msg` the link's egress gate refused answers: a request's sender waits for its
/// Final, which never comes, so it is told ([`SendWireError::EgressRefused`]); any other message
/// is consumed as one the link sent.
#[cfg(wz_egress_gate)]
#[cfg(feature = "alloc")]
fn refused(msg: &crate::network_message::NetworkMessage) -> Result<(), SendWireError> {
    #[cfg(feature = "codec-request")]
    if matches!(msg, crate::network_message::NetworkMessage::Request(_)) {
        return Err(SendWireError::EgressRefused);
    }
    #[cfg(not(feature = "codec-request"))]
    let _ = msg;
    Ok(())
}

// Compiled where a send writes a closure as its body: the union of its callers' gates.
#[cfg(any(
    feature = "codec-push",
    feature = "codec-response-final",
    feature = "declare-keyexpr",
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "declare-token",
    feature = "liveliness-token",
    all(
        feature = "storage-profile",
        any(feature = "codec-request", feature = "codec-response")
    ),
    all(
        feature = "alloc",
        not(feature = "tx-lend-only"),
        any(
            feature = "codec-request",
            feature = "codec-response",
            feature = "declare-interest"
        )
    ),
))]
fn as_encoder<P>(encode_body: &P) -> &dyn crate::tx_buf::WireWrite
where
    P: Fn(&mut crate::tx_buf::TxSink<'_>) -> Result<(), sce_forge_runtime::codec::CodecError>,
{
    encode_body
}

/// The kind of an entity the session declares on a link, as data: the one send of every
/// entity's declaration and retraction reads it ([`SessionLinkActions::send_declare_entity`],
/// [`SessionLinkActions::send_undeclare_entity`]).
#[cfg(any(
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "declare-token"
))]
pub use crate::declare_form::DeclaredKind;

#[cfg(all(
    wz_egress_gate,
    any(
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token"
    )
))]
impl DeclaredKind {
    /// The arm an egress gate reads a declaration of this kind, or its retraction, as: a link's
    /// and a governed group's alike.
    pub fn judged_arm(self) -> crate::judged::DeclareArm {
        match self {
            #[cfg(feature = "declare-subscriber")]
            Self::Subscriber => crate::judged::DeclareArm::Subscriber,
            #[cfg(feature = "declare-queryable")]
            Self::Queryable => crate::judged::DeclareArm::Queryable,
            #[cfg(feature = "declare-token")]
            Self::Token => crate::judged::DeclareArm::Token,
        }
    }
}

/// The key a message this link sends names by `id` and `suffix`, as an egress gate reads it: an
/// id other than 0 is one of this link's own declarations (or of the shared dictionary), which
/// the gate reads as the literal it names.
#[cfg(all(
    wz_egress_gate,
    any(
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "codec-request",
        feature = "declare-interest"
    )
))]
fn sent_key(
    id: crate::wire_id::ExprId,
    suffix: Option<&str>,
) -> Option<crate::judged::JudgedKey<'_>> {
    (id != 0 || suffix.is_some()).then_some(crate::judged::JudgedKey::Wire {
        id,
        suffix,
        senders: true,
    })
}

#[cfg(any(
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "declare-token"
))]
impl DeclaredKind {
    /// What a multicast group is told an entity of this kind as, a queryable with whether it
    /// answers a query `complete`ly: the one kind a group's announcement and its retraction are
    /// built for, read off the kind a link is told.
    pub const fn on_group(self, complete: bool) -> crate::declare_form::GroupDeclaration {
        use crate::declare_form::GroupDeclaration;
        #[cfg(not(feature = "declare-queryable"))]
        let _ = complete;
        match self {
            #[cfg(feature = "declare-subscriber")]
            Self::Subscriber => GroupDeclaration::Subscriber,
            #[cfg(feature = "declare-queryable")]
            Self::Queryable => GroupDeclaration::Queryable { complete },
            #[cfg(feature = "declare-token")]
            Self::Token => GroupDeclaration::Token,
        }
    }
}

#[cfg(all(
    test,
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "declare-token"
))]
mod declared_kind_tests {
    use super::DeclaredKind;
    use crate::declare_form::GroupDeclaration;

    /// Each kind is told a group as its own kind, a queryable with the completeness it is
    /// handed and the other two with none. Turned red by an arm that names another kind, or a
    /// queryable that drops or inverts its completeness.
    #[test]
    fn each_kind_is_told_a_group_as_its_own() {
        assert_eq!(
            DeclaredKind::Subscriber.on_group(true),
            GroupDeclaration::Subscriber
        );
        for complete in [false, true] {
            assert_eq!(
                DeclaredKind::Queryable.on_group(complete),
                GroupDeclaration::Queryable { complete }
            );
        }
        assert_eq!(DeclaredKind::Token.on_group(true), GroupDeclaration::Token);
    }
}

/// R2952 — the runtime's hand-off: run a [`BlockFirstJob`] off the sending
/// thread (tokio: `spawn_blocking`, upstream's own seam). `Send + Sync` because
/// the session it lives in is shared across the runtime's threads.
#[cfg(all(feature = "alloc", not(feature = "tx-lend-only")))]
pub type BlockFirstHandoff = alloc::boxed::Box<dyn Fn(BlockFirstJob) + Send + Sync>;

// What a session queues of a send its owner defers while it holds a lock of its own
// ([`SessionLinkActions::install_send_deferral`], [`crate::send_deferral`]): a copy of the
// message's encoded body.
#[cfg(all(feature = "alloc", not(feature = "tx-lend-only")))]
mod send_deferral;
#[cfg(all(feature = "alloc", not(feature = "tx-lend-only")))]
use crate::send_deferral::SendDeferral;

/// A session is a sender its owner may owe a flush to, beside the other kinds of sender the
/// owner defers sends on.
#[cfg(all(feature = "alloc", not(feature = "tx-lend-only")))]
impl<R: SessionRuntime, T: TimeSource> crate::send_deferral::DeferredSender
    for SessionLinkActions<R, T>
where
    Self: Send + Sync,
{
    fn flush_deferred_sends(&self) {
        SessionLinkActions::flush_deferred_sends(self);
    }
}

/// The §5.16 egress verdict a session hands its action bundle for the replies it sends: `true`
/// admits the `Response`, or the `Declare` that answers a peer's Interest. See
/// [`SessionLinkActions::set_egress_reply_gate`].
///
/// A `Box`, not an `Arc`: the bundle is built for ARMv6-M too, which has no pointer-width atomics
/// to count references with, so the gate is called where it is stored (under its slot's lock)
/// and never cloned out.
#[cfg(all(
    feature = "reply-egress-gate",
    any(
        feature = "codec-response",
        feature = "liveliness-token",
        feature = "declare-subscriber"
    )
))]
pub type ReplyEgressGate =
    alloc::boxed::Box<dyn Fn(&crate::judged::JudgedFacts<'_>) -> bool + Send + Sync>;

/// The egress gate of everything one link sends ([`SessionLinkActions::set_egress_gate`]):
/// what it answers of the message whose facts it is handed, which the link it is handed sends,
/// asked as the send says. The link is handed so the gate reads what it governs by (the link's
/// peer and its subject) as they stand when the message leaves, a gate being installed before the
/// link's handshake names its peer. A `Box` for the reason a [`ReplyEgressGate`] is one.
#[cfg(wz_egress_gate)]
pub type EgressGate<R, T> = alloc::boxed::Box<
    dyn Fn(&crate::judged::JudgedFacts<'_>, &SessionLinkActions<R, T>, EgressAsk) -> EgressVerdict
        + Send
        + Sync,
>;

/// What a link's egress gate answers of one message ([`EgressGate`]).
#[cfg(wz_egress_gate)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EgressVerdict {
    /// The message is sent nowhere, and the send answers as one that was.
    Refuse,
    /// The message is sent as it is.
    Admit,
    /// The message is sent with this QoS in place of its own, on the band and with the express
    /// flag it names, as upstream's QoS overwrite rewrites a message before its face schedules it
    /// (`zenoh/src/net/primitives/mux.rs` @ `if self.interceptor.load().intercept(&mut msg, &mut ctx) {`).
    #[cfg(wz_egress_qos)]
    AdmitWith(crate::sample::QosLevel),
}

/// What a send asks of a link's egress gate (`EgressGate`), which its caller names where it
/// sends a message it offered the link before: upstream asks a message's interceptors once,
/// before the message is scheduled, and a rule that keeps what it admitted (a rate limit) answers
/// a second ask of the same message as a second message, so a message offered again is not asked
/// whether it leaves. Present in every build with a heap, so the sends that take it keep one
/// signature; a build with no gate reads nothing of it.
#[cfg(feature = "alloc")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EgressAsk {
    /// Whether the message leaves, and with what QoS: the first offer of a message to the link.
    Admission,
    /// The QoS alone of a message an earlier ask admitted, which a send that offers it again
    /// after the link had no room for it asks: no rule that keeps anything is asked, and the gate
    /// refuses nothing.
    Qos,
}

// R2928 — the outcome and the deadline moved to `crate::tx_deadline`, which
// the multicast transmission pipeline shares.
#[cfg(wz_data_send)]
use crate::tx_deadline::PushDeadline;
use crate::tx_deadline::TxExpiry;

impl<R: SessionRuntime, T: TimeSource> Deref for SessionLinkActions<R, T> {
    type Target = SessionCore<R, T>;
    #[inline]
    fn deref(&self) -> &SessionCore<R, T> {
        // R311y205 (IMPL-2b-i) — `core` is an `R::Shared<SessionCore>`; the
        // pointer's own `Deref` resolves it to the shared kernel (auto-deref).
        &self.core
    }
}

/// R121f1 — wire-spec-mandatory Patch extension entry for the Init
/// transport-message ext chain. Zenoh's Init handshake includes a
/// `_Z_MSG_EXT_ID_INIT_PATCH` extension (header byte `0x07 |
/// _Z_MSG_EXT_ENC_ZINT = 0x27`, body = `zint64(_Z_CURRENT_PATCH = 1)`)
/// that announces the protocol patch level. Without it, zenoh-pico's
/// accepting side caps `iam._body._init._patch` to the peer's
/// announced value via the size-negotiation rule at
/// `vendor/zenoh-pico/src/transport/unicast/transport.c:237-241`:
///
/// ```c
/// #if Z_FEATURE_FRAGMENTATION == 1
///     if (iam._body._init._patch > tmsg._body._init._patch) {
///         iam._body._init._patch = tmsg._body._init._patch;
///     }
/// #endif
/// ```
///
/// But `_z_t_msg_make_init_ack`
/// (`vendor/zenoh-pico/src/protocol/definitions/transport.c:187-191`)
/// has already set `_Z_FLAG_T_Z` on the InitAck header before the cap
/// runs. The cap reduces `iam._patch` to `_Z_NO_PATCH = 0`, which
/// makes `_z_init_encode`
/// (`vendor/zenoh-pico/src/protocol/codec/transport.c:206-216`) skip
/// the patch-ext emit — but the header `Z=1` is now frozen onto the
/// wire. The peer (i.e. wz) reads `Z=1` and expects ext bytes, but
/// the payload terminates at the body — `NeedMoreBytes`, the wz
/// session FSM closes, and zenoh-pico logs `Connection accept
/// handshake failed with error -117`.
///
/// Mirroring zenoh-pico's `_z_t_msg_make_init_syn` / `make_init_ack`
/// invariant (`_patch = _Z_CURRENT_PATCH`) on the wz outbound side
/// keeps the negotiation symmetric — peer's `tmsg._patch = 1`,
/// `iam._patch` stays `1`, and the patch-ext bytes accompany the
/// `Z=1` header on the wire. This is the foreign-interop fix for the
/// R121f1 carry surfaced when wz initiator dialed zenoh-pico
/// peer-listen; the wz↔wz path (R121f) was symptom-free because
/// both ends previously emitted Init bodies with `Z=0`.
///
/// R311y605 — built through [`crate::extpatch::encode_patch_ext`] rather than
/// from a literal here. The header was spelled `0x07 | 0x20` while
/// [`crate::extpatch::peer_patch`] — wz's own READER of this very entry —
/// matches on `PATCH_EXT_ID | EXT_ENC_Z64` through the named constants. Two
/// spellings of one wire fact, on the two sides of the same extension: had
/// either moved, wz would have emitted an extension its own reader skips, and
/// the only witness would have been a foreign peer. The literal is also why a
/// `grep extpatch` over this crate finds a complete reader and no emit, which
/// is how a stale "the Patch ext is not attached" claim survived in the
/// inventory and how THIS round first re-derived it.
pub fn default_init_patch_ext_entry() -> ExtEntryOwned {
    crate::extpatch::encode_patch_ext()
}

// R311dz-pre — bridge the observer's generic reply writer to the action
// bundle. The inherent `send_response_final` method (below, in the
// `impl<R: SessionRuntime, T: TimeSource>` block) carries the real encode +
// enqueue; the trait method delegates to it so the observer's replying
// dispatch (`dispatch_event_replying<S: ResponseSink>` and the composing
// `dispatch`) can drive any runtime's actions handle. The delegating call resolves to the
// inherent method (inherent shadows trait in method-call resolution), so there
// is no recursion. The owned `send_response` is inherent only: a holder of the
// bundle as a `ResponseSink` links no encoder of the owned record. The method
// set is empty in a build with neither response codec, matching the trait's
// gated surface.
//
// R311lq — `SessionLinkActions` is the full-session bundle, so it
// implements ALL THREE observer drain-sink concerns. They are separate
// `impl` blocks (one per cohesive trait) rather than one fat impl: the
// segregation lets a partial runtime sink (the multicast reply loop)
// implement only `ResponseSink` without being forced to satisfy the
// liveliness concerns.
// R311y739 — the session's own declarations are our id space, and this bundle answers for them
// (`own_keyexprs`), so it is the thing an inbound resolver is handed. Declaring it through the
// trait rather than copying the table into the registry keeps ONE copy of the fact: a
// declaration and its retraction are seen by the next resolution.
//
// The publish path's answer to "what did I alias id N to" (`resolve_outbound_mapping`) and the
// receive path's are the same question asked of the same table.
impl<R: SessionRuntime, T: TimeSource> OwnMappingSpace for SessionLinkActions<R, T> {
    #[cfg(feature = "alloc")]
    fn resolve_own_mapping(&self, id: crate::wire_id::ExprId) -> Option<String> {
        self.resolve_outbound_mapping(id)
    }

    // The literal is copied out of the table under the lock, straight into the
    // caller's buffer: the in-place receive path resolves an `M=0` alias with
    // no `String` in between.
    #[cfg(feature = "alloc")]
    fn append_own_mapping(
        &self,
        id: crate::wire_id::ExprId,
        out: &mut dyn crate::wireexpr_resolve::KeyexprOut,
    ) -> Option<Result<(), crate::bounded::CapacityFull<()>>> {
        self.with_facts(|facts| {
            let keys = &mut facts.own_keyexprs;
            keys.space()?.append_own_mapping(id, out)
        })
    }

    // A session with no allocator declares no keyexpr of its own (`declare-keyexpr`
    // needs `alloc`), so no `M=0` alias names anything of ours: the answer is the one
    // a face with no space of its own gives.
    #[cfg(not(feature = "alloc"))]
    fn append_own_mapping(
        &self,
        _id: crate::wire_id::ExprId,
        _out: &mut dyn crate::wireexpr_resolve::KeyexprOut,
    ) -> Option<Result<(), crate::bounded::CapacityFull<()>>> {
        None
    }
}

impl<R: SessionRuntime, T: TimeSource> ResponseSink for SessionLinkActions<R, T> {
    #[cfg(all(feature = "codec-response", feature = "storage-profile"))]
    fn send_reply_parts(&self, parts: crate::reply_stage::ReplyParts<'_>) {
        let _ = self.send_reply_or_err(parts);
    }
    #[cfg(feature = "codec-response-final")]
    fn send_response_final(
        &self,
        request_id: crate::wire_id::RequestId,
        qos: crate::sample::QosLevel,
    ) {
        self.send_response_final(request_id, qos);
    }

    // The holder of the answer route, a trait object, reaches the face's own hold through it.
    fn hold_replies(&self) -> bool {
        SessionLinkActions::hold_replies(self)
    }

    fn release_replies(&self, raised: bool) {
        SessionLinkActions::release_replies(self, raised);
    }

    // The replies of a drain and the `Final` that ends them leave as one frame. The window is
    // opened only when nobody has one open (the application's own `batch_start`, or the writer's
    // standing one), and closed only by the call that opened it, so neither is ever cut short.
    // Closing deactivates before it drains, as `batch_stop` does, so a send racing the close goes
    // out directly rather than into a window that is closing.
    //
    // Gated as the window's reader `TxConduits::is_active` is, which this calls.
    #[cfg(all(feature = "transport-batching", wz_data_send))]
    fn begin_burst(&self) -> bool {
        // A window the session's senders pace has no writer to drain it at the burst's end, so
        // the burst holds a window of its own unless the caller's is open.
        let paced_alone = self.tx.conduits.paced() && !self.tx.conduits.caller_window_open();
        if self.tx.conduits.is_active() && !paced_alone {
            return false;
        }
        self.tx.conduits.set_active(true);
        true
    }

    #[cfg(all(feature = "transport-batching", wz_data_send))]
    fn end_burst(&self, opened: bool) {
        if opened {
            self.tx
                .conduits
                .close_and_drain(crate::transport_tx::WINDOW_CALLER, || {
                    self.flush_open_batch()
                });
        }
    }
}

/// A reply whose own bytes the session could not write: past what the codec or the wire carries,
/// or refused by the writer of its parts.
#[cfg(all(feature = "codec-response", feature = "storage-profile"))]
struct UnwritableReply;

#[cfg(all(feature = "codec-response", feature = "storage-profile"))]
impl<R: SessionRuntime, T: TimeSource> SessionLinkActions<R, T> {
    /// How many replies handed to this session it could not write, each counted once: their own
    /// bytes are past what the codec or the wire carries. Each is answered by an Err in its place
    /// where the build writes one (`query-reply-err`) and that Err can be written.
    pub fn unwritable_replies(&self) -> u32 {
        self.unwritable_replies.load(Ordering::Relaxed)
    }

    /// Send the reply of `parts` as [`ResponseSink::send_reply_parts`] does: the parts that went to
    /// the link, the reply's own or, where its own bytes cannot be written, the Err in its place
    /// ([`crate::reply_stage::ReplyParts::err_in_place`]); `None` where neither could be written.
    /// The reply is counted ([`Self::unwritable_replies`]) once, whether an Err stands in its place
    /// or not. A caller that holds a reply its link had no room for holds what this answers.
    pub fn send_reply_or_err<'p>(
        &self,
        parts: crate::reply_stage::ReplyParts<'p>,
    ) -> Option<crate::reply_stage::ReplyParts<'p>> {
        if self.dispatch_reply_parts(parts).is_ok() {
            return Some(parts);
        }
        self.note_unwritable_reply(parts.rid);
        let err = parts.err_in_place()?;
        self.dispatch_reply_parts(err).ok().map(|()| err)
    }

    /// One reply the session could not write, of the request `rid`: counted, and told.
    fn note_unwritable_reply(&self, rid: crate::wire_id::RequestId) {
        self.unwritable_replies.fetch_add(1, Ordering::Relaxed);
        crate::diag_warn!("a reply to request {} could not be written", rid);
    }

    // A reply is written as the codec's borrowed `Response` from the parts it was described
    // by and encoded into the lent slot: no `QueryReply`, no `ResponseOwned`. Routed as
    // `dispatch_response` routes a response: on the band and with the express bit of the
    // reply's own `ext_qos`, reliable, and an express reply drains the open batch. This
    // surface has no error channel, so a transport-down reject drops the emit as the dead
    // link would.
    //
    // The same writer serves both storage policies, and a reply the wire cannot carry is
    // refused under either: the owned path refuses the same replies (a reply that names no
    // key), and the heap drain skips one whose bounded field overflows. A reply to a query
    // that named its key by an id of the link's dictionary (`shared-key-ids`) names it as
    // the query did. The OWNED record is built only where something reads it: the session's
    // egress policy asks a verdict of it, or a routing namespace decorates its key. Those go the
    // way every owned reply goes, through [`Self::send_response`]. The transport's statistics
    // classify the reply off its parts, as they classify the owned record of the same parts.
    // Out of line: each reply a queryable writes where it is made sends through
    // this one body rather than a copy of the writer and the dispatch apiece. `Err` for a reply
    // whose own bytes cannot be written, which [`ResponseSink::send_reply_parts`] answers.
    #[cfg(all(feature = "codec-response", feature = "storage-profile"))]
    #[inline(never)]
    fn dispatch_reply_parts(
        &self,
        parts: crate::reply_stage::ReplyParts<'_>,
    ) -> Result<(), UnwritableReply> {
        // A buffer of shared memory goes as its descriptor where the face can read it; the lent
        // writer below writes a reply's bytes.
        #[cfg(all(feature = "transport-shm", feature = "codec-response"))]
        if self.send_reply_as_descriptor(&parts) {
            return Ok(());
        }
        // The parts as the wire carries them: an Err under `reply-err-key` = `empty` names no key.
        let wire = parts.with_err_key(self.params.policy.reply_err_key());
        #[cfg(feature = "alloc")]
        if !self.reply_can_be_written_from_parts() {
            let response = crate::query::QueryReply::from_parts(&wire)
                .into_response()
                .map_err(|_| UnwritableReply)?;
            self.send_response(response);
            return Ok(());
        }
        let Ok(writer) = crate::lent_response::ResponseWriter::new(wire) else {
            return Err(UnwritableReply);
        };
        #[cfg(feature = "shared-key-ids")]
        let writer = writer.naming(self.with_facts(|facts| {
            let keys = &mut facts.link_keys;
            keys.reply_key(parts.rid, parts.keyexpr)
        }));
        let qos = parts.qos;
        #[cfg(feature = "transport-stats")]
        let class = self.stats_keys_of(
            crate::network_message::reply_parts_stats_class(&parts),
            || Some(parts.keyexpr),
        );
        #[cfg(not(feature = "transport-stats"))]
        let class = crate::stats::NetworkStatsClass::unread();
        // The reply's own size: a Response has no size constant (its payload's bound is a u32
        // length), and the link lends a slot of this size. A reply the writer refuses is refused
        // by the encode below too.
        let size = crate::transport_tx::size_hint(|| writer.encoded_len().unwrap_or(0));
        let sent = self.dispatch_network_message_at(
            DispatchStage::Fresh,
            crate::transport_tx::OutboundMessage::reply(
                qos,
                true,
                size,
                class,
                as_encoder(&|sink| writer.encode_tx(sink)),
            )
            .on(self.reply_conduit(qos.priority(), true)),
        );
        #[cfg(feature = "transport-batching")]
        if qos.is_express() {
            self.flush_express(qos.priority());
        }
        // A refusal of the reply's own bytes is the reply's; any other is the link's, which drops
        // it as a dead link would.
        if matches!(sent, Err(SendWireError::Codec(_))) {
            return Err(UnwritableReply);
        }
        Ok(())
    }
}

// R283 / R311hn (Track 2) — drain targets for the declarer-side
// interest-response borrowed emit seam. The registry/observer pass
// borrowed args (no owned `DeclareOwned` crosses the seam); this AP
// sink owns the encode by building a `DeclareOwned` and routing it
// through the inherent `Self::send_declare` (encode via `VecSink` +
// enqueue). An MCU sink would instead encode through `SliceSink` over
// a stack buffer. Inherent-method resolution shadows nothing here
// (these are distinct names from the inherent `send_declare`).
// R311ho — the reply wire shape has a single source in
// `wz-session-core::declare::local_token` (`build_token_reply` /
// `build_final_reply`, borrowed). The AP sink derives the owned form
// via `Declare::into_owned` and routes it through the inherent
// `Self::send_declare` (encode via `VecSink` + enqueue); an MCU sink
// encodes the same borrowed value through `SliceSink`. No reply-shape
// duplication across profiles.
impl<R: SessionRuntime, T: TimeSource> DeclareReplySink for SessionLinkActions<R, T> {
    // An Interest's answer leaves as one frame, in the window a drain's replies take.
    fn begin_answer(&self) -> bool {
        ResponseSink::begin_burst(self)
    }
    fn end_answer(&self, opened: bool) {
        ResponseSink::end_burst(self, opened)
    }
    // With no allocator the reply is written into the lent slot by the one writer of the
    // declarations a link and a group send (`LentDeclaration::TokenReply`): the bytes of the
    // borrowed reply the heap form converts to its owned mirror (`build_token_reply`), on the
    // control band with the default QoS a reply with no `ext_qos` reads as.
    #[cfg(all(feature = "liveliness-token", not(feature = "alloc")))]
    fn send_declare_token_reply(
        &self,
        token_id: u64,
        keyexpr: &str,
        interest_id: u64,
    ) -> crate::response_sink::ReplySent {
        // A keyexpr past the session's `MAX_KEYEXPR_BYTES` is not answered, as the subscriber
        // reply skips one. A build that fixes the bound compares nothing here: the token
        // table's rows refused such a key when it was registered.
        if !self
            .params
            .limits
            .max_keyexpr_bytes_held()
            .admits(keyexpr.len())
        {
            return Ok(());
        }
        self.dispatch_declare_lent(&LentDeclaration::TokenReply {
            token_id,
            keyexpr,
            interest_id,
        })
    }
    // A lend-only session writes the reply from its parts, as the session with no allocator
    // does, and builds the owned one only for what reads it (`send_declare_from_parts`).
    #[cfg(all(
        feature = "liveliness-token",
        feature = "alloc",
        feature = "tx-lend-only"
    ))]
    fn send_declare_token_reply(
        &self,
        token_id: u64,
        keyexpr: &str,
        interest_id: u64,
    ) -> crate::response_sink::ReplySent {
        if !self
            .params
            .limits
            .max_keyexpr_bytes_held()
            .admits(keyexpr.len())
        {
            return Ok(());
        }
        self.send_declare_from_parts(
            || {
                build_token_reply(token_id, keyexpr, interest_id)
                    .and_then(|reply| {
                        reply.try_into_owned_in::<crate::transport_profile::TransportStorage>()
                    })
                    .ok()
            },
            || {
                self.dispatch_declare_lent(&LentDeclaration::TokenReply {
                    token_id,
                    keyexpr,
                    interest_id,
                })
            },
        )
    }
    #[cfg(all(
        feature = "liveliness-token",
        feature = "alloc",
        not(feature = "tx-lend-only")
    ))]
    fn send_declare_token_reply(
        &self,
        token_id: u64,
        keyexpr: &str,
        interest_id: u64,
    ) -> crate::response_sink::ReplySent {
        // A keyexpr past the session's `MAX_KEYEXPR_BYTES` or the protocol's bound is not
        // answered, as the subscriber reply below skips one: the chain's `DeclFinal` still
        // terminates the interest. A build that fixes the bound compares nothing here.
        if !self
            .params
            .limits
            .max_keyexpr_bytes_held()
            .admits(keyexpr.len())
        {
            return Ok(());
        }
        match build_token_reply(token_id, keyexpr, interest_id).and_then(|reply| {
            reply.try_into_owned_in::<crate::transport_profile::TransportStorage>()
        }) {
            Ok(declare) => self.send_declare(declare),
            // An answer that cannot be built is consumed unsent, as one past the bound is.
            Err(_) => Ok(()),
        }
    }
    #[cfg(all(
        any(feature = "liveliness-token", feature = "declare-subscriber"),
        not(feature = "alloc")
    ))]
    fn send_declare_final_reply(&self, interest_id: u64) -> crate::response_sink::ReplySent {
        self.dispatch_declare_lent(&LentDeclaration::FinalReply { interest_id })
    }
    #[cfg(all(
        any(feature = "liveliness-token", feature = "declare-subscriber"),
        feature = "alloc",
        feature = "tx-lend-only"
    ))]
    fn send_declare_final_reply(&self, interest_id: u64) -> crate::response_sink::ReplySent {
        self.send_declare_from_parts(
            || {
                Some(crate::declare_build::build_declare_final_reply(
                    self.declare_form(),
                    interest_id,
                ))
            },
            || self.dispatch_declare_lent(&LentDeclaration::FinalReply { interest_id }),
        )
    }
    #[cfg(all(
        any(feature = "liveliness-token", feature = "declare-subscriber"),
        feature = "alloc",
        not(feature = "tx-lend-only")
    ))]
    fn send_declare_final_reply(&self, interest_id: u64) -> crate::response_sink::ReplySent {
        // R311y530 — built through the UNGATED `declare_build` twin rather than
        // `local_token::build_final_reply`, so this arm compiles in a
        // `declare-subscriber`-without-`liveliness-token` build (the
        // `local_token` module is gated on the latter). Same bytes: both stamp
        // the I-flag + interest_id onto a bodyless `DeclFinal`.
        self.send_declare(crate::declare_build::build_declare_final_reply(
            self.declare_form(),
            interest_id,
        ))
    }
    // With no allocator the reply is written from the caller's own text through the
    // borrowed writer of `lent_control`; a keyexpr longer than the session's
    // `MAX_KEYEXPR_BYTES` is skipped, as the heap form skips one. Nothing here is sized by
    // the bound, so the value is compared even where the build fixes it.
    #[cfg(all(feature = "declare-subscriber", not(feature = "alloc")))]
    fn send_declare_subscriber_reply(
        &self,
        subscriber_id: u64,
        keyexpr: &str,
        interest_id: u64,
    ) -> crate::response_sink::ReplySent {
        if !self.params.limits.max_keyexpr_bytes().admits(keyexpr.len()) {
            return Ok(());
        }
        self.dispatch_declare_lent(&LentDeclaration::SubscriberReply {
            interest_id,
            subscriber_id,
            keyexpr,
        })
    }
    #[cfg(all(
        feature = "declare-subscriber",
        feature = "alloc",
        feature = "tx-lend-only"
    ))]
    fn send_declare_subscriber_reply(
        &self,
        subscriber_id: u64,
        keyexpr: &str,
        interest_id: u64,
    ) -> crate::response_sink::ReplySent {
        // The heap form's bound, below.
        if !self
            .params
            .limits
            .max_keyexpr_bytes_held()
            .admits(keyexpr.len())
        {
            return Ok(());
        }
        self.send_declare_from_parts(
            || {
                crate::declare_build::build_declare_subscriber_reply_with_id(
                    self.declare_form(),
                    interest_id,
                    subscriber_id,
                    keyexpr,
                )
                .ok()
            },
            || {
                self.dispatch_declare_lent(&LentDeclaration::SubscriberReply {
                    interest_id,
                    subscriber_id,
                    keyexpr,
                })
            },
        )
    }
    #[cfg(all(
        feature = "declare-subscriber",
        feature = "alloc",
        not(feature = "tx-lend-only")
    ))]
    fn send_declare_subscriber_reply(
        &self,
        subscriber_id: u64,
        keyexpr: &str,
        interest_id: u64,
    ) -> crate::response_sink::ReplySent {
        // A reply keyexpr past the session's `MAX_KEYEXPR_BYTES`, or longer than the
        // bounded codec field, is not answered; the chain's `DeclFinal` still terminates
        // the peer's CURRENT interest, so a skipped reply degrades to "no matching
        // subscriber" rather than leaving the peer's query unresolved. A build that fixes
        // the bound compares nothing here, as before it could be stated: its codec field
        // refuses what it cannot hold.
        if !self
            .params
            .limits
            .max_keyexpr_bytes_held()
            .admits(keyexpr.len())
        {
            return Ok(());
        }
        match crate::declare_build::build_declare_subscriber_reply_with_id(
            self.declare_form(),
            interest_id,
            subscriber_id,
            keyexpr,
        ) {
            Ok(declare) => self.send_declare(declare),
            // An answer that cannot be built is consumed unsent, as one past the bound is.
            Err(_) => Ok(()),
        }
    }
    #[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
    fn send_undeclare_subscriber_reply(
        &self,
        subscriber_id: u64,
    ) -> crate::response_sink::ReplySent {
        // The inherent emit a routed subscriber's own teardown uses, reached
        // with the AGGREGATE decl id instead of a subscription id. One
        // emitter, so the retraction of an aggregate declaration is
        // byte-identical to any other id-only `UndeclSubscriber` — and, since
        // R2292 put both ids in one space, unambiguous on the peer.
        Self::send_undeclare_subscriber(self, subscriber_id)
    }
    // The queryable twin of the subscriber reply above: a QUERIER's interest is
    // answered with the queryables this session holds, each stamped with the
    // interest's id. A key longer than the bounded codec field cannot be encoded;
    // the chain's `DeclFinal` still terminates the interest, so a skipped reply
    // degrades to "no matching queryable", as the subscriber reply does.
    //
    // `send_declare` below exists only where a declaration can be sent at all
    // (`liveliness-token` or `declare-subscriber`, on the heap profile), so this
    // override has the same reach as the observer's staging of the answer; a build
    // without either keeps the trait's default and sends nothing.
    #[cfg(all(
        feature = "alloc",
        feature = "tx-lend-only",
        feature = "declare-queryable",
        any(feature = "liveliness-token", feature = "declare-subscriber")
    ))]
    fn send_declare_queryable_reply(
        &self,
        queryable_id: u64,
        keyexpr: &str,
        complete: bool,
        interest_id: u64,
    ) -> crate::response_sink::ReplySent {
        let info = crate::queryable_info::QueryableInfo {
            complete,
            distance: 0,
        };
        self.send_declare_from_parts(
            || {
                crate::declare_build::build_declare_queryable_reply_with_id(
                    self.declare_form(),
                    interest_id,
                    queryable_id,
                    keyexpr,
                    info,
                )
                .ok()
            },
            || {
                self.dispatch_declare_lent(&LentDeclaration::QueryableReply {
                    interest_id,
                    queryable_id,
                    keyexpr,
                    complete,
                })
            },
        )
    }
    #[cfg(all(
        feature = "alloc",
        not(feature = "tx-lend-only"),
        feature = "declare-queryable",
        any(feature = "liveliness-token", feature = "declare-subscriber")
    ))]
    fn send_declare_queryable_reply(
        &self,
        queryable_id: u64,
        keyexpr: &str,
        complete: bool,
        interest_id: u64,
    ) -> crate::response_sink::ReplySent {
        let info = crate::queryable_info::QueryableInfo {
            complete,
            distance: 0,
        };
        match crate::declare_build::build_declare_queryable_reply_with_id(
            self.declare_form(),
            interest_id,
            queryable_id,
            keyexpr,
            info,
        ) {
            Ok(declare) => self.send_declare(declare),
            // An answer that cannot be built is consumed unsent, as one past the bound is.
            Err(_) => Ok(()),
        }
    }
}

// F3/R311ka — drain target for the registry's staged get
// terminations; delegates to the inherent twin (the same shape as
// `send_response` / `send_response_final` above), so sweep callers
// that hold the actions handle directly (the wz-ap-demo ticker)
// need no trait import.
impl<R: SessionRuntime, T: TimeSource> LivelinessGetPrune for SessionLinkActions<R, T> {
    #[cfg(feature = "liveliness-get")]
    fn prune_liveliness_get_interest(&self, interest_id: u64) {
        SessionLinkActions::prune_liveliness_get_interest(self, interest_id);
    }
}

/// Writes the fields of a struct into the memory at a raw pointer, one statement for each, from
/// the `name: expr` list a struct literal takes (attributes included).
///
/// A struct literal of this size is built as a value and then moved to where it is kept, and the
/// value is a copy in the frame of whoever builds it; the fields made here are made one after the
/// other, each in a block of its own, so no two of them are alive together and the compiler can
/// give them one stack slot. The list is also destructured, without `..`, in a closure that is
/// never called: a field left out of the list does not compile, as it would not in a literal.
///
/// A field whose value is itself large goes in the `in_place` list: it is given the address of
/// its field and writes it there, in a function of its own (`name => |field| write(field)`), so
/// that what it holds while it does is released before the next field is made. Two values made
/// in one function were two slots of its frame, however the statements were cut.
macro_rules! write_fields {
    (
        $at:expr, $ty:ident {
            $( $(#[$m:meta])* $f:ident : $e:expr ),* $(,)?
        } in_place {
            $( $(#[$pm:meta])* $g:ident => $init:expr ),* $(,)?
        }
    ) => {{
        let at = $at;
        $(
            $(#[$m])*
            {
                let value = $e;
                // SAFETY: `at` is valid for writes of the whole struct and holds no live value
                // (the caller's contract); each field is written once, and none is read.
                unsafe { core::ptr::addr_of_mut!((*at).$f).write(value) };
            }
        )*
        $(
            $(#[$pm])*
            {
                // SAFETY: as above; the function is given the address of the field to write.
                let field = unsafe { core::ptr::addr_of_mut!((*at).$g) };
                ($init)(field);
            }
        )*
        let _every_field_is_listed = || {
            // SAFETY: never called; the pattern is only type-checked.
            let $ty { $( $(#[$m])* $f: _, )* $( $(#[$pm])* $g: _, )* } = unsafe { &*at };
        };
    }};
}

/// What opening a link in the session's stats partition leaves for the two halves of the bundle:
/// the partition's metrics for the kernel and the link's slot in them for the link. Empty
/// without `transport-stats`.
struct LinkSeed {
    #[cfg(feature = "transport-stats")]
    metrics: crate::stats_registry::TransportMetrics,
    #[cfg(feature = "transport-stats")]
    slot: Option<crate::stats_registry::LinkSlot>,
}

impl LinkSeed {
    /// R2825 (`transport-stats`) — open this link in the session's stats
    /// partition, labelled with the locator pair written from the ends the
    /// link in `place` names, asked of it here as every reader of its ends
    /// asks (`crate::link_facts`). A link with no ends, or a place that
    /// resolves to none, gets no slot: its link-scoped families are not
    /// recorded, rather than recorded under invented labels.
    fn open<R: SessionRuntime>(place: &R::LinkPlace) -> Self {
        #[cfg(feature = "transport-stats")]
        {
            let mut metrics = crate::stats_registry::TransportMetrics::default();
            let slot = R::hold_link(place).and_then(|link| {
                crate::link::BoxedLinkDriver::link_ends(&*link)
                    .and_then(|ends| ends.endpoints().ok())
                    .map(|ends| {
                        metrics
                            .open_link(crate::stats_registry::LinkLabels::new(&ends.src, &ends.dst))
                    })
            });
            Self { metrics, slot }
        }
        #[cfg(not(feature = "transport-stats"))]
        {
            let _ = place;
            Self {}
        }
    }
}

/// The two halves of a link's action bundle, not yet made: what
/// [`SessionLinkActions::build_held`] hands the holder of the halves, which writes them where it
/// keeps them ([`Self::write`]) or takes them as values ([`Self::into_values`]). Written in place,
/// the session's kernel, the larger half, is never a value of the frame that makes the link.
#[cfg(not(feature = "session-slot"))]
pub struct HalvesMaking<R: SessionRuntime, T: TimeSource> {
    /// The link, placed.
    place: R::LinkPlace,
    params: SessionInitParams,
    clock: T,
    seed: LinkSeed,
    /// The word the link's due is lent, where its holder lends one (`Self::lend_due`).
    due: Option<DueLend<R::Word>>,
}

#[cfg(not(feature = "session-slot"))]
impl<R: SessionRuntime, T: TimeSource> HalvesMaking<R, T> {
    /// Keep the link's due in `lend`'s word, a row's of the table that holds the link
    /// (`crate::due_word`), rather than in a word of its own.
    pub fn lend_due(mut self, lend: DueLend<R::Word>) -> Self {
        self.due = Some(lend);
        self
    }

    /// Write the link's half at `link` and the session's kernel at `core`, each field by field.
    ///
    /// # Safety
    ///
    /// `link` and `core` are valid for writes of their types, do not overlap and hold no live
    /// value, which is not dropped. Both are whole once this returns; a write that unwinds leaves
    /// them partly written, and whoever reserved them then neither reads nor drops them.
    pub unsafe fn write(self, link: *mut LinkState<R>, core: *mut SessionCore<R, T>) {
        let Self {
            place,
            params,
            clock,
            seed,
            due,
        } = self;
        // SAFETY: the caller's contract, which is each writer's: a place of each half's type
        // that holds nothing, apart from the other.
        unsafe {
            SessionLinkActions::<R, T>::init_link(link, place, &seed, DueWord::of(due));
            SessionLinkActions::<R, T>::init_core(core, params, clock, seed);
        }
    }

    /// The two halves as values, for a holder that keeps each behind a pointer it makes of a
    /// value (the runtime's `ShareValues::share`).
    pub fn into_values(self) -> (LinkState<R>, SessionCore<R, T>) {
        let mut link = core::mem::MaybeUninit::<LinkState<R>>::uninit();
        let mut kernel = core::mem::MaybeUninit::<SessionCore<R, T>>::uninit();
        // SAFETY: both are uninitialised locals, apart, and `write` leaves each whole.
        unsafe {
            self.write(link.as_mut_ptr(), kernel.as_mut_ptr());
            (link.assume_init(), kernel.assume_init())
        }
    }
}

/// Generic-`R` constructor (Stage 2c) — the runtime-agnostic body behind the
/// concrete `new_session_actions` AP wrapper (in `wz-runtime-tokio`). Every
/// mutex slot is staged via `R::new_mutex` so the lwIP MCU profile composes
/// the same bundle against `critical_section::Mutex`; the tokio wrapper is a
/// thin `R = TokioRuntime` shim. The `None::<…>` / `Vec::<…>::new()` /
/// `Type::default()` arg annotations are mandatory: `R::Mutex<T>` is a
/// GAT projection (non-injective), so the element type cannot be inferred
/// back from the struct field type — it must be spelled at the `new_mutex`
/// argument.
impl<R: SessionRuntime, T: TimeSource> SessionLinkActions<R, T> {
    /// Construct a session action bundle for one logical FSM instance over
    /// any `R: SessionRuntime`. `driver` is the per-profile `R::LinkSink`
    /// (tokio `Arc<dyn BoxedLinkDriver + Send + Sync>`, lwIP `Rc<dyn _>`);
    /// `params` are captured by value; `clock` is the shared monotonic
    /// clock (R263 + R294) consumed by [`Self::handle_inbound`] and the
    /// `record_established_at` action.
    ///
    /// [`HeapRefused`] when the heap has no room for the bundle's halves or its handle, the
    /// parts handed let go of: the open that asked for it is refused.
    ///
    /// Absent under `session-slot`: there the bundle is built in a slot of fixed
    /// storage (`crate::session_slot::SessionSlots`), not behind a handle the
    /// runtime wraps it in.
    #[cfg(not(feature = "session-slot"))]
    pub fn new_generic(
        driver: R::LinkSink,
        params: SessionInitParams,
        clock: T,
    ) -> Result<R::ActionsHandle<T>, HeapRefused>
    where
        R: ShareValues + WrapsActions,
    {
        R::wrap_actions(Self::build(driver, params, clock)?)
    }

    /// The bundle itself, built from its parts: what [`Self::new_generic`] wraps
    /// in the runtime's handle.
    ///
    /// R311ja — `new_generic` wraps this through the per-profile
    /// `wrap_actions` seam (tokio `Arc`, lwIP `Rc`) so one constructor serves
    /// both the multi-thread AP handle and the single-task MCU handle without
    /// naming a concrete pointer. `alloc::sync::Arc` here would wall the
    /// bundle off ARMv6-M (no `target_has_atomic = "ptr"`).
    ///
    /// R311y205 (IMPL-2a) — the 5 per-link fields are grouped into
    /// `LinkState`, the rest into the shared `SessionCore`. IMPL-2b-i —
    /// each half is wrapped in the per-profile `R::Shared` pointer (tokio
    /// `Arc`, lwIP `Rc`) so N links can share ONE core; at N=1 both are
    /// refcount-1 pointers, behavior-identical to the pre-split struct.
    ///
    /// [`HeapRefused`] when the heap has no room for either half's pointer, both halves let go
    /// of.
    #[cfg(not(feature = "session-slot"))]
    pub fn build(
        driver: R::LinkSink,
        params: SessionInitParams,
        clock: T,
    ) -> Result<Self, HeapRefused>
    where
        R: ShareValues,
    {
        Self::build_held(driver, params, clock, |halves| {
            let (link, kernel) = halves.into_values();
            Ok::<_, HeapRefused>((Self::hold_link(link)?, Self::hold_core(kernel)?))
        })
    }

    /// The bundle built from its parts, each half made where `hold` keeps it: written in a place
    /// its caller reserved (a session's arena, [`HalvesMaking::write`]), so a link made after the
    /// session opened takes no memory of the heap for them and neither half is a value of the
    /// maker's frame, or made as a value and shared ([`Self::build`]). `Err` with what `hold`
    /// refused, the parts it was handed dropped.
    #[cfg(not(feature = "session-slot"))]
    pub fn build_held<E>(
        driver: R::LinkSink,
        params: SessionInitParams,
        clock: T,
        hold: impl FnOnce(
            HalvesMaking<R, T>,
        ) -> Result<(R::Shared<LinkState<R>>, R::Shared<SessionCore<R, T>>), E>,
    ) -> Result<Self, E> {
        Self::build_placed(R::place_link(driver), params, clock, hold)
    }

    /// [`Self::build_held`] over a link its holder placed itself: a place the runtime's holder made
    /// where it keeps the link (a face's row), which every send resolves and which resolves to
    /// nothing once the holder retired the link.
    #[cfg(not(feature = "session-slot"))]
    pub fn build_placed<E>(
        place: R::LinkPlace,
        params: SessionInitParams,
        clock: T,
        hold: impl FnOnce(
            HalvesMaking<R, T>,
        ) -> Result<(R::Shared<LinkState<R>>, R::Shared<SessionCore<R, T>>), E>,
    ) -> Result<Self, E> {
        let seed = LinkSeed::open::<R>(&place);
        let (link, core) = hold(HalvesMaking {
            place,
            params,
            clock,
            seed,
            due: None,
        })?;
        Ok(Self {
            link,
            core,
            // R2952 — installed by the runtime's `wrap_actions` when it has one.
            #[cfg(all(feature = "alloc", not(feature = "tx-lend-only")))]
            block_first_handoff: R::new_mutex(None),
            #[cfg(all(feature = "alloc", not(feature = "tx-lend-only"), wz_data_send))]
            deferred_sends: crate::send_deferral::DeferredSends::new(),
        })
    }

    /// The bundle built where it is kept, a slot's storage (`SlotClaim::open`): the link half and
    /// the kernel half are each written field by field into `at`, so no half is a value in the
    /// frame of the function that builds the bundle, which is on the dial's path.
    ///
    /// # Safety
    ///
    /// `at` is valid for writes of a `Self` and holds no live value, which is not dropped here.
    #[cfg(feature = "session-slot")]
    pub(crate) unsafe fn build_in(
        at: *mut Self,
        driver: R::LinkSink,
        params: SessionInitParams,
        clock: T,
    ) {
        let place = R::place_link(driver);
        let seed = LinkSeed::open::<R>(&place);
        // SAFETY: the caller's contract; the halves are the bundle's own fields.
        unsafe {
            Self::init_link(
                core::ptr::addr_of_mut!((*at).link),
                place,
                &seed,
                crate::due_word::OwnDue::default(),
            );
            Self::init_core(core::ptr::addr_of_mut!((*at).core), params, clock, seed);
            // R2952 — installed by the runtime's `wrap_actions` when it has one.
            #[cfg(all(feature = "alloc", not(feature = "tx-lend-only")))]
            core::ptr::addr_of_mut!((*at).block_first_handoff).write(R::new_mutex(None));
            #[cfg(all(feature = "alloc", not(feature = "tx-lend-only"), wz_data_send))]
            core::ptr::addr_of_mut!((*at).deferred_sends)
                .write(crate::send_deferral::DeferredSends::new());
        }
    }

    /// The per-link half, written into `at`.
    ///
    /// # Safety
    ///
    /// `at` is valid for writes of a `LinkState` and holds no live value.
    unsafe fn init_link(
        at: *mut LinkState<R>,
        place: R::LinkPlace,
        seed: &LinkSeed,
        due: LinkDue<R::Word>,
    ) {
        #[cfg(not(feature = "transport-stats"))]
        let _ = seed;
        write_fields!(
            at,
            LinkState {
                #[cfg(feature = "transport-stats")]
                tx: crate::transport_tx::LinkTx::over_place(place, seed.slot),
                #[cfg(not(feature = "transport-stats"))]
                tx: crate::transport_tx::LinkTx::over_place(place),
                stamps: StampWords::new(),
                due_ms: due,
                #[cfg(wz_data_send)]
                tx_limits: TxLimits::new(),
                #[cfg(feature = "transport-keepalive")]
                keepalive_armed: core::sync::atomic::AtomicBool::new(false),
                lease_armed: core::sync::atomic::AtomicBool::new(false),
                establish_phase: core::sync::atomic::AtomicU8::new(EstablishPhase::Before as u8),
                close_reason: <R::Word as crate::runtime_cell::WordCell>::new(CloseReason::word_of(
                    None,
                )),
                #[cfg(feature = "transport-multilink")]
                transport_deletion_taken: R::new_mutex(false),
                #[cfg(feature = "transport-multilink")]
                class: crate::link_class::LinkClass::default(),
                #[cfg(feature = "session-extshm")]
                shm_rx: R::new_mutex(crate::extshm::ShmRxSlot::default()),
                #[cfg(all(feature = "link-admission", target_has_atomic = "ptr"))]
                link_lease: R::new_mutex(None),
                intents: crate::link_intent::LinkIntents::default(),
            } in_place {}
        );
    }

    /// The kernel half, written into `at`.
    ///
    /// Never inlined, for the stack: the fields are made one at a time here, and a caller that
    /// inlined it would keep the largest of them (an extension chain, 204 bytes on
    /// `session-slot`) in its own frame.
    ///
    /// # Safety
    ///
    /// `at` is valid for writes of a `SessionCore` and holds no live value.
    #[inline(never)]
    unsafe fn init_core(
        at: *mut SessionCore<R, T>,
        params: SessionInitParams,
        clock: T,
        seed: LinkSeed,
    ) {
        // R121e — seed the outbound Frame SN with `params.initial_sn`
        // so the first emitted Frame matches the value announced in
        // the OpenSyn/OpenAck body. The peer enforces this start
        // value via its reliable-channel window tracking
        // (zenoh-pico unicast/transport.c:182-194).
        let initial_frame_sn = params.initial_sn;
        // Read before `params` moves into the core: the ring the inbound gates judge on before
        // the peer's capabilities are known.
        let own_sn_mask = Self::sn_mask_of(&params, None);
        // Upstream's form until the engine that opened the link says otherwise, read before
        // `params` moves into the core: the queries a link remembers the key form of.
        #[cfg(feature = "shared-key-ids")]
        let link_keys = crate::shared_key_ids::LinkKeys::new(
            None,
            crate::policy::KeyWireForm::Declared,
            params.limits.link_noted_requests(),
        );
        #[cfg(all(feature = "key-wire-forms", not(feature = "shared-key-ids")))]
        let link_keys =
            crate::shared_key_ids::LinkKeys::of_form(crate::policy::KeyWireForm::Declared);
        // The registry's partition the first link was opened in is the transmit state's.
        #[cfg(feature = "transport-stats")]
        let tx = crate::transport_tx::TransportTx::new(initial_frame_sn, seed.metrics);
        #[cfg(not(feature = "transport-stats"))]
        let tx = {
            let _ = seed;
            crate::transport_tx::TransportTx::new(initial_frame_sn)
        };
        write_fields!(
            at,
            SessionCore {
                #[cfg(feature = "resource-snapshot")]
                rx_intervals: crate::interval_meter::IntervalMeter::new(),
                // Nobody has asked this session anything from outside its loop.
                out_of_band: OutOfBand::new(),
                // Empty: a session owes its loop nothing until something
                // registers. What "empty" means is the profile's to decide,
                // which is why `Default` is this kernel's only interaction
                // with the value.
                iteration_work: R::IterationWork::default(),
                params: params,
                peer_open_lease_ms: <R::Word as crate::runtime_cell::WordCell>::new(NO_STAMP),
                // No Open admitted, no rule: the gates' seed writes it.
                peer: crate::peer_rx::PeerRx::new(own_sn_mask),
                // Every fact under one lock of its own (`SessionFacts`).
                facts: R::own_lock(SessionFacts {
                    handshake: HandshakeFacts {
                        remote_peer_zid: None::<SessionZid>,
                        peer_whatami: None::<u8>,
                        inbound_cookie: None::<SessionBytes<COOKIE_MAX>>,
                        inbound_peer_zid: None::<SessionZid>,
                        #[cfg(feature = "session-unicast-accept")]
                        inbound_opensyn_cookie: None::<SessionBytes<COOKIE_MAX>>,
                        awaiting_open_ack: false,
                        inbound_peer_init_caps: None::<PeerInitCaps>,
                        // R311y578 — NOT YET NEGOTIATED. The first admitted Init
                        // seeds it from wz's own announced level and caps it at the
                        // peer's; until then there is no agreed level and the
                        // Fragment chain-boundary markers stay off.
                        negotiated_patch: None::<u8>,
                        peer_region: None::<crate::extregion::RegionName>,
                        peer_remote_bound: None::<crate::extbound::Bound>,
                        local_remote_bound: None::<crate::extbound::Bound>,
                        expected_peer_zid: None,
                        #[cfg(feature = "link-settings")]
                        stated_initial_sn: None,
                        #[cfg(feature = "link-settings")]
                        stated_crossing: None,
                        #[cfg(all(feature = "link-settings", feature = "session-unicast-accept"))]
                        node_answers: crate::link_settings::NodeAnswers::default(),
                        #[cfg(all(feature = "link-settings", feature = "session-unicast-accept"))]
                        answered_node: None,
                    },
                    #[cfg(feature = "action-trace")]
                    trace: ActionTrace::default(),
                    // R311y813 — fail-closed until a host with an entropy source
                    // installs one; this crate has none to draw from.
                    cookie_nonce: None::<u64>,
                    // R2566 — nobody is authenticated until an accept-side OpenSyn
                    // says so. `None` is the pre-handshake truth, not a placeholder.
                    #[cfg(feature = "session-extauth")]
                    peer_auth_id: None,
                    // R2774 — nothing offered until the AP layer stages it; the
                    // slots below start equal to this, which is what makes it
                    // their starting point rather than a second copy.
                    offer: crate::transport_mode::SessionOffer::universal(),
                    // transport-lowlatency — false until the AP layer offers it
                    // (`set_lowlatency_offer`) and the peer's offer is ANDed in.
                    #[cfg(feature = "transport-lowlatency")]
                    is_lowlatency: false,
                    south_partition: crate::region_partition::SouthPartition::Auto,
                    // transport-qos — false until the AP layer offers it
                    // (`set_qos_offer`) and the peer's Init ext_qos offer is ANDed in.
                    #[cfg(feature = "transport-qos")]
                    is_qos: false,
                    // session-extqos — no band / no reliability declared until the
                    // AP config stages one (the wire stays the UNIT form).
                    #[cfg(feature = "session-extqos")]
                    qos_link: crate::extqos::QosLinkState::default(),
                    #[cfg(feature = "transport-compression")]
                    is_compression: false,
                    #[cfg(feature = "transport-shm")]
                    is_shm: false,
                    #[cfg(feature = "alloc")]
                    own_keyexprs: crate::declared_keyexprs::LinkKeyexprs::new(),
                    #[cfg(wz_egress_gate)]
                    egress_keys: crate::declared_keyexprs::DeclaredKeyexprs::default(),
                    #[cfg(feature = "key-wire-forms")]
                    link_keys,
                    // §5.21 routing-namespace — `None` until the AP layer installs the
                    // namespace via `set_namespace` at bring-up (the `is_lowlatency`
                    // config-default pattern). Zero footprint when the feature is off.
                    #[cfg(feature = "routing-namespace")]
                    namespace_egress: None::<OwnedNonWildKeyExpr>,
                    #[cfg(feature = "routing-namespace")]
                    namespace_ingress: None::<NamespaceIngress>,
                    #[cfg(feature = "transport-multilink")]
                    multilink: None,
                    #[cfg(feature = "transport-multilink")]
                    multilink_pubkey: None,
                }),
                // "No cap" until a host declares one — a profile that never
                // configures its reassembly bound keeps the prior behavior.
                #[cfg(feature = "transport-fragmentation")]
                max_reassembly_bytes: AtomicU64::new(u64::MAX),
                #[cfg(feature = "alloc")]
                room_once: <R::Flag as crate::runtime_cell::FlagCell>::new(false),
                #[cfg(feature = "alloc")]
                room_spent: <R::Flag as crate::runtime_cell::FlagCell>::new(false),
                #[cfg(feature = "alloc")]
                room_refused: <R::Flag as crate::runtime_cell::FlagCell>::new(false),
                #[cfg(feature = "tx-kept-chain")]
                chain_sender: <R::Word as crate::runtime_cell::WordCell>::new(0),
                #[cfg(feature = "alloc")]
                drops_for_room: <R::Flag as crate::runtime_cell::FlagCell>::new(true),
                #[cfg(wz_held_answer)]
                held_answer: core::array::from_fn(|_| R::new_mutex(HeldAnswer::default())),
                clock: clock,
                // R3b — empty dispatch (no auth ext, admits all = zenoh
                // `Auth::default()`); the AP layer installs the configured one.
                #[cfg(feature = "session-extauth")]
                auth: R::new_mutex(AuthDispatch::default()),
                // session-extshm — no authenticator until the AP installs one.
                #[cfg(feature = "session-extshm")]
                shm_auth: R::own_lock(crate::extshm::ShmAuthDispatch::empty()),
                peer_declarations_final: core::sync::atomic::AtomicBool::new(false),
                end_cause: AtomicU64::new(0),
                #[cfg(all(feature = "codec-response", feature = "storage-profile"))]
                unwritable_replies: AtomicU32::new(0),
                #[cfg(feature = "transport-closed-whole")]
                closed_whole: core::sync::atomic::AtomicBool::new(false),
                #[cfg(feature = "declaration-sync-watch")]
                peer_declaration_progress_ms: AtomicU64::new(u64::MAX),
                #[cfg(feature = "alloc")]
                peer_sync_bits: AtomicU8::new(0),
                tx: tx,
                #[cfg(all(
                    feature = "reply-egress-gate",
                    any(
                        feature = "codec-response",
                        feature = "liveliness-token",
                        feature = "declare-subscriber"
                    )
                ))]
                egress_reply_gate: R::new_mutex(None::<ReplyEgressGate>),
                #[cfg(all(
                    feature = "reply-egress-gate",
                    any(
                        feature = "codec-response",
                        feature = "liveliness-token",
                        feature = "declare-subscriber"
                    )
                ))]
                egress_reply_gate_set: core::sync::atomic::AtomicBool::new(false),
                #[cfg(wz_egress_gate)]
                egress_gate: R::new_mutex(None::<EgressGate<R, T>>),
                #[cfg(wz_egress_gate)]
                egress_gate_set: core::sync::atomic::AtomicBool::new(false),
                #[cfg(feature = "session-reconnect")]
                declaration_cache: R::own_lock(DeclarationCache::new()),
                #[cfg(feature = "session-reconnect")]
                declaration_sync: R::own_lock(DeclarationSync::new()),
                next_outbound_request_id: AtomicU32::new(0),
                app_wake_deadline_ms: AtomicU64::new(u64::MAX),
                // From 1: the id 0 is a router's (`alloc_next_token_id`).
                next_outbound_token_id: AtomicU64::new(1),
                next_outbound_interest_id: AtomicU64::new(0),
                next_outbound_entity_id: AtomicU64::new(0),
                #[cfg(feature = "shared-application-half")]
                node_ids: R::new_mutex(None::<alloc::sync::Arc<NodeIds>>),
                // R311y205 (IMPL-2b-iii) — the aggregation link set starts
                // EMPTY. A single-link session (every non-aggregating open,
                // incl feature-on max_links=1) never registers a link here, so
                // `send_wire` keeps its single-link `self.link` path; the
                // multilink join populates it (link 1 at register, link 2+ at
                // add_link) only when a session actually aggregates.
                #[cfg(feature = "transport-multilink")]
                links: LinkSet::<R>::default(),
            } in_place {
                // R121f1 — default ext chains seed both Init roles with the
                // patch-extension entry that zenoh-pico's accept-side
                // size-negotiation requires. See
                // [`default_init_patch_ext_entry`] for the wire-spec
                // citation and the foreign-interop failure mode this
                // closes.
                #[cfg(wz_ext_chains)]
                init_syn_ext => |field| unsafe { Self::init_ext_chain(field, true) },
                #[cfg(wz_ext_chains)]
                init_ack_ext => |field| unsafe { Self::init_ext_chain(field, true) },
                #[cfg(wz_ext_chains)]
                open_syn_ext => |field| unsafe { Self::init_ext_chain(field, false) },
                #[cfg(wz_ext_chains)]
                open_ack_ext => |field| unsafe { Self::init_ext_chain(field, false) },
            }
        );
    }

    /// One handshake ext chain, written into `at`: empty, or holding the patch entry
    /// ([`default_init_patch_ext_entry`]) the Init roles start with.
    ///
    /// Never inlined, for the stack: a chain is 200 bytes on `session-slot`, and four of them
    /// made in `init_core` were four slots of its frame.
    ///
    /// # Safety
    ///
    /// `at` is valid for writes of the chain's mutex and holds no live value.
    #[cfg(wz_ext_chains)]
    #[inline(never)]
    unsafe fn init_ext_chain(at: *mut R::Mutex<ExtChainBuf>, patch: bool) {
        // The growable chain holds exactly what it starts with: a push onto an empty `Vec`
        // reserves room for four entries, and the two Init chains of the slim heap profile's
        // acceptor then took a few hundred bytes more of its 4 KB heap than they need, which
        // ran it out mid-handshake (Layer Q's microbit leg, from `47d33579d`). Built by value,
        // as it is three words on the stack.
        #[cfg(not(feature = "session-fixed-storage"))]
        {
            let chain = if patch {
                alloc::vec![default_init_patch_ext_entry()]
            } else {
                ExtChainBuf::new()
            };
            // SAFETY: the caller's contract.
            unsafe { at.write(R::new_mutex(chain)) };
        }
        #[cfg(feature = "session-fixed-storage")]
        {
            // SAFETY: the caller's contract.
            unsafe { at.write(R::new_mutex(ExtChainBuf::default())) };
            if patch {
                // SAFETY: written just above.
                R::with_mutex_mut(unsafe { &*at }, |chain| {
                    crate::ext_chain::stage(
                        chain,
                        crate::ext_chain::StagedExt::Patch,
                        Some(default_init_patch_ext_entry()),
                    );
                });
            }
        }
    }

    /// The per-link half of the bundle as it holds it: behind the runtime's
    /// `R::Shared` pointer, so N links can share a core and each keep a link.
    /// (Under `session-slot` the half is the bundle's own field and is written
    /// there by `build_in`.)
    #[cfg(not(feature = "session-slot"))]
    fn hold_link(link: LinkState<R>) -> Result<R::Shared<LinkState<R>>, HeapRefused>
    where
        R: ShareValues,
    {
        R::share(link)
    }

    /// The kernel half of the bundle as it holds it; see `hold_link`.
    #[cfg(not(feature = "session-slot"))]
    fn hold_core(core: SessionCore<R, T>) -> Result<R::Shared<SessionCore<R, T>>, HeapRefused>
    where
        R: ShareValues,
    {
        R::share(core)
    }

    /// R2952 — a second binding onto an existing session: `core` shared, `link`
    /// its own. Built through [`WrapsActions::wrap_actions`] like the first,
    /// so the runtime installs its block-first hand-off on EVERY binding (the
    /// multilink join used to build this struct literally, which would have
    /// left a joined link sending block-first as blocking).
    ///
    /// [`HeapRefused`] when the heap has no room for the binding's handle, `core` and `link`
    /// let go of.
    ///
    /// Absent under `session-slot`, which holds exactly one kernel and one link.
    #[cfg(not(feature = "session-slot"))]
    pub fn joined(
        core: R::Shared<SessionCore<R, T>>,
        link: R::Shared<LinkState<R>>,
    ) -> Result<R::ActionsHandle<T>, HeapRefused>
    where
        R: WrapsActions,
    {
        R::wrap_actions(Self {
            core,
            link,
            #[cfg(all(feature = "alloc", not(feature = "tx-lend-only")))]
            block_first_handoff: R::new_mutex(None),
            #[cfg(all(feature = "alloc", not(feature = "tx-lend-only"), wz_data_send))]
            deferred_sends: crate::send_deferral::DeferredSends::new(),
        })
    }
}

/// When a received transport message is stamped as the link's last receipt: at a reading of the
/// session's clock taken at the stamp ([`ReadClock`]), or at the reading its receive took for the
/// turn ([`TurnTime`]). A static choice of the receive, so one that reads the clock at the stamp
/// carries no time through its decode: the receive of a loop that reads its clock once a turn hands
/// that reading down, and one whose messages other than a `Frame` are rare keeps the decode's
/// signature as it was.
pub trait Receipt: Copy {
    /// Stamp the link of `actions` as having received a message.
    fn stamp<R: SessionRuntime, T: TimeSource>(self, actions: &SessionLinkActions<R, T>);
}

/// Stamp a message at a reading of the session's clock taken at the stamp.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReadClock;

impl Receipt for ReadClock {
    #[inline]
    fn stamp<R: SessionRuntime, T: TimeSource>(self, actions: &SessionLinkActions<R, T>) {
        actions.stamp_rx_activity();
    }
}

/// Stamp a message at the reading of the session's clock, in milliseconds, its receive took for
/// the turn that read it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TurnTime(pub u64);

impl Receipt for TurnTime {
    #[inline]
    fn stamp<R: SessionRuntime, T: TimeSource>(self, actions: &SessionLinkActions<R, T>) {
        actions.stamp_rx_activity_at(self.0);
    }
}

impl<R: SessionRuntime, T: TimeSource> SessionLinkActions<R, T> {
    /// Whether `stage` is a send whose wait was spent with nothing held
    /// (`DispatchStage::Spent`); none is in a build without the heap, which has no probe stage.
    #[cfg(all(feature = "transport-stats", wz_data_send))]
    const fn spent_stage(stage: DispatchStage) -> bool {
        #[cfg(feature = "alloc")]
        {
            matches!(stage, DispatchStage::Spent)
        }
        #[cfg(not(feature = "alloc"))]
        {
            let _ = stage;
            false
        }
    }

    /// Let the frames this session's link is handed from now on take the slot it keeps for the
    /// frames its peer waits on, or stop letting them, and answer whether they were let before
    /// ([`BoxedLinkDriver::tx_reserve`]): what the
    /// session's owner sets around such a frame (a query's `Final`), under the hold it makes
    /// every send of the session under, and restores after it. A session with no link keeps
    /// nothing and answers `false`.
    pub fn set_link_reserve(&self, on: bool) -> bool {
        self.link.tx.hold().is_some_and(|link| link.tx_reserve(on))
    }

    /// Whether this session's link would lend a slot now as far as its pool goes
    /// ([`BoxedLinkDriver::tx_slot_claimable`](crate::link::BoxedLinkDriver::tx_slot_claimable)).
    #[cfg(all(feature = "codec-push", feature = "alloc"))]
    fn tx_slot_claimable(&self) -> bool {
        self.link
            .tx
            .hold()
            .is_none_or(|link| link.tx_slot_claimable())
    }

    /// R311y453 — the §5.16 link-derived SUBJECT of this binding's link: the
    /// protocol it speaks and the NICs it sits on, resolved by the driver at open
    /// and asked of the link in the session's place, lent to `read` under its hold.
    ///
    /// Lent rather than returned: a reconnect replaces the link in the place, so
    /// no borrow of it outlives the read, and the read costs no allocation. Heap
    /// profile only, as [`crate::link::LinkSubject`] is.
    #[cfg(feature = "alloc")]
    pub fn with_link_subject<X>(
        &self,
        read: impl FnOnce(Option<&crate::link::LinkSubject>) -> X,
    ) -> X {
        self.link.tx.with_subject(read)
    }

    /// The kind this binding's link's subject named where the link was placed, `None` for a link
    /// that named none. A word's load, on every profile.
    pub fn link_kind(&self) -> Option<crate::link::LinkKind> {
        self.link.tx.facts().kind()
    }

    /// Have this session's link call `waker` whenever room is made on its outbound queue, or stop
    /// calling the one it has when given `None` ([`BoxedLinkDriver::watch_room`]): the notice a
    /// sender that holds messages for a full link needs, in place of a timer. A session whose
    /// link has no queue never calls it.
    #[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
    pub fn watch_link_room(&self, waker: Option<alloc::sync::Arc<dyn Fn() + Send + Sync>>) {
        if let Some(link) = self.link.tx.hold() {
            link.watch_room(waker);
        }
    }

    /// Make ready this session's link to be retired under it, for the placement of the next (a
    /// reconnect's): the send gate is closed, so no data frame opens in a slot the link lends from
    /// here on, and a frame open in one moves off it, as it moves off a link that leaves an
    /// aggregate. Nothing the next link is handed names a slot of this one. The gate opens again
    /// where the session is established over the next link.
    pub fn vacate_link(&self) {
        self.link.tx.transport_available.close();
        #[cfg(all(feature = "transport-batching", feature = "transport-tx-lend"))]
        self.move_lent_batches_off(&self.link.tx);
    }

    /// The link a reconnect placed under this session, once placed in the session's place: its
    /// facts are written from it over those of the link before it (the MTUs, the framing, the
    /// key and the kind the session reads from here on; its ends and its subject are asked of the
    /// link in the place), and the link is asked what the session asked of the links before it
    /// ([`Self::link_writer_only`]). The first link's facts were written where the bundle was
    /// made.
    pub fn link_placed(&self) {
        self.link.tx.place_facts();
        self.link.tx.ask_placed();
        #[cfg(feature = "link-loss-count")]
        self.link.tx.begin_life();
    }

    /// Carry out what this link's machine asked of the link in the step just ended, its open and
    /// its close ([`crate::link_intent::LinkIntent`]), in the order a link lives them: what the
    /// holder that drives the machine does after each step ([`crate::drive::step_session`]). The step's
    /// action bodies only record them, so the step itself does none of the link's I/O.
    // Out of line: every step of every holder carries the intents after it, and each step's site
    // inlined this body whole. A call after the step returns adds nothing to the step's stack.
    #[inline(never)]
    pub fn carry_link_intents(&self) {
        for intent in self.link.intents.take().in_order() {
            // The batches the send places keep for the link are offered to it once more before it
            // closes, behind what it owes and ahead of its Close, as upstream's transmit task,
            // cancelled, drains its pipeline and writes every batch left
            // (`io/zenoh-transport/src/unicast/universal/link.rs` @
            // `// Drain the transmission pipeline and write remaining bytes on the wire`). The link
            // takes what
            // its stream takes without waiting, as it writes what it owes.
            #[cfg(wz_link_keeps)]
            if matches!(intent, crate::link_intent::LinkIntent::Close) {
                self.route().offer_kept();
            }
            // A link retired under the session is neither opened nor closed through it.
            let Some(link) = self.link.tx.hold() else {
                continue;
            };
            match intent {
                crate::link_intent::LinkIntent::Open => link.open_blocking(),
                crate::link_intent::LinkIntent::Close => link.close_blocking(),
            }
        }
    }

    /// Leave every data frame this session hands its link to the link's own writer
    /// ([`BoxedLinkDriver::tx_writer_only`]): what a router asks of the session of each face it
    /// routes to, so that the thread that routes does none of the face's writes. Asked again of
    /// every link placed after this one ([`Self::link_placed`]).
    pub fn link_writer_only(&self) {
        self.link.tx.ask_writer_only();
    }

    /// R2259 (open-debt item 593) — this session's per-physical-link `(src, dst)`
    /// enumeration, the one the admin space renders as a `sessions[]` row's links
    /// (`admin_links` of the admin space's `SessionAdminRow`).
    ///
    /// ONE entry per PHYSICAL link, which is the whole point (R311y473). The
    /// AGGREGATION SET is the source when it is populated (a multilink session
    /// registers its own first link into the set at join time, so the set is the
    /// complete picture, not the extra links). An empty set means a single-link
    /// session — including every session in a non-multilink build — and then this
    /// binding's own link is the one entry. The two cases are one method rather
    /// than a caller-side branch precisely so a caller cannot forget the second.
    ///
    /// The adminspace view was the first consumer of this walk and so owned it;
    /// the C `z_info_links` / link-events plane is the second, and it is
    /// compiled in builds that carry no adminspace at all. Duplicating the
    /// multilink branch into that plane would put the "one entry per PHYSICAL
    /// link" rule in two places, and the rule is exactly the fact R311y472
    /// measured wrong once already. So the walk moves here and the adminspace
    /// renderer becomes a projection of it — one derivation, two consumers.
    ///
    /// A link whose driver cannot name its endpoints
    /// ([`BoxedLinkDriver::link_ends`] `None` — a test double, a FIFO pair, an
    /// MCU stack with no address) still gets an entry, with blank ends. The COUNT
    /// is the load-bearing fact for an admin client asking "is this one session
    /// over two links?", so dropping such a link would corrupt the answer in order
    /// to tidy a string.
    ///
    /// Heap profile only: it returns a `Vec`. A session in a slot has one link, and the
    /// admin node reads its ends in place ([`Self::with_link_ends`]).
    #[cfg(feature = "alloc")]
    pub fn link_endpoints_all(&self) -> Vec<crate::link::LinkEndpoints> {
        let render = |tx: &crate::transport_tx::LinkTx<R>| {
            tx.with_ends(|ends| ends.and_then(|ends| ends.endpoints().ok()))
                .unwrap_or_default()
        };
        #[cfg(feature = "transport-multilink")]
        {
            let links = self
                .links
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !links.is_empty() {
                return links.iter().map(|l| render(&l.tx)).collect();
            }
        }
        alloc::vec![render(&self.link.tx)]
    }

    /// The ends of each link of the session, handed to `visit` as each link names them now, in
    /// the order `Self::link_endpoints_all` lists them and `None` for a link whose driver names
    /// none, until `visit` answers `false`. Nothing is written or copied, so a reader that writes
    /// the ends into a row of its own allocates nothing, and one that counts the links writes
    /// no text.
    pub fn visit_link_ends(
        &self,
        mut visit: impl FnMut(Option<crate::link::LinkEnds<'_>>) -> bool,
    ) {
        #[cfg(feature = "transport-multilink")]
        {
            let links = self
                .links
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !links.is_empty() {
                for link in links.iter() {
                    if !link.tx.with_ends(&mut visit) {
                        break;
                    }
                }
                return;
            }
        }
        let _ = self.link.tx.with_ends(&mut visit);
    }

    /// The frames the session handed its link `at` that the link did not write
    /// ([`crate::transport_tx::LinkTx::lost_frames`]), the links taken in the order
    /// [`Self::visit_link_ends`] walks them; `None` past the last.
    #[cfg(feature = "link-loss-count")]
    pub fn link_lost_frames_at(&self, at: usize) -> Option<u64> {
        #[cfg(feature = "transport-multilink")]
        {
            let links = self
                .links
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !links.is_empty() {
                return links.get(at).map(|link| link.tx.lost_frames());
            }
        }
        (at == 0).then(|| self.link.tx.lost_frames())
    }

    /// The messages the session accepted for its link `at` that did not reach the wire in that
    /// link's current life ([`crate::transport_tx::LinkTx::messages_lost_this_life`]), the links
    /// taken in the order [`Self::visit_link_ends`] walks them; `None` past the last.
    #[cfg(feature = "link-loss-count")]
    pub fn link_messages_lost_at(&self, at: usize) -> Option<u64> {
        #[cfg(feature = "transport-multilink")]
        {
            let links = self
                .links
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !links.is_empty() {
                return links.get(at).map(|link| link.tx.messages_lost_this_life());
            }
        }
        (at == 0).then(|| self.link.tx.messages_lost_this_life())
    }

    /// `resource-snapshot` — what this session's receive path has counted: the
    /// messages and the spacing of the ones that made an interval. Cumulative, so
    /// a reader takes a window by subtracting two readings.
    #[cfg(feature = "resource-snapshot")]
    pub fn message_reading(&self) -> crate::resource_snapshot::BuildMessageReading {
        self.rx_intervals.reading()
    }

    /// R311y9 — public snapshot of this session's transport byte/message
    /// counters (`transport-stats`). The standalone read path (the adminspace
    /// `@/<zid>/.../stats` consumer stays P4); surfaced on the AP
    /// `OpenedSession` as `.stats()`. Returns a plain-integer
    /// [`crate::stats::TransportStatsReport`].
    #[cfg(feature = "transport-stats")]
    pub fn stats_report(&self) -> crate::stats::TransportStatsReport {
        self.tx.stats.report()
    }

    /// R2825 — a copy of this session's stats-registry partition, what a host
    /// hands its registry through
    /// [`crate::stats_registry::StatsRegistry::set_transport_metrics`].
    #[cfg(feature = "transport-stats")]
    pub fn stats_metrics(&self) -> crate::stats_registry::TransportMetrics {
        self.tx.metrics(|metrics| metrics.clone())
    }

    /// R2843 — the stats registry of a node that IS this session: this node's
    /// identity, and this session as its one unicast transport, holding the
    /// counters recorded so far. What a one-session adminspace host serves its
    /// metrics leg from.
    ///
    /// The transport carries the labels upstream's transport manager gives it
    /// when it registers a unicast transport — the peer's zid and role from the
    /// handshake and the common name on its link's certificate
    /// (`io/zenoh-transport/src/unicast/manager.rs` @ `let stats = self.stats.unicast_transport_stats(`).
    /// Before the handshake has named the peer there is no transport to
    /// register: the registry holds this node alone, as upstream's does before
    /// its first transport opens.
    ///
    /// A SNAPSHOT, built per call. For this host that is the registry itself
    /// rather than an approximation of one: the transport opens before the
    /// adminspace can be declared and closes with it, so the registry never
    /// holds a disconnected transport for [`crate::stats_registry::StatsRegistry::collect_garbage`]
    /// to retire. A host with more than one transport keeps a registry of its
    /// own instead.
    #[cfg(feature = "transport-stats")]
    pub fn session_stats_registry(
        &self,
        build_version: &str,
    ) -> crate::stats_registry::StatsRegistry {
        use crate::zid_hex::zid_to_zenoh_hex;
        let mut registry = crate::stats_registry::StatsRegistry::new(
            &zid_to_zenoh_hex(&self.params.zid),
            self.params.whatami,
            build_version,
        );
        if let Some(transport) = self.open_stats_transport(&mut registry) {
            registry.set_transport_metrics(transport, self.stats_metrics());
        }
        registry
    }

    /// R2844 — register this session in `registry` as the unicast transport
    /// upstream's transport manager would register for it, and return its id:
    /// the peer's zid and role from the handshake and the common name on its
    /// link's certificate
    /// (`io/zenoh-transport/src/unicast/manager.rs` @ `let stats = self.stats.unicast_transport_stats(`).
    /// `None` before the handshake has named the peer — there is no transport
    /// to register yet.
    ///
    /// The ONE place a session's transport labels are derived, so the
    /// one-session registry ([`Self::session_stats_registry`]) and a mesh
    /// node's registry, which opens one of these per face, cannot label the
    /// same session two ways.
    #[cfg(feature = "alloc")]
    pub fn open_stats_transport(
        &self,
        registry: &mut crate::stats_registry::StatsRegistry,
    ) -> Option<crate::stats_registry::StatsTransportId> {
        let zid = self.peer_zid()?;
        let whatami = self
            .peer_whatami_wire()
            .and_then(crate::WhatAmI::from_wire)?;
        let hex = crate::zid_hex::zid_to_zenoh_hex(&zid);
        Some(self.with_link_subject(|subject| {
            let cn = subject.and_then(|subject| subject.cert_common_name.as_deref());
            registry.open_unicast_transport(&hex, whatami, cn)
        }))
    }

    /// R2825 — close every link of this session's partition: a transport's
    /// teardown drops its links, which is what folds their counts into the
    /// transport and takes them out of `zenoh_links_opened` upstream. A host
    /// calls it before its last [`Self::stats_metrics`] of a closing session.
    #[cfg(feature = "transport-stats")]
    pub fn close_stats_links(&self) {
        self.tx.metrics(|metrics| metrics.close_all_links());
    }

    /// R2825 — observe one data message's payload in this session's partition.
    ///
    /// Once per message whatever link carries it, and before a link is chosen:
    /// upstream observes the payload in the dispatcher, per face
    /// (`zenoh/src/net/routing/dispatcher/stats.rs` @ `pub(super) fn observe_payload(`).
    /// A control message has no payload class and a class with no kind (an
    /// undecoded body, [`crate::stats::NetworkStatsClass::undecoded`]) no
    /// label, so neither is observed. The per-key family counts it under the
    /// `stats/filters` keys its class matched ([`Self::stats_keys_of`]).
    #[cfg(all(
        feature = "transport-stats",
        any(all(feature = "alloc", feature = "codec-frame"), wz_data_send)
    ))]
    pub(crate) fn observe_payload(
        &self,
        direction: crate::stats_registry::StatsDirection,
        priority: Priority,
        class: &crate::stats::NetworkStatsClass,
    ) {
        let (Some(kind), Some(payload)) = (class.kind, class.payload) else {
            return;
        };
        let shm = class.medium == crate::stats::StatMedium::Shm;
        self.tx.metrics(|metrics| {
            metrics.observe_payload_class(direction, priority, kind, shm, &payload)
        });
    }

    /// `stats/filters`: count this session's payloads under `filters` from here on, as upstream
    /// counts every face's under the filters of its node
    /// (`zenoh/src/net/routing/dispatcher/tables.rs` @ `config.stats.filters().iter().map(|f| &*f.key),`).
    /// A host sets it before the session carries data. A build without `transport-stats` counts
    /// nothing, so it refuses a list that names a key rather than dropping it.
    #[cfg(feature = "alloc")]
    pub fn set_stats_key_filters(
        &self,
        filters: crate::stats_registry::StatsKeyFilters,
    ) -> Result<(), crate::stats_registry::StatsKeyFiltersError> {
        #[cfg(feature = "transport-stats")]
        {
            self.tx.metrics(|metrics| metrics.set_key_filters(filters));
            Ok(())
        }
        #[cfg(not(feature = "transport-stats"))]
        {
            if filters.is_empty() {
                Ok(())
            } else {
                Err(crate::stats_registry::StatsKeyFiltersError::NotInBuild)
            }
        }
    }

    /// `class` matched against this session's `stats/filters`: `keyexpr` is the key expression
    /// the message addresses, asked only for a payload class of a session that holds a filter,
    /// and never while the metrics are held, since resolving an alias takes the mapping table.
    // Its callers: the in-place walk's record count, a reply's lent send and a Push's sends.
    #[cfg(all(
        feature = "transport-stats",
        any(
            all(feature = "alloc", feature = "codec-frame"),
            all(feature = "codec-response", feature = "storage-profile"),
            all(
                feature = "codec-push",
                any(feature = "alloc", feature = "tx-lend-only")
            )
        )
    ))]
    pub(crate) fn stats_keys_of<K: AsRef<str>>(
        &self,
        class: crate::stats::NetworkStatsClass,
        keyexpr: impl FnOnce() -> Option<K>,
    ) -> crate::stats::NetworkStatsClass {
        if class.payload.is_none() || self.tx.metrics(|metrics| metrics.key_filters().is_empty()) {
            return class;
        }
        let Some(keyexpr) = keyexpr() else {
            return class;
        };
        let keys = self
            .tx
            .metrics(|metrics| metrics.key_filters().matching(keyexpr.as_ref()));
        class.with_keys(keys)
    }

    /// R2825 — count one network message on the link that carries it
    /// (`commons/zenoh-stats/src/link.rs` @ `pub fn inc_network_message(&self, direction: StatsDirection, msg: impl NetworkMessageExt) {`).
    #[cfg(all(
        feature = "transport-stats",
        any(all(feature = "alloc", feature = "codec-frame"), wz_data_send)
    ))]
    pub(crate) fn count_network_message(
        &self,
        direction: crate::stats_registry::StatsDirection,
        link: &crate::transport_tx::LinkTx<R>,
        priority: Priority,
        class: &crate::stats::NetworkStatsClass,
    ) {
        let Some(kind) = class.kind else {
            return;
        };
        let shm = class.medium == crate::stats::StatMedium::Shm;
        self.tx.record_on_link(link, |metrics, slot| {
            metrics.inc_network_message(direction, slot, priority, kind, shm)
        });
    }

    /// R2825 — a message no link could take: upstream counts it as a dropped
    /// payload with reason `no-link`, on the transport rather than a link
    /// (`commons/zenoh-stats/src/transport.rs` @ `pub fn tx_observe_no_link(&self, msg: NetworkMessageRef) {`).
    /// Its size is the payload size, and `0` for a control message, which is
    /// upstream's `payload_size().unwrap_or_default()`.
    #[cfg(all(feature = "transport-stats", wz_data_send))]
    fn drop_for_no_link(&self, priority: Priority, class: &crate::stats::NetworkStatsClass) {
        let Some(kind) = class.kind else {
            return;
        };
        let size = class.payload.map_or(0, |p| p.pl_bytes as u64);
        self.tx.metrics(|metrics| {
            metrics.observe_network_message_dropped_payload(
                crate::stats_registry::StatsDirection::Tx,
                priority,
                kind,
                None,
                crate::stats_registry::ReasonLabel::NoLink,
                size,
            )
        });
    }

    /// R2923 — a message its conduit's link had no room for: upstream counts
    /// it as a dropped payload with reason `congestion`, on the link the
    /// message was routed to
    /// (`commons/zenoh-stats/src/link.rs` @ `pub fn tx_observe_congestion(&self, msg: impl NetworkMessageExt) {`),
    /// for a droppable message and a blocking one alike.
    #[cfg(all(feature = "transport-stats", wz_data_send))]
    fn drop_for_congestion(
        &self,
        link: &crate::transport_tx::LinkTx<R>,
        priority: Priority,
        class: &crate::stats::NetworkStatsClass,
    ) {
        let Some(kind) = class.kind else {
            return;
        };
        let size = class.payload.map_or(0, |p| p.pl_bytes as u64);
        self.tx.record_on_link(link, |metrics, slot| {
            metrics.observe_network_message_dropped_payload(
                crate::stats_registry::StatsDirection::Tx,
                priority,
                kind,
                Some(slot),
                crate::stats_registry::ReasonLabel::Congestion,
                size,
            )
        });
    }

    /// ARCHITECTURE section 9.1 -- the batch slots a reopen discards. A reopen
    /// drops every staged frame (`TxConduits::reset`, the SN rings start over),
    /// and a frame in a lent slot is given back to its lender here, under its
    /// conduit's lock, so the reset never forgets a slot it cannot reach.
    #[cfg(all(
        feature = "session-reconnect",
        feature = "transport-batching",
        feature = "transport-tx-lend"
    ))]
    fn abort_lent_batches(&self) {
        for idx in 0..crate::transport_tx::TX_CONDUITS {
            let priority = crate::transport_tx::TxConduits::<R>::conduit_priority(idx);
            // A build that sends no network message opens no batch.
            #[cfg(wz_data_send)]
            self.tx.conduits.with_conduit(priority, |batch| {
                // A slot no link records went back with the link that lent it, and a link retired
                // under the session took its slots with it.
                let route = self.route();
                batch
                    .place
                    .discard(&crate::transport_tx::LinkWire::new(&route));
            });
            #[cfg(not(wz_data_send))]
            let _ = priority;
        }
    }

    /// ARCHITECTURE section 9.1 -- a link leaving an aggregated session, or retired for the next
    /// link of a reconnect, takes its batch slots with it, so a frame open in one moves to the heap
    /// stage first, as it would have been staged had the link never lent it, and the surviving or
    /// the next link carries it. Counted `moved_to_heap`.
    #[cfg(all(feature = "transport-batching", feature = "transport-tx-lend"))]
    fn move_lent_batches_off(&self, link: &crate::transport_tx::LinkTx<R>) {
        for idx in 0..crate::transport_tx::TX_CONDUITS {
            let priority = crate::transport_tx::TxConduits::<R>::conduit_priority(idx);
            // A build that sends no network message opens no batch.
            #[cfg(wz_data_send)]
            self.tx.conduits.with_conduit(priority, |batch| {
                let len = batch.place.batch_len();
                if !batch.place.lend_mut().move_off(link, len, &self.tx) {
                    batch.place.lose_batch();
                }
            });
            #[cfg(not(wz_data_send))]
            let _ = (priority, link);
        }
    }

    /// How many network messages wait in the open frame of the conduit
    /// `priority` rides, 0 when none is open there: pico's batch count, read
    /// per conduit. A gauge rather than a counter, falling to 0 whenever that
    /// conduit's frame leaves. Without `transport-qos` every priority reads the
    /// one conduit.
    #[cfg(feature = "transport-batching")]
    pub fn batch_staged_messages(&self, priority: Priority) -> usize {
        // A build that sends no network message opens no frame.
        #[cfg(wz_data_send)]
        {
            self.tx
                .conduits
                .with_conduit(priority, |batch| batch.place.open_messages())
        }
        #[cfg(not(wz_data_send))]
        {
            let _ = priority;
            0
        }
    }

    /// ARCHITECTURE section 9.1 -- where this session's batch frames were
    /// staged, summed over its conduits: in a lent slot, or on the heap and why.
    #[cfg(all(feature = "transport-batching", feature = "transport-tx-lend"))]
    pub fn batch_lend_counts(&self) -> BatchLendCounts {
        self.tx.conduits.batch_lend_counts()
    }

    /// ARCHITECTURE section 9.1 -- where this session's fragments were
    /// written, summed over its conduits: in a lent slot, or on the heap and
    /// why.
    #[cfg(all(feature = "transport-fragmentation", feature = "transport-tx-lend"))]
    pub fn fragment_lend_counts(&self) -> FragmentLendCounts {
        self.tx.conduits.fragment_lend_counts()
    }

    /// ARCHITECTURE section 9.1 -- where this session's frames sent whole,
    /// outside a batch window, were written, summed over its conduits: in a lent
    /// slot, or on the heap.
    #[cfg(feature = "transport-tx-lend")]
    pub fn frame_lend_counts(&self) -> FrameLendCounts {
        self.tx.conduits.frame_lend_counts()
    }

    /// One message the session answered as sent that no frame carried, counted lost on the link
    /// its conduit routes to ([`crate::transport_tx::LinkTx::messages_lost_this_life`]).
    #[cfg(all(feature = "link-loss-count", wz_data_send))]
    fn count_lost_message(&self, reliability: crate::reliability::Reliability, route: Priority) {
        self.route()
            .with_conduit_link(reliability, route, |link| link.count_lost_messages(1));
    }

    /// R2952 — a congestion drop, counted: upstream's `tx_n_dropped` is the
    /// congestion reason's dropped-payload observations
    /// (`commons/zenoh-stats/src/stats.rs` @ `(Tx, ReasonLabel::Congestion) => {`),
    /// on the link the message's `(reliability, route)` conduit is routed to
    /// ([`Self::drop_for_congestion`]). ONE counter for both of upstream's
    /// congestion refusals — a message its link had no room for, and a
    /// block-first message whose slot stayed taken — as upstream makes them
    /// one (`stats.tx_observe_congestion(msg)` on both paths).
    #[cfg(all(feature = "transport-stats", wz_data_send))]
    fn count_congestion_drop(
        &self,
        reliability: crate::reliability::Reliability,
        route: Priority,
        class: &crate::stats::NetworkStatsClass,
    ) {
        self.tx
            .stats
            .inc_tx_drop(crate::stats::StatDrop::Transport, 1, 0);
        // Labelled by the band of the conduit the message's frame was to ride.
        self.route().with_conduit_link(reliability, route, |link| {
            self.drop_for_congestion(link, route, class)
        });
    }

    /// R2952 (open-debt item 835) — upstream's block-first schedule, the half
    /// the core owns
    /// (`io/zenoh-transport/src/unicast/universal/tx.rs` @ `if msg.congestion_control() == CongestionControl::BlockFirst {`).
    ///
    /// Called by [`Self::dispatch_network_message_at`] for a `BlockFirst` message
    /// once the session has a link to send on. Answers `false` when the caller
    /// is to send the message NOW: this session has no hand-off (a runtime
    /// without a second thread, which sends block-first as blocking). Answers
    /// `true` when the message is taken care of: its slot stayed taken for
    /// `wait_before_drop`, so it is a congestion drop — upstream's
    /// `tx_observe_congestion` on that path, the same count a message that
    /// found no room gets — or its slot was granted and the job was handed to
    /// the runtime, which pushes it off the caller's thread and then gives the
    /// slot back ([`Self::run_block_first_job`]).
    ///
    /// # Errors
    ///
    /// The refusal of `encode_body`, a body that refuses its message: the slot taken for it
    /// is given back and nothing is handed to the runtime.
    ///
    /// The slot is the one of the link the message's conduit is routed to,
    /// keyed by the message's OWN priority (upstream's `msg.priority()`), and
    /// it waits `wait_before_drop` (`.wait_timeout(self.manager.config.wait_before_drop)`).
    /// The core decides which link and how long; the link driver does the
    /// waiting, because the sans-IO core has no primitive that blocks.
    #[cfg(all(feature = "alloc", not(feature = "tx-lend-only"), wz_data_send))]
    fn schedule_block_first(
        &self,
        priority: Priority,
        route: Conduit,
        qos: crate::sample::QosLevel,
        worst_case_payload: usize,
        count: crate::transport_tx::TxCount,
        encode_body: &dyn crate::tx_buf::WireWrite,
    ) -> Result<bool, sce_forge_runtime::codec::CodecError> {
        let Conduit {
            priority: route,
            reliable,
            ..
        } = route;
        // Asked BEFORE the slot is taken, so a session with no hand-off never
        // holds a slot nothing would give back.
        let installed = R::with_mutex_mut(&self.block_first_handoff, |slot| slot.is_some());
        if !installed {
            return Ok(false);
        }
        let wire_reliability = crate::reliability::Reliability::from_reliable_bool(reliable);
        let wait_us = self.params.tx_queue.wait_before_drop_us;
        let granted = self
            .route()
            .with_conduit_link(wire_reliability, route, |link| {
                // A retired link grants no slot.
                link.hold().is_some_and(|driver| {
                    driver.block_first_acquire_for(wire_reliability, qos.priority(), wait_us)
                })
            });
        if !granted {
            #[cfg(feature = "transport-stats")]
            self.count_congestion_drop(wire_reliability, route, count.class());
            #[cfg(feature = "link-loss-count")]
            self.count_lost_message(wire_reliability, route);
            return Ok(true);
        }
        let mut body = Vec::with_capacity(worst_case_payload);
        let encoded = {
            let mut sink = crate::tx_buf::TxSink::new(&mut body);
            encode_body.write_body(&mut sink)
        };
        if let Err(refused) = encoded {
            // The body refused its message: the slot taken for it goes back, and the caller
            // answers the refusal as a send it made itself would.
            self.route()
                .with_conduit_link(wire_reliability, route, |link| {
                    if let Some(driver) = link.hold() {
                        driver.block_first_release_for(wire_reliability, qos.priority());
                    }
                });
            return Err(refused);
        }
        let job = BlockFirstJob {
            priority,
            route,
            reliable,
            qos,
            count,
            body,
        };
        // The hand-off only asks the runtime to spawn, so calling it under the
        // lock is brief.
        R::with_mutex_mut(&self.block_first_handoff, |slot| {
            if let Some(handoff) = slot.as_ref() {
                handoff(job);
            }
        });
        Ok(true)
    }

    /// R2952 — the background half of a block-first message: push its bytes
    /// the way any other message is pushed (it may wait `wait_before_close` for
    /// room, as a blocking one does, and close the session if none comes),
    /// then give its slot back — upstream's `spawn_blocking` body
    /// (`io/zenoh-transport/src/unicast/universal/tx.rs` @ `let _ = block_first_notifier.notify();`).
    /// Called by the runtime's hand-off, off the thread that sent it.
    #[cfg(all(feature = "alloc", not(feature = "tx-lend-only"), wz_data_send))]
    pub fn run_block_first_job(&self, job: BlockFirstJob) {
        let BlockFirstJob {
            priority,
            route,
            reliable,
            qos,
            count,
            body,
        } = job;
        // A failure has no caller to reach, as upstream's background push has
        // none: a congestion close or a lost link surfaces through the
        // session's own machinery.
        let _ = self.dispatch_network_message_at(
            DispatchStage::Scheduled,
            crate::transport_tx::OutboundMessage {
                outbound: crate::transport_tx::Outbound {
                    conduit: Conduit::new(priority, reliable),
                    qos,
                    size: body.len(),
                },
                count,
                body: as_encoder(&|sink: &mut crate::tx_buf::TxSink<'_>| {
                    sce_forge_runtime::codec::SceSink::write_bytes(sink, &body)
                }),
            },
        );
        let class = crate::reliability::Reliability::from_reliable_bool(reliable);
        self.route().with_conduit_link(class, route, |link| {
            if let Some(driver) = link.hold() {
                driver.block_first_release_for(class, qos.priority());
            }
        });
    }

    /// R2954 — the same entry point in a build with NO dispatch arm, so a
    /// runtime installs its hand-off on every build without mirroring this
    /// crate's feature union. Such a build sends no network message, so no job
    /// is ever scheduled and there is nothing to run.
    #[cfg(all(feature = "alloc", not(feature = "tx-lend-only"), not(wz_data_send)))]
    pub fn run_block_first_job(&self, job: BlockFirstJob) {
        drop(job);
    }

    /// R2952 — give this session the runtime's block-first hand-off: a
    /// function that runs [`Self::run_block_first_job`] off the calling
    /// thread. Installed by a runtime that has one (tokio, from its
    /// `wrap_actions`); a session without one sends block-first as blocking.
    #[cfg(all(feature = "alloc", not(feature = "tx-lend-only")))]
    pub fn install_block_first_handoff(&self, handoff: BlockFirstHandoff) {
        R::with_mutex_mut(&self.block_first_handoff, |slot| *slot = Some(handoff));
    }

    /// Give this session its owner's [`SendDeferral`]: from now on, a send the calling thread
    /// makes while the deferral says it defers is queued and not written, and is written by the
    /// thread's [`Self::flush_deferred_sends`]; a send of a thread that does not defer leaves
    /// after whatever is queued ([`crate::send_deferral`]). Installed by an owner that
    /// sends to this session under a lock of its own, before it sends anything under that lock.
    #[cfg(all(feature = "alloc", not(feature = "tx-lend-only")))]
    pub fn install_send_deferral(&self, deferral: alloc::boxed::Box<dyn SendDeferral>) {
        #[cfg(wz_data_send)]
        self.deferred_sends.install(deferral);
        #[cfg(not(wz_data_send))]
        drop(deferral);
    }

    /// Write what the calling thread's deferral queued on this session, in the order it was
    /// queued, waiting for room as each send would have: the flush an owner owes once the thread
    /// holds none of the locks its deferral stands for ([`SendDeferral::deferred`]). Whatever
    /// another thread queued meanwhile goes out with it, in its turn. Nothing to do when nothing
    /// is queued.
    ///
    /// A thread that still defers may not flush: its flush would wait for room under the lock
    /// the deferral exists to keep free of that wait, which a debug build refuses.
    #[cfg(all(feature = "alloc", not(feature = "tx-lend-only")))]
    pub fn flush_deferred_sends(&self) {
        #[cfg(wz_data_send)]
        self.deferred_sends
            .flush(|deferred| self.send_deferred(deferred));
    }

    /// [`Self::dispatch_network_message_in`] for a send of the caller's own on a session whose
    /// owner installed a [`SendDeferral`].
    ///
    /// A thread that defers has the message encoded, as a block-first job is, and queued; it is
    /// answered as a send handed to the link, and the link is asked nothing, so the thread
    /// waits for no room. A thread that does not defer sends at once when nothing is queued,
    /// and otherwise sends what is queued first and then its own message, as the one sender of
    /// the session's ordered sends: a message decided after one still queued leaves after it.
    #[cfg(all(feature = "alloc", not(feature = "tx-lend-only"), wz_data_send))]
    #[inline(never)]
    fn dispatch_deferrable(
        &self,
        conduit: Conduit,
        qos: crate::sample::QosLevel,
        worst_case_payload: SizeHint,
        count: crate::transport_tx::TxCount,
        encode_body: &dyn crate::tx_buf::WireWrite,
    ) -> Result<Dispatched, SendWireError> {
        let sends = &self.deferred_sends;
        if sends.defers_here() {
            let mut body = Vec::with_capacity(worst_case_payload);
            {
                let mut sink = crate::tx_buf::TxSink::new(&mut body);
                encode_body.write_body(&mut sink)?;
            }
            sends.defer(send_deferral::DeferredSend {
                conduit,
                qos,
                count,
                body,
            });
            return Ok(Dispatched::Sent);
        }
        sends.after_queued(
            |deferred| self.send_deferred(deferred),
            || {
                self.dispatch_network_message_in(
                    DispatchPass {
                        stage: DispatchStage::Fresh,
                        deferrable: false,
                    },
                    conduit,
                    qos,
                    worst_case_payload,
                    count,
                    encode_body,
                )
            },
        )
    }

    /// Send one queued send as the send its thread deferred would have been sent: it waits for
    /// room as that send would have.
    ///
    /// Its outcome reaches no caller, and none needs it. What a failed send costs the session is
    /// decided inside the dispatch, by the session, on whichever thread runs it: a blocking send
    /// that found no room in its deadline settles that here as at the call
    /// ([`Self::settle_blocking_expiry`]: the close it orders of the drive loop, which takes the
    /// face down, or under `tx-expiry-keeps-session` the run of such drops that ends in one),
    /// and a session whose link is gone or whose close is ordered refuses it
    /// ([`SendWireError::TransportUnavailable`]), as it refuses every send until a link is up
    /// again. What is left is the message's own (past the reassembly cap, past the fragment
    /// budget), and the caller it would have reached, a thread that sends under its owner's
    /// lock, belongs to an owner whose sends there are best effort per sender: a node's registry
    /// discards a face's refused declaration and keeps the entity for every later face
    /// (`wz-capi-core`'s `SharedSession::declare_subscriber`). The one error known without
    /// waiting, the body's own refusal, is still answered to the caller, which encodes the body
    /// before it is queued.
    #[cfg(all(feature = "alloc", not(feature = "tx-lend-only"), wz_data_send))]
    fn send_deferred(&self, deferred: send_deferral::DeferredSend) {
        let send_deferral::DeferredSend {
            conduit,
            qos,
            count,
            body,
        } = deferred;
        let _ = self.dispatch_network_message_in(
            DispatchPass {
                stage: DispatchStage::Fresh,
                deferrable: false,
            },
            conduit,
            qos,
            body.len(),
            count,
            as_encoder(&|sink: &mut crate::tx_buf::TxSink<'_>| {
                sce_forge_runtime::codec::SceSink::write_bytes(sink, &body)
            }),
        );
    }

    /// The transport's transmit state with the links this binding's frames leave by: its own link
    /// and, when the session aggregates links, the core's set, from which each conduit is routed.
    /// Gated as the emit is (`TransportTx::emit_on_link`): every build that sends anything
    /// routes a send through this value.
    #[cfg(any(
        all(
            any(feature = "codec-init-body", feature = "codec-open-body"),
            any(feature = "session-unicast-open", feature = "session-unicast-accept")
        ),
        feature = "codec-close",
        wz_data_send,
        feature = "transport-batching",
        feature = "transport-keepalive"
    ))]
    #[inline]
    fn route(&self) -> crate::transport_tx::TxRoute<'_, R> {
        crate::transport_tx::TxRoute {
            tx: &self.tx,
            own: &self.link.tx,
            #[cfg(feature = "transport-multilink")]
            links: &self.links,
        }
    }

    /// Fixed-memory step S4 — the lend-only form of the handshake and close
    /// send: encode ONE transport message into a slot this binding's link lends,
    /// and send that slot, or refuse and count it. The heap form of the same
    /// send (`encode_*_with_role` into a vector, then `send_wire`) is what
    /// `tx-lend-only` replaces, and it has no counterpart here: with no slot there
    /// is no frame, which is the point.
    ///
    /// `body` names the message, which [`Self::write_control`] writes into the lent
    /// buffer. A slot too short to hold it is a refusal like a missing one: the
    /// lease's drop gives the slot back and the message is not sent, because a
    /// handshake message cut short is not a message. Both are
    /// [`LinkDropCause::NoTxSlot`](crate::link::LinkDropCause::NoTxSlot),
    /// counted ([`Self::tx_refusals`]). Every control message is reliable.
    ///
    /// The link is this binding's own, as `TxRoute::send_unframed`'s is and
    /// `send_wire`'s is for a session that does not aggregate links, which the
    /// lend-only profile is (`transport-multilink` is not covered by it). The
    /// lend is `TxRoute::send_lent_on`'s, asked for `want` bytes.
    #[cfg(all(
        feature = "tx-lend-only",
        any(feature = "codec-init-body", feature = "codec-open-body"),
        any(feature = "session-unicast-open", feature = "session-unicast-accept")
    ))]
    // Out of line: every lend-only control send reaches it, and each send that inlined it carried
    // the writer and the refusal again.
    #[inline(never)]
    fn send_control_lent(
        &self,
        priority: Priority,
        want: usize,
        body: ControlBody,
    ) -> Result<(), crate::link::LinkDropCause> {
        let write = crate::transport_tx::lent_write(|buf| self.write_control(buf, body));
        match self.route().send_lent_on(
            &self.link.tx,
            crate::reliability::Reliability::Reliable,
            priority,
            want,
            &write,
        ) {
            crate::transport_tx::Lend::Sent => Ok(()),
            crate::transport_tx::Lend::NoSlot | crate::transport_tx::Lend::Refused(_) => {
                Err(self.tx.refuse(crate::link::LinkDropCause::NoTxSlot))
            }
        }
    }

    /// The message `body` names, written into `buf` ([`Self::send_control_lent`]'s slot). An
    /// Init or an Open is written from the parameters and the chain staged for its role where
    /// they lie, under one session mutex at a time: the per-profile mutexes are not reentrant.
    /// The acceptor's InitAck and the initiator's OpenSyn are held, as written, for a replay.
    #[cfg(all(
        feature = "tx-lend-only",
        any(feature = "codec-init-body", feature = "codec-open-body"),
        any(feature = "session-unicast-open", feature = "session-unicast-accept")
    ))]
    fn write_control(
        &self,
        buf: &mut crate::tx_buf::EncodeBuf<'_>,
        body: ControlBody,
    ) -> Result<(), sce_forge_runtime::codec::CodecError> {
        match body {
            #[cfg(all(
                feature = "tx-lend-only",
                feature = "codec-init-body",
                any(feature = "session-unicast-open", feature = "session-unicast-accept")
            ))]
            ControlBody::Init {
                caps,
                is_ack,
                cookie_override,
                role,
            } => {
                #[cfg(wz_held_answer)]
                let start = buf.len();
                #[cfg(wz_ext_chains)]
                R::with_mutex_mut(self.ext_chain_slot(role), |chain| {
                    crate::handshake_encode::encode_init_into(
                        buf,
                        &self.params,
                        caps,
                        is_ack,
                        crate::ext_chain::ChainRef::from(&*chain),
                        cookie_override,
                    )
                })?;
                #[cfg(not(wz_ext_chains))]
                crate::handshake_encode::encode_init_patch_into(
                    buf,
                    &self.params,
                    caps,
                    is_ack,
                    cookie_override,
                )?;
                #[cfg(wz_held_answer)]
                self.hold_if_answer(role, buf, start);
                // An initiator that writes no OpenSyn holds no answer, and one of a build that
                // stages no chain reads the role for nothing else.
                #[cfg(not(any(wz_ext_chains, wz_held_answer)))]
                let _ = role;
            }
            #[cfg(all(
                feature = "tx-lend-only",
                feature = "codec-open-body",
                any(feature = "session-unicast-open", feature = "session-unicast-accept")
            ))]
            ControlBody::Open {
                initial_sn,
                is_ack,
                echo_inbound_cookie,
                #[cfg(wz_ext_chains)]
                has_ext,
                #[cfg(all(not(wz_ext_chains), feature = "handshake-regions"))]
                bound,
                role,
            } => {
                use crate::handshake_encode::encode_open_head_into;
                #[cfg(wz_held_answer)]
                let start = buf.len();
                #[cfg(all(not(wz_ext_chains), feature = "handshake-regions"))]
                let has_ext = bound.is_some();
                #[cfg(all(not(wz_ext_chains), not(feature = "handshake-regions")))]
                let has_ext = false;
                // The head under the cookie's mutex when it echoes one, then the staged chain
                // under the chain's: the two scopes stay disjoint.
                // Read before the cookie's hold: the lease is read under the same lock.
                let lease_ms = self.own_lease_ms();
                if echo_inbound_cookie {
                    self.fact_inbound_cookie(|cookie| {
                        encode_open_head_into(
                            buf,
                            &self.params,
                            lease_ms,
                            initial_sn,
                            is_ack,
                            cookie.as_deref(),
                            has_ext,
                        )
                    })?;
                } else {
                    encode_open_head_into(
                        buf,
                        &self.params,
                        lease_ms,
                        initial_sn,
                        is_ack,
                        None,
                        has_ext,
                    )?;
                }
                #[cfg(wz_ext_chains)]
                R::with_mutex_mut(self.ext_chain_slot(role), |chain| {
                    crate::handshake_encode::encode_held_chain_into(
                        buf,
                        crate::ext_chain::ChainRef::from(&*chain),
                    )
                })?;
                #[cfg(all(not(wz_ext_chains), feature = "handshake-regions"))]
                crate::handshake_encode::encode_open_bound_into(buf, bound)?;
                #[cfg(wz_held_answer)]
                self.hold_if_answer(role, buf, start);
            }
            #[cfg(all(
                feature = "tx-lend-only",
                wz_held_answer,
                any(
                    wz_frame_admission,
                    all(
                        test,
                        feature = "alloc",
                        not(feature = "session-slot"),
                        feature = "codec-init-body",
                        feature = "codec-open-body",
                        feature = "session-unicast-open"
                    )
                )
            ))]
            ControlBody::HeldAnswer => {
                // An empty hold is refused as a slot too short: there is nothing to send again.
                let Some(slot) = self.held_answer.first() else {
                    return Err(sce_forge_runtime::codec::CodecError::BufferOverflow);
                };
                R::with_mutex_mut(slot, |held| {
                    if held.is_empty() {
                        return Err(sce_forge_runtime::codec::CodecError::BufferOverflow);
                    }
                    buf.append(&held[..])
                })?;
            }
        }
        Ok(())
    }

    /// Hold what `write_control` wrote for `role` from `start` on, when it is the establishment
    /// answer a replay sends again (`holds_answer`): the acceptor's InitAck, the initiator's OpenSyn.
    /// Asked by the arm that wrote it, so a build whose every arm writes an answer has no flag that
    /// the others leave unset.
    #[cfg(all(feature = "tx-lend-only", wz_held_answer))]
    fn hold_if_answer(&self, role: ExtChainRole, buf: &crate::tx_buf::EncodeBuf<'_>, start: usize) {
        if holds_answer(role) {
            self.hold_handshake_answer(buf.as_slice().get(start..).unwrap_or_default());
        }
    }

    /// Fixed-memory step S4 — the sends this lend-only session refused for want
    /// of a slot, by cause: see [`TxRefusalCounts`].
    #[cfg(feature = "tx-lend-only")]
    pub fn tx_refusals(&self) -> TxRefusalCounts {
        self.tx.refusals()
    }

    /// Fixed-memory step S4 — the lend-only InitSyn / InitAck: the Init message
    /// written into a lent slot from the parameters where they lie (no clone of
    /// the bundle), the extension chain staged for `role`, and `cookie_override`
    /// as [`encode_init`](crate::handshake_encode::encode_init) takes it. The
    /// sizes are [`Self::init_caps`]'.
    #[cfg(all(
        feature = "tx-lend-only",
        feature = "codec-init-body",
        any(feature = "session-unicast-open", feature = "session-unicast-accept")
    ))]
    fn send_init_lent(
        &self,
        is_ack: bool,
        cookie_override: Option<&[u8]>,
        role: ExtChainRole,
    ) -> Result<(), crate::link::LinkDropCause> {
        // Written once, into a slot lent for the most a handshake message can be: a slot
        // shorter than this message refuses the write, and the send with it.
        self.send_control_lent(
            HANDSHAKE_LANE,
            crate::handshake_encode::HANDSHAKE_LEND_WANT,
            ControlBody::Init {
                caps: self.init_caps(is_ack),
                is_ack,
                cookie_override,
                role,
            },
        )
    }

    /// Fixed-memory step S4 — the lend-only OpenSyn / OpenAck, as
    /// [`Self::send_init_lent`] is for Init. The ring origin is DERIVED here, as
    /// [`Self::encode_open_with_role`] derives it (and re-seeds the TX conduits
    /// with it), but handed to the encoder as a number and not put into a clone
    /// of the parameter bundle.
    #[cfg(all(
        feature = "tx-lend-only",
        feature = "codec-open-body",
        any(feature = "session-unicast-open", feature = "session-unicast-accept")
    ))]
    fn send_open_lent(
        &self,
        is_ack: bool,
        echo_inbound_cookie: bool,
        role: ExtChainRole,
    ) -> Result<(), crate::link::LinkDropCause> {
        // The bound this node announces for the peer (Item 751, decided when the peer's Init or
        // OpenSyn was admitted) and the Open's origin are read in one hold of the facts. A build
        // that stages no handshake extension and announces no bound (`handshake-regions`) writes
        // its Open with no chain, so it reads the origin alone.
        #[cfg(any(wz_ext_chains, feature = "handshake-regions"))]
        let (bound, derived) = self.with_facts(|f| {
            (
                f.handshake.local_remote_bound,
                self.derive_open_initial_sn(f),
            )
        });
        #[cfg(not(any(wz_ext_chains, feature = "handshake-regions")))]
        let derived = self.with_facts(|f| self.derive_open_initial_sn(f));
        let initial_sn = self
            .reseed_tx_sn(derived)
            .map(crate::sn::to_wire)
            .unwrap_or(self.params.initial_sn);
        #[cfg(wz_ext_chains)]
        let bound_entry = bound.map(crate::extbound::encode_remote_bound_ext);
        // The Open is written in two steps, each under ONE session mutex: the
        // header and the body under the cookie's, when it echoes one, then the
        // staged chain under the chain's, where it lies. Session mutex scopes stay
        // disjoint by discipline, and the non-reentrant per-profile mutexes are
        // why. Taken out of its slot instead, so that one encoder could be handed
        // both, the chain was a copy of the whole bounded chain in this frame on
        // the fixed profile, under the socket send of the handshake's answer.
        // The header's Z flag is read off the chain before either: the send is the
        // chain's only consumer, and the drive loop is one task on this profile.
        // The bound is put on the chain, or a stale one taken off it, in the hold that reads the
        // chain's emptiness: the pin's Open carries the entry exactly when its callback answered
        // `Some`. A build that stages no handshake extension holds no chain: the bound is handed
        // to the write, which writes it as the chain's one entry.
        #[cfg(wz_ext_chains)]
        let has_ext = R::with_mutex_mut(self.ext_chain_slot(role), |chain| {
            crate::ext_chain::stage(chain, crate::ext_chain::StagedExt::RemoteBound, bound_entry);
            !crate::ext_chain::ChainRef::from(&*chain).is_empty()
        });
        // Written once, into a slot lent for the most a handshake message can be, as
        // the Init is (`send_init_lent`).
        self.send_control_lent(
            HANDSHAKE_LANE,
            crate::handshake_encode::HANDSHAKE_LEND_WANT,
            ControlBody::Open {
                initial_sn,
                is_ack,
                echo_inbound_cookie,
                #[cfg(wz_ext_chains)]
                has_ext,
                #[cfg(all(not(wz_ext_chains), feature = "handshake-regions"))]
                bound,
                role,
            },
        )
    }

    /// The one write of a Close of `reason` on this link, counted as the close it is: the
    /// application's ([`Self::send_close_with_reason`]) and the session machine's
    /// (`send_close_frame_with_reason`) alike, as zenoh-pico has one (`_z_unicast_send_close`).
    ///
    /// R311y839 — the S flag is derived, not literal: the close tears down ONE link, so it
    /// announces a whole-session close only when no other link survives it
    /// ([`Self::close_scope_is_session`]). R311y205 (transport-multilink) — it rides the link
    /// being torn down, not the reliability-routed one. R2919 — and it queues BEHIND the data
    /// already handed to the writer, as the link's last write
    /// ([`BoxedLinkDriver::tx_last`](crate::link::BoxedLinkDriver::tx_last)).
    #[cfg(feature = "codec-close")]
    fn write_close_on_this_link(&self, reason: u8) {
        self.note_action(|t| {
            t.send_close_frame_with_reason = t.send_close_frame_with_reason.saturating_add(1)
        });
        // Handed to the link as its last write: behind what the link holds and what the send places
        // keep for it, as upstream's Close waits behind every batch staged before it. The batches
        // still open leave first, those of conduits no sender holds: the session machine's close
        // is not drained before by its caller, and a sender holding a conduit may wait for room.
        #[cfg(feature = "transport-batching")]
        self.route().drain_conduits(&|_| true, false);
        self.hand_close(reason, crate::transport_tx::Unframed::Close);
    }

    /// Hand this link the Close of `reason` as `message` says, its S flag derived
    /// ([`Self::close_scope_is_session`]). A lend-only build encodes its two bytes on the stack,
    /// and the link copies them in behind what it holds: the session lends nothing for them.
    #[cfg(feature = "codec-close")]
    // Out of line: the session machine's close and a link taken down at once both reach it, and
    // each inlined the encode and the hand-over whole.
    #[inline(never)]
    fn hand_close(&self, reason: u8, message: crate::transport_tx::Unframed) {
        #[cfg(not(feature = "tx-lend-only"))]
        {
            let bytes = encode_close(reason, self.close_scope_is_session());
            self.route().send_unframed(&bytes, message);
        }
        #[cfg(feature = "tx-lend-only")]
        {
            let mut wire = [0u8; 1 + wz_codecs::close::Close::MAX_ENCODED_BYTES];
            let mut buf = crate::tx_buf::SliceTxBuf::new(&mut wire);
            if crate::handshake_encode::encode_close_into(
                &mut buf,
                reason,
                self.close_scope_is_session(),
            )
            .is_ok()
            {
                self.route()
                    .send_unframed(crate::tx_buf::TxBuf::as_slice(&buf), message);
            }
        }
    }

    /// R121d — derive the SessionInitParams the Accepting side
    /// will emit on the outbound InitAck. Caps `seq_num_res`,
    /// `req_id_res`, and `batch_size` to `min(self.params.x,
    /// peer.x)` when an InitSyn has been parsed (slot populated
    /// by `handle_inbound`); falls back to `self.params`
    /// unmodified when no peer caps are known yet. The result is
    /// a fresh `SessionInitParams` so the caller can pass it to
    /// the codec without consuming the canonical params slot.
    ///
    /// This is the textbook enforcement of the wire-spec
    /// invariant `InitAck.size <= InitSyn.size` documented in
    /// zenoh-pico/src/transport/unicast/transport.c:120-140
    /// ("Any of the size parameters in the InitAck must be less
    /// or equal than the one in the InitSyn"). Skipping it makes
    /// an external initiator reject the InitAck with
    /// `_Z_ERR_TRANSPORT_OPEN_SN_RESOLUTION` and abort the
    /// session, which is the R121d immediate symptom this
    /// negotiation closes.
    pub fn init_ack_params(&self) -> SessionInitParams {
        // The slot is read HERE and the rule is applied by a function of the value:
        // `negotiated_axis_witness_gate` derives a body axis's result accessors from
        // the `pub fn`s that read the peer-caps slot themselves, so a private helper
        // that did the read would leave the three body axes without an accessor.
        let peer = self.fact_inbound_peer_init_caps(|slot| *slot);
        let (seq_num_res, req_id_res, batch_size) = self.init_ack_sizes(peer);
        let mut params = self.params.clone();
        params.seq_num_res = crate::policy::SnResolution::from_wire_code(seq_num_res);
        params.req_id_res = req_id_res;
        params.batch_size = batch_size;
        params
    }

    /// The three sizes an InitAck advertises, capped to the peer's InitSyn when
    /// one has been parsed ([`Self::init_ack_params`] puts them in a clone of the
    /// parameter bundle; [`Self::init_caps`] names them without one). One
    /// rule, so the two cannot disagree: `(seq_num_res, req_id_res,
    /// batch_size)`. `peer` is the slot's value, read by the caller.
    fn init_ack_sizes(&self, peer: Option<PeerInitCaps>) -> (u8, u8, u16) {
        let params = &self.params;
        match peer {
            Some(p) => (
                params.seq_num_res.wire_code().min(p.seq_num_res),
                params.req_id_res.min(p.req_id_res),
                // R311kl — the min(local, peer) reduction on batch_size is
                // core transport (pico runs it outside every
                // Z_FEATURE_BATCHING gate, unicast/transport.c:135-140).
                // The former R311cb transport-batching gate skipped the
                // reduction with the feature off, so the InitAck ENLARGED
                // a smaller InitSyn advertisement and foreign pico
                // initiators rejected the session (R311fg).
                // R311kj — min over the EFFECTIVE own advertisement (0 =
                // unset would otherwise pin the InitAck to a literal 0 on
                // the wire); the peer side is already 0-normalized by the
                // from_init_body projection. The own side is what this node
                // advertises, link-capped, as zenoh's acceptor mins the
                // InitSyn against its own link-capped size
                // (`io/zenoh-transport/src/unicast/establishment/accept.rs` @
                // `.min(init_syn.batch_size)`).
                self.own_batch_advertisement().min(p.batch_size),
            ),
            None => (
                params.seq_num_res.wire_code(),
                params.req_id_res,
                self.own_batch_advertisement(),
            ),
        }
    }

    /// The sizes an Init message advertises, as the Init encoder takes them and
    /// with no copy of the parameter bundle: an InitAck's are
    /// [`Self::init_ack_params`]' (capped to the peer's InitSyn), an InitSyn's
    /// are this node's own, its batch size capped by what the link receives
    /// ([`Self::own_batch_advertisement`]). Both senders read this one rule, so
    /// the lend-only and the vector sender cannot advertise different sizes.
    #[cfg(all(
        feature = "codec-init-body",
        any(
            feature = "alloc",
            all(
                feature = "tx-lend-only",
                any(feature = "session-unicast-open", feature = "session-unicast-accept")
            )
        )
    ))]
    fn init_caps(&self, is_ack: bool) -> crate::handshake_encode::InitCaps {
        let (seq_num_res, req_id_res, batch_size) = if is_ack {
            let peer = self.fact_inbound_peer_init_caps(|slot| *slot);
            self.init_ack_sizes(peer)
        } else {
            (
                self.params.seq_num_res.wire_code(),
                self.params.req_id_res,
                self.own_batch_advertisement(),
            )
        };
        crate::handshake_encode::InitCaps {
            seq_num_res,
            req_id_res,
            batch_size,
        }
    }

    /// The width of sequence numbers this session offers in its Init, as its parameters state it:
    /// what a host that builds the session in place holds to the build's domain
    /// ([`crate::sn::sn_resolution_admitted`]) before the session may run.
    pub fn offered_sn_resolution(&self) -> crate::policy::SnResolution {
        self.params.seq_num_res
    }

    /// R311kb — the session's negotiated SN ring mask
    /// ([`crate::sn::mask_from_res`] over `min(own, peer)` `seq_num_res`),
    /// the zenoh-pico `_z_transport_common_t._sn_res` equivalent. `min` is
    /// role-symmetric: the acceptor caps against the InitSyn caps
    /// ([`Self::init_ack_params`] emits the same min), and the initiator's
    /// InitAck caps are already `<=` its own advertisement, so `min`
    /// reproduces the adopted value. Before any peer caps arrive the own
    /// advertisement applies — handshake frames carry no SN, so every data
    /// mint and reassembly compare runs after the slot is populated; the
    /// fallback only keeps the accessor total.
    ///
    /// R2782 — on the accepting side the slot is EMPTY again between InitAck
    /// and OpenSyn (the caps ride the cookie's head), so the fallback is what
    /// this returns in that window. Nothing that needs the negotiated ring
    /// runs there: the acceptor's RX SN seed waits for the restore.
    pub fn negotiated_sn_mask(&self) -> crate::sn::Sn {
        let peer = self.fact_inbound_peer_init_caps(|slot| *slot);
        self.sn_mask_for(peer)
    }

    /// The SN ring mask [`Self::negotiated_sn_mask`] answers, for the peer's capabilities
    /// `peer` as read by the caller.
    pub(crate) fn sn_mask_for(&self, peer: Option<PeerInitCaps>) -> crate::sn::Sn {
        Self::sn_mask_of(&self.params, peer)
    }

    /// [`Self::sn_mask_for`] over the parameters `params`, for a session still to be built.
    fn sn_mask_of(params: &SessionInitParams, peer: Option<PeerInitCaps>) -> crate::sn::Sn {
        crate::sn::mask_from_res(PeerInitCaps::negotiated_seq_num_res(
            params.seq_num_res.wire_code(),
            peer,
        ))
    }

    /// The frame budget and SN ring mask together: [`Self::negotiated_batch_mtu`] less
    /// [`Self::batch_envelope_bytes`], and [`Self::negotiated_sn_mask`], with the peer's caps
    /// read under one hold of their mutex instead of two, for the reliable frames;
    /// [`Self::negotiated_tx_limits_for`] answers for either class, and is what every send
    /// resolves, for its own class, before it takes its conduit's lock.
    ///
    /// The budget is what one frame may carry, not the batch size: the batch size counts the
    /// envelope the link and the compression wrap put around the frame, and a frame that
    /// filled the whole batch would reach the peer as a batch past what it negotiated.
    ///
    /// Settled when this link was established ([`TxLimits`]); `None` before that and from a
    /// reopen until the link is established again, when the data-send gate refuses every data
    /// send too. A send reads them behind that gate, and reads `None` as its refusal: the gate
    /// can close between the two reads.
    #[cfg(wz_data_send)]
    pub fn negotiated_tx_limits(&self) -> Option<(usize, crate::sn::Sn)> {
        self.negotiated_tx_limits_for(crate::reliability::Reliability::Reliable)
    }

    /// [`Self::negotiated_tx_limits`] for the frames of one reliability class: the budget
    /// is the class's (the batch bound of [`Self::negotiated_batch_mtu`] taken with the
    /// class's link bound, less [`Self::batch_envelope_bytes_for`] of it), the ring the
    /// session's. The two budgets differ only on a link that carries
    /// best-effort frames apart from reliable ones ([`BoxedLinkDriver::link_mtu_for`]).
    #[cfg(wz_data_send)]
    pub fn negotiated_tx_limits_for(
        &self,
        class: crate::reliability::Reliability,
    ) -> Option<(usize, crate::sn::Sn)> {
        let (budget, ring) = self.link.tx_limits.get(class)?;
        Some((budget, crate::sn::mask_from_res(ring)))
    }

    /// Settle this link's send limits ([`TxLimits`]) from what the handshake negotiated, once
    /// the link is established: the envelope reads the lowlatency outcome of an established
    /// link, and the compression outcome, both final by then. Answers the shape the link's queue
    /// takes, over the batch the limits were settled from.
    #[cfg(wz_data_send)]
    fn settle_tx_limits(&self) -> crate::link::TxQueueShape {
        let peer = self.fact_inbound_peer_init_caps(|slot| *slot);
        let ring = PeerInitCaps::negotiated_seq_num_res(self.params.seq_num_res.wire_code(), peer);
        let mut batch = 0;
        // The reliable class last: the batch the loop leaves is the link's negotiated one.
        for class in [
            crate::reliability::Reliability::BestEffort,
            crate::reliability::Reliability::Reliable,
        ] {
            batch = self.batch_mtu_for(peer, class);
            let budget = batch.saturating_sub(self.batch_envelope_bytes_for(class));
            self.link.tx_limits.settle(class, budget, ring);
        }
        let shape = self.tx_queue_shape_over(batch);
        // The queue shape a sender that may not wait reads before it begins a fragment chain,
        // the one the established link's queue takes.
        #[cfg(all(feature = "alloc", feature = "transport-fragmentation"))]
        self.tx.shape_lanes(shape);
        shape
    }

    /// Enter the established state on this bundle's link: what the session machine's
    /// `Established` entry does to the bundle, and the one door a test takes to stand a bundle
    /// where a session that completed its handshake stands. Stamps the establishment, settles
    /// the link's send limits ([`TxLimits`]) from what the handshake negotiated, lets go of
    /// the held handshake answer, opens the data-send gate and shapes the link's outbound
    /// queue. Entered again, after a reconnect, it does all of it again.
    pub fn enter_established(&self) {
        // The shared monotonic clock, the scale the lease comparator reads its stamps on.
        let now = self.clock.now_monotonic_ms();
        self.link.fact_established_at(|slot| *slot = Some(now));
        self.link.set_establish_phase(EstablishPhase::Established);
        // Before the limits: the envelope of a compressing link holds the batch header.
        #[cfg(feature = "transport-compression")]
        self.link
            .tx
            .settle_compression(self.negotiated_batch_compression());
        // After the stamp: the envelope of an established lowlatency link is its own.
        #[cfg(wz_data_send)]
        let shape = self.settle_tx_limits();
        #[cfg(not(wz_data_send))]
        let shape = self.tx_queue_shape();
        #[cfg(wz_held_answer)]
        self.release_handshake_answer();
        // Data sends are let through only now, with the limits above in place: upstream's
        // transport exists only once the Open exchange is over.
        self.link.tx.transport_available.open();
        // R2924 — the link's outbound queue takes the established session's shape: its
        // configured sizes, one queue per priority if it negotiated QoS and one queue
        // otherwise, as zenoh builds a link's pipeline when the link joins an established
        // transport. R2925 — its batches are the link's negotiated batch MTU; what a lane is
        // bounded by is counted in the session's CONFIGURED batch size
        // (`TxQueueShape::queue_unit_bytes` says why).
        // Its receive pool too, as upstream's receive task makes it when the link joins the
        // established transport.
        if let Some(link) = self.link.tx.hold() {
            link.shape_tx_queue(shape);
            link.shape_rx_pool(self.params.link_rx.pool_shape(shape.batch_bytes));
            link.set_lease(self.adopted_lease_ms());
        }
    }

    /// The shape this session's link takes at Established: the configured queue at what the
    /// handshake negotiated, its close waiting the session's keep-alive interval.
    pub fn tx_queue_shape(&self) -> crate::link::TxQueueShape {
        self.tx_queue_shape_over(self.negotiated_batch_mtu())
    }

    /// [`Self::tx_queue_shape`] over the batch `batch`, the link's negotiated one as read by the
    /// caller.
    fn tx_queue_shape_over(&self, batch: usize) -> crate::link::TxQueueShape {
        self.params.tx_queue.shape(
            self.negotiated_qos(),
            batch,
            self.params.effective_batch_size() as usize,
            self.keepalive_interval_ms().saturating_mul(1_000),
        )
    }

    /// Let data through a link no handshake runs over, with no peer at its far end: the
    /// in-process plane a session delivers its own publications on. Its send limits are settled
    /// from the session's own advertisement, as an establishment that heard no capabilities
    /// settles them, and the data-send gate opens. It is not stamped established
    /// ([`Self::is_established`] stays `false`): what waits on a peer's answer is still refused
    /// on it.
    pub fn open_without_handshake(&self) {
        #[cfg(wz_data_send)]
        self.settle_tx_limits();
        self.link.tx.transport_available.open();
    }

    /// The bytes of a batch that are not its frame: the length a streamed link writes in
    /// front of it ([`crate::link::STREAM_BATCH_LENGTH_BYTES`]) and the `BatchHeader` of a
    /// compressing session (`crate::compression::BATCH_HEADER_BYTES`). zenoh writes both
    /// into the buffer it allocates at the batch size, so both come out of the negotiated
    /// batch (`io/zenoh-transport/src/common/batch.rs` @ `fn init(buffer: &mut BBuf, config: &BatchConfig) {`),
    /// and a frame gets [`Self::negotiated_batch_mtu`] less this.
    ///
    /// A lowlatency link once established has neither: its 4-byte length is outside the
    /// batch, since zenoh reads the length and then a message of up to the batch size
    /// (`io/zenoh-transport/src/unicast/lowlatency/link.rs` @ `let b = buffer.get_mut(0..n)`),
    /// and it does not compress (`Self::compresses_batches`). Before establishment the
    /// same link still frames with the batch length, as [`crate::drive`] reads it.
    ///
    /// The envelope of the reliable frames; [`Self::batch_envelope_bytes_for`] answers for
    /// either class.
    pub fn batch_envelope_bytes(&self) -> usize {
        self.batch_envelope_bytes_for(crate::reliability::Reliability::Reliable)
    }

    /// [`Self::batch_envelope_bytes`] for the frames of one reliability class: on a link that
    /// writes its best-effort batches bare, one to a datagram, beside its length-prefixed
    /// streams ([`BoxedLinkDriver::batch_length_prefixed_for`]), a best-effort frame spends
    /// no bytes on the length.
    pub fn batch_envelope_bytes_for(&self, class: crate::reliability::Reliability) -> usize {
        #[cfg(feature = "transport-lowlatency")]
        if self.is_lowlatency() && self.is_established() {
            return 0;
        }
        let length = if self.link.tx.facts().length_prefixed_for(class) {
            crate::link::STREAM_BATCH_LENGTH_BYTES
        } else {
            0
        };
        #[cfg(feature = "transport-compression")]
        let header = if self.compresses_batches() {
            crate::compression::BATCH_HEADER_BYTES
        } else {
            0
        };
        #[cfg(not(feature = "transport-compression"))]
        let header = 0;
        length.saturating_add(header)
    }

    /// Write the peer's capabilities ([`HandshakeFacts::inbound_peer_init_caps`]). The send
    /// limits are settled from them when the link is established ([`TxLimits`]), so a write
    /// after establishment reaches the sends at the next establishment.
    pub fn set_peer_init_caps(&self, caps: Option<PeerInitCaps>) {
        self.fact_inbound_peer_init_caps(|slot| self.write_peer_init_caps(slot, caps));
    }

    /// [`Self::set_peer_init_caps`] for a step that holds the facts' lock already, writing
    /// the capabilities beside other facts of the same handshake message. Every write of them is
    /// made here: the inbound SN gates judge on the ring they give, set here with them, so a
    /// frame judged reads no row of the facts for it.
    fn write_peer_init_caps(&self, slot: &mut Option<PeerInitCaps>, caps: Option<PeerInitCaps>) {
        *slot = caps;
        self.peer.gates().set_ring(self.sn_mask_for(caps));
    }

    /// R311qh — the remote peer's zid as learned at handshake (from the inbound
    /// InitSyn on the Accepting side, or the inbound InitAck on the Initiating
    /// side), or `None` before the INIT exchange has populated it. The routing
    /// layer's per-face peer identity — the key a peer-mesh graph keys faces on.
    /// Reads `remote_peer_zid`; see that field for why
    /// it is distinct from the R86 cookie-HMAC slot.
    ///
    /// Heap profile only: it copies the zid out into a `Vec`.
    #[cfg(feature = "alloc")]
    pub fn peer_zid(&self) -> Option<Vec<u8>> {
        self.fact_remote_peer_zid(|slot| slot.as_deref().map(<[u8]>::to_vec))
    }

    /// The remote peer's zid in its sixteen-byte form
    /// ([`crate::credential_identity::zid_from_wire`]), or `None` before the INIT
    /// exchange has named it. `peer_zid` for a profile with no
    /// allocator: the fixed-memory host reads which node a dial reached, and a
    /// `close` names a node by this value (decision D6 of
    /// `docs/session-lifecycle-intent.md`).
    pub fn peer_zid_array(&self) -> Option<[u8; crate::credential_identity::CREDENTIAL_ZID_BYTES]> {
        self.fact_remote_peer_zid(|slot| {
            slot.as_deref()
                .and_then(crate::credential_identity::zid_from_wire)
        })
    }

    /// The remote peer's zid as its INIT carried it, or `None` before the INIT exchange has named
    /// it: `peer_zid` with its length and no copy on the heap, for every profile.
    pub fn peer_session_zid(&self) -> Option<SessionZid> {
        self.fact_remote_peer_zid(|slot| *slot)
    }

    /// What the handshake told of the peer, every fact of it in one hold of the facts' lock.
    // Out of line: the hold and the copy of every fact are one body for each reader of them,
    // where inlined at each they cost more than the holds they replace.
    #[inline(never)]
    pub fn peer_facts(&self) -> PeerFacts {
        self.with_facts(|facts| PeerFacts {
            zid: facts.handshake.remote_peer_zid,
            whatami: facts.handshake.peer_whatami,
            remote_bound: facts.handshake.peer_remote_bound,
            init_caps: facts.handshake.inbound_peer_init_caps,
        })
    }

    /// The remote peer's zid in its sixteen-byte form, when the key of this session's link
    /// PROVED it ([`Self::peer_identity_verified`]), and `None` for a zid the peer only claims
    /// (decision D12: the commander of a lifecycle verb asked in band is this and nothing
    /// weaker).
    pub fn verified_peer_zid(
        &self,
    ) -> Option<[u8; crate::credential_identity::CREDENTIAL_ZID_BYTES]> {
        if self.peer_identity_verified() {
            self.peer_zid_array()
        } else {
            None
        }
    }

    /// R311td — the remote peer's WhatAmI role as the 2-bit INIT wire form
    /// (0 Router, 1 Peer, 2 Client), or `None` before the INIT exchange populated
    /// it. The raw wire datum (see `peer_whatami`); the
    /// routing boundary maps it to the graph's API-form role. Mirrors
    /// `peer_zid` — raw wire identity here, routing-form derived
    /// at the driver — keeping session-core routing-agnostic.
    pub fn peer_whatami_wire(&self) -> Option<u8> {
        self.fact_peer_whatami(|slot| *slot)
    }

    /// R311kd — the session's effective outbound frame budget: the
    /// negotiated-min batch size, zenoh-pico parity for
    /// `mtu = min(link MTU, negotiated batch_size)` where the
    /// negotiated value is `min(own, peer)` (unicast/transport.c:47-49
    /// sizes the TX wbuf to exactly that). Closes the R311jm carry —
    /// before this, `dispatch_network_message_at` sized against the LOCAL
    /// advertisement only and a frame could exceed what the peer's RX
    /// buffer accepts.
    ///
    /// R311kj — `0` ("unset") is an INTERNAL sentinel only: the own
    /// side reads [`Self::own_batch_advertisement`] (the same value the
    /// Init put on the wire — 0 never reaches a peer),
    /// and the peer side reads the captured [`PeerInitCaps`], whose
    /// `from_init_body` projection 0-normalizes a legacy/non-conforming
    /// wire 0 defensively. zenoh-pico never advertises 0 (default
    /// `_Z_DEFAULT_UNICAST_BATCH_SIZE = 65535`) and ADOPTS a literal 0
    /// (transport.c:135-136), which is exactly why wz must not emit it.
    ///
    /// R311kl — feature-independent: the peer projection honors the
    /// advertisement in every build (the former R311cb
    /// `transport-batching` clamp made batching-off builds ignore the
    /// peer RX budget even for fragment sizing).
    ///
    /// The budget of the reliable frames: a link that carries best-effort frames apart
    /// bounds them by its own ([`BoxedLinkDriver::link_mtu_for`]).
    pub fn negotiated_batch_mtu(&self) -> usize {
        // R311kj — both sides are 0-normalized at their SSOT
        // (own: own_batch_advertisement, the same value the Init wire
        // carried; peer: the from_init_body projection), so the min is
        // a plain min — no sentinel arms here.
        //
        // R311nw — the LINK MTU joins the min as a third bound. A
        // frame-bounded link (serial: `SERIAL_MTU` 1500) caps the TX
        // budget below the negotiated batch so an oversize message
        // fragments to chunks the link can actually emit — exactly how
        // zenoh-pico sizes its TX wbuf `min(zl->_mtu, batch_size)`
        // (transport/unicast/transport.c:47). This SEND budget is not
        // what the advertisement is capped by: that is the link's
        // receive capacity ([`Self::own_batch_advertisement`]), which
        // for the tokio UDP link is a whole datagram while its send
        // budget is 1450. For an unbounded stream link the term is
        // [`BoxedLinkDriver::link_mtu`]'s `DEFAULT_LINK_MTU` (65535),
        // inert against the `u16` batch advertisements, so TCP is
        // unchanged.
        let peer = self.fact_inbound_peer_init_caps(|slot| *slot);
        self.batch_mtu_for(peer, crate::reliability::Reliability::Reliable)
    }

    /// [`Self::negotiated_batch_mtu`] of the peer's facts `peer`, read already.
    pub fn batch_mtu_of(&self, peer: &PeerFacts) -> usize {
        self.batch_mtu_for(peer.init_caps, crate::reliability::Reliability::Reliable)
    }

    /// [`Self::negotiated_batch_mtu`] over a peer's caps already read, for the frames of one
    /// reliability class (the link's bound is the class's,
    /// [`BoxedLinkDriver::link_mtu_for`]): the one formula.
    fn batch_mtu_for(
        &self,
        peer: Option<PeerInitCaps>,
        class: crate::reliability::Reliability,
    ) -> usize {
        let own = self.own_batch_advertisement() as usize;
        let link = self.link.tx.facts().mtu_for(class);
        // A peer not heard from bounds nothing. One formula with no branch on the caps: a branch
        // here is a condition the caller's loop over the classes is unswitched on, which writes
        // the whole loop out once for each arm.
        let peer = peer.map_or(usize::MAX, |p| usize::from(p.batch_size));
        own.min(peer).min(link)
    }

    /// The batch size this node advertises in its Init, and the own side of
    /// every comparison against that advertisement: the configured budget
    /// ([`SessionInitParams::effective_batch_size`], never the `0` sentinel)
    /// capped by the largest frame the link can receive
    /// ([`BoxedLinkDriver::link_rx_capacity`]). zenoh computes the same,
    /// `config.batch_size.min(link mtu)`, before either side's Init
    /// (`io/zenoh-transport/src/unicast/establishment/open.rs` @
    /// `.min(link_unicast.config.batch.mtu)`,
    /// `io/zenoh-transport/src/unicast/establishment/accept.rs` @
    /// `manager.config.batch_size.min(batch_size::UNICAST).min(mtu)`), so a peer
    /// is never invited to send a batch the link has no room to take: the
    /// lwIP slim profile receives into 256-byte slots and says 256, not the
    /// 1024 it is configured with.
    ///
    /// zenoh-pico has no such cap because it needs none: it advertises its
    /// compile-time `Z_BATCH_UNICAST_SIZE` and sizes its receive buffer to the
    /// same constant. wz configures the two separately, so the cap is what
    /// keeps them one number on the wire.
    ///
    /// A link over a TCP connection is capped as well by the MTU the session's
    /// rule gives the connection ([`crate::session_init_params::TcpLinkMtu`]),
    /// which zenoh's TCP and TLS links take as their MTU when they are made:
    /// the link answers the connection, and the ABI the rule.
    pub fn own_batch_advertisement(&self) -> u16 {
        let facts = self.link.tx.facts();
        let rx = facts.rx_capacity();
        let link = facts.tcp_connection().map_or(rx, |connection| {
            rx.min(
                self.params
                    .link_rx
                    .tcp_mtu
                    .mtu(connection.v6, connection.mss),
            )
        });
        self.params
            .effective_batch_size()
            .min(u16::try_from(link).unwrap_or(u16::MAX))
    }

    /// Declare the largest message this profile can reassemble, in bytes —
    /// see [`SessionCore::max_reassembly_bytes`]. The host passes the bound its
    /// own reassembly Router is built with (the AP tokio host:
    /// `wz_runtime_tokio::reassembly`'s chain bound, which is none, so it passes
    /// `usize::MAX` and refuses nothing, as upstream's sender does not); nothing
    /// negotiates it, because it describes THIS side's staging budget, not the
    /// peer's.
    ///
    /// Configured once, before data flows. Sends above the cap are refused
    /// with [`SendWireError::ExceedsReassemblyCap`] rather than emitted into
    /// a chain the receiver drops mid-stage.
    #[cfg(feature = "transport-fragmentation")]
    pub fn set_max_reassembly_bytes(&self, bytes: usize) {
        self.max_reassembly_bytes
            .store(u64::try_from(bytes).unwrap_or(u64::MAX), Ordering::Release);
    }

    /// The configured reassembly cap, or `usize::MAX` when the host declared
    /// none. Resolved BEFORE the conduit lock is taken by
    /// `Self::dispatch_network_message_at`, for the same disjoint-mutex
    /// discipline `negotiated_batch_mtu` / `negotiated_sn_mask` follow.
    #[cfg(feature = "transport-fragmentation")]
    pub fn max_reassembly_bytes(&self) -> usize {
        usize::try_from(self.max_reassembly_bytes.load(Ordering::Acquire)).unwrap_or(usize::MAX)
    }

    /// Name how each send of the caller's own on this session asks its link for room from now on,
    /// and answer the way named before. A session asks as [`RoomAsk::Waits`] until its owner names
    /// another, where its links wait for room; one whose links cannot asks as [`RoomAsk::Tries`]
    /// for [`RoomAsk::Waits`] (`SessionRuntime::LINKS_WAIT_FOR_ROOM`). A send that names its own way ([`Self::try_send_network_message_qos`],
    /// `probe_push_qos`, `spent_push_qos`) asks as it names.
    ///
    /// The way is the session's and not the calling thread's: an owner that names another than
    /// [`RoomAsk::Waits`] makes each send of the session under one lock of its own, and names the
    /// way under it.
    #[cfg(feature = "alloc")]
    pub fn set_room_ask(&self, ask: RoomAsk) -> RoomAsk {
        let before = self.room_ask();
        crate::runtime_cell::FlagCell::store(
            &self.room_spent,
            ask == RoomAsk::Spent,
            Ordering::Relaxed,
        );
        crate::runtime_cell::FlagCell::store(
            &self.room_once,
            ask != RoomAsk::Waits,
            Ordering::Relaxed,
        );
        before
    }

    /// Whether a send of the caller's own was refused for want of room under [`RoomAsk::Tries`]
    /// since the last call, which forgets it: the one word an owner reads to learn that a message
    /// it made was left unsent and is its to send again, whatever its sender answered. Read under
    /// the lock the owner names the way under ([`Self::set_room_ask`]).
    #[cfg(feature = "alloc")]
    pub fn take_room_refused(&self) -> bool {
        let refused = crate::runtime_cell::FlagCell::load(&self.room_refused, Ordering::Relaxed);
        if refused {
            crate::runtime_cell::FlagCell::store(&self.room_refused, false, Ordering::Relaxed);
        }
        refused
    }

    /// Tell the owner a message of its own was left unsent for want of room, as a send refused under
    /// [`RoomAsk::Tries`] tells it ([`Self::take_room_refused`]): what a sender says of a message
    /// it does not send behind others its link had no room for, so the owner waits for room and
    /// comes back with it.
    #[cfg(feature = "alloc")]
    pub fn note_room_refused(&self) {
        crate::runtime_cell::FlagCell::store(&self.room_refused, true, Ordering::Relaxed);
    }

    /// Name the sender that makes each send of the caller's own on this session from now on, and
    /// answer the one named before; zero names none, as a session starts. A sender that asks its
    /// link for room once ([`RoomAsk::Tries`], or a probe of its own, `probe_push_qos`), and once
    /// it found none lets the send place go to wait for room and sends the same message again
    /// under the same name, has a blocking message's chain whose fragment past its first found no
    /// room kept for it on the place and gone on with when it comes back, the chain waiting for
    /// room within the message's one deadline with nothing held
    /// (`crate::tx_deadline::PushDeadline::of_sender`). Its name tells it from every other sender
    /// of the session while the chain is kept; the chain goes on only with the message it was cut
    /// from, byte for byte, and one the sender comes back with otherwise has it cut and is sent as
    /// a chain of its own. It comes back to the place before it ends
    /// (`RoomAsk::Spent`). The session's reader, which does not come back, names none. Named
    /// under the lock the way is named under ([`Self::set_room_ask`]).
    #[cfg(feature = "alloc")]
    pub fn set_chain_sender(&self, sender: u64) -> u64 {
        #[cfg(feature = "tx-kept-chain")]
        {
            let before = crate::runtime_cell::WordCell::load(&self.chain_sender, Ordering::Relaxed);
            crate::runtime_cell::WordCell::store(&self.chain_sender, sender, Ordering::Relaxed);
            before
        }
        #[cfg(not(feature = "tx-kept-chain"))]
        {
            let _ = sender;
            0
        }
    }

    /// Have a message of this session that may be dropped be dropped where its link has no room,
    /// as zenoh's queue drops it (`true`, as a session starts), or sent as one that may not be
    /// (`false`): refused for want of room where its sender asks once ([`RoomAsk::Tries`]), and
    /// its chain kept for its sender ([`Self::set_chain_sender`]) rather than cut. A session that
    /// answers its caller every send it did not make, as zenoh-pico's put does, drops none. The
    /// one set before is answered.
    #[cfg(feature = "alloc")]
    pub fn set_drops_for_room(&self, drops: bool) -> bool {
        let before = crate::runtime_cell::FlagCell::load(&self.drops_for_room, Ordering::Relaxed);
        crate::runtime_cell::FlagCell::store(&self.drops_for_room, drops, Ordering::Relaxed);
        before
    }

    /// Whether a send place of this session keeps a chain for `sender`
    /// ([`Self::set_chain_sender`]): its sender's message is then the next written there, and
    /// every other sender is refused room behind it until the sender comes back. Zero, the name of
    /// no sender, is kept none.
    #[cfg(feature = "alloc")]
    pub fn keeps_chain_for(&self, sender: u64) -> bool {
        #[cfg(feature = "tx-kept-chain")]
        {
            if sender == 0 {
                return false;
            }
            self.tx.conduits.keeps_chain_for(sender)
        }
        #[cfg(not(feature = "tx-kept-chain"))]
        {
            let _ = sender;
            false
        }
    }

    /// How many fragments left of the chain a send place of this session keeps for `sender`
    /// ([`Self::keeps_chain_for`]), `None` where none is kept for it: what a droppable message's
    /// wait for room is extended by, as upstream extends it for each fragment that went out
    /// ([`crate::tx_deadline::PushDeadline::drop_wait_us`]).
    #[cfg(feature = "alloc")]
    pub fn kept_chain_sent(&self, sender: u64) -> Option<usize> {
        #[cfg(feature = "tx-kept-chain")]
        {
            if sender == 0 {
                return None;
            }
            self.tx.conduits.kept_chain_sent(sender)
        }
        #[cfg(not(feature = "tx-kept-chain"))]
        {
            let _ = sender;
            None
        }
    }

    /// The sender named for the caller's own sends ([`Self::set_chain_sender`]). Read only by
    /// the network dispatch, so compiled where it is.
    #[cfg(all(feature = "tx-kept-chain", wz_data_send))]
    fn chain_sender(&self) -> u64 {
        crate::runtime_cell::WordCell::load(&self.chain_sender, Ordering::Relaxed)
    }

    /// How a send of the caller's own on this session asks its link for room
    /// ([`Self::set_room_ask`]). Where the owner named no way, a link that waits is asked to
    /// wait, and one that cannot ([`SessionRuntime::LINKS_WAIT_FOR_ROOM`]) is asked once.
    #[cfg(feature = "alloc")]
    pub fn room_ask(&self) -> RoomAsk {
        if !crate::runtime_cell::FlagCell::load(&self.room_once, Ordering::Relaxed) {
            if R::LINKS_WAIT_FOR_ROOM {
                RoomAsk::Waits
            } else {
                RoomAsk::Tries
            }
        } else if crate::runtime_cell::FlagCell::load(&self.room_spent, Ordering::Relaxed) {
            RoomAsk::Spent
        } else {
            RoomAsk::Tries
        }
    }

    /// R2238 (open-debt item 580) — declare how many more `T_MID_FRAGMENT`
    /// messages this session may emit; see
    /// the transport's fragment credit (`TransportTx`). `usize::MAX` restores the default
    /// "unbounded".
    ///
    /// This both SETS and REFILLS: a session whose budget ran out resumes
    /// fragmenting from the next chain onward once a host calls this again.
    /// There is no partial-chain resume — an abandoned chain is abandoned,
    /// which is what its stop fragment told the peer.
    ///
    /// The budget binds only the chains of a queue that credits its fragments
    /// ([`TxQueueConf::fragment_credit`](crate::session_init_params::TxQueueConf::fragment_credit),
    /// the `tx-fragment-credit` policy); under the policy off it is held and never drawn on.
    #[cfg(all(feature = "transport-fragmentation", feature = "tx-fragment-credit"))]
    pub fn set_fragment_tx_budget(&self, fragments: usize) {
        self.tx.set_fragment_credit(fragments);
    }

    /// Fragments this session may still emit, or `usize::MAX` when the host
    /// declared no budget.
    ///
    /// ⚠ Reading this to decide whether a chain will fit is exactly the
    /// pre-check the transport's fragment credit (`TransportTx`) explains must not
    /// happen — the value can change between this read and the next
    /// fragment. It is here for hosts and tests to OBSERVE the resource, not
    /// for the emit path to plan against.
    #[cfg(all(feature = "transport-fragmentation", feature = "tx-fragment-credit"))]
    pub fn fragment_tx_budget(&self) -> usize {
        self.tx.fragment_credit()
    }

    /// Replace the ext chain for the given role. Production callers
    /// stage their negotiation result here; the next outbound frame
    /// of `role` reads the new chain via the encoder.
    ///
    /// Absent under `session-fixed-storage`, where each of the four chains holds
    /// one place per extension kind in the session's own storage and the stagers
    /// fill their own places: a caller there has no vector to hand over.
    ///
    /// The entries are held in upstream's encode order, ascending extension
    /// id (stable, so entries of one id keep the order given): the stagers
    /// keep that order, and a chain handed over whole is written as theirs is.
    #[cfg(not(feature = "session-fixed-storage"))]
    pub fn set_ext_chain(&self, role: ExtChainRole, mut entries: Vec<ExtEntryOwned>) {
        crate::ext_chain::sort_into_canonical_order(&mut entries);
        R::with_mutex_mut(self.ext_chain_slot(role), |slot| *slot = entries);
    }

    /// Lock the ext-chain slot for the given role and encode the
    /// frame body + chain in one shot, returning the wire bytes.
    ///
    /// Lock is held only across the encode call (microseconds);
    /// the actual `send_blocking` happens after the guard drops so
    /// a slow driver does not block sibling roles. `ExtEntry` does
    /// not implement `Clone` (sce-codegen output), so passing the
    /// slot by reference into the encoder is the cheapest path —
    /// no snapshot copy required.
    ///
    /// `pub` (not `pub(crate)`) so layer-3 integration tests in
    /// sibling crates can exercise the encode path directly,
    /// bypassing the `dispatch_script` singleton race that bites
    /// when multiple tests in one binary share the
    /// `INSTALLED`/Lua-engine globals.
    #[cfg(all(feature = "alloc", feature = "codec-init-body"))]
    pub fn encode_init_with_role(
        &self,
        is_ack: bool,
        cookie_override: Option<&[u8]>,
        role: ExtChainRole,
    ) -> Result<Vec<u8>, CodecError> {
        // R121d — the InitAck advertises capped-to-peer sizes so it
        // satisfies the wire-spec `InitAck.size <= InitSyn.size`
        // invariant, and either message's batch size is capped by what
        // the link receives ([`Self::init_caps`]). R311di-pre-f5 — the
        // sizes are read outside the with_mutex_mut closure since they
        // acquire `inbound_peer_init_caps` (and a swappable link's own
        // mutex), and nested R::with_mutex_mut on the same
        // SessionLinkActions would deadlock on a per-profile mutex (lwIP
        // critical_section is non-reentrant; embassy_sync re-entry is
        // undefined). The chain slot stays inside the closure so the
        // encode call composes against `&chain` without an extra clone.
        let caps = self.init_caps(is_ack);
        #[cfg(wz_ext_chains)]
        {
            R::with_mutex_mut(self.ext_chain_slot(role), |chain| {
                let chain = crate::ext_chain::ChainRef::from(&*chain);
                encode_init_with_caps(&self.params, caps, is_ack, chain, cookie_override)
            })
        }
        // A build that stages no handshake extension announces its patch level on either Init, as
        // its lend-only send writes it (`encode_init_patch_into`).
        #[cfg(not(wz_ext_chains))]
        {
            let _ = role;
            let chain = [default_init_patch_ext_entry()];
            encode_init_with_caps(
                &self.params,
                caps,
                is_ack,
                chain.as_slice().into(),
                cookie_override,
            )
        }
    }

    #[cfg(all(feature = "alloc", feature = "codec-open-body"))]
    pub fn encode_open_with_role(
        &self,
        is_ack: bool,
        cookie_override: Option<&[u8]>,
        role: ExtChainRole,
    ) -> Result<Vec<u8>, CodecError> {
        // R311y816 — the ring origin is DERIVED here, not carried from
        // construction. `params.initial_sn` is a literal `0` at every host
        // (`wz-ap-demo/src/args.rs`, `wz-capi-core/src/drive.rs`,
        // `wz-replay/src/live.rs`, `wz-mcu-session-acceptor/src/lib.rs`), so
        // before this every wz session announced the same origin; both
        // upstreams announce a per-session one. This is zenoh's Open seam
        // exactly — `compute_sn(mine, other, resolution)` runs while BUILDING
        // the OpenSyn (`establishment/open.rs:440`) and the OpenAck
        // (`accept.rs:646`), never at transport construction, because the
        // peer zid and the negotiated FrameSN resolution are both INIT
        // results.
        //
        // Resolved OUTSIDE the ext-chain closure for the R311di-pre-f5
        // reason `encode_init_with_role` records above it: this reads
        // `remote_peer_zid` and (through `negotiated_sn_mask`)
        // `inbound_peer_init_caps`, and a nested `R::with_mutex_mut` would
        // deadlock the non-reentrant lwIP `critical_section`.
        let params_owned = self.open_params();
        #[cfg(wz_ext_chains)]
        {
            R::with_mutex_mut(self.ext_chain_slot(role), |chain| {
                let params = params_owned.as_ref().unwrap_or(&self.params);
                encode_open_chain(
                    params,
                    is_ack,
                    cookie_override,
                    crate::ext_chain::ChainRef::from(&*chain),
                )
            })
        }
        // A build that stages no handshake extension carries on either Open the bound it
        // announces for the peer, as its lend-only send writes it (`encode_open_bound_into`).
        #[cfg(not(wz_ext_chains))]
        {
            let _ = role;
            let chain = self
                .local_remote_bound()
                .map(crate::extbound::encode_remote_bound_ext);
            let params = params_owned.as_ref().unwrap_or(&self.params);
            encode_open_chain(params, is_ack, cookie_override, chain.as_slice().into())
        }
    }

    /// R311y816 — the Open-body params with the DERIVED `initial_sn`
    /// substituted, or `None` when the peer zid is not yet known (no INIT
    /// exchange has landed, which no production Open emit can be past).
    ///
    /// Re-seeding the TX conduits is part of the SAME call rather than a
    /// second step a caller could forget: the announced origin and the first
    /// minted Frame SN are one fact, and
    /// [`next_outbound_frame_sn`](Self::next_outbound_frame_sn)'s contract is
    /// that its first value equals what the Open body carried. Doing it here
    /// keeps that true for a value the constructor could not have known.
    ///
    /// The re-seed REWINDS the conduits to the origin, and that is a
    /// handshake-scoped operation, stated plainly rather than papered over:
    /// an Open frame carries no SN itself and is emitted exactly once per
    /// session incarnation, ahead of every data frame (the unicast FSM fires
    /// `send_open_syn` / `send_open_ack` on one transition each; a reopen
    /// runs `reset_for_reopen` and a fresh handshake). Calling this against
    /// a session that has already minted data SNs would rewind them, so it
    /// stays private to the encode seam.
    ///
    /// What IS idempotent is the VALUE: [`crate::initial_sn::derive_initial_sn`]
    /// is a pure function of `(own zid, peer zid, mask)`, so a redial to the
    /// same peer re-derives the same origin with nothing persisted between
    /// attempts — the multilink property zenoh's `compute_sn` comment names
    /// as the reason for hashing rather than drawing entropy.
    #[cfg(all(feature = "alloc", feature = "codec-open-body"))]
    fn open_params(&self) -> Option<SessionInitParams> {
        let initial_sn = self.open_initial_sn()?;
        let mut params = self.params.clone();
        params.initial_sn = crate::sn::to_wire(initial_sn);
        #[cfg(all(feature = "link-settings", feature = "session-unicast-accept"))]
        {
            params.lease_ms = self.own_lease_ms();
        }
        Some(params)
    }

    /// The Open body's derived `initial_sn` (see [`Self::open_params`], which
    /// puts it into a clone of the parameter bundle for the heap encoder), with
    /// the TX conduits re-seeded to it, and no copy of the peer's zid: the
    /// derivation reads it where the session holds it. `None` when no origin is
    /// stated for the link and the peer zid is not yet known.
    #[cfg(all(feature = "alloc", feature = "codec-open-body"))]
    fn open_initial_sn(&self) -> Option<crate::sn::Sn> {
        self.reseed_tx_sn(self.with_facts(|f| self.derive_open_initial_sn(f)))
    }

    /// The Open's `initial_sn` derived from the ring and the peer's zid, both read off `facts`,
    /// the hold its caller has: `None` when the peer zid is not yet known. An origin stated for
    /// the link is announced in its place, projected onto the same ring, as zenoh projects its
    /// derived value (`io/zenoh-transport/src/unicast/establishment/mod.rs` @
    /// `TransportSn::from_le_bytes(array) & seq_num::get_mask(resolution.get(Field::FrameSN))`):
    /// a peer may narrow the ring the statement was judged against.
    #[cfg(feature = "codec-open-body")]
    fn derive_open_initial_sn(&self, facts: &SessionFacts) -> Option<crate::sn::Sn> {
        let mask = self.sn_mask_for(facts.handshake.inbound_peer_init_caps);
        #[cfg(feature = "link-settings")]
        if let Some(stated) = facts.handshake.stated_origin() {
            return Some(crate::sn::from_wire(stated & crate::sn::to_wire(mask)));
        }
        facts
            .handshake
            .remote_peer_zid
            .as_deref()
            .map(|peer| crate::initial_sn::derive_initial_sn(&self.params.zid, peer, mask))
    }

    /// Re-seed the TX conduits to the Open's derived origin, when there is one, and hand it on.
    #[cfg(feature = "codec-open-body")]
    fn reseed_tx_sn(&self, initial_sn: Option<crate::sn::Sn>) -> Option<crate::sn::Sn> {
        if let Some(initial_sn) = initial_sn {
            self.tx.start_at(crate::sn::to_wire(initial_sn));
        }
        initial_sn
    }

    #[cfg(wz_ext_chains)]
    fn ext_chain_slot(&self, role: ExtChainRole) -> &R::Mutex<ExtChainBuf> {
        match role {
            ExtChainRole::InitSyn => &self.init_syn_ext,
            ExtChainRole::InitAck => &self.init_ack_ext,
            ExtChainRole::OpenSyn => &self.open_syn_ext,
            ExtChainRole::OpenAck => &self.open_ack_ext,
        }
    }

    /// R3b — install the configured Z_EXT_AUTH dispatch. The AP layer builds it
    /// with the usrpwd method(s) + a fresh OS-entropy challenge nonce and calls
    /// this once at session bring-up, replacing the empty default (which emits
    /// no auth ext and admits every stage).
    #[cfg(feature = "session-extauth")]
    pub fn install_auth_dispatch(&self, dispatch: AuthDispatch) {
        R::with_mutex_mut(&self.auth, |slot| *slot = dispatch);
    }

    /// R2779 — draw every auth method's per-handshake challenge, ONE DRAW PER
    /// METHOD, from the session's entropy source, at InitAck.
    ///
    /// This replaced `refresh_auth_challenge_nonce`, which took ONE value and
    /// handed it to every method: with usrpwd and pubkey on one responder, the
    /// nonce usrpwd sends in the clear was the secret pubkey encrypts to the
    /// initiator, so a peer holding usrpwd credentials and knowing one trusted
    /// public key could answer pubkey without the private key (open-debt item
    /// 803, reproduced through the production seams before this change).
    /// Upstream draws each method's own
    /// (`io/zenoh-transport/src/unicast/establishment/ext/auth/usrpwd.rs` @ `impl StateAccept {`,
    /// `io/zenoh-transport/src/unicast/establishment/ext/auth/pubkey.rs` @ `state.challenge = prng.gen();`),
    /// and in its InitAck path, which is where this is called — the same move
    /// R2763 made for the cookie nonce, and from the same source.
    ///
    /// The arms are the cookie nonce's: a draw that fails releases THAT method,
    /// which then issues nothing and admits no OpenSyn; a draw that succeeds
    /// replaces it. `entropy` is the session's one source, which the handshake
    /// binding holds.
    #[cfg(all(
        feature = "session-extauth",
        feature = "codec-init-body",
        feature = "session-unicast-accept"
    ))]
    fn draw_auth_challenges<E: EntropySource + ?Sized>(&self, entropy: &mut E) {
        let count = R::with_mutex_mut(&self.auth, |d| d.method_count());
        let draws: Vec<Option<u64>> = (0..count).map(|_| entropy.try_next_u64().ok()).collect();
        R::with_mutex_mut(&self.auth, |d| d.set_drawn_challenges(&draws));
    }

    /// R2783 — the 0x4 multilink method's challenge, drawn here for the same
    /// reason and from the same source as [`Self::draw_auth_challenges`]'s:
    /// at InitAck, per handshake. It used to be drawn once by the AP accept
    /// seam when the dispatch was installed, which a release after InitAck
    /// would leave empty for any second handshake on the bundle.
    ///
    /// A source that FAILS releases the method's challenge -- and with it the
    /// captured key -- so the InitAck carries no 0x4 and the handshake falls
    /// back to single-link, rather than issuing a stale challenge.
    #[cfg(all(
        feature = "transport-multilink",
        feature = "codec-init-body",
        feature = "session-unicast-accept"
    ))]
    fn draw_multilink_challenge<E: EntropySource + ?Sized>(&self, entropy: &mut E) {
        let draw = entropy.try_next_u64().ok();
        self.fact_multilink(|slot| {
            if let Some(d) = slot.as_mut() {
                d.set_drawn_challenge(draw);
            }
        });
    }

    /// R2783 — this handshake's multilink accept state for the cookie, or
    /// `None` when no dispatch is installed or multilink is off for it.
    #[cfg(all(
        feature = "codec-init-body",
        feature = "session-unicast-accept",
        feature = "accept-cookie"
    ))]
    fn multilink_accept_state(&self) -> crate::accept_cookie::MultilinkAcceptState {
        #[cfg(feature = "transport-multilink")]
        {
            crate::accept_cookie::MultilinkAcceptState(
                self.fact_multilink(|slot| slot.as_ref().and_then(|d| d.accept_state())),
            )
        }
        #[cfg(not(feature = "transport-multilink"))]
        crate::accept_cookie::MultilinkAcceptState(None)
    }

    /// R2763 — draw a FRESH cookie nonce from `entropy`, the session's one source,
    /// reporting whether this acceptor can now mint.
    ///
    /// This is the per-handshake half of the binding, and
    /// `SessionActionsBinding::send_init_ack_with_cookie` calls it on every
    /// InitAck with the source the binding holds, which is where zenoh draws too
    /// (`io/zenoh-transport/src/unicast/establishment/accept.rs` @ `let nonce: u64 = prng.gen();`).
    ///
    /// A source that produced bytes replaces the nonce: `true`. One that failed
    /// CLEARS it: `false`. Reusing the previous handshake's value would be a silent
    /// fallback to exactly the binding this draw exists to refresh, so the acceptor
    /// is made to refuse instead (`cookie_valid` denies on an absent nonce).
    pub fn draw_cookie_nonce<E: EntropySource + ?Sized>(&self, entropy: &mut E) -> bool {
        let nonce = entropy.try_next_u64().ok();
        self.fact_cookie_nonce(|slot| *slot = nonce);
        nonce.is_some()
    }

    /// R311y813 — the installed per-handshake cookie nonce, or `None` when no
    /// host has supplied one (the fail-closed default).
    ///
    /// The acceptor's own state, exposed for the same reason zenoh carries its
    /// nonce out of `send_init_ack` in `SendInitAckOut`: something has to be
    /// able to say which handshake this is. In-process only — it is never
    /// serialized, and a test that wants to reproduce the minted cookie reads
    /// it here rather than assuming the derivation is nonce-free.
    pub fn cookie_nonce(&self) -> Option<u64> {
        self.fact_cookie_nonce(|slot| *slot)
    }

    /// R2769 — the acceptor's InitSyn-derived state, in the form the cookie
    /// carries it.
    ///
    /// Gathered HERE rather than inline at the mint so the set has one
    /// spelling: the same state has to be reconstructed by anything that
    /// checks the cookie, and a second gathering would be a second answer to
    /// "what did this handshake negotiate".
    // Fixed-memory step S4 -- the owned form is the heap profile's: the lend-only
    // mint writes the same members through a borrowed view
    // (`mint_accept_cookie_into`) and builds no owned state.
    #[cfg(all(
        feature = "codec-init-body",
        feature = "session-unicast-accept",
        feature = "accept-cookie",
        not(feature = "tx-lend-only")
    ))]
    pub(crate) fn accept_cookie_state(
        &self,
        peer_zid: SessionZid,
        nonce: u64,
    ) -> crate::accept_cookie::AcceptCookieState {
        let (peer_whatami, sn_res, batch_size, negotiated, multilink) =
            self.accept_cookie_members();
        crate::accept_cookie::AcceptCookieState {
            peer_zid,
            peer_whatami,
            sn_res,
            batch_size,
            nonce,
            negotiated,
            multilink,
        }
    }

    /// The members of [`Self::accept_cookie_state`] that come from the session
    /// (everything but the zid and the nonce the caller names), gathered in the
    /// one place both forms of the cookie read them from: the owned state, and
    /// the borrowed view [`Self::mint_accept_cookie_into`] writes without a
    /// copy. `(peer_whatami, sn_res, batch_size, negotiated, multilink)`.
    #[cfg(all(
        feature = "codec-init-body",
        feature = "session-unicast-accept",
        feature = "accept-cookie"
    ))]
    fn accept_cookie_members(
        &self,
    ) -> (
        u8,
        u8,
        u16,
        crate::accept_state::NegotiatedExtensions,
        crate::accept_cookie::MultilinkAcceptState,
    ) {
        let caps = self.fact_inbound_peer_init_caps(|slot| *slot);
        (
            self.peer_whatami_wire().unwrap_or(0),
            // The peer's advertisement as the BYTE the peer sent, re-packed by
            // the module that decoded it rather than re-spelled here.
            caps.map(|c| c.sn_res_byte()).unwrap_or(0),
            caps.map(|c| c.batch_size).unwrap_or(0),
            self.negotiated_extensions(),
            self.multilink_accept_state(),
        )
    }

    /// Mint this handshake's accept cookie into `out`, a buffer of the caller's
    /// (the lend-only InitAck sender gives it a stack array of
    /// [`crate::accept_cookie::ACCEPT_COOKIE_MAX_BYTES`]), and answer the
    /// written prefix: [`Self::accept_cookie_state`] and
    /// [`crate::accept_cookie::encode_accept_cookie`] without the vector either
    /// one builds. `None` when the cookie cannot be minted (the zid is outside
    /// 1..=16) or does not fit `out`, which the caller reads as "no cookie".
    #[cfg(all(
        feature = "tx-lend-only",
        feature = "codec-init-body",
        feature = "session-unicast-accept",
        feature = "accept-cookie"
    ))]
    fn mint_accept_cookie_into<'o>(
        &self,
        peer_zid: &[u8],
        nonce: u64,
        out: &'o mut [u8],
    ) -> Option<&'o [u8]> {
        let (peer_whatami, sn_res, batch_size, negotiated, multilink) =
            self.accept_cookie_members();
        crate::accept_cookie::encode_accept_cookie_into(
            self.params.cookie_signing_key.signing_key(),
            &crate::accept_cookie::AcceptCookieView {
                peer_zid,
                peer_whatami,
                sn_res,
                batch_size,
                nonce,
                negotiated,
                multilink: multilink.0.as_ref().map(|(c, k)| (*c, k.as_slice())),
            },
            out,
        )
    }

    /// R2774 — READ the negotiated slots the cookie carries, as one value.
    ///
    /// ⚠ EVERY MEMBER IS UNCONDITIONAL AND ONLY THE VALUE IS GATED, which is
    /// deliberate and is the shape this tree was bitten into adopting: a
    /// cfg-gated public field breaks whichever construction site is compiled
    /// without the feature, and upstream binds the same absences from the
    /// other side (it writes `false` without `shared-memory` rather than
    /// dropping the member). A capability wz was not built with is a
    /// capability this handshake did not negotiate, so `false` is the honest
    /// value and not a placeholder.
    ///
    /// ⚠⚠ `patch` is the one that is NOT a bool, and it is read from the SLOT
    /// rather than through `negotiated_patch()`, which folds an absent
    /// negotiation into `NO_PATCH` — the difference a flag bit could not
    /// carry, and the reason the state type keeps an `Option<u8>`.
    #[cfg(all(
        feature = "codec-init-body",
        feature = "session-unicast-accept",
        feature = "accept-cookie"
    ))]
    fn negotiated_extensions(&self) -> crate::accept_state::NegotiatedExtensions {
        #[cfg(not(feature = "session-extauth"))]
        use crate::accept_state::AuthAcceptState;
        use crate::accept_state::{
            CompressionAcceptState, LowlatencyAcceptState, NegotiatedExtensions, PatchAcceptState,
            QosAcceptState, RegionAcceptState, ShmAcceptState,
        };
        NegotiatedExtensions {
            // R2777 — the band rides with the capability, from the slot the
            // band merge writes; without `session-extqos` there is no band to
            // carry and QoS is the bare arm.
            #[cfg(feature = "session-extqos")]
            qos: if self.is_qos() {
                self.qos_link_metadata().qos_accept_state()
            } else {
                QosAcceptState::NoQos
            },
            #[cfg(all(feature = "transport-qos", not(feature = "session-extqos")))]
            qos: if self.is_qos() {
                QosAcceptState::BARE
            } else {
                QosAcceptState::NoQos
            },
            #[cfg(not(feature = "transport-qos"))]
            qos: QosAcceptState::NoQos,
            #[cfg(feature = "transport-shm")]
            shm: ShmAcceptState(self.is_shm()),
            #[cfg(not(feature = "transport-shm"))]
            shm: ShmAcceptState(false),
            // R2779 — the challenges the auth methods issued for this InitAck,
            // read after `draw_auth_challenges` and the auth stage have run.
            #[cfg(feature = "session-extauth")]
            auth: R::with_mutex_mut(&self.auth, |d| d.accept_state()),
            #[cfg(not(feature = "session-extauth"))]
            auth: AuthAcceptState::default(),
            #[cfg(feature = "transport-lowlatency")]
            lowlatency: LowlatencyAcceptState(self.is_lowlatency()),
            #[cfg(not(feature = "transport-lowlatency"))]
            lowlatency: LowlatencyAcceptState(false),
            #[cfg(feature = "transport-compression")]
            compression: CompressionAcceptState(self.is_compression()),
            #[cfg(not(feature = "transport-compression"))]
            compression: CompressionAcceptState(false),
            patch: PatchAcceptState(self.fact_negotiated_patch(|s| *s)),
            // R2780 — the region the peer announced on this InitSyn, admitted
            // (and validated) before the InitAck is minted.
            region: RegionAcceptState::new(self.fact_peer_region(|s| s.clone()).as_ref()),
        }
    }

    /// R2774 — the negotiated slots as they stand BEFORE any peer is heard:
    /// each capability at this node's offer, and no patch level agreed.
    ///
    /// The patch member is `None` rather than wz's own level because a patch
    /// is ANNOUNCED, not offered: the first admitted Init seeds the agreement
    /// from `CURRENT_PATCH` and caps it at the peer's, and until then there is
    /// none — the state a fresh session is constructed in.
    #[cfg(any(
        feature = "session-reconnect",
        all(
            feature = "codec-init-body",
            feature = "session-unicast-accept",
            feature = "accept-cookie"
        )
    ))]
    fn offered_extensions(&self) -> crate::accept_state::NegotiatedExtensions {
        use crate::accept_state::{
            AuthAcceptState, CompressionAcceptState, LowlatencyAcceptState, NegotiatedExtensions,
            PatchAcceptState, QosAcceptState, RegionAcceptState, ShmAcceptState,
        };
        use crate::transport_mode::TransportMode;
        let offer = self.fact_offer(|o| *o);
        NegotiatedExtensions {
            // R2777 — a QoS offer carries the band it offers; the band is
            // meaningful only beside a QoS offer, as the emit seam already
            // holds, so any other mode offers none.
            #[cfg(feature = "session-extqos")]
            qos: if offer.mode == TransportMode::Qos {
                offer.qos_link.unwrap_or_default().qos_accept_state()
            } else {
                QosAcceptState::NoQos
            },
            #[cfg(not(feature = "session-extqos"))]
            qos: if offer.mode == TransportMode::Qos {
                QosAcceptState::BARE
            } else {
                QosAcceptState::NoQos
            },
            shm: ShmAcceptState(offer.shm),
            // R2779 — nothing: a challenge is drawn per handshake, never
            // offered, so the state a handshake starts from holds none. This
            // is what makes the InitAck return-to-offer a RELEASE of them.
            auth: AuthAcceptState::default(),
            lowlatency: LowlatencyAcceptState(offer.mode == TransportMode::LowLatency),
            compression: CompressionAcceptState(offer.compression),
            patch: PatchAcceptState(None),
            // R2780 — none: the region is the PEER's announcement, never this
            // node's offer, and before a peer is heard there is none. So the
            // InitAck return-to-offer releases it.
            region: RegionAcceptState::default(),
        }
    }

    /// R2774 — WRITE the negotiated slots the cookie carries, from one value.
    ///
    /// The single writer for that set, whether the value came off the wire
    /// (the OpenSyn rebuild) or out of this node's offer (the return to it
    /// after InitAck, and on reopen). One writer is what keeps "what the
    /// cookie carries" and "what the acceptor lets go of" the same set: a
    /// member released and never rebuilt would be lost from every handshake,
    /// and a member rebuilt and never released would be held after all.
    ///
    /// ⛔ IT WRITES THE SLOTS DIRECTLY AND NOT THROUGH THE `set_*_offer`
    /// SETTERS, measured over all four rather than generalised from one:
    /// `set_lowlatency_offer` and `set_qos_offer` each REFUSE while the other
    /// is staged, while `set_compression_offer` and `set_shm_offer` are plain
    /// writes. So a setter-based install would be silently wrong for exactly
    /// two of the four — the shape that passes any witness touching only the
    /// other two. And the setters RECORD AN OFFER: an outcome written through
    /// them would become this node's configuration.
    ///
    /// Each write is gated with the SAME cfg as the slot it targets, which is
    /// the rule this tree arrived at the hard way: a helper widened past its
    /// consumers becomes dead code in the builds that lack them.
    #[cfg(any(
        feature = "session-reconnect",
        all(
            feature = "session-unicast-accept",
            feature = "accept-cookie",
            any(feature = "codec-init-body", feature = "codec-open-body")
        )
    ))]
    fn install_negotiated(&self, n: crate::accept_state::NegotiatedExtensions) {
        let region = n.region.name();
        // The members kept as facts, under one hold.
        self.with_facts(|f| {
            #[cfg(feature = "transport-qos")]
            {
                f.is_qos = n.qos.negotiated();
            }
            #[cfg(feature = "transport-shm")]
            {
                f.is_shm = n.shm.0;
            }
            #[cfg(feature = "transport-lowlatency")]
            {
                f.is_lowlatency = n.lowlatency.0;
            }
            #[cfg(feature = "transport-compression")]
            {
                f.is_compression = n.compression.0;
            }
            // UNGATED, and it is the one with content: `negotiated_patch` is an
            // ungated field carrying `Option<u8>`, so it is the only member of the
            // five that a default build can observe at all.
            f.handshake.negotiated_patch = n.patch.0;
            // R2780 — UNGATED too, and a second member a default build observes:
            // `peer_region` is an ungated slot. It is not one of the five above,
            // which are outcomes of a negotiation; it is what the peer announced.
            f.handshake.peer_region = region;
        });
        // R2777 — the band, from the same QoS state: one member, two slots.
        // R2941 — and the link's egress band with it, so a band restored from
        // a cookie routes as the band the merge settled does. After the hold
        // above: the link's band is written under the link's own lock.
        #[cfg(feature = "session-extqos")]
        self.settle_qos_link(crate::extqos::QosLinkState::from_qos_accept_state(n.qos));
        // R2779 — the auth challenges, into the methods that issued them.
        #[cfg(feature = "session-extauth")]
        R::with_mutex_mut(&self.auth, |d| d.restore_accept_state(n.auth));
    }

    /// R2774 — return EVERY negotiated slot to this node's offer: the state a
    /// handshake starts from.
    ///
    /// R2777 — this is now `install_negotiated` of the offer and nothing
    /// else. It used to return the QoS band separately, because the cookie's
    /// QoS state was a bool and the band sat outside the carried set; with the
    /// band inside `QosAcceptState`, "every negotiated slot" and "every slot
    /// the cookie carries" are the same set, and one writer serves both.
    #[cfg(feature = "session-reconnect")]
    fn return_to_offer(&self) {
        self.install_negotiated(self.offered_extensions());
    }

    /// R2772 — REBUILD this acceptor's negotiated state from the cookie the
    /// peer echoed on OpenSyn, which is what makes the cookie a carrier
    /// rather than a receipt.
    ///
    /// The mirror of [`Self::accept_cookie_state`], and upstream's
    /// `io/zenoh-transport/src/unicast/establishment/accept.rs` @
    /// `// Rebuild the state from the cookie`.
    ///
    /// ⚠ RESTORING AN OUTCOME IS NOT STAGING AN OFFER. The `set_*_offer`
    /// setters carry staging policy because they run BEFORE negotiation; the
    /// value here has already been through it, so re-applying the policy would
    /// apply the rule twice — and because qos and lowlatency exclude each
    /// other, restoring both through them is not expressible in EITHER order.
    /// `install_negotiated` is the direct writer, and R2774 made it the only
    /// one for this set.
    ///
    /// Returns `false` when there is no cookie to read or it does not verify —
    /// the caller runs only on an ADMITTED OpenSyn, so
    /// [`crate::session_actions::SessionLinkActions::cookie_valid`] has already
    /// accepted these bytes and a failure here would be this code disagreeing
    /// with itself.
    // Called by `Self::admit_open_syn` alone, in the builds it compiles in.
    #[cfg(all(
        feature = "codec-open-body",
        feature = "session-unicast-accept",
        feature = "accept-cookie",
        any(
            wz_frame_admission,
            all(test, feature = "alloc", not(feature = "session-slot"))
        )
    ))]
    pub(crate) fn restore_accept_state_from_cookie(&self) -> bool {
        let echoed = match self.fact_inbound_opensyn_cookie(|s| s.clone()) {
            Some(c) => c,
            None => return false,
        };
        let carried = match crate::accept_cookie::decode_accept_cookie(
            self.params.cookie_signing_key.signing_key(),
            &echoed,
        ) {
            Ok(c) => c,
            Err(_) => return false,
        };
        // R2782 — the HEAD first, then the extensions: both are this
        // handshake's outcome, and the head is what the RX SN seed that
        // follows the restore reads.
        self.install_accept_head(Some(&carried));
        self.install_negotiated(carried.negotiated);
        // R2783 — and the multilink state, outside the group because it is
        // the cookie's one variable-width member.
        #[cfg(feature = "transport-multilink")]
        self.restore_multilink_accept_state(&carried.multilink);
        true
    }

    /// R2782 — write the cookie HEAD's slots, all of them, from one value:
    /// `None` releases them after InitAck, `Some` puts back what the echoed
    /// cookie carried at OpenSyn.
    ///
    /// Upstream's cookie head is `zid`, `whatami`, `resolution` and
    /// `batch_size` —
    /// `io/zenoh-transport/src/unicast/establishment/cookie.rs` @ `pub(crate) zid: ZenohIdProto,`
    /// — and its acceptor holds none of them between InitAck and OpenSyn: the
    /// state `send_init_ack` consumed is gone, and `recv_open_syn` rebuilds
    /// from the cookie. wz keeps those four facts in four slots, one of them
    /// twice: the peer's zid is both the accept-side `inbound_peer_zid` and
    /// the role-agnostic routing `remote_peer_zid`, and both are the same
    /// value off the same InitSyn, so both go and both come back.
    ///
    /// The caps come back through the same decoder the InitSyn went through:
    /// the cookie holds the peer's advertisement as the byte it sent
    /// (`sn_res_byte`) and its batch size, and `from_init_body` on those is
    /// the value the slot held. The reopen reset clears these slots too, for
    /// every role; this writer is the accept boundary's alone, which is why
    /// it is gated as that boundary is.
    #[cfg(all(
        feature = "session-unicast-accept",
        feature = "accept-cookie",
        any(feature = "codec-init-body", feature = "codec-open-body")
    ))]
    fn install_accept_head(&self, head: Option<&crate::accept_cookie::AcceptCookieState>) {
        let zid = head.map(|h| h.peer_zid);
        let whatami = head.map(|h| h.peer_whatami);
        let caps = head.map(|h| PeerInitCaps::from_init_body(Some(h.sn_res), Some(h.batch_size)));
        self.with_facts(|f| {
            f.handshake.inbound_peer_zid = zid;
            f.handshake.remote_peer_zid = zid;
            f.handshake.peer_whatami = whatami;
            // The node the cookie names is answered by its statement again, as at its InitSyn;
            // a release lets go of it with the zid.
            #[cfg(feature = "link-settings")]
            let caps = match caps {
                Some(caps) => Some(f.handshake.answer_node(caps)),
                None => {
                    f.handshake.answered_node = None;
                    None
                }
            };
            self.write_peer_init_caps(&mut f.handshake.inbound_peer_init_caps, caps);
        });
    }

    /// R3b — run `f` against the auth dispatch under its mutex. The recv-stage
    /// driver (`drive::dispatch_datagram`) calls this to feed a
    /// parsed handshake frame's ext chain into the matching demux stage; the
    /// mutex detail stays here while the per-event stage routing stays at the
    /// drive seam (beside the existing per-event admission match).
    #[cfg(feature = "session-extauth")]
    pub fn with_auth<U>(&self, f: impl FnOnce(&mut AuthDispatch) -> U) -> U {
        R::with_mutex_mut(&self.auth, f)
    }

    /// R2566 — record the principal the accept handshake just authenticated.
    ///
    /// Called with the OUTPUT of
    /// [`AuthDispatch::accept_recv_open_syn`](crate::auth_dispatch::AuthDispatch::accept_recv_open_syn),
    /// including its `None`: a stage that authenticated nobody must CLEAR any
    /// earlier value rather than leave it standing, which is why this takes an
    /// `Option` and assigns instead of taking a value and setting.
    #[cfg(feature = "session-extauth")]
    pub fn set_peer_auth_id(&self, id: Option<crate::auth_dispatch::AuthIdentity>) {
        self.fact_peer_auth_id(|slot| *slot = id);
    }

    /// The principal this session's peer authenticated as, if any — what an ACL
    /// username subject reads. `None` when no method named one (an unauthenticated
    /// session, or a pubkey-only one, which proves key possession and not a name).
    #[cfg(feature = "session-extauth")]
    pub fn peer_auth_id(&self) -> Option<crate::auth_dispatch::AuthIdentity> {
        self.fact_peer_auth_id(|slot| slot.clone())
    }

    /// The name this session's peer authenticated as, for an ACL `usernames` subject: the one
    /// reading of it every interceptor context and every router face goes through, so they
    /// cannot drift. The bytes-to-name decision is
    /// `AuthIdentity::acl_username`'s.
    /// Without `session-extauth` no handshake can carry a name, and the answer is `None`. A name
    /// is held on the heap, so a build without `alloc` has no such reading.
    #[cfg(feature = "alloc")]
    pub fn peer_acl_username(&self) -> Option<String> {
        #[cfg(feature = "session-extauth")]
        {
            self.peer_auth_id()
                .and_then(|id| id.acl_username().map(String::from))
        }
        #[cfg(not(feature = "session-extauth"))]
        {
            None
        }
    }

    /// Whether the zid this session's peer CLAIMED is the zid the key it PROVED
    /// INSIDE A SECURE CHANNEL names (decisions D1 and D9 of
    /// `docs/session-lifecycle-intent.md`).
    ///
    /// The one credential is the key of the link's peer certificate, as the link
    /// reports it on every profile
    /// ([`crate::link::BoxedLinkDriver::peer_credential_zid`]), copied where the link was
    /// placed ([`crate::link_facts::FactWords`]): the TLS or QUIC
    /// handshake (or the fixed-memory profile's channel) made the peer sign its
    /// transcript with it, and the same
    /// handshake derived the keys that protect every later frame, so the peer
    /// that proved the key is the peer that sent what follows. The key the
    /// public-key authentication stage proves is NOT read. It proves possession
    /// during the handshake and binds nothing after it; on a plain TCP link an
    /// on-path party can let the handshake complete and then insert a frame, and
    /// the session would still report a verified peer. With no secure channel the
    /// answer is `false`: a zid nothing proved is only a claim.
    ///
    /// The claim is copied out before the link's facts are read, so no two of
    /// this session's locks are ever held together here.
    pub fn peer_identity_verified(&self) -> bool {
        use crate::credential_identity::{zid_is_bound, CREDENTIAL_ZID_BYTES};
        let claimed = self.fact_remote_peer_zid(|slot| {
            slot.as_deref()
                .filter(|zid| zid.len() <= CREDENTIAL_ZID_BYTES)
                .map(|zid| {
                    let mut bytes = [0u8; CREDENTIAL_ZID_BYTES];
                    for (to, from) in bytes.iter_mut().zip(zid) {
                        *to = *from;
                    }
                    (bytes, zid.len())
                })
        });
        let Some((bytes, len)) = claimed else {
            return false;
        };
        // The key the link's peer proved, as the link's placement copied it.
        self.link
            .tx
            .facts()
            .peer_credential_zid()
            .is_some_and(|zid| zid_is_bound(bytes.get(..len).unwrap_or_default(), &zid))
    }

    /// R3b — run the auth dispatch's send stage for `role` and install the
    /// resulting auth ext (id [`AUTH_EXT_ID`](crate::extauth::AUTH_EXT_ID)) into
    /// that role's ext chain, IDEMPOTENTLY: any prior auth ext is dropped first
    /// so a re-handshake's re-send never duplicates it (the slots persist across
    /// `reset_for_reopen`). `None` (no method contributes) just clears any stale
    /// auth ext. The shipped methods' send stages are infallible; a fallible
    /// future method's failure would surface on the peer's recv-stage reject,
    /// not here, so a send-stage error is swallowed (no auth ext emitted).
    ///
    /// Gated on the UNION of its four send-action callers (each pairs a body
    /// codec with a role), so a `session-extauth`-only subset that compiles no
    /// send action does not carry it as dead code under `-D warnings`.
    #[cfg(all(
        feature = "session-extauth",
        any(feature = "codec-init-body", feature = "codec-open-body"),
        any(feature = "session-unicast-open", feature = "session-unicast-accept")
    ))]
    fn stage_auth_send(
        &self,
        role: ExtChainRole,
        produce: impl FnOnce(
            &mut AuthDispatch,
        ) -> Result<Option<ExtEntryOwned>, crate::auth_dispatch::AuthError>,
    ) {
        let ext = R::with_mutex_mut(&self.auth, produce).ok().flatten();
        R::with_mutex_mut(self.ext_chain_slot(role), |chain| {
            crate::ext_chain::stage(chain, crate::ext_chain::StagedExt::Auth, ext);
        });
    }

    // ─────────────── R311y205 transport-multilink (IMPL-2b-ii) ───────────────

    /// Install the 0x4 Z_EXT_MULTILINK establishment dispatch, injected by the AP
    /// layer at session bring-up when `max_links > 1` (the
    /// [`Self::install_auth_dispatch`] discipline). Its presence is the
    /// "this session negotiates multilink" switch: an installed dispatch makes the
    /// four send sites emit the 0x4 ext and the recv seam consume it; without it
    /// the handshake is byte-identical to a non-multilink open. The concrete
    /// ephemeral-pubkey method is std-only (`rsa`), so it is built in the AP crate
    /// and handed in through the rsa-free [`MultiLinkDispatch`](crate::extmultilink::MultiLinkDispatch).
    #[cfg(feature = "transport-multilink")]
    pub fn install_multilink_dispatch(&self, dispatch: crate::extmultilink::MultiLinkDispatch) {
        self.fact_multilink(|slot| *slot = Some(dispatch));
    }

    // R2783 — `refresh_multilink_challenge_nonce`, the out-of-band install the
    // AP accept seam used to call once per bundle, is gone: the 0x4 method's
    // challenge is drawn at InitAck (`draw_multilink_challenge`), as the auth
    // methods' have been since R2779, because the release after InitAck now
    // drops it and a once-per-bundle draw would leave a second handshake none.

    /// Run `f` against the installed multilink dispatch (the recv-stage driver at
    /// `drive::dispatch_datagram` feeds a parsed handshake frame's ext
    /// chain into the matching 0x4 demux stage, beside the auth demux).
    /// `None` when no dispatch is installed (max_links=1) — the peer's 0x4 ext, if
    /// any, is then ignored (this node did not negotiate multilink).
    #[cfg(feature = "transport-multilink")]
    pub fn with_multilink<U>(
        &self,
        f: impl FnOnce(&mut crate::extmultilink::MultiLinkDispatch) -> U,
    ) -> Option<U> {
        self.fact_multilink(|slot| slot.as_mut().map(f))
    }

    /// Latch the peer's captured ephemeral multilink pubkey (encoded ZPublicKey
    /// bytes) out of the installed dispatch into [`SessionFacts::multilink_pubkey`]
    /// — the session-identity slot the aggregation join gate compares against.
    /// Called from the recv seam after each 0x4 demux stage; idempotent (the
    /// dispatch surfaces the key only once the capturing stage has run, and the
    /// same key re-latches identically).
    #[cfg(feature = "transport-multilink")]
    pub fn capture_multilink_pubkey(&self) {
        let captured =
            self.fact_multilink(|slot| slot.as_ref().and_then(|d| d.captured_peer_pubkey()));
        if let Some(bytes) = captured {
            self.fact_multilink_pubkey(|slot| *slot = Some(bytes));
        }
    }

    /// R2783 — let go of this handshake's multilink state after InitAck: the
    /// dispatch's challenge and captured key (the cookie carries them now),
    /// and the key already latched for the aggregation join, which the
    /// OpenSyn stage latches again from the restored key.
    #[cfg(all(
        feature = "transport-multilink",
        feature = "codec-init-body",
        feature = "session-unicast-accept",
        feature = "accept-cookie"
    ))]
    fn release_multilink_accept_state(&self) {
        self.fact_multilink(|slot| {
            if let Some(d) = slot.as_mut() {
                d.release_accept_state();
            }
        });
        self.fact_multilink_pubkey(|slot| *slot = None);
    }

    /// R2783 — put back the multilink state the echoed cookie carried, before
    /// the OpenSyn's 0x4 stage checks against it. A key that does not read
    /// back leaves no challenge outstanding, so that stage refuses the
    /// handshake rather than skipping the check.
    #[cfg(all(
        feature = "transport-multilink",
        feature = "codec-open-body",
        feature = "session-unicast-accept",
        feature = "accept-cookie",
        any(
            wz_frame_admission,
            all(test, feature = "alloc", not(feature = "session-slot"))
        )
    ))]
    fn restore_multilink_accept_state(&self, carried: &crate::accept_cookie::MultilinkAcceptState) {
        self.fact_multilink(|slot| {
            if let Some(d) = slot.as_mut() {
                let carried = carried.0.as_ref().map(|(c, k)| (*c, k.as_slice()));
                // The refusal is the OpenSyn stage's to report: a failed
                // restore leaves no challenge, and that stage says so.
                let _ = d.restore_accept_state(carried);
            }
        });
    }

    /// The peer's captured ephemeral multilink pubkey (encoded ZPublicKey bytes),
    /// or `None` before the 0x4 handshake latched it (or on a non-multilink
    /// session). The join gate's config-equality key.
    #[cfg(feature = "transport-multilink")]
    pub fn multilink_pubkey(&self) -> Option<Vec<u8>> {
        self.fact_multilink_pubkey(|slot| slot.clone())
    }

    /// Whether this link ran the multilink extension with its peer: the peer's key is latched
    /// ([`Self::multilink_pubkey`]), read without copying it.
    #[cfg(feature = "transport-multilink")]
    pub fn multilink_negotiated(&self) -> bool {
        self.fact_multilink_pubkey(|slot| slot.is_some())
    }

    /// R2943 — write this link's DECLARED reliability class, the egress twin of
    /// [`Self::set_link_priority_range`]: the negotiation's outcome is what
    /// writes it (`settle_qos_link`), and `None` returns the link to its
    /// intrinsic class. `TxRoute::select_link` reads the pair through
    /// `LinkState::reliability`.
    #[cfg(feature = "transport-multilink")]
    pub fn set_link_reliability(&self, declared: Option<crate::reliability::Reliability>) {
        self.link.class.set_reliability(declared);
    }

    /// R311y217 — set this binding's link QoS-priority band at bring-up (before
    /// the drive loop spins), through the shared `R::Shared<LinkState>` handle —
    /// the [`Self::set_link_reliability`] slot discipline. Read by
    /// `TxRoute::select_link` to pin each `(priority, reliability)` conduit to one
    /// link. `None` clears the band (reliability-only, partial-tier candidate).
    #[cfg(all(feature = "transport-multilink", feature = "transport-qos"))]
    pub fn set_link_priority_range(&self, range: Option<LinkPriorityRange>) {
        self.link.class.set_band(range);
    }

    /// Run the multilink dispatch's send stage for `role` and install the
    /// resulting 0x4 [`Z_EXT_MULTILINK`](crate::extmultilink::MULTILINK_EXT_ID)
    /// ext into that role's ext chain, IDEMPOTENTLY (a re-handshake never
    /// duplicates it) — the 0x4 twin of [`Self::stage_auth_send`]. NO dispatch
    /// installed (max_links=1) ⇒ no 0x4 ext staged, so the handshake stays
    /// byte-identical to a non-multilink open.
    #[cfg(all(
        feature = "transport-multilink",
        any(feature = "codec-init-body", feature = "codec-open-body"),
        any(feature = "session-unicast-open", feature = "session-unicast-accept")
    ))]
    fn stage_multilink_send(
        &self,
        role: ExtChainRole,
        produce: impl FnOnce(
            &mut crate::extmultilink::MultiLinkDispatch,
        ) -> Result<Option<ExtEntryOwned>, crate::auth_dispatch::AuthError>,
    ) {
        let ext = self.fact_multilink(|slot| slot.as_mut().and_then(|d| produce(d).ok().flatten()));
        R::with_mutex_mut(self.ext_chain_slot(role), |chain| {
            crate::ext_chain::stage(chain, crate::ext_chain::StagedExt::Multilink, ext);
        });
    }

    // ─────────── R311y205 transport-multilink aggregation (IMPL-2b-iii) ──────

    /// Register the FIRST physical link of a session that is about to aggregate —
    /// idempotent: pushes `link` into the (previously empty) shared set so
    /// `TxRoute::select_link` can route across it once a second link joins. Called
    /// at the multilink JOIN when link 2 arrives (link 1 was driving single-link
    /// with an empty set until then). A no-op if the set already holds links.
    #[cfg(feature = "transport-multilink")]
    pub fn register_first_link(&self, link: R::Shared<LinkState<R>>) {
        let mut links = self
            .links
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if links.is_empty() {
            links.push(link);
        }
    }

    /// Attach a SECOND+ link's [`LinkState`] to this shared core's aggregation
    /// set. The [`PubkeyBound`] witness — constructible ONLY by
    /// [`Self::authorize_link`]'s config-equality check — proves the link
    /// presented the SAME ephemeral multilink pubkey, so a mismatched /
    /// unauthenticated link is unrepresentable as an `add_link` argument (the
    /// illegal-state-unrepresentable gate). Returns the new live link count.
    #[cfg(feature = "transport-multilink")]
    pub fn add_link(&self, link: R::Shared<LinkState<R>>, _bound: PubkeyBound) -> usize {
        // R2825 (`transport-stats`) — from here this link records through THIS
        // core, so it is opened in this core's partition and its slot rewritten
        // to point there; the slot it had indexed the joining session's own
        // partition, which this aggregate never reports. A link whose driver
        // names no endpoints keeps no slot, as at open.
        #[cfg(feature = "transport-stats")]
        {
            let ends = link
                .tx
                .with_ends(|ends| ends.and_then(|ends| ends.endpoints().ok()));
            let slot = ends.map(|ends| {
                self.tx.metrics(|metrics| {
                    metrics.open_link(crate::stats_registry::LinkLabels::new(&ends.src, &ends.dst))
                })
            });
            link.tx.set_stats_slot(slot);
        }
        let mut links = self
            .links
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        links.push(link);
        links.len()
    }

    /// Config-equality gate: authorize a second link IFF its captured ephemeral
    /// multilink pubkey is byte-equal to this session's bound pubkey
    /// ([`SessionFacts::multilink_pubkey`]) — the wz analogue of zenoh's
    /// `init_existing_transport_unicast` pubkey check. `Some(PubkeyBound)` (the
    /// [`Self::add_link`] witness) on match; `None` on mismatch (the caller then
    /// closes the link INVALID) or when no pubkey is bound yet.
    #[cfg(feature = "transport-multilink")]
    pub fn authorize_link(&self, candidate_pubkey: &[u8]) -> Option<PubkeyBound> {
        let bound = self.fact_multilink_pubkey(|slot| slot.clone());
        match bound {
            Some(b) if b.as_slice() == candidate_pubkey => Some(PubkeyBound(())),
            _ => None,
        }
    }

    /// Remove a link from the aggregation set on its loss / close (`del_link`),
    /// matched by pointer identity of the shared `LinkState`. Returns the number
    /// of links REMAINING — the whole-session teardown fires only when this hits
    /// `0` (the session survives while ≥1 link is in the set).
    #[cfg(feature = "transport-multilink")]
    pub fn del_link(&self, link: &R::Shared<LinkState<R>>) -> usize {
        // R2825 (`transport-stats`) — a link leaving the aggregate closes in the
        // partition it recorded into: its counts fold into the transport, as
        // upstream's `remove_link` folds them.
        #[cfg(feature = "transport-stats")]
        if let Some(slot) = link.tx.take_stats_slot() {
            self.tx.metrics(|metrics| metrics.close_link(slot));
        }
        // ARCHITECTURE section 9.1 -- the batch frames open in this link's
        // slots move to the heap stage before the link leaves the set.
        #[cfg(all(feature = "transport-batching", feature = "transport-tx-lend"))]
        self.move_lent_batches_off(&link.tx);
        // The departing link's loop may still be parked on this session; the
        // loops that stay park again when they are woken.
        self.out_of_band.wake_parked();
        let target: *const LinkState<R> = &**link;
        let mut links = self
            .links
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        links.retain(|l| {
            let p: *const LinkState<R> = &**l;
            !core::ptr::eq(p, target)
        });
        links.len()
    }

    /// Total links in the aggregation set (alive or not). `0` for a single-link
    /// (non-aggregating) session. The multilink join's `max_links` room check
    /// reads this.
    #[cfg(feature = "transport-multilink")]
    pub fn link_count(&self) -> usize {
        self.links
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len()
    }

    /// The number of links currently ALIVE (`transport_available`). The session-
    /// send gate is `> 0` (the OR over links) — a session with an empty or all-
    /// dead set is down. Distinct from [`Self::link_count`] (which counts dead
    /// links too, e.g. a link mid-teardown before `del_link`).
    #[cfg(feature = "transport-multilink")]
    pub fn live_link_count(&self) -> usize {
        self.links
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .filter(|l| l.tx.transport_available.is_open())
            .count()
    }

    /// The session-level send gate: is ANY link able to carry a data send? For an
    /// AGGREGATING session it is the OR over the link set's `transport_available`
    /// (the session is up while ≥1 link is live — a dead link fails over); for a
    /// SINGLE-link session (empty set) it is this binding's own `self.link` F2
    /// gate, byte-identical to the pre-multilink behavior. Read on the data send
    /// hot path ([`Self::dispatch_network_message_at`]) — gated on the SAME codec
    /// union as its sole caller so a minimal subset build (no data-send codec)
    /// does not carry it as dead code under `-D warnings`.
    #[cfg(all(feature = "transport-multilink", wz_data_send))]
    fn session_send_available(&self) -> bool {
        if self.link_count() > 0 {
            return self.live_link_count() > 0;
        }
        self.link.tx.transport_available.is_open()
    }

    /// Non-multilink builds have no aggregation set — the send gate is always this
    /// binding's own link F2 gate. Same codec-union gate as the multilink variant.
    #[cfg(all(not(feature = "transport-multilink"), wz_data_send))]
    #[inline]
    fn session_send_available(&self) -> bool {
        self.link.tx.transport_available.is_open()
    }

    /// The number of 0x4 Z_EXT_MULTILINK entries staged across this session's four
    /// establishment ext chains — the byte-level "did this handshake negotiate
    /// multilink?" probe. `0` for a non-multilink (max_links=1) open, whose
    /// handshake is byte-identical to today (no dispatch installed ⇒
    /// `Self::stage_multilink_send` stages nothing); `> 0` once a multilink send
    /// stage has run. Reads only the staged chains, no wire capture.
    #[cfg(all(feature = "transport-multilink", wz_ext_chains))]
    pub fn staged_multilink_ext_count(&self) -> usize {
        let count_in = |slot: &R::Mutex<ExtChainBuf>| {
            R::with_mutex_mut(slot, |chain| {
                chain
                    .iter()
                    .filter(|e| e.ext_id() == crate::extmultilink::MULTILINK_EXT_ID)
                    .count()
            })
        };
        count_in(&self.init_syn_ext)
            .saturating_add(count_in(&self.init_ack_ext))
            .saturating_add(count_in(&self.open_syn_ext))
            .saturating_add(count_in(&self.open_ack_ext))
    }

    /// Emit a LINK-ONLY close (`FLAG_T_CLOSE_S` = 0) on THIS binding's link with
    /// `reason` — the aggregation-reject path. S=0 tells the peer to drop just
    /// THIS physical link while the logical session survives on its others (zenoh
    /// `close` with S unset).
    ///
    /// R311y839 — this is the UNCONDITIONAL S=0 emit, and it stays a separate
    /// method from [`Self::send_close_with_reason`] even though that one now
    /// derives the same flag. The reject fires on a link that is being refused
    /// entry to the set, so `close_scope_is_session` would read a count this link
    /// is not in and answer for the wrong session. (Until R311y839 the contrast
    /// this doc drew was with a hard-coded `S=1`; that literal is gone.)
    ///
    /// The reject reasons are zenoh's close-reason wire
    /// codes (`CLOSE_REASON_MAX_LINKS` / `CLOSE_REASON_INVALID`), which are
    /// the [`CloseReason`] discriminants, so the frame is cross-impl faithful.
    /// Emitted on the REJECTED link's own (throwaway) actions before it is
    /// dropped.
    #[cfg(all(feature = "transport-multilink", feature = "codec-close"))]
    pub fn send_link_close(&self, reason: u8) {
        let bytes = crate::handshake_encode::encode_close(reason, /*session=*/ false);
        self.route()
            .send_unframed(&bytes, crate::transport_tx::Unframed::Close);
    }

    /// R311y839 — the SCOPE a teardown on THIS link should announce: `true` for a
    /// whole-session close (`FLAG_T_CLOSE_S` set), `false` when the session keeps
    /// running on links this one is not.
    ///
    /// R2389 — the answer is TWO questions, asked in order, and the first is
    /// the PHASE. Before `Established` there is no session to delete, so an
    /// establishment reject is a LINK close whatever the link set says. zenoh
    /// takes the same order structurally rather than by convention: its
    /// establishment rejects never reach a transport at all, because both roles
    /// fail through the same `step!` macro into `link.close(reason)`
    /// (`unicast/establishment/open.rs:646`, `accept.rs:717`), and that function
    /// builds `Close { reason, session: false }` (`unicast/link.rs:103-114`).
    ///
    /// zenoh-pico cannot arbitrate this half — on an establishment reject it
    /// clears the message and returns the error (`unicast/transport.c:150-152`)
    /// while its caller frees the link (`transport/manager.c:52-55`), sending no
    /// Close at all — so zenoh is the only upstream that puts a byte here and the
    /// answer is unanimous by default. That is exactly why this clause is
    /// decidable where the one below is not: the disagreement recorded there is
    /// between two ESTABLISHED-phase closes, and only one reference speaks before
    /// Established.
    ///
    /// The gap was reachable and destructive rather than latent: a SECOND link
    /// dialled to an already-aggregated peer runs its handshake on a throwaway
    /// `SessionCore` whose link set is empty, so `link_count()` alone answered
    /// "session" for it. zenoh's acceptor adds that link to the EXISTING
    /// transport when its own side completes, so a wz initiator failing after
    /// that (an `open_ack.timeout`, say) announced S=1 on a socket the peer had
    /// already aggregated — and the peer `delete()`s the whole transport,
    /// including the healthy links. Same class as the defect below, in the phase
    /// before it.
    ///
    /// Both Close emit sites route through here rather than through a literal,
    /// because the answer is a property of the LINK SET at emit time and neither
    /// site can see it otherwise. The teardown they serve is per-link by
    /// construction — the FSM's `Closing` fires on the drive loop of one link and
    /// its sibling `release_link` action removes exactly that link
    /// (`del_link(&a.link)`) — so before this method the announcement contradicted
    /// the action beside it: wz told the peer to delete the whole transport and
    /// then went on sending over the links it still held. zenoh's receiver acts on
    /// the difference (`delete()` vs `del_link(link)`,
    /// `io/zenoh-transport/src/unicast/universal/rx.rs` @
    /// `let _ = c_transport.del_link(c_link).await;`).
    ///
    /// The count is read BEFORE `release_link` runs, so this link is still in the
    /// set: `>= 2` means others survive it. `link_count()` is `0` for a session
    /// that never aggregated (the set is populated by `register_first_link` at
    /// join time), and `1` once this is the only member left, so both of those are
    /// the same answer — closing the only link IS closing the session.
    ///
    /// The single-link byte therefore does not move, and that is deliberate: the
    /// two references DISAGREE there and both are reachable. zenoh sends S=0 from
    /// every unicast site including the user-triggered whole-transport close
    /// (`unicast/universal/transport.rs:383-403`, whose comment records that S
    /// "should always be true for user-triggered close" and chooses `false` for
    /// multilink safety), while zenoh-pico's live lease-expiry close passes
    /// `link_only = false` and SETS the bit (`src/transport/unicast/lease.c:99` ->
    /// `_z_unicast_transport_close`, `transport.c:322-324`). Neither receiver can
    /// tell: zenoh's `del_link` on the last link closes the transport anyway
    /// (`universal/transport.rs:172-196`) and zenoh-pico never reads the bit at
    /// all (`src/transport/unicast/rx.c:309-316`). Only the multilink case changes
    /// an outcome, and there the answer is unanimous.
    #[cfg(feature = "codec-close")]
    fn close_scope_is_session(&self) -> bool {
        // zenoh's transport writes every Close link-scoped, its user's close of an established
        // session too (`io/zenoh-transport/src/unicast/universal/transport.rs` @
        // `async fn close(&self, reason: u8) -> ZResult<()> {`): its peer deletes the link, and
        // with the last one the transport, telling the link's going.
        if cfg!(feature = "close-scope-link") {
            return false;
        }
        // R2389 — PHASE first. A Close is sent on `Closing`'s entry, after the machine has left
        // `Established`, so the question is whether this transport reached a session at all
        // ([`EstablishPhase`]): the whole of establishment — and the re-dial window of a
        // reconnect — answers LINK, which is zenoh's `link.close`.
        if !self.handshake_completed() {
            return false;
        }
        #[cfg(feature = "transport-multilink")]
        {
            self.link_count() <= 1
        }
        #[cfg(not(feature = "transport-multilink"))]
        {
            // No aggregation set exists, so a link is always the whole session.
            true
        }
    }

    /// transport-lowlatency — the AP layer's "this deploy offers lowlatency
    /// toward this peer" config, set once at session bring-up BEFORE the
    /// handshake drives (the wz analogue of zenoh
    /// `TransportManager::config.unicast.is_lowlatency` seeding the per-link
    /// establishment state). Seeds [`Self::is_lowlatency`]; the peer's offer is
    /// ANDed in by [`Self::negotiate_lowlatency_against_peer`].
    ///
    /// R311y216 — exclusivity guard, the reciprocal of [`Self::set_qos_offer`]'s
    /// (zenoh `manager.rs:264`: `'qos' and 'lowlatency' options are incompatible`,
    /// a SYMMETRIC and TOTAL check that bails whenever both are set, regardless of
    /// order). When a QoS offer is already staged, the lowlatency offer is REFUSED
    /// (`is_lowlatency` stays false, QoS wins) — the mirror of `set_qos_offer`
    /// refusing under a staged lowlatency. Together the two guards make the
    /// both-on state unrepresentable in EITHER staging order (first-staged wins),
    /// closing the y215 asymmetry where only `set_qos_offer` guarded. Returns
    /// `true` iff the offer was applied (a config validator can escalate on
    /// `false`); the `*_with_lowlatency` entrypoints stage only lowlatency on
    /// fresh actions, so the guard never fires there.
    ///
    /// R2774 — the guard reads the OFFER, not `is_qos()`. The two agree before
    /// a handshake; after one, `is_qos()` is the outcome, and a QoS offer the
    /// peer declined would have let this lowlatency offer through beside it.
    /// The incompatibility is between OPTIONS, as upstream's check is.
    #[cfg(feature = "transport-lowlatency")]
    pub fn set_lowlatency_offer(&self, offer: bool) -> bool {
        use crate::transport_mode::TransportMode;
        if !self.fact_offer(|o| o.stage_mode(TransportMode::LowLatency, offer)) {
            return false;
        }
        self.fact_is_lowlatency(|s| *s = offer);
        true
    }

    /// transport-lowlatency — AND the peer's InitSyn / InitAck lowlatency offer
    /// into the local capability: zenoh
    /// `state.is_lowlatency &= other_ext.is_some()`
    /// (`establishment/ext/lowlatency.rs:78`). Called from the establishment
    /// demux (`drive::dispatch_datagram`) on every inbound Init
    /// frame, so the result is `local_offer && peer_offer`. The acceptor's merge
    /// lands on InitSyn arrival BEFORE it emits its InitAck (so the reflect is
    /// "still true after the AND"); the initiator's lands on InitAck arrival,
    /// finalizing the capability (zenoh finalizes lowlatency at the Init
    /// exchange — OpenSyn / OpenAck carry nothing).
    #[cfg(feature = "transport-lowlatency")]
    pub fn negotiate_lowlatency_against_peer(&self, peer_offered: bool) {
        self.fact_is_lowlatency(|s| *s &= peer_offered);
    }

    /// R311y578 — cap this session's protocol patch level at the peer's
    /// announcement, the `min()` zenoh-pico writes as
    ///
    /// ```c
    /// if (iam._body._init._patch > tmsg._body._init._patch) {
    ///     iam._body._init._patch = tmsg._body._init._patch;
    /// }
    /// ```
    ///
    /// (`src/transport/unicast/transport.c:237-241`). Called from the
    /// establishment demux on every admitted Init frame, so the acceptor
    /// caps on InitSyn and the initiator on InitAck — the same both-sides
    /// shape as the lowlatency / compression merges above. Monotonically
    /// non-increasing, so a second Init cannot raise a level a first one
    /// lowered.
    pub fn negotiate_patch_against_peer(&self, peer_patch: u8) {
        self.fact_negotiated_patch(|s| Self::lower_patch_to(s, peer_patch));
    }

    /// The cap [`Self::negotiate_patch_against_peer`] applies, on the slot as the caller holds it.
    fn lower_patch_to(slot: &mut Option<u8>, peer_patch: u8) {
        // The first Init starts from wz's OWN announcement (R121f1 puts
        // `_Z_CURRENT_PATCH` on every Init wz sends), matching
        // zenoh-pico's `iam._patch` starting at its current level; a
        // later Init can only lower it further.
        let local = slot.unwrap_or(crate::extpatch::CURRENT_PATCH);
        *slot = Some(crate::extpatch::negotiate_patch(local, peer_patch));
    }

    /// The Init `init` the session's step admitted, recorded with what its extension chain
    /// answered, under one hold of the facts: its own facts (`Self::record_init`, as
    /// [`Self::admit_init`] records them), the peer's region identity
    /// ([`Self::admit_read_peer_region`]) and the patch level capped at the peer's `peer_patch`
    /// ([`Self::negotiate_patch_against_peer`]). A region that does not read refuses the Init
    /// (`false`) before anything of it is recorded, so a refused Init writes no fact, no region and
    /// no patch; a session that does not read the regions ([`Self::reads_handshake_regions`])
    /// takes none and refuses none.
    ///
    /// One hold where the Init's facts and its extensions took one each: what a reader of the facts
    /// finds is the session before the Init or after the whole of it, never its facts without its
    /// patch, and nothing it reads between the two holds was read by the admission, which judged
    /// the region off the chain before either.
    // Called from the admission of a frame walk alone (`drive::decide_admitted`) and by the
    // bundle's tests, in the builds those compile in.
    #[cfg(all(
        feature = "codec-init-body",
        any(
            feature = "alloc",
            all(feature = "codec-frame", feature = "session-slot")
        ),
        any(
            wz_frame_admission,
            all(test, feature = "alloc", not(feature = "session-slot"))
        )
    ))]
    pub(crate) fn admit_init_with(
        &self,
        init: &crate::inbound::InitFacts<'_>,
        region: Result<Option<crate::extregion::RegionName>, crate::extregion::RegionNameError>,
        peer_patch: u8,
    ) -> bool {
        let region = if self.reads_handshake_regions() {
            let Ok(region) = region else {
                return false;
            };
            region
        } else {
            None
        };
        self.with_facts(|f| {
            self.record_init(f, init);
            f.handshake.peer_region = region;
            Self::lower_patch_to(&mut f.handshake.negotiated_patch, peer_patch);
        });
        true
    }

    /// Whether this session reads the region extensions of its handshake: in a build with
    /// `handshake-regions`, where its link says so (`LinkRxConf::handshake_regions`). A session
    /// that does not takes no region and no bound off the peer, refuses none it cannot read, and
    /// decides none of its own, as zenoh-pico's transport, which has neither.
    pub fn reads_handshake_regions(&self) -> bool {
        cfg!(feature = "handshake-regions") && self.params.link_rx.handshake_regions
    }

    /// The rules this session judges its peers' extension chains by, as its link states them
    /// (`LinkRxConf::chain_rules`).
    pub fn chain_rules(&self) -> crate::ext_admit::ChainRules {
        self.params.link_rx.chain_rules
    }

    /// This node's region identity, `None` when it has none: the one the session was opened with
    /// ([`SessionInitParams::region`]).
    pub fn local_region(&self) -> Option<&crate::extregion::RegionName> {
        self.params.region.as_ref()
    }

    /// The PEER's region identity as announced on its Init, `None` when it
    /// announced none or no Init has been admitted yet.
    pub fn peer_region(&self) -> Option<crate::extregion::RegionName> {
        self.fact_peer_region(|s| s.clone())
    }

    /// R2858 — admit the peer's `0x7` REMOTE-BOUND off an admitted Open, and
    /// answer `false` for a present-but-invalid value, which must refuse the
    /// handshake: upstream's two receive arms `?` the `Bound::try_from` error
    /// out with `close::reason::GENERIC`
    /// (`io/zenoh-transport/src/unicast/establishment/accept.rs`
    /// @ `other_bound: match open_syn.ext_remote_bound {`). A refused value
    /// leaves the slot untouched.
    pub fn admit_peer_remote_bound(&self, extensions: &[ExtEntryOwned]) -> bool {
        self.admit_read_peer_remote_bound(crate::extbound::peer_remote_bound(extensions))
    }

    /// [`Self::admit_peer_remote_bound`] over the bound as the walk of the chain answered it
    /// (`crate::inbound::ExtChainRead::remote_bound`), held or read where its message lies. A
    /// session that does not read the regions ([`Self::reads_handshake_regions`]) takes none and
    /// refuses none.
    pub fn admit_read_peer_remote_bound(
        &self,
        bound: Result<Option<crate::extbound::Bound>, crate::extbound::InvalidBound>,
    ) -> bool {
        // A session that does not read the regions passes the entry over, whatever it holds.
        let bound = if self.reads_handshake_regions() {
            bound
        } else {
            Ok(None)
        };
        match bound {
            Ok(bound) => {
                self.fact_peer_remote_bound(|s| *s = bound);
                true
            }
            Err(_) => false,
        }
    }

    /// R2858 — the bound the peer announced on its Open, `None` for none.
    pub fn peer_remote_bound(&self) -> Option<crate::extbound::Bound> {
        self.fact_peer_remote_bound(|s| *s)
    }

    /// Whether this node and the remote of this link meet as the peer hat's two north-bound
    /// peers, which push what they declare to each other and end it with the `DeclareFinal` of
    /// the initial interest ([`crate::extbound::sends_initial_interest_final`]): read off the
    /// link, from this node's role, the role the handshake told it the remote has and the bound
    /// the remote announced on its Open. `None` while the remote's role has not arrived, which
    /// is not the same as a remote that is not a peer.
    ///
    /// The one reading of that rule over a link, so every engine that ends a new face's replay
    /// with the Final decides it alike.
    pub fn meets_remote_as_peer_hat(&self) -> Option<bool> {
        self.meets_as_peer_hat(&self.peer_facts())
    }

    /// [`Self::meets_remote_as_peer_hat`] of the peer's facts `peer`, read already.
    pub fn meets_as_peer_hat(&self, peer: &PeerFacts) -> Option<bool> {
        let remote = peer.whatami.and_then(crate::WhatAmI::from_wire)?;
        Some(crate::extbound::sends_initial_interest_final(
            self.params.whatami,
            remote,
            peer.remote_bound,
        ))
    }

    /// Item 751 — set how this node's south is partitioned. Every handshake this
    /// session runs after it announces, on its Open, the bound the partition
    /// gives the peer ([`Self::decide_local_remote_bound`]). The default is the
    /// `Auto` preset, which announces nothing.
    ///
    /// The node sets this on each session from the same partition its routing
    /// places faces by, so the two cannot place one remote differently.
    pub fn set_south_partition(&self, partition: crate::region_partition::SouthPartition) {
        self.fact_south_partition(|slot| *slot = partition);
    }

    /// Item 751 — decide the bound this session announces for its peer: the
    /// pin's `compute_transient_bound_of` over what the handshake has told it of
    /// the peer, its zid, role and region name, and the interfaces of this link
    /// (`zenoh/src/net/runtime/region.rs` @ `pub(crate) fn compute_transient_bound_of(`).
    ///
    /// The pin runs it as the bound callback while it builds each Open
    /// (`io/zenoh-transport/src/unicast/establishment/open.rs`
    /// @ `let ext_remote_bound = if let Some(callback) = self.ext_remote_bound.as_ref() {`,
    /// and the acceptor's twin in `accept.rs`), and an error out of it fails the
    /// handshake there. The drive loop calls this on the event that sends the
    /// Open, before the send: the InitAck for the initiator and the OpenSyn for
    /// the acceptor, by which point each fact it reads is known.
    ///
    /// The decision is stored, `None` included, and the Open stages whatever was
    /// stored last, so a session that reopens decides again rather than
    /// announcing the previous peer's bound.
    pub fn decide_local_remote_bound(
        &self,
    ) -> Result<Option<crate::extbound::Bound>, crate::region_partition::RegionError> {
        // A session that does not read the regions announces none, as zenoh-pico's Open.
        #[cfg(feature = "south-subregions")]
        let decided = if self.reads_handshake_regions() {
            self.place_by_south_partition()
        } else {
            Ok(None)
        };
        // Without subregions the one partition is `Auto`, whose rule places no remote, so
        // the decision is to announce none, whatever the peer told us.
        #[cfg(not(feature = "south-subregions"))]
        let decided: Result<
            Option<crate::extbound::Bound>,
            crate::region_partition::RegionError,
        > = Ok(None);
        self.fact_local_remote_bound(|slot| {
            *slot = decided.ok().flatten();
        });
        decided
    }

    /// The pin's `compute_transient_bound_of` over this session's south partition and
    /// what the handshake has told it of the peer (`decide_local_remote_bound`).
    #[cfg(feature = "south-subregions")]
    fn place_by_south_partition(
        &self,
    ) -> Result<Option<crate::extbound::Bound>, crate::region_partition::RegionError> {
        // The slot's own form, copied: the public `peer_zid` hands out a
        // vector, which this decision (run on every handshake) must not need.
        let zid = self.fact_remote_peer_zid(|slot| *slot);
        let whatami = self.peer_whatami_wire().and_then(crate::WhatAmI::from_wire);
        let region = self.peer_region();
        match whatami {
            // The subject is lent for the decision and its partition's lock taken inside the
            // lend: the interfaces are read where they lie, with no copy of the names.
            Some(whatami) => self.with_link_subject(|subject| {
                let interfaces: Vec<&str> = subject
                    .and_then(|subject| subject.interfaces.as_ref())
                    .map(|names| names.iter().collect())
                    .unwrap_or_default();
                let facts = crate::region_partition::RemoteFacts {
                    zid: zid.as_deref().unwrap_or(&[]),
                    whatami,
                    region_name: region.as_ref().map(|name| name.as_str()),
                    interfaces: &interfaces,
                };
                self.fact_south_partition(|partition| {
                    crate::region_partition::transient_bound_of(
                        self.params.whatami,
                        partition,
                        &facts,
                    )
                })
            }),
            // Both events that decide follow the Init that told us the peer's
            // role, so this is a session driven without one, which a test can
            // do. With no role there is no rule to apply and nothing to say.
            None => Ok(None),
        }
    }

    /// Item 751 — the bound this session announces for its peer, as last decided.
    pub fn local_remote_bound(&self) -> Option<crate::extbound::Bound> {
        self.fact_local_remote_bound(|s| *s)
    }

    /// Item 751 — put the decided bound on the Open chain `role` sends, or take
    /// a stale one off it: the pin's Open carries the entry exactly when its
    /// callback answered `Some`.
    ///
    /// Gated like its two callers (`send_open_syn`, `send_open_ack`): a build
    /// with the Open body but neither side's session feature has no caller. A
    /// lend-only session stages it where it writes the Open (`send_open_lent`).
    #[cfg(all(
        feature = "codec-open-body",
        any(feature = "session-unicast-open", feature = "session-unicast-accept"),
        not(feature = "tx-lend-only")
    ))]
    fn stage_local_remote_bound(&self, role: ExtChainRole) {
        let bound = self.local_remote_bound();
        let entry = bound.map(crate::extbound::encode_remote_bound_ext);
        R::with_mutex_mut(self.ext_chain_slot(role), |chain| {
            crate::ext_chain::stage(chain, crate::ext_chain::StagedExt::RemoteBound, entry);
        });
    }

    /// R2858 — this session's `sessions[].region`, as upstream's `local_data`
    /// writes it: this node's mode, the peer's, and the bound the peer
    /// announced, or `"unknown"` where that does not compute
    /// ([`crate::extbound::admin_region`]). Every admin host that holds the
    /// session alone reads it here, so no such host can compute it differently.
    /// A node that partitions its south places a remote by its rules, which a
    /// session cannot see, and reports the region it placed the face in instead.
    #[cfg(feature = "alloc")]
    pub fn admin_region(&self) -> alloc::string::String {
        crate::extbound::admin_region(
            self.params.whatami,
            self.peer_whatami_wire().and_then(crate::WhatAmI::from_wire),
            self.peer_remote_bound(),
        )
    }

    /// This binding's own link's two ends, as its driver names them now (`LinkTx::with_ends`), or
    /// `None` where the driver could not name them (a test double, a FIFO pair, an MCU stack
    /// with no address), lent to `read` under the link's lock. Allocation-free: a reader that
    /// reports them writes their locators into a row of its own. The admin space's lent
    /// `sessions[]` row reads its link here; the heap row reads `link_endpoints_all` (heap
    /// profile), which also walks a multilink session's set.
    pub fn with_link_ends<X>(
        &self,
        read: impl FnOnce(Option<crate::link::LinkEnds<'_>>) -> X,
    ) -> X {
        self.link.tx.with_ends(read)
    }

    /// The peer's zid as the handshake carried it, lent to `f`, or `None` before
    /// one arrived. Raw: the bytes are the slot's, not normalised through
    /// `zid_from_wire`, so a reader that renders them renders what the peer sent and
    /// allocates nothing (`peer_zid`, heap profile, is the owned copy).
    pub fn with_peer_zid<X>(&self, f: impl FnOnce(Option<&[u8]>) -> X) -> X {
        self.fact_remote_peer_zid(|slot| f(slot.as_deref()))
    }

    /// Whether this session negotiated SHM, upstream's `transport.is_shm()` as a
    /// `sessions[]` row reports it. A build without `transport-shm` has no
    /// negotiation to read and answers `false`, which is what upstream binds without
    /// `shared-memory`. The value is read here, in the crate that owns the feature,
    /// so a host cannot report a different `shm` from the session's negotiation.
    pub fn shm_negotiated(&self) -> bool {
        #[cfg(feature = "transport-shm")]
        {
            self.is_shm()
        }
        #[cfg(not(feature = "transport-shm"))]
        {
            false
        }
    }

    /// R2539 — admit the peer's region identity off an Init's ext chain.
    ///
    /// `false` means the entry was THERE and its value is not a region name,
    /// which upstream refuses: both receive arms are
    /// `ext.map(ext_to_name).transpose()?`, and `ext_to_name` runs
    /// `String::from_utf8` then `RegionName::try_from`, so a non-UTF-8, empty
    /// or over-long value propagates an error out of the FSM.
    ///
    /// R2774 — an ABSENT entry is benign and it ASSIGNS "none"; it used to
    /// leave the field as it was. Upstream's receive arm is an assignment,
    /// `io/zenoh-transport/src/unicast/establishment/ext/region_name.rs` @ `state.0.other_region_name = ext.map(ext_to_name).transpose()?;`,
    /// so a peer that announces no region is a peer WITH no region, whatever
    /// the slot held before. Leaving it was equivalent only while the slot was
    /// empty on arrival, and a reopened session is where it was not: the
    /// last peer's region survived into a link whose peer named none.
    ///
    /// Called on every admitted Init, so the acceptor reads the InitSyn's and
    /// the initiator the InitAck's — the both-sides shape
    /// [`Self::negotiate_patch_against_peer`] has.
    pub fn admit_peer_region(&self, extensions: &[ExtEntryOwned]) -> bool {
        self.admit_read_peer_region(crate::extregion::peer_region(extensions))
    }

    /// [`Self::admit_peer_region`] over the region as a walk of the chain read it
    /// ([`crate::extregion::peer_patch_and_region_in`]), for the handshake that reads the
    /// patch level off the same walk.
    pub fn admit_read_peer_region(
        &self,
        region: Result<Option<crate::extregion::RegionName>, crate::extregion::RegionNameError>,
    ) -> bool {
        match region {
            Ok(region) => {
                self.fact_peer_region(|s| *s = region);
                true
            }
            Err(_) => false,
        }
    }

    /// R311y838 — stage the ACCEPTOR's InitAck `0x7` PATCH entry at the level
    /// this session NEGOTIATED, in place of the `CURRENT` the slot was seeded
    /// with at construction.
    ///
    /// Both references answer the `min`, and both compute it at SEND time from
    /// the state the InitSyn left behind:
    ///
    /// ```text
    /// // zenoh, AcceptFsm::send_init_ack
    /// Ok(min(PatchType::CURRENT, state.patch))
    /// ```
    ///
    /// (`io/zenoh-transport/src/unicast/establishment/ext/patch.rs` @
    /// `Ok(min(PatchType::CURRENT, state.patch))`,
    /// over the level `recv_init_syn` stored unexamined at :167-175, starting
    /// from `PatchType::NONE` when the InitSyn carried no entry), and
    ///
    /// ```c
    /// if (iam._body._init._patch > tmsg._body._init._patch) {
    ///     iam._body._init._patch = tmsg._body._init._patch;
    /// }
    /// ```
    ///
    /// (`src/transport/unicast/transport.c:237-241`) — pico's InitAck is BUILT
    /// carrying `_Z_CURRENT_PATCH` (`protocol/definitions/transport.c:178`) and
    /// then capped here, in the same block that caps the three size parameters.
    /// wz seeded its slot the way pico builds its message and then never ran
    /// pico's cap, so it announced `CURRENT` to every peer.
    ///
    /// ## Why this is not cosmetic
    ///
    /// The answer is the PEER's input, not ours. The negotiated level is the
    /// sole gate on the Fragment `First` / `Drop` chain-boundary markers
    /// (`PatchType::has_fragmentation_markers`), so answering above the peer's
    /// announcement tells it to expect markers on a link where they were never
    /// agreed — and an InitAck exceeding the InitSyn's level is one BOTH
    /// references refuse outright (zenoh `bail!`s at `ext/patch.rs:78-85`, pico
    /// returns `_Z_ERR_GENERIC` before building the OpenSyn at
    /// `transport.c:142-148`), which is the same rule wz itself enforces as an
    /// initiator ([`Self::init_ack_patch_acceptable`]).
    ///
    /// ## Where the entry sits
    ///
    /// Where upstream's encoder writes it: after compression and before the
    /// region name (`ext_chain::stage`). Both reference
    /// decoders walk a chain by header id, so the position is not what they
    /// judge; it is what makes wz's InitAck the bytes a zenoh acceptor would
    /// have sent. That function's unit tests hold the rule, and the
    /// compression end-to-end tests hold it on both Init messages' wire.
    ///
    /// The level is read BEFORE the chain guard is taken: both are per-profile
    /// mutexes and the MCU profile's is a non-reentrant critical section (the
    /// 2b-① discipline the Init encode sites follow for the same reason).
    #[cfg(all(feature = "codec-init-body", feature = "session-unicast-accept"))]
    fn stage_negotiated_patch(&self, role: ExtChainRole) {
        // Upstream writes the entry only above NONE
        // (`commons/zenoh-codec/src/transport/init.rs` @
        // `if *ext_patch != ext::PatchType::NONE {`), so its answer to a patch-0
        // or patch-less InitSyn is an InitAck with no patch entry. Both readers
        // take an absent entry as 0, so the level is the same; these are the
        // bytes a zenoh acceptor sends it in.
        let level = self.negotiated_patch();
        let entry = (level != crate::extpatch::NO_PATCH)
            .then(|| crate::extpatch::encode_patch_ext_at(level));
        R::with_mutex_mut(self.ext_chain_slot(role), |chain| {
            crate::ext_chain::stage(chain, crate::ext_chain::StagedExt::Patch, entry);
        });
    }

    /// R311y817 — the patch level THIS session put on its InitSyn, read back
    /// out of the staged chain rather than assumed.
    ///
    /// [`crate::extpatch::CURRENT_PATCH`] for every build that keeps the
    /// default slot ([`default_init_patch_ext_entry`], staged since R121f1),
    /// and [`crate::extpatch::NO_PATCH`] for one whose AP layer replaced the
    /// InitSyn chain with something that carries no patch entry. It is the
    /// `ism._body._init._patch` of zenoh-pico's InitAck check
    /// (`transport.c:142`) — the value we actually advertised, which is the
    /// only ceiling a peer can be held to.
    ///
    /// Projected through [`crate::extpatch::peer_patch`], the same function
    /// that reads a PEER's announcement, so the emitted entry and the ceiling
    /// derived from it cannot drift into two spellings (the R311y605 lesson on
    /// this exact extension).
    pub fn advertised_patch(&self) -> u8 {
        #[cfg(wz_ext_chains)]
        {
            R::with_mutex_mut(&self.init_syn_ext, |chain| {
                crate::extpatch::peer_patch_in(chain.iter())
            })
        }
        // A build that stages no handshake extension holds no InitSyn chain to read: its InitSyn
        // is written with this level (`encode_init_patch_into`).
        #[cfg(not(wz_ext_chains))]
        {
            crate::extpatch::CURRENT_PATCH
        }
    }

    /// Announce the protocol patch level `level` on this session's InitSyn in place of the level
    /// it holds there, as upstream's encoder writes it: no entry at
    /// [`crate::extpatch::NO_PATCH`] (`commons/zenoh-codec/src/transport/init.rs` @
    /// `if *ext_patch != ext::PatchType::NONE {`). Called before the handshake sends anything;
    /// [`Self::advertised_patch`] reads it back, so the InitAck is judged against it.
    ///
    /// `false` where the build holds no InitSyn chain, whose InitSyn is written with
    /// [`crate::extpatch::CURRENT_PATCH`] whatever is asked: then only that level is announced.
    pub fn announce_patch(&self, level: u8) -> bool {
        #[cfg(wz_ext_chains)]
        {
            let entry = (level != crate::extpatch::NO_PATCH)
                .then(|| crate::extpatch::encode_patch_ext_at(level));
            R::with_mutex_mut(&self.init_syn_ext, |chain| {
                #[cfg(not(feature = "session-fixed-storage"))]
                {
                    chain.retain(|staged| {
                        crate::ext_header::ext_id(staged.header)
                            != crate::ext_header::establishment_ext_id::PATCH
                    });
                    chain.extend(entry);
                    crate::ext_chain::sort_into_canonical_order(chain);
                }
                #[cfg(feature = "session-fixed-storage")]
                crate::ext_chain::stage(chain, crate::ext_chain::StagedExt::Patch, entry);
            });
            true
        }
        #[cfg(not(wz_ext_chains))]
        {
            level == crate::extpatch::CURRENT_PATCH
        }
    }

    /// R311y817 — initiator-side InitAck PATCH admission: the ext-chain twin
    /// of `init_ack_caps_acceptable`, which validates the body's size
    /// parameters and structurally cannot see this one.
    ///
    /// `false` means the acceptor answered a level ABOVE our advertisement and
    /// the session must be rejected — zenoh `bail!`s out of
    /// `PatchFsm::recv_init_ack` (`ext/patch.rs:78-84`) and zenoh-pico returns
    /// `_Z_ERR_GENERIC` before it builds the OpenSyn (`transport.c:142-148`).
    /// The dispatcher drives the FSM's `framing.error` arm exactly as it does
    /// for the size parameters.
    ///
    /// Takes the peer's already-projected level rather than the ext chain so
    /// the caller reads the chain ONCE — [`crate::extpatch::peer_patch`] is
    /// also what feeds [`Self::negotiate_patch_against_peer`] on the very next
    /// step, and a rejected level must never reach that `min()`.
    pub fn init_ack_patch_acceptable(&self, peer_patch: u8) -> bool {
        crate::extpatch::init_ack_patch_acceptable(self.advertised_patch(), peer_patch)
    }

    /// R311y578 — the negotiated level itself, [`crate::extpatch::NO_PATCH`]
    /// before any Init has been admitted. Read by
    /// [`Self::fragmentation_markers_negotiated`]; exposed because a
    /// passive consumer reporting on a session wants the level, not only
    /// the one predicate wz currently derives from it.
    pub fn negotiated_patch(&self) -> u8 {
        self.fact_negotiated_patch(|s| s.unwrap_or(crate::extpatch::NO_PATCH))
    }

    /// R311y578 — whether a patch level has been NEGOTIATED at all, as
    /// opposed to defaulting. Distinguishes "the peer announced patch 0"
    /// from "no Init has been seen", which read identically through
    /// [`Self::negotiated_patch`] and mean different things to anything
    /// reporting on a session it did not establish.
    pub fn patch_was_negotiated(&self) -> bool {
        self.fact_negotiated_patch(|s| s.is_some())
    }

    /// R311y578 — zenoh `patch.has_fragmentation_markers()`: whether this
    /// session's peer emits the Fragment `0x2 First` / `0x3 Drop`
    /// chain-boundary markers, and therefore whether the reassembly Router
    /// may enforce them ([`crate::reassembly_dispatch::ReassemblyDispatcher::
    /// set_fragmentation_markers`]).
    pub fn fragmentation_markers_negotiated(&self) -> bool {
        self.with_facts(|f| f.handshake.fragmentation_markers())
    }

    /// transport-lowlatency — the negotiated lowlatency capability for this
    /// session. Read by the lean tx seam (`Self::dispatch_network_message_at`)
    /// and the lean rx seam (`drive::dispatch_datagram`); true only
    /// when BOTH peers offered the ext.
    #[cfg(feature = "transport-lowlatency")]
    pub fn is_lowlatency(&self) -> bool {
        self.fact_is_lowlatency(|s| *s)
    }

    /// transport-qos (R311y215) — the AP layer's "this deploy offers the QoS
    /// transport toward this peer" config, set once at bring-up BEFORE the
    /// handshake drives (the `set_lowlatency_offer` config-at-bringup
    /// discipline). Seeds [`Self::is_qos`]; the peer's offer is ANDed in by
    /// [`Self::negotiate_qos_against_peer`].
    ///
    /// Exclusivity guard (zenoh `manager.rs:264`: `'qos' and 'lowlatency' are
    /// incompatible`): when a lowlatency offer is already staged, the QoS offer
    /// is REFUSED (`is_qos` stays false, lowlatency wins) — lowlatency's lean
    /// path has no Frame/SN, so per-priority conduits are meaningless there. The
    /// guard lives at this offer-injection point, not in the [`crate::extqos`]
    /// codec. A deploy that sets both is misconfigured; wz refuses the QoS
    /// offer gracefully rather than panicking (an AP config validator can
    /// escalate). Returns `true` iff the offer was applied.
    ///
    /// R2774 — reads the OFFER, not `is_lowlatency()`, for the reason
    /// `set_lowlatency_offer` gives.
    #[cfg(feature = "transport-qos")]
    pub fn set_qos_offer(&self, offer: bool) -> bool {
        use crate::transport_mode::TransportMode;
        if !self.fact_offer(|o| o.stage_mode(TransportMode::Qos, offer)) {
            return false;
        }
        self.fact_is_qos(|s| *s = offer);
        true
    }

    /// transport-qos (R311y215) — AND the peer's InitSyn / InitAck `ext_qos`
    /// offer into the local capability: zenoh treats "either side NoQoS" as
    /// NoQoS (`establishment/ext/qos.rs` `recv_init_*` `else { NoQoS }`), which
    /// `&=` reproduces. Called from the establishment demux
    /// (`drive::dispatch_datagram`) on every inbound Init frame, so
    /// the result is `local_offer && peer_offer`. The acceptor's merge lands on
    /// InitSyn arrival BEFORE its InitAck reflect; the initiator's lands on
    /// InitAck arrival, finalizing the capability (QoS is negotiated at the Init
    /// exchange — Open carries nothing).
    #[cfg(feature = "transport-qos")]
    pub fn negotiate_qos_against_peer(&self, peer_offered: bool) {
        self.fact_is_qos(|s| *s &= peer_offered);
    }

    /// transport-qos (R311y215) — the negotiated QoS-transport capability for
    /// this session. Read by the conduit selector (mint / admit) to choose
    /// `Priority::NUM` conduits vs 1, and by the Frame `ext_qos` writer (a
    /// non-DEFAULT priority rides the wire only when both peers negotiated QoS).
    /// True only when BOTH peers offered the ext.
    #[cfg(feature = "transport-qos")]
    pub fn is_qos(&self) -> bool {
        self.fact_is_qos(|s| *s)
    }

    /// R2924 — `Self::is_qos` in every build: a build without
    /// `transport-qos` negotiates no QoS, so its answer is `false`.
    pub fn negotiated_qos(&self) -> bool {
        #[cfg(feature = "transport-qos")]
        {
            self.is_qos()
        }
        #[cfg(not(feature = "transport-qos"))]
        {
            false
        }
    }

    /// session-extqos (R311y506) — stage this link's QoS metadata (its priority
    /// band and/or reliability class) at bring-up, BEFORE the handshake drives:
    /// the wz counterpart of zenoh reading `prio=` / `rel=` off the endpoint's
    /// metadata in `StateOpen::new` / `StateAccept::new`
    /// (`establishment/ext/qos.rs` `State::new`).
    ///
    /// Both fields `None` (the default) keeps the presence-only UNIT ext on the
    /// wire; setting EITHER switches the emit to the z64 `QoSLink` form, because
    /// [`crate::extqos::encode_qos_ext_for`] owns that choice.
    ///
    /// The metadata is meaningful only on a session that also OFFERS QoS
    /// ([`Self::set_qos_offer`]) — zenoh reaches the metadata only inside the
    /// `is_qos` arm of `State::new`, and the stage seam honours the same
    /// condition, so a metadata-without-offer misconfiguration emits nothing
    /// rather than a `QoSLink` on a NoQoS link.
    ///
    /// R2774 — this is an OFFER, so it is recorded as one. The merge below no
    /// longer comes through here: it writes the negotiated band into the slot
    /// alone, which is what keeps the configured band recoverable after a link
    /// has narrowed it.
    #[cfg(feature = "session-extqos")]
    pub fn set_qos_link_metadata(&self, state: crate::extqos::QosLinkState) {
        self.fact_offer(|o| o.qos_link = Some(state));
        self.fact_qos_link(|s| *s = state);
    }

    /// session-extqos — the QoS metadata currently negotiated for this session:
    /// the staged local value before the handshake, the merged value after.
    #[cfg(feature = "session-extqos")]
    pub fn qos_link_metadata(&self) -> crate::extqos::QosLinkState {
        self.fact_qos_link(|s| *s)
    }

    /// session-extqos (R311y506) — run the directional `QoSLink` merge against
    /// an inbound Init ext chain, the wz mirror of zenoh's
    /// `QoSFsm::recv_init_syn` (acceptor) / `recv_init_ack` (initiator).
    ///
    /// `is_ack` selects the direction, because the containment is NOT symmetric:
    /// the acceptor demands the initiator's band be a SUBSET of its own and
    /// adopts the initiator's; the initiator demands the acceptor's be a
    /// SUPERSET of its own and keeps its own. Both keep the narrower band — the
    /// asymmetry is only in which side that is.
    ///
    /// `Ok(())` also covers "the peer does no QoS": the caller's `&=` merge
    /// ([`Self::negotiate_qos_against_peer`]) has already driven `is_qos` false
    /// there, and zenoh likewise falls to `State::NoQoS` without an error. An
    /// `Err` is a handshake ABORT upstream (`?` out of the establishment FSM),
    /// so the caller tears the session down rather than degrading silently.
    #[cfg(all(feature = "session-extqos", feature = "codec-init-body"))]
    pub fn negotiate_qos_link_against_peer(
        &self,
        is_ack: bool,
        extensions: &[ExtEntryOwned],
    ) -> Result<(), crate::extqos::QosLinkError> {
        use crate::extqos::PeerQos;
        let peer = crate::extqos::peer_qos_ext_state(extensions)?;
        // Either side NoQoS drops the whole state (zenoh's `else { NoQoS }`
        // arm, `io/zenoh-transport/src/unicast/establishment/ext/qos.rs`
        // @ `*state_self = State::NoQoS.into();`), and the link is then
        // reconfigured from that state like any other: a NoQoS session carries
        // no band, so it selects on reliability alone (R2941).
        let PeerQos::QoS(peer_state) = peer else {
            self.settle_qos_link(crate::extqos::QosLinkState::default());
            return Ok(());
        };
        if !self.is_qos() {
            self.settle_qos_link(crate::extqos::QosLinkState::default());
            return Ok(());
        }
        let mine = self.qos_link_metadata();
        let merged = if is_ack {
            crate::extqos::merge_qos_link_init_ack(&mine, &peer_state)?
        } else {
            crate::extqos::merge_qos_link_init_syn(&mine, &peer_state)?
        };
        self.settle_qos_link(merged);
        Ok(())
    }

    /// The establishment's QoS OUTCOME, recorded and applied: the metadata slot
    /// [`Self::qos_link_metadata`] reports, and this link's egress-selection
    /// inputs. Into the slot only — `set_qos_link_metadata` records an offer,
    /// and routing the outcome through it would make a narrowed band this
    /// node's configuration.
    ///
    /// Its two writers are the two places an outcome comes from: the merge
    /// ([`Self::negotiate_qos_link_against_peer`]) and the negotiated state a
    /// cookie or a reopen carries back (`install_negotiated`). Both go through
    /// here so the egress band is never a value the metadata slot does not
    /// also report (R2941); the cfg is the union of theirs.
    #[cfg(all(
        feature = "session-extqos",
        any(
            feature = "codec-init-body",
            feature = "session-reconnect",
            all(feature = "session-unicast-accept", feature = "codec-open-body")
        )
    ))]
    fn settle_qos_link(&self, outcome: crate::extqos::QosLinkState) {
        self.fact_qos_link(|s| *s = outcome);
        self.apply_negotiated_qos_to_link(&outcome);
    }

    /// R311y514 — push the NEGOTIATED QoS metadata down onto this physical link's
    /// egress-selection inputs: the wz counterpart of zenoh's
    /// `link.reconfigure(TransportLinkUnicastConfig { priorities:
    /// state.transport.ext_qos.priorities(), reliability:
    /// state.transport.ext_qos.reliability(), .. })`, which BOTH sides run once
    /// establishment settles
    /// (`io/zenoh-transport/src/unicast/establishment/open.rs`
    /// @ `let o_link = link_unicast.reconfigure(`,
    /// `io/zenoh-transport/src/unicast/establishment/accept.rs`
    /// @ `let a_link = link_unicast.reconfigure(`). That reconfigured
    /// `link.config` is precisely what the egress `select` reads
    /// (`io/zenoh-transport/src/unicast/universal/tx.rs`
    /// @ `Reliability::from(tl.link.link.is_reliable())`), so upstream the
    /// handshake outcome — not the pre-handshake offer — is what routes traffic.
    ///
    /// Without this, wz negotiated a band faithfully and then ignored it: a link
    /// whose band the containment NARROWED kept attracting the priorities it had
    /// just given up, and `TxRoute::select_link` could hand a message to a link the
    /// peer does not serve on that conduit.
    ///
    /// The band is written through in BOTH arms, `None` included, as upstream's
    /// reconfigure builds a fresh config from the negotiated state. R2941 made
    /// that faithful by giving the band ONE source: the multilink deploy split
    /// is staged as the dialled link's QoS metadata offer, so it reaches the
    /// wire and comes back through the merge, and nothing writes the egress
    /// band behind the negotiation's back. Before R2941 the split went straight
    /// into the egress slot unadvertised, a `None` outcome had to be skipped to
    /// keep it, and a NoQoS handshake (which never reached this function) left
    /// it restricting egress where upstream selects on reliability alone. A
    /// `None` outcome now means what it means upstream: neither end declared a
    /// band, or the session is NoQoS.
    ///
    /// R2943 — the reliability half is written through the same way. A `None`
    /// outcome returns the link to its INTRINSIC class, the one its protocol
    /// delivers, which is upstream's own fallback
    /// (`io/zenoh-transport/src/unicast/universal/tx.rs`
    /// @ `.unwrap_or(Reliability::from(tl.link.link.is_reliable())),`). Until
    /// R2943 wz had no intrinsic class to fall back to — a link's class was a
    /// deploy-assigned preference defaulting to "none" — so only a `Some`
    /// outcome could be applied.
    #[cfg(all(
        feature = "session-extqos",
        any(
            feature = "codec-init-body",
            feature = "session-reconnect",
            all(feature = "session-unicast-accept", feature = "codec-open-body")
        ),
        feature = "transport-multilink"
    ))]
    fn apply_negotiated_qos_to_link(&self, merged: &crate::extqos::QosLinkState) {
        self.set_link_priority_range(merged.priorities);
        self.set_link_reliability(merged.reliability);
    }

    /// Non-multilink twin of [`Self::apply_negotiated_qos_to_link`]. A session
    /// with no aggregation set never runs `TxRoute::select_link` — `send_wire`
    /// takes `self.link` directly — so there is no per-link selection input to
    /// reconfigure, and the negotiated metadata stays where
    /// [`Self::qos_link_metadata`] reports it. The arm exists so the call site
    /// stays unconditional, the discipline the R311mx note on the send seam's
    /// cfg arms already imposes in this file.
    #[cfg(all(
        feature = "session-extqos",
        any(
            feature = "codec-init-body",
            feature = "session-reconnect",
            all(feature = "session-unicast-accept", feature = "codec-open-body")
        ),
        not(feature = "transport-multilink")
    ))]
    fn apply_negotiated_qos_to_link(&self, merged: &crate::extqos::QosLinkState) {
        let _ = merged;
    }

    /// R311y435 — stage a whole `SessionOffer` on FRESH actions: the single
    /// composition seam every deploy-facing open routes through.
    ///
    /// This exists because the granular `set_*_offer` setters compose only by
    /// convention. `set_qos_offer` and `Self::set_lowlatency_offer` each
    /// refuse when the other is already staged, so the both-on input resolves to
    /// "first-staged wins" — ORDER-DEPENDENT, where zenoh's check
    /// (`io/zenoh-transport/src/unicast/manager.rs` @
    /// `bail!("'qos' and 'lowlatency' options are incompatible");`,
    /// `'qos' and 'lowlatency' options are incompatible`) is symmetric and
    /// total. Taking the exclusive choice as ONE
    /// [`TransportMode`](crate::transport_mode::TransportMode) removes the
    /// order: there is no input to this function that means "both", so the
    /// refusal branch is unreachable from here and the divergence cannot be
    /// observed by any caller that uses this seam.
    ///
    /// The orthogonal capabilities are staged unconditionally alongside the
    /// mode, because upstream composes them with every mode — R311y435 read all
    /// four pairs against zenoh's composed data path and only qos x lowlatency
    /// diverged. Forbidding `LowLatency + compression` or `LowLatency + shm`
    /// here would be a wz-only restriction on wires zenoh accepts.
    ///
    /// Errors only when this BUILD lacks a requested capability's cargo feature
    /// — never because of the offer's shape. Silently dropping the capability
    /// instead would ship a wire form the caller did not configure, and the
    /// same reasoning covers `compression` / `shm`, not just the mode.
    ///
    /// Must be called BEFORE the handshake drives (the `set_lowlatency_offer`
    /// config-at-bringup discipline): the peer's offers are ANDed in by the
    /// `negotiate_*_against_peer` merges on the inbound Init frames.
    pub fn apply_offer(
        &self,
        offer: &crate::transport_mode::SessionOffer,
    ) -> Result<(), crate::transport_mode::UnsupportedCapability> {
        use crate::transport_mode::TransportMode;

        match offer.mode {
            TransportMode::Universal => {}
            TransportMode::Qos => {
                #[cfg(feature = "transport-qos")]
                // Fresh actions carry no lowlatency offer, and `SessionOffer`
                // cannot express one alongside Qos, so the exclusivity guard is
                // unreachable here. Asserted rather than discarded: if it ever
                // fires, a caller reached this seam with pre-staged actions and
                // the "unrepresentable" claim above is false for that path.
                assert!(
                    self.set_qos_offer(true),
                    "apply_offer staged Qos on actions that already carry a \
                     lowlatency offer: SessionOffer cannot express both, so \
                     these actions were mutated before the offer was applied"
                );
                #[cfg(not(feature = "transport-qos"))]
                return Err(crate::transport_mode::UnsupportedCapability {
                    capability: "TransportMode::Qos",
                    feature: "transport-qos",
                });
            }
            TransportMode::LowLatency => {
                #[cfg(feature = "transport-lowlatency")]
                assert!(
                    self.set_lowlatency_offer(true),
                    "apply_offer staged LowLatency on actions that already carry \
                     a qos offer: SessionOffer cannot express both, so these \
                     actions were mutated before the offer was applied"
                );
                #[cfg(not(feature = "transport-lowlatency"))]
                return Err(crate::transport_mode::UnsupportedCapability {
                    capability: "TransportMode::LowLatency",
                    feature: "transport-lowlatency",
                });
            }
        }

        if offer.compression {
            #[cfg(feature = "session-extcompression")]
            self.set_compression_offer(true);
            #[cfg(not(feature = "session-extcompression"))]
            return Err(crate::transport_mode::UnsupportedCapability {
                capability: "compression",
                feature: "session-extcompression",
            });
        }
        if offer.shm {
            #[cfg(feature = "session-extshm")]
            self.set_shm_offer(true);
            #[cfg(not(feature = "session-extshm"))]
            return Err(crate::transport_mode::UnsupportedCapability {
                capability: "shm",
                feature: "session-extshm",
            });
        }
        // session-extqos — stage the link's QoS metadata. Unconditional on the
        // mode: the emit seam is already gated on `is_qos()`, so metadata staged
        // on a non-QoS session is inert rather than a second place to re-derive
        // the same condition (zenoh reaches the metadata only inside the
        // `is_qos` arm of `State::new`, which is the same guard).
        #[cfg(feature = "session-extqos")]
        if let Some(qos_link) = offer.qos_link {
            self.set_qos_link_metadata(qos_link);
        }
        Ok(())
    }

    /// §5.21 routing-namespace — install the per-participant namespace on this
    /// session bundle at AP bring-up, BEFORE the drive loop spins or any send
    /// fires (the `set_lowlatency_offer` config-at-bringup discipline). Seeds
    /// the EGRESS prefix and builds the stateful INGRESS [`NamespaceIngress`]
    /// from the SAME validated [`OwnedNonWildKeyExpr`], so the two decorator
    /// halves can never disagree on the prefix. zenoh installs the
    /// `Namespace`/`ENamespace` pair on the session's own face at open
    /// (`api/session.rs`).
    #[cfg(feature = "routing-namespace")]
    pub fn set_namespace(&self, namespace: OwnedNonWildKeyExpr) {
        self.fact_namespace_ingress(|s| {
            *s = Some(NamespaceIngress::new(namespace.clone()));
        });
        self.fact_namespace_egress(|s| *s = Some(namespace));
    }

    /// §5.21 routing-namespace — run `ingress` on the session's INGRESS decorator, under the facts'
    /// lock: `true` where no namespace is installed. A push it drops is counted in the trace
    /// (`ActionTrace::namespace_dropped_pushes`).
    #[cfg(all(feature = "routing-namespace", feature = "codec-frame"))]
    fn admit_namespace(
        &self,
        push: bool,
        ingress: impl FnOnce(&mut NamespaceIngress) -> bool,
    ) -> bool {
        self.with_facts(|facts| {
            let Some(ing) = facts.namespace_ingress.as_mut() else {
                return true;
            };
            let kept = ingress(ing);
            #[cfg(feature = "action-trace")]
            if !kept && push {
                facts.trace.namespace_dropped_pushes =
                    facts.trace.namespace_dropped_pushes.saturating_add(1);
            }
            #[cfg(not(feature = "action-trace"))]
            let _ = push;
            kept
        })
    }

    /// §5.21 routing-namespace — re-apply the EGRESS decorator to a `Declare`
    /// that is dispatched DIRECTLY, past the unicast `Tp::send_network_message`
    /// egress arm (`dispatch_declare` sits BELOW the shared floor, on the
    /// forwarder's relay path, so it cannot itself decorate without
    /// re-namespacing relays). Two direct-dispatch paths need it: the LIVE
    /// `DeclareKeyExpr` alias DEFINITION ([`Self::send_declare_keyexpr`]), where
    /// the alias must be baked WITH the namespace so a later aliased Push/Request
    /// (passed through unchanged by the decorator, id != 0) resolves under the
    /// namespace at the peer instead of leaking to the bare keyexpr; and the
    /// reconnect declaration replay ([`Self::replay_one`]). The cache and the
    /// local `own_keyexprs` keep the BARE keyexpr — transparent namespace
    /// (bare to the app + local loopback, namespaced on the wire, the zenoh
    /// model). No-op when no namespace is installed. The declarations and
    /// retractions of the session's own entities are dispatched directly too
    /// (`Self::send_owned_declaration`, `Self::retract_queryable`).
    #[cfg(all(
        feature = "routing-namespace",
        any(
            feature = "declare-keyexpr",
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token",
            feature = "liveliness-token"
        )
    ))]
    fn namespace_egress_declare(
        &self,
        mut d: crate::transport_profile::owned::DeclareOwned,
    ) -> Result<crate::transport_profile::owned::DeclareOwned, sce_forge_runtime::codec::CodecError>
    {
        self.fact_namespace_egress(|slot| match slot.as_ref() {
            Some(ns) => crate::namespace::apply_egress_declare(ns, &mut d),
            None => Ok(()),
        })?;
        Ok(d)
    }

    /// §5.21 routing-namespace — the interest counterpart of
    /// [`Self::namespace_egress_declare`]: the interests the session originates
    /// through its own sends (`Self::send_interest_kinds` and the liveliness
    /// interests) and the reconnect replay ([`Self::replay_one`]) are dispatched
    /// directly, past the egress arm.
    #[cfg(all(feature = "routing-namespace", feature = "declare-interest"))]
    fn namespace_egress_interest(
        &self,
        mut i: crate::transport_profile::owned::InterestOwned,
    ) -> Result<crate::transport_profile::owned::InterestOwned, sce_forge_runtime::codec::CodecError>
    {
        self.fact_namespace_egress(|slot| match slot.as_ref() {
            Some(ns) => crate::namespace::apply_egress_interest(ns, &mut i),
            None => Ok(()),
        })?;
        Ok(i)
    }

    /// R311xr — stage (or clear) a UNIT capability offer in `role`'s ext chain,
    /// IDEMPOTENTLY (the generic mechanism the lowlatency / compression / shm
    /// establishment offers share, replacing the three near-identical
    /// `stage_X_send` bodies): the prior entry with this id is dropped first so a
    /// re-handshake never duplicates it (the slots persist across
    /// `reset_for_reopen`), then `build`'s ext is placed in upstream's encode
    /// order iff `offer`. The per-capability `build` fn (e.g.
    /// [`crate::extlowlatency::encode_lowlatency_ext`]) is the single source of
    /// both the id (which drives the idempotent replace) and the content, so no
    /// id param is threaded.
    ///
    /// Gated on the UNION of the three capabilities' send-action callers, so a
    /// subset build that compiles none does not carry it as dead code under
    /// `-D warnings`.
    #[cfg(all(
        any(
            feature = "transport-lowlatency",
            feature = "session-extcompression",
            feature = "session-extshm",
            feature = "transport-qos"
        ),
        feature = "codec-init-body",
        any(feature = "session-unicast-open", feature = "session-unicast-accept")
    ))]
    /// session-extshm (R311y507) — stage the CHALLENGE form of the SHM
    /// establishment ext for `role`.
    ///
    /// Only the challenge: the legacy UNIT branch stays at the two Init call
    /// sites, visible there rather than hidden behind a helper that silently
    /// does one of two different things. That also keeps `stage_capability`'s
    /// caller set exactly what it was before this round.
    ///
    /// Self-clearing on the id, so a re-handshake REPLACES rather than
    /// accumulates — and since the two forms share id 0x2, that is also what
    /// stops a challenge and a UNIT marker ever riding one chain together.
    #[cfg(feature = "session-extshm")]
    fn stage_shm_challenge(
        &self,
        role: ExtChainRole,
        produce: impl Fn(&Self) -> Option<ExtEntryOwned>,
    ) {
        let produced = self.is_shm().then(|| produce(self)).flatten();
        R::with_mutex_mut(self.ext_chain_slot(role), |chain| {
            crate::ext_chain::stage(chain, crate::ext_chain::StagedExt::Shm, produced);
        });
    }

    /// R311y506 — the parameter widened from a bare `fn` pointer to
    /// `impl Fn`, so a capability whose encoded FORM depends on session state
    /// can use the same self-clearing stage seam instead of growing a parallel
    /// one. `session-extqos` is the case that needs it: the QoS ext is the UNIT
    /// form or the z64 `QoSLink` form depending on the staged metadata. Every
    /// pre-existing caller passes a `fn` item, which coerces unchanged.
    ///
    /// The chain keeps one entry per `kind`, not per header, which is
    /// load-bearing here: the unit `QoS` and the z64 `QoSLink` share id `0x1`
    /// and zenoh forbids emitting both at once ("Extensions QoS and
    /// QoSOptimized cannot both be enabled at once"), so they are one kind and
    /// a re-stage REPLACES rather than accumulates.
    ///
    /// R311y507 — gated on the exact condition under which it has a CALLER.
    /// Every call site is a capability stage inside the Init send blocks, so the
    /// condition is "some capability feature" AND the enclosing block's own cfg
    /// (`codec-init-body` plus one of the two unicast roles). Without this the
    /// helper is dead in any build lacking those, and `-D dead-code` refuses it
    /// — which is the right refusal: an `allow` here would also hide a helper
    /// that had genuinely lost its last caller.
    #[cfg(all(
        any(
            feature = "transport-lowlatency",
            feature = "transport-qos",
            feature = "session-extcompression",
            feature = "session-extshm",
        ),
        feature = "codec-init-body",
        any(feature = "session-unicast-open", feature = "session-unicast-accept",),
    ))]
    fn stage_capability(
        &self,
        role: ExtChainRole,
        kind: crate::ext_chain::StagedExt,
        offer: bool,
        build: impl Fn() -> ExtEntryOwned,
    ) {
        // Built once, outside the chain's guard: the QoS form reads the link
        // metadata under a mutex of its own, and the MCU profile's mutexes do
        // not nest.
        let entry = build();
        R::with_mutex_mut(self.ext_chain_slot(role), |chain| {
            crate::ext_chain::stage(chain, kind, offer.then_some(entry));
        });
    }

    /// transport-compression — the negotiated compression capability for this
    /// session. Read by the lz4 tx wrap (`TransportTx::emit_on_link`) and the rx un-wrap
    /// (`drive::dispatch_datagram`); true only when BOTH peers offered
    /// the ext. The getter lives under `transport-compression` (the wrap reads
    /// it) while the setters live under `session-extcompression` (the handshake
    /// sets it) -- a bare `transport-compression` build has the inert wrap but no
    /// way to flip the flag, so it never engages.
    #[cfg(feature = "transport-compression")]
    pub fn is_compression(&self) -> bool {
        self.fact_is_compression(|s| *s)
    }

    /// transport-compression (R311y434) — whether the lz4 batch wrap is ACTIVE on this
    /// session's link right now: the one answer BOTH the TX wrap (`TransportTx::emit_on_link`, which
    /// reads the link it writes on) and the RX un-wrap (`drive::dispatch_datagram`)
    /// read, so the two cannot drift apart and leave one side wrapping what the other does not
    /// un-wrap. The link keeps it, settled at its establishment from
    /// `negotiated_batch_compression` and withdrawn by a reopen, so before the link is
    /// established nothing is wrapped: zenoh drives Init/Open on a link whose `is_compression`
    /// is false (`establishment/open.rs:572`) and then explicitly ships the OpenAck raw through
    /// a named workaround (`unicast/link.rs:288-296`).
    ///
    /// Distinct from [`Self::is_compression`], which reports the NEGOTIATED capability.
    #[cfg(feature = "transport-compression")]
    pub fn compresses_batches(&self) -> bool {
        self.link.tx.compresses_batches()
    }

    /// Whether a link established now compresses its batches. Two conjuncts, each mirroring
    /// zenoh:
    ///
    /// 1. the 0x6 ext negotiated on both sides (the `&=` merge);
    /// 2. NOT lowlatency. This one is a CORRECTION, not a mirror of structure:
    ///    zenoh sets `is_compression` on a lowlatency link's `BatchConfig` too
    ///    (`open.rs:701` is independent of `:689`), but its lean tx serializes
    ///    straight to the link behind a 4-byte length prefix and never touches
    ///    `WBatch` / `BatchHeader` (`unicast/lowlatency/link.rs:33-73`), and its
    ///    lean rx never decompresses either. So upstream the negotiated capability
    ///    is INERT on a lean link. wz previously wrapped there anyway, which
    ///    emitted a wire no zenoh peer can read — self-consistent wz<->wz and
    ///    wire-incompatible with the reference impl.
    #[cfg(feature = "transport-compression")]
    fn negotiated_batch_compression(&self) -> bool {
        if !self.is_compression() {
            return false;
        }
        #[cfg(feature = "transport-lowlatency")]
        {
            !self.is_lowlatency()
        }
        #[cfg(not(feature = "transport-lowlatency"))]
        {
            // No lean transport exists in this build, so conjunct 2 holds trivially.
            true
        }
    }

    /// transport-shm — the negotiated SHM capability for this session (zenoh
    /// `negotiated_to_use_shm`). R3a: always false (the data path is inert);
    /// R3b's Z_EXT_SHM challenge handshake flips it. Read by the TX descriptor
    /// swap + the RX un-swap (R3b).
    #[cfg(feature = "transport-shm")]
    pub fn is_shm(&self) -> bool {
        self.fact_is_shm(|s| *s)
    }

    /// R3065 -- whether a buffer of shared-memory `protocol` may be sent to this peer as its
    /// DESCRIPTOR: the session negotiated shared memory AND the peer's reader can resolve that
    /// protocol. Negotiating is not enough. A peer lists the protocols its reader has a client
    /// for in the segment it publishes, and a descriptor of any other protocol is dropped on
    /// arrival, so a sender that ignored the list lost the message while reporting success
    /// (MEASURED: a chunk of a custom protocol put to a default receiver was never delivered,
    /// where the real library sends the bytes and delivers it). Upstream's sender asks the same
    /// list (`io/zenoh-transport/src/common/shm/interop.rs` @ `fn supports_protocol(`).
    ///
    /// A peer whose list is unknown (no authenticator, or one that cannot read a list) admits
    /// every protocol, which is what this was before the list was read.
    #[cfg(feature = "transport-shm")]
    pub fn shm_admits(&self, protocol: u32) -> bool {
        // The rule answers no for a session that did not negotiate whatever the list says, so
        // such a session's list is not locked to read.
        if !self.is_shm() {
            return false;
        }
        #[cfg(feature = "session-extshm")]
        {
            R::with_own_lock(&self.shm_auth, |d| {
                crate::extshm::admits_protocol(true, d.peer_protocols(), protocol)
            })
        }
        #[cfg(not(feature = "session-extshm"))]
        {
            crate::extshm::admits_protocol(true, None, protocol)
        }
    }

    /// The protocols the peer's reader resolves, as its segment lists them, `None` while no list
    /// is known: what a face's tables are stamped with beside the capability, so a put counts the
    /// legs [`Self::shm_admits`] sends the descriptor on by the same rule.
    #[cfg(feature = "transport-shm")]
    pub fn shm_peer_protocols(&self) -> Option<alloc::sync::Arc<[u32]>> {
        #[cfg(feature = "session-extshm")]
        {
            R::with_own_lock(&self.shm_auth, |d| {
                d.peer_protocols().map(alloc::sync::Arc::from)
            })
        }
        #[cfg(not(feature = "session-extshm"))]
        {
            None
        }
    }

    /// Send the reply `parts` describes as the descriptor of the buffer of shared memory its
    /// payload is, when it is one whose protocol the face admits, and say whether it was one: the
    /// caller writes any other as its bytes. The reference taken for the receiver is committed
    /// once the link took the frame, and given back by the reservation's drop when the policy
    /// denies the reply or the link refuses it.
    #[cfg(all(feature = "transport-shm", feature = "codec-response"))]
    fn send_reply_as_descriptor(&self, parts: &crate::reply_stage::ReplyParts<'_>) -> bool {
        let crate::reply_stage::PartsKind::Reply {
            body: crate::reply_stage::PartsBody::Shared(handle),
            ..
        } = &parts.kind
        else {
            return false;
        };
        if !self.shm_admits(handle.protocol()) {
            return false;
        }
        let Ok((response, reservation)) = crate::query::QueryReply::from_parts(parts)
            .into_response_shm(|protocol| self.shm_admits(protocol))
        else {
            return true;
        };
        // Asked before the send, which reports a denied reply as taken: the reservation is
        // dropped with a reply the policy denies.
        let Some(response) = self.reply_egress_verdict(response) else {
            return true;
        };
        #[cfg(feature = "shared-key-ids")]
        let response = self.mirror_reply_key(response);
        if let (Ok(()), Some(reservation)) = (self.send_response_admitted(response), reservation) {
            reservation.commit();
        }
        true
    }

    /// transport-shm -- acknowledge one shared-memory slice this peer sent, of priority `band`,
    /// through the handoff THIS LINK still holds (see
    /// [`ShmRxSlot::acknowledge`](crate::extshm::ShmRxSlot::acknowledge)): what a forwarder owes
    /// the sender of each slice it routes, which a node with a registry pays when the registry
    /// reads the slice. Nothing is written when the link holds no handoff.
    #[cfg(feature = "session-extshm")]
    pub fn acknowledge_shm_slice(&self, band: usize) {
        // R3123 -- through the handoff of THIS link: the counters a slice is owed are the ones
        // the peer of the link it arrived on named, and the session's other links have peers of
        // their own.
        R::with_mutex_mut(&self.link.shm_rx, |slot| slot.acknowledge(band));
    }

    /// transport-shm -- send a message a FORWARDER received to THIS peer, with the shared-memory
    /// slices of its payload mapped for what this peer can read: upstream's `map_zmsg_to_partner`,
    /// which a router runs on a message for every link it sends it on
    /// (`io/zenoh-transport/src/unicast/universal/tx.rs` @
    /// `crate::common::shm::interop::map_zmsg_to_partner(`).
    ///
    /// Three kinds of message carry a buffer and are mapped the same way, as upstream maps them
    /// with the one function: the payload of a Push's Put, the value of a Request's Query and the
    /// payload of a Response's Reply. A Del, an error reply and every other message go as they are:
    /// an error reply's payload is a length and bytes with no sliced layout to name a buffer in.
    ///
    /// The forwarder received the message with a descriptor in it and holds the chunk the
    /// descriptor names (`holds`). A peer that negotiated shared memory and reads the chunk's
    /// protocol is sent a descriptor, with a reference of its own taken for it and kept only if
    /// the frame was handed to the link
    /// ([`ShmReservation::commit`](crate::extshm::ShmReservation::commit)); any other peer is sent the
    /// bytes, in the plain layout and without the marker. The received descriptor is never sent on
    /// as it came: it carries one reference, and a peer that releases a reference nobody took for
    /// it leaves the chunk's count short, which is a pool that never gets the chunk back.
    ///
    /// A message with no shared-memory slice is sent as [`Self::send_network_message_qos`] sends
    /// it. `Ok(false)` is a message that was NOT sent because a descriptor in it names a chunk the
    /// forwarder holds nothing for (a stale or foreign one, or none held at all): upstream drops
    /// such a message at the receiving transport, and nothing goes out in its place.
    ///
    /// Only a forwarder calls this. A session that sends its OWN buffer has already taken the
    /// reference for the descriptor it builds, and goes through
    /// [`Self::send_network_message_qos`].
    #[cfg(all(feature = "transport-shm", feature = "codec-push"))]
    pub fn send_network_message_relayed(
        &self,
        mut msg: crate::network_message::NetworkMessage,
        reliable: bool,
        express: bool,
        priority: Priority,
        holds: &dyn crate::extshm::ShmRelayHolds,
    ) -> Result<bool, SendWireError> {
        use crate::network_message::NetworkMessage;
        let mut reservations = Vec::new();
        // Upstream maps the shared-memory buffers of every message kind that carries one with
        // the same function: a Put's payload, the value of a query and the payload of a reply.
        let mapped = match &mut msg {
            NetworkMessage::Push(push) => match &mut push.body {
                crate::wire::PushOwnedVariant::CodecZenohMsgPut(put) => {
                    crate::put_payload::relay_shm_slices(
                        put,
                        self.relayed_slice(holds, &mut reservations),
                    )
                }
                _ => Ok(()),
            },
            #[cfg(feature = "codec-request")]
            NetworkMessage::Request(request) => match &mut request.body {
                crate::wire::RequestOwnedVariant::CodecZenohQuery(query) => {
                    crate::request_build::relay_query_value_shm(
                        query,
                        self.relayed_slice(holds, &mut reservations),
                    )
                }
                _ => Ok(()),
            },
            #[cfg(feature = "codec-response")]
            NetworkMessage::Response(response) => crate::response_build::relay_response_shm(
                response,
                self.relayed_slice(holds, &mut reservations),
            ),
            _ => Ok(()),
        };
        // A message that cannot be mapped is dropped, and `reservations` goes with it, which
        // gives every reference taken for the slices before the one that failed back.
        if mapped.is_err() {
            return Ok(false);
        }
        // A send that fails drops `reservations` with the `?`, which gives every reference back.
        self.send_network_message_qos(msg, reliable, express, priority)?;
        for reservation in reservations {
            reservation.commit();
        }
        Ok(true)
    }

    /// What [`Self::send_network_message_relayed`] makes of ONE shared-memory slice of a message,
    /// whichever kind of message it is: the decision the rewrite of a Put, of the value of a query
    /// and of a reply all ask for. A peer that negotiated shared memory and reads the chunk's
    /// protocol is sent a descriptor with a reference of its own, pushed on `reservations`, which
    /// go back when that list drops and are kept only once the frame left; any other peer is sent
    /// what the chunk holds. `None` is a slice `holds` holds nothing for.
    #[cfg(all(feature = "transport-shm", feature = "codec-push"))]
    fn relayed_slice<'a>(
        &'a self,
        holds: &'a dyn crate::extshm::ShmRelayHolds,
        reservations: &'a mut Vec<alloc::boxed::Box<dyn crate::extshm::ShmReservation>>,
    ) -> impl FnMut(&[u8]) -> Option<crate::put_payload::Relayed> + 'a {
        move |descriptor| {
            let held = holds.held(&crate::extshm::decode_shm_descriptor(descriptor)?)?;
            Some(if self.shm_admits(held.protocol()) {
                let reservation = held.reserve_for_receiver();
                let bytes = crate::extshm::encode_shm_descriptor(&reservation.descriptor());
                reservations.push(reservation);
                crate::put_payload::Relayed::Descriptor(bytes)
            } else {
                crate::put_payload::Relayed::Bytes(held.bytes().to_vec())
            })
        }
    }

    /// session-extcompression — the AP layer's "this deploy offers compression
    /// toward this peer" config, set once at bring-up BEFORE the handshake drives
    /// (the wz analogue of zenoh `config.unicast.is_compression`). Seeds
    /// [`Self::is_compression`]; the peer's offer is ANDed in by
    /// [`Self::negotiate_compression_against_peer`].
    #[cfg(feature = "session-extcompression")]
    pub fn set_compression_offer(&self, offer: bool) {
        self.fact_offer(|o| o.compression = offer);
        self.fact_is_compression(|s| *s = offer);
    }

    /// session-extcompression — AND the peer's InitSyn / InitAck compression offer
    /// into the local capability: zenoh `is_compression &= other_ext.is_some()`
    /// (`establishment/ext/compression.rs:79/165`). Called from the establishment
    /// demux (`drive::dispatch_datagram`) on every inbound Init frame,
    /// so the result is `local_offer && peer_offer`, finalized at the Init
    /// exchange (zenoh's Open stages are NOP).
    #[cfg(feature = "session-extcompression")]
    pub fn negotiate_compression_against_peer(&self, peer_offered: bool) {
        self.fact_is_compression(|s| *s &= peer_offered);
    }

    /// session-extshm — the AP layer's "this deploy offers SHM toward this peer"
    /// config, set once at bring-up BEFORE the handshake drives. Seeds
    /// [`Self::is_shm`]; the peer's offer is ANDed in by
    /// [`Self::negotiate_shm_against_peer`].
    #[cfg(feature = "session-extshm")]
    pub fn set_shm_offer(&self, offer: bool) {
        self.fact_offer(|o| o.shm = offer);
        self.fact_is_shm(|s| *s = offer);
    }

    /// session-extshm — AND the peer's Init / InitAck SHM offer into the local
    /// capability (zenoh `is_shm &= other.is_some()`), called from the
    /// establishment demux on every inbound Init frame; the result is
    /// `local_offer && peer_offer`, finalized at the Init exchange.
    ///
    /// R311y507 — this is the CAPABILITY half only. With an authenticator
    /// installed the capability is no longer sufficient: `is_shm` is additionally
    /// gated on the CHALLENGE-RESPONSE completing
    /// ([`Self::shm_recv_open_syn`] / [`Self::shm_recv_open_ack`]), so a peer
    /// that offers SHM but cannot map our memory ends up with `is_shm = false`.
    #[cfg(feature = "session-extshm")]
    pub fn negotiate_shm_against_peer(&self, peer_offered: bool) {
        self.fact_is_shm(|s| *s &= peer_offered);
    }

    /// session-extshm (R311y507) — what counts as "the peer offered SHM" on an
    /// inbound Init chain, which depends on WHICH mechanism this node is running.
    ///
    /// With an authenticator installed the peer's offer is the presence of
    /// zenoh's real `init::ext::Shm` (a ZBuf), because that is the only SHM
    /// extension a conforming peer sends — there is no separate capability
    /// marker upstream, the challenge IS the offer. Without one, it is the
    /// pre-R311y507 UNIT marker.
    ///
    /// Keeping the UNIT predicate for both would clear the capability the moment
    /// a peer spoke the real protocol: the acceptor's `&=` would drive `is_shm`
    /// false on the initiator's challenge and it would then stage no answer at
    /// all. Measured — that is exactly what happened before this existed, and it
    /// presented as "the challenge-response never completes".
    #[cfg(all(feature = "session-extshm", feature = "codec-init-body"))]
    pub fn shm_peer_offered(&self, extensions: &[ExtEntryOwned]) -> bool {
        if self.shm_auth_installed() {
            crate::extshm::peer_shm_zbuf_body(extensions).is_some()
        } else {
            crate::extshm::peer_offered_shm(extensions)
        }
    }

    /// session-extshm (R311y507) — install this node's SHM authenticator at
    /// bring-up, BEFORE the handshake drives (the `set_shm_offer`
    /// config-at-bringup discipline). Until this is called the dispatch is empty
    /// and wz emits no `init::ext::Shm` at all, which is byte-identical to a
    /// peer that does no SHM (zenoh's `auth_shm: None`).
    ///
    /// The authenticator is the `std` half — a real POSIX segment — so it is
    /// injected from the AP runtime rather than constructed here.
    #[cfg(feature = "session-extshm")]
    pub fn install_shm_auth(
        &self,
        authenticator: alloc::boxed::Box<dyn crate::extshm::ShmAuthenticator + Send + Sync>,
    ) {
        R::with_own_lock(&self.shm_auth, |d| {
            *d = crate::extshm::ShmAuthDispatch::install(authenticator)
        });
    }

    /// Whether a SHM authenticator is installed — i.e. whether this session can
    /// take part in the challenge-response at all. Read by the stage seams so a
    /// deploy without one keeps the pre-R311y507 wire.
    #[cfg(feature = "session-extshm")]
    pub fn shm_auth_installed(&self) -> bool {
        R::with_own_lock(&self.shm_auth, |d| d.is_installed())
    }

    /// Step 1 (INITIATOR) — the `init::ext::Shm` for our InitSyn: our segment id.
    #[cfg(feature = "session-extshm")]
    pub fn shm_send_init_syn(&self) -> Option<ExtEntryOwned> {
        R::with_own_lock(&self.shm_auth, |d| d.send_init_syn())
    }

    /// Step 2a (ACCEPTOR) — map the initiator's segment and remember its
    /// challenge. Never refuses the link: a body that does not decode is ignored, as zenoh
    /// 1.10.x ignores it.
    #[cfg(feature = "session-extshm")]
    pub fn shm_recv_init_syn(&self, extensions: &[ExtEntryOwned]) {
        R::with_own_lock(&self.shm_auth, |d| d.recv_init_syn(extensions));
        // R3123 -- a new establishment is a new peer: this link lets go of the handoff it opened
        // from the last one, so nothing is written to counters that are no longer in play.
        self.withdraw_shm_rx();
    }

    /// R3123 -- withdraw the handoff this LINK opened from its last peer. Reported once to
    /// whoever takes the update, so a registry stops writing those counters.
    #[cfg(feature = "session-extshm")]
    fn withdraw_shm_rx(&self) {
        R::with_mutex_mut(&self.link.shm_rx, |slot| slot.set(None));
    }

    /// Step 2b (ACCEPTOR) — echo the initiator's challenge plus our segment id.
    #[cfg(feature = "session-extshm")]
    pub fn shm_send_init_ack(&self) -> Option<ExtEntryOwned> {
        R::with_own_lock(&self.shm_auth, |d| d.send_init_ack())
    }

    /// Step 3a (INITIATOR) — validate the echo against our own challenge, then
    /// map the acceptor's segment. A failure here is not an error: it clears the
    /// SHM capability and the session continues without shared memory.
    #[cfg(feature = "session-extshm")]
    pub fn shm_recv_init_ack(&self, extensions: &[ExtEntryOwned]) {
        // The `installed` guard is NOT optional: without an authenticator
        // `recv_init_ack` reports `false` because there is no exchange to
        // complete, and clearing on that would tear the SHM capability off every
        // deploy still using the UNIT offer/reflect. Measured — it broke the
        // pre-R311y507 wz<->wz SHM e2e, which is what the guard is here for.
        let (installed, proved) = R::with_own_lock(&self.shm_auth, |d| {
            (d.is_installed(), d.recv_init_ack(extensions))
        });
        // R3123 -- the same withdrawal as the acceptor's InitSyn: a new establishment.
        self.withdraw_shm_rx();
        if installed && !proved {
            self.fact_is_shm(|s| *s = false);
        }
    }

    /// Step 3b (INITIATOR) — the `open::ext::Shm` for our OpenSyn: the challenge
    /// we read out of the acceptor's segment.
    #[cfg(feature = "session-extshm")]
    pub fn shm_send_open_syn(&self) -> Option<ExtEntryOwned> {
        let reliable = self.link.is_reliable_by_protocol();
        let declaration = R::with_own_lock(&self.shm_auth, |d| d.send_open_syn(reliable))?;
        Some(self.keep_declared_handoff(declaration))
    }

    /// R3122 -- the link that sends an Open message keeps the handoff whose counters the
    /// message declared, in place of the one it kept for an earlier establishment (which drops,
    /// and returns its counters), and the extension goes on to the wire.
    #[cfg(feature = "session-extshm")]
    fn keep_declared_handoff(
        &self,
        declaration: crate::extshm::ShmOpenDeclaration,
    ) -> ExtEntryOwned {
        let crate::extshm::ShmOpenDeclaration { ext, tx } = declaration;
        let previous = self.link.tx.replace_shm_handoff(tx);
        // Dropped after the lock is released: a handoff that drops gives its counters back and
        // lets go of every chunk it kept.
        drop(previous);
        ext
    }

    /// Step 4a (ACCEPTOR) — the initiator's echo of OUR challenge. This is where
    /// the ACCEPT side's `is_shm` is finally decided (zenoh sets
    /// `negotiated_to_use_shm` in `recv_open_syn`), so an installed
    /// authenticator turns the capability flag into a proof-gated one.
    ///
    /// `Err` when the initiator proposed shared memory in a way this node cannot honour (zenoh
    /// 1.10.2 refuses the link rather than run plain beside a peer that sends descriptors); the
    /// caller fails the establishment.
    #[cfg(feature = "session-extshm")]
    pub fn shm_recv_open_syn(
        &self,
        extensions: &[ExtEntryOwned],
    ) -> Result<(), crate::extshm::ShmAuthError> {
        let (installed, received) = R::with_own_lock(&self.shm_auth, |d| {
            (d.is_installed(), d.recv_open_syn(extensions))
        });
        // R3123 -- the handoff opened from the counters the peer named is kept by THIS link.
        R::with_mutex_mut(&self.link.shm_rx, |slot| slot.apply(received.rx));
        if installed && !received.accepted {
            self.fact_is_shm(|s| *s = false);
        }
        received.refusal.map_or(Ok(()), Err)
    }

    /// Step 4b (ACCEPTOR) — confirm with the literal `1`, and only when the
    /// exchange completed.
    #[cfg(feature = "session-extshm")]
    pub fn shm_send_open_ack(&self) -> Option<ExtEntryOwned> {
        let negotiated = self.is_shm();
        let reliable = self.link.is_reliable_by_protocol();
        let declaration =
            R::with_own_lock(&self.shm_auth, |d| d.send_open_ack(negotiated, reliable))?;
        Some(self.keep_declared_handoff(declaration))
    }

    /// Step 4c (INITIATOR) — the acceptor's confirmation, which is where the
    /// OPEN side's `is_shm` is decided (zenoh `recv_open_ack`).
    ///
    /// `Err` when the acceptor offered shared memory and its OpenAck commits it to it in a way
    /// this node cannot honour (zenoh 1.10.2 refuses the link); the caller fails the
    /// establishment.
    #[cfg(feature = "session-extshm")]
    pub fn shm_recv_open_ack(
        &self,
        extensions: &[ExtEntryOwned],
    ) -> Result<(), crate::extshm::ShmAuthError> {
        let (installed, received) = R::with_own_lock(&self.shm_auth, |d| {
            (d.is_installed(), d.recv_open_ack(extensions))
        });
        // R3123 -- kept by THIS link, as the acceptor's is.
        R::with_mutex_mut(&self.link.shm_rx, |slot| slot.apply(received.rx));
        if installed && !received.accepted {
            self.fact_is_shm(|s| *s = false);
        }
        received.refusal.map_or(Ok(()), Err)
    }

    /// R3040 -- what changed in the means of acknowledging the peer's
    /// shared-memory slices since the last call: `None` for nothing, `Some(Some(h))`
    /// for a handoff opened by the Open exchange, `Some(None)` for the loss of the
    /// old one. The holder that counts received slices (the subscriber registry)
    /// takes it on each dispatch iteration, so a handoff reaches it whenever the
    /// exchange completes and is withdrawn when a new establishment begins.
    #[cfg(feature = "session-extshm")]
    pub fn shm_take_handoff_update(
        &self,
    ) -> Option<Option<alloc::boxed::Box<dyn crate::extshm::ShmHandoff>>> {
        // R3123 -- this link's, whichever link of the session asks.
        R::with_mutex_mut(&self.link.shm_rx, |slot| slot.take_update())
    }

    #[cfg(feature = "action-trace")]
    pub fn trace_snapshot(&self) -> ActionTrace {
        self.fact_trace(|t| t.clone_via_copy())
    }

    /// Count one run of an action in the trace (`count` names its counter). A build without
    /// `action-trace` keeps no trace, and the count is no code at all: no lock is taken for it.
    #[inline(always)]
    pub(crate) fn note_action(&self, count: impl FnOnce(&mut ActionTrace)) {
        #[cfg(feature = "action-trace")]
        self.fact_trace(count);
        #[cfg(not(feature = "action-trace"))]
        let _ = count;
    }

    /// The reason the session FSM staged for this link's Close frame: the
    /// last `set_close_reason_*` the machine ran on its way into `Closing`,
    /// or `None` when this transport has run none (a peer close, a link loss,
    /// an accept that timed out silently, or nothing yet).
    pub fn close_reason(&self) -> Option<CloseReason> {
        self.link.close_reason()
    }

    /// [`Self::close_reason`] as its word (`CloseReason::word_of`), zero for none: what a holder
    /// that carries the reason on without reading it keeps.
    pub fn close_reason_word(&self) -> u64 {
        self.link.close_reason_word()
    }

    /// Initiator-side inbound dispatch — parse the wire bytes, and if
    /// the frame is `Init` with the `_Z_FLAG_T_INIT_A` discriminator
    /// set (i.e. peer InitAck), capture the cookie payload into
    /// `inbound_cookie` so the next OpenSyn echoes it verbatim per
    /// RFC §5.M.
    ///
    /// Returns the parsed `InboundFrame` so the caller can drive the
    /// session FSM (`Engine::process_event`) with the typed event;
    /// `handle_inbound` itself does not advance the FSM — that wiring
    /// belongs in a follow-up round when the inbound-event channel
    /// from `LinkDriver::poll_event` lands.
    pub fn handle_inbound(&self, bytes: &[u8]) -> Result<InboundFrame, InboundParseError> {
        self.handle_inbound_consuming(bytes).map(|(frame, _)| frame)
    }

    /// R311ke — seed the RX SN gate baselines from the peer's announced
    /// `initial_sn` (peer.c:212-214: both channels one before, so the first
    /// frame at `initial_sn` passes), on the ring the negotiated caps give, which
    /// their writer set on the gates with them.
    ///
    /// R2782 — called by the two admissions, [`Self::admit_open_syn`] and
    /// [`Self::admit_open_ack`], inside the hold in which they write the rest of what
    /// an admitted Open takes, and by nothing at parse time.
    ///
    /// The rule the peer's fragments are staged under is written with the seed, from the patch
    /// level the Init exchange settled in `facts`, so a fragment reads it off the receive state.
    // Under the condition of `admit_open_ack`, which holds wherever `admit_open_syn`'s does.
    #[cfg(all(
        feature = "codec-open-body",
        any(
            wz_frame_admission,
            all(test, feature = "alloc", not(feature = "session-slot"))
        )
    ))]
    fn seed_rx_sn(&self, facts: &SessionFacts, initial_sn: u64) {
        self.peer.gates().seed(crate::sn::from_wire(initial_sn));
        self.peer.read_chains_at(
            facts
                .handshake
                .negotiated_patch
                .unwrap_or(crate::extpatch::NO_PATCH),
        );
    }

    /// R2782 — everything an ADMITTED OpenSyn does to the acceptor, in one
    /// place and in upstream's order: rebuild the handshake's state from the
    /// cookie, spend the nonce that admitted it, then take the peer's
    /// `initial_sn` and lease on the rebuilt state.
    ///
    /// Upstream's `recv_open_syn` checks the cookie's nonce against the one
    /// its driver carried out of `send_init_ack`, rebuilds from the cookie,
    /// and only then reads the OpenSyn's lease and `initial_sn` —
    /// `io/zenoh-transport/src/unicast/establishment/accept.rs` @ `// Rebuild the state from the cookie`.
    /// Its nonce is a value on that one call's stack, so a second OpenSyn has
    /// nothing to match. wz's lives in a slot, and MEASURED at R2782: a
    /// replay of the admitting OpenSyn after `Established` was admitted
    /// again, reset the RX SN baseline, and a frame the session had already
    /// delivered was delivered a second time. Spending the nonce here is
    /// what makes the slot behave like the stack value -- the next handshake
    /// draws its own at InitAck ([`Self::draw_cookie_nonce`]).
    // Called from the admission of a frame walk alone (`drive::decide_admitted`) and by the
    // bundle's tests, in the builds those compile in.
    #[cfg(all(
        feature = "codec-open-body",
        feature = "session-unicast-accept",
        any(
            wz_frame_admission,
            all(test, feature = "alloc", not(feature = "session-slot"))
        )
    ))]
    pub(crate) fn admit_open_syn(&self, lease: u64, initial_sn: u64) {
        // Under `handshake-cookie = fixed` the acceptor held what it negotiated and the
        // cookie carries nothing to restore, as in a build without the stateless acceptor
        // (`accept-cookie`), which holds every accept.
        #[cfg(feature = "accept-cookie")]
        if !self.fixed_cookie() {
            self.restore_accept_state_from_cookie();
        }
        self.with_facts(|f| {
            f.cookie_nonce = None;
            // R311ke — the peer's announced initial_sn seeds the RX gate on the
            // ring the restored caps give (peer.c:212-214).
            self.seed_rx_sn(f, initial_sn);
            // R311kv — the peer's advertised lease (ms, R311ku boundary
            // projection) for the deadline comparator's min(); pico adopts it at
            // OpenSyn arrival (unicast/transport.c:269), which on its accept path
            // is after the cookie is judged.
            self.fact_peer_open_lease_ms(|slot| *slot = Some(lease));
            // A shorter lease adopted brings both deadlines earlier.
            self.link.rearm();
        });
    }

    /// R2782 — the initiator's admission predicate for an OpenAck: one is
    /// awaited only between sending the OpenSyn and taking an OpenAck. A
    /// question, so it only reads; `admit_open_ack` (crate-private, so a
    /// code span rather than a link) asks it again in the hold in which it
    /// takes the OpenAck.
    pub fn open_ack_awaited(&self) -> bool {
        self.fact_awaiting_open_ack(|s| *s)
    }

    /// Hold `bytes`, the establishment answer this session just sent, for a replay
    /// ([`Self::resend_held_answer`]). Nothing is held in a build whose domain leaves
    /// `ignore-and-replay` out, nor for a session that runs under another value; on
    /// `session-slot` an answer past [`HELD_ANSWER_MAX`] leaves the hold empty, and on every
    /// other profile the hold takes the answer whole.
    #[cfg(wz_held_answer)]
    fn hold_handshake_answer(&self, bytes: &[u8]) {
        if !matches!(
            self.params.policy.handshake_stray_message(),
            crate::policy::HandshakeStrayMessage::IgnoreAndReplay
        ) {
            return;
        }
        for slot in &self.held_answer {
            R::with_mutex_mut(slot, |held| {
                held.clear();
                // Refused whole only by the fixed hold of `session-slot`; a growing hold takes
                // any answer.
                if held.extend_from_slice(bytes).is_err() {
                    held.clear();
                }
            });
        }
    }

    /// Let go of the held answer: the establishment it belongs to is over.
    #[cfg(wz_held_answer)]
    fn release_handshake_answer(&self) {
        for slot in &self.held_answer {
            R::with_mutex_mut(slot, |held| held.clear());
        }
    }

    /// The bytes of the held establishment answer, if one is held: what a replay sends.
    #[cfg(wz_held_answer)]
    pub fn held_answer_len(&self) -> usize {
        self.held_answer
            .iter()
            .map(|slot| R::with_mutex_mut(slot, |held| held.len()))
            .sum()
    }

    /// Send the held establishment answer again, the very bytes that went out: `false` when
    /// none is held (the build holds none, the answer was too long for the hold of a
    /// `session-slot` build, or the link took no slot for it). The bytes are copied out of the
    /// hold before the send, which takes locks of its own.
    // Called from the admission of a frame walk alone (`drive::decide_admitted`) and by the
    // bundle's tests, in the builds those compile in.
    #[cfg(all(
        wz_held_answer,
        any(
            wz_frame_admission,
            all(
                test,
                feature = "alloc",
                not(feature = "session-slot"),
                feature = "tx-lend-only",
                feature = "codec-init-body",
                feature = "codec-open-body",
                feature = "session-unicast-open"
            )
        )
    ))]
    pub(crate) fn resend_held_answer(&self) -> bool {
        // A constant of the build: where the domain holds no slot, nothing below is reached.
        if HELD_ANSWER_SLOTS == 0 {
            return false;
        }
        let Some(slot) = self.held_answer.first() else {
            return false;
        };
        // The heap profile copies the bytes out of the hold before the send, which takes locks of
        // its own: a buffer as long as the answer.
        #[cfg(not(feature = "tx-lend-only"))]
        {
            let mut copy = HeldAnswer::default();
            let copied = R::with_mutex_mut(slot, |held| copy.extend_from_slice(&held[..]).is_ok());
            if !copied || copy.is_empty() {
                return false;
            }
            self.route().send_wire(
                &copy[..],
                crate::reliability::Reliability::Reliable,
                HANDSHAKE_LANE,
                crate::transport_tx::Handover::Queued,
            );
            true
        }
        // The lend-only send writes the bytes from the hold straight into the slot the link
        // lends, under the hold's lock alone: the slot is taken before and the frame sent after,
        // as the lend-only Init send writes its staged chain (`send_init_lent`), so no copy of
        // the answer is made.
        #[cfg(feature = "tx-lend-only")]
        {
            let len = R::with_mutex_mut(slot, |held| held.len());
            if len == 0 {
                return false;
            }
            self.send_control_lent(HANDSHAKE_LANE, len, ControlBody::HeldAnswer)
                .is_ok()
        }
    }

    /// R2782 — everything an ADMITTED OpenAck does to the initiator: stop
    /// awaiting one, then take the acceptor's `initial_sn` and lease. The
    /// mirror of [`Self::admit_open_syn`], and applied for the same reason:
    /// at parse time these ran on every OpenAck, and a replay after
    /// `Established` reset the RX SN baseline (MEASURED at R2782). The
    /// initiator's caps come off the InitAck and are held, so its seed has
    /// nothing to wait for but admission.
    ///
    /// The OpenAck is judged in the same hold: refused, and nothing of it taken, when no OpenAck
    /// is awaited (`open_ack_awaited`'s question) or when its `0x7` REMOTE-BOUND is present and
    /// invalid (`admit_peer_remote_bound`'s refusal). Its bound is taken with the rest; a session
    /// that does not read the regions takes none and refuses none.
    // Called from the admission of a frame walk alone (`drive::decide_admitted`) and by the
    // bundle's tests, in the builds those compile in.
    #[cfg(all(
        feature = "codec-open-body",
        any(
            wz_frame_admission,
            all(test, feature = "alloc", not(feature = "session-slot"))
        )
    ))]
    pub(crate) fn admit_open_ack(
        &self,
        lease: u64,
        initial_sn: u64,
        bound: Result<Option<crate::extbound::Bound>, crate::extbound::InvalidBound>,
    ) -> OpenAckAdmission {
        self.with_facts(|f| {
            if !f.handshake.awaiting_open_ack {
                return OpenAckAdmission::NotAwaited;
            }
            let bound = if self.reads_handshake_regions() {
                let Ok(bound) = bound else {
                    return OpenAckAdmission::BoundRefused;
                };
                bound
            } else {
                None
            };
            f.handshake.peer_remote_bound = bound;
            f.handshake.awaiting_open_ack = false;
            // R311ke — pico captures `_initial_sn_rx` from either Open body
            // (transport.c:196/270).
            self.seed_rx_sn(f, initial_sn);
            // R311kv — the OpenAck mirror of the OpenSyn lease capture (pico
            // unicast/transport.c:193).
            self.fact_peer_open_lease_ms(|slot| *slot = Some(lease));
            // A shorter lease adopted brings both deadlines earlier.
            self.link.rearm();
            OpenAckAdmission::Taken
        })
    }

    /// R311y632 (§17) — the same, told how many bytes the message occupied.
    ///
    /// The length is what lets a caller walk to the NEXT message of a batch,
    /// and one framing unit is a batch: zenoh holds a batch open instead of
    /// flushing it per message (`zenoh-transport-1.5.0/src/common/pipeline.rs:318`)
    /// and both reference receivers walk a received unit to its end. It is
    /// returned from HERE rather than measured by a second parse in the caller,
    /// because a second parse of a data frame copies the whole payload again.
    ///
    /// `0` means the extent is unknown — an unrecognised MID — and a caller
    /// walking a batch must stop rather than guess where the next message
    /// starts. See [`crate::inbound::parse_inbound_consuming`].
    pub fn handle_inbound_consuming(
        &self,
        bytes: &[u8],
    ) -> Result<(InboundFrame, usize), InboundParseError> {
        // Returned where it lies: `?` and an `Ok` around it would be two more copies of
        // the 712-byte frame in the frame of whatever inlines this.
        let parsed = crate::inbound::parse_inbound_consuming_under(self.chain_rules(), bytes);
        if let Ok((frame, _)) = &parsed {
            self.observe_inbound(frame, ReadClock);
        }
        parsed
    }

    /// [`Self::observe_control`] for a decoded message. It reads the frame where it lies: an
    /// `InboundFrame` is 712 bytes on the fixed profile, and a by-value pass (a parameter, a
    /// destructuring, a returned tuple) is one more such slot in the frame of the dispatch that
    /// inlines it.
    fn observe_inbound<X: Receipt>(&self, frame: &InboundFrame, receipt: X) {
        self.observe_control(&frame.control_facts(), receipt);
    }

    /// What the link records about one received transport message, whichever read it: the
    /// handshake facts it carries and the RX-activity stamp, made as `receipt` says
    /// ([`Receipt`]). Total: a message read is always taken, so it cannot fail.
    pub(crate) fn observe_control<X: Receipt>(
        &self,
        facts: &crate::inbound::ControlFacts<'_>,
        receipt: X,
    ) {
        // Under `handshake-stray-message = ignore` an Init or Open that reaches an established
        // session belongs to an establishment that is over: it records no handshake fact and is
        // no sign of the peer's life, so it neither overwrites what the session negotiated nor
        // keeps a silent peer's lease alive. The dispatch drops it after this.
        #[cfg(any(feature = "codec-init-body", feature = "codec-open-body"))]
        if facts.handshake_message().is_some()
            && crate::handshake_stray::established_drops_silently(
                self.params.policy.handshake_stray_message(),
            )
            && self.is_established()
        {
            return;
        }
        match facts {
            // An Init's facts are the admission's (`Self::admit_init`), recorded once the session's
            // step has taken the message, so an Init the step drops takes nothing.
            #[cfg(all(feature = "codec-open-body", feature = "session-unicast-accept"))]
            crate::inbound::ControlFacts::Open(crate::inbound::OpenFacts {
                is_ack: false,
                cookie: Some(cookie),
                ..
            }) => {
                // R89 — Accepting-side OpenSyn arrival: capture the
                // echoed cookie so the `cookie_valid()` guard can
                // re-HMAC peer_zid and compare against this slot.
                // Closes the loop opened by R86 (outbound cookie
                // mint) — RFC §5.M anti-amplification on both
                // sides of the handshake.
                self.fact_inbound_opensyn_cookie(|slot| {
                    crate::session_init_params::store_session_bytes(slot, cookie);
                });
                // R2782 — the cookie is the ONLY thing taken off an OpenSyn
                // here, because the admission predicate needs it. The RX SN
                // seed and the lease capture that stood here are applied
                // once the frame is ADMITTED, by [`Self::admit_open_syn`]:
                // both were writes on a frame nobody had judged yet, and a
                // replayed or stray OpenSyn used them to move the RX
                // baseline and the peer lease of a session already running.
            }
            // R2782 — an OpenAck takes nothing at parse time. Its RX SN seed
            // and lease used to be applied here, on every OpenAck; they are
            // now [`Self::admit_open_ack`]'s, applied only to the one OpenAck
            // the initiator is awaiting.
            _ => {}
        }
        // R311la — RX-activity stamp, the zenoh-pico `_received` parity
        // point (unicast/rx.c:88 sets the flag for EVERY successfully
        // decoded transport message, and the lease task expires only
        // when nothing arrived in the window, lease.c:141-149). The
        // former R72b stamp lived in the KeepAlive arm alone, so a peer
        // sending only data frames was expired after one lease window —
        // and the R311kx TX suppression guarantees a busy peer sends no
        // KeepAlives, making the gap live. An unread message is excluded: pico
        // never reaches its stamp for an unrecognized MID (the decode
        // fails before rx.c:88), and the FSM tears the session down on
        // the FramingError projection anyway. R294 — the stamp shares
        // the monotonic epoch with the drive loop's clock.
        if !matches!(facts, crate::inbound::ControlFacts::Unread(_)) {
            receipt.stamp(self);
        }
    }

    /// What an Init the session's step admitted carries, recorded: the peer's zid, role and sizing
    /// caps, and an InitAck's cookie. The admission of a handshake message
    /// (`drive::decide_admitted`) records it, once the machine's step is the one that takes this
    /// Init and the accepting side's admission let it in, with what the Init's extensions answer
    /// (`Self::admit_init_with`), so an Init the step drops, a repeat under
    /// `handshake-stray-message = ignore` among them, overwrites nothing the step recorded; the
    /// Open's facts are taken the same way (`Self::admit_open_syn`, `Self::admit_open_ack`). A host
    /// or a test that stands a session at that step without its machine records an Init's own
    /// facts through this.
    #[cfg(feature = "codec-init-body")]
    pub fn admit_init(&self, facts: &crate::inbound::ControlFacts<'_>) {
        if let crate::inbound::ControlFacts::Init(init) = facts {
            self.with_facts(|f| self.record_init(f, init));
        }
    }

    /// The facts of the admitted Init `init` written into the session's facts `f`, which the
    /// caller holds. A peer's InitSyn is recorded only by a build with the accepting role: without
    /// it it is no event (`inbound::control_event`) and what it carries is the acceptor's, the
    /// zid the cookie binds and the caps its InitAck answers.
    #[cfg(feature = "codec-init-body")]
    fn record_init(&self, f: &mut SessionFacts, init: &crate::inbound::InitFacts<'_>) {
        if !init.is_ack && !cfg!(feature = "session-unicast-accept") {
            return;
        }
        // The zid the read made (`InitFacts::zid`): both reads refuse an INIT whose zid is no
        // zid, and a frame built by hand that names none records none. R311qh — it is the
        // role-agnostic routing identity on either side, so a held face exposes its remote
        // peer's zid whichever side opened it; R86 — on the accepting side it is also the zid the
        // next InitAck's cookie is HMAC-bound to (RFC §5.M), a slot an InitAck never touches
        // (`r86_handle_inbound_init_ack_does_not_overwrite_peer_zid`: cross-role confusion).
        let zid = init.zid;
        #[cfg(feature = "session-unicast-accept")]
        if !init.is_ack {
            f.handshake.inbound_peer_zid = zid;
        }
        f.handshake.remote_peer_zid = zid;
        // R311td — the peer's WhatAmI role (raw 2-bit wire form) alongside its zid, off either
        // Init (a face may be opened from either side); the routing boundary maps wire -> the
        // graph's API-form role. The gossip-policy prerequisite ("F1").
        f.handshake.peer_whatami = Some(init.whatami);
        // An InitAck's cookie, echoed on the OpenSyn.
        if let Some(cookie) = init.cookie.filter(|_| init.is_ack) {
            crate::session_init_params::store_session_bytes(
                &mut f.handshake.inbound_cookie,
                cookie,
            );
        }
        // The peer's sizing caps, wire-identical on InitSyn and InitAck. R311kb — the initiator
        // adopts the acceptor's (already-capped) final values off the InitAck, as zenoh-pico's
        // client arm does (unicast/transport.c `_z_unicast_transport_create` reads
        // `param._seq_num_res` from the InitAck), so both roles resolve the same SN ring
        // ([`Self::negotiated_sn_mask`]); R121d — the acceptor holds the InitSyn's, so
        // `init_ack_params` enforces the wire-spec `InitAck.size <= InitSyn.size` rule on its
        // InitAck (zenoh-pico unicast/transport.c:123-140 rejection condition).
        let caps =
            PeerInitCaps::from_init_body(init.s.map(|s| s.sn_res), init.s.map(|s| s.batch_size));
        #[cfg(all(feature = "link-settings", feature = "session-unicast-accept"))]
        let caps = if init.is_ack {
            caps
        } else {
            f.handshake.answer_node(caps)
        };
        self.write_peer_init_caps(&mut f.handshake.inbound_peer_init_caps, Some(caps));
    }

    /// The RX-activity stamp at a reading of the session's clock taken here ([`ReadClock`]).
    // Out of line: every receive path that stamps so takes it, and the clock read and lock it
    // inlines were copied into each.
    #[inline(never)]
    pub(crate) fn stamp_rx_activity(&self) {
        self.link.note_received_at(self.clock.now_monotonic_ms());
        self.paced_heard();
    }

    /// The RX-activity stamp at `now_ms`, a reading of this session's clock its caller already
    /// holds ([`TurnTime`]). A `Frame` read where its unit lies (`drive::dispatch_datagram`, under
    /// `codec-frame`) takes it at the time of the turn that read the datagram, and nothing else of
    /// [`Self::observe_control`]: a Frame carries no handshake fact.
    #[inline]
    pub(crate) fn stamp_rx_activity_at(&self, now_ms: u64) {
        self.link.note_received_at(now_ms);
        self.paced_heard();
    }

    /// The link received a transport message, which a sender pacing its window reads as a turn
    /// of a conversation (`Self::pace_link_window`). Nothing in a build with no such window.
    #[inline]
    fn paced_heard(&self) {
        #[cfg(all(feature = "paced-window", target_has_atomic = "ptr"))]
        self.tx.conduits.paced_heard();
    }

    /// R2678 (`session-close-ingress`) — ask this session to close.
    ///
    /// Sets the request; it is the drive loop that acts on it, through
    /// [`crate::drive::check_requested_close`]. Idempotent by construction: a
    /// second request before the loop drains changes nothing, because the
    /// session can only be closed once and the slot records "asked", not "how
    /// many times".
    ///
    /// The caller is an ingress with no access to the FSM engine — see
    /// [`SessionCore::out_of_band`] for why that separation is deliberate
    /// rather than incidental.
    #[cfg(feature = "session-close-ingress")]
    pub fn request_close(&self) {
        self.core.out_of_band.raise(|s| {
            s.close = true;
            s.close_ordered = true;
        });
    }

    /// Whether a close has ever been asked of this session through
    /// [`Self::request_close`]: true from the first request on, whether or not
    /// the drive loop has raised it yet. A session the peer or a timeout closed
    /// first is not reported here; it leaves the node's session table when its
    /// drive loop ends.
    #[cfg(feature = "session-close-ingress")]
    pub fn close_ordered(&self) -> bool {
        self.core.out_of_band.take(|s| s.close_ordered)
    }

    /// R2678 — take the close request, if one is standing.
    ///
    /// Take-once: the drive loop drains it and raises the FSM event, and a later iteration must not
    /// raise it again. `SessionClose` is idempotent in the machine (Closing has
    /// no `session.close` transition), but a slot that kept returning `true`
    /// would make every subsequent iteration do work for a session that is
    /// already on its way out.
    #[cfg(feature = "session-close-ingress")]
    pub fn take_requested_close(&self) -> bool {
        self.core
            .out_of_band
            .take(|s| core::mem::replace(&mut s.close, false))
    }

    /// The peer closed this session at session scope on THIS link: the whole
    /// transport ends, and every other link of it is told through the session.
    ///
    /// Upstream's receiver deletes the transport on a Close with `session` set
    /// and removes only the link it arrived on otherwise
    /// (`io/zenoh-transport/src/unicast/universal/rx.rs` @ `if session {`), and
    /// its delete closes each remaining link without a Close message of its own
    /// (`io/zenoh-transport/src/unicast/universal/link.rs` @
    /// `self.link.close(None).await`). This link ends by
    /// the Close itself, so it is marked as having taken the deletion; each
    /// other link's loop takes it once ([`Self::take_transport_deleted`]) and
    /// ends as on a peer Close, which writes no frame.
    #[cfg(feature = "transport-multilink")]
    pub fn peer_deleted_transport(&self) {
        R::with_mutex_mut(&self.link.transport_deletion_taken, |taken| *taken = true);
        self.core.out_of_band.raise(|s| s.transport_deleted = true);
    }

    /// Whether the peer has deleted this session's transport
    /// ([`Self::peer_deleted_transport`]): a link of it that leaves is not to be
    /// re-added, since the others are leaving too.
    #[cfg(feature = "transport-multilink")]
    pub fn transport_deleted(&self) -> bool {
        self.core.out_of_band.take(|s| s.transport_deleted)
    }

    /// Take the deleted transport for THIS link: true once per link after the
    /// peer deleted it, and never for the link the deletion arrived on.
    #[cfg(feature = "transport-multilink")]
    pub fn take_transport_deleted(&self) -> bool {
        if !self.transport_deleted() {
            return false;
        }
        R::with_mutex_mut(&self.link.transport_deletion_taken, |taken| {
            !core::mem::replace(taken, true)
        })
    }

    /// [`OutOfBand::signalled`] for this link's loop: it also resolves while the
    /// peer's deletion of the transport is owed to this link.
    pub fn out_of_band_signalled(&self) -> OutOfBandSignalled<'_, R> {
        #[cfg(feature = "transport-multilink")]
        {
            let deletion_owed =
                !R::with_mutex_mut(&self.link.transport_deletion_taken, |taken| *taken);
            OutOfBandSignalled {
                slot: &self.core.out_of_band,
                deletion_owed,
            }
        }
        #[cfg(not(feature = "transport-multilink"))]
        {
            self.core.out_of_band.signalled()
        }
    }

    /// R2923 — ask the drive loop to end this session as unresponsive: a
    /// message that may not be dropped found no room on its link in
    /// `wait_before_close`. The machine takes it to `Closed` and writes no
    /// Close frame; a caller that owes the peer one writes it first
    /// ([`Self::close_for_capacity`]). Staged, not raised, for the reason
    /// `request_close` gives: the sender is not the loop.
    pub fn request_congestion_close(&self) {
        // Ordered before the request is staged, so a send made after the drive loop takes the
        // request is refused too.
        self.core.out_of_band.congestion_close_ordered.raise();
        self.core.out_of_band.raise(|s| s.tx_congested = true);
    }

    /// Whether a close for congestion has been ordered of this session: from that moment a send
    /// to it is refused at once ([`SendWireError::TransportUnavailable`]), where it would have
    /// waited out `wait_before_close` again on a link already known not to take it.
    pub fn congestion_close_ordered(&self) -> bool {
        self.core.out_of_band.congestion_close_ordered.is_raised()
    }

    /// A blocking message found no room in its deadline: settle what that costs, by the
    /// `tx-expiry-keeps-session` policy ([`TxExpiry`]). Upstream's answer closes the session
    /// ([`Self::request_congestion_close`]); the policy's keeps it, and the caller reports the
    /// drop to the sender. The one place both senders ask, so the two cannot disagree.
    pub fn settle_blocking_expiry(&self) -> TxExpiry {
        let outcome = TxExpiry::of(&self.params.tx_queue);
        match outcome {
            TxExpiry::Closing => self.request_congestion_close(),
            // The link has stayed blocked for `TX_EXPIRY_CLOSE_AFTER` messages in a row, as the
            // session's snapshot holds it: the session is not kept any more. The message that
            // completes the run is still dropped and still reported, because it was: the sender
            // is told the transport was not available, and the close is the drive loop's, as
            // upstream's is.
            //
            // A build without the run keeps the session through every expiry, as zenoh-pico's
            // send that cannot write fails and leaves its session to the lease.
            TxExpiry::Kept => {
                #[cfg(feature = "tx-expiry-run")]
                {
                    let close_after = self.params.limits.tx_expiry_close_after();
                    if self
                        .core
                        .out_of_band
                        .take(|s| s.expiry_run.expired(close_after))
                    {
                        self.request_congestion_close();
                    }
                }
            }
        }
        outcome
    }

    /// Stop asking for keepalives for this session: the worker the machine starts on `Established`
    /// and stops when it leaves it, stopped from outside, at the cost of one store and the re-arm of
    /// the link's due. The first step of [`Self::close_for_capacity`], on its own so that a node closing
    /// many sessions can take them all off its keepalive service before it spends the time the
    /// closes take.
    pub fn stop_keepalives(&self) {
        #[cfg(feature = "transport-keepalive")]
        self.link.set_keepalive_armed(false);
    }

    /// Close this session because the node that holds it can no longer serve it: it is one of
    /// the newest of more sessions than the node's keepalive service sustains, and the node closes
    /// them so that the rest keep their leases. Three things, in this order, each for what the
    /// next would take too long to do:
    ///
    /// 1. The keepalive worker stops, so that this session stops asking for keepalives NOW. The
    ///    machine stops it when it leaves `Established`, which its drive loop does when it gets to
    ///    the close request; on a node short of CPU that is seconds, and for those seconds the
    ///    sessions being closed are the load the cut was meant to take off (measured: a router
    ///    that cut 1100 sessions to 137 saw its keepalives go on getting later, 2 s, 4 s, 7 s,
    ///    10 s, 12 s, because the 963 it had closed were still being served).
    /// 2. The peer is told, on the urgent write the keepalive takes, with the reason the node
    ///    gives a session it cannot serve (`UNRESPONSIVE`), so that it does not wait out its
    ///    lease for a node that has stopped speaking to it.
    /// 3. The close is requested of the machine ([`Self::request_congestion_close`]), which takes
    ///    the session down when its drive loop runs.
    pub fn close_for_capacity(&self) {
        self.close_and_take_down(CloseReason::Unresponsive);
    }

    /// Close this session because a second link to the same node replaces it: the link the
    /// node with the lower zid dialled is the one kept, so that both ends keep the same one
    /// ([`crate::link_admission`]). The three steps of [`Self::close_for_capacity`], with the
    /// reason zenoh gives a link refused for the node it already holds (`MAX_LINKS`), so the
    /// peer knows its link was not lost but superseded.
    pub fn close_for_replacement(&self) {
        self.close_and_take_down(CloseReason::MaxLinks);
    }

    /// Give this link a place in its node's admission ([`crate::link_admission::LinkAdmission`]),
    /// before the handshake runs: the handshake then asks the node twice, when the remote's zid is
    /// known and (the initiator) when the OpenAck is about to be taken, and a link the node refuses
    /// is closed with `MaxLinks` before the application has seen anything over it. `dialled` says
    /// whether this session dialled the link. A second install replaces the first, which is released.
    #[cfg(all(feature = "link-admission", target_has_atomic = "ptr"))]
    pub fn install_link_admission(
        &self,
        authority: alloc::sync::Arc<dyn crate::link_admission::LinkAdmission>,
        dialled: bool,
    ) {
        let lease = crate::link_admission::LinkLease::new(authority, dialled);
        R::with_mutex_mut(&self.link.link_lease, |slot| *slot = Some(lease));
    }

    /// [`Self::install_link_admission`] with an admission the session lends from where it owns
    /// it: its owner is dropped after this link's actions, as the handle's maker answered for
    /// ([`crate::link_admission::LinkLease::placed`]).
    #[cfg(all(feature = "link-admission", target_has_atomic = "ptr"))]
    pub fn install_placed_link_admission(
        &self,
        authority: crate::placed::PlacedRef<dyn crate::link_admission::LinkAdmission>,
        dialled: bool,
    ) {
        let lease = crate::link_admission::LinkLease::placed(authority, dialled);
        R::with_mutex_mut(&self.link.link_lease, |slot| *slot = Some(lease));
    }

    /// The node's answer to the remote's zid, once known; `true` for a link the node does not
    /// guard. See [`crate::link_admission::LinkAdmission::reserve`].
    // Called from the admission of a frame walk alone (`drive::decide_admitted`).
    #[cfg(all(
        feature = "link-admission",
        target_has_atomic = "ptr",
        any(
            feature = "codec-init-body",
            all(feature = "codec-open-body", feature = "session-unicast-accept")
        ),
        wz_frame_admission
    ))]
    pub(crate) fn link_admitted(&self, remote_zid: Option<&SessionZid>) -> bool {
        // A link that ran the multilink extension asks as one of the session's links: the
        // extension's stages ran before this question at both ends (`drive::decide_admitted`).
        #[cfg(feature = "transport-multilink")]
        let joining = self.multilink_negotiated();
        R::with_mutex_mut(&self.link.link_lease, |slot| match slot {
            #[cfg(feature = "transport-multilink")]
            Some(lease) if joining => lease.reserve_joining(remote_zid),
            Some(lease) => lease.reserve(remote_zid),
            None => true,
        })
    }

    /// [`Self::link_admitted`] for the zid the InitSyn named, which the acceptor holds from its
    /// InitSyn: the node is asked first, and a link it does not guard is answered `true` without
    /// the zid being read at all. A guarded link's zid is copied out by value (a `SessionZid`
    /// holds its bytes inline), so no build allocates for the question, which the heap-free tests
    /// of the fixed-memory crates hold to: reading it with `peer_zid` is one `Vec` for every
    /// handshake. The two mutexes are taken one after the other and never nested.
    // Called from the admission of a frame walk alone (`drive::decide_admitted`).
    #[cfg(all(
        feature = "link-admission",
        target_has_atomic = "ptr",
        feature = "codec-open-body",
        feature = "session-unicast-accept",
        wz_frame_admission
    ))]
    pub(crate) fn link_admitted_for_remote(&self) -> bool {
        if !R::with_mutex_mut(&self.link.link_lease, |slot| slot.is_some()) {
            return true;
        }
        let zid = self.fact_remote_peer_zid(|slot| *slot);
        match zid {
            Some(zid) => self.link_admitted(Some(&zid)),
            // A link whose peer named no zid cannot collide with another.
            None => true,
        }
    }

    /// The node's answer to an initiator that is about to take the OpenAck; `true` for a link the
    /// node does not guard. See [`crate::link_admission::LinkAdmission::confirm`].
    // Called from the admission of a frame walk alone (`drive::decide_admitted`).
    #[cfg(all(
        feature = "link-admission",
        target_has_atomic = "ptr",
        feature = "codec-open-body",
        wz_frame_admission
    ))]
    pub(crate) fn link_confirmed(&self) -> bool {
        R::with_mutex_mut(&self.link.link_lease, |slot| match slot {
            Some(lease) => lease.confirm(),
            None => true,
        })
    }

    /// Whether the node had room for this link when it was opened; `true` for a link the node
    /// does not guard. A link it had none for is refused for the node being full and not for a
    /// second link to the node on the other end. See
    /// [`crate::link_admission::LinkAdmission::has_row`].
    // Called from the admission of a frame walk alone (`drive::decide_admitted`).
    #[cfg(all(
        feature = "link-admission",
        target_has_atomic = "ptr",
        any(feature = "codec-init-body", feature = "codec-open-body"),
        wz_frame_admission
    ))]
    pub(crate) fn link_has_row(&self) -> bool {
        R::with_mutex_mut(&self.link.link_lease, |slot| {
            slot.as_ref()
                .is_none_or(crate::link_admission::LinkLease::has_row)
        })
    }

    /// Whether this link is admitted by its node in its handshake: a lease of the node's admission
    /// is installed ([`Self::install_link_admission`]), as on every link of a node that admits
    /// its links (a tokio peer's or router's, and a cooperative session's under its
    /// `link-admission` policy). A peer's `MaxLinks` before the link is up then reads as the link
    /// refused; on a link with none, a client's among them, it is any Close, as upstream's open
    /// takes one.
    // Read by the admission of a frame walk alone (`drive::decide_admitted`).
    #[cfg(all(
        wz_frame_admission,
        feature = "link-admission",
        target_has_atomic = "ptr",
        feature = "codec-close"
    ))]
    pub(crate) fn admits_link(&self) -> bool {
        R::with_mutex_mut(&self.link.link_lease, |slot| slot.is_some())
    }

    /// This link has left its node's admission: its place is free for the next link to the same
    /// node. The node calls it when the link's face goes; the lease's drop does it otherwise.
    #[cfg(all(feature = "link-admission", target_has_atomic = "ptr"))]
    pub fn release_link_admission(&self) {
        R::with_mutex_mut(&self.link.link_lease, |slot| {
            if let Some(lease) = slot.as_ref() {
                lease.release();
            }
        });
    }

    /// The node this link's admission was last asked about, whatever the answer: the remote of a
    /// link that was refused for it, which [`Self::peer_zid`] may not name yet (an initiator
    /// refused at the InitAck has not taken the Init that carried the zid). `None` before the
    /// question, and for a link with no admission, which is every link of a build without
    /// `link-admission`: its engine asks it of a link it holds a face for either way.
    #[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
    pub fn link_admission_node(&self) -> Option<SessionZid> {
        #[cfg(feature = "link-admission")]
        {
            R::with_mutex_mut(&self.link.link_lease, |slot| {
                slot.as_ref()
                    .and_then(crate::link_admission::LinkLease::node)
            })
        }
        #[cfg(not(feature = "link-admission"))]
        {
            None
        }
    }

    /// The node refused this link during its handshake: the peer is told why, with the reason
    /// zenoh gives a link refused for the node it already holds (`MAX_LINKS`), and nothing was
    /// declared over it by either end.
    // Called from the admission of a frame walk alone (`drive::decide_admitted`).
    #[cfg(all(
        feature = "link-admission",
        target_has_atomic = "ptr",
        any(feature = "codec-init-body", feature = "codec-open-body"),
        wz_frame_admission
    ))]
    pub(crate) fn refuse_link(&self) {
        self.send_close_with_reason(CloseReason::MaxLinks);
    }

    /// The close [`Self::close_for_capacity`] and [`Self::close_for_replacement`] make: the
    /// keepalives stop now, the peer is told why on the
    /// urgent write, and the machine is asked to take the session down when its drive loop runs.
    fn close_and_take_down(&self, reason: CloseReason) {
        self.stop_keepalives();
        // Every profile tells the peer, the lend-only one included: the Close is the link's last
        // write, which the session lends nothing for. Upstream's close pushes a Close on every link of the
        // transport (`io/zenoh-transport/src/unicast/universal/transport.rs` @
        // `async fn close(&self, reason: u8) -> ZResult<()> {`); a transport it takes down as
        // unresponsive gets none
        // (`io/zenoh-transport/src/unicast/universal/tx.rs` @
        // `// Do not enqueue a Close frame on an unresponsive pipeline:`), as its push could wait
        // for a batch without end, which this one never does.
        #[cfg(all(feature = "codec-close", feature = "transport-keepalive"))]
        {
            #[cfg(feature = "transport-batching")]
            self.flush_open_batch();
            self.note_action(|t| {
                t.send_close_frame_with_reason = t.send_close_frame_with_reason.saturating_add(1)
            });
            self.hand_close(reason as u8, crate::transport_tx::Unframed::CloseAtOnce);
        }
        #[cfg(not(all(feature = "codec-close", feature = "transport-keepalive")))]
        let _ = reason;
        self.request_congestion_close();
    }

    /// How long a message that may not be dropped waits for room on this session's link before
    /// the session is closed as unresponsive (`transport/link/tx/queue/congestion_control/
    /// wait_before_close`, R2924). A sender that holds such messages itself, in place of
    /// waiting inside the send, owes the same deadline.
    pub fn wait_before_close(&self) -> core::time::Duration {
        core::time::Duration::from_micros(self.params.tx_queue.wait_before_close_us)
    }

    /// R2923 — take the congestion close request, if one is standing.
    pub fn take_congestion_close(&self) -> bool {
        self.core
            .out_of_band
            .take(|s| core::mem::replace(&mut s.tx_congested, false))
    }

    /// Whether this link's drive loop owes the session something asked of it from outside the
    /// loop, which `crate::drive::check_out_of_band` raises: a request staged on the session, or
    /// the transport deleted on another link and not yet taken by this one. Read only, so a
    /// driver that services the session only when something is due can ask it at every input.
    pub fn out_of_band_owed(&self) -> bool {
        self.core.out_of_band.staged() || self.transport_deletion_owed()
    }

    /// Whether the transport was deleted on another link and this one has not taken it yet; a
    /// build without multilink has no other link. The mutex is taken only when nothing is staged.
    fn transport_deletion_owed(&self) -> bool {
        #[cfg(feature = "transport-multilink")]
        {
            self.transport_deleted()
                && !R::with_mutex_mut(&self.link.transport_deletion_taken, |taken| *taken)
        }
        #[cfg(not(feature = "transport-multilink"))]
        {
            false
        }
    }

    /// R311kc — initiator-side InitAck params admission, the dispatcher
    /// pre-classify twin of [`Self::cookie_valid`] /
    /// [`Self::half_open_cap_available`]: every InitAck size parameter
    /// must be `<=` our InitSyn advertisement (`self.params`), the
    /// zenoh-pico `_Z_ERR_TRANSPORT_OPEN_SN_RESOLUTION` rejection
    /// condition (unicast/transport.c:123-140), the batch size only where the
    /// ABI states zenoh-pico's rule for it (`link_rx.wider_init_ack_batch`,
    /// [`crate::peer_init_caps::WiderInitAckBatch`]). `false` means the peer
    /// ENLARGED a parameter and the session must be rejected — the
    /// dispatcher drives the FSM's `framing.error` arm (Closing with
    /// `CloseReason::Invalid`, the wire's "invalid parameters" close
    /// reason) instead of admitting `InitAckReceived`.
    ///
    /// Validates the RAW wire fields the caller pulls off the decoded
    /// InitAck body — NOT the captured [`PeerInitCaps`] slot, whose
    /// defensive 0-normalization (wire 0 -> 65535, R311kj) would turn a
    /// conforming literal 0 into exactly the enlargement this guard
    /// rejects.
    #[cfg(feature = "codec-init-body")]
    pub fn init_ack_caps_acceptable(
        &self,
        sn_res_byte: Option<u8>,
        batch_size: Option<u16>,
    ) -> bool {
        !crate::peer_init_caps::init_ack_exceeds_advertisement(
            self.params.seq_num_res.wire_code(),
            self.params.req_id_res,
            // R311kj — compare against the EFFECTIVE advertisement,
            // i.e. exactly the value the InitSyn put on the wire (0 =
            // unset never reaches the wire), link-capped as it was sent.
            self.own_batch_advertisement(),
            self.params.link_rx.wider_init_ack_batch,
            sn_res_byte,
            batch_size,
        )
    }

    /// Names the node this session's dial is for (decision D4 of
    /// `docs/session-lifecycle-intent.md`): the InitAck must carry its zid, or
    /// the session closes with `CloseReason::Invalid` before the OpenSyn, which
    /// is where upstream checks it (`io/zenoh-transport/src/unicast/establishment/open.rs`
    /// @ `// Check if the expected_zid matches the peer's ZID`). `wire_zid` is the
    /// zid in its sixteen-byte form; a zid the wire or a routing graph spells
    /// shorter is read into it by [`crate::credential_identity::zid_from_wire`].
    ///
    /// The opener calls it once, before the handshake starts.
    pub fn expect_peer_zid(&self, zid: [u8; crate::credential_identity::CREDENTIAL_ZID_BYTES]) {
        self.with_facts(|facts| {
            let slot = &mut facts.handshake.expected_peer_zid;
            *slot = Some(zid)
        });
    }

    /// States the first sequence number this link announces in its Open, in place of the origin
    /// derived from the two zids: the engine that makes the link calls it before the handshake
    /// starts, for a link whose endpoint states one (`docs/design/zext-link-settings.md`, section
    /// 2.2). The Open announces it projected onto the negotiated ring, and the link's first frame
    /// carries it.
    #[cfg(feature = "link-settings")]
    pub fn state_initial_sn(&self, initial_sn: u64) {
        self.with_facts(|facts| facts.handshake.stated_initial_sn = Some(initial_sn));
    }

    /// States how a second link to this link's node, gone the other way, is judged against it,
    /// in place of the session's `crossing-links`: the engine that makes the link calls it before
    /// the handshake starts, for a link whose endpoint states one, and its supervisor reads it
    /// back ([`Self::stated_crossing`]) as the link reaches its node.
    #[cfg(feature = "link-settings")]
    pub fn state_crossing(&self, crossing: crate::policy::CrossingLinks) {
        self.with_facts(|facts| facts.handshake.stated_crossing = Some(crossing));
    }

    /// The crossing rule stated for this link: the statement's of the node it answers
    /// ([`Self::answer_nodes_with`]) where it states one, else its endpoint's
    /// ([`Self::state_crossing`]); `None` for the session's.
    #[cfg(feature = "link-settings")]
    pub fn stated_crossing(&self) -> Option<crate::policy::CrossingLinks> {
        self.with_facts(|facts| facts.handshake.stated_crossing_rule())
    }

    /// Hands this link, taken on a listener, the statements made for nodes: once its InitSyn names
    /// a node one is made for, the link answers it by that statement, over what its listener's
    /// statement opened it with. The node's width and batch bound the caps its InitAck answers,
    /// and its lease, keep-alive, origin and crossing are read in place of the link's own. The
    /// engine that takes the link calls it before the handshake starts; the bound of the
    /// handshake stays the listener's, the node being named after it began.
    #[cfg(all(feature = "link-settings", feature = "session-unicast-accept"))]
    pub fn answer_nodes_with(&self, answers: crate::link_settings::NodeAnswers) {
        self.with_facts(|facts| facts.handshake.node_answers = answers);
    }

    /// The statement of the node this link answers ([`Self::answer_nodes_with`]), once its
    /// handshake named one a statement is made for; `None` before, and for any other node.
    #[cfg(all(feature = "link-settings", feature = "session-unicast-accept"))]
    pub fn answered_node(&self) -> Option<crate::link_settings::LinkSettings> {
        self.with_facts(|facts| facts.handshake.answered_node)
    }

    /// Initiator-side InitAck identity admission, the dispatcher pre-classify
    /// beside [`Self::init_ack_caps_acceptable`]: `false` when this session's
    /// dial named a node ([`Self::expect_peer_zid`]) and the InitAck carries
    /// another zid. A dial that named no node admits every zid. The dispatcher
    /// then drives the FSM's `framing.error` arm, which closes with
    /// `CloseReason::Invalid`, upstream's reason for this check.
    #[cfg(feature = "codec-init-body")]
    pub fn init_ack_zid_acceptable(&self, init_ack_zid: &[u8]) -> bool {
        self.with_facts(|facts| facts.handshake.expected_peer_zid)
            .is_none_or(|expected| {
                crate::credential_identity::zid_is_bound(init_ack_zid, &expected)
            })
    }

    /// R311ke — per-channel inbound Frame/Fragment SN admission, the
    /// zenoh-pico `_z_sn_precedes` gate of unicast/rx.c:100-185: every
    /// inbound FRAME / FRAGMENT SN must half-window-follow the channel's
    /// last accepted SN; a pass stores it as the new baseline. `false`
    /// means stale / duplicate / reordered — the dispatcher drops the
    /// frame without advancing the FSM (pico's silent drop; TCP cannot
    /// produce it, UDP unicast can). The reliable-channel reassembly
    /// chain is cleared by the drive helper on rejection, mirroring
    /// pico's dbuf-clear (rx.c:112-113).
    pub fn admit_rx_frame_sn(&self, priority: Priority, reliable: bool, sn: u64) -> bool {
        !matches!(
            self.admit_rx_head(crate::peer_rx::RxHead {
                priority,
                reliable,
                sn
            }),
            crate::sn::RxAdmit::Stale
        )
    }

    /// [`Self::admit_rx_frame_sn`] with the gate's whole verdict: the same
    /// conduit and the same baseline move, and a forward jump of the sequence
    /// number reported as [`crate::sn::RxAdmit::Gap`] instead of folded into a
    /// pass. The head is judged by the session's one peer row, as a group's
    /// member's is by its own ([`crate::peer_rx::PeerRx::admit_head`]).
    pub fn admit_rx_head(&self, head: crate::peer_rx::RxHead) -> crate::sn::RxAdmit {
        // R311y215 — the SN gate is per-(priority, reliable) conduit; a non-QoS
        // session passes `Priority::DEFAULT` and gates on the single conduit. The conduit's
        // baseline and the ring the peer's capabilities give are words of the gates', so a frame
        // is judged under no lock.
        self.peer.admit_head(head)
    }

    /// Whether [`Self::admit_rx_frame_sn`] would admit `sn` on its conduit now: the gate's verdict
    /// read and not taken, its baseline left where it is. What a reader asks of a frame it may
    /// leave unread, so that one the gate would drop is not kept for later.
    pub fn rx_frame_sn_admits(&self, priority: Priority, reliable: bool, sn: u64) -> bool {
        self.peer
            .gates()
            .admits(priority, reliable, crate::sn::from_wire(sn))
    }

    /// Record that the peer's `DeclareFinal` of the initial interest arrived,
    /// which is what the `until-declarations-synced` mode of the
    /// `reliable-gap-reconnect` policy waits for. Called by
    /// [`Self::note_declare_finals_in`] for every inbound event; once set it
    /// stays until [`Self::reset_for_reopen`].
    pub fn note_peer_declarations_final(&self) {
        self.peer_declarations_final
            .store(true, core::sync::atomic::Ordering::Release);
    }

    /// Why the session's link ended is `cause`, unless a cause was told already: the first is
    /// kept, so a teardown that follows a loss does not tell over it.
    pub fn note_end_cause(&self, cause: crate::link::LinkCause) {
        let _ = self.end_cause.compare_exchange(
            0,
            cause.to_bits(),
            Ordering::AcqRel,
            Ordering::Acquire,
        );
    }

    /// Why the session's link ended ([`Self::note_end_cause`]); unstated while nothing was told.
    pub fn end_cause(&self) -> crate::link::LinkCause {
        crate::link::LinkCause::from_bits(self.end_cause.load(Ordering::Acquire))
            .unwrap_or(crate::link::LinkCause::UNSTATED)
    }

    /// The session's transport is closed whole: by this side, by the peer's Close of the
    /// session, or by a sender that found no room. Upstream closes such a transport without
    /// deleting its links (`io/zenoh-transport/src/unicast/universal/transport.rs` @
    /// `pub(super) async fn delete(&self) -> ZResult<()> {`),
    /// where a link that is lost is deleted before the transport its loss ends (`:185-219`).
    /// A build that does not tell the two ends apart (`transport-closed-whole` off) keeps
    /// nothing.
    pub fn note_closed_whole(&self) {
        #[cfg(feature = "transport-closed-whole")]
        self.closed_whole.store(true, Ordering::Release);
    }

    /// Whether the session's transport was closed whole ([`Self::note_closed_whole`]) rather
    /// than lost with its link; `false` while it stands, and always in a build that does not
    /// tell the two ends apart, where every departure is a lost link's.
    pub fn closed_whole(&self) -> bool {
        #[cfg(feature = "transport-closed-whole")]
        {
            self.closed_whole.load(Ordering::Acquire)
        }
        #[cfg(not(feature = "transport-closed-whole"))]
        {
            false
        }
    }

    /// Whether the peer's initial declarations have all arrived on this session
    /// ([`Self::note_peer_declarations_final`]). `false` before, and again after
    /// a reopen.
    pub fn peer_declarations_final_seen(&self) -> bool {
        self.peer_declarations_final
            .load(core::sync::atomic::Ordering::Acquire)
    }

    /// R121e / R311kb — outbound Frame sequence-number mint. Returns
    /// the SN for the next outbound Frame on `reliable`'s channel as a
    /// position on the ring of `sn_mask` ([`Self::negotiated_sn_mask`])
    /// and advances THAT channel's counter by one — zenoh-pico
    /// `_z_sn_increment` parity, closing the R121e explicit-modulo carry.
    /// R311y214 — the reliable and best-effort channels are independent
    /// rings ([`ConduitTxSn`](crate::transport_tx::ConduitTxSn)); `reliable` picks which.
    ///
    /// The first call on each channel returns `params.initial_sn & sn_mask`
    /// (both channels are seeded by `new_session_actions`; a conforming
    /// `initial_sn` is already on the ring, so the announced
    /// OpenSyn/OpenAck origin and the first wire SN agree); subsequent
    /// calls return successive ring positions. Masking a raw monotonic
    /// count IS the ring walk: consecutive counts project to
    /// ring-consecutive masked values, across both the mask seam and the
    /// `u64` wrap. Minted under the conduit's lock, as a send mints.
    pub fn next_outbound_frame_sn(
        &self,
        priority: Priority,
        reliable: bool,
        sn_mask: crate::sn::Sn,
    ) -> crate::sn::Sn {
        self.tx.mint(priority, reliable, sn_mask)
    }

    /// R311y215 (transport-qos) / R3122 -- the EFFECTIVE priority a message is routed on: the
    /// caller's when this session negotiated QoS, else forced to DEFAULT (a non-QoS session has
    /// one conduit and writes no ext_qos). Without `transport-qos` the priority passes straight
    /// through. One definition for the dispatch below, which picks the link on it, and for the
    /// sender's handoff, which must pick the SAME link to open its transaction on.
    #[cfg(wz_data_send)]
    fn conduit_priority(&self, priority: Priority) -> Priority {
        #[cfg(feature = "transport-qos")]
        {
            if self.is_qos() {
                priority
            } else {
                Priority::DEFAULT
            }
        }
        #[cfg(not(feature = "transport-qos"))]
        {
            priority
        }
    }

    /// [`Self::dispatch_network_message_in`] for a send at `stage`, a send of the caller's own
    /// (`Fresh`) the one that may be deferred. Every stage is sent by the one body, handed
    /// whether the send may be deferred as a value: a body for each answer differed in nothing
    /// else, and a build that sends at every stage carried both.
    #[cfg(wz_data_send)]
    #[inline(always)]
    fn dispatch_network_message_at(
        &self,
        stage: DispatchStage,
        message: crate::transport_tx::OutboundMessage<'_>,
    ) -> Result<Dispatched, SendWireError> {
        let crate::transport_tx::OutboundMessage {
            outbound:
                crate::transport_tx::Outbound {
                    conduit,
                    qos,
                    size: worst_case_payload,
                },
            count,
            body: encode_body,
        } = message;
        #[cfg(feature = "alloc")]
        if stage == DispatchStage::Fresh {
            let ask = self.room_ask();
            if ask != RoomAsk::Waits {
                return self.dispatch_asked(
                    ask,
                    conduit,
                    qos,
                    worst_case_payload,
                    count,
                    encode_body,
                );
            }
        }
        self.dispatch_network_message_in(
            DispatchPass {
                stage,
                deferrable: stage == DispatchStage::Fresh,
            },
            conduit,
            qos,
            worst_case_payload,
            count,
            encode_body,
        )
    }

    /// [`Self::dispatch_network_message_at`] for a send of the caller's own on a session whose
    /// owner named another way to ask for room than [`RoomAsk::Waits`]. A typed sender answers
    /// `Ok` for a message that left and maps every pass that did not fail to it, so the probe's
    /// `Dispatched::NoRoom` is answered as the refusal [`SendWireError::NoRoom`] here, where the
    /// message is still unsent.
    #[cfg(feature = "alloc")]
    #[cfg(wz_data_send)]
    #[inline(never)]
    fn dispatch_asked(
        &self,
        ask: RoomAsk,
        conduit: Conduit,
        qos: crate::sample::QosLevel,
        worst_case_payload: SizeHint,
        count: crate::transport_tx::TxCount,
        encode_body: &dyn crate::tx_buf::WireWrite,
    ) -> Result<Dispatched, SendWireError> {
        let stage = if ask == RoomAsk::Tries {
            DispatchStage::Probe
        } else {
            DispatchStage::Spent
        };
        match self.dispatch_network_message_in(
            DispatchPass {
                stage,
                deferrable: false,
            },
            conduit,
            qos,
            worst_case_payload,
            count,
            encode_body,
        ) {
            Ok(Dispatched::NoRoom) => {
                crate::runtime_cell::FlagCell::store(&self.room_refused, true, Ordering::Relaxed);
                Err(SendWireError::NoRoom)
            }
            #[cfg(feature = "transport-fragmentation")]
            Ok(Dispatched::Chain) => self.dispatch_network_message_in(
                DispatchPass {
                    stage: DispatchStage::Fresh,
                    deferrable: true,
                },
                conduit,
                qos,
                worst_case_payload,
                count,
                encode_body,
            ),
            sent => sent,
        }
    }

    /// Transport-framing chokepoint for every outbound network message —
    /// zenoh-pico `_z_transport_tx_send_n_msg_inner` parity
    /// (`src/transport/common/tx.c`). The chokepoint OWNS the frame
    /// sequence number (R311jq): SNs are frame-scoped, minted only when a
    /// frame opens, so batching never burns SNs on appended messages and
    /// the wire SN cadence stays inside the peer's `_z_sn_precedes`
    /// half-window whatever the batch length (zenoh-pico
    /// `src/transport/utils.c:80` — `distance <= half(window)`; the
    /// R311jp message-scoped mint could exceed it at small
    /// `seq_num_res`). Senders hand a per-type body encoder
    /// (`crate::frame_encode::*_body`) plus the codec's worst-case bound;
    /// the chokepoint decides framing:
    ///
    /// ```text
    ///   batching active → absorb into the open frame under the batch
    ///                     lock (open / append / overflow-reopen /
    ///                     oversize — all emits inside the lock so
    ///                     concurrent senders cannot reorder frames)
    ///   otherwise       → mint SN, encode one frame, emit (fragmenting
    ///                     on MTU overflow per transport-fragmentation)
    /// ```
    ///
    /// Compiled iff a network-message sender routes through it. This is the
    /// wire-emit feature union (cf. the `Reliability` import) MINUS the three
    /// handshake-only codecs (codec-init/open/close): INIT/OPEN/CLOSE carry no
    /// frame sequence number and are never fragmented, so they keep their own
    /// direct emit. Keep in sync with the routed `send_*` methods — every
    /// `dispatch_*` typed wrapper (push / response / response-final /
    /// request / declare / interest) lands here.
    ///
    /// Every sender names its [`DispatchStage`]: a send of its own is `Fresh`
    /// (only a `Probe` can end in [`Dispatched::NoRoom`]), and a block-first
    /// message's background push re-enters here as `Scheduled`
    /// (`Self::run_block_first_job`), which is neither observed again nor
    /// scheduled again; a lend-only build schedules none.
    #[cfg(wz_data_send)]
    #[inline(never)]
    // The encoder is handed over by reference through [`as_encoder`], as a trait object: a
    // closure of its own for each kind of message sent made a copy of this body (some 7 KB on a
    // host build, eight copies; 1.3 KB on the slot profile, three), differing in nothing but the
    // call that writes the message. The stack bound follows the call through the pointer by the
    // rule of `stack_call_contracts.json` that claims its site.
    fn dispatch_network_message_in(
        &self,
        pass: DispatchPass,
        conduit: Conduit,
        // R2923 — the message's congestion control, off its own ext_qos:
        // `Drop` may be dropped when its conduit's link is congested, `Block`
        // waits and closes the session if the link never frees.
        //
        // R2952 — the whole `ext_qos`, not only its congestion control: a
        // `BlockFirst` message's slot is keyed by its own priority.
        qos: crate::sample::QosLevel,
        worst_case_payload: SizeHint,
        // What the counters take of the message once it is pushed.
        _count: crate::transport_tx::TxCount,
        encode_body: &dyn crate::tx_buf::WireWrite,
    ) -> Result<Dispatched, SendWireError> {
        let DispatchPass { stage, deferrable } = pass;
        // A send of its caller's own on a session whose owner defers some of its sends: deferred,
        // or held behind what was, by [`Self::dispatch_deferrable`]. Every other stage continues a
        // send that passed here already (a block-first job, a send under room its sender
        // reserved) or is a probe, which waits for nothing.
        #[cfg(all(feature = "alloc", not(feature = "tx-lend-only")))]
        if deferrable && self.deferred_sends.engaged() {
            return self.dispatch_deferrable(conduit, qos, worst_case_payload, _count, encode_body);
        }
        #[cfg(not(all(feature = "alloc", not(feature = "tx-lend-only"))))]
        let _ = deferrable;
        // Nothing of a lend-only build reads it: every frame asks for the batch budget.
        #[cfg(feature = "tx-lend-only")]
        let SizeHint = worst_case_payload;
        let Conduit {
            priority, reliable, ..
        } = conduit;
        // R2371 (`transport-stats`) — the NETWORK-message counters. Charged in
        // this function and not at `emit_on_link` because one wire write
        // carries a whole batch of these: the wire seam counts transport
        // messages, this one counts the network messages inside them, and
        // upstream keeps the same two families apart for the same reason.
        //
        // R2923 — charged once the message is PUSHED (`count_pushed` below), no
        // longer at entry. Upstream's `tx_n_msgs` is the sum of the network-
        // message counter `handle_push_result` increments only for a pushed
        // message, and the registry twin below already moved there; counting at
        // entry would put a congestion drop under both `n_msgs` and
        // `n_dropped`, and a send the availability gate refuses (upstream's
        // `no-link` drop) under `n_msgs` although it never left.
        //
        // R2952 — the band a scheduled block-first push dispatches at: the caller's, before the
        // non-QoS clamp below, so the push is clamped as this one is.
        let message_priority = priority;
        // Read only by the block-first schedule, which owns a copy of the message, so needs the
        // heap and is not the lend-only profile's.
        #[cfg(not(all(feature = "alloc", not(feature = "tx-lend-only"))))]
        let _ = message_priority;
        // Read only by the stats counters and by the block-first schedule: neither exists in this
        // build.
        #[cfg(not(any(
            all(feature = "alloc", not(feature = "tx-lend-only")),
            feature = "transport-stats"
        )))]
        let _ = stage;
        // A send under room its sender already holds: only a Push is sent that way, and only a
        // build with a heap has a permit to hold.
        #[cfg(all(feature = "alloc", feature = "codec-push"))]
        let reserved = matches!(
            stage,
            DispatchStage::Reserved | DispatchStage::ReservedChain
        );
        #[cfg(not(all(feature = "alloc", feature = "codec-push")))]
        let reserved = false;
        // The sender holds the room of every frame, the chain's included.
        #[cfg(all(feature = "alloc", feature = "codec-push"))]
        let covered = stage == DispatchStage::ReservedChain;
        #[cfg(not(all(feature = "alloc", feature = "codec-push")))]
        let covered = false;
        // R2923 — zenoh's `is_droppable`, read as a group's send reads it, where the session drops
        // for room (`Self::set_drops_for_room`).
        let droppable = crate::transport_tx::Outbound {
            conduit,
            qos,
            size: worst_case_payload,
        }
        .droppable();
        #[cfg(feature = "alloc")]
        let droppable = droppable
            && crate::runtime_cell::FlagCell::load(&self.drops_for_room, Ordering::Relaxed);
        // R311y215 (transport-qos) — the EFFECTIVE Frame priority: the caller's
        // message priority when this session negotiated QoS, else forced to
        // DEFAULT (a non-QoS session has one PRIORITY conduit and writes no
        // ext_qos, so every Frame is Data — note it still splits by RELIABILITY
        // into two SN rings, the R311y222 batch key). `priority` then selects the
        // SN conduit at each
        // mint and (when != DEFAULT) the ext_qos the Frame carries. When
        // `transport-qos` does not compile, `priority` passes straight to the
        // single-conduit mint (ignored) — no cfg-skew.
        let priority = self.conduit_priority(priority);
        // R2825 — the registry's payload histogram, at the same entry point: upstream observes a
        // payload before a link is chosen. Every count of the message is labelled by the band of
        // the conduit its frame rides, as a group labels its own: the statistics describe the
        // transport. R2952 — observed once, on the caller's pass: a scheduled push is the same
        // message.
        // A send whose wait was spent is the caller's own; a probe is observed once it is pushed
        // (`count_pushed`), since one that finds no room is the caller's to send again.
        #[cfg(feature = "transport-stats")]
        if stage == DispatchStage::Fresh || reserved || Self::spent_stage(stage) {
            self.observe_payload(
                crate::stats_registry::StatsDirection::Tx,
                priority,
                _count.class(),
            );
        }
        // F2 — transport-availability gate (pico
        // `_Z_ERR_TRANSPORT_NOT_AVAILABLE` parity): before the link is first
        // established, and inside the RECONNECTING window (link released / reset
        // for re-dial, not yet re-Established), a data send must reject typed
        // rather than vanish into a dead writer channel. Single gate — every
        // network-message send routes through this chokepoint.
        // R311y205 (transport-multilink) — for an AGGREGATING session the gate is
        // the OR over the link set's `transport_available`: the session accepts
        // sends while ANY link is alive (a dead reliable link fails over to a live
        // one), so a per-link death must not reject a send the surviving links can
        // still carry. A single-link session (and every non-feature build) gates
        // on `self.link` exactly as before.
        //
        // A session a congestion close was ordered of is not available either: the message
        // would wait another `wait_before_close` for a link that has just been found not to
        // take one (zenoh 1.10.2 disables the pipelines when it decides the close).
        //
        // The gate's answer is the frame budget and SN ring the message's class is sent with
        // ([`Self::negotiated_tx_limits_for`]): they are settled before the gate opens, and a
        // reopen withdraws them behind the closed gate, so limits not settled when they are read
        // are the same refusal as a gate found closed (the gate closed between the two reads).
        // Read once, here, before any conduit lock is taken.
        let wire_reliability = crate::reliability::Reliability::from_reliable_bool(reliable);
        let limits = if self.sends_open() {
            self.negotiated_tx_limits_for(wire_reliability)
        } else {
            None
        };
        let Some((mtu, sn_mask)) = limits else {
            // R2825 — no link can take it: upstream's `no-link` drop.
            #[cfg(feature = "transport-stats")]
            self.drop_for_no_link(priority, _count.class());
            return Err(SendWireError::TransportUnavailable);
        };
        // R2825 — the network-message counter, on the link this message's
        // conduit is routed to: the same `(reliability, priority)` choice the
        // frame carrying it will make in `send_wire`, so a message and its
        // frame are counted on one link.
        //
        // R2923 — counted once the message is PUSHED, as upstream counts it
        // (`io/zenoh-transport/src/unicast/universal/tx.rs` @ `stats.inc_network_message(zenoh_stats::Tx, msg);`):
        // a message its link had no room for is a congestion drop instead,
        // never both.
        let count_pushed = || {
            #[cfg(all(feature = "transport-stats", feature = "alloc"))]
            if stage == DispatchStage::Probe {
                self.observe_payload(
                    crate::stats_registry::StatsDirection::Tx,
                    priority,
                    _count.class(),
                );
            }
            #[cfg(feature = "tx-expiry-run")]
            self.expiry_run_ends();
            #[cfg(feature = "transport-stats")]
            self.tx.stats.inc_tx_network(_count.class());
            #[cfg(feature = "transport-stats")]
            self.route()
                .with_conduit_link(wire_reliability, priority, |link| {
                    self.count_network_message(
                        crate::stats_registry::StatsDirection::Tx,
                        link,
                        priority,
                        _count.class(),
                    )
                });
        };
        // transport-lowlatency — the lean send path (zenoh
        // `TransportBodyLowLatencyRef::Network(b) => write the bare
        // NetworkMessage`, codec/transport/mod.rs:47): when this session
        // negotiated lowlatency, the network message's OWN bytes go with NO
        // Frame(sn) wrapper, NO fragmentation, and NO batching — `encode_body`
        // is already the bare NetworkMessage encoder (the same closure the Frame
        // path wraps). The conduit's send place writes them as a batch of their own
        // (`SendPlace::push_lean`), which waits for room within the message's deadline
        // and is kept where the link cannot begin it yet, as a frame's batch is: a lean
        // message is not lost behind a frame the link is still writing. Upstream's lean
        // link writes each message under its own lock and waits for the write
        // (`io/zenoh-transport/src/unicast/lowlatency/link.rs` @
        // `pub(crate) async fn send_with_link(`). The gate above lets a data send through
        // only once the link is established, by when the capability is final (negotiated
        // at the Init exchange), so reading `is_lowlatency()` here needs no guard of its own.
        #[cfg(feature = "transport-lowlatency")]
        let lean = self.is_lowlatency();
        // R2952 (open-debt item 835) — a `BlockFirst` message leaves the
        // synchronous path here, once it has a link (upstream schedules it
        // after link selection, and its lowlatency transport has no block-first
        // at all): see [`Self::schedule_block_first`].
        // Scheduled or dropped, it is a sent message to the caller, as
        // upstream's `schedule` reports it. A lend-only session sends it as a blocking one.
        #[cfg(all(feature = "alloc", not(feature = "tx-lend-only")))]
        let block_first = qos.congestion() == crate::qos::CongestionControl::BlockFirst;
        #[cfg(all(
            feature = "alloc",
            not(feature = "tx-lend-only"),
            feature = "transport-lowlatency"
        ))]
        let block_first = block_first && !lean;
        #[cfg(all(feature = "alloc", not(feature = "tx-lend-only")))]
        if stage == DispatchStage::Fresh
            && block_first
            && self.schedule_block_first(
                message_priority,
                Conduit::new(priority, reliable),
                qos,
                worst_case_payload,
                _count,
                encode_body,
            )?
        {
            return Ok(Dispatched::Sent);
        }
        // Outbound MTU = the negotiated-min batch budget
        // ([`Self::negotiated_batch_mtu`]: min(own, peer) with `0` as the
        // unset/65535 sentinel — R311kd closes the R311jm "honor the
        // peer's advertised batch_size" carry). (UDP's 65507-byte datagram
        // cap is below the 65535 default, so a UDP deployment expecting
        // >64 KB payloads must configure `batch_size <= 65507`.) R311jp —
        // the same budget bounds the batching accumulator (pico shares one
        // `_wbuf` capacity between both concerns). The budget is
        // the batch less its envelope ([`Self::batch_envelope_bytes`]): a
        // streamed link's length and a compressing session's header ride in
        // the same negotiated batch as the frame.
        //
        // R311kb — and the negotiated SN ring every mint below walks
        // ([`Self::negotiated_sn_mask`]). Both are `mtu` and `sn_mask`, the
        // gate's answer above, settled at establishment
        // ([`Self::negotiated_tx_limits_for`]) and read before any conduit
        // lock. The budget is the message's class's: a best-effort
        // message batches and fragments to what the link's best-effort carriage
        // takes, which a datagram companion bounds below its streams.

        // This profile's own reassembly budget, resolved HERE, before the
        // batch lock: the accessor takes a mutex,
        // and session mutex scopes stay disjoint by discipline. Without
        // `transport-fragmentation` nothing fragments, so no cap applies.
        #[cfg(feature = "transport-fragmentation")]
        let max_reassembly_bytes = self.max_reassembly_bytes();
        #[cfg(not(feature = "transport-fragmentation"))]
        let max_reassembly_bytes = usize::MAX;

        // R311jq / R311kf — ONE `tx_mutex` hold covers the WHOLE TX
        // decision: the batching absorb / overflow-reopen / oversize arms
        // AND the immediate frame-per-message path, mint through emit.
        // pico holds its TX mutex across SN mint + wire write for EVERY
        // sender (common/tx.c:273-305 — `_z_transport_tx_get_sn` runs
        // inside `_z_transport_tx_send_n_msg_inner` under the mutex), so
        // mint order == wire order. Before R311kf the immediate path
        // minted outside the lock and emitted after it: two concurrent
        // non-batched senders could put a later SN on the wire first, and
        // the peer's half-window RX gate drops the earlier frame as stale
        // (the mint-vs-enqueue carry). One lock also closes the
        // batch_start boundary race — a sender that saw the window closed
        // cannot emit between a concurrent absorb's mint and its flush.
        // AP profile: std Mutex around a writer-channel enqueue — cheap.
        // MCU profile: critical_section — single-task drive model. R311kj
        // span precision: an oversize message emits its WHOLE fragment
        // chain under the hold (ceil(payload/MTU) sends — the chain MUST
        // stay wire-atomic: an interleaved higher-SN frame would advance
        // the peer's RX gate past the remaining fragments, R311ke); a
        // non-oversize call is at most two emits (overflow flush + one
        // frame), each within the negotiated MTU. Revisit if a
        // preemptive MCU profile lands (5.P caveat, R311kg/R311kj).
        //
        // R2920 — the hold is THIS CONDUIT's lock, not the session's: every
        // ordering above is per conduit (the SN ring, the open frame, the
        // fragment chain), so a sender on another priority proceeds.
        //
        // R2923 — and the hold spans the CONGESTION decision: before a frame's
        // sequence number is minted, the conduit's link is asked for room
        // ([`BoxedLinkDriver::wait_for_room`]), waiting `wait_before_drop`
        // for a droppable message and `wait_before_close` for a blocking
        // one. Upstream waits for a free batch under its per-priority stage
        // lock the same way
        // (`io/zenoh-transport/src/common/pipeline.rs` @ `fn push_network_message(`),
        // and asking before the mint is what lets a message that gives up
        // leave no gap in the sequence. A message appended to an open frame
        // needs no room: that frame is already the conduit's.
        // R2924 — the waits are the session's configured ones
        // (`transport/link/tx/queue/congestion_control/*`), upstream's
        // defaults unless the operator set them.
        //
        // R2926 — held as ONE deadline for the message ([`PushDeadline`]):
        // this first ask spends from it, and a fragment chain spends the rest.
        #[cfg(feature = "alloc")]
        let probing = stage == DispatchStage::Probe;
        let deadline = if covered {
            PushDeadline::covered(droppable, &self.params.tx_queue)
        } else {
            PushDeadline::new(droppable, &self.params.tx_queue)
        };
        // Named in one place for every way of asking: only a probe keeps a chain by the name and
        // only a spent send cuts another's by it, and a send that waits goes on with its own.
        #[cfg(feature = "alloc")]
        let deadline = if probing {
            PushDeadline::probe(droppable, &self.params.tx_queue)
        } else if stage == DispatchStage::Spent {
            PushDeadline::spent(droppable, &self.params.tx_queue)
        } else {
            deadline
        };
        #[cfg(feature = "tx-kept-chain")]
        let deadline = deadline.of_sender(self.chain_sender());
        // Room is asked where a frame opens (`TxRoute::write`), and, with a heap and the
        // held-conduit wait (`tx-held-wait`), while a droppable message waits for its conduit's
        // lock (`TxRoute::push`).
        // A control-plane message (a declaration, an OAM) is a BARRIER between the data staged
        // before it and the data staged after. With the link's writer pulling what the conduits
        // stage, each conduit's open frame leaves on its own: a data frame that fills leaves at
        // once, and a Control frame still open leaves only when the writer next has nothing to
        // write, so a put on an alias could reach the peer before the declaration of that alias
        // (measured: zenoh-c logs `Route data with unknown scope` and drops every such put), and
        // an undeclaration could overtake data that still names the alias. So the data staged
        // earlier leaves first, here, and the Control frame leaves ahead of the data staged after
        // it (the second half, below). The Control conduit itself is not drained: the control
        // messages in its open frame were staged before this one and go out with it in one
        // frame, as upstream's pipeline batches a declaration, which is not express
        // (`commons/zenoh-protocol/src/network/mod.rs` @ `Self::new(Priority::Control, CongestionControl::DEFAULT_DECLARE, false);`,
        // `io/zenoh-transport/src/common/pipeline.rs` @ `if !self.batching || $msg.is_express() {`).
        // On one conduit there is nothing to drain: the frame's order is the staging order, so a
        // build without `transport-qos` compiles neither half of the barrier.
        #[cfg(all(feature = "transport-batching", feature = "transport-qos"))]
        let control = crate::transport_tx::TxConduits::<R>::conduit_index(Priority::Control);
        #[cfg(all(feature = "transport-batching", feature = "transport-qos"))]
        if priority == Priority::Control && self.tx.conduits.is_auto() {
            // A conduit's lock is held across its sender's wait for room, so a send that may not
            // wait does not wait for it either: it goes ahead only when it can drain every
            // conduit now, and is told there is no room otherwise.
            #[cfg(feature = "alloc")]
            if !self.route().drain_conduits(&|idx| idx != control, !probing) {
                return Ok(Dispatched::NoRoom);
            }
            #[cfg(not(feature = "alloc"))]
            self.route().drain_conduits(&|idx| idx != control, true);
        }
        // The barrier's second half: a message staged on another conduit than the Control one
        // follows the control messages left open there, which leave first. A control message
        // that left none costs the data path one atomic load.
        #[cfg(all(feature = "transport-batching", feature = "transport-qos"))]
        if self.tx.conduits.control_left_open()
            && crate::transport_tx::TxConduits::<R>::conduit_index(priority) != control
        {
            #[cfg(feature = "alloc")]
            if !self.route().drain_conduits(&|idx| idx == control, !probing) {
                return Ok(Dispatched::NoRoom);
            }
            #[cfg(not(feature = "alloc"))]
            self.route().drain_conduits(&|idx| idx == control, true);
        }
        // The same barrier on the link's side. Handing the staged data over is not leaving the
        // link first: a link that serves its priorities in strict order sends a Control frame
        // ahead of data queued earlier, and the undeclaration this message may be reached the
        // peer before the puts that name what it undeclares. The link is told that what it holds
        // leaves before the Control frame does.
        if priority == Priority::Control {
            self.route()
                .with_conduit_link(wire_reliability, priority, |link| {
                    if let Some(driver) = link.hold() {
                        driver.tx_fence();
                    }
                });
        }
        // From the lock on, the message is the transmit state's: the conduit's windows decide
        // whether it joins the open frame, and it is written in one walk for every build and both
        // kinds of frame (`TxRoute::write`). Its room is not yet asked for out of the deadline it
        // carries, and its SN is not taken here but where the frame is written, so `sn` stays
        // zero until then.
        #[cfg(feature = "transport-batching")]
        let held = conduit.held;
        #[cfg(not(feature = "transport-batching"))]
        let held = false;
        // The conduit's lock is taken as the message's class asks, in the body a group's send takes
        // it in too (`TxRoute::push`). A probe asked once and without waiting for room, and does
        // not wait for the lock either, which would be the same wait by another name (measured:
        // the registration of a face on a node whose own puts kept the link full took 4.9 s, all
        // of it in the flood of link state, and no wait for room was seen): a lane that is held has
        // no room for it, and the message is the caller's to send again.
        //
        // A droppable message waits `wait_before_drop` in all, and the wait for its conduit is
        // part of it (`commons/zenoh-config/src/defaults.rs` @ `wait_before_drop: 1000,`): taken
        // by waiting, the lock would hold it behind a blocking sender for that sender's whole
        // `wait_before_close`, and deliver it once the link drained. Upstream's pipeline does
        // queue it so, behind the stage lock a blocking push keeps across its wait
        // (`io/zenoh-transport/src/common/pipeline.rs` @ `let mut queue = zlock!(self.stage_in[idx]);`).
        // So it tries the lock, and behind another sender waits for room out of its own deadline
        // or is dropped at once, as the queue profile says (`HeldDrop`); the pico profile's drop
        // is told to the sender (`SendWireError::HeldConduit`), as pico's put tells it. A sender
        // under a reservation holds room already and waits for the lock. A build without the heap
        // waits for it whatever the message.
        #[cfg(feature = "alloc")]
        let take = if droppable && !reserved {
            crate::transport_tx::ConduitTake::Try(self.params.tx_queue.held_drop)
        } else {
            crate::transport_tx::ConduitTake::Wait
        };
        #[cfg(feature = "alloc")]
        let take = if probing {
            crate::transport_tx::ConduitTake::Once
        } else {
            take
        };
        #[cfg(not(feature = "alloc"))]
        let take = crate::transport_tx::ConduitTake::Wait;
        use crate::transport_tx::Pushed;
        use crate::tx_deadline::PushOutcome;
        let pushed = self.route().push(
            take,
            crate::transport_tx::PushOn {
                priority,
                held,
                reserved,
                #[cfg(feature = "transport-lowlatency")]
                lean,
            },
            crate::transport_tx::FrameEmit {
                reliable,
                mtu,
                sn_mask,
                max_reassembly_bytes,
                deadline,
                #[cfg(not(feature = "tx-lend-only"))]
                worst_case_payload,
            },
            encode_body,
        );
        #[cfg(feature = "alloc")]
        let held_dropped = matches!(pushed, Pushed::NotTaken);
        #[cfg(feature = "alloc")]
        if probing && held_dropped {
            return Ok(Dispatched::NoRoom);
        }
        // The window is the link's (`set_auto_batching`): a frame may now be open in
        // a conduit, and the link's writer flushes it when it has nothing else to
        // write. Told here, once the conduit's lock is released, because the writer's
        // flush takes that lock.
        #[cfg(feature = "transport-batching")]
        if self.tx.conduits.is_auto() {
            // A control message stays in its conduit's open frame for the control messages after
            // it, and leaves when the writer next falls idle, or ahead of the first message staged
            // on another conduit, whichever is first (the barrier's second half, above). Marked
            // once its conduit's lock is let go: a drain that took the frame in between leaves the
            // mark raised over an empty conduit, which costs the next sender an empty drain.
            #[cfg(feature = "transport-qos")]
            if priority == Priority::Control
                && matches!(pushed, Pushed::Written(Ok(PushOutcome::Pushed)))
            {
                self.tx.conduits.leave_control_open();
            }
            // Whatever the outcome, not only a message staged: the writer's flush skips a
            // conduit whose lock a sender holds ([`Self::try_flush_open_batch`]), and
            // this sender, done with its conduit, is who tells it to come back. A send that
            // was dropped for congestion, or refused, has staged nothing, but may have
            // been holding the lock of a conduit with a frame still open.
            //
            // Not while the caller's window is open: the writer's flush sends nothing then
            // ([`Self::flush_staged`]), so the wake would cost the writer a turn, or this
            // sender a flush of nothing, for every message of the window. Worse, a flush of
            // nothing on this thread counts as the link's last flush, and the stop that
            // follows it within microseconds then finds the link too recently flushed to
            // write from this thread, and leaves its frame to the writer. The window's
            // frames leave by its stop ([`Self::batch_stop`]), which asks for the flush; a
            // sender that read the window open let go of its conduit before the stop's
            // drain, which waits for each conduit's lock.
            if !self.tx.conduits.caller_window_open() {
                self.tell_staged(held);
            }
        }
        match pushed {
            // R2923 — upstream's `handle_push_result`
            // (`io/zenoh-transport/src/unicast/universal/tx.rs` @ `if !pushed && !msg.is_droppable() {`):
            // a message that found no room is a congestion drop; a blocking one
            // also deletes the transport, with no Close frame. The close is raised by
            // the drive loop, as upstream spawns it off the sender, so the
            // sender returns rather than tearing the session down from under
            // its own conduit lock. Either way the put itself succeeded from
            // the caller's side, as upstream's does.
            //
            // A probe is not that decision: it asked once and without waiting, so it did not
            // give up on a deadline. Nothing is counted and nothing is closed, and the message
            // is the caller's to send again when the link has room.
            // A lane held by another sender is a congestion drop, as no room is.
            Pushed::NotTaken | Pushed::Written(Ok(PushOutcome::Congested | PushOutcome::Held)) => {
                #[cfg(feature = "alloc")]
                if probing {
                    return Ok(Dispatched::NoRoom);
                }
                #[cfg(feature = "transport-stats")]
                self.count_congestion_drop(wire_reliability, priority, _count.class());
                #[cfg(feature = "alloc")]
                if held_dropped {
                    return Err(SendWireError::HeldConduit);
                }
                if !droppable && self.settle_blocking_expiry() == TxExpiry::Kept {
                    return Err(SendWireError::Expired);
                }
                // Answered as sent and on no wire: lost on the link it was for. A sender told of
                // its drop above holds no message the session accepted.
                #[cfg(feature = "link-loss-count")]
                self.count_lost_message(wire_reliability, priority);
                Ok(Dispatched::Sent)
            }
            // A blocking chain cut once some of it left, past the message's wait, is its expiry. A
            // probe's never is: it waited for nothing, and its cut chain is `Congested` above.
            Pushed::Written(Ok(PushOutcome::ChainExpired)) => {
                #[cfg(feature = "transport-stats")]
                self.count_congestion_drop(wire_reliability, priority, _count.class());
                if self.settle_blocking_expiry() == TxExpiry::Kept {
                    return Err(SendWireError::Expired);
                }
                #[cfg(feature = "link-loss-count")]
                self.count_lost_message(wire_reliability, priority);
                Ok(Dispatched::Sent)
            }
            // A probe met a chain of fragments and sent nothing (see `Pushed::ChainPutDown`):
            // not counted as a message sent and not a congestion drop, the message is the caller's.
            #[cfg(all(feature = "transport-fragmentation", feature = "alloc"))]
            Pushed::ChainPutDown => Ok(Dispatched::Chain),
            // Fixed-memory step S4 — a send the link lent no slot for was never
            // pushed: it is not an `n_msgs` message, as a congestion drop is not,
            // and the refusal was counted where it was raised (`TransportTx::refuse`).
            #[cfg(feature = "tx-lend-only")]
            Pushed::Written(Err(refused @ SendWireError::LinkRefused(_))) => Err(refused),
            // A typed refusal past the room check (the reassembly cap, or the message's body)
            // keeps the count it had before R2923: only a congestion drop leaves it.
            Pushed::Written(Ok(PushOutcome::Refused(refused))) => {
                count_pushed();
                Err(SendWireError::Codec(refused))
            }
            Pushed::Written(pushed) => {
                count_pushed();
                pushed.map(|_| Dispatched::Sent)
            }
        }
    }

    /// R311jq — drain the open batch frames to the link, if any. Private
    /// emit engine shared by [`Self::batch_flush`] / [`Self::batch_stop`] /
    /// the pre-CLOSE drain in [`Self::send_close_with_reason`]. An express
    /// message drains less (`Self::flush_express`). Keeps the `active` flag
    /// untouched.
    /// The emit runs INSIDE the batch lock so a drain cannot interleave
    /// with a concurrent absorb's flush (frame order is wire-visible —
    /// the peer's half-window SN check drops reordered frames).
    ///
    /// R311y835 — the walk is ASCENDING BY PRIORITY, and that ordering is the
    /// whole of wz's temporal priority. zenoh's transmission pipeline pulls
    /// `for prio in 0..NUM_PRIO` and returns the first conduit holding bytes
    /// (`io/zenoh-transport/src/common/pipeline.rs` @
    /// `for (prio, s_out) in self.stage_out.iter_mut().enumerate() {`), so a RealTime batch
    /// staged after a Background one still leaves the link first. Before this
    /// round wz held ONE frame and flushed it on every priority change, which
    /// made the wire order the ARRIVAL order: the ext_qos band was carried
    /// faithfully and then ignored by the schedule. Every conduit's frames stay
    /// in their own SN order because a conduit is emitted whole, in one pass,
    /// under one lock hold.
    #[cfg(feature = "transport-batching")]
    fn flush_open_batch(&self) {
        // R2920 — each conduit under its OWN lock, one after the other in
        // ascending band: a conduit is still emitted whole under one hold, so
        // its frames keep their SN order, and the order across conduits is the
        // walk's.
        self.route().drain_conduits(&|_| true, true);
    }

    /// The drain an express message asks for, once it is staged on `priority`'s conduit: that
    /// conduit and every more urgent one, ascending, and none of the less urgent ones.
    ///
    /// zenoh moves only the express message's own batch out of its stage
    /// (`io/zenoh-transport/src/common/pipeline.rs` @ `if !self.batching || $msg.is_express()`),
    /// so a less urgent conduit keeps batching across it. The more urgent conduits go first
    /// because the ascending walk is the whole of wz's temporal priority
    /// ([`Self::flush_open_batch`]): an express Data message must not overtake a RealTime one
    /// staged before it. `priority` is the one the message was dispatched on, mapped exactly as
    /// the dispatch maps it, so a session that negotiated no QoS drains its one conduit.
    ///
    /// Gated on exactly the senders that carry an express bit, one arm per sender's own gate.
    #[cfg(all(
        feature = "transport-batching",
        any(
            all(feature = "codec-push", feature = "alloc"),
            all(feature = "codec-response", feature = "alloc"),
            all(feature = "codec-response", feature = "storage-profile"),
            all(feature = "codec-request", feature = "storage-profile"),
        )
    ))]
    fn flush_express(&self, priority: Priority) {
        let band =
            crate::transport_tx::TxConduits::<R>::conduit_index(self.conduit_priority(priority));
        self.route().drain_conduits(&|idx| idx <= band, true);
    }

    /// [`Self::flush_open_batch`] for the link's writer, which must never WAIT for a conduit's
    /// lock: a conduit whose lock is held is skipped, and left open. Answers whether every
    /// conduit was taken and drained: `false` when a sender held one.
    ///
    /// A sender holds its conduit's lock across its wait for room on the link
    /// ([`PushDeadline`]: the wait is part of the congestion decision that precedes the
    /// frame's sequence number), and room is what the writer makes by sending what is queued.
    /// A writer that waited for that lock in its idle flush, while the sender waited for
    /// room, would wait for the sender, who waits for it (measured: a publisher of kilobyte
    /// messages stopped for good within seconds, on both threads asleep). Skipping is safe
    /// because a sender that finds the writer owed a flush asks for one again when it is done
    /// with the conduit, whatever the outcome ([`Self::dispatch_network_message_at`]'s last
    /// step), and the writer then runs this again and finds the lock free.
    ///
    /// Two callers need the answer. The writer's flush ([`Self::flush_staged`]) hands it on:
    /// a sender holding a conduit is a producer still adding, which is when the writer backs
    /// off. And a probe: a control message is a barrier for the data staged before it, so a
    /// probe that could not drain every conduit may not go ahead, and is told to come back (see
    /// `DispatchStage::Probe`).
    #[cfg(feature = "transport-batching")]
    fn try_flush_open_batch(&self) -> bool {
        self.route().drain_conduits(&|_| true, false)
    }

    /// zenoh-pico `zp_batch_start` parity — open a batching window: every
    /// subsequent network-message send accumulates into one outbound
    /// `T_MID_FRAME` (up to the `batch_size` byte budget) instead of
    /// flushing per message, until [`Self::batch_flush`] /
    /// [`Self::batch_stop`] / an overflow / an express message drains it.
    ///
    /// Idempotent: re-starting an already-active window is a no-op that
    /// keeps the open frame. (pico returns an error there, but only because
    /// `_z_transport_start_batching` HOLDS the TX mutex for the whole
    /// window — re-entry would self-deadlock. wz locks per operation, so
    /// double-start has no hazard to guard.)
    ///
    /// R311g signature-stability — the method exists across feature
    /// states; minus `transport-batching` it rejects with
    /// [`SendWireError::FeatureDisabled`].
    pub fn batch_start(&self) -> Result<(), SendWireError> {
        #[cfg(feature = "transport-batching")]
        {
            self.tx.conduits.set_active(true);
            Ok(())
        }
        #[cfg(not(feature = "transport-batching"))]
        Err(SendWireError::FeatureDisabled)
    }

    /// zenoh-pico `zp_batch_flush` parity — send the currently batched
    /// messages now, keeping the batching window active.
    pub fn batch_flush(&self) -> Result<(), SendWireError> {
        #[cfg(feature = "transport-batching")]
        {
            self.flush_open_batch();
            Ok(())
        }
        #[cfg(not(feature = "transport-batching"))]
        Err(SendWireError::FeatureDisabled)
    }

    /// zenoh-pico `zp_batch_stop` parity — close the batching window and
    /// send the currently batched messages. Deactivates BEFORE draining
    /// (the `api.c` order: `_z_transport_stop_batching` then
    /// `_z_send_n_batch`) so a send racing the stop goes out directly
    /// rather than landing in a window that is closing.
    ///
    /// On a link whose writer pulls what the conduits stage
    /// ([`Self::set_auto_batching`]), the link is asked for the flush first
    /// ([`BoxedLinkDriver::tx_staged`]): such a link writes the window's frames
    /// from this thread when its writer is not mid-write, as pico's stop writes
    /// its batch on the caller's thread
    /// (`vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_flush_buffer(`).
    /// A frame the drain below hands over is queued for the writer instead,
    /// which a caller that opens and closes a window around each message pays
    /// as a thread hop in every round trip. The drain still runs: it waits for
    /// a conduit a sender holds, which the link's flush skips, so the window is
    /// empty when this returns.
    pub fn batch_stop(&self) -> Result<(), SendWireError> {
        #[cfg(feature = "transport-batching")]
        {
            self.tx
                .conduits
                .close_and_drain(crate::transport_tx::WINDOW_CALLER, || {
                    if self.tx.conduits.is_auto() {
                        if let Some(link) = self.link.tx.hold() {
                            link.tx_staged();
                        }
                    }
                    self.flush_open_batch();
                });
            Ok(())
        }
        #[cfg(not(feature = "transport-batching"))]
        Err(SendWireError::FeatureDisabled)
    }

    /// Hold the replies this face sends from now on in their conduits' open frames, until
    /// [`Self::release_replies`]: the replies a queryable makes in its callback and the `Final`
    /// owed after it then leave in one frame and one send, as a window of them would, where each
    /// was a frame and a send of its own. No window opens: every message that is not a reply,
    /// from this thread or another, is sent at once, and the frame the replies left open goes
    /// out before it. Answers whether this call raised the hold, to be handed to the release; a
    /// hold already raised is left to the call that raised it. Without `transport-batching`,
    /// without `query-replies-with-final` (the zenoh-pico preset), or on a queue that does not
    /// hold them (`TxQueueConf::replies_with_final`, pico's under the policy of that name off),
    /// nothing is held and this answers `false`: each reply leaves as it is made.
    pub fn hold_replies(&self) -> bool {
        #[cfg(feature = "transport-batching")]
        {
            crate::transport_tx::REPLIES_HOLD
                && self.params.tx_queue.replies_with_final
                && self
                    .tx
                    .conduits
                    .set_window(crate::transport_tx::WINDOW_REPLIES, true)
        }
        #[cfg(not(feature = "transport-batching"))]
        false
    }

    /// End the hold [`Self::hold_replies`] raised, when `raised`, and send what it held. Lowered
    /// before the drain, so a reply racing the release joins no frame the drain has passed. A
    /// window the caller or the link keeps open is theirs to drain, and the held frames, which
    /// joined it, leave with it.
    pub fn release_replies(&self, raised: bool) {
        #[cfg(feature = "transport-batching")]
        if crate::transport_tx::REPLIES_HOLD && raised {
            self.tx
                .conduits
                .close_and_drain(crate::transport_tx::WINDOW_REPLIES, || {
                    // A window the session's senders pace has no writer to pull what the hold
                    // left, and the hold's end is the end of the replies' burst.
                    if !self.tx.conduits.caller_window_open()
                        && (!self.tx.conduits.is_auto() || self.tx.conduits.paced())
                    {
                        self.flush_open_batch();
                    }
                });
        }
        #[cfg(not(feature = "transport-batching"))]
        let _ = raised;
    }

    /// The conduit a reply (a `Response` or a `ResponseFinal`) is sent on: held in its open frame
    /// while the face holds its replies ([`Self::hold_replies`]).
    #[cfg(any(
        feature = "codec-response-final",
        all(
            feature = "codec-response",
            any(feature = "storage-profile", feature = "alloc")
        )
    ))]
    fn reply_conduit(&self, priority: Priority, reliable: bool) -> Conduit {
        #[cfg(feature = "transport-batching")]
        {
            Conduit {
                priority,
                reliable,
                held: crate::transport_tx::REPLIES_HOLD && self.tx.conduits.replies_held(),
            }
        }
        #[cfg(not(feature = "transport-batching"))]
        Conduit::new(priority, reliable)
    }

    /// Open the batching window for good, because the link's writer pulls what the conduits
    /// stage (`BoxedLinkDriver::set_idle_flush` answered `true`): every network message is
    /// absorbed into its conduit's open frame, and the writer's flush at idle is what puts the
    /// frame on the wire. Zenoh's transmission pipeline is this shape: producers stage into a
    /// batch, the consumer takes whatever is staged when it has room, so a burst leaves in a few
    /// large frames and a lone message leaves at once.
    ///
    /// Not `zp_batch_start`: that window belongs to the caller, who closes it with
    /// `zp_batch_stop`; this one belongs to the link and outlives every such call. Without
    /// `transport-batching` there is no window to open and this does nothing.
    pub fn set_auto_batching(&self, on: bool) {
        #[cfg(feature = "transport-batching")]
        self.tx.conduits.set_auto(on);
        #[cfg(not(feature = "transport-batching"))]
        let _ = on;
    }

    /// Open the link's window for good with this session's own senders as its writer, for a link
    /// with no writer to pull what the session stages (`BoxedLinkDriver::set_idle_flush` answers
    /// `false`): every network message joins its conduit's open frame, and the sender writes what
    /// the window holds when the link was not written within
    /// [`SENDER_QUIET_FLOOR_US`](crate::link::SENDER_QUIET_FLOOR_US) before it and the link
    /// received something since, or the batching time limit has passed since. Otherwise it
    /// leaves it there and, where nothing was owed before, calls `wake`, for the thread it wakes to
    /// write it by [`Self::flush_paced`] within the batching time limit. A lone message and the
    /// turn of a conversation so leave at once, and a burst or a one-way stream in few frames, as
    /// upstream's pipeline batches what its producers stage while its writer is busy (`io/zenoh-transport/src/common/pipeline.rs` @
    /// `if let Ok(mut g) = self.current.try_lock() {`).
    ///
    /// The first wake given is kept for the session's life, as a sender reads it under no lock.
    /// [`Self::end_paced_window`] closes the window.
    #[cfg(all(feature = "paced-window", target_has_atomic = "ptr"))]
    pub fn pace_link_window(&self, wake: alloc::sync::Arc<dyn Fn() + Send + Sync>) {
        self.tx.conduits.pace(wake);
    }

    /// Close the window [`Self::pace_link_window`] opened and write what it holds: each message
    /// is written as it is sent from then on. Nothing where the window is not paced.
    #[cfg(all(feature = "paced-window", target_has_atomic = "ptr"))]
    pub fn end_paced_window(&self) {
        if self.tx.conduits.paced() {
            self.tx.conduits.end_pace(|| self.flush_open_batch());
        }
    }

    /// Write what the senders of the paced window ([`Self::pace_link_window`]) left in it: the
    /// turn of the thread its wake woke. Whether anything was owed. A conduit a sender holds now
    /// is left as it is and owed again, which wakes the thread once more.
    #[cfg(all(feature = "paced-window", target_has_atomic = "ptr"))]
    pub fn flush_paced(&self) -> bool {
        if !self.tx.conduits.paced_owed() {
            return false;
        }
        self.tx
            .conduits
            .paced_written(self.clock.now_monotonic_us());
        if !self.try_flush_open_batch() {
            self.tx.conduits.owe_paced();
        }
        true
    }

    /// Tell whoever writes the link's window that a send left a frame in it: the link's writer,
    /// woken to pull it, or, where the session's senders pace the window, this sender's own pace.
    /// `held`: the message is a reply the face holds for its `Final`, which the hold's end writes.
    #[cfg(all(feature = "transport-batching", wz_data_send))]
    fn tell_staged(&self, held: bool) {
        #[cfg(all(feature = "paced-window", target_has_atomic = "ptr"))]
        if self.tx.conduits.paced() {
            self.pace_staged(held);
            return;
        }
        #[cfg(not(all(feature = "paced-window", target_has_atomic = "ptr")))]
        let _ = held;
        if let Some(link) = self.link.tx.hold() {
            link.tx_staged();
        }
    }

    /// The pace of a sender that left a frame in the window the session's senders write
    /// ([`Self::pace_link_window`]): write what the window holds when the link is quiet and heard
    /// something since its last write, or quiet for the batching time limit, else owe it to the
    /// thread the window's wake wakes. A conduit another sender holds is that
    /// sender's to come back to, so what it leaves is owed.
    #[cfg(all(feature = "paced-window", target_has_atomic = "ptr", wz_data_send))]
    fn pace_staged(&self, held: bool) {
        let now_us = self.clock.now_monotonic_us();
        let limit_us = self.params.tx_queue.batching_time_limit_us;
        if !held && self.tx.conduits.paced_may_write(now_us, limit_us) {
            self.tx.conduits.paced_written(now_us);
            if self.try_flush_open_batch() {
                return;
            }
        }
        self.tx.conduits.owe_paced();
    }

    /// Send every conduit's open batch frame now when only the link's window is open: the flush
    /// the link's writer runs when it has nothing to write (`BoxedLinkDriver::set_idle_flush`).
    /// [`Self::batch_flush`] without the typed answer a caller of `zp_batch_flush` is owed.
    ///
    /// While the caller's window is open this sends nothing. That window is the caller's to
    /// drain, and pico's writer never drains it for being idle: a frame the caller is building
    /// leaves when it overflows, when an express message or a keepalive goes out, or when the
    /// caller flushes or stops it. Draining it here sent each message as soon as the writer
    /// fell idle, so a caller's batch never held more than one burst.
    ///
    /// Answers [`crate::link::IdleFlush::SenderHeld`] when a sender held a conduit's lock, which
    /// left that conduit's frame open: the writer backs off for the batching time limit then,
    /// as upstream's does when it cannot take its batch's lock.
    pub fn flush_staged(&self) -> crate::link::IdleFlush {
        // The writer calls this, and a writer must not wait for a conduit's lock: see
        // [`Self::try_flush_open_batch`].
        #[cfg(feature = "transport-batching")]
        if !self.tx.conduits.caller_window_open() && !self.try_flush_open_batch() {
            return crate::link::IdleFlush::SenderHeld;
        }
        crate::link::IdleFlush::Drained
    }

    /// Offer each batch a conduit keeps because its link had no room to begin it, under that
    /// conduit's lock taken only if free: what the drive does once its link may have written
    /// the frame that stood in the way (`TxRoute::offer_kept`). Nothing where no link answered
    /// so since, and nothing in a build whose links' places keep no batch.
    pub fn offer_kept(&self) {
        #[cfg(wz_link_keeps)]
        self.route().offer_kept();
    }

    /// R311jq — typed chokepoint entries: each hands its per-type body
    /// encoder (`crate::frame_encode::*_body`, the single home of the
    /// encode projection) to [`Self::dispatch_network_message_at`], which
    /// owns the frame SN. cfg = the union of the routed `send_*` callers
    /// (a build where no caller exists must not carry the dead symbol).
    #[cfg(feature = "codec-push")]
    #[cfg(feature = "alloc")]
    fn dispatch_push(
        &self,
        priority: Priority,
        push: crate::wire::PushOwned,
        reliable: bool,
    ) -> Result<(), SendWireError> {
        let class = self.outbound_push_class(&push);
        crate::owned_send::push(&push, priority, reliable, class, |message| {
            self.dispatch_network_message_at(DispatchStage::Fresh, message)
        })
        .map(|_| ())
    }

    /// [`Self::dispatch_push`] for the sends that build the Push they name themselves
    /// ([`Self::send_push_literal`] and its kin), then the drain of an `express` one
    /// ([`Self::flush_if_express`]): a Push the link's egress gate refuses is not sent, and
    /// answers as one that was, as [`Self::send_network_message_qos`] answers it; one it gives a
    /// QoS of its own is sent on that QoS's band and drained as its express flag says.
    #[cfg(feature = "codec-push")]
    #[cfg(feature = "alloc")]
    fn dispatch_own_push(
        &self,
        priority: Priority,
        push: crate::wire::PushOwned,
        reliable: bool,
        express: bool,
    ) -> Result<(), SendWireError> {
        #[cfg(wz_egress_qos)]
        let (mut push, mut priority, mut express) = (push, priority, express);
        #[cfg(wz_egress_gate)]
        if self.judges_egress() {
            let facts = crate::judged::JudgedFacts::of_push(&push, reliable);
            match self.egress_verdict(&facts, EgressAsk::Admission) {
                EgressVerdict::Refuse => return Ok(()),
                EgressVerdict::Admit => {}
                #[cfg(wz_egress_qos)]
                EgressVerdict::AdmitWith(qos) => {
                    crate::declare_ext_qos::set_push_qos(&mut push, qos)
                        .map_err(SendWireError::Codec)?;
                    priority = qos.priority();
                    express = qos.is_express();
                }
            }
        }
        self.dispatch_push(priority, push, reliable)?;
        self.flush_if_express(priority, express);
        Ok(())
    }

    /// [`Self::dispatch_push`] at a given stage, borrowing the message: a probe that finds no
    /// room has to give the message back, so it must not have been consumed by the send.
    #[cfg(feature = "codec-push")]
    #[cfg(feature = "alloc")]
    fn dispatch_push_at(
        &self,
        stage: DispatchStage,
        priority: Priority,
        push: &crate::wire::PushOwned,
        reliable: bool,
    ) -> Result<Dispatched, SendWireError> {
        let class = self.outbound_push_class(push);
        crate::owned_send::push(push, priority, reliable, class, |message| {
            self.dispatch_network_message_at(stage, message)
        })
    }

    /// R2371 (`transport-stats`) — classify an outbound `Push` for the network
    /// counters, resolving an aliased key expression through THIS session's own
    /// outbound mapping space.
    ///
    /// That table is the right one and the only right one: an `M=0` alias in a
    /// message we are SENDING names OUR id space, which is exactly what
    /// `own_keyexprs` holds
    /// ([`Self::resolve_outbound_mapping`]). So an outbound admin-space publish
    /// classifies as admin whether it went out literal or aliased — the accuracy
    /// the inbound side cannot have, because the peer's space lives on the face.
    ///
    /// Without `transport-stats` the class is never read, and building it would
    /// mean resolving a mapping (a mutex round-trip) per send for nothing, so
    /// the feature-off arm returns the control class without touching the table.
    #[cfg(feature = "codec-push")]
    #[cfg(feature = "alloc")]
    fn outbound_push_class(
        &self,
        _push: &crate::wire::PushOwned,
    ) -> crate::stats::NetworkStatsClass {
        #[cfg(feature = "transport-stats")]
        {
            let resolve = |id| self.resolve_outbound_mapping(id);
            let class = crate::network_message::push_stats_class(_push, resolve);
            self.stats_keys_of(class, || {
                crate::network_message::stats_keyexpr_of_wireexpr(&_push.keyexpr, &resolve)
            })
        }
        #[cfg(not(feature = "transport-stats"))]
        {
            crate::stats::NetworkStatsClass::unread()
        }
    }

    /// [`Self::outbound_push_class`] for a `Request`.
    #[cfg(feature = "codec-request")]
    #[cfg(feature = "alloc")]
    fn outbound_request_class(
        &self,
        _request: &crate::wire::RequestOwned,
    ) -> crate::stats::NetworkStatsClass {
        #[cfg(feature = "transport-stats")]
        {
            let resolve = |id| self.resolve_outbound_mapping(id);
            let class = crate::network_message::request_stats_class(_request, resolve);
            self.stats_keys_of(class, || {
                crate::network_message::stats_keyexpr_of_wireexpr(&_request.keyexpr, &resolve)
            })
        }
        #[cfg(not(feature = "transport-stats"))]
        {
            crate::stats::NetworkStatsClass::unread()
        }
    }

    /// [`Self::outbound_push_class`] for a `Response`.
    #[cfg(feature = "codec-response")]
    #[cfg(feature = "alloc")]
    fn outbound_response_class(
        &self,
        _response: &crate::wire::ResponseOwned,
    ) -> crate::stats::NetworkStatsClass {
        #[cfg(feature = "transport-stats")]
        {
            let resolve = |id| self.resolve_outbound_mapping(id);
            let class = crate::network_message::response_stats_class(_response, resolve);
            self.stats_keys_of(class, || {
                crate::network_message::stats_keyexpr_of_wireexpr(&_response.keyexpr, &resolve)
            })
        }
        #[cfg(not(feature = "transport-stats"))]
        {
            crate::stats::NetworkStatsClass::unread()
        }
    }

    /// [`Self::outbound_request_class`] for a get written from its parts: the class of the owned
    /// `Request` of the same parts, a key named by a declaration read in the space of the
    /// declaration where it lies ([`Self::with_outbound_mapping`]), so counting a get makes no
    /// string. Only a session that holds `stats/filters` composes the key's text, to match it.
    #[cfg(all(
        feature = "transport-stats",
        feature = "codec-request",
        feature = "storage-profile"
    ))]
    fn outbound_get_class(
        &self,
        writer: &crate::lent_request::RequestWriter<'_>,
    ) -> crate::stats::NetworkStatsClass {
        let class = crate::network_message::get_stats_class(writer, |id| {
            self.with_outbound_mapping(id, crate::stats::StatSpace::of_keyexpr)
        });
        let key = writer.parts().key;
        self.stats_keys_of(class, || {
            crate::network_message::stats_keyexpr_of_key(key.id(), key.suffix(), &|id| {
                self.resolve_outbound_mapping(id)
            })
        })
    }

    /// R311ms (Level B, B5b-2) — the UNICAST arm of the transport send seam:
    /// route a built [`NetworkMessage`](crate::network_message::NetworkMessage)
    /// to the matching `dispatch_*` family plus the express batch flush. The
    /// unicast twin of the multicast arm in
    /// [`Session::send_network_message`](../../wz_runtime_tokio/session/struct.Session.html);
    /// that seam (the `_z_send_n_msg` analogue) dispatches to one of the two
    /// arms on the transport tag.
    ///
    /// B5b-2 inhabits the Push arm (the publish data plane): `dispatch_push`
    /// mints the SN, frames, and batch-absorbs; then `express` drains the open
    /// batch window (the `Self::flush_if_express` parity, lifted here
    /// so a publish that routes through the seam stays transport-agnostic — it
    /// no longer reaches into the unicast action bundle for the flush). R311mu
    /// (B5b-2b-2) added the Request arm (the z_get initiator path; a Query
    /// carries no express window). R311mw (B5b-2b-3) added the Declare arm (the
    /// liveliness-token declare / undeclare path; a Declare carries no express
    /// window either). R311mx (B5b-2b-4) added the Interest arm (the liveliness
    /// subscriber / get / final path; an Interest carries no express window
    /// either). The remaining outbound variant (Response) migrates as its
    /// operations move onto the seam; an inbound-only or not-yet-migrated
    /// variant returns [`SendWireError::FeatureDisabled`] (an honest no-emit
    /// reject, never a panic) — symmetric with the multicast arm. The fn gate
    /// widens to `any(codec-push, codec-request, codec-declare, declare-interest)`
    /// so a query-only (codec-request without codec-push), liveliness-token-only
    /// (codec-declare without either), or interest-only (declare-interest
    /// without any codec-*) build still carries the seam. NOTE: Interest is the
    /// unconditional `NetworkMessage` variant (no `codec-interest` feature
    /// exists), so the Interest arm + this gate disjunct key off
    /// `declare-interest`, not a `codec-*` feature.
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-declare",
        feature = "declare-interest",
        feature = "codec-linkstate",
        feature = "codec-response",
        feature = "codec-response-final"
    ))]
    #[cfg(feature = "alloc")]
    pub fn send_network_message(
        &self,
        msg: crate::network_message::NetworkMessage,
        reliable: bool,
        express: bool,
    ) -> Result<(), SendWireError> {
        // R311y220 — the DEFAULT-priority entry point: delegate to the
        // priority-carrying twin with `Priority::DEFAULT`, so every non-prioritized
        // caller (the ~12 `fan_out` control-plane sends + the base `publish`) stays
        // byte-identical to the prior hard-coded `dispatch_push(Priority::DEFAULT, ..)`.
        // Only `publish_qos` -> `fan_out_qos` routes an application-chosen priority
        // into the twin (the demo `--express-high`/`--low` reachability path).
        self.send_network_message_qos(msg, reliable, express, Priority::DEFAULT)
    }

    /// The one seam every network message leaves a session through.
    ///
    /// R3110 -- a message that carries a buffer of shared memory is sent inside a transaction of
    /// this node's handoff as a sender (see `crate::extshm::ShmTxHandoff`): each shared-memory
    /// slice is counted and its chunk kept confirmed before the message is built, and what was
    /// taken is kept until the peer acknowledges it when the message left and given back when it
    /// did not. A message with no such slice, which is nearly every message, opens nothing.
    ///
    /// `priority` and `express` are what they are for the dispatch arms behind it: the Push arm
    /// reads `priority`, a Request and a Response read the priority off their own QoS extension,
    /// and `express` drains the open batch window after a Push.
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-declare",
        feature = "declare-interest",
        feature = "codec-linkstate",
        feature = "codec-response",
        feature = "codec-response-final"
    ))]
    #[cfg(feature = "alloc")]
    pub fn send_network_message_qos(
        &self,
        msg: crate::network_message::NetworkMessage,
        reliable: bool,
        express: bool,
        priority: Priority,
    ) -> Result<(), SendWireError> {
        self.send_network_message_asked(msg, reliable, express, priority, EgressAsk::Admission)
    }

    /// [`Self::send_network_message_qos`] of a message the link's egress gate is asked of as
    /// `ask` says: [`EgressAsk::Qos`] for one a send that did not wait offered the link before
    /// ([`Self::try_send_network_message_asked`]), which found no room for it or found it a chain.
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-declare",
        feature = "declare-interest",
        feature = "codec-linkstate",
        feature = "codec-response",
        feature = "codec-response-final"
    ))]
    #[cfg(feature = "alloc")]
    pub fn send_network_message_asked(
        &self,
        msg: crate::network_message::NetworkMessage,
        reliable: bool,
        express: bool,
        priority: Priority,
        ask: EgressAsk,
    ) -> Result<(), SendWireError> {
        // A message the link's egress gate refuses is consumed, as one the link sent; one it
        // gives a QoS of its own leaves with it.
        #[cfg(wz_egress_gate)]
        let Some((msg, express, priority)) =
            self.egress_judged_message(msg, reliable, express, priority, ask)?
        else {
            return Ok(());
        };
        #[cfg(not(wz_egress_gate))]
        let _ = ask;
        self.send_judged_message(msg, reliable, express, priority)
    }

    /// [`Self::send_network_message_asked`] of a message its link's egress gate was asked of
    /// already, as it left the gate: nothing asks it again.
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-declare",
        feature = "declare-interest",
        feature = "codec-linkstate",
        feature = "codec-response",
        feature = "codec-response-final"
    ))]
    #[cfg(feature = "alloc")]
    fn send_judged_message(
        &self,
        msg: crate::network_message::NetworkMessage,
        reliable: bool,
        express: bool,
        priority: Priority,
    ) -> Result<(), SendWireError> {
        // The same gate as `open_shm_tx`: a build with no codec that can carry a buffer of
        // shared memory has no message to open a transaction for.
        #[cfg(all(
            feature = "session-extshm",
            any(
                feature = "codec-push",
                feature = "codec-request",
                feature = "codec-response"
            )
        ))]
        let transaction = self.open_shm_tx(&msg, reliable, priority);
        let sent = self.send_network_message_qos_dispatch(msg, reliable, express, priority);
        #[cfg(all(
            feature = "session-extshm",
            any(
                feature = "codec-push",
                feature = "codec-request",
                feature = "codec-response"
            )
        ))]
        if let Some(transaction) = transaction {
            // A transaction that is not committed gives back what it took when it drops, which
            // is what a message that did not leave is owed.
            if sent.is_ok() {
                transaction.commit();
            }
        }
        sent
    }

    /// [`Self::send_network_message_qos`] for a sender that may not wait: one that serves many
    /// links from one thread, and cannot let a link with a full queue stall the rest.
    ///
    /// The message is lent, not given: what is not sent stays the caller's, and the answer says
    /// only why, so it costs no more than the reason.
    ///
    /// A `Push` asks its conduit for room once, with no wait. When there is none the answer is
    /// [`Unsent::NoRoom`], nothing sent: it is not dropped, it is not counted as a
    /// congestion drop, and the session is not asked to close, because none of those is a
    /// decision this call makes. The caller keeps the message and sends it again when the link
    /// has room, and owns what upstream's sender does with a message that waited its deadline
    /// out (a droppable one is dropped, a blocking one closes the session as unresponsive).
    ///
    /// A link-state message (`Oam`) is probed the same way, since the flood a router makes when a
    /// face comes up is sent inside its tables and a wait there stops everything that needs them.
    /// So are a declaration, an interest and the final of a query: a sender that holds data for a
    /// link must be able to hold them behind it, or they reach the peer before the data that came
    /// first.
    ///
    /// So are a request and a response, inside the sender's shared-memory transaction as a Push
    /// is, since their value and payload may be such a buffer: the transaction is committed when
    /// the message left and dropped, giving back what it took, when it did not.
    ///
    /// Any other message is sent as [`Self::send_network_message_qos`] sends it, which waits.
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-declare",
        feature = "declare-interest",
        feature = "codec-linkstate",
        feature = "codec-response",
        feature = "codec-response-final"
    ))]
    #[cfg(feature = "alloc")]
    pub fn try_send_network_message_qos(
        &self,
        msg: &crate::network_message::NetworkMessage,
        reliable: bool,
        express: bool,
        priority: Priority,
    ) -> Result<(), Unsent> {
        self.try_send_network_message_asked(msg, reliable, express, priority, EgressAsk::Admission)
    }

    /// [`Self::try_send_network_message_qos`] of a message the link's egress gate is asked of as
    /// `ask` says: [`EgressAsk::Qos`] for one the caller offered the link before, which had no
    /// room for it then.
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-declare",
        feature = "declare-interest",
        feature = "codec-linkstate",
        feature = "codec-response",
        feature = "codec-response-final"
    ))]
    #[cfg(feature = "alloc")]
    pub fn try_send_network_message_asked(
        &self,
        msg: &crate::network_message::NetworkMessage,
        reliable: bool,
        express: bool,
        priority: Priority,
        ask: EgressAsk,
    ) -> Result<(), Unsent> {
        // A message with no room is the caller's again, offered again as `ask` says. One the gate
        // gives a QoS of its own leaves as a copy with it.
        #[cfg(not(wz_egress_gate))]
        let _ = ask;
        #[cfg(wz_egress_qos)]
        let rewritten;
        #[cfg(wz_egress_qos)]
        let (mut msg, mut express, mut priority) = (msg, express, priority);
        #[cfg(wz_egress_gate)]
        if self.judges_egress() {
            let facts = crate::judged::JudgedFacts::of_message(msg, reliable);
            match self.egress_verdict(&facts, ask) {
                EgressVerdict::Refuse => return refused(msg).map_err(Unsent::Failed),
                EgressVerdict::Admit => {}
                #[cfg(wz_egress_qos)]
                EgressVerdict::AdmitWith(qos) => {
                    rewritten = with_qos(msg.clone(), qos).map_err(Unsent::Failed)?;
                    msg = &rewritten;
                    express = qos.is_express();
                    priority = qos.priority();
                }
            }
        }
        #[cfg(feature = "codec-push")]
        if let crate::network_message::NetworkMessage::Push(push) = msg {
            // The handoff transaction is opened before the message is built and given back
            // when it drops uncommitted, which is what a message that did not leave is owed.
            #[cfg(feature = "session-extshm")]
            let transaction = self.open_shm_tx_push(push, reliable, priority);
            let ended = self.dispatch_push_at(DispatchStage::Probe, priority, push, reliable);
            return match ended {
                Ok(Dispatched::Sent) => {
                    #[cfg(feature = "transport-batching")]
                    if express {
                        self.flush_express(priority);
                    }
                    #[cfg(not(feature = "transport-batching"))]
                    let _ = express;
                    #[cfg(all(
                        feature = "session-extshm",
                        any(
                            feature = "codec-push",
                            feature = "codec-request",
                            feature = "codec-response"
                        )
                    ))]
                    if let Some(transaction) = transaction {
                        transaction.commit();
                    }
                    Ok(())
                }
                Ok(Dispatched::NoRoom) => Err(Unsent::NoRoom),
                #[cfg(feature = "transport-fragmentation")]
                Ok(Dispatched::Chain) => Err(Unsent::Chain),
                Err(e) => Err(Unsent::Failed(e)),
            };
        }
        // A link-state message is probed too: the flood a router makes when a face comes up goes
        // out under the tables of the node, and a send that waits there for a full queue holds
        // everything that needs them for as long as it waits.
        #[cfg(all(feature = "codec-linkstate", feature = "codec-push"))]
        if let crate::network_message::NetworkMessage::Oam(oam) = msg {
            return match self.dispatch_oam_at(DispatchStage::Probe, oam, reliable) {
                Ok(Dispatched::Sent) => Ok(()),
                Ok(Dispatched::NoRoom) => Err(Unsent::NoRoom),
                #[cfg(feature = "transport-fragmentation")]
                Ok(Dispatched::Chain) => Err(Unsent::Chain),
                Err(e) => Err(Unsent::Failed(e)),
            };
        }
        // A declaration, an interest and the final of a query are probed too, so that a sender that
        // may not wait can keep them in order behind the data it holds for the same link, where a
        // declaration sent past held data would reach the peer before what came first. Each arm is
        // gated as its arm of the waiting send is.
        #[cfg(any(
            feature = "declare-keyexpr",
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token",
            feature = "liveliness-token",
            all(
                feature = "codec-declare",
                feature = "codec-linkstate",
                feature = "codec-push"
            )
        ))]
        if let crate::network_message::NetworkMessage::Declare(declare) = msg {
            return match self.dispatch_declare_at(DispatchStage::Probe, declare, reliable) {
                Ok(Dispatched::Sent) => Ok(()),
                Ok(Dispatched::NoRoom) => Err(Unsent::NoRoom),
                #[cfg(feature = "transport-fragmentation")]
                Ok(Dispatched::Chain) => Err(Unsent::Chain),
                Err(e) => Err(Unsent::Failed(e)),
            };
        }
        #[cfg(any(
            feature = "declare-interest",
            all(feature = "codec-linkstate", feature = "codec-push")
        ))]
        if let crate::network_message::NetworkMessage::Interest(interest) = msg {
            return match self.dispatch_interest_at(DispatchStage::Probe, interest, reliable) {
                Ok(Dispatched::Sent) => Ok(()),
                Ok(Dispatched::NoRoom) => Err(Unsent::NoRoom),
                #[cfg(feature = "transport-fragmentation")]
                Ok(Dispatched::Chain) => Err(Unsent::Chain),
                Err(e) => Err(Unsent::Failed(e)),
            };
        }
        // A request and a response carry a buffer of shared memory when their value or payload is
        // one, so they are probed as a Push is: inside a transaction of the sender's handoff that
        // the probe commits when the message left and drops, giving back what it took, when it
        // did not.
        #[cfg(feature = "codec-request")]
        if let crate::network_message::NetworkMessage::Request(request) = msg {
            #[cfg(feature = "session-extshm")]
            let transaction = self.open_shm_tx(msg, reliable, priority);
            let ended = self.dispatch_request_at(DispatchStage::Probe, request, reliable);
            #[cfg(feature = "session-extshm")]
            if let (Ok(Dispatched::Sent), Some(transaction)) = (&ended, transaction) {
                transaction.commit();
            }
            return match ended {
                Ok(Dispatched::Sent) => Ok(()),
                Ok(Dispatched::NoRoom) => Err(Unsent::NoRoom),
                #[cfg(feature = "transport-fragmentation")]
                Ok(Dispatched::Chain) => Err(Unsent::Chain),
                Err(e) => Err(Unsent::Failed(e)),
            };
        }
        #[cfg(feature = "codec-response")]
        if let crate::network_message::NetworkMessage::Response(response) = msg {
            #[cfg(feature = "session-extshm")]
            let transaction = self.open_shm_tx(msg, reliable, priority);
            let ended = self.dispatch_response_at(DispatchStage::Probe, response, reliable);
            #[cfg(feature = "session-extshm")]
            if let (Ok(Dispatched::Sent), Some(transaction)) = (&ended, transaction) {
                transaction.commit();
            }
            return match ended {
                Ok(Dispatched::Sent) => Ok(()),
                Ok(Dispatched::NoRoom) => Err(Unsent::NoRoom),
                #[cfg(feature = "transport-fragmentation")]
                Ok(Dispatched::Chain) => Err(Unsent::Chain),
                Err(e) => Err(Unsent::Failed(e)),
            };
        }
        #[cfg(feature = "codec-response-final")]
        if let crate::network_message::NetworkMessage::ResponseFinal(response_final) = msg {
            return match self.dispatch_response_final_at(
                DispatchStage::Probe,
                response_final,
                reliable,
            ) {
                Ok(Dispatched::Sent) => Ok(()),
                Ok(Dispatched::NoRoom) => Err(Unsent::NoRoom),
                #[cfg(feature = "transport-fragmentation")]
                Ok(Dispatched::Chain) => Err(Unsent::Chain),
                Err(e) => Err(Unsent::Failed(e)),
            };
        }
        // Every kind the waiting send has an arm for is probed above, under the same gate, so
        // what reaches here that send refuses too; it is asked all the same, so the two cannot
        // drift apart. The egress gate was asked above, so it is not asked again.
        self.send_judged_message(msg.clone(), reliable, express, priority)
            .map_err(Unsent::Failed)
    }

    /// [`Self::try_send_network_message_qos`] for a Push encoded once and sent to many sessions
    /// ([`crate::encoded_push::EncodedPush`]): the frame is built from `push`, the head of the key
    /// form this session is sent followed by the extensions and body every session shares, so this
    /// session neither copies, measures nor encodes the message. What is decided before the frame
    /// is built was read off the Push once, when it was encoded: its QoS, whether its payload is
    /// shared memory, and the class the network counters charge it to, which this session only
    /// matches against its own `stats/filters`.
    ///
    /// What it does not send is answered without the message ([`UnsentShared`]): the caller holds
    /// the Push and makes the message only when it is to be held or sent with a wait. A Push that
    /// carries a buffer of shared memory is refused unsent ([`UnsentShared::Unshareable`]): its
    /// slices are mapped for this session's peer inside a transaction the message is built in.
    #[cfg(all(feature = "codec-push", feature = "alloc"))]
    pub fn try_send_encoded_push_qos(
        &self,
        push: crate::encoded_push::SplicedPush<'_>,
        reliable: bool,
        express: bool,
        priority: Priority,
    ) -> Result<(), UnsentShared> {
        let encoded = push.encoded();
        #[cfg(feature = "session-extshm")]
        if encoded.carries_shared_memory() {
            return Err(UnsentShared::Unshareable);
        }
        #[cfg(feature = "transport-stats")]
        let class = self.stats_keys_of(encoded.stats_class(), || encoded.keyexpr());
        #[cfg(not(feature = "transport-stats"))]
        let class = crate::stats::NetworkStatsClass::unread();
        let ended = self.dispatch_network_message_at(
            DispatchStage::Probe,
            crate::transport_tx::OutboundMessage::publication(
                priority,
                reliable,
                encoded.qos(),
                crate::transport_tx::size_hint(|| push.encoded_len()),
                class,
                as_encoder(&|sink: &mut crate::tx_buf::TxSink<'_>| push.write(sink)),
            ),
        );
        match ended {
            Ok(Dispatched::Sent) => {
                #[cfg(feature = "transport-batching")]
                if express {
                    self.flush_express(priority);
                }
                #[cfg(not(feature = "transport-batching"))]
                let _ = express;
                Ok(())
            }
            Ok(Dispatched::NoRoom) => Err(UnsentShared::NoRoom),
            #[cfg(feature = "transport-fragmentation")]
            Ok(Dispatched::Chain) => Err(UnsentShared::Chain),
            Err(e) => Err(UnsentShared::Failed(e)),
        }
    }

    /// Promise one frame of room on the link a message of `reliable` and `priority` leaves on,
    /// without waiting ([`BoxedLinkDriver::try_reserve_room`]): `Ok(None)` when the lane has no
    /// room, and [`SendWireError::TransportUnavailable`] when the session cannot send at all (its
    /// link is down or a congestion close was ordered), which is not a lack of room and which a
    /// send would meet as well.
    ///
    /// The link asked is the one [`Self::send_network_message_reserved`] will pick for the same
    /// `(reliable, priority)`, so the room promised is the room that send uses; a session that
    /// aggregates links may pick another one if the set changed in between, and the frame then
    /// goes out without a promise behind it.
    #[cfg(feature = "codec-push")]
    #[cfg(feature = "alloc")]
    pub fn try_reserve_wire_room(
        &self,
        reliable: bool,
        priority: Priority,
    ) -> Result<Option<crate::link::RoomPermit>, SendWireError> {
        if self.congestion_close_ordered() || !self.session_send_available() {
            return Err(SendWireError::TransportUnavailable);
        }
        let priority = self.conduit_priority(priority);
        let reliability = crate::reliability::Reliability::from_reliable_bool(reliable);
        Ok(self
            .route()
            .with_conduit_link(reliability, priority, |link| match link.hold() {
                Some(driver) => driver.try_reserve_room_for(reliability, priority),
                // A retired link promises nothing it could not keep: the send answers that its
                // writer went.
                None => Some(crate::link::RoomPermit::trivial()),
            }))
    }

    /// Wait for room for a blocking message of `priority` on the link it leaves by, within
    /// `wait_before_close`, as the send asks before its sequence number is minted: what a sender
    /// that holds this link's send part and nothing else asks, so that it takes the locks its send
    /// needs only once the link has room and its wait holds up no other link and no reader. The
    /// send asks again and finds the room at once, since only a holder of the send part writes the
    /// link.
    ///
    /// No room in that time is settled here as the send settles it: counted as a congestion drop
    /// and the expiry judged by the `tx-expiry-keeps-session` policy, answered `Expired` where the
    /// session closes and [`SendWireError::Expired`] where it is kept, as the send answers then.
    /// A link with no outbound slot claimable is `Send`: its stack is not what it waits for, and
    /// the sender's own send finds the slot or waits for it its own way.
    #[cfg(all(feature = "codec-push", feature = "alloc"))]
    pub fn wait_for_wire_room(&self, priority: Priority) -> Result<WireRoom, SendWireError> {
        if self.congestion_close_ordered() || !self.session_send_available() {
            return Ok(WireRoom::Send);
        }
        // A deferred send waits for no room here, so it is not waited for ahead of it either.
        #[cfg(not(feature = "tx-lend-only"))]
        if self.deferred_sends.engaged() {
            return Ok(WireRoom::Send);
        }
        let priority = self.conduit_priority(priority);
        // A message that may not be dropped is a reliable one.
        let reliability = crate::reliability::Reliability::from_reliable_bool(true);
        let deadline = PushDeadline::new(false, &self.params.tx_queue);
        let answer = self
            .route()
            .with_conduit_link(reliability, priority, |link| match link.hold() {
                Some(driver) => driver.wait_for_room_for(
                    reliability,
                    priority,
                    deadline.ask().for_links(R::LINKS_WAIT_FOR_ROOM),
                ),
                None => crate::link::RoomAnswer::at_once(crate::link::LinkRoom::Gone),
            });
        if answer.room != crate::link::LinkRoom::Congested || !self.tx_slot_claimable() {
            return Ok(WireRoom::Send);
        }
        #[cfg(feature = "transport-stats")]
        self.count_congestion_drop(
            reliability,
            priority,
            &crate::stats::NetworkStatsClass::unread(),
        );
        if self.settle_blocking_expiry() == TxExpiry::Kept {
            return Err(SendWireError::Expired);
        }
        Ok(WireRoom::Expired)
    }

    /// [`Self::send_network_message_qos`] for a message whose sender already holds the room it
    /// needs: `room`, from [`Self::try_reserve_wire_room`] for this message's `reliable` and
    /// `priority`. A `Push` is sent without asking the link for room (the permit is the room, see
    /// `DispatchStage::Reserved`), waits for its conduit's lock where a probe would give up, and is
    /// never a congestion drop for want of room.
    ///
    /// The permit is held until the frame has been handed over, express flush included, and
    /// dropped then: the lane counts the frame and the promise together for that interval and
    /// never fewer. A message that a batch absorbs is the conduit's from then on, as it is for any
    /// send, and the permit is dropped when this call returns; the batch's own frame is what
    /// reaches the lane later, as the frame of any send that is staged.
    ///
    /// Any other message is sent as [`Self::send_network_message_qos`] sends it, which waits for
    /// room, and the permit is dropped before it.
    #[cfg(feature = "codec-push")]
    #[cfg(feature = "alloc")]
    pub fn send_network_message_reserved(
        &self,
        msg: crate::network_message::NetworkMessage,
        reliable: bool,
        express: bool,
        priority: Priority,
        room: crate::link::RoomPermit,
    ) -> Result<(), SendWireError> {
        self.send_reserved_at(
            DispatchStage::Reserved,
            msg,
            reliable,
            express,
            priority,
            room,
        )
    }

    /// The one body of the two reserved sends, at `stage`: [`DispatchStage::Reserved`] for room
    /// that covers the first frame, [`DispatchStage::ReservedChain`] for room that covers the
    /// whole chain.
    #[cfg(feature = "codec-push")]
    #[cfg(feature = "alloc")]
    fn send_reserved_at(
        &self,
        stage: DispatchStage,
        msg: crate::network_message::NetworkMessage,
        reliable: bool,
        express: bool,
        priority: Priority,
        room: crate::link::RoomPermit,
    ) -> Result<(), SendWireError> {
        if !matches!(msg, crate::network_message::NetworkMessage::Push(_)) {
            drop(room);
            return self.send_network_message_qos(msg, reliable, express, priority);
        }
        // The handoff transaction is opened before the message is built and given back when it
        // drops uncommitted, which is what a message that did not leave is owed.
        let push = match msg {
            crate::network_message::NetworkMessage::Push(push) => push,
            // Only a Push is sent under a reservation (checked above); any other message is sent
            // the general way.
            other => {
                drop(room);
                return self.send_network_message_qos(other, reliable, express, priority);
            }
        };
        #[cfg(feature = "session-extshm")]
        let transaction = self.open_shm_tx_push(&push, reliable, priority);
        let sent = self
            .dispatch_push_at(stage, priority, &push, reliable)
            .map(|_| ());
        #[cfg(feature = "transport-batching")]
        if sent.is_ok() && express {
            self.flush_express(priority);
        }
        #[cfg(not(feature = "transport-batching"))]
        let _ = express;
        #[cfg(feature = "session-extshm")]
        if let (Ok(()), Some(transaction)) = (&sent, transaction) {
            transaction.commit();
        }
        // Held to here, and not dropped where it was last read, so that the room stays promised
        // until the frame and its flush are on the link.
        drop(room);
        sent
    }

    /// How many frames of room `msg` takes on the link a message of `reliable` leaves on, never
    /// fewer than it takes: one for a message that fits a frame, its fragment count for one that
    /// does not (`frame_encode::chain_frames`, compiled with `transport-fragmentation`; without
    /// it no message is cut, so every message counts one), measured over the body the send encodes
    /// and the frame budget the send cuts by. Any message but a Push is counted one frame, as
    /// only a Push is sent under a reservation. What [`Self::try_reserve_wire_frames`] is asked
    /// for by a sender that reserves a whole chain before it sends.
    ///
    /// A Push measured while the link's limits are unsettled
    /// ([`Self::negotiated_tx_limits_for`] answers `None`) has no budget to be cut by: it is
    /// refused with [`SendWireError::TransportUnavailable`], the refusal the data-send gate
    /// gives such a link, which the reservation would give it next.
    #[cfg(feature = "codec-push")]
    #[cfg(feature = "alloc")]
    pub fn wire_frames_of(
        &self,
        msg: &crate::network_message::NetworkMessage,
        reliable: bool,
    ) -> Result<usize, SendWireError> {
        #[cfg(feature = "transport-fragmentation")]
        {
            let crate::network_message::NetworkMessage::Push(push) = msg else {
                return Ok(1);
            };
            let encode_body = crate::frame_encode::push_body(push);
            #[cfg(feature = "transport-tx-lend")]
            let body_len = crate::tx_buf::try_encoded_len(as_encoder(&encode_body));
            #[cfg(not(feature = "transport-tx-lend"))]
            let body_len = {
                let mut buf = alloc::vec::Vec::new();
                let written = {
                    let mut sink = crate::tx_buf::TxSink::new(&mut buf);
                    encode_body(&mut sink)
                };
                written.map(|()| buf.len())
            };
            // A body the codec cannot write is refused by the send itself; one frame is asked.
            let Ok(body_len) = body_len else {
                return Ok(1);
            };
            let (mtu, _) = self
                .negotiated_tx_limits_for(crate::reliability::Reliability::from_reliable_bool(
                    reliable,
                ))
                .ok_or(SendWireError::TransportUnavailable)?;
            Ok(crate::frame_encode::chain_frames(body_len, mtu))
        }
        #[cfg(not(feature = "transport-fragmentation"))]
        {
            let _ = (msg, reliable);
            Ok(1)
        }
    }

    /// [`Self::try_reserve_wire_room`] for `frames` frames at once, on the same link
    /// ([`BoxedLinkDriver::try_reserve_rooms_for`]): the room of a whole chain, or `Ok(None)` and
    /// nothing held when the lane cannot take all of it.
    #[cfg(feature = "codec-push")]
    #[cfg(feature = "alloc")]
    pub fn try_reserve_wire_frames(
        &self,
        reliable: bool,
        priority: Priority,
        frames: usize,
    ) -> Result<Option<crate::link::RoomPermit>, SendWireError> {
        if self.congestion_close_ordered() || !self.session_send_available() {
            return Err(SendWireError::TransportUnavailable);
        }
        let priority = self.conduit_priority(priority);
        let reliability = crate::reliability::Reliability::from_reliable_bool(reliable);
        Ok(self
            .route()
            .with_conduit_link(reliability, priority, |link| match link.hold() {
                Some(driver) => driver.try_reserve_rooms_for(reliability, priority, frames),
                None => Some(crate::link::RoomPermit::trivial()),
            }))
    }

    /// `msg` as the link's egress gate leaves it, asked as `ask` says, with the express flag and
    /// the band it then leaves with, for a sender that asks the link for room before it sends
    /// (`Self::try_reserve_wire_frames`): the send under that room asks the gate nothing
    /// ([`Self::send_network_message_reserved_chain`]), so the room is asked for the message as
    /// the gate leaves it and on the band the gate names. `None` where the gate refuses it, or the
    /// refusal its sender is told; the message as it came where the build has no gate or the link
    /// none installed.
    #[cfg(feature = "codec-push")]
    #[cfg(feature = "alloc")]
    pub fn egress_judged_for_room(
        &self,
        msg: crate::network_message::NetworkMessage,
        reliable: bool,
        express: bool,
        priority: Priority,
        ask: EgressAsk,
    ) -> Result<Option<(crate::network_message::NetworkMessage, bool, Priority)>, SendWireError>
    {
        #[cfg(wz_egress_gate)]
        {
            self.egress_judged_message(msg, reliable, express, priority, ask)
        }
        #[cfg(not(wz_egress_gate))]
        {
            let _ = (reliable, ask);
            Ok(Some((msg, express, priority)))
        }
    }

    /// [`Self::send_network_message_reserved`] for a sender whose `room` covers every frame the
    /// message leaves in ([`Self::try_reserve_wire_frames`] of [`Self::wire_frames_of`]): the
    /// fragments after the first ask for no room either, so the chain never waits for room its
    /// own promise holds and is never a congestion drop. The permit is held, as there, until the
    /// last frame and its flush are on the link.
    #[cfg(feature = "codec-push")]
    #[cfg(feature = "alloc")]
    pub fn send_network_message_reserved_chain(
        &self,
        msg: crate::network_message::NetworkMessage,
        reliable: bool,
        express: bool,
        priority: Priority,
        room: crate::link::RoomPermit,
    ) -> Result<(), SendWireError> {
        self.send_reserved_at(
            DispatchStage::ReservedChain,
            msg,
            reliable,
            express,
            priority,
            room,
        )
    }

    /// R3110 -- the sender's handoff transaction for `msg`, with every shared-memory slice of it
    /// declared, or `None` when the session did not negotiate shared memory, the link the message
    /// leaves on keeps no handoff, or the message carries no such slice. The three kinds of
    /// message that carry a buffer are those upstream maps: the payload of a Put, the value of a
    /// query and the payload of a reply.
    ///
    /// R3122 -- the handoff is the LINK's, and the link is the one the dispatch behind
    /// [`Self::send_network_message_qos`] will pick: `with_conduit_link` on the same
    /// `(reliability, priority)` key, the priority being the one each kind of message routes on.
    /// A datagram link keeps none (its Open declared the block `Disabled`), so a message the
    /// session routes there is counted against nothing.
    #[cfg(all(
        feature = "session-extshm",
        any(
            feature = "codec-push",
            feature = "codec-request",
            feature = "codec-response"
        )
    ))]
    #[cfg(feature = "alloc")]
    fn open_shm_tx(
        &self,
        msg: &crate::network_message::NetworkMessage,
        reliable: bool,
        push_priority: Priority,
    ) -> Option<alloc::boxed::Box<dyn crate::extshm::ShmTxTransaction>> {
        use crate::network_message::NetworkMessage;

        #[cfg(feature = "codec-push")]
        if let NetworkMessage::Push(push) = msg {
            return self.open_shm_tx_push(push, reliable, push_priority);
        }
        #[cfg(not(feature = "codec-push"))]
        let _ = push_priority;
        // A Request's and a Response's descriptors are read off the message; a build with neither
        // routes nothing else here.
        #[cfg(any(feature = "codec-request", feature = "codec-response"))]
        {
            let (descriptors, extensions, route): (
                alloc::vec::Vec<&[u8]>,
                &[wz_codecs::ext_entry::ExtEntryOwned<crate::wire::WireStorage>],
                Priority,
            ) = match msg {
                #[cfg(feature = "codec-request")]
                NetworkMessage::Request(request) => match &request.body {
                    crate::wire::RequestOwnedVariant::CodecZenohQuery(query) => (
                        crate::request_build::query_value_shm_descriptors(query),
                        crate::held_list::HeldList::entries(&request.extensions).unwrap_or(&[]),
                        crate::declare_ext_qos::read_request_qos(request).priority(),
                    ),
                    _ => return None,
                },
                #[cfg(feature = "codec-response")]
                NetworkMessage::Response(response) => (
                    crate::response_build::response_shm_descriptors(response),
                    crate::held_list::HeldList::entries(&response.extensions).unwrap_or(&[]),
                    crate::declare_ext_qos::read_response_qos(response).priority(),
                ),
                _ => return None,
            };
            self.shm_tx_over(descriptors, extensions, route, reliable)
        }
        #[cfg(not(any(feature = "codec-request", feature = "codec-response")))]
        {
            let _ = (msg, reliable);
            None
        }
    }

    /// [`Self::open_shm_tx`] of a Push, read off the Push itself: what a sender that holds the
    /// Push and not the message it would be wrapped in asks for.
    #[cfg(all(feature = "session-extshm", feature = "codec-push", feature = "alloc"))]
    fn open_shm_tx_push(
        &self,
        push: &crate::wire::PushOwned,
        reliable: bool,
        priority: Priority,
    ) -> Option<alloc::boxed::Box<dyn crate::extshm::ShmTxTransaction>> {
        let crate::wire::PushOwnedVariant::CodecZenohMsgPut(put) = &push.body else {
            return None;
        };
        self.shm_tx_over(
            crate::put_payload::shm_descriptors(put),
            crate::held_list::HeldList::entries(&push.extensions).unwrap_or(&[]),
            priority,
            reliable,
        )
    }

    /// The transaction over `descriptors`, the shared-memory buffers of a message whose
    /// `extensions` give its band, on the link a message of `reliable` routed on `route` leaves
    /// on; `None` for a message that names no buffer or a session without shared memory.
    #[cfg(all(
        feature = "session-extshm",
        any(
            feature = "codec-push",
            feature = "codec-request",
            feature = "codec-response"
        )
    ))]
    #[cfg(feature = "alloc")]
    fn shm_tx_over(
        &self,
        descriptors: alloc::vec::Vec<&[u8]>,
        extensions: &[wz_codecs::ext_entry::ExtEntryOwned<crate::wire::WireStorage>],
        route: Priority,
        reliable: bool,
    ) -> Option<alloc::boxed::Box<dyn crate::extshm::ShmTxTransaction>> {
        if descriptors.is_empty() || !self.is_shm() {
            return None;
        }
        let handoff = self.route().with_conduit_link(
            crate::reliability::Reliability::from_reliable_bool(reliable),
            self.conduit_priority(route),
            |link| link.shm_handoff(),
        )?;
        let mut transaction = handoff.begin(crate::put_payload::priority_band(extensions));
        for descriptor in descriptors {
            transaction.on_tx(descriptor);
        }
        Some(transaction)
    }

    /// R311y220 — the priority-carrying twin of [`Self::send_network_message`]: the
    /// data-plane Push arm routes `priority` to [`Self::dispatch_push`] (the app's
    /// chosen QoS band, which `select_link` pins to one aggregated link) instead of
    /// the hard-coded DEFAULT. This differs from the base ONLY in the Push arm — all
    /// other arms are control-plane and IGNORE `priority` by construction (Declare /
    /// Oam self-specify `Priority::Control` inside their own dispatch; Request /
    /// Interest carry no priority parameter at all; R2594 — a Response reads its
    /// band off its own `ext_qos` in `dispatch_response`), so a non-DEFAULT
    /// priority reaching a non-Push message is inert rather than mis-banded. A
    /// non-QoS session further clamps `priority` back to DEFAULT downstream in
    /// [`Self::dispatch_network_message_at`] (`is_qos()` gate), so the twin is a no-op
    /// on every build that has not negotiated per-priority conduits.
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-declare",
        feature = "declare-interest",
        feature = "codec-linkstate",
        feature = "codec-response",
        feature = "codec-response-final"
    ))]
    #[cfg(feature = "alloc")]
    fn send_network_message_qos_dispatch(
        &self,
        msg: crate::network_message::NetworkMessage,
        reliable: bool,
        express: bool,
        priority: Priority,
    ) -> Result<(), SendWireError> {
        // `priority` is consumed ONLY in the `#[cfg(feature = "codec-push")]` Push
        // arm below. In a build where the fn-gate is satisfied by a NON-push codec
        // (codec-request / codec-declare / declare-interest / codec-linkstate /
        // codec-response{,-final}) the Push arm elides and `priority` would be an
        // unused binding (clippy `-D warnings` reject) — the same gate-skew class the
        // `_ => { let _ = (express, reliable); }` catch arm guards for the other
        // params. The guard is mutually exclusive with the Push arm's own
        // `#[cfg(codec-push)]`, so it can never double-bind.
        #[cfg(not(feature = "codec-push"))]
        let _ = priority;
        // R311nh — the match patterns are FULLY-QUALIFIED (no `use NetworkMessage`
        // alias). The fn-gate above is `any(codec-push, codec-request,
        // codec-declare, declare-interest)`, but each typed arm keys off its own
        // narrower origination gate (the Declare arm on the declare-* union, not
        // bare `codec-declare`). That makes the fn-gate WIDER than the arm union:
        // a `codec-declare`-only build (no origination feature) compiles the fn
        // with ONLY the `_ =>` catch arm, so a local `use` alias would go unused
        // (clippy `-D warnings` reject — the latent gate-skew). Fully-qualifying
        // each pattern removes the alias entirely, so import-usage no longer
        // depends on which arms compile: the unused-import failure class is
        // unrepresentable here regardless of the fn-gate / arm-gate skew.
        match msg {
            // Push data-plane arm (B5b-2): mint SN + frame + batch-absorb,
            // then `express` drains the open batch window (the
            // flush_if_express parity).
            #[cfg(feature = "codec-push")]
            crate::network_message::NetworkMessage::Push(push) => {
                self.dispatch_push(priority, *push, reliable)?;
                #[cfg(feature = "transport-batching")]
                if express {
                    self.flush_express(priority);
                }
                #[cfg(not(feature = "transport-batching"))]
                let _ = express;
                Ok(())
            }
            // Request arm (R311mu, B5b-2b-2): the z_get initiator path. A
            // Query carries no express batch window — `dispatch_request`
            // mints the SN, frames, and batch-absorbs reliably, parity with
            // the prior `send_request_query` (which dispatched reliable with
            // no flush).
            #[cfg(feature = "codec-request")]
            crate::network_message::NetworkMessage::Request(request) => {
                let _ = express;
                self.dispatch_request(*request, reliable)
            }
            // Declare arm (R311mw, B5b-2b-3): the liveliness-token declare /
            // undeclare origination path. A Declare carries no express batch
            // window — `dispatch_declare` mints the SN, frames, and
            // batch-absorbs reliably, parity with the prior
            // `send_declare_token` / `send_undeclare_token` (which dispatched
            // reliable with no flush). R311mx — gated on the SAME declare-*
            // origination union as `dispatch_declare` (not bare `codec-declare`):
            // the arm exists exactly where it can dispatch, so a build that turns
            // `codec-declare` on with no origination feature routes a Declare to
            // the no-emit catch arm instead of referencing an absent dispatch.
            //
            // R311y513 — the ROUTING originator, added because the union above is an
            // APP-SURFACE union and a routing peer is not an app. A `routing-peer`
            // build pulls `codec-declare` (its own manifest calls the Declare wire
            // surface "part of a routing peer's contract") but NONE of the declare-*
            // features, which in this crate also switch on the `observer.rs`
            // session-declaration surface a mesh node never uses. So every Declare a
            // linkstate forwarder originated — the sub / qabl / token floods, the
            // tree-change re-advertise, and the terminating DeclareFinal that closes
            // a client's CURRENT interest — fell to the no-emit catch arm and
            // returned `FeatureDisabled`, silently. The condition mirrors the OAM arm
            // below EXACTLY and for the same reason: `codec-linkstate` + `codec-push`
            // is what a routing peer IS inside this crate. It compiles the send
            // dispatch and nothing else — no app surface follows it.
            #[cfg(any(
                feature = "declare-keyexpr",
                feature = "declare-subscriber",
                feature = "declare-queryable",
                feature = "declare-token",
                feature = "liveliness-token",
                all(
                    feature = "codec-declare",
                    feature = "codec-linkstate",
                    feature = "codec-push"
                )
            ))]
            crate::network_message::NetworkMessage::Declare(declare) => {
                let _ = express;
                self.dispatch_declare(*declare, reliable)
            }
            // Interest arm (R311mx, B5b-2b-4): the liveliness subscriber /
            // get / final path. An Interest carries no express batch window —
            // `dispatch_interest` mints the SN, frames, and batch-absorbs
            // reliably, parity with the prior `send_interest_liveliness_*` /
            // `send_interest_final` (which dispatched reliable with no flush).
            // Interest is the unconditional `NetworkMessage` variant, so this
            // arm gates on `declare-interest` (the feature that authors the
            // liveliness interest path), not a `codec-*` feature.
            // R311y513 — the routing originator here too, and it is NOT theoretical:
            // the `routing-interest-pending-gc` broker (R311y512) PROPAGATES a
            // downstream client's CURRENT interest upstream through this very seam.
            // On a build without `declare-interest` every propagated copy would
            // return `FeatureDisabled`, the broker would count 0 copies sent, and it
            // would degrade — silently — into the inline answer it exists to replace.
            // Same `codec-linkstate` + `codec-push` routing marker as the Declare and
            // OAM arms; `interest_body` carries no feature gate at all, so nothing
            // else follows.
            #[cfg(any(
                feature = "declare-interest",
                all(feature = "codec-linkstate", feature = "codec-push")
            ))]
            crate::network_message::NetworkMessage::Interest(interest) => {
                let _ = express;
                self.dispatch_interest(interest, reliable)
            }
            // OAM-LINKSTATE arm (R311qz, c3d): the linkstate-peer routing TX
            // path. The forwarder floods a self-built topology carrier; like
            // Declare/Interest it carries no express batch window —
            // `dispatch_oam` mints the SN, frames, and batch-absorbs
            // reliably. Co-gated `codec-linkstate` (the OAM TX consumer) +
            // `codec-push` (the send infrastructure `dispatch_oam` rides). The
            // `routing-peer` feature PULLS `codec-push` (R311rd), so a routing
            // peer always compiles this arm; a `codec-linkstate`-only build
            // with no send path routes Oam to the no-emit catch arm instead
            // of an absent `dispatch_oam`.
            #[cfg(all(feature = "codec-linkstate", feature = "codec-push"))]
            crate::network_message::NetworkMessage::Oam(oam) => {
                let _ = express;
                self.dispatch_oam(oam, reliable)
            }
            // Response / ResponseFinal arms (R311uc): the linkstate-peer query
            // RETURN path. The forwarder relays a queryable's Reply back toward the
            // querier through this seam; like Declare/Request the reply carries no
            // express batch window — `dispatch_response{,_final}` mints the SN,
            // frames, and batch-absorbs reliably.
            #[cfg(feature = "codec-response")]
            crate::network_message::NetworkMessage::Response(response) => {
                let _ = express;
                self.dispatch_response(*response, reliable)
            }
            #[cfg(feature = "codec-response-final")]
            crate::network_message::NetworkMessage::ResponseFinal(response_final) => {
                let _ = express;
                self.dispatch_response_final(response_final, reliable)
            }
            // Not yet routed through the seam (or inbound-only). Honest no-emit
            // reject, never a panic — symmetric with the multicast arm. The
            // `reliable` discard keeps the param used when this is the only arm
            // present (e.g. a `codec-declare`-on build with no origination
            // feature, where every typed arm is cfg'd out).
            _ => {
                let _ = (express, reliable);
                Err(SendWireError::FeatureDisabled)
            }
        }
    }

    /// See [`Self::dispatch_push`]. Gated on the declare-* origination union
    /// (the features whose senders actually emit a `Declare`); the R311mx
    /// send-seam Declare arm carries the SAME gate so the arm exists exactly
    /// where `dispatch_declare` does (a build that turns `codec-declare` on
    /// without any origination feature — e.g. `declare-interest` alone — emits
    /// no `Declare`, so the seam routes it to the no-emit catch arm instead).
    #[cfg(any(
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",        feature = "liveliness-token",
        // R311y513 — the ROUTING originator. Kept character-identical to the send
        // seam's arm gate: the arm must exist exactly where this fn does, and the
        // two drifting apart is the failure mode the R311mx note above describes.
        all(
            feature = "codec-declare",
            feature = "codec-linkstate",
            feature = "codec-push"
        ),
    ))]
    #[cfg(feature = "alloc")]
    fn dispatch_declare(
        &self,
        declare: crate::transport_profile::owned::DeclareOwned,
        reliable: bool,
    ) -> Result<(), SendWireError> {
        self.dispatch_declare_at(DispatchStage::Fresh, &declare, reliable)
            // Only a probe can end in `NoRoom`, and this is not one.
            .map(|_| ())
    }

    /// [`Self::dispatch_declare`] at a stage, borrowing the message so that a probe that finds no
    /// room leaves it whole with the caller (see `Self::try_send_network_message_qos`).
    #[cfg(any(
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "liveliness-token",
        all(
            feature = "codec-declare",
            feature = "codec-linkstate",
            feature = "codec-push"
        ),
    ))]
    #[cfg(feature = "alloc")]
    fn dispatch_declare_at(
        &self,
        stage: DispatchStage,
        declare: &crate::transport_profile::owned::DeclareOwned,
        reliable: bool,
    ) -> Result<Dispatched, SendWireError> {
        crate::owned_send::declare(declare, self.declare_form(), reliable, |message| {
            self.dispatch_network_message_at(stage, message)
        })
    }

    /// [`Self::dispatch_declare`] for a declaration the caller writes itself, from its
    /// own text, through the borrowed writers of [`crate::lent_control`]: the route a
    /// session with no allocator sends a `Declare` by, since the owned
    /// `DeclareOwned` that `dispatch_declare` takes is a heap object, and the route a
    /// lend-only session sends one by, whose slot would take the owned one's bytes. The routing is
    /// the same (`Priority::Control`, the QoS the declaration's envelope states,
    /// [`LentDeclaration::qos`], the `Declare` stats label); only the body's source differs.
    /// Always reliable, as `dispatch_declare`'s callers pass it.
    ///
    /// The declaration arrives as the arguments of its writer ([`LentDeclaration`]), so
    /// the encoder handed to the dispatch is one closure type for every caller: a closure
    /// of each caller's own type would give the dispatch one copy per caller. The
    /// `Declare` itself is built inside that closure, below the dispatch, and not by the
    /// caller: a caller that held it would carry its size in its own frame. Out of line for the
    /// same reason: each caller is a call to the one dispatch, not a copy of it.
    #[inline(never)]
    #[cfg(all(
        any(not(feature = "alloc"), feature = "tx-lend-only"),
        any(
            feature = "declare-keyexpr",
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token",
            feature = "liveliness-token"
        )
    ))]
    fn dispatch_declare_lent(&self, what: &LentDeclaration<'_>) -> Result<(), SendWireError> {
        let written = what.written_as(self.declare_form());
        self.dispatch_network_message_at(
            DispatchStage::Fresh,
            crate::transport_tx::OutboundMessage::declaration(
                written.qos(),
                true,
                crate::transport_tx::size_hint(|| written.encoded_len()),
                as_encoder(&|sink| crate::tx_buf::WireWrite::write_wire(&written, sink)),
            ),
        )
        .map(|_| ())
    }

    /// See [`Self::dispatch_push`]. The OAM-LINKSTATE TX path (c3d
    /// linkstate-peer flood). The reserve hint is the OAM's own measured
    /// size, and the oversize / fragment decision keys off the ACTUAL
    /// encoded length as well, so a large
    /// multi-node flood fragments correctly — PROVIDED `transport-fragmentation`
    /// is on, which the `routing-peer` feature PULLS (R311rd); without it an
    /// oversize OAM is dropped at the `u16` stream guard. Co-gated on
    /// `codec-push`: the OAM TX rides the `dispatch_network_message_at` send
    /// infrastructure the data plane brings (`routing-peer` pulls codec-push), so
    /// `codec-linkstate` alone — an encode-only build — does not pull this
    /// send path (which would orphan it without `dispatch_network_message_at`).
    #[cfg(all(feature = "codec-linkstate", feature = "codec-push"))]
    #[cfg(feature = "alloc")]
    fn dispatch_oam(
        &self,
        oam: crate::transport_profile::owned::OamOwned,
        reliable: bool,
    ) -> Result<(), SendWireError> {
        self.dispatch_oam_at(DispatchStage::Fresh, &oam, reliable)
            // Only a probe can end in `NoRoom`, and this is not one.
            .map(|_| ())
    }

    /// [`Self::dispatch_oam`] at a stage, borrowing the message so that a probe that finds no room
    /// leaves it whole with the caller (see `Self::try_send_network_message_qos`).
    #[cfg(all(feature = "codec-linkstate", feature = "codec-push"))]
    #[cfg(feature = "alloc")]
    fn dispatch_oam_at(
        &self,
        stage: DispatchStage,
        oam: &crate::transport_profile::owned::OamOwned,
        reliable: bool,
    ) -> Result<Dispatched, SendWireError> {
        crate::owned_send::oam(oam, reliable, |message| {
            self.dispatch_network_message_at(stage, message)
        })
    }

    /// Send the link-state OAM that carries `list`, the bytes of an encoded `LinkStateList`,
    /// written from its parts into the frame ([`crate::linkstate_oam::LinkstateOamOf`]): the
    /// message and the frame [`Self::send_network_message`] writes of the OAM
    /// [`crate::linkstate_oam::build_linkstate_oam_owned`] builds of that list, with no message
    /// built and nothing taken from the heap for one. The link's egress gate is asked of it as it
    /// is of that send, and a list the gate refuses is consumed as one the link sent.
    #[cfg(all(feature = "codec-linkstate", feature = "codec-push"))]
    #[cfg(feature = "alloc")]
    pub fn send_linkstate_list(&self, list: &[u8], reliable: bool) -> Result<(), SendWireError> {
        let oam = crate::linkstate_oam::LinkstateOamOf::new(list).map_err(SendWireError::Codec)?;
        #[cfg(wz_egress_gate)]
        if self.judges_egress()
            && !self.egress_gate_admits(&crate::judged::JudgedFacts::of_sent(
                crate::judged::JudgedKind::Oam,
                None,
                reliable,
            ))
        {
            return Ok(());
        }
        let encode = |sink: &mut crate::tx_buf::TxSink<'_>| oam.encode(sink);
        self.dispatch_network_message_at(
            DispatchStage::Fresh,
            crate::transport_tx::OutboundMessage::oam(
                oam.qos(),
                reliable,
                crate::transport_tx::size_hint(|| oam.encoded_len()),
                as_encoder(&encode),
            ),
        )
        .map(|_| ())
    }

    /// See [`Self::dispatch_push`].
    #[cfg(feature = "codec-request")]
    #[cfg(feature = "alloc")]
    fn dispatch_request(
        &self,
        request: crate::wire::RequestOwned,
        reliable: bool,
    ) -> Result<(), SendWireError> {
        self.dispatch_request_at(DispatchStage::Fresh, &request, reliable)
            // Only a probe can end in `NoRoom`, and this is not one.
            .map(|_| ())
    }

    /// [`Self::dispatch_request`] at a stage, borrowing the message so that a probe that finds no
    /// room leaves it whole with the caller (see `Self::try_send_network_message_qos`).
    #[cfg(feature = "codec-request")]
    #[cfg(feature = "alloc")]
    fn dispatch_request_at(
        &self,
        stage: DispatchStage,
        request: &crate::wire::RequestOwned,
        reliable: bool,
    ) -> Result<Dispatched, SendWireError> {
        let class = self.outbound_request_class(request);
        // The band and the express bit come off the Request itself, as a Response's do. Upstream's
        // transport reads both off the message:
        // `commons/zenoh-protocol/src/network/mod.rs` @ `NetworkBodyRef::Request(msg) => msg.ext_qos.get_priority(),`
        // and `commons/zenoh-protocol/src/network/mod.rs` @ `NetworkBodyRef::Request(msg) => msg.ext_qos.is_express(),`,
        // and an express message leaves its batch at once
        // (`io/zenoh-transport/src/common/pipeline.rs` @ `if !self.batching || $msg.is_express() {`).
        #[cfg(feature = "transport-batching")]
        let qos = crate::declare_ext_qos::read_request_qos(request);
        let ended = crate::owned_send::request(request, reliable, class, |message| {
            self.dispatch_network_message_at(stage, message)
        })?;
        #[cfg(feature = "transport-batching")]
        if qos.is_express() && ended == Dispatched::Sent {
            self.flush_express(qos.priority());
        }
        Ok(ended)
    }

    /// See [`Self::dispatch_push`]. The linkstate-peer query RETURN path: a
    /// queryable's `Response` (Reply / Err) relayed back toward the querier.
    #[cfg(feature = "codec-response")]
    #[cfg(feature = "alloc")]
    fn dispatch_response(
        &self,
        response: crate::wire::ResponseOwned,
        reliable: bool,
    ) -> Result<(), SendWireError> {
        self.dispatch_response_at(DispatchStage::Fresh, &response, reliable)
            // Only a probe can end in `NoRoom`, and this is not one.
            .map(|_| ())
    }

    /// [`Self::dispatch_response`] at a stage, borrowing the message so that a probe that finds
    /// no room leaves it whole with the caller (see `Self::try_send_network_message_qos`). The
    /// express flush follows only a response that left.
    #[cfg(feature = "codec-response")]
    #[cfg(feature = "alloc")]
    fn dispatch_response_at(
        &self,
        stage: DispatchStage,
        response: &crate::wire::ResponseOwned,
        reliable: bool,
    ) -> Result<Dispatched, SendWireError> {
        let class = self.outbound_response_class(response);
        // R2594 — the band and the express bit come off the Response ITSELF,
        // not a constant chosen here. A queryable's reply carries its query's
        // QoS and a relayed Response carries whatever its sender stamped, so
        // this is the one place both are honoured. Upstream's transport reads
        // them the same way:
        // `commons/zenoh-protocol/src/network/mod.rs` @ `NetworkBodyRef::Response(msg) => msg.ext_qos.get_priority(),`
        // It
        // was `Priority::DEFAULT` for every reply, so a `RealTime` query was
        // answered in the `Data` band. A non-QoS session still clamps the band
        // downstream.
        let qos = crate::declare_ext_qos::read_response_qos(response);
        let ended = crate::owned_send::response(response, reliable, class, |message| {
            self.dispatch_network_message_at(
                stage,
                message.on(self.reply_conduit(qos.priority(), reliable)),
            )
        })?;
        // Express drains the open batch window, as the Push arm does for an
        // express publish; only after a response that left.
        #[cfg(feature = "transport-batching")]
        if qos.is_express() && ended == Dispatched::Sent {
            self.flush_express(qos.priority());
        }
        Ok(ended)
    }

    /// See [`Self::dispatch_push`].
    #[cfg(feature = "codec-response-final")]
    #[cfg(feature = "alloc")]
    fn dispatch_response_final(
        &self,
        response_final: crate::transport_profile::owned::ResponseFinalOwned,
        reliable: bool,
    ) -> Result<(), SendWireError> {
        self.dispatch_response_final_at(DispatchStage::Fresh, &response_final, reliable)
            // Only a probe can end in `NoRoom`, and this is not one.
            .map(|_| ())
    }

    /// [`Self::dispatch_response_final`] at a stage, borrowing the message so that a probe that
    /// finds no room leaves it whole with the caller (see `Self::try_send_network_message_qos`).
    #[cfg(feature = "codec-response-final")]
    #[cfg(feature = "alloc")]
    fn dispatch_response_final_at(
        &self,
        stage: DispatchStage,
        response_final: &crate::transport_profile::owned::ResponseFinalOwned,
        reliable: bool,
    ) -> Result<Dispatched, SendWireError> {
        // R2595 — the band comes off the final's own `ext_qos`, as the Response
        // arm's does, so a terminator rides the conduit its replies rode. A
        // final built with `QosLevel::DEFAULT` carries no ext and lands on the
        // DEFAULT band exactly as before.
        let qos = crate::declare_ext_qos::read_response_final_qos(response_final);
        crate::owned_send::response_final(response_final, reliable, |message| {
            self.dispatch_network_message_at(
                stage,
                message.on(self.reply_conduit(qos.priority(), reliable)),
            )
        })
    }

    /// See [`Self::dispatch_push`].
    ///
    /// R311y513 — same routing-originator widening as the send seam's Interest arm
    /// (the `routing-interest-pending-gc` broker propagates through it); the two
    /// gates are kept identical so the arm exists exactly where this fn does.
    #[cfg(any(
        feature = "declare-interest",
        all(feature = "codec-linkstate", feature = "codec-push")
    ))]
    #[cfg(feature = "alloc")]
    fn dispatch_interest(
        &self,
        interest: crate::transport_profile::owned::InterestOwned,
        reliable: bool,
    ) -> Result<(), SendWireError> {
        self.dispatch_interest_at(DispatchStage::Fresh, &interest, reliable)
            // Only a probe can end in `NoRoom`, and this is not one.
            .map(|_| ())
    }

    /// [`Self::dispatch_interest`] at a stage, borrowing the message so that a probe that finds no
    /// room leaves it whole with the caller (see `Self::try_send_network_message_qos`).
    #[cfg(any(
        feature = "declare-interest",
        all(feature = "codec-linkstate", feature = "codec-push")
    ))]
    #[cfg(feature = "alloc")]
    fn dispatch_interest_at(
        &self,
        stage: DispatchStage,
        interest: &crate::transport_profile::owned::InterestOwned,
        reliable: bool,
    ) -> Result<Dispatched, SendWireError> {
        crate::owned_send::interest(interest, reliable, |message| {
            self.dispatch_network_message_at(stage, message)
        })
    }

    /// [`Self::dispatch_interest`] for an interest a lend-only session writes from its parts
    /// ([`crate::lent_control`]), into the slot its link lends: the same routing, with `qos` the
    /// `ext_qos` the interest carries, which the owned dispatch reads off the owned message. Always
    /// reliable, as every interest sender passes it. One encoder for every interest the session
    /// asks, counted by the writer it sends with.
    #[cfg(all(
        feature = "declare-interest",
        feature = "alloc",
        feature = "tx-lend-only"
    ))]
    fn dispatch_interest_lent(
        &self,
        interest: &wz_codecs::interest::InterestParts<'_>,
        qos: crate::sample::QosLevel,
    ) -> Result<(), SendWireError> {
        let encode = crate::lent_control::InterestOf(interest);
        self.dispatch_network_message_at(
            DispatchStage::Fresh,
            crate::transport_tx::OutboundMessage::interest(
                qos,
                true,
                crate::transport_tx::size_hint(|| crate::tx_buf::encoded_len(&encode)),
                &encode,
            ),
        )
        .map(|_| ())
    }

    /// R311jp — express short-circuit, zenoh-pico parity: an
    /// express-flagged message is encoded into the open batch like any
    /// other, then the whole frame is flushed immediately (`tx.c`
    /// `_z_transport_tx_get_express_status` arm calls
    /// `_z_transport_tx_flush_buffer` right after the encode).
    /// [`Self::dispatch_own_push`] calls this after its dispatch, with the
    /// flag of the QoS the Push left with. `priority` is the band the sender
    /// dispatched on; the drain is `Self::flush_express`'s.
    #[cfg(all(feature = "alloc", feature = "codec-push"))]
    fn flush_if_express(&self, priority: Priority, express: bool) {
        #[cfg(feature = "transport-batching")]
        if express {
            self.flush_express(priority);
        }
        #[cfg(not(feature = "transport-batching"))]
        let _ = (priority, express);
    }

    /// R239 — outbound `Request.request_id` generator. Returns the
    /// next rid and advances the internal counter by one. Mirrors
    /// zenoh-pico's `_z_unsafe_register_pending_query`
    /// (`vendor/zenoh-pico/src/session/query.c:99` —
    /// `_z_zint_t qid = zn->_query_id++` post-increment from 0). The
    /// first call returns `0`; each subsequent call returns the next
    /// integer.
    ///
    /// `Relaxed` ordering is sufficient — uniqueness is the only
    /// invariant the caller depends on and `fetch_add` is atomic
    /// under every ordering. The counter is a `RequestId` and wraps,
    /// as upstream's is and does
    /// (`zenoh/src/api/session.rs` @ `let qid = state.qid_counter.fetch_add(1, Ordering::SeqCst);`).
    pub fn alloc_next_request_id(&self) -> crate::wire_id::RequestId {
        self.next_outbound_request_id
            .fetch_add(1, Ordering::Relaxed)
    }

    /// Tell the drive loop the earliest moment the application layer needs it awake, in this
    /// session's clock; `None` withdraws the request. Replaces the previous value: the layer
    /// states the earliest of ALL its deadlines each time, which keeps one writer per session.
    pub fn set_app_wake_deadline_ms(&self, deadline_ms: Option<u64>) {
        self.app_wake_deadline_ms
            .store(deadline_ms.unwrap_or(u64::MAX), Ordering::Relaxed);
    }

    /// Spend the application layer's deadline if it is due at `now_ms`: `true` once, after which
    /// the layer has none until it states one again. The pump calls this before it raises
    /// [`IterationEvent::AppWake`](crate::driver_loop::IterationEvent::AppWake).
    pub fn take_app_wake_due(&self, now_ms: u64) -> bool {
        let deadline_ms = self.app_wake_deadline_ms.load(Ordering::Relaxed);
        deadline_ms != u64::MAX
            && deadline_ms <= now_ms
            && self
                .app_wake_deadline_ms
                .compare_exchange(deadline_ms, u64::MAX, Ordering::Relaxed, Ordering::Relaxed)
                .is_ok()
    }

    /// The deadline the application layer asked the loop to wake for, if it did.
    pub fn app_wake_deadline_ms(&self) -> Option<u64> {
        match self.app_wake_deadline_ms.load(Ordering::Relaxed) {
            u64::MAX => None,
            deadline_ms => Some(deadline_ms),
        }
    }

    /// R248 — outbound liveliness `token_id` generator. Returns the
    /// next token id and advances the internal counter by one. The
    /// id is consumed by [`Self::send_declare_token`] /
    /// [`Self::send_undeclare_token`] as the inner
    /// `decl_token`/`undecl_token` codec's `id` field and is kept on
    /// the `crate::session::LivelinessToken` RAII handle so the
    /// `Drop` impl can retract the same id without the caller
    /// threading it manually.
    ///
    /// Mirrors zenoh-pico's `_z_get_entity_id` consumed by
    /// `_z_declare_liveliness_token`; the first call returns `1`, as
    /// pico's counter starts there (`vendor/zenoh-pico/src/session/utils.c`
    /// @ `zn->_entity_id = 1;`) and upstream's does
    /// (`zenoh/src/net/runtime/mod.rs` @
    /// `next_id: AtomicU32::new(1), // 0 is reserved for routing core`).
    /// The id `0` is the one a router propagates a token under, with its
    /// keyexpr beside it, and a receiver reads a token of id `0` as that
    /// form (`declare::liveliness_subscriber`); a session that numbered its
    /// first token `0` was read as a router's.
    /// `Relaxed` ordering — uniqueness is the only invariant.
    ///
    /// A token id is a `u32` (`commons/zenoh-protocol/src/network/declare.rs`
    /// @ `pub type TokenId = u32;`): `None` once every one has been handed
    /// out, where upstream's counter wraps onto ids a live token may hold.
    pub fn alloc_next_token_id(&self) -> Option<u32> {
        #[cfg(feature = "shared-application-half")]
        if let Some(ids) = self.shared_node_ids() {
            return ids.take();
        }
        take_u32_id(&self.next_outbound_token_id)
    }

    /// R311y72 — outbound ENTITY id generator (the `SourceInfo.eid` a
    /// publisher stamps). Returns the next `u32` entity id and advances the
    /// counter; first call returns `0`. Drawn from its own id-space (not
    /// the token-id counter), the SSOT for "this session's next entity id".
    /// `Relaxed` — uniqueness within the session is the only invariant
    /// (cross-session collisions are keyed out by the accompanying zid).
    /// `None` once every `u32` has been handed out, as for a token id.
    pub fn alloc_next_entity_id(&self) -> Option<u32> {
        #[cfg(feature = "shared-application-half")]
        if let Some(ids) = self.shared_node_ids() {
            return ids.take();
        }
        take_u32_id(&self.next_outbound_entity_id)
    }

    /// R279 — outbound liveliness-subscriber `interest_id` generator.
    /// Returns the next interest id and advances the internal counter
    /// by one. The id is consumed by
    /// [`Self::send_interest_liveliness_subscriber`] /
    /// [`Self::send_interest_final`] as the inner `Interest::interest_id`
    /// field and is kept on the
    /// `crate::session::LivelinessSubscriber` RAII handle so the
    /// `Drop` impl can emit the matching `InterestFinal` (ending the
    /// `FUTURE` flow) without the caller threading the id manually.
    ///
    /// Mirrors zenoh-pico's `_z_get_entity_id` consumed by
    /// `_z_register_liveliness_subscriber`
    /// (`vendor/zenoh-pico/src/net/liveliness.c:169-198`); first call
    /// returns `0` matching the post-increment-from-zero convention.
    /// `Relaxed` ordering — uniqueness is the only invariant.
    ///
    /// An interest id is a `u32` (`commons/zenoh-protocol/src/network/interest.rs`
    /// @ `pub type InterestId = u32;`, drawn from `zenoh/src/net/runtime/mod.rs`
    /// @ `pub fn next_id(&self) -> u32 {`): `None` once every one has been
    /// handed out, where a wrapped id could name an Interest still standing
    /// on the peer.
    ///
    /// The ids from [`crate::wire_id::SNAPSHOT_INTERESTS`] up are the session's liveliness
    /// snapshots', each named by its get's request id ([`crate::wire_id::snapshot_interest_id`]),
    /// so this hands out none of them: `None` once the ids below are spent. A peer's Interest ids
    /// are not held to that split: Interest ids are the declarer's, the peer's Interests answered
    /// under its ids and the session's under its own, so the two spaces never meet on a link.
    pub fn alloc_next_interest_id(&self) -> Option<crate::wire_id::InterestId> {
        #[cfg(feature = "shared-application-half")]
        if let Some(ids) = self.shared_node_ids() {
            return ids.take_interest();
        }
        take_interest_id(&self.next_outbound_interest_id)
    }

    /// Take this link's token, interest and entity ids from `ids`, its node's, from now on: a
    /// link of a node whose faces share an application half, installed before its session
    /// declares or asks anything, so that no id of the link's own counters is out.
    #[cfg(feature = "shared-application-half")]
    pub fn share_node_ids(&self, ids: alloc::sync::Arc<NodeIds>) {
        R::with_mutex_mut(&self.node_ids, |slot| *slot = Some(ids));
    }

    /// The node's ids where this link takes its ids from them ([`Self::share_node_ids`]).
    #[cfg(feature = "shared-application-half")]
    fn shared_node_ids(&self) -> Option<alloc::sync::Arc<NodeIds>> {
        R::with_mutex_mut(&self.node_ids, |slot| slot.clone())
    }

    /// R121e — encode + dispatch a `Push` (literal keyexpr, `Put`
    /// payload) on the outbound link, wrapped in a single-message
    /// `Frame` transport-envelope.
    ///
    /// Wire shape composed by this method
    /// (`encode_frame_with_push` + `build_push_literal` +
    /// `MsgPut::encode`):
    ///
    /// ```text
    ///   [parent_flags | T_MID_FRAME (0x05)]
    ///     VLE(sn) | Push.encode_bytes:
    ///       [push.header | M_derived] [WireexprLocal.encode] [MsgPut.encode]
    ///         MsgPut: [header 0x01] [VLE(payload_len)] [payload bytes]
    /// ```
    ///
    /// `keyexpr_suffix` carries the literal keyexpr string inline
    /// (no DECLARE alias indirection). `value` is the
    /// application-layer payload bytes. `reliable=true` sets
    /// `FLAG_T_FRAME_R` on the parent Frame header (mirrors
    /// zenoh-pico transport.c:380); the AP MVP pub/sub path
    /// passes `true` because the only consumer (z_sub) declares
    /// its subscription on the reliable channel by default.
    ///
    /// Preconditions (caller-enforced):
    ///   * The session FSM has reached the `Established` state
    ///     (post `send_open_ack` on Accepting side, post
    ///     `send_open_syn` echo + InitAck dispatch on Initiator
    ///     side). Sending a `Frame` before Established violates
    ///     the session-fsm §2.6 "Frame is established-only"
    ///     invariant and the peer drops the bytes — zenoh-pico
    ///     `unicast/transport.c::_z_unicast_recv_frame_t` guards
    ///     the non-Established state explicitly. Callers
    ///     typically poll `trace_snapshot` for
    ///     `send_open_ack > 0` (acceptor) or
    ///     `record_established_at > 0` (both sides) before the
    ///     first invocation.
    ///   * The underlying [`BoxedLinkDriver`] is non-blocking
    ///     OR the channel-decoupling pattern is in place
    ///     (`OutboundWriteDriver` in wz-ap-demo). Calling this
    ///     from inside an async future driven by the same Tokio
    ///     runtime as the driver's writer task — with a driver
    ///     that synchronously calls `block_on` — would trip the
    ///     "Cannot start a runtime from within a runtime" check.
    ///     `TokioLinkDriverAdapter`'s `send_blocking` calls
    ///     `block_on`; the wz-ap-demo binary substitutes the
    ///     mpsc-channel `OutboundWriteDriver` precisely to avoid
    ///     this trap (see wz-ap-demo `OutboundWriteDriver` doc).
    pub fn send_push_literal(
        &self,
        keyexpr_suffix: &str,
        value: &[u8],
        reliable: bool,
    ) -> Result<(), SendWireError> {
        // The DEFAULT-priority case of the express variant below (one home for
        // the build + dispatch, priority DEFAULT so no ext_qos ever rides).
        self.send_push_literal_qos(keyexpr_suffix, value, reliable, Priority::DEFAULT)
    }

    /// The one send of a Push its sender writes from its own key, bytes and metadata, in the form
    /// `form` names ([`PushParts`] reads it from a publication's parts), into the slot its link
    /// lends: a plain Put from the head its publisher's plain way wrote at its declare
    /// ([`crate::lent_push::PutHead`]), the head, the payload's length and the payload; any other
    /// plain Put from its parts ([`crate::lent_push::write_plain_put`]); and a Put or a Del with
    /// the metadata its publisher gave it from those fields
    /// ([`crate::lent_push::write_publication`]). Each is the wire of the owned builders
    /// ([`crate::push_build::build_push_literal_with_meta`] and its twins) with none of what they
    /// make to be encoded once and dropped.
    ///
    /// The send is `Self::dispatch_network_message_at`'s, so the congestion control, the
    /// batching window, the express flush and the fragmentation of an oversize payload are the
    /// owned message's. `qos` is what [`crate::declare_ext_qos::read_push_qos`] reads off the
    /// owned message's extension; a build without `pubsub-qos` writes none and reads the DEFAULT,
    /// here too. The network counters (`transport-stats`) count a plain Put as they count the
    /// owned message of the same parts (`crate::network_message::plain_put_stats_class`), and
    /// classify a publication by its owned message, so they leave that one to the owned send.
    ///
    /// `None`, with nothing sent, when this session rewrites what it originates: a session with
    /// a routing namespace prefixes the key of each message on its way out, which the caller's
    /// owned send does ([`Self::rewrites_originated_keys`]), so the caller sends the owned
    /// message. That is a fact about the session and not the build: a build that can carry a
    /// namespace keeps this send for every session that has none.
    ///
    /// One body for every form, so a sender that may hand any of them compiles one dispatch
    /// around its writers and not one per form.
    #[cfg(all(feature = "codec-push", feature = "alloc"))]
    fn send_push_at(
        &self,
        stage: DispatchStage,
        key: crate::named_key::NamedKey<'_>,
        value: &[u8],
        qos: Option<crate::sample::QosLevel>,
        form: PushForm<'_>,
        send: SendAs,
    ) -> Option<Result<Dispatched, SendWireError>> {
        let SendAs {
            reliable,
            express,
            priority,
        } = send;
        if self.rewrites_originated_keys() {
            return None;
        }
        let qos = push_qos(qos);
        let (mapping_id, suffix) = (key.wire().id(), key.wire().suffix());
        #[cfg(feature = "transport-stats")]
        let class = match form {
            #[cfg(feature = "transport-tx-lend")]
            PushForm::Publication(..) => return None,
            PushForm::Head(_) | PushForm::Plain => self.stats_keys_of(
                crate::network_message::named_put_stats_class(key.text(), value.len()),
                || Some(key.text()),
            ),
        };
        #[cfg(not(feature = "transport-stats"))]
        let class = crate::stats::NetworkStatsClass::unread();
        let write = |sink: &mut crate::tx_buf::TxSink<'_>| match form {
            PushForm::Head(head) => head.write(sink, value),
            PushForm::Plain => {
                crate::lent_push::write_plain_put(sink, mapping_id, suffix, value, qos)
            }
            #[cfg(feature = "transport-tx-lend")]
            PushForm::Publication(kind, meta) => {
                crate::lent_push::write_publication(sink, mapping_id, suffix, kind, value, meta)
            }
        };
        let encode = as_encoder(&write);
        // The Push's own size, worked out from its parts where they say it: a Push has no size
        // constant (its payload's bound is a u32 length), and the link lends a slot of this size,
        // which the writer above fills in its one pass. A Push the writer refuses is zero, and the
        // dispatch's own run of the writer refuses it with the same error, which it reports.
        let size = crate::transport_tx::size_hint(|| match form {
            PushForm::Head(head) => head.len_with(value),
            PushForm::Plain => crate::lent_push::plain_put_len(mapping_id, suffix, value, qos),
            #[cfg(feature = "transport-tx-lend")]
            PushForm::Publication(..) => crate::tx_buf::encoded_len(encode),
        });
        let sent = self.dispatch_network_message_at(
            stage,
            crate::transport_tx::OutboundMessage::publication(
                priority, reliable, qos, size, class, encode,
            ),
        );
        let sent = match sent {
            Ok(sent) => sent,
            Err(error) => return Some(Err(error)),
        };
        #[cfg(feature = "transport-batching")]
        if express {
            self.flush_express(priority);
        }
        #[cfg(not(feature = "transport-batching"))]
        let _ = express;
        Some(Ok(sent))
    }

    /// The caller's own send of a plain `Put` (no timestamp, encoding, source info or
    /// attachment) with the QoS the publisher set, on `key`: named on the wire as the caller's
    /// table names it, its whole text what the counters and filters read, written from its parts
    /// as `Self::send_push_at` says. The congestion control waits for room as the session's
    /// queue profile says.
    #[cfg(all(feature = "codec-push", feature = "alloc"))]
    pub fn send_plain_put_qos(
        &self,
        key: crate::named_key::NamedKey<'_>,
        value: &[u8],
        qos: Option<crate::sample::QosLevel>,
        send: SendAs,
    ) -> Option<Result<(), SendWireError>> {
        #[cfg(wz_egress_gate)]
        let meta = crate::metadata::PushMetadata {
            qos,
            ..Default::default()
        };
        #[cfg(wz_egress_gate)]
        let mut overwritten = None;
        #[cfg(wz_egress_gate)]
        let Some((parts, send)) = self.egress_judged_push(
            key,
            PushParts {
                kind: crate::sample::SampleKind::Put,
                value,
                meta: &meta,
                head: None,
            },
            send,
            EgressAsk::Admission,
            &mut overwritten,
        ) else {
            return Some(Ok(()));
        };
        #[cfg(wz_egress_gate)]
        let qos = parts.meta.qos;
        self.send_push_at(DispatchStage::Fresh, key, value, qos, PushForm::Plain, send)
            .map(|sent| sent.map(|_| ()))
    }

    /// `parts` and `send` as the link's egress gate leaves the publication they hold on `key`,
    /// asked as `ask` says: as they came where it admits it; with the QoS it gives in place of
    /// the publisher's, the metadata that carries it written into `overwritten`, and that QoS's
    /// express flag and band; none where it refuses it.
    #[cfg(all(wz_egress_gate, feature = "codec-push", feature = "alloc"))]
    fn egress_judged_push<'p>(
        &self,
        key: crate::named_key::NamedKey<'_>,
        parts: PushParts<'p>,
        send: SendAs,
        ask: EgressAsk,
        #[cfg_attr(not(wz_egress_qos), allow(unused_variables))] overwritten: &'p mut Option<
            crate::metadata::PushMetadata<'p>,
        >,
    ) -> Option<(PushParts<'p>, SendAs)> {
        match self.push_verdict(key, &parts, send, ask) {
            EgressVerdict::Refuse => None,
            EgressVerdict::Admit => Some((parts, send)),
            #[cfg(wz_egress_qos)]
            EgressVerdict::AdmitWith(qos) => {
                let meta = overwritten.insert(crate::metadata::PushMetadata {
                    qos: Some(qos),
                    ..parts.meta.clone()
                });
                Some((
                    PushParts { meta, ..parts },
                    SendAs {
                        express: qos.is_express(),
                        priority: qos.priority(),
                        ..send
                    },
                ))
            }
        }
    }

    /// What the link's egress gate answers of the publication `parts` hold on `key`, sent as
    /// `send` says, asked as `ask` says: asked whole by each send that offers it to the link but
    /// the one that follows its probe (`Self::spent_push_qos`), which asks its QoS alone, and
    /// never of one this link's sends leave to the owned message (a key the link rewrites), which
    /// the owned send asks. A link with no gate admits it.
    #[cfg(all(wz_egress_gate, feature = "codec-push", feature = "alloc"))]
    fn push_verdict(
        &self,
        key: crate::named_key::NamedKey<'_>,
        parts: &PushParts<'_>,
        send: SendAs,
        ask: EgressAsk,
    ) -> EgressVerdict {
        if !self.judges_egress() || self.rewrites_originated_keys() {
            return EgressVerdict::Admit;
        }
        let arm = match parts.kind {
            crate::sample::SampleKind::Put => crate::judged::DataArm::Put,
            crate::sample::SampleKind::Del => crate::judged::DataArm::Delete,
        };
        let literal = crate::judged::JudgedKey::Wire {
            id: 0,
            suffix: Some(key.text()),
            senders: false,
        };
        let facts = crate::judged::JudgedFacts::of_sent(
            crate::judged::JudgedKind::Push(arm),
            Some(literal),
            send.reliable,
        )
        .carrying(
            push_qos(parts.meta.qos),
            parts.value.len(),
            parts.meta.attachment.unwrap_or_default(),
        );
        self.egress_verdict(&facts, ask)
    }

    /// The one send of a Push its sender writes from its parts ([`PushParts`]) on `key`, asked of
    /// the link as `how` says ([`PushAsk`]): the link's egress gate asked as `how` names, then
    /// the Push written in the one form its parts are written in (`Self::send_push_at`) at the
    /// stage `how` names. `None`, with nothing sent, where the owned message is what goes out
    /// ([`crate::lent_push::LENT_PUBLICATION_MAY_DECLINE`]), which the caller then sends. A Push
    /// the gate refuses is answered [`Probed::Sent`]: it is dropped by a rule that is not
    /// congestion.
    ///
    /// One body for every way a Push is asked of its link, so a sender that asks it in several
    /// ways (a probe, then its own send) calls this one body and inlines none of it.
    #[cfg(all(feature = "codec-push", feature = "alloc"))]
    #[inline(never)]
    pub fn push_as(
        &self,
        key: crate::named_key::NamedKey<'_>,
        parts: PushParts<'_>,
        send: SendAs,
        how: PushAsk,
    ) -> Option<Result<Probed, SendWireError>> {
        #[cfg(wz_egress_gate)]
        parts.form(key)?;
        #[cfg(wz_egress_gate)]
        let mut overwritten = None;
        // The gate is asked whether the Push leaves on its first offer, and its QoS alone on a
        // send that follows a probe that asked it first: a rule that keeps what it admitted
        // would refuse it there.
        #[cfg(wz_egress_gate)]
        let gate = match how {
            PushAsk::Send(ask) | PushAsk::Offer(ask) => Some(ask),
            PushAsk::Try => Some(EgressAsk::Admission),
            PushAsk::Spent => cfg!(wz_egress_qos).then_some(EgressAsk::Qos),
        };
        #[cfg(wz_egress_gate)]
        let (parts, send) = match gate {
            Some(ask) => match self.egress_judged_push(key, parts, send, ask, &mut overwritten) {
                Some(judged) => judged,
                None => return Some(Ok(Probed::Sent)),
            },
            None => (parts, send),
        };
        let form = parts.form(key)?;
        let stage = match how {
            PushAsk::Send(_) => DispatchStage::Fresh,
            PushAsk::Offer(_) | PushAsk::Try => DispatchStage::Probe,
            PushAsk::Spent => DispatchStage::Spent,
        };
        let sent = self.send_push_at(stage, key, parts.value, parts.meta.qos, form, send);
        if how != PushAsk::Try {
            return sent.map(|sent| sent.map(Probed::of));
        }
        // No room for a reason the link's own stack answers is the caller's own send, which waits
        // for that stack as the queue profile says; only a pool with no slot is left the caller's.
        let sent = match sent {
            Some(Ok(Dispatched::NoRoom)) if self.tx_slot_claimable() => self.send_push_at(
                DispatchStage::Fresh,
                key,
                parts.value,
                parts.meta.qos,
                form,
                send,
            ),
            other => other,
        };
        // A session whose owner asks its sends to try answers the second send's want of room as
        // a refusal, which is this call's `Probed::NoRoom`.
        sent.map(|sent| match sent {
            Err(SendWireError::NoRoom) => Ok(Probed::NoRoom),
            sent => sent.map(Probed::of),
        })
    }

    /// The caller's own send of the Put or the Del `parts` hold, on `key`, in the one form its
    /// parts are written in ([`PushParts::takes_head`] says when that is its publisher's head),
    /// as `Self::push_as` says; the congestion control waits for room as the session's
    /// queue profile says. `None`, with nothing sent, where the owned message is what goes out
    /// ([`crate::lent_push::LENT_PUBLICATION_MAY_DECLINE`]), which the caller then sends. The
    /// link's egress gate is asked as `ask` says: [`EgressAsk::Qos`] for a message a probe of it
    /// already offered the link ([`Self::probe_push_qos`]).
    #[cfg(all(feature = "codec-push", feature = "alloc"))]
    #[inline]
    pub fn send_push_qos(
        &self,
        key: crate::named_key::NamedKey<'_>,
        parts: PushParts<'_>,
        send: SendAs,
        ask: EgressAsk,
    ) -> Option<Result<(), SendWireError>> {
        self.push_as(key, parts, send, PushAsk::Send(ask))
            .map(|sent| sent.map(|_| ()))
    }

    /// [`Self::send_push_qos`] that does not wait for a slot: a link whose pool has none for it
    /// now leaves it unsent and the caller's ([`Probed::NoRoom`]), to be sent again once one is
    /// free, with nothing counted as dropped and nothing closed. A want of room the link's own
    /// stack answers is waited for as the caller's own send waits.
    #[cfg(all(feature = "codec-push", feature = "alloc"))]
    #[inline]
    pub fn try_send_push_qos(
        &self,
        key: crate::named_key::NamedKey<'_>,
        parts: PushParts<'_>,
        send: SendAs,
    ) -> Option<Result<Probed, SendWireError>> {
        self.push_as(key, parts, send, PushAsk::Try)
    }

    /// The Put `parts` hold, on `key`, appended to the frame its conduit holds open in the window
    /// its caller opened: whether it was. An open frame is what a send of its lane came to before:
    /// the link's room, the frame's limits and its number were asked for then, so this put is
    /// written behind it with none of them asked again. `false`, with nothing written, for every
    /// put that is more than that, which [`Self::send_push_qos`] or [`Self::probe_push_qos`] then
    /// sends as any: one outside a window, one no open frame has room for, one that is not written
    /// from its publisher's head, an express one, one its link's gate or key rewriting reads, one
    /// whose sends are deferred, and one its link is not up for. A put that joins is counted by
    /// the network counters as a send of the same parts is once pushed
    /// (`Self::count_joined_push`): counting is not a reason to send it otherwise.
    #[cfg(all(
        feature = "codec-push",
        feature = "alloc",
        feature = "transport-batching"
    ))]
    pub fn join_push_qos(
        &self,
        key: crate::named_key::NamedKey<'_>,
        parts: PushParts<'_>,
        send: SendAs,
    ) -> bool {
        if send.express || !self.sends_open() {
            return false;
        }
        let Some(PushForm::Head(head)) = parts.form(key) else {
            return false;
        };
        #[cfg(wz_egress_gate)]
        if self.judges_egress() {
            return false;
        }
        if self.rewrites_originated_keys() {
            return false;
        }
        // A send its owner defers and a block-first message are queued by the session
        // (`Self::dispatch_network_message_in`).
        #[cfg(not(feature = "tx-lend-only"))]
        if self.deferred_sends.engaged()
            || head.qos().congestion() == crate::qos::CongestionControl::BlockFirst
        {
            return false;
        }
        let write = |sink: &mut crate::tx_buf::TxSink<'_>| head.write(sink, parts.value);
        let priority = self.conduit_priority(send.priority);
        let joined = self
            .route()
            .join(priority, send.reliable, as_encoder(&write));
        #[cfg(feature = "tx-expiry-run")]
        if joined {
            self.expiry_run_ends();
        }
        #[cfg(feature = "transport-stats")]
        if joined {
            self.count_joined_push(key, parts.value, priority, send.reliable);
        }
        joined
    }

    /// The network counters' count of a Put appended to an open frame ([`Self::join_push_qos`]):
    /// what a send of the same parts counts once it is pushed (`Self::send_push_at`'s class, and
    /// `Self::dispatch_network_message_in` as it pushes), so a build that counts sends the same
    /// frames as one that does not. Its payload is observed, and the message counted in the
    /// session's family and on the link its conduit is routed to.
    #[cfg(all(
        feature = "transport-stats",
        feature = "codec-push",
        feature = "alloc",
        feature = "transport-batching"
    ))]
    fn count_joined_push(
        &self,
        key: crate::named_key::NamedKey<'_>,
        value: &[u8],
        priority: Priority,
        reliable: bool,
    ) {
        let class = self.stats_keys_of(
            crate::network_message::named_put_stats_class(key.text(), value.len()),
            || Some(key.text()),
        );
        self.observe_payload(crate::stats_registry::StatsDirection::Tx, priority, &class);
        self.tx.stats.inc_tx_network(&class);
        self.route().with_conduit_link(
            crate::reliability::Reliability::from_reliable_bool(reliable),
            priority,
            |link| {
                self.count_network_message(
                    crate::stats_registry::StatsDirection::Tx,
                    link,
                    priority,
                    &class,
                )
            },
        );
    }

    /// A message with room ends a run of expiries (`TX_EXPIRY_CLOSE_AFTER`); with no bound there
    /// is no run to end.
    #[cfg(all(feature = "tx-expiry-run", wz_data_send))]
    fn expiry_run_ends(&self) {
        if !self.params.limits.tx_expiry_close_after().is_unbounded() {
            self.core.out_of_band.take(|s| s.expiry_run.pushed());
        }
    }

    /// [`Self::send_push_qos`] that waits for nothing: a link with no room for it now, whether its
    /// pool has no slot or its stack takes no more, leaves it unsent and the caller's
    /// ([`Probed::NoRoom`]), with nothing counted as dropped and nothing closed. For a caller that
    /// waits for the link's room itself with nothing of the session held, and sends it again then
    /// ([`Self::spent_push_qos`] once that wait is spent).
    #[cfg(all(feature = "codec-push", feature = "alloc"))]
    #[inline]
    pub fn probe_push_qos(
        &self,
        key: crate::named_key::NamedKey<'_>,
        parts: PushParts<'_>,
        send: SendAs,
    ) -> Option<Result<Probed, SendWireError>> {
        self.push_as(key, parts, send, PushAsk::Offer(EgressAsk::Admission))
    }

    /// [`Self::send_push_qos`] by a caller that spent the message's wait for room before it, with
    /// nothing of the session held ([`Self::probe_push_qos`]): the link is asked for room without a
    /// wait, and one with none is the message's congestion past its wait, a drop, or a blocking
    /// message's expiry ([`Self::settle_blocking_expiry`]), as a send that waited its whole wait
    /// here would end.
    #[cfg(all(feature = "codec-push", feature = "alloc"))]
    #[inline]
    pub fn spent_push_qos(
        &self,
        key: crate::named_key::NamedKey<'_>,
        parts: PushParts<'_>,
        send: SendAs,
    ) -> Option<Result<(), SendWireError>> {
        self.push_as(key, parts, send, PushAsk::Spent)
            .map(|sent| sent.map(|_| ()))
    }

    /// [`Self::send_push_qos`] offered to the link without waiting for room of any kind: a link
    /// whose pool has no slot for it now, whose stack has no room for it now, or whose conduit
    /// another sender holds leaves it unsent and the caller's ([`Probed::NoRoom`]), with nothing
    /// counted as dropped and nothing closed, where [`Self::try_send_push_qos`] waits for a stack
    /// as the caller's own send does. What a publish that states an admission retry offers each
    /// link on each pass (`crate::admission_retry::RetryPasses`): a frame it would otherwise wait
    /// for and drop is offered again on the next pass, asking the link's egress gate as `ask`
    /// says: [`EgressAsk::Admission`] on the first pass, [`EgressAsk::Qos`] on each after it.
    #[cfg(all(feature = "codec-push", feature = "alloc"))]
    #[inline]
    pub fn offer_push_qos(
        &self,
        key: crate::named_key::NamedKey<'_>,
        parts: PushParts<'_>,
        send: SendAs,
        ask: EgressAsk,
    ) -> Option<Result<Probed, SendWireError>> {
        self.push_as(key, parts, send, PushAsk::Offer(ask))
    }

    /// R311y215 — the express (priority-carrying) twin of
    /// [`Self::send_push_literal`]: dispatch a `Put` Push on the given QoS
    /// `priority` conduit. On a session that negotiated QoS (`Self::is_qos`) a
    /// non-DEFAULT priority rides its OWN per-(priority, reliability) SN conduit
    /// and stamps the Frame's `ext_qos` (id `0x1`, z64); on a non-QoS session —
    /// or a build without `transport-qos` — the priority has NO wire effect (one
    /// conduit, no ext_qos) and this behaves exactly as
    /// [`Self::send_push_literal`], so the signature is feature-stable
    /// ([[feedback-signature-stability]]). The AP publish API threads
    /// `Publisher` / `put` priority here; the `WzConfig` -> `Self::set_qos_offer`
    /// negotiation plumbing and the priority-select multilink e2e that exercises
    /// a live non-DEFAULT send land in R311y216 (step 8).
    pub fn send_push_literal_qos(
        &self,
        keyexpr_suffix: &str,
        value: &[u8],
        reliable: bool,
        priority: Priority,
    ) -> Result<(), SendWireError> {
        // Fixed-memory step S4 — under `tx-lend-only` the Put is encoded from
        // the caller's own `&str` and `&[u8]` through the codec's BORROWED view,
        // straight into the lent slot: the owned `PushOwned` the form below builds
        // (a copy of the keyexpr and a copy of the payload) is a heap object whose
        // only job is to be encoded and dropped. The network counters
        // (`transport-stats`) count it as the owned message of the same parts.
        #[cfg(all(feature = "codec-push", feature = "tx-lend-only"))]
        {
            // A Put the link's egress gate refuses is not sent, and answers as one that was.
            #[cfg(wz_egress_gate)]
            if self.judges_egress() {
                let facts = crate::judged::JudgedFacts::of_sent(
                    crate::judged::JudgedKind::Push(crate::judged::DataArm::Put),
                    Some(crate::judged::JudgedKey::Wire {
                        id: 0,
                        suffix: Some(keyexpr_suffix),
                        senders: false,
                    }),
                    reliable,
                )
                .carrying(crate::sample::QosLevel::DEFAULT, value.len(), &[]);
                match self.egress_verdict(&facts, EgressAsk::Admission) {
                    EgressVerdict::Refuse => return Ok(()),
                    EgressVerdict::Admit => {}
                    // The borrowed Put carries no QoS, so one the gate gives goes as the owned
                    // Put, written with it.
                    #[cfg(wz_egress_qos)]
                    EgressVerdict::AdmitWith(qos) => {
                        let mut push = build_push_literal(keyexpr_suffix, value)?;
                        crate::declare_ext_qos::set_push_qos(&mut push, qos)
                            .map_err(SendWireError::Codec)?;
                        self.dispatch_push(qos.priority(), push, reliable)?;
                        self.flush_if_express(qos.priority(), qos.is_express());
                        return Ok(());
                    }
                }
            }
            #[cfg(feature = "transport-stats")]
            let class = self.stats_keys_of(
                crate::network_message::named_put_stats_class(keyexpr_suffix, value.len()),
                || Some(keyexpr_suffix),
            );
            #[cfg(not(feature = "transport-stats"))]
            let class = crate::stats::NetworkStatsClass::unread();
            self.dispatch_network_message_at(
                DispatchStage::Fresh,
                // A Put built here carries no extension, so no `ext_qos`: the
                // default QoS, which `read_push_qos` answers for the same message.
                // The borrowed composition the multicast TX of a build with no
                // allocator encodes too (`multicast_tx::MulticastTxPut`).
                crate::transport_tx::OutboundMessage::publication(
                    priority,
                    reliable,
                    crate::sample::QosLevel::DEFAULT,
                    crate::transport_tx::size_hint(|| {
                        crate::lent_push::literal_put_len(keyexpr_suffix, value)
                    }),
                    class,
                    as_encoder(&|sink| {
                        crate::lent_push::literal_put(keyexpr_suffix, value)?.encode(sink)
                    }),
                ),
            )
            .map(|_| ())
        }
        #[cfg(all(feature = "codec-push", not(feature = "tx-lend-only")))]
        {
            let push = build_push_literal(keyexpr_suffix, value)?;
            self.dispatch_own_push(priority, push, reliable, false)?;
            Ok(())
        }
        #[cfg(not(feature = "codec-push"))]
        {
            let _ = (keyexpr_suffix, value, reliable, priority);
            Err(SendWireError::FeatureDisabled)
        }
    }

    /// R121g — encode + dispatch a `Declare(DeclKexpr)` on the
    /// outbound link, registering `mapping_id -> suffix` in the
    /// peer's keyexpr table. After the peer has parsed this frame
    /// (zenoh-pico's `_z_session_recv_declaration` populates the
    /// table), the publisher may emit aliased Pushes carrying only
    /// `mapping_id` (and optionally a per-Push suffix) via
    /// `send_push_aliased`.
    ///
    /// DECLARE outbound is hard-coded to the reliable channel — the
    /// session-FSM SN window enforces ordering between this frame
    /// and any subsequent aliased Push on the same channel, so the
    /// peer's table is guaranteed populated before a referencing
    /// Push arrives. A best-effort DECLARE would race against the
    /// aliased Push and the peer's resolver would reject the id;
    /// best-effort DECLARE has no production semantics in zenoh-pico.
    ///
    /// Preconditions match `send_push_literal` (the session FSM
    /// must have reached `Established`; the driver must be
    /// non-blocking or the channel-decoupling pattern must be in
    /// place to avoid `block_on`-in-runtime panic).
    ///
    /// R311g1 signature-stability retrofit — method signature stays
    /// `pub fn send_declare_keyexpr(...) -> Result<(), SendDeclareError>`
    /// across feature states; only the body branches on `declare-keyexpr`.
    /// When the feature is off, the method returns
    /// `Err(SendDeclareError::FeatureDisabled)` (fail-fast typed reject)
    /// rather than `Ok(())` (which would falsely promise a wire emit)
    /// or compiler-error-via-missing-symbol (which would re-introduce
    /// the `#[cfg(feature)] pub fn` anti-pattern). See
    /// `feedback_signature_stability` MEMORY note + R311g
    /// `send_close_with_reason` precedent.
    pub fn send_declare_keyexpr(
        &self,
        mapping_id: crate::wire_id::ExprId,
        suffix: &str,
    ) -> Result<(), SendDeclareError> {
        #[cfg(feature = "declare-keyexpr")]
        {
            // A4 — record for post-reconnect replay (pico `_z_cache_declaration` on
            // `_Z_RES_OK`) and send, as one step: a declaration made while a paced replay is
            // running is replayed in its turn and not sent ahead of what it depends on.
            self.declare_keyexpr_recorded(mapping_id, suffix, || {
                self.emit_declare_keyexpr(mapping_id, suffix)
            })?;
            // Recorded after the send, so the table never holds a declaration the peer was not
            // sent (zenoh-pico's `_z_register_resource` on the declaration's emit path). A link
            // whose session keeps the table records nothing: the session does.
            self.with_facts(|facts| {
                let keys = &mut facts.own_keyexprs;
                keys.sent_declaration(mapping_id, suffix)
            });
            // Kept for the link's egress gate too, which reads a key named by this id as the
            // literal it was declared for, whoever keeps the session's table.
            #[cfg(wz_egress_gate)]
            if self.judges_egress() {
                self.with_facts(|facts| {
                    let _ = facts.egress_keys.record(mapping_id, suffix);
                });
            }
            Ok(())
        }
        #[cfg(not(feature = "declare-keyexpr"))]
        {
            let _ = (mapping_id, suffix);
            Err(SendDeclareError::FeatureDisabled)
        }
    }

    /// Put a keyexpr declaration on the wire AGAIN, changing nothing else.
    ///
    /// zenoh-pico sends a declaration every time a key is declared, including a
    /// key its resource table already holds, and answers with the SAME id
    /// (`vendor/zenoh-pico/src/net/primitives.c` @
    /// `z_result_t _z_declare_resource(_z_session_t *zn, const _z_string_t *key, uint16_t *out_id) {`
    /// registers, which finds the existing entry, and sends anyway). A drop-in
    /// for it has to send it too, and this is that send: the same gates and the
    /// same frame as [`Self::send_declare_keyexpr`], without the two side
    /// effects that call has.
    ///
    /// The outbound mapping table already holds the pair, so writing it again
    /// would be a no-op; the reconnect cache is the one that matters. It holds
    /// one entry per declaration and an undeclare prunes ONE
    /// (`prune_declaration`'s first-match rule), so a second entry for
    /// an id that is retracted once would be replayed after a reconnect as a key
    /// nobody holds any more. The declaration is already cached, so this does
    /// not add another.
    pub fn resend_declare_keyexpr(
        &self,
        mapping_id: crate::wire_id::ExprId,
        suffix: &str,
    ) -> Result<(), SendDeclareError> {
        #[cfg(feature = "declare-keyexpr")]
        {
            self.emit_declare_keyexpr(mapping_id, suffix)
        }
        #[cfg(not(feature = "declare-keyexpr"))]
        {
            let _ = (mapping_id, suffix);
            Err(SendDeclareError::FeatureDisabled)
        }
    }

    /// Whether the declaration of `key` as `mapping_id` is kept off this link's wire
    /// ([`crate::shared_key_ids::LinkKeys::withholds_declaration`]), the peer's role read in the
    /// hold that reads the link's keys, as [`Self::key_wire_on_link`] reads it. Only the frame is
    /// withheld: the session records the declaration as it records any, so the key still resolves
    /// by its id here and a replay to another peer judges it again.
    #[cfg(feature = "declare-keyexpr")]
    fn withholds_declaration(&self, mapping_id: crate::wire_id::ExprId, key: &str) -> bool {
        #[cfg(feature = "shared-key-ids")]
        {
            self.with_facts(|facts| {
                let to_router = facts.handshake.peer_whatami == Some(0);
                facts
                    .link_keys
                    .withholds_declaration(mapping_id, key, to_router)
            })
        }
        #[cfg(not(feature = "shared-key-ids"))]
        {
            let _ = (mapping_id, key);
            false
        }
    }

    /// Whether the retraction of `mapping_id` is kept off this link's wire: its declaration was
    /// ([`Self::withholds_declaration`]).
    #[cfg(all(feature = "declare-keyexpr", feature = "declare-undeclare"))]
    fn withholds_retraction(&self, mapping_id: crate::wire_id::ExprId) -> bool {
        #[cfg(feature = "shared-key-ids")]
        {
            self.with_facts(|facts| facts.link_keys.withholds_retraction(mapping_id))
        }
        #[cfg(not(feature = "shared-key-ids"))]
        {
            let _ = mapping_id;
            false
        }
    }

    /// The frame of a keyexpr declaration, gated and dispatched — the part
    /// [`Self::send_declare_keyexpr`] and [`Self::resend_declare_keyexpr`]
    /// share, so a declaration the second sends is byte for byte what the first
    /// did.
    #[cfg(feature = "declare-keyexpr")]
    fn emit_declare_keyexpr(
        &self,
        mapping_id: crate::wire_id::ExprId,
        suffix: &str,
    ) -> Result<(), SendDeclareError> {
        // R300 — pre-emit gate. Both checks run BEFORE any wire
        // bytes leave or any mapping-table side effect; on Err
        // the session-link state is unchanged.
        let Some(declared) = core::num::NonZero::new(mapping_id) else {
            return Err(SendDeclareError::ReservedMappingIdZero);
        };
        // The upper end of the id space is the type: a mapping id is an
        // `ExprId`, as zenoh's `DeclareKeyExpr.id` is and zenoh-pico's
        // `uint16_t _id` is, so no id a caller can name is too wide for the wire.
        // The key's own judgement is the outbound key gate's, where the session holds its keys
        // to it in a build that has it; otherwise the suffix is sent as it is held, as zenoh-pico
        // sends it.
        #[cfg(feature = "outbound-key-canon")]
        self.params.key_gate.judge(suffix)?;
        // After the key gate, so a key it refuses is refused whatever the link's form.
        if self.withholds_declaration(declared.get(), suffix) {
            return Ok(());
        }
        // A lend-only session writes it from its parts, unless a namespace is to decorate the key
        // (below), which is done to the owned declaration.
        #[cfg(feature = "tx-lend-only")]
        if !self.rewrites_originated_keys() {
            return self
                .dispatch_declare_lent(&LentDeclaration::Keyexpr {
                    mapping_id: declared,
                    suffix,
                })
                .map_err(SendDeclareError::from);
        }
        let declare = build_declare_kexpr(self.declare_form(), declared.get(), suffix)?;
        // §5.21 routing-namespace — bake the namespace into the wire alias
        // DEFINITION (this is a direct `dispatch_declare`, below the egress
        // arm). The peer registers `id -> <ns>/<suffix>`, so a later aliased
        // Push/Request (which the decorator passes through unchanged, id != 0)
        // resolves UNDER the namespace at the peer instead of leaking to the
        // bare keyexpr; the local `own_keyexprs` in the send keeps the BARE
        // suffix for loopback resolution (transparent namespace, the zenoh
        // model). The reconnect replay re-applies the same via `replay_one`.
        #[cfg(feature = "routing-namespace")]
        let declare = self.namespace_egress_declare(declare)?;
        self.dispatch_declare(declare, /*reliable=*/ true)
            .map_err(SendDeclareError::from)
    }

    /// R121g — encode + dispatch a DECLARE-aliased `Push` (id != 0).
    /// Mirror of `send_push_literal` for the
    /// after-DECLARE-registration path. The caller MUST have
    /// invoked `send_declare_keyexpr` earlier on the same session
    /// (or relied on a prior in-band DECLARE) so the peer's keyexpr
    /// table contains a `mapping_id` entry; otherwise the peer
    /// drops the Push with an "unknown wireexpr id" error.
    ///
    /// `suffix=None` emits a pure-aliased Push (the declared
    /// literal is the full keyexpr). `suffix=Some(s)` emits a
    /// composite Push (the declared prefix + `s`) — useful when
    /// one DECLARE registers a common prefix and many Pushes carry
    /// the per-instance tail.
    pub fn send_push_aliased(
        &self,
        mapping_id: crate::wire_id::ExprId,
        suffix: Option<&str>,
        value: &[u8],
        reliable: bool,
    ) -> Result<(), SendWireError> {
        // An aliased form names a keyexpr this session declared, and a session with
        // no allocator declares none (`declare-keyexpr` needs the heap), so there is
        // no alias for it to name.
        #[cfg(all(feature = "codec-push", feature = "alloc"))]
        {
            let push = build_push_aliased(mapping_id, suffix, value)?;
            self.dispatch_own_push(Priority::DEFAULT, push, reliable, false)?;
            Ok(())
        }
        #[cfg(not(all(feature = "codec-push", feature = "alloc")))]
        {
            let _ = (mapping_id, suffix, value, reliable);
            Err(SendWireError::FeatureDisabled)
        }
    }

    /// R219 — encode + dispatch a literal-keyexpr `Push(MsgDel)` on
    /// the outbound link. Delete-keyexpr signal mirror of
    /// [`Self::send_push_literal`]: zenoh-pico's subscriber callback
    /// fires with `z_sample_kind = DELETE` on receipt.
    ///
    /// `MsgDel` carries no payload so the action accepts only the
    /// keyexpr suffix. Reliability gating + Established-state
    /// preconditions match [`Self::send_push_literal`].
    pub fn send_push_del_literal(
        &self,
        keyexpr_suffix: &str,
        reliable: bool,
    ) -> Result<(), SendWireError> {
        // With no allocator the Del is encoded from the caller's own `&str` through the
        // codec's borrowed view, straight into the lent slot, as `send_push_literal_qos`
        // does for a Put: the `Push` and `MsgDel` headers `build_push_del_literal` writes,
        // and no owned mirror.
        #[cfg(all(feature = "codec-push", not(feature = "alloc")))]
        {
            self.dispatch_network_message_at(
                DispatchStage::Fresh,
                crate::transport_tx::OutboundMessage::publication(
                    Priority::DEFAULT,
                    reliable,
                    crate::sample::QosLevel::DEFAULT,
                    crate::transport_tx::size_hint(|| {
                        crate::lent_push::literal_del_len(keyexpr_suffix)
                    }),
                    crate::stats::NetworkStatsClass::unread(),
                    as_encoder(&|sink| crate::lent_push::literal_del(keyexpr_suffix)?.encode(sink)),
                ),
            )
            .map(|_| ())
        }
        #[cfg(all(feature = "codec-push", feature = "alloc"))]
        {
            let push = build_push_del_literal(keyexpr_suffix)?;
            self.dispatch_own_push(Priority::DEFAULT, push, reliable, false)?;
            Ok(())
        }
        #[cfg(not(feature = "codec-push"))]
        {
            let _ = (keyexpr_suffix, reliable);
            Err(SendWireError::FeatureDisabled)
        }
    }

    /// R219 — encode + dispatch a DECLARE-aliased `Push(MsgDel)`
    /// (id != 0) on the outbound link. Delete-keyexpr signal mirror
    /// of [`Self::send_push_aliased`]. Same prior-`DeclKexpr`
    /// precondition as the Put variant: the peer must have absorbed
    /// a Declare for `mapping_id` earlier on the same session so
    /// the receive-side resolver can map it back to a literal
    /// keyexpr before firing the subscriber callback.
    pub fn send_push_del_aliased(
        &self,
        mapping_id: crate::wire_id::ExprId,
        suffix: Option<&str>,
        reliable: bool,
    ) -> Result<(), SendWireError> {
        // See `send_push_aliased`: no alias exists without the heap.
        #[cfg(all(feature = "codec-push", feature = "alloc"))]
        {
            let push = build_push_del_aliased(mapping_id, suffix)?;
            self.dispatch_own_push(Priority::DEFAULT, push, reliable, false)?;
            Ok(())
        }
        #[cfg(not(all(feature = "codec-push", feature = "alloc")))]
        {
            let _ = (mapping_id, suffix, reliable);
            Err(SendWireError::FeatureDisabled)
        }
    }

    /// R233 — metadata-bearing counterpart of `send_push_literal`.
    /// Threads every caller-set [`PushMetadata`] field onto the
    /// outbound `MsgPut`/Push so the wire receiver projects the same
    /// `Sample` shape the loopback path produces from
    /// `PublishOptions`. Reliability gating, frame-SN minting, and
    /// driver dispatch mirror the metadata-stripped fast path; only
    /// the Push builder differs.
    #[cfg(feature = "alloc")]
    pub fn send_push_with_meta_literal(
        &self,
        keyexpr_suffix: &str,
        value: &[u8],
        reliable: bool,
        meta: &PushMetadata,
    ) -> Result<(), SendWireError> {
        #[cfg(feature = "codec-push")]
        {
            let push = build_push_literal_with_meta(keyexpr_suffix, value, meta)?;
            self.dispatch_own_push(Priority::DEFAULT, push, reliable, meta.is_express())?;
            Ok(())
        }
        #[cfg(not(feature = "codec-push"))]
        {
            let _ = (keyexpr_suffix, value, reliable, meta);
            Err(SendWireError::FeatureDisabled)
        }
    }

    /// R233 — metadata-bearing counterpart of `send_push_aliased`.
    #[cfg(feature = "alloc")]
    pub fn send_push_with_meta_aliased(
        &self,
        mapping_id: crate::wire_id::ExprId,
        suffix: Option<&str>,
        value: &[u8],
        reliable: bool,
        meta: &PushMetadata,
    ) -> Result<(), SendWireError> {
        #[cfg(feature = "codec-push")]
        {
            let push = build_push_aliased_with_meta(mapping_id, suffix, value, meta)?;
            self.dispatch_own_push(Priority::DEFAULT, push, reliable, meta.is_express())?;
            Ok(())
        }
        #[cfg(not(feature = "codec-push"))]
        {
            let _ = (mapping_id, suffix, value, reliable, meta);
            Err(SendWireError::FeatureDisabled)
        }
    }

    /// R233 — metadata-bearing counterpart of
    /// `send_push_del_literal`. `meta.encoding` is silently dropped
    /// because `_z_msg_del_t` carries no encoding slot; the loopback
    /// branch enforces the same projection so neither side surfaces
    /// an `encoding` on a Del Sample.
    #[cfg(feature = "alloc")]
    pub fn send_push_del_with_meta_literal(
        &self,
        keyexpr_suffix: &str,
        reliable: bool,
        meta: &PushMetadata,
    ) -> Result<(), SendWireError> {
        #[cfg(feature = "codec-push")]
        {
            let push = build_push_del_literal_with_meta(keyexpr_suffix, meta)?;
            self.dispatch_own_push(Priority::DEFAULT, push, reliable, meta.is_express())?;
            Ok(())
        }
        #[cfg(not(feature = "codec-push"))]
        {
            let _ = (keyexpr_suffix, reliable, meta);
            Err(SendWireError::FeatureDisabled)
        }
    }

    /// R233 — metadata-bearing counterpart of
    /// `send_push_del_aliased`.
    #[cfg(feature = "alloc")]
    pub fn send_push_del_with_meta_aliased(
        &self,
        mapping_id: crate::wire_id::ExprId,
        suffix: Option<&str>,
        reliable: bool,
        meta: &PushMetadata,
    ) -> Result<(), SendWireError> {
        #[cfg(feature = "codec-push")]
        {
            let push = build_push_del_aliased_with_meta(mapping_id, suffix, meta)?;
            self.dispatch_own_push(Priority::DEFAULT, push, reliable, meta.is_express())?;
            Ok(())
        }
        #[cfg(not(feature = "codec-push"))]
        {
            let _ = (mapping_id, suffix, reliable, meta);
            Err(SendWireError::FeatureDisabled)
        }
    }

    /// Declare the entity `id` of `kind` on `key` over the link, a queryable answering for the
    /// whole of its key when `complete`: the one send of every entity's declaration. A lend-only
    /// or heapless session writes it from its parts into the lent slot, after the outbound key
    /// gate, and records it for the reconnect replay where the build keeps one; any other sends
    /// its kind's owned declaration. `Err(FeatureDisabled)` is its kind's send's.
    #[cfg(any(
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token"
    ))]
    pub fn send_declare_entity(
        &self,
        kind: DeclaredKind,
        id: crate::wire_id::EntityId,
        key: crate::named_key::NamedKey<'_>,
        complete: bool,
    ) -> Result<(), SendDeclareError> {
        #[cfg(not(feature = "declare-queryable"))]
        let _ = complete;
        #[cfg(any(not(feature = "alloc"), feature = "tx-lend-only"))]
        {
            // A namespace decorates the key, which is done to the owned declaration.
            #[cfg(feature = "routing-namespace")]
            if self.rewrites_originated_keys() {
                return self.send_owned_declaration(kind, id, key, complete);
            }
            // A declaration the link's egress gate refuses is consumed, and kept for no replay.
            #[cfg(wz_egress_gate)]
            if self.declaration_refused(kind, key) {
                return Ok(());
            }
            key.check_outbound(self.params.key_gate)?;
            let (mapping_id, suffix) = (key.wire().id(), key.wire().suffix());
            let what = match kind {
                #[cfg(feature = "declare-subscriber")]
                DeclaredKind::Subscriber => LentDeclaration::Subscriber {
                    id: u64::from(id),
                    mapping_id,
                    suffix,
                },
                #[cfg(feature = "declare-queryable")]
                DeclaredKind::Queryable => LentDeclaration::Queryable {
                    id: u64::from(id),
                    mapping_id,
                    suffix,
                    complete,
                },
                #[cfg(feature = "declare-token")]
                DeclaredKind::Token => LentDeclaration::Token {
                    id: u64::from(id),
                    mapping_id,
                    suffix,
                },
            };
            #[cfg(feature = "alloc")]
            {
                let send = || {
                    self.dispatch_declare_lent(&what)
                        .map_err(SendDeclareError::from)
                };
                match kind {
                    #[cfg(feature = "declare-subscriber")]
                    DeclaredKind::Subscriber => {
                        self.declare_subscriber_recorded(id, mapping_id, suffix, send)
                    }
                    #[cfg(feature = "declare-queryable")]
                    DeclaredKind::Queryable => {
                        self.declare_queryable_recorded(id, mapping_id, suffix, complete, send)
                    }
                    #[cfg(feature = "declare-token")]
                    DeclaredKind::Token => {
                        self.declare_token_recorded(id, mapping_id, suffix, send)
                    }
                }
            }
            #[cfg(not(feature = "alloc"))]
            {
                self.dispatch_declare_lent(&what)
                    .map_err(SendDeclareError::from)
            }
        }
        #[cfg(all(feature = "alloc", not(feature = "tx-lend-only")))]
        {
            self.send_owned_declaration(kind, id, key, complete)
        }
    }

    /// Declare the entity `id` of `kind` on `key` by its owned declaration, recorded for the
    /// reconnect replay and sent: the heap form's one send of every entity's declaration, and a
    /// lend-only session's where a namespace decorates the key. The cache keeps the key as the
    /// session holds it; the declaration on the wire is decorated
    /// ([`Self::namespace_egress_declare`]), as upstream's `Namespace` decorates every
    /// declaration its face sends
    /// (`zenoh/src/net/routing/namespace.rs` @
    /// `fn send_declare(&self, msg: &mut zenoh_protocol::network::Declare) {`).
    #[cfg(all(
        feature = "alloc",
        any(not(feature = "tx-lend-only"), feature = "routing-namespace"),
        any(
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token"
        )
    ))]
    fn send_owned_declaration(
        &self,
        kind: DeclaredKind,
        id: crate::wire_id::EntityId,
        key: crate::named_key::NamedKey<'_>,
        complete: bool,
    ) -> Result<(), SendDeclareError> {
        #[cfg(not(feature = "declare-queryable"))]
        let _ = complete;
        // A declaration the link's egress gate refuses is consumed, and kept for no replay.
        #[cfg(wz_egress_gate)]
        if self.declaration_refused(kind, key) {
            return Ok(());
        }
        let (mapping_id, suffix) = (key.wire().id(), key.wire().suffix());
        let send = |declare: crate::transport_profile::owned::DeclareOwned| -> Result<(), SendDeclareError> {
            #[cfg(feature = "routing-namespace")]
            let declare = self.namespace_egress_declare(declare)?;
            self.dispatch_declare(declare, /*reliable=*/ true)
                .map_err(SendDeclareError::from)
        };
        match kind {
            #[cfg(feature = "declare-subscriber")]
            DeclaredKind::Subscriber => {
                let declare = self.prepare_declare_subscriber(id, key)?;
                self.declare_subscriber_recorded(id, mapping_id, suffix, || send(declare))
            }
            #[cfg(feature = "declare-queryable")]
            DeclaredKind::Queryable => {
                let declare = self.prepare_declare_queryable(id, key, complete)?;
                self.declare_queryable_recorded(id, mapping_id, suffix, complete, || send(declare))
            }
            #[cfg(feature = "declare-token")]
            DeclaredKind::Token => {
                let declare = self.prepare_declare_token(id, key)?;
                self.declare_token_recorded(id, mapping_id, suffix, || send(declare))
            }
        }
    }

    /// Retract the entity `id` of `kind` over the link, naming its key as `names` says (the
    /// declaration's id and the rest of the key) when its declaration asked to: the one send of
    /// every entity's retraction. The reconnect replay's entry is dropped with it, and a
    /// retraction of an entry a paced replay had not told is not sent. A lend-only session writes
    /// it from its parts; any other sends its kind's owned retraction. What its send came to: `Ok`
    /// for one consumed with nothing to send (its gate refused it, a paced replay never told its
    /// declaration), and the link's refusal otherwise, `SendWireError::NoRoom` for a link with no
    /// room for it now, which its caller sends again once the link has room.
    #[cfg(any(
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token"
    ))]
    pub fn send_undeclare_entity(
        &self,
        kind: DeclaredKind,
        id: u64,
        names: Option<(crate::wire_id::ExprId, &str)>,
    ) -> Result<(), SendWireError> {
        // Judged by the key it names, before anything of it is sent or forgotten. A retraction
        // that names none is not asked: upstream's egress judges a retraction by its declaration's
        // key, which this link does not keep, and the declaration was judged by that key on its
        // way out, so the peer holds none the retraction could take back that the gate refused.
        #[cfg(wz_egress_gate)]
        if let (true, Some((mapping_id, suffix))) = (self.judges_egress(), names) {
            let facts = crate::judged::JudgedFacts::of_sent(
                crate::judged::JudgedKind::Declare {
                    arm: kind.judged_arm(),
                    undeclare: true,
                },
                sent_key(mapping_id, Some(suffix).filter(|rest| !rest.is_empty())),
                true,
            );
            if !self.egress_gate_admits(&facts) {
                return Ok(());
            }
        }
        #[cfg(all(feature = "tx-lend-only", feature = "declare-undeclare"))]
        {
            #[cfg(feature = "keyexpr-declare-on-use")]
            let mut whole = crate::wireexpr_resolve::KeyexprBuf::new();
            #[cfg(feature = "keyexpr-declare-on-use")]
            let names = self.retraction_key(names, &mut whole);
            let emit = || -> Result<(), SendWireError> {
                // The key a queryable's retraction names is decorated by a namespace, which is
                // done to the owned retraction (`namespace::apply_egress_declare`); the
                // retractions of the other kinds go undecorated, as upstream's do.
                #[cfg(all(feature = "routing-namespace", feature = "declare-queryable"))]
                if let (DeclaredKind::Queryable, Some((mapping_id, suffix)), true) =
                    (kind, names, self.rewrites_originated_keys())
                {
                    // A key that cannot be named goes by the id alone, as the heap form's does.
                    let declare = build_undeclare_queryable_on_wire(
                        self.declare_form(),
                        id,
                        mapping_id,
                        suffix,
                    )
                    .and_then(|declare| self.namespace_egress_declare(declare))
                    .unwrap_or_else(|_| build_undeclare_queryable(self.declare_form(), id));
                    return self.dispatch_declare(declare, /*reliable=*/ true);
                }
                let mut body = crate::lent_control::NamedKeyexpr::empty();
                let key = self.named_key_body(&mut body, names);
                let what = match kind {
                    #[cfg(feature = "declare-subscriber")]
                    DeclaredKind::Subscriber => LentDeclaration::UndeclareSubscriber { id, key },
                    #[cfg(feature = "declare-queryable")]
                    DeclaredKind::Queryable => LentDeclaration::UndeclareQueryable { id, key },
                    #[cfg(feature = "declare-token")]
                    DeclaredKind::Token => LentDeclaration::UndeclareToken { id, key },
                };
                self.dispatch_declare_lent(&what)
            };
            // A retraction a paced replay never told the declaration of is not sent.
            match kind {
                #[cfg(feature = "declare-subscriber")]
                DeclaredKind::Subscriber => {
                    self.retract_subscriber_recorded(id, names.is_some(), emit)
                }
                #[cfg(feature = "declare-queryable")]
                DeclaredKind::Queryable => {
                    self.retract_queryable_recorded(id, names.is_some(), emit)
                }
                #[cfg(feature = "declare-token")]
                DeclaredKind::Token => self.retract_token_recorded(id, names.is_some(), emit),
            }
            .unwrap_or(Ok(()))
        }
        #[cfg(not(all(feature = "tx-lend-only", feature = "declare-undeclare")))]
        {
            match (kind, names) {
                #[cfg(feature = "declare-subscriber")]
                (DeclaredKind::Subscriber, Some((mapping, suffix))) => {
                    self.send_undeclare_subscriber_naming(id, mapping, suffix)
                }
                #[cfg(feature = "declare-subscriber")]
                (DeclaredKind::Subscriber, None) => self.send_undeclare_subscriber(id),
                #[cfg(feature = "declare-queryable")]
                (DeclaredKind::Queryable, Some((mapping, suffix))) => {
                    self.send_undeclare_queryable_naming(id, mapping, suffix)
                }
                #[cfg(feature = "declare-queryable")]
                (DeclaredKind::Queryable, None) => self.send_undeclare_queryable(id),
                #[cfg(feature = "declare-token")]
                (DeclaredKind::Token, Some((mapping, suffix))) => {
                    self.send_undeclare_token_naming(id, mapping, suffix)
                }
                #[cfg(feature = "declare-token")]
                (DeclaredKind::Token, None) => self.send_undeclare_token(id),
            }
        }
    }

    /// R121i — encode + dispatch a `Declare(DeclSubscriber)` on the
    /// outbound link, registering a subscription on the peer for the
    /// keyexpr resolved by `(keyexpr_mapping_id, keyexpr_suffix)`. The
    /// peer's inbound dispatch (zenoh-pico's
    /// `_z_session_recv_declaration` -> `_z_register_subscription`)
    /// inserts `subscriber_id -> keyexpr` into its local subscriber
    /// table; subsequent Pushes from this peer that match the
    /// declared keyexpr will then trigger the wz-side inbound
    /// callback path.
    ///
    /// `keyexpr_mapping_id == 0` with `keyexpr_suffix = Some(s)`
    /// registers a literal keyexpr (the SubscribeR carries its own
    /// suffix on the wire). `keyexpr_mapping_id != 0` with
    /// `keyexpr_suffix = None` aliases a previously-declared peer
    /// keyexpr mapping (the bandwidth-efficient form); the optional
    /// `Some(s)` adds a per-subscription tail suffix to that alias.
    ///
    /// Same reliable-channel preconditions as
    /// `send_declare_keyexpr`: the SN-window ordering guarantees
    /// the peer's subscriber table is populated before any matching
    /// Push arrives.
    ///
    /// R311g1 — signature-stability: body cfg, signature stable.
    /// `Err(FeatureDisabled)` when `declare-subscriber` off.
    pub fn send_declare_subscriber(
        &self,
        subscriber_id: crate::wire_id::EntityId,
        key: crate::named_key::NamedKey<'_>,
    ) -> Result<(), SendDeclareError> {
        // A lend-only or heapless session writes every entity's declaration in one body, from the
        // caller's own text straight into the lent slot: no owned `DeclareOwned` is built.
        #[cfg(all(
            feature = "declare-subscriber",
            any(not(feature = "alloc"), feature = "tx-lend-only")
        ))]
        {
            self.send_declare_entity(DeclaredKind::Subscriber, subscriber_id, key, false)
        }
        #[cfg(all(
            feature = "declare-subscriber",
            feature = "alloc",
            not(feature = "tx-lend-only")
        ))]
        {
            // The build half is the shared `prepare_declare_subscriber`, which the seam-routed
            // `Session::declare_subscriber` calls too; the owned send records the declaration
            // for the reconnect replay (pico `_z_cache_declaration` on `_Z_RES_OK`) and sends it.
            self.send_owned_declaration(DeclaredKind::Subscriber, subscriber_id, key, false)
        }
        #[cfg(not(feature = "declare-subscriber"))]
        {
            let _ = (subscriber_id, key);
            Err(SendDeclareError::FeatureDisabled)
        }
    }

    /// R121i-b — encode + dispatch a `Declare(DeclQueryable)` on the
    /// outbound link, registering a queryable on the peer for the
    /// keyexpr resolved by `(keyexpr_mapping_id, keyexpr_suffix)`.
    /// The peer's inbound dispatch (zenoh-pico's
    /// `_z_session_recv_declaration` ->
    /// `_z_register_questionable_queryable`) inserts
    /// `queryable_id -> keyexpr` into its local queryable table; any
    /// `Request(Query)` arriving from this peer that matches the
    /// declared keyexpr will then trigger the wz-side `on_query`
    /// callback path (R121j+).
    ///
    /// AP MVP emits the `has_info_ext = false` shape — see
    /// `build_declare_queryable` doc for the rationale and the
    /// future split path for `complete = true` / non-zero `distance`.
    ///
    /// Same reliable-channel preconditions as
    /// `send_declare_keyexpr`: the SN-window ordering guarantees
    /// the peer's queryable table is populated before any matching
    /// `Request(Query)` arrives.
    ///
    /// R311g1 — signature-stability: body cfg, signature stable.
    /// `Err(FeatureDisabled)` when `declare-queryable` off.
    pub fn send_declare_queryable(
        &self,
        queryable_id: crate::wire_id::EntityId,
        key: crate::named_key::NamedKey<'_>,
        complete: bool,
    ) -> Result<(), SendDeclareError> {
        // See `send_declare_subscriber`: the one body writes the local `QueryableInfo` the
        // owned form stamps (omitted when it is the default).
        #[cfg(all(
            feature = "declare-queryable",
            any(not(feature = "alloc"), feature = "tx-lend-only")
        ))]
        {
            self.send_declare_entity(DeclaredKind::Queryable, queryable_id, key, complete)
        }
        #[cfg(all(
            feature = "declare-queryable",
            feature = "alloc",
            not(feature = "tx-lend-only")
        ))]
        {
            // See `send_declare_subscriber`: the record carries `complete`, so a complete
            // queryable survives the replay.
            self.send_owned_declaration(DeclaredKind::Queryable, queryable_id, key, complete)
        }
        #[cfg(not(feature = "declare-queryable"))]
        {
            let _ = (queryable_id, key, complete);
            Err(SendDeclareError::FeatureDisabled)
        }
    }

    /// R121i-b — encode + dispatch a `Declare(DeclToken)` on the
    /// outbound link, registering a liveliness token on the peer for
    /// the keyexpr resolved by `(keyexpr_mapping_id,
    /// keyexpr_suffix)`. The peer's inbound dispatch inserts
    /// `token_id -> keyexpr` into its liveliness-token table; the
    /// declared token then participates in zenoh-pico's liveliness
    /// notification fan-out (Z_FEATURE_LIVELINESS path).
    ///
    /// No extension surface — zenoh-pico's `_z_decl_token_encode`
    /// always emits the bare `_z_decl_commons_encode(has_ext=false)`
    /// shape, so this builder's wire bytes are byte-stable across
    /// every `(id, mapping, suffix)` triple.
    ///
    /// Same reliable-channel preconditions as
    /// `send_declare_keyexpr` / `send_declare_subscriber`.
    ///
    /// R311g1 — signature-stability: body cfg, signature stable.
    /// `Err(FeatureDisabled)` when `declare-token` off.
    ///
    /// R311mw (Level B, B5b-2b-3) — the build half (resolve + R300 gate +
    /// envelope assembly) is now `Self::prepare_declare_token`; this wrapper
    /// keeps the dispatch + reconnect-cache half. The seam-routed
    /// `Session::declare_token` shares the same `prepare_declare_token` SSOT
    /// and routes the emit through the transport send seam instead, so the two
    /// paths cannot diverge on the pico-safety gate. The wrapper survives for
    /// its byte-stable-wire-shape callers (the session_glue tests + the
    /// wz-ap-demo task).
    pub fn send_declare_token(
        &self,
        token_id: crate::wire_id::EntityId,
        key: crate::named_key::NamedKey<'_>,
    ) -> Result<(), SendDeclareError> {
        // See `send_declare_subscriber`: the one body, with no reconnect cache to copy the
        // keyexpr into in a heapless session.
        #[cfg(all(
            feature = "declare-token",
            any(not(feature = "alloc"), feature = "tx-lend-only")
        ))]
        {
            self.send_declare_entity(DeclaredKind::Token, token_id, key, false)
        }
        #[cfg(all(
            feature = "declare-token",
            feature = "alloc",
            not(feature = "tx-lend-only")
        ))]
        {
            self.send_owned_declaration(DeclaredKind::Token, token_id, key, false)
        }
        #[cfg(not(feature = "declare-token"))]
        {
            let _ = (token_id, key);
            Err(SendDeclareError::FeatureDisabled)
        }
    }

    /// R311mw (Level B, B5b-2b-3) — the BUILD half of
    /// [`Self::send_declare_token`]: resolve the keyexpr from
    /// `(keyexpr_mapping_id, keyexpr_suffix)`, run the R300 outbound
    /// pico-safety gate, and assemble the `Declare(DeclToken)` envelope.
    /// Returns the built [`DeclareOwned`] for the caller to hand to the
    /// transport send seam
    /// ([`Session::send_network_message`](../../wz_runtime_tokio/session/struct.Session.html)),
    /// mirroring how `request_build::build_request_query_with_meta` is the
    /// build half the seam-routed z_get shares with `send_request_query`. The
    /// pico-safety gate stays SSOT here — both the seam-routed
    /// `Session::declare_token` and the `send_declare_token` wrapper call this,
    /// so the validation is authored exactly once.
    #[cfg(all(feature = "declare-token", feature = "alloc"))]
    pub fn prepare_declare_token(
        &self,
        token_id: crate::wire_id::EntityId,
        key: crate::named_key::NamedKey<'_>,
    ) -> Result<crate::transport_profile::owned::DeclareOwned, SendDeclareError> {
        // R300 — same gate shape as `send_declare_subscriber`, on the key's whole text, which
        // the caller holds with the form that names it. The full path to `DeclareOwned` mirrors
        // `dispatch_declare` — the module-level `use` is `liveliness-token`-gated but this
        // build half is reachable under bare `declare-token` (the `send_declare_token` wrapper
        // path).
        key.check_outbound(self.params.key_gate)?;
        Ok(build_declare_token(
            self.declare_form(),
            u64::from(token_id),
            key.wire().id(),
            key.wire().suffix(),
        )?)
    }

    /// R311ou — the BUILD half of [`Self::send_declare_subscriber`], mirroring
    /// `Self::prepare_declare_token`: resolve the keyexpr from
    /// `(keyexpr_mapping_id, keyexpr_suffix)`, run the R300 outbound
    /// pico-safety gate, and assemble the `Declare(DeclSubscriber)` envelope.
    /// Returns the built [`DeclareOwned`] for the caller to route through the
    /// transport send seam
    /// ([`Session::send_network_message`](../../wz_runtime_tokio/session/struct.Session.html)).
    ///
    /// The seam-routed `Session::declare_subscriber` (R311ou — the routed
    /// subscriber that pico's `_z_register_subscriber` emits when
    /// `allowed_origin` allows remote, `vendor/zenoh-pico/src/net/primitives.c:235`)
    /// and the `send_declare_subscriber` wrapper both call this, so the
    /// pico-safety gate + envelope assembly stay authored exactly once (build
    /// SSOT). Mirror of the declare-token split landed in R311mw (B5b-2b-3).
    #[cfg(all(feature = "declare-subscriber", feature = "alloc"))]
    pub fn prepare_declare_subscriber(
        &self,
        subscriber_id: crate::wire_id::EntityId,
        key: crate::named_key::NamedKey<'_>,
    ) -> Result<crate::transport_profile::owned::DeclareOwned, SendDeclareError> {
        key.check_outbound(self.params.key_gate)?;
        Ok(build_declare_subscriber(
            self.declare_form(),
            u64::from(subscriber_id),
            key.wire().id(),
            key.wire().suffix(),
        )?)
    }

    /// A4 — record a declared key expression for reconnect replay and send its declaration, as one
    /// step (`record_and_send`): the twin of [`Self::declare_subscriber_recorded`] for the
    /// `Declare(DeclKexpr)` that registers a `mapping_id`. Signature-stable: without
    /// `session-reconnect` this is `emit()`. Gated on `alloc` (the suffix is copied into the cache)
    /// and not on `declare-keyexpr`, which implies it: the callers are, and the method itself is
    /// the same whichever declaration feature built it.
    #[cfg(feature = "alloc")]
    pub fn declare_keyexpr_recorded<E: From<SendWireError>>(
        &self,
        mapping_id: crate::wire_id::ExprId,
        suffix: &str,
        emit: impl FnOnce() -> Result<(), E>,
    ) -> Result<(), E> {
        #[cfg(feature = "session-reconnect")]
        {
            self.record_and_send(
                CachedDeclaration::Keyexpr {
                    mapping_id,
                    suffix: suffix.to_string(),
                },
                emit,
            )
        }
        #[cfg(not(feature = "session-reconnect"))]
        {
            let _ = (mapping_id, suffix);
            emit()
        }
    }

    /// R311mw — record a declared liveliness token for reconnect replay and send its declaration,
    /// as one step (`record_and_send`): `emit` sends the `Declare(DeclToken)` and runs only
    /// if the peer is to be told now, and a failed `emit` caches nothing. The session-level
    /// counterpart to the `Session::declare_token` seam emit: pico caches the declaration on
    /// `_Z_RES_OK` from `_z_send_n_msg`, so the cache is session-state bookkeeping AROUND the wire
    /// emit, not part of the transport seam, which is why the seam-routed caller hands its emit in.
    /// Signature-stable: without `session-reconnect` (no cache storage exists) this is `emit()`
    /// per R311g1.
    #[cfg(all(feature = "declare-token", feature = "alloc"))]
    pub fn declare_token_recorded<E: From<SendWireError>>(
        &self,
        token_id: crate::wire_id::EntityId,
        keyexpr_mapping_id: crate::wire_id::ExprId,
        keyexpr_suffix: Option<&str>,
        emit: impl FnOnce() -> Result<(), E>,
    ) -> Result<(), E> {
        #[cfg(feature = "session-reconnect")]
        {
            self.record_and_send(
                CachedDeclaration::Token {
                    token_id: u64::from(token_id),
                    mapping_id: keyexpr_mapping_id,
                    suffix: keyexpr_suffix.map(ToString::to_string),
                },
                emit,
            )
        }
        #[cfg(not(feature = "session-reconnect"))]
        {
            let _ = (token_id, keyexpr_mapping_id, keyexpr_suffix);
            emit()
        }
    }

    /// R311ou — record a declared subscriber for reconnect replay and send its declaration, as one
    /// step (pico `_z_cache_declaration` on `_Z_RES_OK`): the twin of
    /// `Self::declare_token_recorded`. Shared by the `send_declare_subscriber` wrapper and the
    /// seam-routed declare so the cache shape is authored once. Signature-stable: without
    /// `session-reconnect` this is `emit()`.
    pub fn declare_subscriber_recorded<E: From<SendWireError>>(
        &self,
        subscriber_id: crate::wire_id::EntityId,
        keyexpr_mapping_id: crate::wire_id::ExprId,
        keyexpr_suffix: Option<&str>,
        emit: impl FnOnce() -> Result<(), E>,
    ) -> Result<(), E> {
        #[cfg(feature = "session-reconnect")]
        {
            self.record_and_send(
                CachedDeclaration::Subscriber {
                    subscriber_id: u64::from(subscriber_id),
                    mapping_id: keyexpr_mapping_id,
                    suffix: keyexpr_suffix.map(ToString::to_string),
                },
                emit,
            )
        }
        #[cfg(not(feature = "session-reconnect"))]
        {
            let _ = (subscriber_id, keyexpr_mapping_id, keyexpr_suffix);
            emit()
        }
    }

    /// R311ow — the BUILD half of [`Self::send_declare_queryable`], the
    /// queryable sibling of [`Self::prepare_declare_subscriber`]: resolve the
    /// keyexpr from `(keyexpr_mapping_id, keyexpr_suffix)`, run the R300
    /// outbound pico-safety gate, and assemble the `Declare(DeclQueryable)`
    /// envelope. Returns the built [`DeclareOwned`] for the caller to route
    /// through the transport send seam
    /// ([`Session::send_network_message`](../../wz_runtime_tokio/session/struct.Session.html)).
    ///
    /// The seam-routed `Session::declare_queryable` (R311ow — the routed
    /// queryable that pico's `_z_register_queryable` emits when `allowed_origin`
    /// allows remote, `vendor/zenoh-pico/src/net/primitives.c:348`) and the
    /// `send_declare_queryable` wrapper both call this, so the pico-safety gate
    /// and envelope assembly stay authored exactly once (build SSOT). Mirror of
    /// the declare-subscriber split landed in R311ou.
    #[cfg(all(feature = "declare-queryable", feature = "alloc"))]
    pub fn prepare_declare_queryable(
        &self,
        queryable_id: crate::wire_id::EntityId,
        key: crate::named_key::NamedKey<'_>,
        complete: bool,
    ) -> Result<crate::transport_profile::owned::DeclareOwned, SendDeclareError> {
        key.check_outbound(self.params.key_gate)?;
        let mut declare = build_declare_queryable(
            self.declare_form(),
            u64::from(queryable_id),
            key.wire().id(),
            key.wire().suffix(),
        )?;
        // Stamp the local QueryableInfo completeness (the BestMatching producer
        // input). DEFAULT / incomplete omits the ext, so a plain queryable stays
        // byte-identical to before.
        set_declare_queryable_info(
            &mut declare,
            crate::queryable_info::QueryableInfo::local(complete),
        )?;
        Ok(declare)
    }

    /// R311ow — record a declared queryable for reconnect replay and send its declaration, as one
    /// step (pico `_z_cache_declaration` on `_Z_RES_OK`): the twin of
    /// [`Self::declare_subscriber_recorded`]. Shared by the `send_declare_queryable` wrapper and
    /// the seam-routed declare so the cache shape is authored once. Signature-stable: without
    /// `session-reconnect` this is `emit()`.
    pub fn declare_queryable_recorded<E: From<SendWireError>>(
        &self,
        queryable_id: crate::wire_id::EntityId,
        keyexpr_mapping_id: crate::wire_id::ExprId,
        keyexpr_suffix: Option<&str>,
        complete: bool,
        emit: impl FnOnce() -> Result<(), E>,
    ) -> Result<(), E> {
        #[cfg(feature = "session-reconnect")]
        {
            self.record_and_send(
                CachedDeclaration::Queryable {
                    queryable_id: u64::from(queryable_id),
                    mapping_id: keyexpr_mapping_id,
                    suffix: keyexpr_suffix.map(ToString::to_string),
                    complete,
                },
                emit,
            )
        }
        #[cfg(not(feature = "session-reconnect"))]
        {
            let _ = (queryable_id, keyexpr_mapping_id, keyexpr_suffix, complete);
            emit()
        }
    }

    /// R283 — encode + dispatch a pre-built `Declare(...)` envelope on
    /// the reliable outbound link. The declarer-side liveliness-token
    /// registry (`wz-session-core::declare::local_token`) builds the
    /// interest-response declarations (`Declare(DeclToken)` per matching
    /// held token, `Declare(DeclFinal)` terminator — each carrying the
    /// inbound `interest_id`) and the observer drains them through the
    /// `ResponseSink::send_declare` trait method, which resolves to this
    /// inherent method. Unlike `send_declare_token` (which builds the
    /// envelope from primitives + runs the R300 outbound-keyexpr gate),
    /// this takes a ready `DeclareOwned`: the registry already resolved
    /// the keyexpr from wz's own held-token state, which passed the
    /// outbound gate at `declare_token` time.
    ///
    /// R311y536 — the gate is the UNION OF ITS CALLERS, and it used to be
    /// narrower than them. It read `liveliness-token` alone, described as
    /// "the only feature that stages outbound `Declare` through the sink",
    /// and that stopped being true when the routed SUBSCRIBER replies
    /// arrived: `send_declare_subscriber_reply` is `declare-subscriber`-gated
    /// and `send_declare_final_reply` is `any(liveliness-token,
    /// declare-subscriber)`-gated, so a build with `declare-subscriber` ON and
    /// `liveliness-token` OFF compiled two callers of a method that did not
    /// exist (E0599). R311y530 fixed the BUILDER half of exactly this — it
    /// routed the final reply through the ungated `declare_build` twin
    /// precisely so the arm would compile without `liveliness-token` — and
    /// left the SINK it calls still gated on the old feature. Fixing the
    /// producer and not auditing the consumer is the recurring shape; the rule
    /// this now follows is that a helper's cfg must be the OR of every arm
    /// that calls it, computed from the call sites rather than from the
    /// feature that happened to introduce it.
    ///
    /// The body needs `codec-declare` for `encode_frame_with_declare`, and
    /// BOTH gate features supply it (`liveliness-token = ["codec-declare"]`,
    /// `declare-subscriber = ["codec-declare"]`), so the widened gate keeps
    /// that dependency satisfied by construction rather than by coincidence.
    ///
    /// Heap profile only: the argument is the owned record. A session with no
    /// allocator sends a declaration through the borrowed writers of
    /// [`crate::lent_control`] (`send_declare_subscriber`, `send_declare_queryable`).
    #[cfg(all(
        any(feature = "liveliness-token", feature = "declare-subscriber"),
        feature = "alloc"
    ))]
    pub fn send_declare(&self, declare: DeclareOwned) -> Result<(), SendWireError> {
        // §5.16 egress — the answer to an interest is a `Declare`, and upstream's egress
        // interceptor is asked of every message a face sends, an Interest's answer included.
        // Left unasked here, a subscriber, queryable or token whose own declaration the policy
        // denied is announced anyway the first time a peer's Interest reaches it. Asked of the
        // key as the user wrote it, before the namespace below decorates it, as a query reply
        // is; a denied answer is consumed, and the chain's `DeclareFinal`, which no policy
        // governs, still ends the peer's Interest. A build with no egress gate
        // (`reply-egress-gate`) asks nothing.
        #[cfg(feature = "reply-egress-gate")]
        if self.replies_judged()
            && !self.reply_gate_admits(&crate::judged::JudgedFacts::of_declare(&declare, true))
        {
            return Ok(());
        }
        // §5.21 routing-namespace — the answer to an interest is a `Declare` like any other
        // the node makes, and upstream's decorator gives it the prefix whatever the interest id
        // (`handle_declare_egress` reads none). This dispatch is below the egress arm, so it is
        // decorated here: left bare, the peer reads the answer as out of its namespace, parks
        // the declaration's id as blocked and swallows the retraction that follows, and a
        // peer that holds another namespace rebinds the id to the bare key.
        #[cfg(feature = "routing-namespace")]
        let Ok(declare) = self.namespace_egress_declare(declare) else {
            return Ok(());
        };
        self.dispatch_declare(declare, /*reliable=*/ true)
    }

    /// The answer to a peer's interest in a lend-only session: `lent` writes it from its parts
    /// into the slot the link lends, where [`Self::send_declare`] would encode the owned one there.
    /// The owned answer (`owned`, `None` for one that cannot be built, which is not sent either
    /// way) is built only for what reads it: a namespace decorates the owned answer's key, so a
    /// session that holds one sends it as `send_declare` does, and an egress policy asks its
    /// verdict of the owned answer, which decides whether the one from parts leaves.
    #[cfg(all(
        feature = "alloc",
        feature = "tx-lend-only",
        any(feature = "liveliness-token", feature = "declare-subscriber")
    ))]
    fn send_declare_from_parts(
        &self,
        owned: impl FnOnce() -> Option<crate::transport_profile::owned::DeclareOwned>,
        lent: impl FnOnce() -> Result<(), SendWireError>,
    ) -> Result<(), SendWireError> {
        if self.rewrites_originated_keys() {
            return owned().map_or(Ok(()), |declare| self.send_declare(declare));
        }
        #[cfg(feature = "reply-egress-gate")]
        if self.replies_judged() {
            let Some(declare) = owned() else {
                return Ok(());
            };
            if !self.reply_gate_admits(&crate::judged::JudgedFacts::of_declare(&declare, true)) {
                return Ok(());
            }
        }
        lent()
    }

    /// R121i-c — encode + dispatch a `Declare(UndeclKexpr)` on the
    /// outbound link, retracting a previously declared keyexpr
    /// mapping (id) on the peer. The peer's inbound dispatch
    /// (zenoh-pico's `_z_session_recv_declaration` ->
    /// `_z_unregister_resource`) removes the `(id -> keyexpr)` entry;
    /// any subsequent Push from this peer that aliases the retracted
    /// id will be rejected by the peer's resolver.
    ///
    /// Reliable channel — same SN-window ordering reason as the
    /// DECLARE path: the peer must observe the retraction before any
    /// later Push that still aliases the id, otherwise the peer would
    /// dispatch the Push to the now-stale keyexpr.
    ///
    /// R311p — signature-stability per `feedback_signature_stability`
    /// MEMORY anchor (same sweep as R311o send_undeclare_token). Body
    /// cfg-gated on `all(declare-keyexpr, declare-undeclare)`; `Ok` with
    /// nothing sent when either feature is off (the own-keyexpr table prune
    /// is also gated so a feature-off build never populated the table to
    /// begin with). Otherwise the link's refusal is answered,
    /// `SendWireError::NoRoom` for a link with no room for it now.
    pub fn send_undeclare_kexpr(
        &self,
        mapping_id: crate::wire_id::ExprId,
    ) -> Result<(), SendWireError> {
        #[cfg(all(feature = "declare-keyexpr", feature = "declare-undeclare"))]
        {
            // The id is an `ExprId`, as zenoh's `UndeclareKeyExpr { id }` and
            // pico's `uint16_t _id` are, so every id this takes fits the wire.
            // A link under `on-use` is sent the retraction only where it was sent the
            // declaration, which it then forgets.
            #[cfg(feature = "keyexpr-declare-on-use")]
            let told = self.with_facts(|facts| {
                let keys = &mut facts.link_keys;
                keys.retracts(mapping_id)
            });
            // A4 — drop the matching replay entry (pico `_z_prune_declaration` undeclare-filter
            // on `_id`) and send the retraction, as one step: a retraction of an entry a paced
            // replay has not reached sends nothing, the peer never having heard of it.
            // A lend-only session writes it from its parts. The id is the session's to forget
            // whatever the send came to: a retraction the link had no room for is owed and sent
            // by the session once the link has room (`Self::send_owed_retractions`).
            let sent = self
                .retract_keyexpr_recorded(mapping_id, || {
                    // A declaration the link was never sent is not retracted on it.
                    if self.withholds_retraction(mapping_id) {
                        return Ok(());
                    }
                    #[cfg(feature = "keyexpr-declare-on-use")]
                    if !told {
                        return Ok(());
                    }
                    #[cfg(feature = "tx-lend-only")]
                    {
                        self.dispatch_declare_lent(&LentDeclaration::UndeclareKeyexpr {
                            mapping_id,
                        })
                    }
                    #[cfg(not(feature = "tx-lend-only"))]
                    {
                        self.dispatch_declare(
                            build_undeclare_kexpr(self.declare_form(), mapping_id),
                            /*reliable=*/ true,
                        )
                    }
                })
                .unwrap_or(Ok(()));
            // A later resolution of this id answers `None`, so the caller knows the alias is
            // stale; forgetting an id not held changes nothing (zenoh-pico's
            // `_z_unregister_resource` on the undeclaration's emit path).
            self.with_facts(|facts| {
                let keys = &mut facts.own_keyexprs;
                keys.sent_retraction(mapping_id)
            });
            // Forgotten by the gate after the retraction is sent, as by the link: a message sent
            // before it was judged by the literal the id named.
            #[cfg(wz_egress_gate)]
            if self.judges_egress() {
                self.with_facts(|facts| {
                    let _ = facts.egress_keys.forget(mapping_id);
                });
            }
            sent
        }
        #[cfg(not(all(feature = "declare-keyexpr", feature = "declare-undeclare")))]
        {
            let _ = mapping_id;
            Ok(())
        }
    }

    /// R234 — look up the literal keyexpr a previously-emitted
    /// [`Self::send_declare_keyexpr`] registered for `mapping_id`.
    /// Returns `None` when no declaration was ever sent for that id
    /// OR when a subsequent [`Self::send_undeclare_kexpr`] retracted
    /// it. The owned `String` is cloned out of the table so the
    /// caller can release the table lock immediately and avoid
    /// holding the publish hot path under contention.
    ///
    /// zenoh-pico mirror: the read-side of
    /// `_z_session_t._local_resources`, queried via
    /// `_z_get_resource_by_id` on the publish path.
    #[cfg(feature = "alloc")]
    pub fn resolve_outbound_mapping(&self, mapping_id: crate::wire_id::ExprId) -> Option<String> {
        self.with_outbound_mapping(mapping_id, <str as alloc::string::ToString>::to_string)
    }

    /// `read` of the literal [`Self::resolve_outbound_mapping`] answers for `mapping_id`, read
    /// where it lies under the link's lock: the session's own declaration, else the key the
    /// installed dictionary of shared key ids names (`shared-key-ids`). `None`, `read` not run,
    /// for an id neither holds. For a reader that needs a fact of the literal and not a copy of it.
    #[cfg(feature = "alloc")]
    fn with_outbound_mapping<X>(
        &self,
        mapping_id: crate::wire_id::ExprId,
        read: impl FnOnce(&str) -> X,
    ) -> Option<X> {
        self.with_facts(|facts| {
            let literal = facts
                .own_keyexprs
                .held()
                .and_then(|keys| keys.literal(mapping_id));
            #[cfg(feature = "shared-key-ids")]
            let literal =
                literal.or_else(|| facts.link_keys.ids().and_then(|ids| ids.key_of(mapping_id)));
            literal.map(read)
        })
    }

    /// `key`, which the caller names by the declaration this link's session calls `mapping_id`
    /// (`0` for none), as this link sends it: named by that declaration while the link knows it
    /// (its own record of the session's declarations, or the dictionary of shared key ids) and
    /// it begins the key, and whole otherwise. The declaration's literal is read under the
    /// link's lock into a buffer on the stack, so naming a key makes no string. `None` for an
    /// empty key.
    #[cfg(feature = "alloc")]
    pub fn named_by<'k>(
        &self,
        key: &'k str,
        mapping_id: crate::wire_id::ExprId,
    ) -> Option<crate::named_key::NamedKey<'k>> {
        let declared = crate::wire_key::MappedId::new(mapping_id).and_then(|id| {
            let mut literal = crate::wireexpr_resolve::KeyexprBuf::new();
            match self.append_own_mapping(mapping_id, &mut literal) {
                Some(Ok(())) => crate::named_key::NamedKey::under(
                    key,
                    crate::named_key::Prefix::of(id, literal.as_str()),
                ),
                _ => self.named_by_shared_key(key, id),
            }
        });
        declared.or_else(|| crate::named_key::NamedKey::literal(key))
    }

    /// `key` named by the shared key id `id` while the dictionary holds it and its entry begins
    /// the key (`shared-key-ids`).
    #[cfg(all(feature = "alloc", feature = "shared-key-ids"))]
    fn named_by_shared_key<'k>(
        &self,
        key: &'k str,
        id: crate::wire_key::MappedId,
    ) -> Option<crate::named_key::NamedKey<'k>> {
        self.with_facts(|facts| {
            let keys = &mut facts.link_keys;
            let entry = keys.ids()?.key_of(id.get())?;
            crate::named_key::NamedKey::under(key, crate::named_key::Prefix::of(id, entry))
        })
    }

    /// A build without the shared key ids has no dictionary to name a key by.
    #[cfg(all(feature = "alloc", not(feature = "shared-key-ids")))]
    #[inline(always)]
    fn named_by_shared_key<'k>(
        &self,
        _key: &'k str,
        _id: crate::wire_key::MappedId,
    ) -> Option<crate::named_key::NamedKey<'k>> {
        None
    }

    /// Run `f` on the key `(mapping_id, suffix)` names as this link resolves it: its whole text,
    /// read from the declarations the link knows (its own record of them, or the dictionary of
    /// shared key ids) and the rest after them, named on the wire by that declaration. For a caller
    /// that holds a key as the wire names it and not its text: a session that keeps its
    /// declarations names its keys from its own table. Refused, `f` not run, as
    /// [`Self::reconstruct_outbound_keyexpr`] refuses: the id `0` with no text, or an id the link
    /// does not know.
    #[cfg(feature = "alloc")]
    pub fn with_outbound_key<X>(
        &self,
        mapping_id: crate::wire_id::ExprId,
        suffix: Option<&str>,
        f: impl FnOnce(crate::named_key::NamedKey<'_>) -> Result<X, SendDeclareError>,
    ) -> Result<X, SendDeclareError> {
        let text = self.reconstruct_outbound_keyexpr(mapping_id, suffix)?;
        let key = match crate::wire_key::MappedId::new(mapping_id) {
            None => crate::named_key::NamedKey::literal(&text),
            Some(id) => {
                // The declaration's literal is the text before the suffix the caller named.
                let declared = text
                    .get(..text.len().saturating_sub(suffix.map_or(0, str::len)))
                    .unwrap_or_default();
                crate::named_key::NamedKey::under(&text, crate::named_key::Prefix::of(id, declared))
            }
        };
        f(key.ok_or(SendDeclareError::MissingKeyexpr)?)
    }

    /// `key` as this link names it, by the link's key-wire form (`key-wire-forms`): the declared
    /// form keeps it as the session names it, the literal form names it whole, the shared form
    /// by the dictionary's id whose entry begins it and the rest after the entry, and `on-use` as
    /// the session names it once the link was told the declaration (`Self::named_on_use`).
    #[cfg(feature = "key-wire-forms")]
    pub fn named_on_link<'k>(
        &self,
        key: crate::named_key::NamedKey<'k>,
    ) -> crate::named_key::NamedKey<'k> {
        #[cfg(feature = "keyexpr-declare-on-use")]
        if let Some(named) = self.named_on_use(key) {
            return named;
        }
        let text = key.text();
        match self.key_wire_on_link(text) {
            crate::shared_key_ids::KeyWire::Declared => key,
            crate::shared_key_ids::KeyWire::Literal => {
                crate::named_key::NamedKey::literal(text).unwrap_or(key)
            }
            crate::shared_key_ids::KeyWire::Shared { id, suffix } => {
                let entry = text
                    .get(..text.len().saturating_sub(suffix.map_or(0, str::len)))
                    .unwrap_or_default();
                crate::wire_key::MappedId::new(id)
                    .and_then(|id| {
                        crate::named_key::NamedKey::under(
                            text,
                            crate::named_key::Prefix::of(id, entry),
                        )
                    })
                    .unwrap_or(key)
            }
        }
    }

    /// What an entity's retraction names on this link, `names` being what it names as the session
    /// names its key and `whole` the key whole: named by the link's key-wire form as
    /// [`Self::named_on_link`] named its declaration, so the peer reads it by what it was told.
    /// The declared form keeps `names`, the literal form names the key whole, and the shared form
    /// by the dictionary's id and the rest after its entry. Under `on-use` `names` is kept: a
    /// retraction declares nothing, and one whose declaration the link was not told is named
    /// whole where it is sent (`Self::retraction_key`).
    #[cfg(feature = "key-wire-forms")]
    pub fn retraction_on_link<'k>(
        &self,
        names: (crate::wire_id::ExprId, &'k str),
        whole: &'k str,
    ) -> (crate::wire_id::ExprId, &'k str) {
        #[cfg(feature = "keyexpr-declare-on-use")]
        if self.declares_on_use() {
            return names;
        }
        match self.key_wire_on_link(whole) {
            crate::shared_key_ids::KeyWire::Declared => names,
            crate::shared_key_ids::KeyWire::Literal => (0, whole),
            crate::shared_key_ids::KeyWire::Shared { id, suffix } => (id, suffix.unwrap_or("")),
        }
    }

    /// `key` as a link under `on-use` names it, `None` on a link of another form: as the session
    /// names it, the declaration it is named by sent first where the link was not told it yet,
    /// so the peer holds the declaration before the message that names it; whole where that
    /// declaration cannot be sent. Called only by a send that names the key next.
    #[cfg(feature = "keyexpr-declare-on-use")]
    fn named_on_use<'k>(
        &self,
        key: crate::named_key::NamedKey<'k>,
    ) -> Option<crate::named_key::NamedKey<'k>> {
        let id = key.wire().id();
        let (on_use, told) = self.with_facts(|facts| {
            let keys = &facts.link_keys;
            (keys.declares_on_use(), keys.was_told(id))
        });
        if !on_use {
            return None;
        }
        if id == 0 || told {
            return Some(key);
        }
        let text = key.text();
        let rest = key.wire().suffix().map_or(0, str::len);
        let declared = text
            .get(..text.len().saturating_sub(rest))
            .unwrap_or_default();
        if self.send_declare_keyexpr(id, declared).is_ok() {
            self.with_facts(|facts| {
                let keys = &mut facts.link_keys;
                keys.note_told(id)
            });
            return Some(key);
        }
        Some(crate::named_key::NamedKey::literal(text).unwrap_or(key))
    }

    /// Whether this link declares a key expression of the session only before the first message
    /// that names a key by it (`on-use`), so it is not told a declaration when the session makes
    /// it.
    #[cfg(feature = "keyexpr-declare-on-use")]
    pub fn declares_on_use(&self) -> bool {
        self.with_facts(|facts| {
            let keys = &facts.link_keys;
            keys.declares_on_use()
        })
    }

    /// Keep none of the key expressions this link's session declared, and read none: the
    /// session records them, tells every link it has the same declarations under the same ids,
    /// names each key it sends ([`crate::named_key::NamedKey`]) and reads a peer's `M=0` key
    /// from its own tables. A session of several links does this before the link carries
    /// anything; what the link had kept until then is let go of.
    #[cfg(feature = "alloc")]
    pub fn keep_no_keyexprs(&self) {
        self.with_facts(|facts| {
            let keys = &mut facts.own_keyexprs;
            *keys = crate::declared_keyexprs::LinkKeyexprs::Session
        });
    }

    /// `f` over the table of this node's declarations the link keeps, for a reader that names
    /// it as the sender's half of a message this node sends
    /// ([`MappingSpaces::as_sent`](crate::wireexpr_resolve::MappingSpaces::as_sent)); `None`,
    /// with `f` not run, when the session keeps the table and the link holds none to lend.
    #[cfg(feature = "alloc")]
    pub fn with_held_keyexprs<X>(
        &self,
        f: impl FnOnce(&crate::declared_keyexprs::DeclaredKeyexprs<crate::bounded::Heap>) -> X,
    ) -> Option<X> {
        self.with_facts(|facts| {
            let keys = &mut facts.own_keyexprs;
            keys.held().map(f)
        })
    }

    /// Hand this link what it knows of the key ids every node of the deployment shares: the
    /// dictionary, when there is one, and the link's key-wire form. An id the dictionary holds is
    /// then one this node may name a key by with no declaration of its own, and the node
    /// declares no key expression under it (the engine allocates its ids past the dictionary's).
    /// Installed before the link carries anything; a second install replaces the first and
    /// forgets the queries the first kept.
    #[cfg(feature = "key-wire-forms")]
    pub fn install_link_keys(&self, keys: crate::shared_key_ids::LinkKeys) {
        self.with_facts(|facts| {
            let held = &mut facts.link_keys;
            *held = keys
        });
    }

    /// What this link knows of the key ids every node shares, as it was last installed
    /// ([`Self::install_link_keys`]): what a router that holds the link as a face reads the
    /// peer's ids by, since the router resolves what the peer sends itself.
    #[cfg(feature = "shared-key-ids")]
    pub fn link_keys(&self) -> crate::shared_key_ids::LinkKeys {
        self.with_facts(|facts| facts.link_keys.clone())
    }

    /// How this link names `keyexpr` to its peer, by its key-wire form: as the caller would
    /// without the key ids ([`KeyWire::Declared`](crate::shared_key_ids::KeyWire::Declared)), as
    /// the literal, or by an id of the dictionary. A peer that announced itself a router is told
    /// the declared form under `shared`.
    ///
    /// Out of line: every send that names a key on a link asks it, so a build with the key ids
    /// holds the choice once rather than at each send path.
    ///
    /// The peer's role is read in the hold that reads the link's keys, as one fact of the row
    /// among the others: it is written once, by the admission of the Init that names it, before
    /// any send names a key on the link, so reading it apart, in a hold of its own just before,
    /// read the same value at the cost of one more hold for every send.
    #[cfg(feature = "key-wire-forms")]
    #[inline(never)]
    pub fn key_wire_on_link<'k>(&self, keyexpr: &'k str) -> crate::shared_key_ids::KeyWire<'k> {
        self.with_facts(|facts| {
            let to_router = facts.handshake.peer_whatami == Some(0);
            facts.link_keys.key_wire(keyexpr, to_router)
        })
    }

    /// Keep the key form of each query of `event` that arrived by an id of the dictionary, so a
    /// reply on its key mirrors it (`try_send_response`): a Request the receive lends
    /// (`IterationEvent::InPlace`), read where its frame lies.
    ///
    /// Out of line, as `mirror_reply_key` is: each read that hands a Request on calls it. The
    /// peer's role is read in the hold that keeps the query, as `Self::key_wire_on_link` reads
    /// it, and an event that lends no Request takes no hold.
    #[cfg(all(feature = "shared-key-ids", feature = "codec-request"))]
    #[inline(never)]
    pub fn note_requests(&self, event: &crate::driver_loop::IterationEvent<'_, '_>) {
        if let crate::driver_loop::IterationEvent::InPlace(record) = event {
            if let Some(request) = record.request() {
                let (id, suffix, sender_mapping) =
                    crate::wireexpr_resolve::id_suffix_and_space_viewed(&request.keyexpr.body);
                self.with_facts(|facts| {
                    let from_router = facts.handshake.peer_whatami == Some(0);
                    facts.link_keys.note_request(
                        request.rid,
                        id,
                        suffix,
                        sender_mapping,
                        from_router,
                    )
                });
            }
        }
    }

    /// `response` with its key as the link's key ids say a reply names it: the request's id and
    /// rest with the mapping bit turned, when it answers a query kept by `note_requests`
    /// on the key that query named; unchanged otherwise.
    ///
    /// Out of line: each reply's send path calls it, so the mirror is held once.
    #[cfg(all(feature = "shared-key-ids", feature = "codec-response"))]
    #[inline(never)]
    fn mirror_reply_key(&self, mut response: ResponseOwned) -> ResponseOwned {
        let (id, suffix) = crate::wireexpr_resolve::id_and_suffix(&response.keyexpr.body);
        let (0, Some(reply)) = (id, suffix) else {
            return response;
        };
        let mirrored = self.with_facts(|facts| {
            let keys = &mut facts.link_keys;
            match keys.reply_key(response.request_id, reply) {
                crate::shared_key_ids::ReplyKey::Mirrored {
                    id,
                    suffix,
                    sender_mapping,
                } => Some((id, suffix.map(String::from), sender_mapping)),
                crate::shared_key_ids::ReplyKey::Literal => None,
            }
        });
        if let Some((id, suffix, sender_mapping)) = mirrored {
            // A key the codec cannot hold as an id and a rest still goes as the literal it is.
            let _ = crate::response_build::set_response_keyexpr_aliased(
                &mut response,
                id,
                suffix.as_deref(),
                sender_mapping,
            );
        }
        response
    }

    /// R283 — `true` while the session machine is in `Established`: from its entry
    /// (`record_established_at`) to its exit (`stop_lease_monitor`), read off the link's
    /// [`EstablishPhase`]. The time the session was established at (`established_at`) stays
    /// recorded after the exit and is not this answer: a session the machine is closing is not
    /// established.
    ///
    /// Surfaces the session-fsm §2.5 Established invariant to the
    /// declare-side primitives so they can refuse an outbound wire
    /// emit before the handshake completes. zenoh-pico's
    /// `z_liveliness_declare_subscriber` enforces the same invariant
    /// implicitly: the application sequences declares AFTER `z_open`
    /// returns Z_OK (`vendor/zenoh-pico/include/zenoh-pico/api/primitives.h`
    /// API contract), so a peer that emits an Interest pre-Established
    /// is a protocol bug, not a runtime condition the peer can
    /// recover from.
    pub fn is_established(&self) -> bool {
        self.link.in_established()
    }

    /// Whether a data send on this session's link goes out now: its send gate is open (the
    /// session is established and no write found the link's writer gone) and no close for
    /// congestion was ordered. A send made while it is not is refused with
    /// [`SendWireError::TransportUnavailable`] before anything is written, so an owner that keeps
    /// what it sends for the link's next session reads it to tell a link that ended under it from
    /// one that refused the send.
    #[cfg(wz_data_send)]
    pub fn sends_open(&self) -> bool {
        !self.congestion_close_ordered() && self.session_send_available()
    }

    /// Whether this transport's handshake completed: from the machine's `Established` entry until
    /// a reopen starts the transport over, the session's closing included, read off the link's
    /// [`EstablishPhase`]. The question of an owner that brings a link up once its handshake is
    /// done, which reads a session that completed and ended before it looked as one that
    /// completed, not as a handshake that failed. Whether the session is established now is
    /// [`Self::is_established`].
    pub fn handshake_completed(&self) -> bool {
        self.link.reached_session()
    }

    /// R311kx — the governing lease window in milliseconds:
    /// `min(params.lease_ms, peer OPEN-advertised)`, falling back to the
    /// local window pre-OPEN (`peer_open_lease_ms` empty). The R311kv
    /// comparator's min hoisted to an accessor so the lease-expiry check
    /// ([`crate::drive::check_lease_deadline`]), the loop wake-deadline
    /// computation ([`crate::drive::lease_wake_deadline`]), and the
    /// keepalive TX cadence ([`crate::drive::keepalive_wake_deadline`])
    /// share one definition — zenoh-pico adopts the min once at OPEN
    /// arrival (unicast/transport.c:193/269) and every task reads the
    /// same `_common._lease`.
    pub fn adopted_lease_ms(&self) -> u64 {
        let peer = self.fact_peer_open_lease_ms(|ms| *ms);
        let own = self.own_lease_ms();
        match peer {
            Some(advertised) => advertised.min(own),
            None => own,
        }
    }

    /// The lease this link announces in its Open and adopts at most: the session's, or the one
    /// the statement of the node it answers states (`link-settings`).
    fn own_lease_ms(&self) -> u64 {
        #[cfg(all(feature = "link-settings", feature = "session-unicast-accept"))]
        if let Some(lease) = self.with_facts(|f| f.handshake.answered_node?.lease_ms) {
            return lease;
        }
        self.params.lease_ms
    }

    /// The keepalive interval in milliseconds: the session's
    /// [`KeepAliveConf`](crate::session_init_params::KeepAliveConf) applied to
    /// its own lease or to [`Self::adopted_lease_ms`], as the interface it
    /// stands for divides one or the other. The one definition the keepalive
    /// wake (`drive::keepalive_wake_deadline`, a build with
    /// `transport-keepalive`) and every pacer read.
    pub fn keepalive_interval_ms(&self) -> u64 {
        // The keep-alives and the lease of the node this link answers, where its statement states
        // them, divide as the session's do.
        #[cfg(all(feature = "link-settings", feature = "session-unicast-accept"))]
        if let Some(node) = self.with_facts(|f| f.handshake.answered_node) {
            let keep_alive = crate::session_init_params::KeepAliveConf {
                per_lease: node.keep_alive.unwrap_or(self.params.keep_alive.per_lease),
                ..self.params.keep_alive
            };
            return keep_alive
                .interval_ms(node.lease(self.params.lease_ms), self.adopted_lease_ms());
        }
        self.params
            .keep_alive
            .interval_ms(self.params.lease_ms, self.adopted_lease_ms())
    }

    /// R300 — reconstruct the full literal keyexpr that the peer
    /// will canonize on the receive side from the wire's
    /// `(mapping_id, suffix)` carrier shape. The reconstruction
    /// feeds [`crate::keyexpr_canon::check_outbound_keyexpr_pico_safe`]: the SIGABRT-
    /// prone shape (`**` + literal + `*`-shape) can straddle the
    /// prefix / suffix boundary (e.g. prefix=`"**"` registered via
    /// an earlier [`Self::send_declare_keyexpr`], suffix=`"/c/*"`
    /// passed to [`Self::send_declare_subscriber`]), so a suffix-
    /// only check would miss it.
    ///
    /// Shape map (mirrors the four wire forms enumerated in
    /// `send_declare_subscriber` doc):
    ///
    /// | `mapping_id` | `suffix`         | Reconstructed             |
    /// |--------------|------------------|---------------------------|
    /// | `0`          | `None`           | `Err(MissingKeyexpr)`     |
    /// | `0`          | `Some(s)`        | `Ok(s.to_string())`       |
    /// | `id != 0`    | `None`           | `Ok(prefix.clone())` or `Err(UnknownMappingId(id))` |
    /// | `id != 0`    | `Some(tail)`     | `Ok(prefix \|\| tail)` or `Err(UnknownMappingId(id))` |
    ///
    /// The composite-mode concatenation is a plain `String::push_str`
    /// (no `/` separator inserted) because the wire spec embeds the
    /// `/` in either prefix-trailing or suffix-leading position per
    /// the caller's intent — wz mirrors zenoh-pico's
    /// `_z_keyexpr_to_string` which never injects its own separator.
    // R309 — only `send_declare_subscriber` / `send_declare_queryable`
    // R310.5a — always compiled regardless of declare-* feature
    // subset to keep prod and test surfaces identical. The prior
    // `cfg(any(..., test))` shape silently diverged between `cargo
    // build --no-default-features` (helper elided) and `cargo test
    // --no-default-features` (helper visible), which is a refactor
    // hazard. `#[allow(dead_code)]` suppresses the unused-method
    // warning when every caller (`send_declare_subscriber` /
    // `_queryable` / `_token`) is feature-gated off; release-mode
    // dead-code elimination strips the symbol.
    //
    // chunk-5 — promoted to `pub` by the wz-session-core extraction: this
    // is a keyexpr-reconstruction query accessor, the direct sibling of the
    // already-`pub` [`Self::resolve_outbound_mapping`]. When the actions
    // type became the shared session-core SSOT its (id, suffix) -> keyexpr
    // resolution joined the public surface the cross-crate AP tests (the
    // `reconstruct_outbound_keyexpr_shape_table` fine-grained unit test,
    // kept tokio-side per the test_fixtures dev-dep-cycle rationale) and a
    // future MCU resolver reach through the re-exported type.
    #[cfg(feature = "alloc")]
    pub fn reconstruct_outbound_keyexpr(
        &self,
        mapping_id: crate::wire_id::ExprId,
        suffix: Option<&str>,
    ) -> Result<String, SendDeclareError> {
        match (mapping_id, suffix) {
            (0, None) => Err(SendDeclareError::MissingKeyexpr),
            (0, Some(s)) => Ok(s.to_string()),
            (id, None) => self
                .resolve_outbound_mapping(id)
                .ok_or(SendDeclareError::UnknownMappingId(id)),
            (id, Some(tail)) => self
                .resolve_outbound_mapping(id)
                .map(|mut prefix| {
                    prefix.push_str(tail);
                    prefix
                })
                .ok_or(SendDeclareError::UnknownMappingId(id)),
        }
    }

    /// R121i-c — encode + dispatch a `Declare(UndeclSubscriber)` on
    /// the outbound link, retracting a previously declared
    /// subscription (id) on the peer. The peer drops the
    /// `subscriber_id -> keyexpr` entry from its subscriber table;
    /// subsequent matching Pushes will no longer route to this
    /// subscriber (the peer's other subscribers on the same keyexpr
    /// continue to receive).
    ///
    /// R311p — signature-stability per `feedback_signature_stability`
    /// MEMORY anchor. Body cfg-gated on
    /// `all(declare-subscriber, declare-undeclare)`; silent no-op when
    /// either feature is off. Couples with a future-round Subscriber
    /// Drop type-ungating that calls this unconditionally.
    pub fn send_undeclare_subscriber(&self, subscriber_id: u64) -> Result<(), SendWireError> {
        #[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
        {
            self.retract_subscriber(subscriber_id, None)
        }
        #[cfg(not(all(feature = "declare-subscriber", feature = "declare-undeclare")))]
        {
            let _ = subscriber_id;
            Ok(())
        }
    }

    /// [`Self::send_undeclare_subscriber`], with the retraction naming the key
    /// the subscription is held on (`mapping_id` + `suffix`, the wire form) as
    /// well as its id. See `build_undeclare_subscriber_on_wire` for who sends
    /// which.
    pub fn send_undeclare_subscriber_naming(
        &self,
        subscriber_id: u64,
        mapping_id: crate::wire_id::ExprId,
        suffix: &str,
    ) -> Result<(), SendWireError> {
        #[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
        {
            self.retract_subscriber(subscriber_id, Some((mapping_id, suffix)))
        }
        #[cfg(not(all(feature = "declare-subscriber", feature = "declare-undeclare")))]
        {
            let _ = (subscriber_id, mapping_id, suffix);
            Ok(())
        }
    }

    /// The emit and the replay-cache prune every subscriber retraction shape
    /// shares, so the shapes differ in the frame and in nothing else: by the id alone, or
    /// naming `key` (`mapping_id` + `suffix`, the wire form) as well. A key past the
    /// protocol's bound cannot be named, so its retraction carries the id alone, which the
    /// peer retracts by as well; the replay cache is pruned either way.
    #[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
    fn retract_subscriber(
        &self,
        subscriber_id: u64,
        key: Option<(crate::wire_id::ExprId, &str)>,
    ) -> Result<(), SendWireError> {
        // A lend-only session retracts every entity in one body.
        #[cfg(feature = "tx-lend-only")]
        {
            self.send_undeclare_entity(DeclaredKind::Subscriber, subscriber_id, key)
        }
        // A4 — drop the matching replay entry (pico `_z_prune_declaration` undeclare-filter on
        // `_id`) and send the retraction, as one step: one for an entry a paced replay had not
        // reached is not sent, the peer never having heard of it.
        #[cfg(not(feature = "tx-lend-only"))]
        {
            #[cfg(feature = "keyexpr-declare-on-use")]
            let mut whole = crate::wireexpr_resolve::KeyexprBuf::new();
            #[cfg(feature = "keyexpr-declare-on-use")]
            let key = self.retraction_key(key, &mut whole);
            self.retract_subscriber_recorded(subscriber_id, key.is_some(), || {
                let declare = match key {
                    Some((mapping_id, suffix)) => build_undeclare_subscriber_on_wire(
                        self.declare_form(),
                        subscriber_id,
                        mapping_id,
                        suffix,
                    )
                    .unwrap_or_else(|_| {
                        build_undeclare_subscriber(self.declare_form(), subscriber_id)
                    }),
                    None => build_undeclare_subscriber(self.declare_form(), subscriber_id),
                };
                self.dispatch_declare(declare, /*reliable=*/ true)
            })
            // A retraction a paced replay never told the declaration of is not sent.
            .unwrap_or(Ok(()))
        }
    }

    /// The `ext_keyexpr` body a retraction written from its parts names `key` by, named in
    /// `body`, where the caller keeps it: the bytes of the owned retraction's extension
    /// (`declare_ext_keyexpr::build_ext_wireexpr`). A suffix past the session's
    /// `MAX_KEYEXPR_BYTES`, a key the session holds no text for, is not named, and the retraction
    /// goes by the id alone, which the peer retracts by as well.
    #[cfg(all(
        feature = "tx-lend-only",
        feature = "declare-undeclare",
        any(
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token"
        )
    ))]
    fn named_key_body<'b>(
        &self,
        body: &'b mut crate::lent_control::NamedKeyexpr,
        key: Option<(crate::wire_id::ExprId, &str)>,
    ) -> Option<&'b crate::lent_control::NamedKeyexpr> {
        let (mapping_id, suffix) = key?;
        body.name(
            mapping_id,
            suffix,
            self.params.limits.max_keyexpr_bytes_held(),
        )
        .ok()?;
        Some(body)
    }

    /// The key an entity's retraction names on this link, `key` (the declaration its key was
    /// declared on and the rest of it) unless the link, under `on-use`, was never told that
    /// declaration or is told it no more: then the whole key, composed in `whole`. One the link
    /// was not told and whose text the session no longer holds, or past `whole`'s bound, is not
    /// named: the retraction goes by the entity's id alone, which the peer retracts by as well.
    #[cfg(all(
        feature = "keyexpr-declare-on-use",
        feature = "declare-undeclare",
        any(
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token"
        )
    ))]
    fn retraction_key<'k>(
        &self,
        key: Option<(crate::wire_id::ExprId, &'k str)>,
        whole: &'k mut crate::wireexpr_resolve::KeyexprBuf,
    ) -> Option<(crate::wire_id::ExprId, &'k str)> {
        let (mapping_id, suffix) = key?;
        if mapping_id == 0
            || self.with_facts(|facts| {
                let keys = &facts.link_keys;
                keys.was_told(mapping_id)
            })
        {
            return key;
        }
        let declared = self.append_own_mapping(mapping_id, &mut *whole);
        if !matches!(declared, Some(Ok(()))) || whole.push_str(suffix).is_err() {
            return None;
        }
        Some((0, whole.as_str()))
    }

    /// R121i-c — encode + dispatch a `Declare(UndeclQueryable)` on
    /// the outbound link, retracting a previously declared queryable
    /// (id) on the peer.
    ///
    /// R311p — signature-stability per `feedback_signature_stability`
    /// MEMORY anchor. Body cfg-gated on
    /// `all(declare-queryable, declare-undeclare)`; silent no-op when
    /// either feature is off. Couples with a future-round Queryable
    /// Drop type-ungating that calls this unconditionally.
    pub fn send_undeclare_queryable(&self, queryable_id: u64) -> Result<(), SendWireError> {
        #[cfg(all(feature = "declare-queryable", feature = "declare-undeclare"))]
        {
            self.retract_queryable(queryable_id, None)
        }
        #[cfg(not(all(feature = "declare-queryable", feature = "declare-undeclare")))]
        {
            let _ = queryable_id;
            Ok(())
        }
    }

    /// [`Self::send_undeclare_queryable`], with the retraction naming the key
    /// the queryable is held on as well as its id — the query-plane twin of
    /// [`Self::send_undeclare_subscriber_naming`].
    pub fn send_undeclare_queryable_naming(
        &self,
        queryable_id: u64,
        mapping_id: crate::wire_id::ExprId,
        suffix: &str,
    ) -> Result<(), SendWireError> {
        #[cfg(all(feature = "declare-queryable", feature = "declare-undeclare"))]
        {
            self.retract_queryable(queryable_id, Some((mapping_id, suffix)))
        }
        #[cfg(not(all(feature = "declare-queryable", feature = "declare-undeclare")))]
        {
            let _ = (queryable_id, mapping_id, suffix);
            Ok(())
        }
    }

    /// The emit and the replay-cache prune every queryable retraction shape
    /// shares — see [`Self::retract_subscriber`].
    #[cfg(all(feature = "declare-queryable", feature = "declare-undeclare"))]
    fn retract_queryable(
        &self,
        queryable_id: u64,
        key: Option<(crate::wire_id::ExprId, &str)>,
    ) -> Result<(), SendWireError> {
        // A lend-only session retracts every entity in one body.
        #[cfg(feature = "tx-lend-only")]
        {
            self.send_undeclare_entity(DeclaredKind::Queryable, queryable_id, key)
        }
        // A4 — drop the matching replay entry and send the retraction, as one step: see
        // [`Self::retract_subscriber`], whose key rule this follows.
        #[cfg(not(feature = "tx-lend-only"))]
        {
            #[cfg(feature = "keyexpr-declare-on-use")]
            let mut whole = crate::wireexpr_resolve::KeyexprBuf::new();
            #[cfg(feature = "keyexpr-declare-on-use")]
            let key = self.retraction_key(key, &mut whole);
            self.retract_queryable_recorded(queryable_id, key.is_some(), || {
                let declare = match key {
                    Some((mapping_id, suffix)) => build_undeclare_queryable_on_wire(
                        self.declare_form(),
                        queryable_id,
                        mapping_id,
                        suffix,
                    )
                    .unwrap_or_else(|_| {
                        build_undeclare_queryable(self.declare_form(), queryable_id)
                    }),
                    None => build_undeclare_queryable(self.declare_form(), queryable_id),
                };
                // The key a queryable's retraction names is decorated, as upstream's
                // `Namespace` decorates it (`namespace::apply_egress_declare`).
                #[cfg(feature = "routing-namespace")]
                let Ok(declare) = self.namespace_egress_declare(declare) else {
                    return Ok(());
                };
                self.dispatch_declare(declare, /*reliable=*/ true)
            })
            // A retraction a paced replay never told the declaration of is not sent.
            .unwrap_or(Ok(()))
        }
    }

    /// R121i-c — encode + dispatch a `Declare(UndeclToken)` on the
    /// outbound link, retracting a previously declared liveliness
    /// token (id) on the peer.
    ///
    /// R311o — signature-stability per `feedback_signature_stability`
    /// MEMORY anchor. Body cfg-gated on
    /// `all(declare-token, declare-undeclare)`; silent no-op when
    /// either feature is off. Enables `crate::session::LivelinessToken`
    /// `Drop` to call this unconditionally without a matching cfg-gate
    /// at the call site (R311o type-ungating cascade prerequisite).
    pub fn send_undeclare_token(&self, token_id: u64) -> Result<(), SendWireError> {
        #[cfg(all(feature = "declare-token", feature = "declare-undeclare"))]
        {
            self.retract_token(token_id, None)
        }
        #[cfg(not(all(feature = "declare-token", feature = "declare-undeclare")))]
        {
            let _ = token_id;
            Ok(())
        }
    }

    /// [`Self::send_undeclare_token`], with the retraction naming the key the
    /// token is held on as well as its id — the liveliness twin of
    /// [`Self::send_undeclare_subscriber_naming`]. zenoh-pico's token
    /// retraction always names it (`vendor/zenoh-pico/src/net/liveliness.c` @
    /// `_z_declaration_t declaration = _z_make_undecl_token(id, &wireexpr);`).
    pub fn send_undeclare_token_naming(
        &self,
        token_id: u64,
        mapping_id: crate::wire_id::ExprId,
        suffix: &str,
    ) -> Result<(), SendWireError> {
        #[cfg(all(feature = "declare-token", feature = "declare-undeclare"))]
        {
            self.retract_token(token_id, Some((mapping_id, suffix)))
        }
        #[cfg(not(all(feature = "declare-token", feature = "declare-undeclare")))]
        {
            let _ = (token_id, mapping_id, suffix);
            Ok(())
        }
    }

    /// The emit and the replay-cache prune every token retraction shape shares
    /// — see [`Self::retract_subscriber`].
    #[cfg(all(feature = "declare-token", feature = "declare-undeclare"))]
    fn retract_token(
        &self,
        token_id: u64,
        key: Option<(crate::wire_id::ExprId, &str)>,
    ) -> Result<(), SendWireError> {
        // A lend-only session retracts every entity in one body.
        #[cfg(feature = "tx-lend-only")]
        {
            self.send_undeclare_entity(DeclaredKind::Token, token_id, key)
        }
        // A4 — drop the matching replay entry (first-match, pico `_z_prune_declaration` filter
        // semantics) and send the retraction, as one step: see [`Self::retract_subscriber`]. The
        // seam-routed teardown of a `LivelinessToken` goes through
        // [`Self::retract_token_recorded`] too, so the rule is authored once.
        #[cfg(not(feature = "tx-lend-only"))]
        {
            #[cfg(feature = "keyexpr-declare-on-use")]
            let mut whole = crate::wireexpr_resolve::KeyexprBuf::new();
            #[cfg(feature = "keyexpr-declare-on-use")]
            let key = self.retraction_key(key, &mut whole);
            self.retract_token_recorded(token_id, key.is_some(), || {
                let declare = match key {
                    Some((mapping_id, suffix)) => build_undeclare_token_on_wire(
                        self.declare_form(),
                        token_id,
                        mapping_id,
                        suffix,
                    )
                    .unwrap_or_else(|_| build_undeclare_token(self.declare_form(), token_id)),
                    None => build_undeclare_token(self.declare_form(), token_id),
                };
                self.dispatch_declare(declare, /*reliable=*/ true)
            })
            // A retraction a paced replay never told the declaration of is not sent.
            .unwrap_or(Ok(()))
        }
    }

    // R121i-c added `send_declare_final` here: encode + dispatch a bare
    // `Declare(DeclFinal)`, "reserved for the future Interest/Reply path
    // (R121j+) ... so the state machine has the dispatch shape ready when
    // Interest replies need to close a multi-DECLARE reply batch".
    //
    // R311y346 DELETES it. That future arrived and took the other road:
    // `build_declare_final_reply` (declare_build.rs) is the interest-response
    // terminator, live in the router (router_forward.rs),
    // and it stamps the id the wire requires. The stub had ZERO callers and
    // could not have acquired a correct one -- it dispatched `build_declare_final`
    // NEAT, i.e. `interest_id: None`, and pico HARD-ERRORS on a DeclFinal with no
    // interest_id (`_Z_ERR_MESSAGE_ZENOH_DECLARATION_UNKNOWN`, declare_build.rs's
    // own :944-951 note). pico never emits that shape either: every emit runs
    // through `_z_optional_id_make_some(interest_id)`
    // (vendor/zenoh-pico/src/session/interest.c:185), so even the UNSOLICITED
    // peer-push sends `Some(0)`, not None. So this was not dead code awaiting a
    // caller; it was unreachable code that was wrong by construction.
    //
    // `build_declare_final` does NOT orphan on this deletion --
    // `build_declare_final_reply` reuses it and the codec tests name it.
    //
    // What the stub GESTURED at is real and wz does not have it: pico pushes its
    // whole declaration set to a freshly accepted peer and closes it with
    // DeclFinal(Some(0)) (interest.c:194-201, driven from
    // transport/unicast/accept.c:149). That is now declare-final's NAMED RESIDUAL
    // in the inventory rather than a stub standing in for it.

    /// R279 — encode + dispatch an `Interest` network-message
    /// requesting future + (optionally) current `DeclToken` records
    /// from the peer, restricted to a specific keyexpr. Mirror of
    /// zenoh-pico's `_z_register_liveliness_subscriber`
    /// (`vendor/zenoh-pico/src/net/liveliness.c:169-198`) emit path,
    /// which calls `_z_n_interest_encode` with `flags = KEYEXPRS |
    /// TOKENS | RESTRICTED | FUTURE [| CURRENT]` (interest.c:204-209).
    ///
    /// Wire shape after the `N_MID_INTEREST` envelope (composes the
    /// outer header + interest_id with the inner `InterestBody`
    /// body_flags byte + R-gated wireexpr):
    ///
    /// ```text
    ///   [Interest.header = N_MID_INTEREST (0x19)
    ///                       | (history ? 0x20 : 0)  // C = CURRENT
    ///                       | 0x40                  // F = FUTURE (always)
    ///                       | (Z extensions = 0 here)]
    ///   VLE(interest_id)
    ///   [InterestBody.header = 0x01 (KE) | 0x08 (TO) | 0x10 (R)
    ///                          | (suffix.is_some() ? 0x20 : 0)  // N
    ///                          | 0x40                            // M (Local)
    ///                          ]
    ///   wireexpr.encode  (id VLE + optional suffix_len VLE + suffix bytes)
    /// ```
    ///
    /// `history = true` instructs the peer to immediately replay the
    /// current matching `DeclToken` set (per zenoh-pico's
    /// `_z_liveliness_subscription_trigger_history` at
    /// `vendor/zenoh-pico/src/net/liveliness.c:133`); after that, the
    /// FUTURE bit keeps the subscription live so subsequent peer
    /// declarations / undeclarations stream in. `history = false`
    /// only registers for future events.
    ///
    /// `keyexpr_mapping_id == 0` with `keyexpr_suffix = Some(s)`
    /// targets a literal keyexpr (RESTRICTED + KE filter). Pure
    /// alias (mapping_id != 0, suffix=None) and composite
    /// (mapping_id != 0, suffix=Some) forms are emitted via the
    /// `Local` wireexpr arm; the `Nonlocal` arm (M=0) for keyexprs
    /// rooted in the peer's mapping table is reserved for a future
    /// `_nonlocal` companion builder mirroring the DECLARE pattern.
    ///
    /// Reliable channel — same SN-window ordering reason as the
    /// DECLARE path: the peer must observe the Interest before any
    /// matching DeclToken / UndeclToken arrives, otherwise the peer's
    /// `_z_interest_process_*` resolves to no-match and the
    /// declaration silently drops.
    ///
    /// R311g1 — signature-stability: body cfg, signature stable.
    /// Silent no-op when `declare-interest` off; the peer never
    /// observes the Interest emit, which means the liveliness
    /// subscription is silently inactive on this build — caller is
    /// expected to feature-detect before relying on liveliness
    /// notifications. () return — no error channel.
    pub fn send_interest_liveliness_subscriber(
        &self,
        interest_id: u64,
        history: bool,
        keyexpr_mapping_id: crate::wire_id::ExprId,
        keyexpr_suffix: Option<&str>,
    ) -> Result<(), SendWireError> {
        #[cfg(all(wz_egress_gate, feature = "declare-interest"))]
        if self.interest_refused(history, true, true, keyexpr_mapping_id, keyexpr_suffix) {
            return Ok(());
        }
        // A lend-only session writes it from its parts: the token interest with the declare
        // `ext_qos` the owned builder stamps.
        #[cfg(all(
            feature = "declare-interest",
            feature = "alloc",
            feature = "tx-lend-only"
        ))]
        {
            // A namespace decorates the key, which is done to the owned interest.
            #[cfg(feature = "routing-namespace")]
            if self.rewrites_originated_keys() {
                return self.send_owned_liveliness_subscriber_interest(
                    interest_id,
                    history,
                    keyexpr_mapping_id,
                    keyexpr_suffix,
                );
            }
            let interest =
                crate::lent_control::interest_propagated(crate::lent_control::interest_exact(
                    interest_id,
                    crate::interest_build::liveliness_interest_kinds(
                        self.params.policy.liveliness_interest_keyexprs(),
                    ),
                    history,
                    /*future=*/ true,
                    Some((keyexpr_mapping_id, keyexpr_suffix)),
                )?);
            self.declare_subscriber_interest_recorded(
                interest_id,
                history,
                keyexpr_mapping_id,
                keyexpr_suffix,
                || self.dispatch_interest_lent(&interest, crate::declare_ext_qos::QOS_DECLARE),
            )
        }
        #[cfg(all(
            feature = "declare-interest",
            not(all(feature = "alloc", feature = "tx-lend-only"))
        ))]
        {
            self.send_owned_liveliness_subscriber_interest(
                interest_id,
                history,
                keyexpr_mapping_id,
                keyexpr_suffix,
            )
        }
        #[cfg(not(feature = "declare-interest"))]
        {
            let _ = (interest_id, history, keyexpr_mapping_id, keyexpr_suffix);
            Err(SendWireError::FeatureDisabled)
        }
    }

    /// The liveliness subscriber's interest by its owned message: the heap form's send, and a
    /// lend-only session's where a namespace decorates the key. Recorded for the reconnect replay
    /// (pico caches the liveliness Interest via `_z_send_declare`, `net/liveliness.c:209`) with
    /// the key as the session holds it, and sent decorated
    /// ([`Self::dispatch_originated_interest`]).
    #[cfg(all(
        feature = "declare-interest",
        any(not(feature = "tx-lend-only"), feature = "routing-namespace")
    ))]
    fn send_owned_liveliness_subscriber_interest(
        &self,
        interest_id: u64,
        history: bool,
        keyexpr_mapping_id: crate::wire_id::ExprId,
        keyexpr_suffix: Option<&str>,
    ) -> Result<(), SendWireError> {
        let interest = crate::interest_build::build_interest_liveliness_subscriber_asking(
            interest_id,
            history,
            self.params.policy.liveliness_interest_keyexprs(),
            keyexpr_mapping_id,
            keyexpr_suffix,
        )?;
        self.declare_subscriber_interest_recorded(
            interest_id,
            history,
            keyexpr_mapping_id,
            keyexpr_suffix,
            || self.dispatch_originated_interest(interest),
        )
    }

    /// Send `interest`, one this session originates, under the session's routing namespace
    /// ([`Self::namespace_egress_interest`]): an interest is dispatched below the egress arm, so
    /// it is decorated here, as upstream's `Namespace` decorates every interest its face sends
    /// (`zenoh/src/net/routing/namespace.rs` @
    /// `fn send_interest(&self, msg: &mut zenoh_protocol::network::Interest) {`).
    #[cfg(all(
        feature = "declare-interest",
        any(not(feature = "tx-lend-only"), feature = "routing-namespace")
    ))]
    fn dispatch_originated_interest(
        &self,
        interest: crate::transport_profile::owned::InterestOwned,
    ) -> Result<(), SendWireError> {
        #[cfg(feature = "routing-namespace")]
        let interest = self.namespace_egress_interest(interest)?;
        self.dispatch_interest(interest, /*reliable=*/ true)
    }

    /// R311mw/R311mx — record a liveliness subscriber Interest for reconnect replay and send it, as
    /// one step (`record_and_send`). The session-level counterpart to the
    /// `Session::declare_liveliness_subscriber` seam emit — shared by the
    /// `send_interest_liveliness_subscriber` wrapper and the seam-routed declare so the cache is
    /// authored once. Signature-stable: without `session-reconnect` this is `emit()` per R311g1,
    /// mirroring `Self::declare_token_recorded`.
    #[cfg(feature = "declare-interest")]
    pub fn declare_subscriber_interest_recorded<E: From<SendWireError>>(
        &self,
        interest_id: u64,
        history: bool,
        keyexpr_mapping_id: crate::wire_id::ExprId,
        keyexpr_suffix: Option<&str>,
        emit: impl FnOnce() -> Result<(), E>,
    ) -> Result<(), E> {
        #[cfg(feature = "session-reconnect")]
        {
            self.record_and_send(
                CachedDeclaration::LivelinessSubscriberInterest {
                    interest_id,
                    history,
                    mapping_id: keyexpr_mapping_id,
                    suffix: keyexpr_suffix.map(ToString::to_string),
                },
                emit,
            )
        }
        #[cfg(not(feature = "session-reconnect"))]
        {
            let _ = (interest_id, history, keyexpr_mapping_id, keyexpr_suffix);
            emit()
        }
    }

    /// liveliness-get — encode + dispatch a one-shot CURRENT liveliness
    /// `Interest` (C=1, F=0) requesting the peer's currently-alive token
    /// snapshot for the keyexpr resolved by `(keyexpr_mapping_id,
    /// keyexpr_suffix)`. The peer replies with one `interest_id`-tagged
    /// `Declare(DeclToken)` per matching live token, terminated by an
    /// `interest_id`-tagged `Declare(DeclFinal)`; because FUTURE is clear
    /// the peer does not stream subsequent events (the snapshot is
    /// one-shot). Mirror of [`Self::send_interest_liveliness_subscriber`]
    /// — the requester-side of the same declaration-plane protocol — but
    /// CURRENT-only.
    ///
    /// Reliable channel — same SN-window ordering reason as the
    /// subscriber Interest: the peer must observe the Interest before its
    /// `_z_interest_process_*` resolves the matching token set, otherwise
    /// the snapshot silently drops.
    ///
    /// R311g1 — signature-stability: body cfg, signature stable. Returns
    /// `Err(FeatureDisabled)` when `declare-interest` is off (the peer
    /// never observes the Interest, so the get cannot complete).
    pub fn send_interest_liveliness_get(
        &self,
        interest_id: u64,
        keyexpr_mapping_id: crate::wire_id::ExprId,
        keyexpr_suffix: Option<&str>,
    ) -> Result<(), SendWireError> {
        // Its asker waits for the peer's answer, which a refused Interest never gets.
        #[cfg(all(wz_egress_gate, feature = "declare-interest"))]
        if self.interest_refused(true, false, true, keyexpr_mapping_id, keyexpr_suffix) {
            return Err(SendWireError::EgressRefused);
        }
        // A lend-only session writes it from its parts: CURRENT alone, no `ext_qos`.
        #[cfg(all(
            feature = "declare-interest",
            feature = "alloc",
            feature = "tx-lend-only"
        ))]
        {
            // A namespace decorates the key, which is done to the owned interest.
            #[cfg(feature = "routing-namespace")]
            if self.rewrites_originated_keys() {
                return self.send_owned_liveliness_get_interest(
                    interest_id,
                    keyexpr_mapping_id,
                    keyexpr_suffix,
                );
            }
            let interest = crate::lent_control::interest_exact(
                interest_id,
                crate::interest_build::liveliness_interest_kinds(
                    self.params.policy.liveliness_interest_keyexprs(),
                ),
                /*current=*/ true,
                /*future=*/ false,
                Some((keyexpr_mapping_id, keyexpr_suffix)),
            )?;
            self.declare_get_interest_recorded(
                interest_id,
                keyexpr_mapping_id,
                keyexpr_suffix,
                || self.dispatch_interest_lent(&interest, crate::sample::QosLevel::DEFAULT),
            )
        }
        #[cfg(all(
            feature = "declare-interest",
            not(all(feature = "alloc", feature = "tx-lend-only"))
        ))]
        {
            self.send_owned_liveliness_get_interest(interest_id, keyexpr_mapping_id, keyexpr_suffix)
        }
        #[cfg(not(feature = "declare-interest"))]
        {
            let _ = (interest_id, keyexpr_mapping_id, keyexpr_suffix);
            Err(SendWireError::FeatureDisabled)
        }
    }

    /// The one-shot liveliness interest by its owned message: the heap form's send, and a
    /// lend-only session's where a namespace decorates the key. Recorded for the reconnect replay
    /// (pico caches the one-shot CURRENT Interest via `_z_send_declare`, `net/liveliness.c:355`,
    /// and never prunes it: the replay is a harmless re-snapshot whose replies find no pending
    /// query) and sent decorated ([`Self::dispatch_originated_interest`]).
    #[cfg(all(
        feature = "declare-interest",
        any(not(feature = "tx-lend-only"), feature = "routing-namespace")
    ))]
    fn send_owned_liveliness_get_interest(
        &self,
        interest_id: u64,
        keyexpr_mapping_id: crate::wire_id::ExprId,
        keyexpr_suffix: Option<&str>,
    ) -> Result<(), SendWireError> {
        let interest = crate::interest_build::build_interest_liveliness_get_asking(
            interest_id,
            self.params.policy.liveliness_interest_keyexprs(),
            keyexpr_mapping_id,
            keyexpr_suffix,
        )?;
        self.declare_get_interest_recorded(interest_id, keyexpr_mapping_id, keyexpr_suffix, || {
            self.dispatch_originated_interest(interest)
        })
    }

    /// R311mw/R311mx — record a one-shot CURRENT liveliness get Interest for reconnect replay and
    /// send it, as one step. The session-level counterpart to the `Session::liveliness_get` seam
    /// emit — shared by the `send_interest_liveliness_get` wrapper and the seam-routed get.
    /// Signature-stable: without `session-reconnect` this is `emit()` per R311g1, mirroring
    /// `Self::declare_token_recorded`. The matching drop is
    /// [`Self::prune_liveliness_get_interest`] (registry-fed at get termination), NOT an
    /// undeclare-emit prune.
    #[cfg(feature = "declare-interest")]
    pub fn declare_get_interest_recorded<E: From<SendWireError>>(
        &self,
        interest_id: u64,
        keyexpr_mapping_id: crate::wire_id::ExprId,
        keyexpr_suffix: Option<&str>,
        emit: impl FnOnce() -> Result<(), E>,
    ) -> Result<(), E> {
        #[cfg(feature = "session-reconnect")]
        {
            self.record_and_send(
                CachedDeclaration::LivelinessGetInterest {
                    interest_id,
                    mapping_id: keyexpr_mapping_id,
                    suffix: keyexpr_suffix.map(ToString::to_string),
                },
                emit,
            )
        }
        #[cfg(not(feature = "session-reconnect"))]
        {
            let _ = (interest_id, keyexpr_mapping_id, keyexpr_suffix);
            emit()
        }
    }

    /// R311y771 — encode + dispatch an `Interest` asking the peer for its
    /// SUBSCRIBER declarations matching `(keyexpr_mapping_id,
    /// keyexpr_suffix)`. The emit wz never had: until this round every
    /// `InterestOwned` leaving this crate carried `TO` and only `TO`, so a
    /// zenoh router — which propagates a subscriber declaration to a face
    /// ONLY if that face registered an interest with `options.subscribers()`
    /// (`hat/router/pubsub.rs:120-125`) — sent wz nothing, silently, and
    /// `RemoteSubscriberRegistry` stayed empty against zenohd no matter how
    /// many subscribers the far side declared.
    ///
    /// `current` requests the peer's CURRENT matching set (replayed as
    /// `interest_id`-tagged `Declare(DeclSubscriber)` records terminated by
    /// a `DeclFinal`) and `future` keeps the interest live for subsequent
    /// declare / undeclare events. zenoh uses BOTH from
    /// `declare_publisher_inner` (`api/session.rs:1370-1377`,
    /// `InterestMode::CurrentFuture`), which is what a matching listener
    /// wants: the current set seeds the verdict, the future stream drives
    /// the transitions.
    ///
    /// Reliable channel — same SN-window ordering reason as every other
    /// declaration-plane emit: the peer must observe the Interest before the
    /// declarations it asks for, or its interest table resolves to no-match
    /// and the replay is silently skipped.
    ///
    /// Terminated by [`Self::send_interest_final`] with the same
    /// `interest_id` — there is no dedicated subscriber-interest final,
    /// exactly as pico prunes any cached `_Z_N_INTEREST` by id.
    ///
    /// R311g1 — signature-stability: body cfg, signature stable. Returns
    /// `Err(FeatureDisabled)` when `declare-interest` is off; the caller
    /// cannot treat the absence as harmless, because a matching listener
    /// declared without the Interest is one that will never fire.
    pub fn send_interest_subscribers(
        &self,
        interest_id: u64,
        current: bool,
        future: bool,
        keyexpr_mapping_id: crate::wire_id::ExprId,
        keyexpr_suffix: Option<&str>,
    ) -> Result<(), SendWireError> {
        // Signature-stable per R311g1; the BODY carries the `alloc` gate that
        // `InterestKinds` and every Interest builder sit behind. A no-alloc
        // build has no `InterestOwned` to emit, which is a build-time choice
        // the caller observes as a runtime reject.
        #[cfg(feature = "alloc")]
        {
            self.send_interest_kinds(
                interest_id,
                InterestAsk {
                    kinds: InterestKinds::SUBSCRIBERS,
                    current,
                    future,
                    aggregate: false,
                },
                keyexpr_mapping_id,
                keyexpr_suffix,
            )
        }
        #[cfg(not(feature = "alloc"))]
        {
            let _ = (
                interest_id,
                current,
                future,
                keyexpr_mapping_id,
                keyexpr_suffix,
            );
            Err(SendWireError::FeatureDisabled)
        }
    }

    /// R311y771 — the QUERYABLE-plane twin of
    /// [`Self::send_interest_subscribers`]. zenoh emits it from
    /// `declare_querier_inner` (`api/session.rs:1428-1435`) and its router
    /// gates queryable propagation on `options.queryables()` the same way
    /// (`hat/router/queries.rs:255-259`); what it feeds on the wz side is
    /// `RemoteQueryableRegistry`, behind `Querier::get_matching_status` and
    /// the querier-scoped matching listener.
    pub fn send_interest_queryables(
        &self,
        interest_id: u64,
        current: bool,
        future: bool,
        keyexpr_mapping_id: crate::wire_id::ExprId,
        keyexpr_suffix: Option<&str>,
    ) -> Result<(), SendWireError> {
        // Same `alloc`-in-the-body shape as the subscriber wrapper above.
        #[cfg(feature = "alloc")]
        {
            self.send_interest_kinds(
                interest_id,
                InterestAsk {
                    kinds: InterestKinds::QUERYABLES,
                    current,
                    future,
                    aggregate: false,
                },
                keyexpr_mapping_id,
                keyexpr_suffix,
            )
        }
        #[cfg(not(feature = "alloc"))]
        {
            let _ = (
                interest_id,
                current,
                future,
                keyexpr_mapping_id,
                keyexpr_suffix,
            );
            Err(SendWireError::FeatureDisabled)
        }
    }

    /// The emit SSOT the two wrappers above share — one dispatch, one cache
    /// append, so the subscriber and queryable planes cannot drift into two
    /// slightly different send paths. Public because an arbitrary
    /// [`InterestKinds`] union is a
    /// legitimate thing to send (see
    /// [`crate::interest_build::build_interest_kinds`]): a caller wanting
    /// both planes should spend ONE interest id and ONE Final, not two.
    ///
    /// Deliberately NOT extended to the token kind. `TOKENS` is expressible
    /// through this door and will encode correctly, but the two liveliness
    /// wrappers own their own reconnect-cache shapes
    /// (`LivelinessSubscriberInterest` / `LivelinessGetInterest`) which carry
    /// the `history` flag this one does not; routing a token interest here
    /// would cache it under the wrong variant and replay it with the wrong
    /// mode. The type cannot forbid it, so it is stated.
    ///
    /// `alloc`-gated rather than signature-stable, and that is a deliberate
    /// exception to R311g1: the signature NAMES `InterestKinds`, which lives
    /// in the `alloc`-gated `interest_build` because an Interest IS an
    /// `InterestOwned`. A signature that survives into a feature state where
    /// its own parameter type does not exist is not stability, it is a build
    /// break — the shape Layer C1bz caught this round. The two named wrappers
    /// above stay signature-stable, because their parameters are scalars, and
    /// they are what a caller reaches for.
    ///
    /// R2962 — `aggregate` is the emitter-side AGGREGATE bit (see
    /// [`crate::interest_build::build_interest_kinds_with_aggregate`]): a request to the peer, recorded
    /// in the reconnect cache so a replay re-asks identically.
    #[cfg(feature = "alloc")]
    pub fn send_interest_kinds(
        &self,
        interest_id: u64,
        ask: InterestAsk,
        keyexpr_mapping_id: crate::wire_id::ExprId,
        keyexpr_suffix: Option<&str>,
    ) -> Result<(), SendWireError> {
        let InterestAsk {
            kinds,
            current,
            future,
            aggregate,
        } = ask;
        #[cfg(all(wz_egress_gate, feature = "declare-interest"))]
        if self.interest_refused(
            current,
            future,
            kinds.bits() & crate::interest_build::InterestKinds::TOKENS.bits() != 0,
            keyexpr_mapping_id,
            keyexpr_suffix,
        ) {
            return Ok(());
        }
        // A lend-only session writes it from its parts. An interest with neither CURRENT nor
        // FUTURE is the Final form, which carries no keyexpr: the owned builder refuses it, and
        // so does this.
        #[cfg(all(feature = "declare-interest", feature = "tx-lend-only"))]
        {
            // A namespace decorates the key, which is done to the owned interest.
            #[cfg(feature = "routing-namespace")]
            if self.rewrites_originated_keys() {
                return self.send_owned_kinds_interest(
                    interest_id,
                    ask,
                    keyexpr_mapping_id,
                    keyexpr_suffix,
                );
            }
            let interest = crate::lent_control::interest(
                interest_id,
                kinds,
                current,
                future,
                aggregate,
                keyexpr_mapping_id,
                keyexpr_suffix,
            )?;
            self.declare_matching_interest_recorded(
                interest_id,
                ask,
                keyexpr_mapping_id,
                keyexpr_suffix,
                || self.dispatch_interest_lent(&interest, crate::sample::QosLevel::DEFAULT),
            )
        }
        #[cfg(all(feature = "declare-interest", not(feature = "tx-lend-only")))]
        {
            let _ = (kinds, current, future, aggregate);
            self.send_owned_kinds_interest(interest_id, ask, keyexpr_mapping_id, keyexpr_suffix)
        }
        #[cfg(not(feature = "declare-interest"))]
        {
            let _ = (
                interest_id,
                kinds,
                current,
                future,
                aggregate,
                keyexpr_mapping_id,
                keyexpr_suffix,
            );
            Err(SendWireError::FeatureDisabled)
        }
    }

    /// R311y771 — record a subscriber / queryable Interest for reconnect replay and send it, as one
    /// step. The session-level counterpart to the matching-listener seam emit, mirroring
    /// [`Self::declare_subscriber_interest_recorded`]. Signature-stable: without
    /// `session-reconnect` this is `emit()` per R311g1.
    ///
    /// A reconnect gives us a NEW face and zenoh keeps `remote_interests`
    /// PER FACE, so without this replay the peer stops feeding the registry
    /// while every matching listener stays registered — the silent half-dead
    /// state.
    /// The subscriber or queryable interest `ask` by its owned message: the heap form's send, and
    /// a lend-only session's where a namespace decorates the key. Recorded for the reconnect
    /// replay with the key as the session holds it, and sent decorated
    /// ([`Self::dispatch_originated_interest`]).
    #[cfg(all(
        feature = "declare-interest",
        any(not(feature = "tx-lend-only"), feature = "routing-namespace")
    ))]
    fn send_owned_kinds_interest(
        &self,
        interest_id: u64,
        ask: InterestAsk,
        keyexpr_mapping_id: crate::wire_id::ExprId,
        keyexpr_suffix: Option<&str>,
    ) -> Result<(), SendWireError> {
        let interest = build_interest_kinds_with_aggregate(
            interest_id,
            ask.kinds,
            ask.current,
            ask.future,
            ask.aggregate,
            keyexpr_mapping_id,
            keyexpr_suffix,
        )?;
        self.declare_matching_interest_recorded(
            interest_id,
            ask,
            keyexpr_mapping_id,
            keyexpr_suffix,
            || self.dispatch_originated_interest(interest),
        )
    }

    #[cfg(all(feature = "declare-interest", feature = "alloc"))]
    pub fn declare_matching_interest_recorded<E: From<SendWireError>>(
        &self,
        interest_id: u64,
        ask: InterestAsk,
        keyexpr_mapping_id: crate::wire_id::ExprId,
        keyexpr_suffix: Option<&str>,
        emit: impl FnOnce() -> Result<(), E>,
    ) -> Result<(), E> {
        let InterestAsk {
            kinds,
            current,
            future,
            aggregate,
        } = ask;
        #[cfg(feature = "session-reconnect")]
        {
            self.record_and_send(
                CachedDeclaration::MatchingInterest {
                    interest_id,
                    kinds,
                    current,
                    future,
                    aggregate,
                    mapping_id: keyexpr_mapping_id,
                    suffix: keyexpr_suffix.map(ToString::to_string),
                },
                emit,
            )
        }
        #[cfg(not(feature = "session-reconnect"))]
        {
            let _ = (
                interest_id,
                kinds,
                current,
                future,
                aggregate,
                keyexpr_mapping_id,
                keyexpr_suffix,
            );
            emit()
        }
    }

    /// R279 — encode + dispatch an `Interest(Final)` (no C, no F)
    /// network-message terminating a previously emitted Interest
    /// stream. Mirror of zenoh-pico's
    /// `_z_undeclare_liveliness_subscriber` at
    /// `vendor/zenoh-pico/src/net/liveliness.c:232-243`, which calls
    /// `_z_n_interest_encode` with `is_final = true`.
    ///
    /// Wire shape: two bytes — `[N_MID_INTEREST, VLE(interest_id)]`.
    /// No inner body, no extensions (the `_Z_INTEREST_NOT_FINAL_MASK`
    /// gate at `vendor/zenoh-pico/include/zenoh-pico/protocol/
    /// definitions/interest.h:35` — C||F — is clear for the final
    /// form, suppressing the body embed per
    /// `interest_body.scxml::body::present-if`).
    ///
    /// Reliable channel — the peer's `_z_interest_process_interest_final`
    /// (`vendor/zenoh-pico/src/session/interest.c:524`) removes the
    /// matching entry from its `_z_session_t._remote_interests` table.
    /// An unreliable Final would race against in-flight DeclToken
    /// replays and risk leaving a stale interest on the peer side.
    ///
    /// R311g1 — signature-stability: body cfg, signature stable.
    /// `Ok` with nothing sent when `declare-interest` is off, and for the
    /// Final of an interest a paced replay never told; the link's refusal
    /// otherwise, `SendWireError::NoRoom` for a link with no room for it now.
    pub fn send_interest_final(&self, interest_id: u64) -> Result<(), SendWireError> {
        // A lend-only session writes it from its parts.
        #[cfg(all(
            feature = "declare-interest",
            feature = "alloc",
            feature = "tx-lend-only"
        ))]
        {
            let interest = crate::lent_control::interest_final(interest_id);
            self.retract_interest_recorded(interest_id, || {
                self.dispatch_interest_lent(&interest, crate::sample::QosLevel::DEFAULT)
            })
            .unwrap_or(Ok(()))
        }
        #[cfg(all(
            feature = "declare-interest",
            not(all(feature = "alloc", feature = "tx-lend-only"))
        ))]
        {
            let interest = build_interest_final(interest_id);
            // A4 — drop the matching replay entry (first-match; pico's interest prune filter
            // matches any cached `_Z_N_INTEREST` by `_id`, so the subscriber, get and matching
            // forms all retract here) and send the final, as one step: the final of an interest a
            // paced replay had not yet reached is not sent, the peer never having heard of it.
            // The seam-routed teardown of a `LivelinessSubscriber` goes through
            // [`Self::retract_interest_recorded`] too, so the rule is authored once.
            self.retract_interest_recorded(interest_id, || {
                self.dispatch_interest(interest, /*reliable=*/ true)
            })
            .unwrap_or(Ok(()))
        }
        #[cfg(not(feature = "declare-interest"))]
        {
            let _ = interest_id;
            Ok(())
        }
    }

    /// Send a `Request(Query)` that asks nothing beyond its key, `(keyexpr_mapping_id,
    /// keyexpr_suffix)` as the wire names it: `Self::send_get_parts` with every slot of the
    /// query left out. The peer routes it into its queryables, answers with `Response`s naming
    /// `rid` and ends it with a `ResponseFinal`.
    ///
    /// The id `0` with no text names no key and is refused as `Codec(LengthOutOfRange)`, and a
    /// build without the Request codec refuses every query as `FeatureDisabled`: the asker's get
    /// then ends at its own timeout.
    pub fn send_request_query(
        &self,
        rid: crate::wire_id::RequestId,
        keyexpr_mapping_id: crate::wire_id::ExprId,
        keyexpr_suffix: Option<&str>,
    ) -> Result<(), SendWireError> {
        #[cfg(all(feature = "codec-request", feature = "storage-profile"))]
        {
            let key = crate::wire_key::WireKey::from_parts(keyexpr_mapping_id, keyexpr_suffix)
                .ok_or(sce_forge_runtime::codec::CodecError::LengthOutOfRange)?;
            self.send_get_parts(crate::query_parts::GetParts {
                rid,
                key,
                query: crate::query_parts::QueryParts::PLAIN,
            })
        }
        #[cfg(not(all(feature = "codec-request", feature = "storage-profile")))]
        {
            let _ = (rid, keyexpr_mapping_id, keyexpr_suffix);
            Err(SendWireError::FeatureDisabled)
        }
    }

    /// Send a `get`: written from its borrowed description straight into the slot the link lends
    /// ([`crate::lent_request::RequestWriter`]), with no owned request and nothing allocated, the
    /// bytes the owned builder writes for the same description.
    ///
    /// The owned `Request` goes out instead where the session needs that message itself: a
    /// session that rewrites the keys it originates ([`Self::rewrites_originated_keys`]). A build
    /// with no allocator has no owned message, and refuses such a query as `FeatureDisabled`. The
    /// network counters (`transport-stats`) count the get as they count the owned `Request` of
    /// the same parts, read off the parts.
    ///
    /// Reliable, as every query is: a Query lost on the way would leave the asker waiting for
    /// answers and a final that never come. Routed at the band its QoS names, and an express one
    /// drains the open batch, as a `Response` is.
    #[cfg(all(feature = "codec-request", feature = "storage-profile"))]
    pub fn send_get_parts(
        &self,
        parts: crate::query_parts::GetParts<'_>,
    ) -> Result<(), SendWireError> {
        // A query the link's egress gate refuses is not sent, and its asker is told so, since no
        // reply nor Final of it will come. One the gate gives a QoS of its own is written with
        // it, and routed by it.
        #[cfg(wz_egress_qos)]
        let mut parts = parts;
        #[cfg(wz_egress_gate)]
        if self.judges_egress() {
            let facts = crate::judged::JudgedFacts::of_sent(
                crate::judged::JudgedKind::Request(crate::judged::RequestArm::Query),
                sent_key(parts.key.id(), parts.key.suffix()),
                true,
            )
            .carrying(
                parts.query.qos,
                parts.query.value.map_or(0, |(_, value)| value.len()),
                parts.query.attachment,
            );
            match self.egress_verdict(&facts, EgressAsk::Admission) {
                EgressVerdict::Refuse => return Err(SendWireError::EgressRefused),
                EgressVerdict::Admit => {}
                #[cfg(wz_egress_qos)]
                EgressVerdict::AdmitWith(qos) => parts.query.qos = qos,
            }
        }
        if self.rewrites_originated_keys() {
            return self.send_owned_get(parts);
        }
        let writer = crate::lent_request::RequestWriter::new(parts);
        let qos = parts.query.qos;
        #[cfg(feature = "transport-stats")]
        let class = self.outbound_get_class(&writer);
        #[cfg(not(feature = "transport-stats"))]
        let class = crate::stats::NetworkStatsClass::unread();
        // The query's own size, counted off the layout its writer writes: a Request has no size
        // constant, and the link lends a slot of this size. A query the writer refuses counts as
        // zero and is refused by the encode below with its own error.
        let size = crate::transport_tx::size_hint(|| writer.encoded_len().unwrap_or(0));
        let ended = self.dispatch_network_message_at(
            DispatchStage::Fresh,
            crate::transport_tx::OutboundMessage::query(
                qos,
                true,
                size,
                class,
                as_encoder(&|sink| writer.encode_tx(sink)),
            ),
        )?;
        #[cfg(feature = "transport-batching")]
        if qos.is_express() && ended == Dispatched::Sent {
            self.flush_express(qos.priority());
        }
        #[cfg(not(feature = "transport-batching"))]
        let _ = ended;
        Ok(())
    }

    /// The owned `Request` of `parts`, sent where [`Self::send_get_parts`] does not write it
    /// from its parts.
    #[cfg(all(feature = "codec-request", feature = "storage-profile"))]
    fn send_owned_get(&self, parts: crate::query_parts::GetParts<'_>) -> Result<(), SendWireError> {
        #[cfg(feature = "alloc")]
        {
            let request = parts.owned_request()?;
            // A request is dispatched below the egress arm, so the namespace decorates it here,
            // as upstream's `Namespace` decorates every query its face sends
            // (`zenoh/src/net/routing/namespace.rs` @ `fn send_request(&self, msg: &mut Request) {`).
            #[cfg(feature = "routing-namespace")]
            let request = {
                let mut request = request;
                self.fact_namespace_egress(|slot| match slot.as_ref() {
                    Some(ns) => crate::namespace::apply_egress_request(ns, &mut request),
                    None => Ok(()),
                })?;
                request
            };
            self.dispatch_request(request, /*reliable=*/ true)
        }
        #[cfg(not(feature = "alloc"))]
        {
            let _ = parts;
            Err(SendWireError::FeatureDisabled)
        }
    }

    /// Send the `get` `meta` describes, on the key `(keyexpr_mapping_id, keyexpr_suffix)`:
    /// `Self::send_get_parts` with the description read from the metadata
    /// ([`crate::query_parts::QueryParts::of_metadata`]). Each slot rides as the owned builder
    /// writes it, in the build that composes it: the target, the timeout and the QoS on the
    /// envelope, and the consolidation, the parameters, the value, the source info and the
    /// attachment in the Query, in zenoh-pico's order (`_z_query_encode`). Empty metadata is the
    /// wire of [`Self::send_request_query`].
    #[cfg(feature = "alloc")]
    pub fn send_request_query_with_meta(
        &self,
        rid: crate::wire_id::RequestId,
        keyexpr_mapping_id: crate::wire_id::ExprId,
        keyexpr_suffix: Option<&str>,
        meta: &QueryMetadata,
    ) -> Result<(), SendWireError> {
        #[cfg(feature = "codec-request")]
        {
            let key = crate::wire_key::WireKey::from_parts(keyexpr_mapping_id, keyexpr_suffix)
                .ok_or(sce_forge_runtime::codec::CodecError::LengthOutOfRange)?;
            self.send_get_parts(crate::query_parts::GetParts {
                rid,
                key,
                query: crate::query_parts::QueryParts::of_metadata(meta),
            })
        }
        #[cfg(not(feature = "codec-request"))]
        {
            let _ = (rid, keyexpr_mapping_id, keyexpr_suffix, meta);
            Err(SendWireError::FeatureDisabled)
        }
    }

    /// R121j-2 — encode + dispatch a `ResponseFinal(request_id)` on
    /// the outbound link, signaling that no more `Response(Reply)`
    /// messages will follow for `request_id`. The peer that issued
    /// the matching `Request(Query)` resolves its `z_get` future on
    /// receipt of this message (zenoh-pico's
    /// `_z_session_recv_response_final` -> `_z_pending_query_pop`).
    ///
    /// Always reliable — losing a ResponseFinal would leave the
    /// requesting peer's z_get future hung waiting for sequence
    /// termination. This is enforced by hard-coding `reliable=true`
    /// at the action layer; the helper builder accepts a flag for
    /// the fuzz / negative-test path but the production action does
    /// not expose it.
    ///
    /// R311g1 — signature-stability: body cfg, signature stable.
    /// Silent no-op when `codec-response-final` off; the matching
    /// peer's `z_get` future hangs until its timeout fires, which
    /// is the documented minus-codec-response-final contract — the
    /// build that disables this codec accepts the hang behaviour
    /// in exchange for binary-size elision. () return — no error
    /// channel; this no-op cannot be elevated to a typed Err
    /// without growing a public error enum for an action that
    /// has historically been a fire-and-forget primitive.
    // Out of line: every Final a link sends, owed or drained, is this one body.
    #[inline(never)]
    pub fn send_response_final(
        &self,
        request_id: crate::wire_id::RequestId,
        qos: crate::sample::QosLevel,
    ) {
        // The terminator is written from its two numbers by the one writer a group writes it
        // with too (`lent_control::ResponseFinalOf`), routed as `dispatch_response_final`
        // routes it: on the band its own `ext_qos` names, as control plane. An owned one would
        // hold a query's QoS in an extension chain on the heap, once for every query answered.
        #[cfg(feature = "codec-response-final")]
        {
            let response_final = crate::lent_control::ResponseFinalOf { request_id, qos };
            let encode = |sink: &mut crate::tx_buf::TxSink<'_>| {
                crate::tx_buf::WireWrite::write_wire(&response_final, sink)
            };
            // A lend-only build measures nothing: every frame of it asks for the whole batch budget.
            let len = crate::transport_tx::size_hint(|| {
                crate::lent_control::response_final_len(request_id, qos)
            });
            // Sent in the class the queue sends every Final in (`TxQueueConf::finals_block`),
            // which the wire does not carry: a Final dropped for room leaves its requester's get
            // waiting out its timeout.
            let sent = if self.params.tx_queue.finals_block {
                qos.with_congestion(crate::qos::CongestionControl::Block)
            } else {
                qos
            };
            let _ = self
                .dispatch_network_message_at(
                    DispatchStage::Fresh,
                    crate::transport_tx::OutboundMessage::response_final(
                        sent,
                        true,
                        len,
                        as_encoder(&encode),
                    )
                    .on(self.reply_conduit(sent.priority(), true)),
                )
                .map(|_| ());
        }
        #[cfg(not(feature = "codec-response-final"))]
        let _ = (request_id, qos);
        // The query is ended: no reply follows, and its key form is not kept.
        #[cfg(feature = "shared-key-ids")]
        self.with_facts(|facts| {
            let keys = &mut facts.link_keys;
            keys.forget_request(request_id)
        });
    }

    /// The reply of `parts` written into `out` as the network message
    /// [`ResponseSink::send_reply_parts`] hands the link, its key named as that send names it, for
    /// a sender that holds a reply its link had no room for and sends it once the link has
    /// ([`Self::send_written_reply`]): what was written, `None` where it does not fit `out` or the
    /// session writes its replies as owned messages (it judges or rewrites them). A reply whose own
    /// bytes cannot be written is counted ([`Self::unwritable_replies`]), and the Err in its place
    /// is written instead where one can be (`ReplyParts::err_in_place`). Nothing is dispatched,
    /// and nothing is counted as sent.
    ///
    /// [`ResponseSink::send_reply_parts`]: crate::response_sink::ResponseSink::send_reply_parts
    #[cfg(all(feature = "codec-response", feature = "storage-profile"))]
    pub fn write_reply_parts(
        &self,
        parts: crate::reply_stage::ReplyParts<'_>,
        out: &mut [u8],
    ) -> Option<WrittenReply> {
        #[cfg(feature = "alloc")]
        if !self.reply_can_be_written_from_parts() {
            return None;
        }
        match self.write_reply_into(parts, out) {
            Ok(written) => written,
            Err(UnwritableReply) => {
                self.note_unwritable_reply(parts.rid);
                let err = parts.err_in_place()?;
                self.write_reply_into(err, out).ok().flatten()
            }
        }
    }

    /// The reply of `parts` written into `out` as [`Self::write_reply_parts`] writes it: `None`
    /// where it does not fit `out`, and `Err` where its own bytes cannot be written, whatever the room.
    #[cfg(all(feature = "codec-response", feature = "storage-profile"))]
    fn write_reply_into(
        &self,
        parts: crate::reply_stage::ReplyParts<'_>,
        out: &mut [u8],
    ) -> Result<Option<WrittenReply>, UnwritableReply> {
        let wire = parts.with_err_key(self.params.policy.reply_err_key());
        let writer =
            crate::lent_response::ResponseWriter::new(wire).map_err(|_| UnwritableReply)?;
        #[cfg(feature = "shared-key-ids")]
        let writer = writer.naming(self.with_facts(|facts| {
            let keys = &mut facts.link_keys;
            keys.reply_key(parts.rid, parts.keyexpr)
        }));
        // A length the writer counts is of bytes it can write: past that, only `out`'s room refuses.
        writer.encoded_len().map_err(|_| UnwritableReply)?;
        #[cfg(feature = "transport-stats")]
        let class = self.stats_keys_of(
            crate::network_message::reply_parts_stats_class(&parts),
            || Some(parts.keyexpr),
        );
        #[cfg(not(feature = "transport-stats"))]
        let class = crate::stats::NetworkStatsClass::unread();
        let mut buf = crate::tx_buf::SliceTxBuf::new(out);
        if writer
            .encode_tx(&mut crate::tx_buf::TxSink::over(&mut buf))
            .is_err()
        {
            return Ok(None);
        }
        Ok(Some(WrittenReply {
            len: crate::tx_buf::TxBuf::len(&buf),
            qos: parts.qos,
            class,
        }))
    }

    /// Send `bytes`, a reply [`Self::write_reply_parts`] wrote as `written` says, as
    /// [`ResponseSink::send_reply_parts`] sends one: on the band of its query's QoS, under the way
    /// the caller asks for room (`Self::set_room_ask`).
    ///
    /// [`ResponseSink::send_reply_parts`]: crate::response_sink::ResponseSink::send_reply_parts
    #[cfg(all(feature = "codec-response", feature = "storage-profile"))]
    pub fn send_written_reply(&self, written: &WrittenReply, bytes: &[u8]) {
        let qos = written.qos;
        let size = crate::transport_tx::size_hint(|| bytes.len());
        let write = |sink: &mut crate::tx_buf::TxSink<'_>| {
            sce_forge_runtime::codec::SceSink::write_bytes(sink, bytes)
        };
        let _ = self
            .dispatch_network_message_at(
                DispatchStage::Fresh,
                crate::transport_tx::OutboundMessage::reply(
                    qos,
                    true,
                    size,
                    written.class,
                    as_encoder(&write),
                )
                .on(self.reply_conduit(qos.priority(), true)),
            )
            .map(|_| ());
        #[cfg(feature = "transport-batching")]
        if qos.is_express() {
            self.flush_express(qos.priority());
        }
    }

    /// R121j-5c-e2e — encode + dispatch an already-constructed
    /// `Response` on the outbound link. The Response is typically
    /// built upstream by `ResponseReplyBuilder` /
    /// `ResponseErrBuilder` (or composed from a
    /// `crate::query::QueryReply::into_response` call drained out of
    /// `crate::query::QueryPeer::dispatch_messages`).
    ///
    /// Always reliable — Reply data delivery loss would leave the
    /// requesting peer's `z_get` future waiting for a reply that never
    /// arrives, and then for the matching `ResponseFinal` that the
    /// queryable never re-emits (because from its perspective the
    /// reply was sent). Mirrors the `send_response_final` reliability
    /// choice. The lower-level `encode_frame_with_response` helper
    /// still accepts a `reliable` flag for fuzz / negative-test paths,
    /// but the production action layer pins it.
    ///
    /// Owns the `Response` so the caller can drain a `Vec<QueryReply>`
    /// via `.into_iter().map(QueryReply::into_response)` without
    /// intermediate clones. The dispatch path is:
    ///
    /// ```text
    /// QueryableRegistry.dispatch_messages(.., &mut pending_replies, &mut pending_final_rids);
    /// for reply in pending_replies.drain(..) { actions.send_response(reply.into_response()); }
    /// for rid   in pending_final_rids.drain(..) { actions.send_response_final(rid); }
    /// ```
    ///
    /// R311k — gated on `codec-response` (principled exemption from
    /// signature-stability sweep per `feedback_signature_stability`:
    /// arg type `Response` is itself feature-gated, so signature
    /// cannot stay stable without un-gating the type — deferred to
    /// R267 Session<R,T> reparam-adjacent architectural cascade).
    #[cfg(all(feature = "codec-response", feature = "alloc"))]
    pub fn send_response(&self, response: ResponseOwned) {
        // F2 — this surface has no error channel; a transport-down
        // reject drops the emit exactly as the dead link would.
        let _ = self.try_send_response(response);
    }

    /// R3062 -- [`Self::send_response`] that says whether the response was handed to the link.
    /// The drop of a response with nobody told is harmless when the response is bytes; it is
    /// a LEAK when the response is the descriptor of a shared-memory buffer, because the
    /// reference taken for its receiver is released only by that receiver, so the caller that
    /// took one needs the verdict to give it back (`QueryReply::into_response_shm`). Same
    /// egress as [`Self::send_response`], which is this with the verdict dropped.
    #[cfg(all(feature = "codec-response", feature = "alloc"))]
    pub fn try_send_response(&self, response: ResponseOwned) -> Result<(), SendWireError> {
        // The session's §5.16 egress policy, asked of the reply as the user wrote it: BEFORE the
        // namespace below decorates the key, for the reason ingress asks AFTER it strips (a
        // policy governs the keyexpr a user knows). A denied reply is consumed, as a denied put
        // is: the handler replied and nothing was sent.
        match self.reply_egress_verdict(response) {
            // A reply to a query kept by its key form names its key as the query did
            // (`shared-key-ids`); the policy above judged it by its literal.
            #[cfg(feature = "shared-key-ids")]
            Some(response) => self.send_response_admitted(self.mirror_reply_key(response)),
            #[cfg(not(feature = "shared-key-ids"))]
            Some(response) => self.send_response_admitted(response),
            None => Ok(()),
        }
    }

    /// The egress policy's verdict on one reply: the reply back when it is admitted, `None` when
    /// the session's policy denies it. Always the former for a session that holds no policy,
    /// at the cost of one atomic read.
    ///
    /// Public so a caller that must know BEFORE it sends (a reply whose payload is a
    /// shared-memory buffer reserves a reference for its receiver, and a reply that is denied
    /// has to give that reference back) can ask, and then send with
    /// [`Self::send_response_admitted`] so the verdict is not asked twice: a rate limit that
    /// counted a reply twice would halve itself.
    #[cfg(all(feature = "codec-response", feature = "alloc"))]
    pub fn reply_egress_verdict(&self, response: ResponseOwned) -> Option<ResponseOwned> {
        #[cfg(feature = "reply-egress-gate")]
        {
            if !self.replies_judged() {
                return Some(response);
            }
            if !self.reply_gate_admits(&crate::judged::JudgedFacts::of_response(&response, true)) {
                return None;
            }
            Some(response)
        }
        // A build with no egress gate admits every reply.
        #[cfg(not(feature = "reply-egress-gate"))]
        {
            Some(response)
        }
    }

    /// Whether a staged reply may leave as it is written from its parts, with no owned
    /// record built: nothing between the handler and the wire needs one. The egress policy
    /// asks its verdict of the owned reply and a routing namespace decorates the owned reply's
    /// key, so a session that holds either sends the owned reply. The statistics read a reply
    /// off its parts (`crate::network_message::reply_parts_stats_class`) and need no owned one.
    /// A build with neither answers `true` with no read, and links no owned reply for its staged
    /// ones.
    #[cfg(all(feature = "codec-response", feature = "alloc"))]
    fn reply_can_be_written_from_parts(&self) -> bool {
        #[cfg(feature = "reply-egress-gate")]
        if self.replies_judged() {
            return false;
        }
        !self.rewrites_originated_keys()
    }

    /// Whether this session rewrites the key of each message it originates on its way out: a
    /// routing namespace prefixes it (`crate::namespace::apply_egress`), which is done to the
    /// owned message. A send written from borrowed parts asks this and leaves the message to the
    /// owned send when it is `true`; a build with no namespace answers `false`.
    pub fn rewrites_originated_keys(&self) -> bool {
        #[cfg(feature = "routing-namespace")]
        {
            self.fact_namespace_egress(|slot| slot.is_some())
        }
        #[cfg(not(feature = "routing-namespace"))]
        {
            false
        }
    }

    /// Apply this session's routing namespace to `msg`, a message it originates, before an
    /// engine hands it to the owned send (`Self::send_network_message_qos`), which sits below
    /// the egress arm and decorates nothing, since what a node relays was decorated where it was
    /// made: the message as given where the session has none
    /// (`crate::namespace::apply_egress`).
    #[cfg(feature = "routing-namespace")]
    pub fn namespace_egress(
        &self,
        msg: &mut crate::network_message::NetworkMessage,
    ) -> Result<(), sce_forge_runtime::codec::CodecError> {
        self.fact_namespace_egress(|slot| match slot.as_ref() {
            Some(ns) => crate::namespace::apply_egress(ns, msg),
            None => Ok(()),
        })
    }

    /// Whether the installed [`ReplyEgressGate`] admits `message`: `true` with none installed.
    /// A caller that builds an owned record only to ask reads `egress_reply_gate_set` first, so
    /// a session with no policy builds nothing.
    ///
    /// Called under the slot's lock: the gate takes the session's chain and mapping locks and
    /// never this one, so it cannot meet itself here.
    #[cfg(all(
        feature = "reply-egress-gate",
        any(
            feature = "codec-response",
            feature = "liveliness-token",
            feature = "declare-subscriber"
        )
    ))]
    fn reply_gate_admits(&self, reply: &crate::judged::JudgedFacts<'_>) -> bool {
        R::with_mutex_mut(&self.egress_reply_gate, |slot| {
            slot.as_ref().is_none_or(|gate| gate(reply))
        }) && (!self.judges_egress() || self.egress_gate_admits(reply))
    }

    /// Whether a reply or an answer to an Interest is asked of a gate: of the gate of replies
    /// ([`Self::set_egress_reply_gate`]) or of the link's own ([`Self::set_egress_gate`]).
    #[cfg(wz_egress_gate)]
    fn replies_judged(&self) -> bool {
        self.egress_reply_gate_set
            .load(core::sync::atomic::Ordering::Acquire)
            || self.judges_egress()
    }

    /// Whether this link's own egress gate is installed ([`Self::set_egress_gate`]).
    #[cfg(wz_egress_gate)]
    fn judges_egress(&self) -> bool {
        self.egress_gate_set
            .load(core::sync::atomic::Ordering::Acquire)
    }

    /// Whether the installed [`EgressGate`] admits the message of `facts`, asked whole
    /// ([`EgressAsk::Admission`]): `true` with none installed. For a message no gate gives a
    /// QoS of its own (a declaration, an Interest, a reply).
    #[cfg(wz_egress_gate)]
    fn egress_gate_admits(&self, facts: &crate::judged::JudgedFacts<'_>) -> bool {
        self.egress_verdict(facts, EgressAsk::Admission) != EgressVerdict::Refuse
    }

    /// What the installed [`EgressGate`] answers of the message of `facts`, asked as `ask`
    /// says: [`EgressVerdict::Admit`] with none installed. A key named by an id this link
    /// declared while the gate judged it, or by an id of the shared dictionary, is handed as the
    /// literal the id names; one no such id names is handed as it is sent, which an access policy
    /// denies as a key it cannot resolve, as upstream's egress denies one its face's mappings do
    /// not hold.
    ///
    /// The link's facts are read and let go of before the gate's slot is taken, and the gate
    /// reads the link's peer and subject, never its slot, so it cannot meet itself here.
    #[cfg(wz_egress_gate)]
    fn egress_verdict(
        &self,
        facts: &crate::judged::JudgedFacts<'_>,
        ask: EgressAsk,
    ) -> EgressVerdict {
        // A message admitted before is not asked again where no gate gives a QoS.
        #[cfg(not(wz_egress_qos))]
        if ask == EgressAsk::Qos {
            return EgressVerdict::Admit;
        }
        let literal = match facts.key() {
            None | Some(crate::judged::JudgedKey::Wire { id: 0, .. }) => None,
            Some(key) => self.with_facts(|held| {
                let none =
                    crate::declared_keyexprs::DeclaredKeyexprs::<crate::bounded::Heap>::default();
                let spaces =
                    crate::wireexpr_resolve::MappingSpaces::as_sent(&held.egress_keys, &none);
                #[cfg(feature = "shared-key-ids")]
                let spaces = match held.link_keys.ids() {
                    Some(ids) => spaces.with_shared(ids),
                    None => spaces,
                };
                key.resolve_in(spaces)
            }),
        };
        let named = literal
            .as_deref()
            .map(|literal| facts.with_literal_key(literal));
        let facts = named.as_ref().unwrap_or(facts);
        R::with_mutex_mut(&self.egress_gate, |slot| {
            slot.as_ref()
                .map_or(EgressVerdict::Admit, |gate| gate(facts, self, ask))
        })
    }

    /// `msg` as the link's egress gate leaves it, asked as `ask` says, with the express flag and the band
    /// it then leaves with: as it came where the gate admits it, with the QoS the gate gives it in
    /// place of its own and that QoS's flag and band, and none where the gate refuses it, or the
    /// refusal its sender is told ([`refused`]).
    #[cfg(wz_egress_gate)]
    #[cfg(feature = "alloc")]
    fn egress_judged_message(
        &self,
        msg: crate::network_message::NetworkMessage,
        reliable: bool,
        express: bool,
        priority: Priority,
        ask: EgressAsk,
    ) -> Result<Option<(crate::network_message::NetworkMessage, bool, Priority)>, SendWireError>
    {
        if !self.judges_egress() {
            return Ok(Some((msg, express, priority)));
        }
        let facts = crate::judged::JudgedFacts::of_message(&msg, reliable);
        match self.egress_verdict(&facts, ask) {
            EgressVerdict::Refuse => refused(&msg).map(|()| None),
            EgressVerdict::Admit => Ok(Some((msg, express, priority))),
            #[cfg(wz_egress_qos)]
            EgressVerdict::AdmitWith(qos) => Ok(Some((
                with_qos(msg, qos)?,
                qos.is_express(),
                qos.priority(),
            ))),
        }
    }

    /// Whether the link's egress gate refuses the declaration of an entity of `kind` on `key`:
    /// asked by the one body each form writes a declaration in, whichever send reached it. A
    /// link with no gate refuses nothing.
    #[cfg(all(
        wz_egress_gate,
        any(
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token"
        )
    ))]
    fn declaration_refused(&self, kind: DeclaredKind, key: crate::named_key::NamedKey<'_>) -> bool {
        if !self.judges_egress() {
            return false;
        }
        let facts = crate::judged::JudgedFacts::of_sent(
            crate::judged::JudgedKind::Declare {
                arm: kind.judged_arm(),
                undeclare: false,
            },
            Some(crate::judged::JudgedKey::Wire {
                id: 0,
                suffix: Some(key.text()),
                senders: false,
            }),
            true,
        );
        !self.egress_gate_admits(&facts)
    }

    /// Whether the link's egress gate refuses an Interest of the mode `current` and `future`
    /// say, asking for tokens when `tokens`, on the key `id` and `suffix` name: an Interest
    /// with neither mode is the Final, which carries no key and asks for nothing, as
    /// [`crate::judged::JudgedFacts::of_message`] reads one. A link with no gate refuses nothing.
    #[cfg(all(wz_egress_gate, feature = "declare-interest"))]
    fn interest_refused(
        &self,
        current: bool,
        future: bool,
        tokens: bool,
        id: crate::wire_id::ExprId,
        suffix: Option<&str>,
    ) -> bool {
        if !self.judges_egress() {
            return false;
        }
        let ends = !current && !future;
        let facts = crate::judged::JudgedFacts::of_sent(
            crate::judged::JudgedKind::Interest {
                current,
                future,
                tokens: tokens && !ends,
            },
            if ends { None } else { sent_key(id, suffix) },
            true,
        );
        !self.egress_gate_admits(&facts)
    }

    /// Install (or, with `None`, remove) the egress gate of everything this link sends: each
    /// message its owner originates (a publication, a declaration and its retraction, a query,
    /// an Interest), and each reply and each answer to a peer's Interest beside the gate of
    /// replies, asked before it leaves, as upstream asks the egress interceptors of the face a
    /// message leaves through
    /// (`zenoh/src/net/primitives/mux.rs` @
    /// `pub(crate) fn new(handler: TransportUnicast, interceptor: InterceptorsChain) -> Mux {`). A message
    /// the gate refuses is consumed: nothing is sent and the send answers as one that was, but a
    /// request or a liveliness get's Interest, whose sender waits for an answer that will not come
    /// ([`SendWireError::EgressRefused`]).
    ///
    /// Installed before the link carries anything: the key expressions the link declares from
    /// then on are kept for the gate (`SessionFacts::egress_keys`), so a key one names that was
    /// declared before is one the gate cannot read, and is refused. A link with no gate asks
    /// nothing and keeps nothing; removing it forgets what was kept.
    #[cfg(wz_egress_gate)]
    pub fn set_egress_gate(&self, gate: Option<EgressGate<R, T>>) {
        let set = gate.is_some();
        R::with_mutex_mut(&self.egress_gate, |slot| *slot = gate);
        if !set {
            self.with_facts(|facts| facts.egress_keys = Default::default());
        }
        self.egress_gate_set
            .store(set, core::sync::atomic::Ordering::Release);
    }

    /// Install (or, with `None`, remove) the egress admission of this bundle's replies. Called by
    /// the session that owns the bundle when it takes an egress policy; see
    /// [`ReplyEgressGate`]. The gate runs on the thread that sends the reply, possibly under
    /// the session's observer lock (the observer's own pending replies are sent from inside it),
    /// so it must not take that lock.
    #[cfg(all(
        feature = "reply-egress-gate",
        any(
            feature = "codec-response",
            feature = "liveliness-token",
            feature = "declare-subscriber"
        )
    ))]
    pub fn set_egress_reply_gate(&self, gate: Option<ReplyEgressGate>) {
        let set = gate.is_some();
        R::with_mutex_mut(&self.egress_reply_gate, |slot| *slot = gate);
        self.egress_reply_gate_set
            .store(set, core::sync::atomic::Ordering::Release);
    }

    /// [`Self::try_send_response`] for a reply the egress policy has ALREADY admitted
    /// ([`Self::reply_egress_verdict`]): the namespace's decoration and the send, without the
    /// verdict.
    #[cfg(all(feature = "codec-response", feature = "alloc"))]
    pub fn send_response_admitted(&self, response: ResponseOwned) -> Result<(), SendWireError> {
        // §5.21 routing-namespace — the reply EGRESS seam. Query replies flush
        // through this dedicated `dispatch_response` path, which bypasses BOTH
        // the `send_network_message` floor AND the unicast `Tp` send arm, so the
        // `Namespace` decorator must hook the local-origin reply HERE too (above
        // the forwarder floor) — otherwise a namespaced query's reply ships
        // un-prefixed and the querier's ingress strip drops it. zenoh decorates
        // `send_response` likewise (`net/routing/namespace.rs:106-109`).
        #[cfg(feature = "routing-namespace")]
        let mut response = response;
        #[cfg(feature = "routing-namespace")]
        self.fact_namespace_egress(|slot| {
            if let Some(ns) = slot.as_ref() {
                let _ = crate::namespace::apply_egress_response(ns, &mut response);
            }
        });
        self.dispatch_response(response, /*reliable=*/ true)
    }

    /// R284 — encode + dispatch a session-layer `Close` frame
    /// (`T_MID_CLOSE`, body carries the single-byte reason discriminator).
    /// R311y839 — `_Z_FLAG_T_CLOSE_S` is no longer implied by this method:
    /// it is derived per emit from the link set, so this frame is a
    /// whole-session close only when THIS link is the whole session. See
    /// `close_scope_is_session`.
    /// Rust-side counterpart of the Lua-bound
    /// `send_close_frame_with_reason` action, taking `reason`
    /// explicitly rather than reading it from the link
    /// ([`Self::close_reason`]) — the caller is outside the scxml FSM
    /// and the link's slot would not have been pre-set by
    /// `set_close_reason_*` actions.
    ///
    /// Use case: signal-cancellation paths (SIGTERM / SIGINT) that
    /// exit `drive_session_until_terminal` without driving the FSM
    /// through its normal `Closing` state. Calling this primitive
    /// from such a path lets the peer observe an explicit graceful
    /// `Close` frame before the connection EOF, matching the
    /// zenoh-pico `_z_send_close` shape rather than a bare TCP RST.
    /// Mirrors `vendor/zenoh-pico/src/transport/unicast/transport.c`
    /// graceful-close path.
    ///
    /// Bumps `ActionTrace::send_close_frame_with_reason` for trace
    /// symmetry with the Lua-bound action — tests counting Close
    /// emits across script + Rust paths see the unified count.
    ///
    /// Independent of FSM state: this is a wire-side primitive that
    /// emits regardless of [`Self::is_established`]. A caller wanting
    /// state-conditional emit (e.g. only after Established) should
    /// gate at its own layer.
    ///
    /// R311g signature-stability retrofit — method signature stays
    /// `pub fn send_close_with_reason(&self, reason: CloseReason)`
    /// across feature states; only the body branches on `codec-close`.
    /// Consumers (e.g. `wz-ap-demo`'s typestate teardown) call this
    /// unconditionally without mirroring a `codec-close` feature in
    /// their own manifest. When the feature is off the body silently
    /// no-ops; the peer observes an abrupt link drop (TCP RST / EOF)
    /// instead of the MID 0x03 + reason byte, which is the documented
    /// minus-codec-close contract. This pattern is the textbook fix for
    /// the R311c regression that deleted the method signature behind
    /// `#[cfg(feature = "codec-close")]` and forced ap-demo to carry a
    /// consumer-side cfg mirror; future codec gates (R311h..R311l)
    /// follow the same body-cfg + stable-signature shape.
    pub fn send_close_with_reason(&self, reason: CloseReason) {
        #[cfg(feature = "codec-close")]
        {
            // R311jp — transport-message order parity (zenoh-pico tx.c
            // `_z_transport_tx_send_t_msg_inner` flushes an active batch
            // before encoding any t_msg): drain the open batch frame so
            // CLOSE never overtakes already-batched data frames on the
            // wire. Any future unicast t_msg sender (e.g. a KeepAlive
            // worker emit) must take the same pre-drain.
            #[cfg(feature = "transport-batching")]
            self.flush_open_batch();
            self.write_close_on_this_link(reason as u8);
        }
        #[cfg(not(feature = "codec-close"))]
        let _ = reason;
    }

    /// Tell this link's peer, from outside the session machine, that the link ends: its Close of
    /// `reason` goes behind everything staged ([`Self::send_close_with_reason`]), and no data
    /// frame opens on the link after it (its send gate closes, as the machine's `release_link`
    /// closes it). The link writes it as it writes what it owes; whoever ends the link drains it
    /// ([`Self::end_link`] for this link alone). A link whose session says nothing at its end
    /// ([`TxQueueConf::tells_its_end`]) is handed no Close, and what is staged leaves all the
    /// same. A link whose gate is closed already was told, by this or by the machine's own close,
    /// or was lost: it is told nothing again.
    // Out of line: two callers, each made again for every link set, share this one copy.
    #[inline(never)]
    pub fn tell_link_end(&self, reason: CloseReason) {
        if !self.link.tx.transport_available.is_open() {
            return;
        }
        // What is staged leaves ahead of the end whether a Close follows it or not, as the Close's
        // own send drains it first (`Self::send_close_with_reason`).
        #[cfg(feature = "transport-batching")]
        self.flush_open_batch();
        #[cfg(feature = "codec-close")]
        if self.params.tx_queue.tells_its_end {
            self.write_close_on_this_link(reason as u8);
        }
        #[cfg(not(feature = "codec-close"))]
        let _ = reason;
        self.link.tx.transport_available.close();
    }

    /// End this link from outside the session machine as the machine's own close ends it: the
    /// peer is told ([`Self::tell_link_end`]), and the link then writes what it holds and ends its
    /// stream behind it ([`BoxedLinkDriver::close_blocking`], carried as the machine's close
    /// intent is, [`Self::carry_link_intents`]). Upstream's link drains its pipeline onto the wire
    /// before it goes (`io/zenoh-transport/src/unicast/universal/link.rs` @
    /// `// Drain the transmission pipeline and write remaining bytes on the wire`).
    pub fn end_link(&self, reason: CloseReason) {
        self.tell_link_end(reason);
        self.link
            .intents
            .record(crate::link_intent::LinkIntent::Close);
        self.carry_link_intents();
    }

    /// R311kx — emit one KeepAlive transport message (the bare MID 0x04
    /// header, zenoh-pico `_zp_unicast_send_keep_alive` /
    /// `_z_t_msg_make_keep_alive`). The wire primitive behind the
    /// keepalive TX cadence ([`crate::drive::check_keepalive_deadline`]);
    /// The emit marks the line as spoken like any frame; the judge that sent
    /// it clears that mark, so a keepalive never holds back the next one.
    ///
    /// R311jp — transport-message order parity (zenoh-pico tx.c
    /// `_z_transport_tx_send_t_msg_inner` flushes an active batch before
    /// encoding any t_msg): drain the open batch frame first so the
    /// KeepAlive never overtakes already-batched data frames on the wire
    /// — the exact future sender the [`Self::send_close_with_reason`]
    /// pre-drain comment named.
    ///
    /// Like the CLOSE primitive, this is wire-side and FSM-state-blind;
    /// the Established/teardown gating lives in the checker
    /// (`check_keepalive_deadline` consults the link's armed keepalive
    /// worker + `transport_available`). R311g signature-stability — the method
    /// exists across feature states; minus `transport-keepalive` the
    /// body silently no-ops (the FSM cannot enter the keepalive cadence
    /// there, per the `start_keepalive_worker` gate).
    pub fn send_keep_alive(&self) -> Result<(), SendWireError> {
        #[cfg(feature = "transport-keepalive")]
        {
            #[cfg(feature = "transport-batching")]
            self.flush_open_batch();
            self.send_keep_alive_apart(crate::reliability::Reliability::Reliable)
        }
        #[cfg(not(feature = "transport-keepalive"))]
        {
            Ok(())
        }
    }

    /// Whether a KeepAlive whose tick ended while the link had no room for it is still owed
    /// ([`Self::send_owed_keep_alive`]).
    #[cfg(feature = "transport-keepalive")]
    pub fn owes_keep_alive(&self) -> bool {
        crate::runtime_cell::FlagCell::load(&self.link.tx.keep_alive_owed, Ordering::Relaxed)
    }

    /// The KeepAlive a tick owes since its link had no room for it, at the link's next turn:
    /// none where the line spoke since, the frames that filled the link answering it as the batch
    /// upstream's tx task writes resets its keep-alive tracker
    /// (`io/zenoh-transport/src/unicast/universal/link.rs` @ `keep_alive_tracker.reset();`),
    /// and sent otherwise, upstream's KeepAlive being awaited on its link until it is written,
    /// never dropped (same file, @ `let n = link.send(&message, Some(Priority::Control)).await?;`).
    /// Whether it was sent now; one the link has still no room for stays owed.
    #[cfg(feature = "transport-keepalive")]
    pub fn send_owed_keep_alive(&self) -> bool {
        if !self.owes_keep_alive() {
            return false;
        }
        let line = &self.link.tx.transmitted;
        let sent = if line.spoke() {
            None
        } else {
            let sent = self.send_keep_alive();
            // The KeepAlive's own hand-over is no speech in the tick, as where a tick ends.
            line.clear();
            Some(sent)
        };
        crate::runtime_cell::FlagCell::store(
            &self.link.tx.keep_alive_owed,
            sent == Some(Err(SendWireError::NoRoom)),
            Ordering::Relaxed,
        );
        sent == Some(Ok(()))
    }

    /// [`Self::send_keep_alive`] for the carriage that frames of `class` leave by, on a link
    /// that carries that class apart (`BoxedLinkDriver::carries_apart`): upstream's companion
    /// link writes its own KeepAlive when its own tracker runs out
    /// (`io/zenoh-transport/src/unicast/universal/link.rs` @
    /// `let message: TransportMessage = KeepAlive.into();`), whatever its main link carries.
    /// The open batches are not drained first: the keepalive carries no sequence number, and
    /// the frames it may pass are the other carriage's or the companion's own best-effort ones.
    ///
    /// The one write of a KeepAlive: [`Self::send_keep_alive`] is this for the reliable carriage
    /// after the open batches are drained, as zenoh-pico's one transport-message send drains
    /// them (`_z_transport_tx_send_t_msg_inner`).
    #[cfg(feature = "transport-keepalive")]
    pub(crate) fn send_keep_alive_apart(
        &self,
        class: crate::reliability::Reliability,
    ) -> Result<(), SendWireError> {
        self.note_action(|t| t.send_keep_alive = t.send_keep_alive.saturating_add(1));
        let bytes = crate::handshake_encode::encode_keep_alive();
        // R311y205 (transport-multilink) — a keepalive is PER-LINK: it must ride the physical
        // link this drive loop monitors (so that it is that link's line that speaks and its
        // peer's lease stays fresh), not the reliability-routed data link. R2919 — at
        // `Priority::Control`, ahead of any queued data, as zenoh's tx task writes its
        // keepalive. And not queued behind the data in a lane either: the keepalive is the one
        // frame whose lateness costs the peer its lease, so it takes the link's urgent path
        // ([`BoxedLinkDriver::send_urgent`]).
        if self
            .route()
            .send_unframed(&bytes, crate::transport_tx::Unframed::KeepAlive(class))
        {
            Ok(())
        } else if self.link.tx.transport_available.is_open() {
            // A link that is up refuses a KeepAlive only for want of room.
            Err(SendWireError::NoRoom)
        } else {
            Err(SendWireError::TransportUnavailable)
        }
    }

    /// A4 — record one declaration for replay and send it, as ONE step: `entry` goes at the end of
    /// the declaration cache, the cache says whether the peer is to be told now, and `emit` runs
    /// only if so. Every live declaration goes through here, so the rule for a declaration made
    /// while a paced replay is walking the cache is stated in one place: the replay will reach the
    /// entry, in order, after everything it depends on, so `emit` does NOT run and the call returns
    /// `Ok(())`.
    ///
    /// pico's `_z_cache_declaration` runs only on `_Z_RES_OK` from `_z_send_n_msg`
    /// (`src/net/primitives.c:56-60`), and so does this: when `emit` fails the entry is removed
    /// again and the error returned, so a rejected declaration caches nothing.
    ///
    /// With no replay running, which is always so when pacing is off, the cache is the plain list it
    /// was and this sends the same frame as the emit alone.
    ///
    /// Private: each kind of declaration has a method of its own ([`Self::declare_subscriber_recorded`]
    /// and its siblings) that builds the entry, so a call site cannot record one kind and send
    /// another, and whose signature does not change with the features of the build.
    #[cfg(feature = "session-reconnect")]
    fn record_and_send<E: From<SendWireError>>(
        &self,
        entry: CachedDeclaration,
        emit: impl FnOnce() -> Result<(), E>,
    ) -> Result<(), E> {
        let probe = entry.clone();
        match R::with_own_lock(&self.declaration_cache, |cache| cache.record(entry)) {
            Insertion::Owed => Ok(()),
            Insertion::EmitNow => {
                // The retractions owed go first, so a key declared again after its retraction is
                // told after it; one its link has still no room for leaves no room for this one.
                let sent = self
                    .send_owed_retractions()
                    .map_err(E::from)
                    .and_then(|()| emit());
                if sent.is_err() {
                    let _ = R::with_own_lock(&self.declaration_cache, |cache| {
                        cache.retract(|held| *held == probe)
                    });
                } else if let Some(interest_id) = Self::final_expected_for(&probe) {
                    self.note_interest_sent(interest_id);
                }
                sent
            }
        }
    }

    /// The id of the interest `entry` is, when the peer answers it with a final: an interest that
    /// asks for what exists NOW. A liveliness subscriber with `history`, a one-shot liveliness get
    /// and a matching interest with `current` are answered; one that asks only for what is declared
    /// LATER has no final to wait for, and a declaration is not an interest at all.
    #[cfg(feature = "session-reconnect")]
    fn final_expected_for(entry: &CachedDeclaration) -> Option<u64> {
        match entry {
            CachedDeclaration::LivelinessSubscriberInterest {
                interest_id,
                history: true,
                ..
            }
            | CachedDeclaration::LivelinessGetInterest { interest_id, .. }
            | CachedDeclaration::MatchingInterest {
                interest_id,
                current: true,
                ..
            } => Some(*interest_id),
            _ => None,
        }
    }

    /// Note that an interest answered by a final was just sent: [`Self::declarations_synced`]
    /// waits for the final from now.
    #[cfg(feature = "session-reconnect")]
    fn note_interest_sent(&self, interest_id: u64) {
        let now = self.clock.now_monotonic_ms();
        R::with_own_lock(&self.declaration_sync, |sync| {
            sync.interest_sent(interest_id, now)
        });
    }

    /// A4 — remove the first cache entry `pred` matches and send its retraction, as ONE step:
    /// `emit` runs only if the cache says the peer holds the entry. A retraction of an entry a paced
    /// replay has not yet reached sends nothing, and returns `None`, because the peer never learned
    /// of it; otherwise it returns what the send came to.
    ///
    /// The entry is kept, owed, until a send of its retraction is taken: one its link has no room
    /// for (`SendWireError::NoRoom`) is answered as refused and stays owed, and the session sends
    /// it once its link has room ([`Self::send_owed_retractions`]), so a retraction is never lost
    /// for want of room. Retractions reach the peer in the order their entries went: one made
    /// while another is owed goes behind it, and so does one asked again while it is owed.
    ///
    /// First-match (not retain-all) mirrors pico's `_z_network_message_slist_drop_first_filter` in
    /// `_z_prune_declaration`: one undeclare retracts one declare, so re-declared ids keep their
    /// later entries. An entry that is not cached is retracted all the same, as it always was.
    ///
    /// Private for the reason [`Self::record_and_send`] is: the per-kind methods
    /// ([`Self::retract_subscriber_recorded`] and its siblings) name the entry.
    #[cfg(feature = "session-reconnect")]
    fn retract_and_send(
        &self,
        pred: impl Fn(&CachedDeclaration) -> bool,
        names_key: bool,
        emit: impl FnOnce() -> Result<(), SendWireError>,
    ) -> Option<Result<(), SendWireError>> {
        match R::with_own_lock(&self.declaration_cache, |cache| {
            cache.retract_owing(pred, names_key)
        }) {
            Retraction::Silent => None,
            Retraction::Unrecorded => Some(emit()),
            Retraction::Send(entry) => {
                let sent = emit();
                R::with_own_lock(&self.declaration_cache, |cache| {
                    cache.retraction_sent(&entry, sent == Err(SendWireError::NoRoom))
                });
                // What was owed behind it goes after it.
                Some(sent.and_then(|()| self.send_owed_retractions()))
            }
            Retraction::Behind => Some(self.send_owed_retractions()),
        }
    }

    /// Send the retractions the session owes its peer, in the order their entries went, each
    /// rebuilt from its entry as the replay rebuilds a declaration: those a send of the caller's
    /// own found no room for ([`Self::retract_subscriber_recorded`] and its siblings). One the
    /// link has still no room for stays owed, and so do those after it, and the answer is
    /// `SendWireError::NoRoom`; one refused otherwise (the link gone, whose next peer holds
    /// nothing) is owed no more. A retraction another send has on its way is that send's, and the
    /// answer is `Ok`. Run by the keep-alive's turn (`drive::check_keepalive_deadline`) and
    /// before each declaration and retraction the session sends.
    ///
    /// Signature-stable: `Ok` with nothing sent without `session-reconnect`, where no
    /// declaration is kept.
    #[cfg(feature = "alloc")]
    pub fn send_owed_retractions(&self) -> Result<(), SendWireError> {
        #[cfg(feature = "session-reconnect")]
        {
            while let Some((entry, names_key)) =
                R::with_own_lock(&self.declaration_cache, |cache| cache.next_owed())
            {
                let sent = self.send_retraction_of(&entry, names_key);
                let refused_for_room = sent == Err(SendWireError::NoRoom);
                R::with_own_lock(&self.declaration_cache, |cache| {
                    cache.retraction_sent(&entry, refused_for_room)
                });
                if refused_for_room {
                    return sent;
                }
            }
            Ok(())
        }
        #[cfg(not(feature = "session-reconnect"))]
        {
            Ok(())
        }
    }

    /// The retraction of `entry`, built from it as [`Self::replay_one_entry`] builds its
    /// declaration, naming the entry's key as well as its id where `names_key`, and sent. A kind
    /// the build does not retract sends nothing: no retraction of it is ever owed.
    #[cfg(feature = "session-reconnect")]
    fn send_retraction_of(
        &self,
        entry: &CachedDeclaration,
        names_key: bool,
    ) -> Result<(), SendWireError> {
        match entry {
            CachedDeclaration::Keyexpr { mapping_id, .. } => {
                #[cfg(all(feature = "declare-keyexpr", feature = "declare-undeclare"))]
                {
                    let _ = names_key;
                    self.dispatch_declare(
                        build_undeclare_kexpr(self.declare_form(), *mapping_id),
                        /*reliable=*/ true,
                    )
                }
                #[cfg(not(all(feature = "declare-keyexpr", feature = "declare-undeclare")))]
                {
                    let _ = (mapping_id, names_key);
                    Ok(())
                }
            }
            CachedDeclaration::Subscriber {
                subscriber_id,
                mapping_id,
                suffix,
            } => {
                #[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
                {
                    let form = self.declare_form();
                    let declare = if names_key {
                        build_undeclare_subscriber_on_wire(
                            form,
                            *subscriber_id,
                            *mapping_id,
                            suffix.as_deref().unwrap_or_default(),
                        )
                        .unwrap_or_else(|_| build_undeclare_subscriber(form, *subscriber_id))
                    } else {
                        build_undeclare_subscriber(form, *subscriber_id)
                    };
                    self.dispatch_declare(declare, /*reliable=*/ true)
                }
                #[cfg(not(all(feature = "declare-subscriber", feature = "declare-undeclare")))]
                {
                    let _ = (subscriber_id, mapping_id, suffix, names_key);
                    Ok(())
                }
            }
            CachedDeclaration::Queryable {
                queryable_id,
                mapping_id,
                suffix,
                ..
            } => {
                #[cfg(all(feature = "declare-queryable", feature = "declare-undeclare"))]
                {
                    let form = self.declare_form();
                    let declare = if names_key {
                        build_undeclare_queryable_on_wire(
                            form,
                            *queryable_id,
                            *mapping_id,
                            suffix.as_deref().unwrap_or_default(),
                        )
                        .unwrap_or_else(|_| build_undeclare_queryable(form, *queryable_id))
                    } else {
                        build_undeclare_queryable(form, *queryable_id)
                    };
                    // Decorated as the live retraction of a queryable is.
                    #[cfg(feature = "routing-namespace")]
                    let Ok(declare) = self.namespace_egress_declare(declare) else {
                        return Ok(());
                    };
                    self.dispatch_declare(declare, /*reliable=*/ true)
                }
                #[cfg(not(all(feature = "declare-queryable", feature = "declare-undeclare")))]
                {
                    let _ = (queryable_id, mapping_id, suffix, names_key);
                    Ok(())
                }
            }
            CachedDeclaration::Token {
                token_id,
                mapping_id,
                suffix,
            } => {
                #[cfg(all(feature = "declare-token", feature = "declare-undeclare"))]
                {
                    let form = self.declare_form();
                    let declare = if names_key {
                        build_undeclare_token_on_wire(
                            form,
                            *token_id,
                            *mapping_id,
                            suffix.as_deref().unwrap_or_default(),
                        )
                        .unwrap_or_else(|_| build_undeclare_token(form, *token_id))
                    } else {
                        build_undeclare_token(form, *token_id)
                    };
                    self.dispatch_declare(declare, /*reliable=*/ true)
                }
                #[cfg(not(all(feature = "declare-token", feature = "declare-undeclare")))]
                {
                    let _ = (token_id, mapping_id, suffix, names_key);
                    Ok(())
                }
            }
            CachedDeclaration::LivelinessSubscriberInterest { interest_id, .. }
            | CachedDeclaration::LivelinessGetInterest { interest_id, .. }
            | CachedDeclaration::MatchingInterest { interest_id, .. } => {
                let _ = names_key;
                #[cfg(feature = "declare-interest")]
                {
                    self.dispatch_interest(
                        build_interest_final(*interest_id),
                        /*reliable=*/ true,
                    )
                }
                #[cfg(not(feature = "declare-interest"))]
                {
                    let _ = interest_id;
                    Ok(())
                }
            }
        }
    }

    /// A4 — remove the key expression `mapping_id` from the replay cache and send its retraction, as
    /// one step (`retract_and_send`): `emit` runs unless a paced replay had not yet reached
    /// the entry, in which case the peer never learned of it and the answer is `None`. Otherwise
    /// it is `Some` of what the send came to, and a retraction refused for want of room is owed and
    /// sent by the session once its link has room (`send_owed_retractions`, `alloc`).
    /// Signature-stable: without `session-reconnect` there is no cache and this is `Some(emit())`.
    pub fn retract_keyexpr_recorded(
        &self,
        mapping_id: crate::wire_id::ExprId,
        emit: impl FnOnce() -> Result<(), SendWireError>,
    ) -> Option<Result<(), SendWireError>> {
        #[cfg(feature = "session-reconnect")]
        {
            self.retract_and_send(
                |entry| {
                    matches!(entry, CachedDeclaration::Keyexpr { mapping_id: m, .. } if *m == mapping_id)
                },
                false,
                emit,
            )
        }
        #[cfg(not(feature = "session-reconnect"))]
        {
            let _ = mapping_id;
            Some(emit())
        }
    }

    /// [`Self::retract_keyexpr_recorded`] for the subscriber `subscriber_id`, whose retraction
    /// names its key as well as its id where `names_key`, as a send of it owed does too.
    pub fn retract_subscriber_recorded(
        &self,
        subscriber_id: u64,
        names_key: bool,
        emit: impl FnOnce() -> Result<(), SendWireError>,
    ) -> Option<Result<(), SendWireError>> {
        #[cfg(feature = "session-reconnect")]
        {
            self.retract_and_send(
                |entry| {
                    matches!(entry, CachedDeclaration::Subscriber { subscriber_id: s, .. } if *s == subscriber_id)
                },
                names_key,
                emit,
            )
        }
        #[cfg(not(feature = "session-reconnect"))]
        {
            let _ = (subscriber_id, names_key);
            Some(emit())
        }
    }

    /// [`Self::retract_subscriber_recorded`] for the queryable `queryable_id`.
    pub fn retract_queryable_recorded(
        &self,
        queryable_id: u64,
        names_key: bool,
        emit: impl FnOnce() -> Result<(), SendWireError>,
    ) -> Option<Result<(), SendWireError>> {
        #[cfg(feature = "session-reconnect")]
        {
            self.retract_and_send(
                |entry| {
                    matches!(entry, CachedDeclaration::Queryable { queryable_id: q, .. } if *q == queryable_id)
                },
                names_key,
                emit,
            )
        }
        #[cfg(not(feature = "session-reconnect"))]
        {
            let _ = (queryable_id, names_key);
            Some(emit())
        }
    }

    /// [`Self::retract_subscriber_recorded`] for the liveliness token `token_id`.
    pub fn retract_token_recorded(
        &self,
        token_id: u64,
        names_key: bool,
        emit: impl FnOnce() -> Result<(), SendWireError>,
    ) -> Option<Result<(), SendWireError>> {
        #[cfg(feature = "session-reconnect")]
        {
            self.retract_and_send(
                |entry| {
                    matches!(entry, CachedDeclaration::Token { token_id: t, .. } if *t == token_id)
                },
                names_key,
                emit,
            )
        }
        #[cfg(not(feature = "session-reconnect"))]
        {
            let _ = (token_id, names_key);
            Some(emit())
        }
    }

    /// [`Self::retract_keyexpr_recorded`] for the interest `interest_id`, whichever plane recorded
    /// it: pico's interest prune filter matches any cached interest by id.
    pub fn retract_interest_recorded(
        &self,
        interest_id: u64,
        emit: impl FnOnce() -> Result<(), SendWireError>,
    ) -> Option<Result<(), SendWireError>> {
        #[cfg(feature = "session-reconnect")]
        {
            // The interest is withdrawn, so no answer is owed to it whichever the cache says
            // about telling the peer.
            R::with_own_lock(&self.declaration_sync, |sync| sync.forget(interest_id));
            self.retract_and_send(
                |entry| entry.interest_id() == Some(interest_id),
                false,
                emit,
            )
        }
        #[cfg(not(feature = "session-reconnect"))]
        {
            let _ = interest_id;
            Some(emit())
        }
    }

    /// F3 — terminated-get prune: drop exactly the
    /// `LivelinessGetInterest` cache entry for `interest_id`
    /// (variant-precise — fresh-allocated ids cannot collide across
    /// kinds, but the filter encodes the intent: a live subscriber
    /// Interest must never be collateral). The requester emits no
    /// interest-FINAL for a one-shot get, so this drain — fed by the
    /// registry's staged DeclFinal / timeout terminations through the
    /// observer's `dispatch` / `prune_ended_gets` and the sweep tickers — is the
    /// entry's ONLY prune (zenoh-pico keeps the stale entry and replays
    /// it on reconnect; wz closes the leak). The `ResponseSink` trait
    /// method delegates here (inherent-twin shape). No-op without
    /// `session-reconnect` (no cache exists) per R311g1
    /// signature-stability.
    #[cfg(feature = "liveliness-get")]
    pub fn prune_liveliness_get_interest(&self, interest_id: u64) {
        // Nothing is sent whichever the answer: the requester emits no interest-FINAL for a
        // one-shot get. The cache still says it, so a running replay's cursor stays in step, and
        // the get that ended is not waited for.
        #[cfg(feature = "session-reconnect")]
        R::with_own_lock(&self.declaration_sync, |sync| sync.forget(interest_id));
        #[cfg(feature = "session-reconnect")]
        let _ = R::with_own_lock(&self.declaration_cache, |cache| {
            cache.retract(|entry| {
                matches!(
                    entry,
                    CachedDeclaration::LivelinessGetInterest { interest_id: id, .. }
                        if *id == interest_id
                )
            })
        });
        #[cfg(not(feature = "session-reconnect"))]
        let _ = interest_id;
    }

    /// A4 — snapshot of the declaration cache, in recorded (replay)
    /// order. Test/diagnostic surface; the replay itself goes through
    /// [`Self::replay_declarations`].
    ///
    /// R311g1 — signature-stability: always present on the heap profile; returns
    /// the empty vec when `session-reconnect` is off (no cache storage exists).
    /// A session in a slot has no reconnect supervisor and no such surface.
    #[cfg(feature = "alloc")]
    pub fn declaration_cache_snapshot(&self) -> Vec<CachedDeclaration> {
        #[cfg(feature = "session-reconnect")]
        {
            R::with_own_lock(&self.declaration_cache, |cache| cache.entries().to_vec())
        }
        #[cfg(not(feature = "session-reconnect"))]
        {
            Vec::new()
        }
    }

    /// A4 — reset the handshake-scoped half of the bundle so a fresh
    /// open-handshake can run over a replacement link. The wz mirror of
    /// pico's reopen creating a NEW `_z_transport_t` while
    /// `_z_session_t` survives (`_z_client_reopen_task_fn` re-running
    /// `_z_open`): wz's per-transport state lives on this bundle, so it
    /// is cleared field-by-field instead of being dropped wholesale.
    ///
    /// Cleared (per-transport): `inbound_cookie`,
    /// `inbound_opensyn_cookie`, `last_inbound_at`,
    /// `established_at` and the [`EstablishPhase`] (so [`Self::is_established`] reads `false` until
    /// the re-handshake completes), the armed keepalive worker and lease
    /// monitor, the staged close reason, `inbound_peer_zid`,
    /// `inbound_peer_init_caps`, the RX SN gate (`rx_sn`, re-seeded by
    /// the reopen handshake's OpenSyn/OpenAck), the open batching window
    /// (`transport-batching`), and the frame numbers of `tx` (re-seeded to
    /// `params.initial_sn`, the value the re-handshake's OpenSyn
    /// announces — pico mints a fresh random initial SN per `_z_open`;
    /// wz reuses the params seed, equivalent because the peer adopts
    /// whatever the OpenSyn carries).
    ///
    /// Preserved (session-scoped): the declaration cache (the replay
    /// source), `own_keyexprs`, every `next_outbound_*` id
    /// allocator (handles hold issued ids across the reconnect), the
    /// ext-chain staging slots (outbound configuration, not peer
    /// state), and the action trace (cumulative diagnostics).
    ///
    /// R311g1 — signature-stability: silent no-op when
    /// `session-reconnect` is off.
    pub fn reset_for_reopen(&self) {
        #[cfg(feature = "session-reconnect")]
        {
            // R311y211 — reconnect×multilink coherence guard (replaces the y205
            // `transport-multilink` × `session-reconnect` compile_error). This
            // makes `reset_for_reopen` a TOTAL function — safe to call in ANY
            // link-set state: when a survivor link is live the CORRECT action is
            // to PRESERVE it (skip the shared-core reset), because zeroing the
            // shared `rx_sn` / frame numbers of `tx` would corrupt the survivor's
            // per-channel SN gate mid-stream (the exact hazard the XOR named).
            // It is not a bug to assert away: preserving a live survivor is the
            // right output for that input. Production reaches this skip arm only
            // as a safety net — a partial loss survives via `del_link` (SN
            // intact, no reset), and a whole-collapse is a fresh-core rebuild
            // (the accept loop drops the aggregate at `remaining == 0`, so the
            // next dial is a fresh primary); the single-link `ReconnectingSession`
            // supervisor runs on an EMPTY link set (`link_count == 0`), so the
            // guard is transparent to it. The coexistence unit test drives this
            // arm directly (`reset_for_reopen_preserves_shared_sn_while_a_link_
            // is_live`). The `live_link_count()` read is lock-atomic per call.
            #[cfg(feature = "transport-multilink")]
            if self.live_link_count() > 0 {
                return;
            }
            // F2 — close the data-send gate for the whole re-dial +
            // re-handshake window (release_link already closed it when the
            // FSM saw the loss; this also covers a reset without a prior
            // terminal). record_established_at re-opens it.
            self.link.tx.transport_available.close();
            // The send limits were settled from the capabilities cleared below: withdrawn with
            // them, behind the closed gate, until the next establishment settles them anew.
            #[cfg(wz_data_send)]
            self.link.tx_limits.unsettle();
            // The next peer has been asked for nothing: the answers owed by the last are not
            // owed to it, and the replay asks again, noting each interest as it does.
            R::with_own_lock(&self.declaration_sync, |sync| sync.clear());
            // What the closed transport's handshake learned of its peer, cleared under one
            // hold of the facts.
            self.with_facts(|f| {
                f.handshake.inbound_cookie = None;
                #[cfg(feature = "session-unicast-accept")]
                {
                    f.handshake.inbound_opensyn_cookie = None;
                }
                // R2782 — a reopen awaits no OpenAck until its own OpenSyn is out;
                // one left standing would admit a stray OpenAck into the new
                // handshake.
                f.handshake.awaiting_open_ack = false;
                f.handshake.inbound_peer_zid = None;
                f.handshake.remote_peer_zid = None;
                f.handshake.peer_whatami = None;
                #[cfg(all(feature = "link-settings", feature = "session-unicast-accept"))]
                {
                    f.handshake.answered_node = None;
                }
                // R2774 — the peer's region is the PEER's, as `peer_whatami` is:
                // upstream builds its region state `None` on every link. R2780 —
                // that clear is `return_to_offer` below: the region joined the
                // cookie's group, whose one writer puts back the offer, and the offer
                // holds no peer's region. A second write here would be a second writer.
                self.write_peer_init_caps(&mut f.handshake.inbound_peer_init_caps, None);
                // R2566 — the authenticated principal is HANDSHAKE-scoped and must
                // not survive into the re-dial window. The `auth` dispatch itself
                // persists here (its methods keep their configured credentials), so
                // an identity cached beside the method would outlive the handshake
                // that earned it; this slot is cleared with the rest of the
                // per-handshake state, which is the reason it lives out here.
                #[cfg(feature = "session-extauth")]
                {
                    f.peer_auth_id = None;
                }
                // R311ke — the RX SN gate is handshake-scoped: the reopen
                // handshake's OpenSyn/OpenAck re-seeds both channels. Its words are cleared here,
                // beside the capabilities whose ring they judge on.
                self.peer.gates().clear();
                // And the fragment rule the seed wrote: none until the reopen's Open is admitted.
                self.peer.read_chains_at(crate::extpatch::NO_PATCH);
                // §5.21 routing-namespace — the per-session INGRESS correlation is
                // handshake-scoped too: on reopen the remote re-handshakes with EMPTY
                // declaration tables + a RESTARTED id space, so a stale blocked-id
                // from before the reopen would swallow a re-declared entity's id-only
                // Undeclare* after it (the unicast twin of the multicast re-JOIN gap
                // the R311y107b session review found). Reset the correlation in place;
                // the namespace PREFIX is preserved (it is this node's config, not
                // peer state). No-op when no namespace is installed.
                #[cfg(feature = "routing-namespace")]
                if let Some(ing) = f.namespace_ingress.as_mut() {
                    ing.reset();
                }
            });
            #[cfg(wz_held_answer)]
            self.release_handshake_answer();
            // The liveness duties belong to the transport that was
            // established: the replacement link's Established entry starts
            // its own, and none runs over the re-dial window.
            #[cfg(feature = "transport-keepalive")]
            self.link
                .keepalive_armed
                .store(false, core::sync::atomic::Ordering::SeqCst);
            self.link
                .lease_armed
                .store(false, core::sync::atomic::Ordering::SeqCst);
            // The stamps are the closed transport's: the replacement starts with no
            // establishment, nothing received and no TX history (pico's fresh transport
            // initializes `_transmitted = 0`, unicast/transport.c:65). Cleared after the duties
            // that read them are lowered (`StampWords`). One move counted for the duties and the
            // stamps, after every write of them, as each setter counts its own.
            self.link.stamps.clear();
            self.link.set_establish_phase(EstablishPhase::Before);
            self.link.rearm();
            // The replacement's handshake is written bare, and its establishment settles the
            // compression anew from what that handshake negotiates.
            #[cfg(feature = "transport-compression")]
            self.link.tx.settle_compression(false);
            // The close reason is the closed transport's; the replacement
            // has staged none.
            self.link.set_close_reason(None);
            // A transport the peer deleted is the closed transport's, as its
            // close reason is: the replacement starts with none to take.
            #[cfg(feature = "transport-multilink")]
            {
                R::with_mutex_mut(&self.link.transport_deletion_taken, |taken| *taken = false);
                self.core.out_of_band.take(|s| s.transport_deleted = false);
            }
            // R2774 — the negotiated capabilities are handshake-scoped too,
            // and they were the ones left standing: every merge on them moves
            // one way, so the last link's outcome became the next link's
            // offer and each reconnect could only lose capability. The next
            // handshake starts from what this node OFFERS.
            self.return_to_offer();
            // The next peer has sent none of its initial declarations yet.
            self.peer_declarations_final
                .store(false, core::sync::atomic::Ordering::Release);
            // Why the closed transport's link ended is the closed transport's: the replacement's
            // next end is told anew.
            self.end_cause.store(0, Ordering::Release);
            #[cfg(feature = "transport-closed-whole")]
            self.closed_whole.store(false, Ordering::Release);
            #[cfg(feature = "declaration-sync-watch")]
            self.peer_declaration_progress_ms
                .store(u64::MAX, core::sync::atomic::Ordering::Release);
            #[cfg(feature = "alloc")]
            self.peer_sync_bits
                .store(0, core::sync::atomic::Ordering::Release);
            // ARCHITECTURE section 9.1 -- a frame open in a lent slot is given
            // back to its lender before the reset forgets it.
            #[cfg(all(feature = "transport-batching", feature = "transport-tx-lend"))]
            self.abort_lent_batches();
            self.tx.reset(self.params.initial_sn);
        }
    }

    /// A4 — re-emit every cached declaration, in recorded order, onto
    /// the (replacement) link. pico `_z_client_reopen_task_fn`'s
    /// declaration-cache walk (`src/net/session.c:255-270`): after the
    /// re-handshake reaches Established, the peer's declaration tables
    /// are empty, so the recorded `Declare` / `Interest` emits are
    /// replayed to rebuild them. Recorded order matters — an aliased
    /// declare replays after the `DeclKexpr` that registered its
    /// `mapping_id`.
    ///
    /// Re-runs the same builders as the original emits and routes
    /// through the same `dispatch_declare` / `dispatch_interest`
    /// chokepoint (fresh frame SN per R311jq — pico re-sends the cached
    /// *network* message through `_z_send_n_msg`, which also mints a
    /// fresh transport SN). Deliberately does NOT re-run the caching
    /// hooks (the entries are already cached) nor the R300 outbound
    /// gates / mapping-table insert (both ran at original declare time;
    /// the mapping table survives [`Self::reset_for_reopen`]).
    ///
    /// Returns the number of replayed entries. `Err` wraps a builder
    /// reject — an invariant breach for arguments that already built
    /// once (see [`ReplayDeclarationsError`]).
    ///
    /// R311g1 — signature-stability: `Err(FeatureDisabled)` when
    /// `session-reconnect` is off. Heap profile only, as the snapshot above.
    #[cfg(feature = "alloc")]
    pub fn replay_declarations(&self) -> Result<usize, ReplayDeclarationsError> {
        #[cfg(feature = "session-reconnect")]
        {
            // One call is the whole replay, so a paced one that was running has nothing left to
            // be: the peer this tells is a new one and holds none of it.
            let snapshot = R::with_own_lock(&self.declaration_cache, |cache| {
                cache.abandon_replay();
                cache.entries().to_vec()
            });
            let count = snapshot.len();
            for entry in snapshot {
                self.replay_one(entry)?;
            }
            Ok(count)
        }
        #[cfg(not(feature = "session-reconnect"))]
        {
            Err(ReplayDeclarationsError::FeatureDisabled)
        }
    }

    /// Every `Declare(DeclFinal)` that carries an interest id and that `event` delivers is the
    /// peer's answer to an interest the node sent: the node stops waiting for each
    /// ([`Self::note_declare_final`]). The inbound dispatch calls this for every event.
    ///
    /// The peer's own final of the initial interest is noted too
    /// ([`Self::note_peer_declarations_final`]): the node did not send that interest, so it ends
    /// no wait, but it says the peer's declarations have all arrived. The node numbers its own
    /// interests from the same id, so a final that ended a wait the node was in is its own
    /// interest's answer and not the peer's.
    /// R311g1 — signature-stability: a no-op without `codec-declare` and `alloc`, and without
    /// `session-reconnect` the interest bookkeeping is skipped.
    pub fn note_declare_finals_in(&self, event: crate::driver_loop::IterationEvent<'_, '_>) {
        #[cfg(feature = "declaration-sync-watch")]
        self.note_declaration_progress(event);
        #[cfg(all(feature = "alloc", feature = "codec-declare"))]
        crate::declaration_sync::finals_in_event(event, |interest_id| {
            #[cfg(feature = "session-reconnect")]
            let answered_own_interest = self.note_declare_final(interest_id);
            #[cfg(not(feature = "session-reconnect"))]
            let answered_own_interest = false;
            if interest_id == crate::extbound::INITIAL_INTEREST_ID && !answered_own_interest {
                self.note_peer_declarations_final();
            }
        });
        #[cfg(not(all(feature = "alloc", feature = "codec-declare")))]
        let _ = event;
    }

    /// The progress of the peer's declaration sync that `event` shows: a declaration from the peer
    /// restarts the no-progress watch, and the first event an engine notes arms it, since the
    /// engine that notes events is the one that notes the peer's final too.
    #[cfg(feature = "declaration-sync-watch")]
    fn note_declaration_progress(&self, event: crate::driver_loop::IterationEvent<'_, '_>) {
        use core::sync::atomic::Ordering;
        #[cfg(feature = "codec-declare")]
        let progress = crate::declaration_sync::declaration_progress_in(event);
        #[cfg(not(feature = "codec-declare"))]
        let progress = {
            let _ = event;
            crate::declaration_sync::DeclarationProgress::default()
        };
        if progress.initial_scope {
            self.peer_sync_bits.fetch_or(SYNC_BEGUN, Ordering::AcqRel);
        }
        // The first event begins the watch, which gives the lease a deadline it did not have;
        // a later one moves the watch only later.
        let begun = if progress.declared {
            self.peer_declaration_progress_ms
                .swap(self.clock.now_monotonic_ms(), Ordering::AcqRel)
                == u64::MAX
        } else {
            self.peer_declaration_progress_ms
                .compare_exchange(u64::MAX, 0, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
        };
        if begun {
            self.link.rearm();
        }
    }

    /// When the no-progress watch of the peer's initial declarations ends this session's link
    /// ([`crate::declaration_sync::stall_deadline`]), on the clock of the lease: a
    /// `DECLARATION_SYNC_RX_NO_PROGRESS_MS` stretch, as the session's snapshot holds it, after the
    /// later of the establishment and the peer's last declaration, while `reliable-gap-reconnect`
    /// reacts and the peer's final has not arrived. `None` before the establishment, while no
    /// engine notes the session's events, and whenever the watch is off. A build without
    /// `declaration-sync-watch` keeps no watch and has none of these.
    #[cfg(feature = "declaration-sync-watch")]
    pub fn declaration_watch_deadline(&self) -> Option<u64> {
        self.declaration_watch_deadline_for(
            self.params.limits.declaration_sync_rx_no_progress_ms() as u64
        )
    }

    /// [`Self::declaration_watch_deadline`] for a window of `window_ms`, the form a test names
    /// a window to where the snapshot holds another.
    #[cfg(feature = "declaration-sync-watch")]
    pub fn declaration_watch_deadline_for(&self, window_ms: u64) -> Option<u64> {
        self.watch_deadline(self.link.stamps().established_at, window_ms)
    }

    /// [`Self::declaration_watch_deadline`] of a link established at `established`, for a reader
    /// that holds the link's stamps already: the lease reads them once for both its deadlines.
    #[cfg(feature = "declaration-sync-watch")]
    pub(crate) fn declaration_watch_deadline_after(&self, established: Option<u64>) -> Option<u64> {
        self.watch_deadline(
            established,
            self.params.limits.declaration_sync_rx_no_progress_ms() as u64,
        )
    }

    #[cfg(feature = "declaration-sync-watch")]
    fn watch_deadline(&self, established: Option<u64>, window_ms: u64) -> Option<u64> {
        let progress = self
            .peer_declaration_progress_ms
            .load(core::sync::atomic::Ordering::Acquire);
        if progress == u64::MAX {
            return None;
        }
        let established = established?;
        crate::declaration_sync::stall_deadline(
            self.params.policy.reliable_gap_reconnect(),
            self.peer_declarations_settled(),
            established.max(progress),
            window_ms,
        )
    }

    /// What the no-progress window that just ran out means for this link's sync
    /// ([`crate::declaration_sync::watch_expiry`]): the link is lost, or (an accepted link under
    /// `until-declarations-synced-when-begun` whose peer began nothing) the sync is settled as
    /// empty, which this records so the watch and the gap rule stop.
    #[cfg(feature = "declaration-sync-watch")]
    pub fn expire_declaration_watch(&self) -> crate::declaration_sync::WatchExpiry {
        use core::sync::atomic::Ordering;
        let bits = self.peer_sync_bits.load(Ordering::Acquire);
        let expiry = crate::declaration_sync::watch_expiry(
            self.params.policy.reliable_gap_reconnect(),
            bits & SYNC_ACCEPTED != 0,
            bits & SYNC_BEGUN != 0,
        );
        if expiry == crate::declaration_sync::WatchExpiry::EndsSync {
            self.peer_sync_bits.fetch_or(SYNC_QUIET, Ordering::AcqRel);
        }
        expiry
    }

    /// Say which side of the link this node is, from the establishment message it sends: `true`
    /// when it answers the InitSyn (it accepted the link), `false` when it sends one (it dialled).
    #[cfg(all(
        feature = "alloc",
        feature = "codec-init-body",
        any(feature = "session-unicast-open", feature = "session-unicast-accept")
    ))]
    fn note_link_role(&self, accepted: bool) {
        use core::sync::atomic::Ordering;
        if accepted {
            self.peer_sync_bits
                .fetch_or(SYNC_ACCEPTED, Ordering::AcqRel);
        } else {
            self.peer_sync_bits
                .fetch_and(!SYNC_ACCEPTED, Ordering::AcqRel);
        }
    }

    /// Whether this node accepted the link, as the establishment it ran says
    /// (`note_link_role`); `false` for a dialled link and before an establishment.
    #[cfg(feature = "alloc")]
    pub fn link_accepted(&self) -> bool {
        self.peer_sync_bits
            .load(core::sync::atomic::Ordering::Acquire)
            & SYNC_ACCEPTED
            != 0
    }

    /// Whether the peer has sent a declaration of its initial interest on this session.
    #[cfg(feature = "alloc")]
    pub fn peer_declarations_begun(&self) -> bool {
        self.peer_sync_bits
            .load(core::sync::atomic::Ordering::Acquire)
            & SYNC_BEGUN
            != 0
    }

    /// Whether the peer's initial declarations are settled: their end arrived, or a quiet window
    /// settled an accepted link's sync as empty (`Self::expire_declaration_watch`, in a build with
    /// `declaration-sync-watch`). What the `reliable-gap-reconnect` policy and the no-progress
    /// watch wait for.
    pub fn peer_declarations_settled(&self) -> bool {
        #[cfg(feature = "alloc")]
        if self
            .peer_sync_bits
            .load(core::sync::atomic::Ordering::Acquire)
            & SYNC_QUIET
            != 0
        {
            return true;
        }
        self.peer_declarations_final_seen()
    }

    /// The peer's `Declare(DeclFinal)` for `interest_id` arrived: the node stops waiting for it.
    /// Returns whether the node was waiting for it; a final for an interest it never sent, or one it
    /// was not waiting for (a future-only interest, one already answered), changes nothing.
    /// R311g1 — signature-stability: always `false` without `session-reconnect`.
    pub fn note_declare_final(&self, interest_id: u64) -> bool {
        #[cfg(feature = "session-reconnect")]
        {
            R::with_own_lock(&self.declaration_sync, |sync| sync.final_seen(interest_id))
        }
        #[cfg(not(feature = "session-reconnect"))]
        {
            let _ = interest_id;
            false
        }
    }

    /// Whether this session's declarations are SYNCED with its peer: no paced replay owes the peer
    /// a declaration, and every interest the node sent that asks for what exists now has been
    /// answered with a final, or has waited `DECLARATION_SYNC_FINAL_TIMEOUT_MS`, as the session's
    /// snapshot holds it, and is given up on. A session that sent no interest and runs no replay is
    /// synced.
    ///
    /// The peer's own initial final is not required: a router sends none to a client.
    /// R311g1 — signature-stability: always `true` without `session-reconnect`, which has no
    /// replay to run and no interest bookkeeping to wait on.
    pub fn declarations_synced(&self) -> bool {
        self.declarations_synced_at(self.clock.now_monotonic_ms())
    }

    /// [`Self::declarations_synced`] at the given time in milliseconds: the form a test gives a
    /// time to, and the one [`Self::declarations_synced`] reads the clock for.
    pub fn declarations_synced_at(&self, now_ms: u64) -> bool {
        #[cfg(feature = "session-reconnect")]
        {
            // The two locks are taken one after the other, never together.
            let replaying = R::with_own_lock(&self.declaration_cache, |cache| cache.replaying());
            let timeout_ms = self.params.limits.declaration_sync_final_timeout_ms() as u64;
            !replaying
                && R::with_own_lock(&self.declaration_sync, |sync| {
                    sync.is_synced(now_ms, timeout_ms)
                })
        }
        #[cfg(not(feature = "session-reconnect"))]
        {
            let _ = now_ms;
            true
        }
    }

    /// How many times the set of declarations this session holds has changed
    /// (`DeclarationCache::generation`): a wait for the declarations to be stable reads it before
    /// and after, and a change meanwhile restarts the wait. R311g1 — signature-stability: always `0`
    /// without `session-reconnect`.
    pub fn declaration_generation(&self) -> u64 {
        #[cfg(feature = "session-reconnect")]
        {
            R::with_own_lock(&self.declaration_cache, |cache| cache.generation())
        }
        #[cfg(not(feature = "session-reconnect"))]
        {
            0
        }
    }

    /// Whether a paced replay ([`Self::begin_paced_replay`]) still owes the peer declarations: the
    /// host drives [`Self::replay_turn`] for as long as this is `true`. R311g1 —
    /// signature-stability: always `false` without `session-reconnect`.
    #[cfg(feature = "alloc")]
    pub fn paced_replay_running(&self) -> bool {
        #[cfg(feature = "session-reconnect")]
        {
            R::with_own_lock(&self.declaration_cache, |cache| cache.replaying())
        }
        #[cfg(not(feature = "session-reconnect"))]
        {
            false
        }
    }

    /// A4 — begin a PACED replay of the declaration cache onto the (replacement) link: the peer
    /// holds none of it, so the replay starts at the beginning, and any replay already running is
    /// discarded and never resumed. Nothing is sent by this call; the turns of
    /// [`Self::replay_turn`] send it, and the declarations a caller makes while it runs are recorded
    /// and replayed in their turn, not sent ahead of what they depend on.
    ///
    /// R311g1 — signature-stability: a no-op without `session-reconnect`.
    #[cfg(feature = "alloc")]
    pub fn begin_paced_replay(&self) {
        #[cfg(feature = "session-reconnect")]
        R::with_own_lock(&self.declaration_cache, |cache| cache.begin_replay());
    }

    /// A4 — one turn of a paced replay: tell the peer at most `burst` of the declarations it has
    /// not been told, in recorded order. The caller waits between turns for the interval its
    /// configuration states, which is why this does not: the core reads no clock.
    ///
    /// A turn is atomic with respect to the cache: it holds the cache's lock while it emits, so a
    /// declaration made meanwhile waits for the end of the turn and is then ordered after it. A
    /// refused send ends the turn with the error and leaves the replay to resume AT the entry it
    /// failed on, not at the beginning. With no replay running (every entry told, or none begun)
    /// the turn emits nothing and answers `finished`.
    ///
    /// R311g1 — signature-stability: `Err(FeatureDisabled)` without `session-reconnect`.
    #[cfg(feature = "alloc")]
    pub fn replay_turn(&self, burst: usize) -> Result<ReplayTurn, ReplayDeclarationsError> {
        #[cfg(feature = "session-reconnect")]
        {
            R::with_own_lock(&self.declaration_cache, |cache| {
                let range = cache.turn(burst);
                let mut emitted = 0usize;
                for place in range {
                    // The turn names places of the cache's entries.
                    let Some(entry) = cache.entries().get(place).cloned() else {
                        break;
                    };
                    if let Err(error) = self.replay_one(entry) {
                        cache.refused(place);
                        return Err(error);
                    }
                    emitted = emitted.saturating_add(1);
                }
                cache.settle();
                Ok(ReplayTurn {
                    emitted,
                    finished: !cache.replaying(),
                })
            })
        }
        #[cfg(not(feature = "session-reconnect"))]
        {
            let _ = burst;
            Err(ReplayDeclarationsError::FeatureDisabled)
        }
    }

    /// A4 — replay one cache entry. Each arm re-runs the original
    /// emit's builder + dispatch under that emit's feature gate; the
    /// gated-off arms are unreachable by construction (the append hook
    /// that records a variant lives inside the same feature gate as the
    /// emit that replays it), kept as explicit no-ops so the match
    /// stays total across feature states.
    #[cfg(feature = "session-reconnect")]
    fn replay_one(&self, entry: CachedDeclaration) -> Result<(), ReplayDeclarationsError> {
        // A replayed interest asks the new peer again, so its final is waited for again from the
        // moment it is sent here, which is what keeps a paced replay's later interests from
        // timing out while the replay is still on its way to them.
        let expects_final = Self::final_expected_for(&entry);
        self.replay_one_entry(entry)?;
        if let Some(interest_id) = expects_final {
            self.note_interest_sent(interest_id);
        }
        Ok(())
    }

    /// [`Self::replay_one`] without the bookkeeping: the arms of the match.
    #[cfg(feature = "session-reconnect")]
    fn replay_one_entry(&self, entry: CachedDeclaration) -> Result<(), ReplayDeclarationsError> {
        match entry {
            CachedDeclaration::Keyexpr { mapping_id, suffix } => {
                #[cfg(feature = "declare-keyexpr")]
                if !self.withholds_declaration(mapping_id, &suffix) {
                    let declare = build_declare_kexpr(self.declare_form(), mapping_id, &suffix)
                        .map_err(|e| ReplayDeclarationsError::Declare(e.into()))?;
                    #[cfg(feature = "routing-namespace")]
                    let declare = self
                        .namespace_egress_declare(declare)
                        .map_err(|e| ReplayDeclarationsError::Declare(e.into()))?;
                    self.dispatch_declare(declare, /*reliable=*/ true)
                        .map_err(|e| ReplayDeclarationsError::Declare(e.into()))?;
                }
                #[cfg(not(feature = "declare-keyexpr"))]
                let _ = (mapping_id, suffix);
            }
            CachedDeclaration::Subscriber {
                subscriber_id,
                mapping_id,
                suffix,
            } => {
                #[cfg(feature = "declare-subscriber")]
                {
                    let declare = build_declare_subscriber(
                        self.declare_form(),
                        subscriber_id,
                        mapping_id,
                        suffix.as_deref(),
                    )
                    .map_err(|e| ReplayDeclarationsError::Declare(e.into()))?;
                    #[cfg(feature = "routing-namespace")]
                    let declare = self
                        .namespace_egress_declare(declare)
                        .map_err(|e| ReplayDeclarationsError::Declare(e.into()))?;
                    self.dispatch_declare(declare, /*reliable=*/ true)
                        .map_err(|e| ReplayDeclarationsError::Declare(e.into()))?;
                }
                #[cfg(not(feature = "declare-subscriber"))]
                let _ = (subscriber_id, mapping_id, suffix);
            }
            CachedDeclaration::Queryable {
                queryable_id,
                mapping_id,
                suffix,
                complete,
            } => {
                #[cfg(feature = "declare-queryable")]
                {
                    let mut declare = build_declare_queryable(
                        self.declare_form(),
                        queryable_id,
                        mapping_id,
                        suffix.as_deref(),
                    )
                    .map_err(|e| ReplayDeclarationsError::Declare(e.into()))?;
                    // Re-stamp the completeness so a complete queryable replays
                    // complete, not silently incomplete (R311up).
                    set_declare_queryable_info(
                        &mut declare,
                        crate::queryable_info::QueryableInfo::local(complete),
                    )
                    .map_err(|e| ReplayDeclarationsError::Declare(e.into()))?;
                    #[cfg(feature = "routing-namespace")]
                    let declare = self
                        .namespace_egress_declare(declare)
                        .map_err(|e| ReplayDeclarationsError::Declare(e.into()))?;
                    self.dispatch_declare(declare, /*reliable=*/ true)
                        .map_err(|e| ReplayDeclarationsError::Declare(e.into()))?;
                }
                #[cfg(not(feature = "declare-queryable"))]
                let _ = (queryable_id, mapping_id, suffix, complete);
            }
            CachedDeclaration::Token {
                token_id,
                mapping_id,
                suffix,
            } => {
                #[cfg(feature = "declare-token")]
                {
                    let declare = build_declare_token(
                        self.declare_form(),
                        token_id,
                        mapping_id,
                        suffix.as_deref(),
                    )
                    .map_err(|e| ReplayDeclarationsError::Declare(e.into()))?;
                    #[cfg(feature = "routing-namespace")]
                    let declare = self
                        .namespace_egress_declare(declare)
                        .map_err(|e| ReplayDeclarationsError::Declare(e.into()))?;
                    self.dispatch_declare(declare, /*reliable=*/ true)
                        .map_err(|e| ReplayDeclarationsError::Declare(e.into()))?;
                }
                #[cfg(not(feature = "declare-token"))]
                let _ = (token_id, mapping_id, suffix);
            }
            CachedDeclaration::LivelinessSubscriberInterest {
                interest_id,
                history,
                mapping_id,
                suffix,
            } => {
                #[cfg(feature = "declare-interest")]
                {
                    let interest =
                        crate::interest_build::build_interest_liveliness_subscriber_asking(
                            interest_id,
                            history,
                            self.params.policy.liveliness_interest_keyexprs(),
                            mapping_id,
                            suffix.as_deref(),
                        )
                        .map_err(|e| ReplayDeclarationsError::Interest(e.into()))?;
                    #[cfg(feature = "routing-namespace")]
                    let interest = self
                        .namespace_egress_interest(interest)
                        .map_err(|e| ReplayDeclarationsError::Interest(e.into()))?;
                    self.dispatch_interest(interest, /*reliable=*/ true)
                        .map_err(ReplayDeclarationsError::Interest)?;
                }
                #[cfg(not(feature = "declare-interest"))]
                let _ = (interest_id, history, mapping_id, suffix);
            }
            CachedDeclaration::LivelinessGetInterest {
                interest_id,
                mapping_id,
                suffix,
            } => {
                #[cfg(feature = "declare-interest")]
                {
                    let interest = crate::interest_build::build_interest_liveliness_get_asking(
                        interest_id,
                        self.params.policy.liveliness_interest_keyexprs(),
                        mapping_id,
                        suffix.as_deref(),
                    )
                    .map_err(|e| ReplayDeclarationsError::Interest(e.into()))?;
                    #[cfg(feature = "routing-namespace")]
                    let interest = self
                        .namespace_egress_interest(interest)
                        .map_err(|e| ReplayDeclarationsError::Interest(e.into()))?;
                    self.dispatch_interest(interest, /*reliable=*/ true)
                        .map_err(ReplayDeclarationsError::Interest)?;
                }
                #[cfg(not(feature = "declare-interest"))]
                let _ = (interest_id, mapping_id, suffix);
            }
            CachedDeclaration::MatchingInterest {
                interest_id,
                kinds,
                current,
                future,
                aggregate,
                mapping_id,
                suffix,
            } => {
                #[cfg(feature = "declare-interest")]
                {
                    let interest = build_interest_kinds_with_aggregate(
                        interest_id,
                        kinds,
                        current,
                        future,
                        aggregate,
                        mapping_id,
                        suffix.as_deref(),
                    )
                    .map_err(|e| ReplayDeclarationsError::Interest(e.into()))?;
                    #[cfg(feature = "routing-namespace")]
                    let interest = self
                        .namespace_egress_interest(interest)
                        .map_err(|e| ReplayDeclarationsError::Interest(e.into()))?;
                    self.dispatch_interest(interest, /*reliable=*/ true)
                        .map_err(ReplayDeclarationsError::Interest)?;
                }
                #[cfg(not(feature = "declare-interest"))]
                let _ = (
                    interest_id,
                    kinds,
                    current,
                    future,
                    aggregate,
                    mapping_id,
                    suffix,
                );
            }
        }
        Ok(())
    }
}

/// docs/adr/0038 — what [`SessionActionsBinding`] does with the session
/// machine's duties in THIS build, and the one place that says it.
///
/// A duty body is compiled out with the feature it needs: the InitSyn and
/// OpenSyn emits without `session-unicast-open` or their body codecs, the
/// Close frame without `codec-close`, the keepalive worker without
/// `transport-keepalive`. None of those actions is out of the machine's
/// reach in such a build (the initiating role can be started on any build,
/// and every `Established` and `Closing` entry runs them), so a build missing
/// one of the features runs a machine whose duty does nothing, and says so:
/// `Simulates`. The binding's `REALIZATION` is this value, and
/// [`crate::drive::new_session_engine`] picks the policy constructor from
/// it.
///
/// The accepting role is not in that list: its states, events and the two
/// InitAck and OpenAck actions are the machine's own `session-unicast-accept`
/// gate, so a build without the feature has no such duty to leave undone, and
/// a build with it needs the codecs of the two messages (`codec-init-body`,
/// `codec-open-body`, which the list holds for the initiating role as well).
pub const SESSION_HOST_REALIZATION: ::sce_rust_runtime::ActionRealization = if cfg!(all(
    feature = "session-unicast-open",
    feature = "codec-init-body",
    feature = "codec-open-body",
    feature = "codec-close",
    feature = "transport-keepalive"
)) {
    ::sce_rust_runtime::ActionRealization::Performs
} else {
    ::sce_rust_runtime::ActionRealization::Simulates
};

/// R311il — thin newtype that carries the generated
/// [`SessionFsmUnicastActionsTrait`] impl for the
/// [`crate::session_fsm_unicast::SessionFsmUnicastPolicy`] to own by
/// value. Wraps a clone of the caller's
/// [`R::ActionsHandle<T>`](crate::link::SessionRuntime::ActionsHandle) (the
/// per-profile shared bundle handle — tokio `Arc`, lwIP `Rc`) so the 18
/// native actions mutate the same shared state (trace / staging slots /
/// link driver) the caller reads back; the orphan rule forbids impl'ing the
/// foreign trait on the bare handle directly, so the local newtype carries
/// the impl. The methods reach the bundle through the handle's `Deref`.
///
/// Engine-free successor of the R79 Lua binding
/// (`install_session_actions` + the `register_*` family): the generated
/// trait replaces the per-name Lua closure registration, so no
/// `IScriptEngine` / `LuaEngine` is involved and the session path no
/// longer pulls `sce-rust-lua` — the second half of the runtime-schism
/// resolution after R311ik did the same for scouting.
pub struct SessionActionsBinding<R: SessionRuntime, T: TimeSource> {
    inner: R::ActionsHandle<T>,
    /// The session's one entropy source, as the runtime hands it to each of the
    /// session's links ([`SessionRuntime::EntropyDraw`]): what every InitAck this
    /// binding sends draws its cookie nonce and its challenges from. The link's
    /// bundle keeps none. Only an acceptor draws, so a build without the accept path
    /// holds none, nor does one whose acceptor draws nothing: it holds each accept
    /// itself (no `accept-cookie`) and issues no challenge (no `session-extauth`, no
    /// `transport-multilink`).
    #[cfg(all(
        feature = "codec-init-body",
        feature = "session-unicast-accept",
        any(
            feature = "accept-cookie",
            feature = "session-extauth",
            feature = "transport-multilink"
        )
    ))]
    entropy: R::EntropyDraw,
}

impl<R: SessionRuntime, T: TimeSource> SessionActionsBinding<R, T> {
    /// Wrap a clone of the caller's
    /// [`R::ActionsHandle<T>`](crate::link::SessionRuntime::ActionsHandle) so
    /// the generated [`SessionFsmUnicastActionsTrait`] dispatches its 18
    /// actions against the shared state the caller reads back. Production
    /// callers reach this through `new_session_engine`; it is `pub` so a
    /// test can drive an individual action method directly (the
    /// engine-free successor of the retired `dispatch_script` shim).
    pub fn new(actions: R::ActionsHandle<T>, entropy: R::EntropyDraw) -> Self {
        #[cfg(not(all(
            feature = "codec-init-body",
            feature = "session-unicast-accept",
            any(
                feature = "accept-cookie",
                feature = "session-extauth",
                feature = "transport-multilink"
            )
        )))]
        let _ = entropy;
        Self {
            inner: actions,
            #[cfg(all(
                feature = "codec-init-body",
                feature = "session-unicast-accept",
                any(
                    feature = "accept-cookie",
                    feature = "session-extauth",
                    feature = "transport-multilink"
                )
            ))]
            entropy,
        }
    }

    /// R311y205 (transport-multilink IMPL-2a) — the per-link [`LinkState`] this
    /// binding drives. The action methods that touch a per-link field
    /// (`release_link`, `record_established_at`) reach it through here, while
    /// the shared [`SessionCore`] fields (trace / staging slots) resolve through
    /// the handle's transparent `Deref`. This is the `{ core, link }` seam: at
    /// N=1 both live in the one shared handle; a later multilink slice makes the
    /// link per-binding (each of N drive loops carries its own `LinkState` over
    /// one shared `SessionCore`), an AP-only concern — the change is localized
    /// to this accessor's backing storage.
    #[inline]
    fn link(&self) -> &LinkState<R> {
        &self.inner.link
    }

    /// Carry out the link intents the machine's last step recorded on the bundle this binding
    /// acts on ([`SessionLinkActions::carry_link_intents`]).
    pub fn carry_link_intents(&self) {
        self.inner.carry_link_intents();
    }

    /// Tell the bundle this binding acts on why the session's link ended
    /// ([`SessionLinkActions::note_end_cause`]).
    pub fn note_end_cause(&self, cause: crate::link::LinkCause) {
        self.inner.note_end_cause(cause);
    }

    /// The four `set_close_reason_*` actions: stage the reason the link's
    /// Close frame will carry, where `send_close_frame_with_reason` reads it.
    // Out of line: each of the actions inlined it whole.
    #[inline(never)]
    fn stage_close_reason(&self, reason: CloseReason) {
        self.inner
            .note_action(|t| t.set_close_reason_count = t.set_close_reason_count.saturating_add(1));
        self.link().set_close_reason(Some(reason));
    }
}

/// R311il — the 18 `session_fsm_unicast.scxml` `<sce:action>` operations
/// as native host-trait methods, replacing the R79 Lua-bound
/// `register_*` closures. Each body is the verbatim closure body of the
/// retired `bind_unit(lua, "<name>", actions, |a| { … })` registration,
/// with `a = &self.inner`.
///
/// Generic over `R: SessionRuntime` (Stage 2b-②): the actions reach the
/// runtime-owned `R::Mutex` staging slots through `R::with_mutex_mut` and
/// reach the link only through the intents the holder carries out and the
/// sends that resolve the link's place (`LinkTx::hold`) — no profile-specific
/// `.lock()` or link handle leaks into the method bodies.
/// `transport-unicast` is AP-hosted today, so `TokioRuntime` is the only
/// live `R`; the generic form is the move-enabling shape for the pending
/// `wz-session-core` hoist (the lwIP MCU profile binds the same trait).
///
/// The wire-emit actions stay gated on their codec / role feature
/// (`send_init_syn` etc.); cfg-off the method body is a silent no-op —
/// the FSM advances but emits no bytes, exactly the documented
/// minus-codec contract of [`SessionLinkActions::send_close_with_reason`].
/// A subset build that elides a codec genuinely cannot dial that leg, and
/// the host handshake deadline-sweep (see `drive_session_until_terminal`)
/// turns the resulting no-emit into an honest `*.timeout -> Closing`
/// rather than an indefinite hang. Such a build declares
/// `REALIZATION = Simulates` ([`SESSION_HOST_REALIZATION`]): the emit is a
/// duty of the machine, and a body without it does not perform it.
///
/// # Why the methods are `#[inline(never)]`
///
/// R2776 — a STACK property, not a speed one. The generated engine calls
/// these from one dispatch function, and inlined there their bodies share
/// that function's single frame, sized for the largest set of locals ANY
/// action holds and carried on EVERY action's path. So an action's cost
/// stopped being its own: R2774 added locals to the InitAck mint alone and
/// the OpenAck path's peak rose by the same amount, through
/// `Engine::execute_on_entry_with_path` (608 -> 744 bytes on the Cortex-M0
/// acceptor). That was the push which took the microbit acceptor, whose
/// 16 KB of SRAM had already been 208 bytes short, into a fault. Out of
/// line, an action's locals are on the stack only while that action runs,
/// and that acceptor's measured peak fell from 7920 to 7264 bytes.
/// Open-debt item 805.
///
/// The methods whose body holds no local of its own (a count, one atomic
/// store) are inlined instead: they add nothing to that frame, and their own
/// body and the call to it were all they cost.
impl<R: SessionRuntime, T: TimeSource> SessionFsmUnicastActionsTrait
    for SessionActionsBinding<R, T>
{
    // docs/adr/0038: with every feature its duties need, this host performs
    // them. The wire emits, the link open and release, the close reason and
    // the established stamp are done by the bodies below. The keepalive
    // worker and the lease monitor run in the drive loop that owns the clock,
    // and `start_*`/`stop_*` are what start and stop them: they arm and
    // disarm the link's `keepalive_armed` / `lease_armed`, and
    // `check_keepalive_deadline` (with the tokio keepalive pacer) emits and
    // `check_lease_deadline` raises `lease.expired` only while those are set.
    // A build that compiles a duty body out simulates instead
    // (`SESSION_HOST_REALIZATION` names which builds).
    const REALIZATION: ::sce_rust_runtime::ActionRealization = SESSION_HOST_REALIZATION;

    #[inline(never)]
    fn link_driver_open(&mut self) {
        let a = &self.inner;
        a.note_action(|t| t.link_driver_open = t.link_driver_open.saturating_add(1));
        // An intent of the step: the holder opens the link after it (`carry_link_intents`).
        a.link.intents.record(crate::link_intent::LinkIntent::Open);
    }

    #[inline(never)]
    fn send_init_syn(&mut self) {
        // R311cd — session-unicast-open gates the open-side (Initiator)
        // wire emit. cfg-off: no-op (acceptor-only deploy cannot
        // outbound-dial; the SentInitSyn init_ack deadline then closes
        // the stalled handshake).
        #[cfg(all(feature = "codec-init-body", feature = "session-unicast-open"))]
        {
            let a = &self.inner;
            a.note_action(|t| t.send_init_syn = t.send_init_syn.saturating_add(1));
            // This node dialled the link.
            #[cfg(feature = "alloc")]
            a.note_link_role(false);
            // R3b — initiator usrpwd offer (Unit) staged into the InitSyn chain.
            #[cfg(feature = "session-extauth")]
            a.stage_auth_send(ExtChainRole::InitSyn, |d| d.open_init_syn());
            // R311y205 (transport-multilink IMPL-2b-ii) — the initiator's 0x4
            // Z_EXT_MULTILINK offer (its ephemeral pubkey), staged UN-wrapped into
            // the InitSyn chain iff a multilink dispatch is installed (max_links >
            // 1); no dispatch ⇒ no 0x4 ext (byte-identical handshake).
            #[cfg(feature = "transport-multilink")]
            a.stage_multilink_send(ExtChainRole::InitSyn, |d| d.open_init_syn());
            // transport-lowlatency / -compression / -shm — the initiator offers
            // each negotiated capability (a unit ext) in InitSyn iff this deploy
            // enabled it; `stage_capability` self-clears a stale ext when the
            // offer is off (zenoh `send_init_syn` emits the ext only when the
            // capability is set).
            #[cfg(feature = "transport-lowlatency")]
            a.stage_capability(
                ExtChainRole::InitSyn,
                crate::ext_chain::StagedExt::LowLatency,
                a.is_lowlatency(),
                crate::extlowlatency::encode_lowlatency_ext,
            );
            // transport-qos — the initiator offers the QoS ext (id 0x1) in
            // InitSyn iff this deploy enabled it (zenoh `send_init_syn` emits
            // `ext_qos` only when the QoS transport is configured). Under
            // `session-extqos` the FORM follows the staged link metadata (unit
            // when none, z64 `QoSLink` when a band / reliability is declared) —
            // zenoh `State::to_exts`.
            #[cfg(all(feature = "transport-qos", not(feature = "session-extqos")))]
            a.stage_capability(
                ExtChainRole::InitSyn,
                crate::ext_chain::StagedExt::Qos,
                a.is_qos(),
                crate::extqos::encode_qos_ext,
            );
            #[cfg(feature = "session-extqos")]
            a.stage_capability(
                ExtChainRole::InitSyn,
                crate::ext_chain::StagedExt::Qos,
                a.is_qos(),
                || crate::extqos::encode_qos_ext_for(&a.qos_link_metadata()),
            );
            #[cfg(feature = "session-extcompression")]
            a.stage_capability(
                ExtChainRole::InitSyn,
                crate::ext_chain::StagedExt::Compression,
                a.is_compression(),
                crate::extcompression::encode_compression_ext,
            );
            // session-extshm — the SHM establishment ext on InitSyn. With an
            // authenticator installed this is zenoh's real `init::ext::Shm`
            // CHALLENGE (a ZBuf carrying our segment id); without one it stays
            // the pre-R311y507 UNIT capability marker, so a deploy that never
            // installs one has a byte-identical handshake.
            // session-extshm — with an authenticator installed this is zenoh's
            // real `init::ext::Shm` CHALLENGE (a ZBuf carrying our segment id);
            // without one it stays the pre-R311y507 UNIT capability marker, so a
            // deploy that installs none has a byte-identical handshake.
            #[cfg(feature = "session-extshm")]
            if a.shm_auth_installed() {
                a.stage_shm_challenge(ExtChainRole::InitSyn, |a| a.shm_send_init_syn());
            } else {
                a.stage_capability(
                    ExtChainRole::InitSyn,
                    crate::ext_chain::StagedExt::Shm,
                    a.is_shm(),
                    crate::extshm::encode_shm_establishment_ext,
                );
            }
            // Fixed-memory step S4 — under `tx-lend-only` the message is written
            // into a lent slot, or refused and counted; there is no vector.
            #[cfg(feature = "tx-lend-only")]
            let _ = a.send_init_lent(
                /*is_ack=*/ false,
                /*cookie_override=*/ None,
                ExtChainRole::InitSyn,
            );
            // An InitSyn the encoder refuses is not sent and is counted, as the lend-only
            // arm above answers it.
            #[cfg(not(feature = "tx-lend-only"))]
            {
                let encoded = a.encode_init_with_role(
                    /*is_ack=*/ false,
                    /*cookie_override=*/ None,
                    ExtChainRole::InitSyn,
                );
                #[cfg(feature = "transport-stats")]
                if encoded.is_err() {
                    a.tx.stats
                        .inc_tx_drop(crate::stats::StatDrop::Transport, 1, 0);
                }
                if let Ok(bytes) = encoded {
                    a.route().send_wire(
                        &bytes,
                        crate::reliability::Reliability::Reliable,
                        HANDSHAKE_LANE,
                        crate::transport_tx::Handover::Queued,
                    );
                }
            }
        }
    }

    #[inline(never)]
    fn send_open_syn(&mut self) {
        #[cfg(all(feature = "codec-open-body", feature = "session-unicast-open"))]
        {
            let a = &self.inner;
            a.note_action(|t| t.send_open_syn = t.send_open_syn.saturating_add(1));
            // R3b — initiator usrpwd response (Zbuf {user, hmac}) staged into
            // the OpenSyn chain; HMACs over the nonce captured from InitAck.
            #[cfg(feature = "session-extauth")]
            a.stage_auth_send(ExtChainRole::OpenSyn, |d| d.open_open_syn());
            // R311y205 (transport-multilink IMPL-2b-ii) — the initiator's 0x4
            // OpenSyn challenge re-encryption, staged iff multilink is negotiated.
            #[cfg(feature = "transport-multilink")]
            a.stage_multilink_send(ExtChainRole::OpenSyn, |d| d.open_open_syn());
            // session-extshm (R311y507) — step 3b: answer the acceptor with the
            // challenge we read out of ITS segment. Nothing is staged when no
            // authenticator is installed (the pre-R311y507 Open chain) or when
            // the acceptor's segment could not be mapped, which is what makes
            // the acceptor's own check below fail closed.
            #[cfg(feature = "session-extshm")]
            a.stage_shm_challenge(ExtChainRole::OpenSyn, |a| a.shm_send_open_syn());
            // Item 751 — the `0x7` REMOTE-BOUND this node announces for the
            // peer, decided when the InitAck was admitted
            // (`decide_local_remote_bound`); absent when it announces none. A
            // lend-only session stages it where it writes the Open.
            #[cfg(not(feature = "tx-lend-only"))]
            a.stage_local_remote_bound(ExtChainRole::OpenSyn);
            // RFC §5.M echo contract: prefer the cookie captured from a
            // peer InitAck via handle_inbound; fall back to params.cookie
            // for tests that drive OpenSyn without an inbound parse cycle.
            // Cookie cloned out of the slot first — `encode_open_with_role`
            // re-acquires the ext-chain mutex, and a per-profile mutex is
            // non-reentrant (lwIP critical_section), so the slot guard must
            // drop before the encode call (2b-① reentrancy discipline).
            #[cfg(not(feature = "tx-lend-only"))]
            {
                let cookie_override = a.fact_inbound_cookie(|c| c.clone());
                // An OpenSyn the encoder refuses is not sent and is counted, as the lend-only
                // arm below answers it.
                let encoded = a.encode_open_with_role(
                    /*is_ack=*/ false,
                    cookie_override.as_deref(),
                    ExtChainRole::OpenSyn,
                );
                #[cfg(feature = "transport-stats")]
                if encoded.is_err() {
                    a.tx.stats
                        .inc_tx_drop(crate::stats::StatDrop::Transport, 1, 0);
                }
                if let Ok(bytes) = encoded {
                    a.route().send_wire(
                        &bytes,
                        crate::reliability::Reliability::Reliable,
                        HANDSHAKE_LANE,
                        crate::transport_tx::Handover::Queued,
                    );
                    a.hold_handshake_answer(&bytes);
                }
            }
            // Fixed-memory step S4 — the peer's cookie is echoed from the slot
            // that holds it, read where it lies, and the message is written into
            // a lent slot or refused and counted. Nothing is copied out first: the
            // cookie is the peer's, and this side assumes no width of it beyond
            // the codec's own cap, which the slot is sized for.
            #[cfg(feature = "tx-lend-only")]
            let _ = a.send_open_lent(
                /*is_ack=*/ false,
                /*echo_inbound_cookie=*/ true,
                ExtChainRole::OpenSyn,
            );
            // R2782 — the one OpenAck this OpenSyn asks for is now awaited.
            a.fact_awaiting_open_ack(|s| *s = true);
        }
    }

    // The method exists in a build with `session-unicast-accept` only: the session machine states
    // the gate on its `Accepting` state, so the generated trait has no such method without it
    // (an initiator-only deploy cannot listen, and no longer carries the method either).
    #[cfg(feature = "session-unicast-accept")]
    #[inline(never)]
    fn send_init_ack_with_cookie(&mut self) {
        // R311cd — the accept-side (Acceptor) wire emit; `codec-init-body` is its codec.
        #[cfg(all(feature = "codec-init-body", feature = "session-unicast-accept"))]
        {
            let a = &self.inner;
            a.note_action(|t| {
                t.send_init_ack_with_cookie = t.send_init_ack_with_cookie.saturating_add(1)
            });
            // This node accepted the link.
            #[cfg(feature = "alloc")]
            a.note_link_role(true);
            // R3b — responder usrpwd challenge (Z64 nonce) staged into the
            // InitAck chain.
            // R2779 — each method's challenge is drawn HERE, one per method,
            // immediately before the stage that issues it (open-debt item 803;
            // it used to be one value set by the AP seam at bring-up).
            #[cfg(feature = "session-extauth")]
            a.draw_auth_challenges(&mut self.entropy);
            #[cfg(feature = "session-extauth")]
            a.stage_auth_send(ExtChainRole::InitAck, |d| d.accept_init_ack());
            // R311y205 (transport-multilink IMPL-2b-ii) — the responder's 0x4
            // InitAck (its ephemeral pubkey + the encrypted challenge), staged iff
            // multilink is negotiated. R2783 — its challenge is drawn HERE, as
            // the auth methods' are, not once by the AP seam.
            #[cfg(feature = "transport-multilink")]
            a.draw_multilink_challenge(&mut self.entropy);
            #[cfg(feature = "transport-multilink")]
            a.stage_multilink_send(ExtChainRole::InitAck, |d| d.accept_init_ack());
            // transport-lowlatency / -compression / -shm — the acceptor REFLECTS
            // each capability in InitAck iff it is STILL offering after the
            // InitSyn `&=` merge (which ran at InitSyn arrival, before this send):
            // `stage_capability` reads the merged `is_X()`, so it pushes the ext
            // only when BOTH sides agreed (zenoh `recv_init_syn` ANDs, then
            // `send_init_ack` emits the ext only if the capability still holds).
            #[cfg(feature = "transport-lowlatency")]
            a.stage_capability(
                ExtChainRole::InitAck,
                crate::ext_chain::StagedExt::LowLatency,
                a.is_lowlatency(),
                crate::extlowlatency::encode_lowlatency_ext,
            );
            // transport-qos — reflect the QoS ext in InitAck iff STILL offering
            // after the InitSyn `&=` merge (both sides agreed). Under
            // `session-extqos` the reflected metadata is the MERGED band (the
            // InitSyn containment ran before this send), so the initiator reads
            // back the band actually negotiated — zenoh `send_init_ack` calls
            // `to_exts` on the post-`recv_init_syn` state.
            #[cfg(all(feature = "transport-qos", not(feature = "session-extqos")))]
            a.stage_capability(
                ExtChainRole::InitAck,
                crate::ext_chain::StagedExt::Qos,
                a.is_qos(),
                crate::extqos::encode_qos_ext,
            );
            #[cfg(feature = "session-extqos")]
            a.stage_capability(
                ExtChainRole::InitAck,
                crate::ext_chain::StagedExt::Qos,
                a.is_qos(),
                || crate::extqos::encode_qos_ext_for(&a.qos_link_metadata()),
            );
            #[cfg(feature = "session-extcompression")]
            a.stage_capability(
                ExtChainRole::InitAck,
                crate::ext_chain::StagedExt::Compression,
                a.is_compression(),
                crate::extcompression::encode_compression_ext,
            );
            // session-extshm — the ACCEPTOR's answer: the initiator's own
            // challenge echoed back beside our segment id (the InitSyn demux ran
            // before this send, so the echo is already known), else the UNIT
            // reflect when no authenticator is installed.
            #[cfg(feature = "session-extshm")]
            if a.shm_auth_installed() {
                a.stage_shm_challenge(ExtChainRole::InitAck, |a| a.shm_send_init_ack());
            } else {
                a.stage_capability(
                    ExtChainRole::InitAck,
                    crate::ext_chain::StagedExt::Shm,
                    a.is_shm(),
                    crate::extshm::encode_shm_establishment_ext,
                );
            }
            // R311y838 — the `0x7` PATCH answer, lowered to the NEGOTIATED
            // level. Staged here with the capability reflections above and for
            // the same reason: everything the acceptor answers is derived from
            // the post-InitSyn merge at send time, never from the value the
            // slot was constructed with. The patch was the one that still was
            // — `min()` had run and only the wire did not know.
            a.stage_negotiated_patch(ExtChainRole::InitAck);
            // R86 — Accepting-side cookie binding per RFC §5.M
            // anti-amplification. If the inbound InitSyn already arrived
            // (`inbound_peer_zid` slot populated by `handle_inbound`),
            // mint a fresh cookie via HMAC-SHA256(cookie_signing_key,
            // nonce || peer_zid)[..16] and pass it as the encode override; the
            // cookie is now bound to the specific peer's claimed
            // identity, not a deploy-static value. Falls back to
            // `params.cookie` verbatim if no peer_zid has been observed.
            // Cookie minted out of the slot first — `encode_init_with_role`
            // re-acquires `inbound_peer_init_caps` + the ext-chain mutex, so
            // the `inbound_peer_zid` guard must drop before the encode call
            // (non-reentrant per-profile mutex; 2b-① reentrancy discipline).
            //
            // R311y813 — the nonce is the second REQUIRED input, read from its
            // own slot in its own scope (sequential, never nested: the mutex is
            // non-reentrant on the MCU profile). Absent nonce mints NO HMAC
            // cookie: an acceptor with no per-handshake binding available must
            // not silently emit the replayable derivation, and `cookie_valid`
            // denies for the same reason, so the two halves fail together
            // rather than one of them degrading.
            //
            // R2763 — the nonce is DRAWN HERE, not read out of whatever the
            // bundle was constructed with. This is the line that makes the
            // binding per-HANDSHAKE: zenoh draws inside its own InitAck path
            // (`io/zenoh-transport/src/unicast/establishment/accept.rs` @ `let nonce: u64 = prng.gen();`),
            // and a bundle that drew once at construction handed its second
            // handshake the first one's sixteen cookie bytes. The return value
            // is deliberately ignored: `draw_cookie_nonce` has already put the
            // slot into the state the read below must see -- refreshed, or
            // cleared (the source failed) -- and the `None` arm of that read is
            // the single fail-closed exit.
            //
            // R2769 — the cookie now CARRIES the acceptor's state instead of
            // being a bare tag over (nonce, zid). This is the seam the atom's
            // surviving clause names: zenoh's acceptor holds nothing between
            // InitAck and OpenSyn because its cookie carries what it
            // negotiated, and it rebuilds from that at OpenSyn
            // (`io/zenoh-transport/src/unicast/establishment/accept.rs` @
            // `// Rebuild the state from the cookie`). Every input is already
            // final HERE, which is what makes this the right site and not an
            // earlier one: each capability above is staged from the
            // post-InitSyn merge, and the comments on those lines say so.
            // `handshake-cookie = fixed`: no cookie is minted. The InitAck carries the session's
            // configured cookie (the `None` below falls back to it), nothing carried is released
            // after the send, and the nonce slot marks the accept as pending until an OpenSyn
            // is admitted, so the same value cannot admit a second OpenSyn after it.
            //
            // The minting half is the stateless acceptor's (`accept-cookie`); a build without it
            // holds every accept, below, as `fixed` does.
            #[cfg(feature = "accept-cookie")]
            let fixed_cookie = a.fixed_cookie();
            #[cfg(feature = "accept-cookie")]
            if fixed_cookie {
                a.fact_cookie_nonce(|slot| *slot = Some(FIXED_COOKIE_PENDING));
            } else {
                a.draw_cookie_nonce(&mut self.entropy);
            }
            #[cfg(feature = "accept-cookie")]
            let nonce: Option<u64> = if fixed_cookie {
                None
            } else {
                a.fact_cookie_nonce(|slot| *slot)
            };
            #[cfg(all(feature = "accept-cookie", not(feature = "tx-lend-only")))]
            let cookie_carried = {
                let peer_zid: Option<SessionZid> = a.fact_inbound_peer_zid(|slot| *slot);
                let cookie_bytes: Option<Vec<u8>> = match (peer_zid, nonce) {
                    (Some(zid), Some(n)) => encode_accept_cookie(
                        a.params.cookie_signing_key.signing_key(),
                        &a.accept_cookie_state(zid, n),
                    ),
                    _ => None,
                };
                // An InitAck the encoder refuses is not sent and is counted, and carried no
                // cookie, as the lend-only arm below answers it.
                let encoded = a.encode_init_with_role(
                    /*is_ack=*/ true,
                    cookie_bytes.as_deref(),
                    ExtChainRole::InitAck,
                );
                #[cfg(feature = "transport-stats")]
                if encoded.is_err() {
                    a.tx.stats
                        .inc_tx_drop(crate::stats::StatDrop::Transport, 1, 0);
                }
                if let Ok(bytes) = &encoded {
                    a.route().send_wire(
                        bytes,
                        crate::reliability::Reliability::Reliable,
                        HANDSHAKE_LANE,
                        crate::transport_tx::Handover::Queued,
                    );
                    a.hold_handshake_answer(bytes);
                }
                encoded.is_ok() && cookie_bytes.is_some()
            };
            // Fixed-memory step S4 — the same InitAck with no heap in it: the
            // peer's zid is copied out of its slot (sixteen bytes and a length),
            // the cookie is minted into a stack array of the widest cookie
            // (`ACCEPT_COOKIE_MAX_BYTES`, held under the codec's 128 cap by the
            // same test), and the message is written into a lent slot or refused
            // and counted. A cookie that cannot be minted (no zid, no nonce)
            // leaves as an InitAck with the parameters' own, as the heap form
            // does, and the state below is then not released.
            #[cfg(all(feature = "accept-cookie", feature = "tx-lend-only"))]
            let cookie_carried = {
                let zid: Option<SessionZid> = a.fact_inbound_peer_zid(|slot| *slot);
                let peer_zid: Option<&[u8]> = zid.as_deref();
                let mut cookie_buf = [0u8; crate::accept_cookie::ACCEPT_COOKIE_MAX_BYTES];
                let cookie: Option<&[u8]> = match (peer_zid, nonce) {
                    (Some(zid), Some(n)) => a.mint_accept_cookie_into(zid, n, &mut cookie_buf),
                    _ => None,
                };
                // "Only when a carrying cookie WENT OUT", below: a refused send
                // carried nothing, so the state it would have released stays.
                a.send_init_lent(/*is_ack=*/ true, cookie, ExtChainRole::InitAck)
                    .is_ok()
                    && cookie.is_some()
            };
            // R2774 — LET GO of what the cookie now carries. Upstream's
            // acceptor keeps nothing negotiated between InitAck and OpenSyn:
            // `send_init_ack` takes its `State` by value and `recv_open_syn`
            // builds a new one from the cookie. The slots return to this
            // node's offer, and the OpenSyn rebuild is what puts the outcome
            // back.
            //
            // ONLY WHEN A CARRYING COOKIE WENT OUT. Releasing on the other
            // arm would drop state nothing can return; that arm is also the
            // one `cookie_valid` refuses, so the handshake ends there anyway,
            // but the release is justified by the carriage and by nothing
            // else. Last, after the send: every read of these slots for this
            // InitAck — the reflections staged above and the mint — is done.
            #[cfg(feature = "accept-cookie")]
            if cookie_carried {
                a.install_negotiated(a.offered_extensions());
                // R2782 — and the HEAD: the peer's zid, role and sizing caps
                // ride the cookie's head, so they go too.
                a.install_accept_head(None);
                // R2783 — and the multilink state: the dispatch's challenge and
                // captured key, and the key already latched for the join.
                #[cfg(feature = "transport-multilink")]
                a.release_multilink_accept_state();
            }
            // Without the stateless acceptor (`accept-cookie`, off in the zenoh-pico preset)
            // every accept is held as under `handshake-cookie = fixed`, whatever the policy states
            // (`SessionLinkActions::fixed_cookie`): nothing is drawn and nothing minted, the
            // InitAck carries the session's configured cookie, empty unless the configuration
            // states one, as zenoh-pico's acceptor answers with an empty cookie
            // (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
            // `_z_t_msg_make_init_ack(mode, *local_zid, cookie)`), the negotiated state stays in
            // this session until its OpenSyn, and the nonce slot marks the accept as pending.
            #[cfg(not(feature = "accept-cookie"))]
            {
                a.fact_cookie_nonce(|slot| *slot = Some(FIXED_COOKIE_PENDING));
                #[cfg(not(feature = "tx-lend-only"))]
                {
                    let encoded =
                        a.encode_init_with_role(/*is_ack=*/ true, None, ExtChainRole::InitAck);
                    #[cfg(feature = "transport-stats")]
                    if encoded.is_err() {
                        a.tx.stats
                            .inc_tx_drop(crate::stats::StatDrop::Transport, 1, 0);
                    }
                    if let Ok(bytes) = &encoded {
                        a.route().send_wire(
                            bytes,
                            crate::reliability::Reliability::Reliable,
                            HANDSHAKE_LANE,
                            crate::transport_tx::Handover::Queued,
                        );
                        a.hold_handshake_answer(bytes);
                    }
                }
                #[cfg(feature = "tx-lend-only")]
                let _ = a.send_init_lent(/*is_ack=*/ true, None, ExtChainRole::InitAck);
            }
        }
    }

    // Present with `session-unicast-accept` only, as `send_init_ack_with_cookie` is.
    #[cfg(feature = "session-unicast-accept")]
    #[inline(never)]
    fn send_open_ack(&mut self) {
        #[cfg(all(feature = "codec-open-body", feature = "session-unicast-accept"))]
        {
            let a = &self.inner;
            a.note_action(|t| t.send_open_ack = t.send_open_ack.saturating_add(1));
            // R3b — responder usrpwd accept (Unit) staged into the OpenAck
            // chain (reached only after accept_recv_open_syn verified the HMAC).
            #[cfg(feature = "session-extauth")]
            a.stage_auth_send(ExtChainRole::OpenAck, |d| d.accept_open_ack());
            // R311y205 (transport-multilink IMPL-2b-ii) — the responder's 0x4
            // OpenAck Unit confirmation, staged iff multilink is negotiated.
            #[cfg(feature = "transport-multilink")]
            a.stage_multilink_send(ExtChainRole::OpenAck, |d| d.accept_open_ack());
            // session-extshm (R311y507) — step 4b: the acceptor's confirmation,
            // the literal 1, emitted only once its own check passed (the OpenSyn
            // demux ran before this send).
            #[cfg(feature = "session-extshm")]
            a.stage_shm_challenge(ExtChainRole::OpenAck, |a| a.shm_send_open_ack());
            // Item 751 — the acceptor's `0x7` REMOTE-BOUND, decided when the
            // OpenSyn was admitted and the peer's facts came back from the
            // cookie (`decide_local_remote_bound`). A lend-only session stages it
            // where it writes the Open.
            #[cfg(not(feature = "tx-lend-only"))]
            a.stage_local_remote_bound(ExtChainRole::OpenAck);
            // Accepting side OpenAck: cookie is consumed by the time we
            // get here (it travelled inbound on OpenSyn and was already
            // MAC-verified); the OpenAck shape omits it (parent.A=1
            // suppresses the cookie field per transport.c:300-302).
            //
            // Fixed-memory step S4 — under `tx-lend-only` the message is written
            // into a lent slot, or refused and counted; there is no vector.
            #[cfg(feature = "tx-lend-only")]
            let _ = a.send_open_lent(
                /*is_ack=*/ true,
                /*echo_inbound_cookie=*/ false,
                ExtChainRole::OpenAck,
            );
            // An OpenAck the encoder refuses is not sent and is counted, as the lend-only arm
            // above answers it.
            #[cfg(not(feature = "tx-lend-only"))]
            {
                let encoded = a.encode_open_with_role(
                    /*is_ack=*/ true,
                    /*cookie_override=*/ None,
                    ExtChainRole::OpenAck,
                );
                #[cfg(feature = "transport-stats")]
                if encoded.is_err() {
                    a.tx.stats
                        .inc_tx_drop(crate::stats::StatDrop::Transport, 1, 0);
                }
                if let Ok(bytes) = encoded {
                    a.route().send_wire(
                        &bytes,
                        crate::reliability::Reliability::Reliable,
                        HANDSHAKE_LANE,
                        crate::transport_tx::Handover::Queued,
                    );
                }
            }
        }
    }

    #[inline(never)]
    fn send_close_frame_with_reason(&mut self) {
        #[cfg(feature = "codec-close")]
        {
            // Every transition into Closing stages a reason first; the
            // wire's own default answers an entry driven without one.
            let staged = self.link().close_reason();
            // The close rides the link whose drive loop reached Closing, and its scope follows
            // that: the sibling `release_link` action removes only this link.
            self.inner
                .write_close_on_this_link(staged.unwrap_or_default() as u8);
        }
    }

    #[inline(never)]
    fn release_link(&mut self) {
        let a = &self.inner;
        a.note_action(|t| t.release_link = t.release_link.saturating_add(1));
        // F2 — the link is going away: close the data-send gate so a
        // straggling send rejects typed instead of racing the teardown.
        // R311y205 (IMPL-2a) — the gate is per-link (`self.link()`).
        self.link().tx.transport_available.close();
        // R311y205 (slice-1 MF-C) — remove THIS link's `LinkState` from the
        // shared aggregation set so `link_count()` reflects the LIVE topology
        // and a `max_links` slot recovers after a link dies (the join room check
        // reads `link_count()`, which would otherwise keep counting the dead
        // link forever). A no-op for a single-link (empty-set) session — releasing
        // the sole link stays the existing teardown path, N=1 behavior unchanged.
        //
        // Under `session-slot` the bundle holds its own link and there is no
        // aggregation set to leave (a slot holds exactly one link).
        #[cfg(all(feature = "transport-multilink", not(feature = "session-slot")))]
        a.del_link(&a.link);
        // An intent of the step: the holder closes the link after it (`carry_link_intents`).
        self.link()
            .intents
            .record(crate::link_intent::LinkIntent::Close);
    }

    #[inline]
    fn enable_rx_tx_regions(&mut self) {
        self.inner
            .note_action(|t| t.enable_rx_tx_regions = t.enable_rx_tx_regions.saturating_add(1));
    }

    #[inline(never)]
    fn record_established_at(&mut self) {
        let a = &self.inner;
        a.note_action(|t| t.record_established_at = t.record_established_at.saturating_add(1));
        // The supervisor replays cached declarations right after this fires, through the gate
        // it opens.
        a.enter_established();
    }

    #[inline]
    fn start_lease_monitor(&mut self) {
        self.inner
            .note_action(|t| t.start_lease_monitor = t.start_lease_monitor.saturating_add(1));
        // The monitor is the drive loop's lease deadline; arming it is what
        // gives this link one (`drive::lease_wake_deadline`).
        self.link().set_lease_armed(true);
    }

    #[inline]
    fn stop_lease_monitor(&mut self) {
        self.inner
            .note_action(|t| t.stop_lease_monitor = t.stop_lease_monitor.saturating_add(1));
        let link = self.link();
        link.set_lease_armed(false);
        // `Established`'s exit, which this duty is one of: the session is no longer established.
        link.leave_established();
    }

    #[inline]
    fn start_keepalive_worker(&mut self) {
        // R311cb — transport-keepalive gates the keepalive worker. Wire-level
        // KeepAlive parse is a separate axis (codec-keep-alive). cfg-off the
        // body is empty and the binding declares that it simulates
        // (`SESSION_HOST_REALIZATION`).
        #[cfg(feature = "transport-keepalive")]
        {
            self.inner.note_action(|t| {
                t.start_keepalive_worker = t.start_keepalive_worker.saturating_add(1)
            });
            // The worker is the drive loops' keepalive deadline and the AP
            // pacer; both emit only while it is armed.
            self.link().arm_keepalive();
        }
    }

    #[inline]
    fn stop_keepalive_worker(&mut self) {
        #[cfg(feature = "transport-keepalive")]
        {
            self.inner.note_action(|t| {
                t.stop_keepalive_worker = t.stop_keepalive_worker.saturating_add(1)
            });
            self.link().set_keepalive_armed(false);
        }
    }

    #[inline]
    fn free_pool_slots(&mut self) {
        self.inner
            .note_action(|t| t.free_pool_slots = t.free_pool_slots.saturating_add(1));
    }

    #[inline(never)]
    fn set_close_reason_generic(&mut self) {
        self.stage_close_reason(CloseReason::Generic);
    }

    #[inline(never)]
    fn set_close_reason_invalid(&mut self) {
        self.stage_close_reason(CloseReason::Invalid);
    }

    // The machine stages the lease's reason only where the preset tells the peer of the expiry
    // (`lease-expiry-close`), so the generated trait has the method in that build alone.
    #[cfg(feature = "lease-expiry-close")]
    #[inline(never)]
    fn set_close_reason_expired(&mut self) {
        self.stage_close_reason(CloseReason::Expired);
    }
}

/// R311il — accept-side admission guards (§2.7), evaluated by the host
/// dispatcher (`poll_and_dispatch_one`) before it injects an
/// `InitSynReceived` / `OpenSynReceived` event into the engine-free FSM.
///
/// The three caps depend on HOST state (the cookie HMAC + the half-open
/// table + the token bucket), not on the triggering event's wire payload,
/// so they cannot be native `cond=` guards in the statechart; the
/// dispatcher PRE-CLASSIFIES, injecting the event only when admission
/// passes and dropping silently otherwise (no Close frame —
/// anti-amplification per the §2.7 trust-class matrix). Engine-free
/// successors of the retired R89 `register_guard_fns` Lua bindings.
///
/// Generic over `R: SessionRuntime` (Stage 2c): the guard reads the
/// `R::Mutex` staging slots through `R::with_mutex_mut`; `transport-unicast`
/// is AP-hosted today, so `TokioRuntime` is the only live `R`.
impl<R: SessionRuntime, T: TimeSource> SessionLinkActions<R, T> {
    /// R57 placeholder constant (`true`) pending the half-open cap-quota
    /// implementation round. Kept as a named method (not inlined as `true`
    /// in the dispatcher) so the admission structure stays explicit and
    /// the future quota check has a single edit point.
    pub fn half_open_cap_available(&self) -> bool {
        true
    }

    /// The form this session writes its Declares in and reads a peer's by, from the snapshot it was
    /// handed (`declare-qos-ext`): whether a Declare carries the `ext_qos` of a declaration.
    pub fn declare_form(&self) -> crate::policy::DeclareQosExt {
        self.params.policy.declare_qos_ext()
    }

    /// Whether this session answers an InitSyn with its configured cookie and holds what it
    /// negotiated itself (`handshake-cookie = fixed`), from the snapshot it was handed. Always,
    /// whatever the snapshot states, in a build without the stateless acceptor (`accept-cookie`,
    /// off in the zenoh-pico preset), which mints and reads no cookie.
    pub fn fixed_cookie(&self) -> bool {
        !cfg!(feature = "accept-cookie")
            || matches!(
                self.params.policy.handshake_cookie(),
                crate::policy::HandshakeCookie::Fixed
            )
    }

    /// `cookie_valid` under `handshake-cookie = fixed`: an accept is pending (its InitAck went
    /// out and no OpenSyn has been admitted since), and the OpenSyn's cookie is exactly the
    /// configured one, an absent cookie reading as an empty one. Nothing is decoded: the
    /// acceptor holds the state the cookie would have carried.
    #[cfg(feature = "session-unicast-accept")]
    fn fixed_cookie_echoed(&self) -> bool {
        let pending = self.fact_cookie_nonce(|slot| *slot == Some(FIXED_COOKIE_PENDING));
        if !pending {
            return false;
        }
        let configured: &[u8] = &self.params.cookie;
        self.fact_inbound_opensyn_cookie(|echoed| echoed.as_deref().unwrap_or(&[]) == configured)
    }

    /// R57 placeholder constant (`true`) pending the per-source
    /// token-bucket implementation round.
    pub fn accept_rate_token(&self) -> bool {
        true
    }

    /// R89 — the inbound half of R86's outbound cookie binding. The
    /// Initiator echoes the InitAck's cookie verbatim on OpenSyn, captured
    /// into `inbound_opensyn_cookie`; this admits it only if this node
    /// minted it (the MAC) in THIS handshake (the nonce). Mismatch ->
    /// `false` -> the dispatcher does not hand the engine `OpenSynReceived`, so
    /// no OpenAck goes out and the session does not reach Established; what
    /// the attempt does instead is `handshake-stray-message`'s (`drive.rs`).
    ///
    /// R2782 — the peer's zid is no longer an input. R86 bound the cookie to
    /// the zid held from the InitSyn; since R2769 the zid rides INSIDE the
    /// MAC'd payload, and since R2782 nothing holds it across the boundary.
    ///
    /// R311y813 — the expected value is re-derived from the SAME
    /// `cookie_nonce` slot the mint read, which is what makes
    /// this a check on THIS handshake rather than on the deploy: zenoh states
    /// the same rule as `input.cookie_nonce != cookie.nonce -> Unknown cookie`
    /// (`unicast/establishment/accept.rs:500-503`). An absent nonce denies,
    /// like every other absent input here — an acceptor that cannot tell which
    /// handshake it is in must not admit one.
    ///
    /// The counter increments on every invocation so tests can assert the
    /// guard actually fired (vs. R57's `bind_bool` placeholder which never
    /// executed any dynamic check).
    pub fn cookie_valid(&self) -> bool {
        self.note_action(|t| t.cookie_valid_check = t.cookie_valid_check.saturating_add(1));
        // A build without the accepting role keeps no echo, and no OpenSyn opens a session in it.
        #[cfg(feature = "session-unicast-accept")]
        if self.fixed_cookie() {
            return self.fixed_cookie_echoed();
        }
        self.minted_cookie_echoed()
    }

    /// `cookie_valid` under `handshake-cookie = stateless`: the OpenSyn echoes the cookie this
    /// node minted for this handshake (`accept-cookie`).
    #[cfg(all(feature = "accept-cookie", feature = "session-unicast-accept"))]
    fn minted_cookie_echoed(&self) -> bool {
        // Defensive: any missing material rejects. A well-formed handshake
        // populates every slot before this guard runs. Each slot is read in
        // its own with_mutex_mut (sequential, no nesting).
        //
        // R2782 — the peer's zid is NOT among them any more. It rides the
        // cookie's head and the acceptor lets go of it after InitAck, so at
        // this point there is no held copy to require, which is upstream's
        // position exactly: its OpenSyn check has only the cookie and the
        // nonce its driver carried.
        let echoed = match self.fact_inbound_opensyn_cookie(|s| s.clone()) {
            Some(c) => c,
            None => return false,
        };
        let nonce = match self.fact_cookie_nonce(|s| *s) {
            Some(n) => n,
            None => return false,
        };
        // R2769 — DECODE the cookie the peer handed back rather than
        // re-deriving a tag from what this acceptor still holds. The
        // difference is the atom's clause: a re-derivation reads the
        // acceptor's own memory and can therefore never stop depending on it,
        // while a decode takes the state OFF the wire. `decode_accept_cookie`
        // verifies the MAC over the whole payload before it parses a field,
        // so anything past this point is bytes this node minted.
        let Some(carried) = self.params.cookie_signing_key.decode(&echoed) else {
            return false;
        };
        // Upstream's rule, and the reason ONE value still crosses the
        // InitAck/OpenSyn boundary in memory: the MAC says "this node minted
        // it", the nonce says "in THIS handshake".
        // `io/zenoh-transport/src/unicast/establishment/accept.rs` @
        // `if input.cookie_nonce != cookie.nonce {` compares exactly this
        // pair, against a `u64` its own driver carries forward from
        // `SendInitAckOut`. wz's `cookie_nonce` slot is that carry, so
        // holding it is parity rather than the state this clause is about.
        // R2782 — and nothing else. The zid comparison that stood here was
        // TRANSITIONAL by its own note: it asked the carried zid to agree with
        // the held one while both existed, and "the round the held slots go"
        // is this one. The carrier's faithfulness is now witnessed where it
        // is used -- the rebuilt head IS what the session runs on.
        carried.nonce == nonce
    }

    /// A build without the stateless acceptor (`accept-cookie`) minted no cookie, so no echo is
    /// one it minted; its accepts are all held (`Self::fixed_cookie`) and never ask this. A build
    /// without the accepting role holds no accept to ask it for.
    #[cfg(not(all(feature = "accept-cookie", feature = "session-unicast-accept")))]
    fn minted_cookie_echoed(&self) -> bool {
        false
    }
}

// The declarations a session writes from their parts, held to the writer of the kind each names.
#[cfg(all(
    test,
    feature = "liveliness-token",
    any(not(feature = "alloc"), feature = "tx-lend-only")
))]
mod lent_declaration_tests {
    use super::LentDeclaration;
    use crate::tx_buf::{SliceTxBuf, TxBuf, TxSink, WireWrite};

    /// A token reply is written as the declaration of its own kind, whose envelope carries no
    /// `ext_qos`, and leaves at the QoS a message without one reads as; a final reply leaves at
    /// the declare QoS its envelope states. Turned red by a `TokenReply` arm that writes another
    /// declaration or swaps its two ids, a count that is not the written length, or a `qos` that
    /// answers the declare QoS for every kind.
    #[test]
    fn a_token_reply_is_written_as_the_declaration_of_its_kind() {
        let reply = LentDeclaration::TokenReply {
            interest_id: 7,
            token_id: 3,
            keyexpr: "lv/a",
        };
        let declaration = crate::declare::local_token::build_token_reply(3, "lv/a", 7)
            .expect("a short key is a declaration");
        let mut want_bytes = [0u8; 64];
        let mut want = SliceTxBuf::new(&mut want_bytes);
        wz_codecs::declare::DeclareWire::encode_form(&declaration, &mut TxSink::new(&mut want))
            .expect("the declaration is written");
        let mut got_bytes = [0u8; 64];
        let mut got = SliceTxBuf::new(&mut got_bytes);
        let form = crate::policy::DeclareQosExt::Stamped;
        reply
            .written_as(form)
            .write_wire(&mut TxSink::new(&mut got))
            .expect("the reply is written");
        assert_eq!(got.as_slice(), want.as_slice());
        assert_eq!(reply.encoded_len(form), want.as_slice().len());
        assert_eq!(
            reply.written_as(form).qos(),
            crate::sample::QosLevel::DEFAULT
        );
        assert_eq!(
            LentDeclaration::FinalReply { interest_id: 7 }
                .written_as(form)
                .qos(),
            crate::declare_ext_qos::QOS_DECLARE
        );
    }
}

#[cfg(all(test, feature = "tx-lend-only", wz_held_answer))]
mod held_answer_tests {
    use super::{holds_answer, HELD_ANSWER_SLOTS};
    use crate::ext_chain_role::ExtChainRole;
    use crate::policy::HandshakeStrayMessage;
    use crate::policy_binding::PolicyValue;

    /// A lend-only writer holds the acceptor's InitAck and the initiator's OpenSyn, the two
    /// answers a replay sends again, and only where the build's domain of
    /// `handshake-stray-message` allows the replay; never the InitSyn or the OpenAck, which no
    /// peer's repeat is answered with.
    #[test]
    fn a_lend_only_writer_holds_the_two_replayed_answers_only_where_the_domain_allows_it() {
        let replays = HandshakeStrayMessage::DOMAIN
            .contains_index(HandshakeStrayMessage::IgnoreAndReplay as usize);
        assert_eq!(HELD_ANSWER_SLOTS, usize::from(replays));
        assert_eq!(holds_answer(ExtChainRole::InitAck), replays);
        assert_eq!(holds_answer(ExtChainRole::OpenSyn), replays);
        assert!(!holds_answer(ExtChainRole::InitSyn));
        assert!(!holds_answer(ExtChainRole::OpenAck));
    }
}

#[cfg(test)]
mod duty_realization_tests {
    use super::SESSION_HOST_REALIZATION;
    use sce_rust_runtime::ActionRealization;

    /// Each feature whose absence empties a duty body of the binding, held
    /// on its own, so the build that drops one reads the one it dropped; and
    /// the build that has them all performs.
    #[test]
    fn a_build_declares_simulates_exactly_when_it_empties_a_duty_body() {
        #[cfg(not(feature = "session-unicast-open"))]
        assert_eq!(
            SESSION_HOST_REALIZATION,
            ActionRealization::Simulates,
            "send_init_syn and send_open_syn emit nothing without session-unicast-open"
        );
        #[cfg(not(feature = "codec-init-body"))]
        assert_eq!(
            SESSION_HOST_REALIZATION,
            ActionRealization::Simulates,
            "neither Init message is emitted without codec-init-body"
        );
        #[cfg(not(feature = "codec-open-body"))]
        assert_eq!(
            SESSION_HOST_REALIZATION,
            ActionRealization::Simulates,
            "neither Open message is emitted without codec-open-body"
        );
        #[cfg(not(feature = "codec-close"))]
        assert_eq!(
            SESSION_HOST_REALIZATION,
            ActionRealization::Simulates,
            "send_close_frame_with_reason emits nothing without codec-close"
        );
        #[cfg(not(feature = "transport-keepalive"))]
        assert_eq!(
            SESSION_HOST_REALIZATION,
            ActionRealization::Simulates,
            "start_keepalive_worker starts nothing without transport-keepalive"
        );
        #[cfg(all(
            feature = "session-unicast-open",
            feature = "codec-init-body",
            feature = "codec-open-body",
            feature = "codec-close",
            feature = "transport-keepalive"
        ))]
        assert_eq!(
            SESSION_HOST_REALIZATION,
            ActionRealization::Performs,
            "every duty body performs in this build, with the accepting role or without it: \
             the machine of a build without `session-unicast-accept` holds no accept duty"
        );
    }
}

// The bundle over a runtime of this crate's own, reading what `action-trace`,
// `reply-egress-gate` and the handshake bodies compile in. The bundle a test can build needs the
// heap profile and is not the slot profile's (`new_generic`).
#[cfg(all(
    test,
    feature = "alloc",
    not(feature = "session-slot"),
    any(
        feature = "action-trace",
        all(feature = "reply-egress-gate", feature = "codec-response"),
        feature = "codec-init-body",
        feature = "codec-open-body"
    )
))]
mod bundle_tests;

/// The session's namespace as the walk of a frame read where it lies asks it of each record
/// (`routing-namespace`): the INGRESS decorator under the facts' lock, which strips the record's
/// key in place to a range of the frame or drops the record.
#[cfg(all(feature = "routing-namespace", feature = "codec-frame"))]
pub(crate) struct NamespaceAdmit<'a, R: SessionRuntime, T: TimeSource>(
    pub(crate) &'a SessionLinkActions<R, T>,
);

#[cfg(all(feature = "routing-namespace", feature = "codec-frame"))]
impl<R: SessionRuntime, T: TimeSource> crate::namespace::LentIngress for NamespaceAdmit<'_, R, T> {
    fn push(&mut self, key: &mut wz_codecs::wireexpr::WireexprView<'_>) -> bool {
        self.0
            .admit_namespace(true, |ing| crate::namespace::LentIngress::push(ing, key))
    }

    fn keyed(&mut self, key: &mut wz_codecs::wireexpr::WireexprView<'_>) -> bool {
        self.0
            .admit_namespace(false, |ing| crate::namespace::LentIngress::keyed(ing, key))
    }

    #[cfg(feature = "codec-declare")]
    fn declare(&mut self, declare: &mut wz_codecs::declare::DeclareView<'_>) -> bool {
        self.0.admit_namespace(false, |ing| {
            crate::namespace::LentIngress::declare(ing, declare)
        })
    }

    fn interest(&mut self, interest: &mut wz_codecs::interest::InterestView<'_>) -> bool {
        self.0.admit_namespace(false, |ing| {
            crate::namespace::LentIngress::interest(ing, interest)
        })
    }
}
