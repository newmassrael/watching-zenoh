// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A callback that goes on until its session reads closed (`z_session_is_closed`), beside the
//! program's close, which waits for that callback: the session is closed from the moment its close is
//! called, so the callback ends by the close and the close returns once it has, in every schedule of
//! the two. Were the session to read closed only once its close is past that wait, each would wait
//! for the other.
//!
//! The table is each callback the session's read calls, a subscriber's, a queryable's, a get's and a
//! liveliness subscriber's, by each door that closes a session, `z_close` and `z_session_drop`, over
//! a link and in a group. The CONTROL of each cell is the session before the door, which reads open.
//! Turned red over `z_close` by a close that waits before it marks its session closed
//! (`Session::close` raising no `Standing::BEGUN`), and over `z_session_drop` by a drop that leaves
//! the handle held until the close is over (`SessionPlace::let_go`) beside such a close.

use super::*;

/// What calls the callback that waits.
#[derive(Clone, Copy, Debug)]
enum Called {
    /// An entity of the session's, by its plane.
    Entity(Plane),
    /// A get of the session's, by a reply.
    Reply,
}

/// The door the program closes the session by.
#[derive(Clone, Copy, Debug)]
enum Door {
    Close,
    Drop,
}

/// What joins the session to its peer.
#[derive(Clone, Copy, Debug)]
enum Over {
    Link,
    #[cfg(feature = "multicast-transport")]
    Group,
}

impl Over {
    /// The session whose callback waits, and its peer.
    ///
    /// # Safety
    /// As [`open`].
    unsafe fn sessions(self, streams: &Arc<Streams>) -> (z_owned_session_t, z_owned_session_t) {
        // SAFETY: the caller's.
        unsafe {
            match self {
                Self::Link => {
                    let peer = open(streams, Z_CONFIG_LISTEN_KEY);
                    (open(streams, Z_CONFIG_CONNECT_KEY), peer)
                }
                // The peer joins behind the session, which hears it join.
                #[cfg(feature = "multicast-transport")]
                Self::Group => {
                    const GROUP: &CStr = c"udp/239.1.2.3:7447#iface=lan7";
                    let member = || open_at(streams, Z_CONFIG_LISTEN_KEY, GROUP, |_config| ());
                    let session = member();
                    (session, member())
                }
            }
        }
    }
}

/// The key the peer's queryable answers on.
const ANSWERED: &CStr = c"demo/q";

unsafe extern "C" fn on_ask(query: *const z_loaned_query_t, _context: *mut c_void) {
    // SAFETY: the query is the call's; the payload is made here.
    unsafe {
        let mut bytes = std::mem::zeroed();
        assert_eq!(z_bytes_copy_from_str(&mut bytes, SAID.as_ptr()), Z_OK);
        let _ = z_query_reply(
            query,
            z_query_keyexpr(query),
            z_bytes_move(&mut bytes),
            std::ptr::null(),
        );
    }
}

unsafe extern "C" fn on_reply_to_the_probe(_reply: *mut z_loaned_reply_t, context: *mut c_void) {
    // SAFETY: the context is a probe's, leaked.
    unsafe { delivered(context) };
}

/// Declare the queryable that answers each query on [`ANSWERED`] once.
///
/// # Safety
/// `peer` is an open session of the test's.
unsafe fn answering(peer: &z_owned_session_t) -> z_owned_queryable_t {
    // SAFETY: the caller's; every object is made here.
    unsafe {
        let mut closure = std::mem::zeroed();
        assert_eq!(
            z_closure_query(&mut closure, Some(on_ask), None, std::ptr::null_mut()),
            Z_OK
        );
        let view = key(ANSWERED);
        let mut queryable: z_owned_queryable_t = std::mem::zeroed();
        assert_eq!(
            z_declare_queryable(
                z_session_loan(peer),
                &mut queryable,
                z_view_keyexpr_loan(&view),
                z_closure_query_move(&mut closure),
                std::ptr::null(),
            ),
            Z_OK
        );
        queryable
    }
}

/// Ask [`ANSWERED`] from `session`, each reply handed to `probe` as it comes.
///
/// # Safety
/// `session` is an open session of the test's.
unsafe fn ask_for(session: &z_owned_session_t, probe: &'static Probe) {
    // SAFETY: the caller's; the context is leaked, every other object made here.
    unsafe {
        let mut closure = std::mem::zeroed();
        assert_eq!(
            z_closure_reply(
                &mut closure,
                Some(on_reply_to_the_probe),
                Some(on_drop),
                core::ptr::from_ref(probe).cast_mut().cast()
            ),
            Z_OK
        );
        let view = key(ANSWERED);
        let mut options: z_get_options_t = std::mem::zeroed();
        z_get_options_default(&mut options);
        options.consolidation = z_query_consolidation_none();
        assert_eq!(
            z_get(
                z_session_loan(session),
                z_view_keyexpr_loan(&view),
                std::ptr::null(),
                z_closure_reply_move(&mut closure),
                &mut options,
            ),
            Z_OK
        );
    }
}

