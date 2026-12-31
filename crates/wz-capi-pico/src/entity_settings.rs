// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A standing subscriber's and queryable's settings, read and changed: the doors
//! `zext_subscriber_get_settings`, `zext_subscriber_set_settings`, `zext_queryable_get_settings`
//! and `zext_queryable_set_settings` of the `entity-settings` capability
//! (`docs/design/zext-publication-options.md`, section 3).
//!
//! zenoh-pico reads a subscriber's allowed origin and a queryable's completeness and allowed origin
//! as it declares them and keeps them (`vendor/zenoh-pico/include/zenoh-pico/api/types.h` @
//! `bool complete;`); no door reads them back or changes them. Here the engine changes them in the
//! entity's row, which keeps its id, its callback and its key, and tells each peer what the change
//! owes it under that id: a completeness again by the declaration, which a receiver takes as the
//! same entity with new information (`zenoh/src/net/routing/hat/peer/queries.rs` @
//! `.and_modify(|(_, old_info)| *old_info = *info)`), and an origin that stops admitting remote
//! traffic by the retraction, as zenoh-pico declares such an entity to no peer
//! (`vendor/zenoh-pico/src/net/primitives.c` @ `if (_z_locality_allows_remote(allowed_origin)) {`).

use crate::locality::z_locality_t;
use crate::result::{
    ZResult, ZEXT_ERR_UNSUPPORTED, Z_EINVAL, Z_ERR_ENTITY_UNKNOWN, Z_ERR_SESSION_CLOSED,
    Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_OK,
};
use crate::sized::Out;
use wz_capi_port::{ChangeRefusal, EntitySettings, SessionApi, SettingsChange};
use wz_session_core::locality::Locality;

/// The bits of [`zext_entity_settings_t::stated`] (`ZEXT_ENTITY_SETTINGS_*`).
pub type zext_entity_settings_stated_t = u32;

/// The `complete` member is stated; a queryable's alone.
pub const ZEXT_ENTITY_SETTINGS_COMPLETE: zext_entity_settings_stated_t = 1 << 0;

/// The `allowed_origin` member is stated.
pub const ZEXT_ENTITY_SETTINGS_ORIGIN: zext_entity_settings_stated_t = 1 << 1;

/// Every bit of `stated` this library has a member for.
const SETTINGS_KNOWN: u32 = ZEXT_ENTITY_SETTINGS_COMPLETE | ZEXT_ENTITY_SETTINGS_ORIGIN;

/// A subscriber's or a queryable's settings, as the reading doors write them and the changing doors
/// read them, in a struct the program sized (`crate::sized`, `crate::sized_in`). The members are
/// bytes, as wide on every target, since a byte of a program's `bool` that is neither 0 nor 1 is no
/// Rust `bool` and zenoh-pico's `z_locality_t` is as wide as the target's enums. `reserved` is
/// zero; it keeps the struct free of padding on every target, so a member a later library adds
/// lies past the bytes of this one.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct zext_entity_settings_t {
    /// The bytes of the struct the program was compiled with; the read sets it to the bytes it
    /// wrote.
    pub struct_size: usize,
    /// The `ZEXT_ENTITY_SETTINGS_*` bits of the members below that are stated: all the entity's
    /// kind has as read, those to change as handed to the change.
    pub stated: zext_entity_settings_stated_t,
    /// Whether a queryable answers for the whole of its key; not zero is true.
    pub complete: u8,
    /// A `z_locality_t` value: the origins of what a subscriber hears, or of the queries a
    /// queryable answers.
    pub allowed_origin: u8,
    /// Zero.
    pub reserved: [u8; 2],
}

// SAFETY: `#[repr(C)]`, `struct_size` first.
crate::sized::sized_out!(unsafe zext_entity_settings_t as zext_entity_settings_written);

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are its absent values: nothing
// stated.
crate::sized_in::sized_in!(unsafe zext_entity_settings_t, reserved: [reserved]);

