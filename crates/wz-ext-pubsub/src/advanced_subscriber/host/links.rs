// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The history of the node each new link of a subscriber's session reaches
//! ([`AdvancedSubscriberOptions::link_history`]): when a link comes up after the declaration, the
//! subscriber asks the history of the node at its far end alone, and holds what is live over that link
//! back until that get ends, as zenoh's subscriber holds a new source's live samples while a history get
//! is out (`zenoh-ext/src/advanced_subscriber.rs` @
//! `if state.last_delivered.is_none() && states.global_pending_queries != 0 {`). The get is one of every
//! publisher's history to the machine, whatever it is asked of, so its answers are held back, passed on
//! and asked for again as the startup get's are.
//!
//! What is live over another link goes on meanwhile ([`Came::Beside`]): the history of the node that
//! link reaches is in, and with it that of every publisher behind it.
//!
//! The links that stand at the declaration are asked by the startup get. A link is met by its face
//! coming up ([`SessionApi::watch_face_rows`]) or, when its first sample comes before that, by the
//! sample. A node a second link reaches has its history asked again, as nothing here tells a first link
//! that lives from one that died and is not yet known to have: what the dead one lost is in that answer,
//! and a publisher that holds the new link back until it is asked over it lets it go. Upstream asks
//! nothing at a second link, as its transport to a node is one and its tokens come again only after the
//! whole of it was lost.
//!
//! A sample names the node its link reaches and not the link, so what is known of a link is kept by its
//! node: a row of [`LinkGates`], closed while the node's history is out and let go of with the last link
//! to the node. A sample whose link the engine does not name (one of the session's own, or a group's)
//! waits for no link's history. The rows are of the subscriber's part, read and written in its column's
//! turn alone ([`super::in_turn`]).
//!
//! [`AdvancedSubscriberOptions::link_history`]: super::super::options::AdvancedSubscriberOptions::link_history

use core::ffi::c_void;
use core::ptr::NonNull;

use alloc::sync::Arc;

use wz_capi_port::column::Entry;
use wz_capi_port::{Comers, EntityRow, NextNode, Refusal, SessionApi, ShortOf};
use wz_session_core::face::{FaceEventKind, FaceRowSink, NumberedRow};
use wz_session_core::link_gate::{Admission, GateKey, GateTicket, LinkGates};
use wz_session_core::session_zid::SessionZid;

use super::super::state::{Came, State};
use super::{ask_history, decide, in_turn, Asked, Finish, GetOn, Shared, SubscriberHost};

/// What a subscriber knows of its session's links: a row for each node one reaches.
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

/// Whether the subscriber of `shared` asks the history of the node each new link reaches.
///
/// # Safety
/// As [`with_gates`]'s.
pub(super) unsafe fn gates<E: SubscriberHost>(shared: &Shared<E>) -> bool {
    // SAFETY: the caller's.
    unsafe { with_gates(shared, |_| ()) }.is_some()
}

/// Read what `entry` says of the links of `shared`: how a live sample came, one over a link no row names
/// having its node's history asked first, and the end of such a history's get, whose row is told. A get
/// its link was cut from is asked once more where a link reaches the node, and otherwise what it brought
/// waits for the next link that comes ([`await_link`]), or for the history asked over one that came
/// since; one its link had no room for is asked again once it has some ([`ask_lapsed`]).
///
/// # Safety
/// In the column's turn: from a walk of the column, the one around it included.
pub(super) unsafe fn reads<E: SubscriberHost>(shared: &Shared<E>, entry: &Entry<'_>) -> Came {
    match entry {
        Entry::Sample(sample) => {
            let peer = sample.link_peer.map(|zid| zid.to_padded());
            // SAFETY: the caller's.
            let admission = unsafe {
                with_gates(shared, |gates| {
                    peer.map_or(Admission::Open, |peer| gates.admission(&peer, 0))
                })
            };
            match (admission, peer) {
                (Some(Admission::Open), _) => return Came::Beside,
                // SAFETY: the caller's.
                (Some(Admission::Unknown), Some(peer)) => unsafe { ask(shared, peer, true) },
                _ => {}
            }
        }
        Entry::GetEnd { tag, end } => {
            if let Finish::Link(ticket) = Finish::of_tag(*tag) {
                // SAFETY: the caller's.
                unsafe {
                    decide(shared, State::link_answered);
                    let short = end.short();
                    if short.has(ShortOf::TIMED_OUT) {
                        with_gates(shared, |gates| gates.open(ticket));
                    } else if short.has(ShortOf::UNASKED) {
                        with_gates(shared, |gates| gates.lapse(ticket));
                        ask_lapsed(shared);
                        if lacks_room(shared) {
                            await_link(shared);
                        }
                    } else if short.has(ShortOf::CUT) {
                        if !ask_now(shared, ticket, false) {
                            await_unless_asked(shared, ticket);
                        }
                    } else {
                        with_gates(shared, |gates| gates.open(ticket));
                    }
                }
            }
        }
        _ => {}
    }
    Came::Live
}

