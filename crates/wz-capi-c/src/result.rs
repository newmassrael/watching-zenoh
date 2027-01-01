// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `z_result_t` — zenoh-c's return-code type and the codes this slice returns.
//!
//! `typedef int8_t z_result_t;` (`zenoh_commons.h:374`), so every exported
//! function returning a status returns an `i8` and a C caller's
//! `if (z_open(..) < 0)` works unchanged.
//!
//! ## The values differ from zenoh-pico's, which is why they live here
//!
//! Both C ABIs wz exports typedef the result to `int8_t` and then disagree about
//! what the numbers MEAN: pico's generic failure is `-128` and its null-argument
//! error is `-127`, while zenoh-c's are the `Z_E*` set below. That is exactly why
//! the port (`wz-capi-port`) reports neutral error enums instead of a code — shared code
//! returning one ABI's constant would be silently wrong in the other.
//!
//! Values transcribed from `zenoh_concrete.h`, which defines them as plain
//! `#define`s.

use wz_session_core::policy::SendWithoutLink;

/// zenoh-c's status type: `int8_t`.
pub type ZResult = i8;

/// The code a publish that no face could carry returns: the size refusal has a
/// code of its own, so a caller can tell a person "larger than this session
/// sends". A statement the engine does not honour (a set of links, a retry, the
/// all-or-none form) is `Z_EUNAVAILABLE`, the code a node answers for a
/// statement it does not carry, and so are a retry refused on a link and a
/// publish to an engine built without the Push. `unsent` is what the session's `send-without-link`
/// policy has it answer of a message its link failed.
pub fn publish_refusal(why: wz_capi_port::FanoutError, unsent: SendWithoutLink) -> ZResult {
    match why {
        wz_capi_port::FanoutError::ExceedsCapacity => WZ_CAPI_C_E_VALUE_TOO_LARGE,
        wz_capi_port::FanoutError::NotHonoured(_)
        | wz_capi_port::FanoutError::RetriedChain
        | wz_capi_port::FanoutError::NoPush => Z_EUNAVAILABLE,
        // A congestion drop, which zenoh-c answers with success: its sessions run zenoh's queue
        // profile, which drops a message behind a held conduit only after waiting for room and
        // reports no such drop, so this is the code the drop would be given if one were.
        wz_capi_port::FanoutError::HeldConduit => Z_OK,
        // A retry spent with no link taking the message, the session kept: a congestion drop all
        // the same, which `wz_capi_c.h` answers as zenoh-c does.
        wz_capi_port::FanoutError::RetrySpent => Z_OK,
        // A blocking message its link took nothing of within the deadline, the session kept by
        // `tx-expiry-keeps-session`: a put that failed, which zenoh-c answers with its generic
        // error.
        wz_capi_port::FanoutError::Expired => Z_EGENERIC,
        // A blocking message refused for want of room by a sender that may not wait for it (a
        // callback's): a put that failed, the session kept, as an expiry that kept it is answered.
        wz_capi_port::FanoutError::NoRoom => Z_EGENERIC,
        // No link took the message and one was lost, a group's or a face's. The engine tells it under
        // `refuse`, whose session asked to be told: a put that failed, as one a link took in part is.
        // zenoh-c's put hands the message to its transports and is told nothing of a link that failed
        // under one, so under `accept`, the value this ABI opens at, a loss the engine still told
        // (a put held back for a run behind an answer) is success, as a congestion drop is.
        // So is a loss another link's taking of the message stands beside: one policy says what a
        // lost link is told as, whether one link was lost of one or of several.
        wz_capi_port::FanoutError::LinkLost | wz_capi_port::FanoutError::LostInPart
            if unsent.refuses_unlinked() =>
        {
            Z_EGENERIC
        }
        wz_capi_port::FanoutError::LinkLost | wz_capi_port::FanoutError::LostInPart => Z_OK,
        // A message a link took and another that stands did not, having no room for one that may not
        // be dropped: a put that failed for a peer, as one refused for want of room by every link
        // is, whatever the session says of a lost link.
        wz_capi_port::FanoutError::TookInPart => Z_EGENERIC,
        // Only a publish of a run behind an answer is answered so, which this ABI has none of: one
        // refused for want of room.
        wz_capi_port::FanoutError::ComesBack | wz_capi_port::FanoutError::NotBegun => Z_EGENERIC,
        // A publisher its session holds no more, by a handle kept past its undeclaration: nothing was
        // sent.
        wz_capi_port::FanoutError::EntityGone => Z_EGENERIC,
        // The session's close overtook the message: answered as one its door finds closed.
        wz_capi_port::FanoutError::SessionClosed => Z_ESESSION_CLOSED,
    }
}

