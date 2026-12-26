// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! The build without the `peer` feature opens a client session to a node that listens, publishes
//! to it and hears from it, answers its queries and asks it queries, holds liveliness tokens,
//! hears the node's and asks it which are alive.
//!
//! Such a build cannot listen, so the node it dials is the test, which plays a zenoh peer in the
//! bytes of its protocol (`crate::played_node`) at the other end of a stream of the simulated world
//! (`crate::streams`). The client is stepped from the test's thread on the program's time
//! (`crate::world`), so what each side has said when a test looks is the order of its turns and no
//! race, and a wait that ends nowhere fails at the same turn on every host.
//!
//! Layer C1co runs the file in the client's build with the answering end of a query and the get's
//! own destination, without either, and with the advanced plane (`scripts/run-ci.sh`): a feature set is one per build.
#![cfg(all(
    feature = "link-tcp",
    not(feature = "peer"),
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive"
))]

use std::ffi::{c_void, CStr};
use std::sync::{Arc, Mutex};

use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_closure_sample, z_closure_sample_move, z_config_default,
    z_declare_subscriber, z_keyexpr_as_view_string, z_loaned_sample_t, z_loaned_session_t,
    z_owned_config_t, z_owned_subscriber_t, z_put, z_sample_keyexpr, z_session_loan, z_string_data,
    z_string_len, z_subscriber_move, z_undeclare_subscriber, z_view_keyexpr_from_str,
    z_view_keyexpr_loan, z_view_keyexpr_t, z_view_string_loan, z_view_string_t, Z_OK,
};

use crate::played_node::{Kind, PlayedNode, Said};
use crate::world::{Node, World};

/// What the node holds when its client opens.
const HELD: [(Kind, &str); 3] = [
    (Kind::Subscriber, "demo/**"),
    (Kind::Queryable, "demo/listener/**"),
    (Kind::Token, "demo/listener/alive"),
];

struct SetCtx {
    seen: Arc<Mutex<Vec<String>>>,
}

unsafe extern "C" fn on_sample_record_keyexpr(sample: *const z_loaned_sample_t, ctx: *mut c_void) {
    let ctx = &*(ctx as *const SetCtx);
    let mut view: z_view_string_t = std::mem::zeroed();
    if z_keyexpr_as_view_string(z_sample_keyexpr(sample), &mut view) != Z_OK {
        return;
    }
    let string = z_view_string_loan(&view);
    let (data, len) = (z_string_data(string), z_string_len(string));
    if data.is_null() {
        return;
    }
    if let Ok(key) = std::str::from_utf8(std::slice::from_raw_parts(data as *const u8, len)) {
        ctx.seen.lock().unwrap().push(key.to_owned());
    }
}

unsafe extern "C" fn on_drop_set(ctx: *mut c_void) {
    drop(Box::from_raw(ctx as *mut SetCtx));
}

/// A client session opened to the node the test plays, its link up.
struct Client {
    world: World,
    node: PlayedNode,
    session: Node,
}

impl Client {
    fn open() -> Self {
        let world = World::new();
        // SAFETY: a config of this frame, filled by the door, which the open consumes.
        let (node, session) = unsafe {
            let mut config: z_owned_config_t = std::mem::zeroed();
            assert_eq!(z_config_default(&mut config), Z_OK);
            state_locality(&mut config);
            PlayedNode::with_a_client(&world, &mut config, &HELD)
        };
        Self {
            world,
            node,
            session,
        }
    }

    fn loan(&self) -> *const z_loaned_session_t {
        // SAFETY: the world's session, which stands until [`Self::end`].
        unsafe { z_session_loan(&*self.session) }
    }

    /// Turn the world, the node playing its part, until `done` holds.
    fn until(&self, what: &str, done: impl Fn() -> bool) {
        self.node.until(&self.world, what, done);
    }

    /// Turn the world until the node heard `what`.
    fn until_heard(&self, what: &Said) {
        self.until(&format!("the node to hear {what:?}"), || {
            self.node.heard(what)
        });
    }

    /// Turn the world long past what the two still have to tell each other, so that what was not
    /// said by then is said by neither.
    fn settle(&self) {
        self.node.turns_for(&self.world, 300);
    }

    fn end(self) {
        self.world.close(self.session);
    }
}

/// A session's own put reaches its own subscribers, and its own get its own queryables, only under
/// its `local-subscriber` and `local-queryable` policies, which upstream leaves off; a build without
/// the policy doors states them in its environment (`WZ_POLICY_LOCAL_SUBSCRIBER=on`,
/// `WZ_POLICY_LOCAL_QUERYABLE=on`).
///
/// # Safety
/// `config` is an owned config.
unsafe fn state_locality(config: &mut z_owned_config_t) {
    #[cfg(not(feature = "config-policy"))]
    let _ = config;
    #[cfg(all(feature = "config-policy", feature = "local-subscriber"))]
    assert_eq!(
        wz_capi_pico::config_policy::zext_config_set_policy(
            wz_capi_pico::z_config_loan_mut(config),
            c"local-subscriber".as_ptr(),
            c"on".as_ptr()
        ),
        Z_OK
    );
    #[cfg(all(feature = "config-policy", feature = "local-queryable"))]
    assert_eq!(
        wz_capi_pico::config_policy::zext_config_set_policy(
            wz_capi_pico::z_config_loan_mut(config),
            c"local-queryable".as_ptr(),
            c"on".as_ptr()
        ),
        Z_OK
    );
}

unsafe fn put(client: &Client, key: &CStr, payload: &CStr) {
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, key.as_ptr()), Z_OK);
    let mut buf = std::mem::zeroed();
    assert_eq!(z_bytes_copy_from_str(&mut buf, payload.as_ptr()), Z_OK);
    assert_eq!(
        z_put(
            client.loan(),
            z_view_keyexpr_loan(&ke),
            z_bytes_move(&mut buf),
            std::ptr::null(),
        ),
        Z_OK
    );
}

/// Each side hears the other's publication, once and on its key; the client's own is on a key its
/// subscriber does not match, as its session may deliver it to itself. Turned red by a build without
/// `peer` whose session leaves out a part of the dial, the handshake, the declarations or the data
/// that the builds with it have.
#[test]
fn a_client_only_build_publishes_to_a_listener_and_hears_from_it() {
    let _program = crate::programs::admit();
    let client = Client::open();
    let seen = Arc::new(Mutex::new(Vec::new()));
    // SAFETY: a subscriber of this frame, undeclared before the function returns.
    unsafe {
        let ctx = Box::into_raw(Box::new(SetCtx { seen: seen.clone() })) as *mut c_void;
        let mut closure = std::mem::zeroed();
        assert_eq!(
            z_closure_sample(
                &mut closure,
                Some(on_sample_record_keyexpr),
                Some(on_drop_set),
                ctx
            ),
            Z_OK
        );
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut ke, c"demo/from-listener/**".as_ptr()),
            Z_OK
        );
        let mut sub: z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            z_declare_subscriber(
                client.loan(),
                &mut sub,
                z_view_keyexpr_loan(&ke),
                z_closure_sample_move(&mut closure),
                std::ptr::null(),
            ),
            Z_OK
        );
        client.until_heard(&Said::Declared {
            kind: Kind::Subscriber,
            key: "demo/from-listener/**".to_owned(),
        });

        client.node.publish("demo/from-listener", "payload");
        client.until("the listener's publication", || {
            !seen.lock().unwrap().is_empty()
        });
        put(&client, c"demo/from-client", c"payload");
        client.settle();
        assert_eq!(*seen.lock().unwrap(), ["demo/from-listener"]);
        let puts: Vec<Said> = client.node.said();
        let puts = puts.iter().filter(|said| matches!(said, Said::Put { .. }));
        assert_eq!(
            puts.collect::<Vec<_>>(),
            [&Said::Put {
                key: "demo/from-client".to_owned(),
                payload: "payload".to_owned()
            }]
        );

        z_undeclare_subscriber(z_subscriber_move(&mut sub));
    }
    client.end();
}

