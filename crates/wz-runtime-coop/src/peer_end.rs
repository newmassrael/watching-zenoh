// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Who reads a closing link's peer to its end, and which of two threads that reach the end of it
//! says why the link closed (`docs/design/windows-receive-owner.md`, sections 3 and 4).
//!
//! The peer is read by whoever sits in the session's reader seat. A close leaves the peer's end to
//! the reader it may find there **before** it tries the seat, and a reader looks at what was left
//! **after** it stood up: so either the close finds the seat free, or the reader finds what was
//! left. A close that sits down takes it back.

use crate::atomic::{AtomicU8, Ordering};

/// Nothing is left to a reader: no close began, or the close reads the peer itself.
const KEPT: u8 = 0;
/// The close left the peer's end to the session's reader.
const LEFT: u8 = 1;
/// The reader read the peer to its end, or for as long as it was given.
const READ: u8 = 2;
/// The link's due passed with the reader away: nobody reads the peer.
const EXPIRED: u8 = 3;

/// What became of the end of a closing link's peer.
pub(crate) struct PeerEnd(AtomicU8);

impl PeerEnd {
    pub(crate) fn new() -> Self {
        Self(AtomicU8::new(KEPT))
    }

    /// The close leaves the peer's end to a reader, before it tries the seat.
    pub(crate) fn leave(&self) {
        self.0.store(LEFT, Ordering::SeqCst);
    }

    /// Whether it is left to a reader and nobody ended it since, as a reader asks once it stood up
    /// and again once it sat down to read.
    pub(crate) fn left(&self) -> bool {
        self.0.load(Ordering::SeqCst) == LEFT
    }

    /// The close sat down after all: whether the peer is the close's to read. `false` where a
    /// reader read it before.
    pub(crate) fn take_back(&self) -> bool {
        self.ends_as(KEPT)
    }

    /// The reader is done with the peer: whether the reader says why the link closed. `false` where
    /// the due passed as it read.
    pub(crate) fn read_out(&self) -> bool {
        self.ends_as(READ)
    }

    /// The link's due passed: whether the close says why the link closed. `false` where the reader
    /// was done before it.
    pub(crate) fn expire(&self) -> bool {
        self.ends_as(EXPIRED)
    }

    /// Whether a reader is done with the peer, which a close that waits for it looks at.
    pub(crate) fn was_read(&self) -> bool {
        self.0.load(Ordering::SeqCst) == READ
    }

