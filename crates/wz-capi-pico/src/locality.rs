// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! pico's `z_locality_t`, and the locality an entity of this drop-in has.
//!
//! The option fields that carry a locality (`allowed_origin` on a subscriber and a
//! queryable, `allowed_destination` on a publisher, a put, a delete, a querier and a get)
//! exist only when pico's local subscriber or local queryable switch is on
//! (`vendor/zenoh-pico/include/zenoh-pico/api/types.h` @ `#if Z_FEATURE_LOCAL_SUBSCRIBER == 1`),
//! which this crate lays out with `locality-options-sub` and `locality-options-query`. Without
//! the switch pico passes `z_locality_default()` (ANY) and has no local path to take, so its
//! traffic is remote only; this crate says `Remote` for a build without the delivery
//! (`local-subscriber`, `local-queryable`), and ANY for one that carries it without the
//! fields, whose session's policy then decides alone. With the fields, each struct's field is
//! read through one method named as the field (`locality_option_field`), so a caller is the
//! same in every arm.
//!
//! With `locality-check` the two predicates zenoh-pico keeps inside its library are doors of
//! `zext.h` (`zext_locality_allows_local`, `zext_locality_allows_remote`), read by the same
//! mapping its option fields are read by, beside a third that tells a value zenoh-pico names from
//! one it does not (`zext_locality_is_valid`), which the two read as admitting both.

#[cfg(any(
    feature = "locality-options-sub",
    feature = "locality-options-query",
    feature = "locality-check",
    test
))]
use wz_session_core::locality::Locality;

/// pico `z_locality_t`, as wide as the target's C ABI makes it (`crate::c_enum`).
pub type z_locality_t = crate::c_enum::PicoEnum;

/// pico `Z_LOCALITY_ANY`: session-local and remote traffic.
pub const Z_LOCALITY_ANY: z_locality_t = 0;
/// pico `Z_LOCALITY_SESSION_LOCAL`: session-local traffic only.
pub const Z_LOCALITY_SESSION_LOCAL: z_locality_t = 1;
/// pico `Z_LOCALITY_REMOTE`: remote traffic only.
pub const Z_LOCALITY_REMOTE: z_locality_t = 2;

/// A caller's `z_locality_t` as wz's [`Locality`]. The values agree numerically. A value
/// pico does not name admits both directions, as pico's own predicates read it
/// (`vendor/zenoh-pico/include/zenoh-pico/utils/locality.h` @
/// `static inline bool _z_locality_allows_local(z_locality_t locality) {`, whose `default`
/// arm is the ANY arm), which is [`Locality::Any`]. Only an arm with a locality field
/// has a value to read.
#[cfg(any(
    feature = "locality-options-sub",
    feature = "locality-options-query",
    feature = "locality-check",
    test
))]
pub(crate) fn locality_from_pico(value: z_locality_t) -> Locality {
    match value {
        Z_LOCALITY_SESSION_LOCAL => Locality::SessionLocal,
        Z_LOCALITY_REMOTE => Locality::Remote,
        _ => Locality::Any,
    }
}

/// The locality an entity takes when its options are NULL or its arm has no field: what
/// `z_*_options_default` writes, `Z_LOCALITY_ANY`, where the build carries the delivery
/// `feature`, so the session's policy of that name decides whether its own traffic reaches the
/// entity; remote only without it.
macro_rules! default_locality {
    ($feature:literal) => {{
        #[cfg(feature = $feature)]
        let locality = wz_session_core::locality::Locality::Any;
        #[cfg(not(feature = $feature))]
        let locality = wz_session_core::locality::Locality::Remote;
        locality
    }};
}

/// Give `$ty` a method `$field()` answering the struct's locality field as a
/// [`Locality`](wz_session_core::locality::Locality) where the layout `$layout` gives the
/// struct the field, and [`default_locality`] of the delivery `$delivery` where it does not.
macro_rules! locality_option_field {
    ($ty:ty, $field:ident, $layout:literal, $delivery:literal) => {
        impl $ty {
            #[cfg(feature = $layout)]
            #[inline]
            pub(crate) fn $field(&self) -> wz_session_core::locality::Locality {
                crate::locality::locality_from_pico(self.$field)
            }

            #[cfg(not(feature = $layout))]
            #[inline]
            pub(crate) fn $field(&self) -> wz_session_core::locality::Locality {
                crate::locality::default_locality!($delivery)
            }
        }
    };
}

pub(crate) use {default_locality, locality_option_field};

/// Whether `locality` admits the session's own traffic: zenoh-pico's predicate
/// (`vendor/zenoh-pico/include/zenoh-pico/utils/locality.h` @
/// `static inline bool _z_locality_allows_local(z_locality_t locality) {`), which its library keeps
/// to itself. A value zenoh-pico does not name admits it, as that predicate's `default` arm does.
#[cfg(feature = "locality-check")]
#[no_mangle]
pub extern "C" fn zext_locality_allows_local(locality: z_locality_t) -> bool {
    locality_from_pico(locality).allows_local()
}

