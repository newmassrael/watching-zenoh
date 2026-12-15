// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The table of a config that gives an entity declared with no set of links the set of the first
//! row whose key expression includes the entity's key (`zext_config_set_entity_links`), wz's own and
//! declared in `zext.h`.
//!
//! The rows stay the program's: the config keeps the pointer and the count, and every session
//! opened from it keeps them from its open, so a table of any size costs no copy, no heap and no
//! limit, which a build with no heap needs. A config's document may state the same rows
//! (`zext/entity-links`, read by `zext_config_apply_document`), which the config then owns; rows the
//! program lends replace the document's, as a door's statement replaces what the document states. Each row is judged when the door is handed it; the
//! program keeps the rows unchanged while a session opened from the config stands, as it keeps a
//! buffer it lends a channel. The table is read by this ABI before a declaration reaches an
//! engine, which is handed the row's set as if the door had stated it, so neither engine reads it.

use core::ffi::{c_char, CStr};

use wz_session_core::keyexpr_canon::{is_canon, KeyexprDialect};
use wz_session_core::keyexpr_match::keyexpr_includes;
use wz_session_core::link_restriction::LinkRestriction;

#[cfg(feature = "config-document")]
use alloc::{string::String, vec::Vec};

use crate::abi::z_loaned_config_t;
use crate::config::ConfigState;
use crate::ffi::guarded;
use crate::link_sets::{restriction_of, zext_link_set_t};
use crate::result::{ZResult, Z_EINVAL, Z_ERR_NULL, Z_OK};

/// One row of a config's table: a canonical key expression, NUL-terminated, and the set an entity
/// on a key it includes is declared on.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct zext_entity_links_row_t {
    /// The key expression the row covers, which includes the key of each entity it gives a set.
    pub keyexpr: *const c_char,
    /// Zero: with it `keyexpr` takes 8 bytes on every target; no byte on a 64-bit one.
    pub reserved_keyexpr: [u8; 8 - core::mem::size_of::<*const c_char>()],
    /// The set of the row, at least one slot.
    pub links: zext_link_set_t,
}

// The layout `zext.h` declares, the same on every target.
const _: () = {
    assert!(core::mem::offset_of!(zext_entity_links_row_t, links) == 8);
    assert!(core::mem::size_of::<zext_entity_links_row_t>() == 16);
};

/// The rows a session gives entities their sets by: the rows the program lent, or the rows its
/// config's document stated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LinkTable {
    /// Borrowed from the program (`zext_config_set_entity_links`): none for a config handed none.
    Lent {
        rows: *const zext_entity_links_row_t,
        count: usize,
    },
    /// What a config's document states (`zext/entity-links`), the config's own.
    #[cfg(feature = "config-document")]
    Read(Vec<ReadRow>),
}

/// A row of a config's document: the same key and set as a row the program lends, judged by the
/// same rules ([`ReadRow::judged`]) and kept as the config's own text.
#[cfg(feature = "config-document")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReadRow {
    key: String,
    links: LinkRestriction,
}

#[cfg(feature = "config-document")]
impl ReadRow {
    /// The row of `key` and the set of the slots `slots` names, one bit a slot, or `None` for
    /// a row the door refuses when it is lent one: a key that is not a canonical key expression
    /// or a set of no slot.
    pub(crate) fn judged(key: String, slots: u64) -> Option<Self> {
        if !is_canon(&key, KeyexprDialect::Pico) {
            return None;
        }
        let links = restriction_of(&zext_link_set_t { slots }).ok()?;
        Some(Self { key, links })
    }
}

// SAFETY: the table is read and never written through, and the door's contract keeps the rows
// unchanged in the program's memory while a config or a session holding them stands, so a read
// from any thread sees what the door judged; the rows a document states are owned.
unsafe impl Send for LinkTable {}
// SAFETY: as above.
unsafe impl Sync for LinkTable {}

