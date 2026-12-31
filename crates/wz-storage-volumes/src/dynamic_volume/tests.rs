// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use std::cell::RefCell;
use std::mem::offset_of;
use std::sync::Once;

use super::*;

/// The example volume's library, the test fixture of that name. Nothing links it, so what it is
/// built from is in no dep-info: its sources and its build script's are declared beside it.
fn example_volume() -> PathBuf {
    wz_codegen_build::data_dir("crates/wz-volume-example");
    wz_codegen_build::data_dir("crates/wz-volume-abi");
    wz_codegen_build::data_dir("crates/wz-library-abi");
    wz_codegen_build::data_dir("crates/wz-cdylib-build");
    wz_codegen_build::ensure_fixture("wz-volume-example")
}

/// The example plugin's library, declared as [`example_volume`]'s is.
fn example_plugin() -> PathBuf {
    wz_codegen_build::data_dir("crates/wz-plugin-example");
    wz_codegen_build::data_dir("crates/wz-plugin-abi");
    wz_codegen_build::data_dir("crates/wz-library-abi");
    wz_codegen_build::data_dir("crates/wz-cdylib-build");
    wz_codegen_build::ensure_fixture("wz-plugin-example")
}

/// The example volume over `root`.
fn volume_over(root: &Path) -> DynamicVolume {
    let opened = load(example_volume()).expect("the example volume loads");
    DynamicVolume::open(opened, Some(root.to_str().expect("a UTF-8 path")))
        .expect("the example takes a directory")
}

fn storage(name: &str) -> StorageConfig {
    StorageConfig::new(name, "demo/**", "wzvol_example")
}

fn ts(time: u64) -> TimestampHint {
    TimestampHint::new(time, &[0xAB, 0xCD]).unwrap()
}

fn payload(store: &dyn StorageBackend, key: Option<&str>) -> Option<Vec<u8>> {
    store.get_newest(key).unwrap().map(|data| data.payload)
}

/// The log lines written on this thread since the last call.
fn logged() -> Vec<String> {
    thread_local! {
        static LINES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }
    struct Keeping;
    impl log::Log for Keeping {
        fn enabled(&self, _: &log::Metadata<'_>) -> bool {
            true
        }
        fn log(&self, record: &log::Record<'_>) {
            LINES.with_borrow_mut(|lines| lines.push(record.args().to_string()));
        }
        fn flush(&self) {}
    }
    static SET: Once = Once::new();
    SET.call_once(|| {
        log::set_logger(&Keeping).expect("this program sets no other");
        log::set_max_level(log::LevelFilter::Info);
    });
    LINES.take()
}

#[test]
#[cfg_attr(
    miri,
    ignore = "the test hands a library to the host's dynamic loader, which the interpreter does \
              not have"
)]
fn a_missing_library_names_the_path_it_could_not_open() {
    let refused = load("/nonexistent/wz-not-a-volume.so").unwrap_err();
    assert!(matches!(refused, LibraryOpenError::Load { .. }));
    let told = refused.to_string();
    assert!(told.contains("/nonexistent/wz-not-a-volume.so"), "{told}");
}

#[test]
#[cfg_attr(
    miri,
    ignore = "the test hands a library to the host's dynamic loader, which the interpreter does \
              not have"
)]
fn a_library_without_the_entry_symbol_is_refused_by_name() {
    // The C library is there to load on every machine and is no volume.
    let refused = load("libc.so.6").unwrap_err();
    assert!(matches!(refused, LibraryOpenError::NoEntry { .. }));
    let told = refused.to_string();
    assert!(
        told.starts_with("libc.so.6 exports no `wz_volume_entry`"),
        "{told}"
    );
}

/// Turned red by one entry symbol for the two kinds: a plugin's table would be read as a volume's.
#[test]
#[cfg_attr(
    miri,
    ignore = "the test hands a library to the host's dynamic loader, which the interpreter does \
              not have"
)]
fn a_wz_plugin_so_is_not_accepted_as_a_volume() {
    let refused = load(example_plugin()).unwrap_err();
    assert!(
        matches!(refused, LibraryOpenError::NoEntry { .. }),
        "{refused}"
    );
}

