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
//! A key written after another id is kept as it was written ([`TakenId::base`]) and
//! not as what it came to: another link of the session may have had the last word on
//! that id, in a row that is gone or in one still held. A reader makes the key where
//! the declaration stood, once it has every word before it.
//!
//! An id is 16 bits wide and a list keeps two words of one at most, or one for each
//! stretch of rows held, so the ids alone end somewhere; what they name does not. A
//! ceiling on bytes counts the names, and past its share lets go of the oldest
//! ([`TakenIds::let_go_through`]), of every list up to one packet: a name kept in one
//! list past the word another list had after it would be a wrong one.

use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec::Vec;

use wz_session_core::passive::Direction;

use crate::agg::{key_declared, SUPERSEDED_FLOOR};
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
    /// The id its key is written after, and `0` for a key written whole.
    pub(crate) base: u32,
    /// The key it names from there on, or what is written after `base`; `None` where
    /// it names none.
    pub(crate) name: Option<Arc<str>>,
}

/// The packets a key was written after each id in, ascending: where that id's name is
/// read, though no row held reads it.
pub(crate) type BaseReads = BTreeMap<u64, Vec<usize>>;

/// The declarations of the rows one list holds no more, in the list's order.
#[derive(Debug, Default)]
pub(crate) struct TakenIds {
    log: Vec<TakenId>,
    /// The bytes of the names in the log.
    names: usize,
    kept_after_forget: usize,
    left_out: LeftOut,
    /// How far the names were let go of for a ceiling, if they were. No declaration
    /// at or before its packet is in the log.
    let_go: Option<LeftOut>,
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
        // The packet is told once there is a declaration to keep.
        let made = |direction, id, base, name| TakenId {
            produced,
            packet: 0,
            direction,
            id,
            base,
            name,
        };
        let mut declared: Vec<TakenId> = match read {
            // A row that could not be read again may have declared any id anew.
            Err(_) => self
                .last_of_each()
                .filter(|last| last.name.is_some())
                .map(|last| made(last.direction, last.id, 0, None))
                .collect(),
            Ok(frame) => crate::agg::declares_in(frame)
                .filter_map(|(_, declare)| key_declared(declare))
                .map(|(id, key)| {
                    let (base, name) = match key {
                        Some((base, suffix)) => (base, Some(Arc::from(suffix))),
                        None => (0, None),
                    };
                    // An id is 16 bits wide: a wider one names no key.
                    let base = u32::try_from(base).unwrap_or(u32::MAX);
                    made(frame.direction, id, base, name)
                })
                .collect(),
        };
        if declared.is_empty() {
            return;
        }
        // A row with no packet of its own stands where the one before it does.
        let packet = packet()
            .or_else(|| self.log.last().map(|last| last.packet))
            .unwrap_or(0);
        if let Some(let_go) = self.let_go.as_mut().filter(|gone| packet <= gone.packet) {
            let_go.produced = let_go.produced.max(produced + 1);
            return;
        }
        let names = declared.iter().filter_map(|made| made.name.as_ref());
        self.names += names.map(name_bytes).sum::<usize>();
        for made in &mut declared {
            made.packet = packet;
        }
        if self.log.capacity() - self.log.len() < declared.len() {
            // Room for twice as many would be bytes held for nothing.
            let more = declared.len().max(self.log.len() / 8);
            self.log.reserve_exact(more);
        }
        self.log.append(&mut declared);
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

    /// The names let go of for a ceiling: a reader that had not reached a row before
    /// `produced` cannot say what an id bound up to `packet` names.
    pub(crate) fn let_go(&self) -> Option<LeftOut> {
        self.let_go
    }

    /// Whether the log has doubled since it was last cut down, past a floor.
    pub(crate) fn outgrown(&self) -> bool {
        self.log.len() > 2 * self.kept_after_forget + SUPERSEDED_FLOOR
    }

