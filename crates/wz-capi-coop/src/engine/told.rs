// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the session's watchers of its faces are not told yet, held where the faces are, with
//! nothing allocated, and the faces as the changes told so far announced them.
//!
//! Each face's place holds its arrival and its departure untold (`Face::untold`, two changes at
//! most), and each row of a group's member table, one member each, its own (`group`): the plane
//! queues the seat of each change as it is held ([`RowAt::seat`]), and the hand-out takes out the
//! change of the seat at the queue's front, so in the order the face table made them
//! (`AskedRow::Untold`). A taken face that
//! goes keeps its place, departed, until its departure is told, and the place is not given up for a
//! face that comes: the state the watchers are told is never lost, and a face refused for those
//! places is counted apart (`Telling::full_for_untold`). A history of the faces reads them as the
//! changes taken out announced them (`AskedRow::Announced`), from those places and nothing kept
//! beside them. Every one of these readers is the one walk of the rows (`Telling::read_row`).
//!
//! A session's unicast face holds one link, so a face's place holds one row, but in a build that
//! joins a second link to a peer to the face it is up to (`wz_face_joins`): a face that holds
//! joined links is listed a row for each, read off the face's actions under the session's lock.

use super::*;
#[cfg(feature = "link-facts")]
use wz_runtime_coop::faces::LinkCounts;
use wz_session_core::face::{EndNames, EndpointId, LinkTexts, NumberedRow, RowTexts, TextId};
use wz_session_core::face_plane::{Announced, Seat, UntoldChange, SEATS_PER_CELL};

use core::ffi::c_void;
use core::mem::ManuallyDrop;
use wz_capi_port::lodge::{Lent, Strong};
use wz_session_core::face::RowGathering;

/// The texts the rows of the session's faces name, as the session holds them: the names of a
/// face's link's ends, which its record keeps ([`EndNames`]), and the endpoints of the groups the
/// config lists, as written, which a member's row names by its group's row of the list and the
/// table of groups holds in each group's plan (`group`). What a row is read through under the
/// session's lock, and copied out of with it for a reader that holds none.
struct FaceTexts<'a> {
    names: Option<&'a EndNames>,
    #[cfg(feature = "group")]
    groups: &'a dyn group::GroupEndpoints,
}

impl RowTexts for FaceTexts<'_> {
    fn text(&self, id: TextId) -> &str {
        self.names.map_or("", |names| names.name(id))
    }

    fn endpoint(&self, id: EndpointId) -> &str {
        #[cfg(feature = "group")]
        {
            self.groups.endpoint(id.index())
        }
        // A build without groups joins none, whose endpoint a row could name.
        #[cfg(not(feature = "group"))]
        {
            let _ = id;
            ""
        }
    }
}

/// Whether a table of `held` places, `untold` of them held beside the dial role's for departures
/// untold, that is full for `max_faces`, would have had room without those: what makes a refusal
/// one of the departures untold rather than of the faces that stand. A table with room is full for
/// nothing, so `untold`, a count of the faces, is asked of a full table alone: an accept below
/// `max_faces` reads no face for it.
#[cfg(feature = "listen")]
fn full_for_untold(held: usize, untold: impl FnOnce() -> usize, max_faces: usize) -> bool {
    held > max_faces && held.saturating_sub(untold()) <= max_faces
}

/// The row a reader of the session's faces asks their walk for ([`Telling::read_row`]).
#[derive(Clone, Copy)]
pub(super) enum AskedRow {
    /// The row at this cursor of those that stand, in the order [`Telling::standing_faces`] lists
    /// them: a face that holds joined links counts a row for each.
    Standing(usize),
    /// The row at this cursor of the faces as the changes taken out announced them, asked while a
    /// history holds the hand-out, so no change is taken out between two rows.
    Announced(usize),
    /// The first change held untold, which the cell of the seat at the front of the plane's queue
    /// holds, taken out.
    Untold,
}

/// The row the walk of the faces answered.
pub(super) struct ReadRow {
    /// Where the row lies, for what is read of its link beside it.
    #[cfg(feature = "link-facts")]
    at: RowAt,
    /// The change the row tells of the face; an arrival for a row read as it stands.
    pub(super) kind: FaceEventKind,
    /// The row with the texts it names, numbered by none: the hand-out numbers a change it takes
    /// out (`FacePlane::take_next`).
    pub(super) told: NumberedRow,
}

/// The cells of the faces the session holds changes untold in, each [`SEATS_PER_CELL`] changes at
/// most: each face's place, again for the changes of its own joined link where links join faces,
/// and each row of a group's member table the build fixes. A table that grows its rows past them
/// asks room for each as it grows it (`EventSink::room_for_member`).
pub(super) const FACE_CELLS: usize = crate::arena::MAX_FACE_SETS * PLACE_CELLS + MEMBER_CELLS;

/// The cells of a face's place: its face's, and its own joined link's where links join faces.
const PLACE_CELLS: usize = if cfg!(wz_face_joins) { 2 } else { 1 };

/// The cells of the rows of the members of the groups a session joins, as the build fixes them.
#[cfg(feature = "group")]
const MEMBER_CELLS: usize = crate::arena::GROUP_FACES * group::GROUP_MEMBERS;
/// See the form of a build that joins groups.
#[cfg(not(feature = "group"))]
const MEMBER_CELLS: usize = 0;

/// The seats of the plane's queue of the changes held untold, which the session lends it
/// (`StatePlaces::faces`): two for each cell ([`SEATS_PER_CELL`]). A cell is given to no other
/// face or member while its departure is untold and takes an arrival only while it holds nothing
/// untold, so no cell holds more than its arrival and its departure, and the queue, which holds a
/// seat for each change held, is never full: it has no case for a full one.
pub(super) const FACE_SEATS: usize = SEATS_PER_CELL * FACE_CELLS;

/// The bits a member's row takes of its seat, below the place of its group's face.
const MEMBER_ROW_BITS: u32 = 20;
/// The seat of a cell of a joined link, beside the place's number.
#[cfg(wz_face_joins)]
const LINK_SEAT: u32 = 1 << 30;
/// The seat of a member's row, beside its group's place and its row.
#[cfg(feature = "group")]
const MEMBER_SEAT: u32 = 1 << 31;

