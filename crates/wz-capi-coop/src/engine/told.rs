// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the session's watchers of its faces are not told yet, held where the faces are, with
//! nothing allocated, and the faces as the changes told so far announced them.
//!
//! Each face's place holds its arrival and its departure untold (`Face::untold`, two changes at
//! most), and each peer row of a group's face, one member each, its own (`group`): the hand-out
//! takes them out in the order the face table made them (`Core::take_face_change`). A taken face that goes keeps its place,
//! departed, until its departure is told, and the place is not given up for a face that comes: the
//! state the watchers are told is never lost, and a face refused for those places is counted apart
//! (`Core::full_for_untold`). A history of the faces reads them as the changes taken out announced
//! them (`Core::announced_face_link_at`), from those places and nothing kept beside them.
//!
//! A session's unicast face holds one link (no build of this engine aggregates links), so a face's
//! place holds one row.

use super::*;
use wz_capi_port::group::GroupJoin;
use wz_session_core::face::{EndNames, EndpointId, LinkTexts, NumberedRow, RowTexts, TextId};
use wz_session_core::face_plane::{Announced, UntoldChange};

/// The texts the rows of the session's faces name, as the session holds them: the names of a
/// face's link's ends, which its record keeps ([`EndNames`]), and the endpoints of the groups the
/// config lists, which a member's row names by its group's row of the list. What a row is read
/// through under the session's lock, and copied out of with it for a reader that holds none.
struct FaceTexts<'a> {
    names: Option<&'a EndNames>,
    groups: &'a [GroupJoin],
}