    /// Where the keys written after an id read what it named: the id, and the packet.
    pub(crate) fn base_reads(&self) -> impl Iterator<Item = (u64, usize)> + '_ {
        let written_after = self.log.iter().filter(|made| made.base != 0);
        written_after.map(|made| (u64::from(made.base), made.packet))
    }

    /// Give up the names no held row was read under, and no key kept by any list was
    /// written after (`bases`): `held` are the packets of the rows any list holds,
    /// ascending. A name another came after is kept where a
    /// row between the two is held, and is said to be none otherwise; an id that
    /// names nothing any more, and named nothing for a row held, is left out.
    pub(crate) fn forget_unread(&mut self, held: &[usize], bases: &BaseReads) {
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
                let first = |among: &[usize]| {
                    let from = among.partition_point(|packet| *packet < made.packet);
                    among.get(from).copied()
                };
                let written_after = bases.get(&made.id).and_then(|among| first(among));
                // Which of two in one packet came first is not asked.
                first(held).is_some_and(|packet| packet < end)
                    || written_after.is_some_and(|packet| packet <= end)
            });
            if !read {
                (made.base, made.name) = (0, None);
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
        self.cut_down();
    }

    /// Let go of every declaration at or before the packet `packet`, for a ceiling:
    /// what an id named there is not known from here on.
    pub(crate) fn let_go_through(&mut self, packet: usize) {
        let mut produced = self.let_go.map_or(0, |before| before.produced);
        self.log.retain_mut(|made| {
            let kept = made.packet > packet;
            if !kept {
                produced = produced.max(made.produced + 1);
            }
            kept
        });
        self.let_go = Some(LeftOut { produced, packet });
        self.cut_down();
    }

    /// Hold no more room than the log takes, and count it again.
    fn cut_down(&mut self) {
        self.log.shrink_to_fit();
        self.kept_after_forget = self.log.len();
        self.names = self.costs().map(|(_, bytes)| bytes).sum::<usize>()
            - self.log.len() * core::mem::size_of::<TakenId>();
    }

    /// The packet of each declaration kept, and the bytes that go with it.
    pub(crate) fn costs(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.log.iter().map(|made| {
            let name = made.name.as_ref().map_or(0, name_bytes);
            (made.packet, core::mem::size_of::<TakenId>() + name)
        })
    }

    /// Bytes the log holds on the heap, the names a reader shares with it counted
    /// here.
    pub(crate) fn allocated_bytes(&self) -> usize {
        self.log.capacity() * core::mem::size_of::<TakenId>() + self.names
    }
}

/// The bytes a name holds on the heap, its two counts among them.
fn name_bytes(name: &Arc<str>) -> usize {
    name.len() + 2 * core::mem::size_of::<usize>()
}

#[cfg(all(test, feature = "network-codecs"))]
mod tests {
    use super::*;

