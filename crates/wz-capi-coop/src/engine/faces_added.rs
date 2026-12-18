// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The faces a session adds beside the dial role's, a link taken off a port or one it dials
//! besides: a build that listens (`listen`), whose faces' peers share the session's pools. A
//! session that only dials holds its dial role's face alone, and its text has none of this.

use super::*;
use wz_capi_port::EngineCallbacks;
use wz_runtime_coop::faces::{DialNamed, NodeZid};
use wz_runtime_coop::session_drive::InPlace;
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
    /// The endpoints besides the one the dial role's face settles on are owed their faces once it
    /// is up or held.
    Owed,
    /// The dial role's face is up or held: the endpoints besides the one it settled on are owed
    /// their faces now, dialled by the look that found it so (`Session::look`).
    Due,
    /// They were dialled, every endpoint but the one in row `settled`, of whose faces those whose
    /// rows `up` holds came up.
    Dialled {
        /// The row of the endpoint the dial role's face settled on, the one it dials from then on.
        settled: u16,
        /// The rows whose faces came up, a bit each: a face that comes up again after its link
        /// was lost is the row it was, so it is counted once.
        up: RowsUp,
    },
}

/// The rows of the endpoints a session dials besides the dial role's whose faces came up, a bit
/// a row of the most it dials.
pub(super) type RowsUp = [u8; wz_session_core::caps::MAX_STATIC_CONNECT.div_ceil(8)];

impl Besides {
    /// Whether the dial role's face dials the session's endpoint in `row`: any while the endpoints
    /// besides the one it settled on have not been dialled, and that one alone once they were.
    /// Each of the others is then a face of its own that had its dial, so a dial role that lost
    /// its link, or stood by for a node now free, dials again only the endpoint of the session it
    /// lost, as zenoh's runtime dials again only the endpoints of the session that closed
    /// (`zenoh/src/net/runtime/orchestrator.rs` @ `peers.retain(|p| endpoints.contains(p));`)
    /// and zenoh-pico's peer adds no connect locator again once it was added
    /// (`vendor/zenoh-pico/src/transport/manager.c` @ `peer->_state = _Z_PENDING_PEER_STATE_DONE;`).
    pub(super) fn dial_role_dials(self, row: usize) -> bool {
        match self {
            Self::Dialled { settled, .. } => usize::from(settled) == row,
            Self::Unowed | Self::Owed | Self::Due => true,
        }
    }

    /// Where a session that dials `dials` endpoints, held as `set` says, stands at its open.
    /// Note that the face dialled besides the dial role's to the endpoint in `row` came up, once
    /// they were dialled; a row past the rows a session dials is none of theirs.
    pub(super) fn came_up(&mut self, row: u16) {
        if let Self::Dialled { up, .. } = self {
            let row = usize::from(row);
            if let Some(bits) = up.get_mut(row / 8) {
                *bits |= 1 << (row % 8);
            }
        }
    }

    /// Whether fewer of the `dials` endpoints besides the settled one were reached than were
    /// dialled: each row below `dials` but the settled one whose face came up counts once, and
    /// no other row, so a face counted twice or a row of no endpoint can not stand for one missed.
    pub(super) fn short_of(self, dials: usize) -> bool {
        let Self::Dialled { settled, up } = self else {
            return false;
        };
        // A byte of rows at a time: the rows below `dials` but the settled one are owed a face, and
        // one owed whose bit is clear is short; a row past the bits can never be counted up.
        let settled = usize::from(settled);
        let owed_past = dials > up.len().wrapping_mul(8);
        owed_past
            || up.iter().enumerate().any(|(at, &bits)| {
                let owed = dials.saturating_sub(at.wrapping_mul(8)).min(8);
                let mut want = (1u16 << owed).wrapping_sub(1) as u8;
                if settled / 8 == at {
                    want &= !(1 << (settled % 8));
                }
                bits & want != want
            })
    }

