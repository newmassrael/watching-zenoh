// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The replies a session made and could not send yet for want of room on their links
//! ([`UnsentReplies`]), each held whole as the network message its link is handed.
//!
//! The store holds the bytes of one reply of the largest the session sends, shared by at most
//! [`UNSENT_ROWS`] replies laid one after another in the order they came, and none where no
//! reply may be held. A reply let go of moves those after it down, so the free bytes are always the
//! tail.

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

/// What one held reply is beside its bytes, a row of the store's: where it goes, and what its writer
/// said of it, its length among it.
#[derive(Clone, Copy)]
pub struct UnsentReply {
    to: UnsentFinal,
    written: WrittenReply,
}

/// The replies held, in the store itself: the rows name them, the oldest first, and their bytes lie
/// end to end in that order from the start of `bytes`, `used` of it. Memory of all zero bytes is a
/// store that holds none, so stores laid out side by side are made by writing nothing.
pub struct UnsentReplies {
    rows: BoundedVec<UnsentReply, UNSENT_ROWS, Static>,
    /// None until the first reply is held, which writes them whole (`Self::bytes_mut`): most
    /// sessions hold no reply, and a store that wrote its bytes as it was made paid for every one.
    bytes: BoundedVec<u8, UNSENT_BYTES, Static>,
    used: usize,
}

crate::zero_empty!(UnsentReplies { rows, bytes, used });

impl UnsentReplies {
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
        write: impl FnOnce(&mut [u8]) -> Result<WrittenReply, ReplyError>,
    ) -> Result<(), ReplyError> {
        if self.rows.free_slots() == 0 {
            return Err(ReplyError::NoRoom);
        }
        let used = self.used;
        let free = self.bytes_mut().get_mut(used..).ok_or(ReplyError::NoRoom)?;
        let room = free.len();
        let written = write(free)?;
        if written.len > room {
            return Err(ReplyError::NoRoom);
        }
        self.rows
            .push(UnsentReply { to, written })
            .map_err(|_| ReplyError::NoRoom)?;
        self.used = used.saturating_add(written.len);
        Ok(())
    }

    /// Whether a reply of the query `of` names is held.
    pub fn holds_for(&self, of: &UnsentFinal) -> bool {
        self.rows.iter().any(|row| row.to.same_query(of))
    }

    /// How many replies are held for place `at`.
    pub fn held_at(&self, at: usize) -> usize {
        self.rows.iter().filter(|row| row.to.place() == at).count()
    }

    /// The oldest reply held for place `at`: the query it answers, what its writer said of it and
    /// its bytes.
    pub fn first_at(&self, at: usize) -> Option<(&UnsentFinal, &WrittenReply, &[u8])> {
        let (index, start) = self.oldest_at(at)?;
        let row = self.rows.get(index)?;
        let end = start.saturating_add(row.written.len);
        let bytes = self.bytes.get(start..end).unwrap_or_default();
        Some((&row.to, &row.written, bytes))
    }

    /// Let go of the oldest reply held for place `at`: whether another is held for it. Those after
    /// it move down over its bytes, so the replies keep their order.
    pub fn let_go_first_at(&mut self, at: usize) -> bool {
        if let Some((index, start)) = self.oldest_at(at) {
            if let Some(row) = self.rows.take(index) {
                let used = self.used;
                let end = start.saturating_add(row.written.len).min(used);
                self.bytes_mut().copy_within(end..used, start);
                self.used = used.saturating_sub(end.saturating_sub(start));
            }
        }
        self.oldest_at(at).is_some()
    }

    /// The bytes the replies held lie in, to write: written whole the first time.
    fn bytes_mut(&mut self) -> &mut [u8] {
        if self.bytes.is_empty() {
            // Never refused: the bytes' own rows are as many.
            let _ = self.bytes.grow_for_fill(UNSENT_BYTES);
        }
        &mut self.bytes
    }

    /// The index of the oldest reply held for place `at`, and where its bytes start.
    fn oldest_at(&self, at: usize) -> Option<(usize, usize)> {
        let mut start = 0usize;
        for (index, row) in self.rows.iter().enumerate() {
            if row.to.place() == at {
                return Some((index, start));
            }
            start = start.saturating_add(row.written.len);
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
