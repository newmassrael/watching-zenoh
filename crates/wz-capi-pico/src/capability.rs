// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_capability_present`: whether the library a program runs on was built with a capability
//! (rule D1 of `docs/design/zext-conventions.md`).
//!
//! A host program shipped once runs against libraries built with different features, so it asks
//! by a capability's stable id (`ZEXT_CAP_*` of `zext/version.h`, declared in every build)
//! before it calls a door of it, rather than finding the door missing. An image built for one
//! deployment knows its build at compile time, so the MCU presets leave this capability out.

use crate::version_info::zext_capability_t;

/// Each capability's id, as `zext/revision.h` declares it, and whether this build has it, which is
/// whether it has the crate's feature of the capability's name in the catalog
/// (`deploy/wz-config.toml`), or for one held where its build is (`held_when`), what the engine
/// says of its build (`built!`). An id is never reused or renumbered; a new capability takes the next
/// number, and a retired one (`RETIRED`) leaves its gap. The rows are generated
/// (`capabilities_generated.rs`, from the register `docs/abi/capi-pico/register.toml`).
///
/// The names are the tests' alone (`NAMED`): a row of the library's table that held its name would
/// hold the name's address, which the loader of a shared library relocates in every process.
macro_rules! capabilities {
    ($($id:literal $name:tt)*) => {
        const CAPABILITIES: &[(zext_capability_t, bool)] = &[$(($id, built!($name)),)*];

        /// Each row of [`CAPABILITIES`] with its name.
        #[cfg(test)]
        const NAMED: &[(zext_capability_t, &str, bool)] = &[$(($id, $name, built!($name)),)*];
    };
}

/// Whether this build has the capability `$name`: a capability held where its build is
/// (`held_when` in the catalog) has no feature, and the engine answers it from the form it was
/// built in, which is what the header's `ZEXT_FEATURE_*` of it states (`wz_config.py` holds each
/// held capability to an arm here); every other one is its feature.
macro_rules! built {
    ("rest-puts") => {
        wz_capi_coop::CARRIES_REST_PUTS
    };
    ("window-joins") => {
        wz_capi_coop::CARRIES_WINDOW_JOINS
    };
    ($name:tt) => {
        cfg!(feature = $name)
    };
}

/// The ids of capabilities whose behaviour every build came to have, by name: never given again,
/// so a test holds the table and the header to them.
macro_rules! retired_capabilities {
    ($($id:literal $name:tt)*) => {
        #[cfg(test)]
        const RETIRED: &[(zext_capability_t, &str)] = &[$(($id, $name),)*];
    };
}

include!("capabilities_generated.rs");

/// Whether this library was built with the capability `cap`; an id it does not know, 0
/// among them, answers false. In a build with `capability-query`.
#[no_mangle]
pub extern "C" fn zext_capability_present(cap: zext_capability_t) -> bool {
    CAPABILITIES.iter().any(|&(id, built)| id == cap && built)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::version_info::{header_capabilities, REVISION_H};

    /// A retired id is in neither the table nor the header's constants, answers false as an id the
    /// library does not know, and is listed retired by the header. Turned red by a capability
    /// given a retired id, or a retired row or constant left in place.
    #[test]
    fn a_retired_id_is_never_given_again() {
        let declared = header_capabilities();
        for &(id, name) in RETIRED {
            assert!(
                CAPABILITIES.iter().all(|&(row, _)| row != id),
                "{name}: no row of the table"
            );
            assert!(
                declared.iter().all(|&(_, row)| row != id),
                "{name}: no constant of the header"
            );
            assert!(!zext_capability_present(id), "{name}: answers false");
            assert!(
                REVISION_H.contains(&format!(" *   {id}  {name}, revision ")),
                "{name}: the header lists it retired"
            );
        }
    }

    /// The table holds every id of the header under the same name, and nothing else. Turned red by
    /// an id of the header the table lacks, or a table row whose id the header gives another name.
    #[test]
    fn the_table_is_the_headers_ids() {
        let mut table: Vec<(String, zext_capability_t)> = NAMED
            .iter()
            .map(|&(id, name, _)| (name.to_uppercase().replace('-', "_"), id))
            .collect();
        let mut declared = header_capabilities();
        table.sort();
        declared.sort();
        assert_eq!(table, declared);
    }

    /// A capability held where its build is answers what the engine says of the form it was built
    /// in, never a feature of its name, which the crate has not. Turned red by a held capability's
    /// row answered from `cfg!(feature = ...)`, which is false in every build.
    #[test]
    fn a_held_capability_answers_what_the_engine_says_of_its_build() {
        for (name, built) in [
            ("rest-puts", wz_capi_coop::CARRIES_REST_PUTS),
            ("window-joins", wz_capi_coop::CARRIES_WINDOW_JOINS),
        ] {
            let row = NAMED
                .iter()
                .find(|&&(_, named, _)| named == name)
                .expect("a held capability has an id");
            assert_eq!(row.2, built, "{name}: the table's answer");
            assert_eq!(
                zext_capability_present(row.0),
                built,
                "{name}: the door's answer"
            );
        }
    }

    /// Each id answers whether its feature is in this build, this door's own among them; 0 and an
    /// id past the table answer false. Turned red by a door that answers true for an id it does
    /// not know, or by a row whose answer is not its feature's.
    #[test]
    fn each_id_answers_its_feature() {
        assert_eq!(
            NAMED
                .iter()
                .map(|&(id, _, built)| (id, built))
                .collect::<Vec<_>>(),
            CAPABILITIES,
            "the library's table is the named one's ids and answers"
        );
        for &(id, name, built) in NAMED {
            assert_eq!(zext_capability_present(id), built, "{name}");
        }
        let own = NAMED
            .iter()
            .find(|&&(_, name, _)| name == "capability-query")
            .expect("the door's own capability has an id");
        assert!(zext_capability_present(own.0));
        assert!(!zext_capability_present(0));
        let past = CAPABILITIES.iter().map(|&(id, _)| id).max().unwrap_or(0) + 1;
        assert!(!zext_capability_present(past));
        assert!(!zext_capability_present(zext_capability_t::MAX));
    }
}
