// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
// wz-tls-mbedtls build.rs -- with `vendored`, builds the pinned Mbed TLS (vendor/mbedtls, with
// vendor/tf-psa-crypto as its crypto library) through its own CMake under this crate's
// configuration, then compiles the channel's C side (csrc/wz_tls.c) against it. The two must
// share one configuration: the C side reads Mbed TLS structures, whose layout the configuration
// decides, so both see the same MBEDTLS_CONFIG_FILE and TF_PSA_CRYPTO_CONFIG_FILE.
//
// Without `vendored` nothing is built here: the image compiles csrc/wz_tls.c in its own build,
// against the Mbed TLS its platform carries, and links both.

use std::env;
use std::path::{Path, PathBuf};

use wz_cdylib_build::{archive_defines, import_library, links_without_sdk, Import, Machine};

/// The libraries Mbed TLS's CMake installs, in link order: TLS, then X.509, then the crypto
/// library both use.
const LIBRARIES: [&str; 3] = ["mbedtls", "mbedx509", "tfpsacrypto"];

/// The process's random number generator, which the C side's entropy source calls on Windows
/// (`mbedtls_platform_get_entropy` in csrc/wz_tls.c). No import library of the Windows SDK has it,
/// so every Windows link takes this one.
const ENTROPY_IMPORTS: (&str, &[Import]) =
    ("bcryptprimitives.dll", &[Import::system("ProcessPrng", 8)]);

/// The system's C runtime (the UCRT) as the C side calls it, by the API sets the system exports it
/// through: Mbed TLS's certificate and PEM readers compare and copy strings and format a
/// certificate's names (`snprintf`, which the UCRT's `<stdio.h>` inlines into
/// `__stdio_common_vsprintf`), and its arena's debug reports write to the error stream. A link by
/// the toolchain's own linker with no library of Visual Studio or the SDK (the pico C library
/// without `std`, `crates/.cargo/capi-nostd.toml`) takes these, so the DLL imports no C runtime DLL
/// of Visual Studio's; another link takes the C runtime of its own. What the C side calls of Visual
/// Studio's own runtime (`strchr`, `strstr`, the buffer security check, x86's 64-bit helpers)
/// `wz-msvc-runtime` defines.
const UCRT_IMPORTS: [(&str, &[Import]); 2] = [
    (
        "api-ms-win-crt-string-l1-1-0.dll",
        &[
            Import::c("strcmp"),
            Import::c("strncmp"),
            Import::c("strncpy"),
        ],
    ),
    (
        "api-ms-win-crt-stdio-l1-1-0.dll",
        &[
            Import::c("__acrt_iob_func"),
            Import::c("__stdio_common_vfprintf"),
            Import::c("__stdio_common_vsprintf"),
        ],
    ),
];