// Every cell is numbered apart: a place's number lies below the link's mark and below the bits a
// member's seat keeps its group's place in, and the fixed rows of a member table below its bits.
const _: () = assert!(crate::arena::MAX_FACE_SETS <= 1 << (31 - MEMBER_ROW_BITS));
#[cfg(feature = "group")]
const _: () = assert!(group::GROUP_MEMBERS <= 1 << MEMBER_ROW_BITS);
// The seats lent are as many as the queue holds at most.
const _: () = assert!(FACE_SEATS <= wz_session_core::face_plane::MOST_SEATS);

/// Where a row of the session's faces lies.
#[derive(Clone, Copy)]
pub(super) enum RowAt {
    /// A face's place.
    Face(usize),
    /// The same, for the change of one link of the face.
    #[cfg(wz_face_joins)]
    Link(usize),
    /// A row of the member table of the group whose face is at the place.
    #[cfg(feature = "group")]
    Member(usize, usize),
}

impl RowAt {
    /// The seat of the cell the row lies in, which the plane's queue names its changes by.
    pub(super) fn seat(self) -> Seat {
        // Each number fits its bits (the assertions beside the marks); a place is below the count
        // of places, which fits a word.
        let number = match self {
            Self::Face(at) => at as u32,
            #[cfg(wz_face_joins)]
            Self::Link(at) => LINK_SEAT | at as u32,
            #[cfg(feature = "group")]
            Self::Member(at, row) => {
                debug_assert!(row < 1 << MEMBER_ROW_BITS, "a member's row fits its seat");
                MEMBER_SEAT | ((at as u32) << MEMBER_ROW_BITS) | row as u32
            }
        };
        Seat::new(number)
    }

    /// The row whose cell `seat` is ([`Self::seat`]).
    fn of_seat(seat: Seat) -> Self {
        let number = seat.number();
        #[cfg(feature = "group")]
        if number & MEMBER_SEAT != 0 {
            let place = (number & !MEMBER_SEAT) >> MEMBER_ROW_BITS;
            let row = number & ((1 << MEMBER_ROW_BITS) - 1);
            return Self::Member(place as usize, row as usize);
        }
        #[cfg(wz_face_joins)]
        if number & LINK_SEAT != 0 {
            return Self::Link((number & !LINK_SEAT) as usize);
        }
        Self::Face(number as usize)
    }
}

/// The choice of the row asked for by its cursor among those a walk offers it.
struct Pick {
    /// What is asked for, its cursor counted down by each row passed.
    asked: AskedRow,
    /// The row chosen.
    found: Option<RowAt>,
}

impl Pick {
    /// Offer the row at `at`, which `stands` as the reader asks. Whether the walk ends on it. A
    /// change untold is asked of the plane's queue, never of a walk, so none is chosen for it.
    /// The rows are walked in more than one walk (the faces', then the groups' members), so a
    /// pick that found its row ends every walk after it, which leaves the row chosen.
    fn offer(&mut self, at: RowAt, stands: bool) -> bool {
        if self.found.is_some() {
            return true;
        }
        let (AskedRow::Standing(left) | AskedRow::Announced(left)) = &mut self.asked else {
            return false;
        };
        if !stands {
            return false;
        }
        match left.checked_sub(1) {
            Some(rest) => {
                *left = rest;
                false
            }
            None => {
                self.found = Some(at);
                true
            }
        }
    }
}

/// The row of the face `face`, at the place whose row is `row` and which holds `told` untold, as
/// `asked` reads it: `None` for a face that does not stand so, and for one asked for its change,
/// whose row the change names.
fn face_row<'a, L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>(
    face: &'a Face<C, L, Abi>,
    row: &'a registry::RowHold,
    told: &'a registry::Told,
    asked: AskedRow,
) -> Option<&'a FaceLinkRow> {
    match asked {
        AskedRow::Untold => return None,
        AskedRow::Standing(_) => {}
        AskedRow::Announced(_) => match told.untold.announced() {
            Announced::Absent => return None,
            Announced::As(row) => return Some(row),
            Announced::AsItStands => {}
        },
    }
    face.facts(row)?.standing_row()
}

/// What a link said beyond its row, where its place keeps it: none of a group's member and of a
/// link that joined a face that stands.
#[cfg(feature = "told-link-facts")]
type Said = Option<wz_session_core::face::SnapshotFacts>;

/// A build whose changes are told by their rows alone keeps nothing beyond them.
#[cfg(not(feature = "told-link-facts"))]
type Said = ();

/// What the link of the face of `told`'s place said beyond its row.
#[cfg(feature = "told-link-facts")]
fn said_at(told: &super::registry::Told) -> Said {
    told.said.clone()
}

/// See the one of a build that keeps it.
#[cfg(not(feature = "told-link-facts"))]
fn said_at(_told: &super::registry::Told) -> Said {}

/// `row`, with what its link said beyond it, numbered by none: the hand-out numbers a change it
/// takes out (`FacePlane::take_next`).
fn numbered(row: FaceLinkRow, texts: LinkTexts, said: Said) -> NumberedRow {
    let told = NumberedRow::new(0, row, texts);
    #[cfg(feature = "told-link-facts")]
    if let Some(said) = said {
        return told.saying(said);
    }
    #[cfg(not(feature = "told-link-facts"))]
    let () = said;
    told
}

/// What the session's side says of the sync of a face's link, for the peer's side to be read
/// where the router holds the face: the face's place, its replay told, and the peer's hat. None
/// for a member of a group, which the router does not hold.
#[cfg(all(feature = "link-facts", feature = "router"))]
pub(super) type SyncSide = Option<(usize, bool, Option<bool>)>;

/// A build that routes nothing reads every link's sync off the session's side alone.
#[cfg(all(feature = "link-facts", not(feature = "router")))]
pub(super) type SyncSide = ();

