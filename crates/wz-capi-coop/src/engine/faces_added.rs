// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The faces a session adds beside the dial role's, a link taken off a port or one it dials
//! besides: a build that listens (`listen`), whose faces' peers share the session's pools. A
//! session that only dials holds its dial role's face alone, and its text has none of this.

use super::*;
use wz_runtime_coop::faces::{Dial, DialNamed};
// The work form's engine names these for every build; a read that steps each face where it lies
// names them here.
#[cfg(not(wz_round))]
use wz_session_core::link_life::{LinkInput, LinkPhase};
use wz_session_core::locator_directory::LocatorText;

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> Core<L, C> {
    /// Give a link taken off the port in row `port` of the list the session listens on a face,
    /// numbered by that row (`link_sets::taken`), and run its session as the acceptor. A link that
    /// arrives when the session holds as many faces as `max_faces`, or has as many handshakes
    /// under way as `accept_pending`, is closed unread: its peer learns the node is full from the
    /// close, where one left queued would wait for a handshake that never starts.
    #[cfg(wz_round)]
    pub(super) fn accept_face(
        &mut self,
        opened: OpenedLink<L::Pump, LinkCount>,
        endpoint: Option<DialEndpoint>,
        port: usize,
    ) {
        if !self.takes_a_face() {
            return;
        }
        let id = self.engine.transport.links.next_face_id();
        // The face's record first, with its tables: the link's task dispatches to them from its
        // first step. A link past the places the open counted is closed unread, as one past
        // `max_faces` is.
        let Some(held) = self.place_for(id) else {
            return;
        };
        if !self.push_face(held, Link::Idle, 0, super::link_sets::taken(port)) {
            return;
        }
        let at = held.at();
        let Ok(wire) = self.engine.open_wire(
            &mut self.session,
            &mut self.registry_lend,
            held,
            opened,
            SessionRole::Acceptor,
            endpoint.as_ref(),
        ) else {
            self.engine.remove_face(&mut self.session, at);
            return;
        };
        self.engine.transport.links.advance_face_id();
        self.engine
            .transport
            .links
            .put_link(&mut self.session.faces, at, Link::Wire(wire));
        // The handshake is given up at the acceptor's whole-handshake bound (`link_times`); the
        // session's own timer in the state machine is the same bound and ends the task, so
        // whichever is first removes the face.
        let now_us = self.engine.clock.now_us();
        if let Some(place) = self.session.faces.get_mut(at) {
            // A taken link's handshake asks for nothing of the session.
            let _ = place.row.life.input(LinkInput::Taken, now_us);
        }
    }

    /// Give a link taken off a port a face of its own whose link the read that took it makes in
    /// the face's place itself (`CoopEngine::accept_links`): the face's tables and its record,
    /// with no link yet, at a free row of the face table, whose place is handed back. `None`, the
    /// link closed unread as a build whose links are tasks closes it, when the session holds as
    /// many faces as `max_faces` admits, as many handshakes as `accept_pending`, or no set of
    /// tables or place left. `make_row` makes the read's row of the place the face is given, and
    /// answers whether it did (`CoopEngine::make_row`). The face is numbered by `port`, the row of
    /// the port that took the link in the list the session listens on (`link_sets::taken`).
    #[cfg(not(wz_round))]
    pub(super) fn take_face(
        &mut self,
        port: usize,
        make_row: impl FnOnce(&Self, usize) -> bool,
    ) -> Option<usize> {
        if !self.takes_a_face() {
            return None;
        }
        let id = self.engine.transport.links.next_face_id();
        let held = self.place_for(id)?;
        // The read's row of the place is made before the place takes a face: one the allocator has
        // no room for refuses the link.
        if !make_row(self, held.at()) {
            return None;
        }
        self.engine.transport.links.advance_face_id();
        let at = held.at();
        self.push_face(held, Link::Idle, 0, super::link_sets::taken(port))
            .then_some(at)
    }

    /// Whether a link taken off a port may take a face now: fewer handshakes of taken links under
    /// way than `accept_pending`, and room for a face beside the dial role's (`Self::faces_full`).
    fn takes_a_face(&mut self) -> bool {
        let pending = self
            .session
            .faces
            .placed()
            .filter(|(_, place)| {
                place.row.id != DIAL_FACE
                    && matches!(place.row.life.phase(), LinkPhase::Handshaking { .. })
            })
            .count();
        pending < self.engine.config.accept_pending && !self.faces_full()
    }

    /// Whether the table holds as many faces as `max_faces` admits beside the dial role's, a place
    /// kept for a departed face counted among them (`EngineHalf::keep_departed`): it is not given up, so
    /// the face is refused, and counted apart when the departures untold alone fill the table
    /// (`told`). Each call that answers `true` is one refusal.
    fn faces_full(&mut self) -> bool {
        // A refusal the departures untold make is counted apart: no place is kept for them
        // beside `max_faces`, so a slow watcher of the faces turns faces away, and this says so.
        #[cfg(feature = "connectivity")]
        if self.full_for_untold() {
            self.session.note_refused_for_untold();
        }
        self.session.faces.faces().count() > self.engine.config.max_faces
    }

    /// The key of the face numbered `id` were it taken beside the dial role's now: at the first
    /// place of the face table no face holds. `None` where every place is held, a departed face's
    /// kept for what it still owes among them.
    fn place_for(&self, id: FaceId) -> Option<HeldFace> {
        let at = self.free_place()?;
        Some(HeldFace::new(at, id))
    }

    /// Add a face whose link is `link` at the free place `held` names: a dial under way or a
    /// handshake, or none yet. It is told the session's declarations at the session's pace, as
    /// every face is, those of an entity limited to a set when `slot` is of the set. Its life is
    /// one taken beside the dial role's, over `endpoints` endpoints of its own, not opened yet, and
    /// its tables are built in its record. A place the table has no room at, which the callers
    /// refuse before they make the face, lets the link go: whether the face was placed.
    fn push_face(
        &mut self,
        held: HeldFace,
        link: Link<FaceLink<C, L>, L::Dial>,
        endpoints: usize,
        slot: wz_session_core::link_restriction::FaceLink,
    ) -> bool {
        let times = self.link_times();
        let Self {
            engine: EngineHalf { transport, .. },
            session,
            ..
        } = self;
        let at = held.at();
        // The face's row first, its life and its tables where they lie in the session's table of
        // faces, its record free, then the face, built in its record where it lies.
        // SAFETY: `make_place` writes the place whole, the row's set columns by the sets' maker.
        let row = unsafe {
            session.faces.take(at, FaceKind::Taken, |row, sets| {
                registry::make_place(
                    row,
                    held.id(),
                    (times, LinkRole::Taken, endpoints),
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
            if let Some(wire) = link.wire() {
                wire.abort();
            }
            return false;
        }
        let Some(place) = transport.links.vacant_place(&mut session.faces, at) else {
            // The row is the table's taken just above, free of a face, so this is not reached;
            // were it, the row and the link go as a refused place's do.
            if let Some(wire) = link.wire() {
                wire.abort();
            }
            session.faces.let_go(at);
            return false;
        };
        // SAFETY: nothing else reaches the place.
        let placed = place
            .fill(|place| unsafe { Face::make_in(place, link) })
            .is_some();
        if placed {
            session.matching.wrote();
        } else {
            session.faces.let_go(at);
        }
        placed
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> EngineHalf<L, C> {
    /// Keep the taken face at `at` of `session`, whose link went, as a departed place while it is
    /// still owed (`registry::place_is_owed`): its departure untold to the watchers of the faces,
    /// or its lost link's tokens unretracted to the liveliness subscribers. Its place keeps its
    /// set, which no walk or lookup of the faces reads but the tokens' retraction, and is taken by
    /// no face meanwhile; both go together once it is owed nothing (`Self::let_go_if_spent`).
    /// `false` for a face owed nothing, and for the dial role's, which stays.
    #[cfg(any(feature = "connectivity", feature = "liveliness"))]
    pub(super) fn keep_departed(
        &mut self,
        session: &mut SessionState<FaceRec<C, L>>,
        at: usize,
    ) -> bool {
        let Some((id, owed)) = session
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
        self.transport
            .links
            .put_link(&mut session.faces, at, Link::Idle);
        session.departed.remove_face(
            #[cfg(feature = "query")]
            tables_mut(&mut session.app),
            &session.matching,
            HeldFace::new(at, id),
        );
        if let Some(place) = session.faces.get_mut(at) {
            place.told.departed = true;
        }
        true
    }

    /// Let go of the place at `at` of `session`, with its set, when it is a departed face's owed
    /// nothing (`registry::place_is_spent`).
    #[cfg(any(feature = "connectivity", feature = "liveliness"))]
    pub(super) fn let_go_if_spent(&mut self, session: &mut SessionState<FaceRec<C, L>>, at: usize) {
        let spent = session.faces.face(at).is_some()
            && session.faces.get(at).is_some_and(registry::place_is_spent);
        if spent {
            self.transport.links.drop_face(&mut session.faces, at);
            session.faces.let_go(at);
        }
    }

    /// Let go of each departed face's place of `session` its lost link's tokens were all
    /// retracted from, where it is owed nothing else: what a retraction that handed the last of a
    /// face's tokens leaves.
    #[cfg(feature = "liveliness")]
    pub(super) fn let_go_retracted(&mut self, session: &mut SessionState<FaceRec<C, L>>) {
        for at in 1..session.faces.places() {
            self.let_go_if_spent(session, at);
        }
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> CoopEngine<L, C> {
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
        let refused = |why| OpenError::Unreachable(EndpointRefusal::new(EndpointAt::Named, why));
        let Some(mut guard) = self.live() else {
            return Err(refused(Refusal::SessionClosed));
        };
        let core = &mut guard.0;
        // A session whose transport is its group holds no unicast link beside it where the build
        // holds a group or links, not both.
        #[cfg(all(feature = "group", not(feature = "multicast-beside-unicast")))]
        if !core.engine.config.groups.is_empty() {
            return Err(refused(Refusal::GroupBesideLinks));
        }
        // The dial keeps the endpoint's text as its own, in a row's length, as the open keeps the
        // config's: no memory of the heap after the open.
        let Ok(named) = LocatorText::try_from(endpoint) else {
            return Err(refused(Refusal::TextTooLong));
        };
        // A face past `max_faces` would have no buffers: the arena holds the links of as many
        // faces as the config admits, and an accepted link past them is closed unread.
        if core.faces_full() {
            return Err(refused(Refusal::FacesFull));
        }
        let id = core.engine.transport.links.next_face_id();
        let Some(held) = core.place_for(id) else {
            return Err(refused(Refusal::FacesFull));
        };
        // The read's row of the place is made before the place takes the face, and before anything
        // is dialled: where the tables take their memory on use, one the allocator has no room for
        // is refused as a face past `max_faces` is.
        #[cfg(not(wz_round))]
        if !self.make_row(core, held.at()) {
            return Err(refused(Refusal::FacesFull));
        }
        // The dial is begun here and asked at each step, as the dial role's is: the session is
        // held here, and a connection is not waited for while it is.
        let begun = match core.engine.transport.begin_dial(endpoint) {
            Ok(begun) => begun,
            Err(why) => return Err(refused(why)),
        };
        core.engine.transport.links.advance_face_id();
        let at = held.at();
        // Its life dials its one endpoint once: the dial begun above is that dial, under way, and
        // its answer is asked at the steps that follow.
        if core.push_face(held, Link::Idle, 1, super::link_sets::attached()) {
            core.engine.transport.links.put_dial(
                &mut core.session.faces,
                at,
                Dial::named(DialNamed::apart(named), begun),
            );
            // The read turns the face from its next turn on, which asks the dial where it lies.
            #[cfg(not(wz_round))]
            self.direct.hold_face(at, true);
            let now_us = core.now_us();
            if let Some(place) = core.session.faces.get_mut(at) {
                let _ = place.row.life.input(LinkInput::Open, now_us);
                let _ = place.row.life.input(LinkInput::DialPending, now_us);
            }
            // The dial begun here holds the session's lock and not the face's read slot, so only
            // a look notes when the dial is next asked and given up: the life's entry is armed at
            // once, an event of the face, which only a look or an arm moves.
            #[cfg(not(wz_round))]
            if let Some(face) = self.direct.get(at) {
                self.arm_life(face, now_us);
            }
        }
        Ok(id)
    }

    /// Whether the session would refuse a face now for holding as many as `max_faces` admits
    /// (`Core::faces_full`), as a link taken off a port asks. Compiled where its readers are, the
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
