// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The key ids every node of a deployment shares, from C: `zext_config_set_key_ids` hands a config
//! the dictionary, `zext_config_set_key_wire_form` states the key-wire form of one endpoint apart
//! from the session's, and the open hands both to the engine.
//!
//! Doors wz has and zenoh-pico does not, so they are `zext_*`, declared in `zext.h`, and part
//! of the unstable surface: the `shared-key-ids` capability implies `unstable-api`. The dictionary
//! and its rules are `wz_session_core::shared_key_ids`'s; both engines hold it, and each link of a
//! session names its keys as the form stated for its endpoint, or the session's, says.
//!
//! A config handed a document (`zext_config_apply_document`, the `config-document` capability) may
//! state the same in the document's `zext/key-ids`; what these doors state goes over it, as the
//! policy doors go over the document's policies.
//!
//! The form of an endpoint is the `key-wire-forms` capability's, which the `shared-key-ids`
//! capability brings with the dictionary: a build of the forms alone states a form per endpoint
//! and refuses a dictionary, so a form that needs one is refused at the open.
//!
//! What every build has here is the open's judgement of the key-wire form (`admit_at_open`): a
//! session whose form, or an endpoint's, is `shared` and whose config states no dictionary is
//! refused, and so is any form but `declared` in a build without the forms. A refusal is the
//! code `z_open` answers, before anything is dialled.

#[cfg(feature = "key-wire-forms")]
use core::ffi::{c_char, CStr};

#[cfg(feature = "key-wire-forms")]
use wz_session_core::limits::SessionLimits;
#[cfg(feature = "key-wire-forms")]
use wz_session_core::link::HeapRefused;
#[cfg(not(feature = "key-wire-forms"))]
use wz_session_core::policy::KeyWireForm;
use wz_session_core::policy::SessionPolicy;
#[cfg(feature = "shared-key-ids")]
use wz_session_core::shared_key_ids::KeyIds;
#[cfg(feature = "key-wire-forms")]
use wz_session_core::shared_key_ids::KeyIdsRefused;
#[cfg(feature = "key-wire-forms")]
use wz_session_core::shared_key_ids::{form_in_domain, key_wire_form_named, KeyIdsAtOpen};

#[cfg(feature = "key-wire-forms")]
use crate::abi::z_loaned_config_t;
#[cfg(feature = "key-wire-forms")]
use crate::config::stating;
use crate::config::ConfigState;
#[cfg(feature = "shared-key-ids")]
use crate::prelude::*;
use crate::result::ZResult;
use crate::result::ZEXT_ERR_UNSUPPORTED;
#[cfg(feature = "shared-key-ids")]
use crate::result::Z_ERR_OVERFLOW;
#[cfg(feature = "key-wire-forms")]
use crate::result::{ZEXT_ERR_POLICY_OFF, Z_EINVAL, Z_ERR_NULL, Z_ERR_SYSTEM_OUT_OF_MEMORY};

/// Where the block of a dictionary a document states is taken: its place in the process's pools,
/// where the build has one.
#[cfg(all(feature = "config-document", feature = "key-wire-forms"))]
pub(crate) const DICTIONARY_DOOR: Option<wz_session_core::shared_key_ids::BlockDoor> = {
    #[cfg(all(feature = "shared-key-ids", feature = "os-host", any(unix, windows)))]
    let door = Some(crate::process_pool::DICTIONARY_DOOR);
    #[cfg(not(all(feature = "shared-key-ids", feature = "os-host", any(unix, windows))))]
    let door = None;
    door
};

/// Hand `config` the key ids every node of the deployment shares: `count` entries, entry `i` the
/// id `ids[i]` and the key expression `keys[i]`, a NUL-terminated UTF-8 string. The session
/// `z_open` makes of the config holds the dictionary: it reads an id only the dictionary names,
/// declares no key expression under one of its ids, and names a key by one as its key-wire form
/// says, on the links whose peer told of the same dictionary in its handshake, or told of none and
/// is vouched for by `shared`. A `count` of 0 takes back a dictionary handed before. A dictionary
/// handed here replaces the one the config's document states (`zext_config_apply_document`, `zext/key-ids`); with none
/// handed here, the document's stands.
///
/// `Z_OK`; `Z_ERR_NULL` for a NULL config, a NULL array with entries, or a NULL key;
/// `Z_EINVAL` for a key that is not UTF-8 or not a canonical key expression, an id of 0, and
/// an id or a key named twice; `_Z_ERR_SYSTEM_OUT_OF_MEMORY` where the heap has no room for the
/// dictionary. A refused call leaves the config as it was. How many entries the
/// session may hold is its `MAX_SHARED_KEY_IDS`, which the config's document may state, so
/// `z_open` judges it (`admit_at_open`).
///
/// # Safety
/// `config` must be null or a live loaned config; with a `count` above 0, `ids` and `keys` must
/// each point to `count` readable elements, and every non-null key to a NUL-terminated string.
#[cfg(feature = "shared-key-ids")]
#[no_mangle]
pub unsafe extern "C" fn zext_config_set_key_ids(
    config: *mut z_loaned_config_t,
    ids: *const u16,
    keys: *const *const c_char,
    count: usize,
) -> ZResult {
    stating(config, |state| {
        if count == 0 {
            if state.beside().is_some() {
                state.beside_mut().key_ids.ids = None;
            }
            return Ok(());
        }
        if ids.is_null() || keys.is_null() {
            return Err(Z_ERR_NULL);
        }
        let ids = core::slice::from_raw_parts(ids, count);
        let keys = core::slice::from_raw_parts(keys, count);
        let mut entries = Vec::new();
        entries
            .try_reserve_exact(count)
            .map_err(|_| Z_ERR_SYSTEM_OUT_OF_MEMORY)?;
        for (id, key) in ids.iter().zip(keys) {
            if key.is_null() {
                return Err(Z_ERR_NULL);
            }
            let text = CStr::from_ptr(*key).to_str().map_err(|_| Z_EINVAL)?;
            entries.push((*id, text));
        }
        let dictionary = KeyIds::new(entries.iter().copied()).map_err(|refused| match refused {
            KeyIdsRefused::NoRoom => Z_ERR_SYSTEM_OUT_OF_MEMORY,
            _ => Z_EINVAL,
        })?;
        state.beside_mut().key_ids.ids = Some(dictionary);
        Ok(())
    })
}