/// What a matching listener of an entity is told.
#[cfg(any(feature = "query", feature = "local-subscriber"))]
mod told {
    use super::*;
    use wz_capi_pico::matching::{
        z_closure_matching_status, z_matching_status_t, z_owned_closure_matching_status_t,
    };

    /// Each status a listener was told, and whether its closure has been dropped.
    #[derive(Default)]
    pub(super) struct Heard {
        pub(super) told: Vec<bool>,
        pub(super) dropped: bool,
    }

    unsafe extern "C" fn on_status(status: *const z_matching_status_t, ctx: *mut c_void) {
        let heard = &*(ctx as *const Mutex<Heard>);
        heard.lock().unwrap().told.push((*status).matching);
    }

    unsafe extern "C" fn on_status_drop(ctx: *mut c_void) {
        let heard = Arc::from_raw(ctx as *const Mutex<Heard>);
        heard.lock().unwrap().dropped = true;
    }

    /// Fill `closure` with a listener's: what it is told.
    pub(super) unsafe fn told_to(
        closure: &mut z_owned_closure_matching_status_t,
    ) -> Arc<Mutex<Heard>> {
        let heard = Arc::new(Mutex::new(Heard::default()));
        assert_eq!(
            z_closure_matching_status(
                closure,
                Some(on_status),
                Some(on_status_drop),
                Arc::into_raw(heard.clone()) as *mut c_void
            ),
            Z_OK
        );
        heard
    }
}

/// The answering end of a query in the build that cannot listen: the listener asks, the client's
/// queryable answers at once and keeps the query, answers again later from the program's own
/// call, and the query ends only when the program lets go of the copy it kept. The CONTROL is
/// the order the listener hears: the late reply before the end, and no end while the copy is kept.
#[cfg(feature = "queryable")]
mod answering {
    use super::*;
    use wz_capi_pico::{
        z_closure_query, z_closure_query_move, z_declare_queryable, z_loaned_query_t,
        z_owned_query_t, z_owned_queryable_t, z_query_clone, z_query_drop, z_query_keyexpr,
        z_query_loan, z_query_move, z_query_reply, z_queryable_move, z_undeclare_queryable,
    };

    /// The id of the listener's query.
    const ASKED: u64 = 7;

    /// The copy of the query the callback kept, for the test to answer and drop later.
    struct Kept(Mutex<Option<z_owned_query_t>>);

    // SAFETY: the kept query is an owned handle this crate's ABI hands to any thread, as pico's
    // `z_query_take_from_loaned` does; it is reached through the mutex alone.
    unsafe impl Send for Kept {}
    unsafe impl Sync for Kept {}

    unsafe fn reply(query: *const z_loaned_query_t, payload: &CStr) {
        let mut bytes = std::mem::zeroed();
        assert_eq!(z_bytes_copy_from_str(&mut bytes, payload.as_ptr()), Z_OK);
        assert_eq!(
            z_query_reply(
                query,
                z_query_keyexpr(query),
                z_bytes_move(&mut bytes),
                std::ptr::null()
            ),
            Z_OK
        );
    }

    unsafe extern "C" fn on_query(query: *const z_loaned_query_t, ctx: *mut c_void) {
        let kept = &*(ctx as *const Kept);
        reply(query, c"now");
        let mut copy: z_owned_query_t = std::mem::zeroed();
        assert_eq!(z_query_clone(&mut copy, query), Z_OK);
        *kept.0.lock().unwrap() = Some(copy);
    }

    unsafe extern "C" fn on_query_drop(ctx: *mut c_void) {
        drop(Arc::from_raw(ctx as *const Kept));
    }

    #[test]
    fn a_client_only_build_answers_a_listeners_query_and_ends_it_when_let_go() {
        let _program = crate::programs::admit();
        let client = Client::open();
        // SAFETY: a queryable of this frame, undeclared before the function returns.
        unsafe {
            let kept = Arc::new(Kept(Mutex::new(None)));
            let mut closure = std::mem::zeroed();
            assert_eq!(
                z_closure_query(
                    &mut closure,
                    Some(on_query),
                    Some(on_query_drop),
                    Arc::into_raw(kept.clone()) as *mut c_void
                ),
                Z_OK
            );
            let mut ke: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(
                z_view_keyexpr_from_str(&mut ke, c"demo/q/**".as_ptr()),
                Z_OK
            );
            let mut queryable: z_owned_queryable_t = std::mem::zeroed();
            assert_eq!(
                z_declare_queryable(
                    client.loan(),
                    &mut queryable,
                    z_view_keyexpr_loan(&ke),
                    z_closure_query_move(&mut closure),
                    std::ptr::null(),
                ),
                Z_OK
            );
            // The declaration reaches the listener before it asks.
            client.until("the queryable to be offered", || {
                client.node.is_offered(Kind::Queryable, "demo/q/x")
            });
            client.node.ask(ASKED, "demo/q/x");
            client.until("the query to reach the queryable", || {
                kept.0.lock().unwrap().is_some()
            });
            client.settle();
            assert_eq!(client.node.replies(ASKED), ["now"]);
            assert!(
                !client.node.heard(&Said::Ended { rid: ASKED }),
                "CONTROL: the query does not end while the program keeps it: {:?}",
                client.node.said()
            );

            let mut copy = kept.0.lock().unwrap().take().expect("the kept query");
            reply(z_query_loan(&copy), c"later");
            client.settle();
            assert_eq!(client.node.replies(ASKED), ["now", "later"]);
            assert!(!client.node.heard(&Said::Ended { rid: ASKED }));
            z_query_drop(z_query_move(&mut copy));
            client.until_heard(&Said::Ended { rid: ASKED });
            assert_eq!(client.node.replies(ASKED), ["now", "later"]);

            z_undeclare_queryable(z_queryable_move(&mut queryable));
        }
        client.end();
    }
}

/// The asking end of a query in the build that cannot listen: the client asks the listener,
/// whose queryable answers, and the get ends when the listener's Final comes, as the drop of the
/// reply closure. The CONTROL is a key nobody answers: that get ends too, with no reply.
#[cfg(feature = "query")]
mod asking {
    use super::told::{told_to, Heard};
    use super::*;
    use wz_capi_pico::matching::{
        z_closure_matching_status_move, z_matching_status_t, z_owned_closure_matching_status_t,
    };
    use wz_capi_pico::{
        z_bytes_to_slice, z_closure_reply, z_closure_reply_move, z_declare_querier, z_get,
        z_loaned_reply_t, z_moved_closure_reply_t, z_owned_closure_reply_t, z_owned_querier_t,
        z_owned_slice_t, z_querier_declare_background_matching_listener, z_querier_get,
        z_querier_get_matching_status, z_querier_loan, z_querier_move, z_querier_options_default,
        z_querier_options_t, z_query_target_t, z_reply_is_ok, z_reply_ok, z_sample_payload,
        z_slice_data, z_slice_drop, z_slice_len, z_slice_loan, z_slice_move, z_undeclare_querier,
        ZResult, Z_QUERY_TARGET_ALL_COMPLETE, Z_QUERY_TARGET_BEST_MATCHING,
    };

    /// What a get's closure saw: each reply's payload (`err` for an error reply), and whether
    /// the closure has been dropped.
    #[derive(Default)]
    struct Asked {
        replies: Vec<String>,
        done: bool,
    }

    unsafe extern "C" fn on_reply(reply: *mut z_loaned_reply_t, ctx: *mut c_void) {
        let asked = &*(ctx as *const Mutex<Asked>);
        if !z_reply_is_ok(reply) {
            asked.lock().unwrap().replies.push("err".to_owned());
            return;
        }
        let mut slice: z_owned_slice_t = std::mem::zeroed();
        assert_eq!(
            z_bytes_to_slice(z_sample_payload(z_reply_ok(reply)), &mut slice),
            Z_OK
        );
        let loaned = z_slice_loan(&slice);
        let bytes = std::slice::from_raw_parts(z_slice_data(loaned), z_slice_len(loaned));
        asked
            .lock()
            .unwrap()
            .replies
            .push(String::from_utf8_lossy(bytes).into_owned());
        z_slice_drop(z_slice_move(&mut slice));
    }