impl Default for LinkTable {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl LinkTable {
    /// No rows: every entity keeps the set its door stated.
    pub(crate) const EMPTY: Self = Self::Lent {
        rows: core::ptr::null(),
        count: 0,
    };

    /// The table a session opened from `cfg` keeps: the rows the program lent it, and for a
    /// config lent none the rows its document states.
    pub(crate) fn of_config(cfg: &ConfigState) -> Self {
        #[cfg(feature = "config-document")]
        if cfg.entity_links.is_empty() {
            let read = cfg.policies.document_entity_links();
            if !read.is_empty() {
                return Self::Read(read.to_vec());
            }
        }
        cfg.entity_links.clone()
    }

    /// Whether a session opened from `cfg` would keep a row ([`Self::of_config`]), read without
    /// a copy of the rows.
    pub(crate) fn stated_by(cfg: &ConfigState) -> bool {
        #[cfg(feature = "config-document")]
        let read = !cfg.policies.document_entity_links().is_empty();
        #[cfg(not(feature = "config-document"))]
        let read = false;
        !cfg.entity_links.is_empty() || read
    }

    /// Whether the table holds no row.
    pub(crate) fn is_empty(&self) -> bool {
        match self {
            Self::Lent { count, .. } => *count == 0,
            #[cfg(feature = "config-document")]
            Self::Read(rows) => rows.is_empty(),
        }
    }

    /// The set of the first row whose key expression includes `key`; `None` when no row does.
    pub(crate) fn set_of(&self, key: &str) -> Option<LinkRestriction> {
        match self {
            Self::Lent { rows, count } => lent(*rows, *count)
                .iter()
                .find(|row| row_key(row).is_some_and(|covered| keyexpr_includes(covered, key)))
                .and_then(|row| restriction_of(&row.links).ok()),
            #[cfg(feature = "config-document")]
            Self::Read(rows) => rows
                .iter()
                .find(|row| keyexpr_includes(&row.key, key))
                .map(|row| row.links),
        }
    }

