// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! THE IDENTITY A CLIENT PRESENTS, MADE ON THE COMPUTER IT RUNS ON: the door a program that links
//! this library calls once, before it opens a session over TLS with its own key.
//!
//! # Why this is a door
//!
//! A declared node makes its identity on its device with `--make-identity <certificate>
//! <private_key>`, and a peer whose zid is bound to its key is what a node's commander list names
//! (decision D1 and D9 of `docs/session-lifecycle-intent.md`). A client has no node executable,
//! so until now it could make the same identity only with a node's binary. This is the same
//! contract (`wz_session_core::identity_provision`): a P-256 key and a certificate self-signed over
//! it, the key first and its owner's alone, each file created exclusively; both files there, nothing
//! is made; one there, nothing is made and the missing one is named. Either way the two files are
//! read back as the TLS link reads them (`wz_tls_rustls::Identity`, which refuses a key that is not
//! the certificate's), and the zid answered is the one a peer computes from the certificate. The
//! files are made and read by the host's own calls (`wz_host_file`), as a declared node
//! makes its own, so the door is one on either engine.
//!
//! The files are what a configuration names (`transport/link/tls/connect_certificate`,
//! `connect_private_key`, with `enable_mtls`), and the zid is the spelling its `id` takes, so a
//! session opened with them proves the zid a node's list names.
//!
//! # No session, no allocation the caller sees
//!
//! A pure call over two paths and the caller's struct: no session is opened, no runtime started,
//! and every string handed back is in the struct or a static string this library owns.
//!
//! Unix only, as the maker it calls is: a file's mode is what makes the key its owner's alone.
#![cfg(unix)]

use core::ffi::{c_char, CStr};

use wz_host_file as file;
use wz_host_sync::wipe;
use wz_session_core::credential_identity::CREDENTIAL_ZID_BYTES;
use wz_session_core::identity_provision::{
    IdentityFile, Provision, HALF_AN_IDENTITY, KEY_NOT_MADE, NOT_ITS_KEY, THE_IDENTITY,
};

use crate::result::{ZResult, Z_EIO, Z_ENULL, Z_OK};
use crate::sized::Out;

/// The bytes the zid's text takes: at most 32 hex digits and its NUL.
pub const WZ_CAPI_C_IDENTITY_ZID_MAX: usize = 33;

/// The common name of the certificate this door makes. Every node a program dials or answers with it
/// reads the name (`cert_common_name` of a link, a rule of the peer's access control), so it is
/// the extension's; the node's zid is the key's and never this.
const COMMON_NAME: &str = "zext-identity";

/// An identity made or found, or why there is none, sized by the program (`crate::sized`).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct wz_capi_c_identity_t {
    /// The bytes of the struct the program was compiled with; what the door wrote of it after.
    pub struct_size: usize,
    /// On a refusal, what it is said of: `the certificate`, `the private key` or `the identity`;
    /// NULL otherwise.
    pub file: *const c_char,
    /// On a refusal, why, in the contract's words; NULL otherwise.
    pub reason: *const c_char,
    /// This call made both files; false when both were there already, or on a refusal.
    pub made: bool,
    /// The zid the key names, lower-case hex as `z_id_to_string` prints it and a configuration's
    /// `id` takes it, NUL-terminated; empty on a refusal.
    pub zid: [c_char; WZ_CAPI_C_IDENTITY_ZID_MAX],
    /// Zero.
    pub reserved: [u8; core::mem::size_of::<usize>() - 2],
}

impl Default for wz_capi_c_identity_t {
    /// No identity and no reason, in a struct of this build's size.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            file: core::ptr::null(),
            reason: core::ptr::null(),
            made: false,
            zid: [0; WZ_CAPI_C_IDENTITY_ZID_MAX],
            reserved: [0; core::mem::size_of::<usize>() - 2],
        }
    }
}

crate::sized::sized_out!(unsafe wz_capi_c_identity_t);

// No byte of the struct is padding, and its base is the whole of it.
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(offset_of!(wz_capi_c_identity_t, made) == 3 * size_of::<usize>());
    assert!(offset_of!(wz_capi_c_identity_t, zid) == 3 * size_of::<usize>() + 1);
    let end = offset_of!(wz_capi_c_identity_t, reserved) + size_of::<usize>() - 2;
    assert!(end == size_of::<wz_capi_c_identity_t>());
    assert!(end == crate::struct_bases::wz_capi_c_identity_t);
};

