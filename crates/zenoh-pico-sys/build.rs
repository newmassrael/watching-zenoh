// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
// zenoh-pico-sys build.rs — builds vendored zenoh-pico as a static
// C library via the upstream CMakeLists.txt, then generates Rust FFI
// bindings via bindgen for the allowlisted symbols.
//
// Two-stage build:
//
//   1. `cmake::Config::new(vendor/zenoh-pico).build()` invokes
//      `cmake -B build -S vendor/zenoh-pico ...` + `cmake --build build`
//      + `cmake --install`. The install layout puts
//      `libzenohpico.a` under `$OUT_DIR/build/lib/` and headers under
//      `$OUT_DIR/build/include/` (CMake `install()` rule from zenoh-
//      pico's CMakeLists.txt). The `cmake` crate returns `$OUT_DIR/build`
//      as the install prefix; we emit `rustc-link-search=native=...`
//      and `rustc-link-lib=static=zenohpico` for cargo to consume.
//
//   2. `bindgen` parses `vendor/zenoh-pico/include/zenoh-pico.h`
//      (the umbrella header that pulls in everything public), follows
//      `-I` to resolve sub-headers, and emits Rust bindings into
//      `$OUT_DIR/bindings.rs`. The allowlist restricts emission to
//      symbols Layer 3 tests actually use — keeping the bindings
//      surface aligned with the auditable wire-codec set rather than
//      letting compile time / ABI surface grow with every zenoh-pico
//      internal.
//
// Allowlist (R41 walking skeleton minimum):
//   - `_z_id_t`        — zenoh-id 16-byte fixed buffer struct
//   - `_z_id_len`      — counts active bytes (trailing-zeros stripped)
//
// Each subsequent Layer 3 test round expands this allowlist by
// exactly the `_z_*_encode` / `_z_*_decode` functions it consumes —
// see R42+ carry.

use std::env;
use std::path::{Path, PathBuf};

// R311y608 — the stale-cache decision, shared with the crate so it is TESTED.
// Included rather than imported because a build script is not a member of the
// crate it builds; `src/lib.rs` carries the same file as a module, which is
// what makes `cargo test -p zenoh-pico-sys` cover it.
include!("src/cmake_cache.rs");

// The platform macro and the extra clang arguments bindgen needs for a target,
// shared with the crate for the same reason.
include!("src/platform_map.rs");

// What bindgen is told to do with the comment above each declaration, shared with the
// crate so the rule is tested.
include!("src/rustdoc_comment.rs");

// The configuration header pico's reading of a `tls/` endpoint's config is compiled with, shared
// with the crate so the rewrite is tested.
include!("src/tls_config_header.rs");

/// bindgen's callbacks: the comment above a C declaration reaches the binding's doc
/// comment through `rustdoc_safe`, so a diagram in a pico header cannot be read as a link.
#[derive(Debug)]
struct SafeComments;

