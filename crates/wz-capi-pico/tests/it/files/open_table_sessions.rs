// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//
//! A session opened from a table (`zext_open_from`) beside one `z_open` opens of the config the table
//! was made of: what each sends to the listener it dials is the same, byte for byte.
//!
//! The sessions are of the simulated world (`crate::world`) over streams of the program's transport
//! (`crate::streams`), on the program's time, and draw their random bytes from a source of the
//! program's that counts. So nothing a session sends differs between two runs but for what it was opened
//! with.

#![cfg(feature = "link-tcp")]
#![cfg(all(
    feature = "open-table-tool",
    feature = "peer",
    feature = "app-transport",
    feature = "time-base",
    feature = "entropy-source",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

use std::ffi::{c_void, CStr};
use std::sync::atomic::{AtomicU64, Ordering};

use wz_capi_pico::config_policy::zext_config_apply_document;
use wz_capi_pico::drive_mode::{zext_config_set_drive, ZEXT_DRIVE_APPLICATION};
use wz_capi_pico::entropy::{
    zext_config_set_entropy, zext_entropy_drop, zext_entropy_loan, zext_entropy_move,
    zext_entropy_new_in, zext_entropy_storage_size, zext_entropy_t, zext_owned_entropy_t,
};
use wz_capi_pico::open_table::door::{
    zext_open_device_t, zext_open_from, zext_open_table_from_config, zext_open_table_t,
};
use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_config_default, z_config_drop, z_config_loan,
    z_config_loan_mut, z_owned_bytes_t, z_owned_config_t, z_owned_slice_t, z_put, z_session_loan,
    z_slice_data, z_slice_drop, z_slice_len, z_slice_loan, z_slice_move, z_view_keyexpr_from_str,
    z_view_keyexpr_loan, z_view_keyexpr_t, ZResult, Z_OK,
};
use wz_host_test_support::program_storage::ProgramStorage;

use crate::streams::Streams;
use crate::world::World;

/// A width of sequence numbers that is not the default, which the InitSyn states: what the document
/// says is seen on the wire.
const STATED: &CStr = cr#"{ mode: "client", connect: { endpoints: ["tcp/192.0.2.1:7447"] },
    zext: { policies: { "sn-resolution": "bits-16" } } }"#;
/// The same but for the width.
const UNSAID: &CStr = cr#"{ mode: "client", connect: { endpoints: ["tcp/192.0.2.1:7447"] } }"#;

/// Bytes no two draws of one source share, the same in every run.
unsafe extern "C" fn counted_fill(context: *mut c_void, buf: *mut u8, len: usize) -> ZResult {
    // SAFETY: the count the source was made over, leaked, and the bytes the session asks for.
    let (drawn, bytes) = unsafe {
        let drawn = &*context.cast_const().cast::<AtomicU64>();
        (
            drawn.fetch_add(1, Ordering::SeqCst) + 1,
            std::slice::from_raw_parts_mut(buf, len),
        )
    };
    for (at, byte) in bytes.iter_mut().enumerate() {
        let mixed = (drawn << 8 | at as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        *byte = (mixed >> 56) as u8;
    }
    Z_OK
}

/// A source of [`counted_fill`], from which the sessions of one world draw.
struct Counted(zext_owned_entropy_t);

impl Counted {
    fn new() -> Self {
        let calls = zext_entropy_t {
            struct_size: core::mem::size_of::<zext_entropy_t>(),
            context: std::ptr::from_mut(Box::leak(Box::new(AtomicU64::new(0)))).cast(),
            fill: Some(counted_fill),
            drop: None,
        };
        // SAFETY: a storage nothing else is given and a zeroed owned source are ones the door writes; the calls are
        // copied.
        unsafe {
            let storage = ProgramStorage::leaked(zext_entropy_storage_size);
            let mut entropy: zext_owned_entropy_t = std::mem::zeroed();
            let made = zext_entropy_new_in(&mut entropy, storage.at(), storage.bytes(), &calls);
            assert_eq!(made, Z_OK);
            Self(entropy)
        }
    }

    /// The session opened from `config` draws from this source.
    fn rule(&self, config: &mut z_owned_config_t) {
        // SAFETY: a live config and this source, live.
        let ruled = unsafe {
            zext_config_set_entropy(z_config_loan_mut(config), zext_entropy_loan(&self.0))
        };
        assert_eq!(ruled, Z_OK);
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        // SAFETY: this source's own reference, let go of once.
        unsafe { zext_entropy_drop(zext_entropy_move(&mut self.0)) };
    }
}

/// The config `document` states, of a session the program drives.
fn stated(document: &CStr) -> z_owned_config_t {
    // SAFETY: the config is made here; the document is a C string.
    unsafe {
        let mut config: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut config), Z_OK);
        let loaned = z_config_loan_mut(&mut config);
        assert_eq!(zext_config_apply_document(loaned, document.as_ptr()), Z_OK);
        assert_eq!(zext_config_set_drive(loaned, ZEXT_DRIVE_APPLICATION), Z_OK);
        config
    }
}

