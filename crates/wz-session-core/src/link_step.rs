// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a unicast link takes, by where it stands: one table of the link's step and the transport
//! message that came ([`judge`]), read at the one entrance of every unicast receive
//! (`drive::dispatch_unit`) off the message's header, before anything of the message is decoded,
//! recorded or handed on.
//!
//! | the link's step | the message | verdict |
//! |---|---|---|
//! | awaits one handshake message | that message | pass |
//! | awaits one handshake message | a Close | pass, but for one of a try alone |
//! | awaits one handshake message | any other, data among them | `handshake-stray-message` |
//! | awaits the message after an Init | that Init, brought twice by the link | drop |
//! | open | data, a KeepAlive, a Close | pass |
//! | open | an Init, an Open, a JOIN, a transport OAM | drop |
//! | shut | any | drop |
//!
//! Ahead of the table, a link that is given a tag passes over a handshake message, or a Close, that is
//! another session's of the same addresses by it (`crate::link_tag`, the policy
//! `datagram-close-tag`).
//!
//! What both upstreams do in each row:
//!
//! - **Awaiting.** Each step of an establishment reads one message. zenoh ends the attempt on any
//!   message but the one it reads next and closes the link with INVALID
//!   (`io/zenoh-transport/src/unicast/establishment/open.rs` @
//!   `"Received an invalid message in response to an InitSyn on {}: {:?}",`,
//!   `io/zenoh-transport/src/unicast/establishment/accept.rs` @
//!   `"Received invalid message instead of an InitSyn on {}: {:?}",`); zenoh-pico ends it with
//!   `_Z_ERR_MESSAGE_UNEXPECTED` (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
//!   `_Z_ERROR_RETURN(_Z_ERR_MESSAGE_UNEXPECTED);`). That is `fail`. Neither hands a network
//!   message to the application before the Opens were exchanged: no receive task of the link runs
//!   yet. Under `ignore` the message is dropped and the step keeps waiting, under the same deadline:
//!   the establishment's deadline is armed once for the whole of it and nothing a peer sends moves
//!   it. A Close ends the attempt with nothing written back, in both
//!   (`io/zenoh-transport/src/unicast/establishment/open.rs` @
//!   `"Received a close message (reason {}) in response to an InitSyn on: {}",`).
//!   But one that says a message or a place of one try was at fault, INVALID or EXPIRED, over a link
//!   that may bring a message twice or late, ends nothing of a dial: zenoh closes so the try it holds
//!   of an address as the next one's InitSyn comes from there, and answers that InitSyn behind the
//!   Close. The dial hears its peer until its turn is over (`SessionLinkActions::hears_past_close`).
//!   An Init the step before took and the network then repeated, the same bytes over a link that may
//!   bring a message twice, is no message of its peer's to judge under any value: an initiator drops
//!   it (`drive::step_verdict`), and an acceptor answers it by the InitAck it sent, as a peer whose
//!   first answer was lost asks again.
//! - **Open.** zenoh's receive takes a Frame, a Fragment, a Close and a KeepAlive and passes over any
//!   other message (`io/zenoh-transport/src/unicast/universal/rx.rs` @
//!   `"Transport: {}. Message handling`); zenoh-pico's clears a late Init or
//!   Open and goes on (`vendor/zenoh-pico/src/transport/unicast/rx.c` @
//!   `// Do nothing, zenoh clients are not expected to handle accept messages on established sessions`).
//!   A message dropped here is still read for its length, so one that does not decode, an id no
//!   transport message has among them, ends the session as it does in both.
//! - **Shut.** No step awaits a message before the link is up, nor once its end has begun, this
//!   side's Close handed to it or the peer's read. zenoh stops the link's receive task before it
//!   closes the link (`io/zenoh-transport/src/unicast/universal/link.rs` @
//!   `self.task_controller.terminate_all_async().await;`) and zenoh-pico frees the transport
//!   (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
//!   `void _z_unicast_transport_clear(_z_transport_unicast_t *ztu) {`), so neither reads on.
//!
//! A group has no link of its peers' and no step: a member's Frame or Fragment is read by the row
//! its JOIN wrote and one of a node with no row is dropped (`crate::multicast_rx`).
//!
//! The judgement is the receive's, ahead of the statechart: whether a message is out of its step
//! depends on the policy, which is host state, so the receive pre-classifies as it does for the
//! accept-side admission guards (`sources/session/session_fsm_unicast.scxml`, "Accept-side
//! admission guards"), and a rejection is the machine's existing `framing.error`.