impl bindgen::callbacks::ParseCallbacks for SafeComments {
    fn process_comment(&self, comment: &str) -> Option<String> {
        Some(rustdoc_safe(comment))
    }
}

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    // `dunce::canonicalize` and not `Path::canonicalize`: on Windows the standard
    // library answers with a VERBATIM path (`\\?\C:\...`), which is a legal Win32
    // path and one CMake and MSBuild do not take. The `cmake` crate hands this
    // directory to `cmake -S`, and a hosted Windows run showed MSBuild given the
    // verbatim form and failing on it. `dunce` returns the ordinary drive-letter
    // path when that names the same file and the verbatim one only when it cannot
    // (a path past the legacy length limit, a reserved name), and on every other
    // host it is `std::fs::canonicalize` unchanged.
    let zenoh_src = dunce::canonicalize(manifest_dir.join("../../vendor/zenoh-pico"))
        .expect("canonicalize vendor/zenoh-pico");
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());

    // The submodule is only READ. zenoh-pico's CMakeLists.txt writes a
    // generated header into its own source directory (`configure_file` of
    // `include/zenoh-pico.h`), so configuring the submodule in place wrote into
    // the checkout on every build -- and failed outright where the checkout is
    // mounted read-only with its products under WZ_ARTIFACT_ROOT
    // (scripts/lib/artifact-root.sh; measured by run-ci Layer Ero:
    // "Could not open file for write ... include/zenoh-pico.h.tmp: Read-only
    // file system"). CMake configures a copy in OUT_DIR instead, the same
    // remedy `scripts/build-zenoh-pico-cli.sh` applies to its own build.
    let pico_src = out_dir.join("zenoh-pico-src");
    stage_source(&zenoh_src, &pico_src);
    let include_dir = pico_src.join("include");

    // R311y608 — before anything else, throw away a build directory whose
    // cache CMake is about to DELETE. See `src/cmake_cache.rs` for what that
    // costs: every `-D` below evaporates and the install goes to /usr/local.
    discard_stale_build_dir(&out_dir.join("build"), &pico_src);

    // Stage 1: CMake build → static libzenohpico.a.
    //
    // Disable upstream test / example / tools targets — they pull in
    // additional source trees and link options unrelated to wire-
    // codec interop. The static-lib + minimal-features build keeps
    // the surface lean.
    let mut config = cmake::Config::new(&pico_src);
    config
        .define("BUILD_SHARED_LIBS", "OFF")
        .define("BUILD_EXAMPLES", "OFF")
        .define("BUILD_TESTING", "OFF")
        .define("BUILD_TOOLS", "OFF")
        .define("BUILD_INTEGRATION", "OFF")
        .define("PACKAGING", "OFF");
    // zenoh-pico's sources are UTF-8 and its MSVC build treats a warning as an error: MSVC reads a
    // source in the host's code page unless told, and on a host whose page is not UTF-8 (CP949) a
    // comment's character is C4819 and the build fails. No string literal of the tree holds a
    // character past ASCII, so the code is the same either way.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        config.cflag("/utf-8");
    }
    let dst = config.build();
    let installed_include = dst.join("include");

    // pico's reading of a `tls/` endpoint's config, compiled apart with the `tls/` link on
    // (`src/tls_config_header.rs`), and linked before the library whose maps it fills.
    let tls_include = tls_config_include(&installed_include, &out_dir);
    let target = env::var("TARGET").unwrap_or_default();
    let platform_def = platform_definition(&target).unwrap_or_else(|| {
        panic!(
            "zenoh-pico-sys: unsupported TARGET `{target}` — add the \
             matching `ZENOH_*` platform macro to src/platform_map.rs"
        )
    });
    compile_tls_config_reader(
        &pico_src,
        &[&tls_include, &installed_include, &include_dir],
        platform_def,
    );

    println!("cargo:rustc-link-search=native={}/lib", dst.display());
    println!("cargo:rustc-link-lib=static=zenohpico");

    // Stage 2: bindgen → Rust FFI bindings.
    //
    // zenoh-pico's `zenoh-pico/system/platform.h` includes the
    // CMake-generated `zenoh-pico/config.h`. CMake's `install()` step
    // copies that generated header into `<install-prefix>/include/`
    // (alongside the source-tree headers it ALSO copies). Both paths
    // resolve to identical files post-install. Point bindgen at
    // BOTH so the source-tree `#include`s and the generated
    // `config.h` both resolve.
    // Use the wz-side wrapper header that pulls in zenoh-pico.h
    // (public surface) PLUS the internal protocol headers needed for
    // codec-level Layer 3 byte-compare tests (_z_*_encode + wbuf/
    // zbuf API). The umbrella public header does not transitively
    // include the internal codec headers — Layer 3 needs them
    // explicitly. See wrapper.h.
    let main_header = manifest_dir
        .join("wrapper.h")
        .to_string_lossy()
        .into_owned();
    println!("cargo:rerun-if-changed=wrapper.h");

    // zenoh-pico's `system/common/platform.h` errors out with
    // "Unknown platform" unless ONE of the `ZENOH_<PLATFORM>` macros
    // is defined (see vendor/zenoh-pico/cmake/platforms/*.cmake;
    // CMake selects + defines the matching macro per
    // CMAKE_SYSTEM_NAME at configure time). bindgen runs clang
    // directly on the raw headers and never sees CMake's compile
    // definitions, so we have to re-derive the platform macro from
    // the cargo TARGET env var and pass it as a `-D` clang argument.
    //
    // Mapping (matches `cmake/platforms/<X>.cmake`'s
    // `ZP_PLATFORM_COMPILE_DEFINITIONS`):
    //   x86_64-unknown-linux-gnu  → ZENOH_LINUX
    //   aarch64-unknown-linux-gnu → ZENOH_LINUX
    //   *-apple-darwin            → ZENOH_MACOS
    //   *-windows-*               → ZENOH_WINDOWS
    //
    // The mapping lives in `src/platform_map.rs`, where it is tested; the
    // Windows arm was added when a hosted Windows run got past the CMake step
    // (the verbatim path, fixed above) and stopped here.
    //
    // The compiler-flavor macro (`ZENOH_COMPILER_GCC` etc.) is also
    // CMake-driven; since clang/clang++ is what bindgen uses
    // internally, pass `ZENOH_COMPILER_CLANG` so any C-side
    // #if-branches reach a consistent set of declarations.
    let bindings = bindgen::Builder::default()
        .parse_callbacks(Box::new(SafeComments))
        .header(main_header)
        .clang_arg(format!("-I{}", include_dir.display()))
        .clang_arg(format!("-I{}", installed_include.display()))
        .clang_arg(format!("-D{platform_def}"))
        .clang_arg("-DZENOH_COMPILER_CLANG")
        .clang_arg("-DZENOH_C_STANDARD=11")
        // What this target's pico headers need beyond the macro (Windows: the
        // header's inline function named `__asm__`); see `platform_map.rs`.
        .clang_args(extra_clang_args(&target))
        // Allowlist policy — see Cargo.toml + module docstring.
        // Adding a function here without a paired Layer 3 test round
        // is a violation of the "production-level surface, no auto-
        // bind sprawl" gate.
        //
        // R41 (smoke): _z_id_t + _z_id_len.
        // R42 (close codec Layer 3): + wbuf API + close encode.
        .allowlist_type("_z_id_t")
        .allowlist_function("_z_id_len")
        // R42 — close codec Layer 3 byte-compare. The wbuf is
        // zenoh-pico's growable byte-output buffer; we construct one,
        // pass to _z_close_encode, then read raw bytes via the
        // wbuf→zbuf→rptr path.
        .allowlist_type("_z_t_msg_close_t")
        .allowlist_type("_z_wbuf_t")
        .allowlist_type("_z_zbuf_t")
        .allowlist_function("_z_close_encode")
        .allowlist_function("_z_wbuf_make")
        .allowlist_function("_z_wbuf_len")
        .allowlist_function("_z_wbuf_clear")
        .allowlist_function("_z_wbuf_to_zbuf")
        .allowlist_function("_z_zbuf_clear")
        // R43 — frame + fragment Layer 3 byte-compare (VLE primitive
        // validation). Fragment uses _z_slice_t for the payload
        // (zero-cost wrap of a Rust &[u8]); Frame uses _z_zbuf_t* for
        // the payload, constructed via _z_slice_as_zbuf from a
        // _z_slice_t. _z_delete_context_t is the (deleter, context)
        // pair embedded in _z_slice_t — bindgen needs the type so
        // Rust can construct a zero-initialized non-owning slice.
        .allowlist_type("_z_t_msg_frame_t")
        .allowlist_type("_z_t_msg_fragment_t")
        .allowlist_type("_z_slice_t")
        .allowlist_type("_z_delete_context_t")
        .allowlist_function("_z_frame_encode")
        .allowlist_function("_z_fragment_encode")
        .allowlist_function("_z_slice_as_zbuf")
        // R311nx — serial-link framing codec + its COBS / CRC32 primitives.
        // The wz serial wire format (encode_frame / decode_frame, R311ns-nt)
        // mirrors these; layer3_serial_framing.rs byte-compares the wz codec
        // against the REAL pico C functions (vs the hand-derived vectors in
        // wz-codecs/tests/it/files/serial_framing.rs). serial.c / encoding.c /
        // checksum.c carry no Z_FEATURE_LINK_SERIAL guard, so the symbols are
        // in libzenohpico.a even though pico's serial LINK backend is MCU-only.
        .allowlist_function("_z_serial_msg_serialize")
        .allowlist_function("_z_serial_msg_deserialize")
        .allowlist_function("_z_cobs_encode")
        .allowlist_function("_z_cobs_decode")
        .allowlist_function("_z_crc32")
        // R44 — handshake bodies Layer 3 (scout + init + open + join).
        // scout exercises cbyte multi-bit packing without parent
        // flags; init/open/join exercise parent.S / parent.A
        // (positive + NEGATION) gating. Each codec brings a new
        // msg-struct shape (zid as fixed [u8;16], cookie as slice,
        // VLE next_sn chain).
        .allowlist_type("_z_s_msg_scout_t")
        .allowlist_type("_z_t_msg_init_t")
        .allowlist_type("_z_t_msg_open_t")
        .allowlist_type("_z_t_msg_join_t")
        .allowlist_type("z_what_t")
        .allowlist_type("z_whatami_t")
        .allowlist_function("_z_scout_encode")
        .allowlist_function("_z_init_encode")
        .allowlist_function("_z_open_encode")
        .allowlist_function("_z_join_encode")
        // The JOIN reader, whose extension callback passes over an id it does not know:
        // `layer3_join.rs` hands it a JOIN that carries wz's own.
        .allowlist_function("_z_join_decode")
        // R45 — hello codec Layer 3. _z_hello_encode is forward-
        // declared in wrapper.h (file-private in zenoh-pico's
        // message.c). The locator array is { _len, _val: *_z_locator_t };
        // empty-array case (_len=0, _val=null) is sufficient for the
        // R45 minimum Layer 3 scope (parent.L=0 and parent.L=1 with
        // zero locators). Non-empty locator construction requires
        // _z_string_t + _z_str_intmap_t setup; deferred to R45b.
        .allowlist_type("_z_s_msg_hello_t")
        .allowlist_type("_z_locator_array_t")
        .allowlist_function("_z_hello_encode")
        // R46 — payload codec Layer 3 (msg_put + msg_del). The body
        // codec writes the header byte (1 byte MID + T/E/Z flags)
        // computed from msg state, then optional embeds (timestamp +
        // encoding), optional tlv-chain (ext_entry repeat), then
        // payload (PUT only — _z_bytes_encode = VLE len + bytes).
        // _z_bytes_from_buf wraps a Rust slice into a refcounted
        // arc-slice; _z_bytes_drop releases the refcount after
        // encoding. _z_bytes_null is the zero-init helper for
        // attachment / unused slots.
        .allowlist_type("_z_msg_put_t")
        .allowlist_type("_z_msg_del_t")
        .allowlist_type("_z_bytes_t")
        .allowlist_function("_z_put_encode")
        .allowlist_function("_z_del_encode")
        .allowlist_function("_z_bytes_from_buf")
        .allowlist_function("_z_bytes_drop")
        // R47 — transport KeepAlive (empty body) for trivial Layer 3
        // expansion. KeepAlive body is 0 bytes from both sides per
        // codec_zenoh_keep_alive.scxml empty datamodel and zenoh-
        // pico's transport.c _z_keep_alive_encode (does nothing).
        .allowlist_type("_z_t_msg_keep_alive_t")
        .allowlist_function("_z_keep_alive_encode")
        // R101 — first Layer 3 byte-compare for the post-R90 codec
        // catalog. ResponseFinal is the smallest envelope authored
        // post-R90 (header + zsize request_id, no body, no
        // extensions in the upstream encode path) so it's the
        // textbook first contact for the wire-interop debt
        // accumulating from R90 / R91 / R92 / R93+R94 / R95+R96+R97
        // — see R101 atomic entry for the per-codec rollout plan.
        .allowlist_type("_z_n_msg_response_final_t")
        .allowlist_function("_z_response_final_encode")
        // R102 — PUSH Layer 3 byte-compare. PUSH is the first
        // composite-shape codec the rollout hits: header + wireexpr
        // embed (parent.N-gated suffix) + Z-gated ext-chain (qos +
        // timestamp slots) + always-present push_body (put / del
        // peek-byte dispatch). `_Z_N_QOS_DEFAULT` is an `extern const`
        // sentinel — the encoder treats `qos._val == 5` as "no qos
        // ext", so the test fixture must set `_qos._val = 5` (not
        // zero) to match the wz Push::default() shape.
        .allowlist_type("_z_n_msg_push_t")
        .allowlist_function("_z_push_encode")
        // The Push reader, whose extension callback passes over an id it does not know:
        // `layer3_push.rs` hands it a Push that carries wz's own.
        .allowlist_function("_z_push_decode")
        // R103 — OAM Layer 3 byte-compare. Self-flag-dispatch
        // variant (header.enc 2-bit field selects UNIT/ZINT/ZBUF
        // inner body); R92 wz authoring + R88 variant-default-
        // uniformity declared UNIT as the default arm. zenoh-pico's
        // `_z_oam_encode` defaults the enc field to 0=UNIT (first
        // enum variant) so default-state encode matches wz cleanly.
        .allowlist_type("_z_n_msg_oam_t")
        .allowlist_function("_z_oam_encode")
        // R104 — INTEREST envelope Layer 3 byte-compare (is_final
        // form). `_z_n_interest_encode` writes header(0x19) + id
        // VLE only when interest.flags has neither CURRENT nor
        // FUTURE (header.C=F=0 means body is absent). The default
        // state matches wz Interest::default() because R94's body
        // embed is gated on `header.C || header.F` which evaluates
        // false at the default state.
        .allowlist_type("_z_n_msg_interest_t")
        .allowlist_function("_z_n_interest_encode")
        // R105 — RESPONSE envelope Layer 3 byte-compare. Largest
        // post-R90 codec by primitive count: header + wireexpr
        // embed + Z-gated ext-chain + peek-byte variant (reply /
        // err arms). Default state requires 4 fixture patches
        // (qos default + wireexpr mapping non-local + reply
        // consolidation default + reply body _is_put=true) to
        // reach the same wire as wz Response::default(). R106
        // baked M=1 default into wz so the wireexpr mapping patch
        // is gone; R105 fixture now uses 3 patches.
        .allowlist_type("_z_n_msg_response_t")
        .allowlist_function("_z_response_encode")
        // R110e — DECLARE envelope Layer 3 byte-compare. Closes the
        // application-layer codec catalog wire-interop axis at 7/7
        // MIDs (DECLARE was the last unmodeled envelope). Default-
        // state fixture is 2-patch: (1) `_ext_qos._val = 5` matches
        // `_Z_N_QOS_DEFAULT` so `_z_declare_encode`'s qos-needed
        // check evaluates false and Z stays clear; (2)
        // `_decl._tag = 8 = _Z_DECL_FINAL` overrides the zero-init
        // tag of 0 (= _Z_DECL_KEXPR) so the inner declaration is
        // dispatched to `_z_decl_final_encode` — matching wz
        // Declare's R88 declared default arm `DeclFinal`. Wire:
        // `[0x1E, 0x1A]`.
        .allowlist_type("_z_n_msg_declare_t")
        .allowlist_function("_z_declare_encode")
        // R311y370 — DECLARE inbound DECODE path, for the storage-mgr-
        // complete-flag wz->pico witness. wz drives a StorageService
        // declare and captures the emitted DeclareQueryable off the wire;
        // pico's real C `_z_declaration_decode` then parses those bytes
        // and its `_z_decl_queryable_t._ext_queryable_info._complete`
        // is the foreign agreement that the config-driven complete bit
        // reached the wire. `_z_declaration_t` pulls in the nested
        // `_z_decl_queryable_t` / `_z_wireexpr_t` / `_z_string_t` union
        // members transitively; `_z_wbuf_write_bytes` fills a wbuf with
        // wz's bytes for `_z_wbuf_to_zbuf` to hand the decoder.
        .allowlist_type("_z_declaration_t")
        .allowlist_function("_z_declaration_decode")
        .allowlist_function("_z_wbuf_write_bytes")
        // R108b — REQUEST envelope Layer 3 byte-compare. Closes the
        // wire-interop debt on the last application-layer envelope
        // that has zenoh-pico parity. R108a fixed the latent
        // mid `value=` defect in request.scxml (wz wire first byte
        // now bakes MID 0x1C | M = 0x5C). Default-state fixture is
        // 2-patch: (1) `_ext_qos._val = 5` matches the
        // `_Z_N_QOS_DEFAULT` sentinel so request envelope's
        // `needed_exts.ext_qos` evaluates false and no qos slot is
        // emitted; (2) `_body._query._consolidation = -1` matches
        // `Z_CONSOLIDATION_MODE_DEFAULT` (= AUTO per api/constants.h
        // L188) so the inner Query's C flag stays clear. Tag stays
        // at zero-init = `_Z_REQUEST_QUERY` (first enum variant),
        // which dispatches the encoder to `_z_query_encode` —
        // matching the R88 declared default arm `Query` in wz's
        // RequestVariant.
        .allowlist_type("_z_n_msg_request_t")
        .allowlist_function("_z_request_encode")
        // R67c — ext chain Layer 3 byte-compare vs wz ExtEnvelope.
        // _z_msg_ext_t = union<unit|zint|zbuf> + header byte; the
        // builder helpers _z_msg_ext_make_* set header bits from
        // (id|M, enc-constant) per protocol/ext.c. Single-entry
        // encode via _z_msg_ext_encode(wbf, ext, has_next) — caller
        // loops with has_next=true on all but the last to emit the
        // Z (more) bit pattern matching wz tlv-chain entry-flag Z
        // termination.
        .allowlist_type("_z_msg_ext_t")
        .allowlist_type("_z_msg_ext_unit_t")
        .allowlist_type("_z_msg_ext_zint_t")
        .allowlist_type("_z_msg_ext_zbuf_t")
        .allowlist_function("_z_msg_ext_make_unit")
        .allowlist_function("_z_msg_ext_make_zint")
        .allowlist_function("_z_msg_ext_make_zbuf")
        .allowlist_function("_z_msg_ext_encode")
        .allowlist_function("_z_msg_ext_clear")
        // R297 — keyexpr intersection matcher (chunk-level forward
        // scan). Cross-validates wz-runtime-tokio's
        // `keyexpr_intersects` (R293 + R296 closure) against
        // zenoh-pico's intersects-mode chunk matcher. The forward
        // worker takes raw `(ptr, len)` slices and avoids needing
        // the `_z_keyexpr_t` / `_z_string_t` composite types in the
        // bindgen allowlist.
        .allowlist_function("_z_keyexpr_forward_intersects")
        // R311y262 — the directional INCLUDES twin (same template, same
        // signature); `keyexpr-includes` is an ACTIVE atom whose cfg-gated
        // matcher had no cross-impl witness.
        .allowlist_function("_z_keyexpr_forward_includes")
        // R311y263 — the NTP64 word COMPOSER. The wire codec for the word is proven by
        // the Push differential, but `time-ntp64` is the word AND its construction: the
        // (seconds, nanos) -> (secs << 32 | frac) layout is the half a byte-compare of an
        // already-composed word cannot reach. pico's composer is the reference.
        .allowlist_function("_z_timestamp_ntp64_from_time")
        // R299 — keyexpr canonicalization mirror. Cross-validates
        // wz-runtime-tokio's `keyexpr_canon::canonize_keyexpr` (R221
        // structural transform) against zenoh-pico's
        // `_z_keyexpr_canonize`. The status enum
        // `zp_keyexpr_canon_status_t` maps 1:1 to wz's
        // `KeyexprCanonError` variants per the wz module doc-comment
        // (`crates/wz-session-core/src/keyexpr_canon.rs:72-74`); the
        // Layer 3 fixture pins both the success-side output strings
        // and the failure-side status codes for byte-equal /
        // discriminant-equal agreement.
        .allowlist_function("_z_keyexpr_canonize")
        .allowlist_type("zp_keyexpr_canon_status_t")
        // The endpoint link table: a text read by pico's endpoint parser and judged by the
        // validators its open and its listen select a link with (link/link.c), so wz's reading
        // of the link an endpoint opens is judged by pico's code rather than by a written table
        // (wz-integration-tests, it_zenoh_pico_sys/files/endpoint_link_table.rs).
        .allowlist_type("_z_endpoint_t")
        .allowlist_function("_z_endpoint_from_string")
        .allowlist_function("_z_endpoint_clear")
        .allowlist_function("_z_endpoint_tcp_valid")
        .allowlist_function("_z_endpoint_udp_unicast_valid")
        .allowlist_function("_z_endpoint_udp_multicast_valid")
        // And the text each link keeps of it, freed as pico frees what it allocates.
        .allowlist_function("_z_endpoint_to_string")
        // And the config it kept alone, written back by the link's key table, so a reader of
        // wz's is compared with pico's on which value of a repeated key stands, where an unknown
        // key ends the reading, and which metadata and config are refused
        // (it_zenoh_pico_sys/files/layer3_udp_endpoint_keys.rs).
        .allowlist_function("_z_endpoint_config_to_string")
        .allowlist_function("z_free")
        // And the code its open and its listen answer an endpoint they refuse before a link is
        // made, which the table asks only of a row no validator of the side takes.
        .allowlist_function("_z_open_link")
        .allowlist_function("_z_listen_link")
        // bindgen layout-test surface: pin to `Debug` derivation to
        // unblock test-side equality checks against zenoh-pico's
        // typed shape.
        .derive_debug(true)
        .derive_default(true)
        .generate()
        .expect("bindgen generation");

    bindings
        .write_to_file(out_dir.join("bindings.rs"))
        .expect("write bindings.rs");

    // The reading of a `tls/` endpoint's config, bound from its header with the `tls/` link on.
    // Its types are the library's, bound above, so nothing it names is bound again here.
    bindgen::Builder::default()
        .header(
            include_dir
                .join("zenoh-pico/link/config/tls.h")
                .to_string_lossy()
                .into_owned(),
        )
        .clang_arg(format!("-I{}", tls_include.display()))
        .clang_arg(format!("-I{}", include_dir.display()))
        .clang_arg(format!("-I{}", installed_include.display()))
        .clang_arg(format!("-D{platform_def}"))
        .clang_arg("-DZENOH_COMPILER_CLANG")
        .clang_arg("-DZENOH_C_STANDARD=11")
        .clang_args(extra_clang_args(&target))
        .allowlist_function("_z_tls_config_from_strn")
        .allowlist_function("_z_tls_config_to_str")
        .allowlist_recursively(false)
        .generate()
        .expect("bindgen generation of the tls/ config reading")
        .write_to_file(out_dir.join("bindings_tls.rs"))
        .expect("write bindings_tls.rs");

    // Rerun policy: cargo watches the submodule's source tree so a
    // pin advance (or a local edit during diagnosis) triggers a
    // rebuild.
    println!("cargo:rerun-if-changed=build.rs");
    // The libclang the bindings are read with, for one who chooses it.
    println!("cargo:rerun-if-env-changed=LIBCLANG_PATH");
    println!("cargo:rerun-if-changed=src/tls_config_header.rs");
    println!("cargo:rerun-if-changed={}/include", zenoh_src.display());
    println!("cargo:rerun-if-changed={}/src", zenoh_src.display());
    println!(
        "cargo:rerun-if-changed={}/CMakeLists.txt",
        zenoh_src.display()
    );
}

