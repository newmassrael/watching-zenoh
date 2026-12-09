// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The faces a session adds beside the dial role's, a link taken off a port or one it dials
//! besides: a build that listens (`listen`), whose faces' peers share the session's pools. A
//! session that only dials holds its dial role's face alone, and its text has none of this.

use super::*;
use wz_capi_port::EngineCallbacks;
use wz_runtime_coop::faces::{Dial, DialNamed, NodeZid};
use wz_runtime_coop::stream_link::DialPeer;
// The work form's engine names these for every build; a read that steps each face where it lies
// names them here.
use wz_session_core::link_life::{LinkInput, LinkPhase};
use wz_session_core::locator_directory::LocatorText;

/// Where the endpoints a session dials stand besides the one its dial role's face settled on
/// ([`DialSet::Every`]): each is owed a face of its own once that face is up or held, dialled
/// again while what is left of the open's retry lasts, as zenoh-pico's peer adds the connect
/// locators besides the one its transport opened to (`vendor/zenoh-pico/src/net/session.c` @
/// `z_result_t ret = _z_add_peers(&_Z_RC_IN_VAL(zn)->_tp, zid, &pending_peers, config, connect_exit_on_failure);`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Besides {
    /// The session's endpoints are alternatives, or it dials one at most: none is owed a face.
    Unowed,
    /// The endpoints besides the settled one are owed their faces.
    Owed,
    /// They were dialled: `dialled` of them, of whose faces `up` came up.
    Dialled {
        /// How many endpoints were owed a face.
        dialled: u16,
        /// How many of their faces came up.
        up: u16,
    },
}

impl Besides {
    /// Where a session that dials `dials` endpoints, held as `set` says, stands at its open.
    pub(super) fn at_open(set: DialSet, dials: usize) -> Self {
        if set == DialSet::Every && dials > 1 {
            Self::Owed
        } else {
            Self::Unowed
        }
    }
}

/// Why a link taken off a port was given no face ([`AddedFaces::take_face`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Untaken {
    /// As many handshakes are under way as `accept_pending` admits: the session refuses the
    /// connection before reading it, as upstream refuses one past its pending handshakes.
    Handshaking,
    /// The session holds as many links as it may: `max_faces`, the places of its faces, or the
    /// memory of a face's row. What the peer is told is the session's `link-refusal` policy.
    Full,
}

/// A face taken beside the dial role's: its place in the table of faces, its link dialled or
/// accepted, and the room the session keeps for it.
pub(super) trait AddedFaces<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>
{
    /// The row of the endpoint the dial role's face settled on, up or held, while the endpoints
    /// besides it are owed their faces ([`Besides::Owed`]); `None` before that face settles, and
    /// once they were dialled.
    fn besides_due(&self) -> Option<usize>;

    /// Whether a face dialled besides the dial role's is still dialling or in its handshake, once
    /// the endpoints besides the settled one were dialled: what an open that waits for its links
    /// waits for, as zenoh-pico's open adds each peer before it returns. A link taken off a port
    /// in its handshake is counted too; each is bounded by its handshake's deadline. Where the
    /// open is told to fail on an endpoint it does not reach (`OpenPersistence::connect_required`),
    /// a face waiting to dial again is counted as well, as pico's open then retries its peers
    /// itself until its timeout (`vendor/zenoh-pico/src/transport/manager.c` @
    /// `if (!_z_backoff_sleep(&pending_peers->_start, pending_peers->_timeout_ms, &pending_peers->_sleep_ms)) {`);
    /// otherwise those are left to the reads, as pico leaves them to its background task.
    fn besides_pending(&self) -> bool;

    /// Whether an open told to fail on an endpoint it does not reach
    /// (`OpenPersistence::connect_required`) reached fewer of those dialled besides the dial
    /// role's than it dialled: pico's open then fails with partial connectivity
    /// (`vendor/zenoh-pico/src/net/session.c` @ `return _Z_ERR_TRANSPORT_OPEN_PARTIAL_CONNECTIVITY;`).
    /// Read once nothing is pending (`Self::besides_pending`).
    fn besides_short(&self) -> bool;