use wz_codecs::wire_const;

use crate::policy::HandshakeStrayMessage;
use crate::policy_binding::in_build;

/// A transport message by what a link's step asks of it, read off its header alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Message {
    /// The initiator's first message.
    InitSyn,
    /// The acceptor's answer to it.
    InitAck,
    /// The initiator's second message, echoing the acceptor's cookie.
    OpenSyn,
    /// The acceptor's answer to it, which ends the establishment.
    OpenAck,
    /// The end of the link.
    Close,
    /// A sign of life.
    KeepAlive,
    /// What carries network messages: a Frame, a Fragment, or the bare batch of a session that
    /// frames none (`transport-lowlatency`).
    Data,
    /// Every other id: a JOIN, a transport OAM, one this protocol does not name, or no message at
    /// all.
    Other,
}

impl Message {
    /// The message the first byte of a unit names, `None` for an empty unit.
    pub const fn of_header(header: Option<u8>) -> Self {
        let Some(header) = header else {
            return Message::Other;
        };
        // An Init's A flag and an Open's are the same bit.
        let ack = header & wire_const::FLAG_T_INIT_A != 0;
        match (header & 0x1F, ack) {
            (wire_const::T_MID_INIT, false) => Message::InitSyn,
            (wire_const::T_MID_INIT, true) => Message::InitAck,
            (wire_const::T_MID_OPEN, false) => Message::OpenSyn,
            (wire_const::T_MID_OPEN, true) => Message::OpenAck,
            (wire_const::T_MID_CLOSE, _) => Message::Close,
            (wire_const::T_MID_KEEP_ALIVE, _) => Message::KeepAlive,
            (wire_const::T_MID_FRAME | wire_const::T_MID_FRAGMENT, _) => Message::Data,
            _ => Message::Other,
        }
    }

    /// Whether the message is one of the establishment's four.
    pub const fn of_handshake(self) -> bool {
        matches!(
            self,
            Message::InitSyn | Message::InitAck | Message::OpenSyn | Message::OpenAck
        )
    }
}

/// Where a link stands, by the message it takes next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkStep {
    /// The establishment waits for this message of the four.
    Awaits(Message),
    /// The session is open over the link.
    Open,
    /// The link takes nothing: it is not up yet, or its end has begun.
    Shut,
}

#[cfg(all(feature = "storage-profile", feature = "session-unicast"))]
impl LinkStep {
    /// The step the session machine's `state` stands in.
    pub fn of(state: crate::session_fsm_unicast::SessionFsmUnicastState) -> Self {
        use crate::session_fsm_unicast::SessionFsmUnicastState as S;
        // Asked first and alone: every unit of an open link is read by this answer, and the table of
        // the others lies behind it.
        if state == S::Established {
            return LinkStep::Open;
        }
        core::hint::cold_path();
        match state {
            S::SentInitSyn => LinkStep::Awaits(Message::InitAck),
            S::GotInitAck => LinkStep::Awaits(Message::OpenAck),
            #[cfg(feature = "session-unicast-accept")]
            S::AwaitingInitSyn => LinkStep::Awaits(Message::InitSyn),
            #[cfg(feature = "session-unicast-accept")]
            S::SentInitAck => LinkStep::Awaits(Message::OpenSyn),
            _ => LinkStep::Shut,
        }
    }
}

/// What the receive does with one transport message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// The step takes the message: it goes on to the checks and the machine.
    Pass,
    /// The message is out of its step and the attempt ends (`fail`).
    Reject,
    /// The step does not take the message and goes on without it.
    Drop,
    /// The message repeats the step this side's last answer answered (an InitSyn after the
    /// acceptor's InitAck, an InitAck after the initiator's OpenSyn) and that answer is sent again,
    /// as it went out (`ignore-and-replay`), where the message is the one it answers, byte for
    /// byte; the drive, which holds both, drops any other.
    Replay,
}