    pub(super) fn at_open(set: DialSet, dials: usize) -> Self {
        if set == DialSet::Every && dials > 1 {
            Self::Owed
        } else {
            Self::Unowed
        }
    }

    /// What a look at the dial role's face, its life at `phase`, makes of the endpoints besides it
    /// before they are dialled: owed their faces now while that face is up or held, and owed once
    /// it is again where it is neither. The look is the one place the dial role's life moves, so
    /// nothing else reads that life for them.
    pub(super) fn look_at(&mut self, phase: LinkPhase) {
        if matches!(self, Self::Owed | Self::Due) {
            *self = if matches!(phase, LinkPhase::Up | LinkPhase::Held) {
                Self::Due
            } else {
                Self::Owed
            };
        }
    }
}

/// What a face dialled beside the dial role's dials ([`AddedFaces::dial_face`]).
pub(super) enum Beside<'a> {
    /// The session's own endpoint in `row`, its life dialling it again while `retry` lasts
    /// (`LinkRole::Added`): a dial the network refuses at once is the face's first try where the
    /// retry lasts, and refuses the face otherwise.
    Row {
        /// The endpoint's row among those the session dials.
        row: usize,
        /// What is left of the dial role's retry.
        retry: OpenRetry,
    },
    /// An endpoint named apart from the config (`Session::attach_face`, the gossip), for the node
    /// `node` names where it names one: its life dials it once, and a dial the network refuses at
    /// once refuses the face.
    Named {
        /// The endpoint's text, copied into the face's dial.
        named: &'a LocatorText,
        /// The node the link must reach, where one is named.
        node: Option<NodeZid>,
    },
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

/// What the read's row of a free place of the face table is to a face that would take the place
/// (`AddedFaces::place_for`): made, with its place for a link free (`Free`, where the link is
/// written); made, the parts of its last link still held by a send on another thread, so the place
/// is not free yet (`Held`); or not made, where the tables take their memory on use and the
/// allocator has no room for it (`Unmade`).
pub(super) enum RowFor<R> {
    Free(R),
    #[cfg(wz_place_waits)]
    Held,
    Unmade,
}

/// A face taken beside the dial role's: its place in the table of faces, its link dialled or
/// accepted, and the room the session keeps for it.
pub(super) trait AddedFaces<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>
{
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

    /// Mark the endpoints besides the one the dial role's face settled on as dialled, once they are
    /// owed their faces now ([`Besides::Due`]): the row of the settled one and what is left of the
    /// dial role's retry, which each of the others is dialled again while it lasts, as
    /// zenoh-pico's peer adds every connect locator still pending with what its first walk left of
    /// its timeout (`vendor/zenoh-pico/src/net/session.c` @
    /// `pending_peers._timeout_ms = remaining_timeout_ms;`). `None` where they are not owed now.
    fn besides_dialled(&mut self) -> Option<(usize, OpenRetry)>;

    /// Dial `dial` as a face of its own beside the dial role's, and return the id it is known by:
    /// the dial begun here and asked at each step, as the dial role's is, the face's life dialling
    /// its endpoint at its open. `row` makes the read's row of the place the face is given before
    /// anything is dialled, and answers what it is (`Session::row_for`), the link written in its
    /// place for a link; `hold` has
    /// the read turn the face from its next turn on. Refused when the session holds as many faces
    /// as `max_faces` admits, the row is not made, the face is not placed, or the dial is refused
    /// at once where [`Beside`] says that refuses the face.
    fn dial_face(
        &mut self,
        dial: Beside<'_>,
        row: impl FnMut(&Self, usize) -> RowFor<BodyRoom<L>>,
        hold: impl FnOnce(usize),
    ) -> Result<FaceId, Refusal>;