    /// The set an entity on `key` is declared on: the one its door stated, and for a door that
    /// stated none the set of the first row that includes `key`, or none.
    pub(crate) fn entity_set(&self, key: &str, stated: LinkRestriction) -> LinkRestriction {
        if stated.is_restricted() {
            return stated;
        }
        self.set_of(key).unwrap_or(stated)
    }
}

/// The `count` rows `rows` points to, as the door judged them.
fn lent<'a>(rows: *const zext_entity_links_row_t, count: usize) -> &'a [zext_entity_links_row_t] {
    if count == 0 {
        return &[];
    }
    // SAFETY: the door kept a non-null pointer to `count` rows, which the program keeps readable
    // and unchanged while the table is held.
    unsafe { core::slice::from_raw_parts(rows, count) }
}

/// The key expression of `row` as text, `None` for a null pointer or text that is not UTF-8.
fn row_key(row: &zext_entity_links_row_t) -> Option<&str> {
    if row.keyexpr.is_null() {
        return None;
    }
    // SAFETY: the door's contract: a row's key is a NUL-terminated string the program keeps.
    unsafe { CStr::from_ptr(row.keyexpr) }.to_str().ok()
}

/// The code a row is refused with, `None` for a row the table takes.
fn judged(row: &zext_entity_links_row_t) -> Option<ZResult> {
    if row.keyexpr.is_null() {
        return Some(Z_ERR_NULL);
    }
    let canonical = row_key(row).is_some_and(|key| is_canon(key, KeyexprDialect::Pico));
    let reserved_zero = row.reserved_keyexpr.iter().all(|byte| *byte == 0);
    if !canonical || !reserved_zero || restriction_of(&row.links).is_err() {
        return Some(Z_EINVAL);
    }
    None
}

/// Hand `config` the table of `count` rows `rows` points to: an entity declared on a session
/// opened from the config by a call that states no set takes the set of the first row whose key
/// expression includes its key. The rows are borrowed, not copied: they stay readable and
/// unchanged while the config or a session opened from it stands. A count of 0 takes the table
/// back; a second call replaces the first.
///
/// `Z_OK`; `Z_ERR_NULL` for a NULL config, a NULL array with rows, or a NULL key;
/// `Z_EINVAL` for a key that is not a canonical key expression, a set of no slot, or a reserved
/// byte set. A refused
/// call leaves the config as it was. `z_open` refuses a config with rows whose session resolves
/// `entity-link-restriction` off.
///
/// # Safety
/// `config` must be null or a live loaned config; with a `count` above 0, `rows` must be null or
/// point to `count` readable rows, each key null or a NUL-terminated string, all of which stay
/// readable and unchanged while the config or a session opened from it stands.
#[no_mangle]
pub unsafe extern "C" fn zext_config_set_entity_links(
    config: *mut z_loaned_config_t,
    rows: *const zext_entity_links_row_t,
    count: usize,
) -> ZResult {
    guarded(|| {
        // SAFETY: the caller's: `config` is null or a live loaned config.
        if config.is_null() || unsafe { (*config).handle.is_null() } {
            return Z_ERR_NULL;
        }
        // SAFETY: as above, and not null here.
        let state = unsafe { &mut *((*config).handle as *mut ConfigState) };
        if count == 0 {
            state.entity_links = LinkTable::EMPTY;
            return Z_OK;
        }
        if rows.is_null() {
            return Z_ERR_NULL;
        }
        if let Some(code) = lent(rows, count).iter().find_map(judged) {
            return code;
        }
        state.entity_links = LinkTable::Lent { rows, count };
        Z_OK
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `state` as the loaned config the door is handed.
    fn loaned(state: &mut ConfigState) -> z_loaned_config_t {
        z_loaned_config_t {
            handle: state as *mut ConfigState as *mut core::ffi::c_void,
            _pad: [core::ptr::null_mut(); 3],
        }
    }

    fn row(key: &'static CStr, slots: u64) -> zext_entity_links_row_t {
        zext_entity_links_row_t {
            keyexpr: key.as_ptr(),
            reserved_keyexpr: Default::default(),
            links: zext_link_set_t { slots },
        }
    }

    /// The door keeps the rows it is handed, a count of 0 takes them back, and each refusal keeps
    /// the table the config held. Turned red by a door that judges no row (`judged`), keeps a
    /// refused table, or clears none for a count of 0.
    #[test]
    fn the_door_keeps_judged_rows_and_refuses_each_fault_by_its_code() {
        let mut state = ConfigState::default();
        let good = [row(c"lab/a/**", 1 << 1), row(c"lab/**", 1)];
        let mut config = loaned(&mut state);
        // SAFETY: every pointer is to a live value of this frame.
        assert_eq!(
            unsafe { zext_config_set_entity_links(&mut config, good.as_ptr(), good.len()) },
            Z_OK
        );
        assert_eq!(
            state.entity_links,
            LinkTable::Lent {
                rows: good.as_ptr(),
                count: 2
            }
        );
        let kept = state.entity_links.clone();
        let null_key = [
            row(c"lab/**", 1),
            zext_entity_links_row_t {
                keyexpr: core::ptr::null(),
                reserved_keyexpr: Default::default(),
                links: zext_link_set_t { slots: 1 },
            },
        ];
        let not_canon = [row(c"lab/**/**", 1)];
        let no_slot = [row(c"lab/**", 0)];
        let refusals: [(*const zext_entity_links_row_t, usize, ZResult); 4] = [
            (null_key.as_ptr(), null_key.len(), Z_ERR_NULL),
            (not_canon.as_ptr(), 1, Z_EINVAL),
            (no_slot.as_ptr(), 1, Z_EINVAL),
            (core::ptr::null(), 1, Z_ERR_NULL),
        ];
        for (rows, count, code) in refusals {
            let mut config = loaned(&mut state);
            // SAFETY: as above.
            assert_eq!(
                unsafe { zext_config_set_entity_links(&mut config, rows, count) },
                code
            );
            assert_eq!(state.entity_links, kept, "a refused call keeps the table");
        }
        // Only a 32-bit target has a reserved byte beside the key's pointer.
        #[cfg(target_pointer_width = "32")]
        {
            let mut reserved_set = [row(c"lab/**", 1)];
            reserved_set[0].reserved_keyexpr[0] = 1;
            let mut config = loaned(&mut state);
            // SAFETY: as above.
            assert_eq!(
                unsafe { zext_config_set_entity_links(&mut config, reserved_set.as_ptr(), 1) },
                Z_EINVAL
            );
            assert_eq!(state.entity_links, kept, "a refused call keeps the table");
        }
        // SAFETY: a null config is refused before anything is read.
        assert_eq!(
            unsafe { zext_config_set_entity_links(core::ptr::null_mut(), good.as_ptr(), 2) },
            Z_ERR_NULL
        );
        let mut config = loaned(&mut state);
        // SAFETY: as above.
        assert_eq!(
            unsafe { zext_config_set_entity_links(&mut config, core::ptr::null(), 0) },
            Z_OK
        );
        assert!(
            state.entity_links.is_empty(),
            "a count of 0 takes the table back"
        );
    }

    /// The first row that includes a key gives its set, a key no row includes keeps none, and a
    /// set the door stated wins over the table. Turned red by a search that takes the last or the
    /// tightest row, or an `entity_set` that reads the table over a stated set.
    #[test]
    fn the_first_including_row_gives_the_set_and_a_stated_set_wins() {
        let rows = [row(c"lab/a/**", 1 << 1), row(c"lab/**", 1)];
        let table = LinkTable::Lent {
            rows: rows.as_ptr(),
            count: rows.len(),
        };
        let slot = |n: u8| LinkRestriction::only([n]).expect("one slot");
        assert_eq!(table.set_of("lab/a/x"), Some(slot(1)));
        assert_eq!(table.set_of("lab/b"), Some(slot(0)));
        assert_eq!(table.set_of("other/b"), None);
        assert_eq!(table.entity_set("lab/a/x", LinkRestriction::Any), slot(1));
        assert_eq!(table.entity_set("lab/a/x", slot(2)), slot(2));
        assert_eq!(
            table.entity_set("other/b", LinkRestriction::Any),
            LinkRestriction::Any
        );
        assert_eq!(
            LinkTable::EMPTY.entity_set("lab/a/x", LinkRestriction::Any),
            LinkRestriction::Any
        );
    }

    /// Sessions of the cooperative engine opened from a config that holds a table, read back by
    /// the doors of `link-set-reads`.
    #[cfg(all(
        feature = "peer",
        feature = "config-policy",
        feature = "config-limits",
        feature = "link-set-reads",
        feature = "app-transport",
        feature = "session-step",
        feature = "config-drive",
        feature = "connectivity",
        feature = "time-base"
    ))]
    mod sessions {
        use super::*;
        use crate::link_reads::{
            zext_entity_links_t, zext_liveliness_token_get_link_set, zext_publisher_get_link_set,
            zext_querier_get_link_set, zext_queryable_get_link_set, zext_subscriber_get_link_set,
        };
        use crate::link_sets::tests::sessions::{key, state, Node, World};
        use crate::link_sets::{
            zext_declare_querier, zext_declare_subscriber, zext_querier_options_t,
            zext_subscriber_options_t, DeclareOptions,
        };
        use crate::liveliness::{
            z_liveliness_declare_subscriber, z_liveliness_declare_token, z_liveliness_token_loan,
            z_liveliness_token_move, z_liveliness_undeclare_token, z_owned_liveliness_token_t,
        };
        use crate::result::Z_ERR_CONFIG_INVALID_VALUE;
        use crate::{
            z_closure_query, z_closure_query_move, z_closure_sample, z_closure_sample_move,
            z_declare_publisher, z_declare_querier, z_declare_queryable, z_declare_subscriber,
            z_loaned_config_t, z_owned_closure_query_t, z_owned_closure_sample_t,
            z_owned_publisher_t, z_owned_querier_t, z_owned_queryable_t, z_owned_subscriber_t,
            z_publisher_drop, z_publisher_loan, z_publisher_move, z_querier_drop, z_querier_loan,
            z_querier_move, z_queryable_drop, z_queryable_loan, z_queryable_move, z_session_loan,
            z_subscriber_drop, z_subscriber_loan, z_subscriber_move,
        };

