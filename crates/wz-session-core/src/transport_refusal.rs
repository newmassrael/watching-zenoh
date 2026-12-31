// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Why a session's transport brought up no link, listener or group ([`TransportRefusal`]), and
//! why one endpoint could not be used ([`EndpointRefusal`], [`Refusal`]): values of a few words
//! the session keeps with a face's life and ends with, so they are the core's, beside the life
//! that decides them. A runtime reads its own facts into them (a dial's text refused
//! ([`DialRefused`]), a stack that opened no link ([`LinkOpenError`]), a spawn refused).

use wz_link_cause::LinkCause;
#[cfg(feature = "call-cause")]
use wz_link_cause::LinkCauseKind;
use wz_runtime_core::error::SpawnRefusal;

use crate::caps;
use crate::close_reason::CloseReason;
use crate::group_locator::GroupLocatorError;
#[cfg(feature = "call-cause")]
use crate::link_restriction::LinkSlot;

/// An endpoint a session could not use, at its open or at a later dial: which endpoint, by its
/// row of the config, and why.
// Typed and not a text: the C ABIs answer a refusal with a code and never read its words, so the
// formatter is linked only into a program that prints one (`Display`). The endpoint is named by
// its row and not by a copy of its text, so a refusal is a value of a few words wherever a `?`
// moves it, and the text is read where the refusal is reported, from the config it came from
// (`Self::reads_as`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EndpointRefusal {
    /// The endpoint, by its row of the config; [`EndpointAt::Unnamed`] when the refusal is the
    /// session's and names no endpoint ([`Refusal::LinkLost`]).
    pub endpoint: EndpointAt,
    /// Why it could not be used.
    pub why: Refusal,
    /// Why, as a program is told it: `why`'s own cause ([`Refusal::link_cause`]), or what the
    /// endpoint's link was told of its handshake's end ([`Refusal::handshake_cause`]).
    #[cfg(feature = "call-cause")]
    pub cause: LinkCause,
    /// The slot the links of the endpoint `cause` is of are numbered by: `endpoint`'s, but where it
    /// was left unanswered after another try was answered ([`Self::or_answered`]).
    #[cfg(feature = "call-cause")]
    pub slot: Option<LinkSlot>,
}

impl EndpointRefusal {
    /// The refusal of the endpoint `endpoint` names, for `why`.
    pub const fn new(endpoint: EndpointAt, why: Refusal) -> Self {
        Self {
            endpoint,
            why,
            #[cfg(feature = "call-cause")]
            cause: why.link_cause(),
            #[cfg(feature = "call-cause")]
            slot: endpoint.slot(),
        }
    }

    /// The refusal, told as `cause`, which its link was told and `why` does not hold.
    #[cfg(feature = "call-cause")]
    pub const fn told_as(mut self, cause: LinkCause) -> Self {
        self.cause = cause;
        self
    }

    /// The refusal, of the endpoint `endpoint` names.
    pub const fn named(mut self, endpoint: EndpointAt) -> Self {
        self.endpoint = endpoint;
        #[cfg(feature = "call-cause")]
        {
            self.slot = endpoint.slot();
        }
        self
    }

    /// The refusal, told by what `before`, that of the try before it, was answered, where this one
    /// was answered nothing: the try an open's own deadline cuts says nothing of why the open came to
    /// no link. Why the endpoint could not be used stays this one's.
    #[cfg(feature = "call-cause")]
    #[must_use]
    pub fn or_answered(self, before: &Self) -> Self {
        let answered = before.cause.is_stated() && before.cause.kind != LinkCauseKind::Timeout;
        if self.cause.kind != LinkCauseKind::Timeout
            || !answered
            || matches!(before.why, Refusal::LinkLost)
        {
            return self;
        }
        Self {
            cause: before.cause,
            slot: before.slot,
            ..self
        }
    }

    /// The refusal as the library's log tells it, its endpoint left out: the word of why, then
    /// what its link was told of the handshake's end where that says more, such as a peer that
    /// closed it for want of room and not of right.
    pub const fn told(&self) -> EndpointRefusalTold<'_> {
        EndpointRefusalTold(self)
    }

    /// The refusal as a program prints it, `text` being its endpoint's: the text of the row the
    /// refusal names in the config the session was opened with, the text the program named for
    /// one named apart, empty for none.
    pub fn reads_as<'a>(&self, text: &'a str) -> RefusalRead<'a> {
        RefusalRead {
            text,
            why: self.why,
        }
    }
}

/// Which endpoint a refusal names: its row of one of the config's lists, where its text is, and
/// not the text. The rows are the config's, in its order: the endpoints to dial, those to listen
/// on, the groups to join.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndpointAt {
    /// None: the refusal is the session's ([`Refusal::LinkLost`]).
    Unnamed,
    /// The endpoint in this row of the config's endpoints to dial.
    Dial(usize),
    /// The endpoint in this row of the config's endpoints to listen on.
    Listen(usize),
    /// The group in this row of the config's groups to join.
    Group(usize),
    /// An endpoint named apart from the config, after the open, to the door that refused it (a
    /// face the program attached): the program that named it holds its text.
    Named,
}

impl EndpointAt {
    /// The slot the links of the endpoint are numbered by; none for an endpoint of no row, or of a
    /// row past those the build numbers.
    #[cfg(feature = "call-cause")]
    pub const fn slot(self) -> Option<LinkSlot> {
        match self {
            EndpointAt::Dial(row) => LinkSlot::dial(row),
            EndpointAt::Listen(row) => LinkSlot::listener(row),
            EndpointAt::Group(row) => LinkSlot::group(row),
            EndpointAt::Unnamed | EndpointAt::Named => None,
        }
    }

    /// The list of the config the endpoint is a row of, in the word a log names it with, and the
    /// row: `("dial", 2)`; an endpoint of no row is `("named", 0)`, and none `("none", 0)`.
    pub const fn row(self) -> (&'static str, usize) {
        match self {
            EndpointAt::Unnamed => ("none", 0),
            EndpointAt::Dial(row) => ("dial", row),
            EndpointAt::Listen(row) => ("listen", row),
            EndpointAt::Group(row) => ("group", row),
            EndpointAt::Named => ("named", 0),
        }
    }
}

/// A refusal read with its endpoint's text ([`EndpointRefusal::reads_as`]), as a program prints
/// it: the text, then why; why alone where the text is empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefusalRead<'a> {
    text: &'a str,
    why: Refusal,
}

