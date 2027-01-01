// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The config document the C door emits, and the verdict it gives of one, judged by a stock zenohd.
//!
//! `wz_capi_c_config_to_json5` renders a document for a stock zenoh node, which nothing inside wz can
//! settle: the unit test beside the door reads the output back with wz's own reader. A key emitted at
//! the wrong path is no parse error in zenoh, which ignores it and runs on its default, so what is
//! asserted is the values zenohd resolved and never that it started.
//!
//! `zenoh_config_emit_zenohd_interop` of `wz-integration-tests` asks the same of the Rust emitter.
//! This one is in wz-capi-c because that crate does not link the C door: its symbols are zenoh-pico's
//! too.
//!
//! `#[ignore]` (binary-dep e2e): needs `target/zenohd/zenohd` (set `WZ_ZENOHD_BIN` or run
//! `scripts/build-zenohd.sh`). Run via Layer Z / `--ignored`.

use std::ffi::{CString, OsStr};
use std::io::{ErrorKind, Write as _};
use std::net::{Ipv4Addr, TcpListener};
use std::process::Child;

use tempfile::NamedTempFile;
use wz_capi_c::abi::{
    z_loaned_string_t, z_moved_config_t, z_moved_string_t, z_owned_config_t, z_owned_string_t,
    z_view_string_t,
};
use wz_capi_c::config::{
    z_config_default, z_config_drop, z_config_loan, z_config_loan_mut, zc_config_insert_json5,
};
use wz_capi_c::config_verdict::wz_capi_c_config_to_json5;
use wz_capi_c::config_verdict_rows::{
    wz_capi_c_config_validate, wz_capi_c_config_verdict_drop,
    wz_capi_c_config_verdict_get_row_count, wz_capi_c_config_verdict_get_row_message,
    wz_capi_c_config_verdict_loan, wz_capi_c_moved_config_verdict_t,
    wz_capi_c_owned_config_verdict_t,
};
use wz_capi_c::result::{ZResult, Z_OK};
use wz_capi_c::string::{
    z_string_data, z_string_drop, z_string_len, z_string_loan, z_view_string_loan,
};
use wz_host_test_support::dial_back::DialBack;
use wz_host_test_support::stall::until;

use crate::zenohd::{zenohd, Written};

/// zenohd prints its resolved config on this line before doing anything else (`zenohd/src/main.rs` @
/// `Initial conf:`). It is read off what zenohd wrote once it is over, so no wait names it.
const RESOLVED: &str = "Initial conf:";

/// Where the node of a document listens: at a port of the host's choice, which is no default's.
const LISTENS: &str = "tcp/127.0.0.1:0";

