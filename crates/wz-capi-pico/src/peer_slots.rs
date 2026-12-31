// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The table of a config that gives a node, by its zid, a slot of its own besides the slot of the
//! port or the dial its link came through (`zext_config_set_peer_slots`), wz's own and declared in
//! `zext.h`: a set of links naming that slot reaches that node's face alone, so an entity, a get
//! or a put is limited to chosen peers by the `links` member each declaring door already takes.
//!
//! The rows stay the program's, as `zext_config_set_link_sets` keeps its sets: the config keeps
//! the pointer and the count, and every session opened from it hands them to its engine at its
//! open, which reads them as each face comes up, so a table of any size costs no copy, no heap and
//! no limit. Each row is judged when the door is handed it, and the open judges the table against
//! the slots the session numbers its own links by (`OpenError::PeerSlots`).

use wz_session_core::link_restriction::{judge_peer_slots, PeerSlotError, PeerSlotRow};

use crate::abi::z_loaned_config_t;
use crate::config::{stating, ConfigState};
use crate::result::{ZResult, ZEXT_ERR_UNSUPPORTED, Z_EINVAL, Z_ERR_NULL};

/// One row of a config's table of peers: the node's zid, its first `zid_len` bytes (1 to 16, not
/// all zero), the slot its faces are given (below 64) and six reserved bytes, zero.
#[allow(non_camel_case_types)]
pub type zext_peer_slot_row_t = PeerSlotRow;

// The layout `zext.h` declares, the same on every target.
const _: () = {
    assert!(core::mem::offset_of!(zext_peer_slot_row_t, zid_len) == 16);
    assert!(core::mem::offset_of!(zext_peer_slot_row_t, slot) == 17);
    assert!(core::mem::size_of::<zext_peer_slot_row_t>() == 24);
    assert!(core::mem::align_of::<zext_peer_slot_row_t>() == 1);
};

/// The code a table judged on its own is refused with: a reserved byte set is a member this library
/// does not have, and every other fault a row or two rows can have the program's value.
fn code(refused: PeerSlotError) -> ZResult {
    match refused {
        PeerSlotError::Zid
        | PeerSlotError::SlotOutOfRange(_)
        | PeerSlotError::ZidTwice
        | PeerSlotError::SlotTaken(_) => Z_EINVAL,
        PeerSlotError::Reserved => ZEXT_ERR_UNSUPPORTED,
    }
}

