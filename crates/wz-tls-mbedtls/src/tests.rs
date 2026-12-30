// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Two sessions of this crate against each other over an in-memory pipe: the handshake, the pin,
//! the data both ways, and what the arena held.

use core::cell::RefCell;
use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard, Once};
use std::vec::Vec;

use wz_session_core::credential_identity::zid_from_spki_der;

use crate::channel::{
    arena_peak, arena_peak_reset, key_store, make_identity_der, pem, start, Identity, IdentitySlot,
    Io, PemLabel, Role, Session, Step, TlsError, Transport, Want, MADE_CERT_DER_MAX,
    MADE_KEY_DER_MAX,
};

/// The library keeps process-wide state with no lock (the profile has one thread), and the test
/// harness runs tests on several: each test holds this for as long as it uses the library.
static LIBRARY: Mutex<()> = Mutex::new(());
static STARTED: Once = Once::new();

pub(crate) fn library() -> MutexGuard<'static, ()> {
    let guard = LIBRARY
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    STARTED.call_once(|| {
        let arena: &'static mut [u8] = std::vec![0u8; 512 << 10].leak();
        start(arena).expect("the library starts on its arena");
    });
    guard
}

/// A base64 token decodes as zenoh-pico's link decodes a key's base64 value: line breaks inside
/// it, and spaces before one, are passed over, a token of no bytes is no bytes, and a byte outside
/// the alphabet or a quad left unfinished refuses. Turned red by a decoder that refuses a line
/// break inside the token or takes a byte outside the alphabet.
#[cfg(feature = "alloc")]
#[test]
fn a_base64_token_decodes_as_picos_link_reads_it() {
    let decode_base64 =
        |token: &[u8]| crate::channel::decode_base64(token).expect("the heap has room");
    assert_eq!(
        decode_base64(b"U0VTU0lPTg==").as_deref(),
        Some(b"SESSION".as_slice())
    );
    assert_eq!(
        decode_base64(b"U0VT\r\nU0lP  \nTg==\n").as_deref(),
        Some(b"SESSION".as_slice())
    );
    assert_eq!(decode_base64(b"").as_deref(), Some(b"".as_slice()));
    assert_eq!(decode_base64(b"U0VT!0lPTg=="), None);
    assert_eq!(
        decode_base64(b"U0VTU0lPTg="),
        None,
        "a quad left unfinished"
    );
}

/// The library's SHA-256 over two parts is the SHA-256 of the two joined, wherever they are cut,
/// as FIPS 180-2's examples state it: "abc", the empty input, and the 56-byte message that ends
/// one block. Turned red by a hash that drops a part, or hashes the parts apart.
#[test]
fn sha256_of_two_parts_is_sha256_of_both_joined() {
    use crate::sha256::sha256_two;
    let abc: [u8; 32] = [
        0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae, 0x22,
        0x23, 0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61, 0xf2, 0x00,
        0x15, 0xad,
    ];
    assert_eq!(sha256_two(b"abc", b""), abc);
    assert_eq!(sha256_two(b"", b"abc"), abc);
    assert_eq!(sha256_two(b"a", b"bc"), abc);
    let empty: [u8; 32] = [
        0xe3, 0xb0, 0xc4, 0x42, 0x98, 0xfc, 0x1c, 0x14, 0x9a, 0xfb, 0xf4, 0xc8, 0x99, 0x6f, 0xb9,
        0x24, 0x27, 0xae, 0x41, 0xe4, 0x64, 0x9b, 0x93, 0x4c, 0xa4, 0x95, 0x99, 0x1b, 0x78, 0x52,
        0xb8, 0x55,
    ];
    assert_eq!(sha256_two(b"", b""), empty);
    let message = b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
    let (head, tail) = message.split_at(20);
    assert_eq!(
        sha256_two(head, tail),
        [
            0x24, 0x8d, 0x6a, 0x61, 0xd2, 0x06, 0x38, 0xb8, 0xe5, 0xc0, 0x26, 0x93, 0x0c, 0x3e,
            0x60, 0x39, 0xa3, 0x3c, 0xe4, 0x59, 0x64, 0xff, 0x21, 0x67, 0xf6, 0xec, 0xed, 0xd4,
            0x19, 0xdb, 0x06, 0xc1,
        ]
    );
}

/// One direction of the pipe, and the largest single write that crossed it: the session writes a
/// record at a time, so that is the largest record.
#[derive(Default)]
struct Ring {
    bytes: RefCell<VecDeque<u8>>,
    max_write: RefCell<usize>,
}

/// One end of the pipe.
struct End<'a> {
    out: &'a Ring,
    inn: &'a Ring,
}

impl Transport for End<'_> {
    fn send(&self, buf: &[u8]) -> Io {
        self.out.bytes.borrow_mut().extend(buf);
        let mut max = self.out.max_write.borrow_mut();
        *max = (*max).max(buf.len());
        Io::Done(buf.len())
    }

    fn recv(&self, buf: &mut [u8]) -> Io {
        let mut bytes = self.inn.bytes.borrow_mut();
        if bytes.is_empty() {
            return Io::WouldBlock;
        }
        let n = buf.len().min(bytes.len());
        for (slot, byte) in buf.iter_mut().zip(bytes.drain(..n)) {
            *slot = byte;
        }
        Io::Done(n)
    }
}

/// Drive both handshakes until both are done.
fn handshake<'a>(
    client: &mut Session<'_, End<'a>>,
    client_end: &End<'a>,
    server: &mut Session<'_, End<'a>>,
    server_end: &End<'a>,
) {
    let (mut client_done, mut server_done) = (false, false);
    for _ in 0..64 {
        if !client_done {
            client_done = client
                .handshake(client_end)
                .expect("the client's handshake")
                == Step::Done(());
        }
        if !server_done {
            server_done = server
                .handshake(server_end)
                .expect("the server's handshake")
                == Step::Done(());
        }
        if client_done && server_done {
            return;
        }
    }
    panic!("the handshake did not finish: client {client_done}, server {server_done}");
}

/// The `SubjectPublicKeyInfo` of a self-signed certificate this crate wrote, found by walking
/// its DER: Certificate -> TBSCertificate -> the seventh element (version, serial, signature,
/// issuer, validity, subject, subjectPublicKeyInfo).
fn spki_of(cert: &[u8]) -> &[u8] {
    /// The (header length, content length) of the DER element at the front of `der`.
    fn element(der: &[u8]) -> (usize, usize) {
        let first = der[1] as usize;
        if first < 0x80 {
            return (2, first);
        }
        let n = first & 0x7f;
        let len = der[2..2 + n]
            .iter()
            .fold(0usize, |len, b| (len << 8) | *b as usize);
        (2 + n, len)
    }
    let (head, _) = element(cert);
    let tbs = &cert[head..];
    let (head, _) = element(tbs);
    let mut at = &tbs[head..];
    for _ in 0..6 {
        let (head, len) = element(at);
        at = &at[head + len..];
    }
    let (head, len) = element(at);
    &at[..head + len]
}

/// `der` armoured as PEM ([`pem`]), NUL-terminated as [`Identity::from_pem`] reads it.
fn pem_text(label: PemLabel, der: &[u8]) -> std::ffi::CString {
    let mut text = std::string::String::new();
    pem(label, der, |line| {
        text.push_str(&std::format!("{line}\n"));
    });
    std::ffi::CString::new(text).expect("PEM has no NUL")
}

/// An identity made to be provisioned, written as PEM and read back the way a provisioned node
/// reads its files, is the identity that was made: the same certificate, and the zid its key names.
/// Two made identities are two keys.
#[test]
fn a_made_identity_read_back_from_its_pem_proves_the_zid_its_certificate_names() {
    let _library = library();
    let (mut cert, mut key) = ([0u8; MADE_CERT_DER_MAX], [0u8; MADE_KEY_DER_MAX]);
    let (cert_der, key_der) =
        make_identity_der(c"CN=wz-test", &mut cert, &mut key).expect("an identity is made");
    let (cert_der, key_der) = (cert_der.to_vec(), key_der.to_vec());
    assert_eq!(key_der[0], 0x30, "the key is a DER SEQUENCE (SEC1)");
    let read = Identity::from_pem(
        &pem_text(PemLabel::Certificate, &cert_der),
        &pem_text(PemLabel::EcPrivateKey, &key_der),
    )
    .expect("the made identity reads back from its PEM");
    assert_eq!(
        read.certificate_der(),
        cert_der.as_slice(),
        "the same certificate"
    );
    assert_eq!(
        read.zid(),
        zid_from_spki_der(spki_of(&cert_der)),
        "the zid the certificate's key names"
    );
    let (mut other_cert, mut other_key) = ([0u8; MADE_CERT_DER_MAX], [0u8; MADE_KEY_DER_MAX]);
    let (other, _) = make_identity_der(c"CN=wz-test", &mut other_cert, &mut other_key)
        .expect("a second identity is made");
    assert_ne!(
        other,
        cert_der.as_slice(),
        "each made identity is its own key"
    );
}

