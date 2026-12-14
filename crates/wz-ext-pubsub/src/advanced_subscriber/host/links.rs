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
//! sample comes before that, by the sample, which is dropped as the gate closes.
//!
//! A sample names the node its link reaches and not the link, so the gate is the node's. A second
//! link to a node that is reached already leaves the gate as it stands: closing it would drop what
//! the first link carries, whose history is in. The node's history is asked again all the same, as
//! nothing here tells a first link that lives from one that died and is not yet known to have: what
//! the dead one lost is in that answer, and a publisher that holds the new link back until it is
//! asked over it lets it go. Upstream stops no more for a source it has delivered from
//! (`state.last_delivered` above), and asks nothing at a second link, as its transport to a node is
//! one and its tokens come again only after the whole of it was lost. The gate goes with the last
//! link to the node.
//!
//! A sample whose link the engine does not name (one of the session's own, or a group's) is never
//! gated. The gates are rows of the subscriber's part, read and written in its column's turn alone ([`super::in_turn`]).
//!
//! [`AdvancedSubscriberOptions::link_history`]: super::super::options::AdvancedSubscriberOptions::link_history

use core::ffi::c_void;
use core::ptr::NonNull;

use alloc::sync::Arc;

use wz_capi_port::column::{Ask, AskOn, Entry};
use wz_capi_port::{EntityRow, Refusal, SessionApi};
use wz_session_core::face::{FaceEventKind, FaceRowSink, NumberedRow};
use wz_session_core::link_gate::{Admission, GateKey, GateTicket, LinkGates};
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
unsafe fn close<E: SubscriberHost>(shared: &Shared<E>, peer: GateKey, now: u64) -> bool {
    let until = now.saturating_add(u64::from(shared.timeout_ms));
    // SAFETY: the caller's.
    let Some(Ok(ticket)) = (unsafe { with_gates(shared, |gates| gates.close(peer, until)) }) else {
        return false;
    };
    // SAFETY: the caller's.
    if !unsafe { ask_soon(shared, ticket) } {
        // Nothing else would open it before its deadline.
        // SAFETY: the caller's.
        unsafe { with_gates(shared, |gates| gates.open(ticket)) };
    }
    true
}

/// Meet a face of `peer` that came up at `now`, `links` of them reaching the node as it is told,
/// the new one among them: where another does and a gate names the node, its history is asked once
/// more and the gate is left as it stands, and otherwise its gate closes ([`close`]). A gate a
/// sample of the face closed before waits on the get that sample asked.
///
/// # Safety
/// In the column's turn.
unsafe fn came<E: SubscriberHost>(shared: &Shared<E>, peer: GateKey, links: usize, now: u64) {
    // SAFETY: the caller's.
    let Some((admission, stands)) = (unsafe {
        with_gates(shared, |gates| {
            (gates.admits(&peer, now), gates.ticket_of(&peer))
        })
    }) else {
        return;
    };
    match (stands, admission) {
        (Some(ticket), _) if links > 1 => {
            // One that finds no place to wait in is not asked, and the gate keeps the end it has.
            // SAFETY: the caller's.
            unsafe { ask_soon(shared, ticket) };
        }
        (_, Admission::Closed) => {}
        _ => {
            // SAFETY: the caller's.
            unsafe { close(shared, peer, now) };
        }
    }
}

/// Ask the history get of the gate `ticket` names: kept for the walk around this one when a walk
/// holds the state, and asked now otherwise. `false` for one with no place left among the afters,
/// which is not asked.
///
/// # Safety
/// In the column's turn.
unsafe fn ask_soon<E: SubscriberHost>(shared: &Shared<E>, ticket: GateTicket) -> bool {
    let ask = Ask {
        tag: Finish::Link(ticket).tag(),
        on: AskOn::History,
        range: None,
    };
    // SAFETY: the caller's.
    let kept = unsafe {
        shared.with_afters(|afters| afters.walking.then(|| afters.push(After::Ask(ask)).is_ok()))
    };
    if let Some(kept) = kept {
        return kept;
    }
    // SAFETY: the caller's, and no walk holds the state.
    unsafe { ask_now(shared, ticket) };
    true
}

/// Ask the history of the node whose gate `ticket` names, of that node alone, if no later closing
/// or the going of the node's last face took the gate since: its end opens a gate still closed
/// ([`stops`]).
///
/// # Safety
/// In the column's turn, no walk holding the state.
pub(super) unsafe fn ask_now<E: SubscriberHost>(shared: &Shared<E>, ticket: GateTicket) {
    // SAFETY: the caller's.
    let Some(Some(peer)) = (unsafe { with_gates(shared, |gates| gates.key_of(ticket)) }) else {
        return;
    };
    let parameters = GetParameters::history(shared.contract, shared.late.0, shared.late.1);
    ask(shared, GetOn::Peer(peer), &parameters, Finish::Link(ticket));
}

/// `query` addressed to `peer` alone, over the link that reaches it: a node no link reaches is
/// asked nothing, and the get ends at once.
pub(super) fn addressed(query: QueryAsk<'_>, peer: GateKey) -> QueryAsk<'_> {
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

/// Watch the faces of `engine`'s session for the subscription `row` names: one that comes up asks
/// its node's history, its gate closed where no other face reaches the node, and the last to its
/// node that goes down lets go of the gate. Refused as the engine refuses a watch of its faces.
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
    // Read off the session as the change is told and not counted from the changes: a face that went
    // before another came, both told late, is not met as two. Before the turn, which holds the
    // session.
    let mut links = 0;
    wz_capi_port::each_peer(&*engine, |peer| {
        links += usize::from(peer.zid.to_padded() == face.zid);
    });
    in_turn(&engine, reach.row, |shared| {
        if kind == FaceEventKind::Up {
            // SAFETY: in the column's turn.
            unsafe { came(shared, face.zid, links, now) };
        } else if kind == FaceEventKind::Down && links == 0 {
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
