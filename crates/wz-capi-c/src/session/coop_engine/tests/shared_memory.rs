// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Shared memory between sessions of this library that meet in the simulated world
//! (`crate::sim_world`): what a put of a chunk, and a put the session makes a chunk of, is handed as
//! to the other session's subscriber, by the descriptor of the chunk or by its bytes. The chunks are
//! the process's; the links that carry their descriptors are the world's.

use super::pair::{across, listens, on_key, undeclare_subscriber, Sender, BOTH_PATHS, LISTENERS};
use super::*;
use std::sync::Mutex;

use crate::abi::{
    z_loaned_sample_t, z_moved_bytes_t, z_moved_closure_sample_t, z_owned_bytes_t,
    z_owned_closure_sample_t, z_owned_subscriber_t,
};
use crate::result::Z_EUNAVAILABLE;
use crate::shm::*;
use crate::sim_world::World;

const ON: &str = "wz/coop/shm";

/// The length of a chunk put as one, far under the length the session itself makes a chunk of.
const CHUNK: usize = 32;

/// Past the default `transport_optimization/message_size_threshold` (3072).
const LARGE: usize = 4096;

/// What a subscriber was handed, in order: how long each payload was, and whether it was a chunk of
/// shared memory (`z_bytes_as_loaned_shm`).
type Handed = Mutex<Vec<(usize, bool)>>;

unsafe extern "C" fn note(sample: *const z_loaned_sample_t, context: *mut std::ffi::c_void) {
    // SAFETY: the context is a leaked `Handed` of the test's; the sample is the door's, live for
    // the call.
    unsafe {
        let payload = crate::sample::z_sample_payload(sample);
        let mut chunk: *const z_loaned_shm_t = std::ptr::null();
        let is_chunk = z_bytes_as_loaned_shm(payload, &mut chunk) == Z_OK;
        (*context.cast::<Handed>())
            .lock()
            .unwrap()
            .push((crate::bytes::z_bytes_len(payload), is_chunk));
    }
}

