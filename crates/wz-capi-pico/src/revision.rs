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
//! additions, as each step below says; the conventions make every addition move it. It started
//! at 1 because the library had no revision before, so there was no earlier number to be
//! compatible with.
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

/// The ABI major: what a program compiled against `zext/version.h`'s `ZEXT_ABI_MAJOR` runs on.
pub const WZ_CAPI_PICO_ABI_MAJOR: u32 = 1;

/// The ABI majors a release has shipped, ascending: the one record of which majors a program may
/// already have been built against.
///
/// A major binds a program only once a library of it is released, so the rule that a break moves
/// the major holds from that release on (`scripts/lib/capi_abi_baseline_gate.py`): within a major
/// no release recorded here, a break moves the revision alone, as an addition does. That is no
/// freeze and no exemption, only the point where a program can exist. The record sits beside the
/// major it is about, read by the same reader the package script names the DLL with, and the
/// package script's `--release` refuses a package of a major not recorded here, so a release is cut
/// only from a commit that records it and the record cannot lag the release.
pub const WZ_CAPI_PICO_RELEASED_MAJORS: &[u32] = &[];

/// The revision the stamp carries.
///
/// It moved to 2 when the meaning of a wz-only behaviour changed: with a registered clock
/// (`zext_clock_source_register`), `z_timestamp_new` gives a program the clock's time whatever
/// the clock's standing, and the `clock-quality-stamping` policy holds back only the data the node
/// stamps; at 1 a `trusted-only` build gave a program no time until the clock was reported trusted.
/// Also at 2, every time one session gives strictly increases, whichever clock it is read from and
/// whether a program asks for it (`z_timestamp_new`) or the session's advanced publisher stamps a
/// sample with it: one last time given per session, which the session's node clock learns. So a
/// stamp made after a registered clock ahead of the system clock is removed goes on from the last
/// one given, and a sample is never stamped at or before a time a program was given; at 1 the
/// first was the system clock's reading and the two were not ordered against each other. And at 2
/// an advanced put or delete that cannot be given a time is refused with
/// `Z_ERR_TIMESTAMP_GENERATION_FAILED` and sends nothing, as pico refuses the put whose
/// `z_timestamp_new` failed: a session with no time left, and a `trusted-only` build whose clock
/// is not yet reported synchronised; at 1 the second sent the sample stamped with the system clock.
///
/// It moved to 3 when a process pool's slot became its object's own size: the report of a size
/// class (`zext_object_pool_class_t`) grew a `bytes` field, the bytes its slots take, and its
/// `slot_bytes` became the class's largest slot rather than the size of each of its slots, so a
/// program built against 2 hands the door a report too small and reads the slots' bytes wrongly.
///
/// It moved to 4 when a querier and a declared key expression took a slot of a pool of their own:
/// the counts a program states (`zext_object_pool_counts_t`) grew `queriers` and `keyexprs`
/// after `payload_bytes`, so a program built against 3 hands the door counts too small.
///
/// It moved to 5 when the structs a door reads from or writes into the program's memory took their
/// own size (`crate::sized`): `struct_size` is now the first field of
/// `zext_object_pool_counts_t`, `zext_object_pool_class_t`, `zext_session_memory_t`,
/// `zext_session_memory_row_t`, `zext_replay_publisher_counts_t`,
/// `zext_replay_subscriber_counts_t`, `zext_e2e_verdict_t` (and so of the verdict a
/// `zext_replay_sample_t` carries), `zext_instance_key_t`, `zext_message_entry_t`,
/// `zext_event_t` and `zext_segment_result_t`, so a program built against 4 hands structs whose
/// first field the library reads as their size. The reading a program's resource source writes
/// (`zext_resource_reading_t`) took one too, which the library sets before it calls the source.
/// From 5 on a field is added at the end, read or written only in a struct whose `struct_size`
/// holds it, so adding one does not move the revision.
///
/// It moved to 6 when the bytes of payload became three pools of fixed blocks: the counts a
/// program states (`zext_object_pool_counts_t`) gave `payload_bytes` up, refusing one not zero
/// with `Z_EINVAL`, and took `small_payload_blocks`, `medium_payload_blocks` and
/// `large_payload_blocks` at the end; and the report of a size class counts the payload blocks of
/// its size among its slots. So a program built against 5 that states payload bytes has its
/// counts refused.
///
/// It moved to 7 when the last structs without a `size_t` size first took one: the report of a
/// step (`zext_session_step_report_t`), which had none, and the two structs a callback is handed
/// whose size was a 32-bit word among their fields (`zext_declaration_event_t`,
/// `zext_stream_loss_t`).
/// So a program built against 6 hands a report whose first field the library reads as its size,
/// and reads an event or a loss at offsets they no longer have.
///
/// It moved to 8 when `zext.h` named `ZEXT_ERR_NO_OWNED_ADDRESS`, the refusal of an open whose
/// derived zid needs an own address the config does not name: an addition, so a program built
/// against 7 keeps working and one built against 8 may test for the new code.
///
/// It moved to 9 with the Windows release library's doors and the admin space's arm. `zext.h`
/// named `ZEXT_ERR_KEY_OUTSIDE_SET` and `ZEXT_ERR_KEY_ROLE_UNDECLARED`, the refusals of a key a
/// closed key set does not hold and of a key whose role was not declared, and declared the doors
/// of options for gets and declaration watches, publication options and publisher settings, link
/// sets and their reads, put retry, channels in program memory, link facts and peers, history
/// storage, session regions and tasks: each an addition behind its own capability, so a program
/// built against 8 keeps working and one built against 9 may call what its build carries. And the
/// stamp's layout took a fifth value, `admin_space`: zenoh-pico's admin space grows the open
/// options a program allocates (`z_open_options_t` gains `auto_start_admin_space`), so a library
/// with it and one without are two arms of the header, and a tool that reads the stamp tells them
/// apart. No arm changed: the arm the C ABI froze on 2026-12-02 (`host-peer-ext`) keeps the admin
/// space off, and the arm with it is a profile of its own (`host-peer-ext-admin`).
///
/// It moved to 10 when `zext.h` became an umbrella over the `zext/` headers and
/// `zext/errors.h` named, as `ZEXT_ERR_*`, the eleven zenoh-pico codes a door returns that
/// `zext.h` had documented only by their zenoh-pico spelling: each an alias of the same value,
/// an addition, so a program built against 9 keeps working and one built against 10 may spell a
/// door's refusals by the extension's own names.
///
/// It moved to 11 when a pico session's outbound key gate became its policy's
/// (`outbound-key-canon`, off by default as zenoh-pico): `zext_session_facts_t` appends
/// `outbound_key_canon` after its members, so the extension's replay doors judge a key by the
/// session's gate, and `ZEXT_INTERFACE_MINOR` moves to 5. The core writes the session facts as far
/// as the caller's `struct_size` holds them, so a program built against 10 keeps working and reads
/// no gate, which is off.
///
/// It moved to 12 with the extension's final form, the one re-baseline before the first release
/// (the owner's ruling R0, 2026-12-03; `docs/design/zext-conventions.md`). Every door, handle and
/// struct of the `zext/` headers follows the conventions: functions alone under a capability's
/// guard, a sized struct opened by `size_t struct_size` with no hidden padding, flags as `bool`,
/// typed constants per family, `get_`/`set_` names, a closure for every callback with its
/// context last, one options struct per write and get in place of the `_with_retry` and
/// `_on_links` doors, a pointer type for every door and the four generic macros for every
/// handle. These are breaks, not additions: no release was recorded before them, so the frozen
/// baselines were rewritten once (`--rebase-before-first-release`), and a program built against
/// 11 is rebuilt against 12. The extension interface's minor is 6 (the time base at 5, the
/// session facts' outbound key gate at 6).
///
/// It moved to 13 when the doors of `zext_testing.h` went behind their own capability
/// (`testing-doors`, off by default and refused in a release profile): the stamp names
/// `ZEXT_FEATURE_TESTING_DOORS` and `zext/version.h` names `ZEXT_CAP_TESTING_DOORS` (104), both
/// additions, so a program built against 12 keeps working and one built against 13 may ask
/// whether the library carries the test doors. No release arm carries them.
///
/// It moved to 14 with the transfer doors (`zext/transfer.h`): one message cut into protected
/// segments and joined again whole, behind `transfer-sender` (`ZEXT_CAP_TRANSFER_SENDER`, 105)
/// and `transfer-receiver` (`ZEXT_CAP_TRANSFER_RECEIVER`, 106), both off by default. Every door,
/// handle and constant is an addition, so a program built against 13 keeps working.
///
/// It moved to 15 when reads of one session from several threads at once took a capability of
/// their own (`concurrent-reads`: a read beside the read task waits for the reader's seat and
/// leads the next read): the stamp names `ZEXT_FEATURE_CONCURRENT_READS` and `zext/version.h`
/// names `ZEXT_CAP_CONCURRENT_READS` (107), both additions, so a program built against 14 keeps
/// working and one built against 15 may ask whether its library reads a session from several
/// threads at once. No release arm carries it: a release session has one reader, as zenoh-pico's
/// has.
///
/// It moved to 16 when the capability macros a library's `zenoh-pico/config.h` states and the
/// `zext/` headers test took the namespace of the C API they guard: `ZEXT_FEATURE_<ID>` in place
/// of the core's own prefix, one name with no alias. A shipped header is the consumer's, and a
/// feature macro of another prefix than the API's was the one name of the core a program had to
/// spell. The old names are gone, which is a break: a program whose `#if` tests one sees every
/// door it guards as absent, so it is rebuilt against the new names. No library of major 1 has
/// been released (`WZ_CAPI_PICO_RELEASED_MAJORS`), so the major stays.
///
/// It moved to 17 when what a session puts on the wire as its peer's lease expires took a
/// capability of its own (`lease-expiry-close`: a Close carrying EXPIRED before the link is let
/// go, as zenoh-pico's lease task sends): the stamp names `ZEXT_FEATURE_LEASE_EXPIRY_CLOSE` and
/// `zext/version.h` names `ZEXT_CAP_LEASE_EXPIRY_CLOSE` (108), both additions, so a program built
/// against 16 keeps working and one built against 17 may ask whether its library tells the peer.
/// Every pico arm carries it by default, so a library built as before behaves as before; a build
/// without it ends an expired link with nothing on the wire, as zenoh does.
///
/// It moved to 18 when two capabilities every build came to have were retired: `tx-probe` (79),
/// a blocking send that probes its links and waits for room with nothing of the session held, and
/// `tx-stream-owed` (83), a stream link that keeps what its stream did not take. Neither is a
/// switch any more: their `ZEXT_CAP_*` constants and `ZEXT_FEATURE_*` macros are gone, their ids
/// are never given again (`zext/version.h` lists them retired), and `zext_capability_present`
/// answers false for them. A program whose `#if` tests either sees it absent and is rebuilt; no
/// library of major 1 has been released, so the major stays.
///
/// It moved to 19 when a link's rejoining of its fragments took a capability of its own
/// (`reassembly-router`: the session's pool of chain buffers shared by its faces, a quota of
/// chains a face and a deadline a chain; off, a link rejoins in one buffer for each reliability, as
/// zenoh-pico does): the stamp names `ZEXT_FEATURE_REASSEMBLY_ROUTER` and `zext/version.h` names
/// `ZEXT_CAP_REASSEMBLY_ROUTER` (109), both additions, so a program built against 18 keeps working
/// and one built against 19 may ask whether its library rejoins in the Router. No release arm
/// carries it: a release library rejoins as zenoh-pico does.
pub const WZ_CAPI_PICO_ABI_REVISION: u32 = 19;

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