#[test]
fn an_identity_names_the_zid_of_its_certificates_key() {
    let _library = library();
    let id = Identity::generate(c"CN=wz-test").expect("an identity");
    assert_eq!(
        id.zid(),
        zid_from_spki_der(spki_of(id.certificate_der())),
        "the session core's derivation, over the key the certificate carries"
    );
    assert!(
        id.certificate_der().len() < 400,
        "a self-signed P-256 certificate"
    );
}

#[test]
fn both_ends_prove_their_keys_and_each_names_the_others_zid() {
    let _library = library();
    let client_id = Identity::generate(c"CN=wz-client").expect("the client's identity");
    let server_id = Identity::generate(c"CN=wz-server").expect("the server's identity");
    let (to_server, to_client) = (Ring::default(), Ring::default());
    let client_end = End {
        out: &to_server,
        inn: &to_client,
    };
    let server_end = End {
        out: &to_client,
        inn: &to_server,
    };

    arena_peak_reset();
    let mut client = Session::open(Role::Client, &client_id).expect("a client session");
    let mut server = Session::open(Role::Server, &server_id).expect("a server session");
    handshake(&mut client, &client_end, &mut server, &server_end);

    assert_eq!(client.peer_zid(), Ok(server_id.zid()));
    assert_eq!(server.peer_zid(), Ok(client_id.zid()));
    assert_eq!(
        client.suite().and_then(|s| s.to_str().ok()),
        Some("TLS1-3-AES-128-GCM-SHA256")
    );

    let hello = [0x5au8; 1024];
    assert_eq!(client.write(&client_end, &hello), Ok(Step::Done(1024)));
    let mut got = Vec::new();
    let mut buf = [0u8; 300];
    while got.len() < hello.len() {
        match server.read(&server_end, &mut buf).expect("a read") {
            Step::Done(n) => got.extend_from_slice(&buf[..n]),
            Step::Wait(want) => panic!("the record is all there, yet the read waits: {want:?}"),
        }
    }
    assert_eq!(got, hello);
    assert_eq!(
        server.read(&server_end, &mut buf),
        Ok(Step::Wait(Want::Read))
    );

    client.close_notify(&client_end);
    assert_eq!(
        server.read(&server_end, &mut buf),
        Ok(Step::Done(0)),
        "the end of the session"
    );

    let (peak, blocks) = arena_peak().expect("this build measures the arena");
    std::println!(
        "two sessions: arena peak {peak} B in {blocks} blocks; largest record {} B to the \
         server, {} B to the client",
        to_server.max_write.borrow(),
        to_client.max_write.borrow()
    );
    // A TLS 1.3 record: 5 bytes of header, the content (at most a device's send buffer, 1,500), its
    // 1-byte inner content type, and the 16-byte AEAD tag.
    let record_max = 5 + 1500 + 1 + 16;
    for (direction, ring) in [("to the client", &to_client), ("to the server", &to_server)] {
        assert!(
            *ring.max_write.borrow() <= record_max,
            "every record {direction} fits a device's 1,500-byte send buffer"
        );
    }
}

/// A slot is filled once: a make that fails leaves it to a later fill, and a fill after the one
/// that made the identity is refused.
#[test]
fn an_identity_slot_fills_once_and_a_failed_fill_leaves_it_empty() {
    let _library = library();
    let slot: &'static IdentitySlot =
        std::boxed::Box::leak(std::boxed::Box::new(IdentitySlot::new()));
    assert!(slot.from_pem(c"not a certificate", c"not a key").is_err());
    slot.generate(c"CN=wz-slot")
        .expect("a failed fill leaves the slot to the next");
    assert!(matches!(slot.generate(c"CN=wz-slot"), Err(TlsError::State)));
    let again = std::ffi::CString::new("CN=wz-slot").expect("no NUL");
    assert!(matches!(
        slot.from_pem(&again, &again),
        Err(TlsError::State)
    ));
}

/// Two threads that fill one slot at once make one identity: one fill lends it and the other is
/// refused, not lent the winner's.
#[cfg(feature = "host-lock")]
#[test]
fn two_threads_filling_one_identity_slot_make_one_identity() {
    use std::sync::Barrier;

    let _library = library();
    let slot: &'static IdentitySlot =
        std::boxed::Box::leak(std::boxed::Box::new(IdentitySlot::new()));
    let start = Barrier::new(2);
    let fill = || {
        start.wait();
        slot.generate(c"CN=wz-slot-race").map(Identity::zid)
    };
    let (one, other) = std::thread::scope(|scope| {
        let one = scope.spawn(fill);
        let other = scope.spawn(fill);
        (
            one.join().expect("the first fill"),
            other.join().expect("the second fill"),
        )
    });
    match (one, other) {
        (Ok(_), Err(TlsError::State)) | (Err(TlsError::State), Ok(_)) => {}
        both => panic!("one fill makes the identity and the other is refused: {both:?}"),
    }
}

/// PSA's key store keeps no slots of its own: it takes them from the arena as keys are made, so the
/// library's static memory holds no store and the arena is the one bound on the keys a program
/// holds. Made past the slots it holds, the store holds more slots, the arena's use rises with
/// them, and the keys leave the store with their identities.
#[test]
fn the_key_store_takes_its_slots_from_the_arena_as_keys_are_made() {
    let _library = library();
    let before = key_store();
    let made = before.slots.saturating_sub(before.keys).saturating_add(1);
    arena_peak_reset();
    let (arena_before, _) = arena_peak().expect("the build measures the arena");
    let identities: Vec<Identity> = (0..made)
        .map(|_| Identity::generate(c"CN=wz-key-store").expect("the arena has room for the keys"))
        .collect();
    let held = key_store();
    let (arena_held, _) = arena_peak().expect("the build measures the arena");
    assert!(
        held.keys >= before.keys.saturating_add(made),
        "{made} identities hold a key each: {before:?} then {held:?}"
    );
    assert!(
        held.slots > before.slots,
        "a store of fixed size: {made} keys past its free slots did not grow it ({before:?} then \
         {held:?})"
    );
    assert!(
        arena_held > arena_before,
        "the keys took nothing of the arena: {arena_before} then {arena_held}"
    );
    drop(identities);
    assert_eq!(
        key_store().keys,
        before.keys,
        "each identity's key leaves the store with it"
    );
}

/// The configuration `vendored` builds the library with, for a host.
const HOST_CRYPTO_CONFIG: &str = include_str!("../config/wz_tls_crypto_config.h");

/// The Kconfig of each Zephyr image that builds the channel, by the image's name.
const ZEPHYR_CHANNEL_IMAGES: [(&str, &str); 5] = [
    (
        "zephyr-tls-fit",
        include_str!("../../../deploy/zephyr-tls-fit/prj.conf"),
    ),
    (
        "zephyr-tls-loopback",
        include_str!("../../../deploy/zephyr-tls-loopback/prj.conf"),
    ),
    (
        "zephyr-admin-loopback",
        include_str!("../../../deploy/zephyr-admin-loopback/prj.conf"),
    ),
    (
        "zephyr-admin-node t2g_client_tls",
        include_str!("../../../deploy/zephyr-admin-node/overlays/t2g_client_tls.conf"),
    ),
    (
        "zephyr-admin-node qemu_admin_fixed_tls",
        include_str!("../../../deploy/zephyr-admin-node/overlays/qemu_admin_fixed_tls.conf"),
    ),
];

/// Whether `text` holds `line` as a line of its own.
fn states(text: &str, line: &str) -> bool {
    text.lines().any(|l| l.trim() == line)
}

/// AES's round tables are constants of the image in every build of the channel: the configuration
/// `vendored` builds with and each Zephyr image that wants AES state it, so no build computes
/// them into zeroed static memory before its first record.
#[test]
fn every_build_of_the_channel_keeps_aes_round_tables_as_constants() {
    assert!(
        states(HOST_CRYPTO_CONFIG, "#define MBEDTLS_AES_ROM_TABLES"),
        "the vendored configuration computes AES's tables into RAM"
    );
    for (image, conf) in ZEPHYR_CHANNEL_IMAGES {
        assert!(
            states(conf, "CONFIG_PSA_WANT_KEY_TYPE_AES=y"),
            "{image} no longer wants AES: drop it from this list"
        );
        assert!(
            states(conf, "CONFIG_MBEDTLS_AES_ROM_TABLES=y"),
            "{image} computes AES's tables into RAM"
        );
    }
}

