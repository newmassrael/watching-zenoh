// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the session's watchers of its faces are not told yet, held where the faces are, with
//! nothing allocated, and the faces as the changes told so far announced them.
//!
//! Each face's place holds its arrival and its departure untold (`Face::untold`, two changes at
//! most), and each peer row of a group's face, one member each, its own (`group`): the hand-out
//! takes them out in the order the face table made them (`Telling::take_face_change`). A taken face that goes keeps its place,
//! departed, until its departure is told, and the place is not given up for a face that comes: the
//! state the watchers are told is never lost, and a face refused for those places is counted apart
//! (`Telling::full_for_untold`). A history of the faces reads them as the changes taken out announced
//! them (`Telling::announced_face_link_at`), from those places and nothing kept beside them.
//!
//! A session's unicast face holds one link, so a face's place holds one row, but in a build that
//! joins a second link to a peer to the face it is up to (`wz_face_joins`): a face that holds
//! joined links is listed a row for each, read off the face's actions under the session's lock.

use super::*;
#[cfg(feature = "link-facts")]
use wz_runtime_coop::faces::LinkCounts;
use wz_session_core::face::{EndNames, EndpointId, LinkTexts, NumberedRow, RowTexts, TextId};
use wz_session_core::face_plane::{Announced, UntoldChange};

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

/// A change of a face as its place told it, the row with the texts it names copied out, and what
/// its link said beyond the row.
type Untaken = (FaceEventKind, FaceLinkRow, LinkTexts, Said);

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

/// `row`, told as the change numbered `at`, with what its link said beyond it.
fn numbered(at: u64, row: FaceLinkRow, texts: LinkTexts, said: Said) -> NumberedRow {
    let told = NumberedRow::new(at, row, texts);
    #[cfg(feature = "told-link-facts")]
    if let Some(said) = said {
        return told.saying(said);
    }
    #[cfg(not(feature = "told-link-facts"))]
    let () = said;
    told
}

/// What the program is told of the faces and their peers: each face's change in the order it came,
/// and the facts of each link.
/// What the session's side says of the sync of a face's link, for the peer's side to be read
/// where the router holds the face: the face's place, its replay told, and the peer's hat. None
/// for a member of a group, which the router does not hold.
#[cfg(all(feature = "link-facts", feature = "router"))]
pub(super) type SyncSide = Option<(usize, bool, Option<bool>)>;

/// A build that routes nothing reads every link's sync off the session's side alone.
#[cfg(all(feature = "link-facts", not(feature = "router")))]
pub(super) type SyncSide = ();

pub(super) trait Telling<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> {
    /// The first change of the session's faces their places hold untold, in the order the face
    /// table made them: each face's place, then each peer row of a group's face, a member, the change
    /// of the lowest stamp taken out of its place or its row. An arrival is told by the row the face came up with, read off
    /// its facts, or off its departure when that is untold too; a departure by the row it went as.
    /// The row is numbered by the change's stamp, which counts it among the changes taken, and
    /// handed with the texts it names copied out of the session's ([`LinkTexts::copied`]), so its
    /// watchers read it with the session's lock let go of. A departed face's place whose departure
    /// is told is let go of once its texts are copied.
    fn take_face_change(&mut self) -> Option<(FaceEventKind, NumberedRow)>;

    /// The change of the lowest stamp the places hold untold, taken out, with its stamp: `None`
    /// when none holds one, no row for a change told by none.
    fn take_first_untold(&mut self) -> Option<(u64, Option<Untaken>)>;

    /// The row at cursor `at` of the links of the faces that stand (`wz_capi_port::SessionApi::face_link_at`),
    /// in the order [`Self::standing_faces`] lists them, with the texts it names copied out: each
    /// face's from what its link said as it came up, then each group member's, a peer row of its
    /// group's face, copied in place with nothing allocated.
    fn face_link_at(
        &self,
        at: usize,
        direct: &direct::DirectRows<L, C, Abi>,
    ) -> Option<(FaceLinkRow, LinkTexts)>;

