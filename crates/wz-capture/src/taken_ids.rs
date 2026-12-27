// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The key ids declared by the rows a list holds no more.
//!
//! A row's reference to a key by its id is read against the declarations before
//! it, and a ceiling takes the rows of those declarations first. What they said is
//! kept here, beside the list they came out of, as the rows go: a reader that had
//! not reached them, or that begins now, is handed it
//! ([`crate::agg::KeyexprSpaces::take_in`]) before it reads the rows that are left.
//! Without it such a reader would go on under a name the id had before.
//!
//! The names are kept as the list alone says them. An alias of an id that only
//! another link of the session declared names nothing here, and a reader handed it
//! says so.

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

use wz_session_core::passive::Direction;

use crate::agg::{binding_of, SUPERSEDED_FLOOR};
use crate::messages::ReadAgainRefused;
use wz_session_core::passive::PassiveFrame;

/// What one declaration of a row that is gone made of a key id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TakenId {
    /// The row's produced-index in its list.
    pub(crate) produced: u64,
    /// The packet the row resolves to in capture order.
    pub(crate) packet: usize,
    /// Who declared it.
    pub(crate) direction: Direction,
    pub(crate) id: u64,
    /// The key it names from there on, and `None` where it names none.
    pub(crate) name: Option<Arc<str>>,
}

/// The declarations of the rows one list holds no more, in the list's order.
#[derive(Debug, Default)]
pub(crate) struct TakenIds {
    log: Vec<TakenId>,
    kept_after_forget: usize,
    left_out: LeftOut,
}

/// How far declarations are missing from a log, with nothing in it that says so.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct LeftOut {
    /// One past the last row a declaration is missing for.
    pub(crate) produced: u64,
    /// The last packet one is missing at.
    pub(crate) packet: usize,
}

impl TakenIds {
    /// Keep what the row `produced` of the list declared, `read` as it goes, which
    /// resolves to the packet `packet` says when it is asked.
    pub(crate) fn take(
        &mut self,
        produced: u64,
        packet: impl FnOnce() -> Option<usize>,
        read: Result<&PassiveFrame, &ReadAgainRefused>,
    ) {
        let declared: Vec<(Direction, u64, Option<Arc<str>>)> = match read {
            // A row that could not be read again may have declared any id anew.
            Err(_) => self
                .last_of_each()
                .filter(|last| last.name.is_some())
                .map(|last| (last.direction, last.id, None))
                .collect(),
            Ok(frame) => {
                let mut declared: Vec<(Direction, u64, Option<Arc<str>>)> = Vec::new();
                for (_, declare) in crate::agg::declares_in(frame) {
                    let by = frame.direction;
                    let made = binding_of(by, declare, |space, id| {
                        let same = |d: Direction, i: u64| d == space && i == id;
                        let name = match declared.iter().rev().find(|(d, i, _)| same(*d, *i)) {
                            Some((_, _, name)) => name.as_ref(),
                            None => {
                                let mut log = self.log.iter().rev();
                                log.find(|made| same(made.direction, made.id))?
                                    .name
                                    .as_ref()
                            }
                        };
                        name.map(|name| String::from(&**name))
                    });
                    declared.extend(made.map(|(id, name)| (by, id, name.map(Arc::from))));
                }
                declared
            }
        };
        if declared.is_empty() {
            return;
        }
        // A row with no packet of its own stands where the one before it does.
        let packet = packet()
            .or_else(|| self.log.last().map(|last| last.packet))
            .unwrap_or(0);
        self.log
            .extend(declared.into_iter().map(|(direction, id, name)| TakenId {
                produced,
                packet,
                direction,
                id,
                name,
            }));
    }

    /// The last declaration of each id.
    fn last_of_each(&self) -> impl Iterator<Item = &TakenId> {
        let mut last: BTreeMap<(usize, u64), &TakenId> = BTreeMap::new();
        for made in &self.log {
            last.insert((crate::dir_index(made.direction), made.id), made);
        }
        last.into_values()
    }