/// State the key-wire form of the link to `locator` apart from the session's: `form` is
/// `"declared"`, `"shared"`, `"literal"` or `"on-use"`, as the policy names its values, and
/// `locator` an endpoint the config dials or listens on, written as the config writes it. A link to an
/// endpoint no statement names takes the session's form; a second statement for one endpoint
/// replaces the first. The peer's zid is not known before the handshake, so a link is named by
/// its endpoint.
///
/// `Z_OK`; `Z_ERR_NULL` for a NULL config, locator or form; `Z_EINVAL` for text that is not
/// UTF-8, an empty locator, or a form the policy has no value of; `ZEXT_ERR_POLICY_OFF` for a
/// form the build's domain of `key-wire-form` leaves out, and for `on-use` in a build without the
/// `keyexpr-declare-on-use` capability. A `shared` form needs the dictionary,
/// which `z_open` checks: a config that states one with no dictionary is refused there with
/// `Z_EINVAL`. A refused call leaves the config as it was.
///
/// # Safety
/// `config` must be null or a live loaned config; `locator` and `form` must be null or
/// NUL-terminated strings.
#[cfg(feature = "key-wire-forms")]
#[no_mangle]
pub unsafe extern "C" fn zext_config_set_key_wire_form(
    config: *mut z_loaned_config_t,
    locator: *const c_char,
    form: *const c_char,
) -> ZResult {
    stating(config, |state| {
        if locator.is_null() || form.is_null() {
            return Err(Z_ERR_NULL);
        }
        let text = |text| CStr::from_ptr(text).to_str().map_err(|_| Z_EINVAL);
        let (locator, form) = (text(locator)?, text(form)?);
        if locator.is_empty() {
            return Err(Z_EINVAL);
        }
        let form = key_wire_form_named(form).ok_or(Z_EINVAL)?;
        if !form_in_domain(form) {
            return Err(ZEXT_ERR_POLICY_OFF);
        }
        let stated = state.beside_mut().key_ids.set_link(locator, form);
        stated.map_err(|HeapRefused| Z_ERR_SYSTEM_OUT_OF_MEMORY)
    })
}

/// The key ids a session opened from `cfg` holds, or the code `z_open` answers. What the doors
/// state (`zext_config_set_key_ids`, `zext_config_set_key_wire_form`) goes over what the
/// `zext/key-ids` of the config's document states (`zext_config_apply_document`), the order the config's
/// policies are composed in: a dictionary handed through the door replaces the document's, and a
/// form stated for an endpoint replaces the document's for that endpoint. A `count` of 0 at the
/// door states no dictionary, so the document's stands.
///
/// `Z_EINVAL` when the session's form, `policy`'s, an endpoint's or that of its groups
/// (`group-key-form`) is `shared` and neither states a dictionary; `Z_ERR_OVERFLOW` when the dictionary has more entries than the session's
/// `MAX_SHARED_KEY_IDS` in `limits` admits; `ZEXT_ERR_UNSUPPORTED` when a form is `on-use` in a
/// build without the `keyexpr-declare-on-use` capability. A build of the forms alone holds no
/// dictionary, so it reads no limit.
#[cfg(feature = "key-wire-forms")]
pub(crate) fn admit_at_open(
    cfg: &ConfigState,
    policy: &SessionPolicy,
    limits: &SessionLimits,
) -> Result<KeyIdsAtOpen, ZResult> {
    let document = cfg.policies.document_key_ids()?;
    let at_open = match cfg.beside() {
        Some(beside) => beside
            .key_ids
            .over(document)
            .map_err(|HeapRefused| Z_ERR_SYSTEM_OUT_OF_MEMORY)?,
        None => document,
    };
    at_open.check_under(policy).map_err(form_refused)?;
    #[cfg(feature = "shared-key-ids")]
    if let Err(refused @ KeyIdsRefused::TooMany { .. }) = at_open.check_limits(limits) {
        return Err(form_refused(refused));
    }
    #[cfg(not(feature = "shared-key-ids"))]
    let _ = limits;
    Ok(at_open)
}

