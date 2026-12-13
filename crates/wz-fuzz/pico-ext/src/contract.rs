// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the doors that name a session's links, or lend it the program's memory, answer, in one
//! place: each door's codes as its declaration states them (`crates/wz-capi-core/include/zext/`),
//! each beside the one condition it is stated under, and the refusal a call's own arguments
//! require. A target says what it handed in and what has become of the session ([`Moment`]); whether
//! the answer is one the header allows is judged here and nowhere else.
//!
//! Two rules hold for every door. A refusal the arguments require is the whole answer, whatever the
//! session is in: the headers state the size rule and a member out of its range before the session
//! and its policies (`publication.h`, the writes). And a code stated under a condition is refused
//! outside it, so a door that answers a lost link on a session whose link stands is a finding.

use wz_capi_pico::publication::zext_retry_t;
use wz_capi_pico::result::{
    ZResult, ZEXT_ERR_POLICY_OFF, ZEXT_ERR_UNSUPPORTED, Z_EINVAL, Z_ERR_NULL, Z_ERR_SESSION_CLOSED,
    Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_ERR_TIMESTAMP_GENERATION_FAILED, Z_ERR_TRANSPORT_NOT_AVAILABLE,
    Z_ERR_TRANSPORT_TX_FAILED, Z_OK, Z_RES_CHANNEL_CLOSED, Z_RES_CHANNEL_NODATA,
};
use wz_fuzz_ingress_common::BATCH;

/// The session a door answers for, and the call, as far as an answer turns on them.
#[derive(Clone, Copy, Debug, Default)]
pub struct Moment {
    /// A link the session dialled has ended ([`crate::far_end::FarEnd::link_ended`]).
    pub link_ended: bool,
    /// A link is up ([`crate::far_end::FarEnd::link_up`]).
    pub link_up: bool,
    /// The call states what its upstream twin has no member for: a set of links, a retry.
    pub stated: bool,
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
    /// The session is closed, or its link did not take what it was told: either follows the end of
    /// a link it dialled.
    LinkEnded,
    /// The session holds no transport: its first link is not up yet, or the last one ended and
    /// none came up since (`session.h`, `before the transport`).
    NoLinkUp,
    /// The link could not take the message at once: one that came up again may not be ready, and a
    /// chain of fragments may be more than the link's bound holds (`session.h`, `no call waits`).
    LinkEndedOrChained,
}

impl When {
    fn holds(self, at: Moment) -> bool {
        match self {
            Self::Always => true,
            Self::Stated => at.stated,
            Self::LinkEnded => at.link_ended,
            Self::NoLinkUp => !at.link_up,
            Self::LinkEndedOrChained => at.link_ended || at.chained,
        }
    }
}

/// The codes a door answers a call whose arguments it has no refusal for, each with its condition.
pub struct Answers(&'static [(ZResult, When)]);

use When::{Always, LinkEnded, LinkEndedOrChained, NoLinkUp, Stated};

/// A door that refuses its arguments or answers `Z_OK`: `zext_link_set_from_slots`, a channel's
/// storage size, placing and counts, `zext_session_set_history_clock`,
/// `zext_advanced_subscriber_get_losses`.
pub const OK: Answers = Answers(&[(Z_OK, Always)]);

/// A payload copied onto the heap.
pub const BYTES: Answers = Answers(&[(Z_OK, Always), (Z_ERR_SYSTEM_OUT_OF_MEMORY, Always)]);

/// An entity or a key declared on a set of links (`routing.h`, `publication.h`). A declaration
/// made while no link is up is kept, so it is no transport's refusal; one its link did not take is.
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
    (Z_ERR_TRANSPORT_NOT_AVAILABLE, NoLinkUp),
    (Z_ERR_TRANSPORT_TX_FAILED, LinkEndedOrChained),
]);

