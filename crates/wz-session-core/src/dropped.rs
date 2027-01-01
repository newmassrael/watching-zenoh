// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The messages of a peer a session drops and goes on, and how often its log says so.
//!
//! Two kinds of message are dropped with the link kept and every other message delivered: one of
//! a kind the build reads nothing of, or whose id names no kind at all, whose end is unknown, so
//! what follows it in its frame goes with it; and a reply, or the end of the replies, to a request
//! no query of the session waits for. A third is read and not kept: a declaration the rows of the
//! face have no place for. So is an Interest past those a session keeps of a peer, whose
//! publisher is told that a subscriber stands. A message that names its key by a number whose
//! declaration never came is handed to nobody, and so is one whose value or parts the build does not read. And a query past
//! those a session keeps unanswered is handed to no queryable, its requester answered with an error. A node past the members a session holds of a
//! group is heard no further, and a message sent in fragments that finds no buffer to rejoin in, or
//! is longer than the longest the session rejoins, is lost: its sender cannot know the bound and is
//! told nothing. Nothing else tells a program of any, so the library's log
//! says each, an id that names no kind as an error and the rest as warnings
//! ([`crate::diag`]), and a peer that repeats itself does not fill it: [`DroppedLog`], kept with
//! the face the messages came by, says the first message of each kind of drop and each doubling
//! of their count, and the first message of each kind the build does not read. In a build without
//! the `log` feature it is empty and counts nothing. A message of a link's frame whose id names no
//! kind ends its link, whose end tells its cause and no id: it is said here too, and not as dropped.

use crate::declare::remote::DeclKind;
#[cfg(feature = "storage-profile")]
use crate::driver_loop::ReassemblyDropReason;
use crate::session_zid::SessionZid;
use crate::wire_id::RequestId;

/// A network message the walk of a frame's records left unread: one of a kind this build reads
/// nothing of, or one that does not decode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Undecoded {
    /// The message's kind: the id its header's low five bits carry.
    pub kind: u8,
    /// The bytes of the frame from the message on, all of them passed over.
    pub bytes: usize,
    /// Whether the read of the message failed: it is of a kind the build reads and does not decode, or
    /// its id names no kind.
    pub broken: bool,
    /// Whether the link it came by ends with it: nothing says where a message whose id names no kind
    /// ends, so no frame of a link is read past one.
    pub ends_link: bool,
}

impl Undecoded {
    /// Whether the message's id names a kind of network message at all: the seven kinds have the
    /// ids 0x19 (Interest) to 0x1F (OAM), whatever of them the build reads.
    pub const fn names_a_kind(&self) -> bool {
        matches!(self.kind & 0x1F, 0x19..=0x1F)
    }
}

/// What a session dropped of what a peer sent it, as its log says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dropped {
    /// A message of a kind the build does not read, or one that does not decode where the read goes
    /// on past it, with the rest of its frame.
    Undecoded(Undecoded),
    /// A reply to a request no query of the session waits for.
    Reply(RequestId),
    /// The end of the replies to a request no query of the session waits for.
    RepliesEnd(RequestId),
    /// A reply to a query that waits for the peer's, on a key the query does not ask for or a text that is
    /// no key.
    ReplyKey(RequestId),
    /// A declaration the face's rows of its kind refused: they are full, or its key is longer than
    /// a row's text.
    Declaration(DeclKind),
    /// A key the peer declared by an id, which found no room: the peer's rows or those its session's
    /// peers share are full, the keys' arena is, or the key is longer than one a session keeps.
    KeyId,
    /// A message that names its key by this number, which the peer is not known to have said the key
    /// of.
    KeyNumber(crate::wire_id::ExprId),
    /// A put or a query on a key of this many bytes, named by an id with more after it, for which the
    /// session's key arena has no room.
    KeyLength(usize),
    /// A put, a query or a reply on a key the session knows whose value or parts it does not read: a
    /// value that lies in shared memory, for a build that maps none, or a part past the longest the
    /// session takes.
    Unread,
    /// The first Interest of the peer's link in the session's later subscribers that found no room:
    /// the peer's rows or those its session's peers share are full, the keys' arena is, or its key
    /// is longer than one a session keeps.
    Interest,
    /// A query that found every row of the queries a session keeps unanswered taken, by its
    /// request.
    Query(RequestId),
    /// A node of a group whose member table was full when it announced itself.
    Member {
        /// The node, by the id its JOIN gave.
        zid: SessionZid,
        /// How many times that came about in the group, which the table counts.
        so_far: u32,
    },
    /// The first fragment of a message that found no buffer to rejoin in.
    Fragments,
    /// A message its fragments took past the longest a session rejoins, its key and its headers
    /// counted.
    Overlong,
}

