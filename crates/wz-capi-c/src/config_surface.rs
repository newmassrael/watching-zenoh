// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The config surface of this build: which keys of a stock zenoh config its reader and its sessions
//! honour, walked as a list (`wz_capi_c_config_honoured_count`, `wz_capi_c_config_honoured`), and
//! what it does with one key asked by name (`wz_capi_c_config_get_disposition`).
//!
//! zenoh-c has no such doors: a program hands its document to `z_open`. The callers are tools that
//! classify a config document or compare two builds' surfaces
//! (`scripts/lib/capi_c_config_surface.py`), so it is a capability off by default
//! (`config-surface`) that the builds those tools read turn on, as the layout report is
//! (`layout-doors`).

/// R2172 (open-debt item 548) — HOW MANY CONFIG KEYS WZ'S JSON5 READER HONOURS.
///
/// # ⚠ THIS IS THE EXACTLY-NAMED FINITE PART, NOT THE WHOLE ANSWER (R2797)
///
/// Walking this list to the end does NOT tell a caller which keys wz honours.
/// `HONOURED_CONFIG_KEYS` is one of five organs
/// [`wz_open_plan::zenoh_config::honours_config_key`] ORs together, and a path
/// the open reads out of the document's own `zext` member
/// (`zext/limits/MAX_SUBSCRIPTIONS`) is honoured and on no list of keys. A key
/// missing here may also be one this library reads and does not act on (a
/// storage's, `plugins/storage_manager/storages/<any name>/key_expr`), one out
/// of its build, or a typo, and the list tells none of them apart.
///
/// [`wz_capi_c_config_get_disposition`] is the door that answers; this one stays
/// because a finite list is still the right shape for the flat surface and
/// because the gates that COMPARE two builds' surfaces need a set, not a
/// predicate. Ask this one what wz names; ask that one what wz does.
///
/// # ⚠ WHOSE SURFACE THIS IS, because two live in this crate and they differ
///
/// It is `HONOURED_CONFIG_KEYS` — what `ZenohNodeConfig::from_json5` applies
/// when wz reads a stock zenoh config document. It is NOT the set
/// [`crate::session::z_open`] reads off a `z_owned_config_t`: that path takes
/// three (`connect/endpoints`, `listen/endpoints`, `mode`) through this crate's
/// own JSON5 parser, and says so at its own call site. Measured this round
/// rather than assumed, because reporting one of those two under the other's
/// name would be a confident wrong answer — the shape this repository refuses
/// harder than silence.
///
/// The door is here because this is where a GATE can reach it: the primary
/// caller is a tool in another language, exactly as `wz_capi_c_layout`'s doc
/// states for itself, not a C program branching on the result.
///
/// # The gap this closes
///
/// `wz_dissect_readable_surfaces` set the precedent: a build reports what it can
/// READ, derived from its own dispatch, so a consumer asks the artifact instead
/// of guessing. Configuration had no counterpart, and the route that left was
/// parsing [`wz_open_plan::zenoh_config`] — which fails in the direction
/// this repository keeps paying for. A parser aimed at a module that MOVED does
/// not go red; it matches nothing and reports an empty set. That is the
/// consumer-side face of "a population of zero reports green".
///
/// # Why this door is here and not beside its precedent
///
/// Measured, and it is the opposite of where item 548's own prescription
/// pointed. `wz-capi-dissect` does not depend on `wz-runtime-tokio`, and
/// `analysis_surface_parity.py`'s `NO_REACH_PATH[2]` already DECLARES that
/// neither analysis surface reads or writes configuration — *"they take capture
/// bytes and hand back documents"* — so a config symbol there would contradict a
/// live gate rather than merely widen a crate. This crate already takes
/// configuration (`z_config_*`, seventeen doors), already depends on
/// `wz-runtime-tokio`, and already carries wz-own doors of this exact shape:
/// `wz_capi_c_layout` (`crate::layout`), whose doc gives this door's argument word for
/// word — the alternative is a second copy of the list in the tool, which is the
/// drift hazard the exported form was introduced to remove.
///
/// # The surface of THIS build
///
/// The list is what this library honours, which is `HONOURED_CONFIG_KEYS` less the keys whose
/// reader is a capability the library was built without
/// ([`wz_open_plan::zenoh_config::CAPABILITY_HONOURED_KEYS`]): the traffic policy's keys in
/// a build without `interceptors`, `transport/link/tls` in one with neither a `tls/` nor a `quic/`
/// link, `gateway/south` in one without `router-node`. Two libraries built with different
/// capabilities answer different lists, and that difference is the one the door exists to
/// report. For such a key
/// [`wz_capi_c_config_get_disposition`] answers [`WZ_CAPI_C_CONFIG_NOT_IN_BUILD`]. It is less as
/// well the keys the engine this library's sessions run on drops and the keys those sessions do not
/// apply ([`wz_open_plan::open_plan::honoured_config_keys_of`]): an interest's wait and the
/// plugins its sessions do not host, each of which the disposition door answers as not honoured.
///
/// # Safety
/// None; takes no arguments and touches no memory.
#[no_mangle]
pub extern "C" fn wz_capi_c_config_honoured_count() -> usize {
    wz_open_plan::open_plan::honoured_config_keys_of::<crate::session::Build>(
        crate::session::SESSION_REACH,
    )
    .count()
}

