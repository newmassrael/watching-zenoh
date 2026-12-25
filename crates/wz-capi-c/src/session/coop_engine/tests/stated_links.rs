// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a call that states more than its key does, through the `wz_capi_c_*_ext` doors on sessions
//! whose documents turn the policies behind the statements on: the links it is limited to, whether
//! it goes to every face or none, how often it is tried and the node it is addressed to. The
//! sessions meet in the simulated world (`crate::sim_world`). What the doors answer in a build that
//! leaves the policies as it finds them is `switch_doors`'s.

use super::pair::{met, on_key, subscriber_of, undeclare_queryable, undeclare_subscriber};
use super::*;
use std::sync::atomic::Ordering::SeqCst;

use crate::sim_world::{Node, World};
use crate::switch_doors::{
    wz_capi_c_get_ext, wz_capi_c_publish_ext_default, wz_capi_c_publish_ext_t, wz_capi_c_put_ext,
    wz_capi_c_query_ext_default, wz_capi_c_query_ext_t,
};

const ON: &str = "wz/coop/switch";

const POLICIES: &str = r#"{ policies: { "entity-link-restriction": "on",
    "publisher-admission-retry": "on", "multi-route-atomic-tx": "on", "targeted-query": "on" } }"#;

/// Two sessions under [`POLICIES`] that met.
fn under_the_policies() -> (std::sync::Arc<World>, Node, Node) {
    let stated = [("zext", POLICIES.to_owned())];
    met(&stated, &stated)
}

/// How many samples a subscriber on `peer` is handed of one put of `client`'s that states what
/// `state` states over nothing.
fn heard_of_a_put(
    world: &World,
    client: &Node,
    peer: &Node,
    state: impl FnOnce(&mut wz_capi_c_publish_ext_t),
) -> usize {
    let heard: &'static Heard = Box::leak(Box::default());
    let subscriber = subscriber_of(peer, ON, heard);
    world.turns_to_rest();
    let put = on_key(ON, |ke| {
        // SAFETY: the statement and the payload are locals, the payload moved in; the session and
        // the key stand for the call.
        unsafe {
            let mut stated: wz_capi_c_publish_ext_t = std::mem::zeroed();
            wz_capi_c_publish_ext_default(&mut stated);
            state(&mut stated);
            let mut payload = payload_of(3);
            wz_capi_c_put_ext(
                z_session_loan(&**client),
                ke,
                (&mut payload as *mut crate::abi::z_owned_bytes_t)
                    .cast::<crate::abi::z_moved_bytes_t>(),
                std::ptr::null_mut(),
                &stated,
            )
        }
    });
    assert_eq!(put, Z_OK);
    world.turns_to_rest();
    undeclare_subscriber(subscriber);
    world.turns_to_rest();
    heard.samples.load(SeqCst)
}

/// A put limited to the client's one connect row reaches the peer, and one limited to a second row,
/// at which the client has no link, is answered as sent and reaches nobody. Turned red by an engine
/// that drops the stated set, or refuses it.
#[test]
fn a_put_limited_to_links_reaches_whom_those_links_lead_to() {
    let (world, peer, client) = under_the_policies();
    let row = |row| {
        let slot = wz_session_core::link_restriction::LinkSlot::dial(row);
        1u64 << slot.expect("a connect row of the build").get()
    };
    let limited = |mask| heard_of_a_put(&world, &client, &peer, |stated| stated.link_mask = mask);
    assert_eq!(limited(row(0)), 1, "its one link");
    assert_eq!(limited(row(1)), 0, "no link of its");
    world.end([client, peer]);
}

/// A put that is to go to every face or to none, and one that is to be tried again, are each sent
/// once to a face with room: a build that listens carries both out, on each face's own send place
/// where the face's locks are made and under the session's one lock where they are not. Turned red
/// by an engine that says it does not carry one, refuses it, or sends it twice.
#[test]
fn an_all_or_none_put_and_a_retried_one_are_each_sent_once() {
    const {
        assert!(wz_capi_coop::CARRIES_ATOMIC_TX);
        assert!(wz_capi_coop::CARRIES_ADMISSION_RETRY);
    }
    let (world, peer, client) = under_the_policies();
    let atomic = heard_of_a_put(&world, &client, &peer, |stated| stated.all_or_none = 1);
    assert_eq!(atomic, 1, "all or none");
    let retried = heard_of_a_put(&world, &client, &peer, |stated| {
        stated.attempts = 2;
        stated.delay_ms = 10;
    });
    assert_eq!(retried, 1, "tried again");
    world.end([client, peer]);
}