/// Why an endpoint could not be used ([`EndpointRefusal`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The endpoint does not parse as a locator this build can dial or listen on.
    Locator(DialRefused),
    /// The network opened no link, listener or group for it.
    Link(LinkOpenError),
    /// The handshake ended with a close reason.
    HandshakeClosed(CloseReason),
    /// The handshake ended in the way `.0` names, which no close reason of this end's says.
    HandshakeEnded(HandshakeLoss),
    /// Nothing answered by the deadline.
    NoAnswerInTime,
    /// The endpoints to dial were to be those of the node a lookup finds, and no node answered
    /// its scouting by its timeout.
    NoNodeFound,
    /// The endpoints to dial were to be those of the node a lookup finds, and no Scout left this
    /// host to ask for one: no socket opened, or none sent it. No node was asked, so this says
    /// nothing of the nodes there are.
    ScoutNotSent,
    /// The endpoints to dial were to be those of the node a lookup finds, and every socket its
    /// Scout left by failed before a node answered. An answer had no socket to come in by, so this
    /// says nothing of the nodes there are.
    ScoutSocketsLost,
    /// The port listened and its socket broke since. Its endpoint is one this end listens on, and
    /// the links taken on it stand: the port alone is lost.
    PortBroke,
    /// The link was lost and the session dials no endpoint again.
    LinkLost,
    /// The endpoint is one to listen on, and this build does not listen.
    ListeningNotBuilt,
    /// The endpoint is a group to join, and this build joins no group.
    GroupsNotBuilt,
    /// The group was joined and its link did not open.
    GroupLinkDidNotOpen,
    /// The session would hold a group and a unicast link at once, and this build holds either its
    /// links or one group, as zenoh-pico's session holds one transport.
    GroupBesideLinks,
    /// The session would join a second group, and this build joins one at most.
    SecondGroup,
    /// The session is closed.
    SessionClosed,
    /// The session holds as many faces as `max_faces` admits.
    FacesFull,
    /// The endpoint's text is longer than a row of the session's endpoints, `MAX_LOCATOR_LEN`
    /// bytes.
    TextTooLong,
    /// The endpoint names a sealed link and states a key the link does not read, which may be a
    /// check of its peer (`crate::endpoint::EndpointView::admits_keys`). The log names the key.
    KeyUnread,
    /// The group's endpoint names no group a session joins, read before any stack is asked: it is
    /// longer than the row a member's link is reported in (`MAX_GROUP_ENDPOINT_LEN` bytes), is no
    /// multicast group, or states a key no group is joined with.
    GroupEndpoint(GroupLocatorError),
    /// The group's cap on its members (`transport/multicast/max_sessions`) is more than its
    /// member table's fixed rows hold, and the table does not grow: refused before the group is
    /// joined.
    // The cap is the config's, which the refusal is read beside.
    GroupCapBeyondTable {
        /// The rows the table holds: `MAX_GROUP_MEMBERS`, or the fewer of a table that is memory
        /// from the session's open on (`caps::INLINE_GROUP_MEMBERS`).
        rows: u32,
    },
}

/// How a handshake ended ([`Refusal::HandshakeEnded`]): one this end did not close, or one it
/// closed for what the far end answered, which its Close's reason alone does not say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum HandshakeLoss {
    /// Its link ended before the far end answered, on a cause its session was told.
    LinkLost = 0,
    /// The far end closed the link with its Close: a node that refuses the link.
    ClosedByPeer = 1,
    /// It was given up at its deadline, nothing having ended it: the far end held the link and
    /// did not answer.
    Unanswered = 2,
    /// This end refused the far end's InitAck, one of whose sizes is past the one it was offered.
    SizesRefused = 3,
    /// This end refused a message out of its step.
    MessageRefused = 4,
    /// This end refused the far end's InitAck, whose patch is newer than the one it was offered.
    PatchRefused = 5,
    /// This end refused a message only a standing session sends (a Frame, a Fragment, a KeepAlive),
    /// read where the OpenAck was due: the far end opened, and its OpenAck was lost on the way.
    OpenAckLost = 6,
    /// This end refused such a message read where the InitAck was due over a link that carries
    /// datagrams: the far end holds a session with the address this end dials from, opened by a node
    /// that is gone, and passed over the InitSyn. This end's Close ended that session.
    SessionHeld = 7,
}

impl HandshakeLoss {
    /// Whether this end refused what the far end answered: the same node would answer a second
    /// dial the same, save where it would answer anew ([`Self::answers_anew`]), and the end is told
    /// as this and not by the reason its Close carries.
    pub const fn is_refusal(self) -> bool {
        matches!(
            self,
            HandshakeLoss::SizesRefused
                | HandshakeLoss::MessageRefused
                | HandshakeLoss::PatchRefused
                | HandshakeLoss::OpenAckLost
                | HandshakeLoss::SessionHeld
        )
    }

    /// Whether what was refused was no answer to this dial, so that the same node would answer a
    /// second one otherwise: its answer was lost, or a session before this one was in its way.
    pub const fn answers_anew(self) -> bool {
        matches!(
            self,
            HandshakeLoss::OpenAckLost | HandshakeLoss::SessionHeld
        )
    }

    /// Whether an end told as this is told so over the reason of the Close this end sent for it,
    /// which says less: an answer refused, or none that came.
    pub const fn says_more_than_its_close(self) -> bool {
        self.is_refusal() || matches!(self, HandshakeLoss::Unanswered)
    }
}

/// What a link was told of the end of its handshake ([`Refusal::handshake_cause`]), read before the
/// link is let go of.
#[cfg(feature = "call-cause")]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HandshakeTold {
    /// Why the link ended.
    pub end: LinkCause,
    /// The reason the peer's Close named, as it came; none where the peer sent none.
    pub peer_close: Option<u8>,
}

impl Refusal {
    /// The refusal as its cause, one word a log names it with and no text written: the word of
    /// the cause a refusal carries where it carries one. A refusal's text is written once, by the
    /// door that hands it to a program (`Display`); a log of the core writes this.
    pub const fn cause(self) -> &'static str {
        match self {
            Refusal::Locator(why) => why.as_str(),
            Refusal::Link(why) => why.as_str(),
            Refusal::HandshakeClosed(reason) => reason.as_str(),
            Refusal::HandshakeEnded(HandshakeLoss::SizesRefused) => "handshake_sizes_refused",
            Refusal::HandshakeEnded(HandshakeLoss::MessageRefused) => "handshake_message_refused",
            Refusal::HandshakeEnded(HandshakeLoss::PatchRefused) => "handshake_patch_refused",
            Refusal::HandshakeEnded(HandshakeLoss::OpenAckLost) => "handshake_open_ack_lost",
            Refusal::HandshakeEnded(HandshakeLoss::SessionHeld) => "handshake_session_held",
            Refusal::HandshakeEnded(HandshakeLoss::LinkLost) => "handshake_link_lost",
            Refusal::HandshakeEnded(HandshakeLoss::ClosedByPeer) => "handshake_closed_by_peer",
            Refusal::HandshakeEnded(HandshakeLoss::Unanswered) => "handshake_unanswered",
            Refusal::NoAnswerInTime => "no_answer_in_time",
            Refusal::NoNodeFound => "no_node_found",
            Refusal::ScoutNotSent => "scout_not_sent",
            Refusal::ScoutSocketsLost => "scout_sockets_lost",
            Refusal::PortBroke => "port_broke",
            Refusal::LinkLost => "link_lost",
            Refusal::ListeningNotBuilt => "listening_not_built",
            Refusal::GroupsNotBuilt => "groups_not_built",
            Refusal::GroupLinkDidNotOpen => "group_link_did_not_open",
            Refusal::GroupBesideLinks => "group_beside_links",
            Refusal::SecondGroup => "second_group",
            Refusal::SessionClosed => "session_closed",
            Refusal::FacesFull => "faces_full",
            Refusal::TextTooLong => "text_too_long",
            Refusal::KeyUnread => "key_unread",
            Refusal::GroupEndpoint(why) => why.as_str(),
            Refusal::GroupCapBeyondTable { .. } => "group_cap_beyond_table",
        }
    }
}

