// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The replies a session made and could not send yet for want of room on their links
//! ([`UnsentReplies`]), each held whole as the network message its link is handed.
//!
//! The store holds the bytes of one reply of the largest the session sends, shared by at most
//! [`UNSENT_ROWS`] replies laid one after another in the order they came, and none where no
//! reply may be held. A reply let go of moves those after it down, so the free bytes are always the
//! tail.
//!
//! An engine whose links are owed other messages beside the replies, each to leave in the order it
//! was made, states what its writers say of either ([`HeldMessage`]) and how many rows and bytes it
//! holds them in.

use crate::bounded::{BoundedVec, Static};
use crate::caps;
use crate::query_rows::UnsentFinal;
use crate::query_sink::ReplyError;
use crate::session_actions::WrittenReply;

/// The most replies a store holds, which its session reserves as it opens: as many as the table of
/// the replies its own gets hold back has.
pub const UNSENT_ROWS: usize = crate::reply_hold::HELD_ROWS;

/// The bytes of the head of one held message, storage only the build can size, so its length reads the
/// build's bounds: its key, its encoding's schema, and the rest of the message's fields and their
/// extensions' headers.
type HeadBytes = [u8; {
    // The bounds named in the length's own block, where a reader of limits sees them size the
    // array and nothing else.
    caps::MAX_KEYEXPR_BYTES + caps::MAX_ENCODING_SCHEMA_BYTES + 128
}];

/// The most a message's head takes beside its payload in the bytes that hold it.
pub const MESSAGE_HEAD: usize = core::mem::size_of::<HeadBytes>();

/// The bytes every reply held shares, sized by the build as [`HeadBytes`] is: the most one held reply
/// takes as its link is handed it, a payload of `MAX_REPLY_PAYLOAD_BYTES` and the head beside it.
type SharedBytes = [u8; {
    let pending = UNSENT_ROWS;
    let payload = caps::MAX_REPLY_PAYLOAD_BYTES;
    shared_bytes(pending, payload + MESSAGE_HEAD)
}];

/// The bytes the replies held share.
pub const UNSENT_BYTES: usize = core::mem::size_of::<SharedBytes>();

/// The bytes the replies held share where `pending` replies may be held at once, each at most
/// `one_reply` bytes: one reply's, none where none may be held.
const fn shared_bytes(pending: usize, one_reply: usize) -> usize {
    if pending == 0 {
        0
    } else {
        one_reply
    }
}

/// What the writer of a held message said of it, as far as the store reads it.
pub trait HeldMessage: Copy {
    /// How many bytes it is.
    fn written_len(&self) -> usize;

    /// Whether it answers the query its row names, which that query's Final then waits for.
    fn answers(&self) -> bool;
}

impl HeldMessage for WrittenReply {
    fn written_len(&self) -> usize {
        self.len
    }

    fn answers(&self) -> bool {
        true
    }
}

/// What one held reply is beside its bytes, a row of the store's: where it goes, and what its writer
/// said of it, its length among it.
#[derive(Clone, Copy)]
pub struct UnsentReply<W = WrittenReply> {
    to: UnsentFinal,
    written: W,
}

/// The replies held, in the store itself: the rows name them, the oldest first, and their bytes lie
/// end to end in that order from the start of `bytes`, `used` of it. Memory of all zero bytes is a
/// store that holds none, so stores laid out side by side are made by writing nothing.
pub struct UnsentReplies<
    W = WrittenReply,
    const ROWS: usize = UNSENT_ROWS,
    const BYTES: usize = UNSENT_BYTES,
> {
    rows: BoundedVec<UnsentReply<W>, ROWS, Static>,
    /// Written as far as a held reply was handed them ([`FreeRoom`]), none until the first: most
    /// sessions hold no reply, and a store that wrote its bytes as it was made paid for every one.
    bytes: BoundedVec<u8, BYTES, Static>,
    used: usize,
}

// SAFETY: the fields the pattern below names are all the store has, and each is `ZeroEmpty` itself:
// rows and bytes of none, and a count of zero.
unsafe impl<W: HeldMessage, const ROWS: usize, const BYTES: usize> crate::bounded::ZeroEmpty
    for UnsentReplies<W, ROWS, BYTES>
{
}