/// A put or a delete of a publisher: a session's, and its session closed.
pub const PUBLISHER_WRITE: Answers = Answers(&[
    (Z_OK, Always),
    (ZEXT_ERR_POLICY_OFF, Stated),
    (ZEXT_ERR_UNSUPPORTED, Stated),
    (Z_ERR_SESSION_CLOSED, LinkEnded),
    (Z_ERR_TRANSPORT_NOT_AVAILABLE, NoLinkUp),
    (Z_ERR_TRANSPORT_TX_FAILED, LinkEndedOrChained),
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

/// A config's table of sets (`links.h`): its rows are judged one by one, so which of the two a
/// table of several bad rows answers is not stated.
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
/// the program's to know, so a share past them may be refused and one of no row may not.
pub const HISTORY_SHARE: Answers = Answers(&[
    (Z_OK, Always),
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
    (Z_ERR_TRANSPORT_NOT_AVAILABLE, NoLinkUp),
    (Z_ERR_TRANSPORT_TX_FAILED, LinkEndedOrChained),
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

/// The refusal the options of a write require for the retry they state: `Z_EINVAL` for a struct
/// not handed in `whole`, and for a member zero or past its range beside one that is set. All zero
/// states no retry and requires none (`publication.h`, `zext_retry_t`).
pub fn retry_refusal(whole: bool, retry: zext_retry_t) -> Option<ZResult> {
    let in_range = (1..=255).contains(&retry.attempts) && (1..=65_535).contains(&retry.delay_ms);
    (!whole || (retry != zext_retry_t::default() && !in_range)).then_some(Z_EINVAL)
}

/// `Z_EINVAL` where `refused`: the one refusal most doors have for an argument.
pub fn invalid(refused: bool) -> Option<ZResult> {
    refused.then_some(Z_EINVAL)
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
    use wz_capi_pico::link_cause::zext_link_cause_t;
    use wz_capi_pico::publication::{zext_put, zext_put_options_default, zext_put_options_t};
    use wz_capi_pico::result::Z_ERR_GENERIC;
    use wz_capi_pico::{
        z_bytes_copy_from_buf, z_bytes_move, z_owned_bytes_t, z_view_keyexpr_from_str,
        z_view_keyexpr_loan, z_view_keyexpr_t,
    };

    const NONE: zext_retry_t = zext_retry_t {
        attempts: 0,
        delay_ms: 0,
    };

    fn retry(attempts: u32, delay_ms: u32) -> zext_retry_t {
        zext_retry_t { attempts, delay_ms }
    }

    /// A retry of all zero states none; a member zero beside one that is set, or past its range,
    /// and a struct cut short are refused. Turned red by a `retry_refusal` that reads the range
    /// alone.
    #[test]
    fn a_retry_of_all_zero_states_none() {
        assert_eq!(retry_refusal(true, NONE), None);
        assert_eq!(retry_refusal(true, retry(255, 65_535)), None);
        for refused in [retry(0, 1), retry(1, 0), retry(256, 1), retry(1, 65_536)] {
            assert_eq!(retry_refusal(true, refused), Some(Z_EINVAL), "{refused:?}");
        }
        assert_eq!(retry_refusal(false, NONE), Some(Z_EINVAL));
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
        let write = |refused, at, rc| WRITE.judge(refused, at, rc).is_ok();
        assert!(write(None, up, Z_OK));
        assert!(!write(None, up, Z_ERR_TRANSPORT_NOT_AVAILABLE));
        assert!(write(None, ended, Z_ERR_TRANSPORT_NOT_AVAILABLE));
        assert!(write(
            None,
            Moment::default(),
            Z_ERR_TRANSPORT_NOT_AVAILABLE
        ));
        assert!(!write(None, up, Z_ERR_TRANSPORT_TX_FAILED));
        assert!(write(None, chain, Z_ERR_TRANSPORT_TX_FAILED));
        assert!(!write(None, up, ZEXT_ERR_POLICY_OFF));
        assert!(write(None, stated, ZEXT_ERR_POLICY_OFF));
        assert!(!write(None, ended, Z_EINVAL));
        assert!(write(Some(Z_EINVAL), ended, Z_EINVAL));
        assert!(!write(Some(Z_EINVAL), ended, Z_ERR_TRANSPORT_NOT_AVAILABLE));
        // The generic error is a payload past the protocol's length alone, which no input holds.
        let advanced = |at, rc| ADVANCED_WRITE.judge(None, at, rc).is_ok();
        assert!(advanced(ended, Z_ERR_TRANSPORT_NOT_AVAILABLE));
        assert!(!advanced(up, Z_ERR_TRANSPORT_NOT_AVAILABLE));
        assert!(!advanced(ended, Z_ERR_GENERIC));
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
    /// its end: a retry of all zero is the upstream put, sent on the link and refused for want of a
    /// transport on either side of it, and one out of its range is refused as such throughout.
    /// Turned red by a door that refuses the zero retry, or that reads the session before its
    /// options.
    #[test]
    fn a_put_answers_as_the_table_states_around_its_link() {
        // SAFETY: no declaration is handed in.
        let mut far = unsafe { FarEnd::open(&mut [], &[(c"publisher-admission-retry", c"on")]) };
        let judged = |far: &FarEnd, stated: zext_retry_t, whole: bool| {
            let rc = put(far, stated, whole);
            let at = Moment {
                link_ended: far.link_ended(),
                link_up: far.link_up(),
                stated: stated != NONE,
                chained: chained(1),
            };
            WRITE.hold("zext_put", retry_refusal(whole, stated), at, rc);
            rc
        };
        assert_eq!(judged(&far, NONE, true), Z_ERR_TRANSPORT_NOT_AVAILABLE);
        assert_eq!(judged(&far, retry(0, 1), true), Z_EINVAL);
        for _ in 0..4 {
            far.step();
        }
        assert!(far.link_up(), "four steps complete the handshake");
        assert_eq!(judged(&far, NONE, true), Z_OK);
        assert_eq!(judged(&far, retry(1, 1), true), Z_OK);
        assert_eq!(judged(&far, retry(0, 1), true), Z_EINVAL);
        let cause = zext_link_cause_t {
            struct_size: core::mem::size_of::<zext_link_cause_t>(),
            kind: 0,
            reserved: [0; 3],
            native: 0,
        };
        assert_eq!(far.fail(&cause), Z_OK);
        assert!(far.link_ended() && !far.link_up());
        assert_eq!(judged(&far, NONE, true), Z_ERR_TRANSPORT_NOT_AVAILABLE);
        assert_eq!(judged(&far, retry(0, 1), true), Z_EINVAL);
        assert_eq!(judged(&far, NONE, false), Z_EINVAL);
        // SAFETY: the session was opened with no declaration.
        unsafe { far.close(&mut []) };
    }
}
