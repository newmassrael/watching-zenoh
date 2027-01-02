// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A put on a group beside the close of its session: the order the two meet in is searched by the model
//! checker (`wz_host_sync::model`), a put that was decided and waits for the group's send place as
//! the close leaves the group among them.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use wz_host_sync::model::scope;
use wz_session_core::wire_const::T_MID_CLOSE;

use super::super::sim::every_schedule;
use super::*;

/// `put`, with what `ready` made before it, on a member's group beside its close, in every schedule: one
/// answered as sent leaves on the group ahead of the Close, and any other is told the close. CONTROL:
/// some schedule gives each.
fn beside_a_close<R: Sync>(
    ready: impl Fn(&MemberEngine) -> R + Send + Sync + 'static,
    put: impl Fn(&SetClock, &MemberEngine, &R) -> Result<usize, FanoutError> + Send + Sync + 'static,
) {
    let came_to = Arc::new([const { AtomicUsize::new(0) }; 2]);
    let seen = Arc::clone(&came_to);
    every_schedule(move |sim| {
        let member = filling_member_of(sim, |_| {}, |_| {});
        let (ready, clock) = (ready(&member), sim.clock());
        let mut group = group_reader();
        let sent = scope(|threads| {
            let putting = threads.spawn(|| put(&clock, &member, &ready));
            SessionDrive::close(&*member);
            putting.join()
        });
        let heard = read_all(&mut group);
        let carries = |said: &Vec<u8>| said.windows(PAYLOAD.len()).any(|at| at == PAYLOAD);
        let carried: Vec<bool> = heard.iter().map(carries).collect();
        let kinds: Vec<u8> = heard.iter().map(|said| said[0] & 0x1f).collect();
        assert_eq!(
            carried.iter().filter(|carried| **carried).count(),
            usize::from(sent.is_ok()),
            "answered {sent:?}, the group heard {kinds:x?}"
        );
        assert_eq!(kinds.last(), Some(&T_MID_CLOSE), "the Close is the last");
        if let Err(told) = sent {
            assert_eq!(told, FanoutError::SessionClosed);
        }
        came_to[usize::from(sent.is_ok())].fetch_add(1, Ordering::Relaxed);
    });
    for (sent, seen) in seen.iter().enumerate() {
        assert!(seen.load(Ordering::Relaxed) > 0, "CONTROL: sent {sent}");
    }
}

/// A droppable put that waits for its group's place, which a thread holds until the put is answered, as the
/// session closes is told the close. CONTROL: it found the place held. Turned red by a put answered by its
/// turn on the place alone (`Session::outlasted`). Where the put may be laid for its group it is answered
/// as sent (`laid`).
/// In one order: a wait that ends by the clock alone orders nothing, so a search's put may read the session as it
/// stood before the close.
#[cfg(all(wz_face_places, wz_kept_out, not(wz_lays_on_groups)))]
#[test]
fn a_put_kept_out_of_its_groups_place_beside_a_close_is_told_the_close() {
    use super::super::sim::in_one_order;
    use wz_host_sync::Parker;

    in_one_order(|sim| {
        let member = filling_member_of(sim, |_| {}, |_| {});
        let clock = sim.clock();
        let own = scope(|threads| {
            let held = member.holding_the_group_place(|| {
                let own = threads.spawn(|| answer_on(&clock, &member, CongestionControl::Drop).0);
                while member.takes.puts_found_held.load(Ordering::SeqCst) == 0 {
                    Parker::new().park_timeout_ns(1_000);
                }
                let closing = threads.spawn(|| SessionDrive::close(&*member));
                (own.join(), closing)
            });
            let (own, closing) = held.expect("the group's row holds its send part");
            closing.join();
            own
        });
        assert_eq!(own, Err(FanoutError::SessionClosed));
    });
}

/// A put that may not be dropped, decided by a take of its own. Turned red by a put answered as sent
/// whose group the close left first (`Session::answer_of_groups`).
#[test]
fn a_put_beside_a_close_leaves_on_its_group_or_is_told_the_close() {
    beside_a_close(
        |_| (),
        |clock, member, ()| answer_on(clock, member, CongestionControl::Block).0,
    );
}

/// A bare put of a publisher sent as the one before it was kept, with no take of the session. Turned red
/// by a kept put answered as sent whose group the close left first (`Session::put_prepared_group`).
#[cfg(all(wz_prepared_puts, feature = "prepared-group-puts"))]
#[test]
fn a_kept_put_beside_a_close_leaves_on_its_group_or_is_told_the_close() {
    use wz_capi_port::{FilterPlane, FilteredPut, FilteredWrite};
    use wz_session_core::publish_options::{QosLevels, WriteOwn};

    use crate::tests::DoorPut;

    let levels = || {
        let params = PublishOptions::put()
            .with_congestion_control(CongestionControl::Block)
            .plain_put_params();
        QosLevels::of_plain(&params.expect("a plain put"))
    };
    let put = move |member: &MemberEngine, filter| {
        let bare = FilteredWrite::Bare(crate::tests::facts_of(levels()), WriteOwn::NONE);
        match member.put_as_door(filter, &PAYLOAD, bare) {
            FilteredPut::Sent(sent) => sent,
            FilteredPut::Suppressed => panic!("held back"),
            FilteredPut::NotPlain => panic!("not plain"),
        }
    };
    beside_a_close(
        move |member| {
            let filter = member
                .declare_write_filter(
                    FilterPlane::Subscribers,
                    "demo/group/closing",
                    &WireKey::literal(),
                    None,
                    Locality::Remote,
                    None,
                )
                .expect("a session with ids left declares")
                .id;
            member.keep_write_filter_plain(filter, Some((levels(), WireKey::literal().declared())));
            assert_eq!(put(member, filter), Ok(0), "CONTROL");
            assert!(member.prepared_stands(filter), "CONTROL: it is kept");
            filter
        },
        move |_, member, filter| put(member, *filter),
    );
}
