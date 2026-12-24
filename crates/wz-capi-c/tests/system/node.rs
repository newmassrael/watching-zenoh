// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session that is a node (`router-node`): it forwards between the sessions it holds links to.
//! What the files that put one beside a stock zenoh share.

use std::ffi::CString;

use wz_capi_c::abi::{
    z_loaned_keyexpr_t, z_moved_publisher_t, z_owned_publisher_t, z_owned_session_t,
    z_view_keyexpr_t,
};
use wz_capi_c::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
use wz_capi_c::matching::{z_matching_status_t, z_publisher_get_matching_status};
use wz_capi_c::publisher::{z_declare_publisher, z_publisher_drop, z_publisher_loan};
use wz_capi_c::result::Z_OK;
use wz_capi_c::session::z_session_loan;
use wz_host_test_support::dial_back::UpChild;

use crate::opened::Opened;
use crate::place::Place;
use crate::session::{dialled, links_of, listening, Zid};
use crate::zenohd::router_at;

/// Where a node of a test listens: at a port of the host's choice.
pub(crate) const HERE: &str = "tcp/127.0.0.1:0";

/// What makes a peer a node: a south it keeps apart, for its clients.
pub(crate) fn south_of_clients() -> (&'static str, String) {
    let south = r#"{ south: [ { filters: [ { modes: ["client"] } ] } ] }"#;
    ("gateway", south.to_owned())
}

/// The one node `session` holds a link to: whatever it is told crossed that one.
#[track_caller]
pub(crate) fn only_link(session: &z_owned_session_t) -> Zid {
    let held = links_of(session).concat();
    match held[..] {
        [one] => one,
        _ => panic!("{} links where one was dialled", held.len()),
    }
}

/// A node that dials a zenohd, and a client that dials the zenohd alone.
pub(crate) struct Between {
    pub(crate) node: Opened,
    pub(crate) beyond: Opened,
    // After the sessions, which outlive neither their router nor its socket.
    _zenohd: UpChild,
    _at: Place,
}

impl Between {
    /// The node is a peer unless `more` states another mode.
    pub(crate) fn open(more: &[(&'static str, String)]) -> Self {
        let at = Place::new();
        let zenohd = router_at(&at.locator());
        let mut entries = vec![("connect/endpoints", format!("[{:?}]", at.locator()))];
        entries.extend_from_slice(more);
        Self {
            node: listening(HERE, &entries),
            beyond: dialled(&at.locator(), &[]),
            _zenohd: zenohd,
            _at: at,
        }
    }

    /// The node and the client each hold one link, both to the zenohd, so what one was told of the
    /// other crossed it.
    #[track_caller]
    // The legs that ask it are those of the advanced pair and the group.
    #[allow(dead_code)]
    pub(crate) fn meet_at_the_zenohd_alone(&self) {
        assert_eq!(only_link(&self.node), only_link(&self.beyond));
    }
}

/// A key expression, with the text its view points at.
pub(crate) struct Key {
    _text: CString,
    view: z_view_keyexpr_t,
}

impl Key {
    pub(crate) fn of(text: &str) -> Self {
        let text = CString::new(text).unwrap();
        // SAFETY: the view is a local the door writes, and the text it points at stays with it.
        let view = unsafe {
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, text.as_ptr()), Z_OK);
            view
        };
        Self { _text: text, view }
    }

    pub(crate) fn loan(&self) -> *const z_loaned_keyexpr_t {
        // SAFETY: the view stands for the borrow.
        unsafe { z_view_keyexpr_loan(&self.view) }
    }
}

/// A publisher, undeclared when this is dropped.
pub(crate) struct Publisher(z_owned_publisher_t);

impl Publisher {
    pub(crate) fn of(session: &z_owned_session_t, key: &str) -> Self {
        // SAFETY: the publisher is a local the door writes, and the session and the key stand for
        // the call.
        unsafe {
            let mut declared: z_owned_publisher_t = std::mem::zeroed();
            let session = z_session_loan(session);
            let key = Key::of(key);
            let none = std::ptr::null_mut();
            let answered = z_declare_publisher(session, &mut declared, key.loan(), none);
            assert_eq!(answered, Z_OK);
            Self(declared)
        }
    }

    /// Whether the session knows of a subscriber the publisher reaches.
    pub(crate) fn matches(&self) -> bool {
        // SAFETY: the publisher is live, and the status is a local the door writes.
        unsafe {
            let mut status: z_matching_status_t = std::mem::zeroed();
            let answered = z_publisher_get_matching_status(z_publisher_loan(&self.0), &mut status);
            assert_eq!(answered, Z_OK);
            status.matching
        }
    }
}

impl Drop for Publisher {
    fn drop(&mut self) {
        // SAFETY: the publisher this owns, let go of once.
        unsafe { z_publisher_drop((&raw mut self.0).cast::<z_moved_publisher_t>()) };
    }
}