/// Entries of a config, each a key and its JSON5 value.
type Entries = Vec<(&'static str, String)>;

/// The router every document of this file is of, stating `more` besides.
fn router(more: &[(&'static str, String)]) -> Entries {
    let mut entries = vec![
        ("mode", "\"router\"".to_owned()),
        ("scouting/multicast/enabled", "false".to_owned()),
    ];
    entries.extend_from_slice(more);
    entries
}

/// What `ask` answers of a config of `entries`, which it is lent live.
fn asked<R>(entries: &Entries, ask: impl FnOnce(&z_owned_config_t) -> R) -> R {
    // SAFETY: the config is a local of this function's, let go of once; every text stands for its
    // call.
    unsafe {
        let mut config: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut config), Z_OK);
        for (key, value) in entries {
            let name = CString::new(*key).unwrap();
            let text = CString::new(value.as_str()).unwrap();
            let into = z_config_loan_mut(&mut config);
            let taken = zc_config_insert_json5(into, name.as_ptr(), text.as_ptr());
            assert_eq!(taken, Z_OK, "{key} takes {value}");
        }
        let answer = ask(&config);
        z_config_drop((&raw mut config).cast::<z_moved_config_t>());
        answer
    }
}

/// The text `loaned` holds; none for a string the library left empty.
///
/// # Safety
/// `loaned` is null or a live loaned string.
unsafe fn text_of(loaned: *const z_loaned_string_t) -> String {
    // SAFETY: the caller's.
    unsafe {
        if loaned.is_null() || z_string_data(loaned).is_null() {
            return String::new();
        }
        let bytes = z_string_data(loaned).cast::<u8>();
        let bytes = std::slice::from_raw_parts(bytes, z_string_len(loaned));
        String::from_utf8(bytes.to_vec()).expect("a text in UTF-8")
    }
}

/// What the C door judges of a config of `entries`: its code, and the message of each row.
fn judged(entries: &Entries) -> (ZResult, Vec<String>) {
    // SAFETY: the verdict is a local of this function's, let go of once; a view is read before that.
    asked(entries, |config| unsafe {
        let mut verdict: wz_capi_c_owned_config_verdict_t = std::mem::zeroed();
        let code = wz_capi_c_config_validate(z_config_loan(config), &mut verdict);
        let loaned = wz_capi_c_config_verdict_loan(&verdict);
        let message = |index| {
            let mut view: z_view_string_t = std::mem::zeroed();
            let read = wz_capi_c_config_verdict_get_row_message(loaned, index, &mut view);
            assert_eq!(read, Z_OK, "row {index}");
            text_of(z_view_string_loan(&view))
        };
        let messages = (0..wz_capi_c_config_verdict_get_row_count(loaned))
            .map(message)
            .collect();
        wz_capi_c_config_verdict_drop(
            (&raw mut verdict).cast::<wz_capi_c_moved_config_verdict_t>(),
        );
        (code, messages)
    })
}

/// The document the C door emits for a config of `entries`.
fn emitted(entries: &Entries) -> String {
    // SAFETY: the string is a local, let go of once.
    let (code, text) = asked(entries, |config| unsafe {
        let mut out: z_owned_string_t = std::mem::zeroed();
        let code = wz_capi_c_config_to_json5(z_config_loan(config), &mut out);
        let text = text_of(z_string_loan(&out));
        z_string_drop((&raw mut out).cast::<z_moved_string_t>());
        (code, text)
    });
    assert_eq!(code, Z_OK, "the door emits {entries:?}: {text}");
    text
}

/// A zenohd, killed when dropped.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A zenohd started on `document` and nothing else: with a flag beside it, which of the two zenohd
/// obeyed would be open. The document's file, which zenoh reads by its extension, stands beside it.
fn started_on(document: &str) -> (Running, Written, NamedTempFile) {
    let mut file = tempfile::Builder::new()
        .suffix(".json5")
        .tempfile()
        .expect("a file for the document");
    file.write_all(document.as_bytes())
        .expect("the document is written");
    let (mut command, written) = zenohd([OsStr::new("-c"), file.path().as_os_str()]);
    let child = command.spawn().expect("zenohd spawns");
    (Running(child), written, file)
}

/// What a zenohd started on the document of `entries` wrote, once it was up: it dialled the peer the
/// document names besides, which it does once it listens where the document says.
fn up_on(entries: &Entries) -> (String, String) {
    let peer = DialBack::open();
    let mut entries = entries.clone();
    entries.push(("connect/endpoints", format!("[\"{}\"]", peer.locator())));
    entries.push(("listen/endpoints", format!("[{LISTENS:?}]")));
    let document = emitted(&entries);
    let (mut zenohd, written, _file) = started_on(&document);
    let _dialled = peer.wait("a zenohd on the emitted document", &mut zenohd.0);
    (written.once_over(zenohd), document)
}

/// A stock zenohd starts on the document the C door emitted, and resolves the values it carries: each
/// is zenoh's reading of what wz wrote. Turned red by a key emitted at a path zenoh does not read,
/// which leaves its default there.
#[test]
#[ignore = "binary-dep e2e: needs target/zenohd/zenohd (scripts/build-zenohd.sh)"]
fn wz_capi_c_config_to_json5_starts_a_real_zenohd() {
    let stated = [("transport/link/tx/batch_size", "60000".to_owned())];
    let (said, document) = up_on(&router(&stated));
    let resolved = said.lines().find(|line| line.contains(RESOLVED));
    let resolved = resolved.unwrap_or_else(|| panic!("no resolved config in\n{said}"));
    for (what, value) in [
        ("the listen endpoint", LISTENS),
        ("the router mode", "\"router\""),
        ("the batch size", "60000"),
        // The block and not its `false`, which a resolved config has many of.
        ("the multicast block", "\"multicast\""),
    ] {
        assert!(
            resolved.contains(value),
            "zenohd resolved no {what} ({value})\n{resolved}\n--- the document ---\n{document}"
        );
    }
}

/// A stock zenohd refuses what the C validator rejects, for the reason it gives: it ends at the
/// document, and never comes to dial the peer the document names. The CONTROL is the same router
/// with no defect, which does. The two here are those whose refusal zenohd words itself; that the
/// door reaches every defect is its unit test's. Turned red by a rule of the validator that is not
/// zenoh's.
#[test]
#[ignore = "binary-dep e2e: needs target/zenohd/zenohd (scripts/build-zenohd.sh)"]
fn a_real_zenohd_refuses_what_the_c_validator_rejects() {
    up_on(&router(&[]));

    let peer = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a peer to dial");
    peer.set_nonblocking(true)
        .expect("a peer that is looked at");
    let dials = peer.local_addr().expect("its address");
    let dials = ("connect/endpoints", format!("[\"tcp/{dials}\"]"));
    let listens = |at: &str| ("listen/endpoints", format!("[{at:?}]"));
    let on = |key| (key, "true".to_owned());
    for (what, stated) in [
        (
            "an unknown protocol",
            vec![listens("carrier-pigeon/127.0.0.1:0")],
        ),
        (
            "qos and lowlatency",
            vec![
                listens(LISTENS),
                on("transport/unicast/qos/enabled"),
                on("transport/unicast/lowlatency"),
            ],
        ),
    ] {
        let mut entries = router(&stated);
        entries.push(dials.clone());
        let (code, defects) = judged(&entries);
        assert_eq!(code, Z_OK, "{what}: the validator reads the config");
        assert!(!defects.is_empty(), "{what}: the validator finds no defect");

        let document = emitted(&entries);
        let (mut zenohd, written, _file) = started_on(&document);
        let status = until(format_args!("zenohd to end at {what}"), || {
            match peer.accept() {
                Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                other => panic!("{what}: zenohd runs on it: {other:?}\n{document}"),
            }
            zenohd.0.try_wait().expect("the state of zenohd")
        });
        let said = written.once_over(zenohd);
        assert!(
            ["Exiting", "incompatible", "not supported"]
                .iter()
                .any(|word| said.contains(word)),
            "{what}: zenohd ended ({status}) for another reason than\n{defects:?}\n{said}"
        );
    }
}
