// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The table of a config that numbers the sets of links the entities of its closed key set are
//! declared on (`zext_config_set_link_sets`), wz's own and declared in `zext.h`. Set `n`, from 1,
//! is the table's row `n - 1`; an entity of the key set names its set by that number in its own
//! row (`zext_key_set_entity_t::link_set`, `EntityRow::link_set`), so the set is a property of the
//! entity and not of its key: two entities whose keys overlap, a publisher on a pattern and another
//! on a key the pattern includes, keep sets of their own. An entity whose row names none, and an
//! entity the key set does not declare, is declared on every link, as zenoh-pico declares it; a
//! declaring call that states a set keeps its own.
//!
//! The sets stay the program's: the config keeps the pointer and the count, and every session
//! opened from it keeps them from its open, so a table costs no copy and no heap, which a build
//! with no heap needs. A config's document may state the same sets (`zext/link-sets`, read by
//! `zext_config_apply_document`), which the config then owns; sets the program lends replace the
//! document's, as a door's statement replaces what the document states. Each set is judged when
//! the door is handed it and each number when the session opens. The set is read by this ABI when
//! the entity is declared, before the declaration reaches an engine, which is handed it as if the
//! door had stated it, so neither engine reads the table, and nothing reads it by key.
//!
//! In a build with `named-link-sets` a set the document states may name group rows by their ids
//! (`groups`) beside its slots, and bear a name of its own (`name`), which only the document and
//! the program that composes it read: the open turns each id into the slot of the group the row
//! joins, so what a session keeps is the same table of slots, read by number.

#[cfg(feature = "config-document")]
use alloc::vec::Vec;

#[cfg(feature = "named-link-sets")]
use wz_session_core::link_restriction::LinkName;

use wz_session_core::key_catalogue::EntityId;
use wz_session_core::link_restriction::LinkRestriction;

use crate::abi::z_loaned_config_t;
use crate::config::{stating, ConfigState};
use crate::link_sets::{restriction_of, zext_link_set_t};
use crate::result::{ZResult, Z_EINVAL, Z_ERR_NULL};

/// How many sets a table numbers, as `links.h` states it: every number an entity's row holds
/// (`zext_key_set_entity_t::link_set`) but 0, which names none.
pub(crate) const MOST_SETS: usize = u16::MAX as usize;

/// A set a config's document states (`zext/link-sets`): the slots it names, one bit each, as a
/// set the program lends names them. The reader holds it to name at least one.
#[cfg(all(feature = "config-document", not(feature = "named-link-sets")))]
pub(crate) type StatedSet = zext_link_set_t;

/// A set a config's document states (`zext/link-sets`): the slots it names by number and the
/// group rows it names by their ids, whose slots are the ones the open gives those rows' groups.
/// The reader holds it to name at least one of either.
#[cfg(feature = "named-link-sets")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StatedSet {
    /// The slots it names by number, one bit each.
    pub(crate) slots: u64,
    /// The ids of the group rows it names, each once.
    pub(crate) groups: Vec<LinkName>,
}

#[cfg(feature = "named-link-sets")]
impl StatedSet {
    /// The set a session opened from `cfg`, whose listen key names the group `listened`, gives
    /// its entities: the slots named by number and the slot of each group row named by id. An id
    /// no row of the session's groups has adds no slot: the open refused such a set while it read
    /// the config ([`names_a_row_not_joined`]).
    fn at_open(&self, cfg: &ConfigState, listened: Option<&str>) -> zext_link_set_t {
        let slots = self.groups.iter().fold(self.slots, |slots, id| {
            crate::session_groups::slot_of_id(cfg, listened, *id)
                .map_or(slots, |slot| slots | (1u64 << slot.get()))
        });
        zext_link_set_t { slots }
    }

    /// Whether the set names a group row a session opened from `cfg`, whose listen key names
    /// the group `listened`, has not.
    fn names_a_row_not_joined(&self, cfg: &ConfigState, listened: Option<&str>) -> bool {
        self.groups
            .iter()
            .any(|id| crate::session_groups::slot_of_id(cfg, listened, *id).is_none())
    }
}

/// The sets `stated` again, or `None` where the heap has no room for them.
#[cfg(feature = "config-document")]
pub(crate) fn copy_stated(stated: &[StatedSet]) -> Option<Vec<StatedSet>> {
    #[cfg(not(feature = "named-link-sets"))]
    return rows_of(stated, |set| *set);
    #[cfg(feature = "named-link-sets")]
    {
        let mut sets = Vec::new();
        sets.try_reserve_exact(stated.len()).ok()?;
        for set in stated {
            sets.push(StatedSet {
                slots: set.slots,
                groups: rows_of(&set.groups, |id| *id)?,
            });
        }
        Some(sets)
    }
}

/// The sets of links a config numbers: the sets the program lent, or the sets its config's
/// document stated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LinkSets {
    /// Borrowed from the program (`zext_config_set_link_sets`): none for a config handed none.
    Lent {
        sets: *const zext_link_set_t,
        count: usize,
    },
    /// What a config's document states (`zext/link-sets`), the config's own, laid out as the
    /// sets the program lends, its group rows turned into their slots by the open.
    #[cfg(feature = "config-document")]
    Read(Vec<zext_link_set_t>),
}

// SAFETY: the table is read and never written through, and the door's contract keeps the sets
// unchanged in the program's memory while a config or a session holding them stands, so a read
// from any thread sees what the door judged; the sets a document states are owned.
unsafe impl Send for LinkSets {}
// SAFETY: as above.
unsafe impl Sync for LinkSets {}

impl Default for LinkSets {
    fn default() -> Self {
        Self::EMPTY
    }
}

/// What `each` makes of each of `rows`, or `None` where the heap has no room for them.
#[cfg(feature = "config-document")]
fn rows_of<T, U>(rows: &[T], each: impl Fn(&T) -> U) -> Option<Vec<U>> {
    let mut made = Vec::new();
    made.try_reserve_exact(rows.len()).ok()?;
    made.extend(rows.iter().map(each));
    Some(made)
}

impl LinkSets {
    /// No set: every entity keeps the set its door stated.
    pub(crate) const EMPTY: Self = Self::Lent {
        sets: core::ptr::null(),
        count: 0,
    };

    /// These sets again, or `None` where the heap has no room for the config's own.
    pub(crate) fn try_copy(&self) -> Option<Self> {
        Some(match self {
            Self::Lent { sets, count } => Self::Lent {
                sets: *sets,
                count: *count,
            },
            #[cfg(feature = "config-document")]
            Self::Read(sets) => Self::Read(rows_of(sets, |set| *set)?),
        })
    }

    /// The sets a session opened from `cfg` keeps: the sets the program lent it, and for a config
    /// lent none the sets its document states, a copy of the document's; in a build with
    /// `named-link-sets` each group row a set names by id read as the slot of its group, the
    /// group the session's listen key names being `listened`. `None` where the heap has no room for
    /// them.
    pub(crate) fn of_config(
        cfg: &ConfigState,
        #[cfg(feature = "named-link-sets")] listened: Option<&str>,
    ) -> Option<Self> {
        #[cfg(feature = "config-document")]
        if cfg.link_sets.is_empty() {
            let stated = cfg.policies.document_link_sets();
            if !stated.is_empty() {
                #[cfg(not(feature = "named-link-sets"))]
                return rows_of(stated, |set| *set).map(Self::Read);
                #[cfg(feature = "named-link-sets")]
                return rows_of(stated, |set| set.at_open(cfg, listened)).map(Self::Read);
            }
        }
        cfg.link_sets.try_copy()
    }

