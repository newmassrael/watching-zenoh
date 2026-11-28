// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the session's watchers of its faces are not told yet, held where the faces are, with
//! nothing allocated, and the faces as the changes told so far announced them.
//!
//! Each face's place holds its arrival and its departure untold (`FaceTold`, two changes at
//! most), and a group's member rows theirs (`group`): the hand-out takes them out in the order
//! the face table made them (`Core::take_face_change`). A taken face that goes keeps its place,
//! departed, until its departure is told, and the place is not given up for a face that comes: the
//! state the watchers are told is never lost, and a face refused for those places is counted apart
//! (`Core::full_for_untold`). A history of the faces reads them as the changes taken out announced
//! them (`Core::announced_face_link_at`), from those places and nothing kept beside them.
//!
//! A session's unicast face holds one link (no build of this engine aggregates links), so a face's
//! place holds one row: the one it came up with, which every change of the face is told by.

use super::*;
use wz_session_core::face::{LinkFacts, LinkSnapshot};
use wz_session_core::face_plane::{Announced, Untold};

/// What a face's watchers are told it by, kept in the face's place (`Face::told`): the row the
/// face came up with, its arrival and departure untold, and whether it went and its place is kept
/// for its departure alone. The row is read as the face stands while the face's facts do, and kept
/// past them while its departure is untold. A place is given to no face, nor dialled again, while
/// its departure is untold, so both changes are of the face the row is, and the row is held once.
pub(super) struct FaceTold {
    row: Option<FaceLinkRow>,
    untold: Untold,
    departed: bool,
}

impl FaceTold {
    /// The place of a face that has not come up, holding nothing untold.
    pub(super) const fn new() -> Self {
        Self {
            row: None,
            untold: Untold::new(),
            departed: false,
        }
    }

    /// The face came up with `row`, the one its watchers are told it by.
    pub(super) fn came_up(&mut self, row: Option<FaceLinkRow>) {
        self.row = row;
    }

    /// Where the face's changes are held untold, stamped by the session's reports
    /// (`SessionState::note_came`, `note_went`).
    pub(super) fn untold(&mut self) -> &mut Untold {
        &mut self.untold
    }

    /// The face's link was lost: whether its departure is to be held untold, which is when a
    /// watcher is told it (`watched`) and the face came up with a row. That row is kept for the
    /// departure; a loss no watcher hears lets it go with the face's facts.
    pub(super) fn lost(&mut self, watched: bool) -> bool {
        let held = watched && self.row.is_some();
        if !held {
            self.row = None;
        }
        held
    }

    /// Whether the place holds a departure untold, which keeps it.
    pub(super) fn owes_departure(&self) -> bool {
        self.untold.owes_departure()
    }

    /// Whether the place, departed, is owed to no one: its watchers were told it went.
    fn is_spent(&self) -> bool {
        self.departed && !self.untold.owes_departure()
    }

    /// The first change the place holds untold, taken out, with the row it is told by: an arrival
    /// by the face's row, which the face keeps, a departure by the row taken out, which nothing
    /// reads after it. No row for an arrival whose row went with a loss no watcher heard.
    fn take_first(&mut self) -> Option<(FaceEventKind, Option<FaceLinkRow>)> {
        let kind = self.untold.take_first()?;
        let row = match kind {
            FaceEventKind::Up => self.row.clone(),
            FaceEventKind::Down => self.row.take(),
        };
        Some((kind, row))
    }

    /// The face's row among the faces that stand, while its facts (`facts`, `Face::facts`) do:
    /// one whose link names its ends.
    fn standing_row(&self, facts: Option<&UpFacts>) -> Option<&FaceLinkRow> {
        facts.and(self.row.as_ref()).filter(|row| row.links != 0)
    }

    /// The row the face's watchers were last told it stands by (`Untold::announced`): none while
    /// its arrival is untold, the row it went as while its departure alone is, and, with nothing
    /// untold, its row among the faces that stand while its facts (`facts`) do.
    fn announced_row(&self, facts: Option<&UpFacts>) -> Option<&FaceLinkRow> {
        match self.untold.announced() {
            Announced::Absent => None,
            Announced::AsItWent => self.row.as_ref(),
            Announced::AsItStands => self.standing_row(facts),
        }
    }