    unsafe extern "C" fn on_reply_drop(ctx: *mut c_void) {
        let asked = Arc::from_raw(ctx as *const Mutex<Asked>);
        asked.lock().unwrap().done = true;
    }

    /// Issue a get through `issue`, which is handed the moved reply closure: what it sees.
    unsafe fn issued(
        issue: impl FnOnce(*mut z_moved_closure_reply_t) -> ZResult,
    ) -> Arc<Mutex<Asked>> {
        let asked = Arc::new(Mutex::new(Asked::default()));
        let mut closure: z_owned_closure_reply_t = std::mem::zeroed();
        assert_eq!(
            z_closure_reply(
                &mut closure,
                Some(on_reply),
                Some(on_reply_drop),
                Arc::into_raw(asked.clone()) as *mut c_void
            ),
            Z_OK
        );
        assert_eq!(issue(z_closure_reply_move(&mut closure)), Z_OK);
        asked
    }

    /// Issue a get through `issue` and turn the world until the get has ended: what it saw.
    pub(super) unsafe fn asked(
        client: &Client,
        what: &str,
        issue: impl FnOnce(*mut z_moved_closure_reply_t) -> ZResult,
    ) -> Vec<String> {
        let asked = issued(issue);
        client.until(&format!("the get {what} to end"), || {
            asked.lock().unwrap().done
        });
        let replies = std::mem::take(&mut asked.lock().unwrap().replies);
        replies
    }

    /// Ask a get on `key` and step the session until it has ended: what it saw.
    unsafe fn ask(client: &Client, key: &CStr) -> Vec<String> {
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut ke, key.as_ptr()), Z_OK);
        asked(client, &format!("on {key:?}"), |closure| {
            z_get(
                client.loan(),
                z_view_keyexpr_loan(&ke),
                std::ptr::null(),
                closure,
                std::ptr::null_mut(),
            )
        })
    }

    /// Declare a querier on `key` with `target`.
    pub(super) unsafe fn querier(
        client: &Client,
        key: &CStr,
        target: z_query_target_t,
    ) -> z_owned_querier_t {
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut ke, key.as_ptr()), Z_OK);
        let mut options: z_querier_options_t = std::mem::zeroed();
        z_querier_options_default(&mut options);
        options.target = target;
        let mut querier: z_owned_querier_t = std::mem::zeroed();
        assert_eq!(
            z_declare_querier(
                client.loan(),
                &mut querier,
                z_view_keyexpr_loan(&ke),
                &mut options,
            ),
            Z_OK
        );
        querier
    }

    /// Ask a get through `querier` and step the session until it has ended: what it saw.
    unsafe fn ask_through(client: &Client, querier: &z_owned_querier_t) -> Vec<String> {
        asked(client, "through the querier", |closure| {
            z_querier_get(
                z_querier_loan(querier),
                std::ptr::null(),
                closure,
                std::ptr::null_mut(),
            )
        })
    }

    /// Whether `querier` matches, by its poll.
    pub(super) unsafe fn matches(querier: &z_owned_querier_t) -> bool {
        let mut status = z_matching_status_t { matching: false };
        assert_eq!(
            z_querier_get_matching_status(z_querier_loan(querier), &mut status),
            Z_OK
        );
        status.matching
    }

    /// Declare a matching listener that goes with `querier`: what it is told.
    pub(super) unsafe fn listen(querier: &z_owned_querier_t) -> Arc<Mutex<Heard>> {
        let mut closure: z_owned_closure_matching_status_t = std::mem::zeroed();
        let heard = told_to(&mut closure);
        assert_eq!(
            z_querier_declare_background_matching_listener(
                z_querier_loan(querier),
                z_closure_matching_status_move(&mut closure)
            ),
            Z_OK
        );
        heard
    }

    /// A querier asks the listener's queryable, which its write filter and its matching listener
    /// both see; a querier that targets ALL_COMPLETE matches nothing there, because the
    /// listener's queryable is not complete, and its get ends at once, sending nothing. The
    /// matching listener goes with its querier.
    #[test]
    fn a_client_only_build_asks_through_a_querier_its_matching_says_is_answered() {
        let _program = crate::programs::admit();
        let client = Client::open();
        // SAFETY: the doors are called with the world's live session and handles of this frame.
        unsafe {
            // The querier that counts complete queryables alone is declared first, so the
            // declarations that reach the other have reached it too.
            let mut complete = querier(&client, c"demo/listener/a", Z_QUERY_TARGET_ALL_COMPLETE);
            let mut best = querier(&client, c"demo/listener/a", Z_QUERY_TARGET_BEST_MATCHING);
            let heard_complete = listen(&complete);
            let heard = listen(&best);

            client.until("the querier to match the listener's queryable", || {
                matches(&best) && heard.lock().unwrap().told == [true]
            });
            assert_eq!(ask_through(&client, &best), vec!["listened"]);

            assert!(
                !matches(&complete),
                "CONTROL: the listener's queryable is not complete"
            );
            assert!(
                heard_complete.lock().unwrap().told.is_empty(),
                "and the listener on that querier counts what its filter counts"
            );
            assert_eq!(
                ask_through(&client, &complete),
                Vec::<String>::new(),
                "a querier nothing matches sends nothing, and its get ends"
            );

            assert!(!heard.lock().unwrap().dropped);
            assert_eq!(z_undeclare_querier(z_querier_move(&mut best)), Z_OK);
            assert!(
                heard.lock().unwrap().dropped,
                "the background listener goes with its querier"
            );
            assert_eq!(z_undeclare_querier(z_querier_move(&mut complete)), Z_OK);
            assert!(heard_complete.lock().unwrap().dropped);
        }
        client.end();
    }

    #[test]
    fn a_client_only_build_asks_a_listeners_queryable_and_the_final_ends_the_get() {
        let _program = crate::programs::admit();
        let client = Client::open();
        // SAFETY: the doors are called with the world's live session and handles of this frame.
        unsafe {
            assert_eq!(ask(&client, c"demo/listener/a"), vec!["listened"]);
            assert_eq!(
                ask(&client, c"demo/nobody/a"),
                Vec::<String>::new(),
                "CONTROL: a get nobody answers ends with the Final alone"
            );
        }
        client.end();
    }

    /// The get's reply and its end are handed out in the turn whose read brings the Final, not in
    /// a later one: a link that brings nothing more is looked at no sooner than its keep-alive is
    /// due. The CONTROL is the get still open, handed nothing, once the node has sent both. Turned
    /// red by a read that lets go of the session with the get it ended not handed out.
    #[test]
    fn a_client_only_builds_get_ends_in_the_turn_that_brings_its_final() {
        let _program = crate::programs::admit();
        let client = Client::open();
        // SAFETY: the doors are called with the world's live session and handles of this frame.
        unsafe {
            let mut ke: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(
                z_view_keyexpr_from_str(&mut ke, c"demo/listener/a".as_ptr()),
                Z_OK
            );
            let asked = issued(|closure| {
                z_get(
                    client.loan(),
                    z_view_keyexpr_loan(&ke),
                    std::ptr::null(),
                    closure,
                    std::ptr::null_mut(),
                )
            });
            // The node answers as it hears the query, and the client is stepped only after this.
            client.until_heard(&Said::Asked {
                key: "demo/listener/a".to_owned(),
            });
            assert!(!asked.lock().unwrap().done, "CONTROL: nothing read yet");
            assert!(asked.lock().unwrap().replies.is_empty());
            client.world.turn();
            let asked = asked.lock().unwrap();
            assert_eq!(asked.replies, ["listened"], "one turn after the answer");
            assert!(asked.done, "the turn that read the Final ended the get");
        }
        client.end();
    }
}

