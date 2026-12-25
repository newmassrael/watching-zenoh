// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The `unixpipe/` links of a session, over named FIFOs of the host's.

use tempfile::TempDir;

use crate::session::{a_put_crosses, dialled, listening};

/// A directory of the test's own, and the endpoint of a listener whose FIFOs lie in it.
fn pipe() -> (TempDir, String) {
    let place = tempfile::tempdir().expect("a directory of the test's own");
    let base = place.path().join("pipe");
    let endpoint = format!("unixpipe/{}", base.to_str().expect("a UTF-8 path"));
    (place, endpoint)
}

/// A client reaches a peer over a pair of named FIFOs of its own, and its put arrives whole. Turned
/// red by links built without the host's FIFOs (the endpoint is a scheme the stack does not carry
/// and the listen fails), or by FIFOs that drop or alter what they carry.
#[test]
fn a_client_reaches_a_peer_over_unixpipe() {
    let (_place, endpoint) = pipe();
    let peer = listening(&endpoint, &[]);
    a_put_crosses(&dialled(&endpoint, &[]), &peer, "wz/links/unixpipe", 11);
}

/// The umask of this process, which every `mkfifo` clears from the mode it is asked for.
#[cfg(target_os = "linux")]
fn process_umask() -> u32 {
    let status = std::fs::read_to_string("/proc/self/status").expect("the process's status");
    status
        .lines()
        .find_map(|line| line.strip_prefix("Umask:"))
        .map(|mask| u32::from_str_radix(mask.trim(), 8).expect("an octal umask"))
        .expect("the kernel states the umask")
}

/// A listener's request FIFO takes the mode its locator states (`file_mask=511`, upstream's
/// `0o777`), then the one the document states for every `unixpipe/` link
/// (`transport/link/unixpipe/file_access_mask`), and is its owner's alone where neither states one
/// (the CONTROL). Each is less the process's umask, as every `mkfifo` is. Turned red by a default
/// wider than the owner's, by a stated mode that does not reach `mkfifo`, by links made without the
/// plan's mode (`open_planned`'s `with_file_mask`), or by the document's laid over the locator's.
#[cfg(target_os = "linux")]
#[test]
fn a_unixpipe_listeners_fifo_takes_its_locators_mode_then_the_documents() {
    use std::os::unix::fs::PermissionsExt;

    let umask = process_umask();
    for (document, locator, mode) in [
        (None, "", 0o600),
        (None, "#file_mask=511", 0o777),
        (Some("416"), "", 0o640),
        (Some("416"), "#file_mask=511", 0o777),
    ] {
        let (place, endpoint) = pipe();
        let stated: Vec<_> = document
            .map(|mask| {
                (
                    "transport/link/unixpipe/file_access_mask",
                    str::to_owned(mask),
                )
            })
            .into_iter()
            .collect();
        let _peer = listening(&format!("{endpoint}{locator}"), &stated);
        let made = std::fs::metadata(place.path().join("pipe_uplink"))
            .expect("the request FIFO is there")
            .permissions()
            .mode();
        assert_eq!(
            made & 0o777,
            mode & !umask,
            "the document's {document:?} and the locator's {locator:?}"
        );
    }
}
