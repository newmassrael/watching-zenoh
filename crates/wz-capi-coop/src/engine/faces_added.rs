// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The faces a session adds beside the dial role's, a link taken off a port or one it dials
//! besides: a build that listens (`listen`), whose faces' peers share the session's pools. A
//! session that only dials holds its dial role's face alone, and its text has none of this.

use super::*;
use wz_capi_port::EngineCallbacks;
use wz_runtime_coop::dial::Begun;
use wz_runtime_coop::faces::{Dial, DialNamed, NodeZid};
use wz_runtime_coop::session_drive::InPlace;
#[cfg(any(feature = "scout-autoconnect", all(wz_face_joins, feature = "gossip")))]
use wz_session_core::credential_identity::canonical_zid;
// The work form's engine names these for every build; a read that steps each face where it lies
// names them here.
use wz_session_core::link_life::{LinkInput, LinkPhase, OpenLeft};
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
    /// They are dialled, every endpoint but the one in row `settled` given a face in the order of
    /// the rows as the session has a place for one, of whose faces those whose rows `missing`
    /// holds did not come up yet.
    Dialled {
        /// The row of the endpoint the dial role's face settled on, the one it dials from then on.
        settled: u8,
        /// The rows below it had their dial on the walk that settled, the settled one apart: an
        /// endpoint tried once (`PaceRule::tries_once`) among them is given no face.
        #[cfg(feature = "link-times")]
        walked: u8,
        /// The first row not given its face yet: the rows below it were, the settled one apart.
        next: u8,
        /// The rows whose faces did not come up yet, the settled one apart: a face that comes up
        /// again after its link was lost is the row it was, so it is counted once.
        missing: Rows,
    },
}

/// Rows of the endpoints a session dials, a bit a row of the most it dials.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Rows([u8; wz_session_core::caps::MAX_STATIC_CONNECT.div_ceil(8)]);

impl Rows {
    /// The rows below `dials`, which the bits hold: a session dials at most
    /// `MAX_STATIC_CONNECT` endpoints.
    fn below(dials: usize) -> Self {
        let mut rows = Self([0; core::mem::size_of::<Self>()]);
        debug_assert!(dials.div_ceil(8) <= rows.0.len());
        for (at, bits) in rows.0.iter_mut().enumerate() {
            let held = dials.saturating_sub(at.wrapping_mul(8)).min(8);
            *bits = (1u16 << held).wrapping_sub(1) as u8;
        }
        rows
    }

    /// These rows without `row`, which may be none of them.
    #[inline]
    fn take(&mut self, row: usize) {
        if let Some(bits) = self.0.get_mut(row / 8) {
            *bits &= !(1 << (row % 8));
        }
    }

    /// Whether `row` is one of these.
    #[cfg(feature = "call-cause")]
    fn holds(self, row: u8) -> bool {
        self.0
            .get(usize::from(row / 8))
            .is_some_and(|bits| bits & (1 << (row % 8)) != 0)
    }

    /// Whether these are no rows.
    fn none(self) -> bool {
        self.0.iter().all(|&bits| bits == 0)
    }
}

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
            Self::Unowed | Self::Owed => true,
        }
    }

    /// Note that the face dialled besides the dial role's to the endpoint in `row` came up, once
    /// they were dialled; a row past the rows a session dials is none of theirs.
    pub(super) fn came_up(&mut self, row: u16) {
        if let Self::Dialled { missing, .. } = self {
            missing.take(usize::from(row));
        }
    }

    /// They are dialled besides the endpoint in row `settled` now, of the `dials` the session
    /// dials: none has a face yet, but those below `walked` had their dial.
    fn dialled(settled: u8, #[cfg(feature = "link-times")] walked: u8, dials: usize) -> Self {
        let mut missing = Rows::below(dials);
        missing.take(usize::from(settled));
        Self::Dialled {
            settled,
            #[cfg(feature = "link-times")]
            walked,
            next: 0,
            missing,
        }
    }

    /// Whether fewer endpoints besides the settled one were reached than were dialled: the face of
    /// one did not come up yet (`Self::came_up`).
    pub(super) fn short(self) -> bool {
        matches!(self, Self::Dialled { missing, .. } if !missing.none())
    }

    /// `refused` where it tells of an endpoint dialled that was not reached: the one its cause is of,
    /// or, that one reached since, the one it refuses.
    #[cfg(feature = "call-cause")]
    fn unreached(self, refused: EndpointRefusal) -> Option<EndpointRefusal> {
        let Self::Dialled { missing, .. } = self else {
            return None;
        };
        let own = EndpointRefusal::new(refused.endpoint, refused.why);
        [refused, own].into_iter().find(|told| {
            told.slot.is_some_and(
                |slot| matches!(slot.kind(), SlotKind::Dial(row) if missing.holds(row)),
            )
        })
    }

    /// Whether the endpoints besides the dial role's are owed their faces now, that face's life at
    /// `phase`: it stands up or held, and they were not dialled yet.
    fn owes_at(self, phase: LinkPhase) -> bool {
        matches!(self, Self::Owed) && matches!(phase, LinkPhase::Up | LinkPhase::Held)
    }

    /// The row of the next endpoint to be given its face, of the `dials` the session dials, the
    /// settled one passed over. `None` once each was given one, and before they are dialled.
    fn next_row(self, dials: usize) -> Option<u8> {
        let Self::Dialled { settled, next, .. } = self else {
            return None;
        };
        let row = if next == settled {
            next.saturating_add(1)
        } else {
            next
        };
        (usize::from(row) < dials).then_some(row)
    }

    /// Whether the endpoint in `row` had its dial on the dial role's walk.
    #[cfg(feature = "link-times")]
    fn had_its_dial(self, row: u8) -> bool {
        matches!(self, Self::Dialled { walked, .. } if row < walked)
    }

    /// Note that the endpoint in `row`, the next one ([`Self::next_row`]), was given its face.
    fn seated(&mut self, row: u8) {
        if let Self::Dialled { next, .. } = self {
            *next = row.saturating_add(1);
        }
    }

    /// Where a session that dials `dials` endpoints, held as `set` says, stands at its open.
    pub(super) fn at_open(set: DialSet, dials: usize) -> Self {
        if set == DialSet::Every && dials > 1 {
            Self::Owed
        } else {
            Self::Unowed
        }
    }
}

