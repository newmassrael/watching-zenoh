// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Layer 3 wire-interop — the QoS-mode JOIN (`transport-qos`), the per-priority
//! SN-conduit variant `layer3_join.rs` explicitly deferred ("the QoS mode that
//! splits into 8 per-priority pairs is a separate codec variant that lands in a
//! later round when QoS becomes part of the Layer 3 catalog").
//!
//! ## What binds the claim (`transport-qos`, not `codec-join`)
//!
//! `codec-join` (the plain single-conduit JOIN body) is already proven; what is
//! unique to `transport-qos` is the per-`(priority, reliability)` SN conduit
//! advertisement that rides a JOIN QoS-SN extension. wz's `encode_join`, under
//! `#[cfg(feature = "transport-qos")]` and a runtime `is_qos` offer, writes the
//! `{0,0}` DECOY base next_sn (mirroring zenoh `multicast/link.rs:487`) + the
//! transport-message `Z` header flag + the QoS-SN ext
//! (`[0x51][VLE(len)][Priority::NUM * 2 VLE SNs]`, its SNs laid by `qos_sns` in
//! `wz-session-core::multicast_join` and the whole written by the
//! `transport_join` document). This test byte-compares that whole qos
//! JOIN against zenoh-pico's real C `_z_join_encode` with `_next_sn._is_qos =
//! true`, which encodes the same `_Z_MSG_EXT_ID_JOIN_QOS` ZBUF ext (0x51,
//! transport.c:71-83). RED (binds to the transport-qos code): neuter
//! `qos_sns` (or the `is_qos` gate) so the ext is dropped/corrupted ->
//! the bytes diverge from pico while a plain-mode JOIN still matches.
//!
//! ## The union-alias base (why priority Control carries {0,0})
//!
//! pico's `_z_conduit_sn_list_t._val` is a C union: `_plain` and `_qos[0]` alias
//! at offset 0. `_z_join_encode` writes the base next_sn from `_val._plain`
//! (transport.c:64-65) = `_qos[0]`, then the per-priority ext from
//! `_qos[0..NUM]`. wz writes an INDEPENDENT `{0,0}` decoy base. For byte-parity
//! the two bases must agree, so this fixture leaves the Control (priority 0)
//! conduit at `{0,0}` (unminted) and mints DISTINCT SNs into priorities 1..7 —
//! the 14 non-trivial per-priority SNs are what prove the ext wire is
//! byte-faithful.
//!
//! Links the vendored zenoh-pico C library like the other `layer3_*` codec
//! tests, so it runs in Layer C1 on every push (NOT `#[ignore]`d).

use wz_codecs::whatami::WhatAmI;
use wz_codecs::wire_const;
use wz_session_core::multicast_join::encode_join;
use wz_session_core::multicast_params::MulticastParams;
use wz_session_core::qos::Priority;
use wz_session_core::sn::MulticastTxConduits;

use zenoh_pico_sys::{
    _z_conduit_sn_list_t, _z_conduit_sn_list_t__bindgen_ty_1, _z_coundit_sn_t, _z_id_t,
    _z_join_encode, _z_t_msg_join_t, _z_wbuf_clear, _z_wbuf_make, _z_wbuf_to_zbuf, _z_zbuf_clear,
    z_whatami_t,
};

/// zenoh-pico `z_whatami_t` for a Peer — `_z_whatami_to_uint8(0x02)` yields the
/// same 2-bit JOIN cbyte wire form as wz's `WhatAmI::Peer.to_wire()` (= 0b01);
/// the existing `layer3_join.rs` fixtures rely on the same correspondence.
const WHATAMI_PEER: z_whatami_t = 0x02;

fn pack_zid(payload: &[u8]) -> [u8; 16] {
    let mut id = [0u8; 16];
    id[..payload.len()].copy_from_slice(payload);
    id
}