/// The table `config` makes, at a multiple of 4 as a program lays one out.
fn table_of(config: &z_owned_config_t) -> Vec<u32> {
    // SAFETY: a live config, and a slice of this frame, which the door writes.
    unsafe {
        let mut slice: z_owned_slice_t = std::mem::zeroed();
        assert_eq!(
            zext_open_table_from_config(&mut slice, z_config_loan(config), 0),
            Z_OK
        );
        let loaned = z_slice_loan(&slice);
        let bytes = std::slice::from_raw_parts(z_slice_data(loaned), z_slice_len(loaned));
        let words = bytes.as_chunks().0.iter().copied().map(u32::from_ne_bytes);
        let table = words.collect();
        z_slice_drop(z_slice_move(&mut slice));
        table
    }
}

/// The door a session is opened by.
#[derive(Clone, Copy)]
enum Door {
    /// `z_open`, of the config.
    Config,
    /// `zext_open_from`, of the table the config makes.
    Table,
}

/// What a session opened from `document` by `door` sends, send by send, from its InitSyn to the close
/// behind the value it puts.
fn sent(document: &CStr, door: Door) -> Vec<Vec<u8>> {
    let (world, streams, entropy) = (World::new(), Streams::new(), Counted::new());
    let mut listening = stated(c"{ mode: \"peer\" }");
    entropy.rule(&mut listening);
    // SAFETY: a live config, which the open consumes.
    let listener = unsafe { streams.open_listening(&world, &mut listening) };

    let session = streams.next_session();
    streams.record_next();
    let mut config = stated(document);
    let dialler = match door {
        Door::Config => {
            entropy.rule(&mut config);
            // SAFETY: a live config, which the open consumes.
            unsafe {
                streams.carry(&mut config);
                world.open(&mut config)
            }
        }
        Door::Table => {
            let table = table_of(&config);
            // SAFETY: a live config, which is let go of before the open: the table alone states what
            // it said, and the device brings the rest, each of it live for the call.
            unsafe {
                streams.carry(&mut config);
                let mut device: zext_open_device_t = std::mem::zeroed();
                device.struct_size = std::mem::size_of::<zext_open_device_t>();
                device.transport = streams.loan(session).cast();
                device.time_base = world.time_base().cast();
                device.entropy = zext_entropy_loan(&entropy.0).cast();
                world.open_through(&mut config, |session, moved| {
                    z_config_drop(moved);
                    zext_open_from(
                        session,
                        table.as_ptr().cast::<zext_open_table_t>(),
                        std::mem::size_of_val(&*table),
                        &device,
                        std::ptr::null(),
                        std::ptr::null(),
                    )
                })
            }
        }
    }
    .expect("the dialler opens");
    world.until("both to hold their link", || {
        world.faces_up(&dialler) == 1 && world.faces_up(&listener) == 1
    });
    // SAFETY: a live session, a key and a payload of this frame, the payload moved once.
    unsafe {
        let mut key: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut key, c"lab/table".as_ptr()),
            Z_OK
        );
        let mut payload: z_owned_bytes_t = std::mem::zeroed();
        assert_eq!(z_bytes_copy_from_str(&mut payload, c"value".as_ptr()), Z_OK);
        let put = z_put(
            z_session_loan(&*dialler),
            z_view_keyexpr_loan(&key),
            z_bytes_move(&mut payload),
            std::ptr::null(),
        );
        assert_eq!(put, Z_OK);
    }
    world.settle();
    world.close(dialler);
    world.close(listener);
    streams.sent_by(session)
}

/// One document opened by both doors: the sessions send the same bytes. The CONTROL is a document that
/// states one setting less, whose session sends others. Turned red by a statement the table drops or a
/// door of a table that opens its session by a body of its own.
#[test]
fn a_session_of_a_table_sends_what_one_of_its_config_sends() {
    let _program = crate::programs::admit();
    let config = sent(STATED, Door::Config);
    assert!(
        config.len() >= 3,
        "a handshake and what follows it: {config:?}"
    );
    assert_ne!(sent(UNSAID, Door::Config), config, "CONTROL");
    assert_eq!(sent(STATED, Door::Table), config);
    assert_eq!(sent(UNSAID, Door::Table), sent(UNSAID, Door::Config));
}
