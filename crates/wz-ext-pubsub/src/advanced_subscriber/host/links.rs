// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The gate of each link a subscriber's live samples come over
//! ([`AdvancedSubscriberOptions::link_history`]): when a link comes up after the declaration, the
//! subscriber asks the history of the node at its far end alone, and DROPS every live sample that
//! link carries until that get ends, by its Final or by its timeout. The history comes first and
//! the live samples after it, and a sample the history already holds is not met twice.
//!
//! Upstream holds rather than drops: zenoh's subscriber keeps a new source's live samples while a
//! history get is out and hands them on in order once it ends
//! (`zenoh-ext/src/advanced_subscriber.rs` @
//! `if state.last_delivered.is_none() && states.global_pending_queries != 0 {`). A dropped sample
//! the history did not hold is a hole the machine reports, or recovers where it retransmits; a
//! publisher that sends a new link nothing live before the Final of that link's history query
//! sends none such.
//!
//! The links that stand at the declaration are asked by the startup get, so their gates stand
//! open. A link is met by its face coming up ([`SessionApi::watch_face_rows`]) or, when its first
//! sample comes before that, by the sample, which is dropped as the gate closes; a face that goes
//! down lets go of its gate. A sample whose link the engine does not name (one of the session's
//! own, or a group's) is never gated. The gates are rows of the subscriber's part, read and written
//! in its column's turn alone ([`super::in_turn`]).
//!
//! [`AdvancedSubscriberOptions::link_history`]: super::super::options::AdvancedSubscriberOptions::link_history

use core::ffi::c_void;
use core::ptr::NonNull;

use alloc::sync::Arc;

use wz_capi_port::column::{Ask, AskOn, Entry};
use wz_capi_port::{EntityRow, Refusal, SessionApi};
use wz_session_core::face::{FaceEventKind, FaceRowSink, NumberedRow};
use wz_session_core::link_gate::{Admission, GatePeer, GateTicket, LinkGates};
use wz_session_core::locality::Locality;
use wz_session_core::peer_target::NodeFallback;
use wz_session_core::query_parts::QueryAsk;
use wz_session_core::session_zid::SessionZid;

use super::super::plans::GetParameters;
use super::{ask, in_turn, After, Finish, GetOn, Shared, SubscriberHost};

/// The gates of one subscriber: a row for each node a link of its session reaches.
pub(super) type Gates = LinkGates<{ wz_session_core::caps::MAX_FACES }>;

/// `with` the gates of `shared`, borrowed for the call alone, where its subscriber asked for
/// them: `None` where it did not.
///
/// # Safety
/// In the column's turn, or before the subscription stands, while nothing else reaches the part;
/// `with` calls out to nothing that may walk the column.
unsafe fn with_gates<E: SubscriberHost, R>(
    shared: &Shared<E>,
    with: impl FnOnce(&mut Gates) -> R,
) -> Option<R> {
    // SAFETY: the caller's.
    unsafe { (*shared.links.get()).as_mut() }.map(with)
}

/// Whether `entry` stops at the gates of `shared` at the engine's time `now`: a live sample of
/// a link whose gate is closed, which is dropped, and the end of a link's history get, which opens
/// its gate. A sample of a link no gate names closes one and asks its history, and is dropped.
///
/// # Safety
/// In the column's turn: from a walk of the column, the one around it included.
pub(super) unsafe fn stops<E: SubscriberHost>(
    shared: &Shared<E>,
    entry: &Entry<'_>,
    now: u64,
) -> bool {
    match entry {
        Entry::Sample(sample) => {
            let Some(peer) = sample.link_peer.map(|zid| zid.to_padded()) else {
                return false;
            };
            // SAFETY: the caller's.
            let Some(admission) = (unsafe { with_gates(shared, |gates| gates.admits(&peer, now)) })
            else {
                return false;
            };
            match admission {
                Admission::Open => false,
                Admission::Closed => true,
                // SAFETY: the caller's.
                Admission::Unknown => unsafe { close(shared, peer, now) },
            }
        }
        Entry::GetEnd { tag } => match Finish::of_tag(*tag) {
            Finish::Link(ticket) => {
                // SAFETY: the caller's.
                unsafe { with_gates(shared, |gates| gates.open(ticket)) };
                true
            }
            _ => false,
        },
        _ => false,
    }
}

/// Close the gate of `peer`, a link newly met at `now`, until the get's timeout at the latest,
/// and ask that link's history: whether the gate closed. A table with no row free gates nothing,
/// and the link's samples pass.
///
/// # Safety
/// In the column's turn.
unsafe fn close<E: SubscriberHost>(shared: &Shared<E>, peer: GatePeer, now: u64) -> bool {
    let until = now.saturating_add(u64::from(shared.timeout_ms));
    // SAFETY: the caller's.
    let Some(Ok(ticket)) = (unsafe { with_gates(shared, |gates| gates.close(peer, until)) }) else {
        return false;
    };
    // SAFETY: the caller's.
    unsafe { ask_soon(shared, ticket) };
    true
}

/// Ask the history get of the closing `ticket` names: kept for the walk around this one when a
/// walk holds the state, and asked now otherwise. One with no place left among the afters is not
/// asked, and its gate opens, as nothing else would before its deadline.
///
/// # Safety
/// In the column's turn.
unsafe fn ask_soon<E: SubscriberHost>(shared: &Shared<E>, ticket: GateTicket) {
    let ask = Ask {
        tag: Finish::Link(ticket).tag(),
        on: AskOn::History,
        range: None,
    };
    // SAFETY: the caller's.
    let kept = unsafe {
        shared.with_afters(|afters| afters.walking.then(|| afters.push(After::Ask(ask)).is_ok()))
    };
    match kept {
        Some(true) => {}
        Some(false) => {
            // SAFETY: the caller's.
            unsafe { with_gates(shared, |gates| gates.open(ticket)) };
        }
        // SAFETY: the caller's, and no walk holds the state.
        None => unsafe { ask_now(shared, ticket) },
    }
}