/// Encode the QoS JOIN with pico's real C `_z_join_encode` and prepend the MID
/// byte (wz's `encode_join` emits the full datagram `[flags|MID][body...]`, while
/// `_z_join_encode` emits only the body starting at `version`).
fn pico_encode_qos_join(
    params: &MulticastParams,
    flags: u8,
    per_priority: &[(u64, u64); Priority::NUM],
) -> Vec<u8> {
    // SAFETY: standard wbuf-extract path (mirrors layer3_join.rs). The qos union
    // member `_qos` is fully written for all NUM priorities; `_is_qos = true`
    // selects the per-priority encode arm.
    //
    // R2421 (open debt 687) — `_patch` IS `_Z_CURRENT_PATCH`, not `_Z_NO_PATCH`.
    // This is a CODEC-parity test, so both encoders must be handed the SAME
    // logical message; wz emits the negotiated patch level on multicast JOIN
    // since R2417, and handing pico `_Z_NO_PATCH` compared two different
    // messages rather than two encoders. Driven at the patch level, pico's own
    // `_z_join_encode` sets `_Z_MSG_EXT_MORE` on the QoS ext header (0x51 ->
    // 0xd1) and then appends `_Z_MSG_EXT_ID_JOIN_PATCH` (0x07 | ENC_ZINT =
    // 0x27) with the level as a zint — which is exactly what wz emits.
    // Measured in the vendored pico 1.9.0: `_Z_CURRENT_PATCH 0x01`, and
    // `Z_FEATURE_FRAGMENTATION` defaults to 1, so this is the DEFAULT build's
    // wire, not an opt-in one.
    unsafe {
        let mut qos = [_z_coundit_sn_t {
            _reliable: 0,
            _best_effort: 0,
        }; Priority::NUM];
        for (i, (r, be)) in per_priority.iter().enumerate() {
            qos[i] = _z_coundit_sn_t {
                _reliable: *r as usize,
                _best_effort: *be as usize,
            };
        }
        let next_sn = _z_conduit_sn_list_t {
            _val: _z_conduit_sn_list_t__bindgen_ty_1 { _qos: qos },
            _is_qos: true,
        };
        let msg = _z_t_msg_join_t {
            _zid: _z_id_t {
                id: pack_zid(&params.zid),
            },
            // pico divides by 1000 inside the encoder when the T flag is set, so
            // pass the raw milliseconds and let its own projection run.
            _lease: params.lease_ms as usize,
            _next_sn: next_sn,
            _batch_size: params.batch_size,
            _whatami: WHATAMI_PEER,
            _req_id_res: params.req_id_res,
            _seq_num_res: params.seq_num_res,
            _version: wire_const::PROTOCOL_VERSION,
            _patch: 1, // _Z_CURRENT_PATCH
        };
        let mut wbf = _z_wbuf_make(256, false);
        let ret = _z_join_encode(&mut wbf, flags, &msg);
        assert_eq!(ret, 0, "_z_join_encode(qos) failed");
        let mut zbf = _z_wbuf_to_zbuf(&wbf);
        let body = std::slice::from_raw_parts(zbf._ios._buf, zbf._ios._w_pos).to_vec();
        _z_zbuf_clear(&mut zbf);
        _z_wbuf_clear(&mut wbf);

        let mut out = Vec::with_capacity(1 + body.len());
        out.push(flags | wire_const::T_MID_JOIN);
        out.extend_from_slice(&body);
        out
    }
}