/// What the program is told of the faces and their peers: each face's change in the order it came,
/// and the facts of each link.
pub(super) trait Telling<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> {
    /// The one walk of the rows of the session's faces: each face's place in order, then each
    /// member of a group, in the order of the rows of its group's member table. The row `asked`
    /// asks for is picked on it, read where it lies, and read out with its ends' locators written
    /// ([`LinkTexts::read`]), so its reader holds no lock of the session; `None` past the last.
    ///
    /// - A standing row is the face's from what its link said as it came up, or the member's off
    ///   its row ([`AskedRow::Standing`]).
    /// - An announced row is read from what its place holds untold ([`Untold::announced`]) and
    ///   nothing kept beside it: a place whose arrival is untold is not read, one whose departure
    ///   alone is untold is read as the row it went as, one that holds nothing untold as it stands
    ///   ([`AskedRow::Announced`]).
    /// - An untold change is taken out of the cell of the seat at the front of the plane's queue
    ///   ([`FacePlane::next_seat`]), to be numbered by the hand-out, which counts it among the
    ///   changes taken. An arrival is told by the row the face came up with, read off its facts,
    ///   or off its departure when that is untold too; a departure by the row it went as. A
    ///   departed face's place whose departure is told is let go of once its texts are copied
    ///   ([`AskedRow::Untold`]).
    ///
    /// [`Untold::announced`]: wz_session_core::face_plane::Untold::announced
    /// [`FacePlane::next_seat`]: wz_session_core::face_plane::FacePlane::next_seat
    fn read_row(
        &mut self,
        asked: AskedRow,
        direct: &direct::DirectRows<L, C, Abi>,
    ) -> Option<ReadRow>;

    /// The standing row at cursor `at` ([`AskedRow::Standing`]), with what the face keeps of its link
    /// beside the row (`wz_capi_port::SessionApi::face_link_facts_at`): the end that opened it, as its
    /// establishment said, whether the two ends told each other their declarations, read as it is
    /// asked, and the frames and messages the link did not carry. A group's member is a member by
    /// its row, no exchange of the group's marks its declarations synced, and the group's link
    /// counts no member's frames: a member reports the messages its group's link lost in the
    /// join's life.
    #[cfg(feature = "link-facts")]
    fn face_link_facts_at(
        &mut self,
        at: usize,
        direct: &direct::DirectRows<L, C, Abi>,
    ) -> Option<(FaceLinkRow, LinkTexts, wz_capi_port::LinkFacts, SyncSide)>;

    /// What the session counts of its links as a whole, beside any one link's facts
    /// (`wz_capi_port::SessionApi::session_link_counts`): the unicast links that went since the
    /// open, and the messages each group's link lost in its join's life, each group once, however
    /// many members it has.
    #[cfg(feature = "link-facts")]
    fn session_link_counts(&self) -> wz_capi_port::SessionLinkCounts;

    /// What the link whose row names `said` said of itself as it came up, lent to `read`: read
    /// from the record of the face at the place `said` names while that face stands on the link
    /// the row was made for. `None`, `read` not called, once that link went, or another link came
    /// up at the place, which names a later count of the faces' changes
    /// (`FaceLinks::bring_up_with`), and for a row that names no link.
    #[cfg(feature = "link-accessors")]
    fn said_link<X>(
        &self,
        said: wz_session_core::face::SaidAt,
        read: impl FnOnce(SaidLink<'_>) -> X,
    ) -> Option<X>;

    /// The faces that stand (`wz_capi_port::SessionApi::face_snapshots`): each face's as its link said it
    /// came up, then each member of a group the session joined, a transport of its own as both
    /// upstreams report it, read from its peer row of the group's face (`group`).
    fn standing_faces(&self, direct: &direct::DirectRows<L, C, Abi>) -> Vec<FaceSnapshot>;

    /// [`Self::standing_faces`], each face of a link beside what `read` reads off the facts its
    /// link came up with, and each member of a group beside `None`, which came up by no link.
    fn standing_faces_with<'a, X>(
        &'a self,
        direct: &'a direct::DirectRows<L, C, Abi>,
        read: impl Fn(&UpFacts) -> X + 'a,
    ) -> impl Iterator<Item = (FaceSnapshot, Option<X>)> + 'a;

    /// The entities the admin space lists, as `admin_space::entities` merges them: what the
    /// application declared beyond its own session, its filters' Interests as its publishers and
    /// queriers, and what each face's peer declared and asked, the face placed by the role and the
    /// bound its link came up with. A face in its handshake names no peer yet and is left out, and
    /// so is a member of a group.
    #[cfg(feature = "admin-space")]
    fn admin_declarations(&self, own_zid_hex: &str) -> Vec<wz_admin::adminspace::AdminDeclaration>;