/// The archive named one of `files` (its Unix and its MSVC name) in `dir`, read whole.
/// The directory the build script installed the TLS library in: the `lib` or `lib64` of its
/// `OUT_DIR`, the one that holds the library.
fn installed_library_dir() -> std::path::PathBuf {
    let out = std::path::Path::new(env!("OUT_DIR"));
    ["lib", "lib64"]
        .iter()
        .map(|dir| out.join(dir))
        .find(|dir| dir.join("libmbedtls.a").is_file() || dir.join("mbedtls.lib").is_file())
        .unwrap_or_else(|| panic!("no TLS library installed in {}", out.display()))
}

fn archive_in(dir: &std::path::Path, files: [&str; 2]) -> Vec<u8> {
    let path = files
        .iter()
        .map(|file| dir.join(file))
        .find(|path| path.is_file())
        .unwrap_or_else(|| panic!("none of {files:?} in {}", dir.display()));
    std::fs::read(path).expect("an archive the build wrote is readable")
}

/// A host build draws its random bytes from the operating system's generator for each request,
/// with no DRBG and no entropy module of the library's built: the source the build names, the
/// configuration and what the libraries define agree (CONTROL: each index is read). Turned red by
/// a configuration that builds a DRBG again (`MBEDTLS_CTR_DRBG_C`, or
/// `MBEDTLS_PSA_CRYPTO_EXTERNAL_RNG` left out of `config/wz_tls_crypto_config.h`), or a channel
/// that no longer supplies the generator (`mbedtls_psa_external_get_random`, `csrc/wz_tls.c`).
#[test]
fn a_host_build_reads_the_os_generator_and_builds_no_drbg() {
    assert_eq!(crate::RNG_SOURCE, crate::RngSource::Os);
    assert!(states(
        HOST_CRYPTO_CONFIG,
        "#define MBEDTLS_PSA_CRYPTO_EXTERNAL_RNG"
    ));
    let crypto = archive_in(
        &installed_library_dir(),
        ["libtfpsacrypto.a", "tfpsacrypto.lib"],
    );
    assert!(
        wz_cdylib_build::archive_defines(&crypto, "psa_generate_random"),
        "CONTROL: the crypto library's index"
    );
    for drbg in [
        "mbedtls_ctr_drbg_seed",
        "mbedtls_ctr_drbg_random",
        "mbedtls_entropy_func",
    ] {
        assert!(!wz_cdylib_build::archive_defines(&crypto, drbg), "{drbg}");
    }
    let channel = archive_in(
        std::path::Path::new(env!("OUT_DIR")),
        ["libwz_tls.a", "wz_tls.lib"],
    );
    assert!(
        wz_cdylib_build::archive_defines(&channel, "wz_tls_session_open"),
        "CONTROL: the channel's index"
    );
    assert!(wz_cdylib_build::archive_defines(
        &channel,
        "mbedtls_psa_external_get_random"
    ));
}

/// An MCU image draws its random bytes from a DRBG of the library's over the entropy its TRNG's
/// driver injects: a build that is not of the pinned library names that source, and each Zephyr
/// image that builds the channel states the DRBG and hands the library no generator of its own.
/// Turned red by an image that turns the DRBG off or states an external generator, or a source of
/// such a build other than the injected entropy (`RngSource::of_build`).
#[test]
fn an_mcu_build_draws_from_a_drbg_over_the_entropy_its_platform_injects() {
    assert_eq!(
        crate::RngSource::of_build(false),
        crate::RngSource::InjectedEntropy
    );
    for (image, conf) in ZEPHYR_CHANNEL_IMAGES {
        assert!(
            states(conf, "CONFIG_MBEDTLS_PSA_CRYPTO_LEGACY_RNG=y"),
            "{image} has no DRBG over its entropy"
        );
        assert!(
            !states(conf, "CONFIG_MBEDTLS_PSA_CRYPTO_EXTERNAL_RNG=y"),
            "{image} hands the library a generator of its own"
        );
    }
}

/// The functions of `csrc/wz_tls.c` that call `callee`, by the name of the definition each call
/// stands in; comment lines are not calls.
fn channel_functions_calling(callee: &str) -> std::collections::BTreeSet<&'static str> {
    const CHANNEL: &str = include_str!("../csrc/wz_tls.c");
    let mut function = "";
    let mut calling = std::collections::BTreeSet::new();
    for line in CHANNEL.lines() {
        // A definition starts in the first column with its type, its name and its parameters; a
        // declaration ends at its semicolon.
        if line.starts_with(|c: char| c.is_ascii_alphabetic()) && !line.ends_with(';') {
            if let Some((head, _)) = line.split_once('(') {
                function = head.rsplit([' ', '*']).next().unwrap_or(head);
            }
        }
        let code = line.trim_start();
        if !code.starts_with("/*") && !code.starts_with('*') && code.contains(callee) {
            calling.insert(function);
        }
    }
    calling
}

/// The channel writes DER only where it makes an identity: a key is named by the zid of the
/// SubjectPublicKeyInfo its certificate holds, read in place, and the public half of a PKCS#8 RSA
/// key is set by reading again the PKCS#1 key it holds, so an image that makes no identity links
/// no key or certificate writer. Turned red by a writer called from any other function of
/// `csrc/wz_tls.c` (CONTROL: the two makers are found, each by the writer it calls).
#[test]
fn only_the_making_of_an_identity_writes_der() {
    assert_eq!(
        channel_functions_calling("mbedtls_x509write_"),
        std::collections::BTreeSet::from(["make_self_signed"]),
        "CONTROL: the certificate a generated identity is self-signed in is written"
    );
    assert_eq!(
        channel_functions_calling("mbedtls_pk_write_"),
        std::collections::BTreeSet::from(["wz_tls_identity_make_der"]),
        "CONTROL: a made identity's key is written for its owner's file"
    );
    assert!(channel_functions_calling("mbedtls_asn1_write_").is_empty());
}

/// ES256 by the library's PSA Crypto against signatures `ring` made: a genuine one verifies, and a
/// changed message, a changed signature, another key and a point off the curve verify nothing.
#[cfg(feature = "es256")]
mod es256 {
    use super::{library, pem_text};
    use crate::channel::{
        make_identity_der, Identity, PemLabel, MADE_CERT_DER_MAX, MADE_KEY_DER_MAX,
    };
    use crate::es256::{random_echo, PsaEs256, PsaSigner};
    use wz_command_seal::{zid_of_point, Es256, Es256Signer, RingEs256, RingSigner};

    #[test]
    fn a_signature_ring_made_verifies_and_any_change_does_not() {
        let _library = library();
        let signer = RingSigner::generate().expect("a key");
        let other = RingSigner::generate().expect("another key");
        let message = b"the Sig_structure of a sealed command";
        let signature = signer.sign(message).expect("signs");
        let point = signer.point();
        assert!(PsaEs256.verify(&point, message, &signature));

        assert!(!PsaEs256.verify(&point, b"another message", &signature));
        let mut flipped = signature;
        flipped[10] ^= 0x01;
        assert!(!PsaEs256.verify(&point, message, &flipped));
        assert!(!PsaEs256.verify(&other.point(), message, &signature));
        let mut off_curve = point;
        off_curve[64] ^= 0x01;
        assert!(!PsaEs256.verify(&off_curve, message, &signature));
        // CONTROL: the genuine signature still verifies after the refusals, so a refusal left no
        // key slot behind.
        assert!(PsaEs256.verify(&point, message, &signature));
    }

    /// The signer over an identity's key signs what `ring` and the library both verify under the
    /// point it names, and that point names the identity's zid: a generated identity, which signs
    /// with its own PSA key, and a parsed one, which signs with a copy made for the call. Red if a
    /// node sealed its replies with a key other than the one its secure channel proves, or a
    /// signature did not verify as ES256.
    #[test]
    fn an_identitys_signer_signs_es256_under_the_key_of_its_zid() {
        let _library = library();
        let generated = Identity::generate(c"CN=wz-test").expect("an identity");
        let (mut cert, mut key) = ([0u8; MADE_CERT_DER_MAX], [0u8; MADE_KEY_DER_MAX]);
        let (cert_der, key_der) =
            make_identity_der(c"CN=wz-test", &mut cert, &mut key).expect("an identity is made");
        let parsed = Identity::from_pem(
            &pem_text(PemLabel::Certificate, cert_der),
            &pem_text(PemLabel::EcPrivateKey, key_der),
        )
        .expect("the made identity reads back from its PEM");
        let message = b"the Sig_structure of a sealed reply";
        for identity in [&generated, &parsed] {
            let signer = PsaSigner::new(identity).expect("a P-256 identity signs");
            let point = signer.point();
            assert_eq!(zid_of_point(&point), identity.zid(), "the key of its zid");
            let signature = signer.sign(message).expect("signs");
            assert!(RingEs256.verify(&point, message, &signature));
            assert!(PsaEs256.verify(&point, message, &signature));
            assert!(!RingEs256.verify(&point, b"another message", &signature));
            // A second signature, after the first one's key slot was given back.
            let again = signer.sign(message).expect("signs again");
            assert!(RingEs256.verify(&point, message, &again));
        }
        assert_ne!(
            PsaSigner::new(&generated).map(|signer| signer.point()),
            PsaSigner::new(&parsed).map(|signer| signer.point()),
            "two identities are two keys"
        );
    }

