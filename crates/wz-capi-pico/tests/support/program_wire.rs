// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Readers of what a session of the simulated world sent (`program_streams.rs`), and the handshake
//! of one that dials a listener there. Written by hand from zenoh's layouts, so that what is
//! compared is the wire's bytes and not a decoder's reading of them.
//!
//! A stream batch is its two-byte little-endian length and its bytes. An INIT is a header
//! `|Z|S|A| INIT`, the version, a byte whose high nibble is the zid's length less one, the zid and,
//! when `S` is set, the resolutions (`|x|x|x|x|RID|FSN|`) and the batch size in two little-endian
//! bytes. An OPEN is a header `|Z|T|A| OPEN`, the lease, in seconds where `T` is set, and the initial
//! sequence number, each a zint. A FRAME's or a FRAGMENT's sequence number follows its header. A
//! JOIN is laid as an INIT up to the batch size, then the lease and the next sequence numbers,
//! reliable and best effort.
#![allow(dead_code)]

/// zenoh's transport message ids, the low five bits of a header.
pub(crate) const MID_INIT: u8 = 0x01;
pub(crate) const MID_OPEN: u8 = 0x02;
pub(crate) const MID_CLOSE: u8 = 0x03;
pub(crate) const MID_KEEP_ALIVE: u8 = 0x04;
pub(crate) const MID_FRAME: u8 = 0x05;
pub(crate) const MID_FRAGMENT: u8 = 0x06;
pub(crate) const MID_JOIN: u8 = 0x07;
/// The bits of a header that name its message.
pub(crate) const MID: u8 = 0x1F;
/// An INIT's or an OPEN's `A` flag: the answer, not the opening message.
pub(crate) const FLAG_ACK: u8 = 0x20;
/// An INIT's or a JOIN's `S` flag: the resolutions and the batch size follow the zid.
pub(crate) const FLAG_SIZE: u8 = 0x40;
/// An OPEN's `T` flag: the lease is in seconds.
const FLAG_OPEN_SECONDS: u8 = 0x40;
/// A JOIN's `T` flag: the lease is in seconds.
const FLAG_JOIN_SECONDS: u8 = 0x20;
/// A FRAME's or a FRAGMENT's `R` flag: the reliable channel.
const FLAG_RELIABLE: u8 = 0x20;
/// The resolutions an INIT or a JOIN without `S` stands for: 32 bits for both.
const PROTOCOL_DEFAULT_RESOLUTIONS: u8 = 0x0A;
/// The batch an INIT or a JOIN without `S` stands for.
const PROTOCOL_DEFAULT_BATCH: u16 = u16::MAX;

/// The zint at `at`, which is moved past it.
pub(crate) fn zint(bytes: &[u8], at: &mut usize) -> u64 {
    let mut value = 0u64;
    for shift in (0..64).step_by(7) {
        let byte = bytes[*at];
        *at += 1;
        value |= u64::from(byte & 0x7F) << shift;
        if byte & 0x80 == 0 {
            break;
        }
    }
    value
}

/// The whole batches of a stream, each without its length.
pub(crate) fn batches(stream: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut at = 0;
    while at + 2 <= stream.len() {
        let len = usize::from(u16::from_le_bytes([stream[at], stream[at + 1]]));
        if at + 2 + len > stream.len() {
            break;
        }
        out.push(&stream[at + 2..at + 2 + len]);
        at += 2 + len;
    }
    out
}

/// `batch` as a stream carries it, its length first.
pub(crate) fn on_a_stream(batch: &[u8]) -> Vec<u8> {
    let len = u16::try_from(batch.len()).expect("a batch a stream carries");
    let mut out = len.to_le_bytes().to_vec();
    out.extend_from_slice(batch);
    out
}