/// The store's fields, each held to be empty at zero: what its `ZeroEmpty` relies on.
const _: fn(&UnsentReplies) = |store| {
    let UnsentReplies { rows, bytes, used } = store;
    crate::bounded::zero_empty_field(rows);
    crate::bounded::zero_empty_field(bytes);
    crate::bounded::zero_empty_field(used);
};

/// The free bytes of a store past those it holds, lent to the writer of a message it is to hold
/// ([`UnsentReplies::hold_beside`]).
pub struct FreeRoom<'s, const BYTES: usize> {
    bytes: &'s mut BoundedVec<u8, BYTES, Static>,
    used: usize,
    /// How many of them the message may take.
    most: usize,
}

impl<'s, const BYTES: usize> FreeRoom<'s, BYTES> {
    /// `len` of them to write, `None` where the message may take fewer.
    pub fn of(self, len: usize) -> Option<&'s mut [u8]> {
        if len > self.most.min(BYTES.saturating_sub(self.used)) {
            return None;
        }
        self.at_most(len)
    }

    /// `most` of them at most to write: those no writer was handed before are written zero here.
    fn at_most(self, most: usize) -> Option<&'s mut [u8]> {
        let end = self.used.saturating_add(most).min(BYTES);
        let more = end.saturating_sub(self.bytes.len());
        if more != 0 {
            // Never refused: the end is within the bytes' own rows.
            let _ = self.bytes.grow_for_fill(more);
        }
        self.bytes.get_mut(self.used..end)
    }
}

impl<W: HeldMessage, const ROWS: usize, const BYTES: usize> UnsentReplies<W, ROWS, BYTES> {
    /// No reply held: the bytes are not written here.
    pub const fn none_held() -> Self {
        Self {
            rows: BoundedVec::new_static(),
            bytes: BoundedVec::new_static(),
            used: 0,
        }
    }

    /// Hold a reply to the query `to` names, which `write` writes into the free bytes it is
    /// handed. Refused for room where every row is taken or `write` found none (the reply does not
    /// fit the bytes left, or is not written from its parts), and as `write` refused it.
    pub fn hold(
        &mut self,
        to: UnsentFinal,
        write: impl FnOnce(&mut [u8]) -> Result<W, ReplyError>,
    ) -> Result<(), ReplyError> {
        self.hold_in(to, BYTES, |room| {
            write(room.at_most(BYTES).ok_or(ReplyError::NoRoom)?)
        })
    }

    /// [`Self::hold`] of a reply in a store that holds other messages beside the replies, which have
    /// [`UNSENT_ROWS`] of the rows and [`UNSENT_BYTES`] of the bytes among them whatever else is
    /// held, as they have in a store of their own.
    pub fn hold_in_share(
        &mut self,
        to: UnsentFinal,
        write: impl FnOnce(&mut [u8]) -> Result<W, ReplyError>,
    ) -> Result<(), ReplyError> {
        let (rows, bytes) = self.taken(true);
        if rows >= UNSENT_ROWS {
            return Err(ReplyError::NoRoom);
        }
        let most = UNSENT_BYTES.saturating_sub(bytes);
        self.hold_in(to, most, |room| {
            let free = room.at_most(most).ok_or(ReplyError::NoRoom)?;
            let room = free.len();
            let written = write(free)?;
            if written.written_len() > room {
                return Err(ReplyError::NoRoom);
            }
            Ok(written)
        })
    }