/// Make the identity whose certificate is the file `certificate` and whose private key is the file
/// `private_key`, both PEM, unless both are there already, and write the zid its key names into
/// `out`.
///
/// Returns `Z_OK` when the identity is there (`out.made` says whether this call made it), `Z_EIO`
/// when it is not, with `out.file` and `out.reason` saying which file and why (nothing is made
/// then, and nothing that was there is changed), and `Z_ENULL` for a NULL argument. `out` is
/// filled from scratch. A `struct_size` short of the base is `Z_EINVAL`, nothing made or written.
///
/// # Safety
/// `certificate` and `private_key` are NUL-terminated paths, `out` a struct of `struct_size`
/// writable bytes.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_identity_make(
    certificate: *const c_char,
    private_key: *const c_char,
    out: *mut wz_capi_c_identity_t,
) -> ZResult {
    // SAFETY: `out` is null or a struct of its `struct_size` bytes by the caller's contract.
    let out = match unsafe { Out::of(out) } {
        Ok(out) => out,
        Err(code) => return code,
    };
    let mut made = wz_capi_c_identity_t::default();
    let rc = if certificate.is_null() || private_key.is_null() {
        Z_ENULL
    } else {
        // SAFETY: both are non-NULL, NUL-terminated by the caller's contract.
        let (certificate, private_key) =
            unsafe { (CStr::from_ptr(certificate), CStr::from_ptr(private_key)) };
        match make_identity_files(certificate, private_key, COMMON_NAME) {
            Ok(provisioned) => {
                made.made = provisioned.made;
                let text = provisioned.zid_text();
                for (cell, byte) in made.zid.iter_mut().zip(text.bytes()) {
                    *cell = byte as c_char;
                }
                Z_OK
            }
            Err(why) => {
                made.file = static_c_str(why.subject());
                made.reason = static_c_str(why.reason);
                Z_EIO
            }
        }
    };
    out.put(&made);
    rc
}

/// The most bytes either file is read back to: a certificate chain or a key is a few KiB.
const IDENTITY_FILE_BYTES_MAX: usize = 64 * 1024;

/// An identity that is there: the zid its key names, and whether this call made it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Provisioned {
    /// The zid the key names, sixteen bytes as a derived zid is.
    zid: [u8; CREDENTIAL_ZID_BYTES],
    /// The call made both files; false when both were there already.
    made: bool,
}

impl Provisioned {
    /// The zid as zenoh spells it (`z_id_to_string`, a configuration's `id`): lower-case hex of
    /// the `u128`, no leading zero.
    fn zid_text(&self) -> String {
        wz_session_core::zid_hex::zid_to_zenoh_hex(&self.zid)
    }
}

/// Why no identity is there: the file the fault is in (or the identity as a whole) and the
/// sentence of `wz_session_core::identity_provision` that says why.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct IdentityRefused {
    /// The file, or `None` for the identity as a whole.
    file: Option<IdentityFile>,
    /// Why, in the contract's words.
    reason: &'static str,
}

impl IdentityRefused {
    /// What the refusal is said of: `the certificate`, `the private key` or `the identity`.
    const fn subject(&self) -> &'static str {
        match self.file {
            Some(file) => file.name(),
            None => THE_IDENTITY,
        }
    }
}

const fn refused(file: Option<IdentityFile>, reason: &'static str) -> IdentityRefused {
    IdentityRefused { file, reason }
}

/// Make the identity whose certificate is at `certificate` and whose private key is at
/// `private_key`, both PEM, unless both are there already, and answer the zid its key names. The
/// certificate's subject is `CN=<common_name>`, which a peer reads; the zid is the key's.
fn make_identity_files(
    certificate: &CStr,
    private_key: &CStr,
    common_name: &str,
) -> Result<Provisioned, IdentityRefused> {
    // A link counts and is not followed, as the node's maker reads it: a dangling link is a file
    // that is there, and is not replaced.
    let made = match Provision::of(file::exists(certificate), file::exists(private_key)) {
        Provision::Keep => false,
        Provision::Make => {
            write_made_identity(certificate, private_key, common_name)?;
            true
        }
        Provision::Half { missing } => return Err(refused(Some(missing), HALF_AN_IDENTITY)),
    };
    let zid = read_identity(certificate, private_key)?;
    Ok(Provisioned { zid, made })
}