/// [`admit_at_open`] of a config that states no key ids: the session's form alone is judged.
#[cfg(feature = "key-wire-forms")]
pub(crate) fn admit_none(policy: &SessionPolicy) -> Result<(), ZResult> {
    #[cfg(feature = "group-key-form")]
    wz_session_core::shared_key_ids::check_groups(policy, false).map_err(form_refused)?;
    wz_session_core::shared_key_ids::check_open(policy.key_wire_form(), false).map_err(form_refused)
}

/// The code of a key-wire form, or of a list of key ids, the open refuses.
#[cfg(feature = "key-wire-forms")]
#[cold]
fn form_refused(refused: KeyIdsRefused) -> ZResult {
    // Each says which rule the config breaks: of its codes, one is several rules'. An endpoint is
    // named by none of those an open judges (`KeyIdsAtOpen::check_under`).
    wz_session_core::diag_warn!("z_open: the open refuses this config: {refused}");
    let code = match refused {
        KeyIdsRefused::OnUseNotCarried => ZEXT_ERR_UNSUPPORTED,
        KeyIdsRefused::NoRoom => return Z_ERR_SYSTEM_OUT_OF_MEMORY,
        #[cfg(feature = "group-key-form")]
        KeyIdsRefused::GroupsWithoutDictionary => Z_EINVAL,
        #[cfg(feature = "shared-key-ids")]
        KeyIdsRefused::TooMany { .. } => Z_ERR_OVERFLOW,
        #[cfg(feature = "group-key-form")]
        KeyIdsRefused::TooManyHolders { .. } => Z_ERR_OVERFLOW,
        _ => Z_EINVAL,
    };
    #[cfg(feature = "call-cause")]
    {
        use crate::call_cause::{because, Why};
        because(code, Why::of(wz_session_core::link::LinkCauseKind::Config))
    }
    #[cfg(not(feature = "call-cause"))]
    code
}

/// See the twin with the capability. A build without the forms names keys as upstream does and no other
/// way: any form but `declared` is [`ZEXT_ERR_UNSUPPORTED`]. Either value of
/// `liveliness-interest-keyexprs` opens: `omit` reads the peer's answers named whole. A comparison
/// the open makes in line, and nothing at all where the build's domain of the policy is that one
/// value.
#[cfg(not(feature = "key-wire-forms"))]
#[inline(always)]
pub(crate) fn admit_at_open(cfg: &ConfigState, policy: &SessionPolicy) -> Result<(), ZResult> {
    let _ = cfg;
    if policy.key_wire_form() != KeyWireForm::Declared {
        return Err(ZEXT_ERR_UNSUPPORTED);
    }
    Ok(())
}

/// The key ids the cooperative engine's open is handed: those [`admit_at_open`] admitted, or
/// none in a build without the forms.
#[inline(always)]
pub(crate) fn coop_key_ids(
    #[cfg(feature = "key-wire-forms")] at_open: KeyIdsAtOpen,
) -> wz_capi_coop::OpenKeyIds {
    #[cfg(feature = "key-wire-forms")]
    {
        wz_capi_coop::OpenKeyIds::new(at_open)
    }
    #[cfg(not(feature = "key-wire-forms"))]
    {
        wz_capi_coop::OpenKeyIds::none()
    }
}

#[cfg(all(test, feature = "shared-key-ids"))]
mod tests {
    use super::forms_tests::{loaned, of, policy_of};
    use super::*;
    #[allow(unused_imports)]
    use crate::prelude::*;
    #[cfg(feature = "config-document")]
    use crate::result::Z_ERR_CONFIG_INVALID_VALUE;
    use crate::result::Z_OK;
    use wz_session_core::limit_binding::Quota;
    use wz_session_core::policy::KeyWireForm;

    #[test]
    fn the_door_hands_the_config_its_dictionary_and_takes_it_back() {
        let mut state = ConfigState::default();
        let mut config = loaned(&mut state);
        let ids = [40u16, 41];
        let keys = [c"lab/rig".as_ptr(), c"lab/rig/alpha".as_ptr()];
        assert_eq!(
            unsafe { zext_config_set_key_ids(&mut config, ids.as_ptr(), keys.as_ptr(), 2) },
            Z_OK
        );
        let held = of(&state)
            .ids
            .as_ref()
            .expect("the config holds the dictionary");
        assert_eq!(held.key_of(41), Some("lab/rig/alpha"));
        assert_eq!(held.id_of("lab/rig"), Some(40));

        let mut config = loaned(&mut state);
        assert_eq!(
            unsafe {
                zext_config_set_key_ids(&mut config, core::ptr::null(), core::ptr::null(), 0)
            },
            Z_OK
        );
        assert!(of(&state).ids.is_none(), "a count of 0 takes it back");
        // Taken back from a config that never stated one, it leaves the config with no table.
        let mut none = ConfigState::default();
        let mut config = loaned(&mut none);
        assert_eq!(
            unsafe {
                zext_config_set_key_ids(&mut config, core::ptr::null(), core::ptr::null(), 0)
            },
            Z_OK
        );
        assert!(none.beside().is_none());
    }