    use crate::agg::{GoneIds, KeyexprSpaces, SpaceOwner, UnresolvedCause};
    use crate::datagram_tests::{frame_carrying, udp_packet};
    use crate::exchange::tests::declare_kexpr;
    use crate::link::LINKTYPE_ETHERNET;
    use crate::{Dissection, ListMark, MessageListOrigin};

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
                    base: 0,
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
        taken.forget_unread(&[15, 40], &BaseReads::new());
        assert_eq!(
            said(&taken),
            [(10, 7, Some("a")), (20, 7, None), (30, 7, Some("c"))]
        );
        assert_eq!(taken.left_out(), LeftOut::default());
        assert!(taken.names(Direction::A, 7));
        assert!(!taken.names(Direction::B, 7), "another side's id");
        // With the row under the first gone too, one word says it for both.
        taken.forget_unread(&[40], &BaseReads::new());
        assert_eq!(said(&taken), [(10, 7, None), (30, 7, Some("c"))]);
    }

    #[test]
    fn an_id_withdrawn_is_left_out_and_the_log_says_how_far() {
        let mut taken = log(&[(10, 7, Some("a")), (20, 7, None), (30, 8, Some("b"))]);
        taken.forget_unread(&[25], &BaseReads::new());
        assert_eq!(said(&taken), [(10, 7, None), (30, 8, Some("b"))]);
        let far = LeftOut {
            produced: 2,
            packet: 20,
        };
        assert_eq!(taken.left_out(), far);
        taken.forget_unread(&[25], &BaseReads::new());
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
        here.forget_unread(&[50], &BaseReads::new());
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

    /// What `log` says to a reader of `owners` that had read none of it.
    fn unread(owners: [SpaceOwner; 2], list: usize, taken: &TakenIds) -> GoneIds<'_> {
        GoneIds {
            owners,
            list,
            taken,
            mark: None,
        }
    }

    /// Two links of one session. The first had another key after the one the second
    /// still says: let go of, it leaves the id unknown and never the older key, whether
    /// that one is read off the second's log or off a row still held. A key declared
    /// after everything let go of is known.
    #[test]
    fn a_key_let_go_of_is_unknown_and_never_the_one_the_id_had_before() {
        let owners = [0, 1].map(|side| SpaceOwner::Flow { list: 0, side });
        let mut here = log(&[(20, 7, Some("since")), (40, 8, Some("after"))]);
        let mut other = log(&[(10, 7, Some("before"))]);
        for log in [&mut here, &mut other] {
            log.let_go_through(20);
        }
        assert_eq!(said(&here), [(40, 8, Some("after"))]);
        assert_eq!(said(&other), []);
        let mut spaces = KeyexprSpaces::new();
        spaces.enter_flow(owners);
        spaces.take_in(&[unread(owners, 0, &here), unread(owners, 1, &other)]);
        // The row of the second link that made it "before", were it still held.
        let made = frame_carrying(&declare_kexpr(7, "before"));
        let mut d = Dissection::new();
        let packet = udp_packet([10, 0, 0, 1], 43210, [10, 0, 0, 2], 7447, &made);
        d.push_packet_at(LINKTYPE_ETHERNET, 0, None, &packet);
        let (_, list) = d.message_lists().next().expect("the flow's list");
        spaces.absorb_row(owners, (10, 1, 0), &list.get(0).expect("the row"));
        spaces.at_packet(50);
        let here = spaces.here();
        let key = |id| spaces.resolve_parts(here, Direction::A, id, None);
        assert_eq!(key(8).as_deref(), Ok("after"));
        for id in [7, 9] {
            assert!(key(id).is_err());
            assert_eq!(spaces.cause(here, Direction::A, id), UnresolvedCause::LetGo);
        }
    }

    /// One row that declares an id, writes a key after it and declares it again: the
    /// key is written after the first word. A name only such a key reads is not given
    /// up, in whatever list it is, until the key itself is.
    #[test]
    fn a_key_is_written_after_what_stood_before_its_own_record() {
        let owners = [0, 1].map(|side| SpaceOwner::Flow { list: 0, side });
        let mut here = log(&[(10, 5, Some("a")), (10, 9, Some("/x")), (10, 5, Some("b"))]);
        for made in &mut here.log {
            made.produced = 0;
        }
        here.log[1].base = 5;
        let mut spaces = KeyexprSpaces::new();
        spaces.enter_flow(owners);
        spaces.take_in(&[unread(owners, 0, &here)]);
        spaces.at_packet(50);
        let key = |id| spaces.resolve_parts(spaces.here(), Direction::A, id, None);
        assert_eq!(key(9).as_deref(), Ok("a/x"));
        assert_eq!(key(5).as_deref(), Ok("b"));

        let mut other = log(&[(10, 5, Some("a")), (30, 5, Some("b"))]);
        let read_at = |packet| BaseReads::from([(5, Vec::from([packet]))]);
        other.forget_unread(&[40], &read_at(20));
        assert_eq!(said(&other), [(10, 5, Some("a")), (30, 5, Some("b"))]);
        other.forget_unread(&[40], &read_at(31));
        assert_eq!(said(&other), [(10, 5, None), (30, 5, Some("b"))]);
        assert_eq!(here.base_reads().collect::<Vec<_>>(), [(5, 10)]);
    }

    /// A declaration written after another id's key: where either side's word for that
    /// id was let go of, the one still known may not be the key it is written after.
    #[test]
    fn a_key_written_after_one_let_go_of_names_nothing() {
        let known = |own, peer| {
            crate::agg::declared_name(Direction::A, 5, Some("/b"), |space, _| match space {
                Direction::A => own,
                Direction::B => peer,
            })
        };
        use crate::agg::IdName;
        let (key, none, gone) = (IdName::Key("a"), IdName::NoKey, IdName::LetGo);
        for (own, peer) in [(key, none), (none, key), (key, key)] {
            assert_eq!(known(own, peer).as_deref(), Ok("a/b"));
        }
        assert_eq!(known(key, gone), Err((Direction::B, 5)));
        for (own, peer) in [(gone, key), (none, none), (gone, gone), (none, gone)] {
            assert_eq!(known(own, peer), Err((Direction::A, 5)));
        }
    }
}
