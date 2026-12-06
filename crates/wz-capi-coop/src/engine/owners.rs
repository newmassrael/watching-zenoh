// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The faces the read team's threads own (`read-team`): each thread of the team past the first
//! owns a share of the session's faces, given to it as each face's link is up and taken from it
//! only as the face goes, and waits on them alone in a readiness set of its own, registered once
//! (`LinkWaits::ready_set`: `epoll` on Linux, the events of its sockets on Windows). It steps each
//! face its wait found ready with nothing of the session held, as upstream's runtime runs the
//! receive task of each link on a thread of its runtime
//! (`io/zenoh-transport/src/unicast/universal/link.rs` @ `async fn rx_task(`), so a message
//! costs one wait and one read, and no wait is gathered, no seat passed and no face lent and given
//! back for it. The team's first thread sits
//! in the reader's seat and waits on what no thread owns: the ports, the faces whose links are not
//! up yet or whose owner gave them back, the groups and the session's own entry and timers.
//!
//! What is here is the record of who owns what, read with no lock: the owner of each row and how
//! many faces each thread owns. The sets themselves are the read task's (`ReadTask::Own`): a face
//! is given under its lock, so none is given to a thread of a run that is over. A row's owner is
//! written with the run of read tasks it was given in, so what a run that is over still owns is
//! told from a later run's faces, which a start beside the stop may give out already.

use core::num::NonZeroUsize;
use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use crate::arena::MAX_FACE_SETS;

/// The most threads of a team that own faces: a bound on the threads one session starts, however
/// many CPUs the host has.
pub(crate) const MOST_OWNERS: usize = 16;

/// The owner a row has where no thread owns it.
const NOBODY: u32 = u32::MAX;

/// The bits of a row's owner that name the owner's place; the run it was given in is above them.
const PLACE_BITS: u32 = 8;

// An owner's place is written in the low byte, so no owner is the mark of none.
const _: () = assert!(MOST_OWNERS < (1 << PLACE_BITS) - 1);

/// The owner `member` of the run `run` as a row writes it: the run's low bits above the place,
/// as many as tell a run from the ones beside it.
fn mark(member: usize, run: usize) -> Option<u32> {
    let place = u32::try_from(member)
        .ok()
        .filter(|_| member < MOST_OWNERS)?;
    // Only the run's low bits: the runs a row's owner is read across are next to each other.
    let run = u32::try_from(run % (1 << (u32::BITS - PLACE_BITS))).ok()?;
    Some((run << PLACE_BITS) | place)
}

/// The place of the owner a row's mark names.
fn place(mark: u32) -> usize {
    let [low, ..] = mark.to_le_bytes();
    usize::from(low)
}

/// Who owns each face of the session (`owners`).
pub(crate) struct Owners {
    /// The owner of each row of the face table and the run it was given in (`mark`),
    /// [`NOBODY`] for none.
    of_row: [AtomicU32; MAX_FACE_SETS],
    /// How many faces each owner holds.
    faces: [AtomicUsize; MOST_OWNERS],
    /// The faces given to each owner, counted: an owner that finds the count moved looks for its
    /// new faces.
    given: [AtomicUsize; MOST_OWNERS],
    /// The owners a start of the read task makes where the program named them, 0 where it named
    /// none (`Self::width`).
    named: AtomicUsize,
}

impl Owners {
    /// No face owned.
    pub(crate) fn new() -> Self {
        Self {
            of_row: core::array::from_fn(|_| AtomicU32::new(NOBODY)),
            faces: core::array::from_fn(|_| AtomicUsize::new(0)),
            given: core::array::from_fn(|_| AtomicUsize::new(0)),
            named: AtomicUsize::new(0),
        }
    }

    /// Name how many threads own faces from the next start of the read task on, `None` to leave
    /// it to the CPUs (`Self::width`).
    pub(crate) fn name(&self, owners: Option<NonZeroUsize>) {
        self.named
            .store(owners.map_or(0, NonZeroUsize::get), Ordering::Relaxed);
    }

    /// How many threads a start of the read task makes to own faces: as many as the program
    /// named, else one for each of the `cpus` CPUs the starting thread may run on, else, where the
    /// host tells none, the preset's `preset`, as upstream's runtime takes the worker count its
    /// configuration names and otherwise its default
    /// (`commons/zenoh-runtime/src/lib.rs` @ `#[param(worker_threads = 2)]`); at most one for each
    /// of the `faces` places of the face table, as a thread with no face to own waits for nothing,
    /// and at most [`MOST_OWNERS`]; at least one.
    pub(crate) fn width(&self, cpus: Option<usize>, faces: usize, preset: usize) -> usize {
        let wide = match self.named.load(Ordering::Relaxed) {
            0 => cpus.unwrap_or(preset),
            named => named,
        };
        wide.min(faces).min(MOST_OWNERS).max(1)
    }

