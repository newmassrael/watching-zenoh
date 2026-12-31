// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The closed key set a C program states for the sessions a config opens
//! (`zext_config_set_key_set`), wz's own and declared in `zext.h`: the keys the image handles, the
//! entities it declares on them and which of them a message on each key reaches, as the arrays
//! `wz_session_core::key_catalogue::KeyCatalogue` reads.
//!
//! The library is built once for every program, so a program's table cannot be generated into it:
//! the program hands its arrays at run time, in its own memory, and the door judges the whole table
//! when it is handed (`KeyCatalogue::try_new`), so a table a session holds is one whose reads
//! cannot go out of range. The arrays are borrowed, not copied, as the sets of
//! `zext_config_set_link_sets` are: no heap and no limit, which a build with no heap needs. A
//! session whose `key-set` policy resolves `closed` takes a peer's message, a key a peer
//! declares, a reply and a local declaration only as the table admits them; `z_open` refuses a
//! config that states a table its session would not ask (`key-set` open). An advanced publisher or
//! subscriber is admitted by the row of its own key alone, and the parts the library declares on a
//! key made of that one are not asked of the table (`crate::door::PartsOf::derived`), nor is a
//! peer's heartbeat on such a key refused where the table holds the key it is made of
//! (`KeyCatalogue::key_of_message`). Each entity row names
//! the set of links the entity is declared on by its number in the config's table of sets
//! (`crate::link_table`), a number a build without that table refuses.

use core::ffi::c_char;
use core::mem::{align_of, offset_of, size_of};

use wz_session_core::key_catalogue::{EntityId, EntityKind, EntityRow, KeyCatalogue};

use crate::abi::z_loaned_config_t;
use crate::config::{stating, ConfigState};
use crate::entity_kind::zext_entity_kind_t;
use crate::result::{ZResult, ZEXT_ERR_UNSUPPORTED, Z_EINVAL, Z_ERR_NULL};
use crate::sized_in::read_in;

/// One entity of a key set, 8 bytes: its kind (`ZEXT_ENTITY_*`), the set of links it is declared on and the
/// key it is declared on, the key's place in the sorted key table.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_key_set_entity_t {
    /// One of the `ZEXT_ENTITY_*` kinds.
    pub kind: zext_entity_kind_t,
    /// Zero.
    pub reserved: u8,
    /// The number of the entity's set of links in the config's table of sets
    /// (`zext_config_set_link_sets`), from 1; 0 for none, every link. A build without
    /// `entity-link-table` refuses a row that names one.
    pub link_set: u16,
    /// The key's place in the sorted key table.
    pub key: u32,
}

// The entity rows are read in place as the catalogue's own: the same bytes at the same places.
const _: () = {
    assert!(size_of::<zext_key_set_entity_t>() == size_of::<EntityRow>());
    assert!(align_of::<zext_key_set_entity_t>() == align_of::<EntityRow>());
    assert!(offset_of!(zext_key_set_entity_t, kind) == offset_of!(EntityRow, kind));
    assert!(offset_of!(zext_key_set_entity_t, link_set) == offset_of!(EntityRow, link_set));
    assert!(offset_of!(zext_key_set_entity_t, key) == offset_of!(EntityRow, key));
    assert!(size_of::<EntityId>() == size_of::<u32>());
    assert!(align_of::<EntityId>() == align_of::<u32>());
};

/// A closed key set as a program lays it out: every key's bytes joined in sorted key order and
/// where each ends, the selection offsets and members (`key_count * 5 + 1` offsets, a key's cells
/// in the kind order of the `ZEXT_ENTITY_*` values), and the entity rows, ascending by kind and
/// then key. Sized by the program (`struct_size` first); the whole struct is its base.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct zext_key_set_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// Every key's bytes, in key order, UTF-8 and not NUL-terminated.
    pub text: *const c_char,
    /// How many bytes `text` holds.
    pub text_len: usize,
    /// Where each key ends in `text`.
    pub ends: *const u32,
    /// How many keys the set has.
    pub key_count: usize,
    /// The selection offsets.
    pub offsets: *const u32,
    /// How many offsets there are.
    pub offset_count: usize,
    /// The selected entities, each its row in `entities`.
    pub members: *const u32,
    /// How many members there are.
    pub member_count: usize,
    /// The entity rows.
    pub entities: *const zext_key_set_entity_t,
    /// How many entities the set declares.
    pub entity_count: usize,
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all zero is a set of no key: null arrays of no
// element.
crate::sized_in::sized_in!(unsafe zext_key_set_t);

