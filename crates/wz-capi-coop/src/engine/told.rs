// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the session's watchers of its faces are not told yet, held where the faces are, with
//! nothing allocated, and the faces as the changes told so far announced them.
//!
//! Each face's place holds its arrival and its departure untold (`registry::Told`, two changes at
//! most), and each row of a group's member table, one member each, its own (`group`): the plane
//! queues the seat of each change as it is held ([`RowAt::seat`]), and the hand-out takes out the
//! change of the seat at the queue's front, so in the order the face table made them
//! (`AskedRow::Untold`). A taken face that
//! goes keeps its place, departed, until its departure is told, and the place is not given up for a
//! face that comes: the state the watchers are told is never lost, and a face that finds the table
//! full of those places is refused. A history of the faces reads them as the
//! changes taken out announced them (`AskedRow::Announced`), from those places and nothing kept
//! beside them. Every one of these readers is the one walk of the rows (`Telling::read_row`).
//!
//! A session's unicast face holds one link, so a face's place holds one row, but in a build that
//! joins a second link to a peer to the face it is up to (`wz_face_joins`): a face that holds
//! joined links is listed a row for each, read off the face's actions under the session's lock.

use super::*;
#[cfg(not(any(feature = "told-link-facts", feature = "link-accessors")))]
use wz_runtime_coop::faces::LinkWire;
#[cfg(feature = "link-facts")]
use wz_runtime_coop::faces::{LinkCounts, LinkLoss};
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