/// Delivery of the session's own get to its own queryables in the build that cannot listen, its
/// `local-queryable` policy on (`state_locality`, or the build's environment): a get made for the
/// session alone is answered by the queryable the session declared, with no peer
/// declaring any, and a querier matches while that queryable stands and no more once it is gone,
/// its matching listener told of each. The get names its destination, a field of the layout that lays it out.
#[cfg(all(
    feature = "query",
    feature = "queryable",
    feature = "locality-options-query"
))]
mod local_query {
    use super::asking::{asked, listen, matches, querier};
    use super::*;
    use wz_capi_pico::locality::Z_LOCALITY_SESSION_LOCAL;
    use wz_capi_pico::{
        z_closure_query, z_closure_query_move, z_declare_queryable, z_get, z_get_options_default,
        z_get_options_t, z_loaned_query_t, z_owned_queryable_t, z_querier_move, z_query_keyexpr,
        z_query_reply, z_queryable_move, z_undeclare_querier, z_undeclare_queryable,
        Z_QUERY_TARGET_BEST_MATCHING,
    };

    unsafe extern "C" fn on_query(query: *const z_loaned_query_t, _ctx: *mut c_void) {
        let mut bytes = std::mem::zeroed();
        assert_eq!(z_bytes_copy_from_str(&mut bytes, c"mine".as_ptr()), Z_OK);
        assert_eq!(
            z_query_reply(
                query,
                z_query_keyexpr(query),
                z_bytes_move(&mut bytes),
                std::ptr::null()
            ),
            Z_OK
        );
    }

    /// Ask a get on `key` for the session alone and step until it has ended: what it saw.
    unsafe fn ask_locally(client: &Client, key: &CStr) -> Vec<String> {
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut ke, key.as_ptr()), Z_OK);
        let mut options: z_get_options_t = std::mem::zeroed();
        z_get_options_default(&mut options);
        options.allowed_destination = Z_LOCALITY_SESSION_LOCAL;
        asked(client, "for the session alone", |closure| {
            z_get(
                client.loan(),
                z_view_keyexpr_loan(&ke),
                std::ptr::null(),
                closure,
                &mut options,
            )
        })
    }

    #[test]
    fn a_client_only_build_answers_its_own_get_with_its_own_queryable() {
        let _program = crate::programs::admit();
        let client = Client::open();
        // SAFETY: a fresh config, session, querier and queryable, all released before the
        // function returns.
        unsafe {
            let mut asker = querier(&client, c"lq/only/x", Z_QUERY_TARGET_BEST_MATCHING);
            let heard = listen(&asker);
            assert!(
                !matches(&asker),
                "CONTROL: nothing answers the key yet, and no peer ever will"
            );
            assert_eq!(
                ask_locally(&client, c"lq/only/x"),
                Vec::<String>::new(),
                "CONTROL: a get for the session alone with no queryable ends with no reply"
            );

            let mut closure = std::mem::zeroed();
            assert_eq!(
                z_closure_query(&mut closure, Some(on_query), None, std::ptr::null_mut()),
                Z_OK
            );
            let mut ke: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(
                z_view_keyexpr_from_str(&mut ke, c"lq/only/**".as_ptr()),
                Z_OK
            );
            let mut queryable: z_owned_queryable_t = std::mem::zeroed();
            assert_eq!(
                z_declare_queryable(
                    client.loan(),
                    &mut queryable,
                    z_view_keyexpr_loan(&ke),
                    z_closure_query_move(&mut closure),
                    std::ptr::null(),
                ),
                Z_OK
            );
            assert!(matches(&asker), "the session's own queryable matches");
            assert_eq!(
                heard.lock().unwrap().told,
                [true],
                "its declaration tells the querier's listener before it returns"
            );
            assert_eq!(ask_locally(&client, c"lq/only/x"), vec!["mine"]);

            assert_eq!(
                z_undeclare_queryable(z_queryable_move(&mut queryable)),
                Z_OK
            );
            assert!(!matches(&asker), "and matches no more once it is gone");
            assert_eq!(heard.lock().unwrap().told, [true, false]);
            assert_eq!(
                ask_locally(&client, c"lq/only/x"),
                Vec::<String>::new(),
                "a retracted queryable answers nothing"
            );

            assert_eq!(z_undeclare_querier(z_querier_move(&mut asker)), Z_OK);
        }
        client.end();
    }
}

/// The admin space in the build that cannot listen: the session serves pico's documents to the
/// listener that asks, the session document naming the session's role and the locator it was
/// opened on and the peers document the listener itself. The CONTROL is the same query after the
/// admin space is stopped: the listener's get ends with no reply.
#[cfg(feature = "admin-space")]
mod admin {
    use super::*;
    use wz_capi_pico::admin_space::{zp_start_admin_space, zp_stop_admin_space};
    use wz_capi_pico::z_session_loan_mut;

    use crate::played_node::ZID;

    /// Ask the query `rid` on `key` and turn the world until it ended: every reply.
    fn replies(client: &Client, rid: u64, key: &str) -> Vec<String> {
        client.node.ask(rid, key);
        client.until_heard(&Said::Ended { rid });
        client.node.replies(rid)
    }

    #[test]
    fn a_client_only_build_serves_its_admin_space_to_a_listener() {
        let _program = crate::programs::admit();
        let mut client = Client::open();
        // SAFETY: the doors are called with the world's live session and handles of this frame.
        unsafe {
            assert_eq!(
                zp_start_admin_space(z_session_loan_mut(&mut *client.session)),
                Z_OK
            );
            assert_eq!(
                zp_start_admin_space(z_session_loan_mut(&mut *client.session)),
                Z_OK,
                "a second start declares nothing more"
            );
        }
        let session = "@/*/pico/session";
        // The declaration reaches the listener before it asks.
        client.until("the admin space to be offered", || {
            client.node.is_offered(Kind::Queryable, session)
        });
        let docs = replies(&client, 1, session);
        assert_eq!(docs.len(), 1, "{docs:?}");
        assert!(docs[0].contains("\"whatami\":\"client\""), "{}", docs[0]);
        assert!(docs[0].contains("\"type\":\"unicast\""), "{}", docs[0]);
        assert!(
            docs[0].contains("\"address\":\"192.0.2.1:7447\""),
            "the locator the session was opened on: {}",
            docs[0]
        );

        let docs = replies(&client, 2, "@/*/pico/session/transports/0/peers");
        assert_eq!(docs.len(), 1, "{docs:?}");
        let zid: String = ZID.iter().rev().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(
            docs[0],
            format!("[{{\"zid\":\"{zid:0>32}\",\"whatami\":\"peer\"}}]"),
            "the one peer is the listener"
        );

        // SAFETY: the world's live session.
        unsafe {
            assert_eq!(
                zp_stop_admin_space(z_session_loan_mut(&mut *client.session)),
                Z_OK
            );
        }
        client.until("the admin space to be retracted", || {
            !client.node.is_offered(Kind::Queryable, session)
        });
        client.node.ask(3, session);
        client.settle();
        assert_eq!(
            client.node.replies(3),
            Vec::<String>::new(),
            "CONTROL: a stopped admin space answers nothing"
        );
        client.end();
    }
}

/// The connectivity plane in the build that cannot listen: the session lists the listener as its
/// one transport, with one streamed link under it, and a listener declared with history is told
/// of it as an arrival and then of its departure when the listener goes away. The CONTROL is the
/// listing after the departure: no transport stands.
#[cfg(feature = "connectivity")]
mod connected {
    use super::*;
    use wz_capi_pico::connectivity::{
        z_closure_link, z_closure_link_move, z_closure_transport, z_closure_transport_event,
        z_closure_transport_event_move, z_closure_transport_move,
        z_declare_background_transport_events_listener, z_info_links, z_info_transports,
        z_loaned_link_t, z_loaned_transport_event_t, z_loaned_transport_t, z_owned_closure_link_t,
        z_owned_closure_transport_event_t, z_owned_closure_transport_t,
        z_transport_events_listener_options_default, z_transport_events_listener_options_t,
    };
    use wz_capi_pico::{Z_SAMPLE_KIND_DELETE, Z_SAMPLE_KIND_PUT};