    /// [`Self::hold`] of a message that answers no query, whose writer learns its length as it writes
    /// it and takes that many of the free bytes itself: those messages have among them the rows and
    /// bytes past the replies' own ([`Self::hold_in_share`]).
    pub fn hold_beside(
        &mut self,
        to: UnsentFinal,
        write: impl FnOnce(FreeRoom<'_, BYTES>) -> Result<W, ReplyError>,
    ) -> Result<(), ReplyError> {
        let (rows, bytes) = self.taken(false);
        if rows >= ROWS.saturating_sub(UNSENT_ROWS) {
            return Err(ReplyError::NoRoom);
        }
        let share = BYTES.saturating_sub(UNSENT_BYTES);
        self.hold_in(to, share.saturating_sub(bytes), write)
    }

    /// The rows and bytes the messages held take that answer a query, or that answer none.
    fn taken(&self, answers: bool) -> (usize, usize) {
        let held = self.rows.iter().map(|row| &row.written);
        held.filter(|written| written.answers() == answers).fold(
            (0, 0),
            |(rows, bytes): (usize, usize), written| {
                (
                    rows.saturating_add(1),
                    bytes.saturating_add(written.written_len()),
                )
            },
        )
    }

    /// Hold a message of `most` bytes at most, which `write` writes into those it takes.
    fn hold_in(
        &mut self,
        to: UnsentFinal,
        most: usize,
        write: impl FnOnce(FreeRoom<'_, BYTES>) -> Result<W, ReplyError>,
    ) -> Result<(), ReplyError> {
        if self.rows.free_slots() == 0 {
            return Err(ReplyError::NoRoom);
        }
        let used = self.used;
        let written = write(FreeRoom {
            bytes: &mut self.bytes,
            used,
            most,
        })?;
        let end = used.saturating_add(written.written_len());
        if end > self.bytes.len() {
            return Err(ReplyError::NoRoom);
        }
        // Never refused: a row is free, asked first.
        let _ = self.rows.push(UnsentReply { to, written });
        self.used = end;
        Ok(())
    }

    /// Whether a reply of the query `of` names is held.
    pub fn holds_for(&self, of: &UnsentFinal) -> bool {
        self.rows
            .iter()
            .any(|row| row.written.answers() && row.to.same_query(of))
    }

    /// How many replies are held for place `at`.
    pub fn held_at(&self, at: usize) -> usize {
        self.rows.iter().filter(|row| row.to.place() == at).count()
    }

    /// The oldest reply held for place `at`: the query it answers, what its writer said of it and
    /// its bytes.
    pub fn first_at(&self, at: usize) -> Option<(&UnsentFinal, &W, &[u8])> {
        let (index, start) = self.oldest_at(at)?;
        let row = self.rows.get(index)?;
        let end = start.saturating_add(row.written.written_len());
        let bytes = self.bytes.get(start..end).unwrap_or_default();
        Some((&row.to, &row.written, bytes))
    }

    /// Let go of the oldest reply held for place `at`: whether another is held for it. Those after
    /// it move down over its bytes, so the replies keep their order.
    pub fn let_go_first_at(&mut self, at: usize) -> bool {
        if let Some((index, start)) = self.oldest_at(at) {
            if let Some(row) = self.rows.take(index) {
                let used = self.used;
                let end = start.saturating_add(row.written.written_len()).min(used);
                self.bytes.copy_within(end..used, start);
                self.used = used.saturating_sub(end.saturating_sub(start));
            }
        }
        self.oldest_at(at).is_some()
    }

    /// The index of the oldest reply held for place `at`, and where its bytes start.
    fn oldest_at(&self, at: usize) -> Option<(usize, usize)> {
        let mut start = 0usize;
        for (index, row) in self.rows.iter().enumerate() {
            if row.to.place() == at {
                return Some((index, start));
            }
            start = start.saturating_add(row.written.written_len());
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample::QosLevel;
    use crate::stats::NetworkStatsClass;

    /// The bytes the replies held share hold one reply of the largest payload the session sends,
    /// with its key, its encoding's schema and its other fields beside it. Turned red by storage
    /// sized by a bound that leaves out the payload or a part of the head.
    #[test]
    fn the_shared_bytes_hold_one_reply_of_the_largest_the_session_sends() {
        let head = caps::MAX_KEYEXPR_BYTES + caps::MAX_ENCODING_SCHEMA_BYTES + 128;
        let one = caps::MAX_REPLY_PAYLOAD_BYTES + head;
        assert_eq!(UNSENT_BYTES, shared_bytes(UNSENT_ROWS, one));
        assert_eq!(shared_bytes(1, one), one, "CONTROL: one reply may be held");
        assert_eq!(
            shared_bytes(3, one),
            one,
            "replies held share one reply's bytes"
        );
    }

    /// A session whose limits hold no pending reply keeps no bytes for one: the store holds
    /// nothing it could ever be handed. Turned red by bytes sized by the reply alone
    /// (`shared_bytes` ignoring `pending`).
    #[test]
    fn the_shared_bytes_are_none_where_no_reply_may_be_held() {
        assert_eq!(shared_bytes(0, 288), 0);
    }

    fn store() -> UnsentReplies {
        UnsentReplies::none_held()
    }

    /// A reply of `len` bytes, each `byte`, written into the place it is handed where it fits.
    fn reply(len: usize, byte: u8) -> impl FnOnce(&mut [u8]) -> Result<WrittenReply, ReplyError> {
        move |out| {
            out.get_mut(..len).ok_or(ReplyError::NoRoom)?.fill(byte);
            Ok(WrittenReply {
                len,
                qos: QosLevel::DEFAULT,
                class: NetworkStatsClass::unread(),
            })
        }
    }

    /// A store in memory of all zero bytes holds none and takes a reply of every byte it shares, as one
    /// made on its own does. Turned red by a field whose empty value is another.
    #[test]
    fn a_store_of_zero_bytes_holds_none_and_takes_a_reply() {
        let mut place = core::mem::MaybeUninit::<UnsentReplies>::zeroed();
        // SAFETY: a store of all zero bytes is a valid one (`ZeroEmpty`).
        let held = unsafe { place.assume_init_mut() };
        let to = UnsentFinal::of(1, 7, 3, QosLevel::DEFAULT);
        assert!(held.first_at(3).is_none() && !held.holds_for(&to));
        assert!(held.hold(to, reply(UNSENT_BYTES, 7)).is_ok());
        let first = held.first_at(3).map(|(_, _, bytes)| bytes);
        assert_eq!(first, Some(&[7; UNSENT_BYTES][..]));
    }

    /// A store writes its bytes as its first reply is held, and none as it is made. Turned red by a
    /// store that writes them as it is made, or that hands a writer fewer than all of them.
    #[test]
    fn the_first_reply_held_writes_the_bytes_whole() {
        let mut held = store();
        assert!(held.bytes.is_empty(), "CONTROL");
        let to = UnsentFinal::of(1, 7, 3, QosLevel::DEFAULT);
        assert!(held.hold(to, reply(UNSENT_BYTES, 1)).is_ok());
        assert_eq!(held.bytes.len(), UNSENT_BYTES);
    }

    /// What a store of an engine's own holds: a reply, or a message that answers no query.
    #[derive(Clone, Copy)]
    enum Either {
        Reply(usize),
        Other(usize),
    }

    impl HeldMessage for Either {
        fn written_len(&self) -> usize {
            match self {
                Self::Reply(len) | Self::Other(len) => *len,
            }
        }

        fn answers(&self) -> bool {
            matches!(self, Self::Reply(_))
        }
    }

    /// A store of an engine's own rows and bytes hands a writer as many of the free ones as it asks,
    /// writes no more of them than that, and none to one that asks for more than are free; a message
    /// that answers no query is not one of the query its row names, and leaves in its turn; and the
    /// replies beside it have the bytes and rows of a store of their own and no more, whatever else is
    /// held. Turned red by a writer handed bytes of a message held, by bytes written past what was
    /// asked, by a message that holds a query's Final back, or by either kind that takes of the
    /// other's share.
    #[test]
    fn a_wider_store_hands_out_what_is_asked_and_holds_what_answers_none() {
        const ROWS: usize = UNSENT_ROWS + 2;
        const BYTES: usize = UNSENT_BYTES + 40;
        type Wide = UnsentReplies<Either, ROWS, BYTES>;
        let mut held = Wide::none_held();
        let to = UnsentFinal::of(1, 0, 3, QosLevel::DEFAULT);
        let put = |held: &mut Wide, len: usize, byte: u8| {
            held.hold_beside(to, |room| {
                room.of(len).ok_or(ReplyError::NoRoom)?.fill(byte);
                Ok(Either::Other(len))
            })
        };
        let answer = |held: &mut Wide, len: usize, byte: u8| {
            held.hold_in_share(to, |out| {
                out.get_mut(..len).ok_or(ReplyError::NoRoom)?.fill(byte);
                Ok(Either::Reply(len))
            })
        };
        assert_eq!(put(&mut held, 30, 1), Ok(()));
        assert_eq!(held.bytes.len(), 30, "no more written than asked");
        assert_eq!(put(&mut held, 11, 2), Err(ReplyError::NoRoom), "a reply's");
        assert!(!held.holds_for(&to), "it answers no query");
        assert_eq!(
            answer(&mut held, UNSENT_BYTES, 3),
            Ok(()),
            "all of its share"
        );
        assert!(held.holds_for(&to));
        assert_eq!(answer(&mut held, 1, 9), Err(ReplyError::NoRoom), "past it");
        assert_eq!(put(&mut held, 10, 4), Ok(()), "the last free bytes");
        for (len, byte) in [(30, 1), (UNSENT_BYTES, 3), (10, 4)] {
            let (_, _, bytes) = held.first_at(3).expect("held");
            assert_eq!(bytes.len(), len, "in the order held");
            assert!(bytes.iter().all(|held| *held == byte), "{byte}'s own bytes");
            held.let_go_first_at(3);
        }
        for index in 0..UNSENT_ROWS {
            assert_eq!(answer(&mut held, 1, 5), Ok(()), "row {index}");
        }
        assert_eq!(answer(&mut held, 1, 5), Err(ReplyError::NoRoom));
        for index in UNSENT_ROWS..ROWS {
            assert_eq!(put(&mut held, 1, 6), Ok(()), "row {index}");
        }
        assert_eq!(put(&mut held, 1, 6), Err(ReplyError::NoRoom));
        while held.let_go_first_at(3) {}
        for index in UNSENT_ROWS..ROWS {
            assert_eq!(put(&mut held, 1, 7), Ok(()), "row {index}");
        }
        assert_eq!(put(&mut held, 1, 7), Err(ReplyError::NoRoom), "a reply's");
    }

    /// Replies share the bytes in the order held: one let go of from the middle moves those after it
    /// down whole and the bytes it took are held again, and whether its place holds another is
    /// told. Turned red by a reply read from where another lay, by bytes let go of not held again,
    /// by a place told empty while it holds one, or by the replies of another place counted.
    #[test]
    fn a_reply_let_go_of_moves_those_after_it_down() {
        let mut held = store();
        let three = UnsentFinal::of(1, 7, 3, QosLevel::DEFAULT);
        let four = UnsentFinal::of(1, 9, 4, QosLevel::DEFAULT);
        for (to, len, byte) in [(three, 2, 0xa1), (four, 3, 0xb1), (three, 4, 0xa2)] {
            assert!(held.hold(to, reply(len, byte)).is_ok());
        }
        assert_eq!([3, 4, 5].map(|at| held.held_at(at)), [2, 1, 0]);
        assert!(!held.let_go_first_at(4), "place 4 held one");
        assert!(!held.holds_for(&four) && held.holds_for(&three));
        assert!(held.first_at(4).is_none());
        let first = held
            .first_at(3)
            .map(|(_, written, bytes)| (written.len, bytes));
        assert_eq!(first, Some((2, &[0xa1; 2][..])));
        assert!(held.let_go_first_at(3), "place 3 holds another");
        let (to, _, bytes) = held.first_at(3).expect("the later one");
        assert!(to.same_query(&three));
        assert_eq!(bytes, [0xa2; 4]);
        assert!(!held.let_go_first_at(3));
        assert!(!held.let_go_first_at(3), "nothing is held to let go of");
        assert!(held.hold(three, reply(UNSENT_BYTES, 3)).is_ok());
    }

    /// A reply past the rows or the bytes is refused for room, one its writer cannot write as it
    /// said, and neither is held. Turned red by a row taken for a reply refused.
    #[test]
    fn a_reply_refused_is_not_held() {
        let mut held = store();
        let to = UnsentFinal::of(1, 7, 3, QosLevel::DEFAULT);
        assert_eq!(
            held.hold(to, |_| Err(ReplyError::Unwritable)),
            Err(ReplyError::Unwritable)
        );
        assert_eq!(
            held.hold(to, reply(UNSENT_BYTES + 1, 0)),
            Err(ReplyError::NoRoom)
        );
        let longer = |out: &mut [u8]| {
            let len = out.len() + 1;
            reply(0, 0)(out).map(|written| WrittenReply { len, ..written })
        };
        assert_eq!(held.hold(to, longer), Err(ReplyError::NoRoom), "said more");
        assert!(!held.holds_for(&to));
        for index in 0..UNSENT_ROWS {
            assert!(held.hold(to, reply(1, 0)).is_ok(), "row {index}");
        }
        assert_eq!(held.hold(to, reply(1, 0)), Err(ReplyError::NoRoom));
    }
}
