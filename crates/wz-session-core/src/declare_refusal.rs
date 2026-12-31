// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Why a declaration was refused, in one shape from the tables that refuse it to the C ABI that
//! answers its code: the cause ([`Refusal`]), the step that refused it ([`DeclareRefusal`]), and
//! the statement of a call an engine carries out none of ([`StatementNotHonoured`]); and what an
//! undeclaration came to ([`Retraction`]).
//!
//! A declaration answers `Result<Id, Refusal>` across the port, so no value of an id means
//! "refused": an id is live whatever its number, and an engine is free to hand out any number,
//! 0 among them (`docs/c-abi-architecture.md`, P10). Each C ABI turns a refusal into its own
//! code in one table of its own; neither this crate nor the port names one, for the reason the port
//! names no result code at all (both ABIs typedef their result to `int8_t` and disagree about the
//! values).

use crate::registry_error::RegisterError;

/// Why an engine refused to declare an entity or to ask a request. By the time it is answered
/// nothing of the call is held, nothing was sent, and the callback the caller handed in has been
/// let go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// A table the session holds the entity in, or the key arena its key is kept in, is at the
    /// bound the session was opened with.
    TableFull,
    /// The entity's key is longer than a row of the session holds (`MAX_KEYEXPR_BYTES`).
    KeyTooLong,
    /// The session has handed out every entity id, and the entity needs one.
    NoEntityId,
    /// The session is closed.
    Closed,
    /// The session was opened held for its program to start, and is not started: its links are
    /// not opened, so a call that asks them has no one to ask.
    NotStarted,
    /// This build does not hold the plane the entity is declared on, or this engine does not carry
    /// the kind of call at all (a declaration watch on an engine that watches no peer).
    NotBuilt,
    /// The call states what this engine does not carry out (a set of links, the one node a query
    /// is addressed to); taken without it, it would be something the caller did not ask for.
    NotHonoured(StatementNotHonoured),
    /// What the request carries is past what the session's codec can put in one message.
    ExceedsCapacity,
    /// A key expression declaration the entity's key names has as many holders as its count
    /// holds, so the entity could not hold it.
    KeyHoldsFull,
    /// No place was lent for what the call keeps past it: the heap, or the place its holder lends
    /// from, had no room.
    NoRoom,
    /// What the call sends went out on no link: every link it was sent on was down or did not
    /// take it. A property of the moment: the same call made once a link takes it goes out.
    Unavailable,
    /// The session's key gate admits no local declaration on the entity's key: the key is outside
    /// the image's closed key set. Nothing of the entity was declared or told.
    KeyOutsideSet,
    /// The session's key gate admits no local declaration of the entity's kind on its key: the key
    /// is of the image's closed key set, and the image declares no entity of that kind on it.
    /// Nothing of the entity was declared or told.
    KeyRoleUndeclared,
    /// A get reached more groups than its row counts the members' Finals of: the bound of groups
    /// a session joins at once (the cooperative engine's `GROUP_FACES`), past which no group is
    /// asked.
    GroupsPastBound,
    /// The get's cancellation token was cancelling before its fan could be registered: nothing
    /// was asked, as zenoh-pico refuses a query whose token is cancelled already
    /// (`vendor/zenoh-pico/src/session/cancellation.c` @
    /// `z_result_t _z_cancellation_token_add_on_cancel_handler(`).
    Cancelled,
    /// The session's bounds allow one more, and no slot is left for it until a retraction is told:
    /// slots are kept past rows that went, each until every peer told of its row took the row's
    /// retraction. The same declaration is taken once one is, with nothing undeclared for it.
    RetractionsOwed,
}

/// A key the gate refused is named by its cause alone, of the two a caller can act on: the gate's
/// own reason (the role it was asked in, a peer's row) is counted by the gate, and carrying it here
/// would take a byte of its own beside the statement's (`docs/c-abi-architecture.md`, P10).
impl From<crate::key_gate::Refusal> for Refusal {
    fn from(reason: crate::key_gate::Refusal) -> Self {
        if reason.key_is_of_set() {
            Self::KeyRoleUndeclared
        } else {
            Self::KeyOutsideSet
        }
    }
}

impl From<StatementNotHonoured> for Refusal {
    fn from(statement: StatementNotHonoured) -> Self {
        Self::NotHonoured(statement)
    }
}