/// R2172 (open-debt item 548) — the NUL-terminated name of honoured config key
/// `index`, or NULL past the end.
///
/// Indexed straight into the build's and its engine's part of `HONOURED_CONFIG_KEYS`
/// ([`wz_open_plan::open_plan::honoured_config_keys_of`]), which
/// keeps that list as its SSOT and is what keeps this door from becoming its
/// SECOND WRITER: a door that spelled
/// its own list would answer this call happily and drift the moment a key was
/// added. `the_config_surface_door_reports_the_constant_and_not_a_second_copy`
/// is where that is held, and it compares against the constant as a VALUE rather
/// than as text — a gate outside Rust cannot make that comparison without
/// parsing the module, which is the copy this door removes.
///
/// NULL past the end so the end of the list is a fact a caller can FIND, not a
/// length it has to trust — the walk `wz_capi_c_layout_name` already teaches.
///
/// The strings are NUL-terminated here rather than in the constant, so the
/// constant itself stays readable as plain Rust and its other readers
/// (`wz-ap-demo`'s coverage tests, `wz_reads_a_stock_zenohd_config`) are
/// untouched by this door existing.
///
/// # Safety
/// Takes no pointers; the returned pointer is `'static` and must not be freed.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_config_honoured(index: usize) -> *const std::ffi::c_char {
    use crate::nul_names::{holds_no_nul, names_in, nul_terminated_len, NulNames};
    // The build's keys are drawn from the constant, so its size is the table's room.
    const KEYS: &[&[&str]] = &[wz_open_plan::zenoh_config::HONOURED_CONFIG_KEYS];
    const _: () = assert!(holds_no_nul(KEYS));
    static NUL_TERMINATED: wz_host_sync::OnceLock<
        NulNames<{ nul_terminated_len(KEYS) }, { names_in(KEYS) }>,
    > = wz_host_sync::OnceLock::new();
    NUL_TERMINATED
        .get_or_init(|| {
            NulNames::of(wz_open_plan::open_plan::honoured_config_keys_of::<
                crate::session::Build,
            >(crate::session::SESSION_REACH))
        })
        .get(index)
}

/// What a key asked by name is to this build: one of the four `WZ_CAPI_C_CONFIG_*` answers.
#[allow(non_camel_case_types)]
pub type wz_capi_c_config_disposition_t = u8;