/// The row a reader of the session's faces asks their walk for ([`Telling::read_row`]).
#[derive(Clone, Copy)]
pub(super) enum AskedRow {
    /// The row at this cursor of those the session lists, in the order
    /// [`Telling::standing_faces`] lists them: a face that holds joined links counts a row for
    /// each.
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
    /// The change the row tells of the face, an arrival for a row read as it stands, and the row
    /// with the texts it names, numbered by none: the hand-out numbers a change it takes out
    /// (`FacePlane::take_next`).
    pub(super) change: (FaceEventKind, NumberedRow),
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
const MEMBER_CELLS: usize = crate::arena::GROUP_FACES * crate::arena::GROUP_MEMBERS;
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
const _: () = assert!(crate::arena::GROUP_MEMBERS <= 1 << MEMBER_ROW_BITS);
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
    /// The place of the face the row is of, `None` of a group's member, whose place its group's
    /// face stands at.
    #[cfg(all(feature = "link-facts", feature = "link-dispatch"))]
    pub(super) fn face(self) -> Option<usize> {
        match self {
            Self::Face(at) => Some(at),
            #[cfg(wz_face_joins)]
            Self::Link(at) => Some(at),
            #[cfg(feature = "group")]
            Self::Member(..) => None,
        }
    }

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

/// The row of the face whose row is `face`, as it was `announced` or as it stands
/// (`FaceRec::facts`): `None` for a face that does neither.
fn face_row<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>(
    face: &FaceLocked<C, L, Abi>,
    announced: bool,
) -> Option<&FaceLinkRow> {
    let facts = if announced {
        match face.told.untold.announced() {
            Announced::Absent => return None,
            Announced::As(row) => return Some(row),
            Announced::AsItStands => FaceRec::facts(face),
        }
    } else {
        FaceRec::facts(face)
    };
    facts?.standing_row()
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
    told.said.as_ref().cloned()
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

/// A face of a link that stands, as the session counts its links ([`counted`]).
#[cfg(feature = "link-facts")]
pub(super) struct CountedFace {
    /// The face's place, past which the next is read once the session was let go of.
    #[cfg(feature = "router")]
    pub(super) at: usize,
    /// How many links it has.
    pub(super) links: usize,
    /// What it says of each of them, but for what they lost, which is all of theirs summed, and
    /// the session's side of their sync.
    pub(super) said: (wz_capi_port::LinkFacts, SyncSide),
}

/// The links of the face `face`, which stands at place `at`, as the session counts them: `None` for
/// a face that stands by no row.
#[cfg(feature = "link-facts")]
#[inline(always)]
fn counted<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>(
    direct: &direct::DirectRows<L, C, Abi>,
    at: usize,
    face: &FaceLocked<C, L, Abi>,
) -> Option<CountedFace> {
    let facts = FaceRec::facts(face)?;
    facts.standing_row()?;
    #[cfg(wz_face_joins)]
    let (links, loss) = match joined_losses(direct, at) {
        Some((links, loss)) => (links, Some(loss)),
        None => (1, own_loss(face)),
    };
    #[cfg(not(wz_face_joins))]
    let (links, loss) = {
        let _ = direct;
        (1, own_loss(face))
    };
    Some(CountedFace {
        #[cfg(feature = "router")]
        at,
        links,
        said: face_facts(at, face, facts, loss),
    })
}

/// What the face `face`, which stands at place `at` by `facts`, says of a link of its that lost
/// `loss`.
#[cfg(feature = "link-facts")]
fn face_facts<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>(
    at: usize,
    face: &FaceLocked<C, L, Abi>,
    facts: &UpFacts,
    loss: Option<LinkLoss>,
) -> (wz_capi_port::LinkFacts, SyncSide) {
    let ours = face.replay.finished();
    let said = wz_capi_port::LinkFacts {
        role: facts.role(),
        declarations_synced: wz_capi_port::LinkFacts::synced(
            ours,
            facts.peer_hat,
            face.row
                .peer
                .remote_subscribers()
                .initial_declarations_final(),
        ),
        lost_frames: loss.map(|loss| loss.frames),
        messages_lost_this_life: loss.map(|loss| loss.messages_this_life),
        // The lives that ended, the face's, and the one up now, its link's.
        messages_lost_every_life: loss
            .map(|loss| face.lost.saturating_add(loss.messages_this_life)),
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
        let _ = at;
        (said, ())
    }
}

/// What the own link of `face` lost, read through what the face's record keeps of it, with no lend
/// of the place of its parts, which another thread may hold while it steps the link.
#[cfg(feature = "link-facts")]
fn own_loss<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>(
    face: &FaceLocked<C, L, Abi>,
) -> Option<LinkLoss> {
    face.link.placed().and_then(LinkCounts::link_loss)
}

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
    /// join's life. Where the row lies comes first: the cursor counts rows, not places.
    #[cfg(feature = "link-facts")]
    fn face_link_facts_at(
        &mut self,
        at: usize,
        direct: &direct::DirectRows<L, C, Abi>,
    ) -> Option<(
        RowAt,
        FaceLinkRow,
        LinkTexts,
        wz_capi_port::LinkFacts,
        SyncSide,
    )>;

    /// Count the links of the faces that stand into `counts`
    /// (`wz_capi_port::SessionApi::session_link_counts`): the links the rows of
    /// [`Self::face_link_facts_at`] are of, with no row read.
    #[cfg(feature = "link-facts")]
    fn count_faces(
        &self,
        direct: &direct::DirectRows<L, C, Abi>,
        counts: &mut wz_capi_port::SessionLinkCounts,
    );

    /// The first face of a link that stands at place `from` or past it, as [`Self::count_faces`]
    /// counts it: for a session that routes, which counts one to a hold.
    #[cfg(all(feature = "link-facts", feature = "router"))]
    fn counted_face_from(
        &self,
        direct: &direct::DirectRows<L, C, Abi>,
        from: usize,
    ) -> Option<CountedFace>;

    /// Add to `counts` what the session counts beside its faces: the unicast links that went since
    /// the open, the messages whose key it could not read, what each group's link lost in its join's
    /// life, each group once, however many members it has, and what every link and every join lost
    /// since the open, those that ended among them.
    #[cfg(feature = "link-facts")]
    fn count_session(&self, counts: &mut wz_capi_port::SessionLinkCounts);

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
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Telling<L, C, Abi> for EngineState<L, C, Abi>
{
    // Out of line: the hand-out of the changes, a history and the reads of the faces that stand
    // are its callers, and each inlined copy held its own walk of the rows.
    #[inline(never)]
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
        'next: loop {
            // The names of the ends of a row that is of a joined link, not its face's own.
            #[cfg(wz_face_joins)]
            let mut joined_names: Option<EndNames> = None;
            let (at, kind, row, said) = 'found: {
                let (mut left, announced) = match asked {
                    AskedRow::Standing(at) => (at, false),
                    AskedRow::Announced(at) => (at, true),
                    AskedRow::Untold => {
                        let at = RowAt::of_seat(self.watchers.next_seat()?);
                        match at {
                            RowAt::Face(place) => {
                                let Some(place) = self.faces.face_mut(place) else {
                                    continue 'next;
                                };
                                let (kind, row) = match place.told.untold.take_first() {
                                    Some(UntoldChange::Came(went)) => {
                                        (FaceEventKind::Up, went.or_else(|| place.facts.get()?.row))
                                    }
                                    Some(UntoldChange::Went(row)) => {
                                        (FaceEventKind::Down, Some(row))
                                    }
                                    None => continue 'next,
                                };
                                break 'found (at, kind, row, said_at(&place.told));
                            }
                            // A link that joined is told by the row it joined as, or by the row it
                            // went as when its departure is untold too; the face's own link, lost
                            // while joined links carry the face, by the row the face came up with.
                            // Read through the names kept as the link changed, not the place's,
                            // which may name another link by now.
                            #[cfg(wz_face_joins)]
                            RowAt::Link(place) => {
                                let Some(place) = self.faces.face_mut(place) else {
                                    continue 'next;
                                };
                                let (kind, told) = match place.told.links.take_first() {
                                    Some(UntoldChange::Came(went)) => (
                                        FaceEventKind::LinkUp,
                                        went.or_else(|| {
                                            let row = *place.told.joined.as_ref()?;
                                            Some((row, place.up.names.clone()))
                                        }),
                                    ),
                                    Some(UntoldChange::Went(told)) => {
                                        (FaceEventKind::LinkDown, Some(told))
                                    }
                                    None => continue 'next,
                                };
                                let (row, names) = told.unzip();
                                joined_names = names;
                                break 'found (at, kind, row, Said::default());
                            }
                            #[cfg(feature = "group")]
                            RowAt::Member(place, row) => {
                                let Some(group) = group_at(&self.faces, place) else {
                                    continue 'next;
                                };
                                let Some((change, facts)) =
                                    group.changes(row).and_then(|changes| changes.take_first())
                                else {
                                    continue 'next;
                                };
                                // The transport is the node's, which stands while any address of it does.
                                let rows = (0..group.member_rows()).filter(|&other| other != row);
                                let kind = match (change, group.announced_in(rows, &facts)) {
                                    (UntoldChange::Came(_), false) => FaceEventKind::Up,
                                    (UntoldChange::Came(_), true) => FaceEventKind::LinkUp,
                                    (UntoldChange::Went(()), false) => FaceEventKind::Down,
                                    (UntoldChange::Went(()), true) => FaceEventKind::LinkDown,
                                };
                                let row = self.member_row(group, &facts);
                                break 'found (at, kind, Some(row), Said::default());
                            }
                        }
                    }
                };
                // Each row that stands so is read once, as the walk meets it, and counts the
                // cursor down; the one met with none left to pass is the row asked for.
                for (at, place) in self.faces.placed() {
                    let Some(row) = face_row(place, announced) else {
                        continue;
                    };
                    // A face that holds joined links stands by a row for each of them.
                    #[cfg(wz_face_joins)]
                    if !announced {
                        let mut names = EndNames::default();
                        match joined_row_at(direct, at, left, &mut names) {
                            Some(Ok(row)) => {
                                joined_names = Some(names);
                                let at = RowAt::Face(at);
                                break 'found (at, FaceEventKind::Up, Some(row), Said::default());
                            }
                            Some(Err(links)) => {
                                left = left.saturating_sub(links);
                                continue;
                            }
                            None => {}
                        }
                    }
                    let Some(rest) = left.checked_sub(1) else {
                        let at = RowAt::Face(at);
                        break 'found (at, FaceEventKind::Up, Some(*row), Said::default());
                    };
                    left = rest;
                }
                #[cfg(feature = "group")]
                for group in groups_of(&self.faces).joins() {
                    let at = group.at();
                    for row in 0..group.member_rows() {
                        let member = if announced {
                            group.changes(row).and_then(|changes| changes.announced())
                        } else {
                            group.member(row)
                        };
                        let Some(facts) = member else {
                            continue;
                        };
                        let Some(rest) = left.checked_sub(1) else {
                            let kind = if group.announced_in(0..row, &facts) {
                                FaceEventKind::LinkUp
                            } else {
                                FaceEventKind::Up
                            };
                            let at = RowAt::Member(at, row);
                            let row = self.member_row(group, &facts);
                            break 'found (at, kind, Some(row), Said::default());
                        };
                        left = rest;
                    }
                }
                return None;
            };
            let told = row.map(|row| {
                let names = match at {
                    RowAt::Face(at) => self.faces.face(at).map(|place| &place.up.names),
                    #[cfg(wz_face_joins)]
                    RowAt::Link(_) => None,
                    #[cfg(feature = "group")]
                    RowAt::Member(..) => None,
                };
                #[cfg(wz_face_joins)]
                let names = joined_names.as_ref().or(names);
                let texts = FaceTexts {
                    names,
                    #[cfg(feature = "group")]
                    groups: self.faces.group_store(),
                };
                LinkTexts::read(&row, &texts)
            });
            // A face taken besides the dial (`listen`) alone departs and keeps its place.
            #[cfg(feature = "listen")]
            if let (RowAt::Face(at), AskedRow::Untold) = (at, asked) {
                self.let_go_if_spent(at);
            }
            #[cfg(wz_face_joins)]
            if let RowAt::Link(at) = at {
                self.let_go_if_spent(at);
            }
            if let Some((row, texts)) = told {
                return Some(ReadRow {
                    #[cfg(feature = "link-facts")]
                    at,
                    change: (kind, numbered(row, texts, said)),
                });
            }
        }
    }

    #[cfg(feature = "link-facts")]
    fn face_link_facts_at(
        &mut self,
        at: usize,
        direct: &direct::DirectRows<L, C, Abi>,
    ) -> Option<(
        RowAt,
        FaceLinkRow,
        LinkTexts,
        wz_capi_port::LinkFacts,
        SyncSide,
    )> {
        let ReadRow {
            at: lies,
            change: (_, told),
        } = self.read_row(AskedRow::Standing(at), direct)?;
        let (said, side) = match lies {
            RowAt::Face(at) => {
                let face = self.faces.face(at)?;
                #[cfg(wz_face_joins)]
                let loss = joined_loss_at(direct, at, told.row.link).or_else(|| own_loss(face));
                #[cfg(not(wz_face_joins))]
                let loss = own_loss(face);
                face_facts(at, face, FaceRec::facts(face)?, loss)
            }
            // A standing row is a face's or a member's: the change of one link of a face is untold.
            #[cfg(wz_face_joins)]
            RowAt::Link(_) => return None,
            #[cfg(feature = "group")]
            RowAt::Member(at, _) => {
                let said = wz_capi_port::LinkFacts {
                    messages_lost_this_life: Some(
                        group_at(&self.faces, at)?.messages_lost_this_life(),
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
        Some((lies, told.row, told.texts, said, side))
    }

    #[cfg(feature = "link-facts")]
    #[inline(always)]
    fn count_faces(
        &self,
        direct: &direct::DirectRows<L, C, Abi>,
        counts: &mut wz_capi_port::SessionLinkCounts,
    ) {
        self.faces.each_placed(|at, face| {
            if let Some(face) = counted(direct, at, face) {
                counts.count(&face.said.0, face.links);
            }
        });
    }

    #[cfg(all(feature = "link-facts", feature = "router"))]
    fn counted_face_from(
        &self,
        direct: &direct::DirectRows<L, C, Abi>,
        from: usize,
    ) -> Option<CountedFace> {
        self.faces
            .placed()
            .filter(|(at, _)| *at >= from)
            .find_map(|(at, face)| counted(direct, at, face))
    }

    #[cfg(feature = "link-facts")]
    fn count_session(&self, counts: &mut wz_capi_port::SessionLinkCounts) {
        counts.links_lost = self.engine.links_lost;
        counts.unread_key_lost = self.engine.unread_key_lost;
        let mut lost = self.engine.transport.links.messages_lost(&self.faces);
        #[cfg(feature = "link-loss-detail")]
        {
            counts.declared_links_lost = self.engine.declared_links_lost;
        }
        #[cfg(feature = "group")]
        for group in groups_of(&self.faces).joins() {
            counts.add_messages_lost(group.messages_lost_this_life());
            lost = lost.saturating_add(group.messages_unretired());
            #[cfg(feature = "link-loss-detail")]
            {
                counts.framed_data_lost_this_life = counts
                    .framed_data_lost_this_life
                    .saturating_add(group.framed_data_lost_this_life());
            }
        }
        counts.messages_lost_since_open = lost;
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
        let row = FaceRec::facts(place)?.row.as_ref()?;
        let of_link = place.told.said.as_ref().filter(|_| row.said == said)?;
        Some(read(SaidLink {
            interfaces: of_link.interfaces.as_ref(),
            cert_common_name: of_link.cert_common_name.as_deref(),
            priorities: wz_session_core::qos::reported_priorities(row.is_qos, of_link.priorities),
        }))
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
        let groups: &dyn group::GroupEndpoints = self.faces.group_store();
        let rows = &self.faces;
        let faces = rows.placed().filter_map(move |(index, place)| {
            let face = place;
            // What the link said beyond its row as it came up, which nothing changes while it
            // lives: read where the face keeps it, as its watchers are told it, and not off the
            // link, whose place a send on another thread may hold now.
            #[cfg(any(feature = "told-link-facts", feature = "link-accessors"))]
            let link = place.told.said.as_ref().cloned().unwrap_or_default();
            // A build whose faces keep none reads it off the link, and one held now says nothing
            // beyond its row.
            #[cfg(not(any(feature = "told-link-facts", feature = "link-accessors")))]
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
            let facts = FaceRec::facts(face)?;
            let snapshot = facts.snapshot(&link, &texts)?;
            #[cfg(wz_face_joins)]
            let snapshot = with_joined_links(direct, index, snapshot);
            #[cfg(not(wz_face_joins))]
            let _ = (index, direct);
            Some((snapshot, Some(read(facts))))
        });
        #[cfg(feature = "group")]
        let faces = faces.chain(groups_of(&self.faces).joins().flat_map(move |group| {
            let texts = FaceTexts {
                names: None,
                #[cfg(feature = "group")]
                groups,
            };
            group.members().map(move |(_, facts)| {
                let row = self.member_row(group, &facts);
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
            if !filter.asks_peers() || !filter.is_entitys() {
                continue;
            }
            match filter.plane() {
                wz_session_core::session_tables::Plane::Subscribers => {
                    own.publishers.push(filter.key())
                }
                wz_session_core::session_tables::Plane::Queryables { .. } => {
                    own.queriers.push(filter.key())
                }
            }
        }
        let faces: Vec<FaceDeclared<'_>> = self
            .faces
            .placed()
            .filter_map(|(_, place)| {
                let facts = FaceRec::facts(place)?;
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
    unsafe {
        direct::DirectRow::joined_links_of(row, |actions| {
            FaceLinkRow::at_of_actions(actions, at, names)
        })
    }?
}

/// What link `at` of the face at `index` of the face table lost, the links counted as
/// [`joined_row_at`] counts them; `None` for a face of its own link alone, whose record says it
/// (`LinkCounts::link_loss`), and for one with no link `at`.
#[cfg(all(wz_face_joins, feature = "link-facts"))]
fn joined_loss_at<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    direct: &direct::DirectRows<L, C, Abi>,
    index: usize,
    at: usize,
) -> Option<LinkLoss> {
    let row = direct.get(index)?;
    // SAFETY: the face at `index` of `direct` stands, read under the session's lock, which its
    // caller holds as it reads the faces.
    unsafe {
        direct::DirectRow::joined_links_of(row, |actions| {
            actions.with_link_tx_at(at, direct::link_loss)
        })
    }?
}

/// How many links the face at `index` of the face table has and what they lost, summed, where
/// [`joined_loss_at`] reads them one at a time; `None` for a face of its own link alone.
#[cfg(all(wz_face_joins, feature = "link-facts"))]
fn joined_losses<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>(
    direct: &direct::DirectRows<L, C, Abi>,
    index: usize,
) -> Option<(usize, LinkLoss)> {
    let row = direct.get(index)?;
    // SAFETY: the face at `index` of `direct` stands, read under the session's lock, which its
    // caller holds as it reads the faces.
    unsafe {
        direct::DirectRow::joined_links_of(row, |actions| {
            let mut links = 0usize;
            let mut lost = LinkLoss::default();
            while let Some(loss) = actions.with_link_tx_at(links, direct::link_loss) {
                lost.absorb(&loss);
                links = links.saturating_add(1);
            }
            (links, lost)
        })
    }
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
    let Some(ends) = (unsafe {
        direct::DirectRow::joined_links_of(row, |actions| actions.link_endpoints_all())
    }) else {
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
    /// The number of the first change the watcher is told: one below it was made before the watch.
    since: u64,
    gathering: Mutex<RowGathering>,
    sink: FaceEventSink,
}

impl SnapshotsOfRows {
    /// The watch of rows `sink` is told the snapshots of the faces through from the change numbered
    /// `since` on, gathered in `place`, which its holder lent and gets back with the last copy of
    /// the watch.
    pub(super) fn sink_in(sink: FaceEventSink, since: u64, place: Lent<Self>) -> FaceRowSink {
        let make = |at: NonNull<Self>| {
            let at = at.as_ptr();
            // SAFETY: the place is the lent one's, valid for one `Self` and never moved while it is
            // counted; each field is written once through a pointer to it, not null as it is
            // inside the place.
            unsafe {
                addr_of_mut!((*at).since).write(since);
                addr_of_mut!((*at).sink).write(sink);
                wz_platform::os::mutex_in(
                    NonNull::new_unchecked(addr_of_mut!((*at).gathering)),
                    |gathering| gathering.write(RowGathering::default()),
                );
            }
        };
        // SAFETY: `make` writes every field of the value in the place it is handed.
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
        if told.at < self.since {
            return;
        }
        // A link that joined a face that stands or left it is its row alone: the face's other
        // rows are no part of the change.
        #[cfg(any(wz_face_joins, feature = "group"))]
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
    /// its last row, or never, and by one that tells a change numbered before the watch began.
    #[test]
    fn a_watch_of_rows_tells_its_watcher_the_faces_the_rows_make() {
        let told: Arc<Mutex<alloc::vec::Vec<(FaceEventKind, u8, usize)>>> =
            Arc::new(Mutex::new(alloc::vec::Vec::new()));
        let into = Arc::clone(&told);
        let by_row = SnapshotsOfRows::sink_in(
            FaceEventSink::of_arc(Arc::new(move |kind: FaceEventKind, face: &FaceSnapshot| {
                into.lock().push((kind, face.zid[0], face.links.len()));
            })),
            4,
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
        for (at, kind, face) in [
            (3, FaceEventKind::Up, one_link_face(2)),
            (4, FaceEventKind::Up, first),
            (5, FaceEventKind::Down, one_link_face(4)),
        ] {
            FaceLinkRow::each_of_snapshot(&face, |row, texts| {
                by_row.tell(kind, &NumberedRow::new(at, row, texts));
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
            0,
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
mod seat_tests {
    use super::*;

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

    /// Each cell has a seat of its own, which names it back: each place of the build, of which a
    /// build of one link has one, with its joined link's cell beside it and rows of the members of
    /// a group there, one past the build's among them. Turned red by a seat that two cells share
    /// (a change then taken out of the other cell) or one that names another cell back.
    #[test]
    fn a_cells_seat_is_its_own_and_names_it_back() {
        let cells: alloc::vec::Vec<RowAt> = (0..crate::arena::MAX_FACE_SETS)
            .flat_map(|place| {
                [
                    RowAt::Face(place),
                    #[cfg(wz_face_joins)]
                    RowAt::Link(place),
                    #[cfg(feature = "group")]
                    RowAt::Member(place, 0),
                    #[cfg(feature = "group")]
                    RowAt::Member(place, crate::arena::GROUP_MEMBERS + 7),
                ]
            })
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
}
