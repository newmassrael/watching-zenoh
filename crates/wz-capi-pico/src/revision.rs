// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The revision of this library's wz-own contract, and the stamp that carries it.
//!
//! This crate is a drop-in for zenoh-pico, so the `z_*` / `zp_*` surface is upstream's contract and a
//! number minted here says nothing about it (the argument `wz-capi-c`'s `abi.rs` makes for its own).
//! What the revision covers is what a consumer of THIS build can depend on beyond upstream's header:
//! which arm of the header the library is (the layout switches below) and the set of wz-only
//! behaviours a deployment relies on.
//!
//! # The stamp
//!
//! A tool that describes this library for a device it cannot run on reads the family, the revision
//! and the layout arm from the artifact's bytes (`wz-abi-stamp`; `docs/target-build-contract.md`
//! T6). The five layout values are the switches that change the size of a struct a pico program
//! allocates, each documented where its feature is declared in `Cargo.toml`: a program links the
//! library of the arm it compiled its header against.
//!
//! # When it moves
//!
//! One integer, which never moves back (rule V1 of `docs/design/zext-conventions.md`): it moves
//! with every addition to the wz-own surface and every change of it, a door, a struct member, a
//! constant or the meaning of one, so a program that needs what arrived at revision N asks for N
//! or later. `zext/version.h` states the same number as `ZEXT_ABI_REVISION`, and
//! `zext_version_info` answers it at run time (`crate::version_info`). Up to 10 it moved for
//! the changes a consumer built against the previous number could not survive and for some
//! additions, as each revision's row of the register says; the conventions make every addition
//! move it. It started at 1 because the library had no revision before, so there was no earlier
//! number to be compatible with.
//!
//! # The ABI major
//!
//! The library's file carries the ABI major (rule V5: `<name>-<major>.dll`, the SONAME
//! `lib<name>.so.<major>`). It moves only with a change a program built against the previous major
//! cannot survive, and a library of a new major is a new file beside the old one. Within a major
//! the doors a build of a capability exports never shrink.
//!
//! There is no freeze (rule R0 of `docs/design/zext-conventions.md`, the owner's ruling of
//! 2026-12-04): a break is made whenever a better structure is found, and the commit that makes it
//! moves the revision, and this major too once a library of the major has been released
//! (`WZ_CAPI_PICO_RELEASED_MAJORS`): before a release no program can have been built against the
//! major, so a break within it moves the revision alone. `scripts/lib/capi_abi_baseline_gate.py`
//! reads these constants with the Windows package script's own readers, the ones that name the DLL
//! `<name>-<major>.dll` and fill its manifest, and refuses a break of a released major whose major
//! did not move, and a change whose revision did not. The revision does not restart under a new major: it stays one
//! monotone count, so "since revision N" names one surface whatever the major, and a program's
//! `#if ZEXT_ABI_REVISION >= N` keeps its meaning when it is rebuilt against a later one.
//!
//! # The released majors
//!
//! `WZ_CAPI_PICO_RELEASED_MAJORS` lists the majors a release has shipped, ascending: the one record
//! of which majors a program may already have been built against. A major binds a program only once
//! a library of it is released, so the rule that a break moves the major holds from that release on
//! (`scripts/lib/capi_abi_baseline_gate.py`): within a major no release recorded there, a break
//! moves the revision alone, as an addition does. That is no freeze and no exemption, only the
//! point where a program can exist. The package script's `--release` refuses a package of a major
//! not recorded there, so a release is cut only from a commit that records it and the record cannot
//! lag the release.
//!
//! # Where the numbers are
//!
//! The major, the released majors and the revision are generated into `revision_generated.rs`,
//! included below, from the register of the ABI (`docs/abi/capi-pico/register.toml`), which holds
//! each revision with what it changed and every capability id. The landing of each change numbers
//! it (`docs/design/abi-revision-at-landing.md`), so no change writes a number here, and the
//! package script and `wz-cdylib-build` read the numbers from the generated file.

include!("revision_generated.rs");

/// The layout switches of the stamp, by its key for each and whether this build has it: the
/// switches that change the size of a struct a pico program allocates. The bit of the switch at
/// index `i` in `zext_version_info_t`'s `layout` is `1 << i` (`ZEXT_LAYOUT_*` of
/// `zext/version.h`), so the stamp a tool reads from the artifact and the answer a program asks
/// of it come from this one list.
pub const LAYOUT_SWITCHES: [(&str, bool); 5] = [
    ("multi_thread", cfg!(feature = "multi-thread")),
    ("unstable_api", cfg!(feature = "unstable-api")),
    ("local_subscriber", cfg!(feature = "local-subscriber")),
    ("local_queryable", cfg!(feature = "local-queryable")),
    ("admin_space", cfg!(feature = "admin-space")),
];