/// Make an identity and write it: the key first, so that of two makers racing on one computer
/// only the one that made the key writes a certificate, and a key whose certificate could not be
/// written is removed again.
fn write_made_identity(
    certificate: &CStr,
    private_key: &CStr,
    common_name: &str,
) -> Result<(), IdentityRefused> {
    let not_made = |_| refused(None, KEY_NOT_MADE);
    let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).map_err(not_made)?;
    let mut params = rcgen::CertificateParams::default();
    let mut name = rcgen::DistinguishedName::new();
    name.push(rcgen::DnType::CommonName, common_name);
    params.distinguished_name = name;
    // The validity a node's own maker writes: no clock is assumed, and the validity is not the
    // verdict (the zid and the pin are).
    params.not_before = rcgen::date_time_ymd(2026, 1, 1);
    params.not_after = rcgen::date_time_ymd(2099, 12, 31);
    let cert = params.self_signed(&key).map_err(not_made)?;
    let mut key_text = key.serialize_pem().into_bytes();
    drop(key);

    let written = file::create_new(private_key, &key_text, true)
        .map_err(|why| refused(Some(IdentityFile::PrivateKey), why.reason()));
    wipe(&mut key_text);
    written?;
    if let Err(why) = file::create_new(certificate, cert.pem().as_bytes(), false) {
        // The key this call made just above, which no certificate holds.
        file::remove(private_key);
        return Err(refused(Some(IdentityFile::Certificate), why.reason()));
    }
    Ok(())
}

/// Read the two files back as the TLS link reads them, and answer the zid a peer computes from the
/// certificate, when the key is its own. The key is read only when no one but its owner may read
/// it, and its text is overwritten once it is read.
fn read_identity(
    certificate: &CStr,
    private_key: &CStr,
) -> Result<[u8; CREDENTIAL_ZID_BYTES], IdentityRefused> {
    // Each buffer keeps one byte past the longest file for the NUL the read writes.
    let mut chain = vec![0u8; IDENTITY_FILE_BYTES_MAX + 1];
    let chain_text = file::read_into(certificate, &mut chain)
        .map_err(|why| refused(Some(IdentityFile::Certificate), why.reason()))?
        .to_bytes();
    let mut key = vec![0u8; IDENTITY_FILE_BYTES_MAX + 1];
    let zid = match file::read_secret(private_key, &mut key) {
        Ok(key_text) => wz_tls_rustls::Identity::from_pem(chain_text, key_text.to_bytes())
            .map_err(wz_tls_rustls::RustlsError::from)
            .and_then(|identity| identity.zid())
            .map_err(|_| refused(Some(IdentityFile::PrivateKey), NOT_ITS_KEY)),
        Err(why) => Err(refused(Some(IdentityFile::PrivateKey), why.reason())),
    };
    wipe(&mut key);
    zid
}