    /// Whether the table is full for `max_faces` only by the places taken faces keep for their
    /// departures untold: a face refused now is counted apart (`FacePlane::refused_for_untold`).
    /// The dial role's place is its own and counts in neither.
    #[cfg(feature = "listen")]
    fn full_for_untold(&self) -> bool;
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Telling<L, C, Abi> for EngineState<L, C, Abi>
{
    fn read_row(
        &mut self,
        asked: AskedRow,
        direct: &direct::DirectRows<L, C, Abi>,
    ) -> Option<ReadRow> {
        #[cfg(not(wz_face_joins))]
        let _ = direct;
        // A change told by no row (an arrival whose row went with its facts before it was told, a
        // watch having come between, or a cell that holds no change for its seat) is told nothing:
        // the next one is looked for.
        loop {
            #[cfg(wz_face_joins)]
            let mut joined: Option<FaceLinkRow> = None;
            #[cfg(wz_face_joins)]
            let mut joined_names = EndNames::default();
            let at = if let AskedRow::Untold = asked {
                RowAt::of_seat(self.watchers.next_seat()?)
            } else {
                let mut pick = Pick { asked, found: None };
                for (at, place) in self.faces.placed() {
                    let stands = face_row(place.face, place.row, place.told, asked).is_some();
                    // A face that holds joined links stands by a row for each of them.
                    #[cfg(wz_face_joins)]
                    if let (true, AskedRow::Standing(left)) = (stands, &mut pick.asked) {
                        match joined_row_at(direct, at, *left, &mut joined_names) {
                            Some(Ok(row)) => {
                                joined = Some(row);
                                pick.found = Some(RowAt::Face(at));
                                break;
                            }
                            Some(Err(links)) => {
                                *left = left.saturating_sub(links);
                                continue;
                            }
                            None => {}
                        }
                    }
                    if pick.offer(RowAt::Face(at), stands) {
                        break;
                    }
                }
                #[cfg(feature = "group")]
                'groups: for (at, group) in self.engine.groups.placed() {
                    for row in 0..group.member_rows() {
                        let stands = match asked {
                            AskedRow::Standing(_) => group.member(row).is_some(),
                            AskedRow::Announced(_) | AskedRow::Untold => group
                                .changes(row)
                                .is_some_and(|changes| changes.announced().is_some()),
                        };
                        if pick.offer(RowAt::Member(at, row), stands) {
                            break 'groups;
                        }
                    }
                }
                pick.found?
            };
            let read = 'read: {
                match at {
                    RowAt::Face(at) => {
                        let Some(place) = self.faces.place_mut(at) else {
                            break 'read None;
                        };
                        let names = &place.up.names;
                        if let AskedRow::Untold = asked {
                            let (kind, row) = match place.told.untold.take_first() {
                                Some(UntoldChange::Came(went)) => (
                                    FaceEventKind::Up,
                                    went.or_else(|| place.face.up.facts.get()?.row),
                                ),
                                Some(UntoldChange::Went(row)) => (FaceEventKind::Down, Some(row)),
                                None => break 'read None,
                            };
                            Some((kind, row, Some(names), said_at(place.told)))
                        } else {
                            #[cfg(wz_face_joins)]
                            let (row, names) = match joined {
                                Some(row) => (row, &joined_names),
                                None => match face_row(place.face, place.row, place.told, asked) {
                                    Some(row) => (*row, names),
                                    None => break 'read None,
                                },
                            };
                            #[cfg(not(wz_face_joins))]
                            let Some(&row) = face_row(place.face, place.row, place.told, asked) else {
                                break 'read None;
                            };
                            Some((FaceEventKind::Up, Some(row), Some(names), Said::default()))
                        }
                    }
                    // A link that joined is told by the row it joined as, or by the row it went as
                    // when its departure is untold too; the face's own link, lost while joined
                    // links carry the face, by the row the face came up with. Read through the
                    // names kept as the link changed, not the place's, which may name another link
                    // by now.
                    #[cfg(wz_face_joins)]
                    RowAt::Link(place_at) => {
                        let Some(place) = self.faces.place_mut(place_at) else {
                            break 'read None;
                        };
                        let (kind, told) = match place.told.links.take_first() {
                            Some(UntoldChange::Came(went)) => (
                                FaceEventKind::LinkUp,
                                went.or_else(|| place.told.joined.clone()),
                            ),
                            Some(UntoldChange::Went(told)) => (FaceEventKind::LinkDown, Some(told)),
                            None => break 'read None,
                        };
                        self.let_go_if_spent(place_at);
                        let Some((row, names)) = told else {
                            break 'read None;
                        };
                        let (row, texts) = LinkTexts::read(&row, &names);
                        return Some(ReadRow {
                            #[cfg(feature = "link-facts")]
                            at,
                            kind,
                            told: NumberedRow::new(0, row, texts),
                        });
                    }
                    #[cfg(feature = "group")]
                    RowAt::Member(at, row) => {
                        let Some(group) = group_at(&self.faces, &self.engine.groups, at) else {
                            break 'read None;
                        };
                        let found = match asked {
                            AskedRow::Standing(_) => {
                                group.member(row).map(|facts| (FaceEventKind::Up, facts))
                            }
                            AskedRow::Announced(_) => group
                                .changes(row)
                                .and_then(|changes| changes.announced())
                                .map(|facts| (FaceEventKind::Up, facts)),
                            AskedRow::Untold => group
                                .changes(row)
                                .and_then(|changes| changes.take_first())
                                .map(|(change, facts)| {
                                    let kind = match change {
                                        UntoldChange::Came(_) => FaceEventKind::Up,
                                        UntoldChange::Went(()) => FaceEventKind::Down,
                                    };
                                    (kind, facts)
                                }),
                        };
                        let Some((kind, facts)) = found else {
                            break 'read None;
                        };
                        let row = self.member_row(group.row(), &facts);
                        Some((kind, Some(row), None, Said::default()))
                    }
                }
            };
            // A change untold whose cell held none is passed for the next; a row asked for by its
            // cursor that is not there is none.
            let Some((kind, row, names, said)) = read else {
                if let AskedRow::Untold = asked {
                    continue;
                }
                return None;
            };
            #[cfg(feature = "group")]
            let groups: &dyn group::GroupEndpoints = &self.engine.groups;
            let told = row.map(|row| {
                let texts = FaceTexts {
                    names,
                    #[cfg(feature = "group")]
                    groups,
                };
                LinkTexts::read(&row, &texts)
            });
            // A face taken besides the dial (`listen`) alone departs and keeps its place.
            #[cfg(feature = "listen")]
            if let (RowAt::Face(at), AskedRow::Untold) = (at, asked) {
                self.let_go_if_spent(at);
            }
            if let Some((row, texts)) = told {
                return Some(ReadRow {
                    #[cfg(feature = "link-facts")]
                    at,
                    kind,
                    told: numbered(row, texts, said),
                });
            }
        }
    }

    #[cfg(feature = "link-facts")]
    fn face_link_facts_at(
        &mut self,
        at: usize,
        direct: &direct::DirectRows<L, C, Abi>,
    ) -> Option<(FaceLinkRow, LinkTexts, wz_capi_port::LinkFacts, SyncSide)> {
        let ReadRow { at, told, .. } = self.read_row(AskedRow::Standing(at), direct)?;
        let (said, side) = match at {
            RowAt::Face(at) => {
                let place = self.faces.place(at)?;
                let face = place.face;
                let facts = face.facts(place.row)?;
                // Read through what the face's record keeps of its link, with no lend of the
                // place of its parts, which another thread may hold while it steps the link.
                let loss = face.link.placed().and_then(LinkCounts::link_loss);
                let ours = face.up.replay.finished();
                let said = wz_capi_port::LinkFacts {
                    role: facts.role(),
                    declarations_synced: wz_capi_port::LinkFacts::synced(
                        ours,
                        facts.peer_hat,
                        place
                            .row
                            .peer
                            .remote_subscribers()
                            .initial_declarations_final(),
                    ),
                    lost_frames: loss.map(|loss| loss.frames),
                    messages_lost_this_life: loss.map(|loss| loss.messages_this_life),
                    // The lives that ended, the face's, and the one up now, its link's.
                    messages_lost_every_life: loss
                        .map(|loss| face.lost_earlier.saturating_add(loss.messages_this_life)),
                    // The session's paths are read past the engine's lock (`Session`).
                    dispatch_lost: None,
                    #[cfg(feature = "link-loss-detail")]
                    framed_data_lost_this_life: loss.map(|loss| loss.framed_data_this_life),
                };
                #[cfg(feature = "router")]
                {
                    (said, Some((at, ours, facts.peer_hat)))
                }
                #[cfg(not(feature = "router"))]
                {
                    (said, ())
                }
            }
            // A standing row is a face's or a member's: the change of one link of a face is untold.
            #[cfg(wz_face_joins)]
            RowAt::Link(_) => return None,
            #[cfg(feature = "group")]
            RowAt::Member(at, _) => {
                let said = wz_capi_port::LinkFacts {
                    messages_lost_this_life: Some(
                        group_at(&self.faces, &self.engine.groups, at)?.messages_lost_this_life(),
                    ),
                    ..wz_capi_port::LinkFacts::unstated(&told.row)
                };
                #[cfg(feature = "router")]
                {
                    (said, None)
                }
                #[cfg(not(feature = "router"))]
                {
                    (said, ())
                }
            }
        };
        Some((told.row, told.texts, said, side))
    }

    #[cfg(feature = "link-facts")]
    fn session_link_counts(&self) -> wz_capi_port::SessionLinkCounts {
        #[cfg(feature = "group")]
        let groups_messages = self
            .engine
            .groups
            .placed()
            .map(|(_, group)| group.messages_lost_this_life())
            .fold(0, u64::saturating_add);
        // A build that joins no group: no group's link lost anything.
        #[cfg(not(feature = "group"))]
        let groups_messages = 0;
        #[cfg(all(feature = "link-loss-detail", feature = "group"))]
        let groups_framed_data = self
            .engine
            .groups
            .placed()
            .map(|(_, group)| group.framed_data_lost_this_life())
            .fold(0, u64::saturating_add);
        #[cfg(all(feature = "link-loss-detail", not(feature = "group")))]
        let groups_framed_data = 0;
        wz_capi_port::SessionLinkCounts {
            links_lost: Some(self.engine.links_lost),
            #[cfg(feature = "link-loss-detail")]
            declared_links_lost: Some(self.engine.declared_links_lost),
            groups_messages_lost_this_life: Some(groups_messages),
            #[cfg(feature = "link-loss-detail")]
            groups_framed_data_lost_this_life: Some(groups_framed_data),
            // The session's paths are read past the engine's lock (`Session`).
            dispatch_lost: None,
        }
    }

    #[cfg(feature = "link-accessors")]
    fn said_link<X>(
        &self,
        said: wz_session_core::face::SaidAt,
        read: impl FnOnce(SaidLink<'_>) -> X,
    ) -> Option<X> {
        if said.generation == 0 {
            return None;
        }
        let (_, place) = self
            .faces
            .placed()
            .find(|(index, _)| *index == said.place)?;
        let facts = place.face.facts(place.row)?;
        (facts.row.as_ref()?.said == said).then(|| {
            read(SaidLink {
                interfaces: facts.interfaces.as_ref(),
                cert_common_name: facts.cert_common_name.as_deref(),
                priorities: facts.priorities,
            })
        })
    }

    fn standing_faces(&self, direct: &direct::DirectRows<L, C, Abi>) -> Vec<FaceSnapshot> {
        self.standing_faces_with(direct, |_| ())
            .map(|(face, _)| face)
            .collect()
    }

    fn standing_faces_with<'a, X>(
        &'a self,
        direct: &'a direct::DirectRows<L, C, Abi>,
        read: impl Fn(&UpFacts) -> X + 'a,
    ) -> impl Iterator<Item = (FaceSnapshot, Option<X>)> + 'a {
        #[cfg(feature = "group")]
        let groups: &dyn group::GroupEndpoints = &self.engine.groups;
        let rows = &self.faces;
        let faces = rows.placed().filter_map(move |(index, place)| {
            let face = place.face;
            // What the link says beyond its row is read off it here, with the snapshot that
            // takes the heap anyway: kept in the facts, its names would take the heap when
            // the link comes up, after the open.
            let link = match face.link.wire().map(|wire| {
                wire.try_session(|session| SnapshotFacts::of_actions(&*session.actions))
            }) {
                Some(Lend::Lent(link)) => link,
                _ => SnapshotFacts::default(),
            };
            let texts = FaceTexts {
                names: Some(&place.up.names),
                #[cfg(feature = "group")]
                groups,
            };
            let facts = face.facts(place.row)?;
            let snapshot = facts.snapshot(&link, &texts)?;
            #[cfg(wz_face_joins)]
            let snapshot = with_joined_links(direct, index, snapshot);
            #[cfg(not(wz_face_joins))]
            let _ = (index, direct);
            Some((snapshot, Some(read(facts))))
        });
        #[cfg(feature = "group")]
        let faces = faces.chain(self.engine.groups.placed().flat_map(move |(_, group)| {
            let texts = FaceTexts {
                names: None,
                #[cfg(feature = "group")]
                groups,
            };
            group.members().map(move |(_, facts)| {
                let row = self.member_row(group.row(), &facts);
                let mut face = FaceSnapshot::of_face_row(&row);
                if let Some(link) = LinkSnapshot::of_row(&row, &texts) {
                    face.links = wz_session_core::face::FaceLinks::one(link);
                }
                (face, None)
            })
        }));
        faces
    }

    #[cfg(feature = "admin-space")]
    fn admin_declarations(&self, own_zid_hex: &str) -> Vec<wz_admin::adminspace::AdminDeclaration> {
        use crate::admin_space::entities::{sourced, Declared, FaceDeclared};
        use wz_session_core::locality::Locality;
        use wz_session_core::row_callback::ListenerKind;

        let app = tables(&self.app);
        let mut own = Declared::default();
        for (_, row) in app.entity_rows() {
            if row.origin() == Locality::SessionLocal {
                continue;
            }
            let key = row.key().as_str();
            match row.callback().kind() {
                // A subscriber under an aggregate is declared as the aggregate's row.
                #[cfg(feature = "open-plan")]
                ListenerKind::Samples if row.untold() => {}
                ListenerKind::Samples => own.subscribers.push(key),
                #[cfg(feature = "open-plan")]
                ListenerKind::Aggregate => own.subscribers.push(key),
                ListenerKind::Queries => own.queryables.push(key),
                ListenerKind::Token => own.tokens.push(key),
                ListenerKind::Tokens | ListenerKind::Matching => {}
            }
        }
        for (_, filter) in app.kept_write_filters().into_iter().flat_map(|f| f.iter()) {
            let Some(interest) = filter.interest().filter(|_| filter.is_entitys()) else {
                continue;
            };
            match interest.kind {
                wz_session_core::session_tables::InterestKind::Subscribers => {
                    own.publishers.push(interest.key)
                }
                wz_session_core::session_tables::InterestKind::Queryables => {
                    own.queriers.push(interest.key)
                }
            }
        }
        let faces: Vec<FaceDeclared<'_>> = self
            .faces
            .placed()
            .filter_map(|(_, place)| {
                let facts = place.face.facts(place.row)?;
                let zid = facts.peer.as_ref()?.to_padded();
                let whatami = facts
                    .whatami
                    .and_then(wz_session_core::WhatAmI::from_wire)?;
                let remote_bound = facts.remote_bound;
                let peer = &place.row.peer;
                let mut declared = Declared::default();
                declared.subscribers.extend(
                    peer.remote_subscribers()
                        .iter_declared()
                        .map(|(_, key)| key),
                );
                declared
                    .queryables
                    .extend(peer.remote_queryables().iter_declared().map(|(_, key)| key));
                declared
                    .tokens
                    .extend(peer.tokens().iter().map(|(_, key)| key));
                #[cfg(all(wz_interest_answer, wz_interest_future))]
                declared
                    .publishers
                    .extend(peer.subscribers().interest_keys());
                Some(FaceDeclared {
                    zid,
                    whatami,
                    remote_bound,
                    declared,
                })
            })
            .collect();
        sourced(self.engine.config.whatami, own_zid_hex, &own, &faces)
    }

    #[cfg(feature = "listen")]
    fn full_for_untold(&self) -> bool {
        let faces = &self.faces;
        let untold = || {
            faces
                .placed()
                .filter(|(at, place)| *at != 0 && place.told.owes_departure())
                .count()
        };
        full_for_untold(faces.faces().count(), untold, self.engine.config.max_faces)
    }
}