    /// How many sets a session opened from `cfg` would keep ([`Self::of_config`]), read without
    /// a copy of the sets.
    fn count_stated_by(cfg: &ConfigState) -> usize {
        let lent = cfg.link_sets.count();
        #[cfg(feature = "config-document")]
        if lent == 0 {
            return cfg.policies.document_link_sets().len();
        }
        lent
    }

    /// The sets the table numbers, set `n` at row `n - 1`.
    pub(crate) fn rows(&self) -> &[zext_link_set_t] {
        match self {
            Self::Lent { sets, count } => lent(*sets, *count),
            #[cfg(feature = "config-document")]
            Self::Read(sets) => sets,
        }
    }

    /// How many sets the table numbers.
    pub(crate) fn count(&self) -> usize {
        self.rows().len()
    }

    /// Whether the table numbers no set.
    pub(crate) fn is_empty(&self) -> bool {
        self.count() == 0
    }

    /// The set numbered `number`, from 1; `None` for 0, which names none, and for a number past
    /// the table.
    pub(crate) fn set(&self, number: u16) -> Option<LinkRestriction> {
        let row = usize::from(number).checked_sub(1)?;
        restriction_of(self.rows().get(row)?).ok()
    }

    /// The set an entity is declared on: the one its door stated, and for a door that stated none
    /// the set numbered as `named` answers, what the entity's row of the session's closed key set
    /// names (`wz_capi_coop::Session::named_link_set`), or none. `named` is asked only where a
    /// table stands and the door stated no set. Read by every door that declares an entity through
    /// its prologue (`crate::session::declaration_prologue`), the one way an entity's set is read.
    pub(crate) fn entity_set(
        &self,
        stated: LinkRestriction,
        named: impl FnOnce() -> Option<u16>,
    ) -> LinkRestriction {
        if stated.is_restricted() || self.is_empty() {
            return stated;
        }
        named()
            .and_then(|number| self.set(number))
            .unwrap_or(stated)
    }
}

/// The highest set number an entity of `cfg`'s closed key set names, 0 for none.
fn highest_named(cfg: &ConfigState) -> u16 {
    cfg.key_set.map_or(0, |entities| {
        (0..entities.entity_count())
            .filter_map(|row| u32::try_from(row).ok())
            .filter_map(|row| entities.entity(EntityId::new(row)))
            .map(|row| row.link_set)
            .max()
            .unwrap_or(0)
    })
}

/// Whether a session opened from `cfg`, whose `entity-link-restriction` resolves `restricts`,
/// refuses the sets it states: a table, or an entity that names a set, under the policy off,
/// which would limit no entity; an entity that names a set past the table; and a table on a
/// config that states no closed key set, whose entities could name none of its sets.
pub(crate) fn refused_at_open(cfg: &ConfigState, restricts: bool) -> bool {
    let count = LinkSets::count_stated_by(cfg);
    let named = usize::from(highest_named(cfg));
    let states = count > 0 || named > 0;
    (states && !restricts) || named > count || (count > 0 && cfg.key_set.is_none())
}

/// Whether a set of `cfg`'s document names a group row a session opened from `cfg`, whose
/// listen key names the group `listened`, has not: the open's to refuse once it has composed the
/// rows, which the reader of the document cannot. Sets the program lends replace the document's,
/// so a config lent sets refuses none of them.
#[cfg(feature = "named-link-sets")]
pub(crate) fn names_a_row_not_joined(cfg: &ConfigState, listened: Option<&str>) -> bool {
    cfg.link_sets.is_empty()
        && cfg
            .policies
            .document_link_sets()
            .iter()
            .any(|set| set.names_a_row_not_joined(cfg, listened))
}

/// The `count` sets `sets` points to, as the door judged them.
fn lent<'a>(sets: *const zext_link_set_t, count: usize) -> &'a [zext_link_set_t] {
    if count == 0 {
        return &[];
    }
    // SAFETY: the door kept a non-null pointer to `count` sets, which the program keeps readable
    // and unchanged while the table is held.
    unsafe { core::slice::from_raw_parts(sets, count) }
}