    #[test]
    fn an_echo_is_drawn_from_the_library_and_two_differ() {
        let _library = library();
        let first = random_echo().expect("an echo");
        let second = random_echo().expect("an echo");
        assert_ne!(first, second);
    }
}

/// QUIC's packet protection by the library's PSA Crypto: held to RFC 9001 appendix A, a payload
/// changed after its seal opened as forged, a call the C side does not carry refused, and the key
/// store given back by every dropped key.
#[cfg(feature = "quic")]
mod quic {
    use std::vec::Vec;

    use super::library;
    use crate::quic::PsaQuic;
    use wz_quic::crypto::{Crypto, Refused, Tag, IV_LEN, KEY_LEN, SAMPLE_LEN, TAG_LEN};

    const KEY: [u8; KEY_LEN] = [0x11; KEY_LEN];
    const NONCE: [u8; IV_LEN] = [0x22; IV_LEN];
    const HEADER: &[u8] = b"a packet's header";
    const PLAINTEXT: &[u8] = b"the frames of a packet";

    /// `PLAINTEXT` sealed under `KEY`, `NONCE` and `HEADER`, its tag behind it.
    fn sealed(key: &<PsaQuic as Crypto>::PacketKey) -> Vec<u8> {
        let mut payload = PLAINTEXT.to_vec();
        payload.resize(PLAINTEXT.len() + TAG_LEN, 0);
        PsaQuic
            .seal(key, &NONCE, HEADER, &mut payload)
            .expect("sealed");
        payload
    }

    #[test]
    fn the_samples_of_rfc_9001_seal_open_and_derive_as_the_appendix_prints() {
        let _library = library();
        wz_quic::conformance::rfc9001(&PsaQuic);
    }

    /// Red if the opening answered `Verified` for a payload, a header or a nonce other than the
    /// sealed ones, or read a forged tag as the library's refusal.
    #[test]
    fn a_payload_changed_after_its_seal_opens_as_forged() {
        let _library = library();
        let key = PsaQuic.packet_key(&KEY).expect("a packet key");
        let payload = sealed(&key);
        assert_ne!(
            &payload[..PLAINTEXT.len()],
            PLAINTEXT,
            "sealed is not plaintext"
        );
        // CONTROL: the payload as sealed opens to the plaintext.
        let mut opened = payload.clone();
        assert_eq!(
            PsaQuic.open(&key, &NONCE, HEADER, &mut opened),
            Ok(Tag::Verified)
        );
        assert_eq!(&opened[..PLAINTEXT.len()], PLAINTEXT);

        for at in [0, PLAINTEXT.len() - 1, PLAINTEXT.len(), payload.len() - 1] {
            let mut changed = payload.clone();
            changed[at] ^= 0x01;
            assert_eq!(
                PsaQuic.open(&key, &NONCE, HEADER, &mut changed),
                Ok(Tag::Forged),
                "byte {at}"
            );
        }
        let mut other_header = payload.clone();
        assert_eq!(
            PsaQuic.open(&key, &NONCE, b"another header", &mut other_header),
            Ok(Tag::Forged)
        );
        let mut other_nonce = payload.clone();
        assert_eq!(
            PsaQuic.open(&key, &[0x23; IV_LEN], HEADER, &mut other_nonce),
            Ok(Tag::Forged)
        );
        let other_key = PsaQuic.packet_key(&[0x12; KEY_LEN]).expect("a packet key");
        let mut under_other_key = payload;
        assert_eq!(
            PsaQuic.open(&other_key, &NONCE, HEADER, &mut under_other_key),
            Ok(Tag::Forged)
        );
    }

    /// A payload with no room for its tag is no call the C side carries: refused, never read as a
    /// forged tag. Red if the length test went, the C side then reading before the buffer.
    #[test]
    fn a_payload_shorter_than_its_tag_is_refused() {
        let _library = library();
        let key = PsaQuic.packet_key(&KEY).expect("a packet key");
        // CONTROL: a payload of the tag alone, an empty plaintext, seals and opens.
        let mut tag_only = [0u8; TAG_LEN];
        assert_eq!(PsaQuic.seal(&key, &NONCE, HEADER, &mut tag_only), Ok(()));
        assert_eq!(
            PsaQuic.open(&key, &NONCE, HEADER, &mut tag_only),
            Ok(Tag::Verified)
        );

        let mut short = [0u8; TAG_LEN - 1];
        assert_eq!(PsaQuic.seal(&key, &NONCE, HEADER, &mut short), Err(Refused));
        assert_eq!(PsaQuic.open(&key, &NONCE, HEADER, &mut short), Err(Refused));
    }

    /// HKDF-Expand gives at most 255 hashes (RFC 5869, 2.3): one byte more is refused.
    #[test]
    fn an_expansion_past_255_hashes_is_refused() {
        let _library = library();
        let secret = PsaQuic.extract(b"salt", b"input").expect("a secret");
        // CONTROL: 255 hashes are given.
        let mut most = std::vec![0u8; 255 * 32];
        assert_eq!(PsaQuic.expand(&secret, b"info", &mut most), Ok(()));
        let mut past = std::vec![0u8; 255 * 32 + 1];
        assert_eq!(PsaQuic.expand(&secret, b"info", &mut past), Err(Refused));
    }

    /// Every key held takes a slot of the PSA key store, and a dropped key gives its slot back: the
    /// store fills, the next key is refused, and after every key is dropped as many fit again. Red
    /// if a dropped key kept its slot (the second count falls short) or a key took none (the store
    /// never fills).
    #[test]
    fn the_key_store_takes_one_slot_a_key_and_a_dropped_key_gives_it_back() {
        let _library = library();
        let fill = || {
            let mut packet = Vec::new();
            let mut header = Vec::new();
            loop {
                assert!(
                    packet.len() + header.len() < 4096,
                    "the key store never filled"
                );
                // The two kinds alternate, so each is held to the same slot.
                if packet.len() <= header.len() {
                    match PsaQuic.packet_key(&KEY) {
                        Ok(key) => packet.push(key),
                        Err(Refused) => return (packet, header),
                    }
                } else {
                    match PsaQuic.header_key(&KEY) {
                        Ok(key) => header.push(key),
                        Err(Refused) => return (packet, header),
                    }
                }
            }
        };
        let (packet, header) = fill();
        let first = packet.len() + header.len();
        assert!(first > 0, "no key was held at all");
        // The store is full: a seal still runs, as it takes no slot.
        let mut tag_only = [0u8; TAG_LEN];
        assert_eq!(
            PsaQuic.seal(&packet[0], &NONCE, HEADER, &mut tag_only),
            Ok(())
        );
        let mask = PsaQuic.header_mask(&header[0], &[0x33; SAMPLE_LEN]);
        assert!(mask.is_ok(), "a mask under a full store");
        drop((packet, header));

        let (packet, header) = fill();
        assert_eq!(packet.len() + header.len(), first, "every slot came back");
    }
}

/// Sessions of a pre-shared key (`psk`): TLS 1.3 with the ephemeral exchange beside the key, the
/// key the proof.
#[cfg(feature = "psk")]
mod psk {
    use super::*;
    use crate::channel::{Psk, PskVersions, PSK_IDENTITY_MAX, PSK_KEY_MAX};

    #[cfg(feature = "psk-legacy-suite")]
    mod tls12_peer;

    /// Every statement of its versions a session of a key can make in this build.
    const VERSIONS: &[PskVersions] = &[
        PskVersions::Tls13,
        #[cfg(feature = "psk-legacy-suite")]
        PskVersions::FromTls12,
    ];

    const KEY: [u8; 16] = *b"0123456789abcdef";