    /// The face's snapshot while its facts (`facts`) stand, as `FaceSnapshot::of_actions` reads it
    /// off the link: its row, and what `link`, read off the link as the snapshot is made, says
    /// beyond it.
    fn snapshot(&self, facts: Option<&UpFacts>, link: &LinkFacts) -> Option<FaceSnapshot> {
        let row = facts.and(self.row.as_ref())?;
        let mut face = FaceSnapshot::of_face_row(row);
        face.links.extend(LinkSnapshot::of_row_with(row, link));
        Some(face)
    }
}

/// Whether a table of `held` places, `untold` of them held beside the dial role's for departures
/// untold, that is full for `max_faces`, would have had room without those: what makes a refusal
/// one of the departures untold rather than of the faces that stand.
#[cfg(feature = "listen")]
fn full_for_untold(held: usize, untold: usize, max_faces: usize) -> bool {
    held > max_faces && held.saturating_sub(untold) <= max_faces
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> Core<L, C> {
    /// The first change of the session's faces their places hold untold, in the order the face
    /// table made them: each face's place, then each group's member rows, the change of the lowest
    /// stamp taken out of its place. Each is told by the row the face came up with, which its place
    /// keeps until its departure is told. A departed face's place whose departure is told is let
    /// go of.
    /// The change is answered with its stamp, which counts it among the changes taken.
    pub(super) fn take_face_change(&mut self) -> Option<(u64, FaceEventKind, FaceLinkRow)> {
        // A change told by no row (an arrival whose row went with a loss no watcher heard before
        // it was told) is told nothing: the next one is looked for.
        loop {
            if let (at, Some((kind, row))) = self.take_first_untold()? {
                return Some((at, kind, row));
            }
        }
    }

    /// The change of the lowest stamp the places hold untold, taken out, with its stamp: `None`
    /// when none holds one, no row for a change told by none.
    fn take_first_untold(&mut self) -> Option<(u64, Option<(FaceEventKind, FaceLinkRow)>)> {
        // Where the first change lies: a face's place, or a group's member rows.
        enum First {
            Face(usize),
            #[cfg(feature = "group")]
            Group(usize),
        }
        let mut first: Option<(u64, First)> = None;
        for (at, face) in self.transport.links.placed() {
            if let Some(stamp) = face.told.untold.first() {
                if first.as_ref().is_none_or(|(held, _)| stamp < *held) {
                    first = Some((stamp, First::Face(at)));
                }
            }
        }
        #[cfg(feature = "group")]
        for (at, group) in self.transport.groups.iter().enumerate() {
            if let Some(stamp) = group.first_untold() {
                if first.as_ref().is_none_or(|(held, _)| stamp < *held) {
                    first = Some((stamp, First::Group(at)));
                }
            }
        }
        let (stamp, first) = first?;
        match first {
            First::Face(at) => {
                let face = self.transport.links.face_mut(at)?;
                let (kind, row) = face.told.take_first()?;
                self.let_go_if_spent(at);
                Some((stamp, row.map(|row| (kind, row))))
            }
            #[cfg(feature = "group")]
            First::Group(at) => Some((stamp, self.transport.groups.get(at)?.take_untold())),
        }
    }

    /// The row at cursor `at` of the links of the faces that stand (`SessionEngine::face_link_at`),
    /// in the order [`Self::standing_faces`] lists them: each face's from what its link said as it
    /// came up, then each group member's, copied into the row with nothing allocated.
    pub(super) fn face_link_at(&self, at: usize) -> Option<FaceLinkRow> {
        let mut at = at;
        let rows = self
            .transport
            .links
            .faces()
            .filter_map(|face| face.told.standing_row(face.facts()));
        for row in rows {
            // A face holds one link, the row its place keeps: past it the cursor moves on by one.
            match at.checked_sub(1) {
                Some(rest) => at = rest,
                None => return Some(row.clone()),
            }
        }
        #[cfg(feature = "group")]
        for group in &self.transport.groups {
            match at.checked_sub(group.member_rows()) {
                Some(rest) => at = rest,
                None => return group.member_row(at),
            }
        }
        None
    }

    /// The row at cursor `at` of the faces as the changes taken out announced them
    /// (`SessionEngine::announced_face_link_at`), read from what each place holds untold
    /// (`Untold::announced`) and nothing kept beside it: a place whose arrival is untold is not
    /// read, one whose departure alone is untold is read as the row it went as, and one that holds
    /// nothing untold as its face stands; each face's place in order, then each group's member
    /// rows. Read while a history holds the hand-out, so no change is taken out between two rows.
    pub(super) fn announced_face_link_at(&self, at: usize) -> Option<FaceLinkRow> {
        let mut at = at;
        for (_, face) in self.transport.links.placed() {
            let Some(row) = face.told.announced_row(face.facts()) else {
                continue;
            };
            // A face holds one link, the row its place reads: past it the cursor moves on by one.
            match at.checked_sub(1) {
                Some(rest) => at = rest,
                None => return Some(row.clone()),
            }
        }
        #[cfg(feature = "group")]
        for group in &self.transport.groups {
            if let Some(row) = group.announced_member_row(&mut at) {
                return Some(row);
            }
        }
        None
    }

    /// The faces that stand (`SessionEngine::face_snapshots`): each face's as its link said it
    /// came up, then each member of a group the session joined, a transport of its own as both
    /// upstreams report it (`group`).
    pub(super) fn standing_faces(&self) -> Vec<FaceSnapshot> {
        let faces = self.transport.links.faces().filter_map(|face| {
            // What the link says beyond its row is read off it here, with the snapshot that
            // takes the heap anyway: kept in the facts, its names would take the heap when
            // the link comes up, after the open.
            let link =
                match face.link.wire().map(|wire| {
                    wire.try_session(|session| LinkFacts::of_actions(&*session.actions))
                }) {
                    Some(Lend::Lent(link)) => link,
                    _ => LinkFacts::default(),
                };
            face.told.snapshot(face.facts(), &link)
        });
        #[cfg(feature = "group")]
        let faces = faces.chain(
            self.transport
                .groups
                .iter()
                .flat_map(|group| group.member_snapshots()),
        );
        faces.collect()
    }

    /// Keep the taken face at `at`, whose link went, as a departed place while its departure is
    /// untold: its tables go now, as a removed face's do, and its place, which no face takes
    /// meanwhile, once the departure is told. `false` for a face whose departure is told, and for
    /// the dial role's, which stays. Only a face taken besides the dial (`listen`) is removed.
    #[cfg(feature = "listen")]
    pub(super) fn keep_departed(&mut self, at: usize) -> bool {
        let Some(face) = self.transport.links.face_mut(at) else {
            return false;
        };
        if face.id == DIAL_FACE || !face.told.owes_departure() {
            return false;
        }
        face.told.departed = true;
        let id = face.id;
        // The face is not dialled again: its life, closed with its link, moves no more. Let go of
        // through the faces, which keep what the link counted.
        self.transport.links.put_link(at, Link::Idle);
        self.session.registry.depart(HeldFace::new(at, id));
        true
    }

    /// Let go of the place at `at` when it is a departed face's owed to no one.
    fn let_go_if_spent(&mut self, at: usize) {
        if self
            .transport
            .links
            .face(at)
            .is_some_and(|face| face.told.is_spent())
        {
            self.transport.links.drop_face(at);
            self.session.registry.free_kept(at);
        }
    }

    /// Whether the table is full for `max_faces` only by the places taken faces keep for their
    /// departures untold: a face refused now is counted apart (`FacePlane::refused_for_untold`).
    /// The dial role's place is its own and counts in neither.
    #[cfg(feature = "listen")]
    pub(super) fn full_for_untold(&self) -> bool {
        let untold = self
            .transport
            .links
            .faces()
            .filter(|face| face.id != DIAL_FACE && face.told.owes_departure())
            .count();
        full_for_untold(self.transport.links.held(), untold, self.config.max_faces)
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
            !full_for_untold(3, 1, 3),
            "a table with room refuses nothing"
        );
        assert!(
            full_for_untold(4, 1, 3),
            "one untold departure takes the last place"
        );
        assert!(full_for_untold(4, 4, 3), "every place held for one");
        assert!(
            !full_for_untold(5, 1, 3),
            "the faces that stand fill it without the departure"
        );
        assert!(!full_for_untold(4, 0, 3), "no departure untold");
    }
}