/// One cell of the table: `called`'s callback waits for its session to read closed, and `door` closes
/// the session meanwhile.
fn cell(called: Called, door: Door, over: Over) {
    let at = format!("{called:?} by {door:?} over {over:?}");
    let streams = Streams::new();
    // SAFETY: every object is the test's own, alive while it is used; the session lies at a place of
    // its own, which outlives every call of the probe's, and the probe is leaked.
    unsafe {
        let (session, peer) = over.sessions(&streams);
        let session = Box::into_raw(Box::new(session));
        let handle = match called {
            Called::Entity(plane) => plane.handle(),
            Called::Reply => std::ptr::null_mut(),
        };
        let probe = Probe::leaked(handle, Inside::AwaitsClose(session));
        let mut answers = None;
        match called {
            Called::Entity(plane) => plane.declare(&*session, probe),
            Called::Reply => answers = Some(answering(&peer)),
        }
        assert!(
            !z_session_is_closed(z_session_loan(session)),
            "CONTROL: {at}: open before its close"
        );
        probe.published.store(true, Ordering::SeqCst);
        assert!(
            until(|| {
                match called {
                    Called::Entity(plane) => plane.drive(&peer),
                    Called::Reply => ask_for(&*session, probe),
                }
                probe.entered.load(Ordering::SeqCst)
            }),
            "CONTROL: {at}: the callback was not called"
        );
        match door {
            Door::Close => {
                let closed = z_close(z_session_loan_mut(session), std::ptr::null());
                assert_eq!(closed, Z_OK, "{at}");
            }
            Door::Drop => z_session_drop(z_session_move(session)),
        }
        assert!(
            probe.returned.load(Ordering::SeqCst),
            "{at}: the door returned while the callback ran"
        );
        assert!(
            probe.read_closed.load(Ordering::SeqCst),
            "{at}: the callback gave up on a session that read open while its close waited"
        );
        if let Called::Entity(plane) = called {
            plane.undeclare(handle);
            assert_eq!(
                probe.drops.load(Ordering::SeqCst),
                1,
                "{at}: the closure's drop"
            );
            plane.free(handle);
        }
        if let Door::Close = door {
            z_session_drop(z_session_move(session));
        }
        drop(Box::from_raw(session));
        if let Some(mut queryable) = answers {
            let _ = z_undeclare_queryable(z_queryable_move(&mut queryable));
        }
        close(peer);
    }
}

/// The cells of `called` over `over`, one search for each door.
fn by_each_door(called: Called, over: Over) {
    for door in [Door::Close, Door::Drop] {
        model::check_with(SEARCH, move || cell(called, door, over));
    }
}

mod link {
    use super::*;

    #[test]
    fn a_subscribers_callback_ends_by_the_close_that_waits_for_it() {
        by_each_door(Called::Entity(Plane::Subscriber), Over::Link);
    }

    #[test]
    fn a_queryables_callback_ends_by_the_close_that_waits_for_it() {
        by_each_door(Called::Entity(Plane::Queryable), Over::Link);
    }

    #[test]
    fn a_gets_callback_ends_by_the_close_that_waits_for_it() {
        by_each_door(Called::Reply, Over::Link);
    }

    #[test]
    fn a_liveliness_subscribers_callback_ends_by_the_close_that_waits_for_it() {
        by_each_door(Called::Entity(Plane::Liveliness), Over::Link);
    }
}

#[cfg(feature = "multicast-transport")]
mod group {
    use super::*;

    #[test]
    fn a_subscribers_callback_ends_by_the_close_that_waits_for_it() {
        by_each_door(Called::Entity(Plane::Subscriber), Over::Group);
    }

    #[test]
    fn a_queryables_callback_ends_by_the_close_that_waits_for_it() {
        by_each_door(Called::Entity(Plane::Queryable), Over::Group);
    }

    #[test]
    fn a_gets_callback_ends_by_the_close_that_waits_for_it() {
        by_each_door(Called::Reply, Over::Group);
    }

    #[test]
    fn a_liveliness_subscribers_callback_ends_by_the_close_that_waits_for_it() {
        by_each_door(Called::Entity(Plane::Liveliness), Over::Group);
    }
}