/// The get of the history `ticket` names ended with a message of its answer that may be lost
/// ([`GetOutcome::HOLED`](wz_capi_port::GetOutcome::HOLED)): it is asked for once more, and then for as long as the answers bring a new
/// sample ([`State::asks_link_holed`]). Where no link reaches the node now it waits as a cut one's does.
///
/// # Safety
/// In the column's turn.
pub(super) unsafe fn ask_holed<E: SubscriberHost>(shared: &Shared<E>, ticket: GateTicket) {
    // SAFETY: the caller's.
    unsafe {
        let Some(peer) = with_gates(shared, |gates| gates.key_of(ticket)).flatten() else {
            return await_unless_asked(shared, ticket);
        };
        if decide(shared, State::asks_link_holed) {
            // Its row stands, so it is closed.
            if let Some(Ok(ticket)) = with_gates(shared, |gates| gates.close(peer, u64::MAX)) {
                ask_now(shared, ticket, true);
            }
        }
    }
}

/// Have what the get of the history `ticket` names brought wait for the next link ([`await_link`]), but
/// where a later one of the node's was asked since.
///
/// # Safety
/// In the column's turn.
unsafe fn await_unless_asked<E: SubscriberHost>(shared: &Shared<E>, ticket: GateTicket) {
    // SAFETY: the caller's.
    unsafe {
        if !with_gates(shared, |gates| gates.is_superseded(ticket)).unwrap_or(false) {
            await_link(shared);
        }
    }
}

/// Whether a link had no room for its history's request.
///
/// # Safety
/// As [`with_gates`]'s.
unsafe fn lacks_room<E: SubscriberHost>(shared: &Shared<E>) -> bool {
    // SAFETY: the caller's.
    unsafe { with_gates(shared, |gates| gates.lapsed(None)) }.is_some_and(|peer| peer.is_some())
}

/// Ask the history of each node whose link had no room for its request and has some now, as the engine
/// tells it: a node with room since ([`SessionApi::node_after`], [`Comers::Roomed`]), any of them where
/// it names none. One that came by a new link is asked as that is told.
///
/// # Safety
/// In the column's turn; the gates are borrowed for no call of this.
pub(super) unsafe fn ask_lapsed<E: SubscriberHost>(shared: &Shared<E>) {
    // SAFETY: the caller's.
    while unsafe { lacks_room(shared) } {
        // SAFETY: the caller's.
        let since = unsafe { decide(shared, |state| state.nodes_at_ask()) };
        let next =
            E::upgrade(&shared.engine).map(|engine| engine.node_after(since, Comers::Roomed));
        let Some(NextNode::Came { count, node }) = next else {
            return;
        };
        // SAFETY: the caller's.
        unsafe {
            decide(shared, |state| state.note_room(count));
            let peer = node.map(|node| node.to_padded());
            let lapsed = with_gates(shared, |gates| gates.lapsed(peer.as_ref()));
            if let Some(Some(peer)) = lapsed {
                ask(shared, peer, false);
            }
        }
    }
}

/// A get of every node's history was asked, of those the engine had come to reach as it counted
/// `nodes` ([`SessionApi::nodes_came`]): each link that stands is asked nothing more for its coming up,
/// which may not be told yet. Each is met while the engine reached none past those, so one that came
/// after the get chose its links is asked as it is told.
///
/// # Safety
/// In the column's turn.
pub(super) unsafe fn every_link_asked<E: SubscriberHost>(
    engine: &E,
    shared: &Shared<E>,
    nodes: u32,
) {
    wz_capi_port::each_peer(&**engine, |peer| {
        if engine.nodes_came() == nodes {
            // SAFETY: the caller's.
            unsafe { with_gates(shared, |gates| gates.open_known(peer.zid.to_padded())) };
        }
    });
}

/// Ask the history of `peer` over a link newly met, its sources met anew where no other link reaches it
/// (`anew`). A table with no row free asks nothing.
///
/// # Safety
/// In the column's turn.
unsafe fn ask<E: SubscriberHost>(shared: &Shared<E>, peer: GateKey, anew: bool) {
    // The get's end opens the gate, which every get has.
    // SAFETY: the caller's.
    let Some(Ok(ticket)) = (unsafe { with_gates(shared, |gates| gates.close(peer, u64::MAX)) })
    else {
        return;
    };
    // SAFETY: the caller's.
    unsafe {
        if anew {
            decide(shared, |state| state.node_came_anew(&peer));
        }
        ask_now(shared, ticket, false);
    }
}