/// What a delete answers where a put is answered `code` ([`publish_refusal`]): the same, but that a
/// closed session has no code of its own, as zenoh-c answers every refusal of its deletes with the one
/// (`zenoh-c/src/put.rs` @ `match del.wait() {`, `zenoh-c/src/publisher.rs` and
/// `zenoh-c/src/advanced_publisher.rs` @ `if let Err(e) = del.wait() {`).
pub(crate) fn delete_code(code: ZResult) -> ZResult {
    match code {
        Z_ESESSION_CLOSED => Z_EGENERIC,
        code => code,
    }
}

/// What the engine's refusal to watch the session's transports is answered with: the error zenoh-c
/// declares a listener of them on a closed session with, and `Z_EUNAVAILABLE` for an engine that
/// has no room for another watcher, as the other declares of this ABI answer.
#[cfg(any(
    feature = "transfer-endpoint",
    not(feature = "zenoh-c-no-unstable-api")
))]
pub(crate) fn watch_refusal(refusal: wz_capi_port::Refusal) -> ZResult {
    match refusal {
        wz_capi_port::Refusal::Closed => Z_EGENERIC,
        _ => Z_EUNAVAILABLE,
    }
}

/// Success (`Z_OK`).
pub const Z_OK: ZResult = 0;
/// An argument was invalid (`Z_EINVAL`).
pub const Z_EINVAL: ZResult = -1;
/// A string could not be parsed (`Z_EPARSE`) — a malformed json5 config value, a
/// non-canonical keyexpr.
pub const Z_EPARSE: ZResult = -2;
/// An I/O operation failed (`Z_EIO`) — a config file that cannot be read.
pub const Z_EIO: ZResult = -3;
/// A network operation failed (`Z_ENETWORK`) — the session could not be opened.
pub const Z_ENETWORK: ZResult = -4;
/// A required argument was null (`Z_ENULL`).
pub const Z_ENULL: ZResult = -5;
/// A resource could not be obtained (`Z_EUNAVAILABLE`) — the id space behind a
/// declaration is exhausted.
pub const Z_EUNAVAILABLE: ZResult = -6;
/// A value could not be deserialized (`Z_EDESERIALIZE`) — the payload ended
/// mid-value, or its bytes do not decode as the requested type.
pub const Z_EDESERIALIZE: ZResult = -7;
/// The session was closed (`Z_ESESSION_CLOSED`).
pub const Z_ESESSION_CLOSED: ZResult = -8;
/// A channel is disconnected and will never yield again
/// (`Z_CHANNEL_DISCONNECTED` = 1). zenoh-c spells the two channel statuses as
/// POSITIVE values, not errors, so a C caller's `if (rc < 0)` does not treat a
/// drained channel as a failure — and `z_queryable_with_channels.c`'s
/// `for (rc = z_recv(..); rc == Z_OK; ..)` loop exits on either.
///
/// The value is 1 and NODATA is 2, which is the opposite of the order the names
/// suggest; transcribed from `zenoh_concrete.h:25-26` rather than guessed.
pub const Z_CHANNEL_DISCONNECTED: ZResult = 1;
/// A channel is alive but empty and the caller asked not to block
/// (`Z_CHANNEL_NODATA` = 2).
pub const Z_CHANNEL_NODATA: ZResult = 2;
/// A mutex handle was not usable (`Z_EINVAL_MUTEX` = -22). zenoh-c forwards
/// `pthread`'s own `errno` values for the mutex family rather than mapping them
/// onto its `Z_E*` set, which is why this number is -22 and not a small one.
pub const Z_EINVAL_MUTEX: ZResult = -22;
/// A `z_mutex_try_lock` found the mutex already HELD (`Z_EBUSY_MUTEX` = -16).
///
/// MEASURED against the real `libzenohc.so`, not derived: a probe took the lock
/// and tried again, and upstream answered `-16` — `pthread_mutex_trylock`'s
/// `EBUSY`, negated the way zenoh-c negates every forwarded errno. It is a
/// DIFFERENT verdict from [`Z_EINVAL_MUTEX`], and a caller that could not tell
/// them apart would spin forever on an unusable handle.
pub const Z_EBUSY_MUTEX: ZResult = -16;
/// A put or delete was refused BEFORE anything left, because the message is
/// larger than this session sends (`wz_capi_c`'s own code, not one of
/// zenoh-c's: upstream reports no size at all and leaves the peer to drop what
/// it cannot hold).
///
/// A message is refused when its encoded body (the key, the extensions, the
/// payload and their headers) is more than
/// `wz_capi_c_session_get_max_message_bytes`
/// says, and a refused message uses no sequence number, so the session carries on
/// with the next value exactly as if it had not been asked. The same code names
/// a key the codec cannot carry. The number is outside zenoh-c's `Z_E*` range
/// (-1 to -8, -16, -22 and -128), so a later upstream code cannot take it.
pub const WZ_CAPI_C_E_VALUE_TOO_LARGE: ZResult = -100;
/// A bounded thing of the observation plane has no room (`wz_capi_c`'s own code, for
/// the reason the one above is): the clocks a program may register are all taken, a full
/// event log under `drop-newest` refused an event, or the buffer a program offered is
/// smaller than the record; or an endpoint of a transfer protocol holds as many messages or
/// receivers as its shape does. Not `Z_EUNAVAILABLE`, which says a resource could not be
/// obtained and is not the same as one that is full and would take the same call again
/// after room is made. Outside zenoh-c's `Z_E*` range for the same reason.
pub const WZ_CAPI_C_E_FULL: ZResult = -101;
/// A call stated something this build's policy does not allow (`wz_capi_c`'s own code, for the
/// reason the two above are): a link mask, an admission retry, an all-or-none publish or a target
/// node, named through a door of `switch_doors` while the policy that admits it
/// (`entity-link-restriction`, `publisher-admission-retry`, `multi-route-atomic-tx`,
/// `targeted-query`) is off in this build. Nothing was sent or declared. Not `Z_EINVAL`, which
/// says the value is wrong: the same call is right in a build whose policy is on. Outside
/// zenoh-c's `Z_E*` range for the same reason as the codes above.
pub const WZ_CAPI_C_E_POLICY_OFF: ZResult = -102;
/// A door of the event log (`wz_capi_c_event_*`) or of the clock registry (`wz_capi_c_clock_*`)
/// was called before the process's instruments were opened: the program has made no config yet,
/// the first of which opens them (`wz_capi_c`'s own code, for the reason the codes above are).
/// Nothing was written or read.
pub const WZ_CAPI_C_E_NOT_OPEN: ZResult = -103;
/// A door of the event log or of the clock registry was called after the process's instruments
/// were let go, by the pico ABI's `zext_object_pool_release` in a process that links both, and
/// before a next config opened them again. Nothing was written or read.
pub const WZ_CAPI_C_E_RELEASED: ZResult = -104;
/// What this build does not have (`wz_capi_c`'s own code, for the reason the codes above are): a
/// member of a struct the program sized set past this build's (`struct_size` longer and a byte of
/// its tail not zero), a reserved member that is not zero, a step of a session whose engine runs
/// it on a thread of its own, or an open over the program's transport that would scout on the
/// system's sockets. The pico ABI's `ZEXT_ERR_UNSUPPORTED`.
pub const WZ_CAPI_C_E_UNSUPPORTED: ZResult = -105;
/// A link the program's transport does not hold: a handle it never gave, or a link the session let
/// go whose close on the program has returned (`wz_capi_c_transport_*`).
pub const WZ_CAPI_C_E_LINK_UNKNOWN: ZResult = -106;
/// A link of the program's transport that is not up yet.
pub const WZ_CAPI_C_E_LINK_NOT_OPEN: ZResult = -107;
/// A link of the program's transport that is closing or closed and still held.
pub const WZ_CAPI_C_E_LINK_CLOSED: ZResult = -108;
/// A call for a kind of link it does not apply to: bytes handed in on a listener, a stream
/// accepted on a link that is not a listener.
pub const WZ_CAPI_C_E_LINK_KIND: ZResult = -109;
/// A link of the program's transport whose queue cannot take the bytes now: nothing was taken,
/// and the program hands them in again once its `drained` is called.
pub const WZ_CAPI_C_E_LINK_FULL: ZResult = -110;
/// A step of a session whose read task runs (`wz_capi_c_session_step`).
pub const WZ_CAPI_C_E_READ_TASK_RUNS: ZResult = -111;
/// A call whose work is the drive's own (a step, the close) made off the drive thread of a session
/// the application drives, or an open of such a session over a transport another thread drives.
pub const WZ_CAPI_C_E_NOT_DRIVE_THREAD: ZResult = -112;
/// A step made from inside a step, or from inside a call into the program's transport.
pub const WZ_CAPI_C_E_STEP_REENTERED: ZResult = -113;
/// Nothing of what a door names is there: no channel of the name, no message of the number, no
/// place holding what the door acts on, or no event or sample to hand out
/// (`wz_capi_c_transfer_endpoint_*`). Outside zenoh-c's `Z_E*` range, as the codes above are.
pub const WZ_CAPI_C_E_NOT_FOUND: ZResult = -114;
/// An unclassified failure (`Z_EGENERIC` = `INT8_MIN`). zenoh-c spells its
/// catch-all as the type's minimum rather than as another small negative, so the
/// value is transcribed rather than chosen.
pub const Z_EGENERIC: ZResult = i8::MIN;