/// Whether `got`, arriving in the step that awaits `awaited`, is the peer repeating the step this
/// side's last answer answered: the peer's answer to it was lost or late, and the same answer
/// sent again lets the establishment go on.
pub const fn repeats_answered_step(awaited: Message, got: Message) -> bool {
    matches!(
        (awaited, got),
        (Message::OpenSyn, Message::InitSyn) | (Message::OpenAck, Message::InitAck)
    )
}

/// A word `init`, an Init as it came, is told from another by: of the same bytes, the same. A port that
/// holds one link's handshake at an address tells by it whether an InitSyn from there is that link's
/// again or begins another.
pub fn init_mark(init: &[u8]) -> u32 {
    crate::text_hash::hash_apart(0, init) as u32
}

/// The table: what a link in `step` does with `got`, under `policy`.
pub const fn judge(step: LinkStep, got: Message, policy: HandshakeStrayMessage) -> Verdict {
    match (step, got) {
        (LinkStep::Shut, _) => Verdict::Drop,
        (LinkStep::Open, got) if open_takes(got) => Verdict::Pass,
        (LinkStep::Open, _) => Verdict::Drop,
        (LinkStep::Awaits(_), Message::Close) => Verdict::Pass,
        (LinkStep::Awaits(awaited), got) => {
            if awaited as u8 == got as u8 {
                return Verdict::Pass;
            }
            match in_build(policy) {
                HandshakeStrayMessage::IgnoreAndReplay if repeats_answered_step(awaited, got) => {
                    Verdict::Replay
                }
                // The message the step awaits is still to come, whatever link this one came over.
                _ => judge_refused(policy, false),
            }
        }
    }
}

/// Whether an open session takes `got` (the table's open row): data, a KeepAlive and a Close; it
/// passes over every other message. The read of a unit an open session holds asks this alone, since
/// a session not open judged the unit by [`judge`] before it was read.
pub const fn open_takes(got: Message) -> bool {
    matches!(got, Message::Data | Message::KeepAlive | Message::Close)
}

/// The verdict on a message a step does not take, for what it is or for what it carries, when it
/// repeats no answered step: rejected under `fail` and dropped under either ignoring value, which
/// go on waiting for one they take. `is_the_last`: the message is the one the step awaits, over a
/// link that brings each message once, so its peer sends no other for the step, and a wait for one
/// ends at the deadline alone: it is rejected under every value.
///
/// An OpenSyn whose cookie the acceptor does not admit (`handshake-cookie`) is one: upstream's
/// acceptor ends the attempt with INVALID on a cookie it cannot decode or did not mint for this
/// handshake (`io/zenoh-transport/src/unicast/establishment/accept.rs` @
/// `let e = zerror!("Rejecting OpenSyn on: {}. Unknown cookie.", self.link);`). So is an InitAck
/// that enlarges what the InitSyn offered, which zenoh-pico ends the attempt on
/// (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
/// `// Any of the size parameters in the InitAck must be less or equal than the one in the InitSyn,`),
/// and an Init of either side whose stated batch the session's Open does not fit in.
pub const fn judge_refused(policy: HandshakeStrayMessage, is_the_last: bool) -> Verdict {
    match in_build(policy) {
        HandshakeStrayMessage::Fail => Verdict::Reject,
        _ if is_the_last => Verdict::Reject,
        HandshakeStrayMessage::Ignore | HandshakeStrayMessage::IgnoreAndReplay => Verdict::Drop,
    }
}