const TLS_CONFIG: &str = "wz_tls_mbedtls_config.h";
const CRYPTO_CONFIG: &str = "wz_tls_crypto_config.h";

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("set by cargo"));
    for watched in ["csrc", "config"] {
        println!(
            "cargo:rerun-if-changed={}",
            manifest_dir.join(watched).display()
        );
    }
    if env::var_os("CARGO_FEATURE_VENDORED").is_none() {
        return;
    }

    let source = |path: &str| {
        dunce::canonicalize(manifest_dir.join(path))
            .unwrap_or_else(|e| panic!("{path}: {e} (is the submodule checked out?)"))
    };
    let mbedtls = source("../../vendor/mbedtls");
    let crypto = source("../../vendor/tf-psa-crypto");
    let config = source("config");
    let csrc = source("csrc");
    // A submodule that was never initialised is an empty directory, which CMake reads as a
    // project with no CMakeLists.txt; say what is missing instead.
    for tree in [&mbedtls, &crypto] {
        assert!(
            tree.join("CMakeLists.txt").is_file(),
            "{} is empty: run `git submodule update --init vendor/mbedtls vendor/tf-psa-crypto`",
            tree.display()
        );
    }
    println!(
        "cargo:rerun-if-changed={}",
        mbedtls.join("library").display()
    );
    println!("cargo:rerun-if-changed={}", crypto.join("core").display());

    // RSA is the host's (feature `rsa`): the configuration headers and the C side read this one
    // macro, so the library and the channel are built to the same answer.
    let rsa = env::var_os("CARGO_FEATURE_RSA").is_some();
    // QUIC's packet protection (feature `quic`): the C side's calls and the cipher mode of a
    // header mask, which only an image with a QUIC link pays for.
    let quic = env::var_os("CARGO_FEATURE_QUIC").is_some();
    // Pre-shared keys over TLS 1.3 (feature `psk`): the mode of a key with the ephemeral exchange
    // beside it, which only an image whose links take a pre-shared key pays for.
    let psk = env::var_os("CARGO_FEATURE_PSK").is_some();
    // Datagram sessions (feature `dtls`, which takes `psk`): DTLS 1.2 with TLS 1.2's key exchange
    // of a key and its suite, its cookies and its replay window, which only an image with a
    // `dtls/` link pays for.
    let dtls = env::var_os("CARGO_FEATURE_DTLS").is_some();
    // A stream's key on TLS 1.2 and its one suite (feature `psk-legacy-suite`, which takes `psk`):
    // TLS 1.2's exchange of a key beside TLS 1.3's, which only an image whose peers may speak no
    // other pays for. TLS 1.2's exchange of a key is built for it and for datagrams alike.
    let legacy = env::var_os("CARGO_FEATURE_PSK_LEGACY_SUITE").is_some();
    let tls12_psk = dtls || legacy;

    let mut cmake_config = cmake::Config::new(&mbedtls);
    if rsa {
        cmake_config.cflag("-DWZ_TLS_RSA=1");
    }
    if quic {
        cmake_config.cflag("-DWZ_TLS_QUIC=1");
    }
    if psk {
        cmake_config.cflag("-DWZ_TLS_PSK=1");
    }
    if dtls {
        cmake_config.cflag("-DWZ_TLS_DTLS=1");
    }
    if legacy {
        cmake_config.cflag("-DWZ_TLS_PSK_LEGACY=1");
    }
    if tls12_psk {
        cmake_config.cflag("-DWZ_TLS_TLS12_PSK=1");
    }
    // The cmake crate writes a Visual Studio build's Release flags itself, as the C compiler's flags
    // less every optimisation flag (cmake 0.1, `set_compiler`: "this *overrides* things like the
    // optimization flags"), so an MSVC build of Mbed TLS was compiled without optimisation in every
    // profile, its byte swaps calls of the C runtime's functions rather than instructions. Stated
    // here, the Release flags are CMake's own for MSVC; the C runtime and the build's definitions
    // stay in the flags of every configuration, where the cmake crate puts them too.
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        cmake_config.define("CMAKE_C_FLAGS_RELEASE", "/O2 /Ob2 /DNDEBUG");
    }
    // Where nothing unwinds, the C carries no unwind tables either, as the Rust side carries
    // none. The profile's debug information still describes the frames: with it the compiler
    // writes them to .debug_frame, which a debugger reads from the split debug file. CMake's
    // Release type, named below, asks for no debug information, so it is asked for here.
    let no_unwind = wz_cdylib_build::target_drops_c_unwind_tables();
    if no_unwind {
        for flag in wz_cdylib_build::no_unwind_c_flags() {
            cmake_config.cflag(flag);
        }
        if env::var("DEBUG").as_deref() == Ok("true") {
            cmake_config.cflag("-g");
        }
    }
    // A library whose Rust is compiled with Control Flow Guard's checks compiles its C with them.
    println!("cargo:rerun-if-env-changed=CARGO_ENCODED_RUSTFLAGS");
    let guarded = wz_cdylib_build::target_c_control_flow_guard();
    if guarded {
        cmake_config.cflag(wz_cdylib_build::CONTROL_FLOW_GUARD_C_FLAG);
    }
    // A shared library bound when it is loaded has its C call an import as its Rust does.
    let no_plt = wz_cdylib_build::target_c_no_plt();
    if no_plt {
        cmake_config.cflag(wz_cdylib_build::NO_PLT_C_FLAG);
    }
    // Only this crate's Rust and the channel's C call this C.
    let hidden = wz_cdylib_build::target_c_hides_its_symbols();
    if hidden {
        cmake_config.cflag(wz_cdylib_build::HIDDEN_C_FLAG);
    }
    // The C's debug information names the directories of the build by the tokens the library's Rust
    // is remapped to, so the symbols the link writes hold no path of the build.
    let path_maps = wz_cdylib_build::target_c_path_map_flags(&[&manifest_dir, &mbedtls, &crypto]);
    for flag in &path_maps {
        cmake_config.cflag(wz_cdylib_build::cmake_flags_word(flag));
    }
    // Installed in OUT_DIR, where the crate's tests find the library by `env!("OUT_DIR")`: a build
    // script that only links can be stood in for by a `links` override, and an environment value it
    // printed would change what the crate compiles to.
    let out = PathBuf::from(env::var("OUT_DIR").expect("set by cargo"));
    // Configured from nothing each time this script runs. Where the directory holds the cache of an
    // earlier run that found its C compiler by another name, CMake drops the cache and configures
    // again without the definitions below, and then looks for the crypto library in its own tree.
    match std::fs::remove_dir_all(out.join("build")) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => panic!("{}: {e}", out.join("build").display()),
    }
    let dst = cmake_config
        .out_dir(&out)
        .define("TF_PSA_CRYPTO_DIR", &crypto)
        .define("MBEDTLS_CONFIG_FILE", config.join(TLS_CONFIG))
        .define("TF_PSA_CRYPTO_CONFIG_FILE", config.join(CRYPTO_CONFIG))
        .define("ENABLE_PROGRAMS", "OFF")
        .define("ENABLE_TESTING", "OFF")
        // The generated sources are committed at the pinned revision; regenerating them would
        // need Python packages a build host does not have.
        .define("GEN_FILES", "OFF")
        // Upstream's warnings are upstream's; a newer compiler must not stop this build on them.
        .define("MBEDTLS_FATAL_WARNINGS", "OFF")
        .define("TF_PSA_CRYPTO_FATAL_WARNINGS", "OFF")
        .define("USE_SHARED_MBEDTLS_LIBRARY", "OFF")
        .define("USE_STATIC_MBEDTLS_LIBRARY", "ON")
        // The handshake's arithmetic is what the channel costs; build it optimised in every
        // cargo profile, as the image's build does.
        .profile("Release")
        .build();
    refuse_aes_by_tables_alone(&dst);

    let include = dst.join("include");
    let mut channel = cc::Build::new();
    // Named from the package's directory, where cargo runs this script: the cc crate names an object
    // by a digest of its source's directory, which the linker copies into the library's symbols.
    channel
        .file("csrc/wz_tls.c")
        .file("csrc/wz_tls_sha256.c")
        .include(&csrc)
        .include(&config)
        .include(&include)
        .define("MBEDTLS_CONFIG_FILE", Some(quoted(TLS_CONFIG).as_str()))
        .define(
            "TF_PSA_CRYPTO_CONFIG_FILE",
            Some(quoted(CRYPTO_CONFIG).as_str()),
        );
    if rsa {
        channel.define("WZ_TLS_RSA", Some("1"));
    }
    if quic {
        channel.define("WZ_TLS_QUIC", Some("1"));
    }
    if psk {
        channel.define("WZ_TLS_PSK", Some("1"));
    }
    if dtls {
        channel.define("WZ_TLS_DTLS", Some("1"));
    }
    if legacy {
        channel.define("WZ_TLS_PSK_LEGACY", Some("1"));
    }
    if tls12_psk {
        channel.define("WZ_TLS_TLS12_PSK", Some("1"));
    }
    // The cc crate gives the channel the profile's debug information itself.
    if no_unwind {
        for flag in wz_cdylib_build::no_unwind_c_flags() {
            channel.flag(flag);
        }
    }
    if guarded {
        channel.flag(wz_cdylib_build::CONTROL_FLOW_GUARD_C_FLAG);
    }
    if no_plt {
        channel.flag(wz_cdylib_build::NO_PLT_C_FLAG);
    }
    if hidden {
        channel.flag(wz_cdylib_build::HIDDEN_C_FLAG);
    }
    for flag in &path_maps {
        channel.flag(flag);
    }
    channel.compile("wz_tls");
    let archives: Vec<PathBuf> = LIBRARIES
        .iter()
        .map(|library| dst.join("lib").join(format!("{library}.lib")))
        .chain([dst.join("wz_tls.lib")])
        .collect();
    wz_cdylib_build::target_c_names_by_token(&archives);
    compile_aes_paths(&crypto, &config, &csrc, &include);
    emit_system_imports(Path::new(&env::var("OUT_DIR").expect("set by cargo")));

    for lib_dir in ["lib", "lib64"] {
        let dir = dst.join(lib_dir);
        if dir.is_dir() {
            println!("cargo:rustc-link-search=native={}", dir.display());
        }
    }
    for library in LIBRARIES {
        println!("cargo:rustc-link-lib=static={library}");
    }
    // The headers and configuration an image compiling against this build would need.
    println!("cargo:include={}", include.display());
    println!("cargo:config={}", config.display());
}

