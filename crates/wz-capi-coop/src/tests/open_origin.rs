// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The ring origin each end of a link announces in its Open, read off the bytes each end of a
//! stream of the simulated world (`tests::sim`) writes: a client's and a peer's OpenSyn, and a
//! listener's OpenAck, against a session of the world and against a router stand-in, under each
//! value of the `open-initial-sn` policy. `zero`, the default, is zenoh-pico's, which announces 0
//! from every end (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
//! `param->_initial_sn_tx = param->_initial_sn_tx & !_z_sn_modulo_mask(param->_seq_num_res);`);
//! `zid-hash` is zenoh's, an origin drawn from the two ids
//! (`io/zenoh-transport/src/unicast/establishment/mod.rs` @ `let mut hasher = Shake128::default();`).

use wz_codecs::vle::decode_zint;
use wz_session_core::policy::{OpenInitialSn, SessionPolicy};
use wz_session_core::WhatAmI;

use super::listen::{host, world_listener_under};
use super::sim::{each_seed, Sim, SESSION_HOST, STAND_IN_AT};
use super::{client_config, config_zid, CatchAll, ROUTER_ZID};
use crate::CoopConfig;

/// The id of an Open among the transport messages.
const OPEN: u8 = 0x02;

/// The Open a stream carried, the first one in `stream`: whether it is an OpenAck, the origin
/// it announces and the bytes that origin takes. Each batch of a stream is its length, two
/// bytes, and then its messages, an Open alone in its batch.
fn announced(stream: &[u8]) -> Option<(bool, u64, usize)> {
    let mut at = 0;
    while let Some(len) = stream.get(at..at + 2) {
        let len = usize::from(u16::from_le_bytes([len[0], len[1]]));
        let batch = stream.get(at + 2..at + 2 + len)?;
        if let Some(&header) = batch.first() {
            if header & 0x1F == OPEN {
                let (_, lease) = decode_zint(batch.get(1..)?)?;
                let (origin, bytes) = decode_zint(batch.get(1 + lease..)?)?;
                return Some((header & 0x20 != 0, origin, bytes));
            }
        }
        at += 2 + len;
    }
    None
}

/// The Opens the host `from` wrote, one for each of its streams, once `open` made the world.
fn opens_from(
    seed: u64,
    from: std::net::IpAddr,
    open: impl FnOnce(&Sim),
) -> Vec<(bool, u64, usize)> {
    let sim = Sim::new(seed);
    sim.record_writes_from(from);
    open(&sim);
    sim.recorded_writes()
        .iter()
        .filter_map(|stream| announced(stream))
        .collect()
}

/// The policies `config` resolves to, `open-initial-sn` set to `value`.
fn under(config: &CoopConfig, value: OpenInitialSn) -> SessionPolicy {
    let mut policy = crate::engine::resolve_policy(config);
    policy
        .select_open_initial_sn(value)
        .expect("a test build carries both values");
    policy
}

/// A session of the world that listens on the session's host under `value`, and one that dials it
/// from the host `10.0.0.3` as `whatami` under `value`, the world rested once its link is up.
fn link(sim: &Sim, whatami: WhatAmI, value: OpenInitialSn) {
    let (listener, at) =
        world_listener_under(sim, SESSION_HOST, |_| {}, |config| under(config, value));
    let _listener = sim.hand(listener);
    let config = client_config()
        .with(|config| CoopConfig { whatami, ..config })
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(0xc1),
            ..asks
        })
        .dial(vec![at]);
    let policy = under(&config, value);
    let session = sim.open_handed_under(host(3), config, policy);
    sim.turns_to_rest();
    drop(session);
}

/// The origins one seed's links announce under `value`: for a client and then a peer, its OpenSyn
/// to a session of the world and that session's OpenAck, and last a client's OpenSyn to a router
/// stand-in.
fn origins(seed: u64, value: OpenInitialSn) -> ([(u64, u64); 2], u64) {
    let mut pairs = [(0, 0); 2];
    for (pair, whatami) in pairs.iter_mut().zip([WhatAmI::Client, WhatAmI::Peer]) {
        let syn = opens_from(seed, host(3), |sim| link(sim, whatami, value));
        let ack = opens_from(seed, SESSION_HOST, |sim| link(sim, whatami, value));
        let [(false, syn, _)] = syn[..] else {
            panic!("seed {seed:#x}: {value:?}: {whatami:?}: one OpenSyn, got {syn:?}");
        };
        let [(true, ack, _)] = ack[..] else {
            panic!("seed {seed:#x}: {value:?}: {whatami:?}: one OpenAck, got {ack:?}");
        };
        *pair = (syn, ack);
    }
    let to_router = opens_from(seed, SESSION_HOST, |sim| {
        let _router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let config = sim.config().dial(vec![format!("tcp/{STAND_IN_AT}")]);
        let policy = under(&config, value);
        let engine = sim
            .open_ip_keyed(SESSION_HOST, config, policy, crate::OpenKeyIds::none())
            .expect("the session opens");
        sim.rest(&engine);
    });
    let [(false, origin, _)] = to_router[..] else {
        panic!("seed {seed:#x}: {value:?}: one OpenSyn to the router, got {to_router:?}");
    };
    (pairs, origin)
}

/// Under the default `zero` every Open announces 0, a client's and a peer's OpenSyn, the
/// listener's OpenAck to each and a client's OpenSyn to a router stand-in. The CONTROL is the
/// policy a session's config resolves to, `zero`. Turned red by an Open that draws its origin
/// where the session's policy is `zero`.
#[test]
fn under_zero_each_open_announces_zero() {
    assert_eq!(
        crate::engine::resolve_policy(&client_config()).open_initial_sn(),
        OpenInitialSn::Zero,
        "CONTROL: zero is the default"
    );
    each_seed(|seed| {
        let (pairs, to_router) = origins(seed, OpenInitialSn::Zero);
        assert_eq!(
            pairs,
            [(0, 0); 2],
            "seed {seed:#x}: each OpenSyn and OpenAck"
        );
        assert_eq!(to_router, 0, "seed {seed:#x}: the OpenSyn to the router");
    });
}

/// Under `zid-hash` each Open announces the origin of its own ring, drawn from the two ends of
/// the link and never 0: the two ends of one link draw different origins, and a client and a peer
/// of the same id draw the same one for the same listener, as each draws from the pair of ids
/// alone. Turned red by an Open that announces 0 under `zid-hash` where it knows its peer.
#[test]
fn under_zid_hash_each_open_announces_the_origin_of_its_pair() {
    each_seed(|seed| {
        let (pairs, to_router) = origins(seed, OpenInitialSn::ZidHash);
        for (whatami, (syn, ack)) in [WhatAmI::Client, WhatAmI::Peer].into_iter().zip(pairs) {
            assert_ne!(syn, 0, "seed {seed:#x}: {whatami:?}: the OpenSyn's origin");
            assert_ne!(ack, 0, "seed {seed:#x}: {whatami:?}: the OpenAck's origin");
            assert_ne!(
                syn, ack,
                "seed {seed:#x}: {whatami:?}: each end draws its own"
            );
        }
        assert_eq!(
            pairs[0].0, pairs[1].0,
            "seed {seed:#x}: the pair of ids alone draws it"
        );
        assert_ne!(
            to_router, 0,
            "seed {seed:#x}: the OpenSyn's origin to the router"
        );
    });
}