/// A get addressed to the peer is answered by it, and one addressed to a node no face reaches ends
/// with no reply. Turned red by an engine that drops the target.
#[test]
fn a_get_addressed_to_a_node_is_answered_by_that_node_alone() {
    static LEN: usize = 5;
    let (world, peer, client) = under_the_policies();
    let queryable = on_key(ON, |ke| {
        // SAFETY: the session and the key stand for the call; the length is 'static.
        unsafe { answer_on(&peer, ke, &LEN) }
    });
    world.turns_to_rest();
    let replies_from = |target: crate::zid::z_id_t| {
        let answered: &'static Answered = Box::leak(Box::default());
        let asked = on_key(ON, |ke| {
            // SAFETY: the statement, the options and the closure are locals, the closure moved in;
            // the session and the key stand for the call.
            unsafe {
                let mut stated: wz_capi_c_query_ext_t = std::mem::zeroed();
                wz_capi_c_query_ext_default(&mut stated);
                stated.has_target = 1;
                stated.target = target;
                let mut options: crate::get::z_get_options_t = std::mem::zeroed();
                crate::get::z_get_options_default(&mut options);
                options.timeout_ms = GET_TIMEOUT_MS;
                let mut closure = reply_closure(answered);
                wz_capi_c_get_ext(
                    z_session_loan(&*client),
                    ke,
                    std::ptr::null(),
                    (&mut closure as *mut crate::abi::z_owned_closure_reply_t)
                        .cast::<crate::abi::z_moved_closure_reply_t>(),
                    &mut options,
                    &stated,
                )
            }
        });
        assert_eq!(asked, Z_OK);
        world.turns_until("the get ends", || answered.ended.load(SeqCst) == 1);
        (answered.replies.load(SeqCst), answered.bytes.load(SeqCst))
    };
    // SAFETY: a live session of the test's.
    let peer_zid = unsafe { crate::zid::z_info_zid(z_session_loan(&*peer)) };
    assert_eq!(replies_from(peer_zid), (1, LEN), "the peer");
    let nobody = crate::zid::z_id_t { id: [7u8; 16] };
    assert_eq!(replies_from(nobody), (0, 0), "a node no face reaches");
    undeclare_queryable(queryable);
    world.end([client, peer]);
}

