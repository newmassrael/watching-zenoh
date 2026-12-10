// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The report of `zext_session_step`, sized by the program and written no further than its
//! `struct_size`, on a session of the simulated world (`crate::world`) that listens on a stream
//! of the program's transport (`crate::streams`): no socket, no clock and no thread but the
//! test's.

// The session is driven by the program on its own time over the program's transport.
#![cfg(all(
    feature = "session-step",
    feature = "peer",
    feature = "multi-thread",
    feature = "app-transport",
    feature = "time-base",
    feature = "config-drive"
))]

use wz_capi_pico::result::Z_EINVAL;
use wz_capi_pico::session_step::{zext_session_step, zext_session_step_report_t};
use wz_capi_pico::{z_config_default, z_owned_config_t, z_session_loan, Z_OK};

use crate::streams::Streams;
use crate::world::World;

/// The report of a step, through the exported door as a C program calls it on a session it
/// drives: a `struct_size` a byte short of the struct is refused with nothing
/// written, a struct a later header made longer is written up to this library's struct alone and
/// told so in `struct_size`, a struct of this library's size is written whole, and a null one
/// is refused. Turned red by a door that writes past the library's struct, one that writes a
/// short struct, or one that leaves `struct_size` as the program set it.
#[test]
fn a_step_report_is_written_no_further_than_its_struct_size() {
    let _program = crate::programs::admit();
    /// The report as a later header lays it out: one field past this library's.
    #[repr(C)]
    struct Later {
        report: zext_session_step_report_t,
        added: u64,
    }
    const OWN: usize = std::mem::size_of::<zext_session_step_report_t>();

    let world = World::new();
    let streams = Streams::new();
    // SAFETY: each call is handed what the C API asks of it, as a C program hands it.
    unsafe {
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        let session = streams.open_listening(&world, &mut cfg);
        let loaned = z_session_loan(&*session);

        let mut short = [0xA5_u8; OWN];
        short[..std::mem::size_of::<usize>()].copy_from_slice(&(OWN - 1).to_ne_bytes());
        let before = short;
        assert_eq!(
            zext_session_step(loaned, 0, short.as_mut_ptr().cast()),
            Z_EINVAL
        );
        assert_eq!(short, before, "a short report is left as it was");

        let mut later = Later {
            report: zext_session_step_report_t {
                struct_size: std::mem::size_of::<Later>(),
                next_due_ms: 7,
                ..Default::default()
            },
            added: 0xA5A5_A5A5,
        };
        assert_eq!(
            zext_session_step(loaned, 0, std::ptr::addr_of_mut!(later).cast()),
            Z_OK
        );
        assert_eq!(later.report.struct_size, OWN, "the bytes the library wrote");
        assert_eq!(
            later.added, 0xA5A5_A5A5,
            "past the library's struct is the program's"
        );
        assert_eq!(
            later.report.faces_up, 0,
            "a listener with no peer has no link up"
        );
        assert_eq!(later.report.reserved, 0);

        let mut own = zext_session_step_report_t {
            next_due_ms: 7,
            faces_up: 9,
            ..Default::default()
        };
        assert_eq!(zext_session_step(loaned, 0, &mut own), Z_OK);
        assert_eq!((own.struct_size, own.faces_up), (OWN, 0), "written whole");
        assert_eq!(
            zext_session_step(loaned, 0, std::ptr::null_mut()),
            Z_OK,
            "a NULL report asks for none"
        );

        world.close(session);
    }
}
