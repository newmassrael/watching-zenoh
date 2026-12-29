// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The publications a peer heard of late, and by which link first, by which it knows one that comes to
//! it again by another link.
//!
//! While a peer hands what crosses its region over to a new gateway
//! ([`gateway_handover`](crate::gateway_handover)), an older one and the new one both carry what the
//! peer is sent. Nothing orders what two links carry, so what is not to be lost is carried at least
//! once, and the peer drops what it knows. Upstream has no such body: its peer hears a publication
//! twice, or not at all, in that time.
//!
//! The peer keeps what it sends among them ([`OWN`]): an older gateway that has not read yet that the
//! peer holds a new one carries back to it what it sent by the new one.
//!
//! What is dropped came by another link than it came by first. One that comes again by the same link is
//! its publisher's to send twice. A publication is known by its name
//! ([`MessageName`](wz_session_core::message_name::MessageName)), its key and its kind; one
//! with no name is never dropped, nor is one whose first copy [`HEARD`] other names came after.

use core::hash::BuildHasher;
use core::ops::DerefMut;

use wz_session_core::message_name::MessageName;
use wz_session_core::table_hasher::TableHasher;

/// The most names of publications a peer knows again.
pub const HEARD: usize = 256;

/// The link what the peer itself sends is kept under: none of its links, the one its own face is
/// named by.
pub const OWN: u64 = crate::face::ReservedFace::Local.id().0;

/// A name of a publication heard, and where the chain of the names of one hash begins.
#[derive(Clone, Copy, Debug, Default)]
pub struct HeardCell {
    /// The time of the timestamp, or the entity and the number of the source.
    number: u64,
    /// The hash of the rest of the name, the key and the kind, but for [`STAMPED`].
    hash: u64,
    /// The link the publication came by first.
    link: u64,
    /// The name heard before it whose hash falls on the same chain, 0 for none.
    before: u32,
    /// The last name heard whose hash falls on this cell's chain, 0 for none.
    last: u32,
}

/// The bit of a cell's hash that says the publication carried a timestamp as it was heard first.
const STAMPED: u64 = 1 << 63;

/// The ring of the publications heard, over cells its holder reserved once.
pub struct HeardAgain<C> {
    cells: C,
    /// The number of the last name heard, from 1; 0 names none.
    heard: u32,
    /// Its seeds are no secret: publications that share a hash cost a walk of the ring at most, and a
    /// node that makes one of another's number and hash could as well send its very name.
    hasher: TableHasher,
}

impl<C: DerefMut<Target = [HeardCell]>> HeardAgain<C> {
    /// A ring that heard nothing, over `cells`. One of no cells knows nothing again.
    pub fn over(cells: C) -> Self {
        Self {
            cells,
            heard: 0,
            hasher: TableHasher::from_seeds(0, 0),
        }
    }

    /// The publication of the key `keyexpr` named `name`, a Put or else a Del, came by `link`: whether
    /// it is one that came by another link first. One that is not known is from now on.
    ///
    /// Two that carry a timestamp are one where the timestamps are. Where a copy carries none, as one
    /// that came past no router that stamps, they are one where their source and payload are.
    pub fn again(&mut self, link: u64, keyexpr: &str, put: bool, name: MessageName<'_>) -> bool {
        let stamp = name.stamp.map(|(time, clock)| {
            let hash = self.hasher.hash_one((keyexpr, put, true, clock));
            (time, hash | STAMPED)
        });
        if let Some(first) = stamp.and_then(|(time, hash)| self.first(time, hash)) {
            return first.link != link;
        }
        let source = name.source.map(|(source, payload)| {
            let number = (u64::from(source.eid()) << 32) | u64::from(source.sn());
            let rest = (keyexpr, put, false, source.zid(), payload);
            let stamped = if stamp.is_some() { STAMPED } else { 0 };
            (number, (self.hasher.hash_one(rest) & !STAMPED) | stamped)
        });
        let first = source.and_then(|(number, hash)| self.first(number, hash));
        // Both were stamped, and not alike.
        let another = |first: &HeardCell| stamp.is_some() && first.hash & STAMPED != 0;
        if let Some(first) = first.filter(|first| !another(first)) {
            return first.link != link;
        }
        for (number, hash) in stamp.into_iter().chain(source) {
            self.keep(number, hash, link);
        }
        false
    }

