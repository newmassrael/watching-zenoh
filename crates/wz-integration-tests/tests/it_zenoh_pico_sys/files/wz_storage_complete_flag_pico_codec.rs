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
//! The test hosts a wz storage on a cooperative peer of a simulated world
//! (`zenoh::test_support`), lets a second one join it, reads off what the world kept
//! of the storage's peer's batches the DeclareQueryable of the storage's key,
//! re-serializes that one
//! declaration, and hands the bytes to pico's real C
//! `_z_declaration_decode`. pico's
//! `_z_decl_queryable_t._ext_queryable_info._complete` is asserted to equal the
//! configured value. RED (binds to the storage's threading): pass `true` in place
//! of `config.complete` in `bind` and rebuild -> the `complete = false` case emits a complete bit pico
//! decodes as `true`, so the assertion fails while the `complete = true` case
//! still passes; the proof binds to the config->wire threading, not to a flag.
//!
//! pico's decode is a pure function of those bytes, and the bytes one of the world's
//! seed: no socket, no thread of the test's and no clock of the host is waited on.
//! Links the vendored zenoh-pico C library (`crates/zenoh-pico-sys`) like the
//! `layer3_*` codec tests, so it runs in Layer C1 on every push (NOT `#[ignore]`d).

use std::collections::HashMap;

use wz_codecs::declare::DeclareOwnedVariant;
use wz_host_test_support::seeds::each_seed;
use wz_session_core::inbound::{parse_inbound_consuming, InboundFrame};
use wz_session_core::network_message::{parse_frame_payload, NetworkMessage};
use wz_session_core::wireexpr_resolve::id_and_suffix;
use wz_storage::storage_config::StorageConfig;
use wz_storage_host::{session_zid, HostedStorage, SessionHost};
use zenoh::test_support::World;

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

/// Host a wz storage with `config_complete` on a cooperative peer of a world of `seed`,
/// let a second peer join it, read the DeclareQueryable the storage's peer sends for the
/// storage, and return the complete bit pico's C decoder reads off those wire bytes.
fn wire_complete_seen_by_pico(seed: u64, config_complete: bool) -> bool {
    let world = World::seeded(seed);
    world.keep_what_is_sent();
    let at = World::locator(0);
    let host = world.opened(
        &format!(r#"{{ mode: "peer", listen: {{ endpoints: ["{at}"] }} }}"#),
        "the storage's peer opens",
    );
    let mut config = StorageConfig::new("probe", STORAGE_KEYEXPR, "mem");
    config.complete = config_complete;
    let _storage = HostedStorage::declare(&SessionHost::new(&host), &config, session_zid(&host))
        .expect("the wz storage is hosted on the cooperative peer");
    let _joiner = world.opened(
        &format!(r#"{{ mode: "peer", connect: {{ endpoints: ["{at}"] }} }}"#),
        "the joining peer opens",
    );
    world.turns_to_rest();

    let declarations = storage_queryable_declarations(&world.batches_sent(&host));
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
    each_seed(|seed| {
        assert!(
        wire_complete_seen_by_pico(seed, true),
        "config complete=true must reach the wire as a complete QueryableInfo bit pico decodes as true"
    );
        assert!(
        !wire_complete_seen_by_pico(seed, false),
        "config complete=false must reach the wire as an incomplete queryable pico decodes as false \
         (RED if the storage stops handing config.complete to its queryable)"
    );
    });
}