    fn ends_as(&self, end: u8) -> bool {
        self.0
            .compare_exchange(LEFT, end, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Who {
        Close,
        Reader,
    }

    /// Where the closing thread is.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Close {
        Leaves,
        TriesSeat,
        TakesBack,
        Reads,
        StandsUp,
        Waits,
        Done,
    }

    /// Where the session's reader is; in a callback until it stands up.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Reader {
        InCallback,
        Looks,
        TriesSeat,
        SatDown,
        Reads,
        StandsUp,
        Done,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Step {
        Close,
        Due,
        Reader,
    }

    /// A close and a reader beside each other, one step of either at a time.
    struct Both {
        end: PeerEnd,
        seat: Option<Who>,
        close: Close,
        reader: Reader,
        /// Who said why the link closed.
        said: Vec<Who>,
        /// Whether the due passed before the reader was done.
        expired: bool,
    }

    impl Both {
        fn copy(&self) -> Self {
            Self {
                end: PeerEnd(AtomicU8::new(self.end.0.load(Ordering::SeqCst))),
                said: self.said.clone(),
                ..*self
            }
        }

        /// The peer is read by the one who sits in the seat.
        fn reads(&self, who: Who) {
            assert_eq!(self.seat, Some(who), "{who:?} reads out of the seat");
        }

        fn sits(&mut self, who: Who) -> bool {
            if self.seat.is_some() {
                return false;
            }
            self.seat = Some(who);
            true
        }

        fn close_steps(&mut self) -> bool {
            let at = self.close;
            self.close = match at {
                Close::Leaves => {
                    self.end.leave();
                    Close::TriesSeat
                }
                Close::TriesSeat if self.sits(Who::Close) => Close::TakesBack,
                Close::TriesSeat => Close::Waits,
                Close::TakesBack if self.end.take_back() => Close::Reads,
                Close::TakesBack => Close::StandsUp,
                Close::Reads => {
                    self.reads(Who::Close);
                    self.said.push(Who::Close);
                    Close::StandsUp
                }
                Close::StandsUp => {
                    self.seat = None;
                    Close::Done
                }
                Close::Waits if self.end.was_read() => Close::Done,
                Close::Waits | Close::Done => return false,
            };
            true
        }

        fn due_passes(&mut self) -> bool {
            if self.close != Close::Waits {
                return false;
            }
            if self.end.expire() {
                self.said.push(Who::Close);
                self.expired = true;
            }
            self.close = Close::Done;
            true
        }

        fn reader_steps(&mut self) -> bool {
            let at = self.reader;
            self.reader = match at {
                Reader::InCallback => {
                    self.seat = None;
                    Reader::Looks
                }
                Reader::Looks if self.end.left() => Reader::TriesSeat,
                Reader::Looks => Reader::Done,
                Reader::TriesSeat if self.sits(Who::Reader) => Reader::SatDown,
                // Whoever sits there now is the close, which takes the peer back.
                Reader::TriesSeat => Reader::Done,
                Reader::SatDown if self.end.left() => Reader::Reads,
                Reader::SatDown => Reader::StandsUp,
                Reader::Reads => {
                    self.reads(Who::Reader);
                    if self.end.read_out() {
                        self.said.push(Who::Reader);
                    }
                    Reader::StandsUp
                }
                Reader::StandsUp => {
                    self.seat = None;
                    Reader::Done
                }
                Reader::Done => return false,
            };
            true
        }

        fn make(&mut self, step: Step) -> bool {
            match step {
                Step::Close => self.close_steps(),
                Step::Due => self.due_passes(),
                Step::Reader => self.reader_steps(),
            }
        }

        fn walk(&self, made: &mut Vec<Step>, ends: &mut Vec<(Who, bool)>) {
            assert!(self.said.len() <= 1, "two causes after {made:?}");
            // The reader will not look again: a close still waiting for it would wait to its due
            // for a peer nobody reads.
            assert!(
                !(self.reader == Reader::Done && self.close == Close::Waits && self.end.left()),
                "the peer was left to nobody after {made:?}"
            );
            if self.close == Close::Done && self.reader == Reader::Done {
                let said = self.said.first().copied();
                let said = said.unwrap_or_else(|| panic!("no cause after {made:?}"));
                ends.push((said, self.expired));
                return;
            }
            for step in [Step::Close, Step::Due, Step::Reader] {
                let mut next = self.copy();
                if next.make(step) {
                    made.push(step);
                    next.walk(made, ends);
                    made.pop();
                }
            }
        }
    }

    fn both(seat: Option<Who>, reader: Reader) -> Both {
        Both {
            end: PeerEnd::new(),
            seat,
            close: Close::Leaves,
            reader,
            said: Vec::new(),
            expired: false,
        }
    }

    /// In every order of a close and a reader of another thread, the peer is read in the seat
    /// alone, it is never left to nobody, and one of the two says why the link closed. CONTROL:
    /// orders in which the close reads, the reader reads and the due passes are among them. Turned
    /// red by a close that tries the seat before it leaves the peer's end, by a reader that looks
    /// before it stood up, and by an end that is stored and not exchanged (`PeerEnd::ends_as`),
    /// which gives two causes.
    #[test]
    fn a_close_beside_a_reader_leaves_the_peer_to_one_of_them() {
        let mut ends = Vec::new();
        both(Some(Who::Reader), Reader::InCallback).walk(&mut Vec::new(), &mut ends);
        for end in [
            (Who::Close, false),
            (Who::Reader, false),
            (Who::Close, true),
        ] {
            assert!(ends.contains(&end), "CONTROL: no order ended as {end:?}");
        }
    }

    /// With nobody in the seat the close reads the peer itself, whatever else happens.
    #[test]
    fn a_close_with_nobody_in_the_seat_reads_the_peer_itself() {
        let mut ends = Vec::new();
        both(None, Reader::Done).walk(&mut Vec::new(), &mut ends);
        assert_eq!(ends, [(Who::Close, false)]);
    }

    /// A reader that does not come back holds the close to its due and no longer, and once it
    /// comes back it reads nothing and says nothing. CONTROL: the close waits while the reader is
    /// away. Turned red by a reader that reads whatever became of the peer's end.
    #[test]
    fn a_reader_that_comes_back_after_the_due_reads_nothing() {
        let mut both = both(Some(Who::Reader), Reader::InCallback);
        assert!(both.make(Step::Close), "the peer's end is left");
        assert!(both.make(Step::Close), "the seat is tried");
        assert_eq!(both.close, Close::Waits);
        assert!(!both.make(Step::Close), "CONTROL: the reader is away");
        assert!(both.make(Step::Due));
        assert_eq!(
            (both.close, both.said.as_slice()),
            (Close::Done, &[Who::Close][..])
        );
        while both.make(Step::Reader) {
            assert_ne!(both.reader, Reader::Reads, "read after the due");
        }
        assert_eq!(both.said, [Who::Close], "the late reader says nothing");
        assert_eq!(both.seat, None);
    }

    /// A close made in a callback of the reader's own thread leaves the peer to the read that
    /// callback runs in and waits for nothing: that read finds it left, and says why the link
    /// closed.
    #[test]
    fn a_close_in_the_readers_own_callback_leaves_the_peer_to_that_read() {
        let end = PeerEnd::new();
        assert!(!end.left(), "CONTROL: no close was made");
        end.leave();
        assert!(end.left(), "the read finds it as the callback returned");
        assert!(end.read_out());
        assert!(!end.expire(), "the due says nothing after it");
        assert!(!end.take_back());
    }
}
