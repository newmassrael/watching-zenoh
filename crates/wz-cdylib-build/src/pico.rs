// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The build script of a pico C library. wz's own (`wz-capi-pico-lib`) and a repository's that pins
//! wz and builds its own library over `wz-capi-pico` under its own name both call
//! [`emit_pico_library`] and nothing else, so what links the library has one definition.

use crate::{Import, LibraryVersion, ProductVersion, SystemLibrary};

/// The system libraries a crate of the library's graph names by `#[link(name = ...)]` rather than
/// importing by DLL name, with what the graph calls of each: `getrandom` 0.2 (a dependency of the
/// SCE runtime, whose session id draws from it in a build with `std`, and of the ABI crate's tokio
/// engine) names `bcrypt` for `BCryptGenRandom` and `advapi32` for `SystemFunction036`
/// (`RtlGenRandom`) in its Windows source (`src/windows.rs`). The compiler hands the linker each
/// library a crate of the graph names, called or not, so both are written; a DLL imports a function
/// of one only where its code calls it, and the library's own entropy calls the process's generator
/// (`ProcessPrng`) by DLL name, so the cooperative library imports neither `bcrypt.dll` nor
/// these functions.
/// Every other system call of the graph names its DLL itself (`windows-sys`, `raw-dylib`), and the
/// package's check of the DLL's imports (`scripts/lib/pico_windows_package.py`) refuses a DLL this
/// list and those do not account for.
pub const PICO_NAMED_SYSTEM_LIBRARIES: &[SystemLibrary] = &[
    SystemLibrary {
        name: "bcrypt",
        dll: "bcrypt.dll",
        functions: &[Import::system("BCryptGenRandom", 16)],
    },
    SystemLibrary {
        name: "advapi32",
        dll: "advapi32.dll",
        functions: &[Import::system("SystemFunction036", 8)],
    },
];

/// The linker scripts a link of the library may read by a fixed path
/// (`crates/.cargo/capi-discard-unwind-tables.toml`), by their path in the checkout this crate is
/// compiled from, which holds the ABI crate they link: the compiler hands a script to the linker by
/// its path and cargo tracks no file it did not compile, so a script written again would leave the
/// library linked by the old one. A run-text plan is named by its content, so a new plan is a new
/// link argument and needs no entry here.
pub const PICO_LINK_SCRIPTS: &[&str] = &[concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../wz-capi-pico/link/discard-unwind-tables.ld"
)];

/// The ABI crate's statement of its ABI major and contract revision
/// (`WZ_CAPI_PICO_ABI_MAJOR`, `WZ_CAPI_PICO_ABI_REVISION`), by its path in the checkout this crate
/// is compiled from, as [`PICO_LINK_SCRIPTS`] are: the library a pinning repository builds over
/// the ABI crate is of the ABI crate's contract. The file is generated from the register of the
/// ABI (`docs/abi/capi-pico/register.toml`), and the ABI crate's `revision.rs` includes it.
pub const PICO_REVISION_SOURCE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../wz-capi-pico/src/revision_generated.rs"
);

/// The build input that names the core library the additional library (`wz-capi-pico-ext`) imports
/// from, by its library name: the package that carries the two gives it the core's name, so the
/// additional library of a renamed core imports that core. A build that names none imports from
/// [`PICO_DEFAULT_CORE`].
pub const PICO_CORE_NAME_ENV: &str = "WZ_CAPI_PICO_CORE_NAME";

/// The build input that names the additional library itself, for the SONAME of an ELF target: the
/// package that carries it under another name than its cdylib target's copies the file to
/// `lib<name>.so`, and a program records the name the SONAME gives. A build that names none takes
/// the target's.
pub const PICO_EXT_NAME_ENV: &str = "WZ_CAPI_PICO_EXT_NAME";

/// The build input that gives the library's copyright line, which the DLL's version resource
/// states as its `LegalCopyright` (`LibraryVersion::copyright`): the library's package
/// gives its maker's. A build that gives none, or an empty one, states none: the core names no
/// holder of its own.
pub const PICO_COPYRIGHT_ENV: &str = "WZ_CAPI_PICO_COPYRIGHT";