#[cfg(test)]
mod face_told_tests {
    use super::*;
    use alloc::string::String;

    /// The row of a face whose peer is `zid`, naming `links` links.
    fn row(zid: u8, links: usize) -> FaceLinkRow {
        let face = FaceSnapshot {
            zid: [zid; 16],
            whatami: 1,
            is_qos: true,
            is_multicast: false,
            is_shm: false,
            links: alloc::vec![LinkSnapshot::unicast("tls/a:1", "tls/b:2", None, 512)],
        };
        let mut row = FaceLinkRow::of_snapshot(&face, 0).expect("the face's one link");
        row.links = links;
        row
    }

    /// The facts of a face whose link's session stands.
    fn facts() -> UpFacts {
        UpFacts {
            peer: None,
            whatami: None,
            #[cfg(any(wz_interest_answer, feature = "listen"))]
            peer_hat: None,
            #[cfg(feature = "queryable")]
            generation: 0,
            ended: false,
        }
    }

    /// The place of a face that came up with `row`.
    fn came_up(row: FaceLinkRow) -> FaceTold {
        let mut told = FaceTold::new();
        told.came_up(Some(row));
        told
    }

    /// A plane of the faces made in a box of its own, where it stays: what stamps the changes.
    fn plane() -> alloc::boxed::Box<FacePlane> {
        let mut place = alloc::boxed::Box::<FacePlane>::new_uninit();
        // SAFETY: the box's place is valid for writes of a plane and aligned for it, and the
        // plane stays there until the box drops it; `init_at` writes a whole plane.
        unsafe {
            FacePlane::init_at(core::ptr::NonNull::from(&mut *place).cast::<FacePlane>());
            place.assume_init()
        }
    }