    /// The free place a link taken off a port would be given a face at, and its row's place for
    /// the link, which the link is taken into (`Session::accept_links`): chosen before the link is
    /// taken, and given the face by [`Self::take_face`] once it is. Refused with
    /// [`Untaken::Full`] when the session holds as many faces as `max_faces` admits, or no free
    /// place or row is left, and with [`Untaken::Handshaking`] while as many handshakes are under
    /// way as `accept_pending` admits (`Self::hold_ports_while_handshaking`). `row` makes the
    /// read's row of each free place and answers what it is (`Session::row_for`).
    fn room_for_taken(
        &mut self,
        row: impl FnMut(&Self, usize) -> RowFor<BodyRoom<L>>,
    ) -> Result<(HeldFace, BodyRoom<L>), Untaken>;

    /// Give a link taken off a port into the row of the place `held` names
    /// ([`Self::room_for_taken`]) a face of its own whose link the read that took it makes in the
    /// face's place itself (`Session::accept_links`): the face's tables and its record, with no
    /// link yet, whose place is handed back. Refused with [`Untaken::Full`] where no set of
    /// tables is left. The face is numbered by `port`, the row of the port that took the link in
    /// the list the session listens on (`link_sets::taken`).
    fn take_face(&mut self, held: HeldFace, port: usize) -> Result<usize, Untaken>;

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
    /// `debug_assert_eq!(self.owned_faces(ctx.tables).count(), 1);`).
    ///
    /// Out of line: every wait asks it, and a turn and a read's wait each took a copy of it.
    fn hold_ports_while_handshaking(&mut self);

    /// Whether the ports are to be held as the handshakes under way stand
    /// (`Self::hold_ports_while_handshaking`), read where the session's due asks whether the
    /// reader's seat still holds them as they are (`Timing::seat_moved`).
    fn ports_held_wanted(&self) -> bool;

    /// The handshakes under way, counted apart for each entry that states a budget of its own by
    /// the port row each face taken on a port keeps (`Face::taken_on`); every other one is the
    /// session's. A walk of the faces only where an entry states a budget; otherwise the census.
    #[cfg(feature = "listen-set")]
    fn entry_handshakes(&self) -> EntryHandshakes;

    /// Whether the port in `row` has no room left for a handshake: its entry's own budget full,
    /// or, for an entry that states none, the session's `accept_pending`.
    #[cfg(feature = "listen-set")]
    fn row_full(&self, counted: &EntryHandshakes, row: usize) -> bool;

    /// The ports to hold apart as the handshakes under way stand: `None` where no entry states a
    /// budget of its own, as every port is then held with the others or none, and under
    /// `accept-pending-close`, which holds no port and closes a link past its entry's budget.
    #[cfg(feature = "listen-set")]
    fn rows_held_apart(&self) -> Option<HeldApart>;

    /// Whether the table holds as many faces as `max_faces` admits beside the dial role's, a place
    /// kept for a departed face counted among them (`EngineHalf::keep_departed`): it is not given up, so
    /// the face is refused, and counted apart when the departures untold alone fill the table
    /// (`told`). Each call that answers `true` is one refusal.
    fn faces_full(&mut self) -> bool;

    /// The key of the face numbered `id` were it taken beside the dial role's now, with its row's
    /// place for a link: at the first place of the face table no face holds whose row `row`
    /// answers free ([`RowFor`]). A place whose row still holds its last link's parts is passed
    /// over, so a face never waits for a send: it is given the place it would have been given had
    /// it come before that link went, or none. `None` where every place is held (a departed
    /// face's kept for what it still owes among them) or passed over, or a row is not made.
    fn place_for(
        &self,
        id: FaceId,
        row: impl FnMut(&Self, usize) -> RowFor<BodyRoom<L>>,
    ) -> Option<(HeldFace, BodyRoom<L>)>;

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

