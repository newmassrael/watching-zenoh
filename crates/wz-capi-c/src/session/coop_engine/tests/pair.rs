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

/// The peers that listen where a test holds for either: a plain one, and one that keeps a south of
/// clients apart, which routes between its two sides and whose peers are the faces of its other
/// side.
// As `alone`.
#[allow(dead_code)]
pub(super) const LISTENERS: &[(&str, Option<&str>)] = &[
    ("a plain peer", None),
    #[cfg(feature = "router-node")]
    ("a peer with a south of clients", Some(SOUTH_OF_CLIENTS)),
];

/// The `gateway` of a peer that keeps a south of clients apart.
#[cfg(feature = "router-node")]
pub(super) const SOUTH_OF_CLIENTS: &str =
    r#"{ south: [ { filters: [ { modes: ["client"] } ] } ] }"#;

/// A peer that listens on the first locator of `world`, its `gateway` as given.
// As `alone`.
#[allow(dead_code)]
pub(super) fn listens(world: &Arc<World>, gateway: Option<&str>) -> Node {
    let mut entries = vec![
        ("mode", "\"peer\"".to_owned()),
        ("listen/endpoints", format!("[\"{}\"]", World::locator(0))),
    ];
    entries.extend(gateway.map(|stated| ("gateway", stated.to_owned())));
    world.opened(&entries, "the listener opens")
}

/// Two sessions that meet, where a test holds for each: what listens, by its `gateway`, and the mode
/// of what dials it.
// As `alone`.
#[allow(dead_code)]
struct Meeting {
    which: &'static str,
    gateway: Option<&'static str>,
    dialler: &'static str,
}

/// The meetings whose two sessions reach each other by different code: over a face of a plain peer,
/// whose other end is a client or a peer, and over each side of a peer that routes between two.
// As `alone`.
#[allow(dead_code)]
const MEETINGS: &[Meeting] = &[
    Meeting {
        which: "a peer and a client",
        gateway: None,
        dialler: "client",
    },
    Meeting {
        which: "two peers",
        gateway: None,
        dialler: "peer",
    },
    #[cfg(feature = "router-node")]
    Meeting {
        which: "a peer and a client of its south",
        gateway: Some(SOUTH_OF_CLIENTS),
        dialler: "client",
    },
    #[cfg(feature = "router-node")]
    Meeting {
        which: "a peer with a south of clients and a peer",
        gateway: Some(SOUTH_OF_CLIENTS),
        dialler: "peer",
    },
];

// As `alone`.
#[allow(dead_code)]
impl Meeting {
    /// The two sessions, up and at rest, the one that listens first ([`met`]). Which meeting it is
    /// is told where a test that fails is read.
    fn meet(&self) -> (Arc<World>, Node, Node) {
        println!("{}", self.which);
        let gateway: Vec<_> = self
            .gateway
            .iter()
            .map(|stated| ("gateway", (*stated).to_owned()))
            .collect();
        let mut dialler = vec![("mode", format!("\"{}\"", self.dialler))];
        if self.dialler == "peer" {
            dialler.push(("listen/endpoints", "[]".to_owned()));
        }
        met(&gateway, &dialler)
    }
}

/// `run` across each meeting, each way: handed the world, the session that does what the test is
/// about, and the one that hears or answers it, the two at rest and nothing of another run on them.
// As `alone`.
#[allow(dead_code)]
pub(super) fn across(run: impl Fn(&World, &z_owned_session_t, &z_owned_session_t)) {
    for meeting in MEETINGS {
        for dialler_acts in [true, false] {
            let (world, listener, dialler) = meeting.meet();
            if dialler_acts {
                println!("the dialler is the one that acts");
                run(&world, &dialler, &listener);
            } else {
                println!("the listener is the one that acts");
                run(&world, &listener, &dialler);
            }
            world.end([dialler, listener]);
        }
    }
}

/// A node that listens under `at_node`, stated as [`met`]'s are, and two clients that each dial it
/// and share no link, all up and at rest.
#[cfg(feature = "router-node")]
// As `alone`.
#[allow(dead_code)]
pub(super) fn two_clients_of(at_node: &Entries) -> (Arc<World>, Node, [Node; 2]) {
    let world = World::new();
    let endpoint = format!("[\"{}\"]", World::locator(0));
    let mut entries = vec![
        ("mode", "\"peer\"".to_owned()),
        ("listen/endpoints", endpoint.clone()),
    ];
    entries.extend_from_slice(at_node);
    let node = world.opened(&entries, "the node opens under its config");
    let clients = ["the first client opens", "the other client opens"].map(|what| {
        world.opened(
            &[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint.clone()),
            ],
            what,
        )
    });
    world.turns_to_rest();
    assert_eq!(world.streams(), (2, 2), "both clients' streams are up");
    (world, node, clients)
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

/// `run` with each of [`LISTENERS`], up and alone in a world of its own, which `run` ends.
// As `alone`.
#[allow(dead_code)]
pub(super) fn each_alone(run: impl Fn(&World, Node)) {
    for &(which, gateway) in LISTENERS {
        println!("{which}");
        let world = World::new();
        let session = listens(&world, gateway);
        world.turns_to_rest();
        run(&world, session);
    }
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
    publisher_under(session, key, std::ptr::null_mut())
}

