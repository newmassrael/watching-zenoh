// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a group whose socket has no room answers of each put, held to what left: a put answered
//! refused never leaves, one answered as sent leaves whole at most once, and what did not leave
//! and may be dropped is counted lost. Each put carries a mark of its own at both ends, so a value
//! is read of the datagrams alone, whichever frame, batch or chain it left in.

use wz_capi_port::FanoutError;
use wz_session_core::inbound::{parse_inbound, InboundFrame};

/// The marks of `many` puts.
pub(super) fn marks(many: usize) -> Vec<String> {
    (0..many).map(|nth| format!("<{nth:03}>")).collect()
}

/// A value of `bytes` bytes with `mark` at both its ends.
pub(super) fn value(mark: &str, bytes: usize) -> Vec<u8> {
    let filler = ".".repeat(bytes - 2 * mark.len());
    format!("{mark}{filler}{mark}").into_bytes()
}

/// How often each value of `marks` is whole in `took`, the datagrams in their order, a chain put
/// together again where it left in fragments.
pub(super) fn left_whole(took: &[Vec<u8>], marks: &[String]) -> Vec<usize> {
    let mut whole: Vec<Vec<u8>> = Vec::new();
    let mut chain: Option<(u64, Vec<u8>)> = None;
    for bytes in took {
        match parse_inbound(bytes) {
            Ok(InboundFrame::Frame { payload, .. }) => whole.push(payload.to_vec()),
            Ok(InboundFrame::Fragment {
                sn,
                more,
                payload,
                markers,
                ..
            }) => {
                let follows = chain.take().filter(|(last, _)| *last + 1 == sn);
                if markers.dropped {
                    continue;
                }
                let mut held = match follows {
                    Some((_, held)) if !markers.first => held,
                    _ => Vec::new(),
                };
                held.extend_from_slice(&payload);
                if more {
                    chain = Some((sn, held));
                } else {
                    whole.push(held);
                }
            }
            _ => {}
        }
    }
    marks
        .iter()
        .map(|mark| {
            let mark = mark.as_bytes();
            let count = |of: &[u8]| of.windows(mark.len()).filter(|at| *at == mark).count();
            // Both ends, so a chain that lost its head or its tail is no value.
            whole.iter().map(|of| count(of) / 2).sum()
        })
        .collect()
}

/// What the puts of a case were answered, how often each left, and how many messages the session
/// counted lost, where the build counts them.
pub(super) struct Ledger<'a> {
    pub(super) answers: &'a [Result<usize, FanoutError>],
    pub(super) left: &'a [usize],
    pub(super) droppable: bool,
    pub(super) lost: Option<u64>,
}

impl Ledger<'_> {
    /// What the ledger says that may not be, or `None`.
    pub(super) fn fault(&self) -> Option<String> {
        let each = || self.answers.iter().zip(self.left);
        let refused = self.answers.iter().filter(|said| said.is_err()).count();
        let gone = each().filter(|(said, left)| said.is_ok() && **left == 0);
        let owed = gone.count() + if self.droppable { refused } else { 0 };
        let faults = [
            (
                each().any(|(said, left)| said.is_err() && *left > 0),
                "a refused put left",
            ),
            (self.left.iter().any(|left| *left > 1), "a put left twice"),
            (
                self.lost.is_some_and(|lost| lost != owed as u64),
                "the count is not what is gone",
            ),
        ];
        let said: Vec<&str> = faults.iter().filter(|at| at.0).map(|at| at.1).collect();
        (!said.is_empty()).then(|| {
            format!(
                "{}: answers {:?}, left {:?}, counted {:?}",
                said.join(", "),
                self.answers,
                self.left,
                self.lost
            )
        })
    }
}

/// The puts a host's full group is made: every pairing of what a case says.
#[cfg(all(
    feature = "push",
    feature = "query",
    feature = "queryable",
    any(feature = "threads", feature = "link-facts"),
    feature = "udp-listen"
))]
mod host {
    use wz_capi_port::{BatchStep, FanoutError, FilterPlane, FilteredPut, SessionDrive, WireKey};
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::{PublishOptions, QosLevels};
    use wz_session_core::qos::CongestionControl;

    use super::{left_whole, marks, value, Ledger};
    use crate::tests::group_congested::{group_reader, open_filling, read_all, DROP_WAIT};
    use crate::tests::put_by_door;
    use crate::tests::sim::SESSION_HOST;
    use crate::tests::world_group::GROUP_AT;

    /// EAGAIN, as Linux numbers it.
    const NO_ROOM: i32 = 11;
    /// The puts made while the socket is as the case has it, between one before and one after.
    const SHORT: usize = 6;
    const KEY: &str = "demo/group/full";

