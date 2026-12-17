// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A put one of whose links failed it: sent where another link took it, every link offered it and
//! the session's own subscribers handed it, whatever the failure was. A put every link failed is
//! answered as `send-without-link` rules: under `refuse` with the failure and nothing handed on,
//! as zenoh-pico's put (`vendor/zenoh-pico/src/net/primitives.c` @
//! `if (ret == _Z_RES_OK && _z_locality_allows_local(allowed_destination)) {`), under `accept`
//! handed to the session's own subscribers whatever its links did, as zenoh's put
//! (`zenoh/src/api/session.rs` @ `let has_local_callbacks = !callbacks.is_empty();`).

use std::cell::Cell;

use wz_runtime_tokio_test_support::{establish_capability_pair_between, EstablishedPair};
use wz_session_core::policy::SendWithoutLink;

use super::*;

/// The key every put of these tests is made on.
const KEY: &str = "wz/partial/k";

/// How a link's leg of a put ends here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ends {
    Took,
    Dropped,
    Expired,
    Refused,
}

impl Ends {
    fn leg(self) -> Leg {
        match self {
            Self::Took => Leg::Delivered(0),
            Self::Dropped => Leg::Dropped,
            Self::Expired => Leg::Expired,
            Self::Refused => Leg::Refused,
        }
    }

    fn failure(self) -> Option<FanoutError> {
        match self {
            Self::Took => None,
            Self::Dropped => Some(FanoutError::HeldConduit),
            Self::Expired => Some(FanoutError::Expired),
            Self::Refused => Some(FanoutError::ExceedsCapacity),
        }
    }
}

const FAILURES: [Ends; 3] = [Ends::Dropped, Ends::Expired, Ends::Refused];

/// A session under `answer` with two faces, whose far ends stand as long as the pairs do.
async fn two_faces(answer: SendWithoutLink) -> (SharedSession, [EstablishedPair; 2]) {
    let near = establish_capability_pair_between(0x01, 0x02, false, false, |_| {}).await;
    let far = establish_capability_pair_between(0x03, 0x04, false, false, |_| {}).await;
    let mut policy = SessionPolicy::defaults();
    policy
        .select_send_without_link(answer)
        .expect("a test build's domain holds every value");
    let shared =
        SharedSession::new(TokioTime::new(), [0x11; 16].into(), policy).expect("test host entropy");
    assert!(shared.face_up(1, &near.resp_actions, false));
    assert!(shared.face_up(LISTENER_FACE_STRIDE + 1, &far.resp_actions, false));
    (shared, [near, far])
}

/// A put whose links end as `ends` says, in the order they are offered it, and which `heard`
/// subscribers of the session want: its answer, how many links were offered it and whether the
/// session's own subscribers were.
fn put(
    shared: &SharedSession,
    ends: [Ends; 2],
    heard: usize,
) -> (Result<usize, FanoutError>, usize, bool) {
    let offered = Cell::new(0usize);
    let handed = Cell::new(false);
    let answer = shared.fan_out_with(
        None,
        &PublishOptions::put(),
        PutKey::Literal(KEY),
        &b"v"[..],
        |_: &TokioSession, _: PublishOptions, _: &&[u8]| {
            let nth = offered.replace(offered.get() + 1);
            ends[nth].leg()
        },
        None,
        |_: &TokioSession, _: PublishOptions, _: &[u8]| {
            handed.set(true);
            Leg::Delivered(heard)
        },
    );
    (answer, offered.get(), handed.get())
}

/// Every failure beside a link that took the put, the failed link first or last, under both
/// values: answered as sent, with both links offered it and the session's own subscribers handed
/// it. Turned red by a fan-out that stops at a link that refused (`Leg::Refused`), and by one
/// that answers a partial failure as the failure, which skips the session's own subscribers.
#[tokio::test]
async fn a_put_one_link_took_is_sent_and_handed_on_whatever_the_other_link_did() {
    let mut wrong = Vec::new();
    for answer in [SendWithoutLink::Refuse, SendWithoutLink::Accept] {
        let (shared, _far_ends) = two_faces(answer).await;
        for failure in FAILURES {
            for ends in [[failure, Ends::Took], [Ends::Took, failure]] {
                let came_to = put(&shared, ends, 1);
                if came_to != (Ok(1), 2, true) {
                    wrong.push(format!("{answer:?} {ends:?}: {came_to:?}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A put every link failed: told its first failure under `refuse`, the session's own subscribers
/// not handed it. Turned red by a fan-out that stops at the first link that failed, or hands on a
/// put no link took.
#[tokio::test]
async fn under_refuse_a_put_every_link_failed_is_told_and_not_handed_on() {
    let (shared, _far_ends) = two_faces(SendWithoutLink::Refuse).await;
    for first in FAILURES {
        for second in FAILURES {
            let told = first.failure().expect("a failure");
            assert_eq!(
                put(&shared, [first, second], 1),
                (Err(told), 2, false),
                "{first:?} then {second:?}"
            );
        }
    }
}

/// The same put under `accept`: handed to the session's own subscribers, answered as sent where
/// one of them took it and told its first failure where none did. Turned red by a fan-out that
/// ends at its links' failure under either value, or one that answers a put nobody took as sent.
#[tokio::test]
async fn under_accept_a_put_every_link_failed_is_handed_on_and_told_where_nobody_took_it() {
    let (shared, _far_ends) = two_faces(SendWithoutLink::Accept).await;
    for first in FAILURES {
        for second in FAILURES {
            let told = first.failure().expect("a failure");
            assert_eq!(
                put(&shared, [first, second], 1),
                (Ok(1), 2, true),
                "{first:?} then {second:?}, heard here"
            );
            assert_eq!(
                put(&shared, [first, second], 0),
                (Err(told), 2, true),
                "{first:?} then {second:?}, heard nowhere"
            );
        }
    }
}