/// A registration a table of the session refused is that declaration's refusal. A key outside
/// a closed key set is one this build does not declare an entity on.
impl From<RegisterError> for Refusal {
    fn from(refused: RegisterError) -> Self {
        match refused {
            RegisterError::TableFull => Self::TableFull,
            RegisterError::KeyexprTooLong => Self::KeyTooLong,
            RegisterError::KeyNotInSet => Self::NotBuilt,
            RegisterError::IdsExhausted => Self::NoEntityId,
            // A listener's publisher or querier was undeclared: what it is declared on is gone, as
            // everything of a closed session is.
            RegisterError::OwnerGone => Self::Closed,
            RegisterError::KeyexprHoldsFull => Self::KeyHoldsFull,
            RegisterError::RetractionsOwed => Self::RetractionsOwed,
        }
    }
}

impl core::fmt::Display for Refusal {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::TableFull => "the session holds as many of these as its bounds allow",
            Self::KeyTooLong => "the key is longer than the session holds",
            Self::NoEntityId => "the session has no entity id left",
            Self::Closed => "the session is closed",
            Self::NotStarted => "the session is not started",
            Self::NotBuilt => "this build does not hold the plane the declaration needs",
            Self::NotHonoured(statement) => return core::fmt::Display::fmt(statement, f),
            Self::ExceedsCapacity => "the request is larger than the session's codec carries",
            Self::KeyHoldsFull => "a declaration the key names has no room for one more holder",
            Self::NoRoom => "no place was lent for what the call keeps",
            Self::Unavailable => "no link took what the call sends",
            Self::KeyRoleUndeclared => "the image declares no entity of this kind on the key",
            Self::KeyOutsideSet => "the key is outside the image's key set",
            Self::GroupsPastBound => "the get reached more groups than the session joins at once",
            Self::Cancelled => "the get's cancellation token was cancelled before it was asked",
            Self::RetractionsOwed => {
                "the session's room for these waits on retractions not yet told"
            }
        })
    }
}

impl core::error::Error for Refusal {}

/// Why an entity's declaration on its own key declared nothing, by the step that refused: an ABI
/// answers a refused declaration of the key at the key's own door, and a refused entity at the
/// entity's. Either way nothing is held and nothing stays declared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeclareRefusal {
    /// The declaration of the entity's own key: a key longer than a row of the session holds
    /// ([`Refusal::KeyTooLong`]), or one the session refused to declare.
    Key(Refusal),
    /// The entity itself, its key's declaration given back.
    Entity(Refusal),
    /// The entity's own id, which an entity numbered apart from its row takes between its key
    /// and its write filter: the session has handed out every one. Its key's declaration given
    /// back.
    Id,
    /// The session's links, before anything is declared: they were lost and the session refuses a
    /// write to them, and the declaration is one its ABI fails with its first send
    /// ([`KeyStated::needs_link`](crate::session_tables::own_key::KeyStated::needs_link)).
    Unlinked,
}

impl DeclareRefusal {
    /// The tables' refusal `why` of the declaration of the entity's own key.
    // Out of line, as [`Self::at_entity`]: a declaration made reads neither.
    #[cold]
    #[inline(never)]
    pub(crate) fn at_key(why: RegisterError) -> Self {
        Self::Key(Refusal::from(why))
    }

    /// The tables' refusal `why` of the entity itself.
    #[cold]
    #[inline(never)]
    pub(crate) fn at_entity(why: RegisterError) -> Self {
        Self::Entity(Refusal::from(why))
    }
}