    #[test]
    fn the_door_refuses_each_fault_by_its_code_and_keeps_the_config() {
        let mut state = ConfigState::default();
        let ids = [40u16, 41];
        let good = [c"lab/rig".as_ptr(), c"lab/rig/alpha".as_ptr()];
        let mut config = loaned(&mut state);
        assert_eq!(
            unsafe { zext_config_set_key_ids(&mut config, ids.as_ptr(), good.as_ptr(), 2) },
            Z_OK
        );
        let call = |state: &mut ConfigState, ids: &[u16], keys: &[*const c_char]| {
            let mut config = loaned(state);
            unsafe { zext_config_set_key_ids(&mut config, ids.as_ptr(), keys.as_ptr(), ids.len()) }
        };
        assert_eq!(
            call(&mut state, &[0, 41], &good),
            Z_EINVAL,
            "id 0 is the literal's"
        );
        assert_eq!(
            call(&mut state, &[40, 40], &good),
            Z_EINVAL,
            "an id named twice"
        );
        assert_eq!(
            call(
                &mut state,
                &[40, 41],
                &[c"lab//rig".as_ptr(), c"lab/x".as_ptr()]
            ),
            Z_EINVAL,
            "not a canonical key expression"
        );
        assert_eq!(
            call(
                &mut state,
                &[40, 41],
                &[c"lab/rig".as_ptr(), core::ptr::null()]
            ),
            Z_ERR_NULL
        );
        let mut config = loaned(&mut state);
        assert_eq!(
            unsafe { zext_config_set_key_ids(&mut config, ids.as_ptr(), core::ptr::null(), 2) },
            Z_ERR_NULL
        );
        assert_eq!(
            unsafe {
                zext_config_set_key_ids(core::ptr::null_mut(), ids.as_ptr(), good.as_ptr(), 2)
            },
            Z_ERR_NULL
        );
        assert_eq!(
            of(&state).ids.as_ref().and_then(|held| held.key_of(41)),
            Some("lab/rig/alpha"),
            "a refused call leaves the dictionary handed before"
        );
    }

    /// Each allocation of the door refused alone: the dictionary is handed over whole, or the
    /// door answers that memory ran out and the config holds what it held. The CONTROL is the
    /// call whose every allocation is given. Turned red by a door that ends the program at a
    /// refusal, that names a fault of the entries for it, or that keeps part of a dictionary.
    #[test]
    fn the_door_answers_the_heap_at_each_allocation_refused_alone() {
        let keys = [c"lab/rig", c"lab/rig/alpha", c"lab/beta"].map(CStr::as_ptr);
        let ids = [40_u16, 41, 42];
        let mut given = 0;
        loop {
            let mut state = ConfigState::default();
            let mut config = loaned(&mut state);
            let (code, reached) = crate::test_heap::refused_at(given, || unsafe {
                zext_config_set_key_ids(&mut config, ids.as_ptr(), keys.as_ptr(), 3)
            });
            let held = state
                .beside()
                .is_some_and(|beside| beside.key_ids.ids.is_some());
            if !reached {
                assert_eq!((code, held), (Z_OK, true), "CONTROL: every one given");
                break;
            }
            let whole = (Z_OK, true);
            let refused = (Z_ERR_SYSTEM_OUT_OF_MEMORY, false);
            assert!(
                [whole, refused].contains(&(code, held)),
                "allocation {given}: {code}, a dictionary held: {held}"
            );
            given += 1;
        }
        assert!(given > 0, "the door asks the heap");
    }

    /// Whether a session opens from `state` under `form`, or the code `z_open` answers.
    fn admits(state: &ConfigState, form: KeyWireForm) -> Result<(), ZResult> {
        admit_at_open(state, &policy_of(form), &SessionLimits::defaults()).map(|_| ())
    }

    #[test]
    fn the_open_needs_a_dictionary_for_a_shared_form_only() {
        let mut state = ConfigState::default();
        assert_eq!(admits(&state, KeyWireForm::Shared), Err(Z_EINVAL));
        for form in [KeyWireForm::Declared, KeyWireForm::Literal] {
            assert_eq!(admits(&state, form), Ok(()));
        }
        state
            .beside_mut()
            .key_ids
            .set_link("tcp/192.0.2.7:7447", KeyWireForm::Shared)
            .expect("the heap has room");
        assert_eq!(
            admits(&state, KeyWireForm::Declared),
            Err(Z_EINVAL),
            "an endpoint stated shared needs the dictionary too"
        );
        state.beside_mut().key_ids.ids = Some(KeyIds::new([(40, "lab/rig")]).expect("valid"));
        assert_eq!(admits(&state, KeyWireForm::Shared), Ok(()));
        assert_eq!(admits(&state, KeyWireForm::Declared), Ok(()));
        assert_eq!(
            admit_at_open(
                &state,
                &policy_of(KeyWireForm::Declared),
                &SessionLimits::defaults()
            ),
            Ok(of(&state).clone()),
            "with no document the open holds what the doors stated"
        );
    }

    /// A config that states no key ids is judged by the session's form alone, as its empty tables
    /// are. Turned red by a form one judgement refuses and the other admits, or by another code.
    #[test]
    fn a_config_of_no_key_ids_is_judged_as_its_empty_tables_are() {
        let state = ConfigState::default();
        assert!(!state.states_tables());
        for form in [
            KeyWireForm::Declared,
            KeyWireForm::Literal,
            KeyWireForm::OnUse,
            KeyWireForm::Shared,
        ] {
            assert_eq!(
                admit_none(&policy_of(form)),
                admits(&state, form),
                "{form:?}"
            );
        }
    }