/// What a kind of entity has of the settings, which its doors read and change it by.
#[derive(Clone, Copy, Debug)]
struct Kind {
    /// Whether it has a completeness: a queryable's.
    completes: bool,
    /// Whether this build hands the session's own traffic to an entity of the kind, without which
    /// the peers' is all an origin can admit.
    hears_local: bool,
}

/// A subscriber's: an origin, which admits the session's own samples where the build delivers
/// them (`local-subscriber`).
const SUBSCRIBER: Kind = Kind {
    completes: false,
    hears_local: cfg!(feature = "local-subscriber"),
};

/// A queryable's: a completeness and an origin, which admits the session's own queries where the
/// build answers them (`local-queryable`).
#[cfg(feature = "queryable")]
const QUERYABLE: Kind = Kind {
    completes: true,
    hears_local: cfg!(feature = "local-queryable"),
};

/// The settings `read` is, every member `kind` has stated. The origin's byte is zenoh-pico's
/// value, which wz's locality agrees with.
fn settings_of(read: EntitySettings, kind: Kind) -> zext_entity_settings_t {
    zext_entity_settings_t {
        struct_size: core::mem::size_of::<zext_entity_settings_t>(),
        stated: if kind.completes {
            SETTINGS_KNOWN
        } else {
            ZEXT_ENTITY_SETTINGS_ORIGIN
        },
        complete: u8::from(read.complete),
        allowed_origin: read.origin as u8,
        reserved: [0; 2],
    }
}

/// The change `settings` asks of an entity of `kind`: the members they state, each other kept,
/// or the code they answer. `ZEXT_ERR_UNSUPPORTED` for a bit of `stated` this library has no
/// member for, a reserved byte that is not zero, or an origin of the session's own traffic alone in
/// a build that hands an entity of the kind none, where one that admits it beside the peers' is the
/// peers' alone; `Z_EINVAL` for a completeness stated of a kind that has none and for an origin
/// zenoh-pico's enum does not name.
fn change_of(settings: &zext_entity_settings_t, kind: Kind) -> Result<SettingsChange, ZResult> {
    if settings.stated & !SETTINGS_KNOWN != 0 || settings.reserved != [0; 2] {
        return Err(ZEXT_ERR_UNSUPPORTED);
    }
    let complete = if settings.stated & ZEXT_ENTITY_SETTINGS_COMPLETE != 0 {
        if !kind.completes {
            return Err(Z_EINVAL);
        }
        Some(settings.complete != 0)
    } else {
        None
    };
    let origin = if settings.stated & ZEXT_ENTITY_SETTINGS_ORIGIN != 0 {
        let origin = crate::locality::locality_of(z_locality_t::from(settings.allowed_origin))?;
        Some(match origin {
            origin if kind.hears_local => origin,
            // Nothing would reach the entity.
            Locality::SessionLocal => return Err(ZEXT_ERR_UNSUPPORTED),
            // zenoh-pico gives every entity of such a build the origin of everyone
            // (`vendor/zenoh-pico/src/api/api.c` @
            // `z_locality_t allowed_origin = z_locality_default();`), which the peers' traffic
            // alone reaches: the settings read back say what it hears, as its declaration does.
            Locality::Any | Locality::Remote => Locality::Remote,
        })
    } else {
        None
    };
    Ok(SettingsChange { origin, complete })
}

/// The code of an engine's refusal to read or change an entity's settings.
fn code_of(refusal: ChangeRefusal) -> ZResult {
    match refusal {
        ChangeRefusal::Unsupported => ZEXT_ERR_UNSUPPORTED,
        ChangeRefusal::Closed => Z_ERR_SESSION_CLOSED,
        ChangeRefusal::Undeclared => Z_ERR_ENTITY_UNKNOWN,
        ChangeRefusal::NotOfKind => Z_EINVAL,
        ChangeRefusal::NoRoom => Z_ERR_SYSTEM_OUT_OF_MEMORY,
    }
}