    use crate::played_node::ZID;

    /// What the closures saw: each transport listed as `(zid, is_multicast)`, each link as
    /// `(mtu, is_streamed)`, each event's kind.
    #[derive(Default)]
    struct Seen {
        transports: Vec<([u8; 16], bool)>,
        links: Vec<(u16, bool)>,
        events: Vec<u8>,
    }

    unsafe extern "C" fn on_transport(transport: *mut z_loaned_transport_t, ctx: *mut c_void) {
        let seen = &*(ctx as *const Mutex<Seen>);
        seen.lock()
            .unwrap()
            .transports
            .push(((*transport).zid.id, (*transport).is_multicast));
    }

    unsafe extern "C" fn on_link(link: *mut z_loaned_link_t, ctx: *mut c_void) {
        let seen = &*(ctx as *const Mutex<Seen>);
        seen.lock()
            .unwrap()
            .links
            .push(((*link).mtu, (*link).is_streamed));
    }

    unsafe extern "C" fn on_event(event: *mut z_loaned_transport_event_t, ctx: *mut c_void) {
        let seen = &*(ctx as *const Mutex<Seen>);
        seen.lock().unwrap().events.push((*event).kind as u8);
    }

    /// The transports the session lists now.
    unsafe fn listed(client: &Client, seen: &'static Mutex<Seen>) -> Vec<([u8; 16], bool)> {
        seen.lock().unwrap().transports.clear();
        let mut closure: z_owned_closure_transport_t = std::mem::zeroed();
        assert_eq!(
            z_closure_transport(
                &mut closure,
                Some(on_transport),
                None,
                seen as *const Mutex<Seen> as *mut c_void
            ),
            Z_OK
        );
        assert_eq!(
            z_info_transports(client.loan(), z_closure_transport_move(&mut closure)),
            Z_OK
        );
        let listed = std::mem::take(&mut seen.lock().unwrap().transports);
        listed
    }

    #[test]
    fn a_client_only_build_lists_its_listener_as_a_transport_and_hears_it_leave() {
        let _program = crate::programs::admit();
        let client = Client::open();
        let seen: &'static Mutex<Seen> = Box::leak(Box::default());
        // SAFETY: a fresh config and session, released before the function returns; the record
        // is leaked, so it outlives every callback.
        unsafe {
            let transports = listed(&client, seen);
            assert_eq!(transports.len(), 1, "one link, one transport");
            let (zid, past) = transports[0].0.split_at(ZID.len());
            assert_eq!(zid, ZID, "it names its peer");
            assert!(past.iter().all(|byte| *byte == 0), "and nothing past it");
            assert!(!transports[0].1, "a unicast transport");

            let mut closure: z_owned_closure_link_t = std::mem::zeroed();
            assert_eq!(
                z_closure_link(
                    &mut closure,
                    Some(on_link),
                    None,
                    seen as *const Mutex<Seen> as *mut c_void
                ),
                Z_OK
            );
            assert_eq!(
                z_info_links(
                    client.loan(),
                    z_closure_link_move(&mut closure),
                    std::ptr::null_mut()
                ),
                Z_OK
            );
            {
                let seen = seen.lock().unwrap();
                assert_eq!(seen.links.len(), 1, "one link under the transport");
                assert!(seen.links[0].0 > 0, "a negotiated outbound budget");
                assert!(seen.links[0].1, "a TCP link is streamed");
            }

            let mut closure: z_owned_closure_transport_event_t = std::mem::zeroed();
            assert_eq!(
                z_closure_transport_event(
                    &mut closure,
                    Some(on_event),
                    None,
                    seen as *const Mutex<Seen> as *mut c_void
                ),
                Z_OK
            );
            let mut options: z_transport_events_listener_options_t = std::mem::zeroed();
            z_transport_events_listener_options_default(&mut options);
            options.history = true;
            assert_eq!(
                z_declare_background_transport_events_listener(
                    client.loan(),
                    z_closure_transport_event_move(&mut closure),
                    &options
                ),
                Z_OK
            );
            assert_eq!(
                seen.lock().unwrap().events,
                [Z_SAMPLE_KIND_PUT as u8],
                "the listener with history is told of the transport that stands"
            );

            client.node.leave();
            client.until("the transport's departure to be told", || {
                seen.lock().unwrap().events.len() >= 2
            });
            assert_eq!(
                seen.lock().unwrap().events,
                [Z_SAMPLE_KIND_PUT as u8, Z_SAMPLE_KIND_DELETE as u8]
            );
            assert!(
                listed(&client, seen).is_empty(),
                "CONTROL: no transport stands once its peer is gone"
            );
        }
        client.end();
    }
}

/// The liveliness plane in the build that cannot listen: the client's token is seen by the
/// listener and its drop too, and the client's liveliness subscribers hear the listener's tokens
/// come and go; the one that asked for history is also told the token alive when it asked.
#[cfg(feature = "liveliness")]
mod living {
    use super::*;
    use wz_capi_pico::liveliness::{
        z_liveliness_declare_subscriber, z_liveliness_declare_token,
        z_liveliness_subscriber_options_t, z_liveliness_token_drop, z_liveliness_token_move,
        z_owned_liveliness_token_t,
    };
    use wz_capi_pico::{z_sample_kind, Z_SAMPLE_KIND_PUT};

    /// What a liveliness subscriber heard: `alive <key>` and `dropped <key>`.
    type Heard = Arc<Mutex<Vec<String>>>;

    unsafe extern "C" fn on_token(sample: *const z_loaned_sample_t, ctx: *mut c_void) {
        let heard = &*(ctx as *const Mutex<Vec<String>>);
        let mut view: z_view_string_t = std::mem::zeroed();
        if z_keyexpr_as_view_string(z_sample_keyexpr(sample), &mut view) != Z_OK {
            return;
        }
        let string = z_view_string_loan(&view);
        let bytes =
            std::slice::from_raw_parts(z_string_data(string) as *const u8, z_string_len(string));
        let key = String::from_utf8_lossy(bytes);
        let event = if z_sample_kind(sample) == Z_SAMPLE_KIND_PUT {
            format!("alive {key}")
        } else {
            format!("dropped {key}")
        };
        heard.lock().unwrap().push(event);
    }

    unsafe extern "C" fn on_token_drop(ctx: *mut c_void) {
        drop(Arc::from_raw(ctx as *const Mutex<Vec<String>>));
    }

