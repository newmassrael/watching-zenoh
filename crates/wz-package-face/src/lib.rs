// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The face a package implements to hand a wz build values and behaviour that wz itself holds no
//! basis for (docs/design/package-extension-points.md).
//!
//! A package's crate takes the place of `wz-package-slot` in a build and implements [`Package`] for its
//! `Selected`. The crates of wz that have a point read `wz_package_slot::Selected` and nothing of any
//! package, and a session selects a package's point through its profile, never the whole build.
//!
//! Every item of [`Package`] but the stamp has a default, which is the preset's own behaviour, so a
//! point this face gains breaks no package's crate. The stamp states the face the package was
//! written against; a build refuses one whose major differs from [`MAJOR`] or whose revision is past
//! [`REVISION`] ([`accept`]).

#![no_std]
#![forbid(unsafe_code)]

/// The major of this face. A package's crate written against another major is refused.
pub const MAJOR: u16 = 1;

/// The revision of this face: one more for each change to it, whatever its kind. A package's
/// crate written against a later revision is refused, since it may rely on a meaning this face
/// lacks.
pub const REVISION: u32 = 1;

/// What a package states to a wz build. Implemented by the `Selected` of a package's crate, and by
/// the `Selected` of `wz-package-slot` in a build that links none.
pub trait Package {
    /// The [`MAJOR`] the package was written against.
    const FACE_MAJOR: u16;
    /// The [`REVISION`] the package was written against.
    const FACE_REVISION: u32;
}

/// Whether a build takes a package written against a face's `major` and `revision`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Acceptance {
    /// The package's face is this one, or an earlier revision of its major.
    Taken,
    /// The package was written against another major: the meaning of the face's items differs.
    OtherMajor,
    /// The package was written against a later revision of this major.
    LaterRevision,
}

/// The acceptance of a package written against `major` and `revision` by this face. The order of the
/// checks is the one `sources/algorithms/abi_gate_verdict.scxml` states for a plugin, which a test
/// holds this to.
pub const fn acceptance(major: u16, revision: u32) -> Acceptance {
    if major != MAJOR {
        Acceptance::OtherMajor
    } else if revision > REVISION {
        Acceptance::LaterRevision
    } else {
        Acceptance::Taken
    }
}

/// The stamp check a crate that reads the slot evaluates in a constant, `const _: () =
/// wz_package_face::accept::<wz_package_slot::Selected>();`: a package the face does not take stops
/// the build with the reason.
pub const fn accept<P: Package>() {
    match acceptance(P::FACE_MAJOR, P::FACE_REVISION) {
        Acceptance::Taken => {}
        Acceptance::OtherMajor => {
            panic!("the package crate was written against another major of wz-package-face")
        }
        Acceptance::LaterRevision => panic!(
            "the package crate was written against a later revision of wz-package-face than this build's"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::{accept, acceptance, Acceptance, Package, MAJOR, REVISION};

    // The rule a plugin's descriptor is judged by, from the document it is generated from: the
    // stamp's rule is that one with no layout to compare.
    mod plugin_rule {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../out/wz-plugin-abi/abi_gate_verdict.rs"
        ));
    }

    /// Turned red by a check of `acceptance` that is not the plugin rule's: a major compared by
    /// order, a revision compared the other way, or the two checks in the other order.
    #[test]
    fn acceptance_is_the_plugin_rule_without_a_layout() {
        for major in [0, MAJOR - 1, MAJOR, MAJOR + 1] {
            for revision in [0, REVISION - 1, REVISION, REVISION + 1, u32::MAX] {
                let verdict = plugin_rule::abi_gate_verdict(
                    u32::from(MAJOR),
                    u32::from(major),
                    REVISION,
                    revision,
                    0,
                    0,
                    0,
                    0,
                );
                let expected = match verdict {
                    0 => Acceptance::Taken,
                    1 => Acceptance::OtherMajor,
                    2 => Acceptance::LaterRevision,
                    other => panic!("the plugin rule answered {other} with no layout to compare"),
                };
                assert_eq!(acceptance(major, revision), expected, "{major}.{revision}");
            }
        }
    }

    /// Turned red by an earlier revision of this major refused, or this face refused.
    #[test]
    fn this_face_and_an_earlier_revision_are_taken() {
        assert_eq!(acceptance(MAJOR, REVISION), Acceptance::Taken);
        assert_eq!(acceptance(MAJOR, 0), Acceptance::Taken);
        assert_eq!(acceptance(MAJOR + 1, REVISION), Acceptance::OtherMajor);
        assert_eq!(acceptance(MAJOR, REVISION + 1), Acceptance::LaterRevision);
    }

    struct Current;
    impl Package for Current {
        const FACE_MAJOR: u16 = MAJOR;
        const FACE_REVISION: u32 = REVISION;
    }

    // The check a reader of the slot evaluates, on a package of this face: it builds.
    const _: () = accept::<Current>();
}