    /// Dial each of the session's own endpoints besides the one its dial role's face settled on as
    /// a face of its own, once that face is up or held ([`Self::besides_due`]): the earlier rows
    /// that did not answer the dial role among them, each dialled again while what is left of the
    /// dial role's retry lasts, as zenoh-pico's peer adds every connect locator still pending with
    /// what its first walk left of its timeout (`vendor/zenoh-pico/src/net/session.c` @
    /// `pending_peers._timeout_ms = remaining_timeout_ms;`); one past `max_faces`, or not
    /// reached, is passed over, as pico's peer open goes on past a peer it could not add.
    /// `make_row` and `hold` are the read's, as [`Self::dial_named`] takes them.
    fn dial_besides(&mut self, make_row: impl FnMut(&Self, usize) -> bool, hold: impl FnMut(usize));

    /// Dial the session's own endpoint in `row` as a face of its own beside the dial role's, its
    /// life dialling that endpoint again while `retry` lasts and going after
    /// (`LinkRole::Added`). The first dial is begun here, as [`Self::dial_named`] begins its; one
    /// the network refuses at once is the face's first try, which a retry that lasts dials again
    /// at its pace, and which refuses the face otherwise. Refused as [`Self::dial_named`] is.
    fn dial_added(
        &mut self,
        row: usize,
        retry: OpenRetry,
        make_row: impl FnOnce(&Self, usize) -> bool,
        hold: impl FnOnce(usize),
    ) -> Result<(), Refusal>;

    /// Dial `named` as a face of its own beside the dial role's, for the node `node` names where it
    /// names one, and return the id it is known by:
    /// the dial begun here and asked at each step, the face's life dialling its one endpoint once.
    /// `make_row` makes the read's row of the place the face is given before anything is dialled,
    /// and answers whether it did (`Session::make_row`); `hold` has the read turn the face
    /// from its next turn on. Refused when the session holds as many faces as `max_faces`
    /// admits, the row is not made, or the dial is not begun.
    fn dial_named(
        &mut self,
        named: LocatorText,
        node: Option<NodeZid>,
        make_row: impl FnOnce(&Self, usize) -> bool,
        hold: impl FnOnce(usize),
    ) -> Result<FaceId, Refusal>;

    /// Give a link taken off a port a face of its own whose link the read that took it makes in
    /// the face's place itself (`Session::accept_links`): the face's tables and its record,
    /// with no link yet, at a free row of the face table, whose place is handed back. Refused
    /// with [`Untaken::Full`] when the session holds as many faces as `max_faces` admits, or no
    /// set of tables or place left, and with [`Untaken::Handshaking`] while as many handshakes
    /// are under way as `accept_pending` admits (`Self::hold_ports_while_handshaking`). `make_row` makes the read's row of the place the
    /// face is given, and answers whether it did (`Session::make_row`). The face is numbered by `port`, the row of
    /// the port that took the link in the list the session listens on (`link_sets::taken`).
    fn take_face(
        &mut self,
        port: usize,
        make_row: impl FnOnce(&Self, usize) -> bool,
    ) -> Result<usize, Untaken>;

    /// Whether as many links taken off a port are in their handshake as `accept_pending` admits.
    fn handshakes_full(&self) -> bool;

    /// Hold the ports the session listens on while as many handshakes of taken links are under
    /// way as `accept_pending` admits, and let them go once fewer are
    /// (`LinkSupervisor::hold_ports`): a connection past the handshakes waits on its port until
    /// one ends, rather than be taken and closed unread, as zenoh-pico's accept task takes no
    /// connection while it runs a handshake. Under the session's `accept-pending-close` policy
    /// the ports are never held: a connection past the handshakes is taken and closed unread
    /// (`Self::take_face`), as zenoh closes a link past `accept_pending`
    /// (`io/zenoh-transport/src/unicast/manager.rs` @
    /// `tracing::trace!("Closing link for preventing potential DoS: {}", link);`). Asked before
    /// connections are taken and before each wait, so a handshake that ended between them lets
    /// the ports go for the next. A client's ports are held for its whole life: its listener is
    /// bound and serves nobody, as zenoh's client routes over the one face it dialled
    /// (`zenoh/src/net/routing/hat/client/mod.rs` @
    /// `debug_assert_eq!(self.owned_faces(ctx.tables).count(), 1);`). Whether the ports are held.
    ///
    /// Out of line: every wait asks it, and a turn and a read's wait each took a copy of its walk
    /// of the faces.
    fn hold_ports_while_handshaking(&mut self) -> bool;

    /// Whether the table holds as many faces as `max_faces` admits beside the dial role's, a place
    /// kept for a departed face counted among them (`EngineHalf::keep_departed`): it is not given up, so
    /// the face is refused, and counted apart when the departures untold alone fill the table
    /// (`told`). Each call that answers `true` is one refusal.
    fn faces_full(&mut self) -> bool;