/// The `count` elements `at` points to, borrowed for as long as the program keeps them:
/// `Z_ERR_NULL` for a null array of some elements, `Z_EINVAL` for one not aligned for them.
///
/// # Safety
/// With a `count` above 0, `at` is null or points to `count` readable elements, which stay
/// readable and unchanged while a config or a session holding them stands.
unsafe fn borrowed<T>(at: *const T, count: usize) -> Result<&'static [T], ZResult> {
    if count == 0 {
        return Ok(&[]);
    }
    if at.is_null() {
        return Err(Z_ERR_NULL);
    }
    if !at.is_aligned() {
        return Err(Z_EINVAL);
    }
    // SAFETY: the caller's, and `at` is neither null nor misaligned here.
    Ok(unsafe { core::slice::from_raw_parts(at, count) })
}

/// The table `set` lays out, judged whole: `Z_ERR_NULL` for an array of some elements that is
/// null, `Z_EINVAL` for text that is not UTF-8, a kind no `ZEXT_ENTITY_*` names, or arrays
/// that break a property of a table (`KeyCatalogue::try_new`); `ZEXT_ERR_UNSUPPORTED` for a row
/// whose reserved byte is set, and for one that names a set of links in a build without a table of
/// sets (`entity-link-table`). Whether
/// the table numbers the set is the open's to judge, as the table may be handed after the set.
///
/// # Safety
/// As [`zext_config_set_key_set`] states of the arrays `set` points to.
pub(crate) unsafe fn judged(set: &zext_key_set_t) -> Result<KeyCatalogue<'static>, ZResult> {
    // SAFETY (each array): the caller's.
    let text = unsafe { borrowed(set.text.cast::<u8>(), set.text_len) }?;
    let ends = unsafe { borrowed(set.ends, set.key_count) }?;
    let offsets = unsafe { borrowed(set.offsets, set.offset_count) }?;
    let members = unsafe { borrowed(set.members.cast::<EntityId>(), set.member_count) }?;
    let rows = unsafe { borrowed(set.entities, set.entity_count) }?;
    let text = core::str::from_utf8(text).map_err(|_| Z_EINVAL)?;
    let unnamed = cfg!(not(feature = "entity-link-table"));
    if rows
        .iter()
        .any(|row| row.reserved != 0 || (unnamed && row.link_set != 0))
    {
        return Err(ZEXT_ERR_UNSUPPORTED);
    }
    if rows
        .iter()
        .any(|row| EntityKind::of_index(row.kind).is_none())
    {
        return Err(Z_EINVAL);
    }
    // SAFETY: a row of the program's is laid out as the catalogue's (asserted above), any value is a
    // set's number, and every kind byte names a kind, so each row is a valid `EntityRow`; the
    // borrow is the rows'.
    let entities: &'static [EntityRow] =
        unsafe { core::slice::from_raw_parts(rows.as_ptr().cast::<EntityRow>(), rows.len()) };
    KeyCatalogue::try_new(text, ends, offsets, members, entities).map_err(|_| Z_EINVAL)
}