/// The functions of the crypto library that compute AES and GCM's multiplication by the processor's
/// instructions, on a target whose configuration (`MBEDTLS_AESNI_C`, `MBEDTLS_AESCE_C` in
/// `config/wz_tls_crypto_config.h`) asks for them; none on a target whose AES is the tables.
fn aes_instruction_functions(arch: &str, os: &str) -> &'static [&'static str] {
    match arch {
        "x86" | "x86_64" => &["mbedtls_aesni_crypt_ecb", "mbedtls_aesni_gcm_mult"],
        "aarch64" if matches!(os, "linux" | "android" | "macos" | "ios") => {
            &["mbedtls_aesce_crypt_ecb", "mbedtls_aesce_gcm_mult"]
        }
        _ => &[],
    }
}

/// Stop a build whose crypto library, installed in `dst`, has no AES by the processor's
/// instructions on a target that has them. The library compiles their file to nothing when its
/// configuration or the compiler leaves them out, and every test still passes on the tables, whose
/// lookups tell of the key by their time.
fn refuse_aes_by_tables_alone(dst: &Path) {
    let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let asked = aes_instruction_functions(&arch, &os);
    if asked.is_empty() {
        return;
    }
    let library = ["lib", "lib64"]
        .iter()
        .flat_map(|dir| {
            ["libtfpsacrypto.a", "tfpsacrypto.lib"].map(|file| dst.join(dir).join(file))
        })
        .find(|path| path.is_file())
        .unwrap_or_else(|| panic!("no crypto library installed in {}", dst.display()));
    let archive = std::fs::read(&library).expect("the library just installed is readable");
    for function in asked {
        assert!(
            archive_defines(&archive, function),
            "{} defines no {function}: AES on {arch} would run by table lookups alone \
             (MBEDTLS_AESNI_C, MBEDTLS_AESCE_C, MBEDTLS_HAVE_ASM in config/{CRYPTO_CONFIG})",
            library.display()
        );
    }
}