    /// Whether `id` of `direction` names a key after every row that is gone.
    pub(crate) fn names(&self, direction: Direction, id: u64) -> bool {
        self.log
            .iter()
            .rev()
            .find(|made| made.direction == direction && made.id == id)
            .is_some_and(|made| made.name.is_some())
    }

    /// The declarations of the rows from `produced` on, in the list's order.
    pub(crate) fn declarations_from(&self, produced: u64) -> &[TakenId] {
        &self.log[self.log.partition_point(|made| made.produced < produced)..]
    }

    /// The declarations that are missing here: a reader that had not reached them
    /// cannot take the ids that are not here for the ones it knew.
    pub(crate) fn left_out(&self) -> LeftOut {
        self.left_out
    }

    /// Whether the log has doubled since it was last cut down, past a floor.
    pub(crate) fn outgrown(&self) -> bool {
        self.log.len() > 2 * self.kept_after_forget + SUPERSEDED_FLOOR
    }

    /// Give up the names no held row was read under: `held` are the packets of the
    /// rows any list holds, ascending. A name another came after is kept where a
    /// row between the two is held, and is said to be none otherwise; an id that
    /// names nothing any more, and named nothing for a row held, is left out.
    pub(crate) fn forget_unread(&mut self, held: &[usize]) {
        let key = |made: &TakenId| (crate::dir_index(made.direction), made.id);
        // The packet of the next declaration of the same id, for each.
        let mut ends: Vec<Option<usize>> = Vec::with_capacity(self.log.len());
        let mut next: BTreeMap<(usize, u64), usize> = BTreeMap::new();
        for made in self.log.iter().rev() {
            ends.push(next.insert(key(made), made.packet));
        }
        ends.reverse();
        // Whether the last one kept of each id names a key.
        let mut kept: BTreeMap<(usize, u64), bool> = BTreeMap::new();
        let mut left_out = self.left_out;
        let mut ends = ends.into_iter();
        self.log.retain_mut(|made| {
            let end = ends.next().expect("one for each declaration");
            let read = end.is_none_or(|end| {
                let first = held.partition_point(|packet| *packet < made.packet);
                held.get(first).is_some_and(|packet| *packet < end)
            });
            if !read {
                made.name = None;
            }
            let named = made.name.is_some();
            let keep = match kept.get(&key(made)) {
                Some(before) => named || *before,
                // A reader may know a name the id had before all of these.
                None => named || end.is_some(),
            };
            if keep {
                kept.insert(key(made), named);
            } else if end.is_none() {
                left_out.produced = left_out.produced.max(made.produced + 1);
                left_out.packet = left_out.packet.max(made.packet);
            }
            keep
        });
        self.left_out = left_out;
        self.kept_after_forget = self.log.len();
        self.log.shrink_to(2 * self.log.len());
    }

    /// Bytes the log holds on the heap, the names a reader shares with it counted
    /// here.
    pub(crate) fn allocated_bytes(&self) -> usize {
        let names = self.log.iter().filter_map(|made| made.name.as_ref());
        let counts = 2 * core::mem::size_of::<usize>();
        self.log.capacity() * core::mem::size_of::<TakenId>()
            + names.map(|name| name.len() + counts).sum::<usize>()
    }
}

#[cfg(all(test, feature = "network-codecs"))]
mod tests {
    use super::*;

    use crate::agg::{GoneIds, KeyexprSpaces, SpaceOwner};
    use crate::{ListMark, MessageListOrigin};

    /// A log of what direction `A` declared, a row to each.
    fn log(made: &[(usize, u64, Option<&str>)]) -> TakenIds {
        let made = made.iter().enumerate();
        TakenIds {
            log: made
                .map(|(row, (packet, id, name))| TakenId {
                    produced: row as u64,
                    packet: *packet,
                    direction: Direction::A,
                    id: *id,
                    name: name.map(Arc::from),
                })
                .collect(),
            ..TakenIds::default()
        }
    }