    /// How the host's socket has no room as the case's puts begin.
    #[derive(Clone, Copy, Debug)]
    enum Short {
        /// It takes so many datagrams and refuses so many after them, and says it has room.
        Refuses { after: usize, times: usize },
        /// It takes so many datagrams, and refuses every one after them and says it has no room for
        /// so long, in microseconds.
        Full { after: usize, us: u64 },
    }

    #[derive(Clone, Copy, Debug)]
    struct Case {
        /// The program steps the session, or the library drives it.
        steps: bool,
        /// The puts are made in a batch window.
        window: bool,
        /// The puts are a publisher's, sent as its filter keeps them, or the session's own.
        publisher: bool,
        /// The group's JOIN is due as the socket begins to refuse.
        join_due: bool,
        droppable: bool,
        bytes: usize,
        short: Short,
    }

    /// What the puts of a case came to.
    struct Came {
        answers: Vec<Result<usize, FanoutError>>,
        /// How often each left whole.
        left: Vec<usize>,
        /// How many messages the session counted lost, where the build counts them.
        lost: Option<u64>,
        /// The first put whose call left a chain of its own on the group.
        kept: Option<usize>,
    }

    impl Case {
        fn every() -> Vec<Self> {
            let mut shorts = Vec::new();
            for after in 0..=9 {
                shorts.extend([1, 3].map(|times| Short::Refuses { after, times }));
                let long = [DROP_WAIT / 2, 5 * DROP_WAIT, 60 * DROP_WAIT];
                shorts.extend(long.map(|us| Short::Full { after, us }));
            }
            let mut every = Vec::new();
            for flags in 0..32_u8 {
                let says = |bit: u8| flags & (1 << bit) != 0;
                for bytes in [64, 700, 12_000] {
                    every.extend(shorts.iter().map(|&short| Self {
                        steps: says(0),
                        window: says(1),
                        publisher: says(2),
                        join_due: says(3),
                        droppable: says(4),
                        bytes,
                        short,
                    }));
                }
            }
            every
        }

        /// Make the case's puts.
        fn made(self) -> Came {
            let (sim, member) = open_filling(0xd6, |_| {});
            if self.steps {
                member.driven_by_program();
            }
            let mut reader = group_reader();
            // A put's wait that nothing ends spends the world's clock, as a host's does.
            sim.spend_idle_waits();
            let turn = |ms| {
                let _ = SessionDrive::step_once(&*member, 0);
                sim.advance_ms(ms);
            };
            let batch = |step| {
                if self.window {
                    let _ = member.batch_all(step);
                }
            };
            turn(1);
            turn(1);
            let congestion = if self.droppable {
                CongestionControl::Drop
            } else {
                CongestionControl::Block
            };
            let opts = PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(congestion);
            let filter = self.publisher.then(|| {
                let filter = member
                    .declare_write_filter(
                        FilterPlane::Subscribers,
                        KEY,
                        &WireKey::literal(),
                        None,
                        Locality::Remote,
                        None,
                    )
                    .expect("a session with ids left declares")
                    .id;
                let plain = (QosLevels::of_options(&opts), WireKey::literal().declared());
                member.keep_write_filter_plain(filter, Some(plain));
                filter
            });
            let marks = marks(SHORT + 2);
            let kept = std::cell::Cell::new(None);
            let put = |nth: usize| -> Result<usize, FanoutError> {
                let bytes = value(&marks[nth], self.bytes);
                let said = match filter {
                    None => member.publish_on_wire_all(KEY, &WireKey::literal(), &bytes, &opts),
                    Some(filter) => match put_by_door(&*member, filter, &bytes, &opts).0 {
                        FilteredPut::Sent(sent) => sent,
                        other => panic!("{self:?}: the publisher's put is {other:?}"),
                    },
                };
                #[cfg(all(wz_face_places, wz_send_waits))]
                if kept.get().is_none() && member.groups_keep_a_calls_chain() {
                    kept.set(Some(nth));
                }
                said
            };
            #[cfg(feature = "link-facts")]
            let lost =
                || wz_capi_port::SessionApi::session_link_counts(&*member).messages_lost_this_life;
            #[cfg(feature = "link-facts")]
            let before = lost();
            batch(BatchStep::Start);
            let mut answers = vec![put(0)];
            batch(BatchStep::Flush);
            if self.join_due {
                sim.advance_ms(60_000);
            }
            match self.short {
                Short::Refuses { after, times } => {
                    sim.refuse_datagrams_of(SESSION_HOST, 0, (after, times), NO_ROOM);
                }
                Short::Full { after, us } => sim.fill_group_behind(GROUP_AT, after, us),
            }
            for nth in 1..=SHORT {
                answers.push(put(nth));
                if nth % 2 == 0 {
                    turn(1);
                }
            }
            // The socket has room again.
            sim.refuse_datagrams_of(SESSION_HOST, usize::MAX, (0, 1), NO_ROOM);
            sim.fill_group_behind(GROUP_AT, usize::MAX, 0);
            sim.fill_group_for(GROUP_AT, 0);
            turn(5);
            answers.push(put(SHORT + 1));
            batch(BatchStep::Stop);
            for _ in 0..4 {
                turn(5);
            }
            // Past the group's next JOIN.
            turn(61_000);
            turn(5);
            turn(5);
            let left = left_whole(&read_all(&mut reader), &marks);
            #[cfg(feature = "link-facts")]
            let lost = Some(lost() - before);
            #[cfg(not(feature = "link-facts"))]
            let lost = None;
            SessionDrive::close(&*member);
            Came {
                answers,
                left,
                lost,
                kept: kept.get(),
            }
        }