        /// What `door` writes, `Z_OK` expected: `(restricted, slots)`.
        fn read_set(door: impl FnOnce(*mut zext_entity_links_t) -> ZResult) -> (bool, u64) {
            let mut out = zext_entity_links_t {
                struct_size: core::mem::size_of::<zext_entity_links_t>(),
                reserved_size: [0xFF; 8 - core::mem::size_of::<usize>()],
                restricted: true,
                reserved: [0xFF; 7],
                links: zext_link_set_t { slots: u64::MAX },
            };
            assert_eq!(door(&mut out), Z_OK);
            (out.restricted, out.links.slots)
        }

        /// A sample closure that counts nothing.
        unsafe fn quiet_samples() -> z_owned_closure_sample_t {
            let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
            assert_eq!(
                z_closure_sample(&mut closure, None, None, core::ptr::null_mut()),
                Z_OK
            );
            closure
        }

        /// Have the next session `world` opens state the session tests' config, its
        /// `entity-link-restriction` `value`, handed `rows`, and then what `more` states.
        ///
        /// # Safety
        /// `rows` outlives every session opened from the config.
        unsafe fn configure_with(
            world: &World,
            value: &'static CStr,
            rows: &[zext_entity_links_row_t],
            more: impl FnOnce(*mut z_loaned_config_t) + Send + 'static,
        ) {
            let (at, len) = (rows.as_ptr() as usize, rows.len());
            world.configure_next_open(move |config| {
                // SAFETY: the config of the world's next open, loaned mutably; the rows the
                // caller lends.
                unsafe {
                    state(config, value);
                    assert_eq!(
                        zext_config_set_entity_links(
                            config,
                            at as *const zext_entity_links_row_t,
                            len
                        ),
                        Z_OK
                    );
                }
                more(config);
            });
        }