/// Write the settings of the entity whose block `loaned` is into `out`, as an entity of `kind`:
/// one body for both kinds, each block holding the entity's handle
/// (`crate::entity_handle::EntityHandle`).
///
/// # Safety
/// `loaned` is null or a live loaned subscriber or queryable of this library, of `kind`; `out`
/// is null or a struct of `struct_size` writable bytes.
#[inline(never)]
unsafe fn get_settings(
    loaned: *const core::ffi::c_void,
    out: *mut zext_entity_settings_t,
    kind: Kind,
) -> ZResult {
    // SAFETY: the caller's.
    let Some(handle) = (unsafe { crate::entity_handle::entity_of(loaned) }) else {
        return crate::abi::vacant_code(loaned, Z_ERR_ENTITY_UNKNOWN);
    };
    // SAFETY: the caller's.
    let out = match unsafe { Out::of(out) } {
        Ok(out) => out,
        Err(code) => return code,
    };
    let Some(engine) = handle.engine() else {
        return Z_ERR_SESSION_CLOSED;
    };
    match SessionApi::entity_settings(&*engine, handle.row()) {
        Ok(read) => {
            out.put(&settings_of(read, kind));
            Z_OK
        }
        Err(refusal) => crate::session::shut_or(&engine, code_of(refusal)),
    }
}

/// Change the members `settings` states of the entity whose block `loaned` is, as an entity of
/// `kind`: one body for both kinds.
///
/// # Safety
/// `loaned` is null or a live loaned subscriber or queryable of this library, of `kind`;
/// `settings` is null or a struct of `struct_size` readable bytes.
#[inline(never)]
unsafe fn set_settings(
    loaned: *const core::ffi::c_void,
    settings: *const zext_entity_settings_t,
    kind: Kind,
) -> ZResult {
    // SAFETY: the caller's.
    let Some(handle) = (unsafe { crate::entity_handle::entity_of(loaned) }) else {
        return crate::abi::vacant_code(loaned, Z_ERR_ENTITY_UNKNOWN);
    };
    // SAFETY: the caller's.
    let settings = match unsafe { crate::sized_in::read_in(settings) } {
        Ok(settings) => settings,
        Err(code) => return code,
    };
    let change = match change_of(&settings, kind) {
        Ok(change) => change,
        Err(code) => return code,
    };
    let Some(engine) = handle.engine() else {
        return Z_ERR_SESSION_CLOSED;
    };
    let changed = SessionApi::change_entity(&*engine, handle.row(), change);
    crate::session::shut_or(&engine, changed.map_or_else(code_of, |()| Z_OK))
}

/// Write the settings of `subscriber` into `out`: its allowed origin, as a change last left it,
/// stated alone. `Z_OK`; `Z_ERR_NULL` for a null `subscriber` or `out`; `Z_EINVAL` for a
/// `struct_size` short of the base and for a liveliness subscriber, which has no such settings;
/// `Z_ERR_ENTITY_UNKNOWN` for a subscriber whose declaration no longer stands;
/// `Z_ERR_SESSION_CLOSED` for one of a closed session; `ZEXT_ERR_UNSUPPORTED` from an engine that
/// reads no standing entity's settings. Nothing is written when refused.
///
/// # Safety
/// `subscriber` is null or a live loaned subscriber of this library; `out` is null or a struct of
/// `struct_size` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_subscriber_get_settings(
    subscriber: *const crate::pubsub::z_loaned_subscriber_t,
    out: *mut zext_entity_settings_t,
) -> ZResult {
    // SAFETY: the caller's.
    crate::ffi::guarded(|| unsafe { get_settings(subscriber.cast(), out, SUBSCRIBER) })
}