    /// Of the owners `0..width`, the one holding the fewest faces, the first of those that hold
    /// as few: where a face goes next. `None` for no owner.
    pub(crate) fn least_held(&self, width: usize) -> Option<usize> {
        (0..width.min(MOST_OWNERS)).min_by_key(|&member| self.held(member))
    }

    /// How many faces `member` holds.
    pub(crate) fn held(&self, member: usize) -> usize {
        self.faces
            .get(member)
            .map_or(0, |faces| faces.load(Ordering::Relaxed))
    }

    /// Give the face of row `at` to `member` of the run `run`, whose set holds its link already.
    /// Released after the set's hold, so an owner that reads the row as its own finds the link in
    /// its set.
    pub(crate) fn give(&self, at: usize, member: usize, run: usize) {
        let (Some(row), Some(faces), Some(given), Some(mark)) = (
            self.of_row.get(at),
            self.faces.get(member),
            self.given.get(member),
            mark(member, run),
        ) else {
            return;
        };
        faces.fetch_add(1, Ordering::Relaxed);
        row.store(mark, Ordering::Release);
        given.fetch_add(1, Ordering::Release);
    }

    /// The count of the faces given to `member` so far (`Self::give`).
    pub(crate) fn given(&self, member: usize) -> usize {
        self.given
            .get(member)
            .map_or(0, |given| given.load(Ordering::Acquire))
    }

    /// The place of the owner of row `at`, of whichever run, where a thread owns it.
    pub(crate) fn owner_of(&self, at: usize) -> Option<usize> {
        let mark = self.of_row.get(at)?.load(Ordering::Acquire);
        (mark != NOBODY).then(|| place(mark))
    }

    /// The rows `member` of the run `run` owns, from the first.
    pub(crate) fn rows_of(&self, member: usize, run: usize) -> impl Iterator<Item = usize> + '_ {
        let mine = mark(member, run);
        (0..MAX_FACE_SETS).filter(move |&at| {
            mine.is_some() && self.of_row.get(at).map(|row| row.load(Ordering::Acquire)) == mine
        })
    }

    /// Row `at`, where a thread of the run `run` owns it, is no longer owned: its owner let go of
    /// it, or the run ended. Whether it was owned so; a row another run owns is left to it.
    pub(crate) fn release(&self, at: usize, run: usize) -> bool {
        let Some(row) = self.of_row.get(at) else {
            return false;
        };
        let freed = row.fetch_update(Ordering::AcqRel, Ordering::Acquire, |mark| {
            (mark != NOBODY && Some(mark) == self::mark(place(mark), run)).then_some(NOBODY)
        });
        let Ok(mark) = freed else {
            return false;
        };
        if let Some(faces) = self.faces.get(place(mark)) {
            faces.fetch_sub(1, Ordering::Relaxed);
        }
        true
    }
}

#[cfg(all(test, feature = "std"))]
mod tests {
    extern crate std;

    use std::vec::Vec;

    use core::num::NonZeroUsize;

    use super::{Owners, MOST_OWNERS};
    use crate::arena::MAX_FACE_SETS;

    /// The run of read tasks the faces are given in.
    const RUN: usize = 3;

    /// Each face goes to the owner holding the fewest, so faces as many as the owners are one each,
    /// and a face let go of makes room on its owner. CONTROL: no owner takes none. Turned red by a
    /// share that piles faces on the first owner, or a release that leaves the count where it was.
    #[test]
    fn each_face_goes_to_the_owner_holding_the_fewest() {
        let owners = Owners::new();
        assert_eq!(
            owners.least_held(0),
            None,
            "CONTROL: no owner, no face given"
        );
        for at in 0..3 {
            let member = owners.least_held(3).expect("three owners");
            owners.give(at, member, RUN);
        }
        assert_eq!(
            (0..3).map(|member| owners.held(member)).collect::<Vec<_>>(),
            [1, 1, 1],
            "one face each"
        );
        assert_eq!(owners.owner_of(0), Some(0));
        assert_eq!(owners.owner_of(2), Some(2));
        assert!(owners.release(1, RUN));
        assert_eq!(
            owners.least_held(3),
            Some(1),
            "the owner that let go of its face"
        );
        assert_eq!(owners.owner_of(1), None);
        assert!(!owners.release(1, RUN), "released once");
        assert_eq!(owners.held(1), 0);
    }

