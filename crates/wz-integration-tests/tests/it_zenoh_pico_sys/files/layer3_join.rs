// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Layer 3 wire-interop test — `join` codec (multicast handshake).
//!
//! Validates parent.S gating + multi-VLE next_sn chain. Uses
//! plain-mode next_sn (single reliable/best_effort pair) — the QoS
//! mode that splits into 8 per-priority pairs is a separate codec
//! variant that lands in a later round when QoS becomes part of the
//! Layer 3 catalog.
//!
//! Wire shape (per vendor/zenoh-pico/src/protocol/codec/transport.c:40-102):
//!   - byte 0: version
//!   - byte 1: cbyte (low 2 bits = whatami wire-form; high 4 = zid_len_m1)
//!   - bytes 2+: zid
//!   - parent.S: sn_res byte + batch_size u16 LE
//!   - always: VLE(lease) + VLE(next_sn_reliable) + VLE(next_sn_best_effort)
//!
//! The init_body LE fix (R44) applies to join's batch_size too —
//! both inherit the zenoh-pico `_z_uint16_encode` LSB-first
//! convention.

use wz_codecs::join::{Join, JoinS};
use wz_codecs::wire_const::PROTOCOL_VERSION;
use zenoh_pico_sys::{
    _z_conduit_sn_list_t, _z_conduit_sn_list_t__bindgen_ty_1, _z_coundit_sn_t, _z_id_t,
    _z_join_decode, _z_join_encode, _z_t_msg_join_t, _z_wbuf_clear, _z_wbuf_make, _z_wbuf_to_zbuf,
    _z_wbuf_write_bytes, _z_zbuf_clear, z_whatami_t,
};

const FLAG_JOIN_S: u8 = 0x40;
const FLAG_JOIN_T: u8 = 0x20;
const WHATAMI_PEER: z_whatami_t = 0x02;

fn whatami_wire_form(api: z_whatami_t) -> u8 {
    ((api >> 1) & 0x03) as u8
}

fn pack_zid(payload: &[u8]) -> [u8; 16] {
    assert!(payload.len() <= 16);
    let mut id = [0u8; 16];
    id[..payload.len()].copy_from_slice(payload);
    id
}

fn compute_join_cbyte(api_whatami: z_whatami_t, zid_len: u8) -> u8 {
    assert!((1..=16).contains(&zid_len));
    whatami_wire_form(api_whatami) | (((zid_len - 1) & 0x0F) << 4)
}

fn pack_sn_res(seq_num_res: u8, req_id_res: u8) -> u8 {
    (seq_num_res & 0x03) | ((req_id_res & 0x03) << 2)
}

struct JoinInput<'a> {
    version: u8,
    whatami: z_whatami_t,
    zid: &'a [u8],
    seq_num_res: u8,
    req_id_res: u8,
    batch_size: u16,
    lease: u64,
    next_sn_reliable: u64,
    next_sn_best_effort: u64,
    parent_flags: u8,
}

fn zenoh_pico_encode_join(input: &JoinInput) -> Vec<u8> {
    unsafe {
        let mut wbf = _z_wbuf_make(256, false);
        let next_sn = _z_conduit_sn_list_t {
            _val: _z_conduit_sn_list_t__bindgen_ty_1 {
                _plain: _z_coundit_sn_t {
                    _reliable: input.next_sn_reliable as usize,
                    _best_effort: input.next_sn_best_effort as usize,
                },
            },
            _is_qos: false,
        };
        let msg = _z_t_msg_join_t {
            _zid: _z_id_t {
                id: pack_zid(input.zid),
            },
            _lease: input.lease as usize,
            _next_sn: next_sn,
            _batch_size: input.batch_size,
            _whatami: input.whatami,
            _req_id_res: input.req_id_res,
            _seq_num_res: input.seq_num_res,
            _version: input.version,
            _patch: 0,
        };
        let ret = _z_join_encode(&mut wbf, input.parent_flags, &msg);
        assert_eq!(ret, 0, "_z_join_encode failed");
        let mut zbf = _z_wbuf_to_zbuf(&wbf);
        let bytes = std::slice::from_raw_parts(zbf._ios._buf, zbf._ios._w_pos).to_vec();
        _z_zbuf_clear(&mut zbf);
        _z_wbuf_clear(&mut wbf);
        bytes
    }
}