/// The four answers [`wz_capi_c_config_get_disposition`] writes through `out`.
///
/// The numbers are ABI: they are what a consumer in another language compares
/// against, so adding one is a `WZ_CAPI_C_ABI_REVISION` event (the fourth,
/// [`WZ_CAPI_C_CONFIG_NOT_IN_BUILD`], moved it to 15) and renumbering them is a
/// breaking one.
pub const WZ_CAPI_C_CONFIG_HONOURED: wz_capi_c_config_disposition_t = 0;
/// See [`WZ_CAPI_C_CONFIG_HONOURED`]. This build does not act on the key AND
/// SAYS SO ON PURPOSE.
pub const WZ_CAPI_C_CONFIG_DECLARED_UNHONOURED: wz_capi_c_config_disposition_t = 1;
/// See [`WZ_CAPI_C_CONFIG_HONOURED`]. This build has NO STATEMENT about the
/// key — a misspelling, or surface upstream grew after this build was cut.
pub const WZ_CAPI_C_CONFIG_UNKNOWN: wz_capi_c_config_disposition_t = 2;
/// See [`WZ_CAPI_C_CONFIG_HONOURED`]. wz honours the key in a library built with the capability
/// its reader belongs to, and THIS library was built without it: a configuration that states an
/// instruction there does not open, and one that states upstream's default opens and applies
/// nothing.
pub const WZ_CAPI_C_CONFIG_NOT_IN_BUILD: wz_capi_c_config_disposition_t = 3;

/// R2797 — WHAT THIS BUILD SAYS ABOUT ONE CONFIG KEY, ASKED BY NAME.
///
/// # Why a predicate and not a longer list
///
/// [`wz_capi_c_config_honoured`] enumerates, and an enumeration cannot answer
/// this question — not because the list is short but because a key absent from
/// it has more than one reason to be. `zext/limits/MAX_SUBSCRIPTIONS` is
/// honoured and unlisted, `plugins/storage_manager/storages/<name>/key_expr` is
/// read and not acted on for every `<name>` an operator writes, and a misspelt
/// key is neither, so a consumer walking that list to NULL would have to guess
/// which of them it holds.
///
/// So this door CALLS
/// [`wz_open_plan::zenoh_config::config_key_disposition`] rather than
/// spelling anything. That is the same argument
/// [`wz_capi_c_config_honoured`]'s doc makes for indexing the constant instead
/// of copying it, carried one step further: the in-tree SSOT is already a
/// predicate over five organs, and a door that mirrored one organ was always
/// going to answer for a fifth of it.
///
/// # Why more than two answers
///
/// A bool would merge "wz has looked at this key and does not read it" with
/// "nobody here has ever classified this", and those are opposite advice to the
/// operator who wrote the key: the first is a supported deployment, the second
/// is a typo. Merging them is the loss the consumer refused to take, which is
/// why handing them a bool would only have moved it back across the door.
///
/// The fourth, [`WZ_CAPI_C_CONFIG_NOT_IN_BUILD`], keeps a key this library was
/// built without the reader of apart from both: wz honours it, and a library
/// built with the capability would act on it.
///
/// # The key's spelling
///
/// `path` is a NUL-terminated key path with `/` SEPARATORS —
/// `transport/unicast/max_sessions`, not a dotted or JSON-pointer spelling.
/// Nothing is normalised on the way in, deliberately: a separator this door
/// silently accepted would make a misspelling look like a key, which is the one
/// direction [`WZ_CAPI_C_CONFIG_UNKNOWN`] exists to keep visible.
///
/// Returns `Z_ENULL` for a null argument, `Z_EPARSE` for a path that is not
/// UTF-8, and `Z_OK` otherwise. `*out` is set to
/// [`WZ_CAPI_C_CONFIG_UNKNOWN`] before anything else, so a caller that ignores
/// the return reads "no statement" rather than stack contents — the direction
/// of that mistake worth having.
///
/// # Safety
/// `path` must be null or a valid NUL-terminated string; `out` must be null or
/// valid and writable.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_config_get_disposition(
    path: *const std::ffi::c_char,
    out: *mut wz_capi_c_config_disposition_t,
) -> crate::result::ZResult {
    use crate::result::{Z_ENULL, Z_EPARSE, Z_OK};
    use wz_open_plan::zenoh_config::ConfigKeyDisposition as D;

    crate::ffi::guarded(|| {
        if out.is_null() {
            return Z_ENULL;
        }
        // SAFETY: checked non-null immediately above.
        unsafe { *out = WZ_CAPI_C_CONFIG_UNKNOWN };
        if path.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract — a NUL-terminated string.
        let Ok(path) = (unsafe { std::ffi::CStr::from_ptr(path) }).to_str() else {
            return Z_EPARSE;
        };
        // Answered for this library's sessions: a key only a session applies by what the session
        // reaches, and a key the reader honours by whether the engine the sessions run on acts on
        // it (`crate::session::Build`, `crate::session::SESSION_REACH`).
        let answer = match wz_open_plan::open_plan::config_key_disposition_of::<crate::session::Build>(
            path,
            crate::session::SESSION_REACH,
        ) {
            D::Honoured => WZ_CAPI_C_CONFIG_HONOURED,
            D::DeclaredUnhonoured => WZ_CAPI_C_CONFIG_DECLARED_UNHONOURED,
            D::Unknown => WZ_CAPI_C_CONFIG_UNKNOWN,
            D::NotInBuild => WZ_CAPI_C_CONFIG_NOT_IN_BUILD,
        };
        // SAFETY: checked non-null above.
        unsafe { *out = answer };
        Z_OK
    })
}