/// The archive `tests/aes_paths.rs` calls AES by each path through (`csrc/aes_paths.c`), linked into
/// this package's integration tests and nothing else. On Linux alone, where those tests run: a
/// library built for another host compiles nothing a test needs.
fn compile_aes_paths(crypto: &Path, config: &Path, csrc: &Path, include: &Path) {
    println!(
        "cargo:rerun-if-changed={}",
        crypto.join("drivers/builtin/src").display()
    );
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("linux") {
        return;
    }
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("set by cargo"));
    let path = |tables: bool| {
        let mut build = cc::Build::new();
        build
            .cargo_metadata(false)
            .warnings(false)
            .opt_level(2)
            .file(csrc.join("aes_paths.c"))
            .include(config)
            .include(include)
            .define(
                "TF_PSA_CRYPTO_CONFIG_FILE",
                Some(quoted(CRYPTO_CONFIG).as_str()),
            );
        for dir in [
            "drivers/builtin/src",
            "drivers/builtin/include",
            "include",
            "core",
            "dispatch",
            "extras",
            "platform",
            "utilities",
        ] {
            build.include(crypto.join(dir));
        }
        if tables {
            build.define("WZ_TLS_AES_TABLE_PATH", None);
        }
        build
    };
    for (tables, name) in [(false, "wz_aes_library"), (true, "wz_aes_tables")] {
        path(tables).out_dir(out_dir.join(name)).compile(name);
        println!(
            "cargo:rustc-link-arg-tests={}",
            out_dir.join(name).join(format!("lib{name}.a")).display()
        );
    }
}

/// On an MSVC target, the import libraries of the system functions the C side calls, written to
/// `out_dir` and linked by name. They are import libraries and not the compiler's `raw-dylib`
/// imports because their callers are C: on x86 a C caller names a C function with the underscore
/// C gives it (`__imp__strncpy`), which the import entry a `raw-dylib` declaration makes does not
/// define, and an import library states that symbol and has the loader read the bare name
/// (`wz_cdylib_build::import_library`).
fn emit_system_imports(out_dir: &Path) {
    println!("cargo:rerun-if-env-changed=RUSTC_LINKER");
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let machine = Machine::of_arch(&arch)
        .unwrap_or_else(|| panic!("wz-tls-mbedtls: no import library is made for {arch}"));
    let without_sdk = env::var("RUSTC_LINKER").is_ok_and(|linker| links_without_sdk(&linker));
    let dir = out_dir.join("system-imports");
    std::fs::create_dir_all(&dir).expect("the build's output directory is writable");
    let ucrt: &[(&str, &[Import])] = if without_sdk { &UCRT_IMPORTS } else { &[] };
    for (dll, functions) in std::iter::once(&ENTROPY_IMPORTS).chain(ucrt) {
        let name = dll.strip_suffix(".dll").expect("a DLL's file name");
        std::fs::write(
            dir.join(format!("{name}.lib")),
            import_library(machine, dll, functions),
        )
        .expect("the build's output directory is writable");
        println!("cargo:rustc-link-lib=dylib={name}");
    }
    println!("cargo:rustc-link-search=native={}", dir.display());
}

/// `name` as a C string literal, the form `#include MBEDTLS_CONFIG_FILE` takes.
fn quoted(name: &str) -> String {
    format!("\"{name}\"")
}