#[test]
#[cfg_attr(
    miri,
    ignore = "the test loads a volume's shared library and keeps its store in the host's temporary \
              directory, neither of which the interpreter does"
)]
fn the_real_example_loads_and_declares_itself() {
    let so = example_volume();
    let opened = load(&so).unwrap();
    assert_eq!(declared_id(&opened), "wzvol_example");
    let root = tempfile::tempdir().unwrap();
    let volume = volume_over(root.path());
    assert_eq!(volume.id(), "wzvol_example");
    assert_eq!(volume.path(), so);
    assert_eq!(volume.admin_path(), Some(so.display().to_string()));
}

/// Turned red by a refusal that does not carry the library's reason, or by a close of a volume that
/// never opened.
#[test]
#[cfg_attr(
    miri,
    ignore = "the test hands a library to the host's dynamic loader, which the interpreter does \
              not have"
)]
fn a_refused_configuration_says_why_and_closes_nothing() {
    logged();
    let opened = load(example_volume()).unwrap();
    let refused = DynamicVolume::open(opened, None).unwrap_err();
    assert_eq!(refused.reason, "the configuration names no directory");
    assert_eq!(logged(), [""; 0]);
}

/// The first library of the list that opens is the volume's: one that does not open is passed over,
/// and one that refuses the configuration is not.
///
/// Turned red by the library behind the refusing one asked in its place, or by either of the two
/// told as the other.
#[cfg(feature = "adminspace-config-hotreload")]
#[test]
#[cfg_attr(
    miri,
    ignore = "the test loads a volume's shared library and keeps its store in the host's temporary \
              directory, neither of which the interpreter does"
)]
fn a_declared_library_that_refuses_its_configuration_is_told_from_one_that_does_not_load() {
    use crate::volume_build::{build_declared_volume, DeclaredVolumeError};
    use wz_storage::storage_plugin_config::VolumeDecl;

    let so = example_volume().display().to_string();
    let dir = tempfile::tempdir().unwrap();
    let next = dir.path().join("libnext.so");
    std::os::unix::fs::symlink(&so, &next).unwrap();
    let refused = build_declared_volume(&VolumeDecl {
        name: String::from("v"),
        backend: None,
        paths: Some(vec![
            String::from("/nonexistent/libvolume.so"),
            so.clone(),
            next.display().to_string(),
        ]),
        required: true,
        rest: Vec::new(),
    });
    assert_eq!(
        refused.err(),
        Some(DeclaredVolumeError::LibraryRefused {
            path: so,
            reason: String::from("the configuration names no directory"),
        })
    );
}

#[test]
#[cfg_attr(
    miri,
    ignore = "the test loads a volume's shared library and keeps its store in the host's temporary \
              directory, neither of which the interpreter does"
)]
fn the_configured_volume_round_trips_through_the_abi_and_is_durable() {
    let root = tempfile::tempdir().unwrap();
    let volume = volume_over(root.path());
    assert_eq!(
        volume.capability(),
        Capability {
            persistence: Persistence::Durable,
            history: History::Latest,
        }
    );
    let mut store = volume.create_storage(&mut storage("dyn")).unwrap();
    let mut put = |key, value: &[u8], time| store.put(key, value.to_vec(), None, ts(time)).unwrap();
    assert_eq!(put(Some("a"), b"v1", 10), StorageInsertionResult::Inserted);
    assert_eq!(put(Some("a"), b"v2", 11), StorageInsertionResult::Replaced);
    assert_eq!(put(None, b"root", 12), StorageInsertionResult::Inserted);
    assert_eq!(payload(&*store, Some("a")), Some(b"v2".to_vec()));
    drop(store);

    // Nothing in this process has it now but the volume.
    let store = volume.create_storage(&mut storage("dyn")).unwrap();
    assert_eq!(payload(&*store, Some("a")), Some(b"v2".to_vec()));
    assert_eq!(payload(&*store, None), Some(b"root".to_vec()));
    assert_eq!(
        store.get_all_entries().unwrap(),
        [(None, ts(12)), (Some(String::from("a")), ts(11))]
    );
}