        /// A listening session of a world of its own, opened from the session tests' config with
        /// `rows`.
        ///
        /// # Safety
        /// As [`configure_with`].
        unsafe fn listening_with(
            value: &'static CStr,
            rows: &[zext_entity_links_row_t],
        ) -> (std::sync::Arc<World>, Node) {
            let world = World::new();
            configure_with(&world, value, rows, |_| ());
            let node = world.listening();
            (world, node)
        }

        /// Each kind of entity declared by its upstream call takes the set of the first row that
        /// includes its key, an entity on a key no row includes keeps none, a zext door handed NULL
        /// options takes the table's set and one handed a set keeps its own. Turned red by a
        /// declaration path that does not read the table (`declare_entity`,
        /// `declare_publisher_into`, `declare_querier_into`), or a querier door whose NULL set
        /// writes over the table's.
        #[test]
        fn an_entity_declared_with_no_set_takes_the_first_row_that_includes_its_key() {
            let rows = [row(c"demo/table/a/**", 1 << 1), row(c"demo/table/**", 1)];
            // SAFETY: every pointer is to a live value of this frame, the rows outliving the
            // session; each owned block starts null and is dropped once below.
            unsafe {
                let (world, session) = listening_with(c"on", &rows);
                let zs = z_session_loan(&*session);
                let a = key("demo/table/a/x");
                let b = key("demo/table/b");
                let none = key("demo/other");
                for (on, expected) in [(&a, (true, 1 << 1)), (&none, (false, 0))] {
                    let mut closure = quiet_samples();
                    let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
                    assert_eq!(
                        z_declare_subscriber(
                            zs,
                            &mut subscriber,
                            on,
                            z_closure_sample_move(&mut closure),
                            core::ptr::null(),
                        ),
                        Z_OK
                    );
                    let read = read_set(|at| {
                        zext_subscriber_get_link_set(z_subscriber_loan(&subscriber), at)
                    });
                    assert_eq!(read, expected, "a subscriber");
                    z_subscriber_drop(z_subscriber_move(&mut subscriber));
                }
                let one_link = zext_link_set_t { slots: 1 };
                for (links, expected) in [(None, (true, 1 << 1)), (Some(one_link), (true, 1))] {
                    let ext = links.map(zext_subscriber_options_t::on);
                    let mut closure = quiet_samples();
                    let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
                    assert_eq!(
                        zext_declare_subscriber(
                            zs,
                            &mut subscriber,
                            &a,
                            z_closure_sample_move(&mut closure),
                            core::ptr::null(),
                            ext.as_ref().map_or(core::ptr::null(), core::ptr::from_ref),
                        ),
                        Z_OK
                    );
                    let read = read_set(|at| {
                        zext_subscriber_get_link_set(z_subscriber_loan(&subscriber), at)
                    });
                    assert_eq!(read, expected, "a subscriber of the door");
                    z_subscriber_drop(z_subscriber_move(&mut subscriber));
                }
                let mut closure = quiet_samples();
                let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
                assert_eq!(
                    z_liveliness_declare_subscriber(
                        zs,
                        &mut subscriber,
                        &b,
                        z_closure_sample_move(&mut closure),
                        core::ptr::null_mut(),
                    ),
                    Z_OK
                );
                let read =
                    read_set(|at| zext_subscriber_get_link_set(z_subscriber_loan(&subscriber), at));
                assert_eq!(read, (true, 1), "a liveliness subscriber");
                z_subscriber_drop(z_subscriber_move(&mut subscriber));

                let mut closure: z_owned_closure_query_t = core::mem::zeroed();
                assert_eq!(
                    z_closure_query(&mut closure, None, None, core::ptr::null_mut()),
                    Z_OK
                );
                let mut queryable: z_owned_queryable_t = core::mem::zeroed();
                assert_eq!(
                    z_declare_queryable(
                        zs,
                        &mut queryable,
                        &a,
                        z_closure_query_move(&mut closure),
                        core::ptr::null(),
                    ),
                    Z_OK
                );
                let read =
                    read_set(|at| zext_queryable_get_link_set(z_queryable_loan(&queryable), at));
                assert_eq!(read, (true, 1 << 1), "a queryable");
                z_queryable_drop(z_queryable_move(&mut queryable));

                let mut token: z_owned_liveliness_token_t = core::mem::zeroed();
                assert_eq!(
                    z_liveliness_declare_token(zs, &mut token, &b, core::ptr::null()),
                    Z_OK
                );
                let read = read_set(|at| {
                    zext_liveliness_token_get_link_set(z_liveliness_token_loan(&token), at)
                });
                assert_eq!(read, (true, 1), "a token");
                assert_eq!(
                    z_liveliness_undeclare_token(z_liveliness_token_move(&mut token)),
                    Z_OK
                );

                for (on, expected) in [(&a, (true, 1 << 1)), (&none, (false, 0))] {
                    let mut publisher: z_owned_publisher_t = core::mem::zeroed();
                    assert_eq!(
                        z_declare_publisher(zs, &mut publisher, on, core::ptr::null()),
                        Z_OK
                    );
                    let read = read_set(|at| {
                        zext_publisher_get_link_set(z_publisher_loan(&publisher), at)
                    });
                    assert_eq!(read, expected, "a publisher");
                    z_publisher_drop(z_publisher_move(&mut publisher));
                }

                let mut querier: z_owned_querier_t = core::mem::zeroed();
                assert_eq!(
                    z_declare_querier(zs, &mut querier, &b, core::ptr::null_mut()),
                    Z_OK
                );
                let read = read_set(|at| zext_querier_get_link_set(z_querier_loan(&querier), at));
                assert_eq!(read, (true, 1), "a querier");
                z_querier_drop(z_querier_move(&mut querier));
                let both = zext_link_set_t { slots: 0b11 };
                for (links, expected) in [(None, (true, 1 << 1)), (Some(both), (true, 0b11))] {
                    let ext = links.map(zext_querier_options_t::on);
                    let mut querier: z_owned_querier_t = core::mem::zeroed();
                    assert_eq!(
                        zext_declare_querier(
                            zs,
                            &mut querier,
                            &a,
                            core::ptr::null_mut(),
                            ext.as_ref().map_or(core::ptr::null(), core::ptr::from_ref),
                        ),
                        Z_OK
                    );
                    let read =
                        read_set(|at| zext_querier_get_link_set(z_querier_loan(&querier), at));
                    assert_eq!(read, expected, "a querier of the door");
                    z_querier_drop(z_querier_move(&mut querier));
                }
                world.end([session]);
            }
        }