    /// The key of the face numbered `id` were it taken beside the dial role's now: at the first
    /// place of the face table no face holds. `None` where every place is held, a departed face's
    /// kept for what it still owes among them.
    fn place_for(&self, id: FaceId) -> Option<HeldFace>;

    /// Add a face, with no link yet, at the free place `held` names: its link is placed in its row
    /// once made. It is told the session's declarations at the session's pace, as every face is,
    /// those of an entity limited to a set when `slot` is of the set. Its life is `life`: the
    /// times it is counted in, its role beside the dial role's and how many endpoints it walks,
    /// not opened yet; its tables are built in its record. Whether the face was placed: a place
    /// the table has no room at, which the callers refuse before they make the face, is not.
    fn push_face(
        &mut self,
        held: HeldFace,
        life: (LinkTimes, LinkRole, usize),
        slot: wz_session_core::link_restriction::FaceLink,
    ) -> bool;

    /// Count the face at `at` as come up where it is one dialled besides the dial role's.
    fn note_besides_up(&mut self, at: usize);

    /// Keep the taken face at `at` of `session`, whose link went, as a departed place while it is
    /// still owed (`registry::place_is_owed`): its departure untold to the watchers of the faces,
    /// or its lost link's tokens unretracted to the liveliness subscribers. Its place keeps its
    /// set, which no walk or lookup of the faces reads but the tokens' retraction, and is taken by
    /// no face meanwhile; both go together once it is owed nothing (`Self::let_go_if_spent`).
    /// `false` for a face owed nothing, and for the dial role's, which stays.
    #[cfg(any(feature = "connectivity", feature = "liveliness"))]
    fn keep_departed(&mut self, at: usize) -> bool;

    /// Let go of the place at `at` of `session`, with its set, when it is a departed face's owed
    /// nothing (`registry::place_is_spent`).
    #[cfg(any(feature = "connectivity", feature = "liveliness"))]
    fn let_go_if_spent(&mut self, at: usize);