/// A refusal as the log tells it ([`Refusal::told`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefusalTold(Refusal);

impl core::fmt::Display for RefusalTold {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.0.cause())?;
        #[cfg(feature = "log")]
        if let Refusal::Link(LinkOpenError::NotBound(code)) = self.0 {
            write!(f, "({code})")?;
        }
        Ok(())
    }
}

impl Refusal {
    /// The refusal as the log tells it: the word of its cause ([`Self::cause`]), then the code the
    /// host's system left in parentheses, where the refusal holds one.
    pub const fn told(self) -> RefusalTold {
        RefusalTold(self)
    }

    /// Why the endpoint came to no link, as a program is told it. A handshake's end says more with
    /// what its link was told ([`Self::handshake_cause`]).
    #[cfg(feature = "call-cause")]
    pub const fn link_cause(self) -> LinkCause {
        let kind = match self {
            Refusal::Link(why) => return why.link_cause(),
            Refusal::Locator(DialRefused::NoResolver) => LinkCauseKind::NameNotFound,
            Refusal::Locator(_)
            | Refusal::ListeningNotBuilt
            | Refusal::GroupsNotBuilt
            | Refusal::GroupBesideLinks
            | Refusal::SecondGroup
            | Refusal::TextTooLong
            | Refusal::KeyUnread
            | Refusal::GroupEndpoint(_)
            | Refusal::GroupCapBeyondTable { .. } => LinkCauseKind::Endpoint,
            Refusal::NoAnswerInTime
            | Refusal::NoNodeFound
            | Refusal::HandshakeEnded(HandshakeLoss::Unanswered)
            | Refusal::HandshakeClosed(CloseReason::Expired | CloseReason::Unresponsive) => {
                LinkCauseKind::Timeout
            }
            Refusal::HandshakeEnded(HandshakeLoss::ClosedByPeer) => LinkCauseKind::PeerRefused,
            Refusal::HandshakeClosed(_) => LinkCauseKind::AnswerRefused,
            Refusal::HandshakeEnded(HandshakeLoss::OpenAckLost) => LinkCauseKind::AnswerLost,
            Refusal::HandshakeEnded(HandshakeLoss::SessionHeld) => LinkCauseKind::OldSession,
            Refusal::HandshakeEnded(how) if how.is_refusal() => LinkCauseKind::AnswerRefused,
            Refusal::ScoutNotSent
            | Refusal::ScoutSocketsLost
            | Refusal::PortBroke
            | Refusal::GroupLinkDidNotOpen => LinkCauseKind::NoSocket,
            Refusal::FacesFull => LinkCauseKind::EntityLimit,
            Refusal::SessionClosed => LinkCauseKind::WrongState,
            Refusal::HandshakeEnded(_) | Refusal::LinkLost => LinkCauseKind::Other,
        };
        LinkCause::new(kind, 0)
    }

    /// Why a handshake that ended so came to no link, `told` being what its link was told of the
    /// end: the reason the peer's Close named, where it sent one and this end refused nothing
    /// before, and why the link went, where it was lost.
    #[cfg(feature = "call-cause")]
    pub fn handshake_cause(self, told: HandshakeTold) -> LinkCause {
        let of_its_own = self.link_cause();
        // This end's own judgment of what the far end sent, which its Close after says less of.
        let judged_here = match self {
            Refusal::HandshakeClosed(_) => of_its_own.kind == LinkCauseKind::AnswerRefused,
            Refusal::HandshakeEnded(how) => how.is_refusal(),
            _ => false,
        };
        if judged_here {
            return of_its_own;
        }
        if let Some(reason) = told.peer_close {
            let full =
                reason == CloseReason::MaxSessions as u8 || reason == CloseReason::MaxLinks as u8;
            let kind = if full {
                LinkCauseKind::PeerFull
            } else {
                LinkCauseKind::PeerRefused
            };
            return LinkCause::new(kind, i32::from(reason));
        }
        match self {
            // A dial whose link was never made was answered nothing, and the link says why.
            Refusal::HandshakeEnded(HandshakeLoss::LinkLost | HandshakeLoss::Unanswered)
                if told.end.is_stated() =>
            {
                told.end
            }
            _ => of_its_own,
        }
    }

    /// Whether a port or a group refused so is tried again, within the open's retry or behind the
    /// open: only for an answer of the network, which may be another later. What the config states
    /// or the build carries is no other at the next try ([`LinkOpenError::lasts`]).
    pub const fn listened_again(self) -> bool {
        matches!(self, Refusal::Link(why) if !why.lasts())
    }

    /// Whether an endpoint refused so is dialled again while the open's retry lasts. A link the
    /// memory had no room for is not, nor one whose handshake this end refused, or closed as
    /// invalid or as this node's own, for what the peer answered: the same peer would answer a
    /// second dial the same. So zenoh-pico's open marks a locator that failed for a like cause
    /// failed and tries it no more, and answers with that error over any later one
    /// (`vendor/zenoh-pico/src/transport/manager.c` @
    /// `bool _z_transport_open_error_is_retryable(z_result_t ret) {`,
    /// `vendor/zenoh-pico/src/net/session.c` @ `last_non_retryable_ret = ret;`, and
    /// `vendor/zenoh-pico/src/net/session.c` @ `return last_non_retryable_ret;`).
    pub const fn retries(self) -> bool {
        match self {
            Refusal::Link(LinkOpenError::NoMemory)
            | Refusal::HandshakeClosed(CloseReason::Invalid | CloseReason::ConnectionToSelf) => {
                false
            }
            Refusal::HandshakeEnded(how) => !how.is_refusal(),
            _ => true,
        }
    }
}

/// An endpoint's refusal as the log tells it ([`EndpointRefusal::told`]).
#[derive(Debug, Clone, Copy)]
pub struct EndpointRefusalTold<'a>(&'a EndpointRefusal);

impl core::fmt::Display for EndpointRefusalTold<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.0.why.cause())?;
        #[cfg(feature = "call-cause")]
        if self.0.cause != self.0.why.link_cause() {
            write!(f, ": {}", self.0.cause)?;
        }
        Ok(())
    }
}

/// The refusal with its endpoint named by its row ([`EndpointAt`]); [`EndpointRefusal::reads_as`]
/// reads it with the endpoint's text.
impl core::fmt::Display for EndpointRefusal {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        if !matches!(self.endpoint, EndpointAt::Unnamed) {
            write!(f, "{}: ", self.endpoint)?;
        }
        core::fmt::Display::fmt(&self.why, f)
    }
}

impl core::fmt::Display for RefusalRead<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        // An endpoint is read to a row of the session's endpoints at most, `MAX_LOCATOR_LEN`
        // bytes cut at the last whole character: one refused for its length reads as the part of
        // it a row would hold.
        let mut cut = self
            .text
            .len()
            .min(crate::locator_directory::LOCATOR_TEXT_BYTES);
        while !self.text.is_char_boundary(cut) {
            cut = cut.saturating_sub(1);
        }
        let text = self.text.get(..cut).unwrap_or_default();
        if !text.is_empty() {
            write!(f, "{text}: ")?;
        }
        core::fmt::Display::fmt(&self.why, f)
    }
}