/// The NUL-terminated copy of a static sentence, made once per sentence and kept for the life of
/// the library: the refusal's words are the contract's, and a C caller holds them past this call.
fn static_c_str(text: &'static str) -> *const c_char {
    use std::collections::BTreeMap;
    use std::ffi::CString;
    use wz_host_sync::{Mutex, OnceLock};

    static TEXTS: OnceLock<Mutex<BTreeMap<&'static str, &'static CStr>>> = OnceLock::new();
    let mut texts = TEXTS.get_or_init(Default::default).lock();
    texts
        .entry(text)
        .or_insert_with(|| {
            let owned = CString::new(text).expect("a sentence of the contract holds no NUL");
            Box::leak(owned.into_boxed_c_str())
        })
        .as_ptr()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use wz_session_core::credential_identity::zid_from_spki_der;
    use wz_session_core::identity_provision::file_words;

    struct Dir(std::path::PathBuf);

    impl Dir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir()
                .join(format!("wz-capi-c-identity-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn c_path(&self, file: &str) -> CString {
            CString::new(self.0.join(file).as_os_str().as_bytes()).unwrap()
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn make(cert: &CString, key: &CString) -> (ZResult, wz_capi_c_identity_t) {
        // An answer's bytes from before, so that a member the door leaves is seen.
        let mut out = wz_capi_c_identity_t {
            file: c"before".as_ptr(),
            reason: c"before".as_ptr(),
            made: true,
            zid: [1; WZ_CAPI_C_IDENTITY_ZID_MAX],
            ..Default::default()
        };
        // SAFETY: two live C strings and a struct of its `struct_size` bytes.
        let rc = unsafe { wz_capi_c_identity_make(cert.as_ptr(), key.as_ptr(), &mut out) };
        (rc, out)
    }

    fn text(ptr: *const c_char) -> &'static str {
        assert!(!ptr.is_null());
        // SAFETY: a static string this library owns.
        unsafe { CStr::from_ptr(ptr) }.to_str().unwrap()
    }

    fn zid(out: &wz_capi_c_identity_t) -> String {
        // SAFETY: the array is NUL-terminated.
        unsafe { CStr::from_ptr(out.zid.as_ptr()) }
            .to_str()
            .unwrap()
            .to_string()
    }

    /// The zid a certificate's key names is the one the declaration tools compute from it
    /// (`wz_node.py --zid-of`, a reader of the DER written apart from this one, whose own test
    /// holds this key to the digest OpenSSL makes of it), so the text a lab writes into a node's
    /// commander list is the text this door gives. Turned red by another hash of the key, or its
    /// bytes read in another order.
    #[test]
    fn the_zid_of_a_key_is_the_one_wz_node_computes() {
        const KEY: &str = "-----BEGIN PUBLIC KEY-----\n\
             MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAENliXVUMbYoGiJu3d7i82UMcY90B6\n\
             d2PQdTzoPh4IVTvioS6SDKBGcKCAwaXZBWpC6CWR69uDR3EFZLkz7JXoEQ==\n\
             -----END PUBLIC KEY-----\n";
        let named = Provisioned {
            zid: zid_from_spki_der(&der_of(KEY)),
            made: false,
        };
        assert_eq!(named.zid_text(), "9483939cd313e6268b0a32609c712da");
    }

    /// The door makes an identity once and answers its zid, spelled as a node's zid is, from then
    /// on. Turned red by a door that makes a second identity over the first, or a zid with a
    /// leading zero.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test writes and reads files in the host's temporary directory, which the \
                  interpreter keeps from its run"
    )]
    fn the_door_makes_an_identity_once_and_answers_its_zid() {
        let dir = Dir::new("make");
        let (cert, key) = (dir.c_path("cert.pem"), dir.c_path("key.pem"));
        let (rc, first) = make(&cert, &key);
        assert_eq!(rc, Z_OK);
        assert!(first.made);
        assert!(first.file.is_null() && first.reason.is_null());
        let first_zid = zid(&first);
        assert!(
            !first_zid.is_empty()
                && first_zid.len() <= 32
                && !first_zid.starts_with('0')
                && first_zid
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
            "{first_zid}"
        );

        let (rc, again) = make(&cert, &key);
        assert_eq!(rc, Z_OK);
        assert!(!again.made, "both files there: nothing is made");
        assert_eq!(zid(&again), first_zid);
    }

    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test writes and reads files in the host's temporary directory, which \
                  the interpreter keeps from its run"
    )]
    fn half_an_identity_is_refused_in_the_contracts_words_and_nothing_is_made() {
        let dir = Dir::new("half");
        let (cert, key) = (dir.c_path("cert.pem"), dir.c_path("key.pem"));
        assert_eq!(make(&cert, &key).0, Z_OK);
        std::fs::remove_file(dir.0.join("key.pem")).unwrap();
        let (rc, out) = make(&cert, &key);
        assert_eq!(rc, Z_EIO);
        assert!(!out.made);
        assert_eq!(zid(&out), "");
        assert_eq!(text(out.file), "the private key");
        assert_eq!(
            text(out.reason),
            wz_session_core::identity_provision::HALF_AN_IDENTITY
        );
        assert!(!dir.0.join("key.pem").exists(), "nothing is made");
    }

    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test asks the host to make files under a directory that is not there, a \
                  host file system the interpreter keeps from its run"
    )]
    fn a_place_no_file_can_be_made_is_z_eio() {
        let path = CString::new("/nonexistent/wz/me.crt").unwrap();
        let (rc, out) = make(&path, &CString::new("/nonexistent/wz/me.key").unwrap());
        assert_eq!(
            rc, Z_EIO,
            "a directory that is not there: the key cannot be made"
        );
        assert_eq!(text(out.file), "the private key");
    }

    /// A null path or a null answer is refused before anything is read or made. Turned red by a
    /// door that reads a path or writes an answer it was handed as null.
    /// The answer is written into a struct the program sized, and a call whose struct is refused
    /// makes no identity. Turned red by a door that makes the files before it reads the size, or
    /// writes this build's struct whatever it is.
    #[test]
    fn an_answer_is_the_programs_size_and_a_refused_one_makes_nothing() {
        let dir = Dir::new("sized");
        let (cert, key) = (dir.c_path("me.crt"), dir.c_path("me.key"));
        let mut short = wz_capi_c_identity_t {
            struct_size: crate::struct_bases::wz_capi_c_identity_t - 1,
            ..Default::default()
        };
        // SAFETY: two live C strings and a struct of more bytes than its `struct_size`.
        let rc = unsafe { wz_capi_c_identity_make(cert.as_ptr(), key.as_ptr(), &mut short) };
        assert_eq!(rc, crate::result::Z_EINVAL);
        assert_eq!(
            std::fs::read_dir(&dir.0).unwrap().count(),
            0,
            "nothing made"
        );
        crate::sized::the_size_rule_holds::<wz_capi_c_identity_t>(Z_OK, |out| {
            // SAFETY: two live C strings and a struct of its `struct_size` bytes.
            unsafe { wz_capi_c_identity_make(cert.as_ptr(), key.as_ptr(), out) }
        });
    }

    #[test]
    fn a_null_argument_is_z_enull() {
        let path = CString::new("/nonexistent/wz/me.crt").unwrap();
        let mut out = wz_capi_c_identity_t::default();
        // SAFETY: NULL paths are what is tested; `out` is a struct of its `struct_size` bytes.
        let rc = unsafe { wz_capi_c_identity_make(core::ptr::null(), path.as_ptr(), &mut out) };
        assert_eq!(rc, Z_ENULL);
        // SAFETY: as above, with a NULL `out`, which is not written.
        let rc =
            unsafe { wz_capi_c_identity_make(path.as_ptr(), path.as_ptr(), core::ptr::null_mut()) };
        assert_eq!(rc, Z_ENULL);
    }

    /// The two files of `dir` the maker is handed, as the C paths it takes.
    fn files_of(dir: &Dir) -> (CString, CString) {
        (dir.c_path("cert.pem"), dir.c_path("key.pem"))
    }

    fn mode(path: &Path) -> u32 {
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    /// The bytes of the one certificate of a PEM text.
    fn der_of(pem: &str) -> Vec<u8> {
        const DIGITS: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let (mut bits, mut held, mut der) = (0u32, 0, Vec::new());
        let body = pem.lines().filter(|line| !line.starts_with("-----"));
        for digit in body.flat_map(str::bytes).filter(|byte| *byte != b'=') {
            let value = DIGITS.iter().position(|known| *known == digit).unwrap();
            bits = bits << 6 | value as u32;
            held += 6;
            if held >= 8 {
                held -= 8;
                der.push((bits >> held) as u8);
                bits &= (1 << held) - 1;
            }
        }
        der
    }

    /// The certificate goes to every peer, so its subject is the extension's name and none of the
    /// library's own sources'. Turned red by a common name of this crate's.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test writes and reads files in the host's temporary directory, which \
                  the interpreter keeps from its run"
    )]
    fn the_certificate_made_is_named_by_the_extension() {
        let dir = Dir::new("subject");
        let (cert, key) = (dir.c_path("cert.pem"), dir.c_path("key.pem"));
        let (rc, _) = make(&cert, &key);
        assert_eq!(rc, Z_OK);
        let der = der_of(&std::fs::read_to_string(dir.0.join("cert.pem")).unwrap());
        let holds = |word: &[u8]| der.windows(word.len()).any(|at| at == word);
        // A UTF8String of 13 bytes: the whole name, not the end of a longer one.
        assert!(holds(b"\x0c\x0dzext-identity"), "{der:02x?}");
    }

    /// Neither file there: both are made, the key its owner's alone, and the zid answered is the
    /// hash of the key the files hold, read here by another reader than the maker's. Turned red by
    /// a key written readable by others, or a zid of another key or another hash.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test writes and reads files in the host's temporary directory, which \
                  the interpreter keeps from its run"
    )]
    fn neither_file_there_makes_both_and_the_zid_is_the_one_the_key_names() {
        let dir = Dir::new("maker-make");
        let (cert, key) = files_of(&dir);
        let made = make_identity_files(&cert, &key, "wz-test").unwrap();
        assert!(made.made);
        assert_eq!(
            mode(&dir.0.join("key.pem")),
            0o600,
            "the key is its owner's alone"
        );
        let key_text = std::fs::read_to_string(dir.0.join("key.pem")).unwrap();
        let read = rcgen::KeyPair::from_pem(&key_text).unwrap();
        assert_eq!(made.zid, zid_from_spki_der(&read.public_key_der()));
    }

    /// Both files there: nothing is made or replaced, and the same zid is answered. Turned red by
    /// a maker that makes a second identity over the first.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test writes and reads files in the host's temporary directory, which \
                  the interpreter keeps from its run"
    )]
    fn both_files_there_make_nothing_and_answer_the_same_zid() {
        let dir = Dir::new("maker-keep");
        let (cert, key) = files_of(&dir);
        let first = make_identity_files(&cert, &key, "wz-test").unwrap();
        let texts = |dir: &Dir| {
            (
                std::fs::read(dir.0.join("cert.pem")).unwrap(),
                std::fs::read(dir.0.join("key.pem")).unwrap(),
            )
        };
        let before = texts(&dir);
        let again = make_identity_files(&cert, &key, "wz-test").unwrap();
        assert_eq!(
            again,
            Provisioned {
                zid: first.zid,
                made: false
            }
        );
        assert_eq!(texts(&dir), before, "nothing is replaced");
    }

    /// One file there: nothing is made, and the missing one is named, whichever it is. Turned red
    /// by a maker that completes half an identity.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test writes and reads files in the host's temporary directory, which \
                  the interpreter keeps from its run"
    )]
    fn one_file_there_makes_nothing_and_names_the_missing_one() {
        let dir = Dir::new("maker-half-cert");
        let (cert, key) = files_of(&dir);
        make_identity_files(&cert, &key, "wz-test").unwrap();
        std::fs::remove_file(dir.0.join("cert.pem")).unwrap();
        let why = make_identity_files(&cert, &key, "wz-test").unwrap_err();
        assert_eq!(
            why,
            refused(Some(IdentityFile::Certificate), HALF_AN_IDENTITY)
        );
        assert_eq!(why.subject(), "the certificate");
        assert!(!dir.0.join("cert.pem").exists(), "nothing is made");
    }

    /// A key others may read is refused unread, and a key that is not the certificate's is
    /// refused after it is read. Turned red by a maker that reads a key without its mode, or
    /// answers a zid for a pair whose halves are two identities'.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test writes and reads files in the host's temporary directory, which \
                  the interpreter keeps from its run"
    )]
    fn a_key_others_may_read_or_a_key_that_is_not_the_certificates_is_refused() {
        let dir = Dir::new("maker-exposed");
        let (cert, key) = files_of(&dir);
        make_identity_files(&cert, &key, "wz-test").unwrap();
        let key_path = dir.0.join("key.pem");
        std::fs::set_permissions(&key_path, std::fs::Permissions::from_mode(0o640)).unwrap();
        assert_eq!(
            make_identity_files(&cert, &key, "wz-test").unwrap_err(),
            refused(Some(IdentityFile::PrivateKey), file_words::EXPOSED)
        );

        // Two identities, the certificate of one paired with the key of the other.
        let (a, b) = (Dir::new("maker-pair-a"), Dir::new("maker-pair-b"));
        let ((cert_a, key_a), (cert_b, key_b)) = (files_of(&a), files_of(&b));
        make_identity_files(&cert_a, &key_a, "wz-test").unwrap();
        make_identity_files(&cert_b, &key_b, "wz-test").unwrap();
        std::fs::remove_file(a.0.join("key.pem")).unwrap();
        std::fs::rename(b.0.join("key.pem"), a.0.join("key.pem")).unwrap();
        assert_eq!(
            make_identity_files(&cert_a, &key_a, "wz-test").unwrap_err(),
            refused(Some(IdentityFile::PrivateKey), NOT_ITS_KEY)
        );
    }

    /// A dangling link at the key's place is a file that is there: half an identity, and the link
    /// is not followed. Turned red by a maker that writes through the link.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test writes and reads files in the host's temporary directory, which the \
                  interpreter keeps from its run"
    )]
    fn a_dangling_link_is_a_file_that_is_there_and_is_not_followed() {
        let dir = Dir::new("maker-link");
        let (cert, key) = files_of(&dir);
        let target = dir.0.join("elsewhere.pem");
        std::os::unix::fs::symlink(&target, dir.0.join("key.pem")).unwrap();
        assert_eq!(
            make_identity_files(&cert, &key, "wz-test").unwrap_err(),
            refused(Some(IdentityFile::Certificate), HALF_AN_IDENTITY)
        );
        assert!(!target.exists(), "the link is not followed");
    }
}