    /// Subscribe to the tokens on `key`, with `history` as given.
    unsafe fn subscribe(
        client: &Client,
        key: &CStr,
        history: bool,
    ) -> (z_owned_subscriber_t, Heard) {
        let heard: Heard = Arc::default();
        let mut closure = std::mem::zeroed();
        assert_eq!(
            z_closure_sample(
                &mut closure,
                Some(on_token),
                Some(on_token_drop),
                Arc::into_raw(heard.clone()) as *mut c_void
            ),
            Z_OK
        );
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut ke, key.as_ptr()), Z_OK);
        let mut options = z_liveliness_subscriber_options_t { history };
        let mut sub: z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            z_liveliness_declare_subscriber(
                client.loan(),
                &mut sub,
                z_view_keyexpr_loan(&ke),
                z_closure_sample_move(&mut closure),
                &mut options,
            ),
            Z_OK
        );
        (sub, heard)
    }

    #[test]
    fn a_client_only_build_holds_a_token_and_hears_the_listeners() {
        let _program = crate::programs::admit();
        let client = Client::open();
        // SAFETY: the doors are called with the world's live session and handles of this frame.
        unsafe {
            let (mut history_sub, history) = subscribe(&client, c"demo/listener/**", true);
            client.until("the history to be told", || {
                *history.lock().unwrap() == ["alive demo/listener/alive"]
            });
            // Only now, so the listener's token is alive before it subscribes however the listener
            // told the session of it (it also announces its tokens to a new peer unasked).
            let (mut future_sub, future) = subscribe(&client, c"demo/listener/**", false);

            let mut ke: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(
                z_view_keyexpr_from_str(&mut ke, c"demo/client/alive".as_ptr()),
                Z_OK
            );
            let mut token: z_owned_liveliness_token_t = std::mem::zeroed();
            assert_eq!(
                z_liveliness_declare_token(
                    client.loan(),
                    &mut token,
                    z_view_keyexpr_loan(&ke),
                    std::ptr::null(),
                ),
                Z_OK
            );
            let token_of = "demo/client/alive".to_owned();
            client.until_heard(&Said::Declared {
                kind: Kind::Token,
                key: token_of.clone(),
            });
            z_liveliness_token_drop(z_liveliness_token_move(&mut token));
            client.until_heard(&Said::Undeclared {
                kind: Kind::Token,
                key: token_of,
            });

            client.node.declare(Kind::Token, "demo/listener/more");
            client.until("the new token to reach both", || {
                history.lock().unwrap().last().map(String::as_str)
                    == Some("alive demo/listener/more")
                    && future.lock().unwrap().last().map(String::as_str)
                        == Some("alive demo/listener/more")
            });
            assert_eq!(
                *future.lock().unwrap(),
                ["alive demo/listener/more"],
                "CONTROL: the subscriber that asked no history was told no token alive before it"
            );
            client.node.undeclare(Kind::Token, "demo/listener/more");
            client.until("its drop to reach both", || {
                history.lock().unwrap().last().map(String::as_str)
                    == Some("dropped demo/listener/more")
                    && future.lock().unwrap().last().map(String::as_str)
                        == Some("dropped demo/listener/more")
            });

            assert_eq!(
                z_undeclare_subscriber(z_subscriber_move(&mut history_sub)),
                Z_OK
            );
            assert_eq!(
                z_undeclare_subscriber(z_subscriber_move(&mut future_sub)),
                Z_OK
            );
        }
        client.end();
    }
}

/// The liveliness get in the build that cannot listen: the client asks which tokens are alive,
/// the listener answers with the ones it holds and its DeclFinal ends the get.
#[cfg(feature = "liveliness-get")]
mod snapshot {
    use super::*;
    use wz_capi_pico::liveliness::{
        z_liveliness_get, z_liveliness_get_options_default, z_liveliness_get_options_t,
    };
    use wz_capi_pico::{
        z_closure_reply, z_closure_reply_move, z_loaned_reply_t, z_owned_closure_reply_t,
        z_reply_is_ok, z_reply_ok,
    };

    /// What a snapshot's closure saw: the key of each token (`err` for an error reply), and
    /// whether the closure has been dropped.
    #[derive(Default)]
    struct Alive {
        keys: Vec<String>,
        done: bool,
    }

    unsafe extern "C" fn on_token(reply: *mut z_loaned_reply_t, ctx: *mut c_void) {
        let alive = &*(ctx as *const Mutex<Alive>);
        if !z_reply_is_ok(reply) {
            alive.lock().unwrap().keys.push("err".to_owned());
            return;
        }
        let mut view: z_view_string_t = std::mem::zeroed();
        assert_eq!(
            z_keyexpr_as_view_string(z_sample_keyexpr(z_reply_ok(reply)), &mut view),
            Z_OK
        );
        let string = z_view_string_loan(&view);
        let bytes =
            std::slice::from_raw_parts(z_string_data(string) as *const u8, z_string_len(string));
        alive
            .lock()
            .unwrap()
            .keys
            .push(String::from_utf8_lossy(bytes).into_owned());
    }

    unsafe extern "C" fn on_done(ctx: *mut c_void) {
        let alive = Arc::from_raw(ctx as *const Mutex<Alive>);
        alive.lock().unwrap().done = true;
    }

    /// Ask which tokens are alive on `key` and step the session until the snapshot has ended:
    /// their keys, sorted.
    unsafe fn alive_on(client: &Client, key: &CStr) -> Vec<String> {
        let alive = Arc::new(Mutex::new(Alive::default()));
        let mut closure: z_owned_closure_reply_t = std::mem::zeroed();
        assert_eq!(
            z_closure_reply(
                &mut closure,
                Some(on_token),
                Some(on_done),
                Arc::into_raw(alive.clone()) as *mut c_void
            ),
            Z_OK
        );
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut ke, key.as_ptr()), Z_OK);
        let mut options: z_liveliness_get_options_t = std::mem::zeroed();
        assert_eq!(z_liveliness_get_options_default(&mut options), Z_OK);
        assert_eq!(
            z_liveliness_get(
                client.loan(),
                z_view_keyexpr_loan(&ke),
                z_closure_reply_move(&mut closure),
                &mut options,
            ),
            Z_OK
        );
        client.until(&format!("the snapshot on {key:?} to end"), || {
            alive.lock().unwrap().done
        });
        let mut keys = std::mem::take(&mut alive.lock().unwrap().keys);
        keys.sort();
        keys
    }

    #[test]
    fn a_client_only_build_asks_the_listeners_tokens_alive() {
        let _program = crate::programs::admit();
        let client = Client::open();
        // SAFETY: the doors are called with the world's live session and handles of this frame.
        unsafe {
            assert_eq!(
                alive_on(&client, c"demo/listener/**"),
                ["demo/listener/alive"]
            );
            assert_eq!(
                alive_on(&client, c"demo/nobody/**"),
                Vec::<String>::new(),
                "CONTROL: a key nothing is alive on ends with the DeclFinal alone"
            );

            client.node.declare(Kind::Token, "demo/listener/more");
            assert_eq!(
                alive_on(&client, c"demo/listener/**"),
                ["demo/listener/alive", "demo/listener/more"],
                "the answer is the ones alive when asked"
            );
        }
        client.end();
    }
}

/// The unstable API in the build that cannot listen: an entity's global id names its session and
/// is its own among the session's, and a get honours a cancellation token, refusing one already
/// cancelled and answering as it does without one for one that is not.
#[cfg(all(feature = "unstable-api", feature = "query"))]
mod unstable {
    use super::*;
    use wz_capi_pico::cancellation::{
        z_cancellation_token_cancel, z_cancellation_token_loan_mut, z_cancellation_token_move,
        z_cancellation_token_new, z_owned_cancellation_token_t,
    };
    use wz_capi_pico::entity::{z_entity_global_id_eid, z_entity_global_id_zid};
    use wz_capi_pico::result::Z_ERR_CANCELLED;
    use wz_capi_pico::zid::z_info_zid;
    use wz_capi_pico::{
        z_closure_reply, z_closure_reply_move, z_declare_publisher, z_get, z_get_options_default,
        z_get_options_t, z_loaned_reply_t, z_owned_closure_reply_t, z_owned_publisher_t,
        z_publisher_id, z_publisher_loan, z_publisher_move, z_reply_is_ok, z_session_id,
        z_undeclare_publisher,
    };

    /// What a get's closure saw: how many replies came, and whether it has been dropped.
    #[derive(Default)]
    struct Seen {
        replies: usize,
        done: bool,
    }

    unsafe extern "C" fn on_reply(reply: *mut z_loaned_reply_t, ctx: *mut c_void) {
        let seen = &*(ctx as *const Mutex<Seen>);
        if z_reply_is_ok(reply) {
            seen.lock().unwrap().replies += 1;
        }
    }

    unsafe extern "C" fn on_drop(ctx: *mut c_void) {
        let seen = Arc::from_raw(ctx as *const Mutex<Seen>);
        seen.lock().unwrap().done = true;
    }