/// Meet a face of `peer` that came up, `links` of them reaching the node as it is told, the new one
/// among them: its history is asked, but where a sample of the face had it asked before, or it was
/// asked with every node's ([`every_link_asked`]).
///
/// # Safety
/// In the column's turn.
unsafe fn came<E: SubscriberHost>(shared: &Shared<E>, peer: GateKey, links: usize) {
    // SAFETY: the caller's.
    let known = unsafe {
        with_gates(shared, |gates| match gates.admission(&peer, 0) {
            Admission::Open if gates.is_known(&peer) => Admission::Closed,
            admission => admission,
        })
    };
    let beside = links > 1 && known != Some(Admission::Unknown);
    if beside || known != Some(Admission::Closed) {
        // SAFETY: the caller's.
        unsafe { ask(shared, peer, !beside) };
    }
}

/// Ask the history of the node whose row `ticket` names, of that node alone, if no later ask or the
/// going of the node's last face took the row since: whether it was asked, `again` for what an answer
/// of it may have left out. What waited for a node to ask ([`await_link`]) waits for this one's answer
/// from here, but while another's link has no room.
///
/// # Safety
/// In the column's turn; the gates are borrowed for no call of this.
unsafe fn ask_now<E: SubscriberHost>(shared: &Shared<E>, ticket: GateTicket, again: bool) -> bool {
    // SAFETY: the caller's.
    let Some(Some(peer)) = (unsafe { with_gates(shared, |gates| gates.key_of(ticket)) }) else {
        return false;
    };
    let on = GetOn::Peer(SessionZid::from_array(peer));
    // SAFETY: the caller's.
    unsafe {
        decide(shared, |state| state.ask_link(again));
        note_room(shared);
        let asked = ask_history(shared, on, Finish::Link(ticket), false) != Asked::Nobody;
        if asked && !lacks_room(shared) {
            decide(shared, State::node_asked_by_link);
        }
        asked
    }
}

/// Note the nodes the engine came to reach, before a link is asked: one that gets room for its request
/// comes after them. Not while another waits for room, which may have come untold.
///
/// # Safety
/// In the column's turn; the gates are borrowed for no call of this.
unsafe fn note_room<E: SubscriberHost>(shared: &Shared<E>) {
    // SAFETY: the caller's.
    if unsafe { lacks_room(shared) } {
        return;
    }
    if let Some(engine) = E::upgrade(&shared.engine) {
        // SAFETY: the caller's.
        unsafe { super::note_nodes(shared, &engine) };
    }
}

/// Have what a history cut short brought of the sources ordered by time wait for the next link that
/// comes, whose node is asked as it does ([`State::await_node`]).
///
/// # Safety
/// In the column's turn; the gates are borrowed for no call of this.
pub(super) unsafe fn await_link<E: SubscriberHost>(shared: &Shared<E>) {
    if let Some(engine) = E::upgrade(&shared.engine) {
        // SAFETY: the caller's.
        unsafe {
            note_room(shared);
            super::wait_for_node(shared, &engine);
        }
    }
}

/// Know each node a link of `engine`'s session reaches now, whose history the startup get asks.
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
/// its node's history, and the last to its node that goes down lets go of the node's row. Refused as the
/// engine refuses a watch of its faces.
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
/// the last of the rows the face is told by: what is read of it, its node, is in each.
///
/// # Safety
/// `raw` is an `Arc<FaceReach<E>>`'s pointer, of which the caller holds a count for the call.
unsafe fn tell_face<E: SubscriberHost>(
    raw: *const c_void,
    kind: FaceEventKind,
    told: &NumberedRow,
) {
    let face = &told.row;
    // A group's members are reached by no link of their own, and their samples name none.
    if face.is_multicast || !face.is_last_of_face() {
        return;
    }
    // SAFETY: the caller's count holds the reach.
    let reach = unsafe { &*raw.cast::<FaceReach<E>>() };
    let Some(engine) = E::upgrade(&reach.engine) else {
        return;
    };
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
            unsafe { came(shared, face.zid, links) };
        } else if kind == FaceEventKind::Down && links == 0 {
            // SAFETY: in the column's turn.
            unsafe { with_gates(shared, |gates| gates.forget(&face.zid)) };
        } else if kind == FaceEventKind::Down {
            // The link that stands may be one that came as this went, told already and taken for the
            // one asked with every node's.
            // SAFETY: in the column's turn.
            unsafe {
                if with_gates(shared, |gates| gates.is_known(&face.zid)).unwrap_or(false) {
                    ask(shared, face.zid, false);
                }
            }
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