/// The row of link `at` of the face at `index` of the face table, its row of `direct`, where its links are not its
/// own alone (`DirectFace::joined_links_of`), the names of its ends kept in `names`: `Ok` with
/// it, `Err` with the face's count of links where it has no link `at`; `None` for a face of
/// its own link alone, whose facts' row is its one row.
#[cfg(wz_face_joins)]
fn joined_row_at<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>(
    direct: &direct::DirectRows<L, C, Abi>,
    index: usize,
    at: usize,
    names: &mut EndNames,
) -> Option<Result<FaceLinkRow, usize>> {
    let row = direct.get(index)?;
    // SAFETY: the face at `index` of `direct` stands, read under the session's lock, which its
    // caller holds as it reads the faces.
    unsafe { row.joined_links_of(|actions| FaceLinkRow::at_of_actions(actions, at, names)) }?
}

/// The links of the face at `index` of the face table, each named by its ends, where its links
/// are not its own alone: `face`'s one link, the row its facts keep, stands for each of them in
/// what the links of a face share (its kind, its MTU, its band), as the tokio engine's snapshot
/// reads every link of a face off its actions (`FaceSnapshot::of_actions`).
#[cfg(wz_face_joins)]
fn with_joined_links<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    direct: &direct::DirectRows<L, C, Abi>,
    index: usize,
    mut face: FaceSnapshot,
) -> FaceSnapshot {
    let Some(row) = direct.get(index) else {
        return face;
    };
    // SAFETY: the face at `index` of `direct` stands, read under the session's lock, which its
    // caller holds as it reads the faces.
    let Some(ends) = (unsafe { row.joined_links_of(|actions| actions.link_endpoints_all()) })
    else {
        return face;
    };
    let Some(first) = face.links.first().cloned() else {
        return face;
    };
    let mut joined = wz_session_core::face::FaceLinks::new();
    for ends in ends {
        // An end the engine kept is within MAX_LOCATOR_LEN, which a link's locator holds, and the
        // links joined are within the face's (`transport/unicast/max_links` is refused past
        // `FACE_LINKS` at open), so none is left out here.
        let (Ok(src), Ok(dst)) = (
            wz_session_core::face::LinkLocator::try_from(ends.src.as_str()),
            wz_session_core::face::LinkLocator::try_from(ends.dst.as_str()),
        ) else {
            continue;
        };
        if !joined.push(LinkSnapshot {
            src,
            dst,
            ..first.clone()
        }) {
            break;
        }
    }
    face.links = joined;
    face
}