    /// The name of `number` and `hash` as it was heard last, whether it was stamped or not.
    fn first(&self, number: u64, hash: u64) -> Option<HeardCell> {
        let (mut at, mut age) = (self.cells.get(self.chain(hash))?.last, 0);
        while let Some((cell, of)) = self.held(at, age) {
            if cell.number == number && (cell.hash ^ hash) & !STAMPED == 0 {
                return Some(*cell);
            }
            (at, age) = (cell.before, of);
        }
        None
    }

    /// Keep the name of `number` and `hash`, of a publication that came by `link`, in the place of the
    /// oldest one.
    fn keep(&mut self, number: u64, hash: u64, link: u64) {
        let chain = self.chain(hash);
        let Some(before) = self.cells.get(chain).map(|cell| cell.last) else {
            return;
        };
        self.heard = self.heard.checked_add(1).unwrap_or(1);
        let place = self.at(u64::from(self.heard));
        if let Some(cell) = self.cells.get_mut(place) {
            *cell = HeardCell {
                number,
                hash,
                link,
                before,
                last: cell.last,
            };
        }
        if let Some(cell) = self.cells.get_mut(chain) {
            cell.last = self.heard;
        }
    }

    /// The cell the chain of the names of `hash` begins at.
    fn chain(&self, hash: u64) -> usize {
        self.at(hash & !STAMPED)
    }

    /// The cell `number` falls on.
    fn at(&self, number: u64) -> usize {
        (number % self.cells.len().max(1) as u64) as usize
    }

    /// The publication heard as `number` with its age, from 1 for the last one, where the ring holds it
    /// still and it is older than `age`: a chain is walked from its last publication back, and ends at
    /// one whose cell another took.
    fn held(&self, number: u32, age: u32) -> Option<(&HeardCell, u32)> {
        let of = self.heard.checked_sub(number)?.checked_add(1)?;
        (number != 0 && of > age && of as usize <= self.cells.len())
            .then(|| self.cells.get(self.at(u64::from(number))))
            .flatten()
            .map(|cell| (cell, of))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use alloc::vec::Vec;
    use wz_session_core::source_info::SourceInfo;

    fn ring(cells: usize) -> HeardAgain<Vec<HeardCell>> {
        HeardAgain::over(vec![HeardCell::default(); cells])
    }

    fn at(time: u64) -> MessageName<'static> {
        MessageName {
            stamp: Some((time, &[1])),
            source: None,
        }
    }

    /// One that comes by another link than first is known, however often, and one that comes again by
    /// the first link is not. Turned red by a drop of what its publisher sent twice.
    #[test]
    fn a_publication_is_known_by_another_link_than_its_first() {
        let mut ring = ring(HEARD);
        assert!(!ring.again(1, "a", true, at(7)));
        assert!(ring.again(2, "a", true, at(7)));
        assert!(!ring.again(1, "a", true, at(7)));
        assert!(ring.again(2, "a", true, at(7)) && ring.again(3, "a", true, at(7)));
    }

    /// What the peer sent is known by any link, and is its own to send twice. Turned red by a peer's
    /// own link that is one of its links.
    #[test]
    fn what_the_peer_sent_is_known_when_it_comes_back() {
        let mut ring = ring(HEARD);
        assert!(!ring.again(OWN, "a", true, at(7)));
        assert!(!ring.again(OWN, "a", true, at(7)));
        assert!(ring.again(1, "a", true, at(7)) && ring.again(2, "a", true, at(7)));
    }