/// A statement of a publish or a query that an engine cannot honour, by name: each is a policy of
/// the session model, off by default, that only some engines carry out. Taking the call as if
/// nothing were stated would make it something the caller did not ask for (a limited entity
/// unrestricted, a retry that never retries, a partial delivery of an all-or-none publish, a query
/// addressed to one node asked of every node), so the engine refuses it and sends or asks
/// nothing. A statement equal to the default (no set of links, no retry, not all-or-none, no
/// target) is no statement and is never refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatementNotHonoured {
    /// A set of links (policy `entity-link-restriction`).
    Links,
    /// A retry for a publish that found no room (policy `publisher-admission-retry`).
    AdmissionRetry,
    /// The all-or-none form of a publish (policy `multi-route-atomic-tx`).
    AtomicTx,
    /// The one node a query or a liveliness get (policy `targeted-query`), a publish or a
    /// publisher (policy `targeted-publication`) is addressed to.
    TargetPeer,
    /// The set of nodes a publish is addressed to, all of them or none (policy
    /// `targeted-publication`).
    #[cfg(feature = "publish-targets")]
    TargetNodes,
    /// A publish addressed to a set of nodes, one of which no link it may use reached when it was
    /// decided, or the session itself where the publish's destination or the session's policy
    /// leaves its own subscribers out: sent to none of them, links and own subscribers alike,
    /// rather than to some. Or one addressed to a list sent to the nodes of it that are reached
    /// (`TargetNodes::reached`), none of which was. Not a statement the engine lacks but the one
    /// call it could not carry out now.
    #[cfg(feature = "publish-targets")]
    NodesUnreached,
    /// A report of what became of each send of a query or a publish, link by link: an engine that
    /// cannot tell one link's send from another's would leave it empty, which reads as a call that
    /// reached no link.
    LinkReport,
    /// A get that asks to see no timestamp (policy `entity-timestamp-opt-in`), in a build that
    /// shows every one.
    HiddenTimestamp,
    /// A time of its own stated by a write of a publisher that was not declared to stamp, on a
    /// session whose `entity-timestamp-opt-in` is on.
    StampedPut,
    /// A publisher gated on each link by its history (`link-history-gate`): an engine that
    /// gates none would send a new link its live puts before the history that link owes.
    #[cfg(feature = "link-history-gate")]
    LinkHistory,
}

impl StatementNotHonoured {
    /// The answer of an engine that honours none of a publish's statements: the first one
    /// `opts` makes is refused, and a publish that states none passes. Where the session core is
    /// built without the statements (`publish-statements`), no publish states one and every one
    /// passes, with nothing read.
    #[cfg(feature = "alloc")]
    pub fn of_publish(opts: &crate::publish_options::PublishOptions) -> Result<(), Self> {
        match opts.statement() {
            None if opts.report_refused(false) => Err(Self::LinkReport),
            None => Ok(()),
            Some(stated) => Err(stated),
        }
    }

    /// The answer of an engine that does not address a publish to a set of nodes: a set `opts`
    /// names is refused, and a publish that names none passes. A build without
    /// `publish-targets` holds no set, so every publish passes, with nothing read.
    #[inline(always)]
    #[cfg(feature = "alloc")]
    pub fn of_nodes(opts: &crate::publish_options::PublishOptions) -> Result<(), Self> {
        #[cfg(feature = "publish-targets")]
        if opts.target_nodes().is_some() {
            return Err(Self::TargetNodes);
        }
        #[cfg(not(feature = "publish-targets"))]
        let _ = opts;
        Ok(())
    }

    /// The answer of an engine that honours none of a query's statements: the first one `query`
    /// makes is refused, and a query that states none passes.
    #[cfg(feature = "storage-profile")]
    pub fn of_query(query: &crate::query_parts::QueryAsk<'_>) -> Result<(), Self> {
        if query.links.is_restricted() {
            Err(Self::Links)
        } else if query.target_peer.is_some() {
            Err(Self::TargetPeer)
        } else if query.states_link_report() {
            Err(Self::LinkReport)
        } else {
            Ok(())
        }
    }

    /// The answer of an engine that asks no one node's link alone for its liveliness tokens: a get
    /// of the tokens addressed to `node` is refused, and one addressed to none passes.
    pub fn of_tokens(node: Option<&crate::session_zid::SessionZid>) -> Result<(), Self> {
        match node {
            Some(_) => Err(Self::TargetPeer),
            None => Ok(()),
        }
    }
}

impl core::fmt::Display for StatementNotHonoured {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::Links => {
                "this library does not limit a call to some of its links \
                 (policy entity-link-restriction)"
            }
            Self::AdmissionRetry => {
                "this library does not retry a publish that found no room \
                 (policy publisher-admission-retry)"
            }
            Self::AtomicTx => {
                "this library does not deliver a publish to all of its links or none \
                 (policy multi-route-atomic-tx)"
            }
            Self::TargetPeer => {
                "this library does not address a query, a liveliness get, a publish or a publisher \
                 to one node \
                 (policy targeted-query or targeted-publication)"
            }
            #[cfg(feature = "publish-targets")]
            Self::TargetNodes => {
                "this library does not address a publish to a set of nodes \
                 (policy targeted-publication)"
            }
            #[cfg(feature = "publish-targets")]
            Self::NodesUnreached => {
                "a node the publish is addressed to is reached by none of its links, \
                 so it was sent to none"
            }
            Self::LinkReport => {
                "this library does not report a query's or a publish's sends link by link"
            }
            Self::HiddenTimestamp => {
                "this library hides no timestamp from a get \
                 (policy entity-timestamp-opt-in)"
            }
            Self::StampedPut => {
                "the publisher was not declared to stamp, and its session takes a time from no \
                 other (policy entity-timestamp-opt-in)"
            }
            #[cfg(feature = "link-history-gate")]
            Self::LinkHistory => {
                "this library does not gate a publisher on each link by its history"
            }
        })
    }
}