// wz-proves: codec-join codec-parity partial
#[test]
fn layer3_join_s0_basic() {
    let input = JoinInput {
        version: PROTOCOL_VERSION,
        whatami: WHATAMI_PEER,
        zid: &[0x01, 0x02, 0x03],
        seq_num_res: 0,
        req_id_res: 0,
        batch_size: 0,
        lease: 10_000,
        next_sn_reliable: 42,
        next_sn_best_effort: 99,
        parent_flags: 0,
    };
    let cbyte = compute_join_cbyte(input.whatami, input.zid.len() as u8);
    let wz = Join {
        version: input.version,
        cbyte,
        zid: wz_codecs::Bytes::try_from(input.zid).unwrap(),
        s: None,
        lease: input.lease,
        next_sn_reliable: input.next_sn_reliable,
        next_sn_best_effort: input.next_sn_best_effort,
    }
    .encode_to_vec();
    let pico = zenoh_pico_encode_join(&input);
    assert_eq!(wz, pico);
}

// wz-proves: codec-join codec-parity partial
#[test]
fn layer3_join_s1_with_size_negotiation() {
    let input = JoinInput {
        version: PROTOCOL_VERSION,
        whatami: WHATAMI_PEER,
        zid: &[0xAA, 0xBB, 0xCC, 0xDD],
        seq_num_res: 0x03,
        req_id_res: 0x02,
        batch_size: 0xCAFE,
        lease: 30_000,
        next_sn_reliable: 1_000,
        next_sn_best_effort: 2_000,
        parent_flags: FLAG_JOIN_S,
    };
    let cbyte = compute_join_cbyte(input.whatami, input.zid.len() as u8);
    let sn_res = pack_sn_res(input.seq_num_res, input.req_id_res);
    let wz = Join {
        version: input.version,
        cbyte,
        zid: wz_codecs::Bytes::try_from(input.zid).unwrap(),
        s: Some(JoinS {
            sn_res,
            batch_size: input.batch_size,
        }),
        lease: input.lease,
        next_sn_reliable: input.next_sn_reliable,
        next_sn_best_effort: input.next_sn_best_effort,
    }
    .encode_to_vec();
    let pico = zenoh_pico_encode_join(&input);
    assert_eq!(wz, pico);
}

/// R311kr — parent.T lease-unit parity: with the T flag in the header,
/// pico's codec divides the lease by 1000 INSIDE `_z_join_encode`
/// (codec/transport.c:59-62), while wz keeps the codec raw and lets the
/// multicast glue divide before encoding. Same wire either way — this
/// pins the two division homes byte-equal for the pico-default beacon
/// (lease 10000ms = T=1 + VLE 10).
// wz-proves: codec-join codec-parity partial
#[test]
fn layer3_join_t_flag_lease_in_seconds() {
    let input = JoinInput {
        version: PROTOCOL_VERSION,
        whatami: WHATAMI_PEER,
        zid: &[0x01, 0x02, 0x03],
        seq_num_res: 0,
        req_id_res: 0,
        batch_size: 0,
        lease: 10_000,
        next_sn_reliable: 42,
        next_sn_best_effort: 99,
        parent_flags: FLAG_JOIN_T,
    };
    let cbyte = compute_join_cbyte(input.whatami, input.zid.len() as u8);
    let wz = Join {
        version: input.version,
        cbyte,
        zid: wz_codecs::Bytes::try_from(input.zid).unwrap(),
        s: None,
        // The glue's encode-side projection (multicast_glue::encode_join):
        // whole-second lease -> seconds on the wire.
        lease: input.lease / 1000,
        next_sn_reliable: input.next_sn_reliable,
        next_sn_best_effort: input.next_sn_best_effort,
    }
    .encode_to_vec();
    let pico = zenoh_pico_encode_join(&input);
    assert_eq!(wz, pico);
}