    /// Count a face that came up in the role `role` where it is one dialled besides the dial
    /// role's.
    fn note_besides_up(&mut self, role: LinkRole);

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
            && self
                .engine
                .besides
                .short_of(self.engine.transport.endpoints.dials())
    }

    fn besides_dialled(&mut self) -> Option<(usize, OpenRetry)> {
        if !matches!(self.engine.besides, Besides::Due) {
            return None;
        }
        let now_us = self.now_us();
        let life = &self.faces.get(0)?.row.life;
        let (settled, retry) = (life.endpoint_row(), life.retry_left(now_us));
        // A row is below MAX_STATIC_CONNECT, far below the bound.
        let row = u16::try_from(settled).unwrap_or(u16::MAX);
        self.engine.besides = Besides::Dialled {
            settled: row,
            up: [0; core::mem::size_of::<RowsUp>()],
        };
        Some((settled, retry))
    }

    fn dial_face(
        &mut self,
        dial: Beside<'_>,
        row: impl FnMut(&Self, usize) -> RowFor<BodyRoom<L>>,
        hold: impl FnOnce(usize),
    ) -> Result<FaceId, Refusal> {
        // An endpoint of the session's own is named in its life's role by its row, in a word.
        let endpoint = match &dial {
            Beside::Row { row, .. } => u16::try_from(*row).map_err(|_| Refusal::FacesFull)?,
            Beside::Named { .. } => 0,
        };
        // A face past `max_faces` would have no buffers: the arena holds the links of as many
        // faces as the config admits, and an accepted link past them is closed unread.
        if self.faces_full() {
            return Err(Refusal::FacesFull);
        }
        let id = self.engine.transport.links.next_face_id();
        // The read's row of the place is made before the place takes the face, and before anything
        // is dialled: where the tables take their memory on use, one the allocator has no room for
        // is refused as a face past `max_faces` is.
        let Some((held, room)) = self.place_for(id, row) else {
            return Err(Refusal::FacesFull);
        };
        // SAFETY: the row's place for a link is free (`RowFor::Free`) and lies in the row, which
        // is kept while the session is; the session's lock, held here, lets nothing else write it.
        let mut place = unsafe { InPlace::new(room) };
        // The dial is begun here and asked at each step, as the dial role's is: the session is
        // held here, and a connection is not waited for while it is.
        let begun = match &dial {
            Beside::Row { row, .. } => {
                let peer = DialPeer::in_row(self.engine.transport.endpoints.dial_text(*row), *row);
                self.engine.transport.begin_dial(peer, &mut place)
            }
            Beside::Named { named, .. } => self
                .engine
                .transport
                .begin_dial(DialPeer::of(named.as_str()), &mut place),
        };
        let begun = match (begun, &dial) {
            (Ok(begun), _) => Some(begun),
            // A refusal of an endpoint of the session's own is its face's first try where the
            // retry lasts.
            (Err(_), Beside::Row { retry, .. }) if !matches!(retry, OpenRetry::Once) => None,
            (Err(why), _) => return Err(why),
        };
        self.engine.transport.links.advance_face_id();
        let at = held.at();
        // What its first dial's endpoint states of the link's life; the walk's later dials are given
        // theirs by the look (`FaceIo::life_times`).
        #[cfg(feature = "link-settings")]
        let times = {
            let transport = &self.engine.transport;
            match &dial {
                Beside::Row { row, .. } => transport.life_times(
                    transport.endpoints.dial_text(*row),
                    dialled_for(Some(&DialEndpoint::Listed(*row)), self.engine.found_node())
                        .as_ref(),
                ),
                Beside::Named { named, node } => {
                    transport.life_times(named.as_str(), node.as_ref())
                }
            }
        };
        // Its life walks the session's endpoints from its row while the retry lasts, or the one
        // endpoint named apart once.
        let life = match &dial {
            Beside::Row { retry, .. } => (
                LinkTimes {
                    open_retry: *retry,
                    ..self.link_times()
                },
                LinkRole::Added { row: endpoint },
                self.engine.transport.endpoints.dials(),
            ),
            Beside::Named { .. } => (self.link_times(), LinkRole::Taken, 1),
        };
        if !self.push_face(held, life, super::link_sets::attached()) {
            return Err(Refusal::FacesFull);
        }
        let answer = match begun {
            Some(begun) => {
                // An endpoint of the session's own is the one in the life's row, so the dial names
                // none apart. A dial that wakes the session itself is looked at then, not at a
                // dial's pace (`LinkSupervisor::under_way`).
                let named = match dial {
                    Beside::Row { .. } => DialNamed::default(),
                    Beside::Named { named, node } => match node {
                        Some(node) => DialNamed::for_node(named.clone(), node),
                        None => DialNamed::apart(named.clone()),
                    },
                };
                self.engine
                    .transport
                    .links
                    .put_begun(&mut self.faces, at, named, begun)
            }
            None => LinkInput::DialRefused,
        };
        hold(at);
        let now_us = self.now_us();
        if let Some(place) = self.faces.get_mut(at) {
            // The life dials its endpoint at its open, the dial begun above; a refusal waits at
            // the retry's pace, the read looking at the life once it is due.
            let lives = &mut self.engine.lives;
            let _ = place.row.life.input(LinkInput::Open, now_us, lives);
            #[cfg(feature = "link-settings")]
            place.row.life.bound_dial(times);
            let _ = place.row.life.input(answer, now_us, lives);
        }
        Ok(id)
    }

    fn room_for_taken(
        &mut self,
        row: impl FnMut(&Self, usize) -> RowFor<BodyRoom<L>>,
    ) -> Result<(HeldFace, BodyRoom<L>), Untaken> {
        if self.handshakes_full() {
            return Err(Untaken::Handshaking);
        }
        if self.faces_full() {
            return Err(Untaken::Full);
        }
        let id = self.engine.transport.links.next_face_id();
        // The read's row of the place is made before the place takes a face: one the allocator has
        // no room for refuses the link.
        self.place_for(id, row).ok_or(Untaken::Full)
    }

    fn take_face(&mut self, held: HeldFace, port: usize) -> Result<usize, Untaken> {
        self.engine.transport.links.advance_face_id();
        // A port whose entry has no room left is held apart, or under `accept-pending-close` has
        // its link taken and closed unread here, as the session's one budget closes it.
        #[cfg(feature = "listen-set")]
        if self.engine.config.listen_shares.states_any()
            && self.row_full(&self.entry_handshakes(), port)
        {
            return Err(Untaken::Handshaking);
        }
        let at = held.at();
        let times = self.link_times();
        // A link taken on a port whose endpoint states its own handshake bound is held to it.
        #[cfg(feature = "link-settings")]
        let times = {
            let transport = &self.engine.transport;
            LinkTimes {
                accept_timeout_ms: transport
                    .life_times(transport.endpoints.listen_text(port), None)
                    .handshake_ms
                    .unwrap_or(times.accept_timeout_ms),
                ..times
            }
        };
        let life = (times, LinkRole::Taken, 0);
        if self.push_face(held, life, super::link_sets::taken(port)) {
            // The face keeps the row of its port, by which its entry's handshakes are counted.
            #[cfg(feature = "listen-set")]
            if let Some(face) = self
                .faces
                .get_mut(at)
                .and_then(|place| place.record.get_mut())
            {
                face.taken_on = u8::try_from(port).ok();
            }
            Ok(at)
        } else {
            Err(Untaken::Full)
        }
    }

    fn handshakes_full(&self) -> bool {
        let pending = self.engine.lives.handshakes();
        // A test build holds the census to the faces it counts at each read.
        debug_assert_eq!(
            pending,
            self.faces
                .placed()
                .filter(|(_, place)| {
                    place.row.id != DIAL_FACE
                        && matches!(place.row.life.phase(), LinkPhase::Handshaking { .. })
                })
                .count(),
            "the census counts each handshake of a face beside the dial role's"
        );
        // Where a listener entry states a budget of its own, the session takes no link while no
        // port of its list has room left in its entry's budget or the session's.
        #[cfg(feature = "listen-set")]
        if self.engine.config.listen_shares.states_any() {
            let counted = self.entry_handshakes();
            return (0..self.engine.transport.endpoints.listens())
                .all(|row| self.row_full(&counted, row));
        }
        pending >= self.engine.config.accept_pending
    }

    #[inline(never)]
    fn hold_ports_while_handshaking(&mut self) {
        let held = self.ports_held_wanted();
        self.engine.transport.links.hold_ports(held);
        #[cfg(feature = "listen-set")]
        if let Some(apart) = self.rows_held_apart() {
            self.engine.transport.links.hold_rows(|row| apart.held(row));
        }
    }

    fn ports_held_wanted(&self) -> bool {
        self.engine.config.whatami == WhatAmI::Client
            || (self.handshakes_full() && !self.engine.policy.accept_pending_close())
    }

    #[cfg(feature = "listen-set")]
    fn entry_handshakes(&self) -> EntryHandshakes {
        let shares = &self.engine.config.listen_shares;
        let mut counted = EntryHandshakes {
            own: [0; wz_session_core::caps::MAX_ADMIN_LOCATORS],
            shared: self.engine.lives.handshakes(),
        };
        if !shares.states_any() {
            return counted;
        }
        for (_, place) in self.faces.placed() {
            let Some(port) = place.face.taken_on else {
                continue;
            };
            if place.row.id == DIAL_FACE
                || !matches!(place.row.life.phase(), LinkPhase::Handshaking { .. })
            {
                continue;
            }
            let share = shares.share(usize::from(port));
            if share.accept_pending == 0 {
                continue;
            }
            if let Some(own) = counted.own.get_mut(usize::from(share.entry)) {
                *own = own.saturating_add(1);
                counted.shared = counted.shared.saturating_sub(1);
            }
        }
        counted
    }

    #[cfg(feature = "listen-set")]
    fn row_full(&self, counted: &EntryHandshakes, row: usize) -> bool {
        let share = self.engine.config.listen_shares.share(row);
        match share.accept_pending {
            0 => counted.shared >= self.engine.config.accept_pending,
            own => {
                counted
                    .own
                    .get(usize::from(share.entry))
                    .copied()
                    .unwrap_or(0)
                    >= usize::from(own)
            }
        }
    }

    #[cfg(feature = "listen-set")]
    fn rows_held_apart(&self) -> Option<HeldApart> {
        if !self.engine.config.listen_shares.states_any()
            || self.engine.policy.accept_pending_close()
        {
            return None;
        }
        let counted = self.entry_handshakes();
        let mut apart = HeldApart {
            rows: [false; wz_session_core::caps::MAX_ADMIN_LOCATORS],
            past: counted.shared >= self.engine.config.accept_pending,
        };
        for (row, held) in apart.rows.iter_mut().enumerate() {
            *held = self.row_full(&counted, row);
        }
        Some(apart)
    }

    // A place whose face went keeps it, its departure untold, until the watchers are told: no
    // place is kept for those beside `max_faces`, so a slow watcher of the faces turns faces away.
    fn faces_full(&mut self) -> bool {
        self.faces.faces().count() > self.engine.config.max_faces
    }

    fn place_for(
        &self,
        id: FaceId,
        mut row: impl FnMut(&Self, usize) -> RowFor<BodyRoom<L>>,
    ) -> Option<(HeldFace, BodyRoom<L>)> {
        let mut rows = (1..self.faces.places())
            .filter(|&at| self.faces.kind(at).is_none())
            .map(|at| (at, row(self, at)));
        // Where no send on another thread holds a row's last parts, the first free place decides.
        #[cfg(wz_place_waits)]
        let found = rows.find(|(_, row)| !matches!(row, RowFor::Held));
        #[cfg(not(wz_place_waits))]
        let found = rows.next();
        match found? {
            (at, RowFor::Free(room)) => Some((HeldFace::new(at, id), room)),
            _ => None,
        }
    }

    fn push_face(
        &mut self,
        held: HeldFace,
        life: (LinkTimes, LinkRole, usize),
        slot: wz_session_core::link_restriction::FaceLink,
    ) -> bool {
        // The face's row first, its life and its tables where they lie in the session's table of
        // faces, its record free, then the face, built in its record where it lies.
        if !self.take_row(held, FaceKind::Taken, life, slot) {
            return false;
        }
        let Self {
            engine: EngineHalf { transport, .. },
            faces,
            matching,
            ..
        } = self;
        let at = held.at();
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

    fn note_besides_up(&mut self, role: LinkRole) {
        if let LinkRole::Added { row } = role {
            self.engine.besides.came_up(row);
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
            #[cfg(all(feature = "query", feature = "get-legs-by-face"))]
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
        if !self.begins_dials() {
            return Err(refused(Refusal::SessionClosed));
        }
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
        self.dial_face(
            &mut guard.0,
            Beside::Named {
                named: &named,
                node,
            },
        )
        .map_err(refused)
    }

    /// [`AddedFaces::dial_face`] with the read's row of the face's place made and the face held by
    /// the read, which steps each face itself: the one caller of that body, so every face dialled
    /// beside the dial role's is dialled by one copy of it.
    pub(super) fn dial_face(
        &self,
        core: &mut EngineState<L, C, Abi>,
        dial: Beside<'_>,
    ) -> Result<FaceId, Refusal> {
        core.dial_face(
            dial,
            |core, at| self.row_for(core, at),
            |at| self.hold_dialled(at),
        )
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
        // A read already waiting computed its bound before this due was written: rung, it asks
        // the dial now rather than at the end of its idle wait.
        #[cfg(feature = "threads")]
        if let Some(waker) = &self.reader_wake {
            waker.wake_by_ref();
        }
    }

    /// Whether the session would refuse a face now for holding as many as `max_faces` admits
    /// (`AddedFaces::faces_full`), as a link taken off a port asks. Compiled where its readers are, the
    /// tests of members stepped by their read tasks (`tests::group`) and of a listener that takes a
    /// peer into the face another left (`tests::listen_host`).
    #[cfg(all(
        test,
        feature = "std",
        any(
            all(feature = "group", feature = "app-transport", feature = "threads"),
            all(
                wz_push_runs,
                feature = "listen",
                feature = "query",
                feature = "queryable",
                feature = "threads"
            )
        )
    ))]
    pub(crate) fn faces_full_now(&self) -> bool {
        self.live().is_some_and(|mut core| core.0.faces_full())
    }

    /// Whether the endpoints besides the one the dial role's face settled on were dialled
    /// ([`Besides::Dialled`]), as the tests of the dial set read it.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn besides_were_dialled(&self) -> bool {
        self.live()
            .is_some_and(|core| matches!(core.0.engine.besides, Besides::Dialled { .. }))
    }
}

