// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! When a mark of a socket queues a packet on its completion port: never while one queued for it
//! is still to be read, so the marks of a socket that is read again and again before its port is
//! dequeued take one packet of the kernel's and not one a read.
//!
//! Two bits of the socket's slot and nothing of Win32, so a Linux build checks the rule. Each step
//! is made with the port's lock held.

use core::sync::atomic::{AtomicU8, Ordering};

/// A mark was made for the socket that no read has looked at since. A mark asks for the socket's
/// next read; one the port gives back after that read was made asks for nothing, so it readies
/// nothing, and a wait is not answered for a socket whose receive stands.
pub(crate) const MARKED: u8 = 4;
/// A mark's packet was queued on the socket's port and not read off it yet. A read that looks at
/// the socket answers the mark and leaves this, since the packet is on the port still: it tells of
/// the next mark made before it is read.
pub(crate) const QUEUED: u8 = 64;

/// Mark the socket: whether the caller is to queue its packet, which one already on its way makes
/// needless.
#[must_use]
pub(crate) fn ask(bits: &AtomicU8) -> bool {
    bits.fetch_or(MARKED | QUEUED, Ordering::Relaxed) & QUEUED == 0
}

/// The system refused the packet [`ask`] had its caller queue: the next mark queues one.
pub(crate) fn refused(bits: &AtomicU8) {
    bits.fetch_and(!QUEUED, Ordering::Relaxed);
}

/// A mark's packet was read off the socket's port: whether it asks for a read, no read having
/// looked at the socket since the last mark.
#[must_use]
pub(crate) fn taken(bits: &AtomicU8) -> bool {
    bits.fetch_and(!(MARKED | QUEUED), Ordering::Relaxed) & MARKED != 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    /// A socket's bits and where the packets of its marks are, in place of a completion port.
    #[derive(Default)]
    struct Marks {
        bits: AtomicU8,
        /// To be queued by a mark that was told to.
        posting: usize,
        queued: usize,
        /// Dequeued, and not yet told to the bits.
        dequeued: usize,
        /// A mark stands that no read looked at, no packet told of and the system did not refuse.
        unanswered: bool,
    }

    /// What the threads that mark, read and dequeue a socket do, each step as the port's lock and
    /// the calls of the system part them.
    #[derive(Debug, Clone, Copy)]
    enum Step {
        Mark,
        Post,
        Refuse,
        Look,
        Dequeue,
        Tell,
    }

    const STEPS: [Step; 6] = [
        Step::Mark,
        Step::Post,
        Step::Refuse,
        Step::Look,
        Step::Dequeue,
        Step::Tell,
    ];

    impl Marks {
        fn copy(&self) -> Self {
            Self {
                bits: AtomicU8::new(self.bits.load(Ordering::Relaxed)),
                ..*self
            }
        }

        fn look(&mut self) {
            self.bits.fetch_and(!MARKED, Ordering::Relaxed);
            self.unanswered = false;
        }

        fn mark(&mut self) {
            if ask(&self.bits) {
                self.posting += 1;
            }
            self.unanswered = true;
        }

        fn post(&mut self) {
            self.queued += core::mem::take(&mut self.posting);
        }

        /// Whether the packet dequeued asked for a read.
        fn tell(&mut self) -> bool {
            self.dequeued -= 1;
            self.unanswered = false;
            taken(&self.bits)
        }

        /// Make `step`: `false` where there is nothing to make it on.
        fn make(&mut self, step: Step) -> bool {
            match step {
                Step::Mark => self.mark(),
                Step::Post if self.posting > 0 => self.post(),
                Step::Refuse if self.posting > 0 => {
                    self.posting -= 1;
                    self.unanswered = false;
                    refused(&self.bits);
                }
                Step::Look => self.look(),
                Step::Dequeue if self.queued > 0 => {
                    self.queued -= 1;
                    self.dequeued += 1;
                }
                Step::Tell if self.dequeued > 0 => {
                    let asked = self.unanswered;
                    assert_eq!(self.tell(), asked, "a packet tells of the mark that stands");
                }
                _ => return false,
            }
            true
        }
    }

    /// The reads a closing link makes in one turn, each of which leaves input behind and marks its
    /// socket, queue one packet, which tells of the last of them; the mark after it is read queues
    /// the next. Turned red by a mark that queues a packet whatever is queued ([`ask`] answering
    /// `true`), which leaves one a read.
    #[test]
    fn reads_that_each_leave_input_queue_one_packet() {
        let mut marks = Marks::default();
        for turn in 0..3 {
            for _ in 0..256 {
                marks.look();
                marks.mark();
                marks.post();
                assert_eq!(
                    marks.queued, 1,
                    "turn {turn}: one packet however many reads"
                );
            }
            assert!(marks.make(Step::Dequeue));
            assert!(
                marks.tell(),
                "turn {turn}: the packet asks for the next read"
            );
            assert_eq!(marks.queued, 0, "turn {turn}: nothing is left behind it");
        }
    }

    /// In every order of the steps of marks, reads and dequeues, at most one packet is on its way,
    /// and one is while a mark no read answered stands: no wake is lost. Turned red by a read that
    /// takes the packet for gone (a look that clears [`QUEUED`]), which queues a second, and by a
    /// packet read that leaves [`QUEUED`] set, after which a mark queues none.
    #[test]
    fn no_order_of_marks_and_reads_loses_a_wake_or_queues_two() {
        fn walk(marks: &Marks, left: usize, made: &mut Vec<Step>) -> usize {
            let mut walked = 1;
            if left == 0 {
                return walked;
            }
            for step in STEPS {
                let mut next = marks.copy();
                if !next.make(step) {
                    continue;
                }
                made.push(step);
                let on_the_way = next.posting + next.queued + next.dequeued;
                assert!(on_the_way <= 1, "{on_the_way} packets after {made:?}");
                assert!(
                    !next.unanswered || on_the_way == 1,
                    "a mark with no packet to tell of it after {made:?}"
                );
                walked += walk(&next, left - 1, made);
                made.pop();
            }
            walked
        }
        let walked = walk(&Marks::default(), 9, &mut Vec::new());
        assert!(walked > 1_000, "CONTROL: {walked} orders were walked");
    }

    /// A packet the system refused leaves the next mark to queue one.
    #[test]
    fn a_mark_after_a_refused_packet_queues_one() {
        let mut marks = Marks::default();
        marks.mark();
        assert!(
            marks.make(Step::Refuse),
            "CONTROL: the first mark was to queue"
        );
        marks.mark();
        assert_eq!(marks.posting, 1);
    }
}