impl core::error::Error for StatementNotHonoured {}

/// What an undeclaration found of the entity it was asked to retract, or of the key it was asked to
/// let go of, which an ABI answers its caller with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Retraction {
    /// The entity stood, and this undeclaration ended it.
    Retracted,
    /// The entity stood and this undeclaration ended it, but the one link of a client's session
    /// took no retraction of it: refused, ended, or with no room within the wait of a message that
    /// may not be dropped. Its peer may hold it still, as zenoh-pico's undeclaration whose send
    /// fails takes the entity out and answers the failure
    /// (`vendor/zenoh-pico/src/net/primitives.c` @ `ret = _Z_ERR_TRANSPORT_TX_FAILED;`).
    Unsent,
    /// A close of the session had ended it, or came before a peer was told that this undeclaration
    /// did: the call returns as one that ended it does, once its last call has returned and its
    /// callback has been let go of.
    Closed,
    /// The session holds no such entity on an open session: one already retracted, or never
    /// declared.
    Unknown,
}

impl Retraction {
    /// The answer of an undeclaration that ended the entity (`ended`), or found none of it: on a
    /// session `closed` says is closed, one a close let go of ([`Self::Closed`]).
    pub fn found(ended: bool, closed: impl FnOnce() -> bool) -> Self {
        if ended {
            Self::Retracted
        } else if closed() {
            Self::Closed
        } else {
            Self::Unknown
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::string::ToString;
    use std::vec::Vec;

    /// Each cause reads as a sentence of its own, so an error a caller logs names which one it was.
    #[test]
    fn each_cause_reads_apart() {
        let all = [
            Refusal::TableFull,
            Refusal::KeyTooLong,
            Refusal::NoEntityId,
            Refusal::Closed,
            Refusal::NotStarted,
            Refusal::NotBuilt,
            Refusal::NotHonoured(StatementNotHonoured::TargetPeer),
            Refusal::ExceedsCapacity,
            Refusal::KeyHoldsFull,
            Refusal::NoRoom,
            Refusal::Unavailable,
            Refusal::KeyOutsideSet,
            Refusal::KeyRoleUndeclared,
            Refusal::GroupsPastBound,
            Refusal::Cancelled,
            Refusal::RetractionsOwed,
        ];
        let texts: Vec<_> = all.iter().map(ToString::to_string).collect();
        for (at, text) in texts.iter().enumerate() {
            assert!(!text.is_empty());
            assert!(
                texts[at + 1..].iter().all(|other| other != text),
                "{text:?} is said twice"
            );
        }
    }

    /// A refusal of the tables keeps the step it was made at, which an ABI answers by another code.
    /// Turned red by either step's function naming the other's.
    #[test]
    fn a_registration_refused_is_answered_at_its_step() {
        assert_eq!(
            DeclareRefusal::at_key(RegisterError::KeyexprTooLong),
            DeclareRefusal::Key(Refusal::KeyTooLong)
        );
        assert_eq!(
            DeclareRefusal::at_entity(RegisterError::TableFull),
            DeclareRefusal::Entity(Refusal::TableFull)
        );
    }

    /// Each way a table of the session refuses a registration is the declaration's own refusal.
    #[test]
    fn a_registration_refused_is_the_declarations_refusal() {
        assert_eq!(Refusal::from(RegisterError::TableFull), Refusal::TableFull);
        assert_eq!(
            Refusal::from(RegisterError::KeyexprTooLong),
            Refusal::KeyTooLong
        );
        assert_eq!(Refusal::from(RegisterError::KeyNotInSet), Refusal::NotBuilt);
        assert_eq!(
            Refusal::from(RegisterError::IdsExhausted),
            Refusal::NoEntityId
        );
        assert_eq!(
            Refusal::from(RegisterError::KeyexprHoldsFull),
            Refusal::KeyHoldsFull
        );
        assert_eq!(
            Refusal::from(RegisterError::RetractionsOwed),
            Refusal::RetractionsOwed
        );
    }
}