    fn said(taken: &TakenIds) -> Vec<(usize, u64, Option<&str>)> {
        let made = taken.log.iter();
        made.map(|made| (made.packet, made.id, made.name.as_deref()))
            .collect()
    }

    #[test]
    fn a_name_no_held_row_reads_is_said_to_be_none_and_the_last_one_stays() {
        let mut taken = log(&[(10, 7, Some("a")), (20, 7, Some("b")), (30, 7, Some("c"))]);
        taken.forget_unread(&[15, 40]);
        assert_eq!(
            said(&taken),
            [(10, 7, Some("a")), (20, 7, None), (30, 7, Some("c"))]
        );
        assert_eq!(taken.left_out(), LeftOut::default());
        assert!(taken.names(Direction::A, 7));
        assert!(!taken.names(Direction::B, 7), "another side's id");
        // With the row under the first gone too, one word says it for both.
        taken.forget_unread(&[40]);
        assert_eq!(said(&taken), [(10, 7, None), (30, 7, Some("c"))]);
    }

    #[test]
    fn an_id_withdrawn_is_left_out_and_the_log_says_how_far() {
        let mut taken = log(&[(10, 7, Some("a")), (20, 7, None), (30, 8, Some("b"))]);
        taken.forget_unread(&[25]);
        assert_eq!(said(&taken), [(10, 7, None), (30, 8, Some("b"))]);
        let far = LeftOut {
            produced: 2,
            packet: 20,
        };
        assert_eq!(taken.left_out(), far);
        taken.forget_unread(&[25]);
        assert_eq!(said(&taken), [(30, 8, Some("b"))]);
        assert_eq!(taken.left_out(), far, "it does not go back");
    }

    /// Two links of one session, and a reader that stopped in the first before a
    /// row whose declaration is left out: the ids that may have been withdrawn there
    /// name nothing, and the ones another word stands for keep their names.
    #[test]
    fn a_reader_behind_what_is_left_out_keeps_only_the_ids_something_still_names() {
        let owners = [0, 1].map(|side| SpaceOwner::Flow { list: 0, side });
        let whole = |taken| GoneIds {
            owners,
            list: 0,
            taken,
            mark: None,
        };
        let read = log(&[
            (1, 7, Some("withdrawn")),
            (2, 8, Some("named by the other link")),
            (3, 9, Some("named here")),
            (40, 10, Some("bound since")),
        ]);
        let mut spaces = KeyexprSpaces::new();
        spaces.enter_flow(owners);
        spaces.take_in(&[whole(&read)]);

        let mut here = log(&[(3, 9, Some("named here")), (20, 7, None)]);
        here.forget_unread(&[50]);
        assert_eq!(here.left_out().produced, 2);
        let other = log(&[(2, 8, Some("named by the other link"))]);
        let mark = |produced| ListMark {
            flow: crate::link::FlowKey::serial_line(),
            origin: MessageListOrigin::Serial,
            first_produced: 0,
            produced,
            last_packet: 0,
            also: Vec::new(),
        };
        let mut names_after = |reached: u64| {
            let (reached, all) = (mark(reached), mark(1));
            spaces.take_in(&[
                GoneIds {
                    owners,
                    list: 0,
                    taken: &here,
                    mark: Some(&reached),
                },
                GoneIds {
                    owners,
                    list: 1,
                    taken: &other,
                    mark: Some(&all),
                },
            ]);
            spaces.at_packet(50);
            [7, 8, 9, 10].map(|id| {
                let key = spaces.resolve_parts(spaces.here(), Direction::A, id, None);
                key.is_ok()
            })
        };
        assert_eq!(names_after(2), [true; 4], "it had read all that is gone");
        assert_eq!(names_after(1), [false, true, true, true]);
    }
}