    /// A change as it is told: its kind and the zid of the row it is told by.
    fn told_by(
        change: Option<(FaceEventKind, Option<FaceLinkRow>)>,
    ) -> Option<(FaceEventKind, Option<[u8; 16]>)> {
        change.map(|(kind, row)| (kind, row.map(|row| row.zid)))
    }

    /// A face whose row names its link stands with that row while its facts stand; the row of a
    /// face alone, which names no link, and no row at all stand for nothing. Turned red by a
    /// standing row that keeps the row of a face alone, which `face_link_at` would hand out as a
    /// link with no ends, or one read while the face's facts do not stand.
    #[test]
    fn only_a_row_that_names_its_link_stands() {
        let up = facts();
        let told = came_up(row(7, 1));
        assert_eq!(
            told.standing_row(Some(&up)).map(|row| row.zid),
            Some([7; 16])
        );
        assert!(told.standing_row(None).is_none(), "its facts do not stand");
        let alone = came_up(row(7, 0));
        assert!(alone.standing_row(Some(&up)).is_none(), "a face alone");
        assert_eq!(
            alone
                .snapshot(Some(&up), &LinkFacts::default())
                .map(|face| face.links.len()),
            Some(0),
            "a face alone stands with no link, as its snapshot read off the link did"
        );
        let none = FaceTold::new();
        assert!(none.standing_row(Some(&up)).is_none(), "a half-open face");
        assert!(
            none.snapshot(Some(&up), &LinkFacts::default()).is_none(),
            "a half-open face"
        );
    }

