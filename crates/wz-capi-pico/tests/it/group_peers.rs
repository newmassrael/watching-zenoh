// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A zenoh-pico peer of a group, as the files that hand a session its Join read it: the Join it
//! sends and the members the session then lists. Loaded once here, beside `program_transports`,
//! for the files that take it, so no file reaches into another file's items and a file is free to
//! change the form it builds in.

use std::ffi::c_void;
use std::sync::Mutex;

use wz_capi_pico::{z_owned_session_t, z_session_loan, Z_OK};

/// zenoh-pico's Join of a peer of `zid` built with `batch` as its `BATCH_MULTICAST_SIZE`, `sn_res` as
/// the code of its `Z_SN_RESOLUTION` and its other switches at their defaults, byte for byte as it
/// writes one (`vendor/zenoh-pico/src/protocol/definitions/transport.c` @
/// `_z_transport_message_t _z_t_msg_make_join(`, `vendor/zenoh-pico/src/protocol/codec/transport.c` @
/// `z_result_t _z_join_encode(`): the S flag, and the resolutions and the batch after the zid, only
/// when the batch is not the protocol's 8192 or the resolution not its 2; its 10 s lease in whole
/// seconds (T); both next sequence numbers 0; and the patch level its fragmentation states, the one
/// extension (Z).
pub(crate) fn pico_join(zid: [u8; 16], batch: u16, sn_res: u8) -> Vec<u8> {
    let stated = batch != 8192 || sn_res != 0x02;
    let s_flag = if stated { 0x40 } else { 0x00 };
    // mid 0x07 with T, S and Z; the protocol version; a peer whose zid is 16 bytes
    let mut join = vec![0x07 | 0x20 | s_flag | 0x80, 0x09, 0xf1];
    join.extend_from_slice(&zid);
    if stated {
        // the SN resolution, the request id resolution 2 above it; the batch, little endian
        join.push((sn_res & 0x03) | (0x02 << 2));
        join.extend_from_slice(&batch.to_le_bytes());
    }
    // the lease, 10 s; next reliable SN; next best-effort SN; the patch extension, level 1
    join.extend_from_slice(&[0x0a, 0x00, 0x00, 0x27, 0x01]);
    join
}

unsafe extern "C" fn on_member(id: *const wz_capi_pico::zid::z_id_t, context: *mut c_void) {
    let members = &*(context as *const Mutex<Vec<Vec<u8>>>);
    members.lock().unwrap().push((*id).id.to_vec());
}

/// The zids of the peers `session` knows, as `z_info_peers_zid` lists them.
pub(crate) unsafe fn members(session: &z_owned_session_t) -> Vec<Vec<u8>> {
    use wz_capi_pico::zid::{z_closure_zid, z_closure_zid_move, z_info_peers_zid};
    let found = Mutex::new(Vec::new());
    let mut closure = std::mem::zeroed();
    assert_eq!(
        z_closure_zid(
            &mut closure,
            Some(on_member),
            None,
            &found as *const Mutex<Vec<Vec<u8>>> as *mut c_void,
        ),
        Z_OK
    );
    assert_eq!(
        z_info_peers_zid(z_session_loan(session), z_closure_zid_move(&mut closure)),
        Z_OK
    );
    found.into_inner().unwrap()
}