/// The build input that gives the product version, `major.minor.patch`, the library's DLL is named
/// and versioned by ([`LibraryVersion::product`]): the package that carries the library gives
/// its own version, and names the file it links and packages by the same rule. A build that
/// gives none, or an empty one, names and versions the DLL by the ABI.
pub const PICO_PRODUCT_VERSION_ENV: &str = "WZ_CAPI_PICO_PRODUCT_VERSION";

/// The product version a build input read as `std::env::var` reads it gives
/// ([`PICO_PRODUCT_VERSION_ENV`]): `None` for none and for an empty one.
///
/// # Panics
///
/// When the input is no product version ([`ProductVersion::parse`]), or is not Unicode: a DLL
/// named otherwise than its package names it is worth failing the build over.
pub fn pico_product_version(given: Result<String, std::env::VarError>) -> Option<ProductVersion> {
    match given {
        Ok(text) if text.is_empty() => None,
        Ok(text) => Some(ProductVersion::parse(&text).unwrap_or_else(|| {
            panic!(
                "wz-cdylib-build: {PICO_PRODUCT_VERSION_ENV} is `{text}`, which is no product \
                 version (major.minor.patch)"
            )
        })),
        Err(std::env::VarError::NotPresent) => None,
        Err(std::env::VarError::NotUnicode(_)) => {
            panic!("wz-cdylib-build: {PICO_PRODUCT_VERSION_ENV} is not Unicode")
        }
    }
}

/// The copyright line a build input read as `std::env::var` reads it gives
/// ([`PICO_COPYRIGHT_ENV`]): `None` for none and for an empty one.
///
/// # Panics
///
/// When the input is not Unicode, which no resource string can state.
pub fn pico_copyright(given: Result<String, std::env::VarError>) -> Option<String> {
    match given {
        Ok(line) => Some(line).filter(|line| !line.is_empty()),
        Err(std::env::VarError::NotPresent) => None,
        Err(std::env::VarError::NotUnicode(_)) => {
            panic!("wz-cdylib-build: {PICO_COPYRIGHT_ENV} is not Unicode")
        }
    }
}

/// The core library the additional library imports from when the build names none: the library
/// of `wz-capi-pico-lib`.
pub const PICO_DEFAULT_CORE: &str = "wz_capi_pico";

/// The source of `core_imports!`, the macro each block of the additional library's imports from
/// the core is written in (`wz-capi-pico-ext/src/core_view.rs`): on Windows the block names the
/// core's DLL `core` itself (`raw-dylib`, so no import library of the core is needed, by the
/// undecorated name on 32-bit x86, which is how the core exports its C functions there), and
/// elsewhere it names no library. `None` when `core` is no C identifier, as a library's name is
/// to the loader and the linker.
pub fn pico_core_imports(core: &str) -> Option<String> {
    let mut chars = core.chars();
    let first = chars.next()?;
    if !(first.is_ascii_alphabetic() || first == '_')
        || !chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return None;
    }
    Some(format!(
        r#"macro_rules! core_imports {{
    (extern "C" {{ $($items:tt)* }}) => {{
        #[cfg_attr(
            all(windows, target_arch = "x86"),
            link(name = "{core}", kind = "raw-dylib", import_name_type = "undecorated")
        )]
        #[cfg_attr(
            all(windows, not(target_arch = "x86")),
            link(name = "{core}", kind = "raw-dylib")
        )]
        extern "C" {{ $($items)* }}
    }};
}}
"#
    ))
}

