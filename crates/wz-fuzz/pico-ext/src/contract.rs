// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the doors that name a session's links, or lend it the program's memory, answer, in one
//! place: each door's codes as its declaration states them (`crates/wz-capi-port/include/zext/`),
//! each beside the one condition it is stated under, and the refusal a call's own arguments
//! require. A target says what it handed in and what has become of the session ([`Moment`]); whether
//! the answer is one the header allows is judged here and nowhere else.
//!
//! Two rules hold for every door. A refusal the arguments require is the whole answer, whatever the
//! session is in: the headers state the size rule and a member out of its range before the session
//! and its policies (`publication.h`, the writes). And a code stated under a condition is refused
//! outside it, so a door that answers a lost link on a session whose link stands is a finding.

use wz_capi_pico::link_cause::*;
use wz_capi_pico::link_peer::zext_reply_get_link_peer;
use wz_capi_pico::result::{
    ZResult, ZEXT_ERR_BUSY, ZEXT_ERR_NOT_FOUND, ZEXT_ERR_POLICY_OFF, ZEXT_ERR_UNSUPPORTED,
    Z_EINVAL, Z_ERR_NULL, Z_ERR_SESSION_CLOSED, Z_ERR_SYSTEM_OUT_OF_MEMORY,
    Z_ERR_TIMESTAMP_GENERATION_FAILED, Z_ERR_TRANSPORT_NOT_AVAILABLE, Z_ERR_TRANSPORT_TX_FAILED,
    Z_OK, Z_RES_CHANNEL_CLOSED, Z_RES_CHANNEL_NODATA,
};
use wz_capi_pico::zid::z_id_t;
use wz_capi_pico::{z_loaned_reply_t, z_reply_is_ok};
use wz_session_wire_fixtures::opening::BATCH;

use crate::far_end::far_zid;
use crate::stated;

/// The session a door answers for, and the call, as far as an answer turns on them.
#[derive(Clone, Copy, Debug, Default)]
pub struct Moment {
    /// A link the session dialled has ended ([`crate::far_end::FarEnd::link_ended`]).
    pub link_ended: bool,
    /// A link is up ([`crate::far_end::FarEnd::link_up`]).
    pub link_up: bool,
    /// The call states what its upstream twin has no member for: a set of links, a retry.
    pub stated: bool,
    /// The call is a write that states a retry of some attempts.
    pub retried: bool,
    /// The message leaves as a chain of fragments ([`chained`]).
    pub chained: bool,
}

/// The condition a door's header states a code under.
#[derive(Clone, Copy, Debug)]
pub enum When {
    /// The header states the code with no condition the target can see.
    Always,
    /// Of a member the upstream call has none of: the policy that admits it, the engine that
    /// carries it out.
    Stated,
    /// Of a write's retry: no link had room for the write on any pass.
    Retried,
    /// The session is closed, or its link did not take what it was told: either follows the end of
    /// a link it dialled.
    LinkEnded,
    /// The session holds no transport: its first link is not up yet, or the last one ended and
    /// none came up since (`session.h`, `before the transport`).
    NoLinkUp,
    /// No link took the message: none is up (`session.h`, `before the transport`), one that came
    /// up again may not be ready, and a chain of fragments may be more than the link's bound holds
    /// (`session.h`, `no call waits`).
    NotTaken,
}

impl When {
    fn holds(self, at: Moment) -> bool {
        match self {
            Self::Always => true,
            Self::Stated => at.stated,
            Self::Retried => at.retried,
            Self::LinkEnded => at.link_ended,
            Self::NoLinkUp => !at.link_up,
            Self::NotTaken => !at.link_up || at.link_ended || at.chained,
        }
    }
}

