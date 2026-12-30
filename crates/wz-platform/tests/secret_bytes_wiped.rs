// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! No block a secret's bytes lay in is given back holding them, read from a file or handed over.
//! The allocator that looks is this executable's own, which is why the file is an executable of
//! its own.

#![cfg(any(feature = "std", feature = "os-sys"))]

use wz_test_panics as _;

#[path = "support/freed_secret.rs"]
mod freed_secret;

use freed_secret::{left_by, FreedSecrets};
use wz_platform::secret_bytes::{SecretBytes, WipedBytes};
use wz_platform::tls_material::CapiTlsConfig;

#[global_allocator]
static GLOBAL: FreedSecrets = FreedSecrets;

const SECRET: &[u8] = b"0badc0de-5eed-0badc0de-5eed";

/// CONTROL: a plain `Vec` leaves its bytes, and so does the block one grew out of.
#[test]
fn a_plain_buffer_leaves_its_bytes() {
    assert_eq!(left_by(&[SECRET], || drop(SECRET.to_vec())), 1);
    let grown = left_by(&[SECRET], || {
        let mut bytes = SECRET.to_vec();
        bytes.reserve_exact(4096);
        bytes.fill(0);
    });
    assert_eq!(grown, 1);
    let kept = left_by(&[SECRET], || {
        SECRET.to_vec().leak();
    });
    assert_eq!(kept, 1, "never given back");
}

/// The bytes are wiped by their last holder, wherever it is a field of. Turned red by a
/// `WipedBytes` with no `Drop`.
#[test]
fn the_last_holder_of_a_secret_wipes_it() {
    let left = left_by(&[SECRET], || {
        let secret = SecretBytes::from(SECRET.to_vec());
        let tls = CapiTlsConfig {
            connect_key_pem: secret.try_clone(),
            listen_key_pem: Some(secret),
            ..CapiTlsConfig::default()
        };
        let second = tls.try_clone().expect("the heap has room");
        drop(tls);
        assert_eq!(second.listen_key_pem.as_deref(), Some(SECRET));
    });
    assert_eq!(left, 0);
}

/// The room past the bytes a buffer holds is wiped as they are. Turned red by a wipe of the length
/// alone.
#[test]
fn a_shortened_buffer_is_wiped_whole() {
    let left = left_by(&[SECRET], || {
        let mut bytes = WipedBytes::from(SECRET.to_vec());
        bytes.truncate(1);
        drop(bytes);
    });
    assert_eq!(left, 0);
}

/// A file read whole leaves none of it in the blocks the read grew out of. Turned red by a read
/// that grows a `Vec` (`wz_host_sync::file`).
#[test]
fn a_file_read_leaves_no_part_of_it() {
    let path = std::env::temp_dir().join(format!("wz-freed-secret-{}", std::process::id()));
    let mut text = SECRET.to_vec();
    text.resize(5000, b'.');
    std::fs::write(&path, &text).expect("a file");
    let named = path.to_str().expect("a UTF-8 directory");
    let left = left_by(&[SECRET], || {
        let read = wz_platform::file::read(named, 1 << 20).expect("a file that is there");
        assert_eq!(read.len(), 5000);
        drop(SecretBytes::from(read));
        assert!(
            wz_platform::file::read(named, 4000).is_err(),
            "past its most"
        );
    });
    std::fs::remove_file(&path).expect("the file is this test's");
    assert_eq!(left, 0);
}