/// The directory holding the configuration header pico's library was built with, with its `tls/`
/// link turned on (`with_tls_link`), for pico's reading of a `tls/` endpoint's config to be compiled
/// and bound with, searched before the library's own headers.
fn tls_config_include(installed_include: &Path, out_dir: &Path) -> PathBuf {
    let built = installed_include.join("zenoh-pico").join("config.h");
    let header = std::fs::read_to_string(&built)
        .unwrap_or_else(|e| panic!("zenoh-pico-sys: {}: {e}", built.display()));
    let on = with_tls_link(&header).unwrap_or_else(|| {
        panic!(
            "zenoh-pico-sys: {} does not turn the tls/ link off on exactly one line",
            built.display()
        )
    });
    let dir = out_dir.join("tls-config-include");
    let config_dir = dir.join("zenoh-pico");
    std::fs::create_dir_all(&config_dir)
        .unwrap_or_else(|e| panic!("zenoh-pico-sys: {}: {e}", config_dir.display()));
    std::fs::write(config_dir.join("config.h"), on)
        .unwrap_or_else(|e| panic!("zenoh-pico-sys: {}: {e}", config_dir.display()));
    dir
}

/// Compile pico's reading of a `tls/` endpoint's config, the one source of the library it needs
/// (`tls_config_header`'s), into a library
/// of its own, with the definitions pico's CMake gives each of its sources: the platform's, the
/// compiler's and the C standard's (`vendor/zenoh-pico/CMakeLists.txt` @
/// `pico_add_compile_definition(ZENOH_C_STANDARD=${CMAKE_C_STANDARD})`).
fn compile_tls_config_reader(pico_src: &Path, includes: &[&Path], platform_def: &str) {
    let mut build = cc::Build::new();
    build.file(
        pico_src
            .join("src")
            .join("link")
            .join("config")
            .join("tls.c"),
    );
    for dir in includes {
        build.include(dir);
    }
    build
        .define(platform_def, None)
        .define("ZENOH_C_STANDARD", "11");
    let compiler = build.get_compiler();
    let flavour = if compiler.is_like_msvc() {
        "ZENOH_COMPILER_MSVC"
    } else if compiler.is_like_clang() {
        "ZENOH_COMPILER_CLANG"
    } else if compiler.is_like_gnu() {
        "ZENOH_COMPILER_GCC"
    } else {
        "ZENOH_COMPILER_OTHER"
    };
    build.define(flavour, None);
    // As the library's own MSVC build is told, for the reason given where it is.
    if compiler.is_like_msvc() {
        build.flag("/utf-8");
    }
    build.compile("zenohpico_tls_config");
}