/// A watcher of the faces' snapshots told through the session's watch of rows, in a place of its
/// own: the rows of each face gathered into its snapshot ([`RowGathering`]) under a lock made
/// where it lies, since a row is told from whichever thread hands the faces out, and the watcher
/// the snapshot is handed to at the face's last row.
pub(super) struct SnapshotsOfRows {
    gathering: Mutex<RowGathering>,
    sink: FaceEventSink,
}

impl SnapshotsOfRows {
    /// The watch of rows `sink` is told the snapshots of the faces through, gathered in `place`,
    /// which its holder lent and gets back with the last copy of the watch.
    pub(super) fn sink_in(sink: FaceEventSink, place: Lent<Self>) -> FaceRowSink {
        let make = |at: NonNull<Self>| {
            let at = at.as_ptr();
            // SAFETY: the place is the lent one's, valid for one `Self` and never moved while it is
            // counted; each field is written once through a pointer to it, not null as it is
            // inside the place.
            unsafe {
                addr_of_mut!((*at).sink).write(sink);
                wz_platform::os::mutex_in(
                    NonNull::new_unchecked(addr_of_mut!((*at).gathering)),
                    |gathering| gathering.write(RowGathering::default()),
                );
            }
        };
        // SAFETY: `make` writes both fields of the value in the place it is handed.
        let count = unsafe { Strong::lodge_at(place, make) };
        // SAFETY: `into_raw` gives up a count of a lodging, never null, to the sink; the value is
        // reached from any thread through its lock and its sink, and stands while a count of it is
        // held; the three functions tell it, take a count and let one go.
        unsafe {
            FaceRowSink::counted(
                NonNull::new_unchecked(Strong::into_raw(count)),
                tell_snapshots,
                retain_snapshots,
                release_snapshots,
            )
        }
    }

