// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y370 (pico cross-impl leg) §5.24 storage — the `storage-mgr-complete-flag`
//! wz->pico witness: a wz storage declared with `StorageConfig.complete`
//! = true / false emits a DeclareQueryable whose `QueryableInfo` complete bit is
//! DECODED by pico's real C `_z_declaration_decode`, which AGREES with the
//! configured value. The foreign C impl reading the wire bit is what makes this a
//! cross-impl proof (not a wz-internal round-trip).
//!
//! ## What binds the claim (`storage-mgr-complete-flag`, NOT `declare-queryable`)
//!
//! `declare-queryable` (the wire DeclareQueryable envelope) is already proven
//! cross-impl; what is unique to `storage-mgr-complete-flag` is the config-driven
//! COMPLETE bit — `StorageService::declare_with_backend` hands `config.complete`
//! to its host's `declare_answer` (`wz_storage::storage_service`, `bind`), and the
//! host on a session of the Rust API declares the storage's queryable complete as
//! that says (`wz_storage_host::SessionHost`). So the load-bearing signal is that BOTH
//! config values survive to the wire: `complete = true` yields a wire complete
//! bit pico reads as `true`, and `complete = false` yields a bit pico reads as
//! `false` (the ext is omitted on the zenoh-faithful default). A pure
//! DeclareQueryable codec-parity test would be insensitive to that threading
//! (dropping `config.complete` would not fail it); driving the storage
//! and reading BOTH directions off the wire is what binds to this atom's code.
//!
//! ## The observable (pico's C decoder agrees on the complete bit)
//!
//! The test hosts a wz storage on a cooperative peer, lets a second cooperative
//! peer join it through a relay that records what each side writes
//! (`wire_tap::tap_relay`), reads off the recording the DeclareQueryable of the
//! storage's key that the storage's peer sends, re-serializes that one
//! declaration, and hands the bytes to pico's real C
//! `_z_declaration_decode`. pico's
//! `_z_decl_queryable_t._ext_queryable_info._complete` is asserted to equal the
//! configured value. RED (binds to the storage's threading): pass `true` in place
//! of `config.complete` in `bind` and rebuild -> the `complete = false` case emits a complete bit pico
//! decodes as `true`, so the assertion fails while the `complete = true` case
//! still passes; the proof binds to the config->wire threading, not to a flag.
//!
//! ## Non-flaky by construction ([[feedback-no-flaky-ever]])
//!
//! pico's decode is a pure function of the recorded bytes. The one wait is for the
//! storage's peer to send the declaration to the joining peer, a positive edge read
//! off the recording; its bound is a backstop, not a race. Two in-process peers on
//! loopback and no spawned binary. Links the vendored zenoh-pico C library
//! (`crates/zenoh-pico-sys`) like the `layer3_*` codec tests, so it runs in Layer C1
//! on every push (NOT `#[ignore]`d).

use std::collections::HashMap;
use std::thread::sleep;
use std::time::{Duration, Instant};

use wz_codecs::declare::DeclareOwnedVariant;
use wz_integration_tests::wire_tap::{tap_relay, Recording, Side};
use wz_session_core::inbound::{parse_inbound_consuming, InboundFrame};
use wz_session_core::network_message::{parse_frame_payload, NetworkMessage};
use wz_session_core::wireexpr_resolve::id_and_suffix;
use wz_storage::storage_config::StorageConfig;
use wz_storage_host::{session_zid, HostedStorage, SessionHost};
use zenoh::{Config, Session, Wait};

use zenoh_pico_sys::{
    _z_declaration_decode, _z_declaration_t, _z_wbuf_clear, _z_wbuf_make, _z_wbuf_to_zbuf,
    _z_wbuf_write_bytes, _z_zbuf_clear,
};

/// Tag ordinal for `_Z_DECL_QUERYABLE` in pico's `_z_declaration_t._tag`
/// anonymous enum (KEXPR=0, UNDECL_KEXPR=1, DECL_SUBSCRIBER=2,
/// UNDECL_SUBSCRIBER=3, DECL_QUERYABLE=4). Matched by integer literal so this
/// test stays robust to bindgen's exact naming for the anonymous enum — the same
/// approach `layer3_declare.rs` takes for `_Z_DECL_FINAL` (= 8).
const Z_DECL_QUERYABLE_TAG: u32 = 4;