#[cfg(test)]
mod config_disposition_tests {
    use super::*;
    use crate::result::{Z_ENULL, Z_EPARSE, Z_OK};

    fn ask(path: &str) -> (crate::result::ZResult, wz_capi_c_config_disposition_t) {
        let c = std::ffi::CString::new(path).unwrap();
        let mut out = u8::MAX;
        // SAFETY: both pointers are valid for the call.
        let rc = unsafe { wz_capi_c_config_get_disposition(c.as_ptr(), &mut out) };
        (rc, out)
    }

    /// Two paths no index of `wz_capi_c_config_honoured` reaches are answered apart: one the
    /// open reads out of the document's `zext` member, honoured, and one of a storage the library's
    /// sessions do not host, declared and not acted on. Turned red by the door answering from the
    /// enumeration, which says the same of both.
    #[test]
    fn the_door_tells_apart_paths_no_index_of_the_enumeration_reaches() {
        for (path, want) in [
            ("zext/limits/MAX_SUBSCRIPTIONS", WZ_CAPI_C_CONFIG_HONOURED),
            (
                "plugins/storage_manager/storages/demo/key_expr",
                WZ_CAPI_C_CONFIG_DECLARED_UNHONOURED,
            ),
        ] {
            assert_eq!(ask(path), (Z_OK, want), "{path}");
            let mut found = false;
            for index in 0.. {
                // SAFETY: the door is documented to return NULL past the end.
                let p = unsafe { wz_capi_c_config_honoured(index) };
                if p.is_null() {
                    break;
                }
                // SAFETY: a non-NULL return is a 'static NUL-terminated string.
                if unsafe { std::ffi::CStr::from_ptr(p) }.to_str() == Ok(path) {
                    found = true;
                    break;
                }
            }
            assert!(
                !found,
                "the enumeration now carries {path}, so this witness proves nothing"
            );
        }
    }