    /// Another key, kind, time or clock is another publication, and a number a source gave is no time.
    /// Turned red by a name with a part left out.
    #[test]
    fn a_publication_of_another_name_is_not_known() {
        let mut ring = ring(HEARD);
        assert!(!ring.again(1, "a", true, at(7)));
        let source = SourceInfo::new(&[1], 0, 7);
        let numbered = MessageName {
            stamp: None,
            source: Some((source.view(), b"")),
        };
        let clock = MessageName {
            stamp: Some((7, &[2])),
            source: None,
        };
        assert!(!ring.again(2, "b", true, at(7)));
        assert!(!ring.again(2, "a", false, at(7)));
        assert!(!ring.again(2, "a", true, at(8)));
        assert!(!ring.again(2, "a", true, clock));
        assert!(!ring.again(2, "a", true, numbered));
        assert!(ring.again(1, "b", true, at(7)), "CONTROL: each was kept");
    }

    /// One with no timestamp is known by the number its source gave it with its payload. Turned red by a
    /// drop of a publication that carries another payload under the number of one before it.
    #[test]
    fn a_numbered_publication_is_known_by_its_number_and_its_payload() {
        let mut ring = ring(HEARD);
        let source = SourceInfo::new(&[1, 2], 3, 4);
        let named = |payload| MessageName {
            stamp: None,
            source: Some((source.view(), payload)),
        };
        assert!(!ring.again(1, "a", true, named(b"x")));
        assert!(!ring.again(2, "a", true, named(b"y")));
        assert!(ring.again(2, "a", true, named(b"x")));
    }

    /// A copy a router stamped is known by the source of one that came before it unstamped, and the
    /// other way round, while two stamps that differ are of two publications whatever number their
    /// source gave them. Turned red by a name read by its timestamp alone, or by a source that two
    /// stamps do not tell apart.
    #[test]
    fn a_copy_stamped_on_its_way_is_known_by_its_source() {
        let source = SourceInfo::new(&[1, 2], 3, 4);
        let named = |stamp: Option<u64>| MessageName {
            stamp: stamp.map(|time| (time, &[9][..])),
            source: Some((source.view(), b"x")),
        };
        for (first, second) in [(None, Some(5)), (Some(5), None)] {
            let mut ring = ring(HEARD);
            assert!(!ring.again(1, "a", true, named(first)));
            assert!(ring.again(2, "a", true, named(second)));
            assert!(!ring.again(1, "a", true, named(second)));
        }
        let mut ring = ring(HEARD);
        assert!(!ring.again(1, "a", true, named(Some(5))));
        assert!(!ring.again(2, "a", true, named(Some(6))));
        assert!(ring.again(3, "a", true, named(Some(5))));
        assert!(ring.again(3, "a", true, named(Some(6))));
    }

    /// The ring knows as many as it has cells and no more, so what it forgot is heard twice, whether
    /// the publications lie on one chain or on many. Turned red by a chain walked past what the ring
    /// holds, or cut before.
    #[test]
    fn the_ring_knows_the_last_ones_alone() {
        for cells in [1, 4, HEARD] {
            let mut ring = ring(cells);
            let last = 3 * cells as u64;
            for time in 1..=last {
                assert!(!ring.again(1, "a", true, at(time)));
            }
            let first = last - cells as u64 + 1;
            for time in first..=last {
                assert!(ring.again(2, "a", true, at(time)), "{time} of {last}");
            }
            assert!(!ring.again(2, "a", true, at(first - 1)));
        }
        assert!(!ring(0).again(1, "a", true, at(1)));
    }

    /// The count of the publications goes round and what was heard before is forgotten. Turned red by
    /// one known by a number that another has.
    #[test]
    fn the_count_goes_round() {
        let mut ring = ring(4);
        assert!(!ring.again(1, "a", true, at(1)));
        ring.heard = u32::MAX;
        assert!(!ring.again(1, "a", true, at(2)));
        assert_eq!(ring.heard, 1);
        assert!(ring.again(2, "a", true, at(2)));
        assert!(!ring.again(2, "a", true, at(1)));
    }
}