/// Change the members `settings` states of `subscriber`'s settings, the subscriber keeping its
/// id, its callback and its key. An origin that stops admitting remote samples retracts the
/// subscriber from every peer it was declared to, under its id, and it hears its session alone; one
/// that admits them again declares it to them under the same id. Refused, the subscriber left as
/// it was: `Z_ERR_NULL` for a null `subscriber` or `settings`; `Z_EINVAL` for a `struct_size`
/// short of the base, a completeness stated, an origin `z_locality_t` does not name, and a
/// liveliness subscriber; `ZEXT_ERR_UNSUPPORTED` for a member this library does not have (a bit of
/// `stated`, a reserved byte or a byte past its struct that is not zero), for an origin admitting
/// the session's own samples alone in a build that delivers none (`local-subscriber`), which takes
/// `Z_LOCALITY_ANY` as the peers' alone and reads it back as `Z_LOCALITY_REMOTE`, and from an engine
/// that changes no standing entity; `Z_ERR_ENTITY_UNKNOWN` for a subscriber whose declaration no
/// longer stands; `Z_ERR_SESSION_CLOSED` for one of a closed session;
/// `Z_ERR_SYSTEM_OUT_OF_MEMORY` where the session has no room for what the change declares on the
/// subscriber's behalf.
///
/// # Safety
/// `subscriber` is null or a live loaned subscriber of this library; `settings` is null or a
/// struct of `struct_size` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_subscriber_set_settings(
    subscriber: *const crate::pubsub::z_loaned_subscriber_t,
    settings: *const zext_entity_settings_t,
) -> ZResult {
    // SAFETY: the caller's.
    crate::ffi::guarded(|| unsafe { set_settings(subscriber.cast(), settings, SUBSCRIBER) })
}

/// [`zext_subscriber_get_settings`] for a queryable: its completeness and its allowed origin,
/// both stated.
///
/// # Safety
/// `queryable` is null or a live loaned queryable of this library; `out` is null or a struct of
/// `struct_size` writable bytes.
#[cfg(feature = "queryable")]
#[no_mangle]
pub unsafe extern "C" fn zext_queryable_get_settings(
    queryable: *const crate::query::z_loaned_queryable_t,
    out: *mut zext_entity_settings_t,
) -> ZResult {
    // SAFETY: the caller's.
    crate::ffi::guarded(|| unsafe { get_settings(queryable.cast(), out, QUERYABLE) })
}