    /// A key only a session applies is answered for THIS library's session: the per-key
    /// publication QoS is honoured in every build, the shared-memory subsystem where the library
    /// has shared memory, and the copy's threshold and the list of messages it is made for where
    /// it also has the session's provider, which copies a put, a query's value and a reply. A
    /// shared-memory key in a library without shared memory is out of its build.
    #[test]
    fn a_session_key_is_answered_for_this_librarys_session() {
        let shm = cfg!(feature = "zenoh-c-shared-memory");
        let provider = cfg!(all(
            feature = "zenoh-c-shared-memory",
            not(feature = "zenoh-c-no-unstable-api")
        ));
        let not_acted_on = if shm {
            WZ_CAPI_C_CONFIG_DECLARED_UNHONOURED
        } else {
            WZ_CAPI_C_CONFIG_NOT_IN_BUILD
        };
        assert_eq!(ask("qos/publication"), (Z_OK, WZ_CAPI_C_CONFIG_HONOURED));
        assert_eq!(
            ask("transport/shared_memory/mode"),
            (
                Z_OK,
                if shm {
                    WZ_CAPI_C_CONFIG_HONOURED
                } else {
                    WZ_CAPI_C_CONFIG_NOT_IN_BUILD
                }
            )
        );
        assert_eq!(
            ask("transport/shared_memory/transport_optimization/message_size_threshold"),
            (
                Z_OK,
                if provider {
                    WZ_CAPI_C_CONFIG_HONOURED
                } else {
                    not_acted_on
                }
            )
        );
        assert_eq!(
            ask("transport/shared_memory/transport_optimization/messages"),
            (
                Z_OK,
                if provider {
                    WZ_CAPI_C_CONFIG_HONOURED
                } else {
                    not_acted_on
                }
            )
        );
        // CONTROL: a key that is not a session's is answered by the reader, as before, in both
        // of the reader's answers. The keys are taken from the reader's own lists, so a key
        // moving from one list to the other moves the control with it.
        use wz_open_plan::open_plan::honoured_config_keys_of;
        use wz_open_plan::zenoh_config::{SESSION_HONOURED_KEYS, UNHONOURED_UPSTREAM_CONFIG_KEYS};
        match UNHONOURED_UPSTREAM_CONFIG_KEYS
            .iter()
            .copied()
            .find(|key| !SESSION_HONOURED_KEYS.contains(key))
        {
            Some(key) => assert_eq!(
                ask(key),
                (Z_OK, WZ_CAPI_C_CONFIG_DECLARED_UNHONOURED),
                "{key}"
            ),
            // The day the last such key is honoured the list holds a session's keys at most,
            // and the reader has no unhonoured answer left to give for any other.
            None => assert!(
                UNHONOURED_UPSTREAM_CONFIG_KEYS
                    .iter()
                    .all(|key| SESSION_HONOURED_KEYS.contains(key)),
                "the reader declares no key unhonoured outside a session's"
            ),
        }
        let honoured =
            honoured_config_keys_of::<crate::session::Build>(crate::session::SESSION_REACH)
                .find(|key| !SESSION_HONOURED_KEYS.contains(key))
                .expect("the reader honours a key that is not a session's in every build");
        assert_eq!(
            ask(honoured),
            (Z_OK, WZ_CAPI_C_CONFIG_HONOURED),
            "{honoured}"
        );
    }

    #[test]
    fn the_door_separates_a_declared_decision_from_a_typo() {
        assert_eq!(
            ask("plugins/storage_manager/storages/demo/replication"),
            (Z_OK, WZ_CAPI_C_CONFIG_DECLARED_UNHONOURED)
        );
        assert_eq!(
            ask("plugins/storage_manager/storages/demo/typo_field"),
            (Z_OK, WZ_CAPI_C_CONFIG_UNKNOWN)
        );
        assert_eq!(ask("mode"), (Z_OK, WZ_CAPI_C_CONFIG_HONOURED));
    }