/// The handshakes under way of the links taken on the ports of each listener entry that states a
/// budget of its own, by the row of the entry's first address, and those of every other face
/// beside the dial role's, which take from the session's `accept_pending` (`listen-set`).
#[cfg(feature = "listen-set")]
pub(super) struct EntryHandshakes {
    own: [usize; wz_session_core::caps::MAX_ADMIN_LOCATORS],
    shared: usize,
}

/// Which ports are held apart while their entry, or the session, has no room left for a
/// handshake (`listen-set`): each row a share is stated for, and every row past them as the
/// session's.
#[cfg(feature = "listen-set")]
pub(super) struct HeldApart {
    rows: [bool; wz_session_core::caps::MAX_ADMIN_LOCATORS],
    past: bool,
}

#[cfg(feature = "listen-set")]
impl HeldApart {
    /// Whether the port in `row` is held apart.
    pub(super) fn held(&self, row: usize) -> bool {
        self.rows.get(row).copied().unwrap_or(self.past)
    }
}

#[cfg(test)]
mod tests {
    use super::{Besides, RowsUp};
    use wz_session_core::link_life::LinkPhase;

    /// No row's face came up.
    const NONE_UP: RowsUp = [0; core::mem::size_of::<RowsUp>()];

    /// An open that dials three endpoints, settled on the middle one, is short until both others
    /// came up: a face that comes up twice counts once, the settled row and a row past the
    /// endpoints count for none, and nothing is short before they were dialled. Turned red by a
    /// count that adds each coming up (two of one face standing for one missed), or that counts a
    /// row that is not one dialled besides (the `row != settled` and `0..dials` bounds of
    /// `short_of`).
    #[test]
    fn an_open_is_short_until_each_endpoint_besides_came_up_once() {
        assert!(!Besides::Due.short_of(3), "nothing dialled yet");
        let mut besides = Besides::Dialled {
            settled: 1,
            up: NONE_UP,
        };
        assert!(besides.short_of(3), "none came up");
        besides.came_up(0);
        besides.came_up(0);
        assert!(besides.short_of(3), "one face up twice is one of two");
        besides.came_up(1);
        besides.came_up(3);
        assert!(
            besides.short_of(3),
            "the settled row and a row past them are none of two"
        );
        besides.came_up(2);
        assert!(!besides.short_of(3), "both came up");
        let mut alone = Besides::Dialled {
            settled: 0,
            up: NONE_UP,
        };
        assert!(!alone.short_of(1), "one endpoint, none besides");
        alone.came_up(u16::MAX);
        assert_eq!(
            alone,
            Besides::Dialled {
                settled: 0,
                up: NONE_UP
            },
            "a row past the bits"
        );
    }