    /// A config whose `group-key-form` is `shared` opens only with a dictionary, and is refused by the
    /// one code of a `shared` form with none, whether its links' form is `shared` too, and whether it
    /// states other key ids, nothing of them, or a dictionary of no entry. The CONTROLs are the same config under `whole`, and
    /// with a dictionary. Turned red by an open that names its groups' keys whole though told of a list
    /// (`shared_key_ids::check_groups`), or that answers a form of its groups as one the build lacks
    /// (`form_refused`).
    #[cfg(feature = "group-key-form")]
    #[test]
    fn a_groups_shared_form_opens_only_with_a_dictionary() {
        use wz_session_core::policy::GroupKeyForm;
        let policy = |links: KeyWireForm, form: GroupKeyForm| {
            let mut policy = policy_of(links);
            policy
                .select_group_key_form(form)
                .expect("the build carries both");
            policy
        };
        let limits = SessionLimits::defaults();
        let mut state = ConfigState::default();
        let forms = [
            (KeyWireForm::Declared, GroupKeyForm::Whole, Ok(())),
            (KeyWireForm::Declared, GroupKeyForm::Shared, Err(Z_EINVAL)),
            (KeyWireForm::Shared, GroupKeyForm::Whole, Err(Z_EINVAL)),
            (KeyWireForm::Shared, GroupKeyForm::Shared, Err(Z_EINVAL)),
        ];
        for (links, form, opens) in forms {
            let policy = policy(links, form);
            assert_eq!(admit_none(&policy), opens, "{links:?} {form:?}");
            let judged = admit_at_open(&state, &policy, &limits).map(|_| ());
            assert_eq!(judged, opens, "{links:?} {form:?}");
            let none: [(u16, &str); 0] = [];
            let mut empty = ConfigState::default();
            empty.beside_mut().key_ids.ids = Some(KeyIds::new(none).expect("valid"));
            let judged = admit_at_open(&empty, &policy, &limits).map(|_| ());
            assert_eq!(judged, opens, "no entry, {links:?} {form:?}");
        }
        state.beside_mut().key_ids.ids = Some(KeyIds::new([(40, "lab/rig")]).expect("valid"));
        for (links, form, _) in forms {
            let judged = admit_at_open(&state, &policy(links, form), &limits).map(|_| ());
            assert_eq!(judged, Ok(()), "{links:?} {form:?}");
        }
    }

    /// The dictionary is held to the session's `MAX_SHARED_KEY_IDS`: one entry past it is
    /// refused with the code `z_open` answers, and at it the open holds the dictionary.
    #[test]
    fn the_open_refuses_a_dictionary_past_the_sessions_limit_by_its_code() {
        let mut state = ConfigState::default();
        state.beside_mut().key_ids.ids = Some(
            KeyIds::new([(40, "lab/rig"), (41, "lab/rig/alpha"), (42, "lab/beta")]).expect("valid"),
        );
        let declared = policy_of(KeyWireForm::Declared);
        let mut limits = SessionLimits::defaults();
        if limits.select_max_shared_key_ids(Quota::at_most(2)).is_err() {
            // A build that keeps the build's value alone states no other.
            return;
        }
        assert_eq!(
            admit_at_open(&state, &declared, &limits),
            Err(Z_ERR_OVERFLOW)
        );
        limits
            .select_max_shared_key_ids(Quota::at_most(3))
            .expect("inside the domain");
        assert_eq!(
            admit_at_open(&state, &declared, &limits),
            Ok(of(&state).clone())
        );
    }