        /// Two publishers whose keys overlap are two entities: the table states slot 1 for the one
        /// on the pattern, a slot that names no link of the dialler, and nothing for the one on a
        /// concrete key the pattern includes, so that one's puts go on every link and reach the
        /// listener. The CONTROL is the set the pattern's publisher reads back. Turned red by a
        /// table that gives a set by the first row whose key includes the entity's key, which hands
        /// the concrete key's publisher the pattern's set and sends its puts on no link.
        #[test]
        fn a_publisher_on_a_key_a_patterns_row_includes_keeps_every_link() {
            use core::sync::atomic::{AtomicUsize, Ordering};

            use crate::link_sets::tests::sessions::{count_sample, open};
            use crate::{
                z_bytes_copy_from_str, z_bytes_move, z_owned_bytes_t, z_publisher_put,
                Z_CONFIG_LISTEN_KEY,
            };

            let rows = [row(c"demo/split/*", 1 << 1)];
            let world = World::new();
            // SAFETY: every pointer is to a live value of this frame, the rows outliving the
            // sessions; each owned block starts null and is dropped once below.
            unsafe {
                let listener = open(&world, Z_CONFIG_LISTEN_KEY, c"off");
                configure_with(&world, c"on", &rows, |_| ());
                let dialler = world.dialling();
                let heard = AtomicUsize::new(0);
                let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
                assert_eq!(
                    z_closure_sample(
                        &mut closure,
                        Some(count_sample),
                        None,
                        core::ptr::from_ref(&heard).cast_mut().cast(),
                    ),
                    Z_OK
                );
                let concrete = key("demo/split/x");
                let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
                assert_eq!(
                    z_declare_subscriber(
                        z_session_loan(&*listener),
                        &mut subscriber,
                        &concrete,
                        z_closure_sample_move(&mut closure),
                        core::ptr::null(),
                    ),
                    Z_OK
                );
                let zs = z_session_loan(&*dialler);
                let mut on_pattern: z_owned_publisher_t = core::mem::zeroed();
                assert_eq!(
                    z_declare_publisher(
                        zs,
                        &mut on_pattern,
                        &key("demo/split/*"),
                        core::ptr::null()
                    ),
                    Z_OK
                );
                let mut on_key: z_owned_publisher_t = core::mem::zeroed();
                assert_eq!(
                    z_declare_publisher(zs, &mut on_key, &concrete, core::ptr::null()),
                    Z_OK
                );
                world.turns_until("the concrete key's publisher to reach the listener", || {
                    let mut payload: z_owned_bytes_t = core::mem::zeroed();
                    assert_eq!(z_bytes_copy_from_str(&mut payload, c"x".as_ptr()), Z_OK);
                    let _ = z_publisher_put(
                        z_publisher_loan(&on_key),
                        z_bytes_move(&mut payload),
                        core::ptr::null(),
                    );
                    heard.load(Ordering::SeqCst) > 0
                });
                let read = |publisher: &z_owned_publisher_t| {
                    read_set(|at| zext_publisher_get_link_set(z_publisher_loan(publisher), at))
                };
                assert_eq!(
                    read(&on_pattern),
                    (true, 1 << 1),
                    "CONTROL: the pattern's set"
                );
                assert_eq!(read(&on_key), (false, 0), "the concrete key's: every link");
                z_publisher_drop(z_publisher_move(&mut on_key));
                z_publisher_drop(z_publisher_move(&mut on_pattern));
                z_subscriber_drop(z_subscriber_move(&mut subscriber));
                world.end([dialler, listener]);
            }
        }