/// Ask the history of the node whose gate `ticket` closed, of that node alone, if no later
/// closing or a face's going took the gate since: its end opens the gate ([`stops`]).
///
/// # Safety
/// In the column's turn, no walk holding the state.
pub(super) unsafe fn ask_now<E: SubscriberHost>(shared: &Shared<E>, ticket: GateTicket) {
    // SAFETY: the caller's.
    let Some(Some(peer)) = (unsafe { with_gates(shared, |gates| gates.peer_of(ticket)) }) else {
        return;
    };
    let parameters = GetParameters::history(shared.contract, shared.late.0, shared.late.1);
    ask(shared, GetOn::Peer(peer), &parameters, Finish::Link(ticket));
}

/// `query` addressed to `peer` alone, over the link that reaches it: a node no link reaches is
/// asked nothing, and the get ends at once.
pub(super) fn addressed(query: QueryAsk<'_>, peer: GatePeer) -> QueryAsk<'_> {
    QueryAsk {
        allowed_destination: Locality::Remote,
        target_peer: Some(SessionZid::from_array(peer)),
        node_fallback: NodeFallback::Nothing,
        ..query
    }
}

/// Open the gate of each node a link of `engine`'s session reaches now: the startup get asks
/// their history.
///
/// # Safety
/// Before the subscription stands: nothing but this declaration reaches the part.
pub(super) unsafe fn meet_links<E: SubscriberHost>(engine: &E, shared: &Shared<E>) {
    wz_capi_port::each_peer(&**engine, |peer| {
        // SAFETY: the caller's: the declaration holds the part alone. A table with no row left
        // meets the node by its first sample.
        unsafe { with_gates(shared, |gates| gates.open_known(peer.zid.to_padded())) };
    });
}

/// What a subscriber's watch of its session's faces reaches it by: the engine, held weakly, and the
/// subscription's row, whose column holds the gates.
struct FaceReach<E: SubscriberHost> {
    engine: E::Handle,
    row: EntityRow,
}

/// Watch the faces of `engine`'s session for the subscription `row` names: one that comes up
/// closes its node's gate and asks its history, and one that goes down lets go of its gate.
/// Refused as the engine refuses a watch of its faces.
pub(super) fn watch<E: SubscriberHost>(engine: &E, row: EntityRow) -> Result<u64, Refusal> {
    let reach = Arc::new(FaceReach::<E> {
        engine: E::downgrade(engine),
        row,
    });
    // SAFETY: the count given up is the `Arc`'s, never null; the reach is `Send` and `Sync`
    // (a weak hold of the engine and a row's name), stands while a count of it is held, and the
    // three functions tell, take and let go of a count of that `Arc`.
    let sink: FaceRowSink = unsafe {
        FaceRowSink::counted(
            NonNull::new_unchecked(Arc::into_raw(reach).cast_mut().cast::<c_void>()),
            tell_face::<E>,
            retain_reach::<E>,
            release_reach::<E>,
        )
    };
    engine.watch_face_rows(sink)
}

/// A face of `reach`'s session that came up or went, walked to its subscription's column once, at
/// the last of the rows the face is told by: what the gate reads of it, its node, is in each.
///
/// # Safety
/// `raw` is an `Arc<FaceReach<E>>`'s pointer, of which the caller holds a count for the call.
unsafe fn tell_face<E: SubscriberHost>(
    raw: *const c_void,
    kind: FaceEventKind,
    told: &NumberedRow,
) {
    let face = &told.row;
    // A group's members are reached by no link of their own, and their samples are not gated.
    if face.is_multicast || !face.is_last_of_face() {
        return;
    }
    // SAFETY: the caller's count holds the reach.
    let reach = unsafe { &*raw.cast::<FaceReach<E>>() };
    let Some(engine) = E::upgrade(&reach.engine) else {
        return;
    };
    let now = engine.now_ms();
    in_turn(&engine, reach.row, |shared| {
        if kind == FaceEventKind::Up {
            // SAFETY: in the column's turn; a gate already closed waits on the get it asked.
            let closed = unsafe { with_gates(shared, |gates| gates.admits(&face.zid, now)) }
                == Some(Admission::Closed);
            if !closed {
                // SAFETY: in the column's turn.
                unsafe { close(shared, face.zid, now) };
            }
        } else if kind == FaceEventKind::Down {
            // SAFETY: in the column's turn.
            unsafe { with_gates(shared, |gates| gates.forget(&face.zid)) };
        }
    });
}

/// Take one more count of the reach at `raw`.
///
/// # Safety
/// As [`tell_face`]'s.
unsafe fn retain_reach<E: SubscriberHost>(raw: *const c_void) {
    // SAFETY: the caller's.
    unsafe { Arc::increment_strong_count(raw.cast::<FaceReach<E>>()) };
}

/// Let go of one count of the reach at `raw`.
///
/// # Safety
/// `raw` is a count of an `Arc<FaceReach<E>>` the caller gives up, once.
unsafe fn release_reach<E: SubscriberHost>(raw: *mut c_void) {
    // SAFETY: the caller's.
    drop(unsafe { Arc::from_raw(raw.cast_const().cast::<FaceReach<E>>()) });
}