// wz-proves: codec-join codec-parity partial
#[test]
fn layer3_join_vle_boundaries_on_sn() {
    // Same VLE boundary corpus as fragment/frame, applied to all
    // three VLE fields (lease + next_sn pair). Exercises VLE encoder
    // correctness in the multi-VLE chain context where four VLE
    // fields concatenate without separators on the wire.
    let corpus: Vec<(u64, u64, u64)> = vec![
        (0, 0, 0),
        (127, 127, 127),
        (128, 128, 128),
        (16383, 16384, 1),
        (u32::MAX as u64, 1_000_000, 0),
    ];
    for (lease, sn_r, sn_be) in corpus {
        let input = JoinInput {
            version: PROTOCOL_VERSION,
            whatami: WHATAMI_PEER,
            zid: &[0x11],
            seq_num_res: 0,
            req_id_res: 0,
            batch_size: 0,
            lease,
            next_sn_reliable: sn_r,
            next_sn_best_effort: sn_be,
            parent_flags: 0,
        };
        let cbyte = compute_join_cbyte(input.whatami, input.zid.len() as u8);
        let wz = Join {
            version: input.version,
            cbyte,
            zid: wz_codecs::Bytes::try_from(input.zid).unwrap(),
            s: None,
            lease,
            next_sn_reliable: sn_r,
            next_sn_best_effort: sn_be,
        }
        .encode_to_vec();
        let pico = zenoh_pico_encode_join(&input);
        assert_eq!(
            wz, pico,
            "join VLE chain lease={lease} sn_r={sn_r} sn_be={sn_be}"
        );
    }
}

/// What pico's reader made of one JOIN: its fields, the sequence numbers those of each priority or
/// the one pair of a JOIN of none, and how many of its bytes were left unread.
#[derive(Debug, PartialEq, Eq)]
struct PicoJoin {
    version: u8,
    whatami: z_whatami_t,
    zid: [u8; 16],
    lease: usize,
    resolutions: (u8, u8),
    batch_size: u16,
    next: Vec<(usize, usize)>,
    patch: u8,
    left: usize,
}

/// [`PicoJoin`] of the JOIN `wire`; `None` for one pico refused.
fn zenoh_pico_reads_join(wire: &[u8]) -> Option<PicoJoin> {
    let (&header, rest) = wire.split_first().expect("a JOIN has a header");
    // SAFETY: the wbuf holds `rest` whole, and the message keeps no reference to the zbuf made of
    // it: every field of a JOIN is copied out. `_z_join_decode` writes the whole message, and the
    // union is read by the arm `_is_qos` says it wrote.
    unsafe {
        let mut wbf = _z_wbuf_make(256, false);
        let filled = _z_wbuf_write_bytes(&mut wbf, rest.as_ptr(), 0, rest.len());
        assert_eq!(filled, 0, "the buffer takes the JOIN");
        let mut zbf = _z_wbuf_to_zbuf(&wbf);
        let mut msg: _z_t_msg_join_t = core::mem::zeroed();
        let read = _z_join_decode(&mut msg, &mut zbf, header);
        let made = (read == 0).then(|| {
            let sn = |at: &_z_coundit_sn_t| (at._reliable, at._best_effort);
            PicoJoin {
                version: msg._version,
                whatami: msg._whatami,
                zid: msg._zid.id,
                lease: msg._lease,
                resolutions: (msg._seq_num_res, msg._req_id_res),
                batch_size: msg._batch_size,
                next: if msg._next_sn._is_qos {
                    msg._next_sn._val._qos.iter().map(sn).collect()
                } else {
                    vec![sn(&msg._next_sn._val._plain)]
                },
                patch: msg._patch,
                left: zbf._ios._w_pos - zbf._ios._r_pos,
            }
        });
        _z_zbuf_clear(&mut zbf);
        _z_wbuf_clear(&mut wbf);
        made
    }
}