    /// The document the tests of both C ABIs hand a config (the zenoh-c ABI's twin is in its
    /// `config` tests), and the key ids it states.
    #[cfg(feature = "config-document")]
    const DOCUMENT: &CStr = cr#"{ mode: "peer", zext: { "key-ids": {
        dictionary: [ { id: 40, key: "lab/rig" }, { id: 41, key: "lab/rig/alpha" } ],
        links: [ { locator: "tcp/192.0.2.7:7447", form: "literal" } ] } } }"#;

    #[cfg(feature = "config-document")]
    fn document_key_ids() -> KeyIdsAtOpen {
        KeyIdsAtOpen {
            holders: Default::default(),
            ids: Some(KeyIds::new([(40, "lab/rig"), (41, "lab/rig/alpha")]).expect("valid")),
            links: alloc::vec![("tcp/192.0.2.7:7447".to_owned(), KeyWireForm::Literal)],
        }
    }

    #[cfg(feature = "config-document")]
    fn hand_document(state: &mut ConfigState, text: &CStr) -> ZResult {
        let mut config = loaned(state);
        // SAFETY: a live config and a live string.
        unsafe { crate::config_policy::zext_config_apply_document(&mut config, text.as_ptr()) }
    }

    #[cfg(feature = "config-document")]
    #[test]
    fn a_documents_key_ids_reach_the_open() {
        let mut state = ConfigState::default();
        assert_eq!(hand_document(&mut state, DOCUMENT), Z_OK);
        assert_eq!(
            admit_at_open(
                &state,
                &policy_of(KeyWireForm::Shared),
                &SessionLimits::defaults()
            ),
            Ok(document_key_ids()),
            "the document's dictionary makes the shared form admissible"
        );
    }

    /// The nodes a document states to hold the dictionary are named by the text `z_id_to_string` gives
    /// for their `z_id_t`, so a program states what it prints: the node of that zid is held, and the one
    /// whose bytes are in the other order is not. A node stated twice, of zid 0, or past the members of
    /// a group is taken from the document and refused at the open, with the reason in the log. Turned
    /// red by a reader of another order than the ABI writes.
    #[cfg(all(feature = "config-document", feature = "group-key-form"))]
    #[test]
    fn a_documents_holders_are_named_as_the_abi_writes_a_zid() {
        use wz_session_core::session_zid::SessionZid;
        let printed = |bytes: &[u8]| {
            let mut id = crate::zid::z_id_t::empty();
            id.id[..bytes.len()].copy_from_slice(bytes);
            // SAFETY: live locals; the string is dropped by the ABI's own drop.
            unsafe {
                let mut out: crate::abi::z_owned_string_t = core::mem::zeroed();
                assert_eq!(crate::zid::z_id_to_string(&id, &mut out), Z_OK);
                let loaned = crate::bytes::z_string_loan(&out);
                let data = crate::bytes::z_string_data(loaned).cast::<u8>();
                let text = core::slice::from_raw_parts(data, crate::bytes::z_string_len(loaned));
                let text = core::str::from_utf8(text).expect("digits").to_owned();
                crate::bytes::z_string_drop(crate::bytes::z_string_move(&mut out));
                text
            }
        };
        let judged = |holders: &str| {
            let text = alloc::format!(
                r#"{{ zext: {{ "key-ids": {{ dictionary: [ {{ id: 40, key: "lab/rig" }} ],
                    holders: [ {holders} ] }} }} }}"#
            );
            let text = alloc::ffi::CString::new(text).expect("no NUL");
            let mut state = ConfigState::default();
            assert_eq!(hand_document(&mut state, &text), Z_OK, "{holders}");
            let policy = policy_of(KeyWireForm::Shared);
            admit_at_open(&state, &policy, &SessionLimits::defaults())
        };
        let long: [u8; 16] = core::array::from_fn(|at| at as u8 + 1);
        for (bytes, turned) in [
            (&[0x01u8, 0x02, 0x30][..], &[0x30u8, 0x02, 0x01][..]),
            (
                &long[..],
                &[16, 15, 14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1][..],
            ),
        ] {
            let text = printed(bytes);
            let held = judged(&alloc::format!("\"{text}\""))
                .expect("it opens")
                .holders;
            assert!(held.has(&SessionZid::new(bytes).expect("a zid")), "{text}");
            assert!(
                !held.has(&SessionZid::new(turned).expect("a zid")),
                "{text}"
            );
        }
        let zero = printed(&[]);
        assert_eq!(judged(&alloc::format!("\"{zero}\"")).err(), Some(Z_EINVAL));
        assert_eq!(judged(r#""7", "7""#).err(), Some(Z_EINVAL));
        let many = (1..=wz_session_core::caps::MAX_GROUP_MEMBERS + 1)
            .map(|zid| alloc::format!("\"{zid:x}\""))
            .collect::<alloc::vec::Vec<_>>()
            .join(", ");
        assert_eq!(judged(&many).err(), Some(Z_ERR_OVERFLOW));
    }

    /// A document's dictionary takes nothing of the program's heap: it lies in its place in the
    /// process's pools, so a config is handed one with every allocation refused. Turned red by a
    /// dictionary read into memory of the heap.
    #[cfg(all(feature = "config-document", feature = "os-host", any(unix, windows)))]
    #[test]
    fn a_documents_dictionary_takes_nothing_of_the_heap() {
        // The place is one for the process, so no other test's dictionary may hold it.
        if wz_host_test_support::ran_alone(wz_host_test_support::child_test(
            "key_ids::tests::a_documents_dictionary_takes_nothing_of_the_heap",
        )) {
            return;
        }
        const LISTED: &CStr = cr#"{ zext: { "key-ids": {
            dictionary: [ { id: 7, key: "placed/one" }, { id: 5, key: "placed/two" } ] } } }"#;
        let mut state = ConfigState::default();
        let handed = crate::test_heap::refused(|| hand_document(&mut state, LISTED));
        assert_eq!(handed, Z_OK);
        let read = state.policies.document_key_ids().expect("handed");
        assert_eq!(
            read.ids.as_ref().and_then(|ids| ids.key_of(5)),
            Some("placed/two")
        );
    }

    #[cfg(feature = "config-document")]
    #[test]
    fn the_doors_statements_go_over_the_documents() {
        let mut state = ConfigState::default();
        assert_eq!(hand_document(&mut state, DOCUMENT), Z_OK);
        let mut config = loaned(&mut state);
        assert_eq!(
            unsafe {
                zext_config_set_key_wire_form(
                    &mut config,
                    c"tcp/192.0.2.7:7447".as_ptr(),
                    c"declared".as_ptr(),
                )
            },
            Z_OK
        );
        let at_open = admit_at_open(
            &state,
            &policy_of(KeyWireForm::Shared),
            &SessionLimits::defaults(),
        )
        .expect("the document's ids");
        assert_eq!(
            at_open.ids,
            document_key_ids().ids,
            "no dictionary through the door leaves the document's"
        );
        assert_eq!(
            at_open.links,
            [("tcp/192.0.2.7:7447".to_owned(), KeyWireForm::Declared)],
            "the door's form of an endpoint replaces the document's"
        );

        let ids = [7u16];
        let keys = [c"lab/other".as_ptr()];
        let mut config = loaned(&mut state);
        assert_eq!(
            unsafe { zext_config_set_key_ids(&mut config, ids.as_ptr(), keys.as_ptr(), 1) },
            Z_OK
        );
        let at_open = admit_at_open(
            &state,
            &policy_of(KeyWireForm::Shared),
            &SessionLimits::defaults(),
        )
        .expect("the door's ids");
        let held = at_open.ids.as_ref().expect("a dictionary");
        assert_eq!(held.key_of(7), Some("lab/other"));
        assert_eq!(
            held.key_of(40),
            None,
            "the door's dictionary replaces the document's whole"
        );

        let mut config = loaned(&mut state);
        assert_eq!(
            unsafe {
                zext_config_set_key_ids(&mut config, core::ptr::null(), core::ptr::null(), 0)
            },
            Z_OK
        );
        assert_eq!(
            admit_at_open(
                &state,
                &policy_of(KeyWireForm::Shared),
                &SessionLimits::defaults()
            )
            .expect("the document's ids")
            .ids,
            document_key_ids().ids,
            "a dictionary taken back at the door leaves the document's"
        );
    }

    /// A document's dictionary is counted against the limit the document itself states, on either
    /// side of it, and a second document's against its own: one entry past it is refused at the
    /// door and the config keeps what it held. Turned red by a door that counts against the build's
    /// limit, or that counts while it reads.
    #[cfg(feature = "config-document")]
    #[test]
    fn a_documents_dictionary_is_counted_against_the_limit_it_states() {
        const TWO: &str = r#""key-ids": { dictionary: [ { id: 40, key: "lab/rig" }, { id: 41, key: "lab/rig/alpha" } ] }"#;
        let hand = |state: &mut ConfigState, zext: &str| {
            let text = alloc::ffi::CString::new(alloc::format!("{{ zext: {{ {zext} }} }}"))
                .expect("no NUL in the document");
            hand_document(state, &text)
        };
        let mut state = ConfigState::default();
        for refused in [
            alloc::format!("limits: {{ MAX_SHARED_KEY_IDS: 1 }}, {TWO}"),
            alloc::format!("{TWO}, limits: {{ MAX_SHARED_KEY_IDS: 1 }}"),
        ] {
            assert_eq!(
                hand(&mut state, &refused),
                Z_ERR_CONFIG_INVALID_VALUE,
                "{refused}"
            );
            let held = state.policies.document_key_ids().expect("the config's");
            assert_eq!(held, KeyIdsAtOpen::default(), "{refused}");
        }
        let fits = alloc::format!("{TWO}, limits: {{ MAX_SHARED_KEY_IDS: 2 }}");
        assert_eq!(hand(&mut state, &fits), Z_OK);
        let held = state.policies.document_key_ids().expect("the config's");
        assert!(held.ids.is_some());
        let past = alloc::format!("{TWO}, limits: {{ MAX_SHARED_KEY_IDS: 1 }}");
        assert_eq!(hand(&mut state, &past), Z_ERR_CONFIG_INVALID_VALUE);
        assert_eq!(
            state.policies.document_key_ids().expect("the config's"),
            held,
            "a refused document leaves the one before it"
        );
    }

    #[cfg(feature = "config-document")]
    #[test]
    fn a_document_whose_key_ids_are_refused_is_refused_at_the_door() {
        let mut state = ConfigState::default();
        assert_eq!(
            hand_document(
                &mut state,
                cr#"{ zext: { "key-ids": { dictionary: [ { id: 0, key: "lab/rig" } ] } } }"#
            ),
            Z_ERR_CONFIG_INVALID_VALUE
        );
        assert_eq!(
            hand_document(
                &mut state,
                cr#"{ zext: { "key-ids": { links: [ { locator: "tcp/192.0.2.7:7447", form: "loud" } ] } } }"#
            ),
            Z_ERR_CONFIG_INVALID_VALUE
        );
        assert_eq!(
            admit_at_open(
                &state,
                &policy_of(KeyWireForm::Declared),
                &SessionLimits::defaults()
            ),
            Ok(KeyIdsAtOpen::default()),
            "a refused document leaves the config as it was"
        );
    }
}