#[test]
#[cfg_attr(
    miri,
    ignore = "the test loads a volume's shared library and keeps its store in the host's temporary \
              directory, neither of which the interpreter does"
)]
fn the_encoding_and_zid_round_trip_across_the_boundary() {
    let root = tempfile::tempdir().unwrap();
    let volume = volume_over(root.path());
    let stored = StoredData {
        payload: b"body".to_vec(),
        encoding: Some(EncodingHint {
            packed_id: 0x2B,
            schema: Some(b"application/json".to_vec()),
        }),
        timestamp: TimestampHint::new(0xDEAD_BEEF, &[1, 2, 3, 4]).unwrap(),
    };
    let mut store = volume.create_storage(&mut storage("enc")).unwrap();
    let StoredData {
        payload,
        encoding,
        timestamp,
    } = stored.clone();
    store.put(Some("k"), payload, encoding, timestamp).unwrap();
    drop(store);
    let store = volume.create_storage(&mut storage("enc")).unwrap();
    assert_eq!(store.get(Some("k")).unwrap(), [stored]);
}

/// Turned red by a text that ends at its first NUL: the key would be another key, and the schema
/// another schema.
#[test]
#[cfg_attr(
    miri,
    ignore = "the test loads a volume's shared library and keeps its store in the host's temporary \
              directory, neither of which the interpreter does"
)]
fn a_text_with_a_nul_inside_crosses_whole() {
    let root = tempfile::tempdir().unwrap();
    let volume = volume_over(root.path());
    let mut store = volume.create_storage(&mut storage("nul")).unwrap();
    let encoding = EncodingHint {
        packed_id: 1,
        schema: Some(b"a\0b".to_vec()),
    };
    store
        .put(Some("a\0b"), b"v".to_vec(), Some(encoding.clone()), ts(1))
        .unwrap();
    store.put(Some("a"), b"w".to_vec(), None, ts(2)).unwrap();
    drop(store);
    let store = volume.create_storage(&mut storage("nul")).unwrap();
    let kept = store.get_newest(Some("a\0b")).unwrap().unwrap();
    assert_eq!(kept.payload, b"v");
    assert_eq!(kept.encoding, Some(encoding));
    assert_eq!(payload(&*store, Some("a")), Some(b"w".to_vec()));
}

#[test]
#[cfg_attr(
    miri,
    ignore = "the test loads a volume's shared library and keeps its store in the host's temporary \
              directory, neither of which the interpreter does"
)]
fn a_delete_crosses_the_abi_and_does_not_come_back() {
    let root = tempfile::tempdir().unwrap();
    let volume = volume_over(root.path());
    let mut store = volume.create_storage(&mut storage("del")).unwrap();
    store.put(Some("a"), b"v".to_vec(), None, ts(1)).unwrap();
    for key in ["a", "absent"] {
        assert_eq!(
            store.delete(Some(key), ts(2)).unwrap(),
            StorageInsertionResult::Deleted
        );
    }
    drop(store);
    let store = volume.create_storage(&mut storage("del")).unwrap();
    assert!(store.get_all_entries().unwrap().is_empty());
}