/// [`publisher_of`], declared with `options`.
pub(super) fn publisher_under(
    session: &z_owned_session_t,
    key: &str,
    options: *mut crate::publisher::z_publisher_options_t,
) -> z_owned_publisher_t {
    on_key(key, |ke| {
        // SAFETY: the publisher is a local handed on; the session and the key stand for the call.
        unsafe {
            let mut publisher: z_owned_publisher_t = std::mem::zeroed();
            assert_eq!(
                crate::publisher::z_declare_publisher(
                    z_session_loan(session),
                    &mut publisher,
                    ke,
                    options,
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

/// A querier of `key` on `session`, whose gets end within [`GET_TIMEOUT_MS`].
#[cfg(all(feature = "query", feature = "queryable"))]
pub(super) fn querier_of(session: &z_owned_session_t, key: &str) -> crate::abi::z_owned_querier_t {
    on_key(key, |ke| {
        // SAFETY: the options and the querier are locals handed on; the session and the key stand
        // for the call.
        unsafe {
            let mut options: crate::querier::z_querier_options_t = std::mem::zeroed();
            crate::querier::z_querier_options_default(&mut options);
            options.timeout_ms = GET_TIMEOUT_MS;
            let mut querier: crate::abi::z_owned_querier_t = std::mem::zeroed();
            assert_eq!(
                crate::querier::z_declare_querier(
                    z_session_loan(session),
                    &mut querier,
                    ke,
                    &mut options,
                ),
                Z_OK
            );
            querier
        }
    })
}

#[cfg(all(feature = "query", feature = "queryable"))]
pub(super) fn undeclare_querier(mut querier: crate::abi::z_owned_querier_t) {
    // SAFETY: a querier the test declared, moved in.
    let undeclared = unsafe {
        crate::querier::z_undeclare_querier(
            (&mut querier as *mut crate::abi::z_owned_querier_t)
                .cast::<crate::abi::z_moved_querier_t>(),
        )
    };
    assert_eq!(undeclared, Z_OK);
}

#[cfg(all(feature = "query", feature = "queryable"))]
pub(super) fn undeclare_queryable(mut queryable: crate::abi::z_owned_queryable_t) {
    // SAFETY: a queryable the test declared, moved in.
    let undeclared = unsafe {
        crate::query::z_undeclare_queryable(
            (&mut queryable as *mut crate::abi::z_owned_queryable_t)
                .cast::<crate::abi::z_moved_queryable_t>(),
        )
    };
    assert_eq!(undeclared, Z_OK);
}

/// The payload of `sample`, copied out of it.
///
/// # Safety
/// `sample` is the door's, live for the call.
// As `alone`.
#[allow(dead_code)]
pub(super) unsafe fn payload_in(sample: *const crate::abi::z_loaned_sample_t) -> Vec<u8> {
    // SAFETY: the caller's sample; the slice is a local, read before it is dropped.
    unsafe {
        let mut slice: crate::abi::z_owned_slice_t = std::mem::zeroed();
        assert_eq!(
            crate::bytes::z_bytes_to_slice(crate::sample::z_sample_payload(sample), &mut slice),
            Z_OK
        );
        let loaned = crate::slice::z_slice_loan(&slice);
        let bytes = std::slice::from_raw_parts(
            crate::slice::z_slice_data(loaned),
            crate::slice::z_slice_len(loaned),
        )
        .to_vec();
        crate::slice::z_slice_drop((&mut slice as *mut crate::abi::z_owned_slice_t).cast());
        bytes
    }
}

/// How `payload` is lent: as a chunk of shared memory, and as one that may be written.
///
/// # Safety
/// `payload` is a live payload's mutable loan.
// As `alone`.
#[allow(dead_code)]
#[cfg(all(
    feature = "zenoh-c-shared-memory",
    not(feature = "zenoh-c-no-unstable-api")
))]
pub(super) unsafe fn lent_as(payload: *mut crate::abi::z_loaned_bytes_t) -> (bool, bool) {
    use crate::shm::*;
    // SAFETY: the caller's payload; the loans are locals, read where one was lent.
    unsafe {
        let mut chunk: *const z_loaned_shm_t = std::ptr::null();
        let is_chunk = z_bytes_as_loaned_shm(payload, &mut chunk) == Z_OK;
        let mut lent: *mut z_loaned_shm_t = std::ptr::null_mut();
        let writable = z_bytes_as_mut_loaned_shm(payload, &mut lent) == Z_OK
            && !z_shm_try_reloan_mut(lent).is_null();
        (is_chunk, writable)
    }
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
        self.send(&vec![b'p'; len]);
    }

    /// As [`Self::put`], of `value`.
    pub(super) fn send(&self, value: &[u8]) {
        // SAFETY: a zeroed handle is the null one, which the door overwrites with a copy.
        self.hand(unsafe {
            let mut payload: z_owned_bytes_t = std::mem::zeroed();
            assert_eq!(
                crate::bytes::z_bytes_copy_from_buf(&mut payload, value.as_ptr(), value.len()),
                Z_OK
            );
            payload
        });
    }

    /// As [`Self::put`], of a payload already made.
    pub(super) fn hand(&self, mut payload: z_owned_bytes_t) {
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