    /// Issue a get on `key` carrying `token`, and step until its closure is dropped: the call's
    /// answer, the replies it saw, and whether the closure was dropped.
    unsafe fn get_with(
        client: &Client,
        key: &CStr,
        token: &mut z_owned_cancellation_token_t,
    ) -> (i8, usize, bool) {
        let seen = Arc::new(Mutex::new(Seen::default()));
        let mut closure: z_owned_closure_reply_t = std::mem::zeroed();
        assert_eq!(
            z_closure_reply(
                &mut closure,
                Some(on_reply),
                Some(on_drop),
                Arc::into_raw(seen.clone()) as *mut c_void
            ),
            Z_OK
        );
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut ke, key.as_ptr()), Z_OK);
        let mut options: z_get_options_t = std::mem::zeroed();
        z_get_options_default(&mut options);
        options.cancellation_token = z_cancellation_token_move(token);
        let answer = z_get(
            client.loan(),
            z_view_keyexpr_loan(&ke),
            std::ptr::null(),
            z_closure_reply_move(&mut closure),
            &mut options,
        );
        client.until(&format!("the get on {key:?} to end"), || {
            seen.lock().unwrap().done
        });
        let seen = seen.lock().unwrap();
        (answer, seen.replies, seen.done)
    }

    #[test]
    fn a_client_only_build_names_its_entities_and_honours_a_cancellation_token() {
        let _program = crate::programs::admit();
        let client = Client::open();
        // SAFETY: the doors are called with the world's live session and handles of this frame.
        unsafe {
            let zid = z_info_zid(client.loan());

            // A global id names the session, and an entity's eid is not the session's.
            let mut ke: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(
                z_view_keyexpr_from_str(&mut ke, c"demo/ids/p".as_ptr()),
                Z_OK
            );
            let mut publisher: z_owned_publisher_t = std::mem::zeroed();
            assert_eq!(
                z_declare_publisher(
                    client.loan(),
                    &mut publisher,
                    z_view_keyexpr_loan(&ke),
                    std::ptr::null_mut()
                ),
                Z_OK
            );
            let session_id = z_session_id(client.loan());
            let publisher_id = z_publisher_id(z_publisher_loan(&publisher));
            assert_eq!(z_entity_global_id_zid(&session_id).id, zid.id);
            assert_eq!(z_entity_global_id_zid(&publisher_id).id, zid.id);
            assert_ne!(
                z_entity_global_id_eid(&publisher_id),
                z_entity_global_id_eid(&session_id),
                "an entity's eid is not its session's"
            );
            assert_eq!(
                z_undeclare_publisher(z_publisher_move(&mut publisher)),
                Z_OK
            );

            // A token cancelled before the call refuses it, and its closure is still dropped.
            let mut cancelled: z_owned_cancellation_token_t = std::mem::zeroed();
            assert_eq!(z_cancellation_token_new(&mut cancelled), Z_OK);
            assert_eq!(
                z_cancellation_token_cancel(z_cancellation_token_loan_mut(&mut cancelled)),
                Z_OK
            );
            let (answer, replies, done) = get_with(&client, c"demo/listener/a", &mut cancelled);
            assert_eq!(answer, Z_ERR_CANCELLED);
            assert!(
                done && replies == 0,
                "refused: nothing sent, closure dropped"
            );

            // A token nobody cancels is carried, and the get answers as it does without one.
            let mut live: z_owned_cancellation_token_t = std::mem::zeroed();
            assert_eq!(z_cancellation_token_new(&mut live), Z_OK);
            let (answer, replies, _) = get_with(&client, c"demo/listener/a", &mut live);
            assert_eq!(answer, Z_OK);
            assert_eq!(replies, 1, "the listener's queryable answered");
        }
        client.end();
    }
}

/// Delivery to the session's own subscribers in the build that cannot listen, its
/// `local-subscriber` policy on (`state_locality`, or the build's environment): with no peer
/// subscribing to the key, a publisher matches while the session has a subscriber of its own,
/// and a put reaches that subscriber before the call returns; once it is gone the publisher
/// matches nothing and the put reaches nobody.
#[cfg(feature = "local-subscriber")]
mod local {
    use super::told::told_to;
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use wz_capi_pico::matching::{
        z_closure_matching_status_move, z_matching_status_t, z_owned_closure_matching_status_t,
        z_publisher_declare_background_matching_listener, z_publisher_get_matching_status,
    };
    use wz_capi_pico::{
        z_declare_publisher, z_owned_publisher_t, z_publisher_loan, z_publisher_move,
        z_publisher_put, z_undeclare_publisher,
    };

    unsafe extern "C" fn on_sample_count(_sample: *const z_loaned_sample_t, ctx: *mut c_void) {
        let count = &*(ctx as *const AtomicUsize);
        count.fetch_add(1, Ordering::SeqCst);
    }

    /// Declare a publisher on a key the listener does not subscribe to: nothing remote matches it.
    unsafe fn publisher(client: &Client) -> z_owned_publisher_t {
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut ke, c"local/only/x".as_ptr()),
            Z_OK
        );
        let mut publisher: z_owned_publisher_t = std::mem::zeroed();
        assert_eq!(
            z_declare_publisher(
                client.loan(),
                &mut publisher,
                z_view_keyexpr_loan(&ke),
                std::ptr::null_mut()
            ),
            Z_OK
        );
        publisher
    }

    /// Declare the session's own subscriber on the publisher's key, which counts in `count`.
    unsafe fn own_subscriber(client: &Client, count: &'static AtomicUsize) -> z_owned_subscriber_t {
        let mut closure = std::mem::zeroed();
        assert_eq!(
            z_closure_sample(
                &mut closure,
                Some(on_sample_count),
                None,
                count as *const AtomicUsize as *mut c_void
            ),
            Z_OK
        );
        let mut own: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut own, c"local/only/**".as_ptr()),
            Z_OK
        );
        let mut sub: z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            z_declare_subscriber(
                client.loan(),
                &mut sub,
                z_view_keyexpr_loan(&own),
                z_closure_sample_move(&mut closure),
                std::ptr::null(),
            ),
            Z_OK
        );
        sub
    }

    /// Whether `publisher` matches.
    unsafe fn matches(publisher: &z_owned_publisher_t) -> bool {
        let mut status = z_matching_status_t { matching: false };
        assert_eq!(
            z_publisher_get_matching_status(z_publisher_loan(publisher), &mut status),
            Z_OK
        );
        status.matching
    }

    #[test]
    fn a_client_only_build_delivers_a_put_to_its_own_subscriber() {
        let _program = crate::programs::admit();
        let client = Client::open();
        let count: &'static AtomicUsize = Box::leak(Box::default());
        // SAFETY: a fresh config and session, released before the function returns; the counter
        // is leaked, so it outlives every callback.
        unsafe {
            let mut publisher = publisher(&client);
            assert!(
                !matches(&publisher),
                "CONTROL: nothing subscribes to the key yet"
            );

            let mut sub = own_subscriber(&client, count);
            assert!(matches(&publisher), "the session's own subscriber matches");

            let mut payload = std::mem::zeroed();
            assert_eq!(z_bytes_copy_from_str(&mut payload, c"v".as_ptr()), Z_OK);
            assert_eq!(
                z_publisher_put(
                    z_publisher_loan(&publisher),
                    z_bytes_move(&mut payload),
                    std::ptr::null()
                ),
                Z_OK
            );
            assert_eq!(
                count.load(Ordering::SeqCst),
                1,
                "the subscriber was handed the put before the call returned"
            );
            put(&client, c"local/only/y", c"w");
            assert_eq!(
                count.load(Ordering::SeqCst),
                2,
                "a session put does the same"
            );

            assert_eq!(z_undeclare_subscriber(z_subscriber_move(&mut sub)), Z_OK);
            assert!(!matches(&publisher), "and matches no more once it is gone");
            put(&client, c"local/only/z", c"x");
            assert_eq!(
                count.load(Ordering::SeqCst),
                2,
                "a retracted subscriber hears nothing"
            );

            assert_eq!(
                z_undeclare_publisher(z_publisher_move(&mut publisher)),
                Z_OK
            );
        }
        client.end();
    }

    /// A matching listener is told of the session's own subscriber by its declaration and by its
    /// undeclaration, before either returns and with nobody asking for the status. The CONTROL is
    /// the listener told nothing while no subscriber stands. Turned red by a declaration of the
    /// session's own that reads no listener again.
    #[test]
    fn a_client_only_build_tells_a_matching_listener_of_its_own_subscriber() {
        let _program = crate::programs::admit();
        let client = Client::open();
        let count: &'static AtomicUsize = Box::leak(Box::default());
        // SAFETY: a publisher and a subscriber of this frame, undeclared before the function
        // returns; the counter is leaked, so it outlives every callback.
        unsafe {
            let mut publisher = publisher(&client);
            let mut closure: z_owned_closure_matching_status_t = std::mem::zeroed();
            let heard = told_to(&mut closure);
            assert_eq!(
                z_publisher_declare_background_matching_listener(
                    z_publisher_loan(&publisher),
                    z_closure_matching_status_move(&mut closure)
                ),
                Z_OK
            );
            client.settle();
            assert!(
                heard.lock().unwrap().told.is_empty(),
                "CONTROL: nothing subscribes to the key yet"
            );

            let mut sub = own_subscriber(&client, count);
            assert_eq!(heard.lock().unwrap().told, [true]);
            assert_eq!(z_undeclare_subscriber(z_subscriber_move(&mut sub)), Z_OK);
            assert_eq!(heard.lock().unwrap().told, [true, false]);

            assert_eq!(
                z_undeclare_publisher(z_publisher_move(&mut publisher)),
                Z_OK
            );
            assert!(
                heard.lock().unwrap().dropped,
                "the background listener goes with its publisher"
            );
        }
        client.end();
    }
}

