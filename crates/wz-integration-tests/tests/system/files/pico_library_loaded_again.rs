// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a program that opens and closes the pico C library by name holds (`dlopen`, `dlclose`).
//!
//! The library keeps memory past its sessions for the next one, and nothing gives it back: the
//! function an ELF image runs as it is unloaded is run as its process ends too, while the program's
//! other threads may still be in the library. So the library stays loaded
//! (`wz_cdylib_build::emit_c_library`), and a program that opens it again finds what it kept.

use std::collections::BTreeSet;
use std::process::{Command, Stdio};

use libloading::os::unix::{Library, RTLD_LOCAL, RTLD_NOW};
use wz_integration_tests::bounded::BoundedOutput as _;
use wz_integration_tests::common::wz_capi_pico_cdylib;

/// pico's `Z_OK`.
const Z_OK: i8 = 0;

/// An owned value of the C API, as a C program allocates one: storage the library writes, larger
/// and at least as aligned as any such value the library has.
#[repr(C, align(16))]
struct Owned([u8; 1024]);

/// An owned or moved value, as the exports take it.
type Handle = *mut Owned;

/// Set in the child that opens the library, whose memory is its own alone.
const CHILD: &str = "WZ_LIBRARY_LOADED_AGAIN_CHILD";

/// How often the child opens and closes the library.
const LOADS: usize = 8;

/// The bytes this process maps of no file, which hold what a library keeps, and the starts of the
/// mappings of the library file `name`.
fn mapped(name: &str) -> (usize, BTreeSet<usize>) {
    let maps = std::fs::read_to_string("/proc/self/maps").expect("the system lists them");
    let mut anonymous = 0;
    let mut image = BTreeSet::new();
    for line in maps.lines() {
        let mut words = line.split_whitespace();
        let (from, to) = words
            .next()
            .and_then(|range| range.split_once('-'))
            .expect("a line starts with its range");
        let at = |hex| usize::from_str_radix(hex, 16).expect("an address");
        match words.nth(4) {
            None => anonymous += at(to) - at(from),
            Some(path) if path.ends_with(name) => {
                image.insert(at(from));
            }
            Some(_) => {}
        }
    }
    (anonymous, image)
}

/// Open the library, make and drop one config of its pools, and close it.
fn load_once(path: &std::path::Path) {
    // SAFETY: the library's initialisers are the C library's own, as a C program runs them; each
    // export is called as the pico headers declare it, on storage larger than any owned value; and
    // nothing of the library is used past the close.
    unsafe {
        let library = Library::open(Some(path), RTLD_NOW | RTLD_LOCAL).expect("the library opens");
        let default: unsafe extern "C" fn(Handle) -> i8 =
            *library.get(b"z_config_default\0").expect("an export");
        let moved: unsafe extern "C" fn(Handle) -> Handle =
            *library.get(b"z_config_move\0").expect("an export");
        let dropped: unsafe extern "C" fn(Handle) =
            *library.get(b"z_config_drop\0").expect("an export");
        let mut config = Owned([0; 1024]);
        assert_eq!(default(&mut config), Z_OK);
        dropped(moved(&mut config));
        library.close().expect("the library closes");
    }
}

/// A program that opens and closes the library again and again maps after the last time what it
/// mapped after the first. Turned red by a link without `nodelete`: each load then leaves behind
/// the memory the one before it kept.
#[test]
#[ignore = "opens the wz-capi-pico cdylib of its lane's form; run by run-ci Layer E, whose \
            ignored-test sweep carries no --skip token this file matches"]
fn a_library_opened_again_and_again_keeps_what_one_load_keeps() {
    let path = wz_capi_pico_cdylib();
    if std::env::var_os(CHILD).is_none() {
        let test = wz_codegen_build::libtest_name!(
            a_library_opened_again_and_again_keeps_what_one_load_keeps
        );
        let out = Command::new(std::env::current_exe().expect("this test binary"))
            .args([
                "--exact",
                &test,
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(CHILD, "1")
            .stdin(Stdio::null())
            .output_bounded()
            .expect("run the test in a child");
        let printed = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        print!("{printed}");
        assert!(
            out.status.success() && printed.contains("test result: ok. 1 passed;"),
            "the child did not pass:\n{printed}"
        );
        return;
    }
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .expect("a file name");
    // Read once before it is compared, so the reading's own memory is there from the first.
    let _ = mapped(name);
    let (before, _) = mapped(name);
    load_once(&path);
    let (first, image) = mapped(name);
    for _ in 1..LOADS {
        load_once(&path);
    }
    let (last, image_after) = mapped(name);
    println!("mapped of no file: {before} before, {first} after one load, {last} after {LOADS}");
    assert!(
        first > before,
        "CONTROL: the library keeps memory of a load"
    );
    assert_eq!(last, first, "a load after the first keeps nothing more");
    assert!(!image.is_empty(), "the library stays loaded past its close");
    assert_eq!(image_after, image, "and is the one opened first");
}