wz_abi_stamp::stamp!(
    family = "capi-pico",
    revision = WZ_CAPI_PICO_ABI_REVISION,
    layout = [
        (LAYOUT_SWITCHES[0].0, LAYOUT_SWITCHES[0].1),
        (LAYOUT_SWITCHES[1].0, LAYOUT_SWITCHES[1].1),
        (LAYOUT_SWITCHES[2].0, LAYOUT_SWITCHES[2].1),
        (LAYOUT_SWITCHES[3].0, LAYOUT_SWITCHES[3].1),
        (LAYOUT_SWITCHES[4].0, LAYOUT_SWITCHES[4].1),
    ],
);

// The engine this library runs its sessions on. Both engines' libraries are built under one file
// name, so a harness that links a program to one reads this to refuse the other
// (`wz_capi_pico_cdylib` in `wz-integration-tests`).
//
// And what it does beyond the zenoh-pico preset that a pico program observes: the tokio engine's
// runtime answers a peer's Interest whatever is named, so a harness holds a wildcard subscriber to
// the preset's behaviour, where no Interest is answered on a unicast face, or to the extension's.
// The cooperative engine answers only where `interest-answer` is built (`Cargo.toml`) and the
// session's policy of that name is on, which an open whose document states nothing leaves off.
wz_abi_stamp::facts!(
    lists = [
        (
            wz_abi_stamp::ENGINE_FACT,
            &[if cfg!(feature = "engine-tokio") {
                wz_abi_stamp::ENGINE_TOKIO
            } else {
                wz_abi_stamp::ENGINE_COOP
            }]
        ),
        (
            wz_abi_stamp::BEYOND_PRESET_FACT,
            if cfg!(feature = "engine-tokio") {
                &[wz_abi_stamp::BEYOND_PRESET_INTEREST_ANSWER] as &[&str]
            } else {
                &[] as &[&str]
            }
        ),
    ]
);

#[cfg(test)]
mod released_tests {
    use super::{WZ_CAPI_PICO_ABI_MAJOR, WZ_CAPI_PICO_RELEASED_MAJORS};

    /// The record of released majors is ascending, each major once, and names none the library has
    /// not reached. Turned red by a major recorded twice, out of order, or past the ABI major.
    #[test]
    fn the_released_majors_are_ascending_and_reached() {
        assert!(WZ_CAPI_PICO_RELEASED_MAJORS
            .windows(2)
            .all(|pair| pair[0] < pair[1]));
        assert!(WZ_CAPI_PICO_RELEASED_MAJORS
            .iter()
            .all(|major| (1..=WZ_CAPI_PICO_ABI_MAJOR).contains(major)));
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    /// The facts note names the engine of this build, read back from the test executable as the
    /// harness reads it from the library. Turned red by a note that names the other engine, or by
    /// a build that carries none.
    #[test]
    fn the_facts_note_names_the_engine_of_this_build() {
        let exe = std::env::current_exe().expect("the test executable's path");
        let bytes = std::fs::read(exe).expect("the test executable reads");
        let facts = wz_abi_stamp::read_facts(&bytes)
            .expect("the test executable is an ELF file whose notes read")
            .expect("the test executable carries the facts note");
        let words: Vec<&str> = facts
            .list(wz_abi_stamp::ENGINE_FACT)
            .expect("the note lists the engine")
            .collect();
        let engine = if cfg!(feature = "engine-tokio") {
            wz_abi_stamp::ENGINE_TOKIO
        } else {
            wz_abi_stamp::ENGINE_COOP
        };
        assert_eq!(words, [engine]);
        let beyond: Vec<&str> = facts
            .list(wz_abi_stamp::BEYOND_PRESET_FACT)
            .expect("the note lists what the build does beyond the preset")
            .collect();
        let answers = cfg!(feature = "engine-tokio");
        assert_eq!(
            beyond,
            if answers {
                &[wz_abi_stamp::BEYOND_PRESET_INTEREST_ANSWER][..]
            } else {
                &[][..]
            }
        );
    }
}