/// The switch doors' statements on a session opened as a router, which this engine opens as a node
/// whatever its south (`OpenPlan::node_role`): the session routes between its own faces, so a stated
/// set of links or a stated target is carried as on any session. The bodies are handed statements
/// the session's policies admitted. The all-or-none form and a retry are left out: whether a build
/// carries them is its face places' (`wz_capi_coop::CARRIES_ATOMIC_TX`, `CARRIES_ADMISSION_RETRY`),
/// not the router's. Turned red by a router session that refuses a stated link or target, or
/// declares nothing for one.
#[cfg(feature = "router-node")]
#[test]
fn a_router_session_carries_a_call_that_states_links_or_a_target() {
    use crate::abi::{
        z_moved_liveliness_token_t, z_moved_publisher_t, z_moved_querier_t, z_moved_queryable_t,
        z_moved_subscriber_t, z_owned_liveliness_token_t, z_owned_publisher_t, z_owned_querier_t,
        z_owned_queryable_t, z_owned_subscriber_t, z_view_keyexpr_t,
    };
    use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
    use crate::statement::QueryStatement;
    use wz_session_core::link_restriction::LinkRestriction;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::session_zid::SessionZid;

    let one_link =
        LinkRestriction::only([wz_session_core::link_restriction::LinkSlot::listener(0)
            .expect("a listen row of the build")
            .get()])
        .expect("one slot");
    let links = PublishOptions::default().with_links(one_link);
    let target = QueryStatement {
        links: LinkRestriction::Any,
        target_peer: Some(SessionZid::from([0x01])),
    };
    let world = World::new();
    // The session's own policies, which the engine reads again of each call the doors admitted.
    let session = world.opened(
        &[
            ("mode", "\"router\"".to_owned()),
            ("listen/endpoints", format!("[\"{}\"]", World::locator(0))),
            ("zext", POLICIES.to_owned()),
        ],
        "the router opens",
    );
    // SAFETY: every handle is a local of the test's, used on this thread and dropped by move;
    // each moved closure is a gravestone, which a declaration takes as no callback.
    unsafe {
        let key = CString::new("wz/coop/switch/router").unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        let ke = z_view_keyexpr_loan(&view);
        let loaned = z_session_loan(&*session);

        let mut payload = payload_of(3);
        assert_eq!(
            crate::put::put_stated(
                loaned,
                ke,
                (&mut payload as *mut crate::abi::z_owned_bytes_t)
                    .cast::<crate::abi::z_moved_bytes_t>(),
                std::ptr::null_mut(),
                Ok(links.clone())
            ),
            Z_OK,
            "a put that states a link"
        );
        assert_eq!(
            crate::put::delete_stated(loaned, ke, std::ptr::null_mut(), Ok(links.clone())),
            Z_OK,
            "a delete that states a link"
        );

        let mut publisher: z_owned_publisher_t = std::mem::zeroed();
        assert_eq!(
            crate::publisher::declare_publisher_stated(
                loaned,
                &mut publisher,
                ke,
                std::ptr::null_mut(),
                Ok(links)
            ),
            Z_OK,
            "a publisher that states a link"
        );
        assert!(crate::publisher::z_internal_publisher_check(&publisher));
        assert_eq!(
            crate::publisher::z_undeclare_publisher(
                (&mut publisher as *mut z_owned_publisher_t).cast::<z_moved_publisher_t>()
            ),
            Z_OK
        );

        let mut querier: z_owned_querier_t = std::mem::zeroed();
        assert_eq!(
            crate::querier::declare_querier_stated(
                loaned,
                &mut querier,
                ke,
                std::ptr::null_mut(),
                Ok(target)
            ),
            Z_OK,
            "a querier that states a target"
        );
        assert!(crate::querier::z_internal_querier_check(&querier));
        assert_eq!(
            crate::querier::z_undeclare_querier(
                (&mut querier as *mut z_owned_querier_t).cast::<z_moved_querier_t>()
            ),
            Z_OK
        );

        let mut sample: crate::abi::z_moved_closure_sample_t = std::mem::zeroed();
        let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            crate::sub::declare_subscriber_on(
                loaned,
                &mut subscriber,
                ke,
                &mut sample,
                std::ptr::null_mut(),
                Ok(one_link)
            ),
            Z_OK,
            "a subscriber that states a link"
        );
        assert!(crate::sub::z_internal_subscriber_check(&subscriber));
        assert_eq!(
            crate::sub::z_undeclare_subscriber(
                (&mut subscriber as *mut z_owned_subscriber_t).cast::<z_moved_subscriber_t>()
            ),
            Z_OK
        );

        let mut handler: crate::abi::z_moved_closure_query_t = std::mem::zeroed();
        let mut queryable: z_owned_queryable_t = std::mem::zeroed();
        assert_eq!(
            crate::query::declare_queryable_on(
                loaned,
                &mut queryable,
                ke,
                &mut handler,
                std::ptr::null_mut(),
                Ok(one_link)
            ),
            Z_OK,
            "a queryable that states a link"
        );
        assert!(crate::query::z_internal_queryable_check(&queryable));
        assert_eq!(
            crate::query::z_undeclare_queryable(
                (&mut queryable as *mut z_owned_queryable_t).cast::<z_moved_queryable_t>()
            ),
            Z_OK
        );

        let mut token: z_owned_liveliness_token_t = std::mem::zeroed();
        assert_eq!(
            crate::liveliness::declare_token_on(loaned, &mut token, ke, Ok(one_link)),
            Z_OK,
            "a token that states a link"
        );
        assert!(crate::liveliness::z_internal_liveliness_token_check(&token));
        assert_eq!(
            crate::liveliness::z_liveliness_undeclare_token(
                (&mut token as *mut z_owned_liveliness_token_t)
                    .cast::<z_moved_liveliness_token_t>()
            ),
            Z_OK
        );

        let mut live: crate::abi::z_moved_closure_sample_t = std::mem::zeroed();
        let mut watcher: z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            crate::liveliness::declare_subscriber_on(
                loaned,
                &mut watcher,
                ke,
                &mut live,
                std::ptr::null_mut(),
                Ok(one_link)
            ),
            Z_OK,
            "a liveliness subscriber that states a link"
        );
        assert!(crate::sub::z_internal_subscriber_check(&watcher));
        assert_eq!(
            crate::sub::z_undeclare_subscriber(
                (&mut watcher as *mut z_owned_subscriber_t).cast::<z_moved_subscriber_t>()
            ),
            Z_OK
        );
    }
    world.end([session]);
}