/// Whether a handshake message that reaches an open session is kept out of the session's
/// liveness and handshake records under `policy`. Upstream drops such a message too, but counts
/// it as traffic from the peer for the lease, as it counts every message; under `ignore` a late
/// Init or Open is not taken as a sign of life and records nothing, since it belongs to an
/// establishment that is over.
pub const fn established_drops_silently(policy: HandshakeStrayMessage) -> bool {
    matches!(
        in_build(policy),
        HandshakeStrayMessage::Ignore | HandshakeStrayMessage::IgnoreAndReplay
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use Message::{Close, Data, InitAck, InitSyn, KeepAlive, OpenAck, OpenSyn, Other};

    const ALL: [Message; 8] = [
        InitSyn, InitAck, OpenSyn, OpenAck, Close, KeepAlive, Data, Other,
    ];
    const HANDSHAKE: [Message; 4] = [InitSyn, InitAck, OpenSyn, OpenAck];
    const POLICIES: [HandshakeStrayMessage; 3] = [
        HandshakeStrayMessage::Fail,
        HandshakeStrayMessage::Ignore,
        HandshakeStrayMessage::IgnoreAndReplay,
    ];

    /// A step of the establishment passes the message it awaits and a Close under every value.
    /// Turned red by a step that judges either by the policy.
    #[test]
    fn a_step_takes_its_own_message_and_a_close_under_every_value() {
        for policy in POLICIES {
            for awaited in HANDSHAKE {
                let step = LinkStep::Awaits(awaited);
                assert_eq!(judge(step, awaited, policy), Verdict::Pass, "{awaited:?}");
                assert_eq!(judge(step, Close, policy), Verdict::Pass, "{awaited:?}");
            }
        }
    }

    /// Every other message of a step is rejected under `fail`, upstream's, and dropped under
    /// `ignore`: data and a KeepAlive as a handshake message of another step. Turned red by a
    /// Frame passed before the session is open.
    #[test]
    fn a_message_out_of_its_step_is_rejected_under_fail_and_dropped_under_ignore() {
        for awaited in HANDSHAKE {
            for got in ALL {
                if got == awaited || got == Close {
                    continue;
                }
                let step = LinkStep::Awaits(awaited);
                assert_eq!(
                    judge(step, got, HandshakeStrayMessage::Fail),
                    Verdict::Reject,
                    "{awaited:?} given {got:?}"
                );
                assert_eq!(
                    judge(step, got, HandshakeStrayMessage::Ignore),
                    Verdict::Drop,
                    "{awaited:?} given {got:?}"
                );
            }
        }
    }

    /// An open session takes data, a KeepAlive and a Close, and goes on past every other message,
    /// whatever the policy. Turned red by a late handshake message or a JOIN that passes or ends
    /// the session.
    #[test]
    fn an_open_session_takes_its_three_messages_and_drops_the_others() {
        for policy in POLICIES {
            for got in ALL {
                let expected = if matches!(got, Data | KeepAlive | Close) {
                    Verdict::Pass
                } else {
                    Verdict::Drop
                };
                assert_eq!(judge(LinkStep::Open, got, policy), expected, "{got:?}");
            }
        }
    }

    /// The open row the read of an open session's unit asks is the table's own: `open_takes` is
    /// `judge`'s pass of an open session for every message and value. Turned red by a message the
    /// one takes and the other drops.
    #[test]
    fn the_open_row_read_alone_is_the_tables() {
        for got in ALL {
            let takes = matches!(got, Data | KeepAlive | Close);
            assert_eq!(open_takes(got), takes, "{got:?}");
            for policy in POLICIES {
                assert_eq!(
                    judge(LinkStep::Open, got, policy) == Verdict::Pass,
                    takes,
                    "{got:?}"
                );
            }
        }
    }

    /// A link that is shut takes nothing, a Close and data among what it drops, whatever the
    /// policy. Turned red by a Frame that comes behind this side's Close and passes.
    #[test]
    fn a_shut_link_drops_every_message() {
        for policy in POLICIES {
            for got in ALL {
                assert_eq!(judge(LinkStep::Shut, got, policy), Verdict::Drop, "{got:?}");
            }
        }
    }

    /// `ignore-and-replay` answers again exactly the two repeats of an answered step (an InitSyn
    /// where the acceptor awaits the OpenSyn, an InitAck where the initiator awaits the OpenAck)
    /// and drops every other message out of its step.
    #[test]
    fn ignore_and_replay_answers_only_a_repeat_of_the_answered_step() {
        let policy = HandshakeStrayMessage::IgnoreAndReplay;
        for awaited in HANDSHAKE {
            for got in ALL {
                let expected = match (awaited, got) {
                    _ if got == awaited || got == Close => Verdict::Pass,
                    (OpenSyn, InitSyn) | (OpenAck, InitAck) => Verdict::Replay,
                    _ => Verdict::Drop,
                };
                assert_eq!(
                    judge(LinkStep::Awaits(awaited), got, policy),
                    expected,
                    "{awaited:?} given {got:?}"
                );
            }
        }
    }

    /// An awaited message refused for what it carries ends the attempt under `fail`, and under
    /// either ignoring value where its link brings no other; no value answers it again. Turned red
    /// by a step that waits on over a stream for an answer that came.
    #[test]
    fn a_refused_message_is_rejected_under_fail_and_dropped_under_either_ignore() {
        for policy in POLICIES {
            let expected = if policy == HandshakeStrayMessage::Fail {
                Verdict::Reject
            } else {
                Verdict::Drop
            };
            assert_eq!(judge_refused(policy, false), expected, "{policy:?}");
            assert_eq!(judge_refused(policy, true), Verdict::Reject, "{policy:?}");
        }
    }

    /// Only the ignoring values keep a late Init or Open out of an open session's lease.
    #[test]
    fn only_ignore_keeps_a_late_handshake_message_out_of_the_lease() {
        for policy in POLICIES {
            assert_eq!(
                established_drops_silently(policy),
                policy != HandshakeStrayMessage::Fail,
                "{policy:?}"
            );
        }
    }

    /// A header names its message whatever its other flags: the A flag alone tells an Init's and
    /// an Open's two messages apart, and every id the table does not name is the one message no
    /// step takes. Turned red by a flag read as part of the id, or an A flag read off another bit.
    #[test]
    fn a_header_names_its_message_whatever_its_other_flags() {
        for flags in [0x00u8, 0x40, 0x80, 0xC0] {
            for (id, plain, with_a) in [
                (wire_const::T_MID_OAM, Other, Other),
                (wire_const::T_MID_INIT, InitSyn, InitAck),
                (wire_const::T_MID_OPEN, OpenSyn, OpenAck),
                (wire_const::T_MID_CLOSE, Close, Close),
                (wire_const::T_MID_KEEP_ALIVE, KeepAlive, KeepAlive),
                (wire_const::T_MID_FRAME, Data, Data),
                (wire_const::T_MID_FRAGMENT, Data, Data),
                (wire_const::T_MID_JOIN, Other, Other),
                (0x1D, Other, Other),
            ] {
                assert_eq!(Message::of_header(Some(flags | id)), plain, "{id:#x}");
                assert_eq!(
                    Message::of_header(Some(flags | 0x20 | id)),
                    with_a,
                    "{id:#x}"
                );
            }
        }
        assert_eq!(Message::of_header(None), Other, "an empty unit");
    }

    /// Each state of the session machine stands in the step it waits in, and every state outside
    /// the establishment and the open session takes nothing. Turned red by a closing session that
    /// reads as open.
    #[cfg(all(feature = "storage-profile", feature = "session-unicast"))]
    #[test]
    fn each_state_of_the_machine_stands_in_its_step() {
        use crate::session_fsm_unicast::SessionFsmUnicastState as S;
        for (state, step) in [
            (S::Established, LinkStep::Open),
            (S::SentInitSyn, LinkStep::Awaits(InitAck)),
            (S::GotInitAck, LinkStep::Awaits(OpenAck)),
            #[cfg(feature = "session-unicast-accept")]
            (S::AwaitingInitSyn, LinkStep::Awaits(InitSyn)),
            #[cfg(feature = "session-unicast-accept")]
            (S::SentInitAck, LinkStep::Awaits(OpenSyn)),
            (S::Init, LinkStep::Shut),
            (S::LinkOpening, LinkStep::Shut),
            (S::Closing, LinkStep::Shut),
            (S::Closed, LinkStep::Shut),
        ] {
            assert_eq!(LinkStep::of(state), step, "{state:?}");
        }
    }
}
