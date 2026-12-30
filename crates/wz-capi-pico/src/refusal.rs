// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! The code of a call the engine refused, by the door it was refused at.
//!
//! Apart from [`crate::result`] because the additional library (`wz-capi-pico-ext`) compiles that
//! file again, and that library names no crate of the engine port: this table reads the port's
//! [`Refusal`] and the doors of this build's features.

use wz_capi_port::{DeclareRefusal, Refusal};

use crate::result::{
    ZResult, ZEXT_ERR_KEY_OUTSIDE_SET, ZEXT_ERR_KEY_ROLE_UNDECLARED, ZEXT_ERR_UNSUPPORTED,
    Z_ERR_GENERIC, Z_ERR_OVERFLOW, Z_ERR_SESSION_CLOSED, Z_ERR_SYSTEM_OUT_OF_MEMORY,
    Z_ERR_TRANSPORT_TX_FAILED,
};

/// The door of the C library a declaration was refused at. zenoh-pico answers one cause
/// differently at different doors, so the code [`refusal_code`] answers is the pair's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Door {
    /// A publisher's or a querier's matching listener, with a handle or in the background
    /// (`z_publisher_declare_matching_listener`, `z_querier_declare_matching_listener` and their
    /// `_background_` forms).
    MatchingListener,
    /// The write filter a publisher or a querier is declared with (`z_declare_publisher`,
    /// `z_declare_querier`, the advanced publisher's), made after the entity's key is declared.
    WriteFilter,
    /// The declaration of a key expression, made for an entity's key or by `z_declare_keyexpr`.
    Keyexpr,
    /// A subscriber, a liveliness subscriber or a queryable, declared once its key is.
    Entity,
    /// A listener of what the peers declare (`zext_declare_declaration_listener`), wz's own door,
    /// which a build without the declaration listener has none of.
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    DeclWatch,
    /// A liveliness token, declared once its key is, which a build without liveliness has none of.
    #[cfg(feature = "liveliness")]
    Token,
    /// A get, a querier's get or a liveliness get (`z_get`, `z_querier_get`, `z_liveliness_get`),
    /// which a build without the querying end has none of.
    #[cfg(feature = "query")]
    Get,
}

#[cfg(not(feature = "call-cause"))]
pub(crate) use code_at as refusal_code;

/// The code of a call the engine refused at `door` ([`code_at`]), the cause it does not say told
/// beside it.
#[cfg(feature = "call-cause")]
#[inline(never)]
pub(crate) fn refusal_code(refusal: Refusal, door: Door) -> ZResult {
    use crate::call_cause::{because, Why};
    use wz_session_core::link::LinkCauseKind;
    let kind = kind_at(refusal, door);
    // One a link refused is told as the engine noted that link.
    let links = wz_session_core::write_failure::take().filter(|_| kind == LinkCauseKind::Other);
    because(
        code_at(refusal, door),
        links.map_or(Why::of(kind), Why::of_links),
    )
}

/// Why the engine refused a call at `door`, apart from every other cause the door answers the same
/// code for. `Unstated` where that code is the one cause's own.
#[cfg(feature = "call-cause")]
fn kind_at(refusal: Refusal, door: Door) -> wz_session_core::link::LinkCauseKind {
    use wz_session_core::link::LinkCauseKind;
    #[cfg(feature = "query")]
    let asks = door == Door::Get;
    #[cfg(not(feature = "query"))]
    let asks = {
        let _ = door;
        false
    };
    match refusal {
        // The one table a get takes a place in is that of the gets that wait for their end.
        Refusal::TableFull if asks => LinkCauseKind::PendingLimit,
        Refusal::TableFull | Refusal::NoEntityId => LinkCauseKind::EntityLimit,
        Refusal::NoRoom => LinkCauseKind::NoMemory,
        Refusal::Closed | Refusal::NotStarted => LinkCauseKind::WrongState,
        Refusal::KeyTooLong => LinkCauseKind::TooLong,
        // Of a get, what it states; a declaration is refused so by a link that took none of it.
        Refusal::ExceedsCapacity if asks => LinkCauseKind::TooLong,
        Refusal::ExceedsCapacity | Refusal::Unavailable | Refusal::GroupsPastBound => {
            LinkCauseKind::Other
        }
        Refusal::NotBuilt
        | Refusal::NotHonoured(_)
        | Refusal::KeyHoldsFull
        | Refusal::KeyOutsideSet
        | Refusal::KeyRoleUndeclared
        | Refusal::Cancelled
        | Refusal::RetractionsOwed => LinkCauseKind::Unstated,
    }
}