impl core::fmt::Display for EndpointAt {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match *self {
            EndpointAt::Unnamed => f.write_str("no endpoint"),
            EndpointAt::Dial(row) => write!(f, "endpoint {row} to dial"),
            EndpointAt::Listen(row) => write!(f, "endpoint {row} to listen on"),
            EndpointAt::Group(row) => write!(f, "group {row}"),
            EndpointAt::Named => f.write_str("the endpoint named"),
        }
    }
}

impl core::fmt::Display for Refusal {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match *self {
            Refusal::Locator(why) => write!(f, "{why:?}"),
            Refusal::Link(why) => write!(f, "{why:?}"),
            Refusal::HandshakeClosed(reason) => write!(f, "the handshake ended: {reason:?}"),
            Refusal::HandshakeEnded(HandshakeLoss::LinkLost) => f.write_str("the handshake ended"),
            Refusal::HandshakeEnded(HandshakeLoss::ClosedByPeer) => {
                f.write_str("the peer closed the handshake")
            }
            Refusal::HandshakeEnded(HandshakeLoss::Unanswered) => {
                f.write_str("the handshake had no answer in time")
            }
            Refusal::HandshakeEnded(HandshakeLoss::SizesRefused) => {
                f.write_str("the peer answered the handshake with sizes past those offered")
            }
            Refusal::HandshakeEnded(HandshakeLoss::MessageRefused) => {
                f.write_str("the peer sent a message the handshake does not wait for")
            }
            Refusal::HandshakeEnded(HandshakeLoss::PatchRefused) => f.write_str(
                "the peer answered the handshake with a patch newer than the one offered",
            ),
            Refusal::HandshakeEnded(HandshakeLoss::OpenAckLost) => {
                f.write_str("the peer opened and its last answer to the handshake did not come")
            }
            Refusal::HandshakeEnded(HandshakeLoss::SessionHeld) => {
                f.write_str("the peer held an earlier session with this node's address")
            }
            Refusal::NoAnswerInTime => f.write_str("no answer in time"),
            Refusal::NoNodeFound => f.write_str("no node answered the scouting in time"),
            Refusal::ScoutNotSent => f.write_str("no Scout could be sent to look for a node"),
            Refusal::ScoutSocketsLost => {
                f.write_str("the scouting's sockets failed before a node answered")
            }
            Refusal::PortBroke => f.write_str("the socket listened on broke"),
            Refusal::LinkLost => f.write_str("the link was lost"),
            Refusal::ListeningNotBuilt => f.write_str("listening is not built"),
            Refusal::GroupsNotBuilt => f.write_str("joining a group is not built"),
            Refusal::GroupLinkDidNotOpen => f.write_str("the group's link did not open"),
            Refusal::GroupBesideLinks => f.write_str("a group beside unicast links is not built"),
            Refusal::SecondGroup => f.write_str("a second group is not built"),
            Refusal::SessionClosed => f.write_str("the session is closed"),
            Refusal::FacesFull => f.write_str("the session holds as many links as it takes"),
            Refusal::TextTooLong => write!(
                f,
                "the endpoint is longer than MAX_LOCATOR_LEN ({} bytes): raise the build's \
                 MAX_LOCATOR_LEN limit",
                caps::MAX_LOCATOR_LEN
            ),
            Refusal::KeyUnread => f.write_str("its config states a key its link does not read"),
            Refusal::GroupEndpoint(why) => write!(f, "{why}"),
            Refusal::GroupCapBeyondTable { rows } => write!(
                f,
                "transport/multicast/max_sessions asks more members than the {rows} rows of a \
                 group's table (MAX_GROUP_MEMBERS) hold, which this build does not grow"
            ),
        }
    }
}

/// Why a session's transport brought up no link, listener or group, at the session's open or at
/// a later dial or join.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransportRefusal {
    /// The configuration names no endpoint.
    NoEndpoint,
    /// An endpoint to listen on could not be listened on: it does not parse, the network opens no
    /// listener for its protocol, or the port is taken. The endpoint and the reason.
    Listen(EndpointRefusal),
    /// A group to join could not be: the network joins no group for its endpoint, or the group's
    /// link did not open. The endpoint and the reason.
    Group(EndpointRefusal),
    /// No endpoint could be dialled: each was refused, unreachable or did not complete the
    /// handshake in time. The last endpoint's reason.
    Unreachable(EndpointRefusal),
    /// The platform gave no entropy for a link's cookie key.
    EntropyUnavailable,
    /// The session's runtime had no task for a link's session or a group's.
    NoTask(SpawnRefusal),
}

impl TransportRefusal {
    /// The endpoint `at` names could not be dialled, for `why`: what the walk over a session's
    /// endpoints keeps of each endpoint it passes, the last of which the session ends with.
    pub const fn unreachable(at: EndpointAt, why: Refusal) -> Self {
        Self::Unreachable(EndpointRefusal::new(at, why))
    }

    /// Why the endpoint came to no link, as a program is told it ([`Refusal::link_cause`]).
    #[cfg(feature = "call-cause")]
    pub const fn link_cause(&self) -> LinkCause {
        match self {
            Self::Listen(refused) | Self::Group(refused) | Self::Unreachable(refused) => {
                refused.cause
            }
            Self::NoEndpoint => LinkCause::new(LinkCauseKind::Endpoint, 0),
            Self::EntropyUnavailable => LinkCause::new(LinkCauseKind::NoEntropy, 0),
            Self::NoTask(_) => LinkCause::new(LinkCauseKind::NoSocket, 0),
        }
    }
}

/// Why a dial could not even be attempted. Permanent for this endpoint text in this build, so it
/// is not retried.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialRefused {
    /// The endpoint's scheme names a link this build does not carry.
    Unsupported,
    /// The address could not be read as one this link can reach.
    BadAddress,
    /// The endpoint's address may be reached and a key of its config or its metadata states a value
    /// the key does not take. Told apart from [`Self::BadAddress`], which names no link: this one's
    /// is known and cannot open as it was stated.
    BadValue,
    /// The endpoint states a port and a host no resolver is handed: one that is neither an address
    /// nor a name, or past what a name may hold. Decided by the reader of an endpoint's text over
    /// a network that resolves names.
    NoHost {
        /// Whether the link looks its host up as it opens (`tls/`) and not as it is made, which
        /// zenoh-pico answers apart.
        as_it_opens: bool,
    },
    /// One locator of a `{ strategy, locators }` group of several: one session over several
    /// links, which a session of this runtime cannot hold. Decided by a connection manager from
    /// the list, before any dial.
    MultiLinkGroup,
    /// The node's sessions offer a width of sequence numbers the build's `sn-resolution` domain
    /// leaves out, so no endpoint can be dialled until the node's parameters change. Decided by
    /// the dialer before it opens a link.
    SnResolution,
    /// The endpoint names a host and the platform the build dials on has no resolver to turn a
    /// name into an address (`SessionLinks::RESOLVES`): what the platform can do, an image with
    /// no operating system having no resolver, and not a fault of the endpoint, which a platform
    /// with one dials. Decided by the reader of a dial's text before any dial
    /// (`wz_runtime_coop::locator_text::read_dial_target`).
    NoResolver,
}