/// A subscriber of [`ON`] on `session`, and what it is handed.
fn noting(session: &z_owned_session_t) -> (z_owned_subscriber_t, &'static Handed) {
    let handed: &'static Handed = Box::leak(Box::default());
    let subscriber = on_key(ON, |ke| {
        // SAFETY: the closure and the subscriber are locals handed on; the context is 'static, and
        // the session and the key stand for the call.
        unsafe {
            let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
            crate::sub::z_closure_sample(
                &mut closure,
                Some(note),
                None,
                (handed as *const Handed).cast_mut().cast(),
            );
            let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                crate::sub::z_declare_subscriber(
                    z_session_loan(session),
                    &mut subscriber,
                    ke,
                    (&mut closure as *mut z_owned_closure_sample_t)
                        .cast::<z_moved_closure_sample_t>(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            subscriber
        }
    });
    (subscriber, handed)
}

/// A payload that is a chunk of [`CHUNK`] bytes of `provider`'s.
///
/// # Safety
/// `provider` is a live provider's loan.
unsafe fn chunk_of(provider: *const z_loaned_shm_provider_t) -> z_owned_bytes_t {
    // SAFETY: the allocation and the payload are locals the calls overwrite; the chunk is written
    // within its length and moved into the payload.
    unsafe {
        let mut alloc: z_buf_layout_alloc_result_t = std::mem::zeroed();
        z_shm_provider_alloc(&mut alloc, provider, CHUNK);
        assert_eq!(alloc.status, ZC_BUF_LAYOUT_ALLOC_STATUS_OK);
        std::ptr::write_bytes(
            z_shm_mut_data_mut(z_shm_mut_loan_mut(&mut alloc.buf)),
            b'c',
            CHUNK,
        );
        let mut payload: z_owned_bytes_t = std::mem::zeroed();
        assert_eq!(
            z_bytes_from_shm_mut(
                &mut payload,
                (&mut alloc.buf as *mut z_owned_shm_mut_t).cast::<z_moved_shm_mut_t>(),
            ),
            Z_OK
        );
        payload
    }
}

/// `run` with a provider of the program's own.
fn with_a_provider(run: impl FnOnce(*const z_loaned_shm_provider_t)) {
    // SAFETY: the provider is a local the call overwrites, lent to `run` and dropped once.
    unsafe {
        let mut provider = z_owned_shm_provider_t::null_value();
        assert_eq!(z_shm_provider_default_new(&mut provider, 1 << 16), Z_OK);
        run(z_shm_provider_loan(&provider));
        z_shm_provider_drop(
            (&mut provider as *mut z_owned_shm_provider_t).cast::<z_moved_shm_provider_t>(),
        );
    }
}

/// A chunk put by one of two sessions that meet is handed to the other's subscriber as the chunk,
/// whichever way it was put; bytes put the same way are handed as bytes, the CONTROL. Turned red by
/// a way of putting that sends a chunk as its bytes, or a session that says of its peer it cannot
/// read one.
#[test]
fn a_chunk_crosses_two_sessions_as_a_chunk() {
    across(|world, putting, hearing| {
        let (subscriber, handed) = noting(hearing);
        with_a_provider(|provider| {
            for via in BOTH_PATHS {
                let sender = Sender::new(putting, via, ON);
                world.turns_to_rest();
                sender.put(CHUNK);
                // SAFETY: the provider's loan, live for the call.
                sender.hand(unsafe { chunk_of(provider) });
                world.turns_to_rest();
                assert_eq!(
                    std::mem::take(&mut *handed.lock().unwrap()),
                    [(CHUNK, false), (CHUNK, true)],
                    "{via:?}"
                );
                sender.end();
            }
        });
        undeclare_subscriber(subscriber);
    });
}

/// As [`a_chunk_crosses_two_sessions_as_a_chunk`], through an advanced publisher. Turned red by one
/// that reaches no descriptor (`CPlane::publish_shm`).
#[cfg(feature = "advanced")]
#[test]
fn a_chunk_put_through_an_advanced_publisher_crosses_as_a_chunk() {
    use crate::advanced::*;

    across(|world, putting, hearing| {
        let (subscriber, handed) = noting(hearing);
        // SAFETY: the options and the publisher are locals, the publisher undeclared once by move;
        // the session and the key stand for the call.
        let mut publisher = on_key(ON, |ke| unsafe {
            let mut options: ze_advanced_publisher_options_t = std::mem::zeroed();
            ze_advanced_publisher_options_default(&mut options);
            let mut publisher: ze_owned_advanced_publisher_t = std::mem::zeroed();
            assert_eq!(
                ze_declare_advanced_publisher(
                    z_session_loan(putting),
                    &mut publisher,
                    ke,
                    &mut options
                ),
                Z_OK
            );
            publisher
        });
        world.turns_to_rest();
        with_a_provider(|provider| {
            // SAFETY: the provider's loan, live for the call.
            for mut payload in [payload_of(CHUNK), unsafe { chunk_of(provider) }] {
                // SAFETY: the publisher is live; the payload is a local moved in.
                let put = unsafe {
                    ze_advanced_publisher_put(
                        ze_advanced_publisher_loan(&publisher),
                        (&mut payload as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>(),
                        std::ptr::null_mut(),
                    )
                };
                assert_eq!(put, Z_OK);
            }
            world.turns_to_rest();
            assert_eq!(*handed.lock().unwrap(), [(CHUNK, false), (CHUNK, true)]);
        });
        // SAFETY: the publisher declared above, moved in.
        let undeclared = unsafe {
            ze_undeclare_advanced_publisher(
                (&mut publisher as *mut ze_owned_advanced_publisher_t)
                    .cast::<ze_moved_advanced_publisher_t>(),
            )
        };
        assert_eq!(undeclared, Z_OK);
        undeclare_subscriber(subscriber);
    });
}

/// A session's own provider, waited for until it is ready, or what the session answers instead.
fn own_provider(
    session: &z_owned_session_t,
) -> Result<z_owned_shared_shm_provider_t, (ZResult, z_shm_provider_state)> {
    // SAFETY: the two are locals the call writes; the session is live.
    unsafe {
        let mut state: z_shm_provider_state = -1;
        let mut provider: z_owned_shared_shm_provider_t = std::mem::zeroed();
        match z_obtain_shm_provider(z_session_loan(session), true, &mut provider, &mut state) {
            Z_OK => {
                assert_eq!(state, Z_SHM_PROVIDER_STATE_READY);
                Ok(provider)
            }
            refused => Err((refused, state)),
        }
    }
}

/// A session has a provider of its own: what the program allocates of it crosses as a chunk, and so
/// does a put longer than the session's threshold, which it copies there; one under the threshold
/// goes as its bytes, the CONTROL. The provider is made on its first ask, and a put that finds it
/// being made goes as its bytes, as upstream's does: so it is asked for first. Turned red by a put
/// door that sends a large payload as its bytes (`crate::shm::promoted_put` reaching no provider),
/// or a session that hands out no provider.
#[test]
fn a_put_past_the_threshold_goes_as_a_chunk_of_the_sessions_own_provider() {
    across(|world, putting, hearing| {
        let mut own = own_provider(putting).expect("the session's own provider");
        let (subscriber, handed) = noting(hearing);
        let sender = Sender::new(putting, BOTH_PATHS[0], ON);
        world.turns_to_rest();
        sender.put(CHUNK);
        sender.put(LARGE);
        // SAFETY: the provider is live, lent for the call.
        sender.hand(unsafe {
            chunk_of(z_shared_shm_provider_loan_as(z_shared_shm_provider_loan(
                &own,
            )))
        });
        world.turns_to_rest();
        assert_eq!(
            *handed.lock().unwrap(),
            [(CHUNK, false), (LARGE, true), (CHUNK, true)]
        );
        sender.end();
        undeclare_subscriber(subscriber);
        // SAFETY: the provider the session handed out, dropped once by move.
        unsafe {
            z_shared_shm_provider_drop(
                (&mut own as *mut z_owned_shared_shm_provider_t)
                    .cast::<z_moved_shared_shm_provider_t>(),
            );
        }
    });
}

/// A session whose config turns shared memory off answers that it has no provider, and why. Turned
/// red by one that is given a provider whatever its config says.
#[test]
fn a_session_with_shared_memory_off_has_no_provider() {
    for &(which, gateway) in LISTENERS {
        let world = World::new();
        let mut entries = vec![
            ("mode", "\"peer\"".to_owned()),
            ("listen/endpoints", format!("[\"{}\"]", World::locator(0))),
            ("transport/shared_memory/enabled", "false".to_owned()),
        ];
        entries.extend(gateway.map(|stated| ("gateway", stated.to_owned())));
        let off = world.opened(&entries, which);
        assert_eq!(
            own_provider(&off).err(),
            Some((Z_EUNAVAILABLE, Z_SHM_PROVIDER_STATE_DISABLED)),
            "{which}"
        );
        world.end([off]);
        let world = World::new();
        let on = listens(&world, gateway);
        assert!(own_provider(&on).is_ok(), "CONTROL: {which}");
        world.end([on]);
    }
}

/// The protocol of a client of the program's own, which no segment of a test is of.
const FOREIGN: z_protocol_id_t = 77;

/// A storage of a [`FOREIGN`] client alone.
fn foreign_storage() -> z_owned_shm_client_storage_t {
    unsafe extern "C" fn attaches_none(
        _out: *mut z_shm_segment_t,
        _segment: z_segment_id_t,
        _context: *mut std::ffi::c_void,
    ) -> bool {
        false
    }
    unsafe extern "C" fn protocol(_context: *mut std::ffi::c_void) -> z_protocol_id_t {
        FOREIGN
    }
    // SAFETY: each handle is a local the call overwrites, the client and the list moved once; the
    // client's context is null, which neither callback reads.
    unsafe {
        let mut client: z_owned_shm_client_t = std::mem::zeroed();
        z_shm_client_new(
            &mut client,
            zc_threadsafe_context_t {
                context: zc_threadsafe_context_data_t {
                    ptr: std::ptr::null_mut(),
                },
                delete_fn: None,
            },
            zc_shm_client_callbacks_t {
                attach_fn: Some(attaches_none),
                id_fn: Some(protocol),
            },
        );
        let mut list: zc_owned_shm_client_list_t = std::mem::zeroed();
        zc_shm_client_list_new(&mut list);
        assert_eq!(
            zc_shm_client_list_add_client(
                zc_shm_client_list_loan_mut(&mut list),
                (&mut client as *mut z_owned_shm_client_t).cast::<z_moved_shm_client_t>(),
            ),
            Z_OK
        );
        let mut storage: z_owned_shm_client_storage_t = std::mem::zeroed();
        assert_eq!(
            z_shm_client_storage_new(&mut storage, zc_shm_client_list_loan(&list), false),
            Z_OK
        );
        zc_shm_client_list_drop(
            (&mut list as *mut zc_owned_shm_client_list_t).cast::<zc_moved_shm_client_list_t>(),
        );
        storage
    }
}

/// What the subscriber of a session opened over `storage` (`z_open_with_custom_shm_clients`) is
/// handed of a chunk another session puts.
fn handed_over(mut storage: z_owned_shm_client_storage_t) -> Vec<(usize, bool)> {
    let world = World::new();
    let at = format!("[\"{}\"]", World::locator(0));
    // SAFETY: the storage is live, lent to the open, which keeps a reference of its own, and
    // dropped once by move.
    let (code, peer) = unsafe {
        let opened = world.open_by(
            &[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", at.clone()),
            ],
            |session, config| {
                z_open_with_custom_shm_clients(session, config, z_shm_client_storage_loan(&storage))
            },
        );
        z_shm_client_storage_drop(
            (&mut storage as *mut z_owned_shm_client_storage_t)
                .cast::<z_moved_shm_client_storage_t>(),
        );
        opened
    };
    assert_eq!(code, Z_OK);
    let client = world.opened(
        &[("mode", "\"client\"".to_owned()), ("connect/endpoints", at)],
        "the client reaches the peer",
    );
    world.turns_to_rest();
    let (subscriber, handed) = noting(&peer);
    let sender = Sender::new(&client, BOTH_PATHS[0], ON);
    world.turns_to_rest();
    with_a_provider(|provider| {
        // SAFETY: the provider's loan, live for the call.
        sender.hand(unsafe { chunk_of(provider) });
        world.turns_to_rest();
    });
    sender.end();
    undeclare_subscriber(subscriber);
    world.end([client, peer]);
    std::mem::take(&mut *handed.lock().unwrap())
}

/// A session opened over the client storage the program gives it reads the other session's chunks by
/// the clients of that storage and no others: over the process's own storage a chunk of the POSIX
/// protocol is handed on as a chunk, and over one that has no client of that protocol as its bytes.
/// Turned red by a session that reads nothing of the storage it was opened over, or reads by the
/// process's whatever the program gave it.
#[test]
fn a_session_opened_over_the_programs_storage_reads_chunks_through_it() {
    // SAFETY: the storage is a local the call overwrites.
    let of_the_process = unsafe {
        let mut storage: z_owned_shm_client_storage_t = std::mem::zeroed();
        z_ref_shm_client_storage_global(&mut storage);
        storage
    };
    assert_eq!(handed_over(of_the_process), [(CHUNK, true)]);
    assert_eq!(handed_over(foreign_storage()), [(CHUNK, false)]);
}