/// The code of a call the engine refused at `door`: this ABI's one table for the port's
/// [`Refusal`], each door's row the code zenoh-pico's own door answers for the cause. A plane the
/// build does not hold, and a statement the engine does not carry out, have no pico code at any
/// door, as zenoh-pico has neither; each is wz's [`ZEXT_ERR_UNSUPPORTED`].
///
/// Out of line: every declaring door reaches it on its refusal path only, and each copy inlined
/// there carried the whole table folded for its door.
#[inline(never)]
pub(crate) fn code_at(refusal: Refusal, door: Door) -> ZResult {
    if matches!(refusal, Refusal::NotBuilt | Refusal::NotHonoured(_)) {
        return ZEXT_ERR_UNSUPPORTED;
    }
    // zenoh-pico has no closed key set, so neither refusal of it has a pico code at any door.
    match refusal {
        Refusal::KeyOutsideSet => return ZEXT_ERR_KEY_OUTSIDE_SET,
        Refusal::KeyRoleUndeclared => return ZEXT_ERR_KEY_ROLE_UNDECLARED,
        _ => {}
    }
    // A state zenoh-pico has not: its undeclaration waits in the send until the peer's socket takes
    // the retraction. The same declaration is taken once a peer read or its link ended.
    if refusal == Refusal::RetractionsOwed {
        return crate::result::ZEXT_ERR_BUSY;
    }
    // An entity copies its key, which takes one more holder of the key's declaration, and pico
    // refuses that copy at every door with its code for a count past its bound
    // (`vendor/zenoh-pico/src/collections/refcount.c` @ `_Z_ERROR_RETURN(_Z_ERR_OVERFLOW);`).
    if refusal == Refusal::KeyHoldsFull {
        return Z_ERR_OVERFLOW;
    }
    match door {
        // A listener pico has no room for is `_Z_ERR_SYSTEM_OUT_OF_MEMORY`
        // (`vendor/zenoh-pico/src/net/filtering.c` @ `_z_write_filter_ctx_add_callback`), and one
        // asked of a session that is not open is the generic error: the door reads it as a weak
        // reference that did not upgrade (`vendor/zenoh-pico/src/api/api.c` @
        // `z_result_t z_publisher_declare_matching_listener(const z_loaned_publisher_t *publisher,`,
        // and the querier's twin).
        Door::MatchingListener => match refusal {
            Refusal::Closed => Z_ERR_GENERIC,
            _ => Z_ERR_SYSTEM_OUT_OF_MEMORY,
        },
        // A filter pico has no room for is `_Z_ERR_SYSTEM_OUT_OF_MEMORY`, and one on a session that
        // is closed is the generic error: its Interest is not registered on a closed session, and
        // the filter reads the Interest id 0 it is handed back as a failure
        // (`vendor/zenoh-pico/src/net/filtering.c` @ `if (filter->_interest_id == 0) {`), as it does
        // where a link fails the Interest's send. A key the session must declare first is refused
        // before the filter, by the key's own door.
        Door::WriteFilter => match refusal {
            Refusal::Closed | Refusal::ExceedsCapacity => Z_ERR_GENERIC,
            _ => Z_ERR_SYSTEM_OUT_OF_MEMORY,
        },
        // pico registers a key's declaration, and a token, under the session's lock taken only
        // while it is open (`vendor/zenoh-pico/src/session/resource.c` @
        // `_Z_RETURN_IF_ERR(_z_session_mutex_lock_if_open(zn));`), so a closed session refuses them
        // with `_Z_ERR_SESSION_CLOSED`. A declaration no link could carry is the failed send pico
        // answers it with.
        Door::Keyexpr => match refusal {
            Refusal::Closed => Z_ERR_SESSION_CLOSED,
            Refusal::ExceedsCapacity => Z_ERR_TRANSPORT_TX_FAILED,
            _ => Z_ERR_SYSTEM_OUT_OF_MEMORY,
        },
        #[cfg(feature = "liveliness")]
        Door::Token => code_at(refusal, Door::Keyexpr),
        // zenoh-pico has no such door: a closed session answers pico's code for one, and a table at
        // its bound the code pico answers an entity it has no room for.
        #[cfg(any(
            feature = "remote-declaration-watch",
            feature = "declarations-synced-event"
        ))]
        Door::DeclWatch => match refusal {
            Refusal::Closed => Z_ERR_SESSION_CLOSED,
            _ => Z_ERR_SYSTEM_OUT_OF_MEMORY,
        },
        // A subscriber's or a queryable's registration on a closed session comes back empty in
        // pico, which its declaration answers with `_Z_ERR_SYSTEM_OUT_OF_MEMORY` as it answers one
        // it has no room for (`vendor/zenoh-pico/src/net/primitives.c` @
        // `_z_subscription_rc_t sp_s = _z_register_subscription(_Z_RC_IN_VAL(zn), _Z_SUBSCRIBER_KIND_SUBSCRIBER, &s);`).
        // wz names the cause instead, as every other door does: an entity declared once the close
        // has begun answers `_Z_ERR_SESSION_CLOSED`, its closure let go of before it returns.
        Door::Entity => match refusal {
            Refusal::Closed => Z_ERR_SESSION_CLOSED,
            Refusal::ExceedsCapacity => Z_ERR_TRANSPORT_TX_FAILED,
            _ => Z_ERR_SYSTEM_OUT_OF_MEMORY,
        },
        // A get pico has no room to hold pending is `_Z_ERR_SYSTEM_OUT_OF_MEMORY`
        // (`vendor/zenoh-pico/src/net/liveliness.c` @ `_z_liveliness_pending_query_t *pq = _z_unsafe_liveliness_register_pending_query(zn);`),
        // one asked of a session that is closed is `_Z_ERR_SESSION_CLOSED`
        // (`vendor/zenoh-pico/src/net/primitives.c` @
        // `return _z_session_is_closed(zn) ? _Z_ERR_SESSION_CLOSED : _Z_RES_OK;`), and one larger
        // than the session's codec carries the generic error, as a publication of one is. One whose
        // request no link took answers its send's failure, as pico's get answers the send of its
        // query (`vendor/zenoh-pico/src/net/primitives.c` @
        // `ret = _z_send_n_msg(zn, &z_msg, Z_RELIABILITY_RELIABLE, _z_n_qos_get_congestion_control(qos), NULL);`),
        // which fails where its link failed the write
        // (`vendor/zenoh-pico/src/transport/common/tx.c` @
        // `_Z_RETURN_IF_ERR(_z_link_send_wbuf(ztc->_link, &ztc->_wbuf, NULL));`): pico asks a link
        // it holds, and a get on a transport that holds none asks nobody and is answered `Z_OK`.
        #[cfg(feature = "query")]
        Door::Get => match refusal {
            Refusal::Closed => Z_ERR_SESSION_CLOSED,
            Refusal::ExceedsCapacity => Z_ERR_GENERIC,
            // A get past the groups its row counts is one pico has no room to hold pending.
            Refusal::GroupsPastBound => Z_ERR_SYSTEM_OUT_OF_MEMORY,
            Refusal::Unavailable => Z_ERR_TRANSPORT_TX_FAILED,
            // A token cancelling as the get's fan is registered: pico's `_z_query` answers the
            // handler's refusal (`vendor/zenoh-pico/src/session/cancellation.c` @
            // `? Z_ERR_CANCELLED`).
            Refusal::Cancelled => crate::result::Z_ERR_CANCELLED,
            // A session held for its program to start has no link to ask: wz's own code, as every
            // call that asks its links answers it.
            Refusal::NotStarted => crate::result::ZEXT_ERR_SESSION_NOT_STARTED,
            _ => Z_ERR_SYSTEM_OUT_OF_MEMORY,
        },
    }
}