/// What the build script of the additional library emits: the SONAME of the library
/// [`PICO_EXT_NAME_ENV`] names, `lib_name` (its cdylib target) when it names none
/// ([`crate::emit_c_library`]), and, in `OUT_DIR/core_imports.rs`, the macro [`pico_core_imports`]
/// writes for the core [`PICO_CORE_NAME_ENV`] names, [`PICO_DEFAULT_CORE`] when it names none.
/// On an MSVC target linked by the toolchain's own linker it emits the link without the SDK the
/// core's library has ([`crate::emit_link_without_sdk`] of [`PICO_NAMED_SYSTEM_LIBRARIES`]): the
/// additional library is without `std` in the package builds, its graph names the same system
/// libraries by `#[link]`, and it defines the C runtime the compiler's code calls for itself.
/// Returns that core's name, which a build for a target other than Windows links by.
///
/// # Panics
///
/// As [`crate::emit_c_library`] and [`crate::emit_link_without_sdk`] do, when the core's name is no
/// C identifier, and when the file cannot be written into `OUT_DIR`.
pub fn emit_pico_ext_library(lib_name: &str) -> String {
    println!("cargo:rerun-if-env-changed={PICO_EXT_NAME_ENV}");
    println!("cargo:rerun-if-env-changed={PICO_CORE_NAME_ENV}");
    crate::emit_link_without_sdk(PICO_NAMED_SYSTEM_LIBRARIES);
    let named = |env: &str, default: &str| {
        std::env::var(env)
            .ok()
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| default.to_owned())
    };
    crate::emit_c_library(&named(PICO_EXT_NAME_ENV, lib_name));
    let core = named(PICO_CORE_NAME_ENV, PICO_DEFAULT_CORE);
    let text = pico_core_imports(&core).unwrap_or_else(|| {
        panic!("wz-cdylib-build: {PICO_CORE_NAME_ENV} names `{core}`, which is no C identifier")
    });
    let out = std::path::PathBuf::from(
        std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR for a build script"),
    )
    .join("core_imports.rs");
    std::fs::write(&out, text)
        .unwrap_or_else(|err| panic!("wz-cdylib-build: {}: {err}", out.display()));
    core
}

/// The version of the pico C library `lib_name` as the ABI crate's `source` (the text of
/// [`PICO_REVISION_SOURCE`]) states it, or `None` when it does not state the major and the revision
/// once each.
pub fn pico_library_version<'a>(lib_name: &'a str, source: &str) -> Option<LibraryVersion<'a>> {
    Some(LibraryVersion {
        library: lib_name,
        major: crate::stated_u32(source, "WZ_CAPI_PICO_ABI_MAJOR")?,
        revision: crate::stated_u32(source, "WZ_CAPI_PICO_ABI_REVISION")?,
        product: None,
        copyright: None,
    })
}