/// R311y608 — remove `build_dir` when CMake would wipe its cache anyway.
///
/// The compiler is asked of the `cc` crate exactly as the `cmake` crate asks
/// it, so the string compared here is the string that will be handed to
/// `-DCMAKE_C_COMPILER`. Anything short of that would compare a guess against
/// the value CMake actually stored.
///
/// Every failure to answer is a decision to KEEP the directory: an unreadable
/// cache, a compiler `cc` cannot resolve, a directory that is not there. The
/// asymmetry is deliberate — discarding on uncertainty costs a full
/// zenoh-pico rebuild on every invocation, while keeping on uncertainty costs
/// nothing until the compiler really does change, which is the case this
/// guard detects positively.
fn discard_stale_build_dir(build_dir: &Path, source_dir: &Path) {
    let cache_path = build_dir.join("CMakeCache.txt");
    let Ok(cache) = std::fs::read_to_string(&cache_path) else {
        return;
    };
    let Ok(tool) = cc::Build::new()
        .target(&env::var("TARGET").unwrap_or_default())
        .host(&env::var("HOST").unwrap_or_default())
        .opt_level(0)
        .try_get_compiler()
    else {
        return;
    };
    let compiler = resolve_exe(tool.path()).display().to_string();
    // The prefix the `cmake` crate will pass: it installs into `<out_dir>`,
    // where `out_dir` defaults to cargo's `OUT_DIR`. Recomputed here rather
    // than remembered, so the two cannot drift.
    let install_prefix = build_dir
        .parent()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    // CMake records the source directory with forward slashes on every host
    // (`C:/...` on Windows), so the path is compared in that spelling; the
    // backslash form would read as another source and rebuild every time.
    let source = source_dir.display().to_string().replace('\\', "/");
    if !cache_is_stale(&cache, &compiler, &install_prefix, &source) {
        return;
    }
    // SAID OUT LOUD. A silently re-run build looks like a slow one; this is
    // the only place that knows why the next few minutes are being spent, and
    // the alternative outcome (an install into /usr/local) is one a reader
    // must be able to connect back to a cause.
    println!(
        "cargo:warning=zenoh-pico-sys: discarding a cmake build directory that \
         does not describe this build (cached compiler {} vs {compiler}; cached \
         install prefix {} vs {install_prefix}; cached source {} vs {source}). \
         CMake deletes its cache when the compiler changes and re-configures \
         with zenoh-pico's DEFAULTS -- shared libs, examples, tests, and an \
         install into /usr/local -- and refuses a cache made from another source",
        cache_value(&cache, "CMAKE_C_COMPILER").unwrap_or("<unrecorded>"),
        cache_value(&cache, "CMAKE_INSTALL_PREFIX").unwrap_or("<unrecorded>"),
        cache_value(&cache, "CMAKE_HOME_DIRECTORY").unwrap_or("<unrecorded>"),
    );
    if let Err(e) = std::fs::remove_dir_all(build_dir) {
        println!("cargo:warning=zenoh-pico-sys: could not remove {build_dir:?}: {e}");
    }
}

