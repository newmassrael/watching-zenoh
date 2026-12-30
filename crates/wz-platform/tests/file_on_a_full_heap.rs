// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The file door and a copy of TLS material on a heap that refuses: every piece of memory each asks
//! for is refused in turn and answered, where a read through `std::fs` and a `Clone` end the
//! program. The heap is this executable's own allocator, which is why the file is an executable of
//! its own.

// The door is a host's: an image's build has no files.
#![cfg(any(feature = "std", feature = "os-sys"))]

use wz_test_panics as _;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::path::{Path, PathBuf};

use wz_platform::file::{read, read_as_fopen, ReadRefused};
use wz_platform::tls_material::CapiTlsConfig;

thread_local! {
    /// How many more allocations this thread is given before every one is refused; `None` refuses
    /// none.
    static LEFT: Cell<Option<usize>> = const { Cell::new(None) };
}

/// The system's allocator, refusing a thread's allocations past those [`given`] lets it have.
struct CountingAllocator;

// SAFETY: every call is the system allocator's, with the arguments it was given, or a refusal
// (null), which hands out no memory. A growth is the trait's own, an `alloc` and a copy, so it is
// counted as one.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        match LEFT.try_with(Cell::get) {
            Ok(Some(0)) => return std::ptr::null_mut(),
            Ok(Some(left)) => LEFT.with(|count| count.set(Some(left - 1))),
            Ok(None) | Err(_) => {}
        }
        // SAFETY: the caller's.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        // SAFETY: the caller's.
        unsafe { System.dealloc(at, layout) }
    }
}

#[global_allocator]
static GLOBAL: CountingAllocator = CountingAllocator;

/// `run`'s answer, the calling thread given `allocations` allocations and no more while it runs.
fn given<R>(allocations: usize, run: impl FnOnce() -> R) -> R {
    LEFT.with(|left| left.set(Some(allocations)));
    let answer = run();
    LEFT.with(|left| left.set(None));
    answer
}

/// A directory of one test in the system's temporary directory, removed when dropped.
struct TestDirectory(PathBuf);

impl TestDirectory {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("wz-file-door-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&path).expect("the test's directory");
        Self(path)
    }