        /// What is wrong with the case's puts, and how many were refused.
        fn run(self) -> (Option<String>, usize) {
            let Came {
                answers,
                left,
                lost,
                kept,
            } = self.made();
            let ledger = Ledger {
                answers: &answers,
                left: &left,
                droppable: self.droppable,
                lost,
            };
            let fault = ledger
                .fault()
                .or_else(|| {
                    let control = (left[0], left[SHORT + 1]) != (1, 1);
                    control.then(|| format!("CONTROL: answers {answers:?}, left {left:?}"))
                })
                .or_else(|| {
                    kept.map(|nth| {
                        let said = &answers[nth];
                        format!("put {nth}, answered {said:?}, left a chain no one comes back for")
                    })
                });
            let refused = answers.iter().filter(|said| said.is_err()).count();
            (fault.map(|fault| format!("{self:?}: {fault}")), refused)
        }
    }

    /// A put the host's socket refused, at whichever datagram of it, is its caller's and never
    /// leaves after, and one answered as sent leaves whole once at most: a session's own puts and a
    /// publisher's, singly and in a batch window, of one datagram and of several, whichever the
    /// class, whether the library drives the session or its program steps it, with a JOIN due before
    /// them or none. The host refuses as a socket whose send buffer fills does, for a datagram or a
    /// few and for a time shorter and longer than a put's own wait, at once or behind datagrams it
    /// took, so in the midst of a chain or of a window too. The CONTROLs are that the put before and
    /// the one after leave and that some put is refused. Turned red by a link or a send place that
    /// keeps what it answered as refused, or offers again what the host took.
    #[test]
    fn what_the_host_refused_of_a_group_never_leaves_and_what_left_left_once() {
        let (mut wrong, mut refused) = (Vec::new(), 0);
        for case in Case::every() {
            let (fault, of_case) = case.run();
            wrong.extend(fault);
            refused += of_case;
        }
        assert!(refused > 0, "CONTROL: some put was refused");
        assert!(
            wrong.is_empty(),
            "{} faults:\n{}",
            wrong.len(),
            wrong.join("\n")
        );
    }

    /// A droppable put of several fragments that its group's full socket takes a part of, with a JOIN due
    /// meanwhile, is over for the group as it is dropped: once the socket has room the next put is
    /// answered as sent and leaves. CONTROL: some put was dropped. Turned red by a put's chain left on
    /// the group as its call returns (`GroupTx::asks_no_more`) behind a JOIN no message goes before.
    #[test]
    fn a_droppable_put_cut_behind_a_join_leaves_its_group_to_the_next() {
        let (mut stopped, mut dropped) = (Vec::new(), 0);
        let behind_a_join = Case::every()
            .into_iter()
            .filter(|case| case.droppable && case.join_due && !case.steps && case.bytes == 12_000);
        for case in behind_a_join {
            let Came { answers, left, .. } = case.made();
            let refused = Err(FanoutError::HeldConduit);
            dropped += answers.iter().filter(|said| **said == refused).count();
            if answers[SHORT + 1] != Ok(0) || left[SHORT + 1] != 1 {
                stopped.push(format!("{case:?}: answers {answers:?}, left {left:?}"));
            }
        }
        assert!(dropped > 0, "CONTROL: some put was dropped");
        assert!(
            stopped.is_empty(),
            "the group took no put more in {} cases:\n{}",
            stopped.len(),
            stopped.join("\n")
        );
    }
}