    /// Drive both handshakes until both are done or one fails: the first failure, the client's
    /// before the server's of one round.
    fn handshake_outcome<'a>(
        client: &mut Session<'_, End<'a>>,
        client_end: &End<'a>,
        server: &mut Session<'_, End<'a>>,
        server_end: &End<'a>,
    ) -> Result<(), TlsError> {
        let (mut client_done, mut server_done) = (false, false);
        for _ in 0..64 {
            if !client_done {
                client_done = client.handshake(client_end)? == Step::Done(());
            }
            if !server_done {
                server_done = server.handshake(server_end)? == Step::Done(());
            }
            if client_done && server_done {
                return Ok(());
            }
        }
        panic!(
            "the handshake neither finished nor failed: client {client_done}, server {server_done}"
        );
    }

    /// The outcome of a client holding `client` against a server holding `server`.
    fn meet(client: &Psk, server: &Psk) -> Result<(), TlsError> {
        let (to_server, to_client) = (Ring::default(), Ring::default());
        let client_end = End {
            out: &to_server,
            inn: &to_client,
        };
        let server_end = End {
            out: &to_client,
            inn: &to_server,
        };
        let mut c =
            Session::open_psk(Role::Client, client, PskVersions::Tls13).expect("a client session");
        let mut s =
            Session::open_psk(Role::Server, server, PskVersions::Tls13).expect("a server session");
        handshake_outcome(&mut c, &client_end, &mut s, &server_end)
    }

    /// Two ends of one key and identity finish a TLS 1.3 handshake on the one suite, name no key
    /// of a certificate, and carry data both ways, whichever versions each states it takes. Turned
    /// red by a session left on TLS 1.2 or offered another suite (`conf_stream_psk`), one that
    /// asks for a certificate, or two ends of the legacy suite that meet on it.
    #[test]
    fn two_ends_of_one_key_finish_on_tls13_and_carry_data() {
        let _library = library();
        let psk = Psk::new(&KEY, b"wz-node").expect("a key and its identity");
        for dials in VERSIONS {
            for listens in VERSIONS {
                let (to_server, to_client) = (Ring::default(), Ring::default());
                let client_end = End {
                    out: &to_server,
                    inn: &to_client,
                };
                let server_end = End {
                    out: &to_client,
                    inn: &to_server,
                };
                let mut client =
                    Session::open_psk(Role::Client, &psk, *dials).expect("a client session");
                let mut server =
                    Session::open_psk(Role::Server, &psk, *listens).expect("a server session");
                handshake(&mut client, &client_end, &mut server, &server_end);
                for end in [&client, &server] {
                    assert_eq!(
                        end.suite().and_then(|s| s.to_str().ok()),
                        Some("TLS1-3-AES-128-GCM-SHA256"),
                        "{dials:?} dials {listens:?}"
                    );
                    assert_eq!(end.peer_zid(), Err(TlsError::NoPeerCertificate));
                }
                let hello = [0xa5u8; 700];
                assert_eq!(client.write(&client_end, &hello), Ok(Step::Done(700)));
                let mut buf = [0u8; 1024];
                assert_eq!(server.read(&server_end, &mut buf), Ok(Step::Done(700)));
                assert_eq!(&buf[..700], &hello[..]);
                assert_eq!(server.write(&server_end, b"back"), Ok(Step::Done(4)));
                assert_eq!(client.read(&client_end, &mut buf), Ok(Step::Done(4)));
                assert_eq!(&buf[..4], b"back");
            }
        }
    }

    /// A peer that holds another key fails the handshake, and so does a client that names another
    /// identity; the same key and identity is the CONTROL. Turned red by a server that takes any
    /// identity, or a handshake that finishes without proving the key.
    #[test]
    fn a_peer_of_another_key_or_identity_fails_the_handshake() {
        let _library = library();
        let own = Psk::new(&KEY, b"wz-node").unwrap();
        assert_eq!(
            meet(&own, &Psk::new(&KEY, b"wz-node").unwrap()),
            Ok(()),
            "CONTROL"
        );
        let other_key = Psk::new(b"fedcba9876543210", b"wz-node").unwrap();
        assert!(meet(&own, &other_key).is_err(), "another key");
        let other_name = Psk::new(&KEY, b"wz-other").unwrap();
        assert!(meet(&other_name, &own).is_err(), "another identity");
    }

    /// The generator of P-256, uncompressed (SEC 1, 2.3.3): a valid point for a hand-made key
    /// share.
    const P256_G: [u8; 65] = [
        0x04, 0x6b, 0x17, 0xd1, 0xf2, 0xe1, 0x2c, 0x42, 0x47, 0xf8, 0xbc, 0xe6, 0xe5, 0x63, 0xa4,
        0x40, 0xf2, 0x77, 0x03, 0x7d, 0x81, 0x2d, 0xeb, 0x33, 0xa0, 0xf4, 0xa1, 0x39, 0x45, 0xd8,
        0x98, 0xc2, 0x96, 0x4f, 0xe3, 0x42, 0xe2, 0xfe, 0x1a, 0x7f, 0x9b, 0x8e, 0xe7, 0xeb, 0x4a,
        0x7c, 0x0f, 0x9e, 0x16, 0x2b, 0xce, 0x33, 0x57, 0x6b, 0x31, 0x5e, 0xce, 0xcb, 0xb6, 0x40,
        0x68, 0x37, 0xbf, 0x51, 0xf5,
    ];

    /// The record of a TLS 1.3 ClientHello that offers the external key named `identity` (RFC 8446
    /// section 4.2.11), its binder left as zeros: with `dhe` it offers psk_dhe_ke and a P-256
    /// key share, without it psk_ke alone and no share.
    fn psk_hello(identity: &[u8], dhe: bool) -> Vec<u8> {
        psk_hello_of(&[identity], dhe)
    }

    /// [`psk_hello`] that offers a key of each of `identities`, in their order.
    fn psk_hello_of(identities: &[&[u8]], dhe: bool) -> Vec<u8> {
        fn extension(out: &mut Vec<u8>, kind: u16, data: &[u8]) {
            out.extend_from_slice(&kind.to_be_bytes());
            out.extend_from_slice(&u16::try_from(data.len()).unwrap().to_be_bytes());
            out.extend_from_slice(data);
        }
        let mut extensions = Vec::new();
        extension(&mut extensions, 43, &[2, 3, 4]);
        extension(&mut extensions, 45, &[1, u8::from(dhe)]);
        if dhe {
            extension(&mut extensions, 10, &[0, 2, 0, 0x17]);
            let mut share = std::vec![0, 69, 0, 0x17, 0, 65];
            share.extend_from_slice(&P256_G);
            extension(&mut extensions, 51, &share);
        }
        // The pre-shared keys go last: each identity, its ticket age 0, and then for each one
        // binder of 32 bytes, the length of SHA-256.
        let len = |bytes: usize| u16::try_from(bytes).unwrap().to_be_bytes();
        let mut offered = Vec::new();
        offered.extend_from_slice(&len(identities.iter().map(|named| named.len() + 6).sum()));
        for identity in identities {
            offered.extend_from_slice(&len(identity.len()));
            offered.extend_from_slice(identity);
            offered.extend_from_slice(&[0; 4]);
        }
        offered.extend_from_slice(&len(33 * identities.len()));
        for _ in identities {
            offered.push(32);
            offered.extend_from_slice(&[0; 32]);
        }
        extension(&mut extensions, 41, &offered);

        // legacy_version, random, no session id, TLS_AES_128_GCM_SHA256, null compression.
        let mut body = std::vec![3, 3];
        body.extend_from_slice(&[0x5a; 32]);
        body.extend_from_slice(&[0, 0, 2, 0x13, 0x01, 1, 0]);
        body.extend_from_slice(&u16::try_from(extensions.len()).unwrap().to_be_bytes());
        body.extend_from_slice(&extensions);
        let len = u32::try_from(body.len()).unwrap().to_be_bytes();
        let mut record = std::vec![22, 3, 1];
        record.extend_from_slice(&u16::try_from(body.len() + 4).unwrap().to_be_bytes());
        record.extend_from_slice(&[1, len[1], len[2], len[3]]);
        record.extend_from_slice(&body);
        record
    }

    /// The description of the alert a server of [`KEY`] that takes `versions` answers `hello`
    /// with, `None` when it answers with anything but an alert or does not refuse it.
    fn alert_for(hello: &[u8], versions: PskVersions) -> Option<u8> {
        let psk = Psk::new(&KEY, b"wz-node").unwrap();
        let (to_server, to_client) = (Ring::default(), Ring::default());
        to_server.bytes.borrow_mut().extend(hello);
        let server_end = End {
            out: &to_client,
            inn: &to_server,
        };
        let mut server =
            Session::<End<'_>>::open_psk(Role::Server, &psk, versions).expect("a server session");
        let refused = (0..4).any(|_| server.handshake(&server_end).is_err());
        let sent: Vec<u8> = to_client.bytes.borrow().iter().copied().collect();
        // An alert record: its type (21), version and length, then level and description.
        (refused && sent.first() == Some(&21))
            .then(|| sent.get(6).copied())
            .flatten()
    }

    /// The alert a server answers a hello of a protocol version it does not speak with
    /// (RFC 8446 section 6.2).
    const PROTOCOL_VERSION: u8 = 70;

    /// The record of a TLS 1.2 ClientHello that offers the one suite of a key,
    /// TLS_PSK_WITH_AES_128_GCM_SHA256 (RFC 5487), and one extension, extended_master_secret
    /// (RFC 7627): the hello of a peer whose key is spoken on TLS 1.2 alone. A TLS 1.3 server
    /// reads the extensions' length before it reads the version (`vendor/mbedtls/library/
    /// ssl_tls13_server.c` @ `MBEDTLS_SSL_CHK_BUF_READ_PTR(p + 1, end, p[0] + 2);`), so a hello
    /// without one is refused as malformed, not for its version.
    fn tls12_psk_hello() -> Vec<u8> {
        // legacy_version TLS 1.2, random, no session id, the one suite, null compression, then
        // the extensions: extended_master_secret, empty.
        let mut body = std::vec![3, 3];
        body.extend_from_slice(&[0x5a; 32]);
        body.extend_from_slice(&[0, 0, 2, 0x00, 0xa8, 1, 0]);
        body.extend_from_slice(&[0, 4, 0, 0x17, 0, 0]);
        let len = u32::try_from(body.len()).unwrap().to_be_bytes();
        let mut record = std::vec![22, 3, 1];
        record.extend_from_slice(&u16::try_from(body.len() + 4).unwrap().to_be_bytes());
        record.extend_from_slice(&[1, len[1], len[2], len[3]]);
        record.extend_from_slice(&body);
        record
    }

    /// The suites the ClientHello record `hello` offers, in its order.
    #[cfg(feature = "psk-legacy-suite")]
    fn hello_suites(hello: &[u8]) -> Vec<u16> {
        let byte = |at: usize| hello.get(at).copied().map(usize::from);
        // The record's header, the handshake's, legacy_version and random, then the session id.
        let mut at = 5 + 4 + 2 + 32;
        at += 1 + byte(at).expect("a session id length");
        let len = (byte(at).unwrap() << 8) | byte(at + 1).unwrap();
        hello[at + 2..at + 2 + len]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_be_bytes(*pair))
            .collect()
    }

    /// A server that states TLS 1.3 alone refuses a hello of the key on TLS 1.2 for its version, in
    /// a build of the legacy suite too; a hello on TLS 1.3 is read to its binder (CONTROL). Turned
    /// red by a stream session of a key that takes TLS 1.2 unasked (`conf_stream_psk`).
    #[test]
    fn the_default_refuses_a_hello_of_the_key_on_tls12() {
        let _library = library();
        assert_eq!(
            alert_for(&psk_hello(b"wz-node", true), PskVersions::Tls13),
            Some(DECRYPT_ERROR),
            "CONTROL: TLS 1.3, read to its binder"
        );
        assert_eq!(
            alert_for(&tls12_psk_hello(), PskVersions::Tls13),
            Some(PROTOCOL_VERSION)
        );
    }

    /// The ClientHello record a client of [`KEY`] that takes `versions` sends first.
    fn client_hello(versions: PskVersions) -> Vec<u8> {
        let psk = Psk::new(&KEY, b"wz-node").unwrap();
        let (to_server, to_client) = (Ring::default(), Ring::default());
        let client_end = End {
            out: &to_server,
            inn: &to_client,
        };
        let mut client =
            Session::<End<'_>>::open_psk(Role::Client, &psk, versions).expect("a client session");
        assert_eq!(client.handshake(&client_end), Ok(Step::Wait(Want::Read)));
        let hello: Vec<u8> = to_server.bytes.borrow().iter().copied().collect();
        assert_eq!(hello.first(), Some(&22), "a handshake record");
        hello
    }

    /// A client that takes TLS 1.2 offers it behind TLS 1.3, and beside TLS 1.3's suite the one
    /// suite of a key on TLS 1.2 and no other. Turned red by a client whose least version stays TLS
    /// 1.3 (`conf_stream_psk`), or by a configuration that builds another suite of TLS 1.2.
    #[cfg(feature = "psk-legacy-suite")]
    #[test]
    fn a_client_that_takes_tls12_offers_it_behind_tls13() {
        let _library = library();
        let hello = client_hello(PskVersions::FromTls12);
        assert_eq!(
            hello_extension(&hello, 43),
            Some(&[4, 3, 4, 3, 3][..]),
            "supported_versions: TLS 1.3, then TLS 1.2"
        );
        assert_eq!(
            hello_extension(&hello, 45),
            Some(&[1, 1][..]),
            "psk_key_exchange_modes: psk_dhe_ke alone"
        );
        let offered: Vec<u16> = hello_suites(&hello)
            .into_iter()
            // The signalling value of RFC 5746 names no suite.
            .filter(|suite| *suite != 0x00ff)
            .collect();
        assert_eq!(offered, [0x1301, 0x00a8]);
    }

    /// The data of extension `kind` in the ClientHello record `hello`, `None` when it has none.
    fn hello_extension(hello: &[u8], kind: u16) -> Option<&[u8]> {
        let byte = |at: usize| hello.get(at).copied().map(usize::from);
        let pair = |at: usize| Some((byte(at)? << 8) | byte(at + 1)?);
        // The record's header, the handshake's, legacy_version and random.
        let mut at = 5 + 4 + 2 + 32;
        at += 1 + byte(at)?;
        at += 2 + pair(at)?;
        at += 1 + byte(at)?;
        let end = at + 2 + pair(at)?;
        at += 2;
        while at + 4 <= end {
            let len = pair(at + 2)?;
            if pair(at)? == usize::from(kind) {
                return hello.get(at + 4..at + 4 + len);
            }
            at += 4 + len;
        }
        None
    }

    /// A client offers its key on TLS 1.3 alone, with an ephemeral exchange beside it and no other
    /// mode: psk_dhe_ke, which gives the session forward secrecy (RFC 8446 section 4.2.9), and a
    /// key share for it. Turned red by a client on TLS 1.2, whose hello has none of these
    /// extensions, or one that offers psk_ke too.
    #[test]
    fn a_client_offers_its_key_on_tls13_with_an_ephemeral_exchange_alone() {
        let _library = library();
        let hello = client_hello(PskVersions::Tls13);
        assert_eq!(
            hello_extension(&hello, 43),
            Some(&[2, 3, 4][..]),
            "supported_versions: TLS 1.3 alone"
        );
        assert_eq!(
            hello_extension(&hello, 45),
            Some(&[1, 1][..]),
            "psk_key_exchange_modes: psk_dhe_ke alone"
        );
        assert!(hello_extension(&hello, 51).is_some(), "a key share");
        assert!(hello_extension(&hello, 41).is_some(), "the key it offers");
    }

    /// A server takes the key only with an ephemeral exchange beside it. A hello that offers the
    /// key alone (psk_ke) finds no mode the server may use and is refused for the extensions it
    /// lacks before its binder is read; the same hello offering psk_dhe_ke with a key share is
    /// read up to its binder, whose zeros it refuses (CONTROL: the identity matched and the mode
    /// was taken). Turned red by a server on TLS 1.2 (another alert for both) or one that takes
    /// psk_ke (decrypt_error for both).
    #[test]
    fn a_hello_of_the_key_alone_is_refused_before_its_binder_is_read() {
        const MISSING_EXTENSION: u8 = 109;
        let _library = library();
        for versions in VERSIONS {
            assert_eq!(
                alert_for(&psk_hello(b"wz-node", true), *versions),
                Some(DECRYPT_ERROR),
                "CONTROL: psk_dhe_ke, read to its binder, {versions:?}"
            );
            assert_eq!(
                alert_for(&psk_hello(b"wz-node", false), *versions),
                Some(MISSING_EXTENSION),
                "psk_ke alone, {versions:?}"
            );
        }
    }

    /// The alert of a key whose proof does not hold (RFC 8446 section 6.2).
    const DECRYPT_ERROR: u8 = 51;

    /// `hello` of [`psk_hello_of`] with the binder in `row` of its `offered` made by [`KEY`] (RFC
    /// 8446 sections 4.2.11.2 and 7.1), over the hello up to its binders.
    fn bound(mut hello: Vec<u8>, row: usize, offered: usize) -> Vec<u8> {
        use ring::{digest, hmac};
        let mac = |key: &[u8], data: &[u8]| {
            hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, key), data)
                .as_ref()
                .to_vec()
        };
        // HKDF-Expand-Label for one block of SHA-256.
        let expand = |secret: &[u8], label: &[u8], context: &[u8]| {
            let label = [b"tls13 ", label].concat();
            let info = [
                &[0, 32, u8::try_from(label.len()).unwrap()],
                &label[..],
                &[u8::try_from(context.len()).unwrap()],
                context,
                &[1],
            ]
            .concat();
            mac(secret, &info)
        };
        let sha256 = |bytes: &[u8]| digest::digest(&digest::SHA256, bytes).as_ref().to_vec();
        let binders = hello.len() - 33 * offered;
        let early = mac(&[0; 32], &KEY);
        let binder_key = expand(&early, b"ext binder", &sha256(b""));
        let finished = expand(&binder_key, b"finished", b"");
        // Past the record's header, up to the binders' own length.
        let binder = mac(&finished, &sha256(&hello[5..binders - 2]));
        let at = binders + 33 * row + 1;
        hello[at..at + 32].copy_from_slice(&binder);
        hello
    }

    /// A client that names a key the listener does not know is refused as one whose key is not the
    /// listener's: by the same alert, so no answer tells a stranger which names there are (RFC 8446
    /// section 6.2, "decrypt_error" in place of "unknown_psk_identity"), alone or beside another
    /// unknown name. Turned red by a listener that finds no key for the name and says so
    /// (`psk_named` in `csrc/wz_tls.c`).
    #[test]
    fn a_name_the_listener_does_not_know_is_refused_as_another_key_is() {
        let _library = library();
        for versions in VERSIONS {
            for offered in [
                &[&b"wz-node"[..]][..],
                &[b"wz-nodf"],
                &[b"a name of another length"],
                &[b"wz-nodf", b"wz-other"],
                &[b"wz-nodf", b"wz-node"],
            ] {
                assert_eq!(
                    alert_for(&psk_hello_of(offered, true), *versions),
                    Some(DECRYPT_ERROR),
                    "{offered:?}, {versions:?}"
                );
            }
        }
    }

    /// A client that offers several keys is taken by the one the listener knows, wherever it stands
    /// among them. Turned red by a listener that answers the first name it does not know in place of a
    /// later one it does (`offers_another` in `csrc/wz_tls.c`).
    #[test]
    fn a_key_offered_after_ones_the_listener_does_not_know_is_taken() {
        let _library = library();
        let names: [&[u8]; 3] = [b"wz-nodf", b"wz-other", b"wz-node"];
        for (offered, row) in [(&names[..], 2), (&names[2..], 0)] {
            let hello = bound(psk_hello_of(offered, true), row, offered.len());
            let psk = Psk::new(&KEY, b"wz-node").unwrap();
            let (to_server, to_client) = (Ring::default(), Ring::default());
            to_server.bytes.borrow_mut().extend(hello);
            let end = End {
                out: &to_client,
                inn: &to_server,
            };
            let mut server =
                Session::<End<'_>>::open_psk(Role::Server, &psk, PskVersions::Tls13).unwrap();
            assert_eq!(server.handshake(&end), Ok(Step::Wait(Want::Read)));
            let answered = to_client.bytes.borrow().front().copied();
            assert_eq!(answered, Some(22), "a server hello to {offered:?}");
        }
    }

    /// A build of keys without datagrams carries no TLS 1.2: the library it links defines none of
    /// TLS 1.2's handshake, and defines TLS 1.3's (CONTROL: the index is read). Turned red by a
    /// configuration that builds TLS 1.2 for the stream's keys (`MBEDTLS_SSL_PROTO_TLS1_2` under
    /// `WZ_TLS_PSK` alone, `config/wz_tls_mbedtls_config.h`).
    #[cfg(all(
        feature = "vendored",
        not(feature = "dtls"),
        not(feature = "psk-legacy-suite")
    ))]
    #[test]
    fn a_build_of_keys_without_datagrams_carries_no_tls12() {
        let dir = installed_library_dir();
        let library = ["libmbedtls.a", "mbedtls.lib"]
            .iter()
            .map(|file| dir.join(file))
            .find(|path| path.is_file())
            .expect("the TLS library is installed");
        let archive = std::fs::read(&library).expect("the installed library is readable");
        for tls13 in [
            "mbedtls_ssl_tls13_handshake_client_step",
            "mbedtls_ssl_tls13_handshake_server_step",
        ] {
            assert!(
                wz_cdylib_build::archive_defines(&archive, tls13),
                "CONTROL: {tls13}"
            );
        }
        for tls12 in [
            "mbedtls_ssl_handshake_client_step",
            "mbedtls_ssl_handshake_server_step",
            "mbedtls_ssl_tls12_write_client_hello_exts",
            "mbedtls_ssl_derive_keys",
            "mbedtls_ssl_tls12_get_preferred_hash_for_sig_alg",
        ] {
            assert!(
                !wz_cdylib_build::archive_defines(&archive, tls12),
                "{tls12}"
            );
        }
    }

    /// A key a build states, made when the test compiles, is the key `Psk::new` makes of the same
    /// bytes and identity: a handshake between the two finishes. Turned red by a stated key that
    /// keeps other bytes or another identity (`Psk::stated`, `Psk::filled`).
    #[test]
    fn a_key_a_build_states_is_the_key_made_at_run_time() {
        static STATED: Psk = Psk::stated(&KEY, b"wz-node");
        let _library = library();
        assert_eq!(STATED.identity(), b"wz-node");
        assert_eq!(meet(&STATED, &Psk::new(&KEY, b"wz-node").unwrap()), Ok(()));
    }

    /// A key a build states that `Psk::new` would refuse (here an empty one) is refused where it
    /// is made. Turned red by a stated key that skips the bounds (`Psk::stated`).
    #[test]
    #[should_panic(expected = "a pre-shared key or its identity is empty")]
    fn a_key_a_build_states_that_new_refuses_stops_it() {
        let _ = Psk::stated(&[], b"wz-node");
    }

    /// A key or an identity of no bytes, or past its buffer, makes no value; one at its buffer's
    /// length does. Turned red by a bound off by one (`Psk::new`).
    #[test]
    fn a_key_or_identity_empty_or_past_its_buffer_makes_no_value() {
        let at_key = [7u8; PSK_KEY_MAX];
        let at_identity = [b'i'; PSK_IDENTITY_MAX];
        assert!(
            Psk::new(&at_key, &at_identity).is_ok(),
            "CONTROL: at the bounds"
        );
        let past_key = [7u8; PSK_KEY_MAX + 1];
        let past_identity = [b'i'; PSK_IDENTITY_MAX + 1];
        for (key, identity) in [
            (&[][..], &b"id"[..]),
            (&KEY[..], &[][..]),
            (&past_key[..], &b"id"[..]),
            (&KEY[..], &past_identity[..]),
        ] {
            assert!(
                matches!(Psk::new(key, identity), Err(TlsError::NoTrust)),
                "{} {}",
                key.len(),
                identity.len()
            );
        }
    }
}