/// Turned red by a write the volume refused told as done, or served: the volume opened again would
/// not have it.
#[test]
#[cfg_attr(
    miri,
    ignore = "the test loads a volume's shared library and keeps its store in the host's temporary \
              directory, neither of which the interpreter does"
)]
fn a_put_the_volume_refuses_is_reported_and_not_served() {
    let root = tempfile::tempdir().unwrap();
    let volume = volume_over(root.path());
    let mut store = volume.create_storage(&mut storage("refuse")).unwrap();
    store.put(Some("a"), b"v1".to_vec(), None, ts(1)).unwrap();

    // The store's directory goes, so the volume's own write fails, for a superuser too.
    std::fs::remove_dir_all(root.path().join("refuse")).unwrap();
    assert!(store.put(Some("a"), b"v2".to_vec(), None, ts(2)).is_err());
    assert_eq!(payload(&*store, Some("a")), Some(b"v1".to_vec()));
    assert!(store.put(Some("b"), b"new".to_vec(), None, ts(3)).is_err());
    assert_eq!(payload(&*store, Some("b")), None);
}

/// What was stored is where the volume keeps it, read past the table and the host's mirror.
///
/// Turned red by a write the mirror alone took.
#[test]
#[cfg_attr(
    miri,
    ignore = "the test loads a volume's shared library and keeps its store in the host's temporary \
              directory, neither of which the interpreter does"
)]
fn the_volumes_own_files_confirm_the_host_called_through_the_table() {
    let root = tempfile::tempdir().unwrap();
    let volume = volume_over(root.path());
    let mut store = volume.create_storage(&mut storage("count")).unwrap();
    let files = || {
        std::fs::read_dir(root.path().join("count"))
            .unwrap()
            .count()
    };
    assert_eq!(files(), 0);
    store.put(Some("a"), b"v".to_vec(), None, ts(1)).unwrap();
    store.put(Some("b"), b"v".to_vec(), None, ts(2)).unwrap();
    assert_eq!(files(), 2);
}

/// Two volumes of one library keep to the root each was opened over.
///
/// Turned red by a library that keeps its root in a `static`: both would write under the second's.
#[test]
#[cfg_attr(
    miri,
    ignore = "the test loads a volume's shared library and keeps its store in the host's temporary \
              directory, neither of which the interpreter does"
)]
fn two_volumes_of_one_library_keep_their_own_roots() {
    let (one, two) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let volumes = [volume_over(one.path()), volume_over(two.path())];
    let mut stores = volumes
        .each_ref()
        .map(|volume| volume.create_storage(&mut storage("s")).unwrap());
    for (store, value) in stores.iter_mut().zip([b"one", b"two"]) {
        store.put(Some("a"), value.to_vec(), None, ts(1)).unwrap();
    }
    drop(stores);
    drop(volumes);
    for (root, value) in [(&one, b"one"), (&two, b"two")] {
        let store = volume_over(root.path())
            .create_storage(&mut storage("s"))
            .unwrap();
        assert_eq!(payload(&*store, Some("a")), Some(value.to_vec()));
    }
}

/// A volume is closed once, after the last of its stores was dropped, though the host let go of the
/// volume first.
///
/// Turned red by a store that does not hold its volume, or by a volume closed twice or never.
#[test]
#[cfg_attr(
    miri,
    ignore = "the test loads a volume's shared library and keeps its store in the host's temporary \
              directory, neither of which the interpreter does"
)]
fn a_volume_is_closed_once_after_the_last_of_its_stores() {
    logged();
    let root = tempfile::tempdir().unwrap();
    let line = |did: &str| format!("`wzvol_example`: {did} over {}", root.path().display());
    let volume = volume_over(root.path());
    assert_eq!(logged(), [line("opened")]);
    let first = volume.create_storage(&mut storage("first")).unwrap();
    let mut second = volume.create_storage(&mut storage("second")).unwrap();
    drop(volume);
    drop(first);
    second.put(Some("a"), b"v".to_vec(), None, ts(1)).unwrap();
    assert_eq!(logged(), [""; 0]);
    drop(second);
    assert_eq!(logged(), [line("closed")]);
}