/// The code of an entity's declaration the engine refused
/// (`declare_row`), by the step that
/// refused it: the declaration of the entity's own key at the key's door, as zenoh-pico's declaring
/// call answers the declaration it makes first, and the entity at `door`. A publisher or a querier
/// that finds no id left is refused with the generic error: zenoh-pico's `_z_get_entity_id` never
/// runs out, so it has no code of its own for it. One the session's lost links cannot be told is
/// refused with `unlinked`, the code of the send the declaration makes first
/// ([`crate::session::Told`]).
pub(crate) fn declare_refusal_code(
    refused: DeclareRefusal,
    door: Door,
    unlinked: impl FnOnce() -> ZResult,
) -> ZResult {
    match refused {
        DeclareRefusal::Key(refusal) => refusal_code(refusal, Door::Keyexpr),
        #[cfg(not(feature = "call-cause"))]
        DeclareRefusal::Id => Z_ERR_GENERIC,
        #[cfg(feature = "call-cause")]
        DeclareRefusal::Id => crate::call_cause::because(
            Z_ERR_GENERIC,
            crate::call_cause::Why::of(kind_at(Refusal::NoEntityId, door)),
        ),
        DeclareRefusal::Unlinked => unlinked(),
        DeclareRefusal::Entity(refusal) => refusal_code(refusal, door),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Causes one code is answered for are told apart: a get past the ones a session holds waiting,
    /// a declaration past its table, memory not given, an id not left, and a closed session where a
    /// door answers the generic code for one. A code of one cause alone tells none. Turned red by a
    /// kind of the wrong door, or a cause that reads as the code's own.
    #[cfg(feature = "call-cause")]
    #[test]
    fn causes_that_share_a_code_are_told_apart() {
        use crate::call_cause::last;
        use crate::ffi::guarded;
        use wz_session_core::link::LinkCauseKind;

        let told = |refusal, door| {
            let code = guarded(|| refusal_code(refusal, door));
            assert_eq!(code, code_at(refusal, door));
            assert_eq!(last().result, code);
            last().why.kind
        };
        #[cfg(feature = "query")]
        assert_eq!(
            told(Refusal::TableFull, Door::Get),
            LinkCauseKind::PendingLimit
        );
        // A get's own length; a declaration's key was held to the session's before it was written.
        #[cfg(feature = "query")]
        assert_eq!(
            told(Refusal::ExceedsCapacity, Door::Get),
            LinkCauseKind::TooLong
        );
        for door in [Door::Entity, Door::Keyexpr, Door::MatchingListener] {
            assert_eq!(told(Refusal::TableFull, door), LinkCauseKind::EntityLimit);
            assert_eq!(told(Refusal::NoRoom, door), LinkCauseKind::NoMemory);
            assert_eq!(told(Refusal::Closed, door), LinkCauseKind::WrongState);
            assert_eq!(told(Refusal::KeyTooLong, door), LinkCauseKind::TooLong);
            assert_eq!(told(Refusal::KeyHoldsFull, door), LinkCauseKind::Unstated);
        }
        let code = guarded(|| {
            declare_refusal_code(DeclareRefusal::Id, Door::WriteFilter, || Z_ERR_GENERIC)
        });
        assert_eq!(code, Z_ERR_GENERIC);
        assert_eq!(last().why.kind, LinkCauseKind::EntityLimit);
    }

    /// A refused declaration of an entity's own key answers the key's door's code whatever door
    /// declared the entity, and a refused entity its own door's: a closed session is the closed
    /// code at the key and at the entity, a filter's closed session the generic error. Turned red
    /// by a `declare_refusal_code` that reads both steps at the entity's door, or an entity on a
    /// closed session answered as one with no room.
    #[test]
    fn a_refused_request_answers_the_code_of_the_step_that_refused_it() {
        const LOST: ZResult = crate::result::Z_ERR_TRANSPORT_NOT_AVAILABLE;
        let at = |refused, door| declare_refusal_code(refused, door, || LOST);
        assert_eq!(
            at(DeclareRefusal::Unlinked, Door::Entity),
            LOST,
            "a declaration no lost link can be told answers its first send's code"
        );
        assert_eq!(
            at(DeclareRefusal::Key(Refusal::Closed), Door::Entity),
            Z_ERR_SESSION_CLOSED
        );
        assert_eq!(
            at(DeclareRefusal::Entity(Refusal::Closed), Door::Entity),
            Z_ERR_SESSION_CLOSED,
            "an entity declared once the close has begun"
        );
        assert_eq!(
            at(DeclareRefusal::Key(Refusal::KeyTooLong), Door::Entity),
            Z_ERR_SYSTEM_OUT_OF_MEMORY
        );
        assert_eq!(
            at(DeclareRefusal::Entity(Refusal::KeyHoldsFull), Door::Entity),
            Z_ERR_OVERFLOW
        );
        assert_eq!(at(DeclareRefusal::Id, Door::WriteFilter), Z_ERR_GENERIC);
        assert_eq!(
            at(DeclareRefusal::Entity(Refusal::Closed), Door::WriteFilter),
            Z_ERR_GENERIC,
            "a filter refused on a closed session"
        );
        assert_eq!(
            at(DeclareRefusal::Key(Refusal::Closed), Door::WriteFilter),
            Z_ERR_SESSION_CLOSED
        );
    }

    /// A key outside a closed set and a role the image does not declare on a key of it answer
    /// wz's two codes at every door. Turned red by the two swapped, or by a door's own row read
    /// before them.
    #[test]
    fn a_closed_key_sets_refusals_answer_wzs_codes() {
        for door in [
            Door::Entity,
            Door::Keyexpr,
            Door::WriteFilter,
            Door::MatchingListener,
        ] {
            assert_eq!(
                refusal_code(Refusal::KeyOutsideSet, door),
                ZEXT_ERR_KEY_OUTSIDE_SET
            );
            assert_eq!(
                refusal_code(Refusal::KeyRoleUndeclared, door),
                ZEXT_ERR_KEY_ROLE_UNDECLARED
            );
        }
    }

    /// Each refusal at a write filter's door answers the code pico's door answers, and every code
    /// is a failure to a caller's `< 0` test: none reads as the `Z_OK` of a declaration that
    /// was never made.
    #[test]
    fn each_refusal_of_a_write_filter_answers_picos_code() {
        let at = |refusal| refusal_code(refusal, Door::WriteFilter);
        assert_eq!(at(Refusal::TableFull), Z_ERR_SYSTEM_OUT_OF_MEMORY);
        assert_eq!(at(Refusal::KeyTooLong), Z_ERR_SYSTEM_OUT_OF_MEMORY);
        assert_eq!(at(Refusal::NoEntityId), Z_ERR_SYSTEM_OUT_OF_MEMORY);
        assert_eq!(at(Refusal::Closed), Z_ERR_GENERIC);
        assert_eq!(at(Refusal::ExceedsCapacity), Z_ERR_GENERIC);
        assert_eq!(at(Refusal::NotBuilt), ZEXT_ERR_UNSUPPORTED);
    }

    /// A get pico has no room for is out of memory, one on a closed session is
    /// `Z_ERR_SESSION_CLOSED`, one whose request no link took pico's failed send, and a
    /// statement the engine does not carry out is wz's own code. Turned red by a get whose link
    /// failed its request answered as one on a transport that is not there.
    #[cfg(feature = "query")]
    #[test]
    fn each_refusal_of_a_get_answers_picos_code() {
        let at = |refusal| refusal_code(refusal, Door::Get);
        assert_eq!(at(Refusal::TableFull), Z_ERR_SYSTEM_OUT_OF_MEMORY);
        assert_eq!(at(Refusal::Closed), Z_ERR_SESSION_CLOSED);
        assert_eq!(at(Refusal::ExceedsCapacity), Z_ERR_GENERIC);
        assert_eq!(
            at(Refusal::Unavailable),
            crate::result::Z_ERR_TRANSPORT_TX_FAILED
        );
        assert_eq!(at(Refusal::NotBuilt), ZEXT_ERR_UNSUPPORTED);
        assert_eq!(
            at(Refusal::NotHonoured(
                wz_capi_port::StatementNotHonoured::TargetPeer
            )),
            ZEXT_ERR_UNSUPPORTED
        );
    }

    /// A get past the groups its row counts answers what pico answers for a get it has no room
    /// to hold pending, at the get's door and nowhere else, as no other door is refused for it.
    /// The CONTROL is a full table, which answers the same at that door. Turned red by a get door
    /// that reads the bound of groups as a refusal of its own transport or session.
    #[cfg(feature = "query")]
    #[test]
    fn a_get_past_the_groups_bound_answers_picos_out_of_memory() {
        assert_eq!(
            refusal_code(Refusal::GroupsPastBound, Door::Get),
            Z_ERR_SYSTEM_OUT_OF_MEMORY
        );
        assert_eq!(
            refusal_code(Refusal::TableFull, Door::Get),
            Z_ERR_SYSTEM_OUT_OF_MEMORY,
            "CONTROL: a full table at the same door"
        );
    }

    /// A get the engine refused for its session's life answers the code of that life at the get's
    /// door: closed for a session whose close began, and wz's own code for one held for its start.
    /// The CONTROL is a full table, which answers pico's out of memory at the same door. Turned red
    /// by a get door that reads a session not started as want of room.
    #[cfg(feature = "query")]
    #[test]
    fn a_get_refused_for_its_sessions_life_answers_that_life() {
        assert_eq!(
            refusal_code(Refusal::NotStarted, Door::Get),
            crate::result::ZEXT_ERR_SESSION_NOT_STARTED
        );
        assert_eq!(
            refusal_code(Refusal::Closed, Door::Get),
            Z_ERR_SESSION_CLOSED
        );
        assert_eq!(
            refusal_code(Refusal::TableFull, Door::Get),
            Z_ERR_SYSTEM_OUT_OF_MEMORY,
            "CONTROL: a full table at the same door"
        );
    }

    /// A get whose token was cancelling before the engine registered the get's fan answers pico's
    /// code for a cancelled token at the get's door. The CONTROL is a full table, which answers
    /// pico's out of memory at the same door. Turned red by a get door that reads the cancellation
    /// as want of room.
    #[cfg(feature = "query")]
    #[test]
    fn a_get_under_a_cancelled_token_answers_picos_cancelled() {
        assert_eq!(
            refusal_code(Refusal::Cancelled, Door::Get),
            crate::result::Z_ERR_CANCELLED
        );
        assert_eq!(
            refusal_code(Refusal::TableFull, Door::Get),
            Z_ERR_SYSTEM_OUT_OF_MEMORY,
            "CONTROL: a full table at the same door"
        );
    }

    /// A declaration whose count of holders is full refuses the entity that would hold it with
    /// pico's code for a count past its bound, at every door an entity is declared at. Turned red by
    /// a `refusal_code` that reads it as a full table (out of memory).
    #[test]
    fn a_full_count_of_holders_answers_picos_overflow_at_every_door() {
        for door in [Door::Keyexpr, Door::Entity, Door::WriteFilter] {
            assert_eq!(refusal_code(Refusal::KeyHoldsFull, door), Z_ERR_OVERFLOW);
        }
        #[cfg(feature = "liveliness")]
        assert_eq!(
            refusal_code(Refusal::KeyHoldsFull, Door::Token),
            Z_ERR_OVERFLOW
        );
        assert_eq!(
            refusal_code(Refusal::TableFull, Door::Entity),
            Z_ERR_SYSTEM_OUT_OF_MEMORY,
            "CONTROL: a full table keeps its own code"
        );
    }

    /// A declaration that finds every slot kept for retractions not yet told answers wz's code for a
    /// call to make again, at every door that declares: the slots come back as the peers read, with
    /// nothing undeclared. The CONTROL is a full table, which comes back by an undeclaration alone.
    /// Turned red by a `refusal_code` that reads the one as the other.
    #[test]
    fn a_declaration_that_waits_on_retractions_is_told_to_try_again() {
        use crate::result::ZEXT_ERR_BUSY;

        for door in [
            Door::Keyexpr,
            Door::Entity,
            Door::WriteFilter,
            Door::MatchingListener,
        ] {
            assert_eq!(refusal_code(Refusal::RetractionsOwed, door), ZEXT_ERR_BUSY);
            assert_eq!(
                refusal_code(Refusal::TableFull, door),
                Z_ERR_SYSTEM_OUT_OF_MEMORY,
                "CONTROL"
            );
        }
        #[cfg(feature = "liveliness")]
        assert_eq!(
            refusal_code(Refusal::RetractionsOwed, Door::Token),
            ZEXT_ERR_BUSY
        );
    }

    /// A key's declaration, a token and an entity on a closed session are `Z_ERR_SESSION_CLOSED`
    /// (pico answers an entity's there as out of memory; wz names the cause, `refusal_code`); a
    /// full table is out of memory at every one of them.
    #[test]
    fn each_refusal_of_a_declaration_answers_picos_code() {
        for door in [Door::Keyexpr, Door::Entity] {
            assert_eq!(
                refusal_code(Refusal::TableFull, door),
                Z_ERR_SYSTEM_OUT_OF_MEMORY
            );
            assert_eq!(
                refusal_code(Refusal::NoEntityId, door),
                Z_ERR_SYSTEM_OUT_OF_MEMORY
            );
            assert_eq!(
                refusal_code(Refusal::ExceedsCapacity, door),
                Z_ERR_TRANSPORT_TX_FAILED
            );
            assert_eq!(refusal_code(Refusal::NotBuilt, door), ZEXT_ERR_UNSUPPORTED);
        }
        assert_eq!(
            refusal_code(Refusal::Closed, Door::Keyexpr),
            Z_ERR_SESSION_CLOSED
        );
        #[cfg(feature = "liveliness")]
        assert_eq!(
            refusal_code(Refusal::Closed, Door::Token),
            Z_ERR_SESSION_CLOSED
        );
        assert_eq!(
            refusal_code(Refusal::Closed, Door::Entity),
            Z_ERR_SESSION_CLOSED
        );
    }

    /// A watch the engine or the build does not carry is wz's unsupported code, one on a closed
    /// session pico's closed code, and one past the observers' table out of memory.
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    #[test]
    fn each_refusal_of_a_declaration_watch_answers_its_code() {
        let at = |refusal| refusal_code(refusal, Door::DeclWatch);
        assert_eq!(at(Refusal::NotBuilt), ZEXT_ERR_UNSUPPORTED);
        assert_eq!(at(Refusal::Closed), Z_ERR_SESSION_CLOSED);
        assert_eq!(at(Refusal::TableFull), Z_ERR_SYSTEM_OUT_OF_MEMORY);
        // A key a watch is narrowed to that is longer than any the session holds.
        assert_eq!(at(Refusal::KeyTooLong), Z_ERR_SYSTEM_OUT_OF_MEMORY);
    }

    /// The same table at a matching listener's door.
    #[test]
    fn each_refusal_of_a_matching_listener_answers_picos_code() {
        let at = |refusal| refusal_code(refusal, Door::MatchingListener);
        assert_eq!(at(Refusal::TableFull), Z_ERR_SYSTEM_OUT_OF_MEMORY);
        assert_eq!(at(Refusal::KeyTooLong), Z_ERR_SYSTEM_OUT_OF_MEMORY);
        assert_eq!(at(Refusal::NoEntityId), Z_ERR_SYSTEM_OUT_OF_MEMORY);
        assert_eq!(at(Refusal::Closed), Z_ERR_GENERIC);
        assert_eq!(at(Refusal::NotBuilt), ZEXT_ERR_UNSUPPORTED);
    }
}