/// [`zext_subscriber_set_settings`] for a queryable, which takes a completeness too: a changed
/// completeness is declared again to every peer the queryable was declared to, under its id. An
/// origin of the session's own queries alone is `ZEXT_ERR_UNSUPPORTED` in a build that answers
/// none (`local-queryable`), and `Z_LOCALITY_ANY` is the peers' alone there.
///
/// # Safety
/// `queryable` is null or a live loaned queryable of this library; `settings` is null or a struct
/// of `struct_size` readable bytes.
#[cfg(feature = "queryable")]
#[no_mangle]
pub unsafe extern "C" fn zext_queryable_set_settings(
    queryable: *const crate::query::z_loaned_queryable_t,
    settings: *const zext_entity_settings_t,
) -> ZResult {
    // SAFETY: the caller's.
    crate::ffi::guarded(|| unsafe { set_settings(queryable.cast(), settings, QUERYABLE) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::result::Z_ERR_NULL;

    /// A struct of this build's size, `stated` naming `stated`, every other member zero.
    fn stating(stated: u32) -> zext_entity_settings_t {
        zext_entity_settings_t {
            struct_size: core::mem::size_of::<zext_entity_settings_t>(),
            stated,
            ..zext_entity_settings_t::default()
        }
    }

    /// The doors read the settings no further than their size, and refuse a reserved byte set. Turned
    /// red by a change made of a reserved byte.
    #[test]
    fn the_settings_are_read_no_further_than_their_size() {
        crate::sized_in::the_size_rule_holds::<zext_entity_settings_t>(&stating(0), Z_OK, |at| {
            // SAFETY: the rule's buffers hold their `struct_size` bytes.
            unsafe { crate::sized_in::read_in(at) }
                .and_then(|settings| change_of(&settings, kind(true, true)))
                .map_or_else(|code| code, |_| Z_OK)
        });
    }

    /// A kind with a completeness, or without, that hears the session's own traffic or not, as
    /// a build may have either.
    fn kind(completes: bool, hears_local: bool) -> Kind {
        Kind {
            completes,
            hears_local,
        }
    }

    /// The struct has no padding on this target: its members' bytes add up to its size. Turned
    /// red by a member added or resized without the reserved bytes moving with it.
    #[test]
    fn the_settings_have_no_padding() {
        let members = core::mem::size_of::<usize>() + 4 + 1 + 1 + 2;
        assert_eq!(core::mem::size_of::<zext_entity_settings_t>(), members);
    }

    /// The settings read are zenoh-pico's values, stated as the kind has them: a subscriber's
    /// origin alone, a queryable's completeness and origin. Turned red by a completeness stated of
    /// a subscriber, or an origin written in another order than zenoh-pico's.
    #[test]
    fn the_settings_read_as_pico_values_of_what_the_kind_has() {
        let read = EntitySettings {
            origin: Locality::SessionLocal,
            complete: true,
        };
        let queryable = settings_of(read, kind(true, true));
        assert_eq!(queryable.stated, SETTINGS_KNOWN);
        assert_eq!(queryable.complete, 1);
        assert_eq!(
            z_locality_t::from(queryable.allowed_origin),
            crate::locality::Z_LOCALITY_SESSION_LOCAL
        );
        assert_eq!(queryable.reserved, [0; 2]);
        let subscriber = settings_of(
            EntitySettings {
                origin: Locality::Remote,
                complete: false,
            },
            SUBSCRIBER,
        );
        assert_eq!(subscriber.stated, ZEXT_ENTITY_SETTINGS_ORIGIN);
        assert_eq!(subscriber.complete, 0);
        assert_eq!(
            z_locality_t::from(subscriber.allowed_origin),
            crate::locality::Z_LOCALITY_REMOTE
        );
        let any = settings_of(
            EntitySettings {
                origin: Locality::Any,
                complete: false,
            },
            SUBSCRIBER,
        );
        assert_eq!(
            z_locality_t::from(any.allowed_origin),
            crate::locality::Z_LOCALITY_ANY
        );
    }

    /// A change asks for what it states alone, and the settings read back, handed to the change
    /// whole, ask for what they read. Turned red by an unstated member taken from the struct.
    #[test]
    fn a_change_asks_only_what_it_states() {
        let mut settings = stating(0);
        settings.complete = 1;
        settings.allowed_origin = 1;
        assert_eq!(
            change_of(&settings, kind(true, true)),
            Ok(SettingsChange::default())
        );
        let mut settings = stating(ZEXT_ENTITY_SETTINGS_COMPLETE);
        settings.complete = 1;
        settings.allowed_origin = 1;
        assert_eq!(
            change_of(&settings, kind(true, true)),
            Ok(SettingsChange {
                origin: None,
                complete: Some(true),
            })
        );
        for (byte, origin) in [
            (0, Locality::Any),
            (1, Locality::SessionLocal),
            (2, Locality::Remote),
        ] {
            let mut settings = stating(ZEXT_ENTITY_SETTINGS_ORIGIN);
            settings.allowed_origin = byte;
            assert_eq!(
                change_of(&settings, kind(false, true)),
                Ok(SettingsChange {
                    origin: Some(origin),
                    complete: None,
                }),
                "{byte}"
            );
        }
        let read = EntitySettings {
            origin: Locality::Remote,
            complete: true,
        };
        assert_eq!(
            change_of(&settings_of(read, kind(true, false)), kind(true, false)),
            Ok(SettingsChange {
                origin: Some(Locality::Remote),
                complete: Some(true),
            }),
            "the settings read back are taken as they are"
        );
    }

    /// Refused changes: a bit this library does not have, a completeness of a
    /// kind without one, an origin no value of `z_locality_t` names, and one of the session's own
    /// traffic alone where the build hands the kind none, where the origin of everyone is taken as
    /// the peers' alone; each is taken as it is where the build does. Turned red by a change that
    /// takes any of them, or an origin of everyone refused or kept where the peers are all it is.
    #[test]
    fn a_change_refuses_what_the_kind_or_the_build_cannot_take() {
        assert_eq!(
            change_of(&stating(1 << 31), kind(true, true)),
            Err(ZEXT_ERR_UNSUPPORTED),
            "a bit past the members"
        );
        assert_eq!(
            change_of(&stating(ZEXT_ENTITY_SETTINGS_COMPLETE), kind(false, true)),
            Err(Z_EINVAL),
            "a completeness of a subscriber"
        );
        let mut unnamed = stating(ZEXT_ENTITY_SETTINGS_ORIGIN);
        unnamed.allowed_origin = 3;
        assert_eq!(change_of(&unnamed, kind(true, true)), Err(Z_EINVAL));
        for completes in [false, true] {
            for (origin, without) in [
                (Locality::Any, Ok(Locality::Remote)),
                (Locality::SessionLocal, Err(ZEXT_ERR_UNSUPPORTED)),
                (Locality::Remote, Ok(Locality::Remote)),
            ] {
                let mut settings = stating(ZEXT_ENTITY_SETTINGS_ORIGIN);
                settings.allowed_origin = origin as u8;
                let asks = |origin| SettingsChange {
                    origin: Some(origin),
                    complete: None,
                };
                assert_eq!(
                    change_of(&settings, kind(completes, false)),
                    without.map(asks),
                    "{origin:?} without the delivery"
                );
                assert_eq!(
                    change_of(&settings, kind(completes, true)),
                    Ok(asks(origin)),
                    "{origin:?} with it"
                );
            }
        }
    }

    /// Each refusal of an engine has its own code. Turned red by two refusals sharing one, or a
    /// closed session read as an entity that went.
    #[test]
    fn each_refusal_of_the_engine_has_its_code() {
        assert_eq!(code_of(ChangeRefusal::Unsupported), ZEXT_ERR_UNSUPPORTED);
        assert_eq!(code_of(ChangeRefusal::Closed), Z_ERR_SESSION_CLOSED);
        assert_eq!(code_of(ChangeRefusal::Undeclared), Z_ERR_ENTITY_UNKNOWN);
        assert_eq!(code_of(ChangeRefusal::NotOfKind), Z_EINVAL);
        assert_eq!(code_of(ChangeRefusal::NoRoom), Z_ERR_SYSTEM_OUT_OF_MEMORY);
    }

    /// A null entity of each kind is refused before anything is read or written.
    #[test]
    fn a_null_entity_is_refused() {
        let mut out = stating(0);
        let settings = stating(ZEXT_ENTITY_SETTINGS_ORIGIN);
        // SAFETY: null is the case each door handles itself; the structs are this frame's.
        unsafe {
            assert_eq!(
                zext_subscriber_get_settings(core::ptr::null(), &mut out),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_subscriber_set_settings(core::ptr::null(), &settings),
                Z_ERR_NULL
            );
            #[cfg(feature = "queryable")]
            assert_eq!(
                zext_queryable_get_settings(core::ptr::null(), &mut out),
                Z_ERR_NULL
            );
            #[cfg(feature = "queryable")]
            assert_eq!(
                zext_queryable_set_settings(core::ptr::null(), &settings),
                Z_ERR_NULL
            );
        }
        assert_eq!(out, stating(0), "nothing written");
    }

    /// The loan of an entity its undeclaration left vacant is an entity whose declaration no
    /// longer stands, not a null argument. Turned red by a vacant block answered as a null one.
    #[test]
    fn an_undeclared_entity_is_unknown() {
        let mut out = stating(0);
        let settings = stating(ZEXT_ENTITY_SETTINGS_ORIGIN);
        // SAFETY: a block of zero bits is what an undeclaration leaves; the structs are this
        // frame's.
        unsafe {
            let subscriber: crate::z_owned_subscriber_t = core::mem::zeroed();
            let subscriber = crate::z_subscriber_loan(&subscriber);
            assert_eq!(
                zext_subscriber_get_settings(subscriber, &mut out),
                Z_ERR_ENTITY_UNKNOWN
            );
            assert_eq!(
                zext_subscriber_set_settings(subscriber, &settings),
                Z_ERR_ENTITY_UNKNOWN
            );
            #[cfg(feature = "queryable")]
            {
                let queryable: crate::z_owned_queryable_t = core::mem::zeroed();
                let queryable = crate::z_queryable_loan(&queryable);
                assert_eq!(
                    zext_queryable_get_settings(queryable, &mut out),
                    Z_ERR_ENTITY_UNKNOWN
                );
                assert_eq!(
                    zext_queryable_set_settings(queryable, &settings),
                    Z_ERR_ENTITY_UNKNOWN
                );
            }
        }
        assert_eq!(out, stating(0), "nothing written");
    }

    /// A subscriber and a queryable of an open session, read and changed through their doors: the
    /// subscriber's origin read back as it was declared, then as changed, its completeness
    /// refused; the queryable's completeness changed and read back; a short struct and an origin
    /// the build cannot give refused; both refused as of a closed session once it closes. The
    /// CONTROL is each entity's settings read before any change. Turned red by a door that changes
    /// nothing the engine reads back, by one that reaches the engine for a struct it refuses, or by
    /// a closed session's refusal read as another.
    #[cfg(all(feature = "peer", feature = "link-tcp", feature = "queryable"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn an_open_sessions_entities_are_read_and_changed_through_their_doors() {
        use crate::abi::z_loaned_keyexpr_t;
        use crate::session::{
            listening_on_loopback, z_close, z_session_drop, z_session_loan, z_session_loan_mut,
            z_session_move,
        };
        use crate::{
            z_closure_query, z_closure_query_move, z_closure_sample, z_closure_sample_move,
            z_declare_queryable, z_declare_subscriber, z_owned_closure_query_t,
            z_owned_closure_sample_t, z_owned_queryable_t, z_owned_subscriber_t, z_queryable_drop,
            z_queryable_loan, z_queryable_move, z_subscriber_drop, z_subscriber_loan,
            z_subscriber_move,
        };

        let mut session = listening_on_loopback();
        let key = "demo/entity/settings";
        let caller = z_loaned_keyexpr_t::borrowed(key.as_ptr(), key.len());
        // SAFETY: owned blocks of zero bits are null.
        let mut subscriber: z_owned_subscriber_t = unsafe { core::mem::zeroed() };
        // SAFETY: as above.
        let mut queryable: z_owned_queryable_t = unsafe { core::mem::zeroed() };
        let declared_origin = if cfg!(feature = "local-subscriber") {
            crate::locality::Z_LOCALITY_ANY
        } else {
            crate::locality::Z_LOCALITY_REMOTE
        };
        // SAFETY: every pointer is to a live value of this frame; the closures call nothing; null
        // options are pico's defaults; each entity and the session are let go of once at the end.
        unsafe {
            let mut sample: z_owned_closure_sample_t = core::mem::zeroed();
            assert_eq!(
                z_closure_sample(&mut sample, None, None, core::ptr::null_mut()),
                Z_OK
            );
            assert_eq!(
                z_declare_subscriber(
                    z_session_loan(&session),
                    &mut subscriber,
                    &caller,
                    z_closure_sample_move(&mut sample),
                    core::ptr::null(),
                ),
                Z_OK
            );
            let mut query: z_owned_closure_query_t = core::mem::zeroed();
            assert_eq!(
                z_closure_query(&mut query, None, None, core::ptr::null_mut()),
                Z_OK
            );
            assert_eq!(
                z_declare_queryable(
                    z_session_loan(&session),
                    &mut queryable,
                    &caller,
                    z_closure_query_move(&mut query),
                    core::ptr::null(),
                ),
                Z_OK
            );
            let sub = z_subscriber_loan(&subscriber);
            let qbl = z_queryable_loan(&queryable);

            let mut read = stating(0);
            assert_eq!(zext_subscriber_get_settings(sub, &mut read), Z_OK);
            assert_eq!(read.stated, ZEXT_ENTITY_SETTINGS_ORIGIN, "CONTROL");
            assert_eq!(z_locality_t::from(read.allowed_origin), declared_origin);
            assert_eq!(
                zext_subscriber_set_settings(sub, &read),
                Z_OK,
                "taken whole"
            );

            let mut remote = stating(ZEXT_ENTITY_SETTINGS_ORIGIN);
            remote.allowed_origin = 2;
            assert_eq!(zext_subscriber_set_settings(sub, &remote), Z_OK);
            let mut read = stating(0);
            assert_eq!(zext_subscriber_get_settings(sub, &mut read), Z_OK);
            assert_eq!(
                z_locality_t::from(read.allowed_origin),
                crate::locality::Z_LOCALITY_REMOTE
            );
            let mut any = stating(ZEXT_ENTITY_SETTINGS_ORIGIN);
            any.allowed_origin = 0;
            assert_eq!(zext_subscriber_set_settings(sub, &any), Z_OK);
            let mut read = stating(0);
            assert_eq!(zext_subscriber_get_settings(sub, &mut read), Z_OK);
            assert_eq!(
                z_locality_t::from(read.allowed_origin),
                declared_origin,
                "the origin of everyone is the one a declaration gives"
            );
            assert_eq!(zext_queryable_set_settings(qbl, &any), Z_OK);
            let mut read = stating(0);
            assert_eq!(zext_queryable_get_settings(qbl, &mut read), Z_OK);
            assert_eq!(
                z_locality_t::from(read.allowed_origin),
                if cfg!(feature = "local-queryable") {
                    crate::locality::Z_LOCALITY_ANY
                } else {
                    crate::locality::Z_LOCALITY_REMOTE
                }
            );
            let mut local = stating(ZEXT_ENTITY_SETTINGS_ORIGIN);
            local.allowed_origin = 1;
            assert_eq!(
                zext_subscriber_set_settings(sub, &local),
                if cfg!(feature = "local-subscriber") {
                    Z_OK
                } else {
                    ZEXT_ERR_UNSUPPORTED
                }
            );
            assert_eq!(
                zext_subscriber_set_settings(sub, &stating(ZEXT_ENTITY_SETTINGS_COMPLETE)),
                Z_EINVAL
            );
            let mut short = remote;
            short.struct_size = crate::struct_bases::zext_entity_settings_t - 1;
            assert_eq!(zext_subscriber_set_settings(sub, &short), Z_EINVAL);

            let mut read = stating(0);
            assert_eq!(zext_queryable_get_settings(qbl, &mut read), Z_OK);
            assert_eq!((read.stated, read.complete), (SETTINGS_KNOWN, 0), "CONTROL");
            let mut complete = stating(ZEXT_ENTITY_SETTINGS_COMPLETE);
            complete.complete = 1;
            assert_eq!(zext_queryable_set_settings(qbl, &complete), Z_OK);
            let mut read = stating(0);
            assert_eq!(zext_queryable_get_settings(qbl, &mut read), Z_OK);
            assert_eq!(read.complete, 1);

            assert_eq!(
                z_close(z_session_loan_mut(&mut session), core::ptr::null()),
                Z_OK
            );
            let mut read = stating(0);
            assert_eq!(
                zext_subscriber_get_settings(sub, &mut read),
                Z_ERR_SESSION_CLOSED
            );
            assert_eq!(
                zext_queryable_set_settings(qbl, &complete),
                Z_ERR_SESSION_CLOSED
            );

            z_subscriber_drop(z_subscriber_move(&mut subscriber));
            z_queryable_drop(z_queryable_move(&mut queryable));
            z_session_drop(z_session_move(&mut session));
        }
    }
}