    /// The paths of the document's `zext` member that the open reads are keys this library
    /// honours; a path below the member that the open refuses is not, a limit whose machines
    /// still read the build's value among them.
    #[test]
    fn the_door_honours_the_paths_of_the_wz_member_the_open_reads() {
        for path in [
            "zext",
            "zext/profile",
            "zext/policies",
            "zext/policies/key-set",
            "zext/limits",
            "zext/limits/MAX_SUBSCRIPTIONS",
        ] {
            assert_eq!(ask(path), (Z_OK, WZ_CAPI_C_CONFIG_HONOURED), "{path}");
        }
        for path in [
            "zext/colour",
            "zext/limits/max",
            "zext/limits/MAX_TASKS",
            "zext/policies/no-such-policy",
        ] {
            assert_eq!(ask(path), (Z_OK, WZ_CAPI_C_CONFIG_UNKNOWN), "{path}");
        }
        let limits = wz_session_core::limits::SESSION_LIMITS
            .iter()
            .map(|entry| (entry.id(), entry.read_from_snapshot()))
            .chain(
                wz_session_core::limits::RUNTIME_LIMITS
                    .iter()
                    .map(|entry| (entry.id(), entry.read_from_snapshot())),
            );
        for (limit, read) in limits {
            let path = format!("zext/limits/{limit}");
            let disposition = if read {
                WZ_CAPI_C_CONFIG_HONOURED
            } else {
                WZ_CAPI_C_CONFIG_UNKNOWN
            };
            assert_eq!(ask(&path), (Z_OK, disposition), "{path}");
        }
    }

    /// Every key the enumeration door reports must come back `Honoured` from
    /// the predicate door. The two doors are one answer asked twice; a
    /// disagreement means the finite half has drifted out of the chain.
    #[test]
    fn the_enumeration_is_a_subset_of_what_the_predicate_honours() {
        let mut checked = 0usize;
        for index in 0.. {
            // SAFETY: the door is documented to return NULL past the end.
            let p = unsafe { wz_capi_c_config_honoured(index) };
            if p.is_null() {
                break;
            }
            // SAFETY: a non-NULL return is a 'static NUL-terminated string.
            let key = unsafe { std::ffi::CStr::from_ptr(p) }.to_str().unwrap();
            assert_eq!(
                ask(key),
                (Z_OK, WZ_CAPI_C_CONFIG_HONOURED),
                "{key} is enumerated as honoured and the predicate disagrees"
            );
            checked += 1;
        }
        assert!(checked > 50, "only {checked} keys carried the comparison");
    }

    /// A key whose reader is a capability is honoured and enumerated by a library built with the
    /// capability, and by one built without it answered `NOT_IN_BUILD` and left out of the list.
    #[test]
    fn a_capability_key_is_answered_for_the_library_asked() {
        let enumerated: Vec<String> = (0..)
            .map(|index| {
                // SAFETY: the door is documented to return NULL past the end.
                unsafe { wz_capi_c_config_honoured(index) }
            })
            .take_while(|p| !p.is_null())
            .map(|p| {
                // SAFETY: a non-NULL return is a 'static NUL-terminated string.
                unsafe { std::ffi::CStr::from_ptr(p) }
                    .to_str()
                    .expect("a config key is UTF-8")
                    .to_owned()
            })
            .collect();
        let table = wz_open_plan::zenoh_config::CAPABILITY_HONOURED_KEYS;
        assert!(
            !table.is_empty(),
            "no capability key, so this proves nothing"
        );
        for (key, _, built) in table {
            let listed = enumerated.iter().any(|name| name == key);
            // A key of a capability the library has, which the engine of its sessions drops, is
            // answered by `a_key_this_librarys_engine_drops_is_not_answered_honoured`.
            let dropped =
                wz_open_plan::open_plan::engine_key_state::<crate::session::Build>(key).is_some();
            if *built && dropped {
                assert_eq!(
                    ask(key),
                    (Z_OK, WZ_CAPI_C_CONFIG_DECLARED_UNHONOURED),
                    "{key}"
                );
                assert!(!listed, "{key} is dropped by the engine and enumerated");
            } else if *built {
                assert_eq!(ask(key), (Z_OK, WZ_CAPI_C_CONFIG_HONOURED), "{key}");
                assert!(listed, "{key} is honoured here and not enumerated");
            } else {
                assert_eq!(ask(key), (Z_OK, WZ_CAPI_C_CONFIG_NOT_IN_BUILD), "{key}");
                assert!(!listed, "{key} is out of this library and enumerated");
            }
        }
    }