/// The space has what a volume states of itself, and what it promises where it states nothing.
///
/// Turned red by a host that does not ask it, or that has nothing for a library of the first shape.
#[test]
#[cfg_attr(
    miri,
    ignore = "the test loads a volume's shared library and keeps its store in the host's temporary \
              directory, neither of which the interpreter does"
)]
fn a_volume_states_itself_or_what_it_promises() {
    let root = tempfile::tempdir().unwrap();
    let mut volume = volume_over(root.path());
    let stated = json5::parse(&volume.admin_status("9.9.9")).unwrap();
    let text = |text: &str| json5::Json5Value::String(text.to_owned());
    assert_eq!(
        stated.get("root"),
        Some(&text(root.path().to_str().unwrap()))
    );
    assert_eq!(
        stated.get("version"),
        Some(&text(env!("CARGO_PKG_VERSION")))
    );
    volume.calls.status = None;
    assert_eq!(
        volume.admin_status("9.9.9"),
        volume.capability().to_admin_json()
    );
}

/// Turned red by a value handed on as the library wrote it, or by one that is no JSON taken.
#[test]
fn what_a_volume_states_is_read_before_it_is_handed_on() {
    let read = |value: Option<&[u8]>| {
        let line = Said {
            key: None,
            value: value.map(<[u8]>::to_vec),
        };
        as_json("v", &line)
    };
    assert_eq!(read(Some(b"{\"a\": 1}")).as_deref(), Some("{\"a\":1}"));
    assert_eq!(read(Some(b"{\"a\":1},\"b\"")), None);
    assert_eq!(read(Some(b"")), None);
    assert_eq!(read(Some(b"\xff")), None);
    assert_eq!(read(None), None);
}

/// What a store told of, as the mirror has it.
fn mirrored(told: &[*const StoredEntry]) -> Mirror {
    let mut mirror = Mirror::new();
    let mut taking = Taking {
        storage: "s",
        mirror: &mut mirror,
    };
    let ctx: *mut c_void = ptr::from_mut(&mut taking).cast();
    for said in told {
        // SAFETY: nothing else reaches `taking`, and the records are the test's.
        assert_eq!(unsafe { take(ctx, *said) }, OK);
    }
    mirror
}

/// Turned red by a host that reads past what an older library knows of a record: the fields behind
/// it hold what no one wrote.
#[test]
fn a_record_is_read_as_far_as_the_library_knows_it() {
    let timestamp = ts(1);
    let mut entry = record(Some("a"), b"v", None, &timestamp);
    entry.has_encoding = 1;
    entry.encoding_schema = Text {
        ptr: ptr::without_provenance(1),
        len: usize::MAX,
    };
    entry.ts_zid = ptr::without_provenance(1);
    entry.size = offset_of!(StoredEntry, encoding_schema) as u32;
    let mirror = mirrored(&[&entry]);
    let data = &mirror[&Some(String::from("a"))];
    assert_eq!(data.payload, b"v");
    assert_eq!(data.encoding.as_ref().unwrap().schema, None);
    assert_eq!(data.timestamp, TimestampHint::new(1, &[]).unwrap());
}

/// Turned red by a record that ends the process or the listing, or that is served under a key the
/// volume did not say.
#[test]
fn a_record_that_cannot_be_served_is_left_out_and_said() {
    logged();
    let timestamp = ts(1);
    let served = |key| record(Some(key), b"v", None, &timestamp);
    let garbled = StoredEntry {
        key: Text {
            ptr: b"\xff".as_ptr(),
            len: 1,
        },
        ..served("garbled")
    };
    let long = StoredEntry {
        ts_zid: [7u8; 17].as_ptr(),
        ts_zid_len: 17,
        ..served("long")
    };
    let mirror = mirrored(&[&served("a"), &garbled, &long, &served("b")]);
    let keys: Vec<_> = mirror.keys().map(Option::as_deref).collect();
    assert_eq!(keys, [Some("a"), Some("b")]);
    let said =
        |why: &str| format!("wz dynamic volume: a value held for storage `s` is not served: {why}");
    assert_eq!(
        logged(),
        [
            said("its key is not UTF-8"),
            said("the id in its timestamp is longer than an id is")
        ]
    );
}