/// Whether `locality` admits the traffic of other sessions: zenoh-pico's predicate
/// (`vendor/zenoh-pico/include/zenoh-pico/utils/locality.h` @
/// `static inline bool _z_locality_allows_remote(z_locality_t locality) {`), which its library keeps
/// to itself. A value zenoh-pico does not name admits it, as that predicate's `default` arm does.
#[cfg(feature = "locality-check")]
#[no_mangle]
pub extern "C" fn zext_locality_allows_remote(locality: z_locality_t) -> bool {
    locality_from_pico(locality).allows_remote()
}

/// Whether `locality` is one of the three values zenoh-pico names. The two predicates above read
/// any other as admitting both directions, so a value taken from outside the program cannot be told
/// apart from `Z_LOCALITY_ANY` by them; this tells it.
#[cfg(feature = "locality-check")]
#[no_mangle]
pub extern "C" fn zext_locality_is_valid(locality: z_locality_t) -> bool {
    matches!(
        locality,
        Z_LOCALITY_ANY | Z_LOCALITY_SESSION_LOCAL | Z_LOCALITY_REMOTE
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The three values agree with wz's numbering, and a value pico does not name
    /// admits both directions, as pico's predicates' `default` arm does.
    #[test]
    fn a_pico_locality_reads_as_pico_reads_it() {
        assert_eq!(locality_from_pico(Z_LOCALITY_ANY), Locality::Any);
        assert_eq!(
            locality_from_pico(Z_LOCALITY_SESSION_LOCAL),
            Locality::SessionLocal
        );
        assert_eq!(locality_from_pico(Z_LOCALITY_REMOTE), Locality::Remote);
        assert_eq!(locality_from_pico(7), Locality::Any);
        assert_eq!(locality_from_pico(-1), Locality::Any);
    }

    /// A subscriber's and a queryable's options without the field take the locality of every
    /// entity of the build: remote only without the delivery, and every one with it, so that a
    /// build carrying the delivery with upstream's default layout leaves the choice to the
    /// session's policy. With the field, a zeroed struct holds `Z_LOCALITY_ANY`. Turned red by an
    /// options struct without the field that answers `Remote` where the build carries the
    /// delivery, which no policy could then turn on.
    #[test]
    fn options_without_the_field_take_the_builds_delivery() {
        let any_if = |carried: bool| {
            if carried {
                Locality::Any
            } else {
                Locality::Remote
            }
        };
        // SAFETY: both structs are plain integers, for which zeroes are a value.
        let subscriber: crate::session::z_subscriber_options_t = unsafe { core::mem::zeroed() };
        assert_eq!(
            subscriber.allowed_origin(),
            if cfg!(feature = "locality-options-sub") {
                Locality::Any
            } else {
                any_if(cfg!(feature = "local-subscriber"))
            }
        );
        #[cfg(feature = "queryable")]
        {
            // SAFETY: as above.
            let queryable: crate::query::z_queryable_options_t = unsafe { core::mem::zeroed() };
            assert_eq!(
                queryable.allowed_origin(),
                if cfg!(feature = "locality-options-query") {
                    Locality::Any
                } else {
                    any_if(cfg!(feature = "local-queryable"))
                }
            );
        }
    }

    /// The two doors answer zenoh-pico's two predicates value for value, a value it does not name
    /// admitting both. Turned red by a door that reads an unnamed value as remote only, or that
    /// swaps the two answers of the session-local or the remote locality.
    #[cfg(feature = "locality-check")]
    #[test]
    fn the_exported_predicates_answer_picos_table() {
        for (locality, local, remote) in [
            (Z_LOCALITY_ANY, true, true),
            (Z_LOCALITY_SESSION_LOCAL, true, false),
            (Z_LOCALITY_REMOTE, false, true),
            (7, true, true),
            (-1, true, true),
        ] {
            assert_eq!(zext_locality_allows_local(locality), local, "{locality}");
            assert_eq!(zext_locality_allows_remote(locality), remote, "{locality}");
        }
    }

    /// The three values zenoh-pico names are valid and every other is not, though the predicates
    /// read those others as `Z_LOCALITY_ANY`. Turned red by a door that answers through
    /// `locality_from_pico`, which folds an unnamed value into `Any`.
    #[cfg(feature = "locality-check")]
    #[test]
    fn only_the_three_named_localities_are_valid() {
        for named in [Z_LOCALITY_ANY, Z_LOCALITY_SESSION_LOCAL, Z_LOCALITY_REMOTE] {
            assert!(zext_locality_is_valid(named), "{named}");
        }
        for unnamed in [3, 7, -1, z_locality_t::MAX, z_locality_t::MIN] {
            assert!(!zext_locality_is_valid(unnamed), "{unnamed}");
            assert!(zext_locality_allows_local(unnamed) && zext_locality_allows_remote(unnamed));
        }
    }
}