    /// An owner reads the faces given to it by the count of its gifts and finds them by their rows;
    /// another owner's rows are not its. CONTROL: no gift, no row. Turned red by a gift that moves
    /// no count, which leaves the owner deaf to its new face, or rows read across owners.
    #[test]
    fn an_owner_finds_the_rows_given_to_it() {
        let owners = Owners::new();
        assert_eq!(owners.given(1), 0);
        assert_eq!(owners.rows_of(1, RUN).count(), 0, "CONTROL: nothing given");
        let last = MAX_FACE_SETS - 1;
        owners.give(last, 1, RUN);
        owners.give(0, 0, RUN);
        owners.give(4, 1, RUN);
        assert_eq!(owners.given(1), 2, "two gifts to the second owner");
        assert_eq!(owners.rows_of(1, RUN).collect::<Vec<_>>(), [4, last]);
        assert_eq!(owners.rows_of(0, RUN).collect::<Vec<_>>(), [0]);
    }

    /// A row or an owner past the record is never written. Turned red by a give that marks a row
    /// past the table or counts a face for an owner past the bound.
    #[test]
    fn a_row_or_an_owner_past_the_record_is_not_given() {
        let owners = Owners::new();
        owners.give(MAX_FACE_SETS, 0, RUN);
        owners.give(0, MOST_OWNERS, RUN);
        assert_eq!(owners.held(0), 0, "no row past the table");
        assert_eq!(owners.owner_of(0), None, "no owner past the bound");
        assert_eq!(owners.held(MOST_OWNERS), 0);
        assert!(!owners.release(MAX_FACE_SETS, RUN));
    }

    /// A row a run that is over still owns is told from a later run's: the later run's owner in
    /// the same place finds none of the earlier rows its own and cannot release them, and the
    /// earlier run's sweep leaves the later run's rows owned. CONTROL: the earlier run's rows are
    /// its own. Turned red by a mark that names the place alone, which lets a stop's sweep take the
    /// faces a start beside it gave out.
    #[test]
    fn a_row_of_a_run_that_is_over_is_told_from_a_later_runs() {
        let owners = Owners::new();
        owners.give(2, 0, RUN);
        assert_eq!(
            owners.rows_of(0, RUN).collect::<Vec<_>>(),
            [2],
            "CONTROL: the run's own row"
        );
        owners.give(5, 0, RUN + 1);
        assert_eq!(owners.rows_of(0, RUN + 1).collect::<Vec<_>>(), [5]);
        assert!(!owners.release(2, RUN + 1), "not the later run's row");
        assert_eq!(owners.held(0), 2);
        assert!(owners.release(2, RUN));
        assert!(!owners.release(5, RUN), "the later run's row stays owned");
        assert_eq!(owners.owner_of(5), Some(0));
        assert_eq!(owners.held(0), 1);
        let wrapped = RUN + (1 << 24);
        owners.give(7, 1, wrapped);
        assert_eq!(owners.owner_of(7), Some(1), "a run past the bits wraps");
        assert!(owners.release(7, RUN));
    }

    /// A team is as wide as the CPUs its starting thread may run on, the preset's count where the
    /// host tells none, and a named count wherever one is named; at most one thread for each place
    /// of the face table and [`MOST_OWNERS`], at least one. CONTROL: nothing named, a host of
    /// four CPUs and room for eight faces makes four. Turned red by a width read off the preset
    /// alone, a named count the start does not read, or a bound left out.
    #[test]
    fn a_team_is_as_wide_as_its_cpus_one_thread_a_face_at_most() {
        let owners = Owners::new();
        assert_eq!(owners.width(Some(4), 8, 2), 4, "CONTROL: one thread a CPU");
        assert_eq!(
            owners.width(None, 8, 2),
            2,
            "the preset's count where no CPU is told"
        );
        assert_eq!(
            owners.width(Some(64), 64, 2),
            MOST_OWNERS,
            "at most the bound"
        );
        assert_eq!(owners.width(Some(4), 3, 2), 3, "at most one a face");
        assert_eq!(owners.width(Some(4), 0, 2), 1, "at least one");
        owners.name(NonZeroUsize::new(2));
        assert_eq!(owners.width(Some(4), 8, 2), 2, "the named count");
        owners.name(NonZeroUsize::new(40));
        assert_eq!(
            owners.width(Some(4), 64, 2),
            MOST_OWNERS,
            "a named count past the bound"
        );
        assert_eq!(
            owners.width(Some(4), 5, 2),
            5,
            "a named count past the faces"
        );
        owners.name(None);
        assert_eq!(
            owners.width(Some(4), 8, 2),
            4,
            "the CPUs again once the name is let go"
        );
    }
}