#[cfg(test)]
mod tests {
    use super::*;

    /// A watch refused on a closed session is told apart from one an engine has no room for.
    #[cfg(any(
        feature = "transfer-endpoint",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    #[test]
    fn a_refused_watch_is_answered_by_its_cause() {
        assert_eq!(watch_refusal(wz_capi_port::Refusal::Closed), Z_EGENERIC);
        assert_eq!(
            watch_refusal(wz_capi_port::Refusal::TableFull),
            Z_EUNAVAILABLE
        );
    }

    /// The codes must not collide with each other, and `Z_OK` must be the only
    /// non-negative one — a C caller's `< 0` test is the whole contract.
    #[test]
    fn the_codes_are_distinct_and_only_ok_is_non_negative() {
        let errs = [
            Z_EINVAL,
            Z_EPARSE,
            Z_EIO,
            Z_ENETWORK,
            Z_ENULL,
            Z_EUNAVAILABLE,
            Z_EDESERIALIZE,
            Z_ESESSION_CLOSED,
            Z_EINVAL_MUTEX,
            Z_EBUSY_MUTEX,
            WZ_CAPI_C_E_VALUE_TOO_LARGE,
            WZ_CAPI_C_E_FULL,
            WZ_CAPI_C_E_POLICY_OFF,
            WZ_CAPI_C_E_NOT_OPEN,
            WZ_CAPI_C_E_RELEASED,
            WZ_CAPI_C_E_UNSUPPORTED,
            WZ_CAPI_C_E_LINK_UNKNOWN,
            WZ_CAPI_C_E_LINK_NOT_OPEN,
            WZ_CAPI_C_E_LINK_CLOSED,
            WZ_CAPI_C_E_LINK_KIND,
            WZ_CAPI_C_E_LINK_FULL,
            WZ_CAPI_C_E_READ_TASK_RUNS,
            WZ_CAPI_C_E_NOT_DRIVE_THREAD,
            WZ_CAPI_C_E_STEP_REENTERED,
            WZ_CAPI_C_E_NOT_FOUND,
            Z_EGENERIC,
        ];
        for (i, a) in errs.iter().enumerate() {
            assert!(*a < 0, "{a} must be negative to satisfy `if (rc < 0)`");
            for b in &errs[i + 1..] {
                assert_ne!(a, b, "two distinct conditions share a code");
            }
        }
        assert_eq!(Z_OK, 0);
    }