/// Hand `config` the table of `count` sets `sets` points to: set `n`, from 1, is `sets[n - 1]`,
/// the set an entity of the config's closed key set whose row names `n` is declared on by a call
/// that states no set. The sets are borrowed, not copied: they stay readable and unchanged while
/// the config or a session opened from it stands. A count of 0 takes the table back; a second
/// call replaces the first.
///
/// `Z_OK`; `Z_ERR_NULL` for a NULL config or a NULL array with sets; `Z_EINVAL` for a set of no
/// slot and for more than 255 sets. A refused call leaves the config as it was. `z_open` refuses
/// a config whose session resolves `entity-link-restriction` off and that states a table or an
/// entity naming a set, a config with an entity naming a set past the table, and a config with a
/// table and no closed key set.
///
/// # Safety
/// `config` must be null or a live loaned config; with a `count` above 0, `sets` must be null or
/// point to `count` readable sets, which stay readable and unchanged while the config or a
/// session opened from it stands.
#[no_mangle]
pub unsafe extern "C" fn zext_config_set_link_sets(
    config: *mut z_loaned_config_t,
    sets: *const zext_link_set_t,
    count: usize,
) -> ZResult {
    let change = |state: &mut ConfigState| {
        if count == 0 {
            state.link_sets = LinkSets::EMPTY;
            return Ok(());
        }
        if sets.is_null() {
            return Err(Z_ERR_NULL);
        }
        if count > MOST_SETS
            || lent(sets, count)
                .iter()
                .any(|set| restriction_of(set).is_err())
        {
            return Err(Z_EINVAL);
        }
        state.link_sets = LinkSets::Lent { sets, count };
        Ok(())
    };
    // SAFETY: the caller's: `config` is null or a live loaned config.
    unsafe { stating(config, change) }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::result::Z_OK;

    /// `state` as the loaned config the door is handed.
    fn loaned(state: &mut ConfigState) -> z_loaned_config_t {
        z_loaned_config_t {
            handle: state as *mut ConfigState as *mut core::ffi::c_void,
            _pad: [core::ptr::null_mut(); 3],
        }
    }

    fn slots(slots: u64) -> zext_link_set_t {
        zext_link_set_t { slots }
    }

    fn only(slots: &[u8]) -> LinkRestriction {
        LinkRestriction::only(slots.iter().copied()).expect("a set")
    }

    /// The door keeps the sets it is handed, a count of 0 takes them back, and each refusal keeps
    /// the table the config held: a NULL config or one of no handle, NULL sets with a count, a set
    /// of no slot and a count past the numbers an entity's row holds, whose last names a set.
    /// Turned red by a door that judges no set, takes more sets than a number names or fewer, keeps
    /// a refused table, or clears none for a count of 0.
    #[test]
    fn the_door_keeps_judged_sets_and_refuses_each_fault_by_its_code() {
        let mut state = ConfigState::default();
        let good = [slots(1 << 1), slots(0b101)];
        let mut config = loaned(&mut state);
        // SAFETY: every pointer is to a live value of this frame.
        assert_eq!(
            unsafe { zext_config_set_link_sets(&mut config, good.as_ptr(), good.len()) },
            Z_OK
        );
        assert_eq!(
            state.link_sets,
            LinkSets::Lent {
                sets: good.as_ptr(),
                count: 2
            }
        );
        let kept = state.link_sets.clone();
        let no_slot = [slots(1), slots(0)];
        let too_many = vec![slots(1); usize::from(u16::MAX) + 1];
        let refusals: [(*const zext_link_set_t, usize, ZResult); 3] = [
            (core::ptr::null(), 1, Z_ERR_NULL),
            (no_slot.as_ptr(), no_slot.len(), Z_EINVAL),
            (too_many.as_ptr(), too_many.len(), Z_EINVAL),
        ];
        for (sets, count, code) in refusals {
            let mut config = loaned(&mut state);
            // SAFETY: as above.
            assert_eq!(
                unsafe { zext_config_set_link_sets(&mut config, sets, count) },
                code
            );
            assert_eq!(state.link_sets, kept, "a refused call keeps the table");
        }
        let mut config = loaned(&mut state);
        // SAFETY: as above; the most sets a number names is a table.
        assert_eq!(
            unsafe { zext_config_set_link_sets(&mut config, too_many.as_ptr(), MOST_SETS) },
            Z_OK
        );
        assert_eq!(state.link_sets.set(u16::MAX), Some(only(&[0])));
        // SAFETY: a null config is refused before anything is read.
        assert_eq!(
            unsafe { zext_config_set_link_sets(core::ptr::null_mut(), good.as_ptr(), 2) },
            Z_ERR_NULL
        );
        let mut no_handle = z_loaned_config_t {
            handle: core::ptr::null_mut(),
            _pad: [core::ptr::null_mut(); 3],
        };
        // SAFETY: a config of no handle is refused before anything is read.
        assert_eq!(
            unsafe { zext_config_set_link_sets(&mut no_handle, good.as_ptr(), 2) },
            Z_ERR_NULL
        );
        let mut config = loaned(&mut state);
        // SAFETY: as above.
        assert_eq!(
            unsafe { zext_config_set_link_sets(&mut config, core::ptr::null(), 0) },
            Z_OK
        );
        assert!(
            state.link_sets.is_empty(),
            "a count of 0 takes the table back"
        );
    }

    /// Set `n` is the table's row `n - 1`: 0 names none and a number past the table names none.
    /// Turned red by a numbering from 0, or one that reads past the table.
    #[test]
    fn a_set_is_numbered_from_one() {
        let lent = [slots(1 << 1), slots(0b101)];
        let table = LinkSets::Lent {
            sets: lent.as_ptr(),
            count: lent.len(),
        };
        assert_eq!(table.set(0), None, "0 names no set");
        assert_eq!(table.set(1), Some(only(&[1])));
        assert_eq!(table.set(2), Some(only(&[0, 2])));
        assert_eq!(table.set(3), None, "past the table");
        assert_eq!(LinkSets::EMPTY.set(1), None);
        assert_eq!(table.count(), 2);
    }

    /// A closed key set of a publisher on the pattern `demo/k/*` on set 1, a publisher on the key
    /// `demo/k/x` the pattern includes on no set, and a subscriber on `demo/k/x` on set 2. The
    /// keys sorted by their bytes, and each key's selection of each kind the rows whose key
    /// intersects it.
    fn overlapping_entities() -> wz_session_core::key_catalogue::KeyCatalogue<'static> {
        use wz_session_core::key_catalogue::{EntityKind as Kind, EntityRow, KeyCatalogue, KeyId};
        static ENTITIES: [EntityRow; 3] = [
            EntityRow::new(Kind::Publisher, KeyId::new(0)).on_link_set(1),
            EntityRow::new(Kind::Publisher, KeyId::new(1)),
            EntityRow::new(Kind::Subscriber, KeyId::new(1)).on_link_set(2),
        ];
        static MEMBERS: [EntityId; 6] = [
            EntityId::new(0),
            EntityId::new(1),
            EntityId::new(2),
            EntityId::new(0),
            EntityId::new(1),
            EntityId::new(2),
        ];
        KeyCatalogue::try_new(
            "demo/k/*demo/k/x",
            &[8, 16],
            &[0, 2, 3, 3, 3, 3, 5, 6, 6, 6, 6],
            &MEMBERS,
            &ENTITIES,
        )
        .expect("a key set")
    }

    /// Two entities whose keys overlap keep sets of their own: the pattern's publisher takes set
    /// 1, the concrete key's publisher none, and the subscriber on the concrete key set 2, so no
    /// entity takes another's set because its key includes or is included in the other's. A set
    /// the door stated wins, an entity of no kind the key set declares and a key the set does not
    /// hold keep what the door stated, and no table leaves every entity as stated. Turned red by a
    /// set chosen by key (any row whose key includes the entity's), by a number read off another
    /// entity's row, or by an `entity_set` that reads the table over a stated set.
    #[test]
    fn each_entity_takes_the_set_its_own_row_names() {
        use wz_session_core::key_gate::EntityKind as Kind;
        let lent = [slots(1 << 1), slots(0b101)];
        let table = LinkSets::Lent {
            sets: lent.as_ptr(),
            count: lent.len(),
        };
        let entities = overlapping_entities();
        let set_of = |table: &LinkSets, kind: Option<Kind>, key: &str, stated| {
            table.entity_set(stated, || {
                entities.declared(kind?, key).map(|row| row.link_set)
            })
        };
        let any = LinkRestriction::Any;
        let publisher = Some(Kind::Publisher);
        assert_eq!(set_of(&table, publisher, "demo/k/*", any), only(&[1]));
        assert_eq!(
            set_of(&table, publisher, "demo/k/x", any),
            any,
            "the concrete key's publisher names no set"
        );
        assert_eq!(
            set_of(&table, Some(Kind::Subscriber), "demo/k/x", any),
            only(&[0, 2])
        );
        assert_eq!(
            set_of(&table, publisher, "demo/k/*", only(&[3])),
            only(&[3]),
            "a stated set wins"
        );
        assert_eq!(set_of(&table, None, "demo/k/*", any), any);
        assert_eq!(set_of(&table, Some(Kind::Querier), "demo/k/*", any), any);
        assert_eq!(set_of(&table, publisher, "demo/k/y", any), any);
        assert_eq!(
            set_of(&LinkSets::EMPTY, publisher, "demo/k/*", any),
            any,
            "no table"
        );
    }

    /// The open takes a table whose sets the key set's entities name under the policy on, and a
    /// config that states neither; it refuses a table or a named set under the policy off, a
    /// number past the table, and a table with no key set. Turned red by an open that judges no
    /// number (`highest_named`), reads no table's count, or takes a table no entity can name.
    #[test]
    fn the_open_refuses_a_set_it_could_not_give() {
        let lent = [slots(1 << 1), slots(0b101)];
        let mut state = ConfigState::default();
        assert!(!refused_at_open(&state, false), "CONTROL: nothing stated");
        state.key_set = Some(overlapping_entities());
        assert!(refused_at_open(&state, true), "set 2 named and no table");
        state.link_sets = LinkSets::Lent {
            sets: lent.as_ptr(),
            count: 1,
        };
        assert!(refused_at_open(&state, true), "set 2 past a table of one");
        state.link_sets = LinkSets::Lent {
            sets: lent.as_ptr(),
            count: 2,
        };
        assert!(!refused_at_open(&state, true), "every number in the table");
        assert!(refused_at_open(&state, false), "the policy off");
        state.key_set = None;
        assert!(refused_at_open(&state, true), "a table and no key set");
    }

    /// The group the documents of the named sets' tests listen on: the session's first group.
    #[cfg(feature = "named-link-sets")]
    const KEYED_GROUP: &str = "udp/239.10.0.1:7450#iface=lo";

    /// A config made by `z_config_default`, stated through the doors and dropped at the end.
    #[cfg(feature = "named-link-sets")]
    struct Owned(crate::abi::z_owned_config_t);

    #[cfg(feature = "named-link-sets")]
    impl Owned {
        fn new() -> Self {
            let mut owned = crate::abi::z_owned_config_t::null_value();
            // SAFETY: `owned` is a live local.
            assert_eq!(unsafe { crate::config::z_config_default(&mut owned) }, Z_OK);
            Self(owned)
        }

        fn loaned(&mut self) -> *mut z_loaned_config_t {
            // SAFETY: the owned config is live.
            unsafe { crate::config::z_config_loan_mut(&mut self.0) }
        }

        fn document(&mut self, text: &str) -> ZResult {
            let text = alloc::ffi::CString::new(text).expect("no NUL");
            // SAFETY: a live config and a live string.
            unsafe {
                crate::config_policy::zext_config_apply_document(self.loaned(), text.as_ptr())
            }
        }

        fn state(&self) -> &ConfigState {
            // SAFETY: the owned config is live and holds a `ConfigState`.
            unsafe { &*(self.0.handle as *const ConfigState) }
        }
    }

    #[cfg(feature = "named-link-sets")]
    impl Drop for Owned {
        fn drop(&mut self) {
            // SAFETY: the owned config is live or already null.
            unsafe { crate::config::z_config_drop(crate::config::z_config_move(&mut self.0)) }
        }
    }

    /// A set of the document names group rows by their ids beside its slots, and the open reads
    /// each id as the slot of its row's group, in the order the session joins them: the group the
    /// listen key names, the rows of `zext/groups`, then the door's. Two sets that name one row
    /// both reach its group, and a set of slots and rows reaches their union. Turned red by an id
    /// read as another row's place (`session_groups::slot_of_id`), a set that drops its slots for
    /// its rows (`StatedSet::at_open`), or the key's group left out of the count.
    #[cfg(feature = "named-link-sets")]
    #[test]
    fn a_named_set_reaches_the_groups_of_the_rows_it_names() {
        use crate::session_groups::zext_config_group;
        let text = r#"{ mode: "peer",
            listen: { endpoints: ["udp/239.10.0.1:7450#iface=lo"] },
            zext: {
              groups: [
                { id: "cell", endpoint: "udp/239.10.0.3:7452#iface=lo" },
                { id: "site", endpoint: "udp/239.10.0.5:7454#iface=lo" },
              ],
              "link-sets": [
                { name: "near", groups: ["cell", "site"] },
                { name: "far", groups: ["site"], links: [0, 1] },
                { links: [2] },
                { groups: ["edge"] },
              ] } }"#;
        let mut config = Owned::new();
        assert_eq!(config.document(text), Z_OK);
        // SAFETY: a live config and two live strings; no options.
        let added = unsafe {
            zext_config_group(
                config.loaned(),
                c"edge".as_ptr(),
                c"udp/239.10.0.6:7455#iface=lo".as_ptr(),
                core::ptr::null(),
            )
        };
        assert_eq!(added, Z_OK);
        let set = |slots: &[u8]| Some(only(slots));
        let group = |at: usize| {
            wz_session_core::link_restriction::LinkSlot::group(at)
                .expect("a group of the build")
                .get()
        };
        // The key's group is the first group's slot, then cell, site and the door's edge.
        let table = LinkSets::of_config(config.state(), Some(KEYED_GROUP)).expect("room");
        assert_eq!(table.set(1), set(&[group(1), group(2)]), "two rows");
        assert_eq!(table.set(2), set(&[0, 1, group(2)]), "slots and a row");
        assert_eq!(table.set(3), set(&[2]), "slots alone");
        assert_eq!(
            table.set(4),
            set(&[group(3)]),
            "a row the door added after the document's"
        );
        let table = LinkSets::of_config(config.state(), None).expect("room");
        assert_eq!(
            table.set(1),
            set(&[group(0), group(1)]),
            "with no group of the key's, the rows' groups start at the first group slot"
        );
    }

    /// The refusals of a named set: two sets of one name, a name or an id outside the rule of a
    /// link's name, an id twice in a set, a list that is no list and a set that names nothing
    /// refuse the document, the config keeping what it held. The CONTROL is two sets of two names.
    /// Turned red by a reader that lets a name twice through (`read_link_sets`) or judges no id.
    #[cfg(feature = "named-link-sets")]
    #[test]
    fn a_named_set_is_refused_a_name_twice_and_an_id_outside_the_rule() {
        use crate::result::Z_ERR_CONFIG_INVALID_VALUE;
        let mut config = Owned::new();
        let two = r#"{ zext: { "link-sets": [ { name: "a", links: [0] }, { name: "b", links: [1] } ] } }"#;
        assert_eq!(config.document(two), Z_OK, "CONTROL: two names");
        let held = config.state().policies.document_link_sets().to_vec();
        assert_eq!(held.len(), 2);
        for refused in [
            r#"{ zext: { "link-sets": [ { name: "a", links: [0] }, { name: "a", links: [1] } ] } }"#,
            r#"{ zext: { "link-sets": [ { name: "1a", links: [0] } ] } }"#,
            r#"{ zext: { "link-sets": [ { groups: ["a b"] } ] } }"#,
            r#"{ zext: { "link-sets": [ { groups: ["a", "a"] } ] } }"#,
            r#"{ zext: { "link-sets": [ { groups: "a" } ] } }"#,
            r#"{ zext: { "link-sets": [ { name: "a", groups: [] } ] } }"#,
            r#"{ zext: { "link-sets": [ { name: "a" } ] } }"#,
        ] {
            assert_eq!(
                config.document(refused),
                Z_ERR_CONFIG_INVALID_VALUE,
                "{refused}"
            );
            assert_eq!(
                config.state().policies.document_link_sets(),
                &held[..],
                "a refused document keeps the sets: {refused}"
            );
        }
    }

    /// An id no row of the session has is left by the reader to the open, which refuses it with
    /// the sets' refusal once it has composed the rows; the CONTROL is the same config whose set
    /// names the row it has, which the open reads on. Turned red by an open that reads an unknown
    /// id as no group (`names_a_row_not_joined`), or reads the sets before the rows are composed.
    #[cfg(feature = "named-link-sets")]
    #[test]
    fn the_open_refuses_a_named_set_whose_row_the_session_has_not() {
        use crate::session::OpenRefused;
        use wz_session_core::key_catalogue::{EntityKind as Kind, EntityRow, KeyId};
        static ENTITIES: [EntityRow; 1] =
            [EntityRow::new(Kind::Publisher, KeyId::new(0)).on_link_set(1)];
        static MEMBERS: [EntityId; 1] = [EntityId::new(0)];
        let entities = wz_session_core::key_catalogue::KeyCatalogue::try_new(
            "demo/k",
            &[6],
            &[0, 1, 1, 1, 1, 1],
            &MEMBERS,
            &ENTITIES,
        )
        .expect("a key set");
        for (id, refused) in [("cell", false), ("gone", true)] {
            let mut config = Owned::new();
            for (policy, value) in [(c"entity-link-restriction", c"on"), (c"key-set", c"closed")] {
                // SAFETY: a live config and two live strings.
                let stated = unsafe {
                    crate::config_policy::zext_config_set_policy(
                        config.loaned(),
                        policy.as_ptr(),
                        value.as_ptr(),
                    )
                };
                assert_eq!(stated, Z_OK, "{policy:?}");
            }
            let text = alloc::format!(
                r#"{{ mode: "peer",
                    listen: {{ endpoints: ["{KEYED_GROUP}"] }},
                    zext: {{
                      groups: [ {{ id: "cell", endpoint: "udp/239.10.0.3:7452#iface=lo" }} ],
                      "link-sets": [ {{ groups: ["{id}"] }} ] }} }}"#
            );
            assert_eq!(
                config.document(&text),
                Z_OK,
                "{id}: the reader leaves ids to the open"
            );
            // SAFETY: the owned config is live and holds a `ConfigState`, borrowed here alone.
            unsafe { (*(config.0.handle as *mut ConfigState)).key_set = Some(entities) };
            assert_eq!(
                names_a_row_not_joined(config.state(), Some(KEYED_GROUP)),
                refused,
                "{id}"
            );
            let mut stated = crate::config_limits::Stated::OPENING;
            let open = crate::session::open_config(config.state());
            let mut endpoints = crate::session::ReadEndpoints::unread();
            let read =
                crate::session::read_open(config.state(), &open, &mut endpoints, stated.at())
                    .map(|_| ());
            if refused {
                assert_eq!(read, Err(OpenRefused::LinkSets), "{id}");
            } else {
                assert_eq!(read, Ok(()), "CONTROL {id}");
            }
        }
    }

    /// Sessions of the cooperative engine opened from a config that holds a closed key set whose
    /// entities name sets of a table, read back by the doors of `link-set-reads`.
    #[cfg(all(
        feature = "peer",
        feature = "config-policy",
        feature = "config-limits",
        feature = "link-set-reads",
        feature = "app-transport",
        feature = "session-step",
        feature = "config-drive",
        feature = "multi-thread",
        feature = "connectivity",
        feature = "time-base"
    ))]
    pub(crate) mod sessions {
        use alloc::boxed::Box;
        use alloc::string::String;
        use alloc::vec::Vec;
        use core::ffi::CStr;
        use core::sync::atomic::{AtomicUsize, Ordering};

        use super::*;
        use crate::config_policy::zext_config_set_policy;
        use crate::entity_kind::{
            zext_entity_kind_t, ZEXT_ENTITY_LIVELINESS_TOKEN, ZEXT_ENTITY_PUBLISHER,
            ZEXT_ENTITY_QUERIER, ZEXT_ENTITY_QUERYABLE, ZEXT_ENTITY_SUBSCRIBER,
        };
        use crate::key_set::{zext_config_set_key_set, zext_key_set_entity_t, zext_key_set_t};
        use crate::link_reads::{
            zext_entity_links_t, zext_liveliness_token_get_link_set, zext_publisher_get_link_set,
            zext_querier_get_link_set, zext_queryable_get_link_set, zext_subscriber_get_link_set,
        };
        use crate::link_sets::tests::sessions::{count_sample, key, open, state, World};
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
            z_bytes_copy_from_str, z_bytes_move, z_closure_query, z_closure_query_move,
            z_closure_sample, z_closure_sample_move, z_declare_publisher, z_declare_querier,
            z_declare_queryable, z_declare_subscriber, z_loaned_config_t, z_owned_bytes_t,
            z_owned_closure_query_t, z_owned_closure_sample_t, z_owned_publisher_t,
            z_owned_querier_t, z_owned_queryable_t, z_owned_subscriber_t, z_publisher_drop,
            z_publisher_loan, z_publisher_move, z_publisher_put, z_querier_drop, z_querier_loan,
            z_querier_move, z_queryable_drop, z_queryable_loan, z_queryable_move, z_session_loan,
            z_subscriber_drop, z_subscriber_loan, z_subscriber_move, Z_CONFIG_LISTEN_KEY,
        };
        use wz_session_core::keyexpr_match::keyexpr_intersects;

        /// An entity a test's key set declares: its kind, the number of its set and its key.
        pub(crate) type Entity<'a> = (zext_entity_kind_t, u16, &'a str);

        /// A closed key set declaring `entities`, each a kind, the number of its set and its key,
        /// laid out as a program lays it out: the keys sorted by their bytes, the rows by kind and
        /// then key, and each key's selection of each kind the rows whose key intersects it.
        /// Leaked, as a session reads it for as long as it stands.
        fn key_set_of(entities: &[Entity<'_>]) -> &'static zext_key_set_t {
            let mut keys: Vec<&str> = entities.iter().map(|(_, _, key)| *key).collect();
            keys.sort_unstable_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
            keys.dedup();
            let place = |key: &str| {
                let at = keys.iter().position(|held| *held == key).expect("a key");
                u32::try_from(at).expect("a place")
            };
            let mut rows: Vec<zext_key_set_entity_t> = entities
                .iter()
                .map(|&(kind, link_set, key)| zext_key_set_entity_t {
                    kind,
                    reserved: 0,
                    link_set,
                    key: place(key),
                })
                .collect();
            rows.sort_unstable_by_key(|row| (row.kind, row.key));
            let mut offsets = Vec::from([0u32]);
            let mut members = Vec::new();
            for key in &keys {
                for kind in ZEXT_ENTITY_PUBLISHER..=ZEXT_ENTITY_LIVELINESS_TOKEN {
                    for (at, row) in rows.iter().enumerate() {
                        if row.kind == kind && keyexpr_intersects(keys[row.key as usize], key) {
                            members.push(u32::try_from(at).expect("a row"));
                        }
                    }
                    offsets.push(u32::try_from(members.len()).expect("a count"));
                }
            }
            let mut end = 0;
            let ends: Vec<u32> = keys
                .iter()
                .map(|key| {
                    end += key.len();
                    u32::try_from(end).expect("an end")
                })
                .collect();
            let text: &'static str = String::from_iter(keys.iter().copied()).leak();
            let (ends, offsets, members) = (ends.leak(), offsets.leak(), members.leak());
            let rows = rows.leak();
            Box::leak(Box::new(zext_key_set_t {
                struct_size: core::mem::size_of::<zext_key_set_t>(),
                text: text.as_ptr().cast(),
                text_len: text.len(),
                ends: ends.as_ptr(),
                key_count: ends.len(),
                offsets: offsets.as_ptr(),
                offset_count: offsets.len(),
                members: members.as_ptr(),
                member_count: members.len(),
                entities: rows.as_ptr(),
                entity_count: rows.len(),
            }))
        }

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
        /// `entity-link-restriction` `value`, a closed key set of `entities` where there are
        /// any, handed `sets`, and then what `more` states.
        ///
        /// # Safety
        /// `sets` outlives every session opened from the config.
        pub(crate) unsafe fn configure_with(
            world: &World,
            value: &'static CStr,
            entities: &[Entity<'_>],
            sets: &[zext_link_set_t],
            more: impl FnOnce(*mut z_loaned_config_t) + Send + 'static,
        ) {
            // An address, as the closure crosses to the world's thread and the set holds pointers.
            let key_set =
                (!entities.is_empty()).then(|| core::ptr::from_ref(key_set_of(entities)) as usize);
            let (at, len) = (sets.as_ptr() as usize, sets.len());
            world.configure_next_open(move |config| {
                // SAFETY: the config of the world's next open, loaned mutably; the key set leaked
                // and the sets the caller lends.
                unsafe {
                    state_sets(
                        config,
                        value,
                        key_set.map(|at| at as *const zext_key_set_t),
                        (at as *const zext_link_set_t, len),
                    );
                }
                more(config);
            });
        }

        /// State in `config` the session tests' config, its `entity-link-restriction` `value`, the
        /// closed key set `key_set` where there is one, and the sets at the address and of the
        /// count `sets` names.
        ///
        /// # Safety
        /// `config` is a loaned config of this library, held mutably; `key_set` and `sets` outlive
        /// every session opened from it.
        unsafe fn state_sets(
            config: *mut z_loaned_config_t,
            value: &CStr,
            key_set: Option<*const zext_key_set_t>,
            (sets, len): (*const zext_link_set_t, usize),
        ) {
            state(config, value);
            if let Some(key_set) = key_set {
                assert_eq!(
                    zext_config_set_policy(config, c"key-set".as_ptr(), c"closed".as_ptr()),
                    Z_OK,
                    "the test build's domain of key-set holds closed"
                );
                assert_eq!(zext_config_set_key_set(config, key_set), Z_OK);
            }
            assert_eq!(zext_config_set_link_sets(config, sets, len), Z_OK);
        }

        /// An entity declared as its session is opened takes the set its own row of the closed key
        /// set names, as one declared into the open session does: of two publishers of one open, the
        /// one whose row names set 1 is limited to it and the one whose row names none to nothing.
        /// The session is left prepared, so no link is asked for. The CONTROL is the pair declared
        /// after the open. Turned red by an open whose declarations read no row
        /// (`crate::door::declare_prepared`).
        #[cfg(feature = "open-declared")]
        #[test]
        fn an_entity_declared_with_the_open_takes_the_set_its_row_names() {
            use crate::abi::z_owned_config_t;
            use crate::open_declared::tests::publisher;
            use crate::open_declared::{zext_open, zext_open_options_t, ZEXT_OPEN_START_LATER};
            use crate::{
                z_close, z_config_default, z_config_loan_mut, z_config_move, z_owned_session_t,
                z_session_drop, z_session_loan_mut, z_session_move, zp_config_insert,
                Z_CONFIG_CONNECT_KEY,
            };
            static SETS: [zext_link_set_t; 1] = [zext_link_set_t { slots: 1 << 1 }];
            let entities = [
                (ZEXT_ENTITY_PUBLISHER, 1, "demo/opened/a"),
                (ZEXT_ENTITY_PUBLISHER, 0, "demo/opened/b"),
            ];
            let keys = [key("demo/opened/a"), key("demo/opened/b")];
            let read = |held: &z_owned_publisher_t| {
                // SAFETY: a publisher this test declared and did not drop.
                read_set(|at| unsafe { zext_publisher_get_link_set(z_publisher_loan(held), at) })
            };
            // SAFETY: every pointer is to a live value of this frame, the key set leaked and the sets
            // static; each owned block starts null and is dropped once below.
            unsafe {
                let mut config: z_owned_config_t = core::mem::zeroed();
                assert_eq!(z_config_default(&mut config), Z_OK);
                let stated = z_config_loan_mut(&mut config);
                assert_eq!(
                    zp_config_insert(stated, Z_CONFIG_CONNECT_KEY, c"tcp/127.0.0.1:7447".as_ptr()),
                    Z_OK
                );
                let sets = (SETS.as_ptr(), SETS.len());
                state_sets(stated, c"on", Some(key_set_of(&entities)), sets);

                let mut with_open: [z_owned_publisher_t; 2] = core::mem::zeroed();
                let [first, second] = &mut with_open;
                let mut declarations = [publisher(&keys[0], first), publisher(&keys[1], second)];
                let ext = zext_open_options_t {
                    struct_size: core::mem::size_of::<zext_open_options_t>(),
                    declarations: declarations.as_mut_ptr(),
                    count: declarations.len(),
                    start: ZEXT_OPEN_START_LATER,
                    reserved: [0; core::mem::size_of::<usize>() - 1],
                };
                let mut session: z_owned_session_t = core::mem::zeroed();
                assert_eq!(
                    zext_open(
                        &mut session,
                        z_config_move(&mut config),
                        core::ptr::null(),
                        &ext,
                    ),
                    Z_OK
                );
                let mut after: [z_owned_publisher_t; 2] = core::mem::zeroed();
                for (made, on) in after.iter_mut().zip(&keys) {
                    let zs = z_session_loan(&session);
                    assert_eq!(z_declare_publisher(zs, made, on, core::ptr::null()), Z_OK);
                }
                let expected = [(true, SETS[0].slots), (false, 0)];
                assert_eq!(
                    after.each_ref().map(read),
                    expected,
                    "CONTROL: after the open"
                );
                assert_eq!(with_open.each_ref().map(read), expected, "with the open");
                for made in with_open.iter_mut().chain(&mut after) {
                    z_publisher_drop(z_publisher_move(made));
                }
                assert_eq!(
                    z_close(z_session_loan_mut(&mut session), core::ptr::null()),
                    Z_OK
                );
                z_session_drop(z_session_move(&mut session));
            }
        }

        /// Two publishers whose keys overlap are two entities: the key set puts the one on the
        /// pattern on set 1, a port's slot, which names no link of the dialler, and the one on a key
        /// the pattern includes on none, so that one's puts go on every link and reach the
        /// listener. The CONTROL is the set the pattern's publisher reads back. Turned red by a set
        /// chosen by key, which hands the concrete key's publisher the pattern's set and sends its
        /// puts on no link, or by a declaration that reads no row (`LinkSets::entity_set`).
        #[test]
        fn a_publisher_on_a_key_a_patterns_row_includes_keeps_every_link() {
            static SETS: [zext_link_set_t; 1] = [zext_link_set_t {
                slots: 1 << wz_session_core::link_restriction::LISTENER_SLOTS.start,
            }];
            let world = World::new();
            // SAFETY: every pointer is to a live value of this frame, the sets outliving the
            // sessions; each owned block starts null and is dropped once below.
            unsafe {
                let listener = open(&world, Z_CONFIG_LISTEN_KEY, c"off");
                let entities = [
                    (ZEXT_ENTITY_PUBLISHER, 1, "demo/split/*"),
                    (ZEXT_ENTITY_PUBLISHER, 0, "demo/split/x"),
                ];
                configure_with(&world, c"on", &entities, &SETS, |_| ());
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
                    (true, SETS[0].slots),
                    "CONTROL: the pattern's set"
                );
                assert_eq!(read(&on_key), (false, 0), "the concrete key's: every link");
                z_publisher_drop(z_publisher_move(&mut on_key));
                z_publisher_drop(z_publisher_move(&mut on_pattern));
                z_subscriber_drop(z_subscriber_move(&mut subscriber));
                world.end([dialler, listener]);
            }
        }

        /// Each kind of entity of the key set declared by its upstream call takes the set its row
        /// names, an entity whose row names none keeps none, a liveliness subscriber, which no row
        /// of a key set declares, keeps none, a zext door handed NULL options takes its row's set
        /// and one handed a set keeps its own. Turned red by a door whose prologue does not read the
        /// row (`declare_entity`, `door_entity`, `crate::session::declaration_prologue`), one that
        /// asks the row of another kind (`EntityFacts::gated_kind`), or a querier door whose NULL
        /// set writes over the row's.
        #[test]
        fn an_entity_declared_with_no_set_takes_the_set_its_row_names() {
            static SETS: [zext_link_set_t; 2] = [
                zext_link_set_t { slots: 1 << 1 },
                zext_link_set_t { slots: 1 },
            ];
            let entities = [
                (ZEXT_ENTITY_PUBLISHER, 1, "demo/table/a"),
                (ZEXT_ENTITY_PUBLISHER, 0, "demo/table/b"),
                (ZEXT_ENTITY_SUBSCRIBER, 1, "demo/table/a"),
                (ZEXT_ENTITY_SUBSCRIBER, 0, "demo/table/b"),
                (ZEXT_ENTITY_QUERYABLE, 1, "demo/table/a"),
                (ZEXT_ENTITY_QUERIER, 1, "demo/table/a"),
                (ZEXT_ENTITY_QUERIER, 2, "demo/table/b"),
                (ZEXT_ENTITY_LIVELINESS_TOKEN, 2, "demo/table/b"),
            ];
            // SAFETY: every pointer is to a live value of this frame, the sets outliving the
            // session; each owned block starts null and is dropped once below.
            unsafe {
                let world = World::new();
                configure_with(&world, c"on", &entities, &SETS, |_| ());
                let session = world.listening();
                let zs = z_session_loan(&*session);
                let a = key("demo/table/a");
                let b = key("demo/table/b");
                for (on, expected) in [(&a, (true, 1 << 1)), (&b, (false, 0))] {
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
                assert_eq!(read, (false, 0), "a liveliness subscriber");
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

                for (on, expected) in [(&a, (true, 1 << 1)), (&b, (false, 0))] {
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

        /// An entity of each kind that states every link (`ZEXT_LINK_RULE_EVERY_LINK`) keeps none of
        /// the set its row of the closed key set names; the CONTROL is the entity its door hands
        /// options that state nothing, which takes the row's set. A subscriber on every link hears a
        /// node behind a link that comes up after its declaration and that the row's set does not
        /// name; the subscriber that takes the row's set, the CONTROL, hears it not. Turned red by an
        /// `EntityLinks::with_set` that reads no rule.
        #[cfg(feature = "entity-link-rules")]
        #[test]
        fn an_entity_that_states_every_link_keeps_no_set_of_its_row() {
            use crate::link_sets::{
                zext_declare_queryable, zext_liveliness_declare_token,
                zext_liveliness_token_options_t, zext_queryable_options_t,
            };
            use crate::publication::{zext_declare_publisher, zext_publisher_options_t};
            use crate::{z_put, Z_CONFIG_CONNECT_KEY};
            use wz_session_core::link_restriction::LinkRule;

            // The first connect row's slot: no link of a session that listens alone.
            static SETS: [zext_link_set_t; 1] = [zext_link_set_t { slots: 1 }];
            const KEY: &str = "demo/every";
            let entities = [
                (ZEXT_ENTITY_PUBLISHER, 1, KEY),
                (ZEXT_ENTITY_SUBSCRIBER, 1, KEY),
                (ZEXT_ENTITY_QUERYABLE, 1, KEY),
                (ZEXT_ENTITY_QUERIER, 1, KEY),
                (ZEXT_ENTITY_LIVELINESS_TOKEN, 1, KEY),
            ];
            // SAFETY: every pointer is to a live value of this frame, the sets outliving the
            // sessions; each owned block starts null and is dropped once below.
            unsafe {
                let world = World::new();
                configure_with(&world, c"on", &entities, &SETS, |_| ());
                let session = world.listening();
                let zs = z_session_loan(&*session);
                let on = key(KEY);
                for (link_rule, expected) in [
                    (LinkRule::EVERY_LINK, (false, 0)),
                    (0, (true, SETS[0].slots)),
                ] {
                    let mut publisher: z_owned_publisher_t = core::mem::zeroed();
                    assert_eq!(
                        zext_declare_publisher(
                            zs,
                            &mut publisher,
                            &on,
                            core::ptr::null(),
                            &zext_publisher_options_t {
                                link_rule,
                                ..zext_publisher_options_t::default()
                            },
                        ),
                        Z_OK
                    );
                    let read = read_set(|at| {
                        zext_publisher_get_link_set(z_publisher_loan(&publisher), at)
                    });
                    assert_eq!(read, expected, "a publisher, rule {link_rule}");
                    z_publisher_drop(z_publisher_move(&mut publisher));

                    let mut closure: z_owned_closure_query_t = core::mem::zeroed();
                    assert_eq!(
                        z_closure_query(&mut closure, None, None, core::ptr::null_mut()),
                        Z_OK
                    );
                    let mut queryable: z_owned_queryable_t = core::mem::zeroed();
                    assert_eq!(
                        zext_declare_queryable(
                            zs,
                            &mut queryable,
                            &on,
                            z_closure_query_move(&mut closure),
                            core::ptr::null(),
                            &zext_queryable_options_t {
                                link_rule,
                                ..zext_queryable_options_t::default()
                            },
                        ),
                        Z_OK
                    );
                    let read = read_set(|at| {
                        zext_queryable_get_link_set(z_queryable_loan(&queryable), at)
                    });
                    assert_eq!(read, expected, "a queryable, rule {link_rule}");
                    z_queryable_drop(z_queryable_move(&mut queryable));

                    let mut querier: z_owned_querier_t = core::mem::zeroed();
                    assert_eq!(
                        zext_declare_querier(
                            zs,
                            &mut querier,
                            &on,
                            core::ptr::null_mut(),
                            &zext_querier_options_t {
                                link_rule,
                                ..zext_querier_options_t::default()
                            },
                        ),
                        Z_OK
                    );
                    let read =
                        read_set(|at| zext_querier_get_link_set(z_querier_loan(&querier), at));
                    assert_eq!(read, expected, "a querier, rule {link_rule}");
                    z_querier_drop(z_querier_move(&mut querier));

                    let mut token: z_owned_liveliness_token_t = core::mem::zeroed();
                    assert_eq!(
                        zext_liveliness_declare_token(
                            zs,
                            &mut token,
                            &on,
                            core::ptr::null(),
                            &zext_liveliness_token_options_t {
                                link_rule,
                                ..zext_liveliness_token_options_t::default()
                            },
                        ),
                        Z_OK
                    );
                    let read = read_set(|at| {
                        zext_liveliness_token_get_link_set(z_liveliness_token_loan(&token), at)
                    });
                    assert_eq!(read, expected, "a token, rule {link_rule}");
                    assert_eq!(
                        z_liveliness_undeclare_token(z_liveliness_token_move(&mut token)),
                        Z_OK
                    );
                }

                let heard = [AtomicUsize::new(0), AtomicUsize::new(0)];
                let mut subscribers: [z_owned_subscriber_t; 2] = core::mem::zeroed();
                for ((subscriber, heard), link_rule) in subscribers
                    .iter_mut()
                    .zip(&heard)
                    .zip([0, LinkRule::EVERY_LINK])
                {
                    let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
                    assert_eq!(
                        z_closure_sample(
                            &mut closure,
                            Some(count_sample),
                            None,
                            core::ptr::from_ref(heard).cast_mut().cast(),
                        ),
                        Z_OK
                    );
                    assert_eq!(
                        zext_declare_subscriber(
                            zs,
                            subscriber,
                            &on,
                            z_closure_sample_move(&mut closure),
                            core::ptr::null(),
                            &zext_subscriber_options_t {
                                link_rule,
                                ..zext_subscriber_options_t::default()
                            },
                        ),
                        Z_OK
                    );
                }
                let read = |subscriber: &z_owned_subscriber_t| {
                    read_set(|at| zext_subscriber_get_link_set(z_subscriber_loan(subscriber), at))
                };
                assert_eq!(
                    subscribers.each_ref().map(read),
                    [(true, SETS[0].slots), (false, 0)]
                );
                let dialler = open(&world, Z_CONFIG_CONNECT_KEY, c"off");
                world.turns_until(
                    "the subscriber on every link to hear the later link",
                    || {
                        let mut payload: z_owned_bytes_t = core::mem::zeroed();
                        assert_eq!(z_bytes_copy_from_str(&mut payload, c"x".as_ptr()), Z_OK);
                        let _ = z_put(
                            z_session_loan(&*dialler),
                            &on,
                            z_bytes_move(&mut payload),
                            core::ptr::null(),
                        );
                        heard[1].load(Ordering::SeqCst) > 0
                    },
                );
                assert_eq!(
                    heard[0].load(Ordering::SeqCst),
                    0,
                    "CONTROL: the subscriber on the row's set"
                );
                for subscriber in &mut subscribers {
                    z_subscriber_drop(z_subscriber_move(subscriber));
                }
                world.end([dialler, session]);
            }
        }

        /// The sets of a config's document are numbered as sets the program lends are, sets the
        /// program lends replace them, and with the policy off the document's sets are refused
        /// by the open as lent ones are. Turned red by an open that keeps only the lent sets
        /// (`LinkSets::of_config`) or counts only them (`LinkSets::count_stated_by`).
        #[cfg(feature = "config-document")]
        #[test]
        fn a_documents_sets_are_numbered_unless_the_program_lends_sets() {
            use crate::config_policy::zext_config_apply_document;
            static LENT: [zext_link_set_t; 1] = [zext_link_set_t { slots: 1 }];
            let document = c"{ zext: { \"link-sets\": [ { links: [1] } ] } }";
            let entities = [(ZEXT_ENTITY_PUBLISHER, 1, "demo/doc/a")];
            // SAFETY: every pointer is to a live value of this frame, the sets outliving the
            // sessions; each owned block starts null and is dropped once below.
            unsafe {
                for (sets, expected) in [(&LENT[..0], (true, 1 << 1)), (&LENT[..], (true, 1))] {
                    let world = World::new();
                    configure_with(&world, c"on", &entities, sets, move |config| {
                        // Within this block: the config of the world's next open, loaned mutably.
                        let applied = zext_config_apply_document(config, document.as_ptr());
                        assert_eq!(applied, Z_OK);
                    });
                    let session = world.listening();
                    let zs = z_session_loan(&*session);
                    let on = key("demo/doc/a");
                    let mut publisher: z_owned_publisher_t = core::mem::zeroed();
                    assert_eq!(
                        z_declare_publisher(zs, &mut publisher, &on, core::ptr::null()),
                        Z_OK
                    );
                    let read = read_set(|at| {
                        zext_publisher_get_link_set(z_publisher_loan(&publisher), at)
                    });
                    assert_eq!(read, expected, "with {} lent set(s)", sets.len());
                    z_publisher_drop(z_publisher_move(&mut publisher));
                    world.end([session]);
                }
                let world = World::new();
                configure_with(&world, c"off", &entities, &[], move |config| {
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

        /// The open refuses with `Z_ERR_CONFIG_INVALID_VALUE` a config whose sets it could not
        /// give: a table under the policy off, an entity that names a set past the table, and a
        /// table with no key set. The CONTROL is the same key set and table under the policy on,
        /// which opens, and a config that states neither under the policy off. Turned red by an
        /// open that reads no table or no number (`refused_at_open`).
        #[test]
        fn an_open_whose_sets_it_could_not_give_is_refused() {
            static SETS: [zext_link_set_t; 1] = [zext_link_set_t { slots: 1 }];
            let named = [(ZEXT_ENTITY_PUBLISHER, 1, "demo/refused/a")];
            let past = [(ZEXT_ENTITY_PUBLISHER, 2, "demo/refused/a")];
            let refused: [(&CStr, &[Entity<'_>], &str); 3] = [
                (c"off", &named, "a table under the policy off"),
                (c"on", &past, "a number past the table"),
                (c"on", &[], "a table and no key set"),
            ];
            // SAFETY: as above.
            unsafe {
                for (value, entities, case) in refused {
                    let world = World::new();
                    configure_with(&world, value, entities, &SETS, |_| ());
                    assert_eq!(
                        world.try_listening().err(),
                        Some(Z_ERR_CONFIG_INVALID_VALUE),
                        "{case}"
                    );
                    world.end([]);
                }
                let world = World::new();
                configure_with(&world, c"on", &named, &SETS, |_| ());
                let session = world
                    .try_listening()
                    .expect("CONTROL: every number in the table");
                world.end([session]);
                let world = World::new();
                configure_with(&world, c"off", &[], &[], |_| ());
                let session = world.try_listening().expect("CONTROL: nothing stated");
                world.end([session]);
            }
        }
    }
}