impl DialRefused {
    /// The reason in the word a node reports it with, at `status/connect`.
    pub const fn as_str(self) -> &'static str {
        match self {
            DialRefused::Unsupported => "unsupported",
            DialRefused::BadAddress => "bad_address",
            DialRefused::BadValue => "bad_value",
            DialRefused::NoHost { .. } => "no_host",
            DialRefused::MultiLinkGroup => "multi_link_group",
            DialRefused::SnResolution => "sn_resolution",
            DialRefused::NoResolver => "no_resolver",
        }
    }
}

/// Why a stack could not open a link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkOpenError {
    /// The stack has no socket, port or buffer left to give. Worth trying
    /// again later, which is why a dial that meets it is retried.
    Exhausted,
    /// The stack cannot open a link of the locator's protocol at all (an lwIP
    /// image asked for `tcp/`), or the link's ends are longer than the build
    /// names them in (`wz_runtime_coop::udp_link::ends_fit`). Permanent for the
    /// locator: a retry would meet the same answer.
    Unsupported,
    /// The stack tried and the other end did not take the link (a TCP
    /// connection refused or unreachable). Worth trying again later.
    Refused,
    /// The local address the link binds is held by another socket (a port
    /// listened on that another holds). Worth trying again once it is let go.
    AddressInUse,
    /// A group on the port another group the session joined is on, over links
    /// that do not keep each datagram by the address it was sent to: each
    /// group's link would be handed the other's datagrams. Permanent for the
    /// session: the other group is the session's for as long as it is open.
    GroupPortShared,
    /// The memory had no room for the link's buffers or its parts. Unlike a stack out of sockets
    /// ([`Self::Exhausted`]), not tried again within the open ([`Refusal::retries`]).
    NoMemory,
    /// The host gave a port listened on no local end, for the code `.0` its system left
    /// ([`Self::with_code`]). Worth trying again, as what it stands in for is. Only a build whose
    /// log or whose program is told it holds one.
    #[cfg(any(feature = "log", feature = "call-cause"))]
    NotBound(i32),
    /// The dial came to no link for the cause `.0`, told where [`Self::Refused`] and
    /// [`Self::Exhausted`] would say less ([`Self::told_by`]). Worth trying again, as those are.
    #[cfg(feature = "call-cause")]
    NotMade(LinkCause),
}

impl LinkOpenError {
    /// This refusal of a port listened on, told by the `code` the host's call left where its own
    /// word says less: `NotBound` for one refused or out of sockets, in a build whose log or
    /// whose program is told it, and this refusal otherwise.
    #[must_use]
    pub const fn with_code(self, code: Option<i32>) -> Self {
        #[cfg(any(feature = "log", feature = "call-cause"))]
        if let (LinkOpenError::Refused | LinkOpenError::Exhausted, Some(code)) = (self, code) {
            return LinkOpenError::NotBound(code);
        }
        #[cfg(not(any(feature = "log", feature = "call-cause")))]
        let _ = code;
        self
    }

    /// Whether the endpoint is refused so for as long as the session is open: what its text states
    /// and what the links carry stay as they are, so a port listened on again or a group joined
    /// again meets the same answer.
    pub const fn lasts(self) -> bool {
        matches!(
            self,
            LinkOpenError::Unsupported | LinkOpenError::GroupPortShared
        )
    }

    /// This refusal of a dial, told by what `why` reads its stack's failure as, where its own word
    /// says less: `NotMade` for one refused, and for one out of sockets, whose kind is that whatever
    /// its number. In a build without `call-cause`, which asks nothing of `why`, and where it tells no
    /// cause, this refusal as it is.
    #[must_use]
    #[inline(always)]
    pub fn told_by(self, why: impl FnOnce() -> LinkCause) -> Self {
        #[cfg(feature = "call-cause")]
        match self {
            LinkOpenError::Refused => {
                let told = why();
                if told.is_stated() {
                    return LinkOpenError::NotMade(told);
                }
            }
            // A datagram socket meets a network with no way to the address as it is made, where a
            // stream's dial meets it as refused.
            LinkOpenError::Exhausted => {
                let told = why();
                return LinkOpenError::NotMade(match told.kind {
                    LinkCauseKind::Unreachable => told,
                    _ => LinkCause::new(LinkCauseKind::NoSocket, told.native),
                });
            }
            _ => {}
        }
        #[cfg(not(feature = "call-cause"))]
        let _ = why;
        self
    }

    /// Why the endpoint came to no link, as a program is told it.
    #[cfg(feature = "call-cause")]
    pub const fn link_cause(self) -> LinkCause {
        let (kind, native) = match self {
            LinkOpenError::NotMade(cause) => return cause,
            LinkOpenError::NotBound(code) => (LinkCauseKind::NoSocket, code),
            LinkOpenError::AddressInUse => (LinkCauseKind::NoSocket, LinkCause::ADDRESS_IN_USE),
            LinkOpenError::Exhausted | LinkOpenError::NoMemory => (LinkCauseKind::NoSocket, 0),
            LinkOpenError::Unsupported | LinkOpenError::GroupPortShared => {
                (LinkCauseKind::Endpoint, 0)
            }
            LinkOpenError::Refused => (LinkCauseKind::Refused, 0),
        };
        LinkCause::new(kind, native)
    }