/// zenoh-pico reads a JOIN that says the digest of a list of keys (`group-key-form`), or the life of
/// its node, as the same JOIN that says neither, every field alike and nothing left over, so a member
/// of it neither leaves the group nor meets another node in it. The CONTROL is the same entry marked
/// mandatory, which it refuses, so it did read the entry. Turned red by either written as an extension
/// a reader must know, or one whose length a reader that passes it over reads otherwise.
// wz-proves: codec-join wz->pico partial
#[test]
fn a_join_that_says_what_is_wzs_own_is_read_by_zenoh_pico_as_one_that_says_none() {
    use wz_codecs::whatami::WhatAmI;
    use wz_session_core::extkeytable::DICTIONARY_EXT_HEADER;
    use wz_session_core::limits::SessionLimits;
    use wz_session_core::multicast_join::{
        encode_join_saying, JoinLife, JoinSays, JOIN_LIFE_EXT_HEADER, JOIN_MAX_BYTES,
    };
    use wz_session_core::multicast_params::MulticastParams;
    use wz_session_core::policy::{Original, SessionPolicy};
    use wz_session_core::session_init_params::{LinkRxConf, TxQueueConf};
    use wz_session_core::sn::{mask_from_res, MulticastTxConduits};

    const MANDATORY: u8 = 0x10;
    // An identity of no byte the extension's header is, so the header is found by its value.
    const ZID: [u8; 3] = [0x01, 0x02, 0x03];
    for is_qos in [false, true] {
        let policy = SessionPolicy::of_original(Original::Zenoh);
        let params = MulticastParams {
            whatami: WhatAmI::Peer,
            zid: ZID.into(),
            lease_ms: 8_000,
            join_interval_ms: 1_000,
            seq_num_res: 0x02,
            req_id_res: 0x02,
            batch_size: 2_048,
            is_qos,
            compression: false,
            tx_queue: TxQueueConf::of_snapshot(&policy, &SessionLimits::BUILD),
            link_rx: LinkRxConf::default(),
            max_sessions: None,
            policy,
            limits: SessionLimits::BUILD,
        };
        let sent = |says: &JoinSays| {
            let tx = MulticastTxConduits::new(mask_from_res(params.seq_num_res));
            let mut out = [0; JOIN_MAX_BYTES];
            let len = encode_join_saying(&params, &tx, says, &mut out).expect("wz writes a JOIN");
            out[..len].to_vec()
        };
        let none = zenoh_pico_reads_join(&sent(&JoinSays::default()));
        let read = none.as_ref().expect("pico reads the JOIN that says none");
        assert_eq!(
            (read.next.len(), read.left),
            (if is_qos { 8 } else { 1 }, 0)
        );
        assert_eq!(read.zid[..3], ZID);
        let lists = [1, 127, 128, u64::MAX].map(|digest| {
            let says = JoinSays {
                list: Some(digest),
                ..JoinSays::default()
            };
            (says, DICTIONARY_EXT_HEADER)
        });
        let edges = [1, 127, 128, u32::MAX];
        let lives = edges.into_iter().flat_map(|life| {
            edges.map(|changes| {
                let says = JoinSays {
                    life: Some(JoinLife { life, changes }),
                    ..JoinSays::default()
                };
                (says, JOIN_LIFE_EXT_HEADER)
            })
        });
        for (says, header) in lists.into_iter().chain(lives) {
            let mut wire = sent(&says);
            assert_eq!(zenoh_pico_reads_join(&wire), none, "{wire:02x?}");
            // The last extension of the chain, so its header carries no mark of another.
            let at = wire
                .iter()
                .rposition(|&byte| byte == header)
                .expect("the entry is on the chain");
            wire[at] |= MANDATORY;
            assert_eq!(zenoh_pico_reads_join(&wire), None, "CONTROL: {wire:02x?}");
        }
    }
}