        /// The rows of a config's document give an entity its set as rows the program lends do,
        /// rows the program lends replace them, and with the policy off the document's rows are
        /// refused by the open as lent ones are. Turned red by an open that keeps only the lent
        /// rows (`LinkTable::of_config`) or judges only them (`LinkTable::stated_by`).
        #[cfg(feature = "config-document")]
        #[test]
        fn a_documents_rows_give_an_entity_its_set_unless_the_program_lends_rows() {
            use crate::config_policy::zext_config_apply_document;
            let document =
                c"{ zext: { \"entity-links\": [ { key: \"demo/doc/a/**\", links: [1] } ] } }";
            let lent = [row(c"demo/doc/**", 1)];
            // SAFETY: every pointer is to a live value of this frame, the rows outliving the
            // sessions; each owned block starts null and is dropped once below.
            unsafe {
                for (rows, expected) in [(&lent[..0], (true, 1 << 1)), (&lent[..], (true, 1))] {
                    let world = World::new();
                    configure_with(&world, c"on", rows, move |config| {
                        // Within this block: the config of the world's next open, loaned mutably.
                        let applied = zext_config_apply_document(config, document.as_ptr());
                        assert_eq!(applied, Z_OK);
                    });
                    let session = world.listening();
                    let zs = z_session_loan(&*session);
                    let on = key("demo/doc/a/x");
                    let mut publisher: z_owned_publisher_t = core::mem::zeroed();
                    assert_eq!(
                        z_declare_publisher(zs, &mut publisher, &on, core::ptr::null()),
                        Z_OK
                    );
                    let read = read_set(|at| {
                        zext_publisher_get_link_set(z_publisher_loan(&publisher), at)
                    });
                    assert_eq!(read, expected, "with {} lent row(s)", rows.len());
                    z_publisher_drop(z_publisher_move(&mut publisher));
                    world.end([session]);
                }
                let world = World::new();
                configure_with(&world, c"off", &[], move |config| {
                    // Within this block: the config of the world's next open, loaned mutably.
                    let applied = zext_config_apply_document(config, document.as_ptr());
                    assert_eq!(applied, Z_OK);
                });
                assert_eq!(
                    world.try_listening().err(),
                    Some(Z_ERR_CONFIG_INVALID_VALUE)
                );
                world.end([]);
            }
        }

        /// A config with rows whose session resolves `entity-link-restriction` off is refused by
        /// the open with `Z_ERR_CONFIG_INVALID_VALUE`, and the same config with no rows opens.
        /// Turned red by an open that reads no table (`read_open`), or refuses an empty one.
        #[test]
        fn an_open_with_rows_and_the_policy_off_is_refused() {
            let rows = [row(c"demo/table/**", 1)];
            // SAFETY: as above.
            unsafe {
                let world = World::new();
                configure_with(&world, c"off", &rows, |_| ());
                assert_eq!(
                    world.try_listening().err(),
                    Some(Z_ERR_CONFIG_INVALID_VALUE)
                );
                world.end([]);
                let (world, session) = listening_with(c"off", &[]);
                world.end([session]);
            }
        }
    }
}