    /// The cause in the word a log names it with ([`Refusal::cause`]).
    pub const fn as_str(self) -> &'static str {
        match self {
            LinkOpenError::Exhausted => "link_exhausted",
            LinkOpenError::Unsupported => "link_unsupported",
            LinkOpenError::Refused => "link_refused",
            LinkOpenError::AddressInUse => "address_in_use",
            LinkOpenError::GroupPortShared => "group_port_shared",
            LinkOpenError::NoMemory => "link_no_memory",
            #[cfg(any(feature = "log", feature = "call-cause"))]
            LinkOpenError::NotBound(_) => "not_bound",
            #[cfg(feature = "call-cause")]
            LinkOpenError::NotMade(LinkCause {
                kind: LinkCauseKind::NoSocket,
                ..
            }) => "link_exhausted",
            #[cfg(feature = "call-cause")]
            LinkOpenError::NotMade(_) => "link_refused",
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::string::ToString;

    /// A handshake the peer closed is told in the log with what the Close said: a full peer apart
    /// from one that refused this node, whose word is one, and one that ended for what its word
    /// says is told by the word alone. Turned red by a cause left out, or one written twice.
    #[cfg(feature = "call-cause")]
    #[test]
    fn a_peers_close_is_told_with_what_it_said() {
        let closed = Refusal::HandshakeEnded(HandshakeLoss::ClosedByPeer);
        let told = |reason: CloseReason| {
            let cause = closed.handshake_cause(HandshakeTold {
                peer_close: Some(reason as u8),
                ..HandshakeTold::default()
            });
            EndpointRefusal::new(EndpointAt::Dial(0), closed)
                .told_as(cause)
                .told()
                .to_string()
        };
        assert_eq!(
            told(CloseReason::MaxSessions),
            "handshake_closed_by_peer: the peer is full (native 3)"
        );
        assert_eq!(
            told(CloseReason::Invalid),
            "handshake_closed_by_peer: refused by the peer (native 2)"
        );
        let alone = EndpointRefusal::new(EndpointAt::Dial(0), closed);
        assert_eq!(alone.told().to_string(), "handshake_closed_by_peer");
    }

    /// A refusal reads as its endpoint's text, read where it is reported from the config's row it
    /// names, then why: the text cut at the last whole character within a row's length, so one
    /// refused for its length reads as the part a row would hold, and why alone for a refusal that
    /// names no endpoint, and a refusal for its length names the limit to raise. Turned red by a
    /// text read past a row's length, a cut inside a character, a separator written where there
    /// is no text, or a refusal that does not name the limit.
    #[test]
    fn a_refusal_reads_as_its_endpoints_text_to_a_rows_length() {
        let row = caps::MAX_LOCATOR_LEN;
        let mut long = std::string::String::from("udp/");
        while long.len() < row.saturating_sub(1) {
            long.push('1');
        }
        // A two-byte character across the row's end.
        long.push('\u{e9}');
        long.push_str(":7447");
        let too_long = EndpointRefusal::new(EndpointAt::Dial(0), Refusal::TextTooLong);
        assert_eq!(
            too_long.reads_as(&long).to_string(),
            std::format!(
                "{}: the endpoint is longer than MAX_LOCATOR_LEN ({row} bytes): raise the \
                 build's MAX_LOCATOR_LEN limit",
                &long[..row.saturating_sub(1)]
            )
        );
        // A refusal is text of the packaged library, which names no name of the core.
        assert!(!Refusal::TextTooLong.to_string().contains("WZ"));
        let taken = EndpointRefusal::new(
            EndpointAt::Listen(2),
            Refusal::Link(LinkOpenError::AddressInUse),
        );
        assert_eq!(
            taken.reads_as("udp/1.2.3.4:5").to_string(),
            "udp/1.2.3.4:5: AddressInUse"
        );
        let lost = EndpointRefusal::new(EndpointAt::Unnamed, Refusal::LinkLost);
        assert_eq!(lost.reads_as("").to_string(), "the link was lost");
    }

    /// A refusal names its endpoint by its row of the config's lists and holds no text: no part of
    /// it has room for a row of text, and it prints the row where no text is read. Turned red by a
    /// text kept in the refusal, or a row printed in the other role's words.
    #[test]
    fn a_refusal_names_its_endpoint_by_its_row_and_holds_no_text() {
        // Every field is named, so one added is held here too.
        let EndpointRefusal {
            endpoint,
            why,
            #[cfg(feature = "call-cause")]
            cause,
            #[cfg(feature = "call-cause")]
            slot,
        } = EndpointRefusal::new(EndpointAt::Dial(1), Refusal::NoAnswerInTime);
        assert!(core::mem::size_of_val(&endpoint) < caps::MAX_LOCATOR_LEN);
        assert!(core::mem::size_of_val(&why) < caps::MAX_LOCATOR_LEN);
        #[cfg(feature = "call-cause")]
        {
            assert!(core::mem::size_of_val(&cause) < caps::MAX_LOCATOR_LEN);
            assert!(core::mem::size_of_val(&slot) < caps::MAX_LOCATOR_LEN);
        }
        // What a transport's refusal holds beside its endpoint's.
        let beside =
            core::mem::size_of::<TransportRefusal>() - core::mem::size_of::<EndpointRefusal>();
        assert!(beside < caps::MAX_LOCATOR_LEN);
        assert_eq!(
            EndpointRefusal::new(EndpointAt::Dial(1), Refusal::NoAnswerInTime).to_string(),
            "endpoint 1 to dial: no answer in time"
        );
        assert_eq!(
            EndpointRefusal::new(EndpointAt::Listen(3), Refusal::ListeningNotBuilt).to_string(),
            "endpoint 3 to listen on: listening is not built"
        );
        assert_eq!(
            EndpointRefusal::new(EndpointAt::Group(0), Refusal::GroupsNotBuilt).to_string(),
            "group 0: joining a group is not built"
        );
        assert_eq!(
            EndpointRefusal::new(EndpointAt::Group(0), Refusal::GroupBesideLinks).to_string(),
            "group 0: a group beside unicast links is not built"
        );
        assert_eq!(
            EndpointRefusal::new(EndpointAt::Group(1), Refusal::SecondGroup).to_string(),
            "group 1: a second group is not built"
        );
        assert_eq!(
            EndpointRefusal::new(EndpointAt::Unnamed, Refusal::LinkLost).to_string(),
            "the link was lost"
        );
        assert_eq!(
            EndpointRefusal::new(EndpointAt::Dial(0), Refusal::NoNodeFound).to_string(),
            "endpoint 0 to dial: no node answered the scouting in time"
        );
        assert_eq!(
            EndpointRefusal::new(EndpointAt::Dial(0), Refusal::ScoutNotSent).to_string(),
            "endpoint 0 to dial: no Scout could be sent to look for a node"
        );
        assert_eq!(
            EndpointRefusal::new(EndpointAt::Dial(0), Refusal::ScoutSocketsLost).to_string(),
            "endpoint 0 to dial: the scouting's sockets failed before a node answered"
        );
        assert_eq!(
            EndpointRefusal::new(
                EndpointAt::Dial(0),
                Refusal::HandshakeEnded(HandshakeLoss::Unanswered)
            )
            .to_string(),
            "endpoint 0 to dial: the handshake had no answer in time"
        );
        assert_eq!(
            EndpointRefusal::new(
                EndpointAt::Dial(0),
                Refusal::HandshakeEnded(HandshakeLoss::ClosedByPeer)
            )
            .to_string(),
            "endpoint 0 to dial: the peer closed the handshake"
        );
        assert_eq!(
            EndpointRefusal::new(
                EndpointAt::Dial(0),
                Refusal::HandshakeEnded(HandshakeLoss::LinkLost)
            )
            .to_string(),
            "endpoint 0 to dial: the handshake ended"
        );
        assert_eq!(
            Refusal::HandshakeEnded(HandshakeLoss::SizesRefused).to_string(),
            "the peer answered the handshake with sizes past those offered"
        );
        assert_eq!(
            Refusal::HandshakeEnded(HandshakeLoss::MessageRefused).to_string(),
            "the peer sent a message the handshake does not wait for"
        );
        assert_eq!(
            Refusal::HandshakeEnded(HandshakeLoss::PatchRefused).to_string(),
            "the peer answered the handshake with a patch newer than the one offered"
        );
    }

    /// A link the memory had no room for and one whose handshake this end closed as invalid are
    /// not dialled again, as zenoh-pico's open tries no locator again whose open ran out of memory
    /// or read a message it does not take (`vendor/zenoh-pico/src/transport/manager.c` @
    /// `bool _z_transport_open_error_is_retryable(z_result_t ret) {`); every other refusal of
    /// a link is, a stack out of sockets and a handshake this end gave up among them. Turned red
    /// by `Refusal::retries` answering otherwise for any of them.
    #[test]
    fn a_link_with_no_memory_or_an_invalid_handshake_is_not_dialled_again() {
        assert!(!Refusal::Link(LinkOpenError::NoMemory).retries());
        assert!(!Refusal::HandshakeClosed(CloseReason::Invalid).retries());
        assert!(!Refusal::HandshakeClosed(CloseReason::ConnectionToSelf).retries());
        assert!(!Refusal::HandshakeEnded(HandshakeLoss::SizesRefused).retries());
        assert!(!Refusal::HandshakeEnded(HandshakeLoss::MessageRefused).retries());
        assert!(!Refusal::HandshakeEnded(HandshakeLoss::PatchRefused).retries());
        assert!(!Refusal::HandshakeEnded(HandshakeLoss::OpenAckLost).retries());
        assert!(!Refusal::HandshakeEnded(HandshakeLoss::SessionHeld).retries());
        for why in [
            Refusal::HandshakeClosed(CloseReason::Generic),
            Refusal::Link(LinkOpenError::Exhausted),
            Refusal::Link(LinkOpenError::Refused),
            Refusal::Link(LinkOpenError::Unsupported),
            Refusal::HandshakeEnded(HandshakeLoss::LinkLost),
            Refusal::HandshakeEnded(HandshakeLoss::ClosedByPeer),
            Refusal::HandshakeEnded(HandshakeLoss::Unanswered),
            Refusal::NoAnswerInTime,
            Refusal::LinkLost,
        ] {
            assert!(why.retries(), "{why:?}");
        }
    }

    /// A refusal is told by its cause in one word, the word of the cause it carries where it
    /// carries one, and no two causes share a word: a log of the core writes the cause and never
    /// the text. An endpoint is told by its list and its row. Turned red by a word two causes
    /// share, one a log would have to quote, or a row told in another list's word.
    #[test]
    fn a_refusal_is_told_by_its_cause_in_one_word() {
        let mut causes = std::vec![
            Refusal::HandshakeEnded(HandshakeLoss::LinkLost),
            Refusal::HandshakeEnded(HandshakeLoss::ClosedByPeer),
            Refusal::HandshakeEnded(HandshakeLoss::Unanswered),
            Refusal::HandshakeEnded(HandshakeLoss::SizesRefused),
            Refusal::HandshakeEnded(HandshakeLoss::MessageRefused),
            Refusal::HandshakeEnded(HandshakeLoss::PatchRefused),
            Refusal::HandshakeEnded(HandshakeLoss::OpenAckLost),
            Refusal::HandshakeEnded(HandshakeLoss::SessionHeld),
            Refusal::NoAnswerInTime,
            Refusal::NoNodeFound,
            Refusal::ScoutNotSent,
            Refusal::ScoutSocketsLost,
            Refusal::PortBroke,
            Refusal::LinkLost,
            Refusal::ListeningNotBuilt,
            Refusal::GroupsNotBuilt,
            Refusal::GroupLinkDidNotOpen,
            Refusal::GroupBesideLinks,
            Refusal::SecondGroup,
            Refusal::SessionClosed,
            Refusal::FacesFull,
            Refusal::TextTooLong,
            Refusal::KeyUnread,
            Refusal::GroupCapBeyondTable { rows: 32 },
            Refusal::GroupEndpoint(GroupLocatorError::TooLong),
            Refusal::GroupEndpoint(GroupLocatorError::NotAGroup),
            Refusal::GroupEndpoint(GroupLocatorError::BadValue("ttl")),
            Refusal::GroupEndpoint(GroupLocatorError::Malformed),
        ];
        #[cfg(not(feature = "multicast-locator-keys"))]
        causes.push(Refusal::GroupEndpoint(GroupLocatorError::KeyNotCarried(
            "ttl",
        )));
        causes.extend(
            [
                DialRefused::Unsupported,
                DialRefused::BadAddress,
                DialRefused::BadValue,
                DialRefused::NoHost { as_it_opens: false },
                DialRefused::MultiLinkGroup,
                DialRefused::SnResolution,
                DialRefused::NoResolver,
            ]
            .map(Refusal::Locator),
        );
        causes.extend(
            [
                LinkOpenError::Exhausted,
                LinkOpenError::Unsupported,
                LinkOpenError::Refused,
                LinkOpenError::AddressInUse,
                LinkOpenError::GroupPortShared,
                LinkOpenError::NoMemory,
                #[cfg(any(feature = "log", feature = "call-cause"))]
                LinkOpenError::NotBound(13),
            ]
            .map(Refusal::Link),
        );
        causes.extend(
            [
                CloseReason::Generic,
                CloseReason::Unsupported,
                CloseReason::Invalid,
                CloseReason::MaxSessions,
                CloseReason::MaxLinks,
                CloseReason::Expired,
                CloseReason::Unresponsive,
                CloseReason::ConnectionToSelf,
            ]
            .map(Refusal::HandshakeClosed),
        );
        let words: std::vec::Vec<&str> = causes.iter().map(|why| why.cause()).collect();
        for word in &words {
            assert!(
                !word.is_empty()
                    && word
                        .bytes()
                        .all(|byte| byte.is_ascii_lowercase() || byte == b'_'),
                "{word}"
            );
        }
        let mut distinct = words.clone();
        distinct.sort_unstable();
        distinct.dedup();
        assert_eq!(distinct.len(), words.len(), "{words:?}");
        assert_eq!(
            Refusal::Locator(DialRefused::BadAddress).cause(),
            DialRefused::BadAddress.as_str(),
            "a dial's refusal is told as status/connect tells it"
        );
        assert_eq!(EndpointAt::Dial(2).row(), ("dial", 2));
        assert_eq!(EndpointAt::Listen(1).row(), ("listen", 1));
        assert_eq!(EndpointAt::Group(0).row(), ("group", 0));
        assert_eq!(EndpointAt::Named.row(), ("named", 0));
        assert_eq!(EndpointAt::Unnamed.row(), ("none", 0));
    }

    /// A port's refusal is told by the code its host left where its own word says less, and by its
    /// word otherwise; it is tried again as the refusal it stands in for is. Turned red by a code
    /// that takes the place of an address another socket holds or of a protocol the build has no
    /// link of, or by one dropped on its way to the log.
    #[cfg(feature = "log")]
    #[test]
    fn a_ports_refusal_is_told_with_the_code_its_host_left() {
        for (refused, code, told) in [
            (LinkOpenError::Refused, Some(13), "not_bound(13)"),
            (LinkOpenError::Exhausted, Some(24), "not_bound(24)"),
            (LinkOpenError::Refused, None, "link_refused"),
            (LinkOpenError::AddressInUse, Some(98), "address_in_use"),
            (LinkOpenError::Unsupported, Some(97), "link_unsupported"),
        ] {
            let why = Refusal::Link(refused.with_code(code));
            assert_eq!(why.told().to_string(), told, "{refused:?} {code:?}");
            assert_eq!(why.retries(), Refusal::Link(refused).retries());
        }
    }

    /// A port or a group is tried again for what the network answered and for nothing its endpoint
    /// states or its build carries. Turned red by a refusal of the other kind.
    #[test]
    fn a_listener_is_tried_again_for_the_networks_refusals_alone() {
        for passes in [
            LinkOpenError::Exhausted,
            LinkOpenError::Refused,
            LinkOpenError::AddressInUse,
            LinkOpenError::NoMemory,
        ] {
            assert!(Refusal::Link(passes).listened_again(), "{passes:?}");
        }
        for lasts in [
            Refusal::Link(LinkOpenError::Unsupported),
            Refusal::Link(LinkOpenError::GroupPortShared),
            Refusal::Locator(DialRefused::BadAddress),
            Refusal::Locator(DialRefused::BadValue),
            Refusal::Locator(DialRefused::NoHost { as_it_opens: true }),
            Refusal::KeyUnread,
            Refusal::TextTooLong,
            Refusal::ListeningNotBuilt,
        ] {
            assert!(!lasts.listened_again(), "{lasts:?}");
        }
    }

    /// A build whose log is not compiled in holds no code. Turned red by a refusal that changes
    /// with one.
    #[cfg(not(any(feature = "log", feature = "call-cause")))]
    #[test]
    fn a_build_without_the_log_holds_no_code() {
        let refused = LinkOpenError::Refused.with_code(Some(13));
        assert_eq!(refused, LinkOpenError::Refused);
        assert_eq!(Refusal::Link(refused).told().to_string(), "link_refused");
    }

    /// Each reason an endpoint comes to no link is told by its own kind, with its number where one
    /// was given. Turned red by two of them told alike, or by a number let go of.
    #[cfg(feature = "call-cause")]
    #[test]
    fn each_refusal_is_told_by_its_kind_and_number() {
        let cause = LinkCause::new;
        let refused = cause(LinkCauseKind::Refused, 111);
        let dial = |why: LinkOpenError, told| Refusal::Link(why.told_by(|| told)).link_cause();
        assert_eq!(dial(LinkOpenError::Refused, refused), refused);
        let unreachable = cause(LinkCauseKind::Unreachable, 101);
        assert_eq!(dial(LinkOpenError::Refused, unreachable), unreachable);
        assert_eq!(dial(LinkOpenError::Exhausted, unreachable), unreachable);
        assert_eq!(
            dial(LinkOpenError::Exhausted, cause(LinkCauseKind::Other, 24)),
            cause(LinkCauseKind::NoSocket, 24)
        );
        assert_eq!(
            dial(LinkOpenError::Refused, LinkCause::UNSTATED),
            cause(LinkCauseKind::Refused, 0),
            "a stack that gave no number"
        );
        for (why, kind) in [
            (
                Refusal::Locator(DialRefused::NoResolver),
                LinkCauseKind::NameNotFound,
            ),
            (
                Refusal::Locator(DialRefused::BadAddress),
                LinkCauseKind::Endpoint,
            ),
            (
                Refusal::Link(LinkOpenError::Unsupported),
                LinkCauseKind::Endpoint,
            ),
            (Refusal::NoAnswerInTime, LinkCauseKind::Timeout),
            (
                Refusal::HandshakeEnded(HandshakeLoss::Unanswered),
                LinkCauseKind::Timeout,
            ),
            (
                Refusal::HandshakeEnded(HandshakeLoss::SizesRefused),
                LinkCauseKind::AnswerRefused,
            ),
            (
                Refusal::HandshakeEnded(HandshakeLoss::OpenAckLost),
                LinkCauseKind::AnswerLost,
            ),
            (
                Refusal::HandshakeEnded(HandshakeLoss::SessionHeld),
                LinkCauseKind::OldSession,
            ),
            (Refusal::GroupLinkDidNotOpen, LinkCauseKind::NoSocket),
            (Refusal::ScoutNotSent, LinkCauseKind::NoSocket),
            (Refusal::ScoutSocketsLost, LinkCauseKind::NoSocket),
            (Refusal::PortBroke, LinkCauseKind::NoSocket),
            (Refusal::FacesFull, LinkCauseKind::EntityLimit),
            (Refusal::SessionClosed, LinkCauseKind::WrongState),
        ] {
            assert_eq!(why.link_cause().kind, kind, "{why:?}");
        }
        let bound = LinkOpenError::Refused.with_code(Some(13));
        assert_eq!(bound.link_cause(), cause(LinkCauseKind::NoSocket, 13));
        let drawn = TransportRefusal::EntropyUnavailable.link_cause();
        assert_eq!(drawn, cause(LinkCauseKind::NoEntropy, 0));
    }

    /// A handshake's end is told by the reason the peer's Close named, a node that is full apart
    /// from one that refuses, by why the link went where it was lost, and by this end's own refusal
    /// of the answer whatever came after. Turned red by a Close of no reason read as none.
    #[cfg(feature = "call-cause")]
    #[test]
    fn a_handshakes_end_is_told_by_what_its_link_was_told() {
        let closed = |reason: CloseReason| HandshakeTold {
            end: LinkCause::new(LinkCauseKind::ClosedByPeer, 0),
            peer_close: Some(reason as u8),
        };
        let by_peer = Refusal::HandshakeEnded(HandshakeLoss::ClosedByPeer);
        for (reason, kind) in [
            (CloseReason::Generic, LinkCauseKind::PeerRefused),
            (CloseReason::Unsupported, LinkCauseKind::PeerRefused),
            (CloseReason::MaxSessions, LinkCauseKind::PeerFull),
            (CloseReason::MaxLinks, LinkCauseKind::PeerFull),
        ] {
            assert_eq!(
                by_peer.handshake_cause(closed(reason)),
                LinkCause::new(kind, reason as i32)
            );
        }
        let secure = LinkCause::new(LinkCauseKind::Secure, -7);
        let lost = HandshakeTold {
            end: secure,
            peer_close: None,
        };
        for how in [HandshakeLoss::LinkLost, HandshakeLoss::Unanswered] {
            assert_eq!(
                Refusal::HandshakeEnded(how).handshake_cause(lost),
                secure,
                "{how:?}"
            );
        }
        assert_eq!(
            Refusal::HandshakeEnded(HandshakeLoss::Unanswered)
                .handshake_cause(HandshakeTold::default())
                .kind,
            LinkCauseKind::Timeout,
            "a link that says nothing of a dial no one answered"
        );
        for (how, kind) in [
            (HandshakeLoss::PatchRefused, LinkCauseKind::AnswerRefused),
            (HandshakeLoss::OpenAckLost, LinkCauseKind::AnswerLost),
            (HandshakeLoss::SessionHeld, LinkCauseKind::OldSession),
        ] {
            assert_eq!(
                Refusal::HandshakeEnded(how)
                    .handshake_cause(closed(CloseReason::Generic))
                    .kind,
                kind,
                "{how:?}"
            );
        }
    }

    /// A group refused for its cap names the key and the rows its table holds, which may be fewer
    /// than the build's bound, and the refusal widens no refusal: every build moves one as wide as
    /// the group endpoint's, whether it joins groups or not. Turned red by a refusal that reads as
    /// another one, that names the build's bound for the table's rows, or that carries more than a
    /// refusal's bytes hold.
    #[test]
    fn a_group_refused_for_its_cap_names_the_key_and_widens_no_refusal() {
        let rows = caps::MAX_GROUP_MEMBERS as u32 + 1;
        let refused =
            EndpointRefusal::new(EndpointAt::Group(0), Refusal::GroupCapBeyondTable { rows });
        assert_eq!(
            refused.to_string(),
            std::format!(
                "group 0: transport/multicast/max_sessions asks more members than the {rows} rows \
                 of a group's table (MAX_GROUP_MEMBERS) hold, which this build does not grow"
            )
        );
        assert_eq!(
            core::mem::size_of::<Refusal>(),
            core::mem::size_of::<GroupLocatorError>(),
            "no refusal is wider than the group endpoint's"
        );
    }
}