/// What a build of the forms has, with or without the dictionary.
#[cfg(all(test, feature = "key-wire-forms"))]
mod forms_tests {
    use super::*;
    #[allow(unused_imports)]
    use crate::prelude::*;
    use crate::result::Z_OK;
    use wz_session_core::policy::KeyWireForm;

    /// The key ids the doors stated of `state`.
    pub(super) fn of(state: &ConfigState) -> &KeyIdsAtOpen {
        &state.beside().expect("a door stated one").key_ids
    }

    /// `state` as the loaned config the doors are handed.
    pub(super) fn loaned(state: &mut ConfigState) -> z_loaned_config_t {
        z_loaned_config_t {
            handle: state as *mut ConfigState as *mut core::ffi::c_void,
            _pad: [core::ptr::null_mut(); 3],
        }
    }

    pub(super) fn policy_of(form: KeyWireForm) -> SessionPolicy {
        let mut policy = SessionPolicy::defaults();
        policy
            .select_key_wire_form(form)
            .expect("a host build allows every value of the key-wire form");
        policy
    }

    #[test]
    fn the_form_door_states_an_endpoint_apart_and_refuses_by_code() {
        let mut state = ConfigState::default();
        let state_for = |state: &mut ConfigState, locator: *const c_char, form: *const c_char| {
            let mut config = loaned(state);
            unsafe { zext_config_set_key_wire_form(&mut config, locator, form) }
        };
        let endpoint = c"tcp/192.0.2.7:7447".as_ptr();
        assert_eq!(state_for(&mut state, endpoint, c"literal".as_ptr()), Z_OK);
        assert_eq!(state_for(&mut state, endpoint, c"shared".as_ptr()), Z_OK);
        assert_eq!(
            of(&state).links,
            [("tcp/192.0.2.7:7447".to_owned(), KeyWireForm::Shared)],
            "a second statement for one endpoint replaces the first"
        );
        assert_eq!(
            state_for(&mut state, endpoint, c"Literal".as_ptr()),
            Z_EINVAL,
            "a form the policy has no value of"
        );
        assert_eq!(
            state_for(&mut state, c"".as_ptr(), c"literal".as_ptr()),
            Z_EINVAL,
            "an empty locator"
        );
        assert_eq!(
            state_for(&mut state, core::ptr::null(), c"literal".as_ptr()),
            Z_ERR_NULL
        );
        assert_eq!(
            state_for(&mut state, endpoint, core::ptr::null()),
            Z_ERR_NULL
        );
        assert_eq!(
            unsafe {
                zext_config_set_key_wire_form(core::ptr::null_mut(), endpoint, c"literal".as_ptr())
            },
            Z_ERR_NULL
        );
        assert_eq!(
            of(&state).links.len(),
            1,
            "a refused call leaves the config as it was"
        );
    }