/// Hand `config` the closed key set `set` lays out: a session opened from the config whose
/// `key-set` policy resolves `closed` takes a peer's message, a key a peer declares, a reply and
/// a local declaration only as the set admits them, and refuses a local declaration on a key
/// outside it with `ZEXT_ERR_KEY_OUTSIDE_SET` and one in a role the set does not declare on its
/// key with `ZEXT_ERR_KEY_ROLE_UNDECLARED`. The arrays are borrowed, not copied: they stay
/// readable and unchanged while the config or a session opened from it stands. A NULL `set` takes
/// the set back; a second call replaces the first.
///
/// `Z_OK`; `Z_ERR_NULL` for a NULL config or a NULL array of some elements; `Z_EINVAL` for a
/// `struct_size` short of the base; `Z_EINVAL` for a table that is not one;
/// `ZEXT_ERR_UNSUPPORTED` for a row whose `reserved` is not zero, and for one that names a set of
/// links in a build without `entity-link-table`. A refused call
/// leaves the config as it was. `z_open` refuses with `Z_ERR_CONFIG_INVALID_VALUE` a config with a
/// set whose session resolves `key-set` open.
///
/// # Safety
/// `config` must be null or a live loaned config; `set` null or a struct of `struct_size`
/// readable bytes, whose arrays are null or readable for their counts and stay readable and
/// unchanged while the config or a session opened from it stands.
#[no_mangle]
pub unsafe extern "C" fn zext_config_set_key_set(
    config: *mut z_loaned_config_t,
    set: *const zext_key_set_t,
) -> ZResult {
    let change = |state: &mut ConfigState| {
        if set.is_null() {
            state.key_set = None;
            return Ok(());
        }
        // SAFETY: the caller's: `set` is a struct of `struct_size` readable bytes.
        let set = unsafe { read_in(set) }?;
        // SAFETY: the caller's, of the arrays.
        state.key_set = Some(unsafe { judged(&set) }?);
        Ok(())
    };
    // SAFETY: the caller's: `config` is null or a live loaned config.
    unsafe { stating(config, change) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::result::{Z_EINVAL, Z_OK};

    // Two keys, "lab/ks/out" and "lab/ks/pub", sorted by bytes: a publisher on the second, and no
    // entity on the first, a key of the set all the same. A key's cells are publisher, subscriber,
    // queryable, querier, token; the publisher selects key 1 alone.
    static TEXT: &[u8] = b"lab/ks/outlab/ks/pub";
    static ENDS: [u32; 2] = [10, 20];
    static OFFSETS: [u32; 11] = [0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1];
    static MEMBERS: [u32; 1] = [0];
    static ENTITIES: [zext_key_set_entity_t; 1] = [zext_key_set_entity_t {
        kind: crate::entity_kind::ZEXT_ENTITY_PUBLISHER,
        reserved: 0,
        link_set: 0,
        key: 1,
    }];

    /// The two-key set of these tests, as a program lays it out.
    fn two_keys() -> zext_key_set_t {
        zext_key_set_t {
            struct_size: size_of::<zext_key_set_t>(),
            text: TEXT.as_ptr().cast(),
            text_len: TEXT.len(),
            ends: ENDS.as_ptr(),
            key_count: ENDS.len(),
            offsets: OFFSETS.as_ptr(),
            offset_count: OFFSETS.len(),
            members: MEMBERS.as_ptr(),
            member_count: MEMBERS.len(),
            entities: ENTITIES.as_ptr(),
            entity_count: ENTITIES.len(),
        }
    }

    /// `state` as the loaned config the door is handed.
    fn loaned(state: &mut ConfigState) -> z_loaned_config_t {
        z_loaned_config_t {
            handle: core::ptr::from_mut(state).cast(),
            _pad: [core::ptr::null_mut(); 3],
        }
    }

    /// The door handed `set` on `state`.
    fn handed(state: &mut ConfigState, set: *const zext_key_set_t) -> ZResult {
        let mut config = loaned(state);
        // SAFETY: `config` is a live loaned config of this frame; `set` is null or a struct of
        // the test's, its arrays static.
        unsafe { zext_config_set_key_set(&mut config, set) }
    }

    /// The door keeps a table it judges whole, reads it as the arrays lay it out, a NULL set
    /// takes it back, and the size rule of a sized struct holds. Turned red by a door that keeps
    /// no table, reads a kind byte as another kind, or reads past `struct_size`.
    #[test]
    fn the_door_keeps_a_table_it_judges_whole_and_a_null_set_takes_it_back() {
        let mut state = ConfigState::default();
        let set = two_keys();
        assert_eq!(handed(&mut state, &set), Z_OK);
        let catalogue = state.key_set.expect("the table is kept");
        assert_eq!(catalogue.key_count(), 2);
        assert_eq!(catalogue.entity_count(), 1);
        let key = catalogue
            .find_exact("lab/ks/pub")
            .expect("a key of the set");
        assert!(catalogue.find_entity(EntityKind::Publisher, key).is_some());
        assert!(catalogue.find_entity(EntityKind::Subscriber, key).is_none());
        assert!(catalogue.find_exact("lab/ks/other").is_none());
        assert_eq!(handed(&mut state, core::ptr::null()), Z_OK);
        assert!(state.key_set.is_none(), "a NULL set takes the table back");
        crate::sized_in::the_size_rule_holds(&set, Z_OK, |at| handed(&mut state, at));
    }

    /// Each fault is refused by its code and the config keeps the table it held: a NULL config, a
    /// NULL array of some elements, text that is not UTF-8, a kind past the last, a reserved byte that
    /// is set, keys out of order, a struct short of the base, and in a build without a table of sets a row that names
    /// a set; with that table such a row is taken and keeps its number. Turned red by a door that
    /// keeps a refused table, takes a kind unjudged, judges a set's number in the build that has
    /// the table or takes one in the build that has not, or answers a fault by another code.
    #[test]
    fn each_fault_is_refused_by_its_code_and_the_config_keeps_its_table() {
        static BAD_TEXT: [u8; 20] = *b"lab/ks/outlab/ks/p\xFFb";
        static BAD_KIND: [zext_key_set_entity_t; 1] = [zext_key_set_entity_t {
            kind: 5,
            reserved: 0,
            link_set: 0,
            key: 1,
        }];
        static NAMES_SET: [zext_key_set_entity_t; 1] = [zext_key_set_entity_t {
            kind: crate::entity_kind::ZEXT_ENTITY_PUBLISHER,
            reserved: 0,
            link_set: 1,
            key: 1,
        }];
        static RESERVED_SET: [zext_key_set_entity_t; 1] = [zext_key_set_entity_t {
            kind: crate::entity_kind::ZEXT_ENTITY_PUBLISHER,
            reserved: 1,
            link_set: 0,
            key: 1,
        }];
        static UNSORTED: &[u8] = b"lab/ks/publab/ks/out";
        let mut state = ConfigState::default();
        assert_eq!(handed(&mut state, &two_keys()), Z_OK);
        let faults: [(zext_key_set_t, ZResult, &str); 6] = [
            (
                zext_key_set_t {
                    ends: core::ptr::null(),
                    ..two_keys()
                },
                Z_ERR_NULL,
                "a NULL array of some keys",
            ),
            (
                zext_key_set_t {
                    text: BAD_TEXT.as_ptr().cast(),
                    ..two_keys()
                },
                Z_EINVAL,
                "text that is not UTF-8",
            ),
            (
                zext_key_set_t {
                    entities: BAD_KIND.as_ptr(),
                    ..two_keys()
                },
                Z_EINVAL,
                "a kind past the last",
            ),
            (
                zext_key_set_t {
                    entities: RESERVED_SET.as_ptr(),
                    ..two_keys()
                },
                ZEXT_ERR_UNSUPPORTED,
                "a reserved byte that is set",
            ),
            (
                zext_key_set_t {
                    text: UNSORTED.as_ptr().cast(),
                    ..two_keys()
                },
                Z_EINVAL,
                "keys out of order",
            ),
            (
                zext_key_set_t {
                    struct_size: size_of::<usize>(),
                    ..two_keys()
                },
                Z_EINVAL,
                "a struct short of the base",
            ),
        ];
        for (set, code, case) in faults {
            assert_eq!(handed(&mut state, &set), code, "{case}");
            let held = state.key_set.expect("the table it held is kept");
            assert_eq!(
                held.find_exact("lab/ks/pub").map(|key| key.index()),
                Some(1),
                "{case}"
            );
        }
        let names_set = zext_key_set_t {
            entities: NAMES_SET.as_ptr(),
            ..two_keys()
        };
        if cfg!(feature = "entity-link-table") {
            assert_eq!(handed(&mut state, &names_set), Z_OK);
            let held = state.key_set.and_then(|held| held.entity(EntityId::new(0)));
            assert_eq!(held.map(|row| row.link_set), Some(1));
        } else {
            assert_eq!(handed(&mut state, &names_set), ZEXT_ERR_UNSUPPORTED);
            let held = state.key_set.and_then(|held| held.entity(EntityId::new(0)));
            assert_eq!(
                held.map(|row| row.link_set),
                Some(0),
                "the table it held is kept"
            );
        }
        let mut config = z_loaned_config_t {
            handle: core::ptr::null_mut(),
            _pad: [core::ptr::null_mut(); 3],
        };
        // SAFETY: a config of no handle is the case under test; the set is the test's.
        assert_eq!(
            unsafe { zext_config_set_key_set(&mut config, &two_keys()) },
            Z_ERR_NULL
        );
        // SAFETY: a NULL config is the case under test.
        assert_eq!(
            unsafe { zext_config_set_key_set(core::ptr::null_mut(), &two_keys()) },
            Z_ERR_NULL
        );
    }

    /// Sessions of the cooperative engine in the simulated world, opened through `z_open`, which
    /// installs the gate.
    #[cfg(all(
        feature = "peer",
        feature = "config-policy",
        feature = "config-limits",
        feature = "app-transport",
        feature = "session-step",
        feature = "config-drive",
        feature = "multi-thread",
        feature = "connectivity",
        feature = "time-base"
    ))]
    mod sessions {
        use core::ffi::CStr;
        use std::sync::Arc;

        use super::*;
        use crate::abi::z_loaned_keyexpr_t;
        use crate::config_policy::zext_config_set_policy;
        use crate::result::{
            ZEXT_ERR_KEY_OUTSIDE_SET, ZEXT_ERR_KEY_ROLE_UNDECLARED, Z_ERR_CONFIG_INVALID_VALUE,
        };
        use crate::sim_world::{Node, World};
        use crate::{
            z_closure_sample, z_closure_sample_move, z_declare_publisher, z_declare_subscriber,
            z_owned_closure_sample_t, z_owned_publisher_t, z_owned_session_t, z_owned_subscriber_t,
            z_publisher_drop, z_publisher_move, z_session_loan,
        };

        /// The listening session of a world of its own, its `key-set` stated `key_set`, handed the
        /// two-key set when `with_set`; the code the open was refused with otherwise.
        fn open(key_set: &'static CStr, with_set: bool) -> (Arc<World>, Result<Node, ZResult>) {
            let world = World::new();
            world.configure_next_open(move |config| {
                // SAFETY: the config of the world's next open, loaned mutably.
                unsafe {
                    assert_eq!(
                        zext_config_set_policy(config, c"key-set".as_ptr(), key_set.as_ptr()),
                        Z_OK,
                        "the test build's domain of key-set holds {key_set:?}"
                    );
                    if with_set {
                        assert_eq!(zext_config_set_key_set(config, &two_keys()), Z_OK);
                    }
                }
            });
            let opened = world.try_listening();
            (world, opened)
        }

        fn key(text: &'static str) -> z_loaned_keyexpr_t {
            z_loaned_keyexpr_t::borrowed(text.as_ptr(), text.len())
        }

        /// What `z_declare_publisher` answers on `text`, the publisher dropped when declared.
        unsafe fn publisher_on(session: &z_owned_session_t, text: &'static str) -> ZResult {
            let mut publisher: z_owned_publisher_t = core::mem::zeroed();
            let code = z_declare_publisher(
                z_session_loan(session),
                &mut publisher,
                &key(text),
                core::ptr::null(),
            );
            z_publisher_drop(z_publisher_move(&mut publisher));
            code
        }

        /// From C through `z_open`: a closed session handed the set refuses a publisher on a key
        /// outside it (`ZEXT_ERR_KEY_OUTSIDE_SET`) and a subscriber on a key the set declares
        /// only a publisher on (`ZEXT_ERR_KEY_ROLE_UNDECLARED`), and declares the publisher the
        /// set declares. Turned red by an open that hands the engine no set, a gate over the
        /// build's policy, or a refusal answered by another code.
        #[test]
        fn a_closed_session_refuses_what_its_set_does_not_declare_and_declares_what_it_does() {
            // SAFETY: every pointer is to a live value of this frame; each owned block starts
            // null and is dropped once below.
            unsafe {
                let (world, opened) = open(c"closed", true);
                let session = opened.expect("a closed session opens with its set");
                assert_eq!(
                    publisher_on(&session, "lab/ks/elsewhere"),
                    ZEXT_ERR_KEY_OUTSIDE_SET
                );
                let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
                assert_eq!(
                    z_closure_sample(&mut closure, None, None, core::ptr::null_mut()),
                    Z_OK
                );
                let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
                assert_eq!(
                    z_declare_subscriber(
                        z_session_loan(&*session),
                        &mut subscriber,
                        &key("lab/ks/pub"),
                        z_closure_sample_move(&mut closure),
                        core::ptr::null(),
                    ),
                    ZEXT_ERR_KEY_ROLE_UNDECLARED
                );
                assert_eq!(publisher_on(&session, "lab/ks/pub"), Z_OK);
                world.end([session]);
            }
        }

        /// What `ze_declare_advanced_publisher` answers on `text`, its detection token asked for
        /// where `detected`, the publisher dropped when declared.
        #[cfg(feature = "advanced")]
        unsafe fn advanced_publisher_on(
            session: &z_owned_session_t,
            text: &'static str,
            detected: bool,
        ) -> ZResult {
            use crate::advanced::*;
            let mut options: ze_advanced_publisher_options_t = core::mem::zeroed();
            ze_advanced_publisher_options_default(&mut options);
            options.publisher_detection = detected;
            let mut publisher: ze_owned_advanced_publisher_t = core::mem::zeroed();
            let code = ze_declare_advanced_publisher(
                z_session_loan(session),
                &mut publisher,
                &key(text),
                &options,
            );
            ze_advanced_publisher_drop(ze_advanced_publisher_move(&mut publisher));
            code
        }

        /// What `ze_declare_advanced_subscriber` answers on `text` for default options, the
        /// subscriber dropped when declared.
        #[cfg(feature = "advanced")]
        unsafe fn advanced_subscriber_on(
            session: &z_owned_session_t,
            text: &'static str,
        ) -> ZResult {
            use crate::advanced::*;
            let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
            assert_eq!(
                z_closure_sample(&mut closure, None, None, core::ptr::null_mut()),
                Z_OK
            );
            let mut subscriber: ze_owned_advanced_subscriber_t = core::mem::zeroed();
            let code = ze_declare_advanced_subscriber(
                z_session_loan(session),
                &mut subscriber,
                &key(text),
                z_closure_sample_move(&mut closure),
                core::ptr::null_mut(),
            );
            ze_advanced_subscriber_drop(ze_advanced_subscriber_move(&mut subscriber));
            code
        }

        /// An advanced entity is made of plain ones, and its declaration answers the code of the
        /// one the closed session refused: the publisher's and the subscriber's own key outside the
        /// set or in a role it does not declare. The publisher the set declares is declared, with its
        /// detection token on the `@adv` key made of its own or without, and a plain publisher of the
        /// program's on such a key is refused. Turned red by a declaration that answers one code for
        /// every refusal (`Block::begin`, `declare_subscriber_state`), by a token put to the set on
        /// its own key, or by a set that admits a program's declaration by the key its text is made of.
        #[cfg(feature = "advanced")]
        #[test]
        fn an_advanced_entity_the_set_refuses_answers_the_sets_code() {
            // SAFETY: every pointer is to a live value of this frame; each owned block starts
            // null and is dropped once.
            unsafe {
                let (world, opened) = open(c"closed", true);
                let session = opened.expect("a closed session opens with its set");
                let publisher = |text, detected| advanced_publisher_on(&session, text, detected);
                assert_eq!(publisher("lab/ks/pub", false), Z_OK, "CONTROL");
                assert_eq!(
                    publisher("lab/ks/elsewhere", false),
                    ZEXT_ERR_KEY_OUTSIDE_SET
                );
                assert_eq!(publisher("lab/ks/out", false), ZEXT_ERR_KEY_ROLE_UNDECLARED);
                assert_eq!(
                    publisher("lab/ks/pub", true),
                    Z_OK,
                    "the token's key is made of the publisher's, which the set declares"
                );
                assert_eq!(
                    publisher_on(&session, "lab/ks/pub/@adv/pub/2e/7/_"),
                    ZEXT_ERR_KEY_OUTSIDE_SET,
                    "a key the program itself declares is looked up by its whole text"
                );
                assert_eq!(
                    advanced_subscriber_on(&session, "lab/ks/elsewhere"),
                    ZEXT_ERR_KEY_OUTSIDE_SET
                );
                assert_eq!(
                    advanced_subscriber_on(&session, "lab/ks/pub"),
                    ZEXT_ERR_KEY_ROLE_UNDECLARED
                );
                world.end([session]);
            }
        }

        /// A set stated on a session whose `key-set` is open is refused at `z_open` with
        /// `Z_ERR_CONFIG_INVALID_VALUE`; the CONTROL, the same config with no set, opens and
        /// admits every key. Turned red by an open that takes a set it would not ask.
        #[test]
        fn a_set_on_an_open_session_is_refused_at_the_open() {
            // SAFETY: as above.
            unsafe {
                let (world, opened) = open(c"open", true);
                assert_eq!(opened.err(), Some(Z_ERR_CONFIG_INVALID_VALUE));
                world.end([]);
                let (world, opened) = open(c"open", false);
                let session = opened.expect("CONTROL: the config with no set opens");
                assert_eq!(publisher_on(&session, "lab/ks/elsewhere"), Z_OK);
                world.end([session]);
            }
        }
    }
}