/// The keyexpr the wz storage captures + answers on. `**` so the
/// declared queryable carries a literal suffix (a non-trivial commons for pico's
/// decoder to parse before it reaches the QueryableInfo ext).
const STORAGE_KEYEXPR: &str = "complete-flag-probe/**";

/// How long the storage's peer is given to declare the storage's queryable to the
/// other peer: a guard against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(15);

/// Feed one wz-emitted DeclareQueryable *declaration* (header + id + keyexpr +
/// ext chain) to pico's real C `_z_declaration_decode` and return the complete
/// bit it decoded. The foreign-agreement witness.
fn pico_decoded_complete(declaration_bytes: &[u8]) -> bool {
    // SAFETY: the standard wbuf-fill -> zbuf -> decode path (mirrors
    // layer3_declare.rs's wbuf/zbuf usage). `declaration_bytes` is exactly one
    // wz-emitted DeclareQueryable declaration; pico parses the commons
    // (id/keyexpr) then the non-mandatory QueryableInfo z64 ext, filling
    // `_ext_queryable_info`. The mapping arg (0) is only consulted for the
    // keyexpr, which we do not inspect. The decoded keyexpr allocates a small
    // suffix string that is left to the one-shot test process (no clear helper
    // is allowlisted); zbuf/wbuf are cleared.
    unsafe {
        let mut wbf = _z_wbuf_make(512, false);
        let w = _z_wbuf_write_bytes(
            &mut wbf,
            declaration_bytes.as_ptr(),
            0,
            declaration_bytes.len(),
        );
        assert_eq!(w, 0, "wbuf write of wz declaration bytes failed");
        let mut zbf = _z_wbuf_to_zbuf(&wbf);

        let mut decl = _z_declaration_t::default();
        let ret = _z_declaration_decode(&mut decl, &mut zbf, 0);
        assert_eq!(
            ret, 0,
            "pico _z_declaration_decode rejected wz's DeclareQueryable bytes: {declaration_bytes:02x?}"
        );
        assert_eq!(
            decl._tag, Z_DECL_QUERYABLE_TAG,
            "decoded declaration is not a DeclareQueryable (tag {})",
            decl._tag
        );
        let complete = decl._body._decl_queryable._ext_queryable_info._complete;

        _z_zbuf_clear(&mut zbf);
        _z_wbuf_clear(&mut wbf);
        complete
    }
}

/// A peer of the zenoh API on the cooperative engine, listening on a loopback port
/// the stack picks if `listen`, else dialling `connect`; it scouts nobody.
fn coop_peer(listen: bool, port: u16) -> Session {
    let endpoints = if listen {
        r#"listen: { endpoints: ["tcp/127.0.0.1:0"] },"#.to_string()
    } else {
        format!(r#"connect: {{ endpoints: ["tcp/127.0.0.1:{port}"] }},"#)
    };
    let config = format!(
        r#"{{ mode: "peer", {endpoints}
              scouting: {{ multicast: {{ enabled: false }}, gossip: {{ enabled: false }} }} }}"#
    );
    zenoh::open(Config::from_json5(&config).expect("a configuration zenoh reads"))
        .wait()
        .expect("the cooperative peer opens")
}

/// The port `session` listens on.
fn listening_port(session: &Session) -> u16 {
    session
        .info()
        .locators()
        .wait()
        .iter()
        .find_map(|locator| locator.to_string().rsplit(':').next()?.parse().ok())
        .expect("the peer lists the port it listens on")
}

/// The batches the listening side wrote so far, each without the two-byte length a
/// TCP link frames it with; a batch not yet wholly recorded is left out.
fn listener_batches(recording: &Recording) -> Vec<Vec<u8>> {
    let stream: Vec<u8> = recording
        .lock()
        .expect("the relay's recording")
        .iter()
        .filter(|(side, _)| *side == Side::FromListener)
        .flat_map(|(_, segment)| segment.iter().copied())
        .collect();
    let mut batches = Vec::new();
    let mut at = 0;
    while let Some(prefix) = stream.get(at..at + 2) {
        let len = usize::from(u16::from_le_bytes([prefix[0], prefix[1]]));
        let Some(batch) = stream.get(at + 2..at + 2 + len) else {
            break;
        };
        batches.push(batch.to_vec());
        at += 2 + len;
    }
    batches
}