/// Append `value` to `out` as a zint.
pub(crate) fn put_zint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push((value & 0x7F) as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

/// The place past an INIT's or a JOIN's zid.
pub(crate) fn past_zid(message: &[u8]) -> usize {
    3 + usize::from(message[2] >> 4) + 1
}

/// The resolutions an INIT or a JOIN states.
pub(crate) fn resolutions(message: &[u8]) -> u8 {
    if message[0] & FLAG_SIZE == 0 {
        return PROTOCOL_DEFAULT_RESOLUTIONS;
    }
    message[past_zid(message)]
}

/// The code an INIT states for the build's `sn-resolution`, looked up by the width's id and not by
/// `wire_code`, so the table that maps a width to its code is held by the wire too.
pub(crate) fn session_width_code() -> u8 {
    let stated = wz_session_core::policy::SessionPolicy::from_build().sn_resolution();
    match stated.id() {
        "bits-8" => 0x00,
        "bits-16" => 0x01,
        "bits-32" => 0x02,
        "bits-64" => 0x03,
        other => panic!("a width the declaration does not state: {other}"),
    }
}

/// The batch an INIT or a JOIN states.
pub(crate) fn batch_size(message: &[u8]) -> u16 {
    if message[0] & FLAG_SIZE == 0 {
        return PROTOCOL_DEFAULT_BATCH;
    }
    let at = past_zid(message) + 1;
    u16::from_le_bytes([message[at], message[at + 1]])
}

/// The lease an OPEN advertises, in milliseconds, and the initial sequence number it announces.
fn open_numbers(message: &[u8]) -> (u64, u64) {
    assert_eq!(message[0] & MID, MID_OPEN, "an OPEN: {message:02x?}");
    let mut at = 1;
    let lease = zint(message, &mut at);
    let lease_ms = if message[0] & FLAG_OPEN_SECONDS != 0 {
        lease * 1_000
    } else {
        lease
    };
    (lease_ms, zint(message, &mut at))
}

/// The lease an OPEN advertises, in milliseconds.
pub(crate) fn open_lease_ms(message: &[u8]) -> u64 {
    open_numbers(message).0
}

/// The initial sequence number an OPEN announces.
pub(crate) fn open_initial_sn(message: &[u8]) -> u64 {
    open_numbers(message).1
}

/// The batches of a stream that carry a keep-alive alone.
pub(crate) fn keep_alives(stream: &[u8]) -> usize {
    batches(stream)
        .iter()
        .filter(|batch| batch.len() == 1 && batch[0] & MID == MID_KEEP_ALIVE)
        .count()
}

/// The sequence number of the frame a batch carries, and whether it is reliable, past any
/// keep-alive before it; `None` for a batch that carries no frame.
pub(crate) fn frame_sn(batch: &[u8]) -> Option<(u64, bool)> {
    let mut at = 0;
    while at < batch.len() {
        let header = batch[at];
        match header & MID {
            MID_KEEP_ALIVE if header & 0x80 == 0 => at += 1,
            MID_FRAME | MID_FRAGMENT => {
                let mut sn_at = at + 1;
                return Some((zint(batch, &mut sn_at), header & FLAG_RELIABLE != 0));
            }
            _ => return None,
        }
    }
    None
}

/// The JOINs among a group's datagrams.
pub(crate) fn joins(datagrams: &[Vec<u8>]) -> Vec<&Vec<u8>> {
    datagrams
        .iter()
        .filter(|datagram| datagram.first().is_some_and(|h| h & MID == MID_JOIN))
        .collect()
}

/// The lease a JOIN advertises, in milliseconds, and the next sequence numbers it states,
/// reliable and best effort.
pub(crate) fn join_numbers(join: &[u8]) -> (u64, u64, u64) {
    let mut at = past_zid(join) + if join[0] & FLAG_SIZE != 0 { 3 } else { 0 };
    let lease = zint(join, &mut at);
    let lease_ms = if join[0] & FLAG_JOIN_SECONDS != 0 {
        lease * 1_000
    } else {
        lease
    };
    let reliable = zint(join, &mut at);
    (lease_ms, reliable, zint(join, &mut at))
}

/// What one end of a link sent as it was established.
pub(crate) struct Handshake {
    /// Its INIT.
    pub(crate) init: Vec<u8>,
    /// Its OPEN.
    pub(crate) open: Vec<u8>,
    /// The sequence number of its first reliable frame, once it sent one.
    pub(crate) first_frame_sn: Option<u64>,
}

impl Handshake {
    /// The handshake at the start of `stream`, what one end sent, once it is whole.
    pub(crate) fn read(stream: &[u8]) -> Option<Self> {
        let batches = batches(stream);
        let [init, open, after @ ..] = batches.as_slice() else {
            return None;
        };
        assert_eq!(init[0] & MID, MID_INIT, "an INIT first: {init:02x?}");
        assert_eq!(open[0] & MID, MID_OPEN, "then an OPEN: {open:02x?}");
        let mut frames = after.iter().filter_map(|batch| frame_sn(batch));
        Some(Self {
            init: init.to_vec(),
            open: open.to_vec(),
            first_frame_sn: frames.find(|(_, reliable)| *reliable).map(|(sn, _)| sn),
        })
    }
}

/// What a session of the simulated world whose config `state` writes sends as it dials a listener:
/// its InitSyn and its OpenSyn.
#[cfg(all(feature = "link-tcp", feature = "peer"))]
pub(crate) fn dialled(state: impl FnOnce(&mut wz_capi_pico::z_owned_config_t)) -> Handshake {
    use wz_capi_pico::{
        z_config_default, z_config_loan_mut, z_owned_config_t, zp_config_insert, Z_CONFIG_MODE_KEY,
        Z_OK,
    };

    let world = crate::world::World::new();
    let streams = crate::streams::Streams::new();
    let default = || {
        // SAFETY: a zeroed owned config is the gravestone, which the door overwrites.
        unsafe {
            let mut config: z_owned_config_t = core::mem::zeroed();
            assert_eq!(z_config_default(&mut config), Z_OK);
            config
        }
    };
    let (mut listening, mut dialling) = (default(), default());
    // SAFETY: two live configs, which the opens consume, and a C string.
    let (listener, session, dialler) = unsafe {
        let config = z_config_loan_mut(&mut listening);
        assert_eq!(
            zp_config_insert(config, Z_CONFIG_MODE_KEY, c"peer".as_ptr()),
            Z_OK
        );
        let listener = streams.open_listening(&world, &mut listening);
        state(&mut dialling);
        let session = streams.next_session();
        streams.record_next();
        let dialler = streams.open_dialling(&world, &mut dialling);
        (listener, session, dialler)
    };
    let read = || Handshake::read(&streams.sent_by(session).concat());
    world.until("the dialler's handshake to be sent", || read().is_some());
    let handshake = read().expect("a whole handshake");
    assert_eq!(
        handshake.init[0] & FLAG_ACK,
        0,
        "an InitSyn, not an InitAck"
    );
    assert_eq!(
        handshake.open[0] & FLAG_ACK,
        0,
        "an OpenSyn, not an OpenAck"
    );
    world.close(dialler);
    world.close(listener);
    handshake
}