    /// [`Self::face_link_at`], with what the face keeps of its link beside the row
    /// (`wz_capi_port::SessionApi::face_link_facts_at`): the end that opened it, as its establishment said,
    /// whether the two ends told each other their declarations, read as it is asked, and the frames
    /// and messages the link did not carry. A group's member is a member by its row, no exchange
    /// of the group's marks its declarations synced, and the group's link counts no member's
    /// frames: a member reports the messages its group's link lost in the join's life.
    #[cfg(feature = "link-facts")]
    fn face_link_facts_at(
        &self,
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

    /// The one walk of the rows that stand, for [`Self::face_link_at`] and what reads beside it:
    /// the row at cursor `at` with its texts copied out, and what `face_says` reads of a face's
    /// record, its row of the session's table and its facts, or `member_says` of a member's row
    /// and the messages its group's link lost in the join's life, where the build counts them.
    fn face_link_saying<T>(
        &self,
        at: usize,
        direct: &direct::DirectRows<L, C, Abi>,
        face_says: impl FnOnce(usize, &Face<C, L, Abi>, &registry::RowHold, &UpFacts) -> T,
        member_says: impl FnOnce(&FaceLinkRow, Option<u64>) -> T,
    ) -> Option<(FaceLinkRow, LinkTexts, T)>;

    /// The row at cursor `at` of the faces as the changes taken out announced them
    /// (`wz_capi_port::SessionApi::announced_face_link_at`), read from what each place holds untold
    /// (`Untold::announced`) and nothing kept beside it, with the texts it names copied out: a place
    /// whose arrival is untold is not read, one whose departure alone is untold is read as the row it
    /// went as, and one that holds nothing untold as its face stands; each face's place in order,
    /// then each group's members, the peer rows of its face, read the same way. Read while a history holds the hand-out, so no change is taken
    /// out between two rows.
    fn announced_face_link_at(&self, at: usize) -> Option<(FaceLinkRow, LinkTexts)>;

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
    fn take_face_change(&mut self) -> Option<(FaceEventKind, NumberedRow)> {
        // A change told by no row (an arrival whose row went with its facts before it was told,
        // a watch having come between) is told nothing: the next one is looked for.
        loop {
            if let (at, Some((kind, row, texts, said))) = self.take_first_untold()? {
                return Some((kind, numbered(at, row, texts, said)));
            }
        }
    }

    fn take_first_untold(&mut self) -> Option<(u64, Option<Untaken>)> {
        // Where the first change lies: a face's place, or the peer row of a member of a group.
        enum First {
            Face(usize),
            // The change of one link of a face, held in the place of its own row.
            #[cfg(wz_face_joins)]
            Link(usize),
            #[cfg(feature = "group")]
            Member(wz_session_core::face_table::PeerId),
        }
        let mut first: Option<(u64, First)> = None;
        for (at, place) in self.faces.placed() {
            if let Some(stamp) = place.told.untold.first() {
                if first.as_ref().is_none_or(|(held, _)| stamp < *held) {
                    first = Some((stamp, First::Face(at)));
                }
            }
            #[cfg(wz_face_joins)]
            if let Some(stamp) = place.told.links.first() {
                if first.as_ref().is_none_or(|(held, _)| stamp < *held) {
                    first = Some((stamp, First::Link(at)));
                }
            }
        }
        #[cfg(feature = "group")]
        if let Some((stamp, id)) = self.faces.first_untold_peer() {
            if first.as_ref().is_none_or(|(held, _)| stamp < *held) {
                first = Some((stamp, First::Member(id)));
            }
        }
        let (stamp, first) = first?;
        #[cfg(feature = "group")]
        let groups: &dyn group::GroupEndpoints = &self.engine.groups;
        match first {
            First::Face(at) => {
                let place = self.faces.place_mut(at)?;
                let face = &*place.face;
                let change = match place.told.untold.take_first()? {
                    UntoldChange::Came(went) => went
                        .or_else(|| face.up.facts.get()?.row)
                        .map(|row| (FaceEventKind::Up, row)),
                    UntoldChange::Went(row) => Some((FaceEventKind::Down, row)),
                };
                let texts = FaceTexts {
                    names: Some(&place.up.names),
                    #[cfg(feature = "group")]
                    groups,
                };
                let told = &place.told;
                let change = change.map(|(kind, row)| {
                    let (row, texts) = LinkTexts::copied(&row, &texts);
                    (kind, row, texts, said_at(told))
                });
                // A face taken besides the dial (`listen`) alone departs and keeps its place.
                #[cfg(feature = "listen")]
                self.let_go_if_spent(at);
                Some((stamp, change))
            }
            // A link that joined is told by the row it joined as, or by the row it went as when
            // its departure is untold too; the face's own link, lost while joined links carry
            // the face, by the row the face came up with.
            #[cfg(wz_face_joins)]
            First::Link(at) => {
                let place = self.faces.place_mut(at)?;
                // Told by the texts copied as the link changed, not read again here.
                let change = match place.told.links.take_first()? {
                    UntoldChange::Came(went) => went
                        .or_else(|| place.told.joined.clone())
                        .map(|(row, texts)| (FaceEventKind::LinkUp, row, texts, Said::default())),
                    UntoldChange::Went((row, texts)) => {
                        Some((FaceEventKind::LinkDown, row, texts, Said::default()))
                    }
                };
                self.let_go_if_spent(at);
                Some((stamp, change))
            }
            #[cfg(feature = "group")]
            First::Member(id) => {
                // The row's place is read before the change is taken: a departure told frees it.
                let at = self.faces.peer_place(id)?;
                let (change, facts) = self.faces.take_peer_untold(id)?;
                let kind = match change {
                    UntoldChange::Came(_) => FaceEventKind::Up,
                    UntoldChange::Went(()) => FaceEventKind::Down,
                };
                // A member of a group no longer held at its place is told by no row.
                let change = group_at(&self.faces, &self.engine.groups, at).map(|group| {
                    let texts = FaceTexts {
                        names: None,
                        #[cfg(feature = "group")]
                        groups,
                    };
                    let (row, texts) =
                        LinkTexts::copied(&self.member_row(group.row(), &facts), &texts);
                    (kind, row, texts, Said::default())
                });
                Some((stamp, change))
            }
        }
    }

    fn face_link_at(
        &self,
        at: usize,
        direct: &direct::DirectRows<L, C, Abi>,
    ) -> Option<(FaceLinkRow, LinkTexts)> {
        self.face_link_saying(at, direct, |_, _, _, _| (), |_, _| ())
            .map(|(row, texts, ())| (row, texts))
    }

    #[cfg(feature = "link-facts")]
    fn face_link_facts_at(
        &self,
        at: usize,
        direct: &direct::DirectRows<L, C, Abi>,
    ) -> Option<(FaceLinkRow, LinkTexts, wz_capi_port::LinkFacts, SyncSide)> {
        self.face_link_saying(
            at,
            direct,
            |place, face, row, facts| {
                // Read through what the face's record keeps of its link, with no lend of the
                // place of its parts, which another thread may hold while it steps the link.
                let loss = face.link.placed().and_then(LinkCounts::link_loss);
                let ours = face.up.replay.finished();
                let said = wz_capi_port::LinkFacts {
                    role: facts.role(),
                    declarations_synced: wz_capi_port::LinkFacts::synced(
                        ours,
                        facts.peer_hat,
                        row.peer.remote_subscribers().initial_declarations_final(),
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
                    (said, Some((place, ours, facts.peer_hat)))
                }
                #[cfg(not(feature = "router"))]
                {
                    let _ = place;
                    (said, ())
                }
            },
            |row, group_lost| {
                let said = wz_capi_port::LinkFacts {
                    messages_lost_this_life: group_lost,
                    ..wz_capi_port::LinkFacts::unstated(row)
                };
                #[cfg(feature = "router")]
                {
                    (said, None)
                }
                #[cfg(not(feature = "router"))]
                {
                    (said, ())
                }
            },
        )
        .map(|(row, texts, (said, side))| (row, texts, said, side))
    }

    #[cfg(feature = "link-facts")]
    fn session_link_counts(&self) -> wz_capi_port::SessionLinkCounts {
        #[cfg(feature = "group")]
        let groups_messages = self
            .engine
            .groups
            .placed()
            .filter_map(|(_, group)| group.messages_lost_this_life())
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

    fn face_link_saying<T>(
        &self,
        at: usize,
        direct: &direct::DirectRows<L, C, Abi>,
        face_says: impl FnOnce(usize, &Face<C, L, Abi>, &registry::RowHold, &UpFacts) -> T,
        member_says: impl FnOnce(&FaceLinkRow, Option<u64>) -> T,
    ) -> Option<(FaceLinkRow, LinkTexts, T)> {
        let mut at = at;
        #[cfg(feature = "group")]
        let groups: &dyn group::GroupEndpoints = &self.engine.groups;
        for (index, place) in self.faces.placed() {
            let face = place.face;
            let Some(facts) = face.facts(place.row) else {
                continue;
            };
            let Some(row) = facts.standing_row() else {
                continue;
            };
            #[cfg(wz_face_joins)]
            {
                let mut names = EndNames::default();
                match joined_row_at(direct, index, at, &mut names) {
                    Some(Ok(joined)) => {
                        let texts = FaceTexts {
                            names: Some(&names),
                            #[cfg(feature = "group")]
                            groups,
                        };
                        let (row, texts) = LinkTexts::copied(&joined, &texts);
                        let said = face_says(index, face, place.row, facts);
                        return Some((row, texts, said));
                    }
                    Some(Err(links)) => {
                        at = at.saturating_sub(links);
                        continue;
                    }
                    None => {}
                }
            }
            #[cfg(not(wz_face_joins))]
            let _ = direct;
            // A face of its own link alone, the row its facts keep: past it the cursor moves on by
            // one.
            match at.checked_sub(1) {
                Some(rest) => at = rest,
                None => {
                    let texts = FaceTexts {
                        names: Some(&place.up.names),
                        #[cfg(feature = "group")]
                        groups,
                    };
                    let (row, texts) = LinkTexts::copied(row, &texts);
                    let said = face_says(index, face, place.row, facts);
                    return Some((row, texts, said));
                }
            }
        }
        #[cfg(feature = "group")]
        {
            let faces = &self.faces;
            let member = self
                .engine
                .groups
                .placed()
                .flat_map(|(place, group)| {
                    let lost = group.messages_lost_this_life();
                    faces
                        .peers_of(place)
                        .map(move |(_, facts)| (self.member_row(group.row(), facts), lost))
                })
                .nth(at);
            if let Some((row, lost)) = member {
                let texts = FaceTexts {
                    names: None,
                    #[cfg(feature = "group")]
                    groups,
                };
                let (row, texts) = LinkTexts::copied(&row, &texts);
                let said = member_says(&row, lost);
                return Some((row, texts, said));
            }
        }
        #[cfg(not(feature = "group"))]
        let _ = member_says;
        None
    }

    fn announced_face_link_at(&self, at: usize) -> Option<(FaceLinkRow, LinkTexts)> {
        let mut at = at;
        #[cfg(feature = "group")]
        let groups: &dyn group::GroupEndpoints = &self.engine.groups;
        for (_, place) in self.faces.placed() {
            let face = place.face;
            let row = match place.told.untold.announced() {
                Announced::Absent => None,
                Announced::As(row) => Some(row),
                Announced::AsItStands => {
                    face.facts(place.row).and_then(|facts| facts.standing_row())
                }
            };
            let Some(row) = row else {
                continue;
            };
            // A face holds one link, the row its place reads: past it the cursor moves on by one.
            match at.checked_sub(1) {
                Some(rest) => at = rest,
                None => {
                    let texts = FaceTexts {
                        names: Some(&place.up.names),
                        #[cfg(feature = "group")]
                        groups,
                    };
                    return Some(LinkTexts::copied(row, &texts));
                }
            }
        }
        #[cfg(feature = "group")]
        {
            let faces = &self.faces;
            let member = self
                .engine
                .groups
                .placed()
                .flat_map(|(place, group)| {
                    faces
                        .announced_peers_of(place)
                        .map(move |(_, facts)| self.member_row(group.row(), facts))
                })
                .nth(at);
            if let Some(row) = member {
                let texts = FaceTexts {
                    names: None,
                    #[cfg(feature = "group")]
                    groups,
                };
                return Some(LinkTexts::copied(&row, &texts));
            }
        }
        None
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
        let faces = faces.chain(self.engine.groups.placed().flat_map(move |(place, group)| {
            let texts = FaceTexts {
                names: None,
                #[cfg(feature = "group")]
                groups,
            };
            rows.peers_of(place).map(move |(_, facts)| {
                let row = self.member_row(group.row(), facts);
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