    /// A key the reader honours that the engine of this library's sessions drops is answered
    /// declared unhonoured and left out of the enumeration: the engine hosts no plugin, holds a
    /// current interest to the timeout a document states where the library asks one, for a
    /// liveliness get or for a node's clients, and weighs its links by the document's weights where
    /// the library holds a node. It closes a `tls/` or `quic/` link at its peer's expiry, so the
    /// key of it is honoured and enumerated where the build carries one of them. A key it acts on
    /// whenever it is read is honoured and enumerated (the CONTROL). Turned red by the door
    /// answering the reader's word whatever the engine, or by the enumeration listing a key the
    /// engine drops.
    #[test]
    fn a_key_this_librarys_engine_drops_is_not_answered_honoured() {
        use wz_open_plan::zenoh_config::{config_key_disposition, ConfigKeyDisposition};
        let listed: Vec<&str> = wz_open_plan::open_plan::honoured_config_keys_of::<
            crate::session::Build,
        >(crate::session::SESSION_REACH)
        .collect();
        let lease = "transport/link/tx/lease";
        assert_eq!(ask(lease), (Z_OK, WZ_CAPI_C_CONFIG_HONOURED), "CONTROL");
        assert!(listed.contains(&lease), "CONTROL");
        let dropped_where = |drops: bool| {
            if drops {
                WZ_CAPI_C_CONFIG_DECLARED_UNHONOURED
            } else {
                WZ_CAPI_C_CONFIG_HONOURED
            }
        };
        let node = cfg!(feature = "router-node");
        for (key, drops) in [
            (
                "routing/interests/timeout",
                !(node || cfg!(feature = "liveliness-get")),
            ),
            ("routing/router/linkstate/transport_weights", !node),
            ("plugins", true),
        ] {
            assert_eq!(ask(key), (Z_OK, dropped_where(drops)), "{key}");
            assert_eq!(listed.contains(&key), !drops, "{key}");
        }
        let leaf = "plugins/storage_manager/storages/demo/key_expr";
        assert_eq!(
            ask(leaf),
            (Z_OK, WZ_CAPI_C_CONFIG_DECLARED_UNHONOURED),
            "{leaf}"
        );
        let expiry = "transport/link/tls/close_link_on_expiration";
        let closes = cfg!(any(feature = "transport_tls", feature = "transport_quic"));
        if config_key_disposition(expiry) == ConfigKeyDisposition::Honoured {
            assert_eq!(ask(expiry), (Z_OK, dropped_where(!closes)));
            assert_eq!(listed.contains(&expiry), closes);
        }
    }

    /// The partition a node places its remotes by (`gateway/south`) is answered by the library's
    /// `router-node`: honoured by a library that holds a node, and `NOT_IN_BUILD` by one that does
    /// not. Turned red by a build that leaves the partition's reader out of a library that holds a
    /// node, which then refuses the key it carries.
    #[test]
    fn the_south_of_a_node_is_answered_by_router_node() {
        let want = if cfg!(feature = "router-node") {
            WZ_CAPI_C_CONFIG_HONOURED
        } else {
            WZ_CAPI_C_CONFIG_NOT_IN_BUILD
        };
        assert_eq!(ask("gateway/south"), (Z_OK, want));
    }