/// The DeclareQueryable declarations (header, id, keyexpr, ext chain) of
/// [`STORAGE_KEYEXPR`] among the network messages `batches` carry, re-encoded as
/// one declaration each. A keyexpr named by a declared id is read through the
/// DeclareKeyExpr that gave it.
fn storage_queryable_declarations(batches: &[Vec<u8>]) -> Vec<Vec<u8>> {
    let mut mapped: HashMap<u64, String> = HashMap::new();
    let mut found = Vec::new();
    for batch in batches {
        let mut at = 0;
        while at < batch.len() {
            let Ok((frame, used)) = parse_inbound_consuming(&batch[at..]) else {
                break;
            };
            if used == 0 {
                break;
            }
            at += used;
            let InboundFrame::Frame { payload, .. } = frame else {
                continue;
            };
            let Ok(messages) = parse_frame_payload(&payload) else {
                continue;
            };
            for message in messages {
                let NetworkMessage::Declare(declare) = message else {
                    continue;
                };
                match &declare.body {
                    DeclareOwnedVariant::CodecZenohDeclKexpr(kexpr) => {
                        let (_, suffix) = id_and_suffix(&kexpr.keyexpr.body);
                        mapped.insert(kexpr.id, suffix.unwrap_or_default().to_string());
                    }
                    DeclareOwnedVariant::CodecZenohDeclQueryable(queryable) => {
                        let (id, suffix) = id_and_suffix(&queryable.keyexpr.body);
                        let prefix = if id == 0 {
                            ""
                        } else {
                            mapped.get(&u64::from(id)).map_or("", String::as_str)
                        };
                        if format!("{prefix}{}", suffix.unwrap_or_default()) == STORAGE_KEYEXPR {
                            found.push(
                                queryable
                                    .try_as_borrowed()
                                    .expect("<=N exts by construction")
                                    .encode_to_vec(),
                            );
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    found
}

/// Host a wz storage with `config_complete` on a cooperative peer, let a second
/// peer join it through a relay that records what each side writes, read the
/// DeclareQueryable the storage's peer sends for the storage, and return the
/// complete bit pico's C decoder reads off those wire bytes.
fn wire_complete_seen_by_pico(config_complete: bool) -> bool {
    let host = coop_peer(true, 0);
    let mut config = StorageConfig::new("probe", STORAGE_KEYEXPR, "mem");
    config.complete = config_complete;
    let _storage = HostedStorage::declare(&SessionHost::new(&host), &config, session_zid(&host))
        .expect("the wz storage is hosted on the cooperative peer");

    let relay = tap_relay(listening_port(&host));
    let joiner = coop_peer(false, relay.port);
    let until = Instant::now() + STALL;
    let declarations = loop {
        let declarations = storage_queryable_declarations(&listener_batches(&relay.recording));
        if !declarations.is_empty() {
            break declarations;
        }
        assert!(
            Instant::now() < until,
            "the storage's peer never declared the storage's queryable to the joining peer \
             within {STALL:?}"
        );
        sleep(Duration::from_millis(10));
    };
    joiner.close().wait().expect("the joining peer closes");
    host.close().wait().expect("the storage's peer closes");

    assert_eq!(
        declarations.len(),
        1,
        "expected exactly one DeclareQueryable of {STORAGE_KEYEXPR} from the storage"
    );
    pico_decoded_complete(&declarations[0])
}

/// A wz storage's config-driven COMPLETE bit survives to the wire in
/// BOTH directions, as read back by pico's real C `_z_declaration_decode` — the
/// §5.24 `storage-mgr-complete-flag` wz->pico cross-impl witness. `complete =
/// true` -> pico decodes `true` (the QueryableInfo ext is emitted); `complete =
/// false` -> pico decodes `false` (the ext is omitted on the zenoh-faithful
/// default). Binds to the config->wire threading: the false case is what fails
/// if the storage stops handing `config.complete` to its queryable.
// The storage here is the cooperative host's, which compiles without `storage-mgr-complete-flag`
// (that atom gates the tokio engine's storage), so the bit it shows is credited to no atom.
// wz-proves: none -- the coop storage is not the code the complete-flag atom gates
#[test]
fn wz_storage_complete_flag_is_decoded_by_pico_both_ways() {
    assert!(
        wire_complete_seen_by_pico(true),
        "config complete=true must reach the wire as a complete QueryableInfo bit pico decodes as true"
    );
    assert!(
        !wire_complete_seen_by_pico(false),
        "config complete=false must reach the wire as an incomplete queryable pico decodes as false \
         (RED if the storage stops handing config.complete to its queryable)"
    );
}