/// Resolve a compiler name against `PATH`, exactly as the `cmake` crate does
/// before writing it into `CMAKE_C_COMPILER`.
///
/// This MIRRORS `cmake-0.1.58/src/lib.rs:1117 fn find_exe` deliberately, and
/// the mirroring is the whole point: the value in the cache is whatever that
/// function produced, so a comparison against anything else compares two
/// different things. `cc` answers a bare `cc` on this host while the cache
/// holds `/usr/lib/ccache/cc`, and a guard that compared those two would
/// discard the build directory on EVERY invocation — a full zenoh-pico
/// rebuild each time, which is a worse defect than the one being fixed.
///
/// An absolute path passes through untouched, because `Path::join` with an
/// absolute argument returns the argument.
fn resolve_exe(exe: &Path) -> PathBuf {
    env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .map(|dir| dir.join(exe))
        .find(|candidate| std::fs::metadata(candidate).is_ok())
        .unwrap_or_else(|| exe.to_owned())
}

/// Make `dst` a fresh copy of the source tree `src`, without its `.git`.
///
/// Fresh, so a file removed from the submodule does not linger in the copy and
/// get compiled. Modification times are KEPT: CMake's build directory sits
/// beside the copy and decides what to recompile by comparing an object's time
/// with its source's, so a copy stamped "now" would rebuild all of zenoh-pico
/// on every run of this script. The tree is a few megabytes; the copy is cheap
/// next to the build it feeds.
fn stage_source(src: &Path, dst: &Path) {
    if dst.exists() {
        std::fs::remove_dir_all(dst)
            .unwrap_or_else(|e| panic!("remove the stale copy {}: {e}", dst.display()));
    }
    copy_tree(src, dst);
}