/// The codes a door answers a call whose arguments it has no refusal for, each with its condition.
pub struct Answers(&'static [(ZResult, When)]);

use When::{Always, LinkEnded, NoLinkUp, NotTaken, Retried, Stated};

/// A door that refuses its arguments or answers `Z_OK`: `zext_link_set_from_slots`, a channel's
/// storage size, placing and counts, `zext_session_set_history_clock`,
/// `zext_advanced_subscriber_get_losses`.
pub const OK: Answers = Answers(&[(Z_OK, Always)]);

/// A payload copied onto the heap.
pub const BYTES: Answers = Answers(&[(Z_OK, Always), (Z_ERR_SYSTEM_OUT_OF_MEMORY, Always)]);

/// An entity or a key declared on a set of links (`routing.h`, `publication.h`). A declaration
/// made while no link is up is kept, so it is no transport's refusal; one its link did not take is.
/// `ZEXT_ERR_BUSY` waits for a peer to be told of what went (`errors.h`), and the far end takes
/// every send, so no declaration of these targets answers it.
pub const DECLARE: Answers = Answers(&[
    (Z_OK, Always),
    (Z_ERR_SYSTEM_OUT_OF_MEMORY, Always),
    (ZEXT_ERR_POLICY_OFF, Stated),
    (ZEXT_ERR_UNSUPPORTED, Stated),
    (Z_ERR_SESSION_CLOSED, LinkEnded),
    (Z_ERR_TRANSPORT_TX_FAILED, LinkEnded),
]);

/// A put or a delete of a session (`publication.h`, the writes; `session.h`, a driven session
/// before its transport and past a link's bound).
pub const WRITE: Answers = Answers(&[
    (Z_OK, Always),
    (ZEXT_ERR_POLICY_OFF, Stated),
    (ZEXT_ERR_UNSUPPORTED, Stated),
    (ZEXT_ERR_BUSY, Retried),
    (Z_ERR_TRANSPORT_TX_FAILED, NotTaken),
]);

/// A put or a delete of a publisher: a session's, and its session closed.
pub const PUBLISHER_WRITE: Answers = Answers(&[
    (Z_OK, Always),
    (ZEXT_ERR_POLICY_OFF, Stated),
    (ZEXT_ERR_UNSUPPORTED, Stated),
    (ZEXT_ERR_BUSY, Retried),
    (Z_ERR_SESSION_CLOSED, LinkEnded),
    (Z_ERR_TRANSPORT_TX_FAILED, NotTaken),
]);

/// A get (`routing.h`): out of memory is a session with no place left for a pending one.
pub const GET: Answers = Answers(&[
    (Z_OK, Always),
    (Z_ERR_SYSTEM_OUT_OF_MEMORY, Always),
    (ZEXT_ERR_POLICY_OFF, Stated),
    (ZEXT_ERR_UNSUPPORTED, Stated),
    (Z_ERR_SESSION_CLOSED, LinkEnded),
    (Z_ERR_TRANSPORT_NOT_AVAILABLE, NoLinkUp),
]);

/// An entity's set, or its write filter link by link, read back (`links.h`).
pub const ENTITY_READ: Answers = Answers(&[
    (Z_OK, Always),
    (ZEXT_ERR_UNSUPPORTED, Always),
    (Z_ERR_SESSION_CLOSED, LinkEnded),
]);

/// A key's set read off the key itself (`links.h`): a closed session changes nothing, and a key
/// with no declaration of its own is `Z_EINVAL`.
pub const KEY_READ: Answers = Answers(&[(Z_OK, Always), (Z_EINVAL, Always)]);

/// `z_undeclare_keyexpr`.
pub const KEY_UNDECLARE: Answers = Answers(&[
    (Z_OK, Always),
    (Z_EINVAL, Always),
    (Z_ERR_SESSION_CLOSED, LinkEnded),
]);

/// A config's table of sets (`links.h`): its sets are judged one by one, so which of the two a
/// table of several bad sets answers is not stated.
pub const TABLE: Answers = Answers(&[(Z_OK, Always), (Z_ERR_NULL, Always), (Z_EINVAL, Always)]);

/// A link events listener (`links.h`).
pub const LISTENER: Answers = Answers(&[
    (Z_OK, Always),
    (Z_ERR_SYSTEM_OUT_OF_MEMORY, Always),
    (Z_ERR_SESSION_CLOSED, LinkEnded),
]);

/// A receive from a channel that waits for nothing (`memory.h`).
pub const RECEIVE: Answers = Answers(&[
    (Z_OK, Always),
    (Z_RES_CHANNEL_NODATA, Always),
    (Z_RES_CHANNEL_CLOSED, Always),
]);

/// The share of the rows kept for history caches (`session.h`): how many the build keeps is not
/// the program's to know, so a share past them may be refused and one of no row may not, unless
/// the build keeps none and refuses every share.
pub const HISTORY_SHARE: Answers = Answers(&[
    (Z_OK, Always),
    (ZEXT_ERR_UNSUPPORTED, Always),
    (Z_EINVAL, Stated),
    (Z_ERR_SESSION_CLOSED, LinkEnded),
]);

/// An advanced publisher or subscriber declared over lent bytes (`memory.h`): past the refusal of
/// the bytes, what the plain declarations it is made of answer, as its upstream twin returns theirs.
pub const ADVANCED_DECLARE: Answers = Answers(&[
    (Z_OK, Always),
    (Z_ERR_SYSTEM_OUT_OF_MEMORY, Always),
    (Z_ERR_SESSION_CLOSED, LinkEnded),
    (Z_ERR_TRANSPORT_TX_FAILED, LinkEnded),
]);

/// A put or a delete of an advanced publisher: a publisher's, which its upstream twin returns, and
/// before it the stamp and the cache's room (`memory.h`): the program's clock that answers no time,
/// or one past which the session has none left, and a full cache that refuses the new sample.
pub const ADVANCED_WRITE: Answers = Answers(&[
    (Z_OK, Always),
    (Z_ERR_TIMESTAMP_GENERATION_FAILED, Always),
    (Z_ERR_SYSTEM_OUT_OF_MEMORY, Always),
    (Z_ERR_SESSION_CLOSED, LinkEnded),
    (Z_ERR_TRANSPORT_TX_FAILED, NotTaken),
]);

impl Answers {
    /// Whether `rc` is what the header states for a call whose arguments require `refused`, or
    /// nothing, made at `at`; what is wrong with it otherwise.
    pub fn judge(&self, refused: Option<ZResult>, at: Moment, rc: ZResult) -> Result<(), String> {
        if let Some(code) = refused {
            return if rc == code {
                Ok(())
            } else {
                Err(format!("answered {rc} where its arguments require {code}"))
            };
        }
        let Self(listed) = self;
        match listed.iter().find(|(code, _)| *code == rc) {
            None => Err(format!(
                "answered {rc}, a code its documentation does not state for this call ({listed:?})"
            )),
            Some((_, when)) if !when.holds(at) => Err(format!(
                "answered {rc}, stated under {when:?} alone, at {at:?}"
            )),
            Some(_) => Ok(()),
        }
    }

    /// Hold `rc`, the answer of the call named `call`, to [`Self::judge`].
    pub fn hold(&self, call: &str, refused: Option<ZResult>, at: Moment, rc: ZResult) {
        if let Err(wrong) = self.judge(refused, at, rc) {
            panic!("{call}: {wrong}");
        }
    }
}

/// `Z_EINVAL` where `refused`: the one refusal most doors have for an argument.
pub fn invalid(refused: bool) -> Option<ZResult> {
    refused.then_some(Z_EINVAL)
}

/// Whether a program's stack may state `kind` as why its link went (`transport.h`,
/// `zext_transport_failed`). Of 8 to 127, which are what a session finds itself and why a call failed,
/// a stack states only the three that it finds too.
pub fn stack_states(kind: zext_cause_kind_t) -> bool {
    matches!(
        kind,
        ZEXT_LINK_CAUSE_UNSTATED
            | ZEXT_LINK_CAUSE_REFUSED
            | ZEXT_LINK_CAUSE_RESET
            | ZEXT_LINK_CAUSE_TIMEOUT
            | ZEXT_LINK_CAUSE_UNREACHABLE
            | ZEXT_LINK_CAUSE_CLOSED_BY_PEER
            | ZEXT_LINK_CAUSE_RESYNC
            | ZEXT_LINK_CAUSE_CLOSED_HERE
            | ZEXT_LINK_CAUSE_NAME_NOT_FOUND
            | ZEXT_LINK_CAUSE_SECURE
            | ZEXT_LINK_CAUSE_NO_SOCKET
            | ZEXT_LINK_CAUSE_OTHER
    )
}

/// Whether a link events listener may be told `kind` of a link that stood: what the stack states of
/// it, handed on as stated, or what the session found itself (`transport.h`, the kinds).
pub fn told_of_a_link(kind: zext_cause_kind_t) -> bool {
    stack_states(kind)
        || matches!(
            kind,
            ZEXT_LINK_CAUSE_OVERREAD
                | ZEXT_LINK_CAUSE_MID_FRAME
                | ZEXT_LINK_CAUSE_BROKEN_STATE
                | ZEXT_LINK_CAUSE_PROTOCOL
        )
}

/// Hold what a reply handed to a get answers of the node at the far end of its link (`links.h`): the
/// far end, or none and the id left as it was. The session's own replies name none, and of a session
/// with no queryable those are the errors a get ends with, so an ok reply names the far end.
/// Whether the reply named it.
///
/// # Safety
/// `reply` is a loaned reply, live for the call.
pub unsafe fn reply_link_peer(reply: *const z_loaned_reply_t) -> bool {
    const UNWRITTEN: [u8; 16] = [0xEE; 16];
    let mut id = z_id_t { id: UNWRITTEN };
    let rc = zext_reply_get_link_peer(reply, &mut id);
    stated("reply_get_link_peer", rc, &[Z_OK, ZEXT_ERR_NOT_FOUND]);
    if rc == Z_OK {
        assert_eq!(
            id.id,
            far_zid().id,
            "a reply names a node other than the far end"
        );
        return true;
    }
    assert_eq!(
        id.id, UNWRITTEN,
        "reply_get_link_peer wrote its out with {rc}"
    );
    assert!(
        !z_reply_is_ok(reply),
        "an ok reply of the far end's names no node"
    );
    false
}

/// Whether a write of a payload of `len` bytes may leave as a chain of fragments: past one batch
/// with the headers, the key and the extensions a write of these targets carries, which take less
/// than the room left for them here.
pub fn chained(len: usize) -> bool {
    const BESIDE_THE_PAYLOAD: usize = 128;
    len + BESIDE_THE_PAYLOAD > usize::from(BATCH)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::far_end::FarEnd;
    use std::cell::{Cell, RefCell};
    use std::ffi::{c_void, CStr};
    use wz_capi_pico::closures::{
        zext_closure_link_event_with_cause, zext_closure_link_event_with_cause_move,
        zext_loaned_link_event_with_cause_t, zext_owned_closure_link_event_with_cause_t,
    };
    use wz_capi_pico::connectivity::{
        z_link_event_kind, z_link_events_listener_drop, z_link_events_listener_move,
        z_owned_link_events_listener_t, zext_declare_link_events_listener,
    };
    use wz_capi_pico::publication::{
        zext_put, zext_put_options_default, zext_put_options_t, zext_retry_t,
    };
    use wz_capi_pico::result::Z_ERR_GENERIC;
    use wz_capi_pico::{
        z_bytes_copy_from_buf, z_bytes_move, z_closure_reply, z_closure_reply_move, z_get,
        z_get_options_default, z_get_options_t, z_owned_bytes_t, z_owned_closure_reply_t,
        z_query_consolidation_none, z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t,
        Z_SAMPLE_KIND_DELETE,
    };

    const NONE: zext_retry_t = zext_retry_t {
        attempts: 0,
        delay_us: 0,
    };

    fn retry(attempts: u32, delay_us: u32) -> zext_retry_t {
        zext_retry_t { attempts, delay_us }
    }

    /// A code stated under a condition is taken where it holds and refused where it does not, and a
    /// refusal the arguments require is the whole answer. Turned red by a `judge` that reads the
    /// codes and not their conditions.
    #[test]
    fn a_code_is_judged_with_its_condition() {
        let up = Moment {
            link_up: true,
            ..Moment::default()
        };
        let ended = Moment {
            link_ended: true,
            link_up: false,
            ..up
        };
        let chain = Moment {
            chained: chained(usize::from(BATCH)),
            ..up
        };
        let stated = Moment { stated: true, ..up };
        let retried = Moment {
            retried: true,
            ..stated
        };
        let write = |refused, at, rc| WRITE.judge(refused, at, rc).is_ok();
        assert!(write(None, up, Z_OK));
        assert!(!write(None, up, Z_ERR_TRANSPORT_NOT_AVAILABLE));
        assert!(!write(None, ended, Z_ERR_TRANSPORT_NOT_AVAILABLE));
        assert!(write(None, ended, Z_ERR_TRANSPORT_TX_FAILED));
        assert!(write(None, Moment::default(), Z_ERR_TRANSPORT_TX_FAILED));
        assert!(!write(None, up, Z_ERR_TRANSPORT_TX_FAILED));
        assert!(write(None, chain, Z_ERR_TRANSPORT_TX_FAILED));
        assert!(!write(None, up, ZEXT_ERR_POLICY_OFF));
        assert!(write(None, stated, ZEXT_ERR_POLICY_OFF));
        assert!(write(None, retried, ZEXT_ERR_BUSY));
        assert!(!write(None, stated, ZEXT_ERR_BUSY));
        assert!(!write(None, ended, Z_EINVAL));
        assert!(write(Some(Z_EINVAL), ended, Z_EINVAL));
        assert!(!write(Some(Z_EINVAL), ended, Z_ERR_TRANSPORT_NOT_AVAILABLE));
        // The generic error is a payload past the protocol's length alone, which no input holds.
        let advanced = |at, rc| ADVANCED_WRITE.judge(None, at, rc).is_ok();
        assert!(advanced(ended, Z_ERR_TRANSPORT_TX_FAILED));
        assert!(!advanced(up, Z_ERR_TRANSPORT_TX_FAILED));
        assert!(!advanced(ended, Z_ERR_TRANSPORT_NOT_AVAILABLE));
        assert!(!advanced(ended, Z_ERR_GENERIC));
    }

    /// A far end whose link is up.
    fn on_a_link() -> FarEnd {
        // SAFETY: no declaration is handed in.
        let mut far = unsafe { FarEnd::open(&mut [], &[]) };
        for _ in 0..4 {
            far.step();
        }
        assert!(far.link_up(), "four steps complete the handshake");
        far
    }

    fn cause(kind: zext_cause_kind_t) -> zext_link_cause_t {
        zext_link_cause_t {
            struct_size: core::mem::size_of::<zext_link_cause_t>(),
            kind,
            reserved: [0; 3],
            native: 0,
        }
    }

    /// Each reply of a get, in turn: whether it is ok, and whether it named the far end.
    type Replies = RefCell<Vec<(bool, bool)>>;

    unsafe extern "C" fn on_reply(reply: *mut z_loaned_reply_t, replies: *mut c_void) {
        let replies = &*(replies as *const Replies);
        replies
            .borrow_mut()
            .push((z_reply_is_ok(reply), reply_link_peer(reply)));
    }

    /// A reply the far end sends names it, and the error a get past its time ends with names no
    /// node. Turned red by a reply handed on without its link's node, or by a rule that takes the
    /// session's own error for the far end's.
    #[test]
    fn a_reply_names_the_far_end_and_the_error_of_a_get_past_its_time_no_node() {
        const KEY: &CStr = c"demo/one";
        const TIMEOUT_MS: u64 = 1_000;
        let mut far = on_a_link();
        let replies = Replies::default();
        // SAFETY: a live session; the key, the closure and the options are live for the call, the
        // closure moved once, and `replies` outlives the session.
        unsafe {
            let mut key: z_view_keyexpr_t = core::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut key, KEY.as_ptr()), Z_OK);
            let mut closure: z_owned_closure_reply_t = core::mem::zeroed();
            let context = core::ptr::from_ref(&replies).cast_mut().cast();
            assert_eq!(
                z_closure_reply(&mut closure, Some(on_reply), None, context),
                Z_OK
            );
            let mut options: z_get_options_t = core::mem::zeroed();
            z_get_options_default(&mut options);
            options.timeout_ms = TIMEOUT_MS;
            // Any other keeps an ok reply until the get's final, which the far end never sends.
            options.consolidation = z_query_consolidation_none();
            assert_eq!(
                z_get(
                    far.session(),
                    z_view_keyexpr_loan(&key),
                    core::ptr::null(),
                    z_closure_reply_move(&mut closure),
                    &mut options,
                ),
                Z_OK
            );
        }
        // A Response on the key by its text, a Reply of a Put, to each of the first ids a request may
        // have, which is the session's to number: it takes the one that answers what it asked.
        for rid in 0..4 {
            let mut response = vec![0x1B | 0x20 | 0x40, rid, 0, KEY.count_bytes() as u8];
            response.extend_from_slice(KEY.to_bytes());
            response.extend_from_slice(&[0x04, 0x01, 1, b'x']);
            far.message(&response, true);
        }
        assert_eq!(*replies.borrow(), [(true, true)]);
        far.advance(TIMEOUT_MS + 1);
        assert_eq!(*replies.borrow(), [(true, true), (false, false)]);
        // SAFETY: the session was opened with no declaration.
        unsafe { far.close(&mut []) };
    }

    unsafe extern "C" fn on_link_event(
        event: *const zext_loaned_link_event_with_cause_t,
        told: *mut c_void,
    ) {
        let mut why = cause(ZEXT_LINK_CAUSE_UNSTATED);
        assert_eq!(zext_link_event_get_cause(event, &mut why), Z_OK);
        if z_link_event_kind(zext_link_event_get_event(event)) == Z_SAMPLE_KIND_DELETE {
            (*(told as *const Cell<Option<zext_cause_kind_t>>)).set(Some(why.kind));
        }
    }

    /// The door takes the kinds a stack states and refuses every other, and a listener is told of a
    /// link that stood the kind its stack stated of it, each one the table holds. Turned red by a
    /// kind the library takes that the table leaves out.
    #[test]
    fn a_listener_is_told_the_kind_the_stack_stated_of_its_link() {
        for kind in 0..=u8::MAX {
            let mut far = on_a_link();
            let told: Cell<Option<zext_cause_kind_t>> = Cell::new(None);
            // SAFETY: a live session; the closure is made before it is moved, once, and `told`
            // outlives the listener, which is dropped once.
            unsafe {
                let mut callback = zext_owned_closure_link_event_with_cause_t {
                    context: core::ptr::null_mut(),
                    call: None,
                    drop: None,
                };
                let context = core::ptr::from_ref(&told).cast_mut().cast();
                assert_eq!(
                    zext_closure_link_event_with_cause(
                        &mut callback,
                        Some(on_link_event),
                        None,
                        context
                    ),
                    Z_OK
                );
                let mut listener: z_owned_link_events_listener_t = core::mem::zeroed();
                assert_eq!(
                    zext_declare_link_events_listener(
                        far.session(),
                        &mut listener,
                        zext_closure_link_event_with_cause_move(&mut callback),
                        core::ptr::null_mut(),
                    ),
                    Z_OK
                );
                let rc = far.fail(&cause(kind));
                assert_eq!(rc == Z_OK, stack_states(kind), "{kind}: answered {rc}");
                if rc == Z_OK {
                    let seen = told.get().expect("the link's end is told");
                    assert!(told_of_a_link(seen), "{kind}: told {seen}");
                    if kind != ZEXT_LINK_CAUSE_UNSTATED {
                        assert_eq!(seen, kind);
                    }
                }
                z_link_events_listener_drop(z_link_events_listener_move(&mut listener));
                far.close(&mut []);
            }
        }
    }

    /// The answer of `zext_put` stating `retry` in options handed in `whole`, or cut short of
    /// their first version.
    fn put(far: &FarEnd, retry: zext_retry_t, whole: bool) -> ZResult {
        // SAFETY: a live session; the key and the payload are live for the call, the payload moved
        // once, and the options are writable for their size.
        unsafe {
            let mut key: z_view_keyexpr_t = core::mem::zeroed();
            assert_eq!(
                z_view_keyexpr_from_str(&mut key, c"demo/links/one".as_ptr()),
                Z_OK
            );
            let mut body: z_owned_bytes_t = core::mem::zeroed();
            assert_eq!(z_bytes_copy_from_buf(&mut body, b"x".as_ptr(), 1), Z_OK);
            let mut ext: zext_put_options_t = core::mem::zeroed();
            ext.struct_size = core::mem::size_of::<zext_put_options_t>();
            zext_put_options_default(&mut ext);
            ext.retry = retry;
            if !whole {
                ext.struct_size = core::mem::offset_of!(zext_put_options_t, targets) - 1;
            }
            zext_put(
                far.session(),
                z_view_keyexpr_loan(&key),
                z_bytes_move(&mut body),
                core::ptr::null(),
                &ext,
            )
        }
    }

    /// The library answers a put as the table states, before its link is up, on the link and past
    /// its end: a retry of no attempts is the upstream put, whatever its delay, sent on the link and
    /// refused for want of a transport on either side of it, a retry of any count and any delay is
    /// taken, and options cut short are refused as such throughout. Turned red by a door that
    /// refuses a delay beside no attempts or a count past a byte, or that reads the session before
    /// its options.
    #[test]
    fn a_put_answers_as_the_table_states_around_its_link() {
        // SAFETY: no declaration is handed in.
        let mut far = unsafe { FarEnd::open(&mut [], &[(c"publisher-admission-retry", c"on")]) };
        let judged = |far: &FarEnd, stated: zext_retry_t, whole: bool| {
            let rc = put(far, stated, whole);
            let at = Moment {
                link_ended: far.link_ended(),
                link_up: far.link_up(),
                stated: stated.attempts > 0,
                retried: stated.attempts > 0,
                chained: chained(1),
            };
            WRITE.hold("zext_put", invalid(!whole), at, rc);
            rc
        };
        assert_eq!(judged(&far, NONE, true), Z_ERR_TRANSPORT_TX_FAILED);
        assert_eq!(judged(&far, NONE, false), Z_EINVAL);
        for _ in 0..4 {
            far.step();
        }
        assert!(far.link_up(), "four steps complete the handshake");
        assert_eq!(judged(&far, NONE, true), Z_OK);
        for taken in [retry(1, 1), retry(1, 0), retry(256, 65_536), retry(0, 1)] {
            assert_eq!(judged(&far, taken, true), Z_OK, "{taken:?}");
        }
        assert_eq!(far.fail(&cause(ZEXT_LINK_CAUSE_UNSTATED)), Z_OK);
        assert!(far.link_ended() && !far.link_up());
        assert_eq!(judged(&far, NONE, true), Z_ERR_TRANSPORT_TX_FAILED);
        assert_eq!(judged(&far, NONE, false), Z_EINVAL);
        // SAFETY: the session was opened with no declaration.
        unsafe { far.close(&mut []) };
    }
}
