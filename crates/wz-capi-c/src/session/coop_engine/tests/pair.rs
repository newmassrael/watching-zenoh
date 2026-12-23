// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A pair of sessions of this library that met in the simulated world, and the entities the tests
//! of its planes declare on them.

use super::*;
use std::sync::Arc;

use crate::abi::{
    z_loaned_keyexpr_t, z_moved_bytes_t, z_moved_publisher_t, z_moved_subscriber_t,
    z_owned_bytes_t, z_owned_publisher_t, z_owned_subscriber_t, z_view_keyexpr_t,
};
use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
use crate::sim_world::{Node, World};

/// Entries of a config: each a key and its JSON5 value.
pub(super) type Entries = [(&'static str, String)];

/// A peer that listens under `at_listener` and a client that dials it under `at_dialler`, their
/// session up and the world at rest. An entry given is stated after the pair's own, so one that
/// names a key of theirs (the dialler's `mode`) stands in its place.
pub(super) fn met(at_listener: &Entries, at_dialler: &Entries) -> (Arc<World>, Node, Node) {
    let world = World::new();
    let endpoint = format!("[\"{}\"]", World::locator(0));
    let mut entries = vec![
        ("mode", "\"peer\"".to_owned()),
        ("listen/endpoints", endpoint.clone()),
    ];
    entries.extend_from_slice(at_listener);
    let listener = world.opened(&entries, "the listener opens under its config");
    let mut entries = vec![
        ("mode", "\"client\"".to_owned()),
        ("connect/endpoints", endpoint),
    ];
    entries.extend_from_slice(at_dialler);
    let dialler = world.opened(&entries, "the dialler opens under its config");
    world.turns_to_rest();
    assert_eq!(world.streams(), (1, 1), "the dialler's stream is up");
    (world, listener, dialler)
}

/// A peer nobody dials, in a world of its own: a session with no face, which reaches its own
/// entities alone. It listens, since an open that names no locator is refused a program's transport.
// The planes of a session's own entities are each compiled in by features of their own, and a build
// may have none of them.
#[allow(dead_code)]
pub(super) fn alone() -> (Arc<World>, Node) {
    let world = World::new();
    let session = world.opened(
        &[
            ("mode", "\"peer\"".to_owned()),
            ("listen/endpoints", format!("[\"{}\"]", World::locator(0))),
        ],
        "a peer nobody dials opens",
    );
    world.turns_to_rest();
    (world, session)
}

/// What `call` answers, handed the key `text`, which stands for the call.
pub(super) fn on_key<R>(text: &str, call: impl FnOnce(*const z_loaned_keyexpr_t) -> R) -> R {
    let text = CString::new(text).expect("a key with no NUL");
    // SAFETY: the view is a local over a string that stands for the call.
    let view = unsafe {
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, text.as_ptr()), Z_OK);
        view
    };
    // SAFETY: as above.
    call(unsafe { z_view_keyexpr_loan(&view) })
}

/// A publisher of `key` on `session`.
pub(super) fn publisher_of(session: &z_owned_session_t, key: &str) -> z_owned_publisher_t {
    on_key(key, |ke| {
        // SAFETY: the publisher is a local handed on; the session and the key stand for the call.
        unsafe {
            let mut publisher: z_owned_publisher_t = std::mem::zeroed();
            assert_eq!(
                crate::publisher::z_declare_publisher(
                    z_session_loan(session),
                    &mut publisher,
                    ke,
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            publisher
        }
    })
}

pub(super) fn undeclare_publisher(mut publisher: z_owned_publisher_t) {
    // SAFETY: a publisher the test declared, moved in.
    let undeclared = unsafe {
        crate::publisher::z_undeclare_publisher(
            (&mut publisher as *mut z_owned_publisher_t).cast::<z_moved_publisher_t>(),
        )
    };
    assert_eq!(undeclared, Z_OK);
}

/// A subscriber of `key` on `session` whose samples `heard` counts.
pub(super) fn subscriber_of(
    session: &z_owned_session_t,
    key: &str,
    heard: &'static Heard,
) -> z_owned_subscriber_t {
    on_key(key, |ke| {
        // SAFETY: the session and the key stand for the call, and the context is 'static.
        unsafe { subscribe(session, ke, heard) }
    })
}

pub(super) fn undeclare_subscriber(mut subscriber: z_owned_subscriber_t) {
    // SAFETY: a subscriber the test declared, moved in.
    let undeclared = unsafe {
        crate::sub::z_undeclare_subscriber(
            (&mut subscriber as *mut z_owned_subscriber_t).cast::<z_moved_subscriber_t>(),
        )
    };
    assert_eq!(undeclared, Z_OK);
}

/// How a program sends: the two are different code, and what holds on one may be passed by on the
/// other.
#[derive(Clone, Copy, Debug)]
pub(super) enum Via {
    /// `z_put` on the session.
    SessionPut,
    /// `z_publisher_put` on a declared publisher.
    Publisher,
}

pub(super) const BOTH_PATHS: [Via; 2] = [Via::SessionPut, Via::Publisher];

/// What sends on one key, by one of the two paths.
pub(super) struct Sender<'a> {
    session: &'a z_owned_session_t,
    key: &'static str,
    publisher: Option<z_owned_publisher_t>,
}

impl<'a> Sender<'a> {
    pub(super) fn new(session: &'a z_owned_session_t, via: Via, key: &'static str) -> Self {
        let publisher = match via {
            Via::SessionPut => None,
            Via::Publisher => Some(publisher_of(session, key)),
        };
        Self {
            session,
            key,
            publisher,
        }
    }

    /// A put of `len` bytes, which the door answers as sent whoever it reaches.
    pub(super) fn put(&self, len: usize) {
        let mut payload = payload_of(len);
        let moved = (&mut payload as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>();
        let put = match &self.publisher {
            // SAFETY: the publisher is live; the payload is a local moved in.
            Some(publisher) => unsafe {
                crate::publisher::z_publisher_put(
                    crate::publisher::z_publisher_loan(publisher),
                    moved,
                    std::ptr::null_mut(),
                )
            },
            None => on_key(self.key, |ke| {
                // SAFETY: the session and the key are live; the payload is a local moved in.
                unsafe {
                    crate::put::z_put(
                        z_session_loan(self.session),
                        ke,
                        moved,
                        std::ptr::null_mut(),
                    )
                }
            }),
        };
        assert_eq!(put, Z_OK, "the put on {}", self.key);
    }

    pub(super) fn end(self) {
        if let Some(publisher) = self.publisher {
            undeclare_publisher(publisher);
        }
    }
}