    fn row(&self, kind: FaceEventKind, told: &NumberedRow) {
        // A link that joined a face that stands or left it is its row alone: the face's other
        // rows are no part of the change.
        #[cfg(wz_face_joins)]
        if !kind.of_face() {
            self.sink.tell(kind, &FaceSnapshot::of_link_row(told));
            return;
        }
        let whole = self.gathering.lock().row(told);
        // Handed on with the gathering let go of: the watcher may reach back into the session,
        // whose next face's rows would wait on it.
        if let Some(face) = whole {
            self.sink.tell(kind, &face);
        }
    }
}

/// Tell the gathering lodged at `raw` a row.
///
/// # Safety
/// `raw` names a lodging of a [`SnapshotsOfRows`] of which the caller holds a count for the call.
unsafe fn tell_snapshots(raw: *const c_void, kind: FaceEventKind, told: &NumberedRow) {
    // SAFETY: the caller's count holds the value.
    unsafe { Strong::<SnapshotsOfRows>::value_of(raw) }.row(kind, told);
}

/// Take one more count of the gathering lodged at `raw`, given up to the copy that asked.
///
/// # Safety
/// As [`tell_snapshots`].
unsafe fn retain_snapshots(raw: *const c_void) {
    // SAFETY: the caller's count, borrowed and not let go of here, holds the lodging.
    let held = ManuallyDrop::new(unsafe { Strong::<SnapshotsOfRows>::from_raw(raw.cast_mut()) });
    let _ = Strong::into_raw((*held).clone());
}

/// Let go of one count of the gathering lodged at `raw`.
///
/// # Safety
/// `raw` is a count of a [`SnapshotsOfRows`]'s lodging that the caller gives up, once.
unsafe fn release_snapshots(raw: *mut c_void) {
    // SAFETY: the caller's.
    drop(unsafe { Strong::<SnapshotsOfRows>::from_raw(raw) });
}

#[cfg(test)]
mod snapshot_tests {
    use super::*;
    use alloc::sync::Arc;
    use wz_session_core::face::LinkSnapshot;

    /// A face of one TCP link.
    fn one_link_face(first: u8) -> FaceSnapshot {
        FaceSnapshot {
            zid: [first; 16],
            whatami: 1,
            is_qos: false,
            is_multicast: false,
            is_shm: false,
            links: wz_session_core::face::FaceLinks::one(LinkSnapshot::unicast(
                "tcp/a0", "tcp/b", None, 1500,
            )),
            closed_whole: false,
        }
    }

    /// The snapshots of the faces whose rows a watch of rows is told are handed to its watcher,
    /// each once at its last row, with every link: two, or the one a face holds in a build whose
    /// faces aggregate none (`FACE_LINKS`). Turned red by a gathering that hands a face on before
    /// its last row, or never.
    #[test]
    fn a_watch_of_rows_tells_its_watcher_the_faces_the_rows_make() {
        let told: Arc<Mutex<alloc::vec::Vec<(FaceEventKind, u8, usize)>>> =
            Arc::new(Mutex::new(alloc::vec::Vec::new()));
        let into = Arc::clone(&told);
        let by_row = SnapshotsOfRows::sink_in(
            FaceEventSink::of_arc(Arc::new(move |kind: FaceEventKind, face: &FaceSnapshot| {
                into.lock().push((kind, face.zid[0], face.links.len()));
            })),
            Lent::try_boxed().expect("the test's heap"),
        );
        let links = wz_session_core::face::FACE_LINKS.min(2);
        let mut first = one_link_face(3);
        for _ in 1..links {
            assert!(
                first
                    .links
                    .push(LinkSnapshot::unicast("tcp/a1", "tcp/b", None, 1500)),
                "room for {links} links"
            );
        }
        for (kind, face) in [
            (FaceEventKind::Up, first),
            (FaceEventKind::Down, one_link_face(4)),
        ] {
            FaceLinkRow::each_of_snapshot(&face, |row, texts| {
                by_row.tell(kind, &NumberedRow::new(0, row, texts));
            });
        }
        assert_eq!(
            *told.lock(),
            [(FaceEventKind::Up, 3, links), (FaceEventKind::Down, 4, 1)]
        );
    }

    /// The gathering is one watcher however many copies of its sink the plane takes: the watcher
    /// of snapshots it hands on to is let go of with the last of them, not before. Turned red by a
    /// copy that takes no count of the gathering, which lets the watcher go with the first drop.
    #[test]
    fn a_gathering_is_let_go_of_with_the_last_copy_of_its_sink() {
        let held = Arc::new(());
        let in_watcher = Arc::clone(&held);
        let by_row = SnapshotsOfRows::sink_in(
            FaceEventSink::of_arc(Arc::new(move |_: FaceEventKind, _: &FaceSnapshot| {
                let _ = Arc::strong_count(&in_watcher);
            })),
            Lent::try_boxed().expect("the test's heap"),
        );
        let copy = by_row.clone();
        drop(by_row);
        assert_eq!(
            Arc::strong_count(&held),
            2,
            "a copy still holds the gathering"
        );
        FaceLinkRow::each_of_snapshot(&one_link_face(6), |row, texts| {
            copy.tell(FaceEventKind::Up, &NumberedRow::new(0, row, texts));
        });
        drop(copy);
        assert_eq!(Arc::strong_count(&held), 1, "the last copy let it go");
    }
}

#[cfg(test)]
mod pick_tests {
    use super::*;

    /// The place of the row `pick` chose.
    fn found(pick: &Pick) -> Option<usize> {
        match pick.found? {
            RowAt::Face(at) => Some(at),
            #[cfg(wz_face_joins)]
            RowAt::Link(_) => None,
            #[cfg(feature = "group")]
            RowAt::Member(..) => None,
        }
    }

    /// The row whose cell a seat is, as `RowAt::of_seat` reads it.
    fn place_of(seat: Seat) -> (u8, usize, usize) {
        match RowAt::of_seat(seat) {
            RowAt::Face(at) => (0, at, 0),
            #[cfg(wz_face_joins)]
            RowAt::Link(at) => (1, at, 0),
            #[cfg(feature = "group")]
            RowAt::Member(at, row) => (2, at, row),
        }
    }