    /// Each refusal of a fan-out publish has its code: the size its own, and every statement the
    /// engine does not honour the code of a statement a node does not carry.
    #[test]
    fn each_fanout_refusal_has_its_code() {
        use wz_capi_port::{FanoutError, StatementNotHonoured};
        // Of these the policy says nothing: each is asked under both its values.
        let refusal = |why| {
            let told = publish_refusal(why, SendWithoutLink::Accept);
            assert_eq!(
                publish_refusal(why, SendWithoutLink::Refuse),
                told,
                "{why:?}"
            );
            told
        };
        assert_eq!(
            refusal(FanoutError::ExceedsCapacity),
            WZ_CAPI_C_E_VALUE_TOO_LARGE
        );
        for statement in [
            StatementNotHonoured::Links,
            StatementNotHonoured::AdmissionRetry,
            StatementNotHonoured::AtomicTx,
            StatementNotHonoured::TargetPeer,
            StatementNotHonoured::StampedPut,
        ] {
            assert_eq!(
                refusal(FanoutError::NotHonoured(statement)),
                Z_EUNAVAILABLE,
                "{statement:?}"
            );
        }
        assert_eq!(
            refusal(FanoutError::HeldConduit),
            Z_OK,
            "a congestion drop is a success to zenoh-c's caller"
        );
        assert_eq!(
            refusal(FanoutError::Expired),
            Z_EGENERIC,
            "a blocking message dropped past its deadline is a failed put, never a success"
        );
        assert_eq!(
            refusal(FanoutError::RetrySpent),
            Z_OK,
            "a retry no link had room for ends as a congestion drop"
        );
        assert_eq!(
            refusal(FanoutError::RetriedChain),
            Z_EUNAVAILABLE,
            "a retry refused on a link is a statement not carried there"
        );
        assert_eq!(
            refusal(FanoutError::NoRoom),
            Z_EGENERIC,
            "a blocking message refused for want of room is a failed put, never a success"
        );
        assert_eq!(
            refusal(FanoutError::TookInPart),
            Z_EGENERIC,
            "a blocking message a standing link never took is a failed put, never a success"
        );
        assert_eq!(
            refusal(FanoutError::EntityGone),
            Z_EGENERIC,
            "a put of an undeclared publisher is a failed put, never a success"
        );
        assert_eq!(
            refusal(FanoutError::SessionClosed),
            Z_ESESSION_CLOSED,
            "a put the session's close overtook is one on a closed session"
        );
        assert_eq!(
            refusal(FanoutError::NoPush),
            Z_EUNAVAILABLE,
            "an engine built without the Push does not carry a publish"
        );
        for lost in [FanoutError::LinkLost, FanoutError::LostInPart] {
            assert_eq!(
                publish_refusal(lost, SendWithoutLink::Accept),
                Z_OK,
                "{lost:?}: a lost link is nothing zenoh-c's put is told of"
            );
        }
    }