#[cfg(feature = "dtls")]
mod dtls {
    use super::*;
    use core::cell::Cell;

    use crate::channel::{Cookies, Datagrams, Psk, DTLS_DATAGRAM_MAX, DTLS_PEER_MAX};

    const KEY: [u8; 16] = *b"0123456789abcdef";
    /// The transport address a server binds its cookies to: an IPv4 address and a port.
    const PEER: [u8; 6] = [192, 0, 2, 7, 0x1f, 0x90];
    /// `MBEDTLS_ERR_SSL_BAD_INPUT_DATA`, which is PSA's `PSA_ERROR_INVALID_ARGUMENT`.
    const BAD_INPUT: i32 = -135;

    /// One direction of a datagram pipe: the datagrams in flight, the largest that crossed it,
    /// and how many of the next it loses.
    #[derive(Default)]
    struct Wire {
        datagrams: RefCell<VecDeque<Vec<u8>>>,
        largest: Cell<usize>,
        sent: Cell<usize>,
        lose: Cell<usize>,
    }

    /// One end of the pipe, on the clock both ends read.
    struct Port<'a> {
        out: &'a Wire,
        inn: &'a Wire,
        clock: &'a Cell<u64>,
    }

    impl Transport for Port<'_> {
        fn send(&self, buf: &[u8]) -> Io {
            self.out.largest.set(self.out.largest.get().max(buf.len()));
            self.out.sent.set(self.out.sent.get() + 1);
            if self.out.lose.get() > 0 {
                self.out.lose.set(self.out.lose.get() - 1);
            } else {
                self.out.datagrams.borrow_mut().push_back(buf.to_vec());
            }
            Io::Done(buf.len())
        }

        fn recv(&self, buf: &mut [u8]) -> Io {
            let Some(datagram) = self.inn.datagrams.borrow_mut().pop_front() else {
                return Io::WouldBlock;
            };
            let n = buf.len().min(datagram.len());
            buf[..n].copy_from_slice(&datagram[..n]);
            Io::Done(n)
        }
    }

    impl Datagrams for Port<'_> {
        fn now_ms(&self) -> u64 {
            self.clock.get()
        }
    }

    /// Both directions and the clock.
    #[derive(Default)]
    struct Pipe {
        to_server: Wire,
        to_client: Wire,
        clock: Cell<u64>,
    }

    impl Pipe {
        fn client(&self) -> Port<'_> {
            Port {
                out: &self.to_server,
                inn: &self.to_client,
                clock: &self.clock,
            }
        }

        fn server(&self) -> Port<'_> {
            Port {
                out: &self.to_client,
                inn: &self.to_server,
                clock: &self.clock,
            }
        }
    }

    /// Drive both handshakes until both are done, moving the clock past the client's
    /// retransmission timer whenever neither end has a datagram to read.
    fn handshake_dtls<'a>(
        pipe: &'a Pipe,
        client: &mut Session<'_, Port<'a>>,
        server: &mut Session<'_, Port<'a>>,
    ) {
        let (client_end, server_end) = (pipe.client(), pipe.server());
        let (mut client_done, mut server_done) = (false, false);
        for _ in 0..64 {
            if !client_done {
                client_done = client
                    .handshake(&client_end)
                    .expect("the client's handshake")
                    == Step::Done(());
            }
            if !server_done {
                server_done = server
                    .handshake(&server_end)
                    .expect("the server's handshake")
                    == Step::Done(());
            }
            if client_done && server_done {
                return;
            }
            let quiet = pipe.to_server.datagrams.borrow().is_empty()
                && pipe.to_client.datagrams.borrow().is_empty();
            if quiet {
                if let Some(left) = client.timer_ms(&client_end) {
                    pipe.clock.set(pipe.clock.get() + left);
                }
            }
        }
        panic!("the handshake did not finish: client {client_done}, server {server_done}");
    }

    /// Two ends of one key finish DTLS 1.2 on the pre-shared key's suite after exactly one
    /// cookie exchange, and carry a record each way. Turned red by a server that takes a hello
    /// without its cookie (`dtls_ready`'s `mbedtls_ssl_conf_dtls_cookies` left out) or one that
    /// never takes the hello that carries it (`hello_verified` not resetting the session).
    #[test]
    fn two_ends_of_one_key_finish_after_one_cookie_and_carry_datagrams() {
        let _library = library();
        let psk = Psk::new(&KEY, b"wz-node").expect("a key and its identity");
        let cookies = Cookies::new().expect("a cookie key");
        let pipe = Pipe::default();
        let mut client = Session::dial_dtls_psk(&psk).expect("a dialling session");
        let mut server =
            Session::accept_dtls_psk(&psk, &cookies, &PEER).expect("an accepting session");
        handshake_dtls(&pipe, &mut client, &mut server);
        assert_eq!(server.cookie_requests(), 1);
        for end in [&client, &server] {
            assert_eq!(
                end.suite().and_then(|s| s.to_str().ok()),
                Some("TLS-PSK-WITH-AES-128-GCM-SHA256")
            );
        }
        let (client_end, server_end) = (pipe.client(), pipe.server());
        let hello = [0x5au8; 900];
        assert_eq!(client.write(&client_end, &hello), Ok(Step::Done(900)));
        let mut buf = [0u8; 2048];
        assert_eq!(server.read(&server_end, &mut buf), Ok(Step::Done(900)));
        assert_eq!(&buf[..900], &hello[..]);
        assert_eq!(server.write(&server_end, b"back"), Ok(Step::Done(4)));
        assert_eq!(client.read(&client_end, &mut buf), Ok(Step::Done(4)));
        assert_eq!(&buf[..4], b"back");
    }

    /// No datagram either end sends, handshake or data, is longer than the link's MTU, a record
    /// carries the MTU less its 37 bytes of header, explicit nonce and tag, and a write one byte
    /// longer is refused whole. Turned red by a session that sets no MTU (`mbedtls_ssl_set_mtu`
    /// in `datagrams_ready`), whose records then reach the send buffer's length.
    #[test]
    fn every_datagram_fits_the_mtu_and_a_longer_write_is_refused_whole() {
        let _library = library();
        let psk = Psk::new(&KEY, b"wz-node").unwrap();
        let cookies = Cookies::new().unwrap();
        let pipe = Pipe::default();
        let mut client = Session::dial_dtls_psk(&psk).unwrap();
        let mut server = Session::accept_dtls_psk(&psk, &cookies, &PEER).unwrap();
        handshake_dtls(&pipe, &mut client, &mut server);
        let max = DTLS_DATAGRAM_MAX - 37;
        assert_eq!((client.payload_max(), server.payload_max()), (max, max));
        let (client_end, server_end) = (pipe.client(), pipe.server());
        let full = std::vec![0x33u8; max];
        assert_eq!(client.write(&client_end, &full), Ok(Step::Done(max)));
        assert_eq!(pipe.to_server.largest.get(), DTLS_DATAGRAM_MAX);
        let mut buf = [0u8; 2048];
        assert_eq!(server.read(&server_end, &mut buf), Ok(Step::Done(max)));
        let over = std::vec![0x33u8; max + 1];
        assert_eq!(
            client.write(&client_end, &over),
            Err(TlsError::Code(BAD_INPUT))
        );
        assert!(pipe.to_client.largest.get() <= DTLS_DATAGRAM_MAX);
    }

    /// A first hello is answered with one HelloVerifyRequest and nothing else, and the hello that
    /// carries the cookie made for one address draws another request, not a ServerHello, from a
    /// server that knows the client by another address. Turned red by a cookie not bound to the
    /// client's address (`mbedtls_ssl_set_client_transport_id` left out of the open).
    #[test]
    fn a_hello_without_a_cookie_for_its_address_draws_a_cookie_request_alone() {
        let _library = library();
        let psk = Psk::new(&KEY, b"wz-node").unwrap();
        let cookies = Cookies::new().unwrap();
        let pipe = Pipe::default();
        let (client_end, server_end) = (pipe.client(), pipe.server());
        let mut client = Session::<Port<'_>>::dial_dtls_psk(&psk).unwrap();
        let mut server = Session::<Port<'_>>::accept_dtls_psk(&psk, &cookies, &PEER).unwrap();
        assert_eq!(client.handshake(&client_end), Ok(Step::Wait(Want::Read)));
        assert_eq!(server.handshake(&server_end), Ok(Step::Wait(Want::Read)));
        assert_eq!(server.cookie_requests(), 1);
        let answer = pipe.to_client.datagrams.borrow().clone();
        assert_eq!(answer.len(), 1, "one datagram answers the hello");
        // A handshake record (22) whose message is a HelloVerifyRequest (3), after the record's
        // 13 bytes of header.
        assert_eq!((answer[0][0], answer[0][13]), (22, 3));

        // The client's second hello, with the cookie made for PEER, reaches a server that knows
        // the client by another address.
        assert_eq!(client.handshake(&client_end), Ok(Step::Wait(Want::Read)));
        let elsewhere = [198, 51, 100, 9, 0x1f, 0x90];
        let mut other = Session::<Port<'_>>::accept_dtls_psk(&psk, &cookies, &elsewhere).unwrap();
        assert_eq!(other.handshake(&server_end), Ok(Step::Wait(Want::Read)));
        assert_eq!(other.cookie_requests(), 1);
        let answer = pipe.to_client.datagrams.borrow_mut().pop_front().unwrap();
        assert_eq!((answer[0], answer[13]), (22, 3));
    }

    /// A lost first hello is sent again once the retransmission timer runs out, and the handshake
    /// then finishes. Turned red by a timer that never reports its delay out (`timer_get`).
    #[test]
    fn a_lost_flight_is_sent_again_when_its_timer_runs_out() {
        let _library = library();
        let psk = Psk::new(&KEY, b"wz-node").unwrap();
        let cookies = Cookies::new().unwrap();
        let pipe = Pipe::default();
        let client_end = pipe.client();
        let mut client = Session::<Port<'_>>::dial_dtls_psk(&psk).unwrap();
        let mut server = Session::<Port<'_>>::accept_dtls_psk(&psk, &cookies, &PEER).unwrap();
        pipe.to_server.lose.set(1);
        assert_eq!(client.handshake(&client_end), Ok(Step::Wait(Want::Read)));
        assert_eq!(pipe.to_server.sent.get(), 1);
        let left = client.timer_ms(&client_end).expect("a timer runs");
        assert!(left > 0);
        assert_eq!(client.handshake(&client_end), Ok(Step::Wait(Want::Read)));
        assert_eq!(
            pipe.to_server.sent.get(),
            1,
            "nothing is sent before the timer runs out"
        );
        pipe.clock.set(pipe.clock.get() + left);
        assert_eq!(client.timer_ms(&client_end), Some(0));
        assert_eq!(client.handshake(&client_end), Ok(Step::Wait(Want::Read)));
        assert_eq!(pipe.to_server.sent.get(), 2, "the hello is sent again");
        handshake_dtls(&pipe, &mut client, &mut server);
    }

    /// A server is opened only with an address of 1 to `DTLS_PEER_MAX` bytes to bind its cookies
    /// to. Turned red by the open's bound (`opening_refused`).
    #[test]
    fn a_server_of_no_address_or_one_past_its_bound_is_refused() {
        let _library = library();
        let psk = Psk::new(&KEY, b"wz-node").unwrap();
        let cookies = Cookies::new().unwrap();
        assert!(
            Session::<Port<'_>>::accept_dtls_psk(&psk, &cookies, &[7u8; DTLS_PEER_MAX]).is_ok(),
            "CONTROL: at the bound"
        );
        for peer in [&[][..], &[7u8; DTLS_PEER_MAX + 1][..]] {
            assert!(
                matches!(
                    Session::<Port<'_>>::accept_dtls_psk(&psk, &cookies, peer),
                    Err(TlsError::Code(BAD_INPUT))
                ),
                "{}",
                peer.len()
            );
        }
    }
}