/// wz's per-priority QoS-SN JOIN (`transport-qos`) is byte-identical to
/// zenoh-pico's `_z_join_encode` with `_is_qos = true` — the §5.4 `transport-qos`
/// cross-impl codec-parity witness for the multicast JOIN QoS-SN extension.
// wz-proves: transport-qos codec-parity partial
#[test]
fn layer3_join_qos_sn_ext_byte_equals_pico() {
    // A large ring mask so the small mint counts below never wrap; the advertised
    // next_sn then equals the mint count, and we read the exact values back for
    // the pico reference (so both encoders see identical logical inputs).
    let mask = wz_session_core::sn::from_wire((1u64 << 32) - 1);
    let mut tx = MulticastTxConduits::new(mask);

    // Leave Control (priority 0) at {0,0} (the union-alias base decoy match).
    // Mint DISTINCT SNs into priorities 1..7 so the QoS-SN ext carries 14
    // non-trivial values — the load-bearing per-priority fidelity witness.
    let non_control = [
        Priority::RealTime,
        Priority::InteractiveHigh,
        Priority::InteractiveLow,
        Priority::DataHigh,
        Priority::Data,
        Priority::DataLow,
        Priority::Background,
    ];
    for prio in non_control {
        let p = prio as usize; // 1..=7
        for _ in 0..p {
            tx.mint(prio, true);
        }
        for _ in 0..(p + 16) {
            tx.mint(prio, false);
        }
    }

    let per = tx.advertise_per_priority();
    let per_priority: [(u64, u64); Priority::NUM] = core::array::from_fn(|i| {
        (
            wz_session_core::sn::to_wire(per[i].next_reliable),
            wz_session_core::sn::to_wire(per[i].next_best_effort),
        )
    });
    // Sanity: Control is the {0,0} base decoy; the rest are distinct and non-zero.
    assert_eq!(
        per_priority[Priority::Control as usize],
        (0, 0),
        "Control conduit must stay the {{0,0}} decoy base"
    );
    for prio in non_control {
        assert_ne!(
            per_priority[prio as usize],
            (0, 0),
            "priority {prio:?} must carry a minted per-priority SN"
        );
    }

    let params = MulticastParams {
        whatami: WhatAmI::Peer,
        zid: [0x01, 0x02, 0x03].into(),
        // whole seconds -> the T flag rides (lease in seconds on the wire).
        lease_ms: 8000,
        join_interval_ms: 1000,
        // protocol defaults -> join_advertises_caps() == false -> no S flag / no
        // sn_res + batch_size body, so only the T (lease) and Z (qos) flags ride.
        seq_num_res: 0x02,
        req_id_res: 0x02,
        batch_size: 8192,
        is_qos: true,
        compression: false,
        tx_queue: wz_session_core::session_init_params::TxQueueConf::of_snapshot(
            &wz_session_core::policy::SessionPolicy::of_original(
                wz_session_core::policy::Original::Zenoh,
            ),
            &wz_session_core::limits::SessionLimits::BUILD,
        ),
        link_rx: wz_session_core::session_init_params::LinkRxConf::default(),
        max_sessions: None,
        policy: {
            let mut policy = wz_session_core::policy::SessionPolicy::of_original(
                wz_session_core::policy::Original::Zenoh,
            );
            policy
                .select_group_join_rule(wz_session_core::multicast_params::GroupJoinRule::Pico)
                .expect("zenoh-pico's rule of the JOIN, which every build holds");
            policy
        },
        limits: wz_session_core::limits::SessionLimits::BUILD,
    };
    assert!(
        !params.join_advertises_caps(),
        "fixture uses protocol defaults so the S flag stays clear"
    );

    let wz = encode_join(&params, &tx);

    let flags = wire_const::FLAG_T_JOIN_T | wire_const::FLAG_T_Z;
    let pico = pico_encode_qos_join(&params, flags, &per_priority);

    assert_eq!(
        wz, pico,
        "qos JOIN must match zenoh-pico byte-for-byte;\n wz  ={wz:02x?}\n pico={pico:02x?}"
    );
    // The QoS-SN ext header (0x51 = id 0x1 | M | ENC_ZBUF) must be on the wire.
    //
    // R2421 (open debt 687) — COMPARED THROUGH pico's OWN ID MASK, not as a bare
    // byte. `_Z_EXT_FULL_ID(h)` is `h & 0x7F` (`ext.h`), so the Z continuation
    // bit is NOT part of an extension's identity: the same QoS-SN header reads
    // 0x51 when it is the last extension and 0xd1 when a patch ext follows it.
    // Looking for the literal 0x51 asserted "and nothing follows the QoS ext",
    // which is a claim about the CHAIN wearing the costume of a claim about the
    // header — and it went red the moment wz began negotiating the patch level
    // on JOIN (R2417), for a reason that has nothing to do with QoS-SN.
    assert!(
        wz.iter().any(|b| b & 0x7F == 0x51),
        "the qos JOIN must carry the QoS-SN extension header (full id 0x51, \
         with or without the Z continuation bit); wz = {wz:02x?}"
    );
}