impl RowTexts for FaceTexts<'_> {
    fn text(&self, id: TextId) -> &str {
        self.names.map_or("", |names| names.name(id))
    }

    fn endpoint(&self, id: EndpointId) -> &str {
        self.groups
            .get(id.index())
            .map_or("", |group| group.endpoint.as_str())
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

/// A change of a face as its place told it, the row with the texts it names copied out.
type Untaken = (FaceEventKind, FaceLinkRow, LinkTexts);

/// Whether `place`, departed, is owed to no one: its watchers were told it went.
fn place_is_spent<Rec>(place: &registry::FacePlace<Rec>) -> bool {
    place.told.departed && !place.told.owes_departure()
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> Core<L, C> {
    /// The first change of the session's faces their places hold untold, in the order the face
    /// table made them: each face's place, then each peer row of a group's face, a member, the change
    /// of the lowest stamp taken out of its place or its row. An arrival is told by the row the face came up with, read off
    /// its facts, or off its departure when that is untold too; a departure by the row it went as.
    /// The row is numbered by the change's stamp, which counts it among the changes taken, and
    /// handed with the texts it names copied out of the session's ([`LinkTexts::copied`]), so its
    /// watchers read it with the session's lock let go of. A departed face's place whose departure
    /// is told is let go of once its texts are copied.
    pub(super) fn take_face_change(&mut self) -> Option<(FaceEventKind, NumberedRow)> {
        // A change told by no row (an arrival whose row went with its facts before it was told,
        // a watch having come between) is told nothing: the next one is looked for.
        loop {
            if let (at, Some((kind, row, texts))) = self.take_first_untold()? {
                return Some((kind, NumberedRow { at, row, texts }));
            }
        }
    }

    /// The change of the lowest stamp the places hold untold, taken out, with its stamp: `None`
    /// when none holds one, no row for a change told by none.
    fn take_first_untold(&mut self) -> Option<(u64, Option<Untaken>)> {
        // Where the first change lies: a face's place, or the peer row of a member of a group.
        enum First {
            Face(usize),
            #[cfg(feature = "group")]
            Member(wz_session_core::face_table::PeerId),
        }
        let mut first: Option<(u64, First)> = None;
        for (at, place) in self.session.faces.placed() {
            if let Some(stamp) = place.told.untold.first() {
                if first.as_ref().is_none_or(|(held, _)| stamp < *held) {
                    first = Some((stamp, First::Face(at)));
                }
            }
        }
        #[cfg(feature = "group")]
        if let Some((stamp, id)) = self.session.faces.first_untold_peer() {
            if first.as_ref().is_none_or(|(held, _)| stamp < *held) {
                first = Some((stamp, First::Member(id)));
            }
        }
        let (stamp, first) = first?;
        let groups = self.config.groups.as_slice();
        match first {
            First::Face(at) => {
                let place = self.session.faces.place_mut(at)?;
                let face = &*place.face;
                let change = match place.told.untold.take_first()? {
                    UntoldChange::Came(went) => went
                        .or_else(|| face.facts.as_ref()?.row)
                        .map(|row| (FaceEventKind::Up, row)),
                    UntoldChange::Went(row) => Some((FaceEventKind::Down, row)),
                };
                let texts = FaceTexts {
                    names: Some(&face.names),
                    groups,
                };
                let change = change.map(|(kind, row)| {
                    let (row, texts) = LinkTexts::copied(&row, &texts);
                    (kind, row, texts)
                });
                self.let_go_if_spent(at);
                Some((stamp, change))
            }
            #[cfg(feature = "group")]
            First::Member(id) => {
                // The row's place is read before the change is taken: a departure told frees it.
                let at = self.session.faces.peer_place(id)?;
                let (change, facts) = self.session.faces.take_peer_untold(id)?;
                let kind = match change {
                    UntoldChange::Came(_) => FaceEventKind::Up,
                    UntoldChange::Went(()) => FaceEventKind::Down,
                };
                // A member of a group no longer held at its place is told by no row.
                let change = self.transport.group_at(at).map(|group| {
                    let texts = FaceTexts {
                        names: None,
                        groups,
                    };
                    let (row, texts) = LinkTexts::copied(&group.peer_row(&facts), &texts);
                    (kind, row, texts)
                });
                Some((stamp, change))
            }
        }
    }

    /// The row at cursor `at` of the links of the faces that stand (`SessionEngine::face_link_at`),
    /// in the order [`Self::standing_faces`] lists them, with the texts it names copied out: each
    /// face's from what its link said as it came up, then each group member's, a peer row of its
    /// group's face, copied in place with nothing allocated.
    pub(super) fn face_link_at(&self, at: usize) -> Option<(FaceLinkRow, LinkTexts)> {
        self.face_link_saying(at, |_, _, _| (), |_| ())
            .map(|(row, texts, ())| (row, texts))
    }

    /// [`Self::face_link_at`], with what the face keeps of its link beside the row
    /// (`SessionEngine::face_link_facts_at`): the end that opened it, as its establishment said,
    /// whether the two ends told each other their declarations, read as it is asked, and the frames
    /// the link did not write. A group's member is a member by its row, no exchange of the group's
    /// marks its declarations synced, and the group's link counts no member's frames.
    #[cfg(feature = "link-facts")]
    pub(super) fn face_link_facts_at(
        &self,
        at: usize,
    ) -> Option<(FaceLinkRow, LinkTexts, wz_capi_port::LinkFacts)> {
        self.face_link_saying(
            at,
            |face, row, facts| wz_capi_port::LinkFacts {
                role: facts.role(),
                declarations_synced: wz_capi_port::LinkFacts::synced(
                    face.replay.finished(),
                    facts.peer_hat,
                    row.peer.remote_subscribers.initial_declarations_final(),
                ),
                // Read through what the face's wire keeps of its session, with no lend of the
                // place of its parts, which another thread may hold while it steps the link.
                lost_frames: face.link.wire().and_then(FaceSession::lost_frames),
            },
            wz_capi_port::LinkFacts::unstated,
        )
    }

    /// The one walk of the rows that stand, for [`Self::face_link_at`] and what reads beside it:
    /// the row at cursor `at` with its texts copied out, and what `face_says` reads of a face's
    /// record, its row of the session's table and its facts, or `member_says` of a member's row.
    fn face_link_saying<T>(
        &self,
        at: usize,
        face_says: impl FnOnce(&Face<C, L>, &registry::RowHold, &UpFacts) -> T,
        member_says: impl FnOnce(&FaceLinkRow) -> T,
    ) -> Option<(FaceLinkRow, LinkTexts, T)> {
        let mut at = at;
        let groups = self.config.groups.as_slice();
        for (_, place) in self.session.faces.placed() {
            let face = place.face;
            let Some(facts) = face.facts(place.row) else {
                continue;
            };
            let Some(row) = facts.standing_row() else {
                continue;
            };
            // A face holds one link, the row its facts keep: past it the cursor moves on by one.
            match at.checked_sub(1) {
                Some(rest) => at = rest,
                None => {
                    let texts = FaceTexts {
                        names: Some(&face.names),
                        groups,
                    };
                    let (row, texts) = LinkTexts::copied(row, &texts);
                    let said = face_says(face, place.row, facts);
                    return Some((row, texts, said));
                }
            }
        }
        #[cfg(feature = "group")]
        {
            let faces = &self.session.faces;
            let member = self
                .transport
                .placed_groups()
                .flat_map(|(place, group)| {
                    faces
                        .peers_of(place)
                        .map(move |(_, facts)| group.peer_row(facts))
                })
                .nth(at);
            if let Some(row) = member {
                let texts = FaceTexts {
                    names: None,
                    groups,
                };
                let (row, texts) = LinkTexts::copied(&row, &texts);
                let said = member_says(&row);
                return Some((row, texts, said));
            }
        }
        #[cfg(not(feature = "group"))]
        let _ = member_says;
        None
    }

    /// The row at cursor `at` of the faces as the changes taken out announced them
    /// (`SessionEngine::announced_face_link_at`), read from what each place holds untold
    /// (`Untold::announced`) and nothing kept beside it, with the texts it names copied out: a place
    /// whose arrival is untold is not read, one whose departure alone is untold is read as the row it
    /// went as, and one that holds nothing untold as its face stands; each face's place in order,
    /// then each group's members, the peer rows of its face, read the same way. Read while a history holds the hand-out, so no change is taken
    /// out between two rows.
    pub(super) fn announced_face_link_at(&self, at: usize) -> Option<(FaceLinkRow, LinkTexts)> {
        let mut at = at;
        let groups = self.config.groups.as_slice();
        for (_, place) in self.session.faces.placed() {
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
                        names: Some(&face.names),
                        groups,
                    };
                    return Some(LinkTexts::copied(row, &texts));
                }
            }
        }
        #[cfg(feature = "group")]
        {
            let faces = &self.session.faces;
            let member = self
                .transport
                .placed_groups()
                .flat_map(|(place, group)| {
                    faces
                        .announced_peers_of(place)
                        .map(move |(_, facts)| group.peer_row(facts))
                })
                .nth(at);
            if let Some(row) = member {
                let texts = FaceTexts {
                    names: None,
                    groups,
                };
                return Some(LinkTexts::copied(&row, &texts));
            }
        }
        None
    }

    /// The faces that stand (`SessionEngine::face_snapshots`): each face's as its link said it
    /// came up, then each member of a group the session joined, a transport of its own as both
    /// upstreams report it, read from its peer row of the group's face (`group`).
    pub(super) fn standing_faces(&self) -> Vec<FaceSnapshot> {
        let groups = self.config.groups.as_slice();
        let rows = &self.session.faces;
        let faces = rows.placed().filter_map(|(_, place)| {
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
                names: Some(&face.names),
                groups,
            };
            face.facts(place.row)?.snapshot(&link, &texts)
        });
        #[cfg(feature = "group")]
        let faces = faces.chain(self.transport.placed_groups().flat_map(|(place, group)| {
            let texts = FaceTexts {
                names: None,
                groups,
            };
            rows.peers_of(place).map(move |(_, facts)| {
                let row = group.peer_row(facts);
                let mut face = FaceSnapshot::of_face_row(&row);
                face.links.extend(LinkSnapshot::of_row(&row, &texts));
                face
            })
        }));
        faces.collect()
    }

    /// Keep the taken face at `at`, whose link went, as a departed place while its departure is
    /// untold: its tables go now, as a removed face's do, and its place, which no face takes
    /// meanwhile, once the departure is told. `false` for a face whose departure is told, and for
    /// the dial role's, which stays. Only a face taken besides the dial (`listen`) is removed.
    #[cfg(feature = "listen")]
    pub(super) fn keep_departed(&mut self, at: usize) -> bool {
        let Some((id, owes)) = self
            .session
            .faces
            .place(at)
            .map(|place| (place.row.id, place.told.owes_departure()))
        else {
            return false;
        };
        if id == DIAL_FACE || !owes {
            return false;
        }
        // The face is not dialled again: its life, closed with its link, moves no more. Let go of
        // through the faces, which keep what the link counted.
        self.transport
            .links
            .put_link(&mut self.session.faces, at, Link::Idle);
        // Its tables are given back while its place is kept: the place is no longer found as the
        // face's own (`registry::FaceTable`'s `FaceSets`) from here.
        self.session.departed.depart(
            #[cfg(feature = "query")]
            &mut self.session.gets,
            &self.session.matching,
            &mut self.session.faces,
            HeldFace::new(at, id),
        );
        if let Some(place) = self.session.faces.get_mut(at) {
            place.told.departed = true;
        }
        true
    }

    /// Let go of the place at `at` when it is a departed face's owed to no one.
    fn let_go_if_spent(&mut self, at: usize) {
        let spent = self.session.faces.face(at).is_some()
            && self.session.faces.get(at).is_some_and(place_is_spent);
        if spent {
            self.transport.links.drop_face(&mut self.session.faces, at);
            self.session.faces.let_go(at);
        }
    }

    /// Whether the table is full for `max_faces` only by the places taken faces keep for their
    /// departures untold: a face refused now is counted apart (`FacePlane::refused_for_untold`).
    /// The dial role's place is its own and counts in neither.
    #[cfg(feature = "listen")]
    pub(super) fn full_for_untold(&self) -> bool {
        let faces = &self.session.faces;
        let untold = || {
            faces
                .placed()
                .filter(|(at, place)| *at != 0 && place.told.owes_departure())
                .count()
        };
        full_for_untold(faces.faces().count(), untold, self.config.max_faces)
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