/// The advanced plane in the build that cannot listen, on either engine: an advanced publisher
/// that keeps a cache and an advanced subscriber that asks for its history, in one session whose
/// own puts and gets reach its own subscribers and queryables under its `local-subscriber` and
/// `local-queryable` policies (`state_locality`, or the build's environment).
///
/// The subscriber is declared AFTER the publisher has put, so what it receives of those puts it
/// receives from the publisher's cache: the startup get the subscriber's host issues through the
/// engine's port, answered by the cache queryable the publisher's plane declared through the same
/// port. A put after the subscriber is declared then arrives live, and the order of all four is
/// the order they were put in. Neither engine is named here: the same host runs on both, which is
/// what this test is for.
#[cfg(all(
    feature = "advanced",
    feature = "local-subscriber",
    feature = "local-queryable"
))]
mod advanced {
    use super::*;
    use wz_capi_pico::advanced::{
        ze_advanced_publisher_loan, ze_advanced_publisher_move,
        ze_advanced_publisher_options_default, ze_advanced_publisher_options_t,
        ze_advanced_publisher_put, ze_advanced_subscriber_move,
        ze_advanced_subscriber_options_default, ze_advanced_subscriber_options_t,
        ze_declare_advanced_publisher, ze_declare_advanced_subscriber,
        ze_owned_advanced_publisher_t, ze_owned_advanced_subscriber_t,
        ze_undeclare_advanced_publisher, ze_undeclare_advanced_subscriber,
    };
    use wz_capi_pico::{
        z_bytes_to_string, z_owned_string_t, z_sample_payload, z_string_drop, z_string_loan,
        z_string_move,
    };

    struct Payloads(Mutex<Vec<String>>);

    unsafe extern "C" fn on_sample_record_payload(
        sample: *const z_loaned_sample_t,
        ctx: *mut c_void,
    ) {
        let payloads = &*(ctx as *const Payloads);
        let mut text: z_owned_string_t = std::mem::zeroed();
        if z_bytes_to_string(z_sample_payload(sample), &mut text) != Z_OK {
            return;
        }
        let string = z_string_loan(&text);
        let bytes =
            std::slice::from_raw_parts(z_string_data(string) as *const u8, z_string_len(string));
        payloads
            .0
            .lock()
            .unwrap()
            .push(String::from_utf8_lossy(bytes).into_owned());
        z_string_drop(z_string_move(&mut text));
    }

    unsafe extern "C" fn on_drop_payloads(ctx: *mut c_void) {
        drop(Arc::from_raw(ctx as *const Payloads));
    }

    unsafe fn advanced_put(publisher: &ze_owned_advanced_publisher_t, payload: &CStr) {
        let mut buf = std::mem::zeroed();
        assert_eq!(z_bytes_copy_from_str(&mut buf, payload.as_ptr()), Z_OK);
        assert_eq!(
            ze_advanced_publisher_put(
                ze_advanced_publisher_loan(publisher),
                z_bytes_move(&mut buf),
                std::ptr::null_mut(),
            ),
            Z_OK
        );
    }

    #[test]
    fn an_advanced_subscriber_is_handed_a_publishers_cache_and_then_its_live_puts_in_order() {
        let _program = crate::programs::admit();
        let client = Client::open();
        let payloads = Arc::new(Payloads(Mutex::new(Vec::new())));
        // SAFETY: a fresh session, publisher and subscriber, all released before the function
        // returns; the closure's context is an `Arc` reference its drop callback releases.
        unsafe {
            let mut ke: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut ke, c"demo/adv".as_ptr()), Z_OK);

            let mut publisher_options: ze_advanced_publisher_options_t = std::mem::zeroed();
            ze_advanced_publisher_options_default(&mut publisher_options);
            publisher_options.cache.is_enabled = true;
            publisher_options.cache.max_samples = 8;
            // Sequence numbers, which is what a subscriber orders and recovers by.
            publisher_options.sample_miss_detection.is_enabled = true;
            let mut publisher: ze_owned_advanced_publisher_t = std::mem::zeroed();
            assert_eq!(
                ze_declare_advanced_publisher(
                    client.loan(),
                    &mut publisher,
                    z_view_keyexpr_loan(&ke),
                    &publisher_options,
                ),
                Z_OK,
                "the advanced publisher was not declared"
            );
            for payload in [c"one", c"two", c"three"] {
                advanced_put(&publisher, payload);
            }
            client.settle();

            let mut options: ze_advanced_subscriber_options_t = std::mem::zeroed();
            ze_advanced_subscriber_options_default(&mut options);
            options.history.is_enabled = true;
            options.history.max_samples = 8;
            options.recovery.is_enabled = true;
            let mut closure = std::mem::zeroed();
            assert_eq!(
                z_closure_sample(
                    &mut closure,
                    Some(on_sample_record_payload),
                    Some(on_drop_payloads),
                    Arc::into_raw(payloads.clone()) as *mut c_void,
                ),
                Z_OK
            );
            let mut subscriber: ze_owned_advanced_subscriber_t = std::mem::zeroed();
            assert_eq!(
                ze_declare_advanced_subscriber(
                    client.loan(),
                    &mut subscriber,
                    z_view_keyexpr_loan(&ke),
                    z_closure_sample_move(&mut closure),
                    &mut options,
                ),
                Z_OK,
                "the advanced subscriber was not declared"
            );

            client.until("3 payloads", || payloads.0.lock().unwrap().len() >= 3);
            assert_eq!(
                *payloads.0.lock().unwrap(),
                ["one", "two", "three"],
                "the history the publisher's cache gave, in the order it was put"
            );

            advanced_put(&publisher, c"four");
            client.until("4 payloads", || payloads.0.lock().unwrap().len() >= 4);
            assert_eq!(
                *payloads.0.lock().unwrap(),
                ["one", "two", "three", "four"],
                "a put after the declaration arrives live, behind the history"
            );

            assert_eq!(
                ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber)),
                Z_OK
            );
            advanced_put(&publisher, c"five");
            client.settle();
            assert_eq!(
                payloads.0.lock().unwrap().len(),
                4,
                "an undeclared subscriber hears nothing"
            );
            assert_eq!(
                ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher)),
                Z_OK
            );
        }
        client.end();
    }
}
