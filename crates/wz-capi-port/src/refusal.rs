// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Why an engine refused a declaration: [`Refusal`].
//!
//! A declaration answers `Result<Id, Refusal>` across the port, so no value of an id means
//! "refused": an id is live whatever its number, and an engine is free to hand out any number,
//! 0 among them (`docs/c-abi-architecture.md`, P10). Each C ABI turns a refusal into its own
//! code in one table of its own; this crate names none, for the reason it names no result code
//! at all (both ABIs typedef their result to `int8_t` and disagree about the values).

use wz_session_core::registry_error::RegisterError;

use crate::{LinksNotHonoured, StatementNotHonoured};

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
    /// The session holds as many of these as its bounds allow once the slots kept past those that
    /// went are counted, each kept until every peer told of its row took the row's retraction: room
    /// given back as the retractions are told, not by an undeclaration.
    RetractionsOwed,
}

/// A key the gate refused is named by its cause alone, of the two a caller can act on: the gate's
/// own reason (the role it was asked in, a peer's row) is counted by the gate, and carrying it here
/// would take a byte of its own beside the statement's (`docs/c-abi-architecture.md`, P10).
impl From<wz_session_core::key_gate::Refusal> for Refusal {
    fn from(reason: wz_session_core::key_gate::Refusal) -> Self {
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

impl From<LinksNotHonoured> for Refusal {
    fn from(links: LinksNotHonoured) -> Self {
        Self::NotHonoured(links.into())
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

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::ToString;
    use alloc::vec::Vec;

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

    /// A set of links an engine cannot honour is refused as that statement, by either name.
    #[test]
    fn a_set_of_links_not_honoured_is_that_statement() {
        assert_eq!(
            Refusal::from(LinksNotHonoured),
            Refusal::NotHonoured(StatementNotHonoured::Links)
        );
    }
}