/// `perms` with the owner's write bit set and nothing else widened.
#[cfg(unix)]
fn owner_writable(perms: std::fs::Permissions) -> std::fs::Permissions {
    use std::os::unix::fs::PermissionsExt;
    std::fs::Permissions::from_mode(perms.mode() | 0o200)
}

/// `perms` writable: Windows has one read-only attribute and no owner bits.
#[cfg(not(unix))]
fn owner_writable(mut perms: std::fs::Permissions) -> std::fs::Permissions {
    #[allow(clippy::permissions_set_readonly_false)]
    perms.set_readonly(false);
    perms
}

fn copy_tree(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap_or_else(|e| panic!("create {}: {e}", dst.display()));
    let entries = std::fs::read_dir(src).unwrap_or_else(|e| panic!("read {}: {e}", src.display()));
    for entry in entries {
        let entry = entry.unwrap_or_else(|e| panic!("read an entry of {}: {e}", src.display()));
        if entry.file_name() == ".git" {
            continue;
        }
        let from = entry.path();
        let to = dst.join(entry.file_name());
        // `metadata` follows a link, so a linked file or directory is copied as
        // what it names, which is what CMake would have read through it.
        let meta =
            std::fs::metadata(&from).unwrap_or_else(|e| panic!("stat {}: {e}", from.display()));
        if meta.is_dir() {
            copy_tree(&from, &to);
        } else if meta.is_file() {
            std::fs::copy(&from, &to)
                .unwrap_or_else(|e| panic!("copy {} -> {}: {e}", from.display(), to.display()));
            // The submodule's files may be read-only (worktrees share them as
            // 0444 hard links) and `copy` carries the mode over; the copy is
            // the build's to write (`configure_file` regenerates a header in it).
            std::fs::set_permissions(&to, owner_writable(meta.permissions()))
                .unwrap_or_else(|e| panic!("make {} writable: {e}", to.display()));
            let modified = meta
                .modified()
                .unwrap_or_else(|e| panic!("mtime of {}: {e}", from.display()));
            std::fs::File::options()
                .write(true)
                .open(&to)
                .and_then(|f| f.set_modified(modified))
                .unwrap_or_else(|e| panic!("keep the mtime of {}: {e}", to.display()));
        }
    }
}