    /// The endpoints besides the dial role's are owed their faces now exactly while the look left
    /// that face up or held, and owed again once it is neither before they were dialled; once
    /// dialled, or where none is owed, no look moves them. Turned red by a look that leaves `Due`
    /// where the face fell back (the `Self::Owed` branch of `look_at`), or one that moves a
    /// session whose endpoints were dialled (its `matches!` guard).
    #[test]
    fn the_look_owes_the_besides_their_faces_while_the_dial_role_is_settled() {
        let mut besides = Besides::Owed;
        besides.look_at(LinkPhase::Dialing { row: 0 });
        assert_eq!(besides, Besides::Owed, "a dial under way settles nothing");
        besides.look_at(LinkPhase::Up);
        assert_eq!(besides, Besides::Due, "a face up owes the others now");
        besides.look_at(LinkPhase::Backoff { until_us: 5 });
        assert_eq!(
            besides,
            Besides::Owed,
            "a face that fell back owes nothing yet"
        );
        besides.look_at(LinkPhase::Held);
        assert_eq!(besides, Besides::Due, "a face held stands settled");

        let mut dialled = Besides::Dialled {
            settled: 1,
            up: NONE_UP,
        };
        dialled.look_at(LinkPhase::Up);
        assert_eq!(
            dialled,
            Besides::Dialled {
                settled: 1,
                up: NONE_UP
            }
        );
        let mut unowed = Besides::Unowed;
        unowed.look_at(LinkPhase::Up);
        assert_eq!(unowed, Besides::Unowed);
    }

    /// The dial role's face dials any of the session's endpoints until the endpoints besides the
    /// one it settled on were dialled, and that one alone after. Turned red by a dial role that
    /// walks on to an endpoint dialled as a face of its own (the `Dialled` arm of
    /// `dial_role_dials`), or one refused an endpoint before they were dialled (its other arm).
    #[test]
    fn the_dial_role_dials_only_its_settled_endpoint_once_the_besides_were_dialled() {
        for besides in [Besides::Unowed, Besides::Owed, Besides::Due] {
            assert!(
                (0..3).all(|row| besides.dial_role_dials(row)),
                "{besides:?} dials every endpoint"
            );
        }
        let dialled = Besides::Dialled {
            settled: 1,
            up: NONE_UP,
        };
        assert!(
            dialled.dial_role_dials(1),
            "the settled endpoint is dialled"
        );
        assert!(
            !dialled.dial_role_dials(0) && !dialled.dial_role_dials(2),
            "an endpoint dialled as a face of its own is not the dial role's"
        );
    }
}