    /// Each cell has a seat of its own, which names it back: a face's place, its joined link's
    /// cell beside it, and each member's row of the group at a place, the last place and a row
    /// past the build's among them. Turned red by a seat that two cells share (a change then taken
    /// out of the other cell) or one that names another cell back.
    #[test]
    fn a_cells_seat_is_its_own_and_names_it_back() {
        let last = crate::arena::MAX_FACE_SETS - 1;
        #[cfg(wz_face_joins)]
        let links = [RowAt::Link(0), RowAt::Link(last)];
        #[cfg(not(wz_face_joins))]
        let links: [RowAt; 0] = [];
        #[cfg(feature = "group")]
        let members = [
            RowAt::Member(0, 0),
            RowAt::Member(last, 0),
            RowAt::Member(0, group::GROUP_MEMBERS + 7),
        ];
        #[cfg(not(feature = "group"))]
        let members: [RowAt; 0] = [];
        let cells: alloc::vec::Vec<RowAt> = [RowAt::Face(0), RowAt::Face(last)]
            .into_iter()
            .chain(links)
            .chain(members)
            .collect();
        let seats: alloc::vec::Vec<Seat> = cells.iter().map(|cell| cell.seat()).collect();
        for (at, seat) in seats.iter().enumerate() {
            assert!(!seats[..at].contains(seat), "a seat of its own: {seat:?}");
            let back = place_of(*seat);
            let cell = match cells[at] {
                RowAt::Face(at) => (0, at, 0),
                #[cfg(wz_face_joins)]
                RowAt::Link(at) => (1, at, 0),
                #[cfg(feature = "group")]
                RowAt::Member(at, row) => (2, at, row),
            };
            assert_eq!(back, cell, "{seat:?} names its cell back");
        }
    }

    /// A row once chosen stays chosen: every row offered after it, in the faces' walk or the
    /// members' walk that follows it, ends the walk and replaces nothing, whether the row was
    /// chosen by its cursor or beside it (a face's joined link, chosen with the cursor left).
    /// Turned red by an `offer` that counts on past a row found.
    #[test]
    fn a_row_found_ends_every_walk_after_it() {
        #[cfg(feature = "group")]
        let after = [RowAt::Face(2), RowAt::Member(0, 0), RowAt::Member(0, 1)];
        #[cfg(not(feature = "group"))]
        let after = [RowAt::Face(2), RowAt::Face(3)];
        for asked in [AskedRow::Standing, AskedRow::Announced] {
            let mut pick = Pick {
                asked: asked(0),
                found: None,
            };
            assert!(pick.offer(RowAt::Face(1), true), "the walk ends on its row");
            for at in after {
                assert!(pick.offer(at, true), "a walk after it ends at once");
                assert_eq!(found(&pick), Some(1), "the row chosen stays");
            }
            let mut beside = Pick {
                asked: asked(2),
                found: Some(RowAt::Face(4)),
            };
            for at in after {
                assert!(beside.offer(at, true), "a walk after it ends at once");
                assert_eq!(
                    found(&beside),
                    Some(4),
                    "the row chosen beside the cursor stays"
                );
            }
        }
    }

    /// A change untold is asked of the plane's queue: a walk offered rows for one chooses none
    /// and is never ended by one. Turned red by a walk that picks a change untold itself.
    #[test]
    fn a_walk_chooses_no_change_untold() {
        let mut pick = Pick {
            asked: AskedRow::Untold,
            found: None,
        };
        for at in 0..3 {
            assert!(!pick.offer(RowAt::Face(at), true), "the walk ended");
        }
        assert_eq!(found(&pick), None);
    }

    /// The row asked for by its cursor is the one that many rows that stand come before; the walk
    /// ends on it, and a cursor past the last finds none. Turned red by a cursor that counts a row
    /// that does not stand.
    #[test]
    fn a_cursor_counts_the_rows_that_stand_alone() {
        for asked in [AskedRow::Standing, AskedRow::Announced] {
            let rows = [(0, false), (1, true), (2, false), (3, true)];
            let walk = |cursor| {
                let mut pick = Pick {
                    asked: asked(cursor),
                    found: None,
                };
                let ended = rows
                    .iter()
                    .position(|&(at, stands)| pick.offer(RowAt::Face(at), stands));
                (ended, found(&pick))
            };
            assert_eq!(walk(0), (Some(1), Some(1)), "the first that stands");
            assert_eq!(walk(1), (Some(3), Some(3)), "the second");
            assert_eq!(walk(2), (None, None), "past the last");
        }
    }
}

#[cfg(all(test, feature = "listen"))]
mod tests {
    use super::*;

    /// A full table is full for its departures untold exactly when, without the places they hold,
    /// it had room. Turned red by a rule that counts every refusal of a table holding one, or
    /// none of a table whose standing faces alone leave room.
    #[test]
    fn a_table_is_full_for_its_untold_departures_only_when_they_fill_it() {
        assert!(
            !full_for_untold(3, || 1, 3),
            "a table with room refuses nothing"
        );
        assert!(
            full_for_untold(4, || 1, 3),
            "one untold departure takes the last place"
        );
        assert!(full_for_untold(4, || 4, 3), "every place held for one");
        assert!(
            !full_for_untold(5, || 1, 3),
            "the faces that stand fill it without the departure"
        );
        assert!(!full_for_untold(4, || 0, 3), "no departure untold");
    }

    /// A table with room counts no departure untold: the faces are walked for them only once the
    /// table is full, so an accept below `max_faces` reads no face for it. CONTROL: a full table
    /// counts them. Turned red by a rule that counts the departures before it reads whether the
    /// table is full.
    #[test]
    fn a_table_with_room_counts_no_untold_departure() {
        let counted = core::cell::Cell::new(0);
        let untold = || {
            counted.set(counted.get() + 1);
            1
        };
        assert!(!full_for_untold(3, untold, 3), "a table with room");
        assert_eq!(counted.get(), 0, "its departures were counted");
        assert!(full_for_untold(4, untold, 3), "a full table");
        assert_eq!(counted.get(), 1, "CONTROL: a full table counts them once");
    }
}