impl Dropped {
    /// What a chain of fragments ended for `why` lost for want of a buffer or of length here:
    /// `None` for one ended otherwise (a fragment lost on the way, a message its sender gave up).
    #[cfg(feature = "storage-profile")]
    pub const fn of_chain(why: ReassemblyDropReason) -> Option<Self> {
        match why {
            ReassemblyDropReason::PoolExhausted => Some(Self::Fragments),
            ReassemblyDropReason::CapacityOverflow => Some(Self::Overlong),
            _ => None,
        }
    }

    /// Whether a message the peer sent goes with it, as a count of the messages received and let go
    /// of counts them. None does with an Interest past the rows, which is answered all the same, with
    /// an end of replies no query waits for, which carries nothing, nor with a node turned away, whose
    /// frames are never opened, nor with a message that ends its link, which is counted as a link lost.
    pub const fn loses_a_message(&self) -> bool {
        !matches!(
            self,
            Self::RepliesEnd(_)
                | Self::Interest
                | Self::Member { .. }
                | Self::Undecoded(Undecoded {
                    ends_link: true,
                    ..
                })
        )
    }

    /// Whether the log is told of it as an error rather than a warning: a message whose id names
    /// no kind, which no peer that keeps the protocol sends. A kind this build does not read, an
    /// answer nobody waits for, a declaration or an Interest past the rows and a query past those
    /// kept are a peer's right and a warning.
    pub const fn is_error(&self) -> bool {
        matches!(self, Self::Undecoded(undecoded) if !undecoded.names_a_kind())
    }
}