    /// A file of `bytes` at `name` under the directory, its path as the door takes it.
    fn file(&self, name: impl AsRef<Path>, bytes: &[u8]) -> String {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().expect("a file in the directory"))
            .expect("the file's directory");
        std::fs::write(&path, bytes).expect("the test's file");
        text_of(&path)
    }

    /// A file whose path is longer than `std` copies without the heap on a POSIX host (384 bytes)
    /// and than the plain form of a Windows path (260).
    fn far_file(&self, bytes: &[u8]) -> String {
        let part = "d".repeat(200);
        let path = self.file(Path::new(&part).join(&part).join("far.json5"), bytes);
        assert!(path.len() > 400, "{path}");
        path
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn text_of(path: &Path) -> String {
    path.to_str().expect("a UTF-8 path").to_owned()
}

/// A read is refused as `NoMemory` at each piece of memory it asks for, the path's copy and every
/// growth of the bytes, and is whole once it is given them all, for a short path and a long one.
/// Turned red by any of them taken the infallible way, as `std::fs::File::open` takes a long
/// path's copy here and every path's on Windows: the process ends on the refusal.
#[test]
fn a_read_the_heap_has_no_room_for_is_refused_at_every_allocation() {
    let directory = TestDirectory::new("refused");
    let bytes = vec![b'x'; 5000];
    let near = directory.file("near.json5", &bytes);
    let far = directory.far_file(&bytes);
    type Read = fn(&str, usize) -> Result<Vec<u8>, ReadRefused>;
    for (path, door) in [
        (&near, read as Read),
        (&near, read_as_fopen as Read),
        (&far, read as Read),
    ] {
        let mut refusals = 0;
        let whole = loop {
            match given(refusals, || door(path, usize::MAX)) {
                Err(ReadRefused::NoMemory) => refusals += 1,
                answer => break answer,
            }
        };
        assert_eq!(whole.as_deref(), Ok(bytes.as_slice()), "{path}");
        assert!(
            refusals >= 3,
            "{path}: the copy of the path and two growths of the bytes, not {refusals}"
        );
    }
}

/// A copy of a session's TLS material is refused at each part the heap has no room for, and is the
/// material whole once every part is given its room, each in a block of its own. Turned red by a part
/// copied the infallible way, which ends the process on the refusal, or by one left out of the copy.
#[test]
fn a_copy_of_tls_material_is_whole_or_refused_at_every_allocation() {
    let tls = CapiTlsConfig {
        root_ca_pem: Some(b"roots".to_vec()),
        verify_name_on_connect: true,
        connect_cert_pem: Some(b"a client's".to_vec()),
        connect_key_pem: Some(b"its key".to_vec().into()),
        listen_cert_pem: Some(b"a listener's".to_vec()),
        listen_key_pem: Some(b"its own key".to_vec().into()),
        require_client_auth: true,
        refuse_empty_roots: true,
        close_link_on_expiration: true,
        psk: Default::default(),
    };
    for allocations in 0..5 {
        assert!(
            given(allocations, || tls.try_clone()).is_none(),
            "no room for part {allocations}"
        );
    }
    let copy = given(5, || tls.try_clone()).expect("room for every part");
    assert_eq!(copy.root_ca_pem, tls.root_ca_pem);
    assert_eq!(copy.connect_cert_pem, tls.connect_cert_pem);
    assert_eq!(copy.connect_key_pem, tls.connect_key_pem);
    assert_eq!(copy.listen_cert_pem, tls.listen_cert_pem);
    assert_eq!(copy.listen_key_pem, tls.listen_key_pem);
    assert_ne!(
        copy.listen_key_pem.as_ref().map(|key| key.as_ptr()),
        tls.listen_key_pem.as_ref().map(|key| key.as_ptr()),
        "a block of its own"
    );
    assert!(copy.verify_name_on_connect && copy.require_client_auth);
    assert!(copy.refuse_empty_roots && copy.close_link_on_expiration);
}

/// A copy of a pre-shared key is refused at the key and at its name, and is whole with room for both.
/// Turned red by either copied the infallible way, or by the link's versions left out of the copy.
#[cfg(feature = "tls-psk")]
#[test]
fn a_copy_of_a_pre_shared_key_is_whole_or_refused_at_every_allocation() {
    use wz_platform::tls_material::{PskMaterial, TlsPsk};

    let tls = CapiTlsConfig {
        psk: PskMaterial::of(TlsPsk {
            key: b"0123456789abcdef".to_vec().into(),
            identity: b"wz-node".to_vec(),
            takes_tls12: true,
        }),
        ..CapiTlsConfig::default()
    };
    for allocations in 0..2 {
        assert!(given(allocations, || tls.try_clone()).is_none());
    }
    let copy = given(2, || tls.try_clone()).expect("room for both");
    assert!(copy.psk == tls.psk);
}

/// A file of exactly the bound is read whole, an empty one too, and one byte past it is refused.
/// Turned red by the bound moved by one, or by a read that answers the part it took.
#[test]
fn a_file_is_read_whole_up_to_the_bound_and_refused_past_it() {
    let directory = TestDirectory::new("bound");
    let bytes: Vec<u8> = (0..=255).cycle().take(1500).collect();
    let path = directory.file("bytes", &bytes);
    assert_eq!(read(&path, 1500).as_deref(), Ok(bytes.as_slice()));
    assert_eq!(read_as_fopen(&path, 1500).as_deref(), Ok(bytes.as_slice()));
    assert_eq!(read(&path, 1499), Err(ReadRefused::PastBound));
    assert_eq!(read(&path, 0), Err(ReadRefused::PastBound));
    let empty = directory.file("empty", b"");
    assert_eq!(read(&empty, 0).as_deref(), Ok(&[][..]));
}

/// A path that names no file that reads is `Unreadable`: none there, a directory, and one that
/// holds a NUL, which is not the file its start names. A name outside ASCII names its file. Turned
/// red by a path cut at its NUL, by a refusal without the system's number where it gave one, or by a
/// narrow open of the UTF-8 path on Windows.
#[test]
fn a_path_that_names_no_file_is_unreadable_and_one_outside_ascii_names_its_file() {
    let directory = TestDirectory::new("names");
    let path = directory.file("a", b"a");
    for (refused, numbered) in [
        (text_of(&directory.0.join("no-such-file")), true),
        (text_of(&directory.0), true),
        (format!("{path}\0b"), false),
    ] {
        for read in [read, read_as_fopen] {
            let answer = read(&refused, 8);
            assert!(
                matches!(answer, Err(ReadRefused::Unreadable(number)) if (number != 0) == numbered),
                "{refused:?}: {answer:?}"
            );
        }
    }
    let named = directory.file("\u{c124}\u{c815}-\u{e9}", b"named");
    assert_eq!(read(&named, 8).as_deref(), Ok(&b"named"[..]));
}