/// What the build script of a pico C library emits: the SONAME of `lib<lib_name>.so`
/// ([`crate::emit_c_library`], `lib_name` the crate's library target name), on an MSVC target linked
/// by the toolchain's own linker the import libraries of [`PICO_NAMED_SYSTEM_LIBRARIES`]
/// ([`crate::emit_link_without_sdk`]), on an MSVC target the DLL's version resource of the ABI
/// crate's major and revision ([`crate::emit_version_resource`]), named and versioned by the
/// product version [`PICO_PRODUCT_VERSION_ENV`] gives ([`pico_product_version`]) where it gives
/// one, with the copyright line [`PICO_COPYRIGHT_ENV`] gives ([`pico_copyright`]) where it gives
/// one, and a link again when a script of [`PICO_LINK_SCRIPTS`] or [`PICO_REVISION_SOURCE`]
/// changes.
///
/// # Panics
///
/// As [`crate::emit_c_library`], [`crate::emit_link_without_sdk`] and
/// [`crate::emit_version_resource`] and [`pico_product_version`] do, and when
/// [`PICO_REVISION_SOURCE`] cannot be read or does not state the major and the revision once
/// each.
pub fn emit_pico_library(lib_name: &str) {
    crate::emit_c_library(lib_name);
    crate::emit_link_without_sdk(PICO_NAMED_SYSTEM_LIBRARIES);
    for script in PICO_LINK_SCRIPTS {
        println!("cargo:rerun-if-changed={script}");
    }
    println!("cargo:rerun-if-changed={PICO_REVISION_SOURCE}");
    let source = std::fs::read_to_string(PICO_REVISION_SOURCE)
        .unwrap_or_else(|err| panic!("wz-cdylib-build: {PICO_REVISION_SOURCE}: {err}"));
    let version = pico_library_version(lib_name, &source).unwrap_or_else(|| {
        panic!("wz-cdylib-build: {PICO_REVISION_SOURCE} states no ABI major and revision once each")
    });
    println!("cargo:rerun-if-env-changed={PICO_PRODUCT_VERSION_ENV}");
    let product = pico_product_version(std::env::var(PICO_PRODUCT_VERSION_ENV));
    println!("cargo:rerun-if-env-changed={PICO_COPYRIGHT_ENV}");
    let copyright = pico_copyright(std::env::var(PICO_COPYRIGHT_ENV));
    crate::emit_version_resource(&LibraryVersion {
        product,
        copyright: copyright.as_deref(),
        ..version
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A script named by a path that is not there would be no input cargo watches, and the
    /// configuration that names it would stop the link; a script a configuration names that the
    /// list leaves out would link the library by a copy cargo never sees change. A script no
    /// configuration names is no input of a link by a fixed path: the run-text list beside them is
    /// read by the Windows packaging, which makes an order file of it.
    #[test]
    fn the_link_scripts_are_those_the_link_configurations_name() {
        use std::path::{Path, PathBuf};
        let configurations = wz_codegen_build::data_dir("crates/.cargo");
        let mut named = Vec::new();
        for entry in
            std::fs::read_dir(&configurations).expect("the checkout keeps its link configurations")
        {
            let path = entry.expect("a readable entry").path();
            if path.extension().is_none_or(|ext| ext != "toml") {
                continue;
            }
            let text = std::fs::read_to_string(&path).expect("a readable configuration");
            named.extend(scripts_named(&text).into_iter().map(PathBuf::from));
        }
        assert!(
            !named.is_empty(),
            "CONTROL: no configuration names a script"
        );
        // A configuration names a script from the checkout's root, where the linker is run, and the
        // list by its place, which is held to being there.
        let root = configurations
            .ancestors()
            .nth(2)
            .expect("the configurations lie two below the root")
            .canonicalize()
            .expect("the checkout's root is there");
        let mut listed: Vec<PathBuf> = PICO_LINK_SCRIPTS
            .iter()
            .map(|script| {
                let place = Path::new(script)
                    .canonicalize()
                    .unwrap_or_else(|e| panic!("{script}: {e}"));
                place
                    .strip_prefix(&root)
                    .expect("a script of the checkout")
                    .to_path_buf()
            })
            .collect();
        named.sort();
        named.dedup();
        listed.sort();
        assert_eq!(listed, named);
    }

    /// The linker scripts a cargo configuration hands the linker, by the path it gives: the `.ld`
    /// pieces of its lines that are no comment.
    fn scripts_named(configuration: &str) -> Vec<&str> {
        configuration
            .lines()
            .filter(|line| !line.trim_start().starts_with('#'))
            .flat_map(|line| line.split(['"', ',', '=']))
            .filter(|piece| piece.ends_with(".ld"))
            .collect()
    }

    /// A script is read from the argument that hands it over, in either spelling of the option, and
    /// neither from a comment nor from the linker's own name.
    #[test]
    fn a_configurations_scripts_are_its_arguments_scripts() {
        let configuration = "# link/said.ld\nrustflags = [\"-C\", \"link-arg=-fuse-ld=bfd\", \
             \"-C\", \"link-arg=-Wl,-T,link/a.ld\", \"-Clink-arg=-Wl,--script=link/b.ld\"]\n";
        assert_eq!(scripts_named(configuration), ["link/a.ld", "link/b.ld"]);
        assert!(scripts_named("rustflags = [\"-C\", \"link-arg=-fuse-ld=bfd\"]").is_empty());
    }

    #[test]
    fn the_named_system_libraries_are_the_graphs_two() {
        let named: Vec<(&str, &str)> = PICO_NAMED_SYSTEM_LIBRARIES
            .iter()
            .map(|library| (library.name, library.dll))
            .collect();
        assert_eq!(
            named,
            [("bcrypt", "bcrypt.dll"), ("advapi32", "advapi32.dll")]
        );
        assert!(PICO_NAMED_SYSTEM_LIBRARIES
            .iter()
            .all(|library| library.functions.len() == 1));
    }

    /// The DLL's version resource is of the contract the ABI crate states, read from its one
    /// statement of each.
    #[test]
    fn the_library_version_is_the_abi_crates() {
        let source =
            std::fs::read_to_string(PICO_REVISION_SOURCE).expect("the ABI crate's revision");
        let version = pico_library_version("wz_capi_pico", &source).expect("stated once each");
        assert!(version.major >= 1);
        assert!(version.revision >= 1);
        assert_eq!(
            version.file_name(),
            format!("wz_capi_pico-{}.dll", version.major)
        );
        assert_eq!(
            pico_library_version("p", "pub const WZ_CAPI_PICO_ABI_MAJOR: u32 = 2;\n"),
            None,
            "a source with no revision gives no version"
        );
    }

    /// The macro names the core it is given in both arms of Windows, and a name the loader could not
    /// take is refused. Turned red by a link attribute that drops the name or the undecorated
    /// imports of 32-bit x86, or by a check that lets a file name through.
    #[test]
    fn the_core_imports_name_the_core_they_are_given() {
        let text = pico_core_imports("pinned_pico").expect("a C identifier is a core's name");
        assert!(text.starts_with("macro_rules! core_imports {"));
        assert!(text.contains(
            r#"link(name = "pinned_pico", kind = "raw-dylib", import_name_type = "undecorated")"#
        ));
        assert!(text.contains(r#"link(name = "pinned_pico", kind = "raw-dylib")"#));
        assert_eq!(text.matches("pinned_pico").count(), 2);
        assert!(pico_core_imports(PICO_DEFAULT_CORE).is_some());
        for bad in ["", "1core", "core-lib", "core.dll", "dir/core"] {
            assert_eq!(
                pico_core_imports(bad),
                None,
                "`{bad}` should have been refused"
            );
        }
    }

    /// A copyright line given is the library's; none given, an empty one and the library's version
    /// read from the ABI crate state none, so the core names no holder; one that is not Unicode is
    /// refused. Turned red by a default holder, or an empty line stated as a copyright.
    #[test]
    fn a_copyright_is_the_one_given_and_none_is_stated_otherwise() {
        use std::env::VarError;
        assert_eq!(
            pico_copyright(Ok("Copyright (c) 2026 a maker".to_owned())).as_deref(),
            Some("Copyright (c) 2026 a maker")
        );
        assert_eq!(pico_copyright(Err(VarError::NotPresent)), None);
        assert_eq!(pico_copyright(Ok(String::new())), None, "an empty line");
        let source =
            std::fs::read_to_string(PICO_REVISION_SOURCE).expect("the ABI crate's revision");
        let version = pico_library_version("wz_capi_pico", &source).expect("stated once each");
        assert_eq!(
            version.copyright, None,
            "the core's version names no holder"
        );
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt;
            let bad = std::ffi::OsString::from_vec(vec![0xff, 0xfe]);
            let caught =
                std::panic::catch_unwind(|| pico_copyright(Err(VarError::NotUnicode(bad))));
            assert!(caught.is_err(), "a line no resource string states");
        }
    }

    /// A product version given is the one the DLL is named and versioned by; none given and an
    /// empty one leave the ABI's; one that is no product version, or not Unicode, fails the build.
    /// The library's version read from the ABI crate gives none. Turned red by a malformed version
    /// passed on, or a default product version.
    #[test]
    fn a_product_version_is_the_one_given_and_a_malformed_one_is_refused() {
        use std::env::VarError;
        let given = pico_product_version(Ok("0.1.0".to_owned())).expect("a product version");
        assert_eq!(given.to_string(), "0.1.0");
        assert_eq!(crate::dll_file_name("x", &given), "x-0_1.dll");
        assert_eq!(pico_product_version(Err(VarError::NotPresent)), None);
        assert_eq!(
            pico_product_version(Ok(String::new())),
            None,
            "an empty one"
        );
        for bad in ["0.1", "0.1.0-rc1", "01.1.0", "x"] {
            let caught = std::panic::catch_unwind(|| pico_product_version(Ok(bad.to_owned())));
            assert!(caught.is_err(), "`{bad}` should have been refused");
        }
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt;
            let bad = std::ffi::OsString::from_vec(vec![0xff, 0xfe]);
            let caught =
                std::panic::catch_unwind(|| pico_product_version(Err(VarError::NotUnicode(bad))));
            assert!(caught.is_err(), "a version no resource string states");
        }
        let source =
            std::fs::read_to_string(PICO_REVISION_SOURCE).expect("the ABI crate's revision");
        let version = pico_library_version("wz_capi_pico", &source).expect("stated once each");
        assert_eq!(
            version.product, None,
            "the core's version gives no product's"
        );
    }

    #[test]
    fn a_file_name_is_refused_as_the_library_name() {
        let caught = std::panic::catch_unwind(|| emit_pico_library("libwz_capi_pico.so"));
        assert!(caught.is_err(), "a file name should have been refused");
    }
}
