// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! Publisher, subscriber, sample-closure, `z_put`, and the sample accessors.
//!
//! A pico session holds a SET of peers, so every operation here fans over the
//! session's face registry (the `faces` module) rather than binding one wz
//! session: a `connect` session has exactly one face, a `listen` session up to
//! N.
//!
//! - **publisher** (`z_declare_publisher` / `z_publisher_put` /
//!   `z_undeclare_publisher`): a keyexpr bound to the session's registry; a put
//!   calls the sync `Session::publish` on every connected face. wz has no RAII
//!   `Publisher` type, so a publisher is exactly that binding (pico's publisher
//!   is likewise a keyexpr + session with put options).
//! - **subscriber** (`z_closure_sample` + `z_declare_subscriber` /
//!   `z_undeclare_subscriber`): the C closure `{ context, call, drop }` is
//!   recorded in the session's subscription SSOT and wrapped — once per face —
//!   in a `FnMut(&SampleRef<'_>)` handed to that face's
//!   `Session::declare_subscriber`, so one C subscriber sees samples from every
//!   peer. On each delivery it marshals the view into a borrowed
//!   `z_loaned_sample_t` and invokes `call`. The C `drop(context)` runs once,
//!   when the subscription is undeclared and the last face's callback has
//!   released the shared closure.
//! - **sample accessors** (`z_sample_keyexpr` / `z_sample_payload`): the
//!   marshaled sample is opaque to the C code — it only borrows it (valid for
//!   the duration of `call`) and reads the keyexpr / payload back out.

#[cfg(test)]
use alloc::sync::Arc;
use core::cell::UnsafeCell;
use core::ffi::{c_int, c_void};
use core::mem::MaybeUninit;
use core::sync::atomic::{AtomicU32, Ordering};
// The views' claim is a protocol of atomics alone, which the model checker searches in a build with
// it (`wz_host_sync::atomic`); `core`'s in every other.
#[cfg(not(all(feature = "model", feature = "os-host")))]
use core::sync::atomic::AtomicU8;
#[cfg(all(feature = "model", feature = "os-host"))]
use wz_host_sync::atomic::AtomicU8;

#[cfg(feature = "liveliness")]
use wz_session_core::declare::liveliness_sample::LivelinessSample;
use wz_session_core::locality::Locality;
#[cfg(feature = "publisher-metadata")]
use wz_session_core::publish_options::KeptBody;
use wz_session_core::publish_options::{KeptOwn, PublishOptions, WriteBody, WriteOwn};
use wz_session_core::qos::OwnLevels;
use wz_session_core::reliability::Reliability;
use wz_session_core::reply_stage::TimestampParts;
use wz_session_core::sample::{EncodingRef, SampleKind};
use wz_session_core::session_tables::FilterFacts;
use wz_session_core::sink::SampleRef;

use crate::abi::{
    impl_handle_ownership7, z_loaned_bytes_t, z_loaned_keyexpr_t, z_moved_bytes_t, z_owned_bytes_t,
};
use crate::bytes::{Block, ByteBuf, NoRoom};
use crate::door_links::{DoorLinks, DoorRetry};
use crate::encoding::OwnedEncoding;
use crate::ffi::{guarded, CClosure as FfiClosure};
use crate::keyexpr::wire_key_of;
#[cfg(any(feature = "advanced", feature = "config-e2e"))]
use crate::keyexpr::DeclaredKeyexpr;
use crate::option_defaults::{defaults, preset, write_defaults, Defaults, Preset};
use crate::option_fields::{field, field_at, unstable_option_fields};
use crate::publication::WriteStatements;
use crate::result::{
    ZResult, Z_EINVAL, Z_ERR_GENERIC, Z_ERR_SESSION_CLOSED, Z_ERR_TIMESTAMP_GENERATION_FAILED,
    Z_ERR_TRANSPORT_TX_FAILED, Z_OK,
};
use crate::session::{engine_ref, session_handle, z_loaned_session_t};
use crate::write_filter::{filtered_at, FilterHandle, WriteFilter};
use wz_capi_port::{FanoutError, FilteredPut, FilteredWrite};

/// What a put, a delete or a publisher's put answers its caller for what the engine did with it:
/// a publication dropped for congestion, behind another sender or for want of room, where its queue
/// profile tells of a drop is pico's failed send (`Z_ERR_TRANSPORT_TX_FAILED`, which pico's put
/// answers when its held transmit lock dropped the message), a statement the engine does not carry
/// out (a set of links) wz's `ZEXT_ERR_UNSUPPORTED`, as every door answers it
/// (`refusal::refusal_code`), and so is a retry the engine cannot carry out for this publication on
/// a link (a chain of fragments longer than the link's queue), and a publication to an engine built
/// without the Push. A blocking publication its link took nothing of within the deadline, the
/// session kept by `tx-expiry-keeps-session`, is pico's failed send too, the code pico's stream
/// write answers when the stream did not take the whole frame
/// (`vendor/zenoh-pico/src/link/link.c` @ `if (link_is_streamed && wb != n) {`), and so is one a
/// callback made that its link had no room for, which the reader may not wait for. A publication
/// that stated a retry, whose passes ended with no link having taken it, is `ZEXT_ERR_BUSY`; one
/// that any link took is `Z_OK`, as is a congestion drop under a queue profile that tells of none
/// (zenoh's). A publication whose link was
/// lost (`FanoutError::LinkLost`), a group's or a client's one link that was gone or failed the
/// write, is pico's failed send as well, the code pico's put answers where its link failed the send
/// of its batch
/// (`vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_flush_buffer(`).
/// So is every other refusal, a publication its links' codec cannot encode among them: pico's write
/// tells any failure of its send, its encoding's too, so
/// (`vendor/zenoh-pico/src/net/primitives.c` @
/// `if (_z_send_n_msg(zn, &msg, reliability, cong_ctrl, NULL) != _Z_RES_OK) {`).
#[inline]
pub(crate) fn publish_code(sent: Result<usize, FanoutError>) -> ZResult {
    match sent {
        Ok(_) => Z_OK,
        Err(refused) => refused_code(refused),
    }
}

/// What a write of a publisher came to, told to `stated` where it states anything: a write its
/// filter holds back answers `Z_OK`, as zenoh-pico's does. One sent with options is never answered
/// `NotPlain`.
fn written(put: FilteredPut, stated: Option<&WriteStatements>) -> ZResult {
    match put {
        FilteredPut::Sent(sent) => {
            if let Some(stated) = stated {
                stated.sent(&sent);
            }
            publish_code(sent)
        }
        FilteredPut::Suppressed | FilteredPut::NotPlain => {
            if let Some(stated) = stated {
                stated.held_back();
            }
            Z_OK
        }
    }
}

/// [`publish_code`] of a publication that was refused, one body for the doors that answer it.
#[cfg(not(feature = "call-cause"))]
use code_of_refused as refused_code;

/// [`publish_code`] of a publication that was refused, the cause its code does not say told beside
/// it.
#[cfg(feature = "call-cause")]
#[cold]
#[inline(never)]
fn refused_code(refused: FanoutError) -> ZResult {
    use crate::call_cause::{because, Why};
    // The links it failed on say why where the engine noted any; a refusal of the call itself met
    // no link.
    let links = wz_session_core::write_failure::take();
    let code = code_of_refused(refused);
    if code == Z_OK {
        return code;
    }
    let kind = kind_of_refused(refused);
    let links = links.filter(|_| kind != wz_session_core::link::LinkCauseKind::Unstated);
    because(code, links.map_or(Why::of(kind), Why::of_links))
}

/// Why a publication was refused, apart from every other cause its code is answered for.
#[cfg(feature = "call-cause")]
fn kind_of_refused(refused: FanoutError) -> wz_session_core::link::LinkCauseKind {
    use wz_session_core::link::LinkCauseKind;
    match refused {
        FanoutError::HeldConduit | FanoutError::Expired | FanoutError::NoRoom => {
            LinkCauseKind::SendRoom
        }
        #[cfg(feature = "publish-retry")]
        FanoutError::RetrySpent => LinkCauseKind::SendRoom,
        #[cfg(feature = "replay-cache")]
        FanoutError::ComesBack | FanoutError::NotBegun => LinkCauseKind::SendRoom,
        FanoutError::NotHonoured(_)
        | FanoutError::RetriedChain
        | FanoutError::NoPush
        | FanoutError::SessionClosed => LinkCauseKind::Unstated,
        FanoutError::EntityGone => LinkCauseKind::StaleHandle,
        FanoutError::ExceedsCapacity => LinkCauseKind::TooLong,
        _ => LinkCauseKind::Other,
    }
}

/// The table a refused publication's code is read off ([`publish_code`]).
#[cold]
#[inline(never)]
fn code_of_refused(refused: FanoutError) -> ZResult {
    match refused {
        // A write to a set of nodes one of which nothing reached is sent to none, which its report
        // says (`ZEXT_SEND_NO_ROUTE`), and answered as a write to one node no link reaches is.
        #[cfg(feature = "publication-targets")]
        FanoutError::NotHonoured(wz_capi_port::StatementNotHonoured::NodesUnreached) => Z_OK,
        // Only a write that states a retry is answered so: its passes are spent and nothing took
        // it, which the program may act on apart from a drop with no retry stated.
        #[cfg(feature = "publish-retry")]
        FanoutError::RetrySpent => crate::result::ZEXT_ERR_BUSY,
        // Only a write of a run that puts what waited for an answer is answered so
        // (`ZEXT_AFTER_ANSWER_PUTS`): the run comes again for it. The write's report tells the one a
        // link had no room for from the one no link was asked to take.
        #[cfg(feature = "replay-cache")]
        FanoutError::ComesBack | FanoutError::NotBegun => crate::result::ZEXT_ERR_BUSY,
        // Its publisher was undeclared, its caller keeping a copy of the handle: refused as a second
        // undeclaration of it is, and never the `Z_OK` of a write nobody subscribed to.
        FanoutError::EntityGone => crate::result::Z_ERR_ENTITY_UNKNOWN,
        // The session's close overtook the write: answered as one its door finds closed
        // (`life_refusal`).
        FanoutError::SessionClosed => Z_ERR_SESSION_CLOSED,
        FanoutError::NotHonoured(_) | FanoutError::RetriedChain | FanoutError::NoPush => {
            crate::result::ZEXT_ERR_UNSUPPORTED
        }
        // A write that some link it was made for did not take among them, whatever the other links
        // took (`FanoutError::is_in_part`).
        _ => Z_ERR_TRANSPORT_TX_FAILED,
    }
}

/// What a write or a get made at a door answers for where its session `engine` stands in its life
/// (`wz_capi_coop::Session::life`), read once before anything of it is taken:
/// `Z_ERR_SESSION_CLOSED` once the session is closed or its close has begun, at every door alike,
/// as zenoh-pico's publisher and querier answer one (`vendor/zenoh-pico/src/api/api.c` @
/// `_z_session_weak_upgrade_if_open(&pub->_zn);`); `ZEXT_ERR_SESSION_NOT_STARTED` while it is
/// prepared and not started; `Z_ERR_TRANSPORT_TX_FAILED` on a thread inside a call the session's own
/// transport makes into the program, which the session sends nothing from; `Z_OK` for one the
/// session takes. zenoh-pico's own session put,
/// delete and batch doors read no session check, and its close leaves the transport standing
/// (`vendor/zenoh-pico/src/session/utils.c` @
/// `_z_atomic_bool_store(&zn->_is_closed, true, _z_memory_order_release);`), so upstream still
/// sends a write made after the close and answers `Z_OK`; wz's close ends the session's links,
/// so such a write cannot be sent and is answered as one on a closed session. A close that
/// begins after this reading overtakes the write or finds it taken: the engine says which
/// (`FanoutError::SessionClosed`), and a write overtaken is answered the same code.
// Out of line: every door calls this one body, the reading of the session in it alone.
#[inline(never)]
pub(crate) fn life_refusal(engine: &crate::session::Engine) -> ZResult {
    let life = engine.life();
    #[cfg(feature = "app-transport")]
    if life.is_in_program_call() {
        return crate::session::refused_in_call();
    }
    if life.is_closed() {
        Z_ERR_SESSION_CLOSED
    } else if life.waits_for_start() {
        crate::result::ZEXT_ERR_SESSION_NOT_STARTED
    } else {
        Z_OK
    }
}

#[cfg(test)]
mod publish_code_tests {
    use super::publish_code;
    use crate::result::{Z_ERR_TRANSPORT_TX_FAILED, Z_OK};
    use wz_capi_port::FanoutError;

    /// A write a standing link had no room for, one its link was lost under and one the engine
    /// carries out none of are told apart, the first two behind one code. Turned red by a want of
    /// room told as any other failure, or a cause told of a code that has one alone.
    #[cfg(feature = "call-cause")]
    #[test]
    fn a_write_with_no_room_is_told_apart_from_any_other_failed_send() {
        use wz_session_core::link::LinkCauseKind;
        let told = |refused| {
            let code = crate::ffi::guarded(|| publish_code(Err(refused)));
            let last = crate::call_cause::last();
            assert_eq!(last.result, code);
            (code, last.why.kind)
        };
        for full in [
            FanoutError::HeldConduit,
            FanoutError::Expired,
            FanoutError::NoRoom,
        ] {
            assert_eq!(
                told(full),
                (Z_ERR_TRANSPORT_TX_FAILED, LinkCauseKind::SendRoom)
            );
        }
        assert_eq!(
            told(FanoutError::LinkLost),
            (Z_ERR_TRANSPORT_TX_FAILED, LinkCauseKind::Other)
        );
        assert_eq!(
            told(FanoutError::ExceedsCapacity),
            (Z_ERR_TRANSPORT_TX_FAILED, LinkCauseKind::TooLong)
        );
        assert_eq!(told(FanoutError::NoPush).1, LinkCauseKind::Unstated);
    }

    /// A publication dropped behind a held conduit answers pico's code for a failed send; one the
    /// engine sent answers `Z_OK` whatever reached it, and a statement or a publication the engine does
    /// not carry out wz's own code.
    #[test]
    fn a_drop_behind_a_held_conduit_answers_picos_failed_send() {
        assert_eq!(
            publish_code(Err(FanoutError::HeldConduit)),
            Z_ERR_TRANSPORT_TX_FAILED
        );
        assert_eq!(publish_code(Ok(0)), Z_OK);
        assert_eq!(publish_code(Ok(2)), Z_OK);
        assert_eq!(
            publish_code(Err(FanoutError::NotHonoured(
                wz_capi_port::StatementNotHonoured::Links
            ))),
            crate::result::ZEXT_ERR_UNSUPPORTED,
            "a statement the engine does not carry out is wz's own code"
        );
        assert_eq!(
            publish_code(Err(FanoutError::RetriedChain)),
            crate::result::ZEXT_ERR_UNSUPPORTED,
            "a retry refused on a link is the code of a statement not carried out"
        );
        assert_eq!(
            publish_code(Err(FanoutError::NoPush)),
            crate::result::ZEXT_ERR_UNSUPPORTED,
            "an engine built without the Push does not carry out a publication"
        );
    }

    /// A publication its links' codec cannot encode, a field past the protocol's bound or a
    /// timestamp whose id names no clock, answers pico's code for a failed send: zenoh-pico's
    /// write tells any failure of its send, its encoding among them, so
    /// (`vendor/zenoh-pico/src/net/primitives.c` @
    /// `if (_z_send_n_msg(zn, &msg, reliability, cong_ctrl, NULL) != _Z_RES_OK) {`). Turned red by
    /// an encoding failure left to the generic error.
    #[test]
    fn a_publication_its_codec_cannot_encode_answers_picos_failed_send() {
        assert_eq!(
            publish_code(Err(FanoutError::ExceedsCapacity)),
            Z_ERR_TRANSPORT_TX_FAILED
        );
    }

    /// A retry spent with no link taking the publication is told, and by a code no other end of a
    /// publication has: one some link took answers `Z_OK` (CONTROL). Turned red by
    /// `FanoutError::RetrySpent` left to the generic error, or answered as sent.
    #[cfg(feature = "publish-retry")]
    #[test]
    fn a_retry_no_link_had_room_for_answers_busy() {
        assert_eq!(
            publish_code(Err(FanoutError::RetrySpent)),
            crate::result::ZEXT_ERR_BUSY
        );
        assert_eq!(publish_code(Ok(0)), Z_OK);
    }

    /// A blocking publication that expired on its link, the session kept, answers pico's failed
    /// send, never `Z_OK`. Turned red by an expiry that falls to the generic error or to success.
    #[test]
    fn a_publication_expired_on_its_link_answers_picos_failed_send() {
        assert_eq!(
            publish_code(Err(FanoutError::Expired)),
            Z_ERR_TRANSPORT_TX_FAILED
        );
    }

    /// A blocking publication a callback made that its link had no room for answers pico's failed
    /// send, never `Z_OK` nor the generic error. Turned red by `FanoutError::NoRoom` left out of
    /// `publish_code`'s failed-send arm.
    #[test]
    fn a_publication_refused_for_room_answers_picos_failed_send() {
        assert_eq!(
            publish_code(Err(FanoutError::NoRoom)),
            Z_ERR_TRANSPORT_TX_FAILED
        );
    }

    /// A publication on a group whose link was lost answers pico's failed send, never `Z_OK` nor
    /// the generic error. Turned red by `FanoutError::LinkLost` left out of `publish_code`'s
    /// failed-send arm, which answers a put that left nowhere as the generic error.
    #[test]
    fn a_publication_on_a_lost_group_answers_picos_failed_send() {
        assert_eq!(
            publish_code(Err(FanoutError::LinkLost)),
            Z_ERR_TRANSPORT_TX_FAILED
        );
    }

    /// A publication the session's close overtook answers what one its door finds closed does, never
    /// `Z_OK` nor the failed send of one that may be made again. Turned red by
    /// `FanoutError::SessionClosed` left to `code_of_refused`'s last arm.
    #[test]
    fn a_publication_the_close_overtook_answers_the_closed_session() {
        assert_eq!(
            publish_code(Err(FanoutError::SessionClosed)),
            crate::result::Z_ERR_SESSION_CLOSED
        );
    }

    /// A put left to the nodes is told what any put is, whatever its sends came to, one a standing link
    /// missed among them. Turned red by an answer of its own for one of them.
    #[cfg(feature = "replay-cache")]
    #[test]
    fn a_put_left_to_the_nodes_is_told_what_any_put_is() {
        use super::{written, FilteredPut, PublishOptions, WriteStatements};
        let put = wz_capi_port::LeftPut::of(core::ptr::null(), 7);
        assert!(put.is_some());
        let left = WriteStatements::left_to_nodes(put);
        for told in [
            Ok(0),
            Ok(1),
            Err(FanoutError::TookInPart),
            Err(FanoutError::LostInPart),
            Err(FanoutError::LinkLost),
            Err(FanoutError::HeldConduit),
            Err(FanoutError::NoRoom),
            Err(FanoutError::ComesBack),
            Err(FanoutError::NotBegun),
            Err(FanoutError::EntityGone),
            Err(FanoutError::SessionClosed),
            Err(FanoutError::ExceedsCapacity),
        ] {
            let put = || FilteredPut::Sent(told);
            assert_eq!(
                written(put(), Some(&left)),
                written(put(), None),
                "{told:?}"
            );
        }
        assert_eq!(written(FilteredPut::Suppressed, Some(&left)), Z_OK);
        assert!(left.levels_alone(), "sent from its publisher's plan");
        let asks = left.asks().expect("it is left to the nodes");
        assert!(asks.left_alone());
        let mut options = PublishOptions::put();
        left.apply(&mut options);
        assert_eq!(options.left_to_nodes, put, "one sent with options as well");
        let numberless = WriteStatements::left_to_nodes(None);
        assert!(numberless.asks().is_none(), "it asks what any put does");
    }

    /// A publication a link did not take among those that did, one that stands or one that was lost,
    /// answers pico's failed send, never `Z_OK`.
    #[test]
    fn a_publication_a_standing_link_missed_answers_picos_failed_send() {
        for missed in [FanoutError::TookInPart, FanoutError::LostInPart] {
            assert_eq!(
                publish_code(Err(missed)),
                Z_ERR_TRANSPORT_TX_FAILED,
                "{missed:?}"
            );
        }
    }
}

// --- opaque loaned sample --------------------------------------------------

/// Loaned sample (pico `z_loaned_sample_t`): a `SampleCell`, the cell of an owned sample or the
/// one a callback is lent. Most C callbacks only ever hold a pointer to it and pass it back to
/// `z_sample_keyexpr` / `z_sample_payload`, so the cell does not reproduce all ~224 B of pico's
/// concrete `_z_sample_t`.
///
/// The exception is upstream's `z_pong.c`, which reads `sample->payload` as a struct field, so
/// the cell holds pico's layout up to and including that member; see `SampleShape`.
#[repr(C)]
pub struct z_loaned_sample_t {
    _opaque: [u8; 0],
}

/// `offsetof(_z_sample_t, payload)` in upstream's headers: six words, 48 B on a 64-bit host
/// and 24 B on a 32-bit one.
///
/// MEASURED against `vendor/zenoh-pico` on a 64-bit host: `_z_sample_t` opens with a
/// `_z_declared_keyexpr_t keyexpr` of exactly 48 bytes, and `payload` follows it
/// (`include/zenoh-pico/net/sample.h:38-47`). That key is six words on any host: its
/// declaration's rc (a value pointer and a count pointer) and its `_z_string_t` (a slice:
/// a length, a start and the two pointers of its delete context), all pointers and `size_t`
/// (`include/zenoh-pico/session/keyexpr.h` @ `_z_declared_keyexpr_t`), so a 32-bit
/// program reads `payload` 24 bytes in, not 48. It is a plain `const` rather than
/// a bindgen import because this crate deliberately does not build pico — the
/// number is pinned by the assertion below plus, ultimately, by the drop-in leg
/// that fails if the two layouts disagree.
const PICO_SAMPLE_PAYLOAD_OFFSET: usize = 6 * core::mem::size_of::<*const c_void>();

/// What a sample's cell holds after its handle: zenoh-pico's `_z_sample_t` as a program reads it,
/// up to and including its `payload`, and nothing past it. `#[repr(C)]` and the leading words are
/// not decoration: they put `payload` where pico's header puts `_z_sample_t.payload`, so a C program
/// that reads `sample->payload` as a STRUCT FIELD gets the sample's payload. Exactly one upstream
/// program does that, `z_pong.c`'s callback, `z_owned_bytes_t payload = {._val = sample->payload}`
/// followed by a `z_publisher_put` of the copy.
///
/// The payload is BORROWED, and that is what makes the copy sound. See
/// [`crate::abi::HandleOwnership`]: the sample still owns its payload, the C side takes a bitwise
/// copy of the field, and its last word carries the tag that stops `z_publisher_put` /
/// `z_bytes_drop` from freeing memory the sample will free itself. pico solves the identical
/// problem with the `_aliased` flag inside its arc-slice vector header; this is that flag, in the
/// handle model. It is also the loaned payload `z_sample_payload` hands out, as pico's is
/// `&sample->payload`.
#[repr(C)]
pub(crate) struct SampleShape {
    /// The words of pico's `_z_sample_t.keyexpr` after the first, which the handle takes. INERT:
    /// wz never reads them, and a program that does reads nothing of the key; the key a program is
    /// to use comes from `z_sample_keyexpr`.
    _pico_keyexpr:
        [*const c_void; PICO_SAMPLE_PAYLOAD_OFFSET / core::mem::size_of::<*const c_void>() - 1],
    /// pico `_z_sample_t.payload`: a borrowed view of the sample's payload, empty in an empty cell.
    pub(crate) payload: z_owned_bytes_t,
}

/// The cell a loaned sample is: the handle of its marshal, then [`SampleShape`].
pub(crate) type SampleCell = crate::abi::Cell<SampleShape>;

/// The cell must land `payload` exactly where upstream's header puts `_z_sample_t.payload`, or
/// `z_pong.c` reads the wrong 32 bytes. A field reorder, a padding surprise, or a lost `#[repr(C)]`
/// fails the BUILD here rather than producing a leg that mysteriously publishes garbage.
const _: () = assert!(
    core::mem::offset_of!(SampleCell, shape) + core::mem::offset_of!(SampleShape, payload)
        == PICO_SAMPLE_PAYLOAD_OFFSET,
    "a sample's cell puts its payload at offsetof(_z_sample_t, payload)"
);

impl SampleCell {
    /// This cell as the loaned sample the accessors read.
    #[cfg(test)]
    pub(crate) fn loan(&self) -> *const z_loaned_sample_t {
        self.as_loaned()
    }

    /// Write an empty cell at `dst`, out of line and cold: a copy meets one only where a take
    /// emptied the part it copies.
    ///
    /// # Safety
    /// `dst` is valid for writes of a cell.
    #[cfg(feature = "query")]
    #[cold]
    #[inline(never)]
    pub(crate) unsafe fn write_empty(dst: *mut Self) {
        dst.write(Self::empty());
    }

    /// An empty cell: no handle and an empty payload, what a take leaves.
    #[cfg(feature = "query")]
    pub(crate) fn empty() -> Self {
        Self {
            handle: core::ptr::null_mut(),
            shape: SampleShape {
                _pico_keyexpr: [core::ptr::null();
                    PICO_SAMPLE_PAYLOAD_OFFSET / core::mem::size_of::<*const c_void>() - 1],
                payload: z_owned_bytes_t::null_value(),
            },
        }
    }
}

impl SampleShape {
    /// The shape over `payload`, a borrow.
    pub(crate) const fn viewing(payload: z_owned_bytes_t) -> Self {
        Self {
            _pico_keyexpr: [core::ptr::null();
                PICO_SAMPLE_PAYLOAD_OFFSET / core::mem::size_of::<*const c_void>() - 1],
            payload,
        }
    }
}

/// The marshal a sample's cell names: a VIEW of a sample. It holds the key's loaned view and where
/// the sample lies; every other part is read off the sample
/// when its accessor is called, and the view that accessor hands out is written into the marshal
/// then, once ([`SampleMarshal::view`]), so a callback that reads only its key and payload converts
/// nothing else. The sample is the session's, for a subscriber's callback ([`Self::lent`]), or the
/// parts a reply or a kept sample holds ([`SampleParts`]).
///
/// Shared with the reply plane: `z_reply_ok` hands back a `z_loaned_sample_t`,
/// so [`crate::get`] marshals a reply's Put/Del body into this same type rather
/// than a parallel one — the accessors below then serve both planes, which is
/// what keeps `z_sample_keyexpr` / `z_sample_payload` / `z_sample_kind` a single
/// definition instead of two that can drift.
///
/// The payload is not the marshal's: it is the cell's ([`SampleShape`]), where a program reads it as
/// a field, written by whoever writes the cell.
///
/// ## The views written on call
///
/// A lent marshal's views are written by the accessors of the one callback it is handed to, on that
/// callback's thread, as pico's loaned sample is valid for that call alone. A marshal over parts
/// that are kept writes every view when it is written over them ([`Self::write_over`]), so the
/// accessors of an owned sample, which a program may call from several threads, only read.
#[repr(C)]
pub(crate) struct SampleMarshal {
    /// The sample the accessors read. Lifetime-erased: it outlives the marshal, the session's for
    /// the one call the marshal is handed to, or the parts of the marshal's holder.
    sample: *const SampleRef<'static>,
    loaned_keyexpr: z_loaned_keyexpr_t,
    /// Whether the timestamp is shown: a subscriber that does not see timestamps is handed none,
    /// from the sample every subscriber is lent.
    shows_timestamp: bool,
    /// Who holds the marshal, which decides what a take of a cell naming it does
    /// ([`sample_holding`]).
    pub(crate) held: Held,
    /// Which of [`Self::views`] are being written and which are written, two bits each
    /// ([`View`]): read and claimed atomically, as two threads may ask a lent sample for a view at
    /// once.
    bound: AtomicU8,
    /// The views the accessors hand out pointers to, each written the first time it is asked for,
    /// here so that every call answers the same pointer.
    views: UnsafeCell<MaybeUninit<Views>>,
}

/// The views of a sample's parts that its accessors hand out pointers to.
struct Views {
    attachment: z_loaned_bytes_t,
    /// The encoding `loaned_encoding`'s handle points at: lent, its schema read where the sample
    /// holds it, so it holds no block and is never dropped.
    encoding: crate::encoding::EncodingState,
    loaned_encoding: crate::encoding::z_loaned_encoding_t,
    timestamp: z_timestamp_t,
    source_info: z_source_info_t,
}

impl Views {
    /// Write into the views at `to` the encoding's, of the encoding `packed_id` and `schema`, as it
    /// reads once the views lie at `lies`.
    ///
    /// # Safety
    /// `to` is valid for writes of the views, `lies` is the place of some, and the schema's bytes
    /// outlive them.
    #[inline(always)]
    const unsafe fn write_encoding(
        to: *mut Self,
        lies: *mut Self,
        packed_id: u32,
        schema: Option<&[u8]>,
    ) {
        // SAFETY: the caller's; each view is written once through a pointer to it.
        unsafe {
            (&raw mut (*to).encoding)
                .write(crate::encoding::EncodingState::lent(packed_id, schema));
            let mut loaned = crate::encoding::z_loaned_encoding_t::unbound();
            loaned.handle = (&raw mut (*lies).encoding).cast::<c_void>();
            (&raw mut (*to).loaned_encoding).write(loaned);
        }
    }
}

/// Who holds a sample's marshal ([`SampleMarshal::held`]).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Held {
    /// What the engine lends a callback for the call: a cell naming it lends it.
    Lent,
    /// An owned sample's ([`KeptSample`]), which the one cell naming it owns.
    Kept,
    /// A reply's sample, which the reply's owners hold with the reply (`crate::get`).
    #[cfg(feature = "query")]
    OfReply,
}

/// The bit of [`SampleMarshal::bound`] each of [`Views`] is written under once it is written.
#[derive(Clone, Copy)]
#[repr(u8)]
enum View {
    Attachment = 1,
    Encoding = 2,
    Timestamp = 4,
    SourceInfo = 8,
}

impl View {
    /// The bit of [`SampleMarshal::bound`] the view is claimed under while one thread writes it.
    const fn writing(self) -> u8 {
        match self {
            Self::Attachment => 0x10,
            Self::Encoding => 0x20,
            Self::Timestamp => 0x40,
            Self::SourceInfo => 0x80,
        }
    }
}

impl SampleMarshal {
    /// The marshal a subscriber's callback is handed for `sample`: a view of it, with nothing
    /// copied, converted or allocated, as zenoh-pico hands its callback the sample its receive
    /// decoded (`vendor/zenoh-pico/src/session/subscription.c` @ `_z_sample_steal_data(&sample`).
    /// It holds nothing to let go of and no pointer into itself, so it needs no bind and no drop.
    /// What is kept past the call is copied when it is kept ([`SampleParts::write_kept`]).
    ///
    /// # Safety
    /// The marshal is let go before the borrows `sample` holds end, and `sample` outlives it.
    pub(crate) unsafe fn lent(sample: &SampleRef<'_>, shows_timestamp: bool) -> Self {
        Self::viewing(
            core::ptr::from_ref(sample).cast::<SampleRef<'static>>(),
            shows_timestamp,
        )
    }

    /// The marshal viewing the sample at `sample`: its key's loaned view and its payload's
    /// pico-layout field written, every other view unwritten.
    ///
    /// # Safety
    /// `sample` is live, and outlives the marshal with the bytes it borrows.
    // Out of line: a subscriber's sample, a stretch of them, a kept sample and a reply are viewed
    // through this one body.
    #[inline(never)]
    unsafe fn viewing(sample: *const SampleRef<'static>, shows_timestamp: bool) -> Self {
        Self::over(sample, (*sample).keyexpr, shows_timestamp)
    }

    /// The marshal over the sample at `sample`, whose key is `keyexpr`, with no view written.
    #[inline(always)]
    const fn over(sample: *const SampleRef<'static>, keyexpr: &str, shows_timestamp: bool) -> Self {
        Self {
            sample,
            loaned_keyexpr: z_loaned_keyexpr_t::borrowed(keyexpr.as_ptr(), keyexpr.len()),
            shows_timestamp,
            held: Held::Lent,
            bound: AtomicU8::new(0),
            views: UnsafeCell::new(MaybeUninit::uninit()),
        }
    }

    /// The marshal, made as a constant to lie at `at`, of a reply whose sample, `sample`, lies at
    /// `lies`: its encoding's view is written ([`Self::encoding_written`]), and no other is, so of
    /// its readers only a key's, a payload's and that one may be asked.
    ///
    /// # Safety
    /// `at` and `lies` are the places the marshal and the sample are read at, and the sample
    /// carries an encoding.
    #[cfg(feature = "query")]
    pub(crate) const unsafe fn standing(
        at: *const Self,
        lies: *const SampleRef<'static>,
        sample: &SampleRef<'static>,
    ) -> Self {
        let mut views = MaybeUninit::<Views>::uninit();
        let mut bound = 0;
        if let Some((packed_id, schema)) = sample.encoding {
            // SAFETY: the views are this frame's, read where the marshal will lie; the schema's bytes
            // are the image's.
            unsafe {
                let read_at = UnsafeCell::raw_get(&raw const (*at).views).cast::<Views>();
                Views::write_encoding(views.as_mut_ptr(), read_at, packed_id, schema);
            }
            bound = View::Encoding as u8;
        }
        // Made whole at once: with the model checker the word of the claim has a drop, which no
        // constant function may run, and a word written over is dropped.
        Self {
            sample: lies,
            loaned_keyexpr: z_loaned_keyexpr_t::borrowed(
                sample.keyexpr.as_ptr(),
                sample.keyexpr.len(),
            ),
            shows_timestamp: true,
            held: Held::OfReply,
            bound: AtomicU8::new(bound),
            views: UnsafeCell::new(views),
        }
    }

    /// The loaned view of the encoding of a marshal made with it written ([`Self::standing`]), which
    /// claims nothing: such a marshal lies in memory nobody may write, where no atomic read that
    /// orders is defined.
    #[cfg(feature = "query")]
    pub(crate) fn encoding_written(&self) -> *const crate::encoding::z_loaned_encoding_t {
        // SAFETY: a field of the marshal's own views, whose address alone is made.
        unsafe { &raw const (*UnsafeCell::raw_get(&self.views).cast::<Views>()).loaned_encoding }
    }

    /// Write at `dst` the cell naming this marshal with the sample's payload, where it lies: a
    /// callback's, a reply's, and a kept sample's, whose parts hold their payload in one slice.
    ///
    /// Out of line and written in place, as every delivery, keep and reply writes a cell through
    /// it: a cell returned by value is a copy of it more in each caller that stores it.
    ///
    /// # Safety
    /// `dst` is valid for writes of a cell.
    #[inline(never)]
    pub(crate) unsafe fn write_cell(&self, dst: *mut SampleCell) {
        let parts = self.parts();
        // SAFETY: the caller's; the sample outlives the marshal, and the cell the marshal.
        unsafe {
            let payload = ByteBuf::lent_in(parts.payload, parts.payload_cell);
            dst.write(SampleCell {
                handle: core::ptr::from_ref(self).cast_mut().cast::<c_void>(),
                shape: SampleShape::viewing(z_owned_bytes_t::borrowed(&payload)),
            });
        }
    }

    /// [`Self::write_cell`] into a cell of the caller's frame.
    pub(crate) fn cell(&self) -> SampleCell {
        let mut cell = MaybeUninit::<SampleCell>::uninit();
        // SAFETY: the cell is written whole before it is read.
        unsafe {
            self.write_cell(cell.as_mut_ptr());
            cell.assume_init()
        }
    }

    /// A marshal viewing nothing, for the tests of its views' claims. No accessor may read it.
    #[cfg(test)]
    pub(crate) fn unbound() -> Self {
        Self::over(core::ptr::null(), "", true)
    }

    /// Write at `at` the marshal over `parts`, which lie where they will be read from now on: every
    /// view of the kept parts is written here, at the marshal's final address. Whatever lay at
    /// `at` is written over, not dropped: a marshal holds nothing to let go of.
    ///
    /// # Safety
    /// `at` is valid for writes of a marshal and aligned for one, and `parts` outlive it: both are
    /// their holder's, let go together.
    // Out of line: a kept sample and a kept reply each laid in the four views.
    #[inline(never)]
    pub(crate) unsafe fn write_over(at: *mut Self, parts: &SampleParts) {
        // SAFETY: the caller's: `at` takes a marshal, and the parts outlive it.
        unsafe { at.write(Self::viewing(core::ptr::from_ref(&parts.sample), true)) };
        // SAFETY: the marshal written above.
        unsafe { (*at).bind_views() };
    }

    /// Take every view for unwritten again, the sample viewed having been written over with
    /// another: between the calls the marshal is lent for, when no thread reads one.
    #[inline(always)]
    fn forget_views(&self) {
        self.bound.store(0, Ordering::Relaxed);
    }

    /// Write every view, so that the accessors only read from here on.
    fn bind_views(&self) {
        let _ = self.attachment_view();
        let _ = self.encoding_view();
        let _ = self.timestamp_view();
        let _ = self.source_info_view();
    }

    /// The node at the far end of the link the sample came over, when its engine named one: the
    /// sample's own, which a kept sample copied with its parts.
    #[cfg(feature = "link-peer")]
    pub(crate) fn link_peer(&self) -> Option<wz_session_core::session_zid::SessionZid> {
        self.parts().stated_link_peer()
    }

    /// The verdict the session's judge gave the sample (`crate::config_e2e`), which a sample is
    /// handed with for its callback alone: a sample kept past it carries none.
    #[cfg(feature = "config-e2e")]
    pub(crate) fn verdict(&self) -> Option<&wz_session_core::frame_verdict::Verdict> {
        self.parts().verdict
    }

    /// The sample this marshal views.
    fn parts(&self) -> &SampleRef<'_> {
        // SAFETY: a marshal is read only once it views a sample, which outlives it.
        unsafe { &*self.sample }
    }

    /// The sample's timestamp as its parts, none when it carried none or is not shown.
    fn timestamp_parts(&self) -> Option<(u64, &[u8])> {
        self.parts().timestamp.filter(|_| self.shows_timestamp)
    }

    /// The sample's source as its parts, none when it carried none or the build has no door to read
    /// it by (`z_sample_source_info`).
    fn source_parts(&self) -> Option<wz_session_core::sample::SourceRef<'_>> {
        self.parts()
            .source_info
            .filter(|_| cfg!(feature = "unstable-api"))
    }

    /// The views, with the one `view` names written by `write` unless it already is. A program may
    /// call the accessors of one loaned sample from several threads, as pico's are reads: the
    /// thread that claims the view's writing bit writes it, and any other waits for its written
    /// bit, so a view is written once and never read while it is written. The views are reached
    /// through the cell's raw pointer alone, so no reference to them is made while another
    /// thread reads one.
    ///
    /// # Safety
    /// `write` writes the view `view` names, and nothing else.
    unsafe fn view(&self, view: View, write: impl FnOnce(*mut Views)) -> *mut Views {
        let views = UnsafeCell::raw_get(&self.views).cast::<Views>();
        if self.claim(view) {
            write(views);
            self.bound.fetch_or(view as u8, Ordering::Release);
        }
        views
    }

    /// Whether this thread is to write the view `view` names: `true` once it claimed the view's
    /// writing bit, `false` once the view is written, waiting while another thread writes it.
    /// Out of line and generic over nothing, so the wait is one body and not a copy in each
    /// accessor's view.
    #[inline(never)]
    fn claim(&self, view: View) -> bool {
        let (written, writing) = (view as u8, view.writing());
        loop {
            let state = self.bound.load(Ordering::Acquire);
            if (state & written) != 0 {
                return false;
            }
            if (state & writing) == 0
                && self
                    .bound
                    .compare_exchange_weak(
                        state,
                        state | writing,
                        Ordering::Acquire,
                        Ordering::Relaxed,
                    )
                    .is_ok()
            {
                return true;
            }
            // A thread of the model checker's run gives way here to the one that writes the view.
            #[cfg(all(feature = "model", feature = "os-host"))]
            wz_host_sync::spin_loop();
            #[cfg(not(all(feature = "model", feature = "os-host")))]
            core::hint::spin_loop();
        }
    }

    /// The views written, one bit each ([`View`]).
    #[cfg(test)]
    fn written(&self) -> u8 {
        self.bound.load(Ordering::Relaxed) & 0x0F
    }

    /// The loaned view of the sample's attachment; a view of empty bytes when it carried none, as
    /// zenoh-pico's sample holds the empty bytes by value then and lends their address.
    // Out of line: its door and `Self::bind_views` share this one body of the view's write.
    #[inline(never)]
    fn attachment_view(&self) -> *const z_loaned_bytes_t {
        let attachment = self.parts().attachment.unwrap_or_default();
        // SAFETY: the attachment's bytes outlive this marshal; the view written is its own.
        unsafe {
            let views = self.view(View::Attachment, |views| {
                core::ptr::addr_of_mut!((*views).attachment)
                    .write(z_loaned_bytes_t::lent(attachment));
            });
            core::ptr::addr_of!((*views).attachment)
        }
    }

    /// The loaned view of the sample's encoding; the default encoding's when it carried none, as
    /// zenoh-pico's sample holds the null encoding by value then and lends its address.
    // Out of line: its door and `Self::bind_views` share this one body of the view's write.
    #[inline(never)]
    fn encoding_view(&self) -> *const crate::encoding::z_loaned_encoding_t {
        let Some((packed_id, schema)) = self.parts().encoding else {
            return crate::encoding::z_encoding_loan_default();
        };
        // SAFETY: the schema's bytes outlive this marshal; the views written are its own.
        unsafe {
            let views = self.view(View::Encoding, |views| {
                Views::write_encoding(views, views, packed_id, schema);
            });
            core::ptr::addr_of!((*views).loaned_encoding)
        }
    }

    /// The sample's timestamp, null when it carried none or is not shown.
    // Out of line: its door and `Self::bind_views` share this one body of the view's write.
    #[inline(never)]
    fn timestamp_view(&self) -> *const z_timestamp_t {
        let Some((time, zid)) = self.timestamp_parts() else {
            return core::ptr::null();
        };
        // SAFETY: the view written is its own.
        unsafe {
            let views = self.view(View::Timestamp, |views| {
                core::ptr::addr_of_mut!((*views).timestamp).write(timestamp_from(time, zid));
            });
            core::ptr::addr_of!((*views).timestamp)
        }
    }

    /// The sample's source identity, null when it carried none.
    fn source_info_view(&self) -> *const z_source_info_t {
        let Some(info) = self.source_parts() else {
            return core::ptr::null();
        };
        // SAFETY: the view written is its own.
        unsafe {
            let views = self.view(View::SourceInfo, |views| {
                source_info_at(core::ptr::addr_of_mut!((*views).source_info), info);
            });
            core::ptr::addr_of!((*views).source_info)
        }
    }
}

/// The parts of a sample kept past its callback, copied ([`Self::write_kept`]): a kept sample's
/// and a kept reply's, which a marshal views where they lie.
pub(crate) struct SampleParts {
    sample: SampleRef<'static>,
    /// The one block a kept sample's key, payload, attachment, schema, timestamp id and source id
    /// were copied into, which its sample reads. Held, never read: its drop lets the block go.
    _block: Block,
    /// A kept sample's share of the receive buffer its payload lies in, read there and not copied
    /// into `block`; none for a payload that was copied. Held, never read: its drop lets the
    /// buffer go.
    _payload: Option<Block>,
}

impl SampleParts {
    /// [`Self::write_kept`] as a value, for the tests.
    #[cfg(test)]
    pub(crate) fn kept(marshal: &SampleMarshal) -> Result<Self, NoRoom> {
        let mut parts = MaybeUninit::<Self>::uninit();
        let cell = marshal.cell();
        // SAFETY: a place of its own for the parts, which `write_kept` writes whole when it answers
        // `Ok` and leaves holding nothing when it does not.
        unsafe {
            Self::write_kept(
                parts.as_mut_ptr(),
                marshal,
                cell_payload(&cell),
                crate::bytes::LayIn::ARENA,
            )?;
            Ok(parts.assume_init())
        }
    }

    /// Write at `parts_at` the parts of a sample kept past its callback: what `marshal` views, with
    /// `payload` as its payload, the one its cell lends, and its
    /// timestamp as it shows it, with the bytes it reads copied once into one block, one after
    /// another: its key, its payload, its attachment, its encoding's schema, its timestamp's id and
    /// its source's. A payload that lies in a counted receive buffer is not copied: the parts hold a share
    /// of the buffer and read it where it lies, as zenoh-pico's sample copy counts its payload's
    /// slice. The largest block holds the longest key and the largest message together
    /// (`crate::process_pool`). The block is the slot `into` claimed where there is a claim
    /// (`crate::bytes::Block::laid`). Refused room, nothing is written or held.
    ///
    /// Written where the parts lie, so a kept sample's parts are not made on the stack and moved
    /// into their place.
    ///
    /// # Safety
    /// `parts_at` is valid for writes of the parts and aligned for them, and holds nothing to drop.
    // Out of line: a kept sample and a kept reply write their parts through this one body.
    #[inline(never)]
    pub(crate) unsafe fn write_kept(
        parts_at: *mut Self,
        marshal: &SampleMarshal,
        payload: &ByteBuf,
        into: crate::bytes::LayIn<'_>,
    ) -> Result<(), NoRoom> {
        let sample = marshal.parts();
        let timestamp = marshal.timestamp_parts();
        let source_info = marshal.source_parts();
        let shared = sample
            .payload_cell
            .filter(|_| !sample.payload.is_empty())
            // SAFETY: the engine names a sample's cell from a table a link reads into, whose counts
            // are atomic, and holds the buffer while the callback reads the sample.
            .and_then(|cell| unsafe { Block::share_of_cell(cell, sample.payload.as_ptr()) });
        let unlaid = ByteBuf::new();
        // SAFETY: each is the sample's, which outlives the payloads lent over them here.
        let [key, attachment, schema, zid, source] = [
            sample.keyexpr.as_bytes(),
            sample.attachment.unwrap_or_default(),
            sample
                .encoding
                .and_then(|(_, schema)| schema)
                .unwrap_or_default(),
            timestamp.map_or(&[][..], |(_, zid)| zid),
            source_info.map_or(&[][..], wz_session_core::sample::SourceRef::zid),
        ]
        .map(|bytes| unsafe { ByteBuf::lent(bytes) });
        let lent = [
            &key,
            if shared.is_some() { &unlaid } else { payload },
            &attachment,
            &schema,
            &zid,
            &source,
        ];
        let mut starts = [core::ptr::null::<u8>(); 6];
        let block = crate::bytes::lay_parts(&lent, &mut starts, into).ok_or(NoRoom)?;
        let [key_at, copied_at, attachment_at, schema_at, zid_at, source_at] = starts;
        let payload_at = if shared.is_some() {
            sample.payload.as_ptr()
        } else {
            copied_at
        };
        // SAFETY: `laid` wrote each part's bytes at its start of `block`, the key's valid
        // UTF-8 as they were, and a shared payload's bytes lie in the receive buffer, which its
        // link does not write while a share is held. The parts hold the block and the share, so
        // the bytes read here live as long as the parts do.
        unsafe {
            let at = |start: *const u8, len: usize| -> &'static [u8] {
                core::slice::from_raw_parts(start, len)
            };
            let key = core::str::from_utf8_unchecked(at(key_at, sample.keyexpr.len()));
            // Each part is written once, where it lies: the sample made beside them all would be
            // copied over whole.
            core::ptr::addr_of_mut!((*parts_at).sample).write(SampleRef {
                qos: sample.qos,
                payload_cell: shared.as_ref().map(Block::payload_cell),
                attachment: sample
                    .attachment
                    .map(|_| at(attachment_at, attachment.len())),
                encoding: sample.encoding.map(|(packed_id, held)| {
                    (packed_id, held.map(|_| at(schema_at, schema.len())))
                }),
                timestamp: timestamp.map(|(time, zid)| (time, at(zid_at, zid.len()))),
                source_info: source_info.map(|info| {
                    let zid = at(source_at, source.len());
                    wz_session_core::sample::SourceRef::of_parts(zid, info.eid(), info.sn())
                }),
                #[cfg(feature = "link-peer")]
                link_peer: sample.link_peer,
                ..SampleRef::new(
                    key,
                    at(payload_at, payload.len()),
                    sample.kind,
                    sample.reliability,
                )
            });
            core::ptr::addr_of_mut!((*parts_at)._block).write(block);
            core::ptr::addr_of_mut!((*parts_at)._payload).write(shared);
        }
        Ok(())
    }
}

// --- the OWNED sample family ------------------------------------------------

/// A sample kept past its callback, named by the cell of a `z_owned_sample_t`: its marshal, viewing
/// the parts it holds.
#[repr(C)]
pub(crate) struct KeptSample {
    marshal: SampleMarshal,
    parts: SampleParts,
}

impl KeptSample {
    /// Write at `at` the sample `src` views with `payload` as its payload, kept: its parts copied
    /// where they lie ([`SampleParts::write_kept`]) and its marshal written once, over them
    /// ([`SampleMarshal::write_over`]), held by the one cell that will name it, its bytes in the
    /// slot `into` claimed where there is a claim. Refused room, nothing is written or held.
    ///
    /// # Safety
    /// `at` is the place of a kept sample, valid for writes of one and aligned for it, which holds
    /// nothing to drop.
    unsafe fn write_at(
        at: *mut Self,
        src: &SampleMarshal,
        payload: &ByteBuf,
        into: crate::bytes::LayIn<'_>,
    ) -> Result<(), NoRoom> {
        let parts = core::ptr::addr_of_mut!((*at).parts);
        // SAFETY: the caller's: the parts' place in a kept sample's, holding nothing.
        unsafe { SampleParts::write_kept(parts, src, payload, into)? };
        let marshal = core::ptr::addr_of_mut!((*at).marshal);
        // SAFETY: the marshal's place beside the parts written above, which are let go with it.
        unsafe {
            SampleMarshal::write_over(marshal, &*parts);
            (*marshal).held = Held::Kept;
        }
        Ok(())
    }
}

/// Release an owned [`KeptSample`].
///
/// # Safety
/// `handle` must be a live `KeptSample` handle.
unsafe fn free_sample_marshal(handle: *mut c_void) {
    crate::object_slot::release(handle.cast::<KeptSample>());
}

/// The payload the sample cell at `cell` lends, as `z_sample_payload` hands it.
///
/// # Safety
/// `cell` is a sample's cell, whose payload's view holds a payload in its first words
/// (`z_owned_bytes_t::borrowed`), or the zeroes of an empty one.
pub(crate) unsafe fn cell_payload<'a>(cell: *const SampleCell) -> &'a ByteBuf {
    &*core::ptr::addr_of!((*cell).shape.payload).cast::<ByteBuf>()
}

/// Keep the sample the cell `src` names in a place of its own, bound at its final address, and
/// write at `dst` the owned cell that names it. `_Z_ERR_SYSTEM_OUT_OF_MEMORY` when there is no room
/// for its bytes or the pool of samples is full.
///
/// # Safety
/// `dst` is a nulled owned sample; `src` a sample's cell whose handle is not null, which every
/// caller has checked, so it is read without a check of its own.
unsafe fn keep_sample(dst: *mut u8, src: *const c_void, into: crate::bytes::LayIn<'_>) -> ZResult {
    let cell = src.cast::<SampleCell>();
    let marshal = &*(*cell).handle.cast::<SampleMarshal>();
    let Some(slot) = crate::object_slot::Slot::take(crate::object_slot::Kind::Sample) else {
        return crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY;
    };
    // Refused room for the bytes, the place goes back with nothing in it.
    match slot.try_fill_in_place(|at| KeptSample::write_at(at, marshal, cell_payload(cell), into)) {
        Ok(kept) => {
            lay_kept_sample(dst, kept.cast());
            crate::result::Z_OK
        }
        Err(no_room) => crate::bytes::no_room_code(no_room),
    }
}

/// Write at `dst` the owned cell of the kept sample `handle` names: its handle and the view of its
/// payload, read off the kept sample, so a holder that keeps the handle alone (a placed channel's
/// place) lays the owned sample out again where it hands it over.
///
/// # Safety
/// `dst` is a nulled owned sample; `handle` a live kept sample's.
pub(crate) unsafe fn lay_kept_sample(dst: *mut u8, handle: *mut c_void) {
    let cell = dst.cast::<SampleCell>();
    (*handle.cast::<KeptSample>()).marshal.write_cell(cell);
    // The handle as the owner holds it, not one made of the marshal's borrow: the owner's drop
    // gives the kept sample's place back through it, which a shared borrow may not do.
    core::ptr::addr_of_mut!((*cell).handle).write(handle);
}

/// How the sample cell `cell` holds the marshal it names: an owned sample's owns its kept sample,
/// a callback's lends what the engine lends, and a reply's is held as the reply's owners hold it.
///
/// # Safety
/// `cell` is a sample's cell whose handle is not null.
unsafe fn sample_holding(cell: *const c_void) -> crate::abi::Holding {
    let Some(marshal) = sample_marshal(cell.cast()) else {
        return crate::abi::Holding::Lends;
    };
    match marshal.held {
        Held::Kept => crate::abi::Holding::Owns,
        // A reply's sample marshal is the reply's first field (`crate::get::ReplyMarshal`). The
        // reply is read through the cell's handle, not a pointer made of the sample's borrow,
        // which reaches the sample alone and not the reply's fields past it.
        #[cfg(feature = "query")]
        Held::OfReply => match crate::abi::handle_at::<c_void, c_void>(cell) {
            Some(reply) => crate::get::reply_part_holding(reply),
            None => crate::abi::Holding::Lends,
        },
        Held::Lent => crate::abi::Holding::Lends,
    }
}

crate::abi::impl_boxed_element!(
    z_owned_sample_t,
    z_moved_sample_t,
    z_loaned_sample_t,
    SampleShape,
    224,
    free_sample_marshal,
    keep_sample,
    sample_holding,
    crate::handlers::ChannelElement::Sample,
    z_internal_sample_null,
    z_internal_sample_check,
    z_sample_loan,
    z_sample_loan_mut,
    z_sample_move,
    z_sample_take,
    z_sample_drop,
    z_sample_take_from_loaned
);

/// A timestamp of time word `time` and id prefix `zid`, as they lie on the wire: the one the sample
/// and the reply metadata paths both make, so the two cannot render one differently.
fn timestamp_from(time: u64, zid: &[u8]) -> z_timestamp_t {
    z_timestamp_t {
        valid: true,
        id: crate::zid::z_id_t::from_wire(zid),
        time,
    }
}

/// pico `z_sample_kind_t` (`api/constants.h:164-168`): how the sample was
/// issued. A plain C enum, so it occupies an `int`.
pub type z_sample_kind_t = c_int;
/// pico `Z_SAMPLE_KIND_PUT` = 0 (`constants.h:165`), also
/// `Z_SAMPLE_KIND_DEFAULT`.
pub const Z_SAMPLE_KIND_PUT: z_sample_kind_t = 0;
/// pico `Z_SAMPLE_KIND_DELETE` = 1 (`constants.h:166`).
pub const Z_SAMPLE_KIND_DELETE: z_sample_kind_t = 1;

/// The pico kind constant for a wz [`SampleKind`].
pub(crate) fn sample_kind_of(kind: SampleKind) -> z_sample_kind_t {
    match kind {
        SampleKind::Put => Z_SAMPLE_KIND_PUT,
        SampleKind::Del => Z_SAMPLE_KIND_DELETE,
    }
}

// --- C closure callback types ----------------------------------------------

/// pico `z_closure_sample_callback_t`: `void call(z_loaned_sample_t*, void*)`.
pub type z_closure_sample_callback_t =
    Option<unsafe extern "C" fn(*const z_loaned_sample_t, *mut c_void)>;
/// pico `z_closure_drop_callback_t`: `void drop(void*)`.
pub type z_closure_drop_callback_t = Option<unsafe extern "C" fn(*mut c_void)>;

/// Owned sample closure (pico `z_owned_closure_sample_t`, 24 B:
/// `{ context, call, drop }` in that field order).
#[repr(C)]
pub struct z_owned_closure_sample_t {
    pub(crate) context: *mut c_void,
    pub(crate) call: z_closure_sample_callback_t,
    pub(crate) drop: z_closure_drop_callback_t,
}

/// Loaned sample closure (pico `z_loaned_closure_sample_t`), same layout.
#[repr(C)]
pub struct z_loaned_closure_sample_t {
    pub(crate) context: *mut c_void,
    pub(crate) call: z_closure_sample_callback_t,
    pub(crate) drop: z_closure_drop_callback_t,
}

/// Moved sample closure (pico `z_moved_closure_sample_t`).
#[repr(C)]
pub struct z_moved_closure_sample_t {
    pub(crate) _this: z_owned_closure_sample_t,
}

impl z_owned_closure_sample_t {
    #[inline]
    pub(crate) fn null_value() -> Self {
        Self {
            context: core::ptr::null_mut(),
            call: None,
            drop: None,
        }
    }
}

/// The Rust-side wrapper a subscription's callbacks share — the sample plane's
/// instantiation of the shared [`crate::ffi::CClosure`] mechanism (which owns
/// the `{context, call, drop}` shape and the drop-once `Drop`).
///
/// One C subscription fans out to one wz callback PER FACE, so this is held
/// behind an `Arc`: the C `drop(context)` runs when the last face's callback
/// and the registry's SSOT entry have both released it.
pub(crate) type CClosure = FfiClosure<z_closure_sample_callback_t>;

// SAFETY: sharing one subscription's `CClosure` across a per-face callback
// requires `Sync` (for `Arc<CClosure>` — and so each callback — to be `Send`).
// Written per-plane rather than blanket-implemented on the generic, because the
// argument below is specific to THIS plane (see `crate::ffi::CClosure`).
//
// Sharing `&CClosure` is sound because the closure is two C pointers that Rust
// only reads, and WHO calls `call` is pico's contract, which this ABI keeps in
// each arm:
//
// - Without `local-subscriber`, `call` is only ever invoked from the session's
//   drive task: inbound dispatch is the ONLY caller, because every publish is
//   `Locality::Remote` (see `put_options`) and `z_put` stages no loopback fire.
//   That is pico's default build, whose callbacks run on its read task alone.
// - With `local-subscriber`, a session's own put also delivers to its own
//   subscriber inside the call, on the calling thread, while the drive task may
//   be delivering a peer's sample to the same subscriber. pico does exactly
//   that: `_z_session_deliver_push_locally` runs on the thread that called
//   `z_put`, and `_z_trigger_subscriptions_impl` calls the callback after
//   releasing the session mutex (`vendor/zenoh-pico/src/session/subscription.c`
//   @ `sub_info->_callback(&sample, sub_info->_arg);`), so the read task can be
//   in the same callback at once. A program built with that switch is written
//   for it; what it shares between the two calls is its own to guard, as it is
//   against pico.
//
// `drop` runs only when the last `Arc` is released, which cannot overlap a live
// `call` (a running callback holds a reference).
unsafe impl Sync for CClosure {}

/// Marshal a wz LIVELINESS event into the borrowed `z_loaned_sample_t` a C
/// sample closure expects.
///
/// pico hands liveliness events to an ORDINARY `z_closure_sample_t`, so this is
/// the same shape as `hand_sample` with two differences that are
/// the whole mapping: the payload is EMPTY (a presence event carries no data)
/// and the kind carries the discriminator — a token appearing is `PUT`, one
/// going away is `DELETE`. Upstream's `z_sub_liveliness.c` switches on exactly
/// that to print "Alive"/"Dropped".
///
/// # Safety
/// `call` is a C sample callback [`erase_sample_call`] erased, and `ctx` its closure's context.
#[cfg(feature = "liveliness")]
pub(crate) unsafe fn marshal_liveliness(
    call: wz_capi_port::CCall,
    ctx: *mut c_void,
    event: LivelinessSample<'_>,
) {
    let sample = SampleRef::new(
        event.keyexpr,
        &[],
        crate::liveliness::liveliness_sample_kind(event.kind),
        Reliability::default(),
    );
    // SAFETY: the marshal is let go at the end of this call, before `sample` and the event's key.
    let marshal = unsafe { SampleMarshal::lent(&sample, true) };
    let mut cell = marshal.cell();
    // SAFETY: as `marshal_sample`'s.
    unsafe { crate::ffi::InCallback::call(call, lent_cell(&mut cell), ctx) };
}

/// A C liveliness subscriber's closure as the engine's row holds it, as a subscriber's is
/// ([`subscriber_sink`]): each change marshalled into a sample of its kind.
#[cfg(feature = "liveliness")]
pub(crate) fn liveliness_sink(
    closure: CClosure,
    session: Option<wz_capi_port::LetGo>,
) -> crate::session::Liveliness {
    let (context, call, drop) = closure.into_c_parts();
    // SAFETY: as `subscriber_sink`'s: `marshal_liveliness` calls the closure's own C function
    // with its own context, which a C sample closure admits from any thread and from inside
    // itself; the row runs the drop once, after the last call, and the session's hold after it.
    unsafe { held_liveliness(call.map(erase_sample_call), context, drop, session) }
}

/// A C liveliness closure's parts as the cooperative engine's row holds them: this ABI's own
/// liveliness callback.
///
/// # Safety
/// [`crate::callbacks::PicoLiveliness::c`]'s.
#[cfg(feature = "liveliness")]
#[inline(always)]
unsafe fn held_liveliness(
    call: Option<wz_capi_port::CCall>,
    context: *mut c_void,
    drop: Option<wz_capi_port::CDrop>,
    then: Option<wz_capi_port::LetGo>,
) -> crate::session::Liveliness {
    // SAFETY: the caller's.
    unsafe { crate::callbacks::PicoLiveliness::c(call, context, drop, then) }
}

/// Build the wz-side subscriber callback for ONE face from a shared C closure.
///
/// On each delivery it marshals the wz `SampleRef` into a borrowed
/// `z_loaned_sample_t` and invokes the C `call`. The marshal (and so the
/// borrowed keyexpr / payload) is valid only for the duration of that call —
/// pico's contract, which is why the C side must copy anything it keeps. Only the tests make one: a
/// subscriber's row holds the closure itself (`subscriber_sink`), and an
/// advanced subscriber's sink does the same (`crate::advanced`).
#[cfg(test)]
pub(crate) fn make_subscriber_callback(
    closure: Arc<CClosure>,
) -> impl FnMut(&wz_session_core::sink::SampleRef<'_>) + Send + 'static {
    move |view: &wz_session_core::sink::SampleRef<'_>| hand_sample(&closure, view)
}

/// Hand `sample` to the C callback of `closure`, marshalled into the borrowed `z_loaned_sample_t`
/// it reads for the length of the call: for a closure that lies apart from an engine's row (an
/// advanced subscriber's, which its host calls).
#[cfg(any(feature = "advanced", test))]
pub(crate) fn hand_sample(closure: &CClosure, sample: &SampleRef<'_>) {
    if let Some(call) = closure.call {
        // The sample is the one the advanced subscriber's own sink was handed, its timestamp
        // already as that sink shows it.
        // SAFETY: the closure's own C function, with its own context.
        unsafe { marshal_sample(erase_sample_call(call), closure.context.0, sample, true) }
    }
}

/// The cell a callback is lent, as the argument the port passes: made from a mutable place, as a
/// take of it empties it.
fn lent_cell(cell: &mut SampleCell) -> *const c_void {
    core::ptr::from_mut(cell).cast_const().cast::<c_void>()
}

/// A C sample callback as the port holds it ([`wz_capi_port::CCall`]).
fn erase_sample_call(
    call: unsafe extern "C" fn(*const z_loaned_sample_t, *mut c_void),
) -> wz_capi_port::CCall {
    // SAFETY: the two differ in the pointee of the first argument alone, and pointers to sized
    // types are passed alike, so the function is called as it was written to be.
    unsafe {
        core::mem::transmute::<
            unsafe extern "C" fn(*const z_loaned_sample_t, *mut c_void),
            wz_capi_port::CCall,
        >(call)
    }
}

/// The marshal of a C sample closure: `sample` made into the borrowed `z_loaned_sample_t` the C
/// function reads for the length of the call.
///
/// # Safety
/// `call` is a C sample callback [`erase_sample_call`] erased, and `ctx` its closure's context.
pub(crate) unsafe fn marshal_sample(
    call: wz_capi_port::CCall,
    ctx: *mut c_void,
    sample: &SampleRef<'_>,
    shows_timestamp: bool,
) {
    // SAFETY: the marshal is let go at the end of this call, inside the borrows `sample` holds.
    let marshal = unsafe { SampleMarshal::lent(sample, shows_timestamp) };
    let mut cell = marshal.cell();
    // SAFETY: the caller's; the marshal outlives the call, and the borrowed sample is valid only
    // for its length (pico's contract).
    unsafe { crate::ffi::InCallback::call(call, lent_cell(&mut cell), ctx) };
}

/// [`marshal_sample`] of a stretch of samples of one key (`SampleCallback::hand_each`): one marshal
/// over `sample`, whose key alone is read of it, a cell of its own lent for each sample `next` writes
/// over it, and the thread marked inside a callback once for the stretch. A view an accessor wrote of
/// one sample is forgotten before the next is lent ([`SampleMarshal::forget_views`]), so each is
/// written of the sample it is asked of.
///
/// # Safety
/// [`marshal_sample`]'s, for every sample of the stretch.
pub(crate) unsafe fn marshal_samples<'s>(
    call: wz_capi_port::CCall,
    ctx: *mut c_void,
    sample: &mut SampleRef<'s>,
    shows_timestamp: bool,
    mut next: impl wz_session_core::callbacks::SampleStretch<'s>,
) {
    // The marshal and `next` both reach the sample through `at`, so neither's access ends the
    // other's.
    let at: *mut SampleRef<'s> = sample;
    // SAFETY: the marshal is let go at the end of this call, inside the borrows the sample holds.
    let marshal = unsafe { SampleMarshal::viewing(at.cast_const().cast(), shows_timestamp) };
    // SAFETY: `at` is the caller's sample, borrowed for the stretch, and the call that read it
    // through the marshal returned.
    crate::ffi::InCallback::run(|| {
        while next.next(unsafe { &mut *at }) {
            // Each sample's own cell, of the payload the sample holds now, whatever a take did to the
            // cell of the one before.
            let mut cell = marshal.cell();
            // SAFETY: the caller's; the marshal outlives the call.
            unsafe { crate::ffi::InCallback::call_in_run(call, lent_cell(&mut cell), ctx) };
            marshal.forget_views();
            if !next.more() {
                break;
            }
        }
    });
}

/// A C subscriber's closure as the engine's row holds it: its C function, context and drop,
/// and for a background subscriber `session`, the hold of its session's count, let go of after
/// the C drop, so the session's close waits for the closure as pico's does
/// (`_z_sync_group_wait`). The engine calls it through a shared borrow, from any thread and from
/// inside itself, as zenoh-pico calls a subscription's callback with no lock held
/// (`session/subscription.c`, `_z_trigger_subscriptions_impl`), and lets go of it once, after
/// its last call. Nothing of it lies in the subscriber's place, which goes back with its handle.
/// The cooperative engine's row holds this ABI's own sample, which calls the marshal by name
/// (`crate::callbacks`); the tokio engine's holds the port's sink, the marshal beside it.
pub(crate) fn subscriber_sink(
    closure: CClosure,
    session: Option<wz_capi_port::LetGo>,
) -> crate::session::Sample {
    let (context, call, drop) = closure.into_c_parts();
    // SAFETY: `marshal_sample` calls the closure's own C function with its own context, which a
    // C sample closure admits from any thread and from inside itself (`CClosure` is `Sync` for
    // this plane); the row runs the drop once, after the last call, and lets the session's hold
    // go after it.
    unsafe { held_sample(call.map(erase_sample_call), context, drop, session) }
}

/// A C sample closure's parts as the cooperative engine's row holds them: this ABI's own sample.
///
/// # Safety
/// [`crate::callbacks::PicoSample::c`]'s.
#[inline(always)]
unsafe fn held_sample(
    call: Option<wz_capi_port::CCall>,
    context: *mut c_void,
    drop: Option<wz_capi_port::CDrop>,
    then: Option<wz_capi_port::LetGo>,
) -> crate::session::Sample {
    // SAFETY: the caller's.
    unsafe { crate::callbacks::PicoSample::c(call, context, drop, then) }
}

/// pico `z_timestamp_t` (`protocol/core.h:116-120`), 32 B measured:
/// `{ bool valid; _z_id_t id; _z_ntp64_t time; }`.
///
/// Crosses the boundary BY VALUE through `z_timestamp_new`, and a C program
/// stack-allocates it, so the field order and the padding are both ABI.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct z_timestamp_t {
    /// pico treats an all-zero timestamp as unset; this is its explicit flag.
    pub valid: bool,
    pub id: crate::zid::z_id_t,
    pub time: u64,
}

/// The sample's ATTACHMENT (pico `z_sample_attachment`).
///
/// A sample that carried none lends EMPTY bytes rather than NULL: pico's
/// `_z_sample_t.attachment` is a value, never a pointer, so its accessor cannot
/// return NULL
/// (`vendor/zenoh-pico/src/api/api.c` @ `z_sample_attachment(const z_loaned_sample_t *sample) { return &sample->attachment; }`),
/// and its own examples hand the answer to the bytes calls without a check for
/// one (`vendor/zenoh-pico/examples/unix/c11/z_sub_attachment.c` @ `ze_deserializer_from_bytes(attachment);`).
/// A program tells an attachment by its length. NULL answers only a NULL sample.
#[no_mangle]
pub unsafe extern "C" fn z_sample_attachment(
    sample: *const z_loaned_sample_t,
) -> *const z_loaned_bytes_t {
    if sample.is_null() {
        return core::ptr::null();
    }
    // An empty sample's attachment is empty bytes, as zenoh-pico's empty sample holds them.
    sample_marshal(sample).map_or(crate::abi::empty_bytes(), SampleMarshal::attachment_view)
}

/// The sample's ENCODING (pico `z_sample_encoding`).
///
/// A sample that carried none reports the DEFAULT encoding rather than NULL:
/// pico's `_z_sample_t.encoding` is a value, never a pointer, so its accessor
/// cannot return NULL and a program does not check for one
/// (`vendor/zenoh-pico/src/api/api.c` @ `z_sample_encoding(const z_loaned_sample_t *sample) { return &sample->encoding; }`).
#[no_mangle]
pub unsafe extern "C" fn z_sample_encoding(
    sample: *const z_loaned_sample_t,
) -> *const crate::encoding::z_loaned_encoding_t {
    if sample.is_null() {
        return core::ptr::null();
    }
    // An empty sample's encoding is the default, as zenoh-pico's empty sample holds it.
    sample_marshal(sample).map_or(
        crate::encoding::z_encoding_loan_default(),
        SampleMarshal::encoding_view,
    )
}

/// The sample's TIMESTAMP, or NULL when it carried none (pico
/// `z_sample_timestamp`).
///
/// pico returns NULL for an absent timestamp (`api.c`, guarded by
/// `_z_timestamp_check`), and `z_sub_attachment.c` branches on exactly that.
#[no_mangle]
pub unsafe extern "C" fn z_sample_timestamp(
    sample: *const z_loaned_sample_t,
) -> *const z_timestamp_t {
    sample_marshal(sample).map_or(core::ptr::null(), SampleMarshal::timestamp_view)
}

/// The NTP64 time word of a timestamp (pico `z_timestamp_ntp64_time`).
#[no_mangle]
pub unsafe extern "C" fn z_timestamp_ntp64_time(ts: *const z_timestamp_t) -> u64 {
    if ts.is_null() {
        0
    } else {
        (*ts).time
    }
}

/// The zid of a timestamp (pico `z_timestamp_id`).
#[no_mangle]
pub unsafe extern "C" fn z_timestamp_id(ts: *const z_timestamp_t) -> crate::zid::z_id_t {
    if ts.is_null() {
        return crate::zid::z_id_t::empty();
    }
    (*ts).id
}

/// The wall clock as an NTP64 word, through the host's [`EpochSource`]: the tokio engine's
/// runtime's where that engine is built in, the cooperative engine's host's otherwise (the
/// process's on a host, the board's in a Zephyr image). A clock set before 1970, or a board that
/// does not know the date yet, reads as the epoch itself.
///
/// [`EpochSource`]: wz_session_core::epoch::EpochSource
fn wall_clock_ntp64() -> u64 {
    {
        use wz_session_core::epoch::EpochSource;
        crate::coop_host::epoch()
            .try_now_ntp64()
            .map_or(0, |ntp| ntp.as_word())
    }
}

/// Mint a timestamp from a session's clock and zid (pico `z_timestamp_new`).
///
/// pico's reads the time since the epoch, gives it when it is later than the last time the session
/// gave and the last plus one otherwise, and pairs it with the session's zid
/// (`vendor/zenoh-pico/src/api/api.c` @ `z_result_t z_timestamp_new(`); it applies no policy, and
/// fails only when the time cannot be read or the session already gave the greatest time there is
/// (`Z_ERR_TIMESTAMP_GENERATION_FAILED`). This reads one of two clocks and then applies pico's rule
/// through the session's last time given:
///
/// - with a registered clock, the session's node clock, which reads that clock and applies no
///   stamping policy: the `clock-quality-stamping` policy is the stamper's (the data the node
///   stamps), not a program's that asks for the time;
/// - with nothing registered, the wall clock.
///
/// A program may register a clock and remove it while the session is open, so one session's stamps
/// can come from both; the one last time given is what keeps them strictly increasing across that,
/// as pico's keeps them across a clock that steps back. The session's advanced publisher stamps its
/// samples through the same last time given, as pico's stamps them with this function. Where the
/// session's node holds a clock, that last time is the clock's last stamp (`SessionTime`), so a time
/// given is also past the times of other nodes the clock absorbed.
#[no_mangle]
pub unsafe extern "C" fn z_timestamp_new(
    ts: *mut z_timestamp_t,
    zs: *const z_loaned_session_t,
) -> ZResult {
    guarded(|| {
        // pico's one refusal of the three, a null pointer as a session that holds none
        // (`vendor/zenoh-pico/src/api/api.c` @ `if ((ts == NULL) || (zs == NULL) || _Z_RC_IS_NULL(zs)) {`).
        if ts.is_null() {
            return Z_EINVAL;
        }
        let Some(state) = session_handle(zs) else {
            return Z_EINVAL;
        };
        // pico clears the timestamp before it reads the clock, so one it refuses is not valid.
        *ts = z_timestamp_t {
            valid: false,
            id: crate::zid::z_id_t::empty(),
            time: 0,
        };
        session_stamp(
            engine_ref(state),
            &state.ext.time,
            state.drive.zid(),
            &mut *ts,
        )
    })
}

/// Write into `ts` the next time of the session whose engine is `engine`, whose times are
/// `time` and whose id is `zid`: what [`z_timestamp_new`] gives a program, and a publisher that
/// timestamps its writes each of them ([`session_timestamp`]).
fn session_stamp(
    engine: &crate::session::Engine,
    time: &crate::last_timestamp::SessionTime,
    zid: [u8; crate::zid::Z_ID_SIZE],
    ts: &mut z_timestamp_t,
) -> ZResult {
    #[cfg(any(feature = "advanced", feature = "clock-source"))]
    use crate::last_timestamp::Reading;
    // The session's node clock, lent for the call by the engine that keeps it.
    #[cfg(any(feature = "advanced", feature = "clock-source"))]
    let clock = engine.node_clock().view();
    #[cfg(not(any(feature = "advanced", feature = "clock-source")))]
    let _ = engine;
    // A registered clock that cannot say what time it is leaves no time to give: pico's own
    // answer to a time it cannot read, and the system clock is not the fallback of a clock the
    // program chose.
    #[cfg(feature = "clock-source")]
    let reading = if wz_node_time::instruments::clocks().is_empty() {
        Some(Reading::Read(wall_clock_ntp64()))
    } else {
        clock_reading(clock).map(Reading::Stamped)
    };
    #[cfg(all(feature = "advanced", not(feature = "clock-source")))]
    let reading = Some(Reading::Read(wall_clock_ntp64()));
    #[cfg(any(feature = "advanced", feature = "clock-source"))]
    let give = |reading| time.give_by(reading, clock);
    #[cfg(not(any(feature = "advanced", feature = "clock-source")))]
    let reading = Some(wall_clock_ntp64());
    #[cfg(not(any(feature = "advanced", feature = "clock-source")))]
    let give = |reading| time.give(reading);
    session_timestamp(reading, give, zid, ts)
}

/// The time [`session_stamp`] gives, as a write of the session's carries it, or its code.
// Out of line: only a write that carries the session's time takes one.
#[cold]
#[inline(never)]
fn next_stamp(
    engine: &crate::session::Engine,
    time: &crate::last_timestamp::SessionTime,
    zid: [u8; crate::zid::Z_ID_SIZE],
) -> Result<wz_session_core::sample::TimestampHint, ZResult> {
    let mut ts = z_timestamp_t {
        valid: false,
        id: crate::zid::z_id_t::empty(),
        time: 0,
    };
    match session_stamp(engine, time, zid, &mut ts) {
        // SAFETY: a live local.
        Z_OK => unsafe { timestamp_parts_of(&ts) }
            .and_then(hint_of)
            .ok_or(Z_ERR_GENERIC),
        code => Err(code),
    }
}

/// Write into `ts` what [`z_timestamp_new`] gives a session whose times are given by `give` (the
/// session's [`SessionTime`](crate::last_timestamp::SessionTime)) and whose id is `zid`, for a
/// clock that reads `reading` (`None` when it cannot say what time it is): pico's rule (`vendor/zenoh-pico/src/api/api.c` @ `if (time > s->_last_timestamp) {`), with
/// pico's codes for a time that cannot be read and for a session with no greater time left to give,
/// which write nothing. Written where the caller's timestamp lies rather than handed back, since a
/// timestamp handed back had its id, which lies one byte in, moved into place byte by byte.
fn session_timestamp<R>(
    reading: Option<R>,
    give: impl FnOnce(R) -> Option<u64>,
    zid: [u8; crate::zid::Z_ID_SIZE],
    ts: &mut z_timestamp_t,
) -> ZResult {
    let Some(reading) = reading else {
        return Z_ERR_GENERIC;
    };
    let Some(time) = give(reading) else {
        return Z_ERR_TIMESTAMP_GENERATION_FAILED;
    };
    *ts = z_timestamp_t {
        valid: true,
        id: crate::zid::z_id_t { id: zid },
        time,
    };
    Z_OK
}

#[cfg(test)]
mod session_timestamp_tests {
    use super::{session_timestamp, z_timestamp_t};
    use crate::last_timestamp::SessionTime;
    use crate::result::{Z_ERR_GENERIC, Z_ERR_TIMESTAMP_GENERATION_FAILED, Z_OK};

    const ZID: [u8; crate::zid::Z_ID_SIZE] = [0x3a; crate::zid::Z_ID_SIZE];

    /// A timestamp as `z_timestamp_new` clears it before it reads the clock.
    fn cleared() -> z_timestamp_t {
        z_timestamp_t {
            valid: false,
            id: crate::zid::z_id_t::empty(),
            time: 0,
        }
    }

    fn time_of(reading: Option<u64>, last: &SessionTime) -> u64 {
        let mut given = cleared();
        assert_eq!(
            session_timestamp(reading, |reading| last.give(reading), ZID, &mut given),
            Z_OK
        );
        assert!(given.valid, "a given timestamp is valid");
        assert_eq!(given.id.id, ZID, "and carries the session's zid");
        given.time
    }

    /// The code a refused stamp answers with, each refusal checked to have written nothing.
    fn refusal_of(reading: Option<u64>, last: &SessionTime) -> crate::result::ZResult {
        let mut refused = cleared();
        let code = session_timestamp(reading, |reading| last.give(reading), ZID, &mut refused);
        assert!(!refused.valid, "a refused stamp writes nothing");
        assert_eq!(refused.id.id, [0; crate::zid::Z_ID_SIZE]);
        assert_eq!(refused.time, 0);
        code
    }

    /// The wall clock reads the same word twice (two calls within its resolution): the second
    /// stamp is the first plus one, not a duplicate.
    #[test]
    fn a_wall_clock_that_reads_the_same_twice_gives_strictly_increasing_stamps() {
        let last = SessionTime::new();
        let wall = 0x6900_0000_8000_0000;
        let first = time_of(Some(wall), &last);
        let second = time_of(Some(wall), &last);
        assert_eq!(first, wall);
        assert_eq!(second, wall + 1);
    }

    /// A registered clock ahead of the wall clock is removed while the session is open: the wall
    /// clock's next reading is behind the last stamp, and the stamp goes on from the last one
    /// given rather than back to the wall clock.
    #[test]
    fn a_stamp_after_a_clock_ahead_is_removed_does_not_go_back() {
        let last = SessionTime::new();
        let wall = 0x6900_0000_0000_0000;
        let registered = 0xEE6B_2800_0000_0010;
        assert_eq!(time_of(Some(wall), &last), wall);
        assert_eq!(time_of(Some(registered), &last), registered);
        assert_eq!(time_of(Some(wall + 5), &last), registered + 1);
    }

    /// A clock that cannot say what time it is gives no stamp, with pico's generic code, and
    /// leaves the last time given as it was.
    #[test]
    fn a_clock_that_cannot_be_read_is_refused_and_moves_nothing() {
        let last = SessionTime::new();
        assert_eq!(time_of(Some(50), &last), 50);
        assert_eq!(refusal_of(None, &last), Z_ERR_GENERIC);
        assert_eq!(time_of(Some(50), &last), 51);
    }

    /// A session that gave the greatest time there is has none greater to give, and says so with
    /// pico's own code.
    #[test]
    fn a_session_with_no_greater_time_left_is_refused_with_picos_code() {
        let last = SessionTime::new();
        assert_eq!(time_of(Some(u64::MAX), &last), u64::MAX);
        assert_eq!(
            refusal_of(Some(u64::MAX), &last),
            Z_ERR_TIMESTAMP_GENERATION_FAILED
        );
    }
}

/// A program's stamps (`z_timestamp_new`) and the session's advanced publisher's are one order,
/// which is the node clock's own until the session is given a history clock. The node clock is
/// the advanced plane's in a build with `advanced-node-clock`.
#[cfg(all(test, feature = "advanced", feature = "advanced-node-clock"))]
mod one_session_time_tests {
    use alloc::sync::Arc;
    use core::ffi::c_void;
    use core::sync::atomic::{AtomicU32, Ordering};

    use wz_node_time::node_clock::{NodeHlc, NodeHlcRef, TimestampingEnabled};
    use wz_session_core::epoch::{EpochSource, EpochUnavailable, SinceEpoch};
    use wz_session_core::ntp64::Ntp64;
    use wz_session_core::publish_options::PublishError;
    use wz_session_core::WhatAmI;

    use super::{session_timestamp, z_timestamp_t};
    use wz_node_time::program_closure::Closure;

    use crate::last_timestamp::{HistoryReadFn, Reading, SessionTime};

    const ZID: [u8; crate::zid::Z_ID_SIZE] = [0x4b; crate::zid::Z_ID_SIZE];

    /// The seconds the session's node clock reads.
    const CLOCK_SECS: u64 = 1_000_000;

    /// A clock of the program's that stands still, so every step forward is the clocks' order and
    /// not time passing, counting how often it is read.
    struct StandingClock(Arc<AtomicU32>);

    impl EpochSource for StandingClock {
        fn try_since_epoch(&self) -> Result<SinceEpoch, EpochUnavailable> {
            self.0.fetch_add(1, Ordering::Relaxed);
            Ok(SinceEpoch {
                secs: CLOCK_SECS,
                nanos: 0,
            })
        }
    }

    fn node_clock() -> NodeHlc {
        node_clock_counting(Arc::default())
    }

    fn node_clock_counting(reads: Arc<AtomicU32>) -> NodeHlc {
        NodeHlc::for_node_over_source_by(
            &ZID,
            WhatAmI::Peer,
            TimestampingEnabled::all(true),
            StandingClock(reads),
            &wz_session_core::policy::SessionPolicy::defaults(),
            &wz_session_core::limits::RuntimeLimits::BUILD,
        )
        .with_trusted_only_stamping(false)
    }

    /// The word of the instant the node clock stands at.
    fn standing() -> u64 {
        Ntp64::from_unix(CLOCK_SECS, 0).as_word()
    }

    /// What `z_timestamp_new` answers for `reading`, on a session whose node clock is `hlc`: the
    /// time given, or the code.
    fn answered(
        reading: Reading,
        time: &SessionTime,
        hlc: NodeHlcRef<'_>,
    ) -> Result<u64, crate::result::ZResult> {
        let mut given = z_timestamp_t {
            valid: false,
            id: crate::zid::z_id_t::empty(),
            time: 0,
        };
        let give = |reading| time.give_by(reading, hlc);
        match session_timestamp(Some(reading), give, ZID, &mut given) {
            crate::result::Z_OK => Ok(given.time),
            code => Err(code),
        }
    }

    /// The program's stamp from a wall clock that reads `wall`.
    fn program(wall: u64, time: &SessionTime, hlc: NodeHlcRef<'_>) -> u64 {
        answered(Reading::Read(wall), time, hlc).expect("the program is given a time")
    }

    /// The program's stamp from a registered clock, read through the node clock.
    fn registered(time: &SessionTime, hlc: NodeHlcRef<'_>) -> u64 {
        let stamp = hlc.clock_stamp().expect("the node holds a clock").time;
        answered(Reading::Stamped(stamp), time, hlc).expect("the program is given a time")
    }

    /// What the advanced publisher stamps a sample with.
    fn sample(time: &SessionTime, hlc: NodeHlcRef<'_>) -> u64 {
        time.history_stamp(hlc).expect("the session has time left")
    }

    /// A history clock that reads the seconds its context is.
    fn history_at(secs: usize) -> Option<Closure<HistoryReadFn>> {
        unsafe extern "C" fn read(secs: *mut u64, nanos: *mut u32, at: *mut c_void) -> i8 {
            // SAFETY: the library hands writable places.
            unsafe {
                *secs = at as usize as u64;
                *nanos = 0;
            }
            0
        }
        // SAFETY: the read takes its context as a number and may be called from any thread.
        let clock = unsafe {
            Closure::new(
                read as HistoryReadFn,
                None,
                core::ptr::without_provenance_mut(secs),
            )
        };
        Some(clock)
    }

    /// The word of the instant a history clock at `secs` reads.
    fn history_word(secs: usize) -> u64 {
        Ntp64::from_unix(secs as u64, 0).as_word()
    }

    /// A session that already gave the greatest time there is refuses a sample, as pico refuses
    /// the put whose `z_timestamp_new` failed, and refuses the program from either clock.
    #[test]
    fn a_session_with_no_time_left_refuses_a_sample() {
        let node = node_clock();
        let hlc = node.view();
        let time = SessionTime::new();
        assert_eq!(program(u64::MAX, &time, hlc), u64::MAX);
        assert_eq!(
            time.history_stamp(hlc),
            Err(PublishError::TimestampExhausted)
        );
        let refused = Err(crate::result::Z_ERR_TIMESTAMP_GENERATION_FAILED);
        let stamp = hlc.clock_stamp().expect("the node holds a clock").time;
        assert_eq!(answered(Reading::Stamped(stamp), &time, hlc), refused);
        assert_eq!(answered(Reading::Read(1), &time, hlc), refused);
    }

    /// A program stamp from the wall clock, a sample, a program stamp from the node clock (a
    /// registered clock is read through it), the wall clock again far behind once the clock is
    /// removed, and a sample: each strictly after the one before; a wall clock ahead of them all
    /// is given as it reads.
    #[test]
    fn a_programs_and_a_publishers_stamps_are_one_order_across_a_change_of_clock() {
        let node = node_clock();
        let hlc = node.view();
        let time = SessionTime::new();
        let ahead = standing() + 0x1234_5677;
        assert_eq!(program(ahead, &time, hlc), ahead, "as the clock reads");
        assert_eq!(sample(&time, hlc), ahead + 1);
        assert_eq!(registered(&time, hlc), ahead + 2);
        let behind = standing() - 3_600 * (1u64 << 32);
        assert_eq!(program(behind, &time, hlc), ahead + 3);
        assert_eq!(sample(&time, hlc), ahead + 4);
        assert_eq!(program(ahead + 9, &time, hlc), ahead + 9);
    }

    /// A time the node's clock absorbed from another node is behind every stamp the session gives
    /// after it, whichever clock the stamp is read from. Turned red by a program's stamp given
    /// beside the node clock's word and not by it.
    #[test]
    fn a_stamp_is_past_a_time_the_node_learned() {
        let within_bound = node_clock().max_delta_word().expect("a clock has a bound") / 2;
        let stampers: [fn(&SessionTime, NodeHlcRef<'_>) -> u64; 3] = [
            |time, hlc| program(standing(), time, hlc),
            registered,
            sample,
        ];
        for stamper in stampers {
            let node = node_clock();
            let hlc = node.view();
            let learned = standing() + within_bound;
            assert_eq!(hlc.absorb_word(learned), Some(true));
            assert!(stamper(&SessionTime::new(), hlc) > learned);
        }
    }

    /// A stamp reads the node's clock at most once: none for a program's from the wall clock, one
    /// for a registered clock's and for a sample. Turned red by a stamp the clock learns by
    /// reading its source again.
    #[test]
    fn a_stamp_reads_the_clock_once() {
        let reads = Arc::new(AtomicU32::new(0));
        let node = node_clock_counting(Arc::clone(&reads));
        let hlc = node.view();
        let time = SessionTime::new();
        let taken = || reads.swap(0, Ordering::Relaxed);
        let _ = program(standing() + 200, &time, hlc);
        assert_eq!(taken(), 0, "the wall clock was read by the program's door");
        let _ = registered(&time, hlc);
        assert_eq!(taken(), 1);
        let _ = sample(&time, hlc);
        assert_eq!(taken(), 1);
    }

    /// A history clock behind the node's: a session that gave no time stamps its samples as that
    /// clock reads, whatever the node's clock learned meanwhile; a session that gave one goes on
    /// from it. Turned red by a history clock's reading given by the node clock, or by an order
    /// begun again at the setting.
    #[test]
    fn a_history_clock_behind_the_nodes_is_pulled_only_by_what_the_session_gave() {
        let node = node_clock();
        let hlc = node.view();
        let within_bound = hlc.max_delta_word().expect("a clock has a bound") / 2;
        assert_eq!(hlc.absorb_word(standing() + within_bound), Some(true));
        let fresh = SessionTime::new();
        fresh.set_history_clock(history_at(10), hlc);
        assert_eq!(sample(&fresh, hlc), history_word(10));
        assert_eq!(sample(&fresh, hlc), history_word(10) + 1);
        assert_eq!(hlc.absorb_word(standing() + within_bound + 9), Some(true));
        fresh.set_history_clock(history_at(11), hlc);
        assert_eq!(sample(&fresh, hlc), history_word(11));

        let given = SessionTime::new();
        let before = program(standing(), &given, hlc);
        given.set_history_clock(history_at(10), hlc);
        let after = sample(&given, hlc);
        assert!(after > before, "{after} after {before}");
    }

    /// A history clock far ahead of the node's: the session's stamps go on from it, set and
    /// unset, and the node's own clock, which does not accept a time so far ahead, stays where it
    /// is. Turned red by a history clock's reading that moves the node clock, or an unsetting that
    /// forgets the last time given.
    #[test]
    fn a_history_clock_far_ahead_orders_the_session_and_not_the_node() {
        let node = node_clock();
        let hlc = node.view();
        let time = SessionTime::new();
        let far = CLOCK_SECS as usize * 2;
        time.set_history_clock(history_at(far), hlc);
        assert_eq!(sample(&time, hlc), history_word(far));
        assert_eq!(program(standing(), &time, hlc), history_word(far) + 1);
        assert_eq!(registered(&time, hlc), history_word(far) + 2);
        time.set_history_clock(None, hlc);
        assert_eq!(sample(&time, hlc), history_word(far) + 3);
        let own = hlc.clock_stamp().expect("the node holds a clock").time;
        assert!(own < history_word(far), "the node's own: {own}");
    }

    /// Run `threads`, each a list of stamps in its order, on threads of a model's run over one
    /// session: every stamp of all is distinct, and each thread's go forward.
    #[cfg(feature = "model")]
    fn stamps_of_threads_are_one_order(
        search: wz_host_sync::model::Search,
        threads: [fn(NodeHlcRef<'_>, &SessionTime) -> alloc::vec::Vec<u64>; 2],
    ) -> usize {
        use alloc::vec::Vec;
        use wz_platform::sync::Lock;
        wz_host_sync::model::check_with(search, move || {
            let node = Arc::new(node_clock());
            let time = Arc::new(SessionTime::new());
            let threads = threads.map(|stamps| {
                let (node, time) = (Arc::clone(&node), Arc::clone(&time));
                let given = Arc::new(Lock::new(Vec::new()));
                let kept = Arc::clone(&given);
                let thread = wz_host_sync::spawn_fn(move || {
                    let stamped = stamps(node.view(), &time);
                    kept.with(|kept| *kept = stamped);
                })
                .expect("a thread of the model");
                (thread, given)
            });
            let mut all = Vec::new();
            for (thread, given) in threads {
                thread.join();
                let mine = given.with(core::mem::take);
                assert!(
                    mine.windows(2).all(|pair| pair[0] < pair[1]),
                    "one thread's stamps go forward: {mine:x?}"
                );
                all.extend(mine);
            }
            all.sort_unstable();
            assert!(
                all.windows(2).all(|pair| pair[0] < pair[1]),
                "no two stamps of the session are the same time: {all:x?}"
            );
            let last = all.last().copied().expect("the threads stamped");
            let next = program(standing(), &time, node.view());
            assert!(next > last, "a stamp after them all is past them all");
        })
    }

    /// A program and a publisher stamping one session from threads of their own are each given
    /// times no other stamp of the session has, and each thread's own go forward, in every
    /// schedule of the two within the model checker's bound. The search must reach more than one
    /// schedule, or the session's time was not a word the model switches at.
    #[cfg(feature = "model")]
    #[test]
    fn programs_and_publishers_on_threads_are_given_distinct_increasing_times() {
        let runs = stamps_of_threads_are_one_order(
            wz_host_sync::model::Search::default(),
            [
                |hlc, time| {
                    alloc::vec![
                        program(standing(), time, hlc),
                        program(standing(), time, hlc)
                    ]
                },
                |hlc, time| alloc::vec![sample(time, hlc), sample(time, hlc)],
            ],
        );
        assert!(runs > 1, "the search reached one schedule only");
    }

    /// A history clock set while a program stamps on another thread: the times given before,
    /// during and after the setting are one order, though the setting moves the last time given
    /// from the node clock's word to the session's. Turned red by `apart` said after `gave` is
    /// read, by `gave` said after `apart` is read, and by a stamp apart given with no lock.
    #[cfg(feature = "model")]
    #[test]
    fn a_history_clock_set_beside_a_stamping_program_keeps_one_order() {
        let runs = stamps_of_threads_are_one_order(
            wz_host_sync::model::Search::default(),
            [
                |hlc, time| {
                    alloc::vec![
                        program(standing(), time, hlc),
                        program(standing(), time, hlc),
                        registered(time, hlc)
                    ]
                },
                |hlc, time| {
                    time.set_history_clock(history_at(10), hlc);
                    alloc::vec![sample(time, hlc), program(standing(), time, hlc)]
                },
            ],
        );
        assert!(runs > 1, "the search reached one schedule only");
    }
}

/// What [`z_timestamp_new`] reads, before the session's last time given is applied, when a clock is
/// registered: the session's node clock's next time, with no stamping policy applied, or `None`
/// when the clock cannot say what time it is.
#[cfg(feature = "clock-source")]
fn clock_reading(hlc: wz_node_time::node_clock::NodeHlcRef<'_>) -> Option<u64> {
    hlc.clock_stamp().map(|stamp| stamp.time)
}

#[cfg(all(test, feature = "clock-source"))]
mod clock_reading_tests {
    use wz_node_time::node_clock::{NodeHlc, TimestampingEnabled};
    use wz_node_time::timestamp_source::SystemEpoch;
    use wz_session_core::WhatAmI;

    use super::clock_reading;

    /// A node whose clock is not trusted stamps none of its data under `trusted-only`, and a
    /// program that asks for the time is given the clock's all the same: one clock, so what the
    /// program is given and what the node stamps once the clock is trusted interleave.
    #[test]
    fn a_trusted_only_session_gives_a_program_the_time_of_the_clock_it_stamps_data_with() {
        let zid = [0x5c; crate::zid::Z_ID_SIZE];
        let hlc = NodeHlc::for_node_over_source_by(
            &zid,
            WhatAmI::Peer,
            TimestampingEnabled::all(true),
            SystemEpoch,
            &wz_session_core::policy::SessionPolicy::defaults(),
            &wz_session_core::limits::RuntimeLimits::BUILD,
        )
        .with_trusted_only_stamping(true);
        assert!(
            hlc.stamp().is_none(),
            "no reference reported: no data is stamped"
        );
        let first = clock_reading(hlc.view()).expect("the program is given the time");
        assert!(hlc.report_sync_acquired());
        let stamped = hlc.stamp().expect("a trusted clock stamps data").time;
        let second = clock_reading(hlc.view()).expect("and given it again");
        assert!(
            first < stamped && stamped < second,
            "one clock: {first} {stamped} {second}"
        );
    }

    /// A node that holds no clock has no time to give from it.
    #[test]
    fn a_session_with_no_clock_gives_no_time_from_it() {
        assert!(clock_reading(NodeHlc::disabled().view()).is_none());
    }
}

/// Default publisher-put options (pico `z_publisher_put_options_default`).
///
/// Same layout discipline as [`z_publisher_options_t`]: the tail is
/// feature-conditional in pico's header, and these offsets were read off the
/// GENERATED `config.h`.
#[repr(C)]
pub struct z_publisher_put_options_t {
    pub encoding: *mut c_void,
    pub timestamp: *mut z_timestamp_t,
    pub attachment: *mut z_moved_bytes_t,
    #[cfg(feature = "unstable-api")]
    pub source_info: *mut z_source_info_t,
}

/// What `z_publisher_put_options_t` sends beside a publisher's put ([`SendFacts`]): no levels,
/// which the publisher was declared with.
static PUBLISHER_PUT_SEND: SendFacts = SendFacts {
    encoding: Some(field_at!(z_publisher_put_options_t, encoding: *mut c_void)),
    attachment: Some(field_at!(z_publisher_put_options_t, attachment: *mut z_moved_bytes_t)),
    timestamp: Some(field_at!(z_publisher_put_options_t, timestamp: *mut z_timestamp_t)),
    #[cfg(feature = "unstable-api")]
    source_info: Some(field_at!(
        z_publisher_put_options_t,
        source_info: *mut z_source_info_t
    )),
    #[cfg(not(feature = "unstable-api"))]
    source_info: None,
    is_express: None,
    levels: None,
};

/// Where `ze_advanced_publisher_put_options_t` holds what an advanced put sends beside its
/// payload: the encoding and the attachment its embedded put options move in, and the timestamp
/// they state, which the sample is sent and kept with in place of the publisher's. zenoh-pico
/// writes its own over it (cell `ze_advanced_publisher_put 0 scene-timestamp`). The source info is
/// not read: it is the publisher's number, which its subscribers order and recover by.
#[cfg(feature = "advanced")]
static ADVANCED_PUT_SEND: SendFacts = SendFacts {
    encoding: Some(field_at!(
        crate::advanced::ze_advanced_publisher_put_options_t,
        put_options.encoding: *mut c_void
    )),
    attachment: Some(field_at!(
        crate::advanced::ze_advanced_publisher_put_options_t,
        put_options.attachment: *mut z_moved_bytes_t
    )),
    timestamp: Some(field_at!(
        crate::advanced::ze_advanced_publisher_put_options_t,
        put_options.timestamp: *mut z_timestamp_t
    )),
    source_info: None,
    is_express: None,
    levels: None,
};

/// What an advanced delete reads of its options: the timestamp, as an advanced put
/// ([`ADVANCED_PUT_SEND`]).
#[cfg(feature = "advanced")]
static ADVANCED_DELETE_SEND: SendFacts = SendFacts {
    encoding: None,
    attachment: None,
    timestamp: Some(field_at!(
        crate::advanced::ze_advanced_publisher_delete_options_t,
        timestamp: *mut c_void
    )),
    source_info: None,
    is_express: None,
    levels: None,
};

/// What `z_publisher_put_options_t` holds at its default beside zeroes: nothing, the publisher's
/// levels being its declaration's. An advanced publisher's put options embed it.
pub(crate) const PUBLISHER_PUT_SET: &[Preset] = &[];

/// The defaults [`z_publisher_put_options_default`] writes.
const PUBLISHER_PUT_DEFAULTS: Defaults = defaults!(z_publisher_put_options_t, PUBLISHER_PUT_SET);

/// Fill default publisher-put options (pico `z_publisher_put_options_default`).
#[no_mangle]
pub unsafe extern "C" fn z_publisher_put_options_default(options: *mut z_publisher_put_options_t) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), PUBLISHER_PUT_DEFAULTS) };
}

// --- publisher -------------------------------------------------------------

/// The QoS and the destination a publisher's declaration, a session's put and a session's delete
/// state: the fields their three options structs share, the core's [`QosLevels`], read by one body
/// ([`PicoLevels::stated`]) and laid over a publish's options by one body ([`QosLevels::apply`]).
///
/// pico stores a publisher's in the publisher at declare
/// (`vendor/zenoh-pico/src/net/primitives.c` @
/// `publisher->_congestion_control = congestion_control;`) and `z_publisher_put`
/// and `z_publisher_delete` send with THOSE (`vendor/zenoh-pico/src/api/api.c` @
/// `ret = _z_write(session, &pub->_key, payload_bytes, &encoding, Z_SAMPLE_KIND_PUT, pub->_congestion_control,`):
/// the put and delete options carry a timestamp, an attachment and a source
/// info, and no priority, no congestion control, no express flag and no
/// reliability, so there is nothing else for a publisher's QoS to come from. The
/// encoding is the one exception, a put's own encoding winning when it has one.
/// A publisher's are kept in its filter's row, in the word it sends every write with
/// ([`PublisherBits`]), so an advanced publisher, which pico builds out of a plain one, cannot
/// send a publisher's samples with different QoS than the publisher it wraps.
pub(crate) use wz_session_core::publish_options::QosLevels;

/// What the door reads of [`QosLevels`] from C, and how a write of them rides.
pub(crate) trait PicoLevels: Sized {
    /// What an options struct states in the fields every one of them has, or `Z_EINVAL` for a value
    /// its enum does not name: one body every declare, put and delete reads its options' QoS
    /// through, out of line so that none holds a copy of the conversions.
    fn stated(
        priority: crate::qos::z_priority_t,
        congestion_control: crate::qos::z_congestion_control_t,
        is_express: bool,
        reliability: z_reliability_t,
        destination: Locality,
    ) -> Result<Self, ZResult>;

    /// pico's `z_publisher_options_default`, which is what a NULL options
    /// pointer means (`vendor/zenoh-pico/src/api/api.c` @
    /// `z_publisher_options_default(&opt);`) and what the heartbeat publisher of
    /// an advanced publisher is declared with.
    fn pico_default() -> Self;

    /// What one C `z_publisher_options_t` declares, or `Z_EINVAL` for a value of an enum field the
    /// enum does not name; a NULL pointer is the default. Its moved encoding is its declaration's
    /// to take (`crate::door::moved_encoding`).
    ///
    /// # Safety
    /// `options` must be null or a valid publisher-options struct.
    unsafe fn declared_by(options: *const z_publisher_options_t) -> Result<Self, ZResult>;
}

/// The levels `z_publisher_options_default` writes, as a publish carries them.
const PICO_LEVELS: QosLevels = QosLevels {
    congestion_control: wz_session_core::qos::CongestionControl::Drop,
    priority: wz_session_core::qos::Priority::DEFAULT,
    is_express: false,
    reliability: Reliability::Reliable,
    destination: crate::locality::default_locality!("local-subscriber"),
};
// Each is what the C value the default door writes reads as.
const _: () = assert!(
    matches!(
        crate::qos::congestion_of(crate::qos::Z_CONGESTION_CONTROL_DROP),
        Ok(wz_session_core::qos::CongestionControl::Drop)
    ) && matches!(
        crate::qos::priority_of(crate::qos::Z_PRIORITY_DEFAULT),
        Ok(wz_session_core::qos::Priority::DEFAULT)
    ) && matches!(
        crate::qos::reliability_of(Z_RELIABILITY_RELIABLE),
        Ok(Reliability::Reliable)
    )
);

impl PicoLevels for QosLevels {
    #[inline(never)]
    fn stated(
        priority: crate::qos::z_priority_t,
        congestion_control: crate::qos::z_congestion_control_t,
        is_express: bool,
        reliability: z_reliability_t,
        destination: Locality,
    ) -> Result<Self, ZResult> {
        Ok(Self {
            congestion_control: crate::qos::congestion_of(congestion_control)?,
            priority: crate::qos::priority_of(priority)?,
            is_express,
            reliability: crate::qos::reliability_of(reliability)?,
            destination,
        })
    }

    fn pico_default() -> Self {
        PICO_LEVELS
    }

    unsafe fn declared_by(options: *const z_publisher_options_t) -> Result<Self, ZResult> {
        if options.is_null() {
            return Ok(Self::pico_default());
        }
        // SAFETY: the caller's: a valid options struct.
        let options = unsafe { &*options };
        Self::stated(
            options.priority,
            options.congestion_control,
            options.is_express,
            options.reliability(),
            options.allowed_destination()?,
        )
    }
}

/// What a publisher sends every write with, as its write filter's row keeps it in its facts:
/// the QoS it was declared with (bits 0 to 8, [`QosLevels::to_bits`]), whether it was declared
/// with an encoding (bit 9), that encoding's packed id (bits 10 to 26), whether it takes no matching
/// listener (bit 27), whether its session lets a write be addressed to a set of nodes (bit 28), whether a record of the publisher's says more of
/// what it sends (bit 29, `crate::publisher_record`), whether it timestamps its writes (bit 30)
/// and whether its session lets a publish state a retry (bit 31).
/// Changed only whole, and read with no lock: a put decides whether it may be dropped and whether
/// it leaves the session before it takes any, so the facts it decides by have no other home. The
/// encoding's schema, which no word holds, lies in the filter's row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(transparent)]
pub(crate) struct PublisherBits(u32);

/// The bit that says the publisher's session lets a publish state a retry for links with no room
/// (policy `publisher-admission-retry`), read off the session's policy as the publisher is
/// declared: the policy stands for the session's life, and a door on a publisher reaches the
/// publisher and not its session.
const ADMITS_RETRY: u32 = 1 << (u32::BITS - 1);
/// The bit that says each write of the publisher carries the session's time, as a change of its
/// settings last left it (`crate::publisher_settings`).
const TIMESTAMPS: u32 = 1 << (u32::BITS - 2);
/// The bit that says the publisher's record says something of what it sends
/// (`crate::publisher_record`), which a write then reads.
const RECORDS: u32 = 1 << (u32::BITS - 3);
/// The bit that says a write of the publisher may be addressed to a set of nodes: its session's
/// policy `targeted-publication` lets it, read as the publisher is declared, as `ADMITS_RETRY` is,
/// and the publisher is declared for no one node. Its place is kept from the encoding's id in a build that never sets it.
const ADMITS_TARGETS: u32 = 1 << (u32::BITS - 4);
/// The bit that says the publisher takes no matching listener, as a change of its settings last
/// left it (`crate::publisher_settings`); a publisher is declared without it.
const NO_MATCHING: u32 = 1 << (u32::BITS - 5);
/// How many bits the encoding's packed id is kept in, the core's, which its tests reach the widest
/// id by.
#[cfg(test)]
const ENCODING_BITS: u32 = FilterFacts::ENCODING_BITS;
// The publisher's own bits lie where the core leaves the word to the entity's kind, past the
// encoding's id, which the core reads them out of (`FilterFacts::encoding_in`).
const _: () = assert!(
    (NO_MATCHING | ADMITS_TARGETS | RECORDS | TIMESTAMPS | ADMITS_RETRY) >> FilterFacts::KIND_AT
        == 0b1_1111
);

/// What a live publisher's settings change (`crate::publisher_settings`).
#[cfg(feature = "publisher-settings")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LiveSettings {
    /// The QoS and the destination it sends with.
    pub(crate) levels: QosLevels,
    /// Whether each of its writes carries the session's time.
    pub(crate) timestamps: bool,
    /// Whether a matching listener may be declared on it.
    pub(crate) matching: bool,
    /// The retry of each of its writes for links with no room, as the program stated it.
    pub(crate) retry: crate::publication::zext_retry_t,
}

/// What a write of a publisher's goes with beside its body, which holds what that body is read from
/// until it is let go ([`WriteFilter::filled`]).
#[must_use]
struct Filled<'h> {
    /// The publisher's word, read with what the body took of it, whose levels the write rides by.
    bits: PublisherBits,
    /// The retry of each of its writes, none for a publisher that retries none.
    #[cfg(all(feature = "publisher-settings", feature = "publish-retry"))]
    retry: Option<wz_session_core::admission_retry::AdmissionRetry>,
    #[cfg(feature = "publisher-settings")]
    _metadata: LentMetadata<'h>,
    #[cfg(not(feature = "publisher-settings"))]
    _engine: core::marker::PhantomData<&'h crate::session::EngineHold>,
}

impl Filled<'_> {
    /// Whether the publisher retries its writes, which only options state.
    fn retries(&self) -> bool {
        #[cfg(all(feature = "publisher-settings", feature = "publish-retry"))]
        {
            self.retry.is_some()
        }
        #[cfg(not(all(feature = "publisher-settings", feature = "publish-retry")))]
        {
            false
        }
    }

    /// Lay the write over `opts`, where they lie: the members of its body, taken out of `place`,
    /// each where `opts` hold none, its levels over theirs, and the publisher's retry where they
    /// state none. `opts` are read no more once this is let go.
    fn lay<'a>(&self, place: &mut Option<WriteBody<'a>>, opts: &mut PublishOptions<'a>) {
        if let Some(body) = place.take() {
            body.lay_under(opts);
        }
        self.bits.levels().apply(opts);
        #[cfg(all(feature = "publisher-settings", feature = "publish-retry"))]
        {
            opts.admission_retry = opts.admission_retry.or(self.retry);
        }
    }
}

/// The metadata a write of a publisher's is sent with, lent until it is let go
/// (`crate::publisher_record::Lent`); none in a build that keeps none.
#[cfg(feature = "publisher-metadata")]
type LentMetadata<'h> = Option<crate::publisher_record::Lent<'h>>;
#[cfg(all(feature = "publisher-settings", not(feature = "publisher-metadata")))]
type LentMetadata<'h> = core::marker::PhantomData<&'h crate::session::EngineHold>;

/// What a publisher sends its writes with, its word and its record read together.
#[cfg(feature = "publisher-settings")]
#[derive(Clone, Copy, PartialEq, Eq)]
struct Sends {
    bits: PublisherBits,
    /// What the record says, where the word says it says something.
    retry: crate::publication::zext_retry_t,
}

#[cfg(feature = "publisher-settings")]
impl Sends {
    /// The word's alone: those of a publisher whose record says nothing.
    fn of(bits: PublisherBits) -> Self {
        Self {
            bits,
            retry: crate::publication::zext_retry_t::default(),
        }
    }

    /// What a change of the publisher's settings moves of these.
    fn live(self) -> LiveSettings {
        LiveSettings {
            levels: self.bits.levels(),
            timestamps: self.bits.timestamps(),
            matching: self.bits.matching(),
            retry: self.retry,
        }
    }
}

impl PublisherBits {
    /// The bits of `levels` and `encoding`, the packed id of the encoding a publisher is declared
    /// with, its session letting no publish state a retry; `None` for a packed id past the
    /// `ENCODING_BITS` it is kept in (an encoding id is 16 bits and its schema's mark one more,
    /// so none a C program can make is).
    fn of(levels: QosLevels, encoding: Option<u32>) -> Option<Self> {
        FilterFacts::word_of(levels, encoding).map(Self)
    }

    /// The QoS the publisher sends with.
    fn levels(self) -> QosLevels {
        QosLevels::of_bits(self.0)
    }

    /// The packed id of the encoding the publisher was declared with; `None` for none.
    fn encoding(self) -> Option<u32> {
        FilterFacts::encoding_in(self.0)
    }

    /// The same bits, a matching listener declared on the publisher where `takes`.
    #[cfg(feature = "publisher-settings")]
    fn taking_matching(self, takes: bool) -> Self {
        if takes {
            Self(self.0 & !NO_MATCHING)
        } else {
            Self(self.0 | NO_MATCHING)
        }
    }

    /// Whether a matching listener may be declared on the publisher.
    #[cfg(feature = "publisher-settings")]
    fn matching(self) -> bool {
        self.0 & NO_MATCHING == 0
    }

    /// The same bits, each write of the publisher carrying the session's time where `stamps`.
    fn timestamping(self, stamps: bool) -> Self {
        if stamps {
            Self(self.0 | TIMESTAMPS)
        } else {
            Self(self.0 & !TIMESTAMPS)
        }
    }

    /// Whether each write of the publisher that states no time carries the session's.
    fn timestamps(self) -> bool {
        self.0 & TIMESTAMPS != 0
    }

    /// The same bits, the publisher's record saying something of what it sends where `says`.
    #[cfg(wz_publisher_record)]
    fn recording(self, says: bool) -> Self {
        if says {
            Self(self.0 | RECORDS)
        } else {
            Self(self.0 & !RECORDS)
        }
    }

    /// Whether the publisher's record says something of what it sends.
    #[cfg(wz_publisher_record)]
    fn records(self) -> bool {
        self.0 & RECORDS != 0
    }

    /// Whether a write of the publisher that brings nothing of its own carries more than its
    /// filter's row's facts give it (`FilterFacts::options`): what its record says, or the
    /// session's time.
    fn says_more(self) -> bool {
        #[cfg(wz_publisher_record)]
        let records = self.records();
        #[cfg(not(wz_publisher_record))]
        let records = false;
        records || self.timestamps()
    }

    /// How a write of the publisher these are read of rides: by what `stated` states over the
    /// levels of these, or of `read` where its body was read with that word, and as the plan does
    /// where it states none and these say nothing more. The levels are handed on in the bits they
    /// lie in, no level read out of them. A change of its settings may store new levels before a
    /// write that carries more is sent, which then rides by those its body was read with; `None` for
    /// one of a build whose writes state none, which is sent with options.
    fn own_levels(self, read: Option<Self>, stated: Option<&WriteStatements>) -> Option<OwnLevels> {
        let Self(bits) = read.unwrap_or(self);
        match stated.map_or(OwnLevels::NONE, |stated| stated.own_levels(bits)) {
            own if own.bits().is_none() && self.says_more() => OwnLevels::by(bits),
            own => Some(own),
        }
    }

    /// Whether each write of `kind` carries something of the publisher's own after its key beside
    /// what the call brings: what [`Self::says_more`] tells of, or on a put the encoding the
    /// publisher was declared with.
    fn fills(self, kind: SampleKind) -> bool {
        self.says_more() || (kind == SampleKind::Put && self.encoding().is_some())
    }

    /// The same bits, the publisher's session letting a publish state a retry where `admits`.
    #[cfg(feature = "publish-retry")]
    fn admitting_retry(self, admits: bool) -> Self {
        if admits {
            Self(self.0 | ADMITS_RETRY)
        } else {
            Self(self.0 & !ADMITS_RETRY)
        }
    }

    /// Whether the publisher's session lets a publish state a retry.
    #[cfg(feature = "publish-retry")]
    fn admits_retry(self) -> bool {
        self.0 & ADMITS_RETRY != 0
    }

    /// The same bits, a write of the publisher addressed to a set of nodes where `admits`.
    #[cfg(feature = "publication-targets")]
    fn admitting_targets(self, admits: bool) -> Self {
        if admits {
            Self(self.0 | ADMITS_TARGETS)
        } else {
            Self(self.0 & !ADMITS_TARGETS)
        }
    }

    /// Whether a write of the publisher may be addressed to a set of nodes (`ADMITS_TARGETS`).
    #[cfg(feature = "publication-targets")]
    fn admits_targets(self) -> bool {
        self.0 & ADMITS_TARGETS != 0
    }
}

// A publisher's writes and settings, on the write filter it is: their facts lie in the filter's row.
impl WriteFilter {
    /// Whether the publisher's session lets a publish state a retry.
    #[cfg(feature = "publish-retry")]
    pub(crate) fn admits_retry(&self, engine: &crate::session::EngineHold) -> bool {
        self.bits(engine).admits_retry()
    }

    /// Whether a write of the publisher may be addressed to a set of nodes (`ADMITS_TARGETS`).
    #[cfg(feature = "publication-targets")]
    pub(crate) fn admits_targets(&self, engine: &crate::session::EngineHold) -> bool {
        self.bits(engine).admits_targets()
    }

    /// Make `opts` what this publisher sends, where they lie: its QoS on top of whatever the call
    /// carried, and each member its writes carry that the call brings none of ([`Self::filled`]),
    /// the time of a publisher that timestamps its writes among them. The advanced publisher's
    /// options, stamped by its block, are its one use: a write through the doors makes options only
    /// where a bare write cannot say it (`Self::publish_by_options`).
    ///
    /// What is answered is held until `opts` is sent, and `opts` read no more once it is let go:
    /// it keeps what the metadata `opts` is given is read from as it is.
    #[cfg(feature = "advanced")]
    fn apply<'a: 'h, 'h>(
        &'a self,
        engine: &'h crate::session::EngineHold,
        opts: &mut PublishOptions<'a>,
    ) -> Result<Filled<'h>, ZResult> {
        let mut own = WriteBody::of_kind(opts.kind);
        own.timestamp = opts.timestamp.take();
        let mut own = Some(own);
        let filled = self.filled(engine, &mut own)?;
        filled.lay(&mut own, opts);
        Ok(filled)
    }

    /// Lay what the publisher sends each write with after its key under `body`, each member the
    /// call brings none of: its metadata (`metadata`, read with `bits`), on a put the encoding it
    /// was declared with, and the session's time where it timestamps its writes. Refused where the
    /// session has no time to give, with `z_timestamp_new`'s code. `body` is read no more once
    /// `metadata` is let go.
    fn fill<'a>(
        &'a self,
        engine: &crate::session::EngineHold,
        bits: PublisherBits,
        #[cfg(feature = "publisher-settings")] metadata: &LentMetadata<'_>,
        body: &mut WriteBody<'a>,
    ) -> Result<(), ZResult> {
        #[cfg(feature = "publisher-metadata")]
        if let Some(metadata) = metadata {
            // SAFETY: the publisher stands for `'a`, and the caller reads `body` no more once it
            // lets `metadata` go.
            unsafe { metadata.metadata() }.lay_under(body);
        }
        #[cfg(all(feature = "publisher-settings", not(feature = "publisher-metadata")))]
        let _ = metadata;
        if body.kind == SampleKind::Put && body.encoding.is_none() {
            body.encoding = FilterFacts::encoding_ref_in(bits.0, &|| self.schema(engine));
        }
        if bits.timestamps() && body.timestamp.is_none() {
            body.timestamp = Some(Self::stamp(engine)?);
        }
        Ok(())
    }

    /// Lay what the publisher sends each write with under the body in `place`, where it lies
    /// ([`Self::fill`]), a put of its payload alone where none does yet, and answer what else each
    /// rides by, its word and its record read once, so the write is sent wholly with the settings
    /// before a change or wholly with those after it. The body is read no more once the answer is
    /// let go.
    // Out of line: a write of a publisher that sends nothing of its own holds none of it.
    #[inline(never)]
    fn filled<'a: 'h, 'h>(
        &'a self,
        engine: &'h crate::session::EngineHold,
        place: &mut Option<WriteBody<'a>>,
    ) -> Result<Filled<'h>, ZResult> {
        #[cfg(feature = "publisher-settings")]
        let (sends, metadata) = self.sending(engine);
        #[cfg(feature = "publisher-settings")]
        let bits = sends.bits;
        #[cfg(not(feature = "publisher-settings"))]
        let bits = self.bits(engine);
        self.fill(
            engine,
            bits,
            #[cfg(feature = "publisher-settings")]
            &metadata,
            place.get_or_insert(const { WriteBody::of_kind(SampleKind::Put) }),
        )?;
        Ok(Filled {
            bits,
            #[cfg(all(feature = "publisher-settings", feature = "publish-retry"))]
            retry: crate::publish_retry::retry_of(sends.retry),
            #[cfg(feature = "publisher-settings")]
            _metadata: metadata,
            #[cfg(not(feature = "publisher-settings"))]
            _engine: core::marker::PhantomData,
        })
    }

    /// The next time of the session `engine` runs, as `z_timestamp_new` gives it, or its code.
    fn stamp(
        engine: &crate::session::EngineHold,
    ) -> Result<wz_session_core::sample::TimestampHint, ZResult> {
        let value = crate::session_value::SessionValue::of(engine)?;
        next_stamp(
            crate::session::EngineHold::as_ref(engine),
            value.time(),
            wz_capi_port::SessionApi::zid(&**engine),
        )
    }

    /// Publish `opts` and `payload` on this publisher's key with what it sends each write with
    /// ([`Self::apply`]), as the advanced publisher's block makes them, its one caller. A write its
    /// filter holds back answers `Z_OK`, as one through the doors does ([`Self::publish_stated`]).
    #[cfg(feature = "advanced")]
    pub(crate) fn publish<'a>(
        &'a self,
        engine: &crate::session::EngineHold,
        payload: &[u8],
        opts: &mut PublishOptions<'a>,
    ) -> ZResult {
        let refused = life_refusal(engine);
        if refused != Z_OK {
            return refused;
        }
        // Held until the write is sent.
        let _held = match self.apply(engine, opts) {
            Ok(held) => held,
            Err(code) => return code,
        };
        written(
            engine.publish_filtered(self.id(), payload, FilteredWrite::Options(opts)),
            None,
        )
    }

    /// Publish a put or a delete on this publisher's key, in its declared wire form and with the QoS
    /// it was declared with ([`PublisherBits`]) — unless its write filter says nothing matches, in
    /// which case NOTHING is sent and the call still answers `Z_OK`, as `z_publisher_put` /
    /// `z_publisher_delete` do upstream (`vendor/zenoh-pico/src/api/api.c` @
    /// `!_z_write_filter_active(&pub->_filter)`). A session that holds a multicast group sends
    /// whatever the filter says, as upstream's multicast transport does.
    ///
    /// The one body of every write through a publisher's doors: `place` holds what it brings after
    /// its key (`None` for a put of its payload alone) and `stated` what it states beside. What the
    /// publisher sends each write with is laid under them there, once, and read no more once this
    /// answers; then the write is sent from the plan
    /// a take of the filter kept (`SessionApi::publish_kept_own`), else by a take
    /// (`SessionApi::publish_filtered`), which asks the filter in the step that sends. `asked` says
    /// the door asked the plan for this write already. A write that states what a plan is not sent
    /// with ([`WriteStatements::goes_by_plan`]) or a `retry`, one of a publisher that retries its
    /// writes, and one the session finds not plain is sent with options ([`Self::publish_by_options`]).
    /// `engine` is the session's the publisher was declared on, as its owner reaches it.
    fn publish_stated<'a>(
        &'a self,
        engine: &crate::session::EngineHold,
        payload: &ByteBuf,
        place: &mut Option<WriteBody<'a>>,
        retry: Option<wz_session_core::admission_retry::AdmissionRetry>,
        stated: Option<&'a WriteStatements>,
        asked: bool,
    ) -> ZResult {
        // A put or a delete on a publisher whose session was closed, or whose close has begun,
        // answers `_Z_ERR_SESSION_CLOSED`, as pico's do under `Z_FEATURE_SESSION_CHECK` (on by
        // default), and before the write filter is consulted; one on a prepared session is
        // refused as not started. No plan stands on either, so one that is sent asks neither.
        let refused = |code| match life_refusal(engine) {
            Z_OK => code,
            refused => refused,
        };
        let bare = retry.is_none() && !stated.is_some_and(|stated| !stated.goes_by_plan());
        let asks = stated.and_then(WriteStatements::asks);
        let mut filled = None;
        let mut own = None;
        if let Some(facts) = self.facts(engine).filter(|_| bare) {
            let bits = PublisherBits(facts.word().load(Ordering::Relaxed));
            let kind = place.as_ref().map_or(SampleKind::Put, |body| body.kind);
            let (mut read, mut retries) = (None, false);
            if bits.fills(kind) {
                // A write its filter holds back, for which no plan stands, is made no body.
                let planned = engine.may_be_kept(self.id());
                if !planned && engine.holds_back(self.id()) {
                    return written(FilteredPut::Suppressed, stated);
                }
                #[cfg(feature = "publisher-metadata")]
                if planned && place.is_none() && bits.records() {
                    let sent = self.send_laid(engine, payload, facts, stated, asks.as_ref());
                    if let Some(sent) = sent {
                        return written(FilteredPut::Sent(sent), stated);
                    }
                }
                let whole = match self.filled(engine, place) {
                    Ok(whole) => filled.insert(whole),
                    Err(code) => return refused(code),
                };
                (read, retries) = (Some(whole.bits), whole.retries());
            }
            let levels = bits.own_levels(read, stated);
            if let Some(levels) = levels.filter(|_| !retries) {
                own = Some((
                    facts,
                    WriteOwn {
                        levels,
                        body: place.as_ref(),
                        asks: asks.as_ref(),
                    },
                ));
            }
        }
        if let Some((facts, own)) = own.as_ref().filter(|_| !asked) {
            if let Some(sent) = self.send_kept(engine, payload, facts, &own.kept()) {
                return written(FilteredPut::Sent(sent), stated);
            }
        }
        let closed = refused(Z_OK);
        if closed != Z_OK {
            return closed;
        }
        let bytes = match payload.joined(0, payload.len()) {
            Ok(bytes) => bytes,
            Err(no_room) => return crate::bytes::no_room_code(no_room),
        };
        if let Some((facts, own)) = own {
            match engine.publish_filtered(self.id(), &bytes, FilteredWrite::Bare(facts, own)) {
                FilteredPut::NotPlain => {}
                put => return written(put, stated),
            }
        }
        self.publish_by_options(engine, &bytes, (place, filled), retry, stated)
    }

    /// `own` and `payload`, where it lies in however many pieces, sent from the plan a take of the
    /// filter kept (`SessionApi::publish_kept_own`); `None` where none stands.
    #[inline(always)]
    fn send_kept(
        &self,
        engine: &crate::session::EngineHold,
        payload: &ByteBuf,
        facts: &FilterFacts,
        own: &KeptOwn<'_>,
    ) -> Option<Result<usize, FanoutError>> {
        let sent = ByteBuf::lend_run(Some(payload), |run| {
            engine.publish_kept_own(self.id(), run, facts, own)
        });
        #[cfg(test)]
        if sent.is_some() {
            send_rows::keep();
        }
        sent
    }

    /// A put of `payload` alone sent from the plan with the body the publisher's metadata was laid as
    /// when it was changed (`crate::publisher_record::Lent::laid`), nothing of it made for the put.
    /// `None`, with nothing sent, for a publisher that gives a put more than its metadata, the time or
    /// a retry, where none is laid for it, and where no plan stands: its fields are then read.
    // Out of line: a write of a publisher whose record says nothing holds none of it.
    #[cfg(feature = "publisher-metadata")]
    #[inline(never)]
    fn send_laid(
        &self,
        engine: &crate::session::EngineHold,
        payload: &ByteBuf,
        facts: &FilterFacts,
        stated: Option<&WriteStatements>,
        asks: Option<&wz_session_core::publish_options::WriteAsks<'_>>,
    ) -> Option<Result<usize, FanoutError>> {
        let (Sends { bits, retry }, metadata) = self.sending(engine);
        let metadata = metadata?;
        if bits.timestamps() || retry != crate::publication::zext_retry_t::default() {
            return None;
        }
        // SAFETY: the publisher stands for the call, and what is answered is read no more once the
        // put is sent, which `metadata` is held across.
        let laid = unsafe { metadata.laid(bits.encoding().is_some()) }?;
        let own = KeptOwn {
            levels: bits.own_levels(None, stated)?,
            body: Some(KeptBody::Laid(laid)),
            asks,
        };
        let sent = self.send_kept(engine, payload, facts, &own);
        #[cfg(test)]
        if sent.is_some() {
            send_rows::lay();
        }
        sent
    }

    /// [`Self::publish_stated`]'s send of a write a bare one cannot say, with options: what every put
    /// starts from, the write's body in `place` over it with what the publisher sends each with
    /// (`filled`, where that was laid already), `retry`, and what the write states over all of it.
    // Out of line: a write a bare one can say has no room for options in its frame.
    #[inline(never)]
    fn publish_by_options<'a: 'h, 'h>(
        &'a self,
        engine: &'h crate::session::EngineHold,
        payload: &[u8],
        (place, filled): (&mut Option<WriteBody<'a>>, Option<Filled<'h>>),
        retry: Option<wz_session_core::admission_retry::AdmissionRetry>,
        stated: Option<&'a WriteStatements>,
    ) -> ZResult {
        // Held until the write is sent.
        let filled = match filled.map_or_else(|| self.filled(engine, place), Ok) {
            Ok(filled) => filled,
            Err(code) => return code,
        };
        let mut opts = put_options();
        #[cfg(feature = "publish-retry")]
        {
            opts.admission_retry = retry;
        }
        #[cfg(not(feature = "publish-retry"))]
        let _ = retry;
        filled.lay(place, &mut opts);
        if let Some(stated) = stated {
            stated.apply(&mut opts);
        }
        written(
            engine.publish_filtered(self.id(), payload, FilteredWrite::Options(&opts)),
            stated,
        )
    }

    /// The publisher's key, where the filter's row keeps it: valid while the publisher stands.
    #[cfg(any(feature = "advanced", feature = "config-e2e"))]
    pub(crate) fn keyexpr(&self) -> &str {
        self.key().map_or("", DeclaredKeyexpr::literal)
    }

    /// The publisher's key in the words of the filter's row, read as a key this crate
    /// keeps is ([`crate::keyexpr::declared_of`]).
    #[cfg(any(feature = "advanced", feature = "config-e2e"))]
    pub(crate) fn key(&self) -> Option<&DeclaredKeyexpr> {
        // SAFETY: a loan `Self::lend` answers lies in the standing filter's row, written whole at
        // the declaration (`crate::keyexpr::row_owner`).
        unsafe { crate::keyexpr::declared_of(self.lend()) }
    }

    /// The word of what it sends every write with ([`PublisherBits`]), in its filter's row;
    /// `None` once its session on `engine` is closed.
    fn word<'a>(&'a self, engine: &crate::session::EngineHold) -> Option<&'a AtomicU32> {
        self.facts(engine).map(FilterFacts::word)
    }

    /// What it sends every write with, read whole; nothing set once its session on `engine` is
    /// closed, where no write of it is sent.
    fn bits(&self, engine: &crate::session::EngineHold) -> PublisherBits {
        PublisherBits(
            self.word(engine)
                .map_or(0, |word| word.load(Ordering::Relaxed)),
        )
    }

    /// What it sends every write with, its record read with its word where the word says the
    /// record says something.
    #[cfg(feature = "publisher-settings")]
    fn sends(&self, engine: &crate::session::EngineHold) -> Sends {
        let bits = self.bits(engine);
        #[cfg(wz_publisher_record)]
        if bits.records() {
            return self.recorded(engine, false).0;
        }
        #[cfg(not(wz_publisher_record))]
        let _ = engine;
        Sends::of(bits)
    }

    /// [`Self::sends`], and the metadata of a write sent with it, lent until it is let go; none
    /// for none.
    #[cfg(feature = "publisher-settings")]
    fn sending<'h>(&'h self, engine: &'h crate::session::EngineHold) -> (Sends, LentMetadata<'h>) {
        let bits = self.bits(engine);
        #[cfg(wz_publisher_record)]
        if bits.records() {
            return self.recorded(engine, true);
        }
        #[cfg(not(wz_publisher_record))]
        let _ = engine;
        (Sends::of(bits), LentMetadata::default())
    }

    /// [`Self::sends`] for a publisher whose record says something, its metadata lent where the
    /// answer is to be sent (`lends`).
    // Out of line: only a publisher set to what its word has no bits for reads a record.
    #[cfg(wz_publisher_record)]
    #[inline(never)]
    fn recorded<'h>(
        &'h self,
        engine: &'h crate::session::EngineHold,
        lends: bool,
    ) -> (Sends, LentMetadata<'h>) {
        let Some(record) = crate::publisher_record::Record::of(self, engine) else {
            return (Sends::of(self.bits(engine)), LentMetadata::default());
        };
        record.with(|fields| {
            let sends = Sends {
                bits: self.bits(engine),
                retry: fields.retry(),
            };
            #[cfg(feature = "publisher-metadata")]
            let lent = lends.then(|| record.lend(fields)).flatten();
            #[cfg(not(feature = "publisher-metadata"))]
            let lent = {
                let _ = lends;
                LentMetadata::default()
            };
            (sends, lent)
        })
    }

    /// Store `next` over `seen` in `word`, the publisher's, the retry in `record` where either
    /// states one; whether what the publisher sends was still `seen`.
    #[cfg(wz_publisher_record)]
    fn store(
        word: &AtomicU32,
        record: Option<crate::publisher_record::Record<'_>>,
        seen: Sends,
        next: Sends,
    ) -> bool {
        let Some(record) = record else {
            return Self::swap(word, seen.bits, next.bits);
        };
        record.with(|fields| {
            let before = fields.retry();
            if before != seen.retry {
                return false;
            }
            fields.keep_retry(next.retry);
            let stored = Self::swap(word, seen.bits, next.bits.recording(fields.says()));
            if !stored {
                fields.keep_retry(before);
            }
            stored
        })
    }

    /// Store `next` over `seen` in `word`, the publisher's; whether the word was still `seen`.
    #[cfg(feature = "publisher-settings")]
    fn swap(word: &AtomicU32, seen: PublisherBits, next: PublisherBits) -> bool {
        word.compare_exchange(seen.0, next.0, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
    }

    /// The word of what it sends every write with ([`Self::word`]) under `_held`, a hold of its
    /// session that its filter's row stands under.
    #[cfg(feature = "publisher-settings")]
    fn word_held<'a>(&'a self, _held: &crate::session::HeldFilter<'_>) -> &'a AtomicU32 {
        // SAFETY: the hold is of the row, which stands for it.
        unsafe { self.facts_standing() }.word()
    }

    /// What its settings have it send its writes with.
    #[cfg(feature = "publisher-settings")]
    fn settings(&self, engine: &crate::session::EngineHold) -> LiveSettings {
        self.sends(engine).live()
    }

    /// Send every write from the next on with what `change` makes of the settings it sends with,
    /// the encoding it was declared with kept; nothing changes where `change` refuses them, and
    /// its code is answered. `change` is handed whether the publisher is addressed to one node.
    /// Settings `change` leaves as they were change nothing. Otherwise the plain form its filter's
    /// row keeps, worked out from the settings before, is withdrawn before the word is stored, and
    /// stated again from the word once it is ([`Self::follow_plain`]), so a bare write made once
    /// this returns is planned with the new ones, and one in flight is sent wholly with those it
    /// read or goes the general way.
    ///
    /// Every step up to that restating is made under one hold of its session
    /// (`WriteFilter::change`): the record read and made, the plain form withdrawn, the word
    /// stored, and a changed destination told to the filter's row, which its matching listeners
    /// and its status count by; a write reads its reach in the word and the engine judges it by
    /// that reach (`wz_session_core::filter_verdicts::FilterVerdicts::way`). Two changes on two
    /// threads are so made one after the other, and the row ends at the destination the word ends
    /// at. A change of its metadata stores the word under the record's lock alone, so the word is
    /// stored only over the word the change read, and read again where it moved. The record is made at the
    /// first change that needs one, which is refused where the session has no room for it.
    /// Refused with `Z_ERR_GENERIC` for a publisher of a closed session, as its row is.
    #[cfg(feature = "publisher-settings")]
    fn change_settings(
        &self,
        engine: &crate::session::EngineHold,
        change: impl Fn(LiveSettings, bool) -> Result<LiveSettings, ZResult>,
    ) -> Result<(), ZResult> {
        let changed = self
            .change(engine, |held| match self.change_held(held, &change) {
                Ok(Some(reach)) => (Ok(true), reach),
                Ok(None) => (Ok(false), None),
                Err(code) => (Err(code), None),
            })
            .unwrap_or(Err(Z_ERR_GENERIC))?;
        if changed {
            self.follow_plain(engine);
        }
        Ok(())
    }

    /// Have the plain form its filter's row keeps follow what the publisher sends its writes with
    /// now: stated again from the levels its word holds, as one of writes that carry a body where the
    /// publisher sends something of its own after the key (`PublisherBits::fills`). What
    /// every change of its settings and of its metadata ends with, under a hold of its own past
    /// the reach the change told its row, which lets go of the form. The word is read under that
    /// hold, so of two changes at once the last to end leaves the form of what both stored.
    #[cfg(feature = "publisher-settings")]
    fn follow_plain(&self, engine: &crate::session::EngineHold) {
        // A session closed meanwhile keeps no row, and no form to follow.
        let _ = self.change(engine, |held| {
            let bits = PublisherBits(self.word_held(held).load(Ordering::Relaxed));
            held.state_plain(bits.fills(SampleKind::Put));
            ((), None)
        });
    }

    /// [`Self::change_settings`] under the hold `held` is lent under: `None` where `change` left
    /// the settings as they were, else the destination its filter's row is to be reached to,
    /// where the change moved it.
    #[cfg(feature = "publisher-settings")]
    fn change_held(
        &self,
        held: &crate::session::HeldFilter<'_>,
        change: &impl Fn(LiveSettings, bool) -> Result<LiveSettings, ZResult>,
    ) -> Result<Option<Option<wz_session_core::locality::Locality>>, ZResult> {
        let addressed = held.addressed();
        let word = self.word_held(held);
        let mut seen = self.sends_held(held);
        loop {
            let next = change(seen.live(), addressed)?;
            if next == seen.live() {
                return Ok(None);
            }
            let LiveSettings {
                levels,
                timestamps,
                matching,
                retry,
            } = next;
            // The encoding's id fitted the word when the publisher was declared, and the levels
            // fit their nine bits whatever they are, so the word always holds them.
            let bits = PublisherBits::of(levels, seen.bits.encoding())
                .ok_or(Z_EINVAL)?
                .timestamping(timestamps)
                .taking_matching(matching);
            #[cfg(wz_publisher_record)]
            let bits = bits.recording(retry != crate::publication::zext_retry_t::default());
            // Whether its session lets a publish state a retry stands for the session's life.
            #[cfg(feature = "publish-retry")]
            let bits = bits.admitting_retry(seen.bits.admits_retry());
            // And whether a write of it may be addressed to a set of nodes.
            #[cfg(feature = "publication-targets")]
            let bits = bits.admitting_targets(seen.bits.admits_targets());
            #[cfg(wz_publisher_record)]
            let record = if bits.records() || seen.bits.records() {
                Some(crate::publisher_record::Record::kept_held(held)?)
            } else {
                None
            };
            held.withdraw_plain();
            // A build that keeps no record has no retry to keep: the change states none.
            #[cfg(wz_publisher_record)]
            let stored = Self::store(word, record, seen, Sends { bits, retry });
            #[cfg(not(wz_publisher_record))]
            let stored = {
                let _ = retry;
                Self::swap(word, seen.bits, bits)
            };
            if stored {
                let destination = levels.destination;
                let moved = destination != seen.bits.levels().destination;
                return Ok(Some(moved.then_some(destination)));
            }
            seen = self.sends_held(held);
        }
    }

    /// [`Self::sends`] under the hold `held` is lent under.
    #[cfg(feature = "publisher-settings")]
    fn sends_held(&self, held: &crate::session::HeldFilter<'_>) -> Sends {
        let word = self.word_held(held);
        let bits = PublisherBits(word.load(Ordering::Relaxed));
        #[cfg(wz_publisher_record)]
        if bits.records() {
            // The word read again under the record's lock, which a change stores it under.
            return match crate::publisher_record::Record::of_held(held) {
                Some(record) => record.with(|fields| Sends {
                    bits: PublisherBits(word.load(Ordering::Relaxed)),
                    retry: fields.retry(),
                }),
                None => Sends::of(PublisherBits(word.load(Ordering::Relaxed))),
            };
        }
        Sends::of(bits)
    }

    /// The encoding of a put that states none: the one its metadata was changed to, or the one it
    /// was declared with, the schema where the filter's row keeps it; `None` for neither.
    ///
    /// # Safety
    /// The publisher's metadata is not changed while the answer is read.
    #[cfg(feature = "publisher-settings")]
    unsafe fn encoding<'a>(
        &'a self,
        engine: &crate::session::EngineHold,
    ) -> Option<EncodingRef<'a>> {
        let bits = self.bits(engine);
        #[cfg(feature = "publisher-metadata")]
        if let Some(changed) = bits
            .records()
            .then(|| crate::publisher_record::Record::of(self, engine))
            .flatten()
            // SAFETY: the caller's; the publisher stands for `'a`.
            .and_then(|record| record.with(|fields| unsafe { record.encoding(fields) }))
        {
            return Some(changed);
        }
        FilterFacts::encoding_ref_in(bits.0, &|| self.schema(engine))
    }

    /// Where its metadata lies (`crate::publisher_metadata`); `None` for none.
    #[cfg(feature = "publisher-metadata")]
    fn metadata(
        &self,
        engine: &crate::session::EngineHold,
    ) -> Option<crate::publisher_record::MetadataAt> {
        let record = crate::publisher_record::Record::of(self, engine)?;
        Some(record.with(|fields| record.read(fields)))
    }

    /// The room for its metadata it was declared with.
    #[cfg(feature = "publisher-metadata")]
    fn metadata_room(
        &self,
        engine: &crate::session::EngineHold,
    ) -> crate::publisher_record::MetadataRoom {
        crate::publisher_record::Record::of(self, engine)
            .map_or(crate::publisher_record::MetadataRoom::NONE, |record| {
                record.room()
            })
    }

    /// Send every write from the next on with what `change` makes of its metadata; nothing changes
    /// where the change is refused, and its code is answered. Every refusal is met before a byte is
    /// copied. The plain form its filter's row keeps follows the change once it is made
    /// ([`Self::follow_plain`]): none while its record says anything, and the one of its levels
    /// again once it says nothing.
    #[cfg(feature = "publisher-metadata")]
    fn change_metadata(
        &self,
        engine: &crate::session::EngineHold,
        change: crate::publisher_record::MetadataChange<'_>,
    ) -> Result<(), ZResult> {
        change.fits(self.metadata_room(engine))?;
        let record = crate::publisher_record::Record::kept(self, engine)?;
        let word = self.word(engine).ok_or(Z_ERR_GENERIC)?;
        let changing = record.change()?;
        // SAFETY: it fits the room, which stands for the publisher's life, and its bytes are the
        // caller's or the standing copy's: what a read handed is good until the next change, so none
        // is read in the copy written.
        unsafe { changing.write(change) };
        changing.end(|fields| {
            if fields.says() {
                word.fetch_or(RECORDS, Ordering::Relaxed);
            } else {
                word.fetch_and(!RECORDS, Ordering::Relaxed);
            }
        });
        self.follow_plain(engine);
        Ok(())
    }
}

/// A publisher reached through its session's engine, held for one call: what every door of the
/// publisher that reads or writes its session works on.
pub(crate) struct PublisherOn<'a> {
    engine: crate::session::EngineHold,
    publisher: &'a WriteFilter,
}

const _: () = assert!(
    core::mem::size_of::<FilterHandle>() <= core::mem::size_of::<z_owned_publisher_t>(),
    "a publisher's block holds its handle"
);
// pico's block is four pointers: sixteen bytes on a 32-bit target, which the engine, the filter's
// id and the loan of its key fill.
#[cfg(target_pointer_width = "32")]
const _: () = assert!(
    core::mem::size_of::<z_owned_publisher_t>() == 16 && core::mem::size_of::<FilterHandle>() <= 16,
    "a publisher's handle fits pico's block of sixteen bytes"
);

impl FilterHandle {
    /// The publisher on its session's engine, held for the call; `None` once the session is gone.
    pub(crate) fn reach(&self) -> Option<PublisherOn<'_>> {
        Some(PublisherOn {
            engine: self.engine()?,
            publisher: self.entity(),
        })
    }

    /// Whether a matching listener may be declared on the publisher, as its settings last left
    /// it; yes for one whose session is gone or closed, whose declaration answers that.
    #[cfg(feature = "publisher-settings")]
    pub(crate) fn takes_matching(&self) -> bool {
        self.reach().is_none_or(|on| {
            on.publisher
                .word(&on.engine)
                .is_none_or(|word| PublisherBits(word.load(Ordering::Relaxed)).matching())
        })
    }
}

impl PublisherOn<'_> {
    /// Whether the publisher's session lets a publish state a retry
    /// ([`WriteFilter::admits_retry`]).
    #[cfg(all(feature = "publisher-settings", feature = "publish-retry"))]
    pub(crate) fn admits_retry(&self) -> bool {
        self.publisher.admits_retry(&self.engine)
    }

    /// What the publisher's settings have it send its writes with ([`WriteFilter::settings`]).
    #[cfg(feature = "publisher-settings")]
    pub(crate) fn settings(&self) -> LiveSettings {
        self.publisher.settings(&self.engine)
    }

    /// The retry a put of the publisher's that states none goes with, as its engine is handed it.
    #[cfg(all(
        test,
        feature = "publisher-settings",
        feature = "publish-retry",
        feature = "peer",
        feature = "config-policy",
        feature = "app-transport",
        feature = "session-step",
        feature = "config-drive",
        feature = "multi-thread",
        feature = "connectivity",
        feature = "time-base"
    ))]
    pub(crate) fn puts_with_retry(
        &self,
    ) -> Option<wz_session_core::admission_retry::AdmissionRetry> {
        self.publisher
            .filled(&self.engine, &mut None)
            .expect("a publisher that timestamps nothing asks no time")
            .retry
    }

    /// Send the publisher's writes from the next on with what `change` makes of its settings and
    /// whether it is addressed to one node ([`WriteFilter::change_settings`]).
    #[cfg(feature = "publisher-settings")]
    pub(crate) fn change_settings(
        &self,
        change: impl Fn(LiveSettings, bool) -> Result<LiveSettings, ZResult>,
    ) -> Result<(), ZResult> {
        self.publisher.change_settings(&self.engine, change)
    }

    /// Whether every write of the publisher is addressed to one node, as it was declared: what a
    /// write to a set of nodes is refused by. A change of settings reads it under its hold.
    #[cfg(feature = "publication-targets")]
    pub(crate) fn addressed(&self) -> bool {
        self.publisher.addressed(&self.engine)
    }

    /// The encoding of a put that states none ([`WriteFilter::encoding`]).
    ///
    /// # Safety
    /// The publisher's metadata is not changed while the answer is read.
    #[cfg(feature = "publisher-settings")]
    pub(crate) unsafe fn encoding(&self) -> Option<EncodingRef<'_>> {
        // SAFETY: the caller's.
        unsafe { self.publisher.encoding(&self.engine) }
    }

    /// Where the publisher's metadata lies ([`WriteFilter::metadata`]).
    #[cfg(feature = "publisher-metadata")]
    pub(crate) fn metadata(&self) -> Option<crate::publisher_record::MetadataAt> {
        self.publisher.metadata(&self.engine)
    }

    /// The room for its metadata the publisher was declared with.
    #[cfg(feature = "publisher-metadata")]
    pub(crate) fn metadata_room(&self) -> crate::publisher_record::MetadataRoom {
        self.publisher.metadata_room(&self.engine)
    }

    /// The matching listeners reserved for the publisher as it was declared.
    #[cfg(feature = "publisher-metadata")]
    pub(crate) fn reserved_listeners(&self) -> u32 {
        self.publisher.reserved_listeners(&self.engine)
    }

    /// Change the publisher's metadata ([`WriteFilter::change_metadata`]).
    #[cfg(feature = "publisher-metadata")]
    pub(crate) fn change_metadata(
        &self,
        change: crate::publisher_record::MetadataChange<'_>,
    ) -> Result<(), ZResult> {
        self.publisher.change_metadata(&self.engine, change)
    }
}

/// The publisher a loaned publisher's block names, reached through its session's engine for the
/// call: `Z_ERR_NULL` for a null loan or a null block, `Z_ERR_SESSION_CLOSED` once its session is
/// gone.
///
/// # Safety
/// `publisher` must be null or a live loaned publisher, which stands for `'a`.
#[cfg(feature = "publisher-settings")]
pub(crate) unsafe fn publisher_on<'a>(
    publisher: *const z_loaned_publisher_t,
) -> Result<PublisherOn<'a>, ZResult> {
    // SAFETY: the caller's.
    let handle = unsafe { filtered_at(publisher.cast()) }.ok_or(crate::result::Z_ERR_NULL)?;
    handle.reach().ok_or(Z_ERR_SESSION_CLOSED)
}

/// Owned publisher (pico `z_owned_publisher_t`). Round 1 uses a handle model;
/// the exact `Z_FEATURE`-dependent pico size-match is a follow-up audit.
#[repr(C)]
pub struct z_owned_publisher_t {
    pub(crate) handle: *mut c_void,
    pub(crate) _pad: [*mut c_void; 3],
}

/// Loaned publisher (pico `z_loaned_publisher_t`).
#[repr(C)]
pub struct z_loaned_publisher_t {
    pub(crate) handle: *mut c_void,
    pub(crate) _pad: [*mut c_void; 3],
}

/// Moved publisher (pico `z_moved_publisher_t`).
#[repr(C)]
pub struct z_moved_publisher_t {
    pub(crate) _this: z_owned_publisher_t,
}

impl z_owned_publisher_t {
    #[cfg(all(test, feature = "peer", feature = "link-tcp"))]
    #[inline]
    fn null_value() -> Self {
        Self {
            handle: core::ptr::null_mut(),
            _pad: [core::ptr::null_mut(); 3],
        }
    }
}

// --- subscriber ------------------------------------------------------------

/// Owned subscriber (pico `z_owned_subscriber_t`), a subscriber's or a liveliness subscriber's:
/// the entity's handle, its session's engine and its row (`crate::entity_handle::EntityHandle`),
/// in the block pico's layout pads to four words.
#[repr(C)]
pub struct z_owned_subscriber_t {
    pub(crate) handle: *mut c_void,
    pub(crate) _pad: [*mut c_void; 3],
}

/// Loaned subscriber (pico `z_loaned_subscriber_t`).
#[repr(C)]
pub struct z_loaned_subscriber_t {
    pub(crate) handle: *mut c_void,
    pub(crate) _pad: [*mut c_void; 3],
}

/// Moved subscriber (pico `z_moved_subscriber_t`).
#[repr(C)]
pub struct z_moved_subscriber_t {
    pub(crate) _this: z_owned_subscriber_t,
}

impl z_owned_subscriber_t {
    #[cfg(test)]
    #[inline]
    fn null_value() -> Self {
        Self {
            handle: core::ptr::null_mut(),
            _pad: [core::ptr::null_mut(); 3],
        }
    }
}

// --- publisher / subscriber ownership families (the pico 7-fn no-copy set) --
//
// pico exposes both `z_undeclare_*` (the RAII teardown, below) and the generic
// `z_*_drop`; either consumes the moved handle and nulls the source, so a
// defensive double-call is a safe no-op.

impl_handle_ownership7!(
    z_owned_publisher_t,
    z_loaned_publisher_t,
    z_moved_publisher_t,
    entity,
    z_internal_publisher_null,
    z_internal_publisher_check,
    z_publisher_loan,
    z_publisher_loan_mut,
    z_publisher_move,
    z_publisher_take,
    z_publisher_drop
);

impl_handle_ownership7!(
    z_owned_subscriber_t,
    z_loaned_subscriber_t,
    z_moved_subscriber_t,
    entity,
    z_internal_subscriber_null,
    z_internal_subscriber_check,
    z_subscriber_loan,
    z_subscriber_loan_mut,
    z_subscriber_move,
    z_subscriber_take,
    z_subscriber_drop
);

// --- helpers ---------------------------------------------------------------

/// Where the options struct of a write or reply door holds what the door sends beside its payload
/// ([`crate::option_fields::field_at`]), each field's offset or `None` where the struct has none:
/// one row a door (`PUT_SEND`, `DELETE_SEND`, `PUBLISHER_PUT_SEND`, `PUBLISHER_DELETE_SEND`, and
/// the replies' in `crate::query`), all read by [`SendParts::of`].
pub(crate) struct SendFacts {
    /// A moved encoding's pointer.
    pub(crate) encoding: Option<usize>,
    /// A `*mut z_moved_bytes_t`.
    pub(crate) attachment: Option<usize>,
    /// A `*mut z_timestamp_t`, read and not taken.
    pub(crate) timestamp: Option<usize>,
    /// A `*mut z_source_info_t`, only with `unstable-api`.
    pub(crate) source_info: Option<usize>,
    /// A `bool`, the express flag.
    pub(crate) is_express: Option<usize>,
    /// The QoS a session's write states beside its express flag; none where the door's levels
    /// come from elsewhere (a publisher's declaration, the query a reply answers).
    pub(crate) levels: Option<LevelFacts>,
}

/// Where a session write's options struct holds the levels it states ([`SendFacts::levels`]),
/// and so where its `*_default` door lays pico's levels ([`Self::defaults`]): the read and the
/// default of a level name its field by one offset.
#[derive(Clone, Copy)]
pub(crate) struct LevelFacts {
    /// A `z_priority_t`.
    pub(crate) priority: usize,
    /// A `z_congestion_control_t`.
    pub(crate) congestion_control: usize,
    /// A `z_reliability_t`: only with `unstable-api`, without which the structs have no such
    /// field and a write is reliable.
    #[cfg(feature = "unstable-api")]
    pub(crate) reliability: usize,
    /// A `z_locality_t`: only with `locality-options-sub`, without which the structs have no such
    /// field and a write goes to remote subscribers alone.
    #[cfg(feature = "locality-options-sub")]
    pub(crate) destination: usize,
}

/// How many levels a write states in this build: the priority and the congestion control, and the
/// reliability and the destination where their fields exist.
const LEVEL_FIELDS: usize =
    2 + cfg!(feature = "unstable-api") as usize + cfg!(feature = "locality-options-sub") as usize;

impl LevelFacts {
    /// pico's default of each level, laid at the field this row reads it from:
    /// `Z_PRIORITY_DEFAULT`, the push side's `Z_CONGESTION_CONTROL_DROP` and, where the fields
    /// exist, `Z_RELIABILITY_RELIABLE` and `Z_LOCALITY_ANY`
    /// (`vendor/zenoh-pico/src/api/api.c` @ `void z_put_options_default(z_put_options_t *options) {`).
    /// Each value is of the type the row's `field_at!` held its field to.
    pub(crate) const fn defaults(&self) -> [Preset; LEVEL_FIELDS] {
        [
            Preset::of::<crate::qos::z_priority_t>(self.priority, crate::qos::Z_PRIORITY_DEFAULT),
            Preset::of::<crate::qos::z_congestion_control_t>(
                self.congestion_control,
                crate::qos::Z_CONGESTION_CONTROL_DROP,
            ),
            #[cfg(feature = "unstable-api")]
            Preset::of::<z_reliability_t>(self.reliability, Z_RELIABILITY_RELIABLE),
            #[cfg(feature = "locality-options-sub")]
            Preset::of::<crate::locality::z_locality_t>(
                self.destination,
                crate::locality::Z_LOCALITY_ANY,
            ),
        ]
    }
}

/// The pointer field of the struct at `options` at `offset`; null where the row names none, or for
/// NULL options.
///
/// # Safety
/// `options` is null or points at a live struct with a pointer field at `offset`.
unsafe fn pointer_at(options: *const c_void, offset: Option<usize>) -> *mut c_void {
    match offset {
        // SAFETY: the caller's.
        Some(offset) if !options.is_null() => unsafe { field(options, offset) },
        _ => core::ptr::null_mut(),
    }
}

/// What a write or reply door's options moved in, taken once ([`Self::of`]) and held for as long
/// as the door sends from it: the moved attachment and encoding, each read where it lies and let go
/// when this is dropped. What the options state beside them, the stamps and the levels, is read
/// where the struct holds it, once, by the door that sends it.
pub(crate) struct SendParts {
    /// The moved attachment in one piece, as it is sent ([`crate::bytes::take_moved_bytes`]), or
    /// the refusal of its join.
    attachment: core::mem::ManuallyDrop<Result<Option<ByteBuf>, NoRoom>>,
    encoding: core::mem::ManuallyDrop<Option<OwnedEncoding>>,
    /// The options struct the door was handed, null for none, which outlives these parts.
    options: *const c_void,
    /// Where that struct holds each field.
    facts: &'static SendFacts,
}

impl SendParts {
    /// What the options at `options` move in, read where `facts` says each lies: the moved
    /// attachment, joined in one piece, and encoding taken first, so every refusal after has spent
    /// them, as pico's doors drop them whatever the call answers. Nothing for NULL options, of
    /// which nothing is read: every reading of these parts is then a constant at the door's call
    /// (`Self::levels`, `Self::sent_attachment`, `Self::carry`, the drop).
    ///
    /// # Safety
    /// `options` is null or points at a live struct of the type `facts` was written for, which
    /// outlives these parts and is not written while they stand, its moved fields null or moved
    /// values this crate produced, its timestamp and source info null or valid.
    #[inline(always)]
    pub(crate) unsafe fn of(options: *const c_void, facts: &'static SendFacts) -> Self {
        if options.is_null() {
            return Self {
                attachment: core::mem::ManuallyDrop::new(Ok(None)),
                encoding: core::mem::ManuallyDrop::new(None),
                options,
                facts,
            };
        }
        // SAFETY: the caller's.
        unsafe { Self::moved_in(options, facts) }
    }

    /// [`Self::of`] options that are not null. One body for every write and reply door, out of line
    /// so that no door holds a copy of it, and made where the door keeps it.
    ///
    /// # Safety
    /// As [`Self::of`]'s.
    #[inline(never)]
    unsafe fn moved_in(options: *const c_void, facts: &'static SendFacts) -> Self {
        #[cfg(test)]
        send_rows::read(facts);
        // SAFETY: the caller's: each pointer is null or a moved value of its kind.
        unsafe {
            Self {
                attachment: core::mem::ManuallyDrop::new(crate::bytes::take_moved_bytes(
                    pointer_at(options, facts.attachment).cast(),
                )),
                encoding: core::mem::ManuallyDrop::new(crate::encoding::take_moved_encoding(
                    pointer_at(options, facts.encoding),
                )),
                options,
                facts,
            }
        }
    }

    /// The pointer field of the options at `offset` ([`pointer_at`]).
    fn pointer(&self, offset: Option<usize>) -> *mut c_void {
        // SAFETY: `Self::of`'s caller's: each offset is a pointer field of the live struct.
        unsafe { pointer_at(self.options, offset) }
    }

    /// The timestamp the options state, read where it lies and not taken.
    pub(crate) fn timestamp(&self) -> Option<wz_session_core::sample::TimestampHint> {
        self.timestamp_lent().and_then(hint_of)
    }

    /// [`Self::timestamp`] lent where the options hold it, for a door that sends it from there.
    pub(crate) fn timestamp_lent(&self) -> Option<TimestampParts<'_>> {
        // SAFETY: `Self::of`'s caller's: the field is null or a valid timestamp, which stands with
        // the options for as long as these parts do.
        unsafe { timestamp_parts_of(self.pointer(self.facts.timestamp).cast_const().cast()) }
    }

    /// The source info the options state; none without the field.
    pub(crate) fn source_info(&self) -> Option<wz_session_core::sample::SourceInfo> {
        // No options have the field without it, so a build without it holds no body that reads one.
        if !cfg!(feature = "unstable-api") {
            return None;
        }
        // SAFETY: `Self::of`'s caller's: the field is null or a valid source info.
        unsafe { source_info_hint_of(self.source_field()) }
    }

    /// Where the options hold the source info they state: null without the field.
    fn source_field(&self) -> *const z_source_info_t {
        self.pointer(self.facts.source_info).cast_const().cast()
    }

    /// Whether the options state a source info ([`Self::source_info`]).
    fn states_a_source(&self) -> bool {
        cfg!(feature = "unstable-api")
            // SAFETY: as [`Self::source_info`]'s.
            && unsafe { self.source_field().as_ref() }
                .and_then(z_source_info_t::checked)
                .is_some()
    }

    /// The express flag: `false` where the struct has none, or for NULL options.
    pub(crate) fn is_express(&self) -> bool {
        match self.facts.is_express {
            // SAFETY: `Self::of`'s caller's: the offset is the struct's `bool`.
            Some(offset) if !self.options.is_null() => unsafe { field(self.options, offset) },
            _ => false,
        }
    }

    /// The levels the options state, where the row reads them; none for NULL options, and
    /// `Z_EINVAL` for a value of an enum field the enum does not name.
    #[inline(always)]
    pub(crate) fn levels(&self) -> Result<Option<QosLevels>, ZResult> {
        if self.options.is_null() {
            return Ok(None);
        }
        self.stated_levels()
    }

    /// [`Self::levels`] of options that are not null.
    #[inline(never)]
    fn stated_levels(&self) -> Result<Option<QosLevels>, ZResult> {
        let Some(levels) = self.facts.levels.as_ref() else {
            return Ok(None);
        };
        let options = self.options;
        // SAFETY: `Self::of`'s caller's: each offset is a field of the type `field_at!` held it to.
        unsafe {
            #[cfg(feature = "unstable-api")]
            let reliability = field(options, levels.reliability);
            #[cfg(not(feature = "unstable-api"))]
            let reliability = Z_RELIABILITY_RELIABLE;
            #[cfg(feature = "locality-options-sub")]
            let destination = crate::locality::locality_of(field(options, levels.destination))?;
            // Without the field a write takes the locality of every entity of the build.
            #[cfg(not(feature = "locality-options-sub"))]
            let destination = crate::locality::default_locality!("local-subscriber");
            QosLevels::stated(
                field(options, levels.priority),
                field(options, levels.congestion_control),
                self.is_express(),
                reliability,
                destination,
            )
            .map(Some)
        }
    }

    /// The moved encoding, read where it lies for as long as these parts are; none where the options
    /// moved in none.
    pub(crate) fn encoding(&self) -> Option<EncodingRef<'_>> {
        self.encoding.as_ref().map(OwnedEncoding::view)
    }

    /// The moved attachment in one piece, as a write sends it; none where the options moved in
    /// none. Refused for want of room for its join, the attachment let go of all the same.
    #[inline(always)]
    pub(crate) fn sent_attachment(&self) -> Result<Option<&[u8]>, NoRoom> {
        match &*self.attachment {
            Ok(attachment) => Ok(attachment
                .as_ref()
                .map(|bytes| bytes.flat().unwrap_or_default())),
            Err(no_room) => Err(*no_room),
        }
    }

    /// Whether the options carried anything beside their levels: a moved attachment or encoding, or
    /// a stamp. What a publisher's write is sent with its options for; one that carries nothing is
    /// sent by the publisher's own facts, and no options are made for it ([`publisher_write`]).
    #[inline(always)]
    fn carry(&self) -> bool {
        !self.options.is_null()
            && (!matches!(&*self.attachment, Ok(None))
                || self.encoding.is_some()
                || self.timestamp().is_some()
                || self.states_a_source())
    }

    /// Put in `place` what a write of `kind` brings after its key: the moved attachment and encoding,
    /// read where they lie for as long as these parts are, and the stamps, with `beside`, the
    /// attachment a door states beside them, where they carry none. A put of its payload alone leaves
    /// `place` as it is.
    #[inline(always)]
    fn bring<'a>(
        &'a self,
        kind: SampleKind,
        beside: Option<&'a [u8]>,
        place: &mut Option<WriteBody<'a>>,
    ) {
        if kind == SampleKind::Del || self.carry() || beside.is_some() {
            self.lay_body(kind, beside, place);
        }
    }

    /// [`Self::bring`] of a write that brings something: the one reading of what these parts carry,
    /// whichever way the write goes; out of line so that no door holds a copy of it.
    // Each member written once, where the write reads it: a body made and then moved is read in wide
    // loads of what was just written in narrow stores, which waits for them.
    #[inline(never)]
    fn lay_body<'a>(
        &'a self,
        kind: SampleKind,
        beside: Option<&'a [u8]>,
        place: &mut Option<WriteBody<'a>>,
    ) {
        let body = place.insert(WriteBody::of_kind(kind));
        body.timestamp = self.timestamp();
        if let Some(encoding) = self.encoding() {
            body.encoding = Some(encoding);
        }
        if let Some(source) = self.source_info() {
            body.source_info = Some(source);
        }
        body.attachment = self.sent_attachment().ok().flatten().or(beside);
    }

    /// Whether the options moved in an attachment.
    fn attaches(&self) -> bool {
        matches!(&*self.attachment, Ok(Some(_)))
    }

    /// The options a write of `kind` is sent with: what every put starts from ([`put_options`])
    /// with what these parts carry over it ([`Self::lay_body`]), and `levels`, what
    /// [`Self::levels`] read of them. One body for the four write doors, out of line so that no
    /// door holds a copy of it.
    #[inline(never)]
    fn options(&self, kind: SampleKind, levels: Option<QosLevels>) -> PublishOptions<'_> {
        let mut opts = put_options();
        let mut brought = None;
        self.lay_body(kind, None, &mut brought);
        if let Some(body) = brought {
            body.lay_under(&mut opts);
        }
        if let Some(levels) = levels {
            levels.apply(&mut opts);
        }
        opts
    }
}

impl Drop for SendParts {
    /// Parts of NULL options moved nothing in, and let nothing go.
    #[inline(always)]
    fn drop(&mut self) {
        if !self.options.is_null() {
            self.release();
        }
    }
}

impl SendParts {
    /// Let go of what the options moved in. One body for every way out of every write and reply
    /// door: with the fields dropped by the compiler, each return of each door held its own copy
    /// of both releases.
    #[inline(never)]
    fn release(&mut self) {
        // SAFETY: each field is dropped here once, from the one drop of these parts, and nothing
        // reads it after.
        unsafe {
            core::mem::ManuallyDrop::drop(&mut self.attachment);
            core::mem::ManuallyDrop::drop(&mut self.encoding);
        }
    }
}

/// The row [`SendParts::of`] last read on this thread, so a test can tell which row a door handed
/// its family's body. In test builds alone.
#[cfg(test)]
pub(crate) mod send_rows {
    use super::SendFacts;
    use core::cell::Cell;

    std::thread_local! {
        static LAST: Cell<*const SendFacts> = const { Cell::new(core::ptr::null()) };
    }

    pub(super) fn read(facts: &'static SendFacts) {
        LAST.with(|last| last.set(facts));
    }

    std::thread_local! {
        static HANDED: Cell<*const SendFacts> = const { Cell::new(core::ptr::null()) };
    }

    /// A door handed its row to the write family's one body (`super::write_family`).
    pub(super) fn hand(facts: &'static SendFacts) {
        HANDED.with(|handed| handed.set(facts));
    }

    std::thread_local! {
        static KEPT: Cell<usize> = const { Cell::new(0) };
    }

    /// A bare put was sent from its publisher's plan (`super::bare_put`).
    pub(super) fn keep() {
        KEPT.with(|kept| kept.set(kept.get() + 1));
    }

    #[cfg(feature = "publisher-metadata")]
    std::thread_local! {
        static LAID: Cell<usize> = const { Cell::new(0) };
    }

    /// A put was sent from its publisher's plan with the body its metadata was laid as
    /// (`super::WriteFilter::send_laid`).
    #[cfg(feature = "publisher-metadata")]
    pub(super) fn lay() {
        LAID.with(|laid| laid.set(laid.get() + 1));
    }

    /// How many puts of this thread were sent so, for the one test that reads it, whose condition
    /// this is (`crate::publisher_metadata`'s `sessions`).
    #[cfg(all(
        feature = "publisher-metadata",
        feature = "peer",
        feature = "config-limits",
        feature = "app-transport",
        feature = "session-step",
        feature = "config-drive",
        feature = "multi-thread",
        feature = "connectivity",
        feature = "time-base"
    ))]
    pub(crate) fn laid() -> usize {
        LAID.with(Cell::get)
    }

    /// How many bare puts of this thread were sent from their publisher's plan.
    pub(crate) fn kept() -> usize {
        KEPT.with(Cell::get)
    }

    /// The row last handed to the write family's body, null before any.
    pub(crate) fn handed() -> *const SendFacts {
        HANDED.with(Cell::get)
    }

    /// The row last read, null before any.
    pub(crate) fn last() -> *const SendFacts {
        LAST.with(Cell::get)
    }
}

/// The options a put starts from: reliable, and the destination
/// `z_put_options_default` gives, which is what a NULL options pointer means.
///
/// The destination is `Locality::Remote` without `local-subscriber`: a pico session's
/// own put reaches its own subscribers only through `_z_session_deliver_push_locally`,
/// which `_z_write` calls only when `Z_FEATURE_LOCAL_SUBSCRIBER` compiles it in
/// (`vendor/zenoh-pico/src/net/primitives.c` @ `_z_session_deliver_push_locally`). With the
/// switch it is `Any`, and the session's own subscribers are reached ONCE, through the
/// registry's local plane (faces take the remote half, the plane the local one), inside
/// the call and on the calling thread, which is where pico delivers them.
fn put_options() -> PublishOptions<'static> {
    let mut opts = PublishOptions::default()
        .with_reliability(Reliability::Reliable)
        .with_locality(crate::locality::default_locality!("local-subscriber"));
    opts.kind = SampleKind::Put;
    opts
}

#[cfg(test)]
mod put_options_tests {
    use core::ptr::NonNull;

    use wz_session_core::sample::SampleKind;

    use super::{
        z_delete_options_default, z_delete_options_t, z_publisher_delete_options_default,
        z_publisher_delete_options_t, z_publisher_options_default, z_publisher_options_t,
        z_publisher_put_options_default, z_publisher_put_options_t, z_put_options_default,
        z_put_options_t, z_timestamp_t, SendFacts, SendParts, WriteOf, DELETE_DEFAULTS,
        DELETE_SEND, PUBLISHER_DEFAULTS, PUBLISHER_DELETE_DEFAULTS, PUBLISHER_DELETE_SEND,
        PUBLISHER_PUT_DEFAULTS, PUBLISHER_PUT_SEND, PUT_DEFAULTS, PUT_SEND,
    };
    use crate::abi::{z_moved_bytes_t, z_owned_bytes_t};
    use crate::result::Z_EINVAL;

    /// A moved payload of `bytes`, owned by the caller.
    fn moved(bytes: &[u8]) -> z_moved_bytes_t {
        let mut owned = z_owned_bytes_t::null_value();
        // SAFETY: `owned` is writable and `bytes` readable for its length.
        let copied =
            unsafe { crate::bytes::z_bytes_copy_from_buf(&mut owned, bytes.as_ptr(), bytes.len()) };
        assert_eq!(copied, crate::result::Z_OK);
        z_moved_bytes_t { _this: owned }
    }

    /// A timestamp of `time`.
    fn stamp(time: u64) -> z_timestamp_t {
        z_timestamp_t {
            valid: true,
            id: crate::zid::z_id_t {
                id: [7; crate::zid::Z_ID_SIZE],
            },
            time,
        }
    }

    /// What the options `options` state, read by the one body through `facts`.
    ///
    /// # Safety
    /// As [`SendParts::of`]'s.
    unsafe fn parts_of<T>(options: &T, facts: &'static SendFacts) -> SendParts {
        // SAFETY: the caller's.
        unsafe { SendParts::of(core::ptr::from_ref(options).cast(), facts) }
    }

    /// The attachment the parts hold, as bytes.
    fn attachment_of(parts: &SendParts) -> Option<std::vec::Vec<u8>> {
        parts.sent_attachment().ok().flatten().map(<[u8]>::to_vec)
    }

    /// A publisher's put with no options that no plan sends goes through the write family's one body
    /// with its row, reads no options row there, and answers as one with the default options does: refused for
    /// no publisher with its payload spent first, and for no payload. Turned red by a put with no
    /// options that reads an options row (`SendParts::of` taking from NULL options), or one sent by
    /// a body of its own (it hands the one body no row).
    #[test]
    fn a_publisher_put_with_no_options_reads_no_options() {
        use super::send_rows::{handed, kept, last};
        use super::z_publisher_put;
        use crate::result::Z_ERR_NULL;
        // SAFETY: each options struct is a live local its door filled; each moved value is moved
        // once, and each pointer handed over is null or outlives the call.
        unsafe {
            let mut options = core::mem::zeroed::<z_publisher_put_options_t>();
            z_publisher_put_options_default(&mut options);
            let mut payload = moved(b"v");
            assert_eq!(
                z_publisher_put(core::ptr::null(), &mut payload, &options),
                Z_ERR_NULL
            );
            assert_eq!(
                last(),
                core::ptr::from_ref(&PUBLISHER_PUT_SEND),
                "options are read by their row"
            );
            let mut put = core::mem::zeroed::<z_put_options_t>();
            z_put_options_default(&mut put);
            drop(parts_of(&put, &PUT_SEND));
            let mut payload = moved(b"v");
            assert_eq!(
                z_publisher_put(core::ptr::null(), &mut payload, core::ptr::null()),
                Z_ERR_NULL,
                "no publisher"
            );
            assert!(
                payload._this.handle.is_null(),
                "the payload is spent before the publisher is read"
            );
            assert_eq!(
                handed(),
                core::ptr::from_ref(&PUBLISHER_PUT_SEND),
                "the one body is handed the door's row"
            );
            assert_eq!(
                last(),
                core::ptr::from_ref(&PUT_SEND),
                "no options row is read"
            );
            assert_eq!(kept(), 0, "no plan sends what names no publisher");
            assert_eq!(
                z_publisher_put(core::ptr::null(), core::ptr::null_mut(), core::ptr::null()),
                Z_ERR_NULL,
                "no payload"
            );
        }
    }

    /// The advanced put reads, through the plain write's one body, the moved attachment and the
    /// timestamp of the put options it embeds and not their source info, which is the publisher's
    /// number; the advanced delete reads its timestamp alone; and each door spends what it was
    /// moved through that body, answering a null publisher as the plain doors do. Turned red by a
    /// row that reads the embedded source info, an offset that misses the embedded struct, a row
    /// that lets the timestamp go, or a door that reads its options through a body of its own (the
    /// body would read no row).
    #[cfg(feature = "advanced")]
    #[test]
    fn the_advanced_doors_read_through_the_plain_rows_all_but_the_source_info() {
        use super::send_rows::last;
        use super::{WriteOf, ADVANCED_DELETE_SEND, ADVANCED_PUT_SEND};
        use crate::advanced::{
            ze_advanced_publisher_delete, ze_advanced_publisher_delete_options_default,
            ze_advanced_publisher_delete_options_t, ze_advanced_publisher_put,
            ze_advanced_publisher_put_options_t,
        };
        use crate::result::Z_ERR_NULL;
        use wz_session_core::sample::SampleKind;

        assert_eq!(
            WriteOf::advanced_put(core::ptr::null()).kind,
            SampleKind::Put
        );
        assert_eq!(
            WriteOf::advanced_delete(core::ptr::null()).kind,
            SampleKind::Del
        );
        let (mut attachment, mut time) = (moved(b"att"), stamp(42));
        // SAFETY: options of plain pointers, zeroed, then laid by their default and set by name.
        let mut options = unsafe { core::mem::zeroed::<ze_advanced_publisher_put_options_t>() };
        // SAFETY: the embedded options are a live local.
        unsafe { z_publisher_put_options_default(&mut options.put_options) };
        options.put_options.attachment = &mut attachment;
        options.put_options.timestamp = &mut time;
        // SAFETY: a live options struct of the row's type, its moved field a value of this crate.
        let parts = unsafe { parts_of(&options, &ADVANCED_PUT_SEND) };
        assert_eq!(attachment_of(&parts).as_deref(), Some(&b"att"[..]));
        assert!(attachment._this.handle.is_null(), "the attachment is spent");
        assert_eq!(
            parts.timestamp().map(|stated| stated.time),
            Some(42),
            "the timestamp the program states"
        );
        assert!(
            parts.source_info().is_none(),
            "the source info is the publisher's to write"
        );
        drop(parts);
        // SAFETY: options of plain pointers, zeroed, then laid by their default and set by name.
        let mut delete = unsafe { core::mem::zeroed::<ze_advanced_publisher_delete_options_t>() };
        // SAFETY: a live local.
        unsafe { ze_advanced_publisher_delete_options_default(&mut delete) };
        delete.timestamp = core::ptr::from_mut(&mut time).cast();
        // SAFETY: a live options struct of the row's type.
        let parts = unsafe { parts_of(&delete, &ADVANCED_DELETE_SEND) };
        assert!(attachment_of(&parts).is_none() && parts.encoding.is_none());
        assert_eq!(parts.timestamp().map(|stated| stated.time), Some(42));
        assert!(parts.source_info().is_none());
        drop(parts);

        let (mut payload, mut attachment) = (moved(b"v"), moved(b"a"));
        options.put_options.attachment = &mut attachment;
        // SAFETY: a null publisher, and values of this frame moved once each.
        let answered =
            unsafe { ze_advanced_publisher_put(core::ptr::null(), &mut payload, &mut options) };
        assert_eq!(answered, Z_ERR_NULL);
        assert_eq!(
            last(),
            core::ptr::from_ref(&ADVANCED_PUT_SEND),
            "the put reads its row"
        );
        assert!(payload._this.handle.is_null(), "the put spends its payload");
        assert!(
            attachment._this.handle.is_null(),
            "the put spends its attachment"
        );
        // SAFETY: a null publisher and null options.
        let answered =
            unsafe { ze_advanced_publisher_delete(core::ptr::null(), core::ptr::null()) };
        assert_eq!(answered, Z_ERR_NULL);
        assert_eq!(
            super::send_rows::handed(),
            core::ptr::from_ref(&ADVANCED_DELETE_SEND),
            "the delete hands the one body its row"
        );
        assert_eq!(
            last(),
            core::ptr::from_ref(&ADVANCED_PUT_SEND),
            "and no options are read"
        );
    }

    /// Each write door's row reads its own options struct: values written into each field by name
    /// are read back through the one body at that row, and a field the struct has none of is
    /// read as nothing. Turned red by a row whose offset names another field than the struct
    /// holds the value in (`PUT_SEND`, `DELETE_SEND`, `PUBLISHER_PUT_SEND`,
    /// `PUBLISHER_DELETE_SEND`), or a body that reads a field from another row's offsets.
    #[test]
    fn every_write_row_reads_its_own_struct() {
        use super::{PicoLevels, QosLevels};
        use crate::encoding::{z_encoding_from_str, z_encoding_move, z_owned_encoding_t};
        use crate::qos::{Z_CONGESTION_CONTROL_BLOCK, Z_CONGESTION_CONTROL_DROP};
        let encoding = || {
            let mut owned = z_owned_encoding_t::null_value();
            // SAFETY: `owned` is a live, writable struct and the text NUL-terminated.
            assert_eq!(
                unsafe { z_encoding_from_str(&mut owned, c"text/plain".as_ptr()) },
                crate::result::Z_OK
            );
            owned
        };
        #[cfg(feature = "unstable-api")]
        let source = |eid: u32| super::z_source_info_t {
            _source_id: crate::entity::z_entity_global_id_t {
                zid: crate::zid::z_id_t {
                    id: [0xa1; crate::zid::Z_ID_SIZE],
                },
                eid,
            },
            _source_sn: 1,
        };
        // A row reads a reliability only where the struct has the field: reliable without it.
        #[cfg(feature = "unstable-api")]
        let reliability = super::Z_RELIABILITY_BEST_EFFORT;
        #[cfg(not(feature = "unstable-api"))]
        let reliability = super::Z_RELIABILITY_RELIABLE;
        #[cfg(feature = "locality-options-sub")]
        let destination = wz_session_core::locality::Locality::SessionLocal;
        #[cfg(not(feature = "locality-options-sub"))]
        let destination = crate::locality::default_locality!("local-subscriber");
        #[cfg(feature = "unstable-api")]
        let eid = |parts: &SendParts| parts.source_info().as_ref().map(|info| info.eid());
        // SAFETY: each options struct is a live local; the values moved into it live in this frame.
        unsafe {
            let none = SendParts::of(core::ptr::null(), &PUT_SEND);
            assert!(
                attachment_of(&none).is_none() && none.levels() == Ok(None) && !none.is_express()
            );
            assert!(
                none.timestamp().is_none() && none.source_info().is_none(),
                "NULL options state no stamp"
            );

            let (mut attachment, mut coding, mut ts) = (moved(b"put"), encoding(), stamp(11));
            let mut put = core::mem::zeroed::<z_put_options_t>();
            z_put_options_default(&mut put);
            put.attachment = &mut attachment;
            put.encoding = z_encoding_move(&mut coding).cast();
            put.timestamp = &mut ts;
            put.is_express = true;
            put.priority = 3;
            put.congestion_control = Z_CONGESTION_CONTROL_BLOCK;
            #[cfg(feature = "unstable-api")]
            let mut info = source(0x11);
            #[cfg(feature = "unstable-api")]
            {
                put.reliability = reliability;
                put.source_info = &mut info;
            }
            #[cfg(feature = "locality-options-sub")]
            {
                put.allowed_destination = crate::locality::Z_LOCALITY_SESSION_LOCAL;
            }
            let parts = parts_of(&put, &PUT_SEND);
            assert_eq!(attachment_of(&parts), Some(b"put".to_vec()));
            assert!(parts.encoding.is_some(), "the put's encoding");
            assert_eq!(parts.timestamp().as_ref().map(|ts| ts.time), Some(11));
            assert!(parts.is_express());
            assert_eq!(
                parts.levels(),
                QosLevels::stated(
                    3,
                    Z_CONGESTION_CONTROL_BLOCK,
                    true,
                    reliability,
                    destination
                )
                .map(Some)
            );
            #[cfg(feature = "unstable-api")]
            assert_eq!(eid(&parts), Some(0x11));
            drop(parts);
            assert!(
                attachment._this.handle.is_null(),
                "the put's attachment is spent"
            );

            let mut ts = stamp(22);
            let mut del = core::mem::zeroed::<z_delete_options_t>();
            z_delete_options_default(&mut del);
            del.timestamp = &mut ts;
            del.is_express = true;
            del.priority = 4;
            del.congestion_control = Z_CONGESTION_CONTROL_DROP;
            #[cfg(feature = "unstable-api")]
            let mut info = source(0x22);
            #[cfg(feature = "unstable-api")]
            {
                del.reliability = reliability;
                del.source_info = &mut info;
            }
            #[cfg(feature = "locality-options-sub")]
            {
                del.allowed_destination = crate::locality::Z_LOCALITY_SESSION_LOCAL;
            }
            let parts = parts_of(&del, &DELETE_SEND);
            assert!(attachment_of(&parts).is_none() && parts.encoding.is_none());
            assert_eq!(parts.timestamp().as_ref().map(|ts| ts.time), Some(22));
            assert_eq!(
                parts.levels(),
                QosLevels::stated(4, Z_CONGESTION_CONTROL_DROP, true, reliability, destination)
                    .map(Some)
            );
            #[cfg(feature = "unstable-api")]
            assert_eq!(eid(&parts), Some(0x22));

            let (mut attachment, mut coding, mut ts) = (moved(b"publisher"), encoding(), stamp(33));
            let mut options = core::mem::zeroed::<z_publisher_put_options_t>();
            z_publisher_put_options_default(&mut options);
            options.attachment = &mut attachment;
            options.encoding = z_encoding_move(&mut coding).cast();
            options.timestamp = &mut ts;
            #[cfg(feature = "unstable-api")]
            let mut info = source(0x33);
            #[cfg(feature = "unstable-api")]
            {
                options.source_info = &mut info;
            }
            let parts = parts_of(&options, &PUBLISHER_PUT_SEND);
            assert_eq!(attachment_of(&parts), Some(b"publisher".to_vec()));
            assert!(parts.encoding.is_some(), "the publisher put's encoding");
            assert_eq!(parts.timestamp().as_ref().map(|ts| ts.time), Some(33));
            assert!(
                parts.levels() == Ok(None) && !parts.is_express(),
                "a publisher's own levels"
            );
            #[cfg(feature = "unstable-api")]
            assert_eq!(eid(&parts), Some(0x33));

            let mut ts = stamp(44);
            let mut options = core::mem::zeroed::<z_publisher_delete_options_t>();
            z_publisher_delete_options_default(&mut options);
            options.timestamp = &mut ts;
            #[cfg(feature = "unstable-api")]
            let mut info = source(0x44);
            #[cfg(feature = "unstable-api")]
            {
                options.source_info = &mut info;
            }
            let parts = parts_of(&options, &PUBLISHER_DELETE_SEND);
            assert!(attachment_of(&parts).is_none() && parts.encoding.is_none());
            assert_eq!(parts.timestamp().as_ref().map(|ts| ts.time), Some(44));
            assert_eq!(parts.levels(), Ok(None));
            #[cfg(feature = "unstable-api")]
            assert_eq!(eid(&parts), Some(0x44));
        }
    }

    /// Each write door's default is written by its own row through the one writer, as pico's
    /// defaults by name: a struct that held `0xAA` in every byte holds what a zeroed struct given
    /// pico's defaults field by field holds. Turned red by a default door that writes its struct
    /// itself or by another door's row, a row whose size leaves a byte unwritten, or a level laid
    /// at another field's offset.
    #[test]
    fn each_write_default_is_written_by_its_row() {
        use crate::option_defaults::defaulted;
        use crate::option_fields::zeroed_with;
        use crate::qos::{Z_CONGESTION_CONTROL_DROP, Z_PRIORITY_DEFAULT};
        // SAFETY: each door fills a struct of its own type; each expected value is a zeroed
        // struct given pico's defaults by name.
        unsafe {
            let put = defaulted(PUT_DEFAULTS, |at| z_put_options_default(at.cast()));
            let want = zeroed_with(|want: &mut z_put_options_t| {
                want.congestion_control = Z_CONGESTION_CONTROL_DROP;
                want.priority = Z_PRIORITY_DEFAULT;
                #[cfg(feature = "unstable-api")]
                {
                    want.reliability = super::Z_RELIABILITY_RELIABLE;
                }
                #[cfg(feature = "locality-options-sub")]
                {
                    want.allowed_destination = crate::locality::Z_LOCALITY_ANY;
                }
            });
            assert_eq!(put, want, "pico's put defaults");

            let del = defaulted(DELETE_DEFAULTS, |at| z_delete_options_default(at.cast()));
            let want = zeroed_with(|want: &mut z_delete_options_t| {
                want.congestion_control = Z_CONGESTION_CONTROL_DROP;
                want.priority = Z_PRIORITY_DEFAULT;
                #[cfg(feature = "unstable-api")]
                {
                    want.reliability = super::Z_RELIABILITY_RELIABLE;
                }
                #[cfg(feature = "locality-options-sub")]
                {
                    want.allowed_destination = crate::locality::Z_LOCALITY_ANY;
                }
            });
            assert_eq!(del, want, "pico's delete defaults");

            let publisher = defaulted(PUBLISHER_DEFAULTS, |at| {
                z_publisher_options_default(at.cast());
            });
            let want = zeroed_with(|want: &mut z_publisher_options_t| {
                want.congestion_control = Z_CONGESTION_CONTROL_DROP;
                want.priority = Z_PRIORITY_DEFAULT;
                #[cfg(feature = "unstable-api")]
                {
                    want.reliability = super::Z_RELIABILITY_RELIABLE;
                }
                #[cfg(feature = "locality-options-sub")]
                {
                    want.allowed_destination = crate::locality::Z_LOCALITY_ANY;
                }
            });
            assert_eq!(publisher, want, "pico's publisher defaults");

            let options = defaulted(PUBLISHER_PUT_DEFAULTS, |at| {
                z_publisher_put_options_default(at.cast());
            });
            let want = zeroed_with(|_: &mut z_publisher_put_options_t| {});
            assert_eq!(options, want, "every publisher put option null");

            let options = defaulted(PUBLISHER_DELETE_DEFAULTS, |at| {
                z_publisher_delete_options_default(at.cast());
            });
            let want = zeroed_with(|_: &mut z_publisher_delete_options_t| {});
            assert_eq!(options, want, "every publisher delete option null");
        }
    }

    /// A level's default lies where its read row reads it, whatever the struct: a struct holding
    /// the levels in another order, after a byte of its own, takes pico's levels at the offsets
    /// its row names and nothing elsewhere. Turned red by a default laid at a fixed place, a level
    /// left out, or one laid at another level's field.
    #[test]
    fn a_levels_default_lies_where_its_row_reads_it() {
        use crate::option_defaults::{defaulted, defaults, write_defaults, Defaults};
        use crate::qos::{Z_CONGESTION_CONTROL_DROP, Z_PRIORITY_DEFAULT};

        #[repr(C)]
        struct Shuffled {
            own: u8,
            #[cfg(feature = "locality-options-sub")]
            destination: crate::locality::z_locality_t,
            congestion: crate::qos::z_congestion_control_t,
            #[cfg(feature = "unstable-api")]
            reliability: super::z_reliability_t,
            priority: crate::qos::z_priority_t,
        }
        const FACTS: super::LevelFacts = super::LevelFacts {
            priority: core::mem::offset_of!(Shuffled, priority),
            congestion_control: core::mem::offset_of!(Shuffled, congestion),
            #[cfg(feature = "unstable-api")]
            reliability: core::mem::offset_of!(Shuffled, reliability),
            #[cfg(feature = "locality-options-sub")]
            destination: core::mem::offset_of!(Shuffled, destination),
        };
        const ROW: Defaults = defaults!(Shuffled, &FACTS.defaults());

        // SAFETY: the door hands the writer a buffer of the row's size and more.
        let bytes = defaulted(ROW, |at| unsafe { write_defaults(at, ROW) });
        // SAFETY: the bytes are a `Shuffled` the writer filled, every field written.
        let read = unsafe { bytes.as_ptr().cast::<Shuffled>().read_unaligned() };
        assert_eq!(read.own, 0, "a byte no level names is zero");
        assert_eq!(read.priority, Z_PRIORITY_DEFAULT);
        assert_eq!(read.congestion, Z_CONGESTION_CONTROL_DROP);
        #[cfg(feature = "unstable-api")]
        assert_eq!(read.reliability, super::Z_RELIABILITY_RELIABLE);
        #[cfg(feature = "locality-options-sub")]
        assert_eq!(read.destination, crate::locality::Z_LOCALITY_ANY);
    }

    /// What a write door's default writes is what its row reads back as pico's defaults state
    /// them: nothing moved in, no stamp, not express, and the levels a put with NULL options
    /// starts from. Turned red by a default and a read that disagree on a field's place or value.
    #[test]
    fn a_write_default_reads_back_as_pico_states_it() {
        use super::{PicoLevels, QosLevels};
        use crate::qos::{Z_CONGESTION_CONTROL_DROP, Z_PRIORITY_DEFAULT};
        let levels = QosLevels::stated(
            Z_PRIORITY_DEFAULT,
            Z_CONGESTION_CONTROL_DROP,
            false,
            super::Z_RELIABILITY_RELIABLE,
            crate::locality::default_locality!("local-subscriber"),
        )
        .map(Some);
        // SAFETY: each options struct is a live local its door filled.
        unsafe {
            let mut put = core::mem::zeroed::<z_put_options_t>();
            z_put_options_default(&mut put);
            let parts = parts_of(&put, &PUT_SEND);
            assert_eq!(super::send_rows::last(), core::ptr::from_ref(&PUT_SEND));
            assert!(attachment_of(&parts).is_none() && parts.encoding.is_none());
            assert!(
                parts.timestamp().is_none() && parts.source_info().is_none() && !parts.is_express()
            );
            assert_eq!(parts.levels(), levels, "a put's default levels");

            let mut del = core::mem::zeroed::<z_delete_options_t>();
            z_delete_options_default(&mut del);
            let parts = parts_of(&del, &DELETE_SEND);
            assert!(
                parts.timestamp().is_none() && parts.source_info().is_none() && !parts.is_express()
            );
            assert_eq!(parts.levels(), levels, "a delete's default levels");

            let mut options = core::mem::zeroed::<z_publisher_put_options_t>();
            z_publisher_put_options_default(&mut options);
            let parts = parts_of(&options, &PUBLISHER_PUT_SEND);
            assert!(attachment_of(&parts).is_none() && parts.encoding.is_none());
            assert!(parts.timestamp().is_none() && parts.source_info().is_none());
        }
    }

    /// Each write door hands the one body its own row and its own kind: the row the body last
    /// read after a door's call is that door's, and the options' moved attachment is spent through
    /// it. Turned red by a door that reads its options through a body of its own (the body would
    /// read no row) or hands over another door's row or kind.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn each_write_door_reads_its_options_through_its_row() {
        use super::send_rows::last;
        use super::WriteOf;
        use super::{
            z_declare_publisher, z_delete, z_loaned_keyexpr_t, z_owned_publisher_t,
            z_publisher_delete, z_publisher_loan, z_publisher_move, z_publisher_put, z_put,
            z_undeclare_publisher,
        };
        use crate::session::{
            listening_on_loopback, z_session_drop, z_session_loan, z_session_move,
        };
        use wz_session_core::sample::SampleKind;
        let row = |facts: &'static SendFacts| core::ptr::from_ref(facts);

        assert_eq!(WriteOf::put(core::ptr::null()).kind, SampleKind::Put);
        assert_eq!(WriteOf::delete(core::ptr::null()).kind, SampleKind::Del);
        assert_eq!(
            WriteOf::publisher_put(core::ptr::null()).kind,
            SampleKind::Put
        );
        assert_eq!(
            WriteOf::publisher_delete(core::ptr::null()).kind,
            SampleKind::Del
        );

        let mut session = listening_on_loopback();
        let key = "demo/send/rows";
        let caller = z_loaned_keyexpr_t::borrowed(key.as_ptr(), key.len());
        // SAFETY: every pointer is to a live value of this frame; each moved value is moved once.
        unsafe {
            let loaned = z_session_loan(&session);

            let (mut payload, mut attachment) = (moved(b"v"), moved(b"a"));
            let mut put = core::mem::zeroed::<z_put_options_t>();
            z_put_options_default(&mut put);
            put.attachment = &mut attachment;
            let _ = z_put(loaned, &caller, &mut payload, &put);
            assert_eq!(last(), row(&PUT_SEND), "z_put reads its options by its row");
            assert!(
                attachment._this.handle.is_null(),
                "z_put's attachment is spent"
            );

            let mut del = core::mem::zeroed::<z_delete_options_t>();
            z_delete_options_default(&mut del);
            let _ = z_delete(loaned, &caller, &del);
            assert_eq!(
                last(),
                row(&DELETE_SEND),
                "z_delete reads its options by its row"
            );

            let mut publisher: z_owned_publisher_t = core::mem::zeroed();
            assert_eq!(
                z_declare_publisher(loaned, &mut publisher, &caller, core::ptr::null()),
                crate::result::Z_OK
            );
            let (mut payload, mut attachment) = (moved(b"v"), moved(b"a"));
            let mut options = core::mem::zeroed::<z_publisher_put_options_t>();
            z_publisher_put_options_default(&mut options);
            options.attachment = &mut attachment;
            let _ = z_publisher_put(z_publisher_loan(&publisher), &mut payload, &options);
            assert_eq!(
                last(),
                row(&PUBLISHER_PUT_SEND),
                "z_publisher_put reads its options by its row"
            );
            assert!(
                attachment._this.handle.is_null(),
                "z_publisher_put's attachment is spent"
            );

            let mut options = core::mem::zeroed::<z_publisher_delete_options_t>();
            z_publisher_delete_options_default(&mut options);
            let _ = z_publisher_delete(z_publisher_loan(&publisher), &options);
            assert_eq!(
                last(),
                row(&PUBLISHER_DELETE_SEND),
                "z_publisher_delete reads its options by its row"
            );

            assert_eq!(
                z_undeclare_publisher(z_publisher_move(&mut publisher)),
                crate::result::Z_OK
            );
            z_session_drop(z_session_move(&mut session));
        }
    }

    /// A session's put and its delete read their QoS and destination through one body: the same
    /// stated priority, congestion control and express flag give the same QoS through either
    /// row, and a priority stated differently is read as stated.
    #[test]
    fn a_put_and_a_delete_state_their_qos_through_one_body() {
        // SAFETY: each pointer handed over points at a live value of its type, which outlives
        // the call.
        unsafe {
            let mut put = core::mem::zeroed::<z_put_options_t>();
            z_put_options_default(&mut put);
            let mut del = core::mem::zeroed::<z_delete_options_t>();
            z_delete_options_default(&mut del);
            put.priority = 2;
            put.congestion_control = crate::qos::Z_CONGESTION_CONTROL_BLOCK;
            put.is_express = true;
            del.priority = 2;
            del.congestion_control = crate::qos::Z_CONGESTION_CONTROL_BLOCK;
            del.is_express = true;
            let put_parts = parts_of(&put, &PUT_SEND);
            let stated_put =
                put_parts.options(SampleKind::Put, put_parts.levels().expect("named levels"));
            let del_parts = parts_of(&del, &DELETE_SEND);
            let stated_del =
                del_parts.options(SampleKind::Put, del_parts.levels().expect("named levels"));
            assert!(stated_put.qos.is_some(), "the stated QoS is set");
            assert_eq!(stated_put.qos, stated_del.qos);
            assert_eq!(stated_put.reliability, stated_del.reliability);
            assert_eq!(
                stated_put.allowed_destination,
                stated_del.allowed_destination
            );
            del.priority = 6;
            let again = parts_of(&del, &DELETE_SEND);
            let restated = again.options(SampleKind::Put, again.levels().expect("named levels"));
            assert_ne!(
                restated.qos, stated_put.qos,
                "the delete's own priority is read"
            );
        }
    }

    /// The plain way a publisher keeps from its declaration is the one a put its levels are laid
    /// over states, for every level the levels' bits can say. Turned red by
    /// `QosLevels::plain_params` reading a level apart from `QosLevels::apply`, such as its
    /// congestion control left out of the QoS byte or its reliability inverted.
    #[test]
    fn a_publishers_plain_way_is_the_one_a_put_of_its_levels_states() {
        use super::{put_options, QosLevels};
        for bits in 0..1u32 << 9 {
            let levels = QosLevels::of_bits(bits);
            let mut stated = put_options();
            levels.apply(&mut stated);
            assert_eq!(
                levels.plain_params(),
                stated.plain_put_params(),
                "{levels:?}"
            );
        }
    }

    /// A publisher for one node reaches none of the session's own subscribers: its destination is
    /// remote whatever else it was declared with, its other levels kept, and one declared for the
    /// session's own subscribers alone is `Z_EINVAL`. Turned red by an addressed publisher that
    /// keeps a destination admitting the session's own, or one that drops another level.
    #[test]
    fn a_publisher_for_one_node_is_remote_only() {
        use super::{PicoLevels, QosLevels};
        use wz_session_core::locality::Locality;
        let of = |destination: Locality| QosLevels {
            is_express: true,
            destination,
            ..QosLevels::pico_default()
        };
        for destination in [Locality::Any, Locality::Remote] {
            let addressed = of(destination).addressed().expect("a remote destination");
            assert_eq!(
                addressed,
                QosLevels {
                    destination: Locality::Remote,
                    ..of(destination)
                }
            );
        }
        assert_eq!(of(Locality::SessionLocal).addressed(), None);
    }

    /// A publisher declared with no options, with null ones or with what
    /// `z_publisher_options_default` writes takes pico's defaults: drop, the default priority, not
    /// express, reliable, and the build's destination. Turned red by a default read from anywhere
    /// else that states another value.
    #[test]
    fn a_publisher_with_no_options_takes_the_c_defaults() {
        use super::{PicoLevels, QosLevels};
        use wz_session_core::qos::{CongestionControl, Priority};
        use wz_session_core::reliability::Reliability;
        let mut options = core::mem::MaybeUninit::<super::z_publisher_options_t>::uninit();
        // SAFETY: a null options pointer is the default, and the default door writes every field.
        let (null, written) = unsafe {
            super::z_publisher_options_default(options.as_mut_ptr());
            (
                QosLevels::declared_by(core::ptr::null()),
                QosLevels::declared_by(options.as_ptr()),
            )
        };
        for levels in [Ok(QosLevels::pico_default()), null, written] {
            let levels = levels.expect("pico's defaults are values of its enums");
            assert_eq!(levels.congestion_control, CongestionControl::Drop);
            assert_eq!(levels.priority, Priority::Data);
            assert!(!levels.is_express);
            assert_eq!(levels.reliability, Reliability::Reliable);
            assert_eq!(
                levels.destination,
                crate::locality::default_locality!("local-subscriber")
            );
        }
    }

    /// A publisher's options that state a value an enum field does not name are refused as a
    /// whole, `Z_EINVAL`, field by field, while each value the enum names is read. Turned red by a
    /// field read through a conversion that takes every value.
    #[test]
    fn a_publishers_options_outside_their_enums_are_refused() {
        use super::{PicoLevels, QosLevels};
        let declared = |change: &dyn Fn(&mut super::z_publisher_options_t)| {
            let mut options = core::mem::MaybeUninit::<super::z_publisher_options_t>::uninit();
            // SAFETY: the default door writes every field, and the options hold no moved value.
            unsafe {
                super::z_publisher_options_default(options.as_mut_ptr());
                let mut options = options.assume_init();
                change(&mut options);
                QosLevels::declared_by(&options)
            }
        };
        assert!(
            declared(&|o| o.congestion_control = 1).is_ok(),
            "CONTROL: BLOCK"
        );
        assert!(declared(&|o| o.priority = 7).is_ok(), "CONTROL: background");
        assert_eq!(declared(&|o| o.congestion_control = 2), Err(Z_EINVAL));
        assert_eq!(declared(&|o| o.priority = 0), Err(Z_EINVAL));
        assert_eq!(declared(&|o| o.priority = 8), Err(Z_EINVAL));
        #[cfg(feature = "unstable-api")]
        {
            assert!(declared(&|o| o.reliability = super::Z_RELIABILITY_BEST_EFFORT).is_ok());
            assert_eq!(declared(&|o| o.reliability = 2), Err(Z_EINVAL));
        }
        #[cfg(feature = "locality-options-sub")]
        {
            assert!(declared(&|o| o.allowed_destination = 2).is_ok());
            assert_eq!(declared(&|o| o.allowed_destination = 3), Err(Z_EINVAL));
        }
    }

    /// A put's and a delete's options that state a value an enum field does not name are read as
    /// `Z_EINVAL`, which the write's body answers before it admits or sends anything
    /// (`write_family`). Turned red by a row whose levels are read through a conversion that takes
    /// every value.
    #[test]
    fn a_writes_levels_outside_their_enums_are_refused() {
        // SAFETY: each options struct is a live local its door filled, holding no moved value.
        unsafe {
            let mut put = core::mem::zeroed::<z_put_options_t>();
            z_put_options_default(&mut put);
            put.congestion_control = 3;
            assert_eq!(parts_of(&put, &PUT_SEND).levels(), Err(Z_EINVAL));
            put.congestion_control = crate::qos::Z_CONGESTION_CONTROL_BLOCK;
            put.priority = 9;
            assert_eq!(parts_of(&put, &PUT_SEND).levels(), Err(Z_EINVAL));
            put.priority = 1;
            assert!(matches!(parts_of(&put, &PUT_SEND).levels(), Ok(Some(_))));

            let mut del = core::mem::zeroed::<z_delete_options_t>();
            z_delete_options_default(&mut del);
            del.priority = 0;
            assert_eq!(parts_of(&del, &DELETE_SEND).levels(), Err(Z_EINVAL));
            del.priority = 5;
            #[cfg(feature = "unstable-api")]
            {
                del.reliability = 4;
                assert_eq!(parts_of(&del, &DELETE_SEND).levels(), Err(Z_EINVAL));
                del.reliability = super::Z_RELIABILITY_RELIABLE;
            }
            #[cfg(feature = "locality-options-sub")]
            {
                del.allowed_destination = 5;
                assert_eq!(parts_of(&del, &DELETE_SEND).levels(), Err(Z_EINVAL));
                del.allowed_destination = crate::locality::Z_LOCALITY_REMOTE;
            }
            assert!(matches!(parts_of(&del, &DELETE_SEND).levels(), Ok(Some(_))));
        }
    }

    /// A session's put consumes its payload and its options' moved attachment on every path, as
    /// pico's drops all three whatever the write answered: with no session it is refused, handed a
    /// payload or none, and the attachment is spent either way.
    #[test]
    fn a_refused_put_spends_its_payload_and_its_attachment() {
        use super::{z_put, z_put_options_default, z_put_options_t};
        use crate::abi::{z_moved_bytes_t, z_owned_bytes_t};
        use crate::result::{Z_ERR_NULL, Z_OK};
        let moved = |bytes: &[u8]| {
            let mut owned = z_owned_bytes_t::null_value();
            // SAFETY: `owned` is writable and `bytes` readable for its length.
            let copied = unsafe {
                crate::bytes::z_bytes_copy_from_buf(&mut owned, bytes.as_ptr(), bytes.len())
            };
            assert_eq!(copied, Z_OK);
            z_moved_bytes_t { _this: owned }
        };
        // SAFETY: each pointer handed over is null or points at a live value of its type, which
        // outlives the call.
        unsafe {
            let mut options = core::mem::MaybeUninit::<z_put_options_t>::uninit();
            z_put_options_default(options.as_mut_ptr());
            let mut options = options.assume_init();

            let mut payload = moved(b"payload");
            let mut attachment = moved(b"attachment");
            options.attachment = &mut attachment;
            let rc = z_put(core::ptr::null(), core::ptr::null(), &mut payload, &options);
            assert_eq!(rc, Z_ERR_NULL, "no session");
            assert!(payload._this.handle.is_null(), "the payload is spent");
            assert!(attachment._this.handle.is_null(), "the attachment is spent");

            let mut attachment = moved(b"attachment");
            options.attachment = &mut attachment;
            let rc = z_put(
                core::ptr::null(),
                core::ptr::null(),
                core::ptr::null_mut(),
                &options,
            );
            assert_eq!(rc, Z_ERR_NULL, "no session, no payload");
            assert!(attachment._this.handle.is_null(), "the attachment is spent");
        }
    }

    /// A session's delete and a publisher's put and delete, each a jump to the body it shares with
    /// its sibling, refuse what names no session or no publisher; a publisher's put spends its
    /// payload before it reads the handle. Turned red by the publisher's body reading the handle before the payload.
    #[test]
    fn the_shared_write_bodies_refuse_a_missing_session_or_publisher() {
        use super::{
            z_delete, z_delete_options_default, z_delete_options_t, z_publisher_delete,
            z_publisher_delete_options_default, z_publisher_delete_options_t, z_publisher_put,
        };
        use crate::abi::{z_moved_bytes_t, z_owned_bytes_t};
        use crate::result::{Z_ERR_NULL, Z_OK};
        // SAFETY: each pointer handed over is null or points at a live value of its type, which
        // outlives the call.
        unsafe {
            assert_eq!(
                z_delete(core::ptr::null(), core::ptr::null(), core::ptr::null()),
                Z_ERR_NULL,
                "no session, no options"
            );
            let mut options = core::mem::MaybeUninit::<z_delete_options_t>::uninit();
            z_delete_options_default(options.as_mut_ptr());
            let options = options.assume_init();
            assert_eq!(
                z_delete(core::ptr::null(), core::ptr::null(), &options),
                Z_ERR_NULL,
                "no session, the default options"
            );

            assert_eq!(
                z_publisher_delete(core::ptr::null(), core::ptr::null()),
                Z_ERR_NULL,
                "no publisher, no options"
            );
            let mut options = core::mem::MaybeUninit::<z_publisher_delete_options_t>::uninit();
            z_publisher_delete_options_default(options.as_mut_ptr());
            let options = options.assume_init();
            assert_eq!(
                z_publisher_delete(core::ptr::null(), &options),
                Z_ERR_NULL,
                "no publisher, the default options"
            );

            let mut owned = z_owned_bytes_t::null_value();
            let copied = crate::bytes::z_bytes_copy_from_buf(&mut owned, b"payload".as_ptr(), 7);
            assert_eq!(copied, Z_OK);
            let mut payload = z_moved_bytes_t { _this: owned };
            assert_eq!(
                z_publisher_put(core::ptr::null(), &mut payload, core::ptr::null()),
                Z_ERR_NULL,
                "no publisher"
            );
            assert!(
                payload._this.handle.is_null(),
                "the payload is spent before the handle is read"
            );
            assert_eq!(
                z_publisher_put(core::ptr::null(), core::ptr::null_mut(), core::ptr::null()),
                Z_ERR_NULL,
                "no publisher, no payload"
            );
        }
    }

    /// A publisher's put spends its options' moved attachment on every path, as a session's does
    /// (`a_refused_put_spends_its_payload_and_its_attachment`) and pico's drops it whatever the
    /// write answered: refused for no publisher, handed a payload or none. Turned red by a
    /// publisher's write that refuses before it takes what its options moved in.
    #[test]
    fn a_refused_publisher_put_spends_its_attachment() {
        use super::{z_publisher_put, z_publisher_put_options_default, z_publisher_put_options_t};
        use crate::abi::{z_moved_bytes_t, z_owned_bytes_t};
        use crate::result::{Z_ERR_NULL, Z_OK};
        let moved = |bytes: &[u8]| {
            let mut owned = z_owned_bytes_t::null_value();
            // SAFETY: `owned` is writable and `bytes` readable for its length.
            let copied = unsafe {
                crate::bytes::z_bytes_copy_from_buf(&mut owned, bytes.as_ptr(), bytes.len())
            };
            assert_eq!(copied, Z_OK);
            z_moved_bytes_t { _this: owned }
        };
        // SAFETY: each pointer handed over is null or points at a live value of its type, which
        // outlives the call.
        unsafe {
            let mut options = core::mem::MaybeUninit::<z_publisher_put_options_t>::uninit();
            z_publisher_put_options_default(options.as_mut_ptr());
            let mut options = options.assume_init();

            let mut payload = moved(b"payload");
            let mut attachment = moved(b"attachment");
            options.attachment = &mut attachment;
            let rc = z_publisher_put(core::ptr::null(), &mut payload, &options);
            assert_eq!(rc, Z_ERR_NULL, "no publisher");
            assert!(payload._this.handle.is_null(), "the payload is spent");
            assert!(attachment._this.handle.is_null(), "the attachment is spent");

            let mut attachment = moved(b"attachment");
            options.attachment = &mut attachment;
            let rc = z_publisher_put(core::ptr::null(), core::ptr::null_mut(), &options);
            assert_eq!(rc, Z_ERR_NULL, "no publisher, no payload");
            assert!(attachment._this.handle.is_null(), "the attachment is spent");
        }
    }

    /// A put reads the payload it is moved where it lies: a borrow of a delivered sample's payload
    /// is read in the bytes its marshal holds and not copied, a payload of the caller's own is
    /// taken out of its place, a null one is none, and each leaves the caller's slot spent.
    #[test]
    fn a_put_reads_its_moved_payload_where_it_lies() {
        use crate::abi::{z_moved_bytes_t, z_owned_bytes_t};
        use crate::bytes::{take_moved_bytes, ByteBuf};
        let lent_bytes = *b"lent";
        // SAFETY: `lent_bytes` outlives `held`, and every pointer handed over is null or points
        // at a live value of its type that outlives the call.
        unsafe {
            let held = ByteBuf::lent(&lent_bytes);
            let mut lent = z_moved_bytes_t {
                _this: z_owned_bytes_t::borrowed(&held),
            };
            let taken = take_moved_bytes(&mut lent).expect("nothing to join");
            let taken = taken.expect("a borrow is read where its marshal holds it");
            assert_eq!(taken.as_slice().as_ptr(), lent_bytes.as_ptr(), "not copied");
            assert!(lent._this.handle.is_null(), "the borrow is spent");

            let mut owned = z_owned_bytes_t::null_value();
            let copied = crate::bytes::z_bytes_copy_from_buf(&mut owned, b"own".as_ptr(), 3);
            assert_eq!(copied, crate::result::Z_OK);
            let mut moved = z_moved_bytes_t { _this: owned };
            let taken = take_moved_bytes(&mut moved).expect("nothing to join");
            let taken = taken.expect("an owned payload is taken");
            assert_eq!(taken.as_slice(), &b"own"[..]);
            assert!(moved._this.handle.is_null(), "the payload is spent");

            assert!(matches!(take_moved_bytes(core::ptr::null_mut()), Ok(None)));
            let mut empty = z_moved_bytes_t {
                _this: z_owned_bytes_t::null_value(),
            };
            assert!(matches!(take_moved_bytes(&mut empty), Ok(None)));
        }
    }

    /// A moved payload is sent in one piece: a chain of the caller's is joined into a block of its
    /// own, a borrowed chain too, which its marshal keeps as it was, and a payload of one piece,
    /// the caller's or a borrow, is sent where it lies, not copied. Turned red by a send of a
    /// chain's first piece alone, a copy of a payload that lies in one piece, or a borrowed chain
    /// let go of by its join.
    #[test]
    fn a_chain_moved_to_a_send_is_joined_and_one_piece_is_not() {
        use crate::abi::{z_moved_bytes_t, z_owned_bytes_t};
        use crate::bytes::{take_moved_bytes, ByteBuf};
        let chain = || {
            let mut chain = crate::bytes::ChainWriter::of(ByteBuf::copy_of(b"ab").expect("room"));
            chain
                .append(ByteBuf::copy_of(b"cd").expect("room"))
                .expect("room");
            let mut owned = z_owned_bytes_t::null_value();
            // SAFETY: a value the caller moves once.
            let stored = unsafe { crate::bytes::store_owned_bytes(&mut owned, Ok(chain.finish())) };
            assert_eq!(stored, crate::result::Z_OK);
            z_moved_bytes_t { _this: owned }
        };
        let lent_bytes = *b"lent";
        // SAFETY: `lent_bytes` outlives `held`, and every pointer handed over points at a live
        // value of its type that outlives the call.
        unsafe {
            let mut moved = chain();
            let held = crate::bytes::bytes_ref(crate::bytes::z_bytes_loan(&moved._this));
            let held = held.expect("a chain");
            assert_eq!(held.pieces(), 2, "CONTROL: a chain");
            let mut lent = z_moved_bytes_t {
                _this: z_owned_bytes_t::borrowed(held),
            };
            let joined = take_moved_bytes(&mut lent).expect("room for the join");
            let joined = joined.expect("a borrow is read");
            assert_eq!((joined.pieces(), joined.as_slice()), (1, &b"abcd"[..]));
            assert_eq!(held.pieces(), 2, "the marshal's chain is as it was");
            let joined = take_moved_bytes(&mut moved).expect("room for the join");
            let joined = joined.expect("an owned payload is taken");
            assert_eq!((joined.pieces(), joined.as_slice()), (1, &b"abcd"[..]));
            assert!(moved._this.handle.is_null(), "the payload is spent");

            let held = ByteBuf::lent(&lent_bytes);
            let mut lent = z_moved_bytes_t {
                _this: z_owned_bytes_t::borrowed(&held),
            };
            let sent = take_moved_bytes(&mut lent).expect("nothing to join");
            let sent = sent.expect("a borrow is read");
            assert_eq!(sent.as_slice().as_ptr(), lent_bytes.as_ptr(), "not copied");
        }
    }

    /// A payload a writer was handed whole is sent as its bytes, the caller's and a borrow alike.
    /// Turned red by a writer that hands on a table of one piece, which starts at no bytes.
    #[test]
    fn a_payload_a_writer_was_handed_whole_is_sent_as_its_piece() {
        use crate::abi::{z_moved_bytes_t, z_owned_bytes_t};
        use crate::bytes::{take_moved_bytes, ByteBuf, ChainWriter};
        let whole = || {
            let mut writer = ChainWriter::new();
            writer
                .append(ByteBuf::copy_of(b"whole").expect("room"))
                .expect("no table to make");
            writer.finish()
        };
        // SAFETY: every pointer handed over points at a live value of its type that outlives the
        // call, and `held` outlives the borrow read of it.
        unsafe {
            let mut owned = z_owned_bytes_t::null_value();
            let stored = crate::bytes::store_owned_bytes(&mut owned, Ok(whole()));
            assert_eq!(stored, crate::result::Z_OK);
            let mut moved = z_moved_bytes_t { _this: owned };
            let sent = take_moved_bytes(&mut moved).expect("nothing to join");
            let sent = sent.expect("an owned payload is taken");
            assert_eq!(sent.as_slice(), b"whole");

            let held = whole();
            let mut lent = z_moved_bytes_t {
                _this: z_owned_bytes_t::borrowed(&held),
            };
            let sent = take_moved_bytes(&mut lent).expect("nothing to join");
            let sent = sent.expect("a borrow is read");
            assert_eq!(sent.as_slice(), b"whole");
        }
    }

    /// A moved payload of the caller's own is let go when what read it is dropped, and not
    /// before: the release its constructor was handed runs then, once. A borrow is its marshal's
    /// and is let go with it. Turned red by a drop that leaves an owned payload's storage held, or
    /// that lets a borrowed one go.
    #[test]
    fn a_moved_payload_is_let_go_when_its_reader_is_dropped() {
        use crate::abi::{z_moved_bytes_t, z_owned_bytes_t};
        use crate::bytes::{take_moved_bytes, ByteBuf, Release};
        use core::ffi::c_void;
        use core::sync::atomic::{AtomicUsize, Ordering};

        unsafe extern "C" fn count(_data: *mut c_void, context: *mut c_void) {
            (*(context as *const AtomicUsize)).fetch_add(1, Ordering::SeqCst);
        }

        let mut bytes = *b"held";
        let released = AtomicUsize::new(0);
        let context = &released as *const AtomicUsize as *mut c_void;
        // SAFETY: `bytes` and `released` outlive every payload made over them, and every pointer
        // handed over is null or points at a live value of its type.
        unsafe {
            let mut owned = z_owned_bytes_t::null_value();
            let made = crate::platform::z_bytes_from_buf(
                &mut owned,
                bytes.as_mut_ptr(),
                bytes.len(),
                Some(count),
                context,
            );
            assert_eq!(made, crate::result::Z_OK);
            let mut moved = z_moved_bytes_t { _this: owned };
            let taken = take_moved_bytes(&mut moved).expect("nothing to join");
            assert!(taken.is_some(), "an owned payload is taken");
            assert_eq!(released.load(Ordering::SeqCst), 0, "held while it is read");
            drop(taken);
            assert_eq!(
                released.load(Ordering::SeqCst),
                1,
                "let go once, when dropped"
            );

            // One pointer for the bytes and their release: a second borrow would end the first.
            let at = bytes.as_mut_ptr();
            let held = ByteBuf::aliased(
                at.cast_const(),
                bytes.len(),
                Release::new(Some(count), at.cast(), context),
            )
            .expect("room for the record of the bytes");
            let mut lent = z_moved_bytes_t {
                _this: z_owned_bytes_t::borrowed(&held),
            };
            let taken = take_moved_bytes(&mut lent).expect("nothing to join");
            assert!(taken.is_some(), "a borrow is read");
            drop(taken);
            assert_eq!(
                released.load(Ordering::SeqCst),
                1,
                "a borrow is its marshal's"
            );
            drop(held);
            assert_eq!(released.load(Ordering::SeqCst), 2);
        }
    }

    /// The one QoS reader and the one body that lays it carry every field it reads into the
    /// options sent. Turned red by a field dropped between the reader and the options.
    #[test]
    fn the_stated_qos_reach_the_options_sent() {
        use super::{
            put_options, PicoLevels, QosLevels, Z_RELIABILITY_BEST_EFFORT, Z_RELIABILITY_RELIABLE,
        };
        use wz_session_core::reliability::Reliability;
        let destination = crate::locality::default_locality!("local-subscriber");
        let mut sent = put_options();
        QosLevels::stated(
            2,
            crate::qos::Z_CONGESTION_CONTROL_BLOCK,
            true,
            Z_RELIABILITY_BEST_EFFORT,
            destination,
        )
        .expect("named levels")
        .apply(&mut sent);
        assert_eq!(sent.reliability, Reliability::BestEffort);
        assert_eq!(sent.qos.map(|qos| qos.is_express()), Some(true));
        assert_eq!(sent.allowed_destination, destination);
        let mut other = put_options();
        QosLevels::stated(
            6,
            crate::qos::Z_CONGESTION_CONTROL_BLOCK,
            true,
            Z_RELIABILITY_RELIABLE,
            destination,
        )
        .expect("named levels")
        .apply(&mut other);
        assert_ne!(other.qos, sent.qos, "the priority is read");
        assert_eq!(other.reliability, Reliability::Reliable);
    }

    /// A publisher's put whose options carry nothing, NULL ones and default ones alike, is sent from
    /// what its publisher was declared with, no options made for it; one whose options carry a
    /// timestamp is sent with it. Turned red by a stamp `SendParts::carry` does not read, or by
    /// one it reads where the options state none.
    #[test]
    fn put_options_that_carry_nothing_are_not_sent() {
        // SAFETY: each pointer handed over is null or points at a live value of its type, which
        // outlives the call.
        unsafe {
            let parts = SendParts::of(core::ptr::null(), &PUBLISHER_PUT_SEND);
            assert!(!parts.carry(), "NULL options carry nothing");
            let mut options = core::mem::zeroed::<z_publisher_put_options_t>();
            z_publisher_put_options_default(&mut options);
            let parts = parts_of(&options, &PUBLISHER_PUT_SEND);
            assert!(!parts.carry(), "default options carry nothing");
            let mut ts = stamp(42);
            options.timestamp = &mut ts;
            let parts = parts_of(&options, &PUBLISHER_PUT_SEND);
            assert!(parts.carry(), "a timestamp is carried");
            let carried = parts.options(SampleKind::Put, parts.levels().expect("named levels"));
            assert_eq!(carried.timestamp.as_ref().map(|ts| ts.time), Some(42));
        }
    }

    /// A publisher's put is asked of the plan at its door where its options are NULL or as the
    /// defaults leave them, and each member set in them, whatever it holds, hands it on; a delete
    /// is no put. Turned red by a member `WriteOf::is_payload_alone` does not read.
    #[test]
    fn a_put_is_of_its_payload_alone_until_its_options_name_something() {
        let set = |put: &dyn Fn(&mut z_publisher_put_options_t)| {
            // SAFETY: zeroed options are a value of the type, and the defaults are written over them.
            let mut options = unsafe { core::mem::zeroed::<z_publisher_put_options_t>() };
            // SAFETY: a live place of this frame.
            unsafe { z_publisher_put_options_default(&mut options) };
            put(&mut options);
            // SAFETY: live options of the row's type; what their members name is not read.
            unsafe { WriteOf::publisher_put(&options).is_payload_alone() }
        };
        assert!(set(&|_| ()), "the defaults");
        assert!(!set(
            &|options| options.encoding = NonNull::dangling().as_ptr()
        ));
        assert!(!set(
            &|options| options.attachment = NonNull::dangling().as_ptr()
        ));
        assert!(!set(
            &|options| options.timestamp = NonNull::dangling().as_ptr()
        ));
        #[cfg(feature = "unstable-api")]
        assert!(!set(
            &|options| options.source_info = NonNull::dangling().as_ptr()
        ));
        // SAFETY: NULL options.
        unsafe {
            assert!(WriteOf::publisher_put(core::ptr::null()).is_payload_alone());
            assert!(!WriteOf::publisher_delete(core::ptr::null()).is_payload_alone());
        }
    }

    /// Both put rows fold their options through one body: a moved attachment and a timestamp are
    /// carried into the options a session's put and a publisher's put are sent with, the QoS a
    /// session's put states beside them is kept, and the caller's moved bytes are spent.
    #[test]
    fn both_put_doors_carry_a_moved_attachment_and_spend_it() {
        let mut ts = stamp(42);
        // SAFETY: each pointer handed over is null or points at a live value of its type, which
        // outlives the call.
        unsafe {
            let mut attachment = moved(b"session");
            let mut put = core::mem::zeroed::<z_put_options_t>();
            z_put_options_default(&mut put);
            put.attachment = &mut attachment;
            put.timestamp = &mut ts;
            put.is_express = true;
            let parts = parts_of(&put, &PUT_SEND);
            let carried = parts.options(SampleKind::Put, parts.levels().expect("named levels"));
            assert_eq!(carried.attachment, Some(&b"session"[..]));
            assert_eq!(carried.timestamp.as_ref().map(|ts| ts.time), Some(42));
            assert_eq!(
                carried.qos.map(|qos| qos.is_express()),
                Some(true),
                "the QoS beside the carried values is kept"
            );
            assert!(attachment._this.handle.is_null(), "the attachment is spent");

            let mut attachment = moved(b"publisher");
            let mut options = core::mem::zeroed::<z_publisher_put_options_t>();
            z_publisher_put_options_default(&mut options);
            options.attachment = &mut attachment;
            let parts = parts_of(&options, &PUBLISHER_PUT_SEND);
            assert!(parts.carry(), "an attachment is carried");
            let carried = parts.options(SampleKind::Put, parts.levels().expect("named levels"));
            assert_eq!(carried.attachment, Some(&b"publisher"[..]));
            assert!(carried.timestamp.is_none());
            assert!(attachment._this.handle.is_null(), "the attachment is spent");
        }
    }

    /// What the options moved in is let go when the parts are dropped, once, and not while the
    /// options that borrow it are sent. Turned red by a drop of the parts that leaves the moved
    /// attachment held.
    #[test]
    fn a_writes_parts_let_their_moved_attachment_go_when_dropped() {
        use core::ffi::c_void;
        use core::sync::atomic::{AtomicUsize, Ordering};

        unsafe extern "C" fn count(_data: *mut c_void, context: *mut c_void) {
            (*(context as *const AtomicUsize)).fetch_add(1, Ordering::SeqCst);
        }

        let mut bytes = *b"held";
        let released = AtomicUsize::new(0);
        let context = &released as *const AtomicUsize as *mut c_void;
        // SAFETY: `bytes` and `released` outlive the payload made over them, and every pointer
        // handed over is null or points at a live value of its type.
        unsafe {
            let mut owned = z_owned_bytes_t::null_value();
            let made = crate::platform::z_bytes_from_buf(
                &mut owned,
                bytes.as_mut_ptr(),
                bytes.len(),
                Some(count),
                context,
            );
            assert_eq!(made, crate::result::Z_OK);
            let mut attachment = z_moved_bytes_t { _this: owned };
            let mut options = core::mem::zeroed::<z_publisher_put_options_t>();
            z_publisher_put_options_default(&mut options);
            options.attachment = &mut attachment;
            let parts = parts_of(&options, &PUBLISHER_PUT_SEND);
            assert!(parts.carry(), "an attachment is carried");
            let opts = parts.options(SampleKind::Put, parts.levels().expect("named levels"));
            assert_eq!(opts.attachment, Some(&b"held"[..]));
            drop(opts);
            assert_eq!(
                released.load(Ordering::SeqCst),
                0,
                "held while the put runs"
            );
            drop(parts);
            assert_eq!(
                released.load(Ordering::SeqCst),
                1,
                "let go once, with the parts"
            );
        }
    }

    /// With the unstable API a put's source info option is carried into the options it is sent
    /// with, and pico's all-zero value is carried as none.
    #[cfg(feature = "unstable-api")]
    #[test]
    fn a_source_info_option_is_carried_with_the_unstable_api() {
        use super::z_source_info_t;
        let mut info = z_source_info_t {
            _source_id: crate::entity::z_entity_global_id_t {
                zid: crate::zid::z_id_t {
                    id: [0xa1; crate::zid::Z_ID_SIZE],
                },
                eid: 0x5150,
            },
            _source_sn: 9001,
        };
        // SAFETY: each pointer handed over points at a live value of its type, which outlives
        // the call.
        unsafe {
            let mut options = core::mem::zeroed::<z_publisher_put_options_t>();
            z_publisher_put_options_default(&mut options);
            options.source_info = &mut info;
            let parts = parts_of(&options, &PUBLISHER_PUT_SEND);
            assert!(parts.carry(), "a source info is carried");
            let carried = parts.options(SampleKind::Put, parts.levels().expect("named levels"));
            let source = carried.source_info.as_ref().expect("the source info");
            assert_eq!(
                (source.zid(), source.eid(), source.sn()),
                (&[0xa1; 16][..], 0x5150, 9001)
            );
            let mut unset = z_source_info_t::empty();
            options.source_info = &mut unset;
            let parts = parts_of(&options, &PUBLISHER_PUT_SEND);
            assert!(!parts.carry(), "pico's null source info is no source info");
        }
    }

    /// Without the unstable API the option structs have no source info field, and the options
    /// a session's put and delete are sent with carry none.
    #[cfg(not(feature = "unstable-api"))]
    #[test]
    fn without_the_unstable_api_no_put_or_delete_carries_a_source_info() {
        // SAFETY: each pointer handed over is null or points at a live value of its type, which
        // outlives the call.
        unsafe {
            let mut put = core::mem::zeroed::<z_put_options_t>();
            z_put_options_default(&mut put);
            let parts = parts_of(&put, &PUT_SEND);
            let stated = parts.options(SampleKind::Put, parts.levels().expect("named levels"));
            assert!(stated.source_info.is_none());
            let parts = SendParts::of(core::ptr::null(), &PUT_SEND);
            let stated = parts.options(SampleKind::Put, parts.levels().expect("named levels"));
            assert!(stated.source_info.is_none());
            let mut delete = core::mem::zeroed::<z_delete_options_t>();
            z_delete_options_default(&mut delete);
            let parts = parts_of(&delete, &DELETE_SEND);
            let stated = parts.options(SampleKind::Put, parts.levels().expect("named levels"));
            assert!(stated.source_info.is_none());
        }
    }

    /// A session's delete is sent as a put of the Del kind, its options read by the one body: the
    /// timestamp it states and its QoS reach the options sent, and it carries no attachment and no
    /// encoding. Turned red by the timestamp left unread or a QoS field dropped.
    #[test]
    fn a_session_delete_carries_what_it_states() {
        let mut ts = stamp(42);
        // SAFETY: each pointer handed over is null or points at a live value of its type, which
        // outlives the call.
        unsafe {
            let mut del = core::mem::zeroed::<z_delete_options_t>();
            z_delete_options_default(&mut del);
            del.timestamp = &mut ts;
            del.is_express = true;
            let parts = parts_of(&del, &DELETE_SEND);
            let sent = parts.options(SampleKind::Del, parts.levels().expect("named levels"));
            assert_eq!(sent.kind, SampleKind::Del, "the options name the kind");
            assert_eq!(sent.timestamp.as_ref().map(|ts| ts.time), Some(42));
            assert_eq!(sent.qos.map(|qos| qos.is_express()), Some(true));
            assert!(sent.attachment.is_none());
            assert!(sent.encoding.is_none());
            let parts = SendParts::of(core::ptr::null(), &DELETE_SEND);
            let bare = parts.options(SampleKind::Del, parts.levels().expect("named levels"));
            assert!(bare.timestamp.is_none());
        }
    }

    /// A publisher's delete carries its timestamp through the one body; the publisher's own QoS is
    /// laid over it when it sends. Turned red by the timestamp left unread.
    #[test]
    fn a_publisher_delete_carries_its_timestamp() {
        let mut ts = stamp(77);
        // SAFETY: each pointer handed over is null or points at a live value of its type, which
        // outlives the call.
        unsafe {
            let mut options = core::mem::zeroed::<z_publisher_delete_options_t>();
            z_publisher_delete_options_default(&mut options);
            options.timestamp = &mut ts;
            let parts = parts_of(&options, &PUBLISHER_DELETE_SEND);
            assert!(parts.carry(), "a timestamp is carried");
            let sent = parts.options(SampleKind::Put, parts.levels().expect("named levels"));
            assert_eq!(sent.timestamp.as_ref().map(|ts| ts.time), Some(77));
            assert!(sent.attachment.is_none());
            assert!(sent.qos.is_none(), "the publisher lays its own");
        }
    }
}

// --- z_put -----------------------------------------------------------------

/// pico `z_put_options_t` (`api/types.h:386-400`), mirrored field for field so
/// rustc computes the layout from the SAME list the generated header declares.
///
/// R311y559 — this type did not exist and `z_put`'s options parameter was
/// `*const c_void`, IGNORED. A pico program that set an encoding, a priority,
/// an attachment or a timestamp on its session put had every one of them
/// silently dropped; the sibling `z_publisher_put_options_t` had been read for
/// rounds, so the two paths disagreed on the same wire fields depending on
/// which entry point the program used.
///
/// The tail is FEATURE-CONDITIONAL in pico's header and these arms follow the
/// GENERATED `config.h` the drop-in's programs compile against:
/// `allowed_destination` is ABSENT (`Z_FEATURE_LOCAL_SUBSCRIBER` is 0), and the
/// `reliability` / `source_info` pair is present exactly when the build has
/// `unstable-api` (`Z_FEATURE_UNSTABLE_API` defined, as in the reference build;
/// undefined in upstream's default). Reading that off the cmake command line
/// instead of the generated header is the R311y466 trap.
#[repr(C)]
pub struct z_put_options_t {
    pub encoding: *mut c_void,
    pub congestion_control: crate::qos::z_congestion_control_t,
    pub priority: crate::qos::z_priority_t,
    pub timestamp: *mut z_timestamp_t,
    pub is_express: bool,
    pub attachment: *mut z_moved_bytes_t,
    #[cfg(feature = "locality-options-sub")]
    pub allowed_destination: crate::locality::z_locality_t,
    #[cfg(feature = "unstable-api")]
    pub reliability: z_reliability_t,
    #[cfg(feature = "unstable-api")]
    pub source_info: *mut z_source_info_t,
}

/// Where `z_put_options_t` holds the levels a session's put states, read by [`PUT_SEND`] and
/// defaulted by [`PUT_DEFAULTS`].
const PUT_LEVELS: LevelFacts = LevelFacts {
    priority: field_at!(z_put_options_t, priority: crate::qos::z_priority_t),
    congestion_control: field_at!(
        z_put_options_t,
        congestion_control: crate::qos::z_congestion_control_t
    ),
    #[cfg(feature = "unstable-api")]
    reliability: field_at!(z_put_options_t, reliability: z_reliability_t),
    #[cfg(feature = "locality-options-sub")]
    destination: field_at!(z_put_options_t, allowed_destination: crate::locality::z_locality_t),
};

/// What `z_put_options_t` sends beside a session's put ([`SendFacts`]).
static PUT_SEND: SendFacts = SendFacts {
    encoding: Some(field_at!(z_put_options_t, encoding: *mut c_void)),
    attachment: Some(field_at!(z_put_options_t, attachment: *mut z_moved_bytes_t)),
    timestamp: Some(field_at!(z_put_options_t, timestamp: *mut z_timestamp_t)),
    #[cfg(feature = "unstable-api")]
    source_info: Some(field_at!(z_put_options_t, source_info: *mut z_source_info_t)),
    #[cfg(not(feature = "unstable-api"))]
    source_info: None,
    is_express: Some(field_at!(z_put_options_t, is_express: bool)),
    levels: Some(PUT_LEVELS),
};

/// pico `z_delete_options_t` (`api/types.h:413-425`).
///
/// No encoding and no attachment: a Del body carries neither, and upstream's
/// struct reflects that.
#[repr(C)]
pub struct z_delete_options_t {
    pub congestion_control: crate::qos::z_congestion_control_t,
    pub priority: crate::qos::z_priority_t,
    pub is_express: bool,
    pub timestamp: *mut z_timestamp_t,
    #[cfg(feature = "locality-options-sub")]
    pub allowed_destination: crate::locality::z_locality_t,
    #[cfg(feature = "unstable-api")]
    pub reliability: z_reliability_t,
    #[cfg(feature = "unstable-api")]
    pub source_info: *mut z_source_info_t,
}

/// Where `z_delete_options_t` holds the levels a session's delete states, read by
/// [`DELETE_SEND`] and defaulted by [`DELETE_DEFAULTS`].
const DELETE_LEVELS: LevelFacts = LevelFacts {
    priority: field_at!(z_delete_options_t, priority: crate::qos::z_priority_t),
    congestion_control: field_at!(
        z_delete_options_t,
        congestion_control: crate::qos::z_congestion_control_t
    ),
    #[cfg(feature = "unstable-api")]
    reliability: field_at!(z_delete_options_t, reliability: z_reliability_t),
    #[cfg(feature = "locality-options-sub")]
    destination: field_at!(z_delete_options_t, allowed_destination: crate::locality::z_locality_t),
};

/// What `z_delete_options_t` sends beside a session's delete ([`SendFacts`]): a Del body has no
/// encoding and no attachment.
static DELETE_SEND: SendFacts = SendFacts {
    encoding: None,
    attachment: None,
    timestamp: Some(field_at!(z_delete_options_t, timestamp: *mut z_timestamp_t)),
    #[cfg(feature = "unstable-api")]
    source_info: Some(field_at!(z_delete_options_t, source_info: *mut z_source_info_t)),
    #[cfg(not(feature = "unstable-api"))]
    source_info: None,
    is_express: Some(field_at!(z_delete_options_t, is_express: bool)),
    levels: Some(DELETE_LEVELS),
};

/// pico `z_publisher_delete_options_t` (`api/types.h:454-459`).
#[repr(C)]
pub struct z_publisher_delete_options_t {
    pub timestamp: *mut z_timestamp_t,
    #[cfg(feature = "unstable-api")]
    pub source_info: *mut z_source_info_t,
}

/// What `z_publisher_delete_options_t` sends beside a publisher's delete ([`SendFacts`]): its
/// stamps, with the levels the publisher was declared with.
static PUBLISHER_DELETE_SEND: SendFacts = SendFacts {
    encoding: None,
    attachment: None,
    timestamp: Some(field_at!(z_publisher_delete_options_t, timestamp: *mut z_timestamp_t)),
    #[cfg(feature = "unstable-api")]
    source_info: Some(field_at!(
        z_publisher_delete_options_t,
        source_info: *mut z_source_info_t
    )),
    #[cfg(not(feature = "unstable-api"))]
    source_info: None,
    is_express: None,
    levels: None,
};

/// The levels a session's write and a publisher hold at pico's defaults, each where `$options`
/// holds it: `Z_PRIORITY_DEFAULT`, the push side's `Z_CONGESTION_CONTROL_DROP` and, where the
/// fields exist, `Z_RELIABILITY_RELIABLE` and `Z_LOCALITY_ANY`
/// (`vendor/zenoh-pico/src/api/api.c` @ `void z_put_options_default(z_put_options_t *options) {`).
macro_rules! default_levels {
    ($options:ty) => {
        [
            preset!($options, priority: crate::qos::z_priority_t = crate::qos::Z_PRIORITY_DEFAULT),
            preset!(
                $options,
                congestion_control: crate::qos::z_congestion_control_t =
                    crate::qos::Z_CONGESTION_CONTROL_DROP
            ),
            #[cfg(feature = "unstable-api")]
            preset!($options, reliability: z_reliability_t = Z_RELIABILITY_RELIABLE),
            #[cfg(feature = "locality-options-sub")]
            preset!(
                $options,
                allowed_destination: crate::locality::z_locality_t = crate::locality::Z_LOCALITY_ANY
            ),
        ]
    };
}

/// The defaults [`z_put_options_default`] writes: pico's levels, where [`PUT_SEND`] reads
/// them, over a null encoding, stamps and attachment.
const PUT_DEFAULTS: Defaults = defaults!(z_put_options_t, &PUT_LEVELS.defaults());

/// The defaults [`z_delete_options_default`] writes: pico's levels, where [`DELETE_SEND`]
/// reads them, over null stamps.
const DELETE_DEFAULTS: Defaults = defaults!(z_delete_options_t, &DELETE_LEVELS.defaults());

/// The defaults [`z_publisher_delete_options_default`] writes: null stamps.
const PUBLISHER_DELETE_DEFAULTS: Defaults = defaults!(z_publisher_delete_options_t);

/// Fill default put options (pico `z_put_options_default`).
///
/// # Safety
/// `options` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_put_options_default(options: *mut z_put_options_t) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), PUT_DEFAULTS) };
}

/// Fill default delete options (pico `z_delete_options_default`).
///
/// # Safety
/// `options` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_delete_options_default(options: *mut z_delete_options_t) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), DELETE_DEFAULTS) };
}

/// Fill default publisher-delete options (pico
/// `z_publisher_delete_options_default`).
///
/// # Safety
/// `options` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_publisher_delete_options_default(
    options: *mut z_publisher_delete_options_t,
) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), PUBLISHER_DELETE_DEFAULTS) };
}

/// pico `z_reliability_t`, as wide as the target's C ABI makes it (`crate::c_enum`).
pub type z_reliability_t = crate::c_enum::PicoEnum;
/// pico `Z_RELIABILITY_RELIABLE`, its `Z_RELIABILITY_DEFAULT`.
pub const Z_RELIABILITY_RELIABLE: z_reliability_t = 0;
/// pico `Z_RELIABILITY_BEST_EFFORT`.
pub const Z_RELIABILITY_BEST_EFFORT: z_reliability_t = 1;

/// The timestamp at `ptr` lent where it lies, its id the whole sixteen bytes: `None` for null and
/// for a value pico holds unset.
///
/// # Safety
/// `ptr` must be null or point at a valid `z_timestamp_t` that outlives what is answered.
unsafe fn timestamp_parts_of<'a>(ptr: *const z_timestamp_t) -> Option<TimestampParts<'a>> {
    // SAFETY: the caller's.
    let ts = unsafe { ptr.as_ref() }.filter(|ts| ts.valid)?;
    Some(TimestampParts {
        time: ts.time,
        zid: &ts.id.id,
    })
}

/// The owned form of a lent timestamp.
fn hint_of(stamp: TimestampParts<'_>) -> Option<wz_session_core::sample::TimestampHint> {
    // The wire form strips trailing zeros; the codec re-pads. Sixteen bytes are always an id.
    wz_session_core::sample::TimestampHint::new(stamp.time, stamp.zid)
}

/// Read a caller-supplied `z_source_info_t*` option field as a source info of wz's own. The inverse
/// of [`source_info_at`], which projects the receive direction.
///
/// A NULL pointer and a value [`z_source_info_t::checked`] rejects both read as `None`, matching
/// how pico's own getters treat an unchecked info. Anything else is carried: the zid is the fixed
/// 16-byte array with its zero tail intact.
///
/// # Safety
/// `ptr` must be null or point at a valid `z_source_info_t`.
// Out of line: a put, a reply and a get each read their options' by this one body.
#[inline(never)]
pub(crate) unsafe fn source_info_hint_of(
    ptr: *const z_source_info_t,
) -> Option<wz_session_core::sample::SourceInfo> {
    // SAFETY: the caller's.
    let info = unsafe { ptr.as_ref() }.and_then(z_source_info_t::checked)?;
    Some(wz_session_core::sample::SourceInfo::of_padded(
        &info._source_id.zid.id,
        info._source_id.eid,
        info._source_sn,
    ))
}

/// What a write door hands its family's body ([`write_family`]): the kind
/// of sample it writes, its options as they came, and the row of [`SendFacts`] they are read by.
#[derive(Clone, Copy)]
pub(crate) struct WriteOf {
    pub(crate) kind: SampleKind,
    pub(crate) options: *const c_void,
    facts: &'static SendFacts,
    /// Whether the door asked the publisher's plan for this write and found none that stands.
    asked: bool,
}

impl WriteOf {
    /// `z_put`'s, whose options carry an encoding and an attachment besides the stamps and QoS.
    pub(crate) fn put(options: *const z_put_options_t) -> Self {
        Self {
            kind: SampleKind::Put,
            options: options.cast(),
            facts: &PUT_SEND,
            asked: false,
        }
    }

    /// `z_delete`'s, whose Del body has no payload field.
    pub(crate) fn delete(options: *const z_delete_options_t) -> Self {
        Self {
            kind: SampleKind::Del,
            options: options.cast(),
            facts: &DELETE_SEND,
            asked: false,
        }
    }

    /// `z_publisher_put`'s.
    pub(crate) fn publisher_put(options: *const z_publisher_put_options_t) -> Self {
        Self {
            kind: SampleKind::Put,
            options: options.cast(),
            facts: &PUBLISHER_PUT_SEND,
            asked: false,
        }
    }

    /// `z_publisher_delete`'s, which sends no payload.
    pub(crate) fn publisher_delete(options: *const z_publisher_delete_options_t) -> Self {
        Self {
            kind: SampleKind::Del,
            options: options.cast(),
            facts: &PUBLISHER_DELETE_SEND,
            asked: false,
        }
    }

    /// Whether it is a put of its payload alone: its options NULL, or each member they have to move in
    /// or point at null, as a program's defaults leave them.
    ///
    /// # Safety
    /// The options are null or a live struct of the type the row was written for.
    #[inline(always)]
    unsafe fn is_payload_alone(&self) -> bool {
        // SAFETY: the caller's.
        let none = |offset| unsafe { pointer_at(self.options, offset) }.is_null();
        let facts = self.facts;
        // Every member read, and one branch taken on them all.
        self.kind == SampleKind::Put
            && (self.options.is_null()
                || none(facts.encoding)
                    & none(facts.attachment)
                    & none(facts.timestamp)
                    & none(facts.source_info))
    }

    /// `ze_advanced_publisher_put`'s, whose options embed a publisher put's.
    #[cfg(feature = "advanced")]
    pub(crate) fn advanced_put(
        options: *const crate::advanced::ze_advanced_publisher_put_options_t,
    ) -> Self {
        Self {
            kind: SampleKind::Put,
            options: options.cast(),
            facts: &ADVANCED_PUT_SEND,
            asked: false,
        }
    }

    /// `ze_advanced_publisher_delete`'s, which sends no payload.
    #[cfg(feature = "advanced")]
    pub(crate) fn advanced_delete(
        options: *const crate::advanced::ze_advanced_publisher_delete_options_t,
    ) -> Self {
        Self {
            kind: SampleKind::Del,
            options: options.cast(),
            facts: &ADVANCED_DELETE_SEND,
            asked: false,
        }
    }
}

/// Where a write is made ([`write_family`]): on a session's key, on the set of links its door
/// admitted, through a declared publisher, which writes on its own key with the QoS it was
/// declared with, or through an advanced publisher, whose block stamps and keeps what its
/// publisher writes.
#[derive(Clone, Copy)]
pub(crate) enum WriteSource {
    /// A session and the key it writes on.
    Session {
        zs: *const z_loaned_session_t,
        keyexpr: *const z_loaned_keyexpr_t,
        links: DoorLinks,
    },
    /// An advanced publisher: zenoh-pico's advanced put is its plain put with its cache handed in
    /// (`vendor/zenoh-pico/src/api/advanced_publisher.c` @ `return _z_publisher_put_impl(`).
    #[cfg(feature = "advanced")]
    Advanced(*const crate::advanced::ze_loaned_advanced_publisher_t),
}

impl WriteSource {
    /// A session's write on `keyexpr`, on every link.
    pub(crate) const fn session(
        zs: *const z_loaned_session_t,
        keyexpr: *const z_loaned_keyexpr_t,
    ) -> Self {
        Self::Session {
            zs,
            keyexpr,
            links: DoorLinks::NONE,
        }
    }
}

/// Write a put or a delete: the one body of the write doors of a session and of an advanced
/// publisher (`z_put`, `z_delete` and their zext forms), out of line so that each
/// export is its arguments and a jump; a publisher's is [`publisher_write`]. What the call moved in is spent first, whatever the source:
/// the options' moved values, then a put's payload, so every refusal after them has spent all
/// three, as pico's doors drop them whatever `_z_write` answered. A set of links or a retry the
/// door's admission refused is answered next, before the source is read, and nothing is sent; then
/// the write is sent from its source ([`send_on_session`]). Options stating a
/// level its enum does not name refuse the write, `Z_EINVAL`, before anything is admitted or sent.
///
/// `retry` is what a zext door stated (`DoorRetry::NONE` for none) and `stated` what a door of
/// `crate::publication` states beside the options (`None` for an upstream door, which states
/// nothing): a write with neither options nor statements reads neither.
///
/// # Safety
/// The source's pointers must be null or live loans; `payload` and the options as their door
/// requires them, `payload` read only for a put.
#[inline(never)]
pub(crate) unsafe fn write_family(
    source: WriteSource,
    payload: *mut z_moved_bytes_t,
    write: WriteOf,
    retry: DoorRetry,
    stated: Option<&WriteStatements>,
) -> ZResult {
    #[cfg(test)]
    send_rows::hand(write.facts);
    crate::ffi::guard_val(|| {
        // The options' moved values are taken first and what they came to held, so the payload is
        // taken after them whatever that was.
        let parts = SendParts::of(write.options, write.facts);
        let taken = if write.kind == SampleKind::Put {
            crate::bytes::take_moved_bytes(payload)
        } else {
            Ok(None)
        };
        if let Err(no_room) = parts.sent_attachment() {
            return crate::bytes::no_room_code(no_room);
        }
        // A put of no payload is one of no bytes, as zenoh-pico's is.
        let buf = match taken {
            Ok(buf) => buf,
            Err(no_room) => return crate::bytes::no_room_code(no_room),
        };
        let payload = buf.as_ref().and_then(ByteBuf::flat).unwrap_or_default();
        // The levels the options state, read once: a value an enum field does not name refuses the
        // write before anything is admitted or sent.
        let levels = match parts.levels() {
            Ok(levels) => levels,
            Err(code) => return code,
        };
        let links = match source {
            WriteSource::Session { links, .. } => links,
            #[cfg(feature = "advanced")]
            WriteSource::Advanced(_) => DoorLinks::NONE,
        };
        let links = match links.admitted() {
            Ok(links) => links,
            Err(code) => return code,
        };
        #[cfg(not(feature = "switch-doors"))]
        let _ = links;
        let retry = match retry.admitted() {
            Ok(retry) => retry,
            Err(code) => return code,
        };
        match source {
            WriteSource::Session { zs, keyexpr, .. } => {
                let mut opts = parts.options(write.kind, levels);
                #[cfg(feature = "switch-doors")]
                {
                    opts.links = links;
                }
                send_on_session(zs, keyexpr, payload, &mut opts, retry, stated)
            }
            // The block sends with the options it stamps, carrying what the parts moved in.
            #[cfg(feature = "advanced")]
            WriteSource::Advanced(advanced) => crate::advanced_block::send_on_advanced(
                advanced,
                write.kind,
                payload,
                wz_ext_pubsub::advanced_publisher::AdvancedPutOptions::lent(
                    parts.encoding.as_ref().map(OwnedEncoding::view),
                    parts.sent_attachment().ok().flatten(),
                    parts.timestamp().as_ref(),
                ),
            ),
        }
    })
}

/// A payload a put moves in, let go of once whatever the put answered, as pico's doors drop it; its
/// bytes are read where the program holds them until then.
struct Spent(*mut z_moved_bytes_t);

impl Drop for Spent {
    #[inline(always)]
    fn drop(&mut self) {
        // SAFETY: [`publisher_write`]'s caller's payload, let go of once, here, after every read of it.
        unsafe { crate::bytes::z_bytes_drop(self.0) }
    }
}

/// Write a put or a delete through the publisher at `publisher`: the one body of a publisher's write
/// doors (`z_publisher_put`, `z_publisher_delete` and their zext forms), [`write_family`]'s for a
/// session. The options' moved values are taken first; the payload is read where the program holds
/// it, in however many pieces, and all three are let go of once the write is answered, whatever that
/// is. `retry` and `stated` are as [`write_family`]'s. A publisher undeclared or dropped is
/// `Z_ERR_SESSION_CLOSED`, as pico's own put answers where it finds no open session by it, and a
/// null pointer `Z_ERR_NULL`. A retry the publisher's session does not let a publish state is
/// `ZEXT_ERR_POLICY_OFF`. What is refused of what the write states is answered next, a time of its
/// own among it where the publisher is not set to timestamp its writes and its session's
/// `entity-timestamp-opt-in` is on (`ZEXT_ERR_UNSUPPORTED`), and then the write is sent
/// ([`WriteFilter::publish_stated`]).
///
/// # Safety
/// `publisher` must be null or a live loaned publisher; `payload` and the options as their door
/// requires them, `payload` read only for a put.
#[inline(never)]
pub(crate) unsafe fn publisher_write(
    publisher: *const z_loaned_publisher_t,
    payload: *mut z_moved_bytes_t,
    write: WriteOf,
    retry: DoorRetry,
    stated: Option<&WriteStatements>,
) -> ZResult {
    #[cfg(test)]
    send_rows::hand(write.facts);
    crate::ffi::guard_val(|| {
        let parts = SendParts::of(write.options, write.facts);
        let is_put = write.kind == SampleKind::Put && !payload.is_null();
        let _spent = is_put.then(|| Spent(payload));
        if let Err(no_room) = parts.sent_attachment() {
            return crate::bytes::no_room_code(no_room);
        }
        // A put of no payload is one of no bytes, as a session's is ([`write_family`]).
        let held = match write.kind {
            SampleKind::Put => held_payload(payload),
            SampleKind::Del => None,
        };
        let payload = held.unwrap_or(&crate::bytes::NULL_PAYLOAD);
        let retry = match retry.admitted() {
            Ok(retry) => retry,
            Err(code) => return code,
        };
        let Some(handle) = filtered_at(publisher.cast()) else {
            return crate::abi::vacant_code(publisher, Z_ERR_SESSION_CLOSED);
        };
        let Some(handle) = handle.reach() else {
            return Z_ERR_SESSION_CLOSED;
        };
        #[cfg(feature = "publish-retry")]
        if retry.is_some() && !handle.publisher.admits_retry(&handle.engine) {
            return crate::result::ZEXT_ERR_POLICY_OFF;
        }
        if let Some(stated) = stated {
            // A publisher's write is admitted by no session's policy (`crate::publication`).
            if let Err(code) = stated.admitted(parts.attaches(), None) {
                return code;
            }
            // A set of nodes is admitted by what the publisher kept as it was declared: its session's
            // policy, and that it is declared for no one node, whose writes go to that node alone.
            #[cfg(feature = "publication-targets")]
            if let Err(code) = stated.targets_admitted(
                || handle.publisher.admits_targets(&handle.engine),
                || handle.addressed(),
            ) {
                return code;
            }
        }
        // What the write brings after its key, in the one place it is read from; none for a put of
        // its payload alone.
        let beside = stated.and_then(WriteStatements::attachment);
        let mut brought = None;
        parts.bring(write.kind, beside, &mut brought);
        // A time the write states is taken of a publisher set to timestamp its writes, or by a
        // session that takes one of any publisher.
        let unasked = || {
            brought
                .as_ref()
                .is_some_and(|body| body.timestamp.is_some())
                && !handle.publisher.bits(&handle.engine).timestamps()
        };
        if let Err(refused) = handle.engine.admit_stamped_put(unasked) {
            return refused_code(FanoutError::NotHonoured(refused));
        }
        let mut publish = |payload: &ByteBuf| {
            handle.publisher.publish_stated(
                &handle.engine,
                payload,
                &mut brought,
                retry,
                stated,
                write.asked,
            )
        };
        // As a session's put, on the key the publisher was declared on.
        #[cfg(feature = "config-e2e")]
        if write.kind == SampleKind::Put {
            if let Some(judge) = handle.engine.sample_judge() {
                let bytes = match payload.joined(0, payload.len()) {
                    Ok(bytes) => bytes,
                    Err(no_room) => return crate::bytes::no_room_code(no_room),
                };
                let key = handle.publisher.keyexpr();
                return crate::config_e2e::put_protected(judge, key, &bytes, |frame| {
                    // SAFETY: the frame's bytes stand for the call, which keeps none of them.
                    publish(&unsafe { ByteBuf::lent(frame) })
                });
            }
        }
        publish(payload)
    })
}

/// What asking a publisher's plan for a put that states nothing came to ([`bare_put`]).
enum BarePut {
    /// Sent, with what the door answers.
    Sent(ZResult),
    /// Not sent: no plan stands for it, or none did as it was asked.
    NoPlan,
    /// Not asked as it is: a put with no payload, or one of a publisher whose writes carry more
    /// than their payload.
    NotBare,
}

/// A bare put of `payload` on the publisher at `publisher`, one that brings nothing of its own but
/// the levels `stated` lays over its publisher's, sent
/// from the plan a take of its filter kept (`SessionApi::publish_kept`), before the write is made
/// the family's ([`write_family`]) and in the door's own frame: the plan stands for every answer the
/// family's judgements give such a put. The payload is read where the program holds it and spent
/// once the put is answered; nothing is spent where none was sent.
///
/// # Safety
/// `publisher` is null or a live loan; `payload` as [`write_family`] requires a put's.
#[inline(always)]
unsafe fn bare_put(
    publisher: *const z_loaned_publisher_t,
    payload: *mut z_moved_bytes_t,
    stated: Option<&WriteStatements>,
) -> BarePut {
    // SAFETY: the caller's.
    let Some(held) = (unsafe { held_payload(payload) }) else {
        return BarePut::NotBare;
    };
    // SAFETY: the caller's.
    let sent = unsafe {
        on_plan(publisher, |engine, publisher, facts| {
            // What the publisher carries is read only once no plan of a put of a payload alone
            // stands: one of a publisher whose writes carry more never does.
            let word = || facts.word().load(Ordering::Relaxed);
            let sent = match (stated, held.flat()) {
                (None, Some(run)) => engine.publish_kept(publisher.id(), run, facts),
                (stated, _) => put_run(engine, publisher.id(), held, facts, stated),
            };
            Some(sent.ok_or_else(|| PublisherBits(word()).fills(SampleKind::Put)))
        })
    };
    match sent {
        Some(Ok(sent)) => {
            #[cfg(test)]
            send_rows::keep();
            // SAFETY: the caller's payload, let go of once: its bytes were read above and not
            // kept.
            unsafe { crate::bytes::z_bytes_drop(payload) };
            BarePut::Sent(written(FilteredPut::Sent(sent), stated))
        }
        Some(Err(true)) => BarePut::NotBare,
        Some(Err(false)) | None => BarePut::NoPlan,
    }
}

/// [`bare_put`]'s send of a payload of several pieces, each read where it lies, or of one `stated`
/// lays levels over or asks what became of.
// Out of line: the walk of the pieces and what a put asks are no part of the frame a put of one piece
// that states nothing goes through.
#[inline(never)]
fn put_run(
    engine: &crate::session::EngineHold,
    filter: wz_capi_port::FilterId,
    held: &ByteBuf,
    facts: &FilterFacts,
    stated: Option<&WriteStatements>,
) -> Option<Result<usize, FanoutError>> {
    let word = || facts.word().load(Ordering::Relaxed);
    let levels = stated.map_or(OwnLevels::NONE, |own| own.own_levels(word()));
    let own = KeptOwn::riding(levels);
    #[cfg(any(feature = "replay-cache", feature = "publication-fallback"))]
    let asks = stated.and_then(WriteStatements::asks);
    #[cfg(any(feature = "replay-cache", feature = "publication-fallback"))]
    let own = KeptOwn {
        asks: asks.as_ref(),
        ..own
    };
    let own = &own;
    ByteBuf::lend_run(Some(held), |run| {
        engine.publish_kept_own(filter, run, facts, own)
    })
}

/// A write through a publisher's door, `stated` what a door of `crate::publication` states beside
/// its options: a put of a payload alone, one that states no more than levels, is asked of the
/// publisher's plan first ([`bare_put`]), and any other write, or one no plan stands for, is
/// [`publisher_write`]'s.
///
/// # Safety
/// As [`publisher_write`]'s.
#[inline(always)]
pub(crate) unsafe fn publisher_door(
    publisher: *const z_loaned_publisher_t,
    payload: *mut z_moved_bytes_t,
    mut write: WriteOf,
    retry: DoorRetry,
    stated: Option<&WriteStatements>,
) -> ZResult {
    // SAFETY: the caller's.
    if unsafe { write.is_payload_alone() } && stated.is_none_or(WriteStatements::levels_alone) {
        match bare_put(publisher, payload, stated) {
            BarePut::Sent(answer) => return answer,
            BarePut::NoPlan => write.asked = true,
            BarePut::NotBare => {}
        }
    }
    publisher_write(publisher, payload, write, retry, stated)
}

/// The payload a put moves in, read where the program holds it; `None` for a null place or one that
/// holds none.
///
/// # Safety
/// `payload` is null or a live place of a payload, which nothing else reads or takes for `'a`.
#[inline(always)]
unsafe fn held_payload<'a>(payload: *mut z_moved_bytes_t) -> Option<&'a ByteBuf> {
    if payload.is_null() {
        return None;
    }
    // SAFETY: the caller's.
    unsafe { crate::bytes::bytes_ref(core::ptr::addr_of!((*payload)._this).cast()) }
}

/// What `send` answers for a write of the publisher at `publisher` from the plan a take of its
/// filter kept, handed the publisher's engine, the publisher and its row's facts; `None`, with
/// `send` not asked, for a publisher whose session is gone or protects its samples, which the
/// general path answers. A plan stands
/// only for a put no door judgement would turn from the plain way: a session closed or not
/// started keeps none (the take keeps one only of an open, started session, and the engine reads
/// none once its close began), and a publisher's writes come to carry more than its row's facts
/// only by a change that states the row's plain way again as one of such writes
/// (`WriteFilter::follow_plain`), which forgets every plan.
///
/// # Safety
/// `publisher` is null or a live loan.
#[inline(always)]
unsafe fn on_plan<R>(
    publisher: *const z_loaned_publisher_t,
    send: impl FnOnce(&crate::session::EngineHold, &WriteFilter, &FilterFacts) -> Option<R>,
) -> Option<R> {
    // SAFETY: the caller's.
    let handle = unsafe { filtered_at(publisher.cast()) }?.reach()?;
    // A put a sample judge protects is sent as the judge frames it, never from a plan.
    #[cfg(feature = "config-e2e")]
    if handle.engine.sample_judge().is_some() {
        return None;
    }
    let facts = handle.publisher.facts(&handle.engine)?;
    send(&handle.engine, handle.publisher, facts)
}

/// Send a write on a session's key, [`write_family`]'s for a session. The text the key holds is
/// sent as it is held, as zenoh-pico sends it: its form was judged where the key was made, and is
/// the caller's to answer for in an unchecked view. The key is read where it lies and named as its
/// declaration names it on this session ([`wire_key_of`]), which is the reason `z_declare_keyexpr` exists: pico's `_z_write` reads
/// the same discriminant off its `_z_declared_keyexpr_t`. Each face resolves the literal from its
/// own outbound mapping table, so this is right for a face that joined after the declaration and
/// got it by replay.
///
/// # Safety
/// `zs` and `keyexpr` must be null or live loans.
#[inline(always)]
unsafe fn send_on_session<'a>(
    zs: *const z_loaned_session_t,
    keyexpr: *const z_loaned_keyexpr_t,
    payload: &[u8],
    opts: &mut PublishOptions<'a>,
    retry: Option<wz_session_core::admission_retry::AdmissionRetry>,
    stated: Option<&'a WriteStatements>,
) -> ZResult {
    #[cfg(feature = "publish-retry")]
    {
        opts.admission_retry = retry;
    }
    #[cfg(not(feature = "publish-retry"))]
    let _ = retry;
    let state = match crate::session::session_of(zs) {
        Ok(state) => state,
        Err(code) => return code,
    };
    // What the write states beside its options (`crate::publication`), admitted by the session it
    // is made on and laid over what the options folded. The session's policy is read only where a
    // write can state a destination.
    if let Some(stated) = stated {
        #[cfg(feature = "publication-options")]
        let policy = Some(&state.ext.policy);
        #[cfg(not(feature = "publication-options"))]
        let policy = None;
        if let Err(code) = stated.admitted(opts.attachment.is_some(), policy) {
            return code;
        }
        #[cfg(feature = "publication-targets")]
        if let Err(code) =
            stated.targets_admitted(|| state.ext.policy.targeted_publication(), || false)
        {
            return code;
        }
        stated.apply(opts);
    }
    let held = match crate::keyexpr::key_of(keyexpr) {
        Ok(held) => held,
        Err(code) => return code,
    };
    let engine = engine_ref(state);
    // A session closed by `z_close`, or whose close has begun, is refused as closed, a write
    // meant for its own subscribers alone too (`life_refusal`). A prepared session takes no
    // write before its start (`zext_session_start`): its links are not opened, and the write
    // is refused rather than taken as one sent to no link; the prepared state is the
    // extension's own, so no write of zenoh-pico's meets it. A write on an open session that
    // holds no transport, a client's whose link was lost, is the engine's to answer by the
    // session's policy, whoever drives the session.
    let refused = life_refusal(engine);
    if refused != Z_OK {
        return refused;
    }
    // A write addressed to a node no established link reaches is sent nothing, and is not widened
    // to the others; one that falls back to its groups is the engine's to send where a group the
    // session joined holds the node, as the engine reads its members.
    #[cfg(feature = "publication-options")]
    if let Some((stated, node)) = stated.and_then(|stated| Some((stated, stated.destination()?))) {
        if !opts.allowed_destination.allows_remote()
            || !wz_capi_port::SessionApi::reaches_node(engine, node, stated.falls_back())
        {
            stated.no_route();
            engine.count_unreached();
            return Z_OK;
        }
    }
    // Judged once the write is one to send: a time given is the session's last.
    if state.ext.stamps && opts.timestamp.is_none() {
        match next_stamp(engine, &state.ext.time, state.drive.zid()) {
            Ok(stamp) => opts.timestamp = Some(stamp),
            Err(code) => return code,
        }
    }
    // SAFETY: the caller's: a live loan.
    let wire = unsafe { wire_key_of(&*keyexpr, engine) };
    // A put on a message the session protects puts the frame that protects it.
    #[cfg(feature = "config-e2e")]
    if opts.kind == SampleKind::Put {
        if let Some(judge) = engine.sample_judge() {
            let shared: &PublishOptions<'_> = opts;
            return crate::config_e2e::put_protected(judge, held, payload, |frame| {
                let sent = engine.publish_on_wire_all(held, &wire, frame, shared);
                if let Some(stated) = stated {
                    stated.sent(&sent);
                }
                publish_code(sent)
            });
        }
    }
    let sent = engine.publish_on_wire_all(held, &wire, payload, opts);
    if let Some(stated) = stated {
        stated.sent(&sent);
    }
    publish_code(sent)
}

/// Publish a payload on a session (pico `z_put`). Consumes the moved payload, and the options'
/// moved encoding and attachment, on every path, as pico's `z_put` drops all three whatever
/// `_z_write` answered.
#[no_mangle]
pub unsafe extern "C" fn z_put(
    zs: *const z_loaned_session_t,
    keyexpr: *const z_loaned_keyexpr_t,
    payload: *mut z_moved_bytes_t,
    options: *const z_put_options_t,
) -> ZResult {
    guarded(|| {
        write_family(
            WriteSource::session(zs, keyexpr),
            payload,
            WriteOf::put(options),
            DoorRetry::NONE,
            None,
        )
    })
}

/// Publish a DELETE on a session (pico `z_delete`).
///
/// A Del is not a Put with an empty payload: it carries a different inner body,
/// and a subscriber reads `z_sample_kind` to tell them apart. The empty payload
/// the shared body sends is the Del body's own shape, not a stand-in for a
/// missing one: `_z_msg_del_t` has no payload field.
///
/// # Safety
/// `zs` must be null or a live loaned session; `keyexpr` must be null or a live
/// loaned keyexpr; `options` must be null or a valid delete-options struct.
#[no_mangle]
pub unsafe extern "C" fn z_delete(
    zs: *const z_loaned_session_t,
    keyexpr: *const z_loaned_keyexpr_t,
    options: *const z_delete_options_t,
) -> ZResult {
    guarded(|| {
        write_family(
            WriteSource::session(zs, keyexpr),
            core::ptr::null_mut(),
            WriteOf::delete(options),
            DoorRetry::NONE,
            None,
        )
    })
}

/// Publish a DELETE through a declared publisher (pico `z_publisher_delete`).
///
/// R311y559 — as [`z_delete`], this export did not exist.
///
/// # Safety
/// `publisher` must be null or a live loaned publisher; `options` must be null
/// or a valid publisher-delete-options struct.
#[no_mangle]
pub unsafe extern "C" fn z_publisher_delete(
    publisher: *const z_loaned_publisher_t,
    options: *const z_publisher_delete_options_t,
) -> ZResult {
    guarded(|| {
        publisher_write(
            publisher,
            core::ptr::null_mut(),
            WriteOf::publisher_delete(options),
            DoorRetry::NONE,
            None,
        )
    })
}

// --- publisher exports -----------------------------------------------------

/// pico `z_publisher_options_t` (`api/types.h:236-247`), 24 B measured against
/// the CMake-GENERATED config these programs compile with.
///
/// The tail of this struct is FEATURE-CONDITIONAL in pico's header, so the
/// layout is a property of the generated `config.h`, not of the source tree:
/// `reliability` exists when the build has `unstable-api` (`Z_FEATURE_UNSTABLE_API`
/// defined, as in the reference build), and `allowed_destination` is ABSENT
/// because `Z_FEATURE_LOCAL_SUBSCRIBER` is 0.
/// Reading that off the cmake command line instead of the generated header is
/// the R311y466 trap; both were read off `config.h`, and the offsets are pinned
/// in this module's tests.
///
/// `z_declare_publisher` READS these fields and the publisher then sends every
/// put and delete with them (`PublisherBits`), as pico's does. The struct is
/// also what an advanced publisher's options embed
/// (`crate::advanced::ze_advanced_publisher_options_t`), so the two are one
/// layout.
#[repr(C)]
pub struct z_publisher_options_t {
    /// Moved default encoding, or NULL. Typed as an opaque pointer here because
    /// the moved wrapper is only ever read through
    /// `crate::encoding::take_moved_encoding`; the SLOT must exist and be 8 B
    /// wide or every field after it lands at the wrong offset.
    pub encoding: *mut c_void,
    pub congestion_control: crate::qos::z_congestion_control_t,
    pub priority: crate::qos::z_priority_t,
    pub is_express: bool,
    #[cfg(feature = "unstable-api")]
    pub reliability: z_reliability_t,
    #[cfg(feature = "locality-options-sub")]
    pub allowed_destination: crate::locality::z_locality_t,
}

unstable_option_fields!(z_publisher_options_t {
    reliability: z_reliability_t = Z_RELIABILITY_RELIABLE,
});

crate::locality::locality_option_field!(
    z_publisher_options_t,
    allowed_destination,
    "locality-options-sub",
    "local-subscriber"
);

/// What `z_publisher_options_t` holds at its default beside zeroes: pico's levels. An advanced
/// publisher's options embed it.
pub(crate) const PUBLISHER_SET: &[Preset] = &default_levels!(z_publisher_options_t);

/// The defaults [`z_publisher_options_default`] writes.
const PUBLISHER_DEFAULTS: Defaults = defaults!(z_publisher_options_t, PUBLISHER_SET);

/// Default publisher options (pico `z_publisher_options_default`,
/// `vendor/zenoh-pico/src/api/api.c` @
/// `options->congestion_control = z_internal_congestion_control_default_push();`).
///
/// No encoding, DROP, `Z_PRIORITY_DEFAULT` (Data, 5 — not the enum's zero, which
/// is pico's control priority), not express, reliable. The values used to be
/// written as "the enum's zero values", which was right for three of the four
/// and wrong for the priority; nothing showed it while the declare ignored them.
#[no_mangle]
pub unsafe extern "C" fn z_publisher_options_default(options: *mut z_publisher_options_t) {
    // SAFETY: the caller's.
    unsafe { write_defaults(options.cast(), PUBLISHER_DEFAULTS) };
}

/// Declare a publisher (pico `z_declare_publisher`): a row of the one declaration body
/// (`crate::door::declare`). Consumes the options' moved encoding on every path once
/// `publisher` is a valid out-parameter, as pico's declare steals it before anything can fail; a
/// closed session is met by the declaration.
#[no_mangle]
pub unsafe extern "C" fn z_declare_publisher(
    zs: *const z_loaned_session_t,
    publisher: *mut z_owned_publisher_t,
    keyexpr: *const z_loaned_keyexpr_t,
    options: *const z_publisher_options_t,
) -> ZResult {
    guarded(|| {
        crate::door::declare(
            &PUBLISHER,
            PUBLISHER_MOVES,
            zs,
            publisher.cast(),
            keyexpr,
            core::ptr::null_mut(),
            options.cast(),
        )
    })
}

/// The publisher door's row, its upstream door's and its `zext` door's.
pub(crate) static PUBLISHER: crate::door::DeclareRow = crate::door::DeclareRow {
    takes_closure: false,
    out_bytes: crate::door::out_bytes::<z_owned_publisher_t>(),
    declare: crate::door::Declare::Entity(PUBLISHER_FACTS),
    needs_block: true,
};

/// A publisher's facts: pico declares its whole key, then takes its id and makes its write filter
/// (`vendor/zenoh-pico/src/net/primitives.c` @
/// `_Z_CLEAN_RETURN_IF_ERR(_z_declared_keyexpr_declare(zn, &publisher->_key, keyexpr),`),
/// whose Interest ends by its id alone.
pub(crate) const PUBLISHER_FACTS: crate::door::EntityFacts = crate::door::EntityFacts {
    keyed: crate::door::KeyedKind::Publisher,
    retraction: crate::door::Retraction::ById,
    door: crate::refusal::Door::WriteFilter,
    encoding_at: crate::door::encoding_place(
        field_at!(z_publisher_options_t, encoding: *mut c_void),
    ),
};

/// A publisher's ask, handed by its doors beside their row.
pub(crate) const PUBLISHER_MOVES: crate::door::Moves = crate::door::Moves::Filter(publisher_asks);

/// What a publisher's options ask of its session: the levels it sends every write with, remote
/// alone for one addressed to `node` (`Z_EINVAL` where its destination admits no peer), its
/// encoding (`Z_EINVAL` for a packed id the word cannot hold), and what its session's policy, which
/// stands for its life, lets its doors admit.
///
/// # Safety
/// `options` is null or valid publisher options.
// Out of line: the doors reach it by its address, and an advanced publisher's part by a call.
#[inline(never)]
pub(crate) unsafe fn publisher_asks<'k, 's>(
    options: *const c_void,
    encoding: Option<EncodingRef<'k>>,
    handle: &crate::session::PicoSessionHandle,
    node: Option<wz_session_core::session_zid::SessionZid>,
    place: crate::door::FilterPlace<'k, 's>,
) -> Result<crate::session::RowAsk<'k, 's>, ZResult> {
    let options = options.cast::<z_publisher_options_t>();
    // SAFETY: the caller's.
    let levels = unsafe { QosLevels::declared_by(options) }?;
    let levels = match node {
        Some(_) => levels.addressed().ok_or(Z_EINVAL)?,
        None => levels,
    };
    let bits =
        PublisherBits::of(levels, encoding.map(|encoding| encoding.packed_id)).ok_or(Z_EINVAL)?;
    let bits = bits.timestamping(handle.ext.stamps);
    #[cfg(feature = "publish-retry")]
    let bits = bits.admitting_retry(handle.ext.policy.publisher_admission_retry());
    #[cfg(feature = "publication-targets")]
    let bits = bits.admitting_targets(node.is_none() && handle.ext.policy.targeted_publication());
    Ok(publisher_ask(
        crate::write_filter::session_mode(handle),
        bits,
        encoding,
        node,
        place,
    ))
}

/// What the session's declaration is asked of a publisher that sends with `bits`, declared with
/// `encoding`, addressed to `node` alone (`None` for every node): its write filter, which counts
/// subscribers. Each may go the plain way, one declared with an encoding as a write that carries it
/// (`WriteFilter::fill`), but one that timestamps its writes, whose every put has options made.
fn publisher_ask<'k, 's>(
    mode: wz_session_core::WhatAmI,
    bits: PublisherBits,
    encoding: Option<EncodingRef<'k>>,
    node: Option<wz_session_core::session_zid::SessionZid>,
    place: crate::door::FilterPlace<'k, 's>,
) -> crate::session::RowAsk<'k, 's> {
    crate::write_filter::filter_ask(
        mode,
        wz_session_core::session_tables::Plane::Subscribers,
        (bits.0, 0),
        node,
        encoding.and_then(|encoding| encoding.schema),
        !bits.timestamps(),
        place,
    )
}

/// Declare a publisher on `keyexpr` of `session` as its door does ([`crate::door::declare_part`]),
/// for a composite that keeps it beside what it adds: with `options` (null for zenoh-pico's
/// defaults) and `encoding`, which its caller took from them, on the links of `links`, the set the
/// composite took for its own key, `derived` where the composite made the key of its own
/// (`crate::door::PartsOf::derived`). Its owner retracts it on the session's engine.
///
/// # Safety
/// `options` is null or valid publisher options whose moved encoding was taken.
// Out of line: an advanced publisher declares its own publisher and its heartbeat's by it.
#[cfg(any(
    feature = "advanced",
    all(test, feature = "peer", feature = "link-tcp")
))]
#[inline(never)]
pub(crate) unsafe fn declare_publisher_part(
    session: crate::write_filter::PicoSession<'_>,
    keyexpr: &str,
    (options, encoding): (*const z_publisher_options_t, Option<&OwnedEncoding>),
    derived: bool,
    links: wz_session_core::link_restriction::EntityLinks,
) -> Result<WriteFilter, ZResult> {
    let mut filter = core::mem::MaybeUninit::uninit();
    // SAFETY: the caller's, for a publisher's options.
    let ask = unsafe {
        publisher_asks(
            options.cast(),
            encoding.map(OwnedEncoding::view),
            session.handle,
            None,
            &mut filter,
        )
    }?;
    let parts = crate::door::PartsOf {
        derived,
        ..session.parts()
    };
    crate::door::declare_part(&PUBLISHER_FACTS, parts, keyexpr, None, ask, links)
        .map(WriteFilter::declared)
}

/// Publish through a publisher (pico `z_publisher_put`). Consumes the payload, and the options'
/// moved encoding and attachment once the handle names a publisher; the options' encoding,
/// attachment and timestamp are each sent, beside the QoS the publisher was declared with.
#[no_mangle]
pub unsafe extern "C" fn z_publisher_put(
    publisher: *const z_loaned_publisher_t,
    payload: *mut z_moved_bytes_t,
    options: *const z_publisher_put_options_t,
) -> ZResult {
    guarded(|| {
        let write = WriteOf::publisher_put(options);
        publisher_door(publisher, payload, write, DoorRetry::NONE, None)
    })
}

/// [`z_publisher_put`] with no options of the put of the number `number` left to the nodes that stand
/// for links of the publisher (`ZEXT_AFTER_ANSWER_LEFT`), which passes over the links they keep it for:
/// told as that one is of every other link, in `report` too unless that is null. The number zero passes
/// none over.
///
/// # Safety
/// As [`z_publisher_put`]'s; `report` null or as `zext_publisher_put` takes one.
#[cfg(feature = "replay-cache")]
pub(crate) unsafe fn publisher_put_left(
    publisher: *const z_loaned_publisher_t,
    payload: *mut z_moved_bytes_t,
    number: u32,
    report: *mut crate::publication::zext_send_report_t,
) -> ZResult {
    let mut left =
        WriteStatements::left_to_nodes(wz_capi_port::LeftPut::of(publisher.cast(), number));
    if let Err(code) = left.reports_to(report) {
        crate::bytes::z_bytes_drop(payload);
        return code;
    }
    let write = WriteOf::publisher_put(core::ptr::null());
    left.finish(publisher_door(
        publisher,
        payload,
        write,
        DoorRetry::NONE,
        Some(&left),
    ))
}

crate::abi::retire_doors! {
    /// Undeclare a publisher (pico `z_undeclare_publisher`): its drop, which retracts it.
    z_undeclare_publisher(z_moved_publisher_t => z_owned_publisher_t) -> ZResult;
}

// --- closure ---------------------------------------------------------------

crate::abi::impl_closure_doors!(
    z_owned_closure_sample_t,
    z_loaned_closure_sample_t,
    z_moved_closure_sample_t,
    z_closure_sample_callback_t,
    *mut z_loaned_sample_t,
    z_closure_sample,
    z_closure_sample_call,
    z_internal_closure_sample_null,
    z_internal_closure_sample_check,
    z_closure_sample_loan,
    z_closure_sample_move
);

/// Take an owned closure out of `src` into `dst` (pico
/// `z_closure_sample_take`).
#[no_mangle]
pub unsafe extern "C" fn z_closure_sample_take(
    dst: *mut z_owned_closure_sample_t,
    src: *mut z_moved_closure_sample_t,
) {
    crate::abi::owned_row!(
        take z_owned_closure_sample_t, z_closure_sample_take, facts || crate::abi::CLOSURE
    );
    crate::abi::obj_move(dst.cast(), src.cast(), crate::abi::CLOSURE);
}

/// Drop an owned closure without ever having declared it (pico
/// `z_closure_sample_drop`): run the C `drop(context)` and null the struct.
#[no_mangle]
pub unsafe extern "C" fn z_closure_sample_drop(closure: *mut z_moved_closure_sample_t) {
    crate::abi::owned_row!(
        drop z_owned_closure_sample_t, z_closure_sample_drop, facts || crate::abi::CLOSURE
    );
    crate::abi::closure_drop(closure.cast());
}

// --- subscriber exports ----------------------------------------------------

/// The traffic a subscriber declared with `options` admits: its `allowed_origin` with
/// `locality-options-sub`, `Z_EINVAL` for a value the enum does not name, and otherwise the
/// locality of every entity of the build (`default_locality`): `Z_LOCALITY_ANY` where it carries
/// `local-subscriber` (what `z_subscriber_options_default` writes), and remote only without it.
///
/// # Safety
/// `options` must be null or valid.
unsafe fn subscriber_origin(
    options: *const crate::session::z_subscriber_options_t,
) -> Result<Locality, crate::locality::FieldRefusal> {
    if options.is_null() {
        Ok(crate::locality::default_locality!("local-subscriber"))
    } else {
        (*options).allowed_origin()
    }
}

/// Declare a subscriber (pico `z_declare_subscriber`). Consumes the moved
/// closure. A row of the one declaration body (`crate::door::declare`).
#[no_mangle]
pub unsafe extern "C" fn z_declare_subscriber(
    zs: *const z_loaned_session_t,
    subscriber: *mut z_owned_subscriber_t,
    keyexpr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_sample_t,
    options: *const crate::session::z_subscriber_options_t,
) -> ZResult {
    // With the doors that state a set, this door is theirs stating none: one body for both.
    #[cfg(feature = "switch-doors")]
    {
        // SAFETY: the caller's; null options state no set.
        unsafe {
            crate::link_sets::subscriber_on(
                zs,
                subscriber,
                keyexpr,
                callback,
                options,
                core::ptr::null(),
            )
        }
    }
    #[cfg(not(feature = "switch-doors"))]
    {
        crate::ffi::guarded(|| {
            crate::door::declare(
                &SUBSCRIBER,
                SUBSCRIBER_MOVES,
                zs,
                subscriber.cast(),
                keyexpr,
                callback.cast(),
                options.cast(),
            )
        })
    }
}

/// Declare a subscriber with NO owned handle (pico
/// `z_declare_background_subscriber`). Consumes the moved closure.
///
/// The subscription lives for the session's lifetime and the caller gets
/// nothing back to undeclare it with — pico's "background" declaration, used by
/// programs that subscribe once and then loop forever. Upstream's `z_ping.c`,
/// `z_pong.c` and `z_sub_thr.c` all take this form, which is why one export
/// unlocks three examples.
///
/// Everything except the handle is [`z_declare_subscriber`]'s, one row of the one body for both.
/// The registry entry is never removed, and `z_close` clears it with the rest of the session —
/// which is also where the C `drop(context)` finally runs. Its closure lies in the row, as a
/// subscriber's with a handle does, and holds the session's count open meanwhile, so the close
/// waits for it.
#[no_mangle]
pub unsafe extern "C" fn z_declare_background_subscriber(
    zs: *const z_loaned_session_t,
    keyexpr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_sample_t,
    options: *const crate::session::z_subscriber_options_t,
) -> ZResult {
    z_declare_subscriber(zs, core::ptr::null_mut(), keyexpr, callback, options)
}

/// The subscriber door's row. A null block asks for the background form, as zenoh-pico reads it
/// (`vendor/zenoh-pico/src/api/api.c` @ `if (sub != NULL) {`).
pub(crate) static SUBSCRIBER: crate::door::DeclareRow = crate::door::DeclareRow {
    takes_closure: true,
    out_bytes: crate::door::out_bytes::<z_owned_subscriber_t>(),
    declare: crate::door::Declare::Entity(SUBSCRIBER_FACTS),
    needs_block: false,
};

/// Adopt a moved sample closure and null its block, as pico does (`_z_closure_sample_t closure =
/// callback->_this._val;` then `z_internal_closure_sample_null`): from here the value owns the
/// C `drop(context)`, counted in no owner.
///
/// # Safety
/// `callback` is a non-null valid moved sample closure.
pub(crate) unsafe fn adopt_sample_closure(callback: *mut z_moved_closure_sample_t) -> CClosure {
    let moved = &mut (*callback)._this;
    let closure = CClosure::uncounted(moved.context, moved.call, moved.drop);
    *moved = z_owned_closure_sample_t::null_value();
    closure
}

/// The subscriber's order: the moved sample closure adopted into the row's sink, which lets a
/// background subscriber's session hold go after the closure, and whose publications it receives,
/// from the options.
///
/// # Safety
/// `callback` is a valid moved sample closure; `options` null or a subscriber's options.
pub(crate) unsafe fn subscriber_order<'p>(
    callback: *mut c_void,
    options: *const c_void,
    _engine: &crate::session::EngineHold,
    then: Option<wz_capi_port::LetGo>,
    place: crate::door::OrderPlace<'p>,
) -> Result<crate::door::OrderWritten<'p>, crate::locality::FieldRefusal> {
    // SAFETY: the caller's.
    let closure = unsafe { adopt_sample_closure(callback.cast()) };
    // SAFETY: the caller's.
    let origin = unsafe { subscriber_origin(options.cast()) }?;
    Ok(place.write(Some(crate::session::Order::subscriber(
        origin,
        subscriber_sink(closure, then),
    ))))
}

/// A subscriber's facts. pico's two keys for one subscriber, which are NOT the same one: the
/// subscription's own key gets its NON-WILD PREFIX declared, and that declaration goes on the wire
/// FIRST (`vendor/zenoh-pico/src/net/primitives.c` @
/// `_Z_CLEAN_RETURN_IF_ERR(_z_declared_keyexpr_declare_non_wild_prefix(zn, &s._key, keyexpr),`);
/// the `DeclSubscriber` is then announced on the CALLER's key, a literal for a view
/// (`_z_declared_keyexpr_alias_to_wire(keyexpr, ...)` a few lines on). A peer or router-hat session
/// retracts the subscription naming ITS key (`_z_undeclare_subscriber`), the prefix's declaration
/// and not the caller's key, which the record holds as long as it can retract.
/// Under upstream's `entity-key-declaration` it is announced on that declaration, on a session
/// that opened at that value ([`crate::door::EntityFacts::key_rule`]).
pub(crate) const SUBSCRIBER_FACTS: crate::door::EntityFacts = crate::door::EntityFacts {
    keyed: crate::door::KeyedKind::Subscriber,
    retraction: crate::door::Retraction::ByRole,
    door: crate::refusal::Door::Entity,
    encoding_at: None,
};

/// A subscriber's order, handed by its doors beside their rows.
pub(crate) const SUBSCRIBER_MOVES: crate::door::Moves =
    crate::door::Moves::Listener(subscriber_order);

// A build without the queryable and the liveliness planes orders a subscriber alone: the engine
// names no callback of another kind, so this library links neither the refusal of another kind nor
// the drop of its callback. A crate of the build that turned another kind on in the engine fails the
// build here.
#[cfg(not(any(
    feature = "queryable",
    feature = "liveliness",
    feature = "local-queryable"
)))]
const _: () = {
    type Built = crate::session::Callbacks;
    type Never = core::convert::Infallible;
    let _: fn(<Built as wz_capi_coop::BuiltCallbacks>::Queryable) -> Never = |never| never;
    let _: fn(<Built as wz_capi_coop::BuiltCallbacks>::Liveliness) -> Never = |never| never;
    let _: fn(<Built as wz_capi_coop::BuiltCallbacks>::Token) -> Never = |never| never;
};

crate::abi::retire_doors! {
    /// Undeclare a subscriber (pico `z_undeclare_subscriber`): its drop, which retracts the
    /// subscription (undeclared on the wire) and lets the callback go (the C `drop(context)`).
    z_undeclare_subscriber(z_moved_subscriber_t => z_owned_subscriber_t) -> ZResult;
}

// --- sample accessors ------------------------------------------------------

/// Borrow a delivered sample's keyexpr (pico `z_sample_keyexpr`).
#[no_mangle]
pub unsafe extern "C" fn z_sample_keyexpr(
    sample: *const z_loaned_sample_t,
) -> *const z_loaned_keyexpr_t {
    sample_marshal(sample).map_or(core::ptr::null(), |marshal| {
        &marshal.loaned_keyexpr as *const z_loaned_keyexpr_t
    })
}

/// Borrow a delivered sample's payload (pico `z_sample_payload`).
#[no_mangle]
pub unsafe extern "C" fn z_sample_payload(
    sample: *const z_loaned_sample_t,
) -> *const z_loaned_bytes_t {
    if sample.is_null() {
        return core::ptr::null();
    }
    // The cell's own field, as pico's is `&sample->payload`: empty bytes in an empty cell. The
    // loaned bytes are the owned bytes' layout: the payload in their words (`bytes_ref`).
    core::ptr::addr_of!((*sample.cast::<SampleCell>()).shape.payload).cast::<z_loaned_bytes_t>()
}

/// How the sample was issued — Put or Delete (pico `z_sample_kind`).
///
/// R311y296 exports this because the REPLY plane made it load-bearing rather
/// than merely nice to have: `z_reply_ok` hands the C side a
/// `z_loaned_sample_t`, and R3a's `z_query_reply_del` can emit a Del reply, so
/// without this accessor a C getter could not distinguish a delete reply from a
/// Put carrying an empty payload. R1 exported only `z_sample_keyexpr` /
/// `z_sample_payload` because a pub/sub-only surface had no Del to observe
/// (`z_delete` rides pico's `Z_FEATURE_PUBLICATION` gate and is still not
/// exported), which left a hole the moment the two planes composed.
///
/// A null / spent sample reports `Z_SAMPLE_KIND_PUT`, which is pico's own
/// `Z_SAMPLE_KIND_DEFAULT` (pico would dereference and crash).
#[no_mangle]
pub unsafe extern "C" fn z_sample_kind(sample: *const z_loaned_sample_t) -> z_sample_kind_t {
    crate::ffi::guard_val(|| {
        sample_marshal(sample).map_or(Z_SAMPLE_KIND_PUT, |marshal| {
            sample_kind_of(marshal.parts().kind)
        })
    })
}

// --- R311y559: source info + the sample QoS accessors -----------------------

/// pico `z_source_info_t` = `_z_source_info_t` (`protocol/core.h:257-260`),
/// `{ _z_entity_global_id_t _source_id; uint32_t _source_sn; }` — 24 B at
/// ALIGNMENT 4.
///
/// The alignment is 4, not 8, and that is ABI rather than trivia: `z_id_t` is a
/// bare `uint8_t[16]` and so contributes alignment 1, leaving `eid` / `_source_sn`
/// to set it. The same reasoning that makes
/// [`z_entity_global_id_t`](crate::entity::z_entity_global_id_t) 20 bytes
/// rather than 24. This type crosses the boundary BY VALUE out of
/// [`z_source_info_new`], so getting it wrong misplaces every field.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct z_source_info_t {
    pub _source_id: crate::entity::z_entity_global_id_t,
    pub _source_sn: u32,
}

const _: () = {
    assert!(core::mem::size_of::<z_source_info_t>() == 24);
    assert!(core::mem::align_of::<z_source_info_t>() == 4);
};

impl z_source_info_t {
    /// The all-zero value, which is pico's `_z_source_info_null`.
    pub(crate) fn empty() -> Self {
        Self {
            _source_id: crate::entity::z_entity_global_id_t {
                zid: crate::zid::z_id_t::empty(),
                eid: 0,
            },
            _source_sn: 0,
        }
    }

    /// This source, unless it names no node: pico's `_z_source_info_check`, which is
    /// `_z_entity_global_id_check`, a test for the zid of zeros alone. A source nobody set must
    /// neither reach the wire as one of zid 0 nor be shown as one.
    pub(crate) fn checked(&self) -> Option<&Self> {
        (!crate::zid::id_is_zero(self._source_id.zid.id)).then_some(self)
    }
}

/// Write at `at` the pico ABI shape of a source: its zid zero-padded to the sixteen bytes a
/// `z_id_t` always has, so a reader comparing two compares all sixteen.
///
/// # Safety
/// `at` is valid for writes of a `z_source_info_t` and aligned for one.
// Out of line: a sample's view and a query's marshal are written by this one body.
#[inline(never)]
pub(crate) unsafe fn source_info_at(
    at: *mut z_source_info_t,
    info: wz_session_core::sample::SourceRef<'_>,
) {
    // SAFETY: the caller's.
    unsafe {
        at.write(z_source_info_t {
            _source_id: crate::entity::z_entity_global_id_t {
                zid: crate::zid::z_id_t::from_wire(info.zid()),
                eid: info.eid(),
            },
            _source_sn: info.sn(),
        });
    }
}

/// Build a global entity id from a zid and an entity id (pico
/// `z_entity_global_id_new`). A null `gid` or `zid` is `Z_ERR_NULL` and nothing is written:
/// pico reads the zid unchecked (`vendor/zenoh-pico/src/api/api.c` @ `gid->zid = *zid;`), so a null
/// one has no answer of its own to keep, and an empty zid in its place would name no entity.
///
/// # Safety
/// `gid` must be null or valid and writable; `zid` must be null or a valid `z_id_t`.
#[no_mangle]
pub unsafe extern "C" fn z_entity_global_id_new(
    gid: *mut crate::entity::z_entity_global_id_t,
    zid: *const crate::zid::z_id_t,
    eid: u32,
) -> ZResult {
    crate::ffi::guarded(|| {
        if gid.is_null() || zid.is_null() {
            return crate::result::Z_ERR_NULL;
        }
        *gid = crate::entity::z_entity_global_id_t { zid: *zid, eid };
        crate::result::Z_OK
    })
}

/// Build a source-info record (pico `z_source_info_new`), returned BY VALUE.
///
/// # Safety
/// `source_id` must be null or a valid global entity id.
#[no_mangle]
pub unsafe extern "C" fn z_source_info_new(
    source_id: *const crate::entity::z_entity_global_id_t,
    source_sn: u32,
) -> z_source_info_t {
    crate::ffi::guard_val(|| z_source_info_t {
        _source_id: if source_id.is_null() {
            z_source_info_t::empty()._source_id
        } else {
            *source_id
        },
        _source_sn: source_sn,
    })
}

/// The `(zid, eid)` half of a source-info record (pico `z_source_info_id`).
///
/// # Safety
/// `info` must be null or a valid source-info record.
#[no_mangle]
pub unsafe extern "C" fn z_source_info_id(
    info: *const z_source_info_t,
) -> crate::entity::z_entity_global_id_t {
    crate::ffi::guard_val(|| {
        if info.is_null() {
            z_source_info_t::empty()._source_id
        } else {
            (*info)._source_id
        }
    })
}

/// The sequence number of a source-info record (pico `z_source_info_sn`).
///
/// # Safety
/// `info` must be null or a valid source-info record.
#[no_mangle]
pub unsafe extern "C" fn z_source_info_sn(info: *const z_source_info_t) -> u32 {
    crate::ffi::guard_val(|| {
        if info.is_null() {
            0
        } else {
            (*info)._source_sn
        }
    })
}

/// Borrow a sample's source info, or NULL when it carried none (pico
/// `z_sample_source_info`).
///
/// NULL for absent is the contract, not an error path: a sample published
/// without the inner-body source_info ext genuinely has none, and a program
/// that branches on the pointer — as an advanced subscriber re-keying by
/// `(zid, eid, sn)` must — needs the two cases distinguishable.
///
/// # Safety
/// `sample` must be null or a live loaned sample.
#[cfg(feature = "unstable-api")]
#[no_mangle]
pub unsafe extern "C" fn z_sample_source_info(
    sample: *const z_loaned_sample_t,
) -> *const z_source_info_t {
    crate::ffi::guard_val(|| {
        sample_marshal(sample).map_or(core::ptr::null(), SampleMarshal::source_info_view)
    })
}

/// A sample's transport reliability (pico `z_sample_reliability`).
///
/// Note the enum is INVERTED against wz's own: pico spells
/// `Z_RELIABILITY_RELIABLE = 0` and `Z_RELIABILITY_BEST_EFFORT = 1`
/// (`api/constants.h:201-203`) while `Reliability`
/// is `BestEffort = 0` / `Reliable = 1`. The mapping is written out rather than
/// cast, because a cast agrees on neither value and R311y545 already paid for
/// exactly this class of slip on `z_congestion_control_t`.
///
/// # Safety
/// `sample` must be null or a live loaned sample.
#[cfg(feature = "unstable-api")]
#[no_mangle]
pub unsafe extern "C" fn z_sample_reliability(sample: *const z_loaned_sample_t) -> c_int {
    /// pico `Z_RELIABILITY_RELIABLE`, and its `Z_RELIABILITY_DEFAULT`.
    const Z_RELIABILITY_RELIABLE: c_int = 0;
    /// pico `Z_RELIABILITY_BEST_EFFORT`.
    const Z_RELIABILITY_BEST_EFFORT: c_int = 1;
    crate::ffi::guard_val(
        || match sample_marshal(sample).map(|m| m.parts().reliability) {
            Some(Reliability::BestEffort) => Z_RELIABILITY_BEST_EFFORT,
            _ => Z_RELIABILITY_RELIABLE,
        },
    )
}

/// A sample's congestion-control setting (pico `z_sample_congestion_control`).
///
/// pico and wz AGREE numerically here (`Z_CONGESTION_CONTROL_DROP = 0`,
/// `BLOCK = 1`) — but the sibling zenoh-c ABI does NOT, which is why the
/// mapping is spelled out instead of cast.
///
/// # Safety
/// `sample` must be null or a live loaned sample.
#[no_mangle]
pub unsafe extern "C" fn z_sample_congestion_control(sample: *const z_loaned_sample_t) -> c_int {
    /// pico `Z_CONGESTION_CONTROL_DROP`, which is also its default.
    const Z_CONGESTION_CONTROL_DROP: c_int = 0;
    /// pico `Z_CONGESTION_CONTROL_BLOCK`.
    const Z_CONGESTION_CONTROL_BLOCK: c_int = 1;
    crate::ffi::guard_val(|| {
        // R2946 — `BlockFirst` reports DROP, as pico itself would: its QoS byte
        // decode reads the `nodrop` bit alone (`_z_n_qos_get_congestion_control`),
        // and zenoh's block-first byte carries `nodrop` clear. Named rather than
        // left to the wildcard, so the pico ABI's answer is a decision and not
        // whatever a new variant happened to fall into.
        match sample_qos(sample).map(|q| q.congestion()) {
            Some(wz_session_core::qos::CongestionControl::Block) => Z_CONGESTION_CONTROL_BLOCK,
            Some(wz_session_core::qos::CongestionControl::BlockFirst)
            | Some(wz_session_core::qos::CongestionControl::Drop)
            | None => Z_CONGESTION_CONTROL_DROP,
        }
    })
}

/// Whether a sample bypassed batching (pico `z_sample_express`).
///
/// # Safety
/// `sample` must be null or a live loaned sample.
#[no_mangle]
pub unsafe extern "C" fn z_sample_express(sample: *const z_loaned_sample_t) -> bool {
    crate::ffi::guard_val(|| sample_qos(sample).is_some_and(|q| q.is_express()))
}

/// A sample's priority (pico `z_sample_priority`).
///
/// A sample carrying NO QoS ext reports `Z_PRIORITY_DATA` (5), which is what
/// the wire means by its absence — the ext is elided precisely when every field
/// is at its default.
///
/// # Safety
/// `sample` must be null or a live loaned sample.
#[no_mangle]
pub unsafe extern "C" fn z_sample_priority(sample: *const z_loaned_sample_t) -> c_int {
    /// pico `Z_PRIORITY_DATA` (`api/constants.h:247`).
    const Z_PRIORITY_DATA: c_int = 5;
    crate::ffi::guard_val(|| match sample_qos(sample) {
        Some(q) => c_int::from(q.priority().wire_byte()),
        None => Z_PRIORITY_DATA,
    })
}

/// The marshal the loaned sample's cell names, or `None` on a null pointer or an empty cell: the
/// one reader of every accessor, so the null checks are not each accessor's discipline.
///
/// # Safety
/// `sample` is null or a sample's cell this crate wrote, whose handle is null or a live marshal.
pub(crate) unsafe fn sample_marshal<'a>(
    sample: *const z_loaned_sample_t,
) -> Option<&'a SampleMarshal> {
    crate::abi::handle_ref::<z_loaned_sample_t, SampleMarshal>(sample)
}

/// The QoS byte behind a loaned sample, or `None` when it carried no QoS ext.
unsafe fn sample_qos(
    sample: *const z_loaned_sample_t,
) -> Option<wz_session_core::sample::QosLevel> {
    sample_marshal(sample).and_then(|m| m.parts().qos)
}

/// Deep-copy a sample into an owned one (pico `z_sample_clone`).
///
/// The same keep `z_sample_take_from_loaned` makes of a callback's sample — routed through the
/// identical `keep_sample` so the two cannot diverge — with the source left INTACT, which is
/// the only difference between the two exports.
///
/// # Safety
/// `dst` must be valid and writable; `this_` must be null or a live loaned
/// sample.
#[no_mangle]
pub unsafe extern "C" fn z_sample_clone(
    dst: *mut z_owned_sample_t,
    this_: *const z_loaned_sample_t,
) -> ZResult {
    guarded(|| {
        crate::abi::element_copy_into(
            dst.cast(),
            this_.cast(),
            <z_owned_sample_t>::facts(),
            <z_owned_sample_t>::KEEP_COPY,
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keyexpr::keyexpr_str;
    use crate::result::Z_ERR_NULL;

    /// The kept sample `keep_sample` makes of the sample the cell `src` lends, by the handle an
    /// owned sample names it with, or the code of its refusal.
    ///
    /// # Safety
    /// `src` is a sample's cell whose handle is not null.
    unsafe fn kept_copy_of(src: *const z_loaned_sample_t) -> Result<*mut c_void, ZResult> {
        let mut owned = MaybeUninit::<z_owned_sample_t>::zeroed();
        let code = keep_sample(
            owned.as_mut_ptr().cast(),
            src.cast(),
            crate::bytes::LayIn::ARENA,
        );
        if code == crate::result::Z_OK {
            Ok((*owned.as_ptr()).handle)
        } else {
            Err(code)
        }
    }

    /// A global id is built of the zid and the eid it is given, and a null zid or gid is refused
    /// with nothing written. The CONTROL is the id built of a zid. Turned red by a null zid read
    /// as the empty one.
    #[test]
    fn a_global_id_of_no_zid_is_refused() {
        let zid = crate::zid::z_id_t { id: [7; 16] };
        let mut gid = crate::entity::z_entity_global_id_t {
            zid: crate::zid::z_id_t { id: [1; 16] },
            eid: 9,
        };
        // SAFETY: `gid` and `zid` are live locals.
        let built = unsafe { z_entity_global_id_new(&mut gid, &zid, 3) };
        assert_eq!(built, crate::result::Z_OK);
        assert_eq!(
            (gid.zid.id, gid.eid),
            ([7; 16], 3),
            "CONTROL: built of what it was given"
        );
        // SAFETY: `gid` is a live local and the zid is null, which the door refuses.
        let refused = unsafe { z_entity_global_id_new(&mut gid, core::ptr::null(), 5) };
        assert_eq!(refused, crate::result::Z_ERR_NULL);
        assert_eq!((gid.zid.id, gid.eid), ([7; 16], 3), "nothing written");
        // SAFETY: the gid is null, which the door refuses.
        let refused = unsafe { z_entity_global_id_new(core::ptr::null_mut(), &zid, 5) };
        assert_eq!(refused, crate::result::Z_ERR_NULL);
    }

    /// pico's `_z_declared_keyexpr_t` field for field, as its header declares it: the
    /// declaration's rc (`_z_keyexpr_wire_declaration_rc_t`, a value pointer and a count
    /// pointer) and the key's `_z_string_t`, a `_z_slice_t` of a length, a start and a delete
    /// context of two pointers.
    #[repr(C)]
    struct PicoDeclaredKeyexpr {
        _declaration_val: *mut c_void,
        _declaration_cnt: *mut c_void,
        _len: usize,
        _start: *const u8,
        _deleter: *mut c_void,
        _context: *mut c_void,
    }

    /// A program reads `sample->payload` right after the declared key, which is that key's size
    /// on the program's own target: 48 B on a 64-bit host and 24 B on a 32-bit one. A sample's
    /// cell has to put its payload view there, an owned sample's and a callback's alike, or a
    /// 32-bit program reads the zeroes of the inert key.
    #[test]
    fn the_payload_view_sits_where_a_program_of_this_target_reads_it() {
        assert_eq!(
            PICO_SAMPLE_PAYLOAD_OFFSET,
            core::mem::size_of::<PicoDeclaredKeyexpr>()
        );
        assert_eq!(
            core::mem::offset_of!(SampleCell, shape) + core::mem::offset_of!(SampleShape, payload),
            core::mem::size_of::<PicoDeclaredKeyexpr>()
        );
        assert_eq!(
            core::mem::offset_of!(z_owned_sample_t, shape)
                + core::mem::offset_of!(SampleShape, payload),
            core::mem::size_of::<PicoDeclaredKeyexpr>()
        );
    }

    /// A view a subscriber's callback is handed, over bytes the test holds.
    struct HeldView<'a> {
        key: &'a str,
        payload: &'a [u8],
        attachment: &'a [u8],
    }

    impl HeldView<'_> {
        /// The put the view holds, as the record a subscriber is handed.
        fn record(&self) -> SampleRef<'_> {
            SampleRef {
                attachment: Some(self.attachment),
                ..SampleRef::new(
                    self.key,
                    self.payload,
                    SampleKind::Put,
                    Reliability::Reliable,
                )
            }
        }
    }

    /// Where a C callback found the key, the payload and the attachment of its sample.
    #[derive(Default)]
    struct Found {
        key: usize,
        payload: usize,
        attachment: usize,
    }

    unsafe extern "C" fn note_where(sample: *const z_loaned_sample_t, context: *mut c_void) {
        let found = &mut *(context as *mut Found);
        found.key = (*z_sample_keyexpr(sample))._start as usize;
        let payload = crate::bytes::bytes_ref(z_sample_payload(sample)).expect("a payload");
        found.payload = payload.as_slice().as_ptr() as usize;
        let attachment =
            crate::bytes::bytes_ref(z_sample_attachment(sample)).expect("an attachment");
        found.attachment = attachment.as_slice().as_ptr() as usize;
    }

    /// A subscriber's callback reads the key, the payload and the attachment where the view holds
    /// them: none of the three is copied to hand the program its sample.
    #[test]
    fn a_subscriber_callback_reads_its_sample_where_the_view_holds_it() {
        let view = HeldView {
            key: "demo/lent",
            payload: b"payload",
            attachment: b"attachment",
        };
        let mut found = Found::default();
        let context = (&mut found as *mut Found).cast::<c_void>();
        let mut callback = make_subscriber_callback(Arc::new(CClosure::uncounted(
            context,
            Some(note_where),
            None,
        )));
        callback(&view.record());
        drop(callback);
        assert_eq!(found.key, view.key.as_ptr() as usize);
        assert_eq!(found.payload, view.payload.as_ptr() as usize);
        assert_eq!(found.attachment, view.attachment.as_ptr() as usize);
    }

    /// What a C callback found of a held sample: its payload's and attachment's pieces and bytes, its
    /// schema, and the payload, attachment and schema of a clone kept past the call.
    #[cfg(feature = "advanced")]
    #[derive(Debug, Default, PartialEq)]
    struct FoundParts {
        payload: (usize, Vec<u8>),
        attachment: (usize, Vec<u8>),
        schema: Option<Vec<u8>>,
        kept: Option<(Vec<u8>, Vec<u8>, Vec<u8>)>,
    }

    #[cfg(feature = "advanced")]
    unsafe extern "C" fn note_parts(sample: *const z_loaned_sample_t, context: *mut c_void) {
        let found = &mut *(context as *mut FoundParts);
        let read = |bytes: &ByteBuf| {
            (
                bytes.pieces(),
                bytes.copied().expect("room").as_slice().to_vec(),
            )
        };
        let flat = |bytes: *const z_loaned_bytes_t| {
            crate::bytes::bytes_ref(bytes)
                .and_then(ByteBuf::flat)
                .map(<[u8]>::to_vec)
                .unwrap_or_default()
        };
        let encoding = z_sample_encoding(sample);
        found.payload = read(crate::bytes::bytes_ref(z_sample_payload(sample)).expect("a payload"));
        found.attachment =
            read(crate::bytes::bytes_ref(z_sample_attachment(sample)).expect("an attachment"));
        found.schema = crate::encoding::encoding_view(encoding)
            .and_then(|view| view.schema.map(<[u8]>::to_vec));
        let mut copy = core::mem::zeroed::<z_owned_sample_t>();
        if z_sample_clone(&mut copy, sample) == crate::result::Z_OK {
            let kept = z_sample_loan(&copy);
            found.kept = Some((
                flat(z_sample_payload(kept)),
                flat(z_sample_attachment(kept)),
                crate::encoding::encoding_view(z_sample_encoding(kept))
                    .and_then(|view| view.schema.map(<[u8]>::to_vec))
                    .unwrap_or_default(),
            ));
            z_sample_drop(z_sample_move(&mut copy));
        }
    }

    /// A held sample handed to an advanced subscriber's program lends it each part in one piece, the
    /// schema read where it lies, and a clone kept past the call holds each whole. Turned red by a
    /// marshal that drops a part, or a kept copy that reads a lender's slice past the call
    /// (`SampleParts::write_kept`).
    #[cfg(feature = "advanced")]
    #[test]
    fn a_held_sample_lends_the_program_each_part_in_one_piece() {
        use wz_session_core::reliability::Reliability;
        use wz_session_core::sample::SampleKind;
        let mut found = FoundParts::default();
        let closure = CClosure::uncounted(
            (&mut found as *mut FoundParts).cast::<c_void>(),
            Some(note_parts),
            None,
        );
        let mut sample = SampleRef::new(
            "demo/held",
            b"slice",
            SampleKind::Put,
            Reliability::Reliable,
        );
        sample.attachment = Some(b"att");
        sample.encoding = Some((0x0B, Some(b"s")));
        hand_sample(&closure, &sample);
        drop(closure);
        assert_eq!(
            found,
            FoundParts {
                payload: (1, b"slice".to_vec()),
                attachment: (1, b"att".to_vec()),
                schema: Some(b"s".to_vec()),
                kept: Some((b"slice".to_vec(), b"att".to_vec(), b"s".to_vec())),
            }
        );
    }

    /// How often the C callback of the row tests below was called, and its drop run.
    static ROW_CALLS: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);
    static ROW_DROPS: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

    unsafe extern "C" fn row_call(_sample: *const z_loaned_sample_t, context: *mut c_void) {
        assert_eq!(context as usize, 0x5b, "the program's context");
        ROW_CALLS.fetch_add(1, core::sync::atomic::Ordering::SeqCst);
    }

    unsafe extern "C" fn row_drop(context: *mut c_void) {
        assert_eq!(context as usize, 0x5b, "the program's context");
        ROW_DROPS.fetch_add(1, core::sync::atomic::Ordering::SeqCst);
    }

    /// The callback a subscriber's row holds hands each sample to the program's C callback, with
    /// the program's context, through a shared borrow, and letting it go runs the C drop once.
    /// Turned red by a sink that calls nothing, or one whose drop is not the closure's.
    #[test]
    fn a_subscriber_rows_callback_calls_the_c_closure_it_holds_and_drops_it_once() {
        use core::sync::atomic::Ordering;
        let context = core::ptr::without_provenance_mut::<c_void>(0x5b);
        let closure = CClosure::uncounted(context, Some(row_call), Some(row_drop));
        let sink = subscriber_sink(closure, None);
        let view = HeldView {
            key: "demo/row",
            payload: b"x",
            attachment: b"",
        };
        wz_session_core::callbacks::SampleCallback::hand(&sink, &view.record(), true);
        wz_session_core::callbacks::SampleCallback::hand(&sink, &view.record(), true);
        assert_eq!(ROW_CALLS.load(Ordering::SeqCst), 2, "each sample handed");
        assert_eq!(ROW_DROPS.load(Ordering::SeqCst), 0);
        drop(sink);
        assert_eq!(ROW_DROPS.load(Ordering::SeqCst), 1, "the C drop ran once");
    }

    /// What a C callback read of each sample of a stretch: its payload, and the marshal the cell
    /// it was lent names. Each sample has a cell of its own, so the cell's own place says nothing.
    unsafe extern "C" fn read_stretch(sample: *const z_loaned_sample_t, context: *mut c_void) {
        let read = &mut *context.cast::<Vec<(Vec<u8>, usize)>>();
        let payload = crate::bytes::bytes_ref(z_sample_payload(sample)).expect("a payload");
        let marshal = (*sample.cast::<SampleCell>()).handle.addr();
        read.push((payload.as_slice().to_vec(), marshal));
    }

    /// A stretch whose samples a function writes.
    struct By<F>(F);

    impl<F> By<F> {
        fn step<'s>(step: F) -> Self
        where
            F: FnMut(&mut SampleRef<'s>) -> bool,
        {
            Self(step)
        }
    }

    impl<'s, F: FnMut(&mut SampleRef<'s>) -> bool> wz_session_core::callbacks::SampleStretch<'s>
        for By<F>
    {
        fn next(&mut self, sample: &mut SampleRef<'s>) -> bool {
            (self.0)(sample)
        }
    }

    /// A subscriber's row hands a stretch of samples that differ in their payload to its C
    /// callback through one marshal, its payload read anew for each, in one run of the
    /// program's callbacks for the stretch; a stretch whose step writes no sample hands none.
    /// Turned red by a stretch handed one sample at a time (a run a sample), or by a marshal
    /// whose payload view is not written again.
    #[test]
    fn a_stretch_is_handed_through_one_marshal_marked_once() {
        use wz_session_core::callbacks::SampleCallback;
        let mut read: Vec<(Vec<u8>, usize)> = Vec::new();
        let context = core::ptr::from_mut(&mut read).cast::<c_void>();
        let sink = subscriber_sink(CClosure::uncounted(context, Some(read_stretch), None), None);
        let payloads: [&[u8]; 3] = [b"one", b"two-two", b"3"];
        let mut sample = SampleRef::new(
            "demo/run",
            b"unsaid",
            SampleKind::Put,
            Reliability::Reliable,
        );
        let mut at = 0;
        let runs = crate::ffi::InCallback::runs();
        let rest = By::step(|sample| {
            let Some(payload) = payloads.get(at) else {
                return false;
            };
            at += 1;
            sample.payload = payload;
            true
        });
        sink.hand_each(&mut sample, true, rest);
        assert_eq!(
            crate::ffi::InCallback::runs(),
            runs + 1,
            "one run for the stretch"
        );
        let heard: Vec<&[u8]> = read.iter().map(|(payload, _)| payload.as_slice()).collect();
        assert_eq!(heard, payloads, "each sample's payload, in order");
        assert!(
            read.iter().all(|&(_, lent)| lent == read[0].1),
            "one marshal lent for the stretch"
        );
        // SAFETY: the vector the sink's context points at, emptied through that pointer: a borrow
        // of it by name would end the pointer the sink calls with.
        unsafe { (*context.cast::<Vec<(Vec<u8>, usize)>>()).clear() };
        sink.hand_each(&mut sample, true, By::step(|_| false));
        assert!(read.is_empty(), "none is written");
        drop(sink);
    }

    /// What a C callback read of each sample of a stretch through every accessor.
    unsafe extern "C" fn read_each(sample: *const z_loaned_sample_t, context: *mut c_void) {
        let mut read = ReadSample::default();
        // SAFETY: the sample is the one lent to this call, and the context `read_sample`'s own.
        unsafe { read_sample(sample, core::ptr::from_mut(&mut read).cast()) };
        // SAFETY: the test's vector, which the calls of its stretch alone write.
        unsafe { (*context.cast::<Vec<ReadSample>>()).push(read) };
    }

    /// Each sample of a stretch is read through the accessors as what it says itself, its time,
    /// its encoding and its attachment as its payload, though every view was asked for of the one
    /// before it. Turned red by a view written of one sample and handed for the next
    /// ([`SampleMarshal::forget_views`]).
    #[test]
    fn a_stretchs_samples_are_each_read_as_what_they_say() {
        use wz_session_core::callbacks::SampleCallback;
        let clock = [0x42_u8; 16];
        let another = [0x43_u8; 16];
        type Parts<'p> = (
            Option<(u64, &'p [u8])>,
            Option<(u32, Option<&'p [u8]>)>,
            Option<&'p [u8]>,
        );
        let each: [Parts<'_>; 4] = [
            (Some((5, &clock)), Some((13, Some(b"one"))), Some(b"first")),
            (
                Some((6, &another)),
                Some((15, Some(b"two"))),
                Some(b"second"),
            ),
            (Some((7, &clock)), Some((12, None)), Some(b"")),
            (None, None, None),
        ];
        let mut read: Vec<ReadSample> = Vec::new();
        let context = core::ptr::from_mut(&mut read).cast::<c_void>();
        let sink = subscriber_sink(CClosure::uncounted(context, Some(read_each), None), None);
        let mut sample = SampleRef::new("demo/run", b"v", SampleKind::Put, Reliability::Reliable);
        let mut at = 0;
        let rest = By::step(|sample| {
            let Some(parts) = each.get(at) else {
                return false;
            };
            at += 1;
            (sample.timestamp, sample.encoding, sample.attachment) = *parts;
            true
        });
        sink.hand_each(&mut sample, true, rest);
        drop(sink);
        assert_eq!(read.len(), each.len());
        for (read, (timestamp, encoding, attachment)) in read.iter().zip(each) {
            assert_eq!(read.key, "demo/run");
            assert_eq!(read.payload.as_deref(), Some(&b"v"[..]));
            assert_eq!(
                read.timestamp.as_ref().map(|(time, id)| (*time, &id[..])),
                timestamp
            );
            assert_eq!(
                read.encoding
                    .as_ref()
                    .map(|(packed, schema)| (*packed, schema.as_deref())),
                encoding
            );
            assert_eq!(
                read.attachment.as_deref(),
                Some(attachment.unwrap_or_default())
            );
        }
    }

    /// What a C callback read of the sample it was handed, through the program's accessors.
    #[derive(Debug, Default, PartialEq)]
    struct ReadSample {
        calls: usize,
        key: String,
        payload: Option<Vec<u8>>,
        attachment: Option<Vec<u8>>,
        kind: z_sample_kind_t,
        /// The packed id and the schema; `None` when the accessor lent the default encoding.
        encoding: Option<(u32, Option<Vec<u8>>)>,
        timestamp: Option<(u64, [u8; 16])>,
        source: Option<([u8; 16], u32, u32)>,
    }

    unsafe extern "C" fn read_sample(sample: *const z_loaned_sample_t, context: *mut c_void) {
        let read = &mut *context.cast::<ReadSample>();
        read.calls += 1;
        read.key = crate::keyexpr::keyexpr_str(z_sample_keyexpr(sample))
            .expect("a key")
            .to_owned();
        read.payload = crate::bytes::bytes_ref(z_sample_payload(sample))
            .map(|bytes| bytes.as_slice().to_vec());
        read.attachment = crate::bytes::bytes_ref(z_sample_attachment(sample))
            .map(|bytes| bytes.as_slice().to_vec());
        read.kind = z_sample_kind(sample);
        let encoding = z_sample_encoding(sample);
        read.encoding = (!core::ptr::eq(encoding, crate::encoding::z_encoding_loan_default()))
            .then(|| {
                let hint = crate::encoding::encoding_view(encoding).expect("an encoding");
                (hint.packed_id, hint.schema.map(<[u8]>::to_vec))
            });
        let timestamp = z_sample_timestamp(sample);
        read.timestamp = (!timestamp.is_null()).then(|| {
            (
                z_timestamp_ntp64_time(timestamp),
                z_timestamp_id(timestamp).id,
            )
        });
        let info = sample_marshal(sample).expect("a sample").source_info_view();
        read.source = (!info.is_null()).then(|| {
            let id = z_source_info_id(info);
            (id.zid.id, id.eid, z_source_info_sn(info))
        });
    }

    /// A subscriber's row hands its C callback a sample whose accessors read what the record holds:
    /// its key, payload, attachment, kind, encoding, timestamp and source, and, of a record that
    /// carries none of them, the empty attachment, the default encoding and no timestamp or source;
    /// a callback not to see timestamps is shown none. Turned red by a hand-out that passes the
    /// program another pointer or context, or a sample marshal one of whose views reads another
    /// part.
    #[test]
    fn a_subscriber_callback_reads_through_its_accessors_what_the_record_holds() {
        let info = wz_session_core::sample::SourceInfo::new(&[0x21; 16], 7, 9);
        let clock = [0x42_u8; 16];
        let full = SampleRef {
            attachment: Some(&b"attachment"[..]),
            encoding: Some((11, Some(&b"schema"[..]))),
            timestamp: Some((0x1234_5678, &clock[..])),
            source_info: Some(info.view()),
            ..SampleRef::new(
                "demo/read/full",
                b"payload",
                SampleKind::Put,
                Reliability::Reliable,
            )
        };
        let bare = SampleRef::new(
            "demo/read/bare",
            b"",
            SampleKind::Del,
            Reliability::BestEffort,
        );
        let mut read = ReadSample::default();
        let context = (&mut read as *mut ReadSample).cast::<c_void>();
        let sink = subscriber_sink(CClosure::uncounted(context, Some(read_sample), None), None);
        let hand = |sample: &SampleRef<'_>, shows_timestamp: bool| {
            wz_session_core::callbacks::SampleCallback::hand(&sink, sample, shows_timestamp);
            // SAFETY: the context is `read`, which the callback wrote and returned from.
            unsafe { core::mem::take(&mut *context.cast::<ReadSample>()) }
        };
        assert_eq!(
            hand(&full, true),
            ReadSample {
                calls: 1,
                key: "demo/read/full".to_owned(),
                payload: Some(b"payload".to_vec()),
                attachment: Some(b"attachment".to_vec()),
                kind: Z_SAMPLE_KIND_PUT,
                encoding: Some((11, Some(b"schema".to_vec()))),
                timestamp: Some((0x1234_5678, clock)),
                source: cfg!(feature = "unstable-api").then_some(([0x21; 16], 7, 9)),
            }
        );
        assert_eq!(
            hand(&full, false).timestamp,
            None,
            "a callback not to see timestamps"
        );
        assert_eq!(
            hand(&bare, true),
            ReadSample {
                calls: 1,
                key: "demo/read/bare".to_owned(),
                payload: Some(Vec::new()),
                attachment: Some(Vec::new()),
                kind: Z_SAMPLE_KIND_DELETE,
                encoding: None,
                timestamp: None,
                source: None,
            }
        );
        drop(sink);
    }

    /// No entity's block counts its session's engine: a publisher and a querier hold it weakly in
    /// their handles and their write filters not at all, and a matching listener, a liveliness token
    /// and a queryable, whose blocks hold their entity's handle, hold it weakly too; no declaration
    /// adds a count, and no undeclaration takes one. Turned red by a write filter that holds the
    /// engine again (`WriteFilter`), a handle that counts it (`FilterHandle`,
    /// `EntityHandle`), or an undeclaration that gives back a count it never took.
    #[cfg(all(
        feature = "peer",
        feature = "query",
        feature = "queryable",
        feature = "liveliness"
    ))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn no_entity_counts_its_engine() {
        use crate::liveliness::{
            z_liveliness_declare_token, z_liveliness_token_move, z_liveliness_undeclare_token,
            z_owned_liveliness_token_t,
        };
        use crate::matching::{
            z_closure_matching_status, z_closure_matching_status_move, z_matching_listener_move,
            z_matching_status_t, z_owned_closure_matching_status_t, z_owned_matching_listener_t,
            z_publisher_declare_matching_listener, z_undeclare_matching_listener,
        };
        use crate::querier::{
            z_declare_querier, z_owned_querier_t, z_querier_move, z_undeclare_querier,
        };
        use crate::query::{
            z_closure_query, z_closure_query_move, z_declare_queryable, z_owned_closure_query_t,
            z_owned_queryable_t, z_queryable_move, z_undeclare_queryable,
        };
        use crate::session::{
            engine_held, listening_on_loopback, z_session_drop, z_session_loan, z_session_move,
            EngineHold,
        };

        unsafe extern "C" fn ignore(_status: *const z_matching_status_t, _context: *mut c_void) {}

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned_session = unsafe { z_session_loan(&session) };
        // SAFETY: as above.
        let handle =
            unsafe { session_handle(loaned_session) }.expect("an open session has its handle");
        let engine = engine_held(handle).clone();
        let before = EngineHold::holders(&engine);
        let counted = || EngineHold::holders(&engine) - before;
        let key = "demo/places/one";
        let caller = z_loaned_keyexpr_t::borrowed(key.as_ptr(), key.len());
        // SAFETY: every pointer is to a live value of this frame; null options are pico's
        // defaults; each entity is let go of once, through its moved owned value.
        unsafe {
            let mut publisher: z_owned_publisher_t = core::mem::zeroed();
            assert_eq!(
                z_declare_publisher(loaned_session, &mut publisher, &caller, core::ptr::null()),
                Z_OK
            );
            assert_eq!(counted(), 0, "the publisher's handle holds none");
            let mut status: z_owned_closure_matching_status_t = core::mem::zeroed();
            assert_eq!(
                z_closure_matching_status(&mut status, Some(ignore), None, core::ptr::null_mut()),
                Z_OK
            );
            let mut listener: z_owned_matching_listener_t = core::mem::zeroed();
            assert_eq!(
                z_publisher_declare_matching_listener(
                    z_publisher_loan(&publisher),
                    &mut listener,
                    z_closure_matching_status_move(&mut status),
                ),
                Z_OK
            );
            assert_eq!(counted(), 0, "the listener's handle holds none");
            assert_eq!(
                z_undeclare_matching_listener(z_matching_listener_move(&mut listener)),
                Z_OK
            );
            assert_eq!(
                counted(),
                0,
                "nor does the listener's undeclaration take one"
            );
            assert_eq!(
                z_undeclare_publisher(z_publisher_move(&mut publisher)),
                Z_OK
            );
            assert_eq!(counted(), 0, "and the publisher's undeclaration takes none");

            let mut querier: z_owned_querier_t = core::mem::zeroed();
            assert_eq!(
                z_declare_querier(loaned_session, &mut querier, &caller, core::ptr::null_mut()),
                Z_OK
            );
            assert_eq!(counted(), 0, "the querier's handle holds none");
            assert_eq!(z_undeclare_querier(z_querier_move(&mut querier)), Z_OK);
            assert_eq!(counted(), 0, "and its undeclaration takes none");

            let mut token: z_owned_liveliness_token_t = core::mem::zeroed();
            assert_eq!(
                z_liveliness_declare_token(loaned_session, &mut token, &caller, core::ptr::null()),
                Z_OK
            );
            assert_eq!(counted(), 0, "the token's handle holds none");
            assert_eq!(
                z_liveliness_undeclare_token(z_liveliness_token_move(&mut token)),
                Z_OK
            );
            assert_eq!(counted(), 0, "and its undeclaration takes none");

            let mut answer: z_owned_closure_query_t = core::mem::zeroed();
            assert_eq!(
                z_closure_query(&mut answer, None, None, core::ptr::null_mut()),
                Z_OK
            );
            let mut queryable: z_owned_queryable_t = core::mem::zeroed();
            assert_eq!(
                z_declare_queryable(
                    loaned_session,
                    &mut queryable,
                    &caller,
                    z_closure_query_move(&mut answer),
                    core::ptr::null(),
                ),
                Z_OK
            );
            assert_eq!(counted(), 0, "the queryable's handle holds none");
            assert_eq!(
                z_undeclare_queryable(z_queryable_move(&mut queryable)),
                Z_OK
            );
            assert_eq!(counted(), 0, "and its undeclaration takes none");
        }
        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// A publisher whose session closed answers its key as zenoh-pico's does, which keeps it, and
    /// matches nothing under the null id. Turned red by a key no longer lent, a closed session
    /// read as one that matches, or its zid told with an eid of none.
    #[cfg(all(feature = "peer", feature = "link-tcp"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_closed_sessions_publisher_keeps_its_key_and_matches_nothing() {
        use crate::matching::{z_matching_status_t, z_publisher_get_matching_status};
        use crate::session::{
            listening_on_loopback, z_close, z_publisher_keyexpr, z_session_drop, z_session_loan,
            z_session_loan_mut, z_session_move,
        };
        let mut session = listening_on_loopback();
        let key = "demo/closed/pub";
        let caller = z_loaned_keyexpr_t::borrowed(key.as_ptr(), key.len());
        let mut publisher = z_owned_publisher_t::null_value();
        // SAFETY: every pointer is live; null options are pico's defaults; the publisher and the
        // session are let go of once, through their moved owned values.
        unsafe {
            let declared = z_declare_publisher(
                z_session_loan(&session),
                &mut publisher,
                &caller,
                core::ptr::null(),
            );
            assert_eq!(declared, Z_OK);
            assert_eq!(
                z_close(z_session_loan_mut(&mut session), core::ptr::null()),
                Z_OK
            );
            let loaned = z_publisher_loan(&publisher);
            assert_eq!(
                crate::keyexpr::keyexpr_str(z_publisher_keyexpr(loaned)),
                Some(key)
            );
            let mut status = z_matching_status_t { matching: true };
            assert_eq!(z_publisher_get_matching_status(loaned, &mut status), Z_OK);
            assert!(!status.matching, "a closed session reaches no subscriber");
            #[cfg(feature = "unstable-api")]
            {
                let id = crate::session::z_publisher_id(loaned);
                assert_eq!((id.zid.id, id.eid), ([0; 16], 0), "the null id");
            }
            z_undeclare_publisher(z_publisher_move(&mut publisher));
            z_session_drop(z_session_move(&mut session));
        }
    }

    /// A publisher kept past its session keeps none of its engine: the session's drop drops the
    /// engine, and then a put is refused with `Z_ERR_SESSION_CLOSED` as zenoh-pico's put answers
    /// with no session, its key is lent as zenoh-pico's publisher lends its own, and a key made of a
    /// loan taken before the drop is its text alone, a matching status is refused with
    /// `Z_ERR_SESSION_CLOSED`,
    /// a matching listener with `Z_ERR_GENERIC` as pico refuses it, its closure let go of, and the
    /// undeclaration answers `Z_OK` and leaves the block null. Turned red by a handle that counts
    /// the engine (`EngineHold::weak` in `door::write_handle`): the engine then stands past
    /// the session's drop; by a key lent of a held engine alone (`FilterHandle::loaned_keyexpr`);
    /// and by a key made of the loan that counts the engine that went
    /// (`DeclaredKeyexpr::standing_engine`).
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn a_publisher_kept_past_its_session_keeps_none_of_its_engine() {
        use crate::matching::{
            z_closure_matching_status, z_closure_matching_status_move, z_matching_status_t,
            z_owned_closure_matching_status_t, z_publisher_declare_matching_listener,
            z_publisher_get_matching_status,
        };
        use crate::session::{
            engine_held, listening_on_loopback, z_publisher_keyexpr, z_session_drop,
            z_session_loan, z_session_move, EngineHold,
        };

        unsafe extern "C" fn ignore(_status: *const z_matching_status_t, _context: *mut c_void) {}

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned_session = unsafe { z_session_loan(&session) };
        // SAFETY: as above.
        let handle =
            unsafe { session_handle(loaned_session) }.expect("an open session has its handle");
        let engine = EngineHold::weak(engine_held(handle));
        let key = "demo/past/pub";
        let caller = z_loaned_keyexpr_t::borrowed(key.as_ptr(), key.len());
        let mut publisher = z_owned_publisher_t::null_value();
        // SAFETY: every pointer is live; null options are pico's defaults; the publisher is let go
        // of once, through its moved owned value.
        unsafe {
            assert_eq!(
                z_declare_publisher(loaned_session, &mut publisher, &caller, core::ptr::null()),
                Z_OK
            );
            let loaned = z_publisher_loan(&publisher);
            let lent = z_publisher_keyexpr(loaned);
            assert_eq!(
                crate::keyexpr::keyexpr_str(lent),
                Some(key),
                "CONTROL: the publisher lends its key while its session stands"
            );
            let mut status = z_matching_status_t { matching: true };
            assert_eq!(z_publisher_get_matching_status(loaned, &mut status), Z_OK);
            z_session_drop(z_session_move(&mut session));
            assert!(
                engine.hold().is_none(),
                "the session's drop dropped its engine"
            );
            let mut payload = z_owned_bytes_t::null_value();
            let copied = crate::bytes::z_bytes_copy_from_buf(&mut payload, b"late".as_ptr(), 4);
            assert_eq!(copied, Z_OK);
            assert_eq!(
                z_publisher_put(
                    loaned,
                    crate::bytes::z_bytes_move(&mut payload),
                    core::ptr::null()
                ),
                Z_ERR_SESSION_CLOSED
            );
            assert_eq!(z_publisher_keyexpr(loaned), lent, "the same loan");
            assert_eq!(crate::keyexpr::keyexpr_str(lent), Some(key));
            let mut copy: crate::abi::z_owned_keyexpr_t = core::mem::zeroed();
            assert_eq!(crate::keyexpr::z_keyexpr_clone(&mut copy, lent), Z_OK);
            assert!(engine.hold().is_none(), "the copy holds no engine");
            assert_eq!(
                z_publisher_get_matching_status(loaned, &mut status),
                Z_ERR_SESSION_CLOSED
            );
            let mut closure: z_owned_closure_matching_status_t = core::mem::zeroed();
            assert_eq!(
                z_closure_matching_status(&mut closure, Some(ignore), None, core::ptr::null_mut()),
                Z_OK
            );
            assert_eq!(
                z_publisher_declare_matching_listener(
                    loaned,
                    core::ptr::null_mut(),
                    z_closure_matching_status_move(&mut closure),
                ),
                Z_ERR_GENERIC
            );
            assert_eq!(
                z_undeclare_publisher(z_publisher_move(&mut publisher)),
                Z_OK
            );
            assert!(publisher.handle.is_null(), "the block is null");
            assert_eq!(
                crate::keyexpr::keyexpr_str(crate::keyexpr::z_keyexpr_loan(&copy)),
                Some(key),
                "the copy is its own"
            );
            crate::keyexpr::z_keyexpr_drop(crate::keyexpr::z_keyexpr_move(&mut copy));
        }
    }

    /// An undeclaration after its session's close answers what zenoh-pico's does: a liveliness
    /// token, an entity whose undeclaration asks its session, `Z_ERR_SESSION_CLOSED`; a publisher,
    /// whose undeclaration asks nothing of it, `Z_OK`; a second undeclaration, a gravestone,
    /// `Z_OK` for the token and `Z_ERR_ENTITY_UNKNOWN` for the publisher. Turned red by an
    /// entity's release that answers `Z_OK` for one the close had ended (`Retraction::Closed` in
    /// `retraction_code`), or by a row of the two that names the other's code for a gravestone.
    #[cfg(all(feature = "peer", feature = "liveliness"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn an_undeclaration_after_its_sessions_close_answers_what_pico_does() {
        use crate::liveliness::{
            z_liveliness_declare_token, z_liveliness_token_move, z_liveliness_undeclare_token,
            z_owned_liveliness_token_t,
        };
        use crate::result::{Z_ERR_ENTITY_UNKNOWN, Z_ERR_SESSION_CLOSED};
        use crate::session::{
            listening_on_loopback, z_close, z_session_drop, z_session_loan, z_session_loan_mut,
            z_session_move,
        };

        let mut session = listening_on_loopback();
        let key = "demo/closed/one";
        let caller = z_loaned_keyexpr_t::borrowed(key.as_ptr(), key.len());
        // SAFETY: every pointer is to a live value of this frame; null options are pico's
        // defaults; each entity's block is let go of through its moved owned value.
        unsafe {
            let loaned_session = z_session_loan(&session);
            let mut token: z_owned_liveliness_token_t = core::mem::zeroed();
            assert_eq!(
                z_liveliness_declare_token(loaned_session, &mut token, &caller, core::ptr::null()),
                Z_OK
            );
            let mut publisher: z_owned_publisher_t = core::mem::zeroed();
            assert_eq!(
                z_declare_publisher(loaned_session, &mut publisher, &caller, core::ptr::null()),
                Z_OK
            );
            assert_eq!(
                z_close(z_session_loan_mut(&mut session), core::ptr::null()),
                Z_OK
            );
            assert_eq!(
                z_liveliness_undeclare_token(z_liveliness_token_move(&mut token)),
                Z_ERR_SESSION_CLOSED,
                "the close had ended the token"
            );
            assert_eq!(
                z_undeclare_publisher(z_publisher_move(&mut publisher)),
                Z_OK,
                "pico's publisher asks nothing of its session"
            );
            assert_eq!(
                z_liveliness_undeclare_token(z_liveliness_token_move(&mut token)),
                Z_OK,
                "a gravestone, which holds nothing to retract"
            );
            assert_eq!(
                z_liveliness_undeclare_token(core::ptr::null_mut()),
                crate::result::Z_ERR_NULL,
                "no token is named"
            );
            assert_eq!(
                z_undeclare_publisher(z_publisher_move(&mut publisher)),
                Z_ERR_ENTITY_UNKNOWN,
                "a gravestone"
            );
            z_session_drop(z_session_move(&mut session));
        }
    }

    /// What `z_subscriber_keyexpr` lends is the key the session's record of the subscription keeps:
    /// its bytes, and the declaration of the subscription's own key, which the record holds once
    /// the door let its own hold go. A key copied from the loan is one more holder of that
    /// declaration, counted at its row and given back with the copy, and is refused, making
    /// nothing, when the count holds as many as it can. The loan stands until the subscription is
    /// retracted, when the record and its key go.
    ///
    /// Turned red by a loan bound to a copy the door keeps (the address), a loan that names no
    /// declaration (slot 2, the wire), a copy that takes no hold of its own or gives none back (the
    /// count), a copy made past a full count, or a record whose hold of the declaration outlives
    /// the retraction.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn a_subscribers_lent_key_is_the_sessions_record_and_a_copy_holds_its_declaration() {
        use crate::abi::z_owned_keyexpr_t;
        use crate::keyexpr::{
            z_internal_keyexpr_check, z_keyexpr_clone, z_keyexpr_drop, z_keyexpr_loan,
            z_keyexpr_move,
        };
        use crate::session::{
            engine_held, listening_on_loopback, z_session_drop, z_session_loan, z_session_move,
        };

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let handle = unsafe { session_handle(z_session_loan(&session)) }
            .expect("an open session has its handle");
        let engine = engine_held(handle).clone();
        let key = "demo/lent/sub/**";
        let caller = z_loaned_keyexpr_t::borrowed(key.as_ptr(), key.len());
        // SAFETY: an owned subscriber of zero bits is null.
        let mut owned: z_owned_subscriber_t = unsafe { core::mem::zeroed() };
        // SAFETY: every pointer is to a live value of this frame; the closure calls nothing.
        unsafe {
            let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
            assert_eq!(
                z_closure_sample(&mut closure, None, None, core::ptr::null_mut()),
                Z_OK
            );
            assert_eq!(
                z_declare_subscriber(
                    z_session_loan(&session),
                    &mut owned,
                    &caller,
                    z_closure_sample_move(&mut closure),
                    core::ptr::null(),
                ),
                Z_OK
            );
        }
        // SAFETY: the block is this frame's.
        let loaned = unsafe { z_subscriber_loan(&owned) };
        // SAFETY: the block holds the subscriber's handle until it is let go of below.
        let row = unsafe { crate::entity_handle::entity_of(loaned.cast()) }
            .expect("the block holds its handle")
            .row();
        let shared = crate::session::EngineHold::as_ref(&engine);
        // SAFETY: the loan is live until the subscriber is let go of below.
        let lent = unsafe { crate::session::z_subscriber_keyexpr(loaned) };
        // SAFETY: as above; the door wrote the loan's owner, so it reads as a key of the session.
        let record = unsafe { crate::keyexpr::declared_of(lent) }
            .expect("the record's key names its session");
        let held = record
            .held_on(shared, wz_session_core::link_restriction::RowLinks::ANY)
            .expect("the record holds the own declaration");
        let (own_row, mapping) = (
            held.declaration.row.expect("the declaration's row"),
            held.declaration.id,
        );
        assert_eq!(
            wz_capi_port::KeyHolds::declared_prefix(shared, own_row, key),
            Some((mapping, held.prefix_len)),
            "CONTROL: the record's hold keeps the declaration standing"
        );
        assert_eq!(
            held.prefix_len,
            "demo/lent/sub".len(),
            "the key's non-wild start"
        );
        // SAFETY: the loan is live until the subscriber is let go of below, and the row its slot 2
        // names stands while the record holds the declaration.
        unsafe {
            assert_eq!(
                lent.cast::<usize>(),
                wz_capi_port::SessionApi::entity_key_loan(shared, row)
                    .expect("the row's words")
                    .as_ptr()
                    .cast::<usize>()
                    .cast_const(),
                "the loan lies in the row's own words"
            );
            assert_ne!((*lent)._start, key.as_ptr(), "not the caller's bytes");
            assert_eq!(crate::keyexpr::keyexpr_str(lent), Some(key));
            assert_eq!(
                (*lent)._handle,
                record.row_address(),
                "slot 2 names the declaration's row, with no mark of a view's"
            );
            let wire = crate::keyexpr::wire_key_of(&*lent, shared);
            assert_eq!(
                wire.mapping_id, mapping,
                "named on the wire by the declaration"
            );

            let count = record.facts().expect("its row").count();
            let holds = count.holds();
            let mut copy = z_owned_keyexpr_t::null_value();
            assert_eq!(z_keyexpr_clone(&mut copy, lent), Z_OK);
            assert_eq!(
                Some(count.holds()),
                holds.checked_add(1),
                "the copy holds it, read where the row holds the declaration"
            );
            assert_eq!(
                (*z_keyexpr_loan(&copy))._handle,
                record.row_address(),
                "at its row"
            );
            assert_eq!(
                crate::keyexpr::keyexpr_str(z_keyexpr_loan(&copy)),
                Some(key)
            );
            z_keyexpr_drop(z_keyexpr_move(&mut copy));
            assert_eq!(count.holds(), holds, "the copy gave its hold back");

            let taken = core::iter::from_fn(|| count.retain(own_row).ok()).count();
            let mut refused = z_owned_keyexpr_t::null_value();
            assert_eq!(
                z_keyexpr_clone(&mut refused, lent),
                crate::result::Z_ERR_OVERFLOW,
                "no copy past a full count"
            );
            assert!(!z_internal_keyexpr_check(&refused), "nothing is made");
            for _ in 0..taken {
                count.release_shared(own_row);
            }
            assert_eq!(count.holds(), holds, "CONTROL: the test's holds went back");
        }
        // SAFETY: the subscriber made above, let go of once here.
        unsafe { z_subscriber_drop(z_subscriber_move(&mut owned)) };
        assert_eq!(
            wz_capi_port::KeyHolds::declared_prefix(shared, own_row, key),
            None,
            "retracted, the record and its hold of the key are gone: the declaration went with them"
        );
        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// What `z_publisher_keyexpr` lends is the key the publisher's filter's row keeps, in the
    /// row's own words: its bytes, not the caller's, and the declaration made for the whole key,
    /// which the row alone holds once the door let its own hold go. A key copied from the loan is
    /// one more holder of that declaration, counted at its row and given back with the copy.
    ///
    /// Turned red by a door that keeps its own hold (the count of one), a loan bound to a copy the
    /// caller's text or the door keeps, or lying anywhere but the row's words (the address), a loan
    /// that names no declaration (the wire), or a copy that takes no hold of its own or gives none
    /// back.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn a_publishers_lent_key_is_the_records_and_a_copy_holds_its_declaration() {
        use crate::abi::z_owned_keyexpr_t;
        use crate::keyexpr::{z_keyexpr_clone, z_keyexpr_drop, z_keyexpr_loan, z_keyexpr_move};
        use crate::session::{
            engine_held, listening_on_loopback, z_session_drop, z_session_loan, z_session_move,
        };

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned_session = unsafe { z_session_loan(&session) };
        // SAFETY: as above.
        let handle =
            unsafe { session_handle(loaned_session) }.expect("an open session has its handle");
        let engine = engine_held(handle).clone();
        let shared = crate::session::EngineHold::as_ref(&engine);
        let key = "demo/lent/pub";
        let caller = z_loaned_keyexpr_t::borrowed(key.as_ptr(), key.len());
        let mut owned = z_owned_publisher_t::null_value();
        // SAFETY: every pointer is live; null options are pico's defaults.
        let code =
            unsafe { z_declare_publisher(loaned_session, &mut owned, &caller, core::ptr::null()) };
        assert_eq!(code, Z_OK);
        let loaned = &owned as *const z_owned_publisher_t as *const z_loaned_publisher_t;
        // SAFETY: the loan is live until the publisher is undeclared below, and the row its slot 2
        // names stands while the record holds the declaration.
        unsafe {
            let lent = crate::session::z_publisher_keyexpr(loaned);
            assert_eq!(crate::keyexpr::keyexpr_str(lent), Some(key));
            assert_ne!(
                (*lent)._start,
                key.as_ptr(),
                "the record's text, not the caller's"
            );
            let handle = filtered_at(loaned.cast()).expect("declared");
            let words = handle
                .entity()
                .key_loan(&engine)
                .expect("the filter's words");
            assert_eq!(
                lent.cast::<usize>(),
                words.as_ptr().cast::<usize>().cast_const(),
                "the loan lies in the filter's row"
            );
            let at = (*lent)._handle;
            let facts = at.expect("the loan names the declaration's row").as_ref();
            let wire = crate::keyexpr::wire_key_of(&*lent, shared);
            assert_ne!(wire.mapping_id, 0, "named on the wire by the declaration");
            assert_eq!(
                wire.names_in(key),
                (wire.mapping_id, None),
                "the declaration covers the whole key"
            );

            let count = facts.count();
            assert_eq!(
                facts.id(),
                wire.mapping_id,
                "the declaration the wire names"
            );
            assert_eq!(count.holds(), 1, "the record alone holds it");
            let mut copy = z_owned_keyexpr_t::null_value();
            assert_eq!(z_keyexpr_clone(&mut copy, lent), Z_OK);
            assert_eq!(count.holds(), 2, "the copy holds it");
            assert_eq!((*z_keyexpr_loan(&copy))._handle, at, "at its row");
            z_keyexpr_drop(z_keyexpr_move(&mut copy));
            assert_eq!(count.holds(), 1, "the copy gave its hold back");
        }
        // SAFETY: the publisher declared above, a moved publisher being its owned one.
        let code = unsafe {
            z_undeclare_publisher(
                &mut owned as *mut z_owned_publisher_t as *mut z_moved_publisher_t,
            )
        };
        assert_eq!(code, Z_OK);
        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// A publisher's bits are read back as they were written, for every level each QoS takes and
    /// an encoding or none, the largest packed id an encoding of 16 bits and its schema's mark
    /// make among them; a packed id past the bits is refused, not cut. Turned red by two fields
    /// that share a bit, a field cut short, or an encoding read where none was declared.
    #[test]
    fn a_publishers_bits_read_back_as_they_were_written() {
        use wz_session_core::qos::{CongestionControl, Priority};
        let largest = u32::from(u16::MAX) << 1 | 1;
        let mut each = 0usize;
        for priority in 0..8 {
            for congestion_control in [
                CongestionControl::Drop,
                CongestionControl::Block,
                CongestionControl::BlockFirst,
            ] {
                for (is_express, reliability) in [
                    (false, Reliability::BestEffort),
                    (true, Reliability::Reliable),
                ] {
                    for destination in [Locality::Any, Locality::SessionLocal, Locality::Remote] {
                        for encoding in [None, Some(0), Some(1), Some(largest)] {
                            let levels = QosLevels {
                                congestion_control,
                                priority: Priority::from_wire(priority),
                                is_express,
                                reliability,
                                destination,
                            };
                            let bits = PublisherBits::of(levels, encoding).expect("fits");
                            assert_eq!((bits.levels(), bits.encoding()), (levels, encoding));
                            each += 1;
                        }
                    }
                }
            }
        }
        assert_eq!(
            each,
            8 * 3 * 2 * 3 * 4,
            "CONTROL: every combination was read"
        );
        let levels = QosLevels::stated(
            crate::qos::Z_PRIORITY_DEFAULT,
            crate::qos::Z_CONGESTION_CONTROL_DROP,
            false,
            Z_RELIABILITY_RELIABLE,
            Locality::Any,
        )
        .expect("named levels");
        let widest = (1 << ENCODING_BITS) - 1;
        let bits = PublisherBits::of(levels, Some(widest)).expect("the widest id the bits keep");
        assert_eq!(bits.encoding(), Some(widest));
        assert_eq!(
            PublisherBits::of(levels, Some(1 << ENCODING_BITS)),
            None,
            "refused"
        );
    }

    /// Whether a publisher timestamps its writes, whether it takes a matching listener, and whether
    /// a record says more of what it sends are each kept in a bit of its own: set and cleared, it leaves the QoS, the encoding, the
    /// retry bit and the other as they were, the widest encoding id among them, and it is read
    /// back as it was set. Turned red by the bit laid over another field's,
    /// or an encoding read with the bit in it.
    #[cfg(feature = "publisher-settings")]
    #[test]
    fn a_publishers_timestamp_bit_lies_apart_from_its_other_settings() {
        let levels = QosLevels::stated(
            crate::qos::Z_PRIORITY_DEFAULT,
            crate::qos::Z_CONGESTION_CONTROL_BLOCK,
            true,
            Z_RELIABILITY_RELIABLE,
            Locality::Remote,
        )
        .expect("named levels");
        for encoding in [None, Some(0), Some((1 << ENCODING_BITS) - 1)] {
            let bits = PublisherBits::of(levels, encoding).expect("fits");
            assert!(!bits.timestamps(), "a publisher is declared stamping none");
            let stamping = bits.timestamping(true);
            assert_eq!((stamping.levels(), stamping.timestamps()), (levels, true));
            assert_eq!(stamping.encoding(), encoding);
            assert!(stamping.matching(), "a publisher is declared taking one");
            let refusing = stamping.taking_matching(false);
            assert!(!refusing.matching() && refusing.timestamps());
            assert_eq!((refusing.levels(), refusing.encoding()), (levels, encoding));
            assert_eq!(refusing.taking_matching(true), stamping, "set again");
            #[cfg(wz_publisher_record)]
            {
                assert!(!stamping.records(), "nor keeping a record");
                let recording = stamping.recording(true);
                assert!(recording.records() && recording.timestamps());
                assert_eq!(
                    (recording.levels(), recording.encoding()),
                    (levels, encoding)
                );
                assert_eq!(recording.recording(false), stamping, "cleared again");
            }
            #[cfg(feature = "publish-retry")]
            assert!(!stamping.admits_retry());
            assert_eq!(stamping.timestamping(false), bits, "cleared again");
        }
    }

    /// Whether a publisher's session lets a publish state a retry is kept in a bit of its own:
    /// set and cleared, it leaves the QoS and the encoding as they were, the widest encoding id
    /// among them, and it is read back as it was set. Turned red by the bit laid over the
    /// encoding's id (`ENCODING_BITS`), or an encoding read with the bit in it.
    #[cfg(feature = "publish-retry")]
    #[test]
    fn a_publishers_retry_bit_lies_apart_from_its_encoding() {
        let levels = QosLevels::stated(
            crate::qos::Z_PRIORITY_DEFAULT,
            crate::qos::Z_CONGESTION_CONTROL_BLOCK,
            true,
            Z_RELIABILITY_RELIABLE,
            Locality::Remote,
        )
        .expect("named levels");
        for encoding in [None, Some(0), Some((1 << ENCODING_BITS) - 1)] {
            let bits = PublisherBits::of(levels, encoding).expect("fits");
            assert!(
                !bits.admits_retry(),
                "a publisher is declared admitting none"
            );
            let admitting = bits.admitting_retry(true);
            assert!(admitting.admits_retry());
            assert_eq!(
                (admitting.levels(), admitting.encoding()),
                (levels, encoding)
            );
            assert_eq!(admitting.admitting_retry(false), bits, "cleared again");
        }
    }

    /// Whether a publisher's session lets a write be addressed to a set of nodes is kept in a bit
    /// of its own: set and cleared, it leaves the QoS, the encoding (the widest id the bits keep
    /// among them), the retry bit and the record bit as they were, and it is read back as it was
    /// set. Turned red by the bit laid over the encoding's id (`ENCODING_BITS`) or another bit,
    /// or an encoding read with the bit in it.
    #[cfg(feature = "publication-targets")]
    #[test]
    fn a_publishers_set_of_nodes_bit_lies_apart_from_its_other_settings() {
        let levels = QosLevels::stated(
            crate::qos::Z_PRIORITY_DEFAULT,
            crate::qos::Z_CONGESTION_CONTROL_BLOCK,
            true,
            Z_RELIABILITY_RELIABLE,
            Locality::Remote,
        )
        .expect("named levels");
        for encoding in [None, Some(0), Some((1 << ENCODING_BITS) - 1)] {
            let bits = PublisherBits::of(levels, encoding).expect("fits");
            assert!(
                !bits.admits_targets(),
                "a publisher is declared admitting none"
            );
            let admitting = bits.admitting_targets(true);
            assert!(admitting.admits_targets());
            assert_eq!(
                (admitting.levels(), admitting.encoding()),
                (levels, encoding)
            );
            #[cfg(feature = "publisher-settings")]
            assert!(!admitting.timestamps() && !admitting.records());
            #[cfg(feature = "publish-retry")]
            assert!(!admitting.admits_retry());
            assert_eq!(admitting.admitting_targets(false), bits, "cleared again");
        }
    }

    /// A put through a publisher reads no row of its session beside the send's own take: its QoS
    /// and the packed id of its encoding are the handle's, so neither a put with options nor a bare
    /// one asks the engine for its filter's row, nor does one whose declared encoding has a schema
    /// where its filter holds the put back: the body is made for a put that is sent. The session has
    /// no read task: a filter's first put that finds the session held is judged by its send alone,
    /// and has its body made (`wz_capi_coop::Session::holds_back`). Turned red by a put that reads
    /// its facts from the row, or that is filled before its filter is asked. The CONTROL, a schema
    /// read for a put that is sent, is `crate::publication`'s
    /// `a_declared_schema_is_read_once_for_each_put`.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn a_publishers_put_reads_no_row_beside_its_send() {
        use crate::encoding::{
            z_encoding_from_str, z_encoding_loan_mut, z_encoding_move,
            z_encoding_set_schema_from_substr, z_owned_encoding_t,
        };
        use crate::session::{
            listening_unread_on_loopback, z_session_drop, z_session_loan, z_session_move,
        };

        let mut session = listening_unread_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned_session = unsafe { z_session_loan(&session) };
        // Declared with the encoding `text/plain`, and with a schema when `schema` says, on `key`.
        let declare = |key: &str, schema: bool| {
            let caller = z_loaned_keyexpr_t::borrowed(key.as_ptr(), key.len());
            let mut owned = z_owned_publisher_t::null_value();
            // SAFETY: every pointer is to a live value of this frame; the options' encoding is
            // moved into the declaration.
            unsafe {
                let mut encoding: z_owned_encoding_t = core::mem::zeroed();
                assert_eq!(
                    z_encoding_from_str(&mut encoding, c"text/plain".as_ptr()),
                    Z_OK
                );
                if schema {
                    assert_eq!(
                        z_encoding_set_schema_from_substr(
                            z_encoding_loan_mut(&mut encoding),
                            c"s".as_ptr(),
                            1
                        ),
                        Z_OK
                    );
                }
                let mut options = core::mem::MaybeUninit::<z_publisher_options_t>::uninit();
                z_publisher_options_default(options.as_mut_ptr());
                let mut options = options.assume_init();
                options.encoding = z_encoding_move(&mut encoding).cast();
                assert_eq!(
                    z_declare_publisher(loaned_session, &mut owned, &caller, &options),
                    Z_OK
                );
            }
            owned
        };
        // A put with options of its own (an attachment), then a bare one.
        let put = |owned: &z_owned_publisher_t| {
            let loaned = owned as *const z_owned_publisher_t as *const z_loaned_publisher_t;
            // SAFETY: the publisher is live; the payloads and the attachment are made here and
            // moved into the puts.
            unsafe {
                let mut options = core::mem::MaybeUninit::<z_publisher_put_options_t>::uninit();
                z_publisher_put_options_default(options.as_mut_ptr());
                let mut options = options.assume_init();
                let mut attachment: z_owned_bytes_t = core::mem::zeroed();
                assert_eq!(
                    crate::bytes::z_bytes_copy_from_str(&mut attachment, c"a".as_ptr()),
                    Z_OK
                );
                options.attachment = crate::bytes::z_bytes_move(&mut attachment);
                let mut payload: z_owned_bytes_t = core::mem::zeroed();
                assert_eq!(
                    crate::bytes::z_bytes_copy_from_str(&mut payload, c"x".as_ptr()),
                    Z_OK
                );
                assert_eq!(
                    z_publisher_put(loaned, crate::bytes::z_bytes_move(&mut payload), &options),
                    Z_OK
                );
                let mut payload: z_owned_bytes_t = core::mem::zeroed();
                assert_eq!(
                    crate::bytes::z_bytes_copy_from_str(&mut payload, c"x".as_ptr()),
                    Z_OK
                );
                assert_eq!(
                    z_publisher_put(
                        loaned,
                        crate::bytes::z_bytes_move(&mut payload),
                        core::ptr::null()
                    ),
                    Z_OK
                );
            }
        };
        // One publisher at a time, as the session's limit may admit no more.
        let mut plain = declare("demo/reads/plain", false);
        let before = crate::write_filter::row_reads();
        put(&plain);
        assert_eq!(
            crate::write_filter::row_reads(),
            before,
            "no row read beside the send"
        );
        // SAFETY: the publisher declared above, let go of once here.
        unsafe { z_publisher_drop(z_publisher_move(&mut plain)) };
        let mut schemed = declare("demo/reads/schema", true);
        let before = crate::write_filter::row_reads();
        put(&schemed);
        assert_eq!(
            crate::write_filter::row_reads(),
            before,
            "a schema is not read for a put its filter holds back"
        );
        // SAFETY: the publisher declared above, let go of once here, then the session.
        unsafe {
            z_publisher_drop(z_publisher_move(&mut schemed));
            z_session_drop(z_session_move(&mut session));
        }
    }

    /// A publisher's handle is its session's engine and its write filter: its block holds a weak
    /// hold of the engine and no place of the session's, and the encoding it was declared with
    /// lies in its filter's row, a schema that is not UTF-8 kept as its bytes, laid over a put that
    /// carries none and rendered as pico renders it, and over no delete. Once the publisher is let
    /// go of its filter's row is gone and its block null. Turned red by a schema kept as other
    /// bytes or not kept, an encoding not laid over a put or laid over a delete, or a handle that
    /// outlives its filter.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn a_publisher_is_its_engine_and_filter_and_its_row_keeps_its_encoding() {
        use crate::encoding::{
            z_encoding_from_str, z_encoding_loan_mut, z_encoding_move,
            z_encoding_set_schema_from_substr, z_owned_encoding_t,
        };
        use crate::session::{
            engine_held, listening_on_loopback, z_session_drop, z_session_loan, z_session_move,
        };

        let raw: &[u8] = &[0xFF, 0xFE, b'x'];
        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned_session = unsafe { z_session_loan(&session) };
        // SAFETY: as above.
        let handle =
            unsafe { session_handle(loaned_session) }.expect("an open session has its handle");
        let engine = engine_held(handle).clone();
        let before = crate::session::EngineHold::holders(&engine);
        let key = "demo/handle/pub";
        let caller = z_loaned_keyexpr_t::borrowed(key.as_ptr(), key.len());
        let mut owned = z_owned_publisher_t::null_value();
        // SAFETY: every pointer is to a live value of this frame; the options' encoding is moved
        // into the declaration, which consumes it.
        unsafe {
            let mut encoding: z_owned_encoding_t = core::mem::zeroed();
            assert_eq!(
                z_encoding_from_str(&mut encoding, c"text/plain".as_ptr()),
                Z_OK
            );
            assert_eq!(
                z_encoding_set_schema_from_substr(
                    z_encoding_loan_mut(&mut encoding),
                    raw.as_ptr().cast(),
                    raw.len()
                ),
                Z_OK
            );
            let mut options = core::mem::MaybeUninit::<z_publisher_options_t>::uninit();
            z_publisher_options_default(options.as_mut_ptr());
            let mut options = options.assume_init();
            options.encoding = z_encoding_move(&mut encoding).cast();
            assert_eq!(
                z_declare_publisher(loaned_session, &mut owned, &caller, &options),
                Z_OK
            );
        }
        assert_eq!(
            crate::session::EngineHold::holders(&engine),
            before,
            "the block holds no count of the engine"
        );
        let loaned = &owned as *const z_owned_publisher_t as *const z_loaned_publisher_t;
        // SAFETY: the publisher stands until it is let go of below.
        let publisher = unsafe { filtered_at(loaned.cast()) }
            .expect("declared")
            .entity();
        assert_eq!(
            publisher.schema(&engine),
            Some(raw),
            "the row keeps the schema as given"
        );
        // What a write of the publisher's goes with, given what the call brings (`WriteFilter::filled`).
        let mut brought = None;
        let put = (publisher.filled(&engine, &mut brought)).expect("the session stands");
        let sent = (brought.as_ref())
            .and_then(|body| body.encoding)
            .expect("a put that brings no encoding goes with the declared one");
        assert_eq!(sent.schema, Some(raw));
        let mut want = b"text/plain;".to_vec();
        want.extend_from_slice(raw);
        assert_eq!(
            wz_session_core::encoding_hint::parts_to_bytes(sent.packed_id, sent.schema),
            want,
            "rendered as pico renders it"
        );
        let mut delete = Some(WriteBody::of_kind(SampleKind::Del));
        let deleted = publisher
            .filled(&engine, &mut delete)
            .expect("the session stands");
        assert!(
            delete.is_some_and(|body| body.encoding.is_none()),
            "a delete carries no encoding, as pico's hands its write none"
        );
        drop(deleted);
        let filter = publisher.key_loan(&engine).map(|_| ());
        assert!(filter.is_some(), "CONTROL: the filter stands");
        drop(put);
        // SAFETY: the publisher declared above, let go of once here.
        unsafe { z_publisher_drop(z_publisher_move(&mut owned)) };
        // SAFETY: the block is this frame's.
        assert!(
            unsafe { filtered_at(loaned.cast()) }.is_none(),
            "the block is null"
        );
        assert_eq!(crate::session::EngineHold::holders(&engine), before);
        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// A publisher's global id is its session's id and the entity id its filter's row keeps, which
    /// no other publisher of the session shares; once its session is gone it reads as the null id,
    /// as every entity's id does. Turned red by an id read with its session's half or its entity's
    /// half from anywhere else (`FilterHandle::global_id`, `WriteFilter::entity_id`), two
    /// publishers that share one, or a publisher past its session that still reports its id.
    #[cfg(all(feature = "peer", feature = "link-tcp", feature = "unstable-api"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_publishers_id_is_its_rows_and_null_once_its_session_is_gone() {
        use crate::session::{
            listening_on_loopback, z_publisher_id, z_session_drop, z_session_loan, z_session_move,
        };

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned_session = unsafe { z_session_loan(&session) };
        // SAFETY: as above.
        let zid = unsafe { crate::zid::z_info_zid(loaned_session) };
        let declare = |key: &str| {
            let caller = z_loaned_keyexpr_t::borrowed(key.as_ptr(), key.len());
            let mut owned = z_owned_publisher_t::null_value();
            // SAFETY: every pointer is live; null options are pico's defaults.
            let code = unsafe {
                z_declare_publisher(loaned_session, &mut owned, &caller, core::ptr::null())
            };
            assert_eq!(code, Z_OK);
            owned
        };
        let mut first = declare("demo/id/first");
        let mut second = declare("demo/id/second");
        // SAFETY: each publisher stands until it is let go of below.
        let id_of =
            |owned: &z_owned_publisher_t| unsafe { z_publisher_id(z_publisher_loan(owned)) };
        let (one, other) = (id_of(&first), id_of(&second));
        assert_eq!(one.zid.id, zid.id, "the session's id");
        assert_eq!(other.zid.id, zid.id, "the session's id");
        assert_ne!(one.eid, 0, "an entity's id, not the null id's");
        assert_ne!(one.eid, other.eid, "each publisher its own");
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
        let gone = id_of(&first);
        assert_eq!(
            (gone.zid.id, gone.eid),
            ([0; crate::zid::Z_ID_SIZE], 0),
            "the null id once the session is gone"
        );
        // SAFETY: the publishers declared above, each let go of once here.
        unsafe {
            z_publisher_drop(z_publisher_move(&mut first));
            z_publisher_drop(z_publisher_move(&mut second));
        }
    }

    /// The bytes a loaned bytes view reads, none for a null view.
    ///
    /// # Safety
    /// `view` is null or a live loaned bytes view whose bytes outlive the answer.
    unsafe fn bytes_at<'a>(view: *const z_loaned_bytes_t) -> Option<&'a [u8]> {
        crate::bytes::bytes_ref(view).map(ByteBuf::as_slice)
    }

    /// Whether `at` lies inside `marshal`.
    fn inside(marshal: &SampleMarshal, at: usize) -> bool {
        let start = core::ptr::from_ref(marshal) as usize;
        (start..start + core::mem::size_of::<SampleMarshal>()).contains(&at)
    }

    /// What outlives the callback holds bytes of its own: a kept sample's parts, and a clone of
    /// the payload, copy what the view lent, and read the same.
    #[test]
    fn a_sample_kept_past_its_callback_copies_what_the_view_lent() {
        let view = HeldView {
            key: "demo/lent",
            payload: b"payload",
            attachment: b"attachment",
        };
        let sample = view.record();
        // SAFETY: the marshal is let go before `sample` and `view`.
        let marshal = unsafe { SampleMarshal::lent(&sample, true) };
        let marshal_cell = marshal.cell();
        let kept = SampleParts::kept(&marshal).expect("room for the copy");
        // SAFETY: the marshal's loaned payload, live with it.
        let clone = unsafe { crate::bytes::bytes_ref(z_sample_payload(marshal_cell.loan())) }
            .expect("a payload")
            .try_clone()
            .expect("room for the copy");
        assert_eq!(kept.sample.keyexpr, "demo/lent");
        assert_ne!(kept.sample.keyexpr.as_ptr(), view.key.as_ptr());
        assert_eq!(kept.sample.payload, b"payload");
        assert_ne!(kept.sample.payload.as_ptr(), view.payload.as_ptr());
        assert_eq!(kept.sample.attachment, Some(&b"attachment"[..]));
        assert_ne!(
            kept.sample.attachment.map(<[u8]>::as_ptr),
            Some(view.attachment.as_ptr())
        );
        assert_eq!(clone.as_slice(), b"payload");
        assert_ne!(clone.as_slice().as_ptr(), view.payload.as_ptr());
    }

    /// A sample kept past its callback copies the bytes its view reads once, into one block, one
    /// after another: its key, its payload, its attachment, its schema and its timestamp's id.
    /// Turned red by a copy that takes a block of its own for a part, or one that leaves a part
    /// where the message lent it (`SampleParts::kept`).
    #[test]
    fn a_kept_sample_copies_what_was_lent_into_one_block() {
        let zid = [0x33u8; 16];
        let mut sample = SampleRef::new(
            "demo/one",
            b"payload",
            SampleKind::Put,
            Reliability::Reliable,
        );
        sample.attachment = Some(&b"attachment"[..]);
        sample.encoding = Some((7, Some(&b"utf8"[..])));
        sample.timestamp = Some((3, &zid[..]));
        // SAFETY: the marshal is let go before `sample`.
        let marshal = unsafe { SampleMarshal::lent(&sample, true) };
        let kept = SampleParts::kept(&marshal).expect("room for the copy");
        let payload = kept.sample.payload.as_ptr();
        let attachment = kept.sample.attachment.expect("carried").as_ptr();
        let schema = kept
            .sample
            .encoding
            .and_then(|(_, schema)| schema)
            .expect("carried")
            .as_ptr();
        let (time, id) = kept.sample.timestamp.expect("shown");
        assert_eq!(kept.sample.keyexpr, "demo/one");
        let key = kept.sample.keyexpr.as_ptr();
        assert_ne!(key, sample.keyexpr.as_ptr(), "the key is the copy's own");
        assert_eq!(
            payload,
            key.wrapping_add("demo/one".len()),
            "the payload follows the key"
        );
        assert_eq!(attachment, payload.wrapping_add(b"payload".len()));
        assert_eq!(schema, attachment.wrapping_add(b"attachment".len()));
        assert_eq!(id.as_ptr(), schema.wrapping_add(b"utf8".len()));
        assert_eq!((time, id), (3, &zid[..]));
        assert_ne!(id.as_ptr(), zid.as_ptr(), "the id is the copy's own");
        assert_eq!(kept._block.holders(), 1);
    }

    /// A sample whose payload lies in a session's counted receive buffer is kept by a share of
    /// that buffer, as zenoh-pico's `_z_sample_copy` counts its payload's slice: the kept sample
    /// reads the payload where the link lent it, names the same buffer for a clone of its payload,
    /// keeps the buffer out of its pool after the link lets it go and gives it back when it is let
    /// go. Its key is still copied. The CONTROL, a payload lent with no buffer named, is copied
    /// (`a_kept_sample_copies_what_was_lent_into_one_block`). Turned red by a keep that copies a
    /// payload whose buffer is named, or one that holds no share of the buffer.
    #[cfg(target_has_atomic = "8")]
    #[test]
    fn a_kept_sample_shares_its_counted_payload() {
        use core::ptr::NonNull;
        use core::sync::atomic::AtomicBool;
        use wz_session_core::bounded::{Arena, ARENA_ALIGN};

        #[derive(Clone, Copy)]
        #[repr(C, align(16))]
        struct Region([u8; ARENA_ALIGN]);

        let bytes = Arena::counted_cells_bytes(64, 2).expect("a small pool");
        let region: &'static mut [Region] =
            std::vec![Region([0; ARENA_ALIGN]); bytes.div_ceil(ARENA_ALIGN)].leak();
        // SAFETY: the region is aligned to `ARENA_ALIGN`, holds at least `bytes` bytes, and is
        // leaked, so nothing else uses it and it outlives the pool and every holder.
        let mut arena = unsafe { Arena::over(NonNull::from(region).cast::<u8>(), bytes) };
        let pool = arena
            .lend_counted_cells_of::<AtomicBool>(64, 2)
            .expect("the pool");

        let mut link = pool.claim().expect("the link's buffer");
        link.as_mut_slice()[8..15].copy_from_slice(b"payload");
        let at = link.as_slice()[8..].as_ptr();
        // SAFETY: the buffer's bytes lie in the leaked region, unwritten while a holder keeps them.
        let payload: &'static [u8] = unsafe { core::slice::from_raw_parts(at, 7) };
        let mut sample = SampleRef::new(
            "demo/counted",
            payload,
            SampleKind::Put,
            Reliability::Reliable,
        );
        sample.payload_cell = pool.payload_cell();
        assert!(sample.payload_cell.is_some(), "the pool's count is atomic");
        // SAFETY: the marshal is let go before `sample`.
        let marshal = unsafe { SampleMarshal::lent(&sample, true) };
        let mut kept = core::mem::ManuallyDrop::new(
            SampleParts::kept(&marshal).expect("a share and room for the key"),
        );
        assert_eq!(
            kept.sample.payload.as_ptr(),
            at,
            "read where the link lent it"
        );
        assert_eq!(
            kept.sample.payload_cell.map(|cell| cell.word()),
            Some(link.head().cast::<u8>()),
            "its clones share the buffer it holds"
        );
        assert_eq!(kept.sample.keyexpr, "demo/counted");
        assert_ne!(
            kept.sample.keyexpr.as_ptr(),
            sample.keyexpr.as_ptr(),
            "the key is the copy's own"
        );
        drop(link);
        assert_eq!(
            pool.in_use(),
            1,
            "the kept sample keeps the buffer its link let go"
        );
        assert_eq!(kept.sample.payload, b"payload", "as it lies");
        // SAFETY: dropped once, where it lies, and not read after. Dropped by value, the parts
        // would hold their sample's borrows of the block across the block's release.
        unsafe { core::mem::ManuallyDrop::drop(&mut kept) };
        assert_eq!(
            pool.in_use(),
            0,
            "the last holder gives it back to its pool"
        );
    }

    /// The largest sample a session hands a program is kept whole: the longest schema, an
    /// attachment and a payload that together fill the largest message are copied with the
    /// longest key the session holds into one block. The CONTROL is a sample one byte past the
    /// payload arena's room, refused. Turned red by a payload memory that holds no block of the
    /// largest message with its key (`crate::process_pool::LARGEST_BLOCK`).
    #[test]
    fn the_largest_sample_a_session_hands_is_kept_whole() {
        use wz_session_core::caps;
        let message = caps::PICO_FRAG_MAX_BYTES
            .max(caps::PICO_UNICAST_BATCH_BYTES)
            .max(caps::PICO_MULTICAST_BATCH_BYTES);
        let key = "k".repeat(caps::MAX_KEYEXPR_BYTES);
        let schema = [b's'; caps::MAX_ENCODING_SCHEMA_BYTES];
        let attachment = [b'a'; 64];
        let payload = alloc::vec![b'p'; message.saturating_sub(schema.len() + attachment.len())];
        let kept_whole = |payload: &[u8]| {
            let mut sample = SampleRef::new(&key, payload, SampleKind::Put, Reliability::Reliable);
            sample.attachment = Some(&attachment[..]);
            sample.encoding = Some((7, Some(&schema[..])));
            // SAFETY: the marshal is let go before `sample` and what it borrows.
            let marshal = unsafe { SampleMarshal::lent(&sample, true) };
            SampleParts::kept(&marshal)
        };

        let mut kept =
            core::mem::ManuallyDrop::new(kept_whole(&payload).expect("the largest sample is kept"));
        assert_eq!(kept.sample.payload, &payload[..]);
        assert_eq!(kept.sample.keyexpr, key);
        assert_eq!(kept.sample.attachment, Some(&attachment[..]));
        assert_eq!(kept.sample.encoding, Some((7, Some(&schema[..]))));
        // SAFETY: dropped once, where it lies, and not read after. Dropped by value, the parts
        // would hold their sample's borrows of the block across the block's release.
        unsafe { core::mem::ManuallyDrop::drop(&mut kept) };

        {
            let room = crate::process_pool::payload_room();
            let past = room + 1 - (key.len() + schema.len() + attachment.len());
            let refused = kept_whole(&alloc::vec![b'p'; past]);
            assert!(
                matches!(refused, Err(crate::bytes::NoRoom)),
                "CONTROL: a sample past the payload arena is refused"
            );
        }
    }

    /// A subscriber's marshal reads the session's sample by its fields: a sample of parts, with no
    /// view behind it and no hint built, hands the callback its key and attachment where they lie,
    /// its encoding and its timestamp.
    #[test]
    fn a_marshal_reads_the_sessions_sample_by_its_fields() {
        let zid = [0x11u8; 16];
        let mut sample =
            SampleRef::new("demo/fields", b"p", SampleKind::Put, Reliability::Reliable);
        sample.attachment = Some(&b"att"[..]);
        sample.encoding = Some((7, Some(&b"utf8"[..])));
        sample.timestamp = Some((5, &zid[..]));
        // SAFETY: the marshal is let go before `sample` and what it borrows.
        let marshal = unsafe { SampleMarshal::lent(&sample, true) };
        let marshal_cell = marshal.cell();
        let loaned = marshal_cell.loan();
        // SAFETY: the views of the live marshal, read while it lives.
        unsafe {
            assert_eq!((*z_sample_keyexpr(loaned))._start, sample.keyexpr.as_ptr());
            assert_eq!(
                bytes_at(z_sample_attachment(loaned)).map(<[u8]>::as_ptr),
                sample.attachment.map(<[u8]>::as_ptr),
                "read where the sample holds it"
            );
            assert_eq!(z_timestamp_ntp64_time(z_sample_timestamp(loaned)), 5);
            let hint = crate::encoding::encoding_view(z_sample_encoding(loaned)).expect("bound");
            assert_eq!((hint.packed_id, hint.schema), (7, Some(&b"utf8"[..])));
        }
    }

    /// A marshal told to hide the timestamp hands the callback none, and every other part as the
    /// sample holds it, which keeps its own, and a copy kept of it keeps none; one told to show it
    /// hands it. Turned red by a marshal that reads the timestamp whatever it is told
    /// (`SampleMarshal::timestamp_parts`), or leaves out another part with it.
    #[test]
    fn a_marshal_told_to_hide_the_timestamp_hands_none() {
        let zid = [0x22u8; 16];
        let mut sample =
            SampleRef::new("demo/hidden", b"p", SampleKind::Put, Reliability::Reliable);
        sample.attachment = Some(&b"att"[..]);
        sample.timestamp = Some((9, &zid[..]));
        // SAFETY: the marshal is let go before `sample` and what it borrows.
        let hidden = unsafe { SampleMarshal::lent(&sample, false) };
        let hidden_cell = hidden.cell();
        // SAFETY: the views of the live marshal.
        unsafe {
            assert!(
                z_sample_timestamp(hidden_cell.loan()).is_null(),
                "no timestamp handed"
            );
            assert_eq!(
                keyexpr_str(z_sample_keyexpr(hidden_cell.loan())),
                Some("demo/hidden")
            );
            assert!(
                !z_sample_attachment(hidden_cell.loan()).is_null(),
                "the attachment as it lies"
            );
        }
        let kept = SampleParts::kept(&hidden).expect("room for the copy");
        assert!(kept.sample.timestamp.is_none(), "a copy keeps none");
        assert!(sample.timestamp.is_some(), "the sample keeps its own");

        // SAFETY: as above.
        let shown = unsafe { SampleMarshal::lent(&sample, true) };
        let shown_cell = shown.cell();
        // SAFETY: the timestamp of the live marshal.
        let stamp = unsafe { z_sample_timestamp(shown_cell.loan()) };
        assert!(!stamp.is_null(), "the timestamp it is told to show");
        // SAFETY: as above.
        assert_eq!(unsafe { z_timestamp_ntp64_time(stamp) }, 9);
    }

    /// A delivery converts nothing but its key and payload: every other view is written the first
    /// time its accessor is called, once, inside the marshal, and a second call answers the same
    /// pointer. Turned red by a marshal that converts a part at delivery, or an accessor that
    /// binds its view into a temporary of its own frame.
    #[test]
    fn each_view_is_written_when_asked_for_and_answers_the_same_pointer() {
        let zid = [0x44u8; 16];
        let info = wz_session_core::sample::SourceInfo::new(&[0x21; 4], 7, 9);
        let mut sample = SampleRef::new("demo/views", b"p", SampleKind::Put, Reliability::Reliable);
        sample.attachment = Some(&b"att"[..]);
        sample.encoding = Some((7, Some(&b"utf8"[..])));
        sample.timestamp = Some((5, &zid[..]));
        sample.source_info = Some(info.view());
        // SAFETY: the marshal is let go before `sample` and what it borrows.
        let marshal = unsafe { SampleMarshal::lent(&sample, true) };
        let marshal_cell = marshal.cell();
        let loaned = marshal_cell.loan();
        assert_eq!(marshal.written(), 0, "a delivery converts nothing");
        // SAFETY: the views of the live marshal.
        unsafe {
            let encoding = z_sample_encoding(loaned);
            assert_eq!(marshal.written(), View::Encoding as u8, "the one asked for");
            assert_eq!(z_sample_encoding(loaned), encoding, "the same view");
            assert!(inside(&marshal, encoding as usize), "in the marshal");
            assert!(inside(&marshal, (*encoding).handle as usize));

            let attachment = z_sample_attachment(loaned);
            assert_eq!(z_sample_attachment(loaned), attachment);
            assert!(inside(&marshal, attachment as usize));

            let stamp = z_sample_timestamp(loaned);
            assert_eq!(z_sample_timestamp(loaned), stamp);
            assert!(inside(&marshal, stamp as usize));

            let source = marshal.source_info_view();
            assert_eq!(marshal.source_info_view(), source);
            let read = cfg!(feature = "unstable-api");
            assert_eq!(inside(&marshal, source as usize), read);
            assert_eq!(source.is_null(), !read, "no door, no view");
            let every = if read {
                0b1111
            } else {
                0b1111 & !(View::SourceInfo as u8)
            };
            assert_eq!(marshal.written(), every, "each written once asked for");
        }
    }

    /// A view is claimed by the first asker alone, and not again once it is written, each view
    /// apart from the others. Turned red by a claim that answers a written view as one to write
    /// (a view written twice), or by one view's bit read for another's.
    #[test]
    fn a_view_is_claimed_once_and_each_view_apart() {
        let marshal = SampleMarshal::unbound();
        assert!(marshal.claim(View::Attachment), "the first asker writes it");
        marshal
            .bound
            .fetch_or(View::Attachment as u8, Ordering::Release);
        assert!(!marshal.claim(View::Attachment), "a written view is read");
        assert!(marshal.claim(View::Encoding), "another view is its own");
        assert_eq!(marshal.written(), View::Attachment as u8);
    }

    /// Two threads that ask one marshal for a view at once, as a program may since pico's accessors
    /// are reads, under every schedule of the model checker up to its bound: the view is written
    /// once, by the thread that claimed it, and the other reads it whole, the write it published with
    /// its written bit seen through the claim's `Acquire` however stale a read the memory-order model
    /// lets the other thread make. The view's write is an atomic of the model's stored `Relaxed`, so
    /// that a read of it is judged as the view's plain bytes would be. Turned red by a claim whose
    /// load is `Relaxed` (the stale write read), by a view's written bit set `Relaxed`, or by a
    /// claim that hands the view to both threads (written twice).
    #[cfg(all(feature = "model", feature = "os-host"))]
    #[test]
    fn two_threads_asking_one_marshal_for_a_view_write_it_once_and_read_it_whole() {
        use std::sync::atomic::AtomicUsize;
        use std::sync::Arc;
        use wz_host_sync::atomic::AtomicU32 as ModelledWord;

        /// The marshal, the view's write as the model sees it, and how many threads wrote it.
        struct Asked {
            marshal: SampleMarshal,
            view: ModelledWord,
            writes: AtomicUsize,
        }
        // SAFETY: the marshal views no sample (`SampleMarshal::unbound`), so its pointers are
        // never followed; the threads reach its views through the claim alone.
        unsafe impl Send for Asked {}
        // SAFETY: as for `Send`.
        unsafe impl Sync for Asked {}

        fn ask(asked: &Asked) {
            // SAFETY: the write stands in for the attachment's view, and writes nothing else.
            let _ = unsafe {
                asked.marshal.view(View::Attachment, |_| {
                    asked.writes.fetch_add(1, Ordering::SeqCst);
                    asked.view.store(7, Ordering::Relaxed);
                })
            };
            assert_eq!(
                asked.view.load(Ordering::Relaxed),
                7,
                "the view read before the write its written bit publishes"
            );
        }

        wz_host_sync::model::check(|| {
            let asked = Arc::new(Asked {
                marshal: SampleMarshal::unbound(),
                view: ModelledWord::new(0),
                writes: AtomicUsize::new(0),
            });
            let other = {
                let asked = Arc::clone(&asked);
                wz_host_sync::spawn_fn(move || ask(&asked)).expect("a thread of the model")
            };
            ask(&asked);
            other.join();
            assert_eq!(
                asked.writes.load(Ordering::SeqCst),
                1,
                "a view written twice"
            );
            assert_eq!(asked.marshal.written(), View::Attachment as u8);
        });
    }

    /// A sample's payload view is its pico-layout payload field, as zenoh-pico's `z_sample_payload`
    /// is `&sample->payload`: a program that reads the field at pico's offset reads the payload,
    /// and a copy of it is a borrow, which the drop of an owned bytes made of it does not let go.
    /// Turned red by an accessor that hands out a view of its own, or a prefix that moves the field.
    #[test]
    fn a_samples_payload_view_is_its_pico_payload_field() {
        let sample = SampleRef::new(
            "demo/payload",
            b"payload",
            SampleKind::Put,
            Reliability::Reliable,
        );
        // SAFETY: the marshal is let go before `sample`.
        let marshal = unsafe { SampleMarshal::lent(&sample, true) };
        let marshal_cell = marshal.cell();
        let loaned = marshal_cell.loan();
        // SAFETY: the marshal's payload view.
        let payload = unsafe { z_sample_payload(loaned) };
        assert_eq!(
            payload as usize,
            loaned as usize + PICO_SAMPLE_PAYLOAD_OFFSET,
            "the view is the field a C program reads as sample->payload"
        );
        // SAFETY: what a program reads at `offsetof(_z_sample_t, payload)` of the live marshal.
        let field = unsafe {
            &*loaned
                .cast::<u8>()
                .add(PICO_SAMPLE_PAYLOAD_OFFSET)
                .cast::<z_owned_bytes_t>()
        };
        // SAFETY: the loaned bytes have the owned bytes' layout.
        let read = unsafe { bytes_at(core::ptr::from_ref(field).cast::<z_loaned_bytes_t>()) };
        assert_eq!(read, Some(&b"payload"[..]));
        assert_eq!(read.map(<[u8]>::as_ptr), Some(sample.payload.as_ptr()));
        assert!(
            crate::abi::HandleOwnership::handle_is_borrowed(field),
            "a copy of the view is a borrow"
        );
    }

    /// A sample that carried no attachment lends an empty one, as zenoh-pico's sample holds the
    /// empty bytes by value then and lends their address: a program hands it to the bytes calls
    /// without a check for NULL, and it converts as empty bytes do. Turned red by an accessor that
    /// answers NULL for an attachment the sample did not carry (`SampleMarshal::attachment_view`).
    #[test]
    fn a_sample_with_no_attachment_lends_an_empty_one() {
        let sample = SampleRef::new("demo/bare", b"p", SampleKind::Put, Reliability::Reliable);
        // SAFETY: the marshal is let go before `sample`.
        let marshal = unsafe { SampleMarshal::lent(&sample, true) };
        let marshal_cell = marshal.cell();
        let loaned = marshal_cell.loan();
        // SAFETY: the views of the live marshal, read while it lives.
        unsafe {
            let attachment = z_sample_attachment(loaned);
            assert!(!attachment.is_null(), "an attachment is lent");
            assert_eq!(bytes_at(attachment), Some(&b""[..]));
            assert_eq!(
                z_sample_attachment(loaned),
                attachment,
                "the same view each time"
            );
            let mut text: crate::abi::z_owned_string_t = core::mem::zeroed();
            assert_eq!(
                crate::bytes::z_bytes_to_string(attachment, &mut text),
                crate::result::Z_OK
            );
            assert_eq!(
                crate::bytes::z_string_len(crate::bytes::z_string_loan(&text)),
                0
            );
            crate::bytes::z_string_drop(crate::bytes::z_string_move(&mut text));
            assert!(
                z_sample_attachment(core::ptr::null()).is_null(),
                "no sample, no attachment"
            );
        }
    }

    /// A sample a callback takes is kept, one owner of it, and the cell it was lent is left empty,
    /// as zenoh-pico's take moves the value out of the loan
    /// (`vendor/zenoh-pico/include/zenoh-pico/api/olv_macros.h` @ `return f_move((&obj->_val), src);`):
    /// for the rest of the call the cell reads as an empty sample, and the kept sample reads what
    /// was delivered once the call returned and the bytes the session lent are written over. Turned
    /// red by a take that leaves the lent cell naming the call's marshal (`Holding::Lends` in
    /// `crate::abi::element_take_into`), or one that keeps no copy of its own.
    #[test]
    fn a_sample_taken_inside_its_callback_outlives_the_call() {
        struct Taken {
            owned: z_owned_sample_t,
            code: crate::result::ZResult,
            left_named: bool,
            left_payload: usize,
        }
        unsafe extern "C" fn take(sample: *const z_loaned_sample_t, context: *mut c_void) {
            let taken = &mut *context.cast::<Taken>();
            taken.code = z_sample_take_from_loaned(&mut taken.owned, sample.cast_mut());
            taken.left_named = !(*sample.cast::<SampleCell>()).handle.is_null();
            taken.left_payload = crate::bytes::z_bytes_len(z_sample_payload(sample));
        }

        let mut payload = *b"payload";
        let mut taken = Taken {
            // SAFETY: an owned element's null value is all zero bits.
            owned: unsafe { core::mem::zeroed() },
            code: crate::result::Z_ERR_GENERIC,
            left_named: true,
            left_payload: usize::MAX,
        };
        {
            let sample = SampleRef::new(
                "demo/taken",
                &payload,
                SampleKind::Put,
                Reliability::Reliable,
            );
            // SAFETY: the callback is a sample callback and its context the `Taken` of this frame.
            unsafe {
                marshal_sample(
                    erase_sample_call(take),
                    core::ptr::from_mut(&mut taken).cast(),
                    &sample,
                    true,
                );
            }
        }
        payload.fill(0);
        assert_eq!(taken.code, crate::result::Z_OK);
        assert!(!taken.left_named, "the lent cell is left empty");
        assert_eq!(taken.left_payload, 0, "and reads as an empty sample");
        // SAFETY: the owned sample the take wrote, dropped once.
        unsafe {
            assert!(z_internal_sample_check(&taken.owned));
            let kept = taken.owned.handle.cast::<KeptSample>();
            assert_eq!((*kept).parts._block.holders(), 1, "one owner of the copy");
            let loaned = z_sample_loan(&taken.owned);
            assert_eq!(keyexpr_str(z_sample_keyexpr(loaned)), Some("demo/taken"));
            assert_eq!(bytes_at(z_sample_payload(loaned)), Some(&b"payload"[..]));
            z_sample_drop(z_sample_move(&mut taken.owned));
        }
    }

    /// A take of an owned sample moves its cell whole, as zenoh-pico's `f_move` does: the
    /// destination names the one kept sample, no owner more of it, and the owned sample taken from
    /// is left null, so a program that never drops it leaves nothing held and one that drops it
    /// lets go of nothing. Turned red by a take of an owned cell that keeps a copy
    /// (`Holding::Owns` in `crate::abi::element_take_into`), or one that leaves the source naming
    /// the sample, whose drop would let it go under the destination.
    #[test]
    fn a_take_of_an_owned_sample_moves_it_and_leaves_it_null() {
        let sample = SampleRef::new(
            "demo/moved",
            b"payload",
            SampleKind::Put,
            Reliability::Reliable,
        );
        // SAFETY: the marshal is let go before `sample`.
        let marshal = unsafe { SampleMarshal::lent(&sample, true) };
        let cell = marshal.cell();
        // SAFETY: owned samples of this frame, each dropped once; the cell lives while it is read.
        unsafe {
            let mut first = core::mem::zeroed::<z_owned_sample_t>();
            assert_eq!(z_sample_clone(&mut first, cell.loan()), crate::result::Z_OK);
            let kept = first.handle;
            let mut second = core::mem::zeroed::<z_owned_sample_t>();
            assert_eq!(
                z_sample_take_from_loaned(&mut second, z_sample_loan_mut(&mut first)),
                crate::result::Z_OK
            );
            assert_eq!(second.handle, kept, "the one kept sample, moved");
            assert!(!z_internal_sample_check(&first), "the source is left null");
            assert_eq!(
                (*kept.cast::<KeptSample>()).parts._block.holders(),
                1,
                "no owner more"
            );
            z_sample_drop(z_sample_move(&mut first));
            assert_eq!(
                bytes_at(z_sample_payload(z_sample_loan(&second))),
                Some(&b"payload"[..]),
                "the drop of the emptied source let go of nothing"
            );
            z_sample_drop(z_sample_move(&mut second));
        }
    }

    /// A null owned sample lends an empty cell, as zenoh-pico lends its null value: its payload and
    /// attachment are empty bytes, its encoding the default, its key and timestamp none, and a copy
    /// or a take of it is `Z_OK` with the destination left null. Turned red by a reader that reads
    /// the empty cell's null handle as a marshal, or a copy that refuses an empty sample.
    #[test]
    fn a_null_sample_lends_an_empty_one() {
        // SAFETY: owned samples of this frame, nulled before a door reads them.
        unsafe {
            let mut empty = core::mem::zeroed::<z_owned_sample_t>();
            z_internal_sample_null(&mut empty);
            let loaned = z_sample_loan(&empty);
            assert!(!loaned.is_null(), "a null sample lends its cell");
            assert_eq!(crate::bytes::z_bytes_len(z_sample_payload(loaned)), 0);
            let attachment = z_sample_attachment(loaned);
            assert!(!attachment.is_null());
            assert_eq!(crate::bytes::z_bytes_len(attachment), 0);
            assert!(core::ptr::eq(
                z_sample_encoding(loaned),
                crate::encoding::z_encoding_loan_default()
            ));
            assert!(z_sample_keyexpr(loaned).is_null());
            assert!(z_sample_timestamp(loaned).is_null());
            let mut copy = core::mem::zeroed::<z_owned_sample_t>();
            assert_eq!(z_sample_clone(&mut copy, loaned), crate::result::Z_OK);
            assert!(!z_internal_sample_check(&copy));
            assert_eq!(
                z_sample_take_from_loaned(&mut copy, z_sample_loan_mut(&mut empty)),
                crate::result::Z_OK
            );
            assert!(!z_internal_sample_check(&copy));
            z_sample_drop(z_sample_move(&mut empty));
        }
    }

    /// A clone of a kept sample, whose original owns what it holds, is a copy of its own: its key
    /// is its own bytes, every view it hands out reads it and not the original, one it carries no
    /// attachment for reads empty bytes, and it reads the same once the original is let go. Turned red by
    /// a copy that keeps the original's key, or a view the copy's bind leaves on the original.
    #[test]
    fn a_clone_of_a_kept_sample_is_its_own_and_reads_the_same() {
        let view = EncodedView { schema: b"utf8" };
        let sample = view.record();
        // SAFETY: the marshal is let go before `sample` and `view`.
        let marshal = unsafe { SampleMarshal::lent(&sample, true) };
        let marshal_cell = marshal.cell();
        // SAFETY: a marshal this crate made.
        let first = unsafe { kept_copy_of(marshal_cell.loan()) }
            .expect("a first copy")
            .cast::<KeptSample>();
        // SAFETY: the place the first clone filled, live until it is let go of below.
        let first_cell = unsafe { (*first).marshal.cell() };
        // SAFETY: as above.
        let second = unsafe { kept_copy_of(first_cell.loan()) }
            .expect("a second copy")
            .cast::<KeptSample>();
        // SAFETY: both places are live until they are let go of below.
        unsafe {
            let copy = &(*second).marshal;
            let copy_cell = copy.cell();
            let key = (*second).parts.sample.keyexpr;
            assert_eq!(key, "demo/encoded");
            assert_ne!(key.as_ptr(), (*first).parts.sample.keyexpr.as_ptr());
            assert_eq!(copy.loaned_keyexpr._start, key.as_ptr());
            assert_eq!(
                copy_cell.shape.payload.handle as usize,
                (*second).parts.sample.payload.as_ptr() as usize
            );
            assert_eq!(
                copy.written(),
                View::Attachment as u8 | View::Encoding as u8,
                "bound, once each"
            );
            let attachment = z_sample_attachment(copy_cell.loan());
            assert!(inside(copy, attachment as usize), "its own view");
            assert_eq!(bytes_at(attachment), Some(&b""[..]), "none carried, empty");
            let encoding = z_sample_encoding(copy_cell.loan());
            assert!(inside(copy, (*encoding).handle as usize));
            assert_eq!(
                z_sample_kind(copy_cell.loan()),
                z_sample_kind(first_cell.loan())
            );
            free_sample_marshal(first.cast::<c_void>());
            assert_eq!(
                bytes_at(z_sample_payload(copy_cell.loan())),
                Some(&b"x"[..])
            );
            let hint = crate::encoding::encoding_view(encoding).expect("bound");
            assert_eq!(hint.schema, Some(&b"utf8"[..]));
            free_sample_marshal(second.cast::<c_void>());
        }
    }

    /// A sample kept past its callback outlives its delivery: once the bytes the session lent are
    /// written over, as the next message's are, the clone still reads the key, the payload, the
    /// attachment, the schema and the timestamp it was delivered with. Turned red by a clone that
    /// still points at the lent bytes for any of them.
    #[test]
    fn a_clone_outlives_its_delivery_and_reads_what_was_delivered() {
        let mut key = *b"demo/over";
        let mut payload = *b"payload";
        let mut attachment = *b"attachment";
        let mut schema = *b"utf8";
        let mut zid = [0x55u8; 16];
        let owned = {
            let text = core::str::from_utf8(&key).expect("an ASCII key");
            let mut sample = SampleRef::new(text, &payload, SampleKind::Put, Reliability::Reliable);
            sample.attachment = Some(&attachment[..]);
            sample.encoding = Some((7, Some(&schema[..])));
            sample.timestamp = Some((11, &zid[..]));
            // SAFETY: the marshal is let go at the end of this block, before `sample`.
            let marshal = unsafe { SampleMarshal::lent(&sample, true) };
            let marshal_cell = marshal.cell();
            // SAFETY: a marshal this crate made.
            unsafe { kept_copy_of(marshal_cell.loan()) }.expect("a place and room")
        };
        key.fill(b'x');
        payload.fill(0);
        attachment.fill(0);
        schema.fill(0);
        zid.fill(0);
        let kept = owned.cast::<KeptSample>();
        // SAFETY: the place the clone filled, live until it is let go of below.
        unsafe {
            let kept_cell = (*kept).marshal.cell();
            let loaned = kept_cell.loan();
            assert_eq!(keyexpr_str(z_sample_keyexpr(loaned)), Some("demo/over"));
            assert_eq!(bytes_at(z_sample_payload(loaned)), Some(&b"payload"[..]));
            assert_eq!(
                bytes_at(z_sample_attachment(loaned)),
                Some(&b"attachment"[..])
            );
            let hint = crate::encoding::encoding_view(z_sample_encoding(loaned)).expect("kept");
            assert_eq!(hint.schema, Some(&b"utf8"[..]));
            let stamp = z_sample_timestamp(loaned);
            assert_eq!(z_timestamp_ntp64_time(stamp), 11);
            assert_eq!(z_timestamp_id(stamp).id, [0x55u8; 16]);
            free_sample_marshal(owned);
        }
    }

    /// A kept sample's source is read where its own parts keep it: the zid lies in their block with
    /// the rest of what was lent, and the view reads it. In a build with no door to read it by, none
    /// is kept. Turned red by a zid left pointing at the original's, or a source kept unread.
    #[test]
    fn a_kept_samples_source_is_read_where_its_parts_keep_it() {
        let info = wz_session_core::sample::SourceInfo::new(&[0x21; 16], 7, 9);
        let mut sample =
            SampleRef::new("demo/source", b"p", SampleKind::Put, Reliability::Reliable);
        sample.source_info = Some(info.view());
        // SAFETY: the marshal is let go before `sample` and `info`.
        let marshal = unsafe { SampleMarshal::lent(&sample, true) };
        let marshal_cell = marshal.cell();
        // SAFETY: a marshal this crate made.
        let kept = unsafe { kept_copy_of(marshal_cell.loan()) }
            .expect("a place and room")
            .cast::<KeptSample>();
        // SAFETY: the place the clone filled, live until it is let go of below.
        unsafe {
            let read = (*kept).parts.sample.source_info;
            let shown = cfg!(feature = "unstable-api");
            assert_eq!(read, shown.then_some(info.view()));
            assert!(
                read.is_none_or(|read| !core::ptr::eq(read.zid(), info.zid())),
                "not the original's"
            );
            let view = (*kept).marshal.source_info_view();
            assert_eq!(inside(&(*kept).marshal, view as usize), shown);
            free_sample_marshal(kept.cast::<c_void>());
        }
    }

    /// A sample names the node at the far end of its link where its engine stated one, and a
    /// clone keeps it; a sample its engine stated none for is answered as one of no link. Turned
    /// red by a kept copy that drops it (`SampleParts::write_kept`).
    #[cfg(feature = "link-peer")]
    #[test]
    fn a_sample_and_its_clone_name_the_link_peer() {
        use crate::result::{ZEXT_ERR_NOT_FOUND, ZEXT_ERR_UNSUPPORTED, Z_OK};
        let node = wz_session_core::session_zid::SessionZid::new(&[0xc1; 4]).expect("a zid");
        let read = |loaned: *const z_loaned_sample_t| {
            let mut out = crate::zid::z_id_t { id: [0; 16] };
            // SAFETY: a loaned sample of this crate, and an out of this frame.
            let code = unsafe { crate::link_peer::zext_sample_get_link_peer(loaned, &mut out) };
            (code, out.id)
        };
        let mut id = [0u8; 16];
        id[..4].copy_from_slice(&[0xc1; 4]);
        let (named, none) = if crate::link_peer::CARRIED {
            ((Z_OK, id), ZEXT_ERR_NOT_FOUND)
        } else {
            ((ZEXT_ERR_UNSUPPORTED, [0; 16]), ZEXT_ERR_UNSUPPORTED)
        };
        let sample = SampleRef {
            link_peer: Some(wz_session_core::sink::LinkPeer::told(node)),
            ..SampleRef::new("demo/peer", b"p", SampleKind::Put, Reliability::Reliable)
        };
        // SAFETY: the marshal is let go before `sample`.
        let marshal = unsafe { SampleMarshal::lent(&sample, true) };
        let marshal_cell = marshal.cell();
        assert_eq!(read(marshal_cell.loan()), named);
        // SAFETY: a marshal this crate made.
        let kept = unsafe { kept_copy_of(marshal_cell.loan()) }
            .expect("a place and room")
            .cast::<KeptSample>();
        // SAFETY: the place the clone filled, live until it is let go of below.
        unsafe {
            let kept_cell = (*kept).marshal.cell();
            assert_eq!(read(kept_cell.loan()), named, "the clone keeps it");
            free_sample_marshal(kept.cast::<c_void>());
        }
        let unnamed = SampleRef::new("demo/own", b"p", SampleKind::Put, Reliability::Reliable);
        // SAFETY: the marshal is let go before `unnamed`.
        let marshal = unsafe { SampleMarshal::lent(&unnamed, true) };
        let marshal_cell = marshal.cell();
        assert_eq!(read(marshal_cell.loan()).0, none, "a sample of no link");
    }

    /// A clone refused room for its bytes gives back the place it took: refused more times than
    /// the pool of samples has places, a clone with room is still made. Turned red by a refused
    /// clone that keeps its place.
    #[test]
    fn a_clone_refused_room_gives_its_place_back() {
        let key = "k".repeat(wz_session_core::caps::MAX_KEYEXPR_BYTES);
        let room = crate::process_pool::payload_room();
        let past = alloc::vec![b'p'; room + 1 - key.len()];
        let large = SampleRef::new(&key, &past, SampleKind::Put, Reliability::Reliable);
        // SAFETY: the marshal is let go before `large`.
        let marshal = unsafe { SampleMarshal::lent(&large, true) };
        let marshal_cell = marshal.cell();
        for _ in 0..64 {
            // SAFETY: a marshal this crate made.
            let refused = unsafe { kept_copy_of(marshal_cell.loan()) };
            assert_eq!(
                refused.err(),
                Some(crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY)
            );
        }
        let small = SampleRef::new("demo/small", b"p", SampleKind::Put, Reliability::Reliable);
        // SAFETY: the marshal is let go before `small`.
        let lent = unsafe { SampleMarshal::lent(&small, true) };
        let lent_cell = lent.cell();
        // SAFETY: a marshal this crate made; the clone is let go of once.
        unsafe {
            let kept = kept_copy_of(lent_cell.loan()).expect("a place is left");
            free_sample_marshal(kept);
        }
    }

    /// A kept sample is its block's one holder, which its views take no share of, so letting the
    /// sample go gives the block back once; a clone of it holds a block of its own. Turned red by
    /// a view or a part that holds a share of the block besides the parts, whose drop would give
    /// it back a second time.
    #[test]
    fn a_kept_sample_is_its_blocks_one_holder() {
        let view = HeldView {
            key: "demo/held",
            payload: b"payload",
            attachment: b"attachment",
        };
        let sample = view.record();
        // SAFETY: the marshal is let go before `sample` and `view`.
        let marshal = unsafe { SampleMarshal::lent(&sample, true) };
        let marshal_cell = marshal.cell();
        // SAFETY: a marshal this crate made.
        let first = unsafe { kept_copy_of(marshal_cell.loan()) }
            .expect("a place and room")
            .cast::<KeptSample>();
        // SAFETY: the places the clones filled, live until they are let go of below.
        unsafe {
            let holders = |kept: *mut KeptSample| (*kept).parts._block.holders();
            assert_eq!(holders(first), 1, "the parts alone hold it");
            let first_cell = (*first).marshal.cell();
            let loaned = first_cell.loan();
            let _ = (z_sample_attachment(loaned), z_sample_encoding(loaned));
            assert_eq!(holders(first), 1, "its views take no share");
            let second = kept_copy_of(loaned)
                .expect("a second copy")
                .cast::<KeptSample>();
            assert_eq!(holders(first), 1, "a clone takes no share of it");
            assert_eq!(holders(second), 1, "a clone holds a block of its own");
            free_sample_marshal(first.cast::<c_void>());
            let second_cell = (*second).marshal.cell();
            assert_eq!(
                bytes_at(z_sample_payload(second_cell.loan())),
                Some(&b"payload"[..])
            );
            free_sample_marshal(second.cast::<c_void>());
        }
    }

    /// A clone refused room for the bytes it reads is no copy: it answers pico's out-of-memory
    /// code, and the original reads as it did. Turned red by a copy that answers success for
    /// bytes no block of the payload arena can hold.
    #[test]
    fn a_clone_refused_room_for_its_bytes_takes_nothing() {
        let room = crate::process_pool::payload_room();
        let payload = alloc::vec![b'p'; room + 1];
        let sample = SampleRef::new(
            "demo/refused",
            &payload,
            SampleKind::Put,
            Reliability::Reliable,
        );
        // SAFETY: the marshal is let go before `sample`.
        let marshal = unsafe { SampleMarshal::lent(&sample, true) };
        let marshal_cell = marshal.cell();
        // SAFETY: a marshal this crate made.
        let refused = unsafe { kept_copy_of(marshal_cell.loan()) };
        assert_eq!(
            refused.err(),
            Some(crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY)
        );
        // SAFETY: the payload view of the live marshal.
        let read = unsafe { bytes_at(z_sample_payload(marshal_cell.loan())) };
        assert_eq!(read.map(<[u8]>::len), Some(room + 1));
    }

    /// The marshal a callback is handed holds nothing of its own: its key, payload, attachment and
    /// encoding schema are read where the view holds them, which is what lets a delivery skip any
    /// drop. Turned red by a lent marshal that copies any of them, which nothing would then let go.
    #[test]
    fn a_sample_handed_to_its_callback_holds_only_what_its_view_lends() {
        let view = HeldView {
            key: "demo/lends",
            payload: b"payload",
            attachment: b"attachment",
        };
        let sample = view.record();
        // SAFETY: the marshal is let go before `sample` and `view`.
        let marshal = unsafe { SampleMarshal::lent(&sample, true) };
        let marshal_cell = marshal.cell();
        let loaned = marshal_cell.loan();
        // SAFETY: the views of the live marshal.
        unsafe {
            assert_eq!((*z_sample_keyexpr(loaned))._start, view.key.as_ptr());
            assert_eq!(
                bytes_at(z_sample_payload(loaned)).map(<[u8]>::as_ptr),
                Some(view.payload.as_ptr())
            );
            assert_eq!(
                bytes_at(z_sample_attachment(loaned)).map(<[u8]>::as_ptr),
                Some(view.attachment.as_ptr())
            );
        }

        let encoded = EncodedView { schema: b"utf8" };
        let sample = encoded.record();
        // SAFETY: the marshal is let go before `sample` and `encoded`.
        let marshal = unsafe { SampleMarshal::lent(&sample, true) };
        let marshal_cell = marshal.cell();
        // SAFETY: the encoding view of the live marshal.
        let hint =
            unsafe { crate::encoding::encoding_view(z_sample_encoding(marshal_cell.loan())) }
                .expect("the view carried one");
        assert_eq!(
            hint.schema.map(<[u8]>::as_ptr),
            Some(encoded.schema.as_ptr())
        );
    }

    /// A sample taken from its callback is a copy of its own, written in its place and bound there:
    /// its key, payload and attachment read as the view's from bytes of its own, and the views it
    /// hands out point into it, not into the marshal it was copied from, which is gone by then.
    #[test]
    fn a_cloned_sample_is_a_bound_copy_in_a_place_of_its_own() {
        let view = HeldView {
            key: "demo/clone",
            payload: b"payload",
            attachment: b"attachment",
        };
        let sample = view.record();
        // SAFETY: the marshal is let go before `sample` and `view`.
        let marshal = unsafe { SampleMarshal::lent(&sample, true) };
        let marshal_cell = marshal.cell();
        // SAFETY: a marshal this crate made.
        let owned =
            unsafe { kept_copy_of(marshal_cell.loan()) }.expect("a place and room for the copy");
        let copy = owned.cast::<KeptSample>();
        // SAFETY: the place the clone filled, live until it is let go of below.
        unsafe {
            let copy_cell = (*copy).marshal.cell();
            let loaned = copy_cell.loan();
            assert_eq!(keyexpr_str(z_sample_keyexpr(loaned)), Some("demo/clone"));
            assert_ne!((*z_sample_keyexpr(loaned))._start, view.key.as_ptr());
            let payload = bytes_at(z_sample_payload(loaned)).expect("a payload");
            assert_eq!(payload, b"payload");
            assert_eq!(
                payload.as_ptr(),
                (*copy).parts.sample.payload.as_ptr(),
                "the payload's view is bound to the copy"
            );
            let attachment = bytes_at(z_sample_attachment(loaned)).expect("an attachment");
            assert_eq!(attachment, b"attachment");
            assert_eq!(
                Some(attachment.as_ptr()),
                (*copy).parts.sample.attachment.map(<[u8]>::as_ptr),
                "the attachment's view is bound to the copy"
            );
            free_sample_marshal(owned);
        }
    }

    /// A view whose sample carries an encoding with a schema, where the view holds it.
    struct EncodedView<'a> {
        schema: &'a [u8],
    }

    impl EncodedView<'_> {
        /// The put the view holds, as the record a subscriber is handed.
        fn record(&self) -> SampleRef<'_> {
            SampleRef {
                encoding: Some((7, Some(self.schema))),
                ..SampleRef::new("demo/encoded", b"x", SampleKind::Put, Reliability::Reliable)
            }
        }
    }

    /// The encoding a sample carried is held in its marshal: the owned encoding
    /// `z_sample_encoding` hands out points inside the marshal, so the sample's encoding took no
    /// allocation of its own, and it reads what the view carried, where the view holds it. A
    /// sample kept past its callback holds a schema of its own, which reads the same once the
    /// marshal it was copied from is gone; a sample that carried none hands out the default
    /// encoding, never NULL.
    #[test]
    fn a_samples_encoding_is_held_in_its_marshal() {
        let view = EncodedView { schema: b"utf8" };
        let sample = view.record();
        // SAFETY: the marshal is let go before `sample` and `view`.
        let marshal = unsafe { SampleMarshal::lent(&sample, true) };
        let marshal_cell = marshal.cell();
        // SAFETY: a sample this crate marshalled.
        let loaned = unsafe { z_sample_encoding(marshal_cell.loan()) };
        assert!(!loaned.is_null(), "the sample carried an encoding");
        // SAFETY: the loaned encoding the accessor handed out, of the live marshal.
        let handle = unsafe { (*loaned).handle } as usize;
        assert!(
            inside(&marshal, handle),
            "the encoding lies in the marshal, not in a box of its own"
        );
        // SAFETY: as above.
        let hint = unsafe { crate::encoding::encoding_view(loaned) }.expect("bound");
        assert_eq!((hint.packed_id, hint.schema), (7, Some(&b"utf8"[..])));
        assert_eq!(
            hint.schema.map(<[u8]>::as_ptr),
            Some(view.schema.as_ptr()),
            "the schema is read where the view holds it, not copied"
        );
        // SAFETY: a marshal this crate made.
        let kept = unsafe { kept_copy_of(marshal_cell.loan()) }
            .expect("room for the copy")
            .cast::<KeptSample>();
        // SAFETY: the kept copy, bound at its final address, live until it is let go of below.
        unsafe {
            let kept_cell = (*kept).marshal.cell();
            let kept_hint =
                crate::encoding::encoding_view(z_sample_encoding(kept_cell.loan())).expect("kept");
            assert_eq!(
                (kept_hint.packed_id, kept_hint.schema),
                (7, Some(&b"utf8"[..]))
            );
            assert_ne!(
                kept_hint.schema.map(<[u8]>::as_ptr),
                Some(view.schema.as_ptr()),
                "a kept sample's schema is its own"
            );
            free_sample_marshal(kept.cast::<c_void>());
        }

        let plain = SampleRef::new("demo/plain", b"x", SampleKind::Put, Reliability::Reliable);
        // SAFETY: the marshal is let go before `plain`.
        let none = unsafe { SampleMarshal::lent(&plain, true) };
        let none_cell = none.cell();
        // SAFETY: a sample this crate marshalled.
        let carried = unsafe { z_sample_encoding(none_cell.loan()) };
        assert_eq!(
            carried,
            crate::encoding::z_encoding_loan_default(),
            "no encoding carried, the default handed out"
        );
    }

    unsafe extern "C" fn never_called(_: *const z_loaned_sample_t, _: *mut c_void) {}

    unsafe extern "C" fn count_drop(context: *mut c_void) {
        *(context as *mut usize) += 1;
    }

    /// A moved sample closure whose drop counts into `drops`.
    fn counted_closure(drops: &mut usize) -> z_moved_closure_sample_t {
        z_moved_closure_sample_t {
            _this: z_owned_closure_sample_t {
                context: (drops as *mut usize).cast::<c_void>(),
                call: Some(never_called),
                drop: Some(count_drop),
            },
        }
    }

    /// Both subscriber doors run one body, which takes the moved closure first: a refused
    /// declaration on no session runs the closure's drop once and leaves the caller's closure
    /// null, through either door, and through the owned one with no place to write its subscriber,
    /// which is the background door's form. A missing closure is refused by both.
    #[test]
    fn both_subscriber_doors_take_the_closure_and_refuse_alike() {
        let mut out = z_owned_subscriber_t::null_value();
        let mut drops = 0usize;
        let mut closure = counted_closure(&mut drops);
        // SAFETY: every pointer is null or points at a live value of its type.
        let rc = unsafe {
            z_declare_subscriber(
                core::ptr::null(),
                &mut out,
                core::ptr::null(),
                &mut closure,
                core::ptr::null(),
            )
        };
        assert_eq!(rc, Z_ERR_NULL, "no session");
        assert_eq!(drops, 1, "the refused declaration ran the closure's drop");
        assert!(closure._this.call.is_none() && closure._this.drop.is_none());
        assert!(out.handle.is_null());

        let mut drops = 0usize;
        let mut closure = counted_closure(&mut drops);
        // SAFETY: as above.
        let rc = unsafe {
            z_declare_background_subscriber(
                core::ptr::null(),
                core::ptr::null(),
                &mut closure,
                core::ptr::null(),
            )
        };
        assert_eq!(rc, Z_ERR_NULL, "no session");
        assert_eq!(
            drops, 1,
            "the background door took the closure as the owned one does"
        );
        assert!(closure._this.call.is_none() && closure._this.drop.is_none());

        let mut drops = 0usize;
        let mut closure = counted_closure(&mut drops);
        // SAFETY: as above.
        let rc = unsafe {
            z_declare_subscriber(
                core::ptr::null(),
                core::ptr::null_mut(),
                core::ptr::null(),
                &mut closure,
                core::ptr::null(),
            )
        };
        assert_eq!(rc, Z_ERR_NULL, "no session");
        assert_eq!(
            drops, 1,
            "a door handed no subscriber to write took the closure as the background one does"
        );
        assert!(closure._this.drop.is_none());
        // SAFETY: the caller's closure, dropped once.
        unsafe { z_closure_sample_drop(&mut closure) };
        assert_eq!(drops, 1);

        // SAFETY: as above.
        let (owned, background) = unsafe {
            (
                z_declare_subscriber(
                    core::ptr::null(),
                    &mut out,
                    core::ptr::null(),
                    core::ptr::null_mut(),
                    core::ptr::null(),
                ),
                z_declare_background_subscriber(
                    core::ptr::null(),
                    core::ptr::null(),
                    core::ptr::null_mut(),
                    core::ptr::null(),
                ),
            )
        };
        assert_eq!((owned, background), (Z_ERR_NULL, Z_ERR_NULL), "no closure");
    }
}