/// `rows` as a config keeps them, judged as one table. The slots the session takes are judged at the
/// open, which knows its ports and groups.
pub(crate) fn admitted(rows: &'static [PeerSlotRow]) -> Result<&'static [PeerSlotRow], ZResult> {
    judge_peer_slots(rows, |_| false).map_err(code)?;
    Ok(rows)
}

/// Hand `config` the table of `count` rows `rows` points to: a face of a session opened from the
/// config whose handshake names a node a row names is given that row's slot besides its own, so a
/// set naming the slot reaches that node alone. The rows are borrowed, not copied: they stay
/// readable and unchanged while the config or a session opened from it stands. A count of 0 takes
/// the table back; a second call replaces the first.
///
/// `Z_OK`; `Z_ERR_NULL` for a NULL config or a NULL array with rows; `Z_EINVAL` for a row whose zid
/// has no byte, more than 16 or only zero bytes, or whose slot is 64 or past, and for two rows
/// naming one node; `ZEXT_ERR_UNSUPPORTED` for a reserved byte set. A refused call leaves the config as it was. `z_open`
/// refuses a config with rows whose session resolves `entity-link-restriction` off, and rows that
/// give a node a slot the session numbers a link of its own by (the dial role's 0, a port's, a
/// group's), with `Z_ERR_CONFIG_INVALID_VALUE`.
///
/// # Safety
/// `config` must be null or a live loaned config; with a `count` above 0, `rows` must be null or
/// point to `count` readable rows, which stay readable and unchanged while the config or a session
/// opened from it stands.
#[no_mangle]
pub unsafe extern "C" fn zext_config_set_peer_slots(
    config: *mut z_loaned_config_t,
    rows: *const zext_peer_slot_row_t,
    count: usize,
) -> ZResult {
    let change = |state: &mut ConfigState| {
        if count == 0 {
            state.peer_slots = &[];
            return Ok(());
        }
        if rows.is_null() {
            return Err(Z_ERR_NULL);
        }
        // SAFETY: the caller's: `count` readable rows that stay readable and unchanged while the
        // config or a session opened from it stands, which is what the config keeps them for.
        let lent: &'static [PeerSlotRow] = unsafe { core::slice::from_raw_parts(rows, count) };
        state.peer_slots = admitted(lent)?;
        Ok(())
    };
    // SAFETY: the caller's: `config` is null or a live loaned config.
    unsafe { stating(config, change) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::result::Z_OK;

    /// `state` as the loaned config the door is handed.
    fn loaned(state: &mut ConfigState) -> z_loaned_config_t {
        z_loaned_config_t {
            handle: state as *mut ConfigState as *mut core::ffi::c_void,
            _pad: [core::ptr::null_mut(); 3],
        }
    }

    /// The row that gives the node of the four bytes `byte` the slot `slot`.
    fn row(byte: u8, slot: u8) -> zext_peer_slot_row_t {
        let mut row = zext_peer_slot_row_t {
            zid_len: 4,
            slot,
            ..zext_peer_slot_row_t::default()
        };
        row.zid[..4].copy_from_slice(&[byte; 4]);
        row
    }

    /// The door keeps the rows it is handed, a count of 0 takes them back, and each refusal keeps
    /// the table the config held. Turned red by a door that judges no row, keeps a refused table,
    /// or clears none for a count of 0.
    #[test]
    fn the_door_keeps_judged_rows_and_refuses_each_fault_by_its_code() {
        let mut state = ConfigState::default();
        let good = [row(0xc1, 5), row(0xc2, 5)];
        let mut config = loaned(&mut state);
        // SAFETY: every pointer is to a live value of this frame.
        assert_eq!(
            unsafe { zext_config_set_peer_slots(&mut config, good.as_ptr(), good.len()) },
            Z_OK
        );
        assert_eq!(state.peer_slots, &good[..]);
        let kept = state.peer_slots;
        let mut no_zid = row(0xc1, 5);
        no_zid.zid_len = 0;
        let mut long_zid = row(0xc1, 5);
        long_zid.zid_len = 17;
        let mut reserved = row(0xc1, 5);
        reserved.reserved[0] = 1;
        let refusals: [([zext_peer_slot_row_t; 2], ZResult); 5] = [
            ([row(0xc3, 6), no_zid], Z_EINVAL),
            ([row(0xc3, 6), long_zid], Z_EINVAL),
            ([row(0xc3, 6), row(0xc4, 64)], Z_EINVAL),
            ([row(0xc3, 6), reserved], ZEXT_ERR_UNSUPPORTED),
            ([row(0xc3, 6), row(0xc3, 7)], Z_EINVAL),
        ];
        for (rows, refused) in refusals {
            let mut config = loaned(&mut state);
            // SAFETY: as above.
            assert_eq!(
                unsafe { zext_config_set_peer_slots(&mut config, rows.as_ptr(), rows.len()) },
                refused
            );
            assert_eq!(state.peer_slots, kept, "a refused call keeps the table");
        }
        let mut config = loaned(&mut state);
        // SAFETY: a null array with rows is refused before anything is read.
        assert_eq!(
            unsafe { zext_config_set_peer_slots(&mut config, core::ptr::null(), 1) },
            Z_ERR_NULL
        );
        // SAFETY: a null config is refused before anything is read.
        assert_eq!(
            unsafe { zext_config_set_peer_slots(core::ptr::null_mut(), good.as_ptr(), 2) },
            Z_ERR_NULL
        );
        assert_eq!(state.peer_slots, kept);
        let mut config = loaned(&mut state);
        // SAFETY: as above.
        assert_eq!(
            unsafe { zext_config_set_peer_slots(&mut config, core::ptr::null(), 0) },
            Z_OK
        );
        assert!(
            state.peer_slots.is_empty(),
            "a count of 0 takes the table back"
        );
    }

    /// Sessions of the cooperative engine opened from a config that holds a table of peers.
    #[cfg(all(
        feature = "peer",
        feature = "config-policy",
        feature = "config-limits",
        feature = "app-transport",
        feature = "session-step",
        feature = "config-drive",
        feature = "multi-thread",
        feature = "connectivity",
        feature = "time-base"
    ))]
    mod sessions {
        use super::*;
        use crate::link_sets::tests::sessions::{state, World};
        use crate::result::Z_ERR_CONFIG_INVALID_VALUE;

        /// Have the next session `world` opens state the session tests' config, its
        /// `entity-link-restriction` `value`, handed `rows`.
        ///
        /// # Safety
        /// `rows` outlives every session opened from the config.
        unsafe fn configure_with(
            world: &World,
            value: &'static core::ffi::CStr,
            rows: &[zext_peer_slot_row_t],
        ) {
            let (at, len) = (rows.as_ptr() as usize, rows.len());
            world.configure_next_open(move |config| {
                // SAFETY: the config of the world's next open, loaned mutably; the rows the
                // caller lends.
                unsafe {
                    state(config, value);
                    assert_eq!(
                        zext_config_set_peer_slots(config, at as *const zext_peer_slot_row_t, len),
                        Z_OK
                    );
                }
            });
        }

        /// An open refuses a table that gives a node a slot the session numbers a link of its own
        /// by, and a table on a session whose `entity-link-restriction` is off, each with
        /// `Z_ERR_CONFIG_INVALID_VALUE`: a listening session's port's slot, and a dialling
        /// session's dial's. A slot the session numbers none of its links by opens, at either end
        /// of the dials: the first dial's on a session that dials nothing, the second's on one that
        /// dials one, and a slot past the port, which is the CONTROL. Turned red by an open that
        /// hands the engine no table, reads the policy for none, or judges a slot by the range of
        /// its kind rather than by the links the session numbers.
        #[test]
        fn an_open_refuses_a_table_its_session_cannot_honour() {
            static PORT: [zext_peer_slot_row_t; 1] = [const_row(
                0xc1,
                wz_session_core::link_restriction::LISTENER_SLOTS.start,
            )];
            static DIAL: [zext_peer_slot_row_t; 1] = [const_row(0xc1, 0)];
            static SECOND_DIAL: [zext_peer_slot_row_t; 1] = [const_row(0xc1, 1)];
            static FREE: [zext_peer_slot_row_t; 1] = [const_row(0xc1, 9)];
            // SAFETY: the rows are statics; the world's place, config and options, handed on
            // whole.
            unsafe {
                for (value, rows) in [(c"on", &PORT), (c"off", &FREE)] {
                    let world = World::new();
                    configure_with(&world, value, rows);
                    assert_eq!(
                        world.try_listening().err(),
                        Some(Z_ERR_CONFIG_INVALID_VALUE),
                        "slot {} under {value:?}",
                        rows[0].slot
                    );
                    world.end([]);
                }
                for rows in [&FREE, &DIAL] {
                    let world = World::new();
                    configure_with(&world, c"on", rows);
                    let session = world.listening();
                    world.end([session]);
                }
                let world = World::new();
                let listening = world.listening();
                configure_with(&world, c"on", &DIAL);
                let refused = world.try_dialling_by(|session, config, options| {
                    crate::session::z_open(session, config, options)
                });
                assert_eq!(
                    refused.err(),
                    Some(Z_ERR_CONFIG_INVALID_VALUE),
                    "the dial's slot"
                );
                configure_with(&world, c"on", &SECOND_DIAL);
                let dialling = world.dialling();
                world.end([dialling, listening]);
            }
        }

        /// [`row`], for a static.
        const fn const_row(byte: u8, slot: u8) -> zext_peer_slot_row_t {
            zext_peer_slot_row_t {
                zid: [byte, byte, byte, byte, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
                zid_len: 4,
                slot,
                reserved: [0; 6],
            }
        }
    }
}