    /// Let go of each departed face's place of `session` its lost link's tokens were all
    /// retracted from, where it is owed nothing else: what a retraction that handed the last of a
    /// face's tokens leaves.
    #[cfg(feature = "liveliness")]
    fn let_go_retracted(&mut self);
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    AddedFaces<L, C, Abi> for EngineState<L, C, Abi>
{
    fn besides_due(&self) -> Option<usize> {
        if self.engine.besides != Besides::Owed {
            return None;
        }
        let place = self.faces.place(0)?;
        let life = place.face.life(place.row)?;
        matches!(life.phase(), LinkPhase::Up | LinkPhase::Held).then(|| life.endpoint_row())
    }

    fn besides_pending(&self) -> bool {
        let required = self.engine.config.persistence.connect_required;
        matches!(self.engine.besides, Besides::Dialled { .. })
            && self.faces.placed().any(|(_, place)| {
                place.row.id != DIAL_FACE
                    && match place.row.life.phase() {
                        LinkPhase::Dialing { .. } | LinkPhase::Handshaking { .. } => true,
                        LinkPhase::Backoff { .. } => required,
                        _ => false,
                    }
            })
    }

    fn besides_short(&self) -> bool {
        self.engine.config.persistence.connect_required
            && matches!(self.engine.besides, Besides::Dialled { dialled, up } if up < dialled)
    }

    fn dial_besides(
        &mut self,
        mut make_row: impl FnMut(&Self, usize) -> bool,
        mut hold: impl FnMut(usize),
    ) {
        let Some(settled) = self.besides_due() else {
            return;
        };
        let now_us = self.now_us();
        let retry = self
            .faces
            .get(0)
            .map_or(OpenRetry::Once, |place| place.row.life.retry_left(now_us));
        let dials = self.engine.transport.endpoints.dials();
        let dialled = u16::try_from(dials.saturating_sub(1)).unwrap_or(u16::MAX);
        self.engine.besides = Besides::Dialled { dialled, up: 0 };
        for row in (0..dials).filter(|row| *row != settled) {
            let _ = self.dial_added(row, retry, &mut make_row, &mut hold);
        }
    }

    fn dial_added(
        &mut self,
        row: usize,
        retry: OpenRetry,
        make_row: impl FnOnce(&Self, usize) -> bool,
        hold: impl FnOnce(usize),
    ) -> Result<(), Refusal> {
        let Ok(endpoint) = u16::try_from(row) else {
            return Err(Refusal::FacesFull);
        };
        if self.faces_full() {
            return Err(Refusal::FacesFull);
        }
        let id = self.engine.transport.links.next_face_id();
        let Some(held) = self.place_for(id) else {
            return Err(Refusal::FacesFull);
        };
        if !make_row(self, held.at()) {
            return Err(Refusal::FacesFull);
        }
        let peer = DialPeer::in_row(self.engine.transport.endpoints.dial_text(row), row);
        let begun = self.engine.transport.begin_dial(peer);
        if let (Err(why), OpenRetry::Once) = (&begun, retry) {
            return Err(*why);
        }
        self.engine.transport.links.advance_face_id();
        let at = held.at();
        let times = LinkTimes {
            open_retry: retry,
            ..self.link_times()
        };
        let life = (
            times,
            LinkRole::Added { row: endpoint },
            self.engine.transport.endpoints.dials(),
        );
        if !self.push_face(held, life, super::link_sets::attached()) {
            return Err(Refusal::FacesFull);
        }
        let answer = match begun {
            Ok(begun) => {
                // The dial reaches the session's own endpoint in the life's row, so it names none
                // apart (`Dial::begun`).
                self.engine
                    .transport
                    .links
                    .put_dial(&mut self.faces, at, Dial::begun(begun));
                LinkInput::DialPending
            }
            Err(_) => LinkInput::DialRefused,
        };
        hold(at);
        let now_us = self.now_us();
        if let Some(place) = self.faces.get_mut(at) {
            // The life dials its endpoint at its open, the dial begun above; a refusal waits at
            // the retry's pace, the read looking at the life once it is due.
            let _ = place.row.life.input(LinkInput::Open, now_us);
            let _ = place.row.life.input(answer, now_us);
        }
        Ok(())
    }

    fn dial_named(
        &mut self,
        named: LocatorText,
        node: Option<NodeZid>,
        make_row: impl FnOnce(&Self, usize) -> bool,
        hold: impl FnOnce(usize),
    ) -> Result<FaceId, Refusal> {
        // A face past `max_faces` would have no buffers: the arena holds the links of as many
        // faces as the config admits, and an accepted link past them is closed unread.
        if self.faces_full() {
            return Err(Refusal::FacesFull);
        }
        let id = self.engine.transport.links.next_face_id();
        let Some(held) = self.place_for(id) else {
            return Err(Refusal::FacesFull);
        };
        // The read's row of the place is made before the place takes the face, and before anything
        // is dialled: where the tables take their memory on use, one the allocator has no room for
        // is refused as a face past `max_faces` is.
        if !make_row(self, held.at()) {
            return Err(Refusal::FacesFull);
        }
        // The dial is begun here and asked at each step, as the dial role's is: the session is
        // held here, and a connection is not waited for while it is.
        let begun = self
            .engine
            .transport
            .begin_dial(DialPeer::of(named.as_str()))?;
        self.engine.transport.links.advance_face_id();
        let at = held.at();
        // Its life dials its one endpoint once: the dial begun above is that dial, under way, and
        // its answer is asked at the steps that follow.
        let life = (self.link_times(), LinkRole::Taken, 1);
        if self.push_face(held, life, super::link_sets::attached()) {
            self.engine.transport.links.put_dial(
                &mut self.faces,
                at,
                Dial::named(
                    match node {
                        Some(node) => DialNamed::for_node(named, node),
                        None => DialNamed::apart(named),
                    },
                    begun,
                ),
            );
            hold(at);
            let now_us = self.now_us();
            if let Some(place) = self.faces.get_mut(at) {
                let _ = place.row.life.input(LinkInput::Open, now_us);
                let _ = place.row.life.input(LinkInput::DialPending, now_us);
            }
        }
        Ok(id)
    }

    fn take_face(
        &mut self,
        port: usize,
        make_row: impl FnOnce(&Self, usize) -> bool,
    ) -> Result<usize, Untaken> {
        if self.handshakes_full() {
            return Err(Untaken::Handshaking);
        }
        if self.faces_full() {
            return Err(Untaken::Full);
        }
        let id = self.engine.transport.links.next_face_id();
        let held = self.place_for(id).ok_or(Untaken::Full)?;
        // The read's row of the place is made before the place takes a face: one the allocator has
        // no room for refuses the link.
        if !make_row(self, held.at()) {
            return Err(Untaken::Full);
        }
        self.engine.transport.links.advance_face_id();
        let at = held.at();
        let life = (self.link_times(), LinkRole::Taken, 0);
        if self.push_face(held, life, super::link_sets::taken(port)) {
            Ok(at)
        } else {
            Err(Untaken::Full)
        }
    }

    fn handshakes_full(&self) -> bool {
        let pending = self
            .faces
            .placed()
            .filter(|(_, place)| {
                place.row.id != DIAL_FACE
                    && matches!(place.row.life.phase(), LinkPhase::Handshaking { .. })
            })
            .count();
        pending >= self.engine.config.accept_pending
    }

    #[inline(never)]
    fn hold_ports_while_handshaking(&mut self) -> bool {
        let held = self.engine.config.whatami == WhatAmI::Client
            || (self.handshakes_full() && !self.engine.policy.accept_pending_close());
        self.engine.transport.links.hold_ports(held);
        held
    }

    fn faces_full(&mut self) -> bool {
        // A refusal the departures untold make is counted apart: no place is kept for them
        // beside `max_faces`, so a slow watcher of the faces turns faces away, and this says so.
        #[cfg(feature = "connectivity")]
        if self.full_for_untold() {
            self.note_refused_for_untold();
        }
        self.faces.faces().count() > self.engine.config.max_faces
    }

    fn place_for(&self, id: FaceId) -> Option<HeldFace> {
        let at = self.faces.first_free_place()?;
        Some(HeldFace::new(at, id))
    }

    fn push_face(
        &mut self,
        held: HeldFace,
        life: (LinkTimes, LinkRole, usize),
        slot: wz_session_core::link_restriction::FaceLink,
    ) -> bool {
        let Self {
            engine: EngineHalf { transport, .. },
            faces,
            matching,
            ..
        } = self;
        let at = held.at();
        // The face's row first, its life and its tables where they lie in the session's table of
        // faces, its record free, then the face, built in its record where it lies.
        // SAFETY: `make_place` writes the place whole, the row's set columns by the sets' maker.
        let row = unsafe {
            faces.take(at, FaceKind::Taken, |row, sets| {
                registry::make_place(
                    row,
                    held.id(),
                    life,
                    slot,
                    |set| sets.make_set(at, set),
                    // The face's record is built as its link is placed in it.
                    |record| {
                        record.write(wz_runtime_coop::faces::TablePlace::free());
                    },
                );
            })
        };
        if row.is_none() {
            return false;
        }
        let Some(place) = transport.links.vacant_place(faces, at) else {
            // The row is the table's taken just above, free of a face, so this is not reached;
            // were it, the row goes as a refused place's does.
            faces.let_go(at);
            return false;
        };
        // SAFETY: nothing else reaches the place.
        let placed = place
            .fill(|place| unsafe { Face::make_in(place, Link::Idle) })
            .is_some();
        if placed {
            matching.wrote();
        } else {
            faces.let_go(at);
        }
        placed
    }

    fn note_besides_up(&mut self, at: usize) {
        let added = self
            .faces
            .get(at)
            .is_some_and(|place| matches!(place.row.life.role(), LinkRole::Added { .. }));
        if let (true, Besides::Dialled { up, .. }) = (added, &mut self.engine.besides) {
            *up = up.saturating_add(1);
        }
    }

    #[cfg(any(feature = "connectivity", feature = "liveliness"))]
    fn keep_departed(&mut self, at: usize) -> bool {
        let Some((id, owed)) = self
            .faces
            .get(at)
            .map(|place| (place.row.id, registry::place_is_owed(place)))
        else {
            return false;
        };
        if id == DIAL_FACE || !owed {
            return false;
        }
        // The face is not dialled again: its life, closed with its link, moves no more. Let go of
        // through the faces, which keep what the link counted.
        self.engine
            .transport
            .links
            .put_link(&mut self.faces, at, Link::Idle);
        self.departed.remove_face(
            #[cfg(feature = "query")]
            tables_mut(&mut self.app),
            &self.matching,
            HeldFace::new(at, id),
        );
        if let Some(place) = self.faces.get_mut(at) {
            place.told.departed = true;
        }
        true
    }

    #[cfg(any(feature = "connectivity", feature = "liveliness"))]
    fn let_go_if_spent(&mut self, at: usize) {
        let spent = self.faces.face(at).is_some()
            && self.faces.get(at).is_some_and(registry::place_is_spent);
        if spent {
            self.engine.transport.links.drop_face(&mut self.faces, at);
            self.faces.let_go(at);
        }
    }

    #[cfg(feature = "liveliness")]
    fn let_go_retracted(&mut self) {
        for at in 1..self.faces.places() {
            self.let_go_if_spent(at);
        }
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// Dial `endpoint` as a face of its own, beside the dial role's, and return the id it is
    /// known by. What the session declares is declared over it once its handshake completes (the
    /// session steps it as it does the first face's), what is declared after goes to it too, a
    /// publish and a get reach its peer, and what its peer declares counts with the others'. It
    /// is dialled once: a link that is lost or never completes takes the face with it, where the
    /// dial role's face is dialled again. [`OpenError::Unreachable`] when the session is closed,
    /// the endpoint's text is longer than `MAX_LOCATOR_LEN`, the session holds as many faces as
    /// `max_faces` admits, or the endpoint is not reached; the refusal names the endpoint as one
    /// named apart from the config ([`EndpointAt::Named`]), whose text the caller holds.
    pub fn attach_face(&self, endpoint: &str) -> Result<u64, OpenError> {
        self.attach(endpoint, None)
    }

    /// [`Self::attach_face`] for the node of zid `node`, in its sixteen-byte form: a link whose
    /// peer answers its InitAck with another zid closes before its Open and takes the face with
    /// it, as upstream opens a link to a node it scouted
    /// (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `match manager.open_transport_unicast_with_zid(endpoint, zid).await {`).
    pub fn attach_face_for(&self, endpoint: &str, node: NodeZid) -> Result<u64, OpenError> {
        self.attach(endpoint, Some(node))
    }

    /// Dial `endpoint` as a face beside the dial role's, for `node` where it names one.
    fn attach(&self, endpoint: &str, node: Option<NodeZid>) -> Result<u64, OpenError> {
        let refused = |why| OpenError::Unreachable(EndpointRefusal::new(EndpointAt::Named, why));
        let Some(mut guard) = self.live() else {
            return Err(refused(Refusal::SessionClosed));
        };
        // A session whose transport is its group holds no unicast link beside it where the build
        // holds a group or links, not both.
        #[cfg(all(feature = "group", not(feature = "multicast-beside-unicast")))]
        if !guard.0.engine.config.groups.is_empty() {
            return Err(refused(Refusal::GroupBesideLinks));
        }
        // The dial keeps the endpoint's text as its own, in a row's length, as the open keeps the
        // config's: no memory of the heap after the open.
        let Ok(named) = LocatorText::try_from(endpoint) else {
            return Err(refused(Refusal::TextTooLong));
        };
        self.dial_named(&mut guard.0, named, node).map_err(refused)
    }

    /// [`AddedFaces::dial_named`] with the read's row of the face's place made and the face held by the
    /// read where the read steps each face itself; a build whose links are tasks makes neither.
    pub(super) fn dial_named(
        &self,
        core: &mut EngineState<L, C, Abi>,
        named: LocatorText,
        node: Option<NodeZid>,
    ) -> Result<FaceId, Refusal> {
        {
            core.dial_named(
                named,
                node,
                |core, at| self.make_row(core, at),
                |at| self.hold_dialled(at),
            )
        }
    }

    /// [`AddedFaces::dial_besides`] with the read's rows, as [`Self::dial_named`] makes them, under the
    /// session's lock: where the read steps each face itself, called once a pass whose look found
    /// the dial role's face settled has turned its rows (`LinkTurn::besides`), and by the open.
    pub(super) fn dial_besides(&self) {
        let Some(mut live) = self.live() else {
            return;
        };
        live.0.dial_besides(
            |core, at| self.make_row(core, at),
            |at| self.hold_dialled(at),
        );
    }

    /// Have the read turn the face at `at`, whose dial was just begun under the session's lock,
    /// from its next turn on, its life looked at once: the dial holds the session's lock and not
    /// the face's read slot, so only a look notes when the dial is next asked and given up, and
    /// a look comes only when the life's entry is armed (`Self::arm_life`).
    fn hold_dialled(&self, at: usize) {
        self.direct.hold_face(at, true);
        if let Some(face) = self.direct.get(at) {
            self.arm_life(face, 0);
        }
    }

    /// Whether the session would refuse a face now for holding as many as `max_faces` admits
    /// (`AddedFaces::faces_full`), as a link taken off a port asks. Compiled where its readers are, the
    /// tests of members stepped by their read tasks (`tests::group`).
    #[cfg(all(
        test,
        feature = "std",
        feature = "group",
        feature = "app-transport",
        feature = "threads"
    ))]
    pub(crate) fn faces_full_now(&self) -> bool {
        self.live().is_some_and(|mut core| core.0.faces_full())
    }
}