    #[test]
    fn a_refused_argument_is_not_a_fourth_disposition() {
        let mut out = u8::MAX;
        // SAFETY: a null path with a valid `out` is the documented case.
        let rc = unsafe { wz_capi_c_config_get_disposition(std::ptr::null(), &mut out) };
        assert_eq!(rc, Z_ENULL);
        assert_eq!(
            out, WZ_CAPI_C_CONFIG_UNKNOWN,
            "a caller ignoring the return must not read stack contents"
        );

        // SAFETY: a null `out` is the documented case; nothing is written.
        let rc =
            unsafe { wz_capi_c_config_get_disposition(c"mode".as_ptr(), std::ptr::null_mut()) };
        assert_eq!(rc, Z_ENULL);

        // Not UTF-8, so not a key path any document could carry.
        let bad = [0xffu8, 0x00];
        // SAFETY: `bad` is NUL-terminated and `out` is valid.
        let rc = unsafe {
            wz_capi_c_config_get_disposition(bad.as_ptr().cast::<std::ffi::c_char>(), &mut out)
        };
        assert_eq!(rc, Z_EPARSE);
        assert_eq!(out, WZ_CAPI_C_CONFIG_UNKNOWN);
    }
}

#[cfg(test)]
mod config_surface_tests {
    use super::*;

    /// R2172 (open-debt item 548) — THE CONFIG-SURFACE DOOR REPORTS THE
    /// CONSTANT, and is not a second copy of it.
    ///
    /// # Why the comparison is against the constant as a VALUE
    ///
    /// The failure this rules out is the one `wz_dissect_readable_surfaces`'
    /// own test names: asserting that the door "has some keys" passes just as
    /// well against a door that spelled its own list, and such a door is
    /// correct on the day it is written and wrong on the day a key is added.
    /// So the door's output is held against `HONOURED_CONFIG_KEYS` itself,
    /// element for element — which only a test INSIDE Rust can do. The gate
    /// outside (`scripts/lib/capi_c_config_surface.py`) deliberately does not
    /// try: reading the constant there would mean parsing the module, which is
    /// the second copy this door exists to remove, one language over.
    ///
    /// # The anti-vacuity leg, which is not decoration
    ///
    /// A build whose constant were empty would satisfy every assertion above
    /// vacuously — zero keys equal zero keys — while reporting a surface that
    /// tells a consumer nothing. That is this workspace's standing "a
    /// population of zero reports green", so the count is required to be
    /// non-zero and every key to be non-empty.
    #[test]
    fn the_config_surface_door_reports_the_constant_and_not_a_second_copy() {
        // The build's part of the constant: the constant itself less the keys of a capability this
        // library was built without and of one the engine of its sessions does not carry.
        let in_build: Vec<&str> = wz_open_plan::open_plan::honoured_config_keys_of::<
            crate::session::Build,
        >(crate::session::SESSION_REACH)
        .collect();

        let count = wz_capi_c_config_honoured_count();
        assert_eq!(
            count,
            in_build.len(),
            "the door's count and the constant it reports must be one fact"
        );
        assert!(
            count > 0,
            "a build reporting an empty config surface satisfies every \
             'the key is there' assertion vacuously"
        );

        for (index, expected) in in_build.iter().enumerate() {
            // SAFETY: `index` is below the reported count, and the returned
            // pointer is `'static` and NUL-terminated by construction.
            let got = unsafe {
                let raw = wz_capi_c_config_honoured(index);
                assert!(!raw.is_null(), "index {index} is NULL below the count");
                std::ffi::CStr::from_ptr(raw)
            };
            assert_eq!(
                got.to_str().expect("a config key is UTF-8"),
                *expected,
                "index {index} does not report the constant's key"
            );
            assert!(
                !expected.is_empty(),
                "an empty key would report a surface entry that names nothing"
            );
        }

        // The end is FINDABLE, not merely promised by the count: a consumer
        // walking to NULL is the shape `wz_capi_c_layout_name` teaches.
        // SAFETY: reading one past the end is the documented terminator call.
        assert!(
            unsafe { wz_capi_c_config_honoured(count) }.is_null(),
            "one past the end must be NULL so a walk can stop"
        );
    }
}