    /// A config that states no dictionary opens under every form but `shared`, for the session
    /// or an endpoint, in a build of the forms with or without the dictionary. Turned red by an
    /// open that takes `shared` with nothing to name keys by, or refuses `literal`.
    #[test]
    fn with_no_dictionary_the_open_refuses_shared_alone() {
        let limits = SessionLimits::defaults();
        let mut state = ConfigState::default();
        for form in [KeyWireForm::Declared, KeyWireForm::Literal] {
            assert!(admit_at_open(&state, &policy_of(form), &limits).is_ok());
        }
        assert_eq!(
            admit_at_open(&state, &policy_of(KeyWireForm::Shared), &limits),
            Err(Z_EINVAL)
        );
        state
            .beside_mut()
            .key_ids
            .set_link("tcp/192.0.2.7:7447", KeyWireForm::Literal)
            .expect("the heap has room");
        let at_open = admit_at_open(&state, &policy_of(KeyWireForm::Declared), &limits)
            .expect("an endpoint stated literal needs no dictionary");
        assert!(!at_open.holds_dictionary());
        state
            .beside_mut()
            .key_ids
            .set_link("tcp/192.0.2.7:7447", KeyWireForm::Shared)
            .expect("the heap has room");
        assert_eq!(
            admit_at_open(&state, &policy_of(KeyWireForm::Declared), &limits),
            Err(Z_EINVAL),
            "an endpoint stated shared needs the dictionary"
        );
    }

    /// `on-use` is taken through the door and at the open, for the session and for an endpoint,
    /// where the build carries it (`keyexpr-declare-on-use`); elsewhere the door answers that the
    /// build's domain leaves it out and the open that the build does not carry it, each by its
    /// code, and the config stays as it was. Turned red by a build that opens under a form it
    /// cannot carry out, or that refuses the form it carries.
    #[test]
    fn on_use_is_taken_where_the_build_carries_it_and_refused_by_code_elsewhere() {
        const AT: &str = "tcp/192.0.2.7:7447";
        let limits = SessionLimits::defaults();
        let mut state = ConfigState::default();
        let stated = {
            let mut config = loaned(&mut state);
            unsafe {
                zext_config_set_key_wire_form(
                    &mut config,
                    c"tcp/192.0.2.7:7447".as_ptr(),
                    c"on-use".as_ptr(),
                )
            }
        };
        let session = admit_at_open(&state, &policy_of(KeyWireForm::OnUse), &limits).map(|_| ());
        if cfg!(feature = "keyexpr-declare-on-use") {
            assert_eq!(stated, Z_OK);
            assert_eq!(of(&state).links, [(AT.to_owned(), KeyWireForm::OnUse)]);
            assert_eq!(session, Ok(()), "the session's form");
            assert_eq!(
                admit_at_open(&state, &policy_of(KeyWireForm::Declared), &limits).map(|_| ()),
                Ok(()),
                "an endpoint's form"
            );
        } else {
            assert_eq!(stated, ZEXT_ERR_POLICY_OFF);
            assert!(
                state.beside().is_none(),
                "a refused call leaves the config as it was"
            );
            assert_eq!(session, Err(ZEXT_ERR_UNSUPPORTED), "the session's form");
            state
                .beside_mut()
                .key_ids
                .set_link(AT, KeyWireForm::OnUse)
                .expect("the heap has room");
            assert_eq!(
                admit_at_open(&state, &policy_of(KeyWireForm::Declared), &limits).map(|_| ()),
                Err(ZEXT_ERR_UNSUPPORTED),
                "an endpoint's form"
            );
        }
    }
}