/// Why the last endpoint a face's life tried came to no link, as its place keeps it.
#[cfg(feature = "call-cause")]
fn refusal_of(up: &CoreFaceUp) -> Option<EndpointRefusal> {
    match up.refusal.as_ref()? {
        TransportRefusal::Unreachable(refused) => Some(*refused),
        _ => None,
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

/// What the read's row of a free place of the face table is to a face that would take the place
/// (`AddedFaces::place_for`): made, with its place for a link free (`Free`, where the link is
/// written); made, the parts of its last link still held by a send on another thread, so the place
/// is not free yet (`Held`); or none, past the rows the open lent (`Unmade`).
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
    /// otherwise those are left to the reads, as pico leaves them to its background task. A face
    /// dialled to a node the session's gossip named is not counted: the open waits for those
    /// within its gossip's window alone (`Self::told_pending`).
    fn besides_pending(&self) -> bool;

    /// Whether a node the session's gossip named is still to be reached: a face dialled to one
    /// (`LinkRole::Attached`) is still dialling or in its handshake, or a node such a dial met ended
    /// it for a link of its own, which is not up yet. What an open waits for within its gossip's
    /// window (`Self::connectors_told`), as zenoh's open adds each such node to the conditions it
    /// waits for (`zenoh/src/net/protocol/gossip.rs` @
    /// `runtime.start_conditions().add_peer_connector_zid(zid);`).
    #[cfg(feature = "gossip")]
    fn told_pending(&self) -> bool;

    /// Whether the first dial of the session's endpoint in `row` was made and answered, with a link
    /// that is up or with none: on the dial role's walk, or as a face beside it. An endpoint the
    /// session has no place for beside it is told tried too: its dial waits for a face to go, which
    /// an open cannot.
    #[cfg(feature = "open-plan")]
    fn tried(&self, row: usize) -> bool;

    /// The faces whose links are up of the nodes the session dialled, its own endpoints and those
    /// its gossip named, whichever end made the link that is kept: the place of each, its id, and
    /// whether its peer ends its initial declarations (`UpFacts::peer_hat`). A node that dialled the
    /// session and that the session dials nowhere is none, as zenoh's open waits for the nodes its
    /// connectors name (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `pub(crate) fn add_peer_connector_zid(&self, zid: ZenohIdProto) {`).
    #[cfg(any(feature = "gossip", feature = "open-plan"))]
    fn connectors_up(&self) -> impl Iterator<Item = (usize, FaceId, bool)> + '_;

    /// Whether a face of one of the session's own endpoints stands by for `node`.
    #[cfg(any(feature = "gossip", feature = "open-plan"))]
    fn stands_by_for(&self, node: &SessionZid) -> bool;

    /// Whether the node the face at `at` stands by for is reached (`Self::reaches`).
    fn holder_up(&self, at: usize) -> bool;

    /// Whether a face reaches `node`: its link is up, and not in its handshake still nor told its
    /// end, past which it holds no node.
    fn reaches(&self, node: &SessionZid) -> bool;

    /// Whether every node a peer's open connected to told the session what the open waits for of
    /// it, and no node its gossip named is still to be reached: of a peer the end of its initial
    /// declarations, and of any node, but a peer whose `declares` the open waits for, the list its
    /// gossip sends too, whichever comes, as zenoh's open does (`zenoh/src/net/protocol/gossip.rs` @
    /// `if (!self.wait_declares) || src_whatami != WhatAmI::Peer {` and
    /// `zenoh/src/net/routing/hat/peer/interests.rs` @
    /// `.terminate_peer_connector_zid(ctx.src_face.zid)`). A session that does not gossip hears no
    /// list and waits for none.
    #[cfg(any(feature = "gossip", feature = "open-plan"))]
    fn connectors_told(&self, declares: bool) -> bool;

    /// When an open that begins to wait for its faces besides the dial role's at `since_us`, on
    /// the session's clock, stops waiting for the lists of the nodes it reached and for the faces it
    /// dials to the nodes they name: past
    /// its gossip's window (`GossipAsk::start_window_ms`), as zenoh's open waits for them no longer
    /// than `scouting/delay` (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `&& tokio::time::timeout(delay, self.state.start_conditions.notified())`), and returns
    /// without them, a warning its one sign. At once for a session that does not gossip.
    #[cfg(feature = "gossip")]
    fn told_until_us(&self, since_us: u64) -> u64;

    /// Whether an open told to fail on an endpoint it does not reach
    /// (`OpenPersistence::connect_required`) reached fewer of those dialled besides the dial
    /// role's than it dialled: pico's open then fails with partial connectivity
    /// (`vendor/zenoh-pico/src/net/session.c` @ `return _Z_ERR_TRANSPORT_OPEN_PARTIAL_CONNECTIVITY;`).
    /// Read once nothing is pending (`Self::besides_pending`).
    fn besides_short(&self) -> bool;

    /// An endpoint an open that fell short (`Self::besides_short`) did not reach, by what it kept of
    /// those it lost (`Self::keep_unreached`).
    #[cfg(feature = "call-cause")]
    fn unreached(&self) -> Unreached;

    /// Keep why the face at `at`, which goes, came to no link, where its going is an endpoint an
    /// open told to reach each of them does not. It is kept where the dial role's walk left why the
    /// endpoints it passed came to none: that open fails, so no later end of the session reads the
    /// place.
    #[cfg(feature = "call-cause")]
    fn keep_unreached(&mut self, at: usize);

    /// The row of the next endpoint besides the one the dial role's face settled on to be given a
    /// face, and what the dial role's open leaves it: a dial of its own, and tries after it while
    /// that open's retry lasts, as zenoh-pico's peer adds every connect locator still pending with what its first walk left
    /// of its timeout (`vendor/zenoh-pico/src/net/session.c` @
    /// `pending_peers._timeout_ms = remaining_timeout_ms;`). They are dialled from the first call
    /// that finds them owed their faces (`Besides::owes_at`). `None` where they are not owed now,
    /// and once each was given its face.
    fn next_beside(&mut self) -> Option<(u8, OpenLeft)>;

    /// Dial the endpoint `named`, named apart from the config (`Session::attach_face`, the gossip),
    /// as a face of its own beside the dial role's at the free place `given` names, its link made in
    /// the row's place for it, for the node `node` names where it names one. The dial is
    /// begun here and asked at each step, as the dial role's is; the face's life dials it once.
    /// Refused, the place left free, when the dial is refused at once or the face is not placed.
    fn dial_named(
        &mut self,
        given: (HeldFace, BodyRoom<L>),
        named: &LocatorText,
        node: Option<NodeZid>,
    ) -> Result<(), Refusal>;

    /// Give a link taken off a port into the row of the place `held` names
    /// (`Session::free_place`) a face of its own whose link the read that took it makes in the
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
    /// Whether they are held now: what a walk of the ports ends by ([`Session::accept_links`]).
    ///
    /// Out of line: every wait asks it, and a turn and a read's wait each took a copy of it.
    fn hold_ports_while_handshaking(&mut self) -> bool;

    /// The handshakes under way, counted apart for each entry that states a budget of its own by
    /// the port row each face taken on a port keeps (`PeerLocked::taken_on`); every other one is
    /// the session's. A walk of the faces only where an entry states a budget; otherwise the
    /// census.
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
    fn faces_full(&self) -> bool;

    /// The key of the next face were it taken beside the dial role's now, with its row's
    /// place for a link: at the first place of the face table no face holds whose row `row`
    /// answers free ([`RowFor`]). A place whose row still holds its last link's parts is passed
    /// over, so a face never waits for a send: it is given the place it would have been given had
    /// it come before that link went, or none. `None` where every place is held (a departed
    /// face's kept for what it still owes among them) or passed over, or a row is not made.
    fn place_for(
        &self,
        row: impl FnMut(&Self, usize) -> RowFor<BodyRoom<L>>,
    ) -> Option<(HeldFace, BodyRoom<L>)>;

    /// Add a face, with no link yet, at the free place `held` names: its link is placed in its row
    /// once made. It is told the session's declarations at the session's pace, as every face is,
    /// those of an entity limited to a set when `slot` is of the set. Its life is `life`: the
    /// times it is counted in, its role beside the dial role's and how many endpoints it walks,
    /// not opened yet; its tables are built in its record. Its number is taken. Whether the face was placed: a place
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

#[cfg(any(feature = "gossip", feature = "open-plan"))]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// [`AddedFaces::connectors_told`] of the session, read of its router where it has one: the
    /// router holds the faces' declarations and the gossip then. No once the session is closed.
    pub(crate) fn connectors_told(&self, declares: bool) -> bool {
        #[cfg(feature = "router")]
        if let Some(told) = self.routed_connectors_told(declares) {
            return told;
        }
        self.live()
            .is_some_and(|held| held.0.connectors_told(declares))
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    AddedFaces<L, C, Abi> for EngineState<L, C, Abi>
{
    fn besides_pending(&self) -> bool {
        matches!(self.engine.besides, Besides::Dialled { .. })
            && self.faces.placed().any(|(_, place)| {
                place.id != DIAL_FACE
                    // A build without gossip dials no such face while it opens.
                    && !(cfg!(feature = "gossip") && place.life.role() == LinkRole::Attached)
                    && match place.life.phase() {
                        // Idle until its first look opens it (`Session::seat_besides`).
                        LinkPhase::Idle
                        | LinkPhase::Dialing { .. }
                        | LinkPhase::Handshaking { .. } => true,
                        LinkPhase::Backoff { .. } => {
                            self.engine.config.persistence.connect_required
                        }
                        _ => false,
                    }
            })
    }

    #[cfg(feature = "gossip")]
    fn told_pending(&self) -> bool {
        self.faces.placed().any(|(_, place)| {
            place.life.role() == LinkRole::Attached
                && matches!(
                    place.life.phase(),
                    LinkPhase::Idle | LinkPhase::Dialing { .. } | LinkPhase::Handshaking { .. }
                )
        }) || (self.engine.gossip.as_ref())
            .is_some_and(|gossip| gossip.awaits(|node| self.reaches(node)))
    }

    #[cfg(feature = "open-plan")]
    fn tried(&self, row: usize) -> bool {
        let Besides::Dialled { .. } = self.engine.besides else {
            return self.faces.get(0).is_none_or(|place| {
                let life = &place.life;
                row < life.rows_walked()
                    || (row == life.endpoint_row()
                        && matches!(life.phase(), LinkPhase::Up | LinkPhase::Held))
            });
        };
        let under_way = |life: &wz_session_core::link_life::FaceLife| {
            matches!(life.role(), LinkRole::Added { row: added } if usize::from(added) == row)
                && matches!(
                    life.phase(),
                    LinkPhase::Idle | LinkPhase::Dialing { .. } | LinkPhase::Handshaking { .. }
                )
        };
        // The endpoints besides were given their faces as the walk's settled, so one without has none
        // to wait for.
        !self.faces.placed().any(|(_, place)| under_way(&place.life))
    }

    #[cfg(any(feature = "gossip", feature = "open-plan"))]
    fn connectors_up(&self) -> impl Iterator<Item = (usize, FaceId, bool)> + '_ {
        self.faces.placed().filter_map(|(at, place)| {
            let facts = FaceRec::facts(place)?;
            #[cfg(feature = "gossip")]
            let named = (self.engine.gossip.as_ref())
                .zip(facts.peer.as_ref())
                .is_some_and(|(gossip, peer)| gossip.connects(peer));
            #[cfg(not(feature = "gossip"))]
            let named = false;
            let dialled = place.life.role() != LinkRole::Taken
                || named
                || facts.peer.is_some_and(|peer| self.stands_by_for(&peer));
            if !dialled {
                return None;
            }
            #[cfg(feature = "declare")]
            let ends = facts.peer_hat == Some(true);
            // A build that reads no Declare hears no Final, so it waits for none.
            #[cfg(not(feature = "declare"))]
            let (_, ends) = (facts, false);
            Some((at, place.id, ends))
        })
    }

    #[cfg(any(feature = "gossip", feature = "open-plan"))]
    fn stands_by_for(&self, node: &SessionZid) -> bool {
        let links = &self.engine.transport.links;
        self.faces
            .placed()
            .any(|(at, _)| links.stands_by_for(&self.faces, at).as_ref() == Some(node))
    }

    fn holder_up(&self, at: usize) -> bool {
        let links = &self.engine.transport.links;
        links
            .stands_by_for(&self.faces, at)
            .is_some_and(|node| self.reaches(&node))
    }

    fn reaches(&self, node: &SessionZid) -> bool {
        self.faces.placed().any(|(_, place)| {
            FaceRec::sent_to(place).is_some_and(|facts| facts.peer.as_ref() == Some(node))
        })
    }

    #[cfg(any(feature = "gossip", feature = "open-plan"))]
    fn connectors_told(&self, declares: bool) -> bool {
        #[cfg(feature = "gossip")]
        let gossip = self.engine.gossip.as_ref();
        #[cfg(feature = "gossip")]
        if self.told_pending() || gossip.is_some_and(|gossip| !gossip.rests()) {
            return false;
        }
        self.connectors_up().all(|(at, id, ends)| {
            let ended = ends
                && self.faces.face(at).is_some_and(|place| {
                    place
                        .row
                        .peer
                        .remote_subscribers()
                        .initial_declarations_final()
                });
            if ended || (declares && ends) {
                return ended;
            }
            #[cfg(feature = "gossip")]
            {
                gossip.is_none_or(|gossip| gossip.told_by(id))
            }
            #[cfg(not(feature = "gossip"))]
            {
                let _ = id;
                true
            }
        })
    }

    #[cfg(feature = "gossip")]
    fn told_until_us(&self, since_us: u64) -> u64 {
        let window_ms = self
            .engine
            .config
            .gossip
            .map_or(0, |ask| u64::from(ask.start_window_ms));
        since_us.saturating_add(window_ms.saturating_mul(1000))
    }

    fn besides_short(&self) -> bool {
        self.engine.config.persistence.connect_required && self.engine.besides.short()
    }

    #[cfg(feature = "call-cause")]
    fn unreached(&self) -> Unreached {
        let kept = self.faces.get(0).and_then(|dial| refusal_of(&dial.up));
        Unreached {
            last: kept.and_then(|kept| self.engine.besides.unreached(kept)),
        }
    }

    #[cfg(feature = "call-cause")]
    #[cold]
    #[inline(never)]
    fn keep_unreached(&mut self, at: usize) {
        if !self.engine.config.persistence.connect_required {
            return;
        }
        let gone = (self.faces.get(at))
            .filter(|place| matches!(place.life.role(), LinkRole::Added { .. }))
            .and_then(|place| refusal_of(&place.up))
            .and_then(|gone| self.engine.besides.unreached(gone));
        let Some(gone) = gone else {
            return;
        };
        let told = match self.unreached().last {
            Some(before) => gone.or_answered(&before),
            None => gone,
        };
        if let Some(dial) = self.faces.get_mut(0) {
            dial.up.refusal.put(TransportRefusal::Unreachable(told));
        }
    }

    fn next_beside(&mut self) -> Option<(u8, OpenLeft)> {
        let life = &self.faces.get(0)?.life;
        let dials = self.engine.transport.endpoints.dials();
        if self.engine.besides.owes_at(life.phase()) {
            self.engine.besides = Besides::dialled(
                // A row is below MAX_STATIC_CONNECT, which the 64 link slots bound
                // (`link_restriction::DIAL_SLOTS`).
                u8::try_from(life.endpoint_row()).unwrap_or(u8::MAX),
                #[cfg(feature = "link-times")]
                u8::try_from(life.rows_walked()).unwrap_or(u8::MAX),
                dials,
            );
        }
        #[cfg(feature = "link-times")]
        while let Some(spent) = self.engine.besides.next_row(dials).filter(|row| {
            let pace = self.engine.config.persistence.connect_pace;
            self.engine.besides.had_its_dial(*row)
                && self
                    .engine
                    .transport
                    .dial_pace(usize::from(*row), pace)
                    .tries_once()
        }) {
            self.engine.besides.seated(spent);
        }
        let row = self.engine.besides.next_row(dials)?;
        Some((row, life.open_left()))
    }

    fn dial_named(
        &mut self,
        (held, room): (HeldFace, BodyRoom<L>),
        named: &LocatorText,
        node: Option<NodeZid>,
    ) -> Result<(), Refusal> {
        // SAFETY: the row's place for a link is free (`RowFor::Free`) and lies in the row, which
        // is kept while the session is; the session's lock, held here, lets nothing else write it.
        let mut place = unsafe { InPlace::new(room) };
        let mut dial = Dial::named(
            match node {
                Some(node) => DialNamed::for_node(named.clone(), node),
                None => DialNamed::apart(named.clone()),
            },
            Begun::default(),
        );
        // The dial is begun here and asked at each step, as the dial role's is: the session is
        // held here, and a connection is not waited for while it is.
        let made = self.engine.transport.begin_dial(&mut dial, &mut place)?;
        let at = held.at();
        // What its dial's endpoint states of the link's life.
        #[cfg(feature = "link-settings")]
        let times = {
            let transport = &self.engine.transport;
            transport.life_times(dial.reaches(0, &transport.endpoints), node.as_ref())
        };
        // Its life walks the one endpoint named apart, once.
        let life = (self.link_times(), LinkRole::Attached, 1);
        if !self.push_face(held, life, super::link_sets::attached()) {
            return Err(Refusal::FacesFull);
        }
        // A dial that wakes the session itself is looked at then, not at a dial's pace
        // (`LinkSupervisor::under_way`).
        let answer = self
            .engine
            .transport
            .links
            .put_begun(&mut self.faces, at, dial, made);
        let now_us = self.now_us();
        if let Some(place) = self.faces.get_mut(at) {
            // The life dials its endpoint at its open, the dial begun above.
            let lives = &mut self.engine.lives;
            let _ = place.life.input(LinkInput::Open, now_us, lives);
            #[cfg(feature = "link-settings")]
            place.life.bound_dial(times);
            let _ = place.life.input(answer, now_us, lives);
        }
        Ok(())
    }

    // Out of line: the life of the face is made in this frame, not in the walk of the ports, which
    // listens on them again and refuses them by calls deeper than this one.
    #[inline(never)]
    fn take_face(&mut self, held: HeldFace, port: usize) -> Result<usize, Untaken> {
        // A port whose entry has no room left is held apart, or under `accept-pending-close` has
        // its link taken and closed unread here, as the session's one budget closes it.
        #[cfg(feature = "listen-set")]
        if self.engine.config.listen_shares.states_any()
            && self.row_full(&self.entry_handshakes(), port)
        {
            return Err(Untaken::Handshaking);
        }
        let at = held.at();
        let life = (self.link_times(), LinkRole::Taken, 0);
        if self.push_face(held, life, super::link_sets::taken(port)) {
            // The face keeps the row of its port, by which its entry's handshakes are counted.
            #[cfg(feature = "listen-set")]
            if let Some(place) = self.faces.get_mut(at) {
                place.taken_on = u8::try_from(port).ok();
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
                    place.life.role() == LinkRole::Taken
                        && matches!(place.life.phase(), LinkPhase::Handshaking { .. })
                })
                .count(),
            "the census counts each handshake of a link taken off a port"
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

    // A client that is no node places every remote north and takes one north link, its dial, so
    // its ports take nothing (`zenoh/src/net/runtime/region.rs` @
    // `(WhatAmI::Peer | WhatAmI::Client, WhatAmI::Router) | (WhatAmI::Client, WhatAmI::Peer) => {`).
    // A client node takes what its south partition places south; its router refuses a second
    // north link once the link is up (`Session::hold_in_router`), as upstream refuses it
    // (`zenoh/src/net/runtime/mod.rs` @
    // `bail!("Client runtimes only accept one north-bound transport");`).
    #[inline(never)]
    fn hold_ports_while_handshaking(&mut self) -> bool {
        let held = (self.engine.config.whatami == WhatAmI::Client
            && self.engine.config.node.is_none())
            || (self.handshakes_full() && !self.engine.policy.accept_pending_close());
        self.engine.transport.links.hold_ports(held);
        #[cfg(feature = "listen-set")]
        if let Some(apart) = self.rows_held_apart() {
            self.engine.transport.links.hold_rows(|row| apart.held(row));
        }
        held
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
            let Some(port) = place.taken_on else {
                continue;
            };
            if !matches!(place.life.phase(), LinkPhase::Handshaking { .. }) {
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
    fn faces_full(&self) -> bool {
        // The dial role's face is the one held beside those `max_faces` counts.
        let dials = usize::from(self.faces.kind(0) == Some(FaceKind::Dial));
        self.faces.faces().count() >= self.engine.config.max_faces.saturating_add(dials)
    }

    fn place_for(
        &self,
        mut row: impl FnMut(&Self, usize) -> RowFor<BodyRoom<L>>,
    ) -> Option<(HeldFace, BodyRoom<L>)> {
        let mut rows = (0..self.faces.places())
            .filter(|&at| self.faces.kind(at).is_none())
            .map(|at| (at, row(self, at)));
        // Where no send on another thread holds a row's last parts, the first free place decides.
        #[cfg(wz_place_waits)]
        let found = rows.find(|(_, row)| !matches!(row, RowFor::Held));
        #[cfg(not(wz_place_waits))]
        let found = rows.next();
        match found? {
            (at, RowFor::Free(room)) => {
                let id = self.engine.transport.links.next_face_id();
                Some((HeldFace::new(at, id), room))
            }
            _ => None,
        }
    }

    fn push_face(
        &mut self,
        held: HeldFace,
        life: (LinkTimes, LinkRole, usize),
        slot: wz_session_core::link_restriction::FaceLink,
    ) -> bool {
        self.engine.transport.links.advance_face_id();
        // The face's row first, its life and its tables where they lie in the session's table of
        // faces, no link in it, then the face, held in the row where it lies.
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
        if transport.links.hold_place(faces, at).is_none() {
            // The row is the table's taken just above, free of a face, so this is not reached;
            // were it, the row goes as a refused place's does.
            faces.let_go(at);
            return false;
        }
        matching.wrote();
        true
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
            .map(|place| (place.id, registry::place_is_owed(place)))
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
        self.departed
            .remove_face(&self.matching, HeldFace::new(at, id));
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
        for at in 0..self.faces.places() {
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
        if guard.0.engine.config.groups > 0 {
            return Err(refused(Refusal::GroupBesideLinks));
        }
        // The dial keeps the endpoint's text as its own, in a row's length, as the open keeps the
        // config's: no memory of the heap after the open.
        let Ok(named) = LocatorText::try_from(endpoint) else {
            return Err(refused(Refusal::TextTooLong));
        };
        self.dial_named(&mut guard.0, &named, node).map_err(refused)
    }

    /// Whether a link dialled at `locator` would give the node `zid` nothing the session does not
    /// hold: a face holds the node, and the session holds one link to a peer, or the peer does, or
    /// a link of the face carries the same priorities with the same reliability
    /// (`SessionLinkActions::holds_link_as`). No count is asked: the end that takes a link counts
    /// it (`DirectIo::join_held_face`), as upstream's does.
    #[cfg(all(wz_face_joins, any(feature = "gossip", feature = "scout-autoconnect")))]
    pub(super) fn repeats_link(
        &self,
        core: &EngineState<L, C, Abi>,
        zid: &[u8],
        locator: &str,
    ) -> bool {
        let zid = canonical_zid(zid);
        let held = core.faces.placed().find_map(|(at, place)| {
            let peer = FaceRec::sent_to(place)?.peer.as_ref()?;
            (canonical_zid(peer.as_slice()) == zid).then_some(at)
        });
        held.is_some_and(|at| {
            core.engine.transport.peer_links.is_none() || self.face_takes_no_link(core, at, locator)
        })
    }

    /// Whether a face opened at `locator` would give the session a link to the node `zid` it holds
    /// none of and dials none of itself: what the autoconnect asks before each dial.
    #[cfg(feature = "scout-autoconnect")]
    pub(crate) fn wants_link(&self, zid: &[u8], locator: &str) -> bool {
        let Some(live) = self.live() else {
            return false;
        };
        let core = &live.0;
        if core.engine.transport.endpoints.dials_locator(locator) {
            return false;
        }
        #[cfg(wz_face_joins)]
        let repeated = self.repeats_link(core, zid, locator);
        #[cfg(not(wz_face_joins))]
        let repeated = core.faces.placed().any(|(_, place)| {
            FaceRec::sent_to(place)
                .and_then(|facts| facts.peer.as_ref())
                .is_some_and(|peer| canonical_zid(peer.as_slice()) == canonical_zid(zid))
        });
        !repeated
    }

    /// Whether the link the face `id` was dialled for is still being made or shaken hands on.
    #[cfg(feature = "scout-autoconnect")]
    pub(crate) fn dial_under_way(&self, id: FaceId) -> bool {
        self.live().is_some_and(|live| {
            live.0.faces.placed().any(|(_, place)| {
                let phase = place.life.phase();
                place.id == id
                    && matches!(
                        phase,
                        LinkPhase::Dialing { .. } | LinkPhase::Handshaking { .. }
                    )
            })
        })
    }

    /// [`AddedFaces::dial_named`] at the place the face is given, the face held by the read, which
    /// steps each face itself: the id it is known by.
    pub(super) fn dial_named(
        &self,
        core: &mut EngineState<L, C, Abi>,
        named: &LocatorText,
        node: Option<NodeZid>,
    ) -> Result<FaceId, Refusal> {
        let given = self.free_place(core).ok_or(Refusal::FacesFull)?;
        let (at, id) = (given.0.at(), given.0.id());
        core.dial_named(given, named, node)?;
        self.hold_dialled(at);
        Ok(id)
    }

    /// Give each of the session's endpoints besides the dial role's that has no face yet a face of
    /// its own, in the order of their rows while the session has a place for one
    /// (`Self::free_place`), its life dialling it again while the retry lasts (`LinkRole::Added`):
    /// an endpoint past the places waits for one, which the face of an endpoint that refused its
    /// dial leaves it. The face's first look opens that life (`Self::look_input`), which dials the
    /// endpoint as the dial role's dials its own.
    // Out of line, for the stack: a new face's life and the statement its row's pace is read of lie in
    // this frame, and not under the dial and the replay of the look that asks.
    #[inline(never)]
    pub(super) fn seat_besides(&self, core: &mut EngineState<L, C, Abi>) {
        while let Some((row, left)) = core.next_beside() {
            let Some((held, _)) = self.free_place(core) else {
                return;
            };
            core.engine.besides.seated(row);
            let at = held.at();
            let life = (
                core.link_times(),
                LinkRole::Added {
                    row: u16::from(row),
                },
                core.engine.transport.endpoints.dials(),
            );
            // An endpoint past the places is dialled once a face that gave up leaves it one.
            let goes_on = !core.engine.config.persistence.connect_required
                && core.engine.transport.endpoints.dials()
                    <= core.engine.config.max_faces.saturating_add(1);
            if core.push_face(held, life, super::link_sets::attached()) {
                // An endpoint dialled besides the first is dialled as the open dials that one.
                if let Some(place) = core.faces.get_mut(at) {
                    place.life.open_within(left, goes_on);
                }
                self.hold_dialled(at);
            }
        }
    }

    /// The free place a face added now would take, and its row's place for a link, the read's row
    /// made first. `None` when the session holds as many faces as `max_faces` admits, or no free
    /// place or row is left.
    // Out of line: an endpoint's face, a link taken off a port and an attach each ask it.
    #[inline(never)]
    pub(super) fn free_place(
        &self,
        core: &EngineState<L, C, Abi>,
    ) -> Option<(HeldFace, BodyRoom<L>)> {
        // A face past `max_faces` would have no buffers: the arena holds the links of as many
        // faces as the config admits.
        if core.faces_full() {
            return None;
        }
        core.place_for(|core, at| self.row_for(core, at))
    }

    /// Have the read turn the face at `at`, whose dial was just begun or is its life's to begin, or
    /// whose link was taken off a port and waits to be placed, from its next turn on, its life looked at once: what placed it holds the session's lock and not
    /// the face's read slot, so only a look notes when the dial is next asked and given up, and
    /// a look comes only when the life's entry is armed (`Self::arm_life`).
    pub(super) fn hold_dialled(&self, at: usize) {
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
        self.live().is_some_and(|core| core.0.faces_full())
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
    use super::{Besides, Rows};
    use wz_session_core::link_life::LinkPhase;

    /// The three endpoints of a session dialled besides the one in row `settled`, none given a face
    /// yet.
    fn dialled(settled: u8) -> Besides {
        dialled_of(settled, 3)
    }

    /// The same of `dials` endpoints.
    fn dialled_of(settled: u8, dials: usize) -> Besides {
        Besides::dialled(
            settled,
            #[cfg(feature = "link-times")]
            settled,
            dials,
        )
    }

    /// An open that dials three endpoints, settled on the middle one, is short until both others
    /// came up: a face that comes up twice counts once, the settled row and a row past the
    /// endpoints count for none, and nothing is short before they were dialled. Turned red by a
    /// count that adds each coming up (two of one face standing for one missed), or that counts a
    /// row that is not one dialled besides (the settled row's `take` in `Besides::dialled`, the
    /// bound of `Rows::below`).
    #[test]
    fn an_open_is_short_until_each_endpoint_besides_came_up_once() {
        assert!(!Besides::Owed.short(), "nothing dialled yet");
        let mut besides = dialled(1);
        assert!(besides.short(), "none came up");
        besides.came_up(0);
        besides.came_up(0);
        assert!(besides.short(), "one face up twice is one of two");
        besides.came_up(1);
        besides.came_up(3);
        assert!(
            besides.short(),
            "the settled row and a row past them are none of two"
        );
        besides.came_up(2);
        assert!(!besides.short(), "both came up");
        let mut alone = dialled_of(0, 1);
        assert!(!alone.short(), "one endpoint, none besides");
        alone.came_up(u16::MAX);
        assert_eq!(alone, dialled_of(0, 1), "a row past the bits");
    }

    /// The rows below the endpoints a session dials are each of them and no other, for every count
    /// up to the most it dials. Turned red by a byte of the rows left out or filled past the count
    /// (`Rows::below`), and by a row taken from another's byte (`Rows::take`).
    #[test]
    fn the_rows_of_a_dial_set_are_those_below_its_count() {
        for dials in 0..=wz_session_core::caps::MAX_STATIC_CONNECT {
            let mut rows = Rows::below(dials);
            for row in 0..dials {
                assert!(!rows.none(), "{dials} dialled, {row} taken");
                let before = rows;
                rows.take(row);
                assert_ne!(rows, before, "{dials} dialled, row {row}");
            }
            assert!(rows.none(), "{dials} dialled");
        }
    }

    /// The endpoints besides the dial role's are owed their faces exactly while that face stands up
    /// or held and they were not dialled yet, a session that owes none of them included. Turned
    /// red by a phase left out of `owes_at`, or by one read for a session whose endpoints were
    /// dialled or that owes none (its `Self::Owed` guard).
    #[test]
    fn the_besides_are_owed_their_faces_while_the_dial_role_is_settled() {
        for settled in [LinkPhase::Up, LinkPhase::Held] {
            assert!(Besides::Owed.owes_at(settled), "{settled:?}");
            assert!(!Besides::Unowed.owes_at(settled), "{settled:?}");
            assert!(!dialled(1).owes_at(settled), "{settled:?}");
        }
        for under_way in [
            LinkPhase::Idle,
            LinkPhase::Dialing { row: 0 },
            LinkPhase::Backoff { until_us: 5 },
            LinkPhase::Closed,
        ] {
            assert!(!Besides::Owed.owes_at(under_way), "{under_way:?}");
        }
    }

    /// The endpoints besides the settled one are given their faces in the order of their rows, each
    /// once and the settled one never, wherever it lies, and none before they are dialled. Turned
    /// red by a walk that gives the settled row a face (`next_row`'s step past it), that stays on
    /// a row seated (`seated`), or that goes past the last row dialled.
    #[test]
    fn each_endpoint_besides_the_settled_one_is_seated_once_in_order() {
        for (settled, rows) in [(0, [1, 2]), (1, [0, 2]), (2, [0, 1])] {
            let mut besides = dialled(settled);
            for row in rows {
                assert_eq!(besides.next_row(3), Some(row), "settled {settled}");
                assert_eq!(
                    besides.next_row(3),
                    Some(row),
                    "a row not seated stays next"
                );
                besides.seated(row);
            }
            assert_eq!(besides.next_row(3), None, "settled {settled}");
        }
        let mut owed = Besides::Owed;
        owed.seated(0);
        assert_eq!((owed, owed.next_row(3)), (Besides::Owed, None));
        assert_eq!(Besides::Unowed.next_row(3), None);
    }

    /// The dial role's face dials any of the session's endpoints until the endpoints besides the
    /// one it settled on were dialled, and that one alone after. Turned red by a dial role that
    /// walks on to an endpoint dialled as a face of its own (the `Dialled` arm of
    /// `dial_role_dials`), or one refused an endpoint before they were dialled (its other arm).
    #[test]
    fn the_dial_role_dials_only_its_settled_endpoint_once_the_besides_were_dialled() {
        for besides in [Besides::Unowed, Besides::Owed] {
            assert!(
                (0..3).all(|row| besides.dial_role_dials(row)),
                "{besides:?} dials every endpoint"
            );
        }
        let dialled = dialled(1);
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
