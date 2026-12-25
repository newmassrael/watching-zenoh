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

#[cfg(test)]
use wz_test_panics as _;

use core::cmp::Ordering;

/// The major of this face. A package's crate written against another major is refused.
pub const MAJOR: u16 = 1;

/// The revision of this face: one more for each change to it, whatever its kind. A package's
/// crate written against a later revision is refused, since it may rely on a meaning this face
/// lacks.
pub const REVISION: u32 = 4;

/// A node's id, in the sixteen bytes every spelling of it on the wire reads back to: the bytes a
/// message carries, the first first, then zeros for the ones it trimmed. All zeros for bytes that
/// spell no id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Zid([u8; 16]);

impl Zid {
    /// The id of these sixteen bytes.
    pub const fn new(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    /// Its sixteen bytes, the first a message carries first.
    pub const fn bytes(&self) -> &[u8; 16] {
        &self.0
    }
}

/// How the first of two ids stands to the second.
pub type ZidOrder = fn(&Zid, &Zid) -> Ordering;

/// The kind of an entity a session retracts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RetractedEntity {
    /// A subscriber.
    Subscriber,
    /// A queryable.
    Queryable,
    /// A liveliness token.
    Token,
}

/// What a session's retraction of an entity names beside the entity's id. Every peer finds the
/// entity by its id whatever is named.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RetractionName {
    /// No key: beside an empty key for a subscriber and a queryable, and the id alone for a
    /// token, as upstream zenoh's session writes them.
    NoKey,
    /// The key as the declaring library names the entity's own: the id of the key expression
    /// declared for it and the rest of the key, or the whole key where none was declared.
    AsDeclared,
    /// The whole key as one text, which a peer reads without the declaration. A key the session
    /// cannot compose within the bound of a key goes by the id alone.
    Whole,
}

/// What a session names beside the id of an entity of each kind it retracts.
pub type RetractionNamer = fn(RetractedEntity) -> RetractionName;

/// A link a session holds to a node, as the session sees it when a link taken off its port from
/// the same node comes up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeldLink {
    zid: Zid,
    dialled: bool,
    established: bool,
}

impl HeldLink {
    /// The held link to the node `zid`, which the session `dialled` or took off its port, its
    /// handshake done where `established`.
    pub const fn new(zid: Zid, dialled: bool, established: bool) -> Self {
        Self {
            zid,
            dialled,
            established,
        }
    }

    /// The id of the node the link reaches.
    pub const fn zid(&self) -> &Zid {
        &self.zid
    }

    /// Whether the session dialled the link, as opposed to taking it off its port.
    pub const fn dialled(&self) -> bool {
        self.dialled
    }

    /// Whether the link's handshake is done.
    pub const fn established(&self) -> bool {
        self.established
    }
}

/// Whether a link taken off a port takes the place of a link held to its node.
pub type TakesOver = fn(HeldLink) -> bool;

/// What a package states to a wz build. Implemented by the `Selected` of a package's crate, and by
/// the `Selected` of `wz-package-slot` in a build that links none.
///
/// An item a policy's value `package` stands for is an `Option` whose default is `None`, so a build
/// that lets a session take the value and links a package that states no such item is refused as it
/// is compiled.
pub trait Package {
    /// The [`MAJOR`] the package was written against.
    const FACE_MAJOR: u16;
    /// The [`REVISION`] the package was written against.
    const FACE_REVISION: u32;

    /// The order of two nodes' ids by which a session whose `link-tie-order` is `package` tells the
    /// link to keep of two that crossed, the two nodes having dialled each other at once: the one the
    /// node with the lower id dialled. It is handed the session's own id and then the other node's.
    ///
    /// Both ends ask it, each with its own id first, and each ends the link the answer does not
    /// keep. So it is a total order of the ids alone, the same in every node of a deployment: one
    /// that answers `Less` at both ends leaves the two nodes no link.
    const ZID_ORDER: Option<ZidOrder> = None;

    /// What a session whose `retraction-naming` is `package` names beside the id of each
    /// subscriber, queryable and token it retracts, by the entity's kind. A retraction the declaring
    /// library hands no key names none whatever it answers, and the retraction of a key expression
    /// and the end of an Interest name no key in any session.
    const RETRACTION_NAME: Option<RetractionNamer> = None;

    /// Whether, in a session whose `link-takeover` is `package`, a link taken off its port that
    /// comes up from a node the session holds links to takes the place of the held link it is
    /// handed: the node opened a new session, its end of the held one gone with no word that
    /// reached this end. The session asks it of each held link to the node but one of the same
    /// session as the new link, ends each it answers `true` for with nothing more written on it,
    /// and judges the new link against no other once it took a place.
    ///
    /// A held link it answers `false` for is judged as `link-admission` and `link-tie-order`
    /// say. Answering `true` for a link the session dialled ends a link that crossing links would
    /// have kept.
    const TAKES_OVER: Option<TakesOver> = None;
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
    use super::{
        accept, acceptance, Acceptance, HeldLink, Package, RetractedEntity, Zid, MAJOR, REVISION,
    };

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

    /// A package that states the stamp alone gives no answer, which is what a build that offers a
    /// session the package's one is refused by.
    #[test]
    fn a_package_of_the_stamp_alone_orders_no_ids() {
        assert!(Current::ZID_ORDER.is_none());
    }

    /// Nor does it name a retraction's key, which a build that offers a session its naming is
    /// refused by.
    #[test]
    fn a_package_of_the_stamp_alone_names_no_retraction() {
        assert!(Current::RETRACTION_NAME.is_none());
        let kinds = [
            RetractedEntity::Subscriber,
            RetractedEntity::Queryable,
            RetractedEntity::Token,
        ];
        assert_ne!(kinds[0], kinds[1]);
        assert_ne!(kinds[1], kinds[2]);
    }

    /// Nor does it take a held link's place, which a build that offers a session its takeover is
    /// refused by; and a held link reads back what it was made of.
    #[test]
    fn a_package_of_the_stamp_alone_takes_no_held_links_place() {
        assert!(Current::TAKES_OVER.is_none());
        let zid = Zid::new([3; 16]);
        let held = HeldLink::new(zid, true, false);
        assert_eq!(
            (*held.zid(), held.dialled(), held.established()),
            (zid, true, false)
        );
        let taken = HeldLink::new(zid, false, true);
        assert_eq!((taken.dialled(), taken.established()), (false, true));
    }

    #[test]
    fn an_id_is_the_bytes_it_was_made_of() {
        let mut bytes = [0u8; 16];
        bytes[0] = 1;
        bytes[15] = 2;
        assert_eq!(Zid::new(bytes).bytes(), &bytes);
        assert_ne!(Zid::new(bytes), Zid::new([0; 16]));
    }
}