    /// A delete is answered as a put refused for the same is, but for a session that closed, which
    /// is a failed delete like any other. Turned red by a delete that names the closed session.
    #[test]
    fn a_delete_names_no_closed_session() {
        use wz_capi_port::FanoutError;
        let deleted = |why| delete_code(publish_refusal(why, SendWithoutLink::Accept));
        assert_eq!(deleted(FanoutError::SessionClosed), Z_EGENERIC);
        assert_eq!(deleted(FanoutError::HeldConduit), Z_OK, "CONTROL");
        assert_eq!(deleted(FanoutError::NoPush), Z_EUNAVAILABLE, "CONTROL");
    }

    /// A put whose link was lost is a failed put to the caller of a session that states
    /// `send-without-link = refuse`, whether another link took the put or none did. Turned red by a
    /// lost link answered success whatever the session states, or by one told apart from the other.
    #[test]
    fn a_lost_link_is_told_to_a_session_that_refuses_a_write_with_no_link() {
        // A build whose domain leaves `refuse` out has no such session.
        let told = match SendWithoutLink::MAY_REFUSE_UNLINKED {
            true => Z_EGENERIC,
            false => Z_OK,
        };
        for lost in [
            wz_capi_port::FanoutError::LinkLost,
            wz_capi_port::FanoutError::LostInPart,
        ] {
            assert_eq!(
                publish_refusal(lost, SendWithoutLink::Refuse),
                told,
                "{lost:?}"
            );
        }
    }

    /// The two CHANNEL statuses are positive and distinct from `Z_OK` — the
    /// property `z_queryable_with_channels.c`'s `rc == Z_OK` loop rests on, and
    /// the reason they are not in the sweep above. Their numbering is the
    /// opposite of what the names suggest, which is exactly the kind of thing a
    /// reader assumes rather than checks.
    #[test]
    fn the_channel_statuses_are_positive_and_not_ok() {
        assert_eq!(Z_CHANNEL_DISCONNECTED, 1);
        assert_eq!(Z_CHANNEL_NODATA, 2);
        for code in [Z_CHANNEL_DISCONNECTED, Z_CHANNEL_NODATA] {
            assert!(code > 0, "a channel status must not read as an error");
            assert_ne!(code, Z_OK, "a channel status must not read as success");
        }
    }

    /// These are NOT zenoh-pico's values, and the difference is the reason the
    /// shared core returns neutral errors. pico's generic failure is -128 and its
    /// null is -127; if this file ever drifted onto those, a zenoh-c program's
    /// error handling would be reading another ABI's vocabulary.
    #[test]
    fn the_codes_are_not_zenoh_picos() {
        // `Z_EGENERIC` is deliberately absent from this sweep: zenoh-c's own
        // catch-all IS `INT8_MIN`, the same number pico spells `_Z_ERR_GENERIC`,
        // so the two ABIs COINCIDE there. Asserting otherwise would be asserting
        // a difference upstream does not have. The `-127` half still holds — a
        // null argument is `Z_ENULL` here and `_Z_ERR_NULL` there, and those
        // genuinely differ.
        for code in [
            Z_EINVAL,
            Z_EPARSE,
            Z_EIO,
            Z_ENETWORK,
            Z_ENULL,
            Z_EUNAVAILABLE,
        ] {
            assert_ne!(code, -128, "that is zenoh-pico's _Z_ERR_GENERIC");
            assert_ne!(code, -127, "that is zenoh-pico's _Z_ERR_NULL");
        }
        assert_eq!(Z_EGENERIC, i8::MIN, "zenoh-c's Z_EGENERIC is INT8_MIN");
    }
}