    /// The snapshot of a face read from its place carries what its link says beyond its row: the
    /// band and the class its QoS extension negotiated, the name on the peer's certificate and
    /// the NICs. Turned red by a snapshot built from the row alone (`LinkSnapshot::of_row`),
    /// which reads each of them as not known, or one read while the face's facts do not stand.
    #[test]
    fn a_snapshot_from_the_facts_keeps_what_the_link_said_beyond_its_row() {
        let said = LinkFacts {
            interfaces: Some(alloc::vec![String::from("eth0")]),
            cert_common_name: Some(String::from("router.example")),
            priorities: Some((2, 5)),
            reliable: Some(false),
        };
        let told = came_up(row(3, 1));
        assert!(
            told.snapshot(None, &said).is_none(),
            "its facts do not stand"
        );
        let face = told
            .snapshot(Some(&facts()), &said)
            .expect("a face that stands");
        assert_eq!(face.zid, [3; 16]);
        assert!(face.is_qos);
        let links = face.links.as_slice();
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].priorities, said.priorities);
        assert_eq!(links[0].reliable, said.reliable);
        assert_eq!(links[0].cert_common_name, said.cert_common_name);
        assert_eq!(links[0].interfaces, said.interfaces);
        assert_eq!(links[0].dst, "tls/b:2");
        assert_eq!(links[0].mtu, 512);
    }

    /// A face's departure is told by the row it came up with, which its place keeps past the loss
    /// while the departure is untold and reads as announced by meanwhile; once the departure is
    /// told, nothing of the face is kept. Turned red by a loss that lets the row go with the
    /// facts, or an arrival that takes the row out of the place: the departure is then told by no
    /// row.
    #[test]
    fn a_departure_is_told_by_the_row_the_face_came_up_with() {
        let plane = plane();
        let mut told = came_up(row(1, 1));
        plane.came(told.untold());
        assert_eq!(
            told_by(told.take_first()),
            Some((FaceEventKind::Up, Some([1; 16])))
        );
        assert!(
            told.lost(true),
            "a loss a watcher hears holds its departure"
        );
        plane.went(told.untold());
        assert!(told.owes_departure());
        assert!(
            told.standing_row(None).is_none(),
            "the face no longer stands"
        );
        assert_eq!(
            told.announced_row(None).map(|row| row.zid),
            Some([1; 16]),
            "announced as it went"
        );
        assert_eq!(
            told_by(told.take_first()),
            Some((FaceEventKind::Down, Some([1; 16])))
        );
        assert!(!told.owes_departure());
        assert!(
            told.announced_row(Some(&facts())).is_none(),
            "nothing of the face is kept once its departure is told"
        );
        assert!(told.take_first().is_none());
    }

    /// An arrival and a departure untold together are told in that order, each by the one row the
    /// face came up with, and a history reads the face as never announced meanwhile. Turned red by
    /// an arrival that takes the row out of the place (the departure told by no row).
    #[test]
    fn an_arrival_and_a_departure_untold_together_are_told_by_one_row() {
        let plane = plane();
        let mut told = came_up(row(2, 1));
        plane.came(told.untold());
        assert!(told.lost(true));
        plane.went(told.untold());
        assert!(
            told.announced_row(Some(&facts())).is_none(),
            "its arrival was not announced"
        );
        assert_eq!(
            told_by(told.take_first()),
            Some((FaceEventKind::Up, Some([2; 16])))
        );
        assert_eq!(
            told_by(told.take_first()),
            Some((FaceEventKind::Down, Some([2; 16])))
        );
        assert!(told.take_first().is_none());
    }

    /// A loss no watcher hears holds no departure and lets the row go, so an arrival still untold
    /// is told by no row; a face that never came up has no departure to hold. Turned red by a loss
    /// that keeps the row with no departure to tell, or holds a departure with no row.
    #[test]
    fn a_loss_no_watcher_hears_lets_the_row_go() {
        let plane = plane();
        let mut told = came_up(row(3, 1));
        plane.came(told.untold());
        assert!(!told.lost(false));
        assert!(!told.owes_departure());
        assert_eq!(told_by(told.take_first()), Some((FaceEventKind::Up, None)));
        let mut half_open = FaceTold::new();
        assert!(!half_open.lost(true), "a face that never came up");
    }

    /// A departed place is spent once its departure is told, and not before. Turned red by a
    /// place spent with its departure untold, which would be let go of and its departure lost.
    #[test]
    fn a_departed_place_is_spent_once_its_departure_is_told() {
        let plane = plane();
        let mut told = came_up(row(4, 1));
        assert!(told.lost(true));
        plane.went(told.untold());
        told.departed = true;
        assert!(!told.is_spent(), "its departure is untold");
        assert!(told.take_first().is_some());
        assert!(told.is_spent());
    }
}