impl core::fmt::Display for Dropped {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Undecoded(undecoded) => {
                // One text for all, the words that differ handed to it.
                let done = if undecoded.ends_link {
                    "ends, not reading"
                } else {
                    "dropped"
                };
                let (named, why) = if !undecoded.names_a_kind() {
                    ("id", "names no kind")
                } else if undecoded.broken {
                    ("kind", "this build cannot decode")
                } else {
                    ("kind", "this build does not read")
                };
                // Two digits from the log's one hexadecimal writer, as `{:#04x}` prints them.
                let mut nibbles = [b'0'; 32];
                let _ = crate::text_out::hexadecimal(u128::from(undecoded.kind), &mut nibbles);
                let digits =
                    core::str::from_utf8(nibbles.get(30..).unwrap_or_default()).unwrap_or_default();
                write!(
                    f,
                    "{done} a network message of {named} 0x{digits}, which {why}, and what \
                     followed it in its frame, {} bytes in all",
                    undecoded.bytes
                )
            }
            Self::Reply(request) | Self::RepliesEnd(request) => {
                let what = if matches!(self, Self::Reply(_)) {
                    "a reply"
                } else {
                    "the end of the replies"
                };
                write!(
                    f,
                    "dropped {what} to request {request}, which no query waits for"
                )
            }
            Self::ReplyKey(request) => write!(
                f,
                "dropped a reply to request {request}, on a key its query does not ask for"
            ),
            Self::Declaration(kind) => {
                let (what, so) = match kind {
                    DeclKind::Subscriber => ("subscriber", "every put is sent to the peer"),
                    DeclKind::Queryable => ("queryable", "every get is asked of the peer"),
                    DeclKind::Token => (
                        "liveliness token",
                        "liveliness subscribers miss it, advanced ones query all",
                    ),
                };
                write!(
                    f,
                    "kept no row of a peer's {what} (MAX_REMOTE_DECLS, SESSION_MAX_REMOTE_DECLS, \
                     KEY_ARENA_BYTES or too long a key): {so}"
                )
            }
            Self::KeyId => f.write_str(
                "kept no row of a peer's key id (MAX_PEER_KEYEXPR_ALIASES, \
                 SESSION_MAX_PEER_KEYEXPR_ALIASES, KEY_ARENA_BYTES or too long a key): messages \
                 that name it are dropped",
            ),
            Self::KeyNumber(number) => write!(
                f,
                "drops the values of number {number}, whose key it does not know"
            ),
            Self::KeyLength(len) => write!(
                f,
                "dropped a put, a query or a reply on a key of {len} bytes, for which the session's \
                 keys have no room left (KEY_ARENA_BYTES)"
            ),
            Self::Unread => f.write_str(
                "dropped a put, a query or a reply it cannot read: its value lies in shared memory \
                 this build does not map, or its parameters, its attachment or its key are too long",
            ),
            Self::Interest => f.write_str(
                "kept no row of a peer's Interest (MAX_INBOUND_SUB_INTERESTS, \
                 SESSION_MAX_INBOUND_SUB_INTERESTS, KEY_ARENA_BYTES or a long key): puts may go \
                 unheard, queriers miss complete queryables",
            ),
            Self::Query(request) => write!(
                f,
                "refused the query of request {request}, past the queries kept unanswered \
                 (MAX_PENDING_FINALS): no queryable is asked it, its requester is answered with an \
                 error"
            ),
            Self::Member { zid, .. } => {
                let mut id = [0u8; 16];
                for (byte, of) in id.iter_mut().zip(zid.as_slice()) {
                    *byte = *of;
                }
                let mut nibbles = [b'0'; 32];
                write!(
                    f,
                    "turned away node {}, past the members a group holds (MAX_GROUP_MEMBERS, or \
                     its max_sessions): nothing it sends is heard until a member leaves",
                    crate::text_out::hexadecimal(u128::from_le_bytes(id), &mut nibbles)
                )
            }
            Self::Fragments => f.write_str(
                "dropped a message sent in fragments: as many as the session rejoins at once are \
                 under way",
            ),
            Self::Overlong => f.write_str(
                "dropped a message sent in fragments: with its key and its headers it is past the \
                 longest rejoined (PICO_FRAG_MAX_BYTES, or transport/link/rx/max_message_size)",
            ),
        }
    }
}

/// How many messages of one face a session dropped since its link came up, by what they were:
/// what says which of them the log is told of. Empty in a build without the `log` feature.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DroppedLog {
    /// The kinds no reader was found for so far, a bit each: a kind has five bits on the wire.
    #[cfg(feature = "log")]
    kinds: u32,
    /// The messages of a kind or a value not read, the replies and the ends of replies dropped so
    /// far, then the subscribers, the queryables, the tokens, the keys and the queries refused a row.
    #[cfg(feature = "log")]
    dropped: [u32; 8],
    /// The messages sent in fragments that were refused a buffer, and those past the longest a
    /// session rejoins: counted to the most 16 bits hold, whose doublings end at 32,768.
    #[cfg(feature = "log")]
    chains: [u16; 2],
}

impl DroppedLog {
    /// Whether the build's log is told of a dropped message at all: what a caller asks before it
    /// looks for one.
    pub const WRITES: bool = cfg!(feature = "log");

