// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! What a subscriber's machine, held by its engine as a column of the subscriber's row, hands on
//! once the session's lock is let go ([`ColumnOut`]): a record the machine holds, handed to the
//! subscriber's callback where it lies; a hole, told to its miss listeners; a get it asks; a
//! source's periodic job to start or stop. The
//! session's round keeps each as a record of no bytes, so what the machine hands on keeps one order
//! with the samples of the round (`crate::round`).

use crate::entity_global_id::EntityGlobalId;

/// Where a get a subscriber's machine asks is asked.
#[derive(Clone, Copy, Debug)]
pub enum AskOn {
    /// The subscriber's history: every cache of its key.
    History,
    /// One source's cache.
    Source(EntityGlobalId),
    /// A key the machine keeps as a record of its span, at this place, a liveliness token's own:
    /// kept until the get is asked.
    Key(usize),
}

/// The sequence numbers a recovery get asks for, `_sn=<from>..<to>`, either end left open: a
/// source nothing was delivered of yet is asked from no first number, as zenoh and zenoh-pico ask
/// it (`_sn=..`), not from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SnRange {
    // The two ends and which of them stand, rather than two `Option<u32>`: an `Option` of this
    // then takes its niche from `ends` and is as large as the pair of numbers alone.
    from: u32,
    to: u32,
    ends: SnEnds,
}

/// Which ends of an [`SnRange`] stand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SnEnds {
    Neither,
    From,
    To,
    Both,
}

impl SnRange {
    /// From `from` to `to`, each end open when `None`.
    pub const fn new(from: Option<u32>, to: Option<u32>) -> Self {
        let (ends, from, to) = match (from, to) {
            (None, None) => (SnEnds::Neither, 0, 0),
            (Some(from), None) => (SnEnds::From, from, 0),
            (None, Some(to)) => (SnEnds::To, 0, to),
            (Some(from), Some(to)) => (SnEnds::Both, from, to),
        };
        Self { from, to, ends }
    }

    /// The first number asked for; `None` for no first.
    pub const fn from(self) -> Option<u32> {
        match self.ends {
            SnEnds::From | SnEnds::Both => Some(self.from),
            SnEnds::Neither | SnEnds::To => None,
        }
    }

    /// The last number asked for; `None` for no last.
    pub const fn to(self) -> Option<u32> {
        match self.ends {
            SnEnds::To | SnEnds::Both => Some(self.to),
            SnEnds::Neither | SnEnds::From => None,
        }
    }
}

/// A get a subscriber's machine asks: where, the range of sequence numbers it asks for (none for a
/// history get), and the tag its replies and its end are walked with.
#[derive(Clone, Copy, Debug)]
pub struct Ask {
    /// The tag the get's replies and its end carry back.
    pub tag: u64,
    /// Where it is asked.
    pub on: AskOn,
    /// The sequence numbers asked for; `None` for a history get.
    pub range: Option<SnRange>,
}

/// One thing a subscriber's machine hands on after the session's lock, in the order it staged it.
#[derive(Clone, Copy, Debug)]
pub enum ColumnOut {
    /// The record the machine holds at this place of its span, handed to the subscriber's
    /// callback where it lies: the machine keeps it until it is handed.
    Held(usize),
    /// A hole: `nb` samples of `source` were lost.
    Miss {
        /// The publisher.
        source: EntityGlobalId,
        /// How many.
        nb: u32,
    },
    /// A get to ask.
    Ask(Ask),
    /// A periodic job of one of the machine's sources to start or stop: a job is started and
    /// stopped on the engine, which only a call made outside its lock may do.
    Job(JobOut),
}

/// A periodic job of one source of a subscriber's machine, named by the source's tag, which the
/// machine reads its row by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobOut {
    /// Start the source's job.
    Start(u64),
    /// Stop it: the source was let go of.
    Stop(u64),
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each end reads back as it was given, open or not, and an `Option` of a range is no larger
    /// than the two numbers. Turned red by an end that reads back as another, or a range that grew.
    #[test]
    fn a_range_reads_back_its_two_ends() {
        for from in [None, Some(0), Some(7), Some(u32::MAX)] {
            for to in [None, Some(0), Some(9), Some(u32::MAX)] {
                let range = SnRange::new(from, to);
                assert_eq!((range.from(), range.to()), (from, to));
            }
        }
        assert_eq!(
            core::mem::size_of::<Option<SnRange>>(),
            core::mem::size_of::<(u32, u32, u32)>()
        );
    }
}
