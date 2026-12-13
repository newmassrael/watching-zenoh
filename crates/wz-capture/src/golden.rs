// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The check a tracked capture of `captures/` is held to: byte for byte what the encoders emit.
//! Where they differ, the emitted bytes are kept where the bless command reads them
//! (`scripts/bless-captures.sh`) and the check fails. No test writes a tracked file: a capture
//! changes only by that command, after a run of its check said what the encoders emit now.

use std::path::PathBuf;

/// Where the emitted bytes of the tracked capture `tracked` (`captures/<name>`) are kept for the
/// bless command: the product of the tree path `target/captures/<name>`
/// (`wz_codegen_build::artifact`), which the bless command reads by the same rule.
pub(crate) fn kept_path(tracked: &str) -> PathBuf {
    wz_codegen_build::artifact(std::format!("target/{tracked}"))
}

/// Fails unless `tracked` (the bytes of the file `tracked_path`) is `emitted`, after keeping
/// `emitted` at `kept_path`; `why` is what a difference most likely means for this capture.
pub(crate) fn assert_tracked(tracked_path: &str, tracked: &[u8], emitted: &[u8], why: &str) {
    if tracked == emitted {
        // Bytes kept by an earlier run that differed are not what the encoders emit now.
        let _ = std::fs::remove_file(kept_path(tracked_path));
        return;
    }
    let at = tracked
        .iter()
        .zip(emitted)
        .position(|(a, b)| a != b)
        .unwrap_or(tracked.len().min(emitted.len()));
    let kept = kept_path(tracked_path);
    let wrote = kept
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(&kept, emitted));
    let said = match wrote {
        Ok(()) => std::format!(
            "the emitted bytes are kept at {}; if the change is meant, take them with \
             `bash scripts/bless-captures.sh`",
            kept.display()
        ),
        Err(e) => std::format!(
            "the emitted bytes could not be kept at {}: {e}",
            kept.display()
        ),
    };
    panic!(
        "{tracked_path} is {} byte(s) and the encoders emit {}, first differing at byte {at}. \
         {why} {said}",
        tracked.len(),
        emitted.len()
    );
}

#[cfg(test)]
mod tests {
    use super::{assert_tracked, kept_path};

    /// Different bytes fail, name the first byte that differs, and keep what was emitted where the
    /// bless command reads it; equal bytes pass and drop what an earlier run kept. Turned red by a
    /// check that passes a difference, fails without keeping the emitted bytes, or leaves a stale
    /// kept file behind a capture that agrees.
    #[test]
    fn a_tracked_capture_that_differs_fails_and_keeps_what_was_emitted() {
        let path = "captures/golden-check-of-the-check.pcap";
        let kept = kept_path(path);
        std::fs::create_dir_all(kept.parent().expect("a kept file has a directory"))
            .expect("the kept directory");
        std::fs::write(&kept, b"stale").expect("an earlier run's kept bytes");
        assert_tracked(path, b"same", b"same", "");
        assert!(!kept.exists(), "a capture that agrees keeps nothing");
        let failed = std::panic::catch_unwind(|| assert_tracked(path, b"abcd", b"abxd", "Why."))
            .expect_err("a capture that differs fails");
        let said = failed
            .downcast_ref::<std::string::String>()
            .cloned()
            .unwrap_or_default();
        assert!(said.contains("first differing at byte 2"), "{said}");
        assert!(said.contains("bless-captures.sh"), "{said}");
        let got = std::fs::read(&kept).expect("the emitted bytes are kept");
        let _ = std::fs::remove_file(&kept);
        assert_eq!(got, b"abxd");
    }
}