    /// Count `what`, and how many of its kind of drop were counted, itself included, where the
    /// log is told of it: `None` for a repeat between two doublings, and always in a build
    /// without the `log` feature.
    ///
    /// An Interest past the rows is counted by the peer's side, whose caller says the first since
    /// the link came up, and no more.
    pub fn count(&mut self, what: &Dropped) -> Option<u32> {
        #[cfg(feature = "log")]
        {
            let (at, first) = match what {
                Dropped::Undecoded(undecoded) => {
                    let kind = 1u32 << (undecoded.kind & 0x1F);
                    let first = self.kinds & kind == 0;
                    self.kinds |= kind;
                    (0, first)
                }
                // Beside the kinds not read, whose own bits say the first of each.
                Dropped::Unread => (0, false),
                Dropped::Reply(_) | Dropped::ReplyKey(_) => (1, false),
                Dropped::RepliesEnd(_) => (2, false),
                Dropped::Declaration(DeclKind::Subscriber) => (3, false),
                Dropped::Declaration(DeclKind::Queryable) => (4, false),
                Dropped::Declaration(DeclKind::Token) => (5, false),
                // One count, as each is a key the session does not hold of its peer.
                Dropped::KeyId | Dropped::KeyNumber(_) | Dropped::KeyLength(_) => (6, false),
                Dropped::Query(_) => (7, false),
                Dropped::Interest => return Some(1),
                Dropped::Fragments | Dropped::Overlong => {
                    let [refused, overlong] = &mut self.chains;
                    let so_far = if matches!(what, Dropped::Fragments) {
                        refused
                    } else {
                        overlong
                    };
                    *so_far = so_far.saturating_add(1);
                    return so_far.is_power_of_two().then_some(u32::from(*so_far));
                }
                // The group's member table counts these.
                Dropped::Member { so_far, .. } => {
                    return so_far.is_power_of_two().then_some(*so_far)
                }
            };
            let so_far = self.dropped.get_mut(at)?;
            *so_far = so_far.saturating_add(1);
            (first || so_far.is_power_of_two()).then_some(*so_far)
        }
        #[cfg(not(feature = "log"))]
        {
            let _ = what;
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{DeclKind, Dropped, DroppedLog, RequestId, Undecoded};

    /// A declaration of each kind, refused a row.
    const REFUSED: [Dropped; 3] = [
        Dropped::Declaration(DeclKind::Subscriber),
        Dropped::Declaration(DeclKind::Queryable),
        Dropped::Declaration(DeclKind::Token),
    ];

    /// The node of id 1, 2, 3, turned away as the group's `so_far`-th.
    fn turned_away(so_far: u32) -> Dropped {
        Dropped::Member {
            zid: [1, 2, 3].into(),
            so_far,
        }
    }

    fn ending(kind: u8, bytes: usize) -> Dropped {
        Dropped::Undecoded(Undecoded {
            kind,
            bytes,
            broken: true,
            ends_link: true,
        })
    }

    fn kind(kind: u8) -> Dropped {
        Dropped::Undecoded(Undecoded {
            kind,
            bytes: 2,
            broken: false,
            ends_link: false,
        })
    }

    /// A peer that repeats one message is told of at the first and at each doubling, each kind of
    /// drop counted apart. Turned red by a count that tells every message, or one counter for all.
    #[cfg(feature = "log")]
    #[test]
    fn a_repeat_is_told_at_each_doubling() {
        let mut log = DroppedLog::default();
        let answers = [kind(0x17), Dropped::Reply(999), Dropped::RepliesEnd(999)];
        let refused = REFUSED.into_iter().chain([
            Dropped::KeyNumber(9),
            Dropped::Query(999),
            Dropped::Fragments,
            Dropped::Overlong,
        ]);
        for what in answers.into_iter().chain(refused) {
            let told: alloc::vec::Vec<u32> = (0..9).filter_map(|_| log.count(&what)).collect();
            assert_eq!(told, [1, 2, 4, 8], "{what}");
        }
        let mut log = DroppedLog::default();
        let told = [Dropped::Unread; 9].map(|what| log.count(&what));
        let told: alloc::vec::Vec<u32> = told.into_iter().flatten().collect();
        assert_eq!(told, [1, 2, 4, 8], "{}", Dropped::Unread);
        let told: alloc::vec::Vec<u32> = (1..10)
            .filter_map(|so_far| log.count(&turned_away(so_far)))
            .collect();
        assert_eq!(told, [1, 2, 4, 8], "as the member table counts them");
    }

    /// The first message of each kind the build does not read is told, wherever the count stands.
    /// Turned red by a count that reads no kind.
    #[cfg(feature = "log")]
    #[test]
    fn each_kind_not_read_is_told_once_whatever_the_count() {
        let mut log = DroppedLog::default();
        let told = [0x17, 0x17, 0x17, 0x18, 0x18, 0x00].map(|id| log.count(&kind(id)));
        assert_eq!(told, [Some(1), Some(2), None, Some(4), None, Some(6)]);
    }

    /// A message that is read and lost is counted; an Interest that is answered, an end that carries
    /// nothing and a node that is no member are none. Turned red by a kind on the wrong side.
    #[test]
    fn a_message_goes_with_each_drop_but_an_end_an_interest_and_a_node() {
        let lost = [
            kind(0x17),
            Dropped::Reply(999),
            Dropped::ReplyKey(999),
            Dropped::KeyId,
            Dropped::KeyNumber(9),
            Dropped::KeyLength(1025),
            Dropped::Unread,
            Dropped::Query(999),
            Dropped::Fragments,
            Dropped::Overlong,
        ];
        assert!(lost.iter().chain(&REFUSED).all(Dropped::loses_a_message));
        for none in [
            Dropped::RepliesEnd(999),
            Dropped::Interest,
            turned_away(1),
            ending(0x17, 2),
        ] {
            assert!(!none.loses_a_message(), "{none}");
        }
    }

    /// A build that writes no log counts nothing and keeps nothing for it.
    #[cfg(not(feature = "log"))]
    #[test]
    fn a_build_without_the_log_keeps_nothing() {
        let mut log = DroppedLog::default();
        assert_eq!(log.count(&kind(0x17)), None);
        assert_eq!(log.count(&Dropped::Reply(999)), None);
        assert_eq!(core::mem::size_of::<DroppedLog>(), 0);
    }

    /// A message whose id names no kind is an error, and nothing else is: a kind the build does
    /// not read, of each of the seven ids, and an answer nobody waits for are warnings. Turned red
    /// by a level that reads the kind the wrong way round, or a range of kinds that leaves one out.
    #[test]
    fn only_an_id_that_names_no_kind_is_an_error() {
        for id in 0..0x20u8 {
            assert_eq!(
                kind(id).is_error(),
                !(0x19..=0x1F).contains(&id),
                "id {id:#04x}"
            );
        }
        assert!(ending(0x17, 2).is_error());
        assert!(!Dropped::Reply(999).is_error());
        assert!(!Dropped::RepliesEnd(999).is_error());
        assert!(REFUSED.iter().all(|refused| !refused.is_error()));
        assert!(!Dropped::KeyId.is_error());
        assert!(!Dropped::KeyLength(1025).is_error());
        assert!(!Dropped::Interest.is_error());
        assert!(!Dropped::Query(999).is_error());
        assert!(!Dropped::Unread.is_error());
        assert!(!turned_away(1).is_error());
        assert!(!Dropped::Fragments.is_error());
        assert!(!Dropped::Overlong.is_error());
    }

    /// The first message past the longest a session rejoins is told whatever was refused a buffer
    /// before it, and the two counts take the bytes one took. Turned red by one count for both,
    /// which leaves the third drop untold, or by a face's row that grows with it.
    #[cfg(feature = "log")]
    #[test]
    fn the_first_overlong_message_is_told_behind_two_refused_a_buffer() {
        let mut log = DroppedLog::default();
        let told = [Dropped::Fragments, Dropped::Fragments, Dropped::Overlong];
        assert_eq!(
            told.map(|what| log.count(&what)),
            [Some(1), Some(2), Some(1)]
        );
        assert_eq!(core::mem::size_of::<DroppedLog>(), 40);
    }

    /// A chain that ended for want of a buffer, or past the bound, is a message lost here; one its
    /// link or its sender ended is not. Turned red by an end read as the other, or by a loss of the
    /// link counted as a drop of the session's.
    #[cfg(feature = "storage-profile")]
    #[test]
    fn a_chain_ended_here_names_the_drop_and_one_ended_by_its_link_names_none() {
        use crate::driver_loop::ReassemblyDropReason as Why;
        assert_eq!(
            Dropped::of_chain(Why::PoolExhausted),
            Some(Dropped::Fragments)
        );
        assert_eq!(
            Dropped::of_chain(Why::CapacityOverflow),
            Some(Dropped::Overlong)
        );
        for why in [
            Why::OutOfOrder,
            Why::SenderDropped,
            Why::Superseded,
            Why::MissingStartMarker,
        ] {
            assert_eq!(Dropped::of_chain(why), None, "{why:?}");
        }
    }

    /// Each drop names what was dropped: the id or the kind and the bytes that went with it, or the
    /// request.
    #[test]
    fn each_drop_names_what_was_dropped() {
        for broken in [false, true] {
            assert_eq!(
                alloc::format!(
                    "{}",
                    Dropped::Undecoded(Undecoded {
                        kind: 0x17,
                        bytes: 2,
                        broken,
                        ends_link: false,
                    })
                ),
                "dropped a network message of id 0x17, which names no kind, and what followed it \
                 in its frame, 2 bytes in all",
                "broken: {broken}"
            );
        }
        assert_eq!(
            alloc::format!("{}", ending(0x08, 2)),
            "ends, not reading a network message of id 0x08, which names no kind, and what \
             followed it in its frame, 2 bytes in all"
        );
        assert_eq!(
            alloc::format!("{}", kind(0x1F)),
            "dropped a network message of kind 0x1f, which this build does not read, and what \
             followed it in its frame, 2 bytes in all"
        );
        assert_eq!(
            alloc::format!(
                "{}",
                Dropped::Undecoded(Undecoded {
                    kind: 0x1D,
                    bytes: 2,
                    broken: true,
                    ends_link: false,
                })
            ),
            "dropped a network message of kind 0x1d, which this build cannot decode, and what \
             followed it in its frame, 2 bytes in all"
        );
        assert_eq!(
            alloc::format!("{}", Dropped::Reply(999)),
            "dropped a reply to request 999, which no query waits for"
        );
        assert_eq!(
            alloc::format!("{}", Dropped::RepliesEnd(999)),
            "dropped the end of the replies to request 999, which no query waits for"
        );
        assert_eq!(
            alloc::format!("{}", Dropped::ReplyKey(999)),
            "dropped a reply to request 999, on a key its query does not ask for"
        );
    }

    /// A drop's line of the log is whole in a message of the default `LOG_MESSAGE_BYTES` behind the
    /// longest name of a link over IPv6 and ahead of a count of four digits, whatever ids it names.
    #[test]
    fn no_drops_line_is_cut() {
        const LINE: usize = 256;
        let around = "link to tcp/[2001:db8:85a3:1234:5678:8a2e:3700:7334]:65535: ; 4096 so far";
        let named = [
            ending(0x18, 65_535),
            Dropped::Undecoded(Undecoded {
                kind: 0x1F,
                bytes: 65_535,
                broken: true,
                ends_link: false,
            }),
            Dropped::Reply(RequestId::MAX),
            Dropped::ReplyKey(RequestId::MAX),
            Dropped::RepliesEnd(RequestId::MAX),
            Dropped::KeyId,
            Dropped::Unread,
            Dropped::Interest,
            Dropped::Query(RequestId::MAX),
            Dropped::Member {
                zid: [0xFF; 16].into(),
                so_far: 1,
            },
            Dropped::Fragments,
            Dropped::Overlong,
        ];
        for what in named.into_iter().chain(REFUSED) {
            let text = alloc::format!("{what}");
            assert!(
                around.len() + text.len() <= LINE,
                "{} B: {text}",
                text.len()
            );
        }
    }

    /// A declaration refused a row names its kind, each limit that bounds the rows and what the
    /// session then does without it; a token's says what an advanced subscriber does too. Turned red
    /// by two kinds of one text.
    #[test]
    fn a_refused_declaration_names_its_kind_and_what_goes_without_it() {
        let what = [
            ("a peer's subscriber (", "every put is sent to the peer"),
            ("a peer's queryable (", "every get is asked of the peer"),
            (
                "a peer's liveliness token (",
                "liveliness subscribers miss it, advanced ones query all",
            ),
        ];
        for (refused, (named, so)) in REFUSED.iter().zip(what) {
            let text = alloc::format!("{refused}");
            assert!(text.starts_with("kept no row of "), "{text}");
            assert!(text.contains(named) && text.ends_with(so), "{text}");
            let limits = "(MAX_REMOTE_DECLS, SESSION_MAX_REMOTE_DECLS, KEY_ARENA_BYTES ";
            assert!(text.contains(limits), "{text}");
        }
    }

    /// A key refused a row names each limit that bounds the keys and what the session then does
    /// without the id.
    #[test]
    fn a_refused_key_names_the_limits_it_was_past() {
        let text = alloc::format!("{}", Dropped::KeyId);
        assert!(
            text.starts_with("kept no row of a peer's key id "),
            "{text}"
        );
        for limit in [
            "(MAX_PEER_KEYEXPR_ALIASES, ",
            " SESSION_MAX_PEER_KEYEXPR_ALIASES, ",
            " KEY_ARENA_BYTES ",
        ] {
            assert!(text.contains(limit), "{text}");
        }
        assert!(text.ends_with("that name it are dropped"), "{text}");
    }

    /// A message on a key the session's key arena has no room for says how long the key was and which
    /// limit bounds them, and is counted with the keys kept no row of. Turned red by a count of its
    /// own, which every face's row would grow by.
    #[test]
    fn a_message_on_a_key_with_no_room_names_its_length_and_the_limit() {
        let past = Dropped::KeyLength(1025);
        let text = alloc::format!("{past}");
        assert!(
            text.starts_with("dropped a put, a query or a reply on a key of 1025 bytes"),
            "{text}"
        );
        assert!(text.ends_with("(KEY_ARENA_BYTES)"), "{text}");
        #[cfg(feature = "log")]
        {
            let mut log = DroppedLog::default();
            assert_eq!(log.count(&Dropped::KeyId), Some(1));
            assert_eq!(log.count(&past), Some(2));
            assert_eq!(log.count(&past), None);
        }
    }

    /// An Interest refused a row names each limit that bounds them and what its asker does or
    /// misses, a publisher's and a querier's each.
    #[test]
    fn a_refused_interest_names_the_limits_it_was_past() {
        let text = alloc::format!("{}", Dropped::Interest);
        assert!(
            text.starts_with("kept no row of a peer's Interest "),
            "{text}"
        );
        for limit in [
            "(MAX_INBOUND_SUB_INTERESTS, ",
            " SESSION_MAX_INBOUND_SUB_INTERESTS, ",
            " KEY_ARENA_BYTES ",
        ] {
            assert!(text.contains(limit), "{text}");
        }
        let so = "puts may go unheard, queriers miss complete queryables";
        assert!(text.ends_with(so), "{text}");
    }

    /// A node a group has no row for names the limit it was past and what follows, and a message with
    /// no buffer what was dropped.
    #[test]
    fn a_node_and_a_message_turned_away_say_what_is_lost() {
        let text = alloc::format!("{}", turned_away(1));
        assert!(text.starts_with("turned away node 30201, "), "{text}");
        assert!(text.contains("(MAX_GROUP_MEMBERS, "), "{text}");
        assert!(text.ends_with("until a member leaves"), "{text}");
        let text = alloc::format!("{}", Dropped::Fragments);
        assert!(
            text.starts_with("dropped a message sent in fragments"),
            "{text}"
        );
        let text = alloc::format!("{}", Dropped::Overlong);
        assert!(
            text.starts_with("dropped a message sent in fragments")
                && text.contains("(PICO_FRAG_MAX_BYTES, "),
            "{text}"
        );
    }

    /// A query refused a row names its request, the limit it was past and what its requester hears.
    #[test]
    fn a_refused_query_names_its_request_and_the_limit_it_was_past() {
        let text = alloc::format!("{}", Dropped::Query(999));
        assert!(
            text.starts_with("refused the query of request 999"),
            "{text}"
        );
        assert!(text.contains("(MAX_PENDING_FINALS)"), "{text}");
        assert!(text.ends_with("answered with an error"), "{text}");
    }
}
