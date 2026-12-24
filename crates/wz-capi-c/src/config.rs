// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The zenoh-c config surface `z_put.c` drives: default, from-file, and the
//! json5 key insert.
//!
//! ## What a config is here
//!
//! zenoh-c's `z_owned_config_t` is an INLINE struct the C side stack-allocates
//! — by far the largest of them, and its size is a pure function of upstream's
//! `Config`, so it moves whenever that type does (1.5.0 -> 1.10.0 moved it).
//! The number lives once, in [`crate::abi`]. wz stores a handle to a
//! `ConfigState` in its leading
//! pointer slot and zero-pads the rest — the C side never reads inside, it only
//! hands the struct back through `z_loan_mut` / `z_move`.
//!
//! ## The json5 values this slice understands, and the ones it refuses
//!
//! `zc_config_insert_json5` takes a json5 VALUE, and upstream's `parse_args.h`
//! passes exactly three shapes: a quoted string (`"client"`), a list of quoted
//! strings (`["tcp/127.0.0.1:7447"]`), and the bare literal `false`. This slice
//! parses those three and REFUSES anything else with
//! [`Z_EPARSE`] rather than storing it unparsed.
//!
//! Refusing is the load-bearing half. A config engine that silently accepted a
//! nested object would let a program believe it had configured something wz never
//! read — which is the failure mode that makes a "drop-in" claim hollow. A full
//! json5 engine is a later slice; what it must not do in the meantime is pretend.

use std::ffi::{c_char, CStr};

use crate::abi::{z_loaned_config_t, z_moved_config_t, z_owned_config_t, Handle};
use crate::config_defaults::{
    default_at, document_writes, give_way, turn_of, writes, DefaultAt, TURNS,
};
use crate::ffi::guarded;
use crate::result::{
    ZResult, Z_EGENERIC, Z_EINVAL, Z_EIO, Z_ENULL, Z_EPARSE, Z_EUNAVAILABLE, Z_OK,
};
use wz_open_plan::configured_zid::ConfiguredZid;
use wz_open_plan::secret_text::{SecretText, WipedDocument};
use wz_session_core::bounded::{heap_text_copy, insert_heap_row, push_heap_row, CapacityFull};
use wz_session_core::json5::Json5Value;
use wz_session_core::policy_document::EXT_MEMBER;
use wz_session_core::text_out::{HeapText, TextOut};

/// `id` — the session zid. NOT in `zenoh_constants.h`'s `Z_CONFIG_*` list (it is
/// a plain json5 field of zenoh's own config schema), which is why it is spelled
/// out here rather than cited to a `#define` that does not exist.
pub(crate) const SESSION_ZID_KEY: &str = "id";

/// `scouting/multicast/address`, the scouting group (`Z_CONFIG_MULTICAST_IPV4_ADDRESS_KEY`,
/// `zenoh_constants.h:30`).
const SCOUTING_ADDRESS_KEY: &str = "scouting/multicast/address";

/// How a stored value was SPELLED in the json5 the caller wrote.
///
/// The key/value store behind an owned config: THE DOCUMENT, held as its LEAF
/// SET.
///
/// # One representation, because two of them answered differently
///
/// R2304 (open-debt item 642) settled the shape. Upstream holds a TREE and its
/// path keys are queries over it, so `insert("connect", "{\"endpoints\":[…]}")`
/// and `insert("connect/endpoints", "[…]")` build the same config and
/// `get("connect/endpoints")` answers both — measured on `libzenohc.so` 1.10.0.
/// This store kept a flat map of whatever key it was HANDED, so the two
/// spellings produced different states: the object went in as one opaque entry
/// at `connect` and nothing answered the leaf beneath it. That is not a missing
/// convenience. `session.rs`'s open path reads `connect/endpoints`, so a program
/// upstream configures correctly opened a wz session with NO endpoints and
/// connected nowhere, silently.
///
/// Leaves are the fixed point of both doors: `zc_config_insert_json5`
/// decomposes an object into them, `zc_config_from_str` walks a document into
/// them, and `render_nested` puts them back. There is no second representation
/// for the two to disagree about.
///
/// # The value type is the READER's, not a second parser's
///
/// It holds `Json5Value` — what `wz_session_core::json5::parse` produces —
/// rather than a hand-rolled `StoredValue`. R2303 left this crate with TWO
/// json5 value readers, and the hand-rolled one was LAXER: it accepted
/// `{enabled: bare}`, which is not json5, and the door then emitted a document
/// wz's own reader refused (`Z_EPARSE`, measured through the C ABI, where
/// upstream refuses the same insert at the door). One reader cannot disagree
/// with itself.
///
/// # The `zext` member is held whole
///
/// A document's [`EXT_MEMBER`] is not a set of zenoh keys: it is wz's own document, which the open
/// resolves whole (`wz_session_core::policy_document::resolve_document`), and a leaf set cannot
/// hold everything that resolution judges. JSON5 keeps a member stated twice, and the resolution
/// refuses a policy or a member stated twice in it; a map of leaves keeps the later one and the
/// refusal is gone, so the same text would open here and be refused by every other reader of it.
/// The member is therefore kept as the values it was stated with, one per top-level `zext` member
/// in the order stated, and a key below it (`zext/profile`, `zext/policies/<id>`,
/// `zext/limits/<id>`) is a path into that tree ([`Self::insert`]).
///
/// # Held in memory the heap is asked for
///
/// Every key, value and member is placed by asking the heap for its room
/// (`push_heap_row`, `Json5Value::try_clone`), so a full heap refuses the
/// statement with the store as it was, and a door answers `Z_EINVAL`, where a
/// growth that ends the program would end the caller's. zenoh's keys are a
/// sequence kept in key order, found by a binary search: the order a map of
/// them kept, so a document renders as it did, with no map whose teardown
/// reaches a panic.
#[derive(Debug, Default)]
pub(crate) struct ConfigState {
    entries: Vec<(String, Json5Value)>,
    ext: Vec<Json5Value>,
    /// The time base the program supplies (`wz_capi_c_config_time_base`), which the session
    /// opened from this config times its deadlines by in place of the system's clock. Not a key
    /// of the document: the program's object, held by reference.
    #[cfg(feature = "time-base")]
    pub(crate) time_base: Option<wz_node_time::time_base::TimeBaseHold>,
    /// The transport the program supplies (`wz_capi_c_config_transport`), which the session
    /// opened from this config opens its links over in place of the system's sockets. Not a key of
    /// the document: the program's object, held by reference.
    #[cfg(feature = "app-transport")]
    pub(crate) transport: Option<crate::app_transport::HeldTransport>,
    /// How the session opened from this config is driven (`wz_capi_c_config_drive`). Not a key
    /// of the document: zenoh's has none.
    #[cfg(feature = "config-drive")]
    pub(crate) drive: crate::drive_mode::Drive,
}

/// Why the store did not take a statement. Nothing is stored either way.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum InsertRefused {
    /// An insert below the [`EXT_MEMBER`] whose path runs through a value that is not an object:
    /// a tree has no place for it, and the value in the way is the caller's own statement, which
    /// an insert does not discard.
    ThroughAValue,
    /// The heap had no room for what the store would hold.
    NoRoom,
}

impl From<CapacityFull<()>> for InsertRefused {
    fn from(_: CapacityFull<()>) -> Self {
        InsertRefused::NoRoom
    }
}

/// The path of `key` below the document's [`EXT_MEMBER`], its segments split at `/`: `Some(None)`
/// for the member itself, `None` when `key` is not a path of that member.
fn below_ext_member(key: &str) -> Option<Option<&str>> {
    let rest = key.strip_prefix(EXT_MEMBER)?;
    if rest.is_empty() {
        return Some(None);
    }
    Some(Some(rest.strip_prefix('/')?))
}

/// The path from `key` to `stored`, a key below it; `None` where it is not.
pub(crate) fn path_below<'a>(stored: &'a str, key: &str) -> Option<&'a str> {
    stored.strip_prefix(key)?.strip_prefix('/')
}

/// Whether `stored` is a key below `key`, the two joined by `/`.
pub(crate) fn is_below(stored: &str, key: &str) -> bool {
    path_below(stored, key).is_some()
}

/// A copy of `values` on the heap of its own, or the refusal of the heap.
fn try_clone_all(values: &[Json5Value]) -> Result<Vec<Json5Value>, CapacityFull<()>> {
    let mut copy = Vec::new();
    copy.try_reserve_exact(values.len())
        .map_err(|_| CapacityFull(()))?;
    for value in values {
        push_heap_row(&mut copy, value.try_clone()?).map_err(|_| CapacityFull(()))?;
    }
    Ok(copy)
}

/// Whether `value` has a leaf whose path below it, its keys joined with `/` as
/// `Json5Value::leaf_entries` joins them, is `path`, and `refused` holds of that leaf. The paths
/// are compared as they are walked, so nothing is allocated to ask.
fn any_leaf_at(value: &Json5Value, path: &str, refused: &impl Fn(&Json5Value) -> bool) -> bool {
    let Json5Value::Object(members) = value else {
        return false;
    };
    let branch = |at: &Json5Value| matches!(at, Json5Value::Object(below) if !below.is_empty());
    members
        .iter()
        .any(|(key, below)| match path.strip_prefix(key.as_str()) {
            Some("") => !branch(below) && refused(below),
            Some(rest) => rest
                .strip_prefix('/')
                .is_some_and(|rest| branch(below) && any_leaf_at(below, rest, refused)),
            None => false,
        })
}

/// Store `value` at `path` in the object `at`, its segments split at `/`, replacing what that
/// path held: at the last segment every member of that key gives way to the one statement, as an
/// insert of a zenoh key replaces its subtree. A step through `null`, zenoh's spelling of a
/// member left unset, makes an object there. A step through any other value that is not an
/// object refuses the insert ([`InsertRefused::ThroughAValue`]), as a heap with no room for a
/// new member refuses it ([`InsertRefused::NoRoom`]); `at` may then hold part of the path, and
/// the caller drops it.
pub(crate) fn set_below(
    at: &mut Json5Value,
    path: &str,
    value: Json5Value,
) -> Result<(), InsertRefused> {
    if matches!(at, Json5Value::Null) {
        *at = Json5Value::Object(Vec::new());
    }
    let Json5Value::Object(members) = at else {
        return Err(InsertRefused::ThroughAValue);
    };
    let (head, deeper) = first_segment(path);
    let Some(deeper) = deeper else {
        match members.iter().position(|(key, _)| key == head) {
            Some(first) => {
                if let Some((_, held)) = members.get_mut(first) {
                    *held = value;
                }
                let mut index = 0;
                members.retain(|(key, _)| {
                    let keep = index == first || key != head;
                    index += 1;
                    keep
                });
            }
            None => {
                let head = heap_text_copy(head).ok_or(InsertRefused::NoRoom)?;
                push_heap_row(members, (head, value)).map_err(|_| InsertRefused::NoRoom)?;
            }
        }
        return Ok(());
    };
    // A member stated twice on the way is left as stated, for the open to refuse: the step is
    // through the later one, which is the one a reader of the member takes.
    let index = match members.iter().rposition(|(key, _)| key == head) {
        Some(index) => index,
        None => {
            let head = heap_text_copy(head).ok_or(InsertRefused::NoRoom)?;
            push_heap_row(members, (head, Json5Value::Object(Vec::new())))
                .map_err(|_| InsertRefused::NoRoom)?;
            members.len().saturating_sub(1)
        }
    };
    match members.get_mut(index) {
        Some((_, below)) => set_below(below, deeper, value),
        None => Err(InsertRefused::NoRoom),
    }
}

/// A value can be a private key, a pre-shared key or a password, so each is overwritten before its
/// memory is given back.
impl Drop for ConfigState {
    fn drop(&mut self) {
        let values = self.entries.iter_mut().map(|(_, value)| value);
        values.chain(&mut self.ext).for_each(Json5Value::wipe);
    }
}

impl ConfigState {
    /// Store one json5 VALUE at `key`, decomposing an object into the leaves it
    /// states and REPLACING whatever stood at or beneath that key.
    ///
    /// Replacing rather than merging is upstream's own semantics, measured:
    /// `insert("scouting", "{\"delay\":99}")` then
    /// `insert("scouting", "{\"timeout\":77}")` leaves `delay` back at `null`.
    /// A merge here would make wz remember an instruction upstream forgot.
    ///
    /// The store of zenoh's keys; the doors store through [`Self::insert`], which takes a path
    /// of the [`EXT_MEMBER`] to the member's tree instead.
    ///
    /// Each leaf is copied and the store's room for all of them taken before
    /// anything is replaced, so a heap with no room refuses the statement with
    /// the store as it was.
    pub(crate) fn try_insert_value(
        &mut self,
        key: &str,
        mut value: Json5Value,
    ) -> Result<(), CapacityFull<()>> {
        let mut leaves = Vec::new();
        if matches!(&value, Json5Value::Object(entries) if !entries.is_empty()) {
            value.try_for_each_leaf::<CapacityFull<()>>(key, |path, leaf| {
                let path = heap_text_copy(path).ok_or(CapacityFull(()))?;
                push_heap_row(&mut leaves, (path, leaf.try_clone()?)).map_err(|_| CapacityFull(()))
            })?;
            value.wipe();
        } else {
            let key = heap_text_copy(key).ok_or(CapacityFull(()))?;
            push_heap_row(&mut leaves, (key, value)).map_err(|_| CapacityFull(()))?;
        }
        self.entries
            .try_reserve(leaves.len())
            .map_err(|_| CapacityFull(()))?;
        self.entries.retain_mut(|(stored, value)| {
            let stays = stored != key && !is_below(stored, key);
            if !stays {
                value.wipe();
            }
            stays
        });
        for (path, leaf) in leaves {
            self.put(path, leaf)?;
        }
        Ok(())
    }

    /// [`Self::try_insert_value`] for a statement the heap has room for, as a test states one.
    #[cfg(test)]
    pub(crate) fn insert_value(&mut self, key: &str, value: Json5Value) {
        self.try_insert_value(key, value)
            .expect("the heap has room for the statement");
    }

    /// Where `key` stands among zenoh's keys, or where it would be placed.
    fn find(&self, key: &str) -> Result<usize, usize> {
        self.entries
            .binary_search_by(|(stored, _)| stored.as_str().cmp(key))
    }

    /// Store `value` at exactly `key` among zenoh's keys, in its place in key order, replacing
    /// what stood there.
    fn put(&mut self, key: String, value: Json5Value) -> Result<(), CapacityFull<()>> {
        match self.find(&key) {
            Ok(at) => {
                if let Some((_, held)) = self.entries.get_mut(at) {
                    held.wipe();
                    *held = value;
                }
                Ok(())
            }
            Err(at) => {
                insert_heap_row(&mut self.entries, at, (key, value)).map_err(|_| CapacityFull(()))
            }
        }
    }

    /// Store one json5 VALUE at `key`, as every door does: a path of the [`EXT_MEMBER`] into the
    /// member's tree, any other key into the leaves of zenoh's keys
    /// ([`Self::try_insert_value`]). Either replaces what stood at `key`, as upstream's insert does.
    /// Refused, storing nothing, when `key` runs below the member through a value that is not an
    /// object.
    fn insert(&mut self, key: &str, value: Json5Value) -> Result<(), InsertRefused> {
        match below_ext_member(key) {
            Some(below) => self.insert_ext(below, value),
            None => self
                .try_insert_value(key, value)
                .map_err(InsertRefused::from),
        }
    }

    /// Store `value` at `below` in the [`EXT_MEMBER`]: the member itself, every top-level `zext`
    /// member giving way to the one statement, or a path into the member a reader of it takes,
    /// the last one stated, made when there is none.
    fn insert_ext(&mut self, below: Option<&str>, value: Json5Value) -> Result<(), InsertRefused> {
        let Some(path) = below else {
            let mut members = Vec::new();
            push_heap_row(&mut members, value).map_err(|_| InsertRefused::NoRoom)?;
            self.ext = members;
            return Ok(());
        };
        // Edited on a copy, so a refused insert leaves the member as it was.
        let mut members = try_clone_all(&self.ext)?;
        if members.is_empty() {
            push_heap_row(&mut members, Json5Value::Object(Vec::new()))
                .map_err(|_| InsertRefused::NoRoom)?;
        }
        let Some(last) = members.last_mut() else {
            return Err(InsertRefused::NoRoom);
        };
        set_below(last, path, value)?;
        self.ext = members;
        Ok(())
    }

    /// The value at `below` in the [`EXT_MEMBER`] a reader of it takes, the last one stated, as
    /// `Json5Value::get` takes the later of a member stated twice; `None` when nothing is there.
    fn ext_value(&self, below: Option<&str>) -> Option<&Json5Value> {
        let member = self.ext.last()?;
        let Some(path) = below else {
            return Some(member);
        };
        // Segment by segment through `first_segment`, which finds the `/` as a byte.
        let mut at = member;
        let mut rest = Some(path);
        while let Some(path) = rest {
            let (step, deeper) = first_segment(path);
            let Json5Value::Object(members) = at else {
                return None;
            };
            at = members
                .iter()
                .rev()
                .find(|(key, _)| key == step)
                .map(|(_, value)| value)?;
            rest = deeper;
        }
        Some(at)
    }

    /// Whether storing `value` at `key` would put a value into a key whose own
    /// type refuses it, so that the insert must be refused and nothing stored.
    ///
    /// Upstream's config is TYPED: a value is deserialised into the field it is
    /// for at the moment it is inserted, so a value the field cannot hold never
    /// reaches a session. Two keys are checked here. Measured on `libzenohc.so`
    /// 1.10.1 for the session `id`: it is a `ZenohId`, and the insert
    /// refuses an empty string, `0`, a leading `0`, uppercase, a non-hex digit,
    /// more than sixteen bytes and a value that is neither a string nor `null`,
    /// while accepting an odd number of digits and a leading `+`. A `null` is
    /// accepted because it is how zenoh spells an id never given (measured on the
    /// same library: both doors answer `Z_OK`). What is refused is exactly what
    /// [`ConfiguredZid::from_zenoh_text`] refuses, so the two are one rule. And
    /// `scouting/multicast/address`, a socket address
    /// (`commons/zenoh-config/src/lib.rs` @ `address: Option<SocketAddr>,`): a
    /// value that is not one, a zenoh-pico locator or a group with no port among
    /// them, is refused, and `null` is the address never given.
    ///
    /// The question is asked of the LEAVES the insert would write, by
    /// [`Self::try_insert_value`]'s own decomposition, so `insert("id", "\"01\"")` and
    /// an object with an `id` in it are refused alike. It is a free-standing
    /// question and not a change to `try_insert_value`, which the reader's defaults
    /// and this module's tests call with values of their own.
    fn refuses(key: &str, value: &Json5Value) -> bool {
        let names_an_id_zenoh_refuses = |leaf: &Json5Value| match leaf {
            // `null` is how zenoh's own config spells an id it was never
            // given -- its default document opens `{"id":null,...}` -- and
            // both doors take it, so it names no identity to refuse. The
            // reader reads it the same way: a null is the absence of an
            // instruction, not one.
            Json5Value::Null => false,
            Json5Value::String(text) => ConfiguredZid::from_zenoh_text(text).is_none(),
            _ => true,
        };
        let names_no_socket_address = |leaf: &Json5Value| match leaf {
            Json5Value::Null => false,
            Json5Value::String(text) => text.parse::<std::net::SocketAddr>().is_err(),
            _ => true,
        };
        // Both refusals capture nothing, so the table holds plain function pointers.
        type LeafRefusal = fn(&Json5Value) -> bool;
        let typed: [(&str, LeafRefusal); 2] = [
            (SESSION_ZID_KEY, names_an_id_zenoh_refuses),
            (SCOUTING_ADDRESS_KEY, names_no_socket_address),
        ];
        typed.iter().any(|(path, refused)| {
            if matches!(value, Json5Value::Object(entries) if !entries.is_empty()) {
                // A leaf is asked of only where `key`'s leaves would reach the typed path.
                path_below(path, key).is_some_and(|below| any_leaf_at(value, below, refused))
            } else {
                *path == key && refused(value)
            }
        })
    }

    /// The value at `key` as compact json5 text the insert path takes back, or `None` when the key
    /// names nothing.
    ///
    /// Upstream holds a config as a tree that begins as its defaults, and a get walks it: a key
    /// never stated answers its default, a key above others answers the subtree with every member
    /// of it, and what the program stated stands in its place in that tree. This store holds what
    /// was stated alone, so the tree at `key` is made here, the stated leaves placed in the
    /// default ([`default_at`]).
    ///
    /// A stated key upstream's config has no member for is answered all the same, by what was
    /// stated at it or below it. A subtree two stated keys cannot both stand in is `None`, not a
    /// partial answer: half of it would be a value the caller could insert again and lose the rest.
    ///
    /// `Err` when the heap has no room for the tree or its text, which is not an absent key.
    fn render(&self, key: &str) -> Result<Option<String>, CapacityFull<()>> {
        if let Some(below) = below_ext_member(key) {
            return self
                .ext_value(below)
                .map(Json5Value::try_to_json5_text)
                .transpose();
        }
        let (default, mut found) = match default_at(key)? {
            DefaultAt::Held(value) => (value, true),
            DefaultAt::BelowAValue => return Ok(None),
            DefaultAt::Unnamed => (Json5Value::Object(Vec::new()), false),
        };
        // The stated values are copied into it, and one can be a credential.
        let mut tree = WipedDocument(default);
        let stated = || {
            self.entries
                .iter()
                .filter(|(stored, _)| stored == key || is_below(stored, key))
                .filter(|(stored, _)| writes(key, stored))
        };
        let in_turn = |turn| stated().filter(move |(stored, _)| turn_of(stored) == turn);
        // Before any is placed: what a statement finds in its way is then another statement.
        for (stored, _) in stated() {
            give_way(&mut tree.0, key, stored);
        }
        for (stored, value) in TURNS.flat_map(in_turn) {
            found = true;
            let below = path_below(stored, key);
            let held = below.map_or(Some(&tree.0), |below| tree.get(below));
            // An object stated with no member leaves each member of it at its default.
            let states_none = matches!(value, Json5Value::Object(members) if members.is_empty());
            if states_none && matches!(held, Some(Json5Value::Object(_))) {
                continue;
            }
            let value = value.try_clone()?;
            let Some(below) = below else {
                tree.0 = value;
                continue;
            };
            match set_below(&mut tree.0, below, value) {
                Ok(()) => {}
                Err(InsertRefused::ThroughAValue) => return Ok(None),
                Err(InsertRefused::NoRoom) => return Err(CapacityFull(())),
            }
        }
        if !found {
            return Ok(None);
        }
        tree.try_to_json5_text().map(Some)
    }

    /// Render every entry as the NESTED json5 document — the ONE document this
    /// store emits — or name the pair of keys that cannot both be nested.
    ///
    /// R2303 (open-debt item 636) made it the only one. A `render_all` stood
    /// beside it emitting the flat key map, on the belief that the flat
    /// spelling was what upstream's `zc_config_to_string` answers with; upstream
    /// was then MEASURED and emits nested, so the flat renderer answered a
    /// question no door of either implementation asks. Two emitters for one
    /// document is a place for the two to disagree, and they had.
    ///
    /// The nesting is load-bearing rather than cosmetic, and R2300 measured why
    /// before writing it. `ConfigState` stores upstream's FLAT key spelling
    /// (`"listen/endpoints"`, the `Z_CONFIG_LISTEN_KEY` a C caller inserts),
    /// while `ZenohNodeConfig::from_json5` reads values through
    /// `Json5Value::get`, which SPLITS the path on `/` and walks nested
    /// objects. Handed a FLAT document the reader would ACCEPT it —
    /// `leaf_paths` joins segments with the same `/`, so `wz_accepts` matches
    /// the flat key against the honoured table and raises nothing — and then
    /// find NONE of the values, silently returning a config carrying every
    /// zenoh default. Green, and meaning nothing: the exact shape the doors
    /// this feeds exist to refuse. The test named for that loss still asserts
    /// it, over a document it builds itself.
    ///
    /// A CONFLICT is refused rather than resolved. Two stored keys where one is
    /// a prefix of the other (`"mode"` and `"mode/router"`) cannot both be
    /// nested — one place would have to be an object and a scalar at once — and
    /// picking a winner would drop a value the caller stated. The pair is named
    /// instead, because a config engine that silently discards an instruction
    /// is the failure this module's own header calls hollow.
    ///
    /// A heap with no room for the document is [`NestRefused::NoRoom`], which no
    /// conflict is.
    ///
    /// The members upstream writes in no document are left out ([`document_writes`]).
    pub(crate) fn render_nested(&self) -> Result<String, NestRefused> {
        let root = self.nested(document_writes)?;
        let mut out = HeapText::new();
        root.write(&mut out, 1);
        out.finish().map_err(|_| NestRefused::NoRoom)
    }

    /// [`Self::render_nested`] for this library's own reader: the document states every
    /// member the config does, its credentials among them, so it lies in one block, made its
    /// size first, and is overwritten once it is read.
    pub(crate) fn read_nested(&self) -> Result<SecretText, NestRefused> {
        let root = self.nested(|_| true)?;
        let mut size = TextSize(0);
        root.write(&mut size, 1);
        let mut out = HeapText::with_room(size.0);
        root.write(&mut out, 1);
        out.finish()
            .map(SecretText::new)
            .map_err(|_| NestRefused::NoRoom)
    }

    /// The tree of the stored keys that `states` takes.
    fn nested(&self, states: fn(&str) -> bool) -> Result<NestNode<'_>, NestRefused> {
        let mut root = NestNode::default();
        for (key, value) in self.entries.iter().filter(|(key, _)| states(key)) {
            root.insert(key, value, key)?;
        }
        // Each top-level `zext` member as it was stated, so the document read back, here or by any
        // other reader of it, resolves as the stated one does.
        root.insert_repeated(EXT_MEMBER, &self.ext)?;
        Ok(root)
    }

    /// An independent copy — the config is a plain value, so this is a clone — or the refusal
    /// of the heap, which had no room for it.
    pub(crate) fn try_deep_copy(&self) -> Result<Self, CapacityFull<()>> {
        let mut entries = Vec::new();
        entries
            .try_reserve_exact(self.entries.len())
            .map_err(|_| CapacityFull(()))?;
        for (key, value) in &self.entries {
            let key = heap_text_copy(key).ok_or(CapacityFull(()))?;
            push_heap_row(&mut entries, (key, value.try_clone()?)).map_err(|_| CapacityFull(()))?;
        }
        Ok(Self {
            entries,
            ext: try_clone_all(&self.ext)?,
            // A copy names the same time base, and holds it too.
            #[cfg(feature = "time-base")]
            time_base: self.time_base.clone(),
            // A copy names the same transport, and holds it too.
            #[cfg(feature = "app-transport")]
            transport: self.transport.clone(),
            #[cfg(feature = "config-drive")]
            drive: self.drive,
        })
    }

    /// The leaf stored at exactly `key` among zenoh's keys: a key above leaves, an object
    /// stated whole, has none, and the [`EXT_MEMBER`]'s paths are not among them.
    pub(crate) fn value(&self, key: &str) -> Option<&Json5Value> {
        let at = self.find(key).ok()?;
        self.entries.get(at).map(|(_, value)| value)
    }
}

/// How many bytes a document is written in, none of them kept.
struct TextSize(usize);

impl core::fmt::Write for TextSize {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        self.0 = self.0.saturating_add(s.len());
        Ok(())
    }
}

impl TextOut for TextSize {}

/// Two stored keys that cannot both be nested, because one's path runs THROUGH
/// the other's leaf.
///
/// Carries both spellings rather than only the second: a caller told
/// `"mode/router"` conflicts has to go looking for what it conflicts WITH,
/// and the answer is already in hand at the moment of refusal.
#[derive(Debug)]
pub(crate) struct NestConflict {
    /// The key already stored at the place the second one needs.
    pub(crate) held: String,
    /// The key that could not be placed.
    pub(crate) wanted: String,
}

/// Why a stored config could not be nested into a document.
#[derive(Debug)]
pub(crate) enum NestRefused {
    /// Two stored keys cannot both be nested.
    Conflict(NestConflict),
    /// The heap had no room for the document, or for the names of a conflict.
    NoRoom,
}

impl NestRefused {
    /// The conflict of `wanted` with `held`, followed by `/…` when what stands in the way is a key
    /// below `held`: both names copied to the heap, or no room when it has none for them.
    fn conflict(held: &str, below: bool, wanted: &str) -> Self {
        let mut text = HeapText::new();
        text.push_str(held);
        if below {
            text.push_str("/…");
        }
        match (text.finish(), heap_text_copy(wanted)) {
            (Ok(held), Some(wanted)) => NestRefused::Conflict(NestConflict { held, wanted }),
            _ => NestRefused::NoRoom,
        }
    }
}

impl core::fmt::Display for NestRefused {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            NestRefused::Conflict(conflict) => conflict.fmt(f),
            NestRefused::NoRoom => f.write_str("no room on the heap for the document"),
        }
    }
}

impl core::fmt::Display for NestConflict {
    /// Names BOTH keys, because a refusal that named only the loser would send
    /// the caller looking for the other half of a collision this type is
    /// already holding.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "config key `{}` cannot be nested: `{}` already occupies that path",
            self.wanted, self.held
        )
    }
}

/// One node of the nested document [`ConfigState::render_nested`] builds.
///
/// A branch keeps its children in key order, as a sorted sequence the heap is
/// asked to grow, so the emitted document is a pure function of the entries —
/// two states holding the same keys render byte-identically whatever order they
/// were inserted in, which is what lets a caller diff two configs at all.
enum NestNode<'a> {
    /// A stored value, rendered by its own `to_json5_text` like any other.
    Leaf(&'a Json5Value),
    /// Values each written as a member of its own under the one key, in order: the top-level
    /// `zext` members as stated, a member stated twice included.
    Repeated(&'a [Json5Value]),
    /// Named children, in key order, each name once.
    Branch(Vec<(&'a str, NestNode<'a>)>),
}

impl Default for NestNode<'_> {
    fn default() -> Self {
        NestNode::Branch(Vec::new())
    }
}

/// Where the child `name` stands among `children`, or where it would be placed.
fn child_at(children: &[(&str, NestNode<'_>)], name: &str) -> Result<usize, usize> {
    children.binary_search_by(|(held, _)| (*held).cmp(name))
}

/// Place `node` as the child `name` at `at`, where [`child_at`] found its place.
fn place<'a>(
    children: &mut Vec<(&'a str, NestNode<'a>)>,
    at: usize,
    name: &'a str,
    node: NestNode<'a>,
) -> Result<(), NestRefused> {
    insert_heap_row(children, at, (name, node)).map_err(|_| NestRefused::NoRoom)
}

/// Two spaces for each of `depth` levels.
fn push_pad<W: TextOut + ?Sized>(out: &mut W, depth: usize) {
    for _ in 0..depth {
        out.push_str("  ");
    }
}

/// The first segment of `path` and what follows its `/`, where one does. The `/` is found as a
/// byte, and an ASCII byte is a char boundary on both sides, so neither half is cut inside a char.
pub(crate) fn first_segment(path: &str) -> (&str, Option<&str>) {
    let Some(slash) = path.bytes().position(|byte| byte == b'/') else {
        return (path, None);
    };
    match (path.get(..slash), path.get(slash + 1..)) {
        (Some(head), Some(rest)) => (head, Some(rest)),
        _ => (path, None),
    }
}

impl<'a> NestNode<'a> {
    /// Place `values` at `path`, its segments split at `/`, or name the key already sitting in the
    /// way.
    ///
    /// Both directions of the collision are caught, and they are NOT the same
    /// event: walking INTO a leaf means the shorter key was stored first
    /// (`"mode"` then `"mode/router"`), while finding a leaf's place already
    /// occupied by a branch means the longer one was (`"mode/router"` then
    /// `"mode"`). A check written for only the first would pass the second
    /// silently, which is why the leaf arm below refuses rather than
    /// overwrites.
    fn insert(
        &mut self,
        path: &'a str,
        value: &'a Json5Value,
        key: &str,
    ) -> Result<(), NestRefused> {
        let NestNode::Branch(children) = self else {
            // Unreachable through `render_nested`, whose root is a branch and
            // which only ever recurses through the branch arm below. Stated as
            // a refusal rather than an `unreachable!` because this type is
            // reachable from a future caller, and a panic in a config renderer
            // crosses the C boundary as an abort.
            return Err(NestRefused::conflict("<a value>", false, key));
        };
        let (head, rest) = first_segment(path);
        let Some(rest) = rest else {
            // Tested BEFORE inserting. Replacing first and reporting afterwards
            // would leave the tree holding the loser of a collision this
            // function is refusing to adjudicate — harmless only for as long as
            // every caller drops the tree on `Err`, which is a promise the type
            // cannot make.
            return match child_at(children, head) {
                // A branch already stands here (a branch holds each name once,
                // so it is never a second leaf), which means a LONGER key
                // claimed this place first.
                Ok(_) => Err(NestRefused::conflict(key, true, key)),
                Err(at) => place(children, at, head, NestNode::Leaf(value)),
            };
        };
        let at = match child_at(children, head) {
            Ok(at) => at,
            Err(at) => {
                place(children, at, head, NestNode::default())?;
                at
            }
        };
        match children.get_mut(at) {
            Some((_, child @ NestNode::Branch(_))) => child.insert(rest, value, key),
            _ => Err(NestRefused::conflict(head, false, key)),
        }
    }

    /// Place `values` under `name`, each written as a member of its own, or name the key already
    /// in the way. Nothing is placed for no value.
    fn insert_repeated(
        &mut self,
        name: &'a str,
        values: &'a [Json5Value],
    ) -> Result<(), NestRefused> {
        if values.is_empty() {
            return Ok(());
        }
        let NestNode::Branch(children) = self else {
            // Unreachable through `render_nested`, whose root is a branch; a refusal for the
            // reason `insert` gives.
            return Err(NestRefused::conflict("<a value>", false, name));
        };
        match child_at(children, name) {
            Ok(_) => Err(NestRefused::conflict(name, false, name)),
            Err(at) => place(children, at, name, NestNode::Repeated(values)),
        }
    }

    /// Write this node at `depth`: two spaces per level and a newline per member, the document
    /// `zc_config_to_string` writes, which a human diffs against the reference config.
    fn write<W: TextOut + ?Sized>(&self, out: &mut W, depth: usize) {
        match self {
            NestNode::Leaf(value) => value.write_json5_text(out),
            // Without the key it is repeated under, the value a reader takes: the last.
            NestNode::Repeated(values) => {
                if let Some(value) = values.last() {
                    value.write_json5_text(out);
                }
            }
            NestNode::Branch(children) => {
                if children.is_empty() {
                    out.push_str("{}");
                    return;
                }
                out.push_str("{\n");
                let mut written = false;
                let mut open_member = |out: &mut W, name: &str| {
                    if written {
                        out.push_str(",\n");
                    }
                    written = true;
                    push_pad(out, depth);
                    out.push('"');
                    out.push_str(name);
                    out.push_str("\": ");
                };
                for (name, child) in children {
                    match child {
                        NestNode::Repeated(values) => {
                            for value in values.iter() {
                                open_member(out, name);
                                value.write_json5_text(out);
                            }
                        }
                        _ => {
                            open_member(out, name);
                            child.write(out, depth.saturating_add(1));
                        }
                    }
                }
                out.push('\n');
                push_pad(out, depth.saturating_sub(1));
                out.push('}');
            }
        }
    }
}

/// Parse one json5 VALUE, or the door's refusal of it.
///
/// R2304 (open-debt item 642) made this ONE LINE over the workspace's reader.
/// What stood here was a hand-rolled half-parser — a brace-balance scan, an
/// `unquote`, a comma split — and it was LAXER than the reader the document
/// doors use: it stored `{enabled: bare}`, which no json5 grammar admits, and
/// `zc_config_to_string` then emitted a document `zc_config_from_str` refused.
/// Measured through the C ABI at the real schema key `timestamping`, where
/// upstream refuses that same insert AT THE DOOR (`Z_EGENERIC`) and wz returned
/// `Z_OK` then `Z_EPARSE` on its own output.
///
/// One reader cannot disagree with itself, and the deleted code is the whole of
/// the disagreement: 155 lines of `parse_json5_value`, `render_stored`,
/// `bracket`, `delimiters_balance`, `unquote`, plus the `StoredValue` /
/// `Spelling` pair they existed to fill.
///
/// `Err` holds the code a door answers: `Z_EINVAL` when the heap had no room for the value,
/// which is no fault of its text, and `Z_EPARSE` for text that is not json5.
fn read_json5_value(raw: &str) -> Result<Json5Value, ZResult> {
    wz_session_core::json5::parse(raw).map_err(
        |why| {
            if why.is_no_room() {
                Z_EINVAL
            } else {
                Z_EPARSE
            }
        },
    )
}

/// The code a door answers for a statement the store did not take: `Z_EGENERIC`, upstream's
/// answer for a value its typed config refuses, for a path through a value, and `Z_EINVAL` when
/// the heap had no room for it.
fn insert_refusal_code(why: InsertRefused) -> ZResult {
    match why {
        InsertRefused::ThroughAValue => Z_EGENERIC,
        InsertRefused::NoRoom => Z_EINVAL,
    }
}

/// Install a fresh [`ConfigState`] into `out`, returning its handle slot. A config is this ABI's
/// first object: the first one opens the process's instruments (`event-ring`, `clock-source`).
fn install(out: *mut z_owned_config_t, state: ConfigState) -> Handle {
    // The instruments' memory follows the host rule (the system's pages, not the program's heap).
    // A refusal leaves them unopened, which their doors answer by name, and the next config
    // asks again; open already, by this ABI or the pico one, they are used as they are.
    #[cfg(all(
        any(feature = "event-ring", feature = "clock-source"),
        any(unix, windows)
    ))]
    let _ = wz_node_time::instruments::open_on_host_pages();
    let handle = Box::into_raw(Box::new(state)) as Handle;
    // SAFETY: the caller checked `out` for null before calling.
    unsafe { *out = z_owned_config_t::from_handle(handle) };
    handle
}

/// Borrow the state behind a loaned config.
///
/// # Safety
/// `cfg` must be null or a valid loaned config whose handle slot holds a live
/// `Box::into_raw::<ConfigState>` pointer.
pub(crate) unsafe fn config_state<'a>(cfg: *mut z_loaned_config_t) -> Option<&'a mut ConfigState> {
    if cfg.is_null() {
        return None;
    }
    // SAFETY: the caller's contract.
    let handle = unsafe { (*cfg).handle };
    if handle.is_null() {
        return None;
    }
    // SAFETY: as above — a live `Box<ConfigState>` leaked as a raw pointer.
    Some(unsafe { &mut *(handle as *mut ConfigState) })
}

/// Construct the default configuration (zenoh-c `z_config_default`).
///
/// # Safety
/// `this_` must be a valid, writable `z_owned_config_t`.
#[no_mangle]
pub unsafe extern "C" fn z_config_default(this_: *mut z_owned_config_t) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return Z_ENULL;
        }
        install(this_, ConfigState::default());
        Z_OK
    })
}

/// Read a configuration from a json5 FILE (zenoh-c `zc_config_from_file`).
///
/// This slice reads the file so a missing or unreadable path is reported as
/// [`Z_EIO`] exactly as upstream would, and hands the text to `install_parsed`
/// — the one document reader every door here shares. (A CODE SPAN, not a link:
/// this item is public and that one is not, which the doc-link budget lane
/// counts as a broken link. The budget is not the thing to move.)
///
/// R2303 (open-debt item 636) made that true. This function used to carry its
/// OWN copy of the line scanner `install_parsed` held, so the two doors could
/// drift and did: this is the door a `zenohd -c` config file arrives at, and
/// every such file is NESTED, which the scanner refused.
///
/// # Safety
/// `this_` must be valid and writable; `path` must be a NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn zc_config_from_file(
    this_: *mut z_owned_config_t,
    path: *const c_char,
) -> ZResult {
    guarded(|| {
        if this_.is_null() || path.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract — NUL-terminated, valid for the call.
        let Ok(path) = (unsafe { CStr::from_ptr(path) }).to_str() else {
            return Z_EPARSE;
        };
        // SAFETY: `this_` is valid, as checked above and by the caller's contract.
        unsafe { install_file(this_, path) }
    })
}

/// Read the json5 document at `path` and install it in `this_`, or leave the gravestone: a
/// path that does not read, or text that is not UTF-8, is [`Z_EIO`] as upstream's read reports
/// it, and a heap with no room for the text is [`Z_EINVAL`].
///
/// # Safety
/// `this_` must be valid and writable.
unsafe fn install_file(this_: *mut z_owned_config_t, path: &str) -> ZResult {
    // The out-param is left in its gravestone state so a caller that ignores
    // the code cannot open a session on a config that was never read.
    // SAFETY: the caller's contract.
    unsafe { *this_ = z_owned_config_t::null_value() };
    let text = match read_file_text(path) {
        Ok(text) => text,
        Err(code) => return code,
    };
    // SAFETY: `this_` is valid and in the gravestone state `install_parsed` requires.
    unsafe { install_parsed(this_, text.expose()) }
}

/// The text of the file at `path`, read through the platform's file door, so a heap with no room
/// for the path's copy or for the text refuses the read ([`Z_EINVAL`]) where `std::fs` would end
/// the program. The file may state a key or a password, so its text is overwritten once it is read.
fn read_file_text(path: &str) -> Result<SecretText, ZResult> {
    use wz_platform::file::{read, ReadRefused};
    let text = read(path, usize::MAX).map_err(|refused| match refused {
        ReadRefused::NoMemory => Z_EINVAL,
        ReadRefused::Unreadable | ReadRefused::PastBound => Z_EIO,
    })?;
    String::from_utf8(text)
        .map(SecretText::new)
        .map_err(|refused| {
            wz_host_sync::wipe(&mut refused.into_bytes());
            Z_EIO
        })
}

/// Insert a json5 value at `key` (zenoh-c `zc_config_insert_json5`).
///
/// # Safety
/// `this_` must be a valid loaned config; `key` and `value` must be
/// NUL-terminated strings.
#[no_mangle]
pub unsafe extern "C" fn zc_config_insert_json5(
    this_: *mut z_loaned_config_t,
    key: *const c_char,
    value: *const c_char,
) -> ZResult {
    guarded(|| {
        if this_.is_null() || key.is_null() || value.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract for all three pointers.
        let (Ok(key), Ok(value)) = (
            unsafe { CStr::from_ptr(key) }.to_str(),
            unsafe { CStr::from_ptr(value) }.to_str(),
        ) else {
            return Z_EPARSE;
        };
        let Some(state) = (unsafe { config_state(this_) }) else {
            return Z_ENULL;
        };
        let mut parsed = match read_json5_value(value) {
            Ok(parsed) => parsed,
            Err(code) => return code,
        };
        // Refused BEFORE anything is stored, with the code upstream answers
        // (`Z_EGENERIC`, measured): a config that took the value and refused it
        // later, at the open, would be the two-step failure upstream's typed
        // insert does not have.
        if ConfigState::refuses(key, &parsed) {
            parsed.wipe();
            return Z_EGENERIC;
        }
        // A path below the `zext` member through a value that is not an object is refused at the
        // door with the same code, nothing stored. A statement the member can hold is judged at
        // the open, which fails with `Z_EINVAL` when the resolution refuses it.
        match state.insert(key, parsed) {
            Ok(()) => Z_OK,
            Err(why) => insert_refusal_code(why),
        }
    })
}

/// Borrow a config mutably (zenoh-c `z_config_loan_mut`).
///
/// # Safety
/// `this_` must be null or a valid owned config.
#[no_mangle]
pub unsafe extern "C" fn z_config_loan_mut(this_: *mut z_owned_config_t) -> *mut z_loaned_config_t {
    this_ as *mut z_loaned_config_t
}

/// Borrow a config immutably (zenoh-c `z_config_loan`).
///
/// # Safety
/// `this_` must be null or a valid owned config.
#[no_mangle]
pub unsafe extern "C" fn z_config_loan(this_: *const z_owned_config_t) -> *const z_loaned_config_t {
    this_ as *const z_loaned_config_t
}

/// Free a config and reset it to its gravestone state (zenoh-c
/// `z_config_drop`).
///
/// # Safety
/// `this_` must be null or a valid moved config whose handle is live.
#[no_mangle]
pub unsafe extern "C" fn z_config_drop(this_: *mut z_moved_config_t) {
    crate::abi::owned_row!(
        drop z_owned_config_t,
        z_moved_config_t,
        z_internal_config_null,
        z_internal_config_check,
        z_config_drop,
    );
    // SAFETY: the caller's contract; a live handle is a leaked `Box<ConfigState>`.
    unsafe { crate::abi::retire(this_, |v| drop(Box::from_raw(v.handle as *mut ConfigState))) };
}

// --- R311y564: the rest of upstream's config surface ------------------------

/// Read a configuration from json5 TEXT (zenoh-c `zc_config_from_str`).
///
/// The same line-oriented parser [`zc_config_from_file`] applies, over a string
/// the caller already has. Sharing the parser is the point: a config that opens
/// a session when read from a file and refuses when read from a string would be
/// a difference no caller could predict.
///
/// # Safety
/// `this_` must be valid and writable; `s` must be null or NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn zc_config_from_str(
    this_: *mut z_owned_config_t,
    s: *const c_char,
) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_owned_config_t::null_value() };
        if s.is_null() {
            return Z_ENULL;
        }
        // SAFETY: as above.
        let Ok(text) = (unsafe { CStr::from_ptr(s) }).to_str() else {
            return Z_EPARSE;
        };
        // SAFETY: `this_` is valid and currently a gravestone.
        unsafe { install_parsed(this_, text) }
    })
}

/// The counted form of [`zc_config_from_str`] (zenoh-c `zc_config_from_substr`).
///
/// # Safety
/// `this_` must be valid and writable; `s` must be null or point at `len`
/// readable bytes.
#[no_mangle]
pub unsafe extern "C" fn zc_config_from_substr(
    this_: *mut z_owned_config_t,
    s: *const c_char,
    len: usize,
) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_owned_config_t::null_value() };
        if s.is_null() {
            return Z_ENULL;
        }
        // SAFETY: as above — `len` readable bytes.
        let bytes = unsafe { std::slice::from_raw_parts(s.cast::<u8>(), len) };
        let Ok(text) = std::str::from_utf8(bytes) else {
            return Z_EPARSE;
        };
        // SAFETY: `this_` is valid and currently a gravestone.
        unsafe { install_parsed(this_, text) }
    })
}

/// The counted form of [`zc_config_from_file`] (zenoh-c
/// `zc_config_from_file_substr`).
///
/// # Safety
/// `this_` must be valid and writable; `path` must be null or point at `len`
/// readable bytes.
#[no_mangle]
pub unsafe extern "C" fn zc_config_from_file_substr(
    this_: *mut z_owned_config_t,
    path: *const c_char,
    len: usize,
) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_owned_config_t::null_value() };
        if path.is_null() {
            return Z_ENULL;
        }
        // SAFETY: as above — `len` readable bytes.
        let bytes = unsafe { std::slice::from_raw_parts(path.cast::<u8>(), len) };
        let Ok(path) = std::str::from_utf8(bytes) else {
            return Z_EPARSE;
        };
        // A NUL inside the span is refused as upstream's `CString` of it refuses it.
        if bytes.contains(&0) {
            return Z_EPARSE;
        }
        // SAFETY: `this_` is valid, as checked above and by the caller's contract.
        unsafe { install_file(this_, path) }
    })
}

/// The configuration the environment names (zenoh-c `zc_config_from_env`).
///
/// Upstream reads the file `ZENOH_CONFIG` names and answers `Z_EIO` for every
/// error of that read (zenoh-c `src/config.rs` @ `match Config::from_env() {`):
/// a variable that is unset or not text
/// (`zenoh/src/api/config.rs` @ `let path = env::var(Self::DEFAULT_CONFIG_PATH_ENV)?;`),
/// and a path, the empty one among them, whose file reads no document. Each
/// leaves the config a gravestone.
///
/// # Safety
/// `this_` must be valid and writable.
#[no_mangle]
pub unsafe extern "C" fn zc_config_from_env(this_: *mut z_owned_config_t) -> ZResult {
    // SAFETY: the caller's contract, delegated.
    guarded(|| unsafe {
        // The host's own copy of the environment, read in place.
        config_from_variable(this_, |name, read| wz_host_sync::env_var(name, read))
    })
}

/// [`zc_config_from_env`] over the environment `variable` reads: handed the name of the variable
/// that names the file, it calls what it is handed with the variable's value, `None` for one that
/// is not set.
///
/// # Safety
/// As [`zc_config_from_env`].
unsafe fn config_from_variable(
    this_: *mut z_owned_config_t,
    variable: impl FnOnce(&core::ffi::CStr, PathOf) -> Option<String>,
) -> ZResult {
    if this_.is_null() {
        return Z_ENULL;
    }
    // SAFETY: the caller's contract.
    unsafe { *this_ = z_owned_config_t::null_value() };
    let Some(path) = variable(c"ZENOH_CONFIG", path_of) else {
        // Unset, not text, or no room for the path's copy: no file to read.
        return Z_EIO;
    };
    // SAFETY: `this_` is valid, as checked above and by the caller's contract.
    match unsafe { install_file(this_, &path) } {
        Z_OK => Z_OK,
        // Whatever kept the file from reading as a config, the config stays a gravestone.
        _ => Z_EIO,
    }
}

/// What reads a variable's value as a path: [`path_of`]'s type.
type PathOf = fn(Option<&[u8]>) -> Option<String>;

/// The path a variable's value names, copied out so the file is read with the environment let go:
/// `None` for a variable that is unset or not text, as upstream's `std::env::var` reads it, and for
/// no room for the copy.
fn path_of(value: Option<&[u8]>) -> Option<String> {
    heap_text_copy(core::str::from_utf8(value?).ok()?)
}

/// Read a json5 DOCUMENT into a fresh state and install it, or leave the
/// gravestone.
///
/// The one reader behind every document door — `zc_config_from_str`,
/// `zc_config_from_substr`, `zc_config_from_file`, `zc_config_from_file_substr`
/// and, through the last of those, `zc_config_from_env`. R2303 (open-debt item
/// 636) made it one: `zc_config_from_file` carried a second copy of the parser
/// this replaced, so a fix applied here reached three of the five doors and the
/// other two kept reading the old way.
///
/// # It parses; it does not scan lines
///
/// What it replaced split the text on newlines and each line on its first `:`,
/// which meant wz accepted only a FLAT document — one `"key": value` per line,
/// the key spelled with the `/` path separators the insert door takes. Every
/// zenoh configuration a deployment actually holds is NESTED (`zenohd -c` reads
/// one, and upstream's own `zc_config_to_string` writes one), and upstream's
/// `zc_config_from_str` refuses the flat spelling outright — measured, at
/// `libzenohc.so` 1.10.0, `Z_EPARSE`. So the two implementations' document
/// doors could not read each other in EITHER direction, and a drop-in whose
/// config door cannot read the deployment's config file is not a drop-in.
///
/// `Json5Value::leaf_entries` joins nested segments with `/`, which is the same
/// spelling `ConfigState` stores and `zc_config_get_from_str` queries — so the
/// nesting is undone exactly once, here, and the flat path keys the rest of the
/// crate works in are unchanged. `leaf_entries` rather than `leaf_paths`
/// because the walk has to CARRY the value: a re-lookup through
/// `Json5Value::get` splits the path on `/` again, so a flat key would resolve
/// to nothing and the door would refuse a document it had just parsed. That is
/// not hypothetical — it is what the first draft of this function did, measured
/// through the C ABI before the walk was changed.
///
/// A document written FLAT therefore still reads, and that is a deliberate
/// superset rather than an accident: a top-level key containing `/` yields the
/// same leaf path as the nesting it spells. Upstream refuses the flat spelling
/// and wz accepts it, which costs the drop-in claim nothing — a program written
/// for zenoh-c never emits one, because upstream cannot read one back — while
/// refusing it would strand every config file wz's OWN `zc_config_to_string`
/// wrote before this round.
///
/// # Each leaf goes through the INSERT door's value parser
///
/// [`read_json5_value`] is called on each leaf's json5 text rather than a
/// second value reader being written here, so "a value this config can hold" is
/// one rule and not two. A leaf it refuses fails the whole document, which is
/// the same answer `zc_config_insert_json5` gives for that same value; a
/// document that silently dropped the key would be the hollow-config shape this
/// module's own header names.
///
/// # Safety
/// `this_` must be valid, writable, and currently a gravestone.
///
/// A heap with no room for the document, or for the config it states, answers `Z_EINVAL` with
/// nothing installed, as no fault of the text.
unsafe fn install_parsed(this_: *mut z_owned_config_t, text: &str) -> ZResult {
    let mut document = match read_json5_value(text) {
        Ok(document) => WipedDocument(document),
        Err(code) => return code,
    };
    // The ROOT must be an object. `leaf_paths` yields nothing for a scalar root
    // — `5` is a leaf at no path — so without this a document of `5` would
    // install an EMPTY config and report success, which is the vacuous accept
    // this crate refuses everywhere else. Upstream refuses it too: its
    // `json5::from_str::<Config>` cannot make a struct out of a number.
    let Json5Value::Object(members) = &mut document.0 else {
        return Z_EPARSE;
    };
    // The `zext` members are held whole, each as stated (see `ConfigState`); the rest of the
    // document is zenoh's keys, decomposed into leaves.
    // Both before any leaf is stored, so a flat path of the member (`"zext/profile"`) is applied
    // to the member the document states wherever in it the two are written.
    let mut state = ConfigState {
        entries: Vec::new(),
        ext: Vec::new(),
        // A document names no time base: one is the program's object, given by its own door.
        #[cfg(feature = "time-base")]
        time_base: None,
        // Nor a transport, nor a drive: each is given by its own door.
        #[cfg(feature = "app-transport")]
        transport: None,
        #[cfg(feature = "config-drive")]
        drive: crate::drive_mode::Drive::Library,
    };
    let mut at = 0usize;
    while let Some((key, _)) = members.get(at) {
        if key != EXT_MEMBER {
            at = at.saturating_add(1);
            continue;
        }
        let (_, value) = members.remove(at);
        if let Err(CapacityFull(mut value)) = push_heap_row(&mut state.ext, value) {
            value.wipe();
            return Z_EINVAL;
        }
    }
    /// Why the document's leaves were not all stored.
    enum Unread {
        /// A leaf the document cannot hold: the door's `Z_EPARSE`.
        Leaf,
        /// No room on the heap: `Z_EINVAL`.
        NoRoom,
    }
    impl From<CapacityFull<()>> for Unread {
        fn from(_: CapacityFull<()>) -> Self {
            Unread::NoRoom
        }
    }
    let walked = document.try_for_each_leaf::<Unread>("", |path, leaf| {
        // The same typed refusal the insert doors make, and a DOCUMENT's own
        // code for it: measured on `libzenohc.so` 1.10.0, `zc_config_from_str`
        // answers `Z_EPARSE` for an `id` the insert door answers `Z_EGENERIC`
        // for, because here it is one field of a document that failed to read
        // rather than one value handed to a key. Nothing is installed, so the
        // owned config stays the gravestone the caller passed in.
        if ConfigState::refuses(path, leaf) {
            return Err(Unread::Leaf);
        }
        // A flat key spelled as a path of the `zext` member (`"zext/profile"`) is that path, as a
        // flat zenoh key is the nesting it spells; one through a value that is not an object
        // has no place, and the document does not read.
        state
            .insert(path, leaf.try_clone()?)
            .map_err(|why| match why {
                InsertRefused::ThroughAValue => Unread::Leaf,
                InsertRefused::NoRoom => Unread::NoRoom,
            })
    });
    match walked {
        Ok(()) => {
            install(this_, state);
            Z_OK
        }
        Err(Unread::Leaf) => Z_EPARSE,
        Err(Unread::NoRoom) => Z_EINVAL,
    }
}

/// Read one config value back as a string (zenoh-c `zc_config_get_from_str`).
///
/// The rendering is json5 and MATCHES what the insert path accepts, so a `get`
/// of an inserted value round-trips. R2304 (open-debt item 642) made that exact
/// rather than approximate: the store holds the READER's own value type, so a
/// value comes back through the emitter that is `parse`'s inverse instead of
/// through a renderer reconstructing a spelling from stored text. The sentence
/// this replaced said "a scalar renders bare", which was true of a bare literal
/// and false of a string.
///
/// # Safety
/// `this_` must be null or a valid loaned config; `key` must be null or
/// NUL-terminated; `out_value_string` must be valid and writable.
#[no_mangle]
pub unsafe extern "C" fn zc_config_get_from_str(
    this_: *const z_loaned_config_t,
    key: *const c_char,
    out_value_string: *mut crate::abi::z_owned_string_t,
) -> ZResult {
    guarded(|| {
        if out_value_string.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        unsafe { *out_value_string = crate::string::null_string() };
        // A key that is null or not UTF-8 is no key to look for (zenoh-c `src/config.rs` @
        // `crate::report_error!("Key should not be null");`).
        if key.is_null() {
            return Z_EINVAL;
        }
        // SAFETY: as above.
        let Ok(key) = (unsafe { CStr::from_ptr(key) }).to_str() else {
            return Z_EINVAL;
        };
        // SAFETY: as above.
        unsafe { get_into(this_, key, out_value_string) }
    })
}

/// The counted-key form of [`zc_config_get_from_str`] (zenoh-c
/// `zc_config_get_from_substr`).
///
/// # Safety
/// `this_` must be null or a valid loaned config; `key` must be null or point
/// at `key_len` readable bytes; `out_value_string` must be valid and writable.
#[no_mangle]
pub unsafe extern "C" fn zc_config_get_from_substr(
    this_: *const z_loaned_config_t,
    key: *const c_char,
    key_len: usize,
    out_value_string: *mut crate::abi::z_owned_string_t,
) -> ZResult {
    guarded(|| {
        if out_value_string.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        unsafe { *out_value_string = crate::string::null_string() };
        // As the NUL-terminated door reads them.
        if key.is_null() {
            return Z_EINVAL;
        }
        // SAFETY: as above — `key_len` readable bytes.
        let bytes = unsafe { std::slice::from_raw_parts(key.cast::<u8>(), key_len) };
        let Ok(key) = std::str::from_utf8(bytes) else {
            return Z_EINVAL;
        };
        // SAFETY: as above.
        unsafe { get_into(this_, key, out_value_string) }
    })
}

/// The shared body of the two `get` entry points.
///
/// # Safety
/// `this_` must be null or a valid loaned config; `out` must be valid, writable
/// and currently a gravestone.
unsafe fn get_into(
    this_: *const z_loaned_config_t,
    key: &str,
    out: *mut crate::abi::z_owned_string_t,
) -> ZResult {
    // SAFETY: the caller's contract. The cast drops `const`, which is sound
    // because `config_state` only reads here — upstream types the get path
    // `const` and the insert path mutable over the same handle.
    let Some(state) = (unsafe { config_state(this_ as *mut z_loaned_config_t) }) else {
        return Z_ENULL;
    };
    let Ok(rendered) = state.render(key) else {
        // No room on the heap for the value's text, which is no fault of the key.
        return Z_EINVAL;
    };
    let Some(rendered) = rendered else {
        // A key that names no value, and the out-param stays a gravestone (zenoh-c
        // `src/config.rs` @ `crate::report_error!("No value was found in the config for key: '{}'", key);`).
        return Z_EUNAVAILABLE;
    };
    let Ok(owned) = crate::string::owned_string_of(rendered) else {
        return Z_EINVAL;
    };
    // SAFETY: the caller's contract.
    unsafe { *out = owned };
    Z_OK
}

/// The counted form of [`zc_config_insert_json5`] (zenoh-c
/// `zc_config_insert_json5_from_substr`).
///
/// # Safety
/// `this_` must be null or a valid loaned config; `key` / `value` must be null
/// or point at `key_len` / `value_len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn zc_config_insert_json5_from_substr(
    this_: *mut z_loaned_config_t,
    key: *const c_char,
    key_len: usize,
    value: *const c_char,
    value_len: usize,
) -> ZResult {
    guarded(|| {
        if this_.is_null() || key.is_null() || value.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract — the two counted buffers.
        let (key_bytes, value_bytes) = unsafe {
            (
                std::slice::from_raw_parts(key.cast::<u8>(), key_len),
                std::slice::from_raw_parts(value.cast::<u8>(), value_len),
            )
        };
        let (Ok(key), Ok(value)) = (
            std::str::from_utf8(key_bytes),
            std::str::from_utf8(value_bytes),
        ) else {
            return Z_EPARSE;
        };
        // SAFETY: the caller's contract for the handle.
        let Some(state) = (unsafe { config_state(this_) }) else {
            return Z_ENULL;
        };
        let mut parsed = match read_json5_value(value) {
            Ok(parsed) => parsed,
            Err(code) => return code,
        };
        // The counted form is the same door: the same refusals, the same code.
        if ConfigState::refuses(key, &parsed) {
            parsed.wipe();
            return Z_EGENERIC;
        }
        match state.insert(key, parsed) {
            Ok(()) => Z_OK,
            Err(why) => insert_refusal_code(why),
        }
    })
}

/// Render the whole configuration as json5 (zenoh-c `zc_config_to_string`).
///
/// # The document is NESTED, and R2303 (open-debt item 636) is why
///
/// This door used to emit the flat key map `ConfigState` stores —
/// `{"connect/endpoints": [...], "mode": "client"}` — on the belief that
/// echoing back the caller's own spelling was upstream's meaning. It is not.
/// Upstream serializes zenoh's `Config`, a TREE, so its output nests
/// (`{"mode":"client","connect":{"endpoints":[...]}}`), and its
/// `zc_config_from_str` REFUSES the flat spelling — both measured against
/// `libzenohc.so` 1.10.0 rather than read off a doc comment, which had the
/// example but not the whole.
///
/// A flat document is therefore not a variant spelling; it is one no zenoh
/// component can read, and this is the door whose output a program hands to
/// `zenohd -c` or to another zenoh library. The path spelling is not lost by
/// nesting: a `/` key is a QUERY over the tree, which is why
/// `zc_config_get_from_str("connect/endpoints")` resolves through upstream's
/// nested document and through this one.
///
/// # BYTE identity with upstream is not the contract, and cannot be
///
/// Upstream emits every field of zenoh's whole `Config` — 2,916 bytes for a
/// default at 1.10.0, most of them `null` — because that struct is what it
/// serializes. `ConfigState` holds only what a caller inserted and models no
/// schema, so the two can never agree byte for byte. What they can be held to,
/// and what `zenoh_c_config_document_oracle` holds them to, is that each side's
/// document is READ by the other with every value arriving intact.
///
/// # Key material is left out
///
/// The `*_base64` members of `transport/link/tls` are not written, nor are the two members of
/// `routing` that no longer have an effect: upstream writes neither. A program that hands the
/// document on hands the key material on by itself; a config copied with `z_config_clone` keeps it.
///
/// # A config that cannot be a document is refused
///
/// `ConfigState` is a flat map, so it can hold `"mode"` and `"mode/router"` at
/// once; a tree cannot. Upstream never reaches that state (it refuses the
/// second insert, `Z_EGENERIC`), and this crate stores what the caller said
/// rather than adjudicating zenoh's schema, so the refusal lands here instead —
/// naming both keys, via `NestConflict`. [`Z_EGENERIC`] because that is what
/// upstream's own `zc_config_to_string` returns when serialization fails; a
/// parse code would claim the caller's input was malformed, and it was not.
///
/// # Safety
/// `config` must be null or a valid loaned config; `out_config_string` must be
/// valid and writable.
#[no_mangle]
pub unsafe extern "C" fn zc_config_to_string(
    config: *const z_loaned_config_t,
    out_config_string: *mut crate::abi::z_owned_string_t,
) -> ZResult {
    guarded(|| {
        if out_config_string.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        unsafe { *out_config_string = crate::string::null_string() };
        // SAFETY: as above; see `get_into` for the `const` cast.
        let Some(state) = (unsafe { config_state(config as *mut z_loaned_config_t) }) else {
            return Z_ENULL;
        };
        // A heap with no room for the document is `Z_EINVAL`, which no conflict of the keys is.
        let document = match state.render_nested() {
            Ok(document) => document,
            Err(NestRefused::Conflict(_)) => return Z_EGENERIC,
            Err(NestRefused::NoRoom) => return Z_EINVAL,
        };
        let Ok(owned) = crate::string::owned_string_of(document) else {
            return Z_EINVAL;
        };
        // SAFETY: the caller's contract.
        unsafe { *out_config_string = owned };
        Z_OK
    })
}

/// Deep-copy a configuration (zenoh-c `z_config_clone`).
///
/// # Safety
/// `dst` must be valid and writable; `this_` must be null or a valid loaned
/// config.
#[no_mangle]
pub unsafe extern "C" fn z_config_clone(
    dst: *mut z_owned_config_t,
    this_: *const z_loaned_config_t,
) {
    crate::ffi::guard_val((), || {
        if dst.is_null() {
            return;
        }
        // SAFETY: the caller's contract.
        unsafe { *dst = z_owned_config_t::null_value() };
        // SAFETY: as above; see `get_into` for the `const` cast.
        let Some(state) = (unsafe { config_state(this_ as *mut z_loaned_config_t) }) else {
            return;
        };
        // A heap with no room for the copy leaves `dst` the gravestone written above, as a
        // clone of nothing would.
        if let Ok(copy) = state.try_deep_copy() {
            install(dst, copy);
        }
    });
}

/// `true` iff the owned config holds a state (zenoh-c
/// `z_internal_config_check`).
///
/// # Safety
/// `this_` must be null or a valid owned config.
#[no_mangle]
pub unsafe extern "C" fn z_internal_config_check(this_: *const z_owned_config_t) -> bool {
    crate::ffi::guard_val(false, || {
        // SAFETY: the caller's contract.
        !this_.is_null() && !unsafe { (*this_).handle }.is_null()
    })
}

/// Gravestone an owned config (zenoh-c `z_internal_config_null`).
///
/// # Safety
/// `this_` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_internal_config_null(this_: *mut z_owned_config_t) {
    if !this_.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_owned_config_t::null_value() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The value at `key` as [`ConfigState::render`] answers it, on a heap with room for it.
    fn rendered(state: &ConfigState, key: &str) -> Option<String> {
        state.render(key).expect("the heap has room for the value")
    }

    /// One json5 value as the insert doors read it, `None` for one they refuse.
    fn parse_json5_value(raw: &str) -> Option<Json5Value> {
        read_json5_value(raw).ok()
    }

    // zenoh-c's keys (`zenoh_constants.h`), which the store's fixtures state: the store holds any
    // key alike, and these are the spellings a program writes.
    /// `Z_CONFIG_MODE_KEY` (`:23`).
    const MODE_KEY: &str = "mode";
    /// `Z_CONFIG_CONNECT_KEY` (`:24`).
    const CONNECT_KEY: &str = "connect/endpoints";
    /// `Z_CONFIG_LISTEN_KEY` (`:25`).
    const LISTEN_KEY: &str = "listen/endpoints";
    /// `Z_CONFIG_MULTICAST_IPV4_ADDRESS_KEY` (`:30`): a socket address, as zenoh's config
    /// types it, and not a zenoh-pico locator.
    const MULTICAST_ADDRESS_KEY: &str = "scouting/multicast/address";
    /// `Z_CONFIG_SCOUTING_TIMEOUT_KEY` (`:32`).
    const SCOUTING_TIMEOUT_KEY: &str = "scouting/timeout";

    /// A json5 STRING value.
    fn scalar_of(text: &str) -> Option<Json5Value> {
        Some(Json5Value::String(String::from(text)))
    }

    /// A json5 ARRAY of strings.
    fn list_of(values: &[&str]) -> Option<Json5Value> {
        Some(Json5Value::Array(
            values
                .iter()
                .map(|s| Json5Value::String(String::from(*s)))
                .collect(),
        ))
    }

    /// The flat document `zc_config_to_string` emitted before R2303, built from
    /// the state's own entries so the test that needs it is not holding a
    /// literal that could stop describing this store.
    ///
    /// It lives here, in the control group, because that is the only thing it
    /// was ever good for: no door of either implementation asks for the flat
    /// spelling, which is what open-debt item 636 established. It is composed
    /// from `ConfigState::render` — the surviving PER-KEY renderer, which
    /// `zc_config_get_from_str` uses — rather than being a second emitter.
    fn flat_document(state: &ConfigState) -> String {
        let body: Vec<String> = state
            .entries
            .iter()
            .map(|(key, _)| {
                format!(
                    "  \"{key}\": {}",
                    rendered(state, key).expect("the key is in this state")
                )
            })
            .collect();
        format!("{{\n{}\n}}", body.join(",\n"))
    }

    #[test]
    fn a_path_splits_at_its_first_slash_and_nowhere_else() {
        assert_eq!(first_segment("a/b/c"), ("a", Some("b/c")));
        assert_eq!(first_segment("mode"), ("mode", None));
        assert_eq!(first_segment(""), ("", None));
        assert_eq!(first_segment("a/"), ("a", Some("")));
        assert_eq!(first_segment("/a"), ("", Some("a")));
        assert_eq!(
            first_segment("\u{e9}t\u{e9}/\u{fc}"),
            ("\u{e9}t\u{e9}", Some("\u{fc}"))
        );
    }

    #[test]
    fn a_subtree_and_the_document_nest_each_key_by_its_segments() {
        let mut state = ConfigState::default();
        state.insert_value("wz-fixture/inner/alpha", scalar_of("a").expect("a scalar"));
        state.insert_value("wz-fixture/beta", scalar_of("b").expect("a scalar"));
        state.insert_value("wz-fixturex", scalar_of("x").expect("a scalar"));
        assert_eq!(
            rendered(&state, "wz-fixture").as_deref(),
            Some("{\"beta\":\"b\",\"inner\":{\"alpha\":\"a\"}}")
        );
        let document = state.render_nested().expect("no conflicting keys here");
        assert!(document.contains("wz-fixturex"), "{document}");
        assert!(document.contains("alpha"), "{document}");
    }

    /// What is written for another reader holds no key material, and what this library's own
    /// reader opens a session with holds all of it.
    #[test]
    fn the_document_leaves_out_the_key_material_the_open_reads() {
        let mut state = ConfigState::default();
        for (key, text) in [
            ("transport/link/tls/listen_private_key_base64", "material"),
            ("transport/link/tls/root_ca_certificate_base64", "material"),
            ("transport/link/tls/listen_private_key", "key.pem"),
            ("routing/peer/mode", "linkstate"),
            ("routing/peers", "kept"),
        ] {
            state.insert_value(key, scalar_of(text).expect("a scalar"));
        }
        let document = state.render_nested().expect("no conflicting keys here");
        for left_out in ["_base64", "material", "linkstate"] {
            assert!(!document.contains(left_out), "{left_out} in {document}");
        }
        assert!(document.contains("key.pem"), "{document}");
        assert!(document.contains("peers"), "{document}");

        let read = state.read_nested().expect("no conflicting keys here");
        for held in [
            "listen_private_key_base64",
            "root_ca_certificate_base64",
            "material",
            "linkstate",
        ] {
            assert!(read.expose().contains(held), "the open reads no {held}");
        }
    }

    /// A config that states key material alone is written as an empty document.
    #[test]
    fn a_config_of_key_material_alone_is_an_empty_document() {
        let mut state = ConfigState::default();
        state.insert_value(
            "transport/link/tls/connect_private_key_base64",
            scalar_of("material").expect("a scalar"),
        );
        assert_eq!(
            state.render_nested().expect("nothing conflicts"),
            ConfigState::default()
                .render_nested()
                .expect("nothing conflicts")
        );
    }

    #[test]
    fn a_quoted_scalar_parses_to_one_value() {
        assert_eq!(parse_json5_value("\"client\""), scalar_of("client"));
        assert_eq!(parse_json5_value("  'peer' "), scalar_of("peer"));
    }

    #[test]
    fn an_endpoint_list_keeps_its_items_separate() {
        // The shape upstream's parse_args.h builds for connect/listen.
        assert_eq!(
            parse_json5_value("[\"tcp/127.0.0.1:7447\",\"tcp/127.0.0.1:7448\"]"),
            list_of(&["tcp/127.0.0.1:7447", "tcp/127.0.0.1:7448"])
        );
        assert_eq!(parse_json5_value("[]"), list_of(&[]));
    }

    /// R2300 (open-debt item 631) — A ONE-ELEMENT LIST IS A LIST, and this is
    /// the assertion the count could not carry.
    ///
    /// `["tcp/a"]` is upstream `parse_args.h`'s most common shape (one `-e`, one
    /// `-l`), and until this round it parsed to the same value as the scalar
    /// `"tcp/a"` and re-rendered as one. That was invisible while the only
    /// reader was this crate's own re-parser, which turns a scalar back into a
    /// one-element list; it stopped being invisible when `render_nested` began
    /// feeding wz's stock-config reader, whose `endpoints_of` REFUSES anything
    /// that is not an array. The two cases are asserted side by side because
    /// they denote the same ONE string and differ only in shape.
    ///
    /// R2304 (open-debt item 642) kept the test and deleted what made it hard:
    /// the store holds a `Json5Value` now, so `Array([String])` and `String` are
    /// different values by construction and no `bracketed` flag has to carry
    /// the difference by hand.
    #[test]
    fn a_one_element_list_is_not_the_same_value_as_a_scalar() {
        let list = parse_json5_value("[\"tcp/127.0.0.1:7447\"]");
        let scalar = parse_json5_value("\"tcp/127.0.0.1:7447\"");
        assert_eq!(list, list_of(&["tcp/127.0.0.1:7447"]));
        assert_eq!(scalar, scalar_of("tcp/127.0.0.1:7447"));
        assert_ne!(list, scalar, "the shape must survive the parse");
        // And it survives the RENDER, which is where the defect showed.
        assert_eq!(
            list.expect("parsed").to_json5_text(),
            "[\"tcp/127.0.0.1:7447\"]"
        );
        assert_eq!(
            scalar.expect("parsed").to_json5_text(),
            "\"tcp/127.0.0.1:7447\""
        );
    }

    /// R2300 (open-debt item 631) — THE FLAT SPELLING IS ACCEPTED AND SILENTLY
    /// DROPS EVERY MULTI-SEGMENT KEY, which is why `render_nested` exists and
    /// is the control group for it.
    ///
    /// `render_all` is not a worse renderer; it answers a different question,
    /// and this test is what pins the difference so a later round cannot
    /// "simplify" the doors onto it. Handed `render_all`'s output, wz's
    /// stock-config reader:
    ///
    ///   * ACCEPTS the document — `leaf_paths` joins nested segments with `/`
    ///     and `wz_accepts` compares the result against the honoured table, so
    ///     the flat key `"listen/endpoints"` matches an honoured key exactly and
    ///     raises no unknown-key error;
    ///   * and then finds no value there, because `Json5Value::get` SPLITS its
    ///     path on `/` and walks nested objects, where nothing is nested.
    ///
    /// # The loss is PARTIAL, and R2300 measured that rather than assuming it
    ///
    /// The first draft of this test asserted that NOTHING is read, and it went
    /// red on `mode`. A SINGLE-SEGMENT key has the same spelling flat and
    /// nested — there is no `/` to split on — so `mode`, `id` and `namespace`
    /// survive `render_all` intact while every path key is dropped. That makes
    /// the defect worse rather than milder, and the two halves are asserted
    /// together here because the surviving half is exactly what would make a
    /// hand-check believe the document had been read: a caller inspecting the
    /// result sees its mode came through and has no reason to look further.
    ///
    /// Asserting the ACCEPTANCE as well as the empty read is deliberate — an
    /// error would have been a survivable defect, and what makes this one worth
    /// a test is that there is nothing to catch.
    #[test]
    fn the_flat_spelling_parses_clean_and_drops_every_path_key() {
        use wz_open_plan::zenoh_config::ZenohNodeConfig;

        let mut state = ConfigState::default();
        state.insert_value(
            LISTEN_KEY,
            list_of(&["tcp/127.0.0.1:7447"]).expect("a list"),
        );
        state.insert_value(MODE_KEY, scalar_of("client").expect("a scalar"));
        // The population is DERIVED from the keys under test rather than
        // spelled: whichever of them carries a `/` is the one the flat spelling
        // cannot deliver. A fixture changed to use only single-segment keys
        // would empty this and fail here rather than pass vacuously.
        let path_keys: Vec<&str> = [LISTEN_KEY, MODE_KEY]
            .into_iter()
            .filter(|k| k.contains('/'))
            .collect();
        assert!(
            !path_keys.is_empty(),
            "no multi-segment key under test, so this proves nothing"
        );

        // THE DEFECT, stated as an assertion rather than as a comment.
        let flat = ZenohNodeConfig::from_json5(&flat_document(&state))
            .expect("the flat spelling is ACCEPTED -- that is the whole problem");
        assert!(
            flat.config.listen.is_empty(),
            "the flat document must carry no endpoints; it carried {:?}",
            flat.config.listen
        );
        for key in &path_keys {
            assert!(
                !flat.named.contains(key),
                "the flat document must not name the path key {key}; it named {:?}",
                flat.named
            );
        }
        // And the half that SURVIVES, which is what makes the loss deceptive.
        assert!(
            flat.named.contains(&MODE_KEY),
            "a single-segment key spells the same either way and must survive; \
             the flat document named {:?}",
            flat.named
        );

        // THE FIX, over the same state.
        let nested =
            ZenohNodeConfig::from_json5(&state.render_nested().expect("no conflicting keys here"))
                .expect("the nested spelling is accepted too");
        assert_eq!(
            nested.config.listen,
            vec![String::from("tcp/127.0.0.1:7447")]
        );
        assert!(
            nested.named.contains(&LISTEN_KEY),
            "the nested document must NAME the key it states; it named {:?}",
            nested.named
        );
    }

    /// R2300 (open-debt item 631) — a key whose path runs through another key's
    /// leaf is REFUSED, in both orders of arrival.
    ///
    /// Both orders, because they are different events in the tree walk and a
    /// check written for one passes the other silently: arriving `"mode"` then
    /// `"mode/router"` walks INTO a leaf, while `"mode/router"` then `"mode"`
    /// finds a leaf's place already held by a branch. The store's key order puts
    /// the shorter key first whatever the insertion order, so the second case
    /// is reached by making the LONGER key the one that cannot be placed.
    #[test]
    fn two_keys_that_cannot_both_be_nested_are_refused_by_name() {
        let mut state = ConfigState::default();
        // NOT through `insert_value`, which REPLACES the subtree at a key and so
        // cannot hold both halves of this collision at once. The pair is
        // reachable through the document reader instead — a caller can write
        // `{"mode": "client"}` into a config that already carries
        // `mode/router` — so the state under test is built directly.
        state
            .put(String::from("mode"), scalar_of("client").expect("a scalar"))
            .expect("room for the key");
        state
            .put(
                String::from("mode/router"),
                scalar_of("peer").expect("a scalar"),
            )
            .expect("room for the key");
        let conflict = state
            .render_nested()
            .expect_err("a key cannot be both a value and an object");
        let text = conflict.to_string();
        assert!(
            text.contains("mode/router") && text.contains("mode"),
            "the refusal must name BOTH keys, got {text:?}"
        );

        // The control: neither key alone is a conflict, so the refusal is about
        // the PAIR and not about either spelling.
        for key in ["mode", "mode/router"] {
            let mut one = ConfigState::default();
            one.insert_value(key, scalar_of("client").expect("a scalar"));
            assert!(
                one.render_nested().is_ok(),
                "{key} alone must render; only the pair conflicts"
            );
        }
    }

    /// A bare literal keeps its own type, and re-renders as itself.
    ///
    /// R2303 (open-debt item 636) put `null` here because the renderer used to
    /// get it wrong: it recognised `true`/`false`/digits as bare and QUOTED
    /// everything else, so `null` came back out as the STRING `"null"`.
    /// Upstream writes `null` at 100 of the 116 leaf paths its own
    /// `zc_config_to_string` emits, so this is not an edge. R2304 (item 642)
    /// kept the assertion and removed the class of bug: `Json5Value` has a
    /// `Null` and a `Bool`, so no renderer has to guess which it is looking at.
    #[test]
    fn a_bare_literal_keeps_its_type_and_re_renders_as_itself() {
        for (raw, want) in [
            // `scouting/multicast/enabled` is inserted as the bare word `false`.
            ("false", Json5Value::Bool(false)),
            ("true", Json5Value::Bool(true)),
            ("null", Json5Value::Null),
            ("65535", Json5Value::Number(String::from("65535"))),
        ] {
            let parsed = parse_json5_value(raw).unwrap_or_else(|| panic!("{raw:?} must parse"));
            assert_eq!(parsed, want, "{raw:?}");
            assert_eq!(
                parsed.to_json5_text(),
                raw,
                "{raw:?} must re-render as itself"
            );
        }
    }

    /// The REFUSAL is the load-bearing half: a shape this slice cannot honour
    /// must not be stored, or a program believes it configured something wz never
    /// reads.
    ///
    /// R311y573 MOVED `{nested: 1}` OUT of this list, and the move is a
    /// correction rather than a relaxation. The list encoded "an object is a
    /// shape this slice cannot honour"; upstream accepts an object at any config
    /// path, `ze_publication_cache` REQUIRES one (`timestamping`), and refusing
    /// it made a whole upstream family unusable on wz — measured by running the
    /// probe, not argued. A balanced object now stores VERBATIM, which is what
    /// the bare-literal branch beside it has always done; an UNBALANCED one is
    /// still refused, and that case is what keeps this test discriminating.
    ///
    /// R2303 (open-debt item 636) moved `["a", bare]` out on the SAME argument
    /// one delimiter over. R2304 (item 642) moved it BACK, and the reversal is
    /// the whole of that item: `["a", bare]` is not json5 — an identifier is a
    /// KEY spelling, never a value — and the hand-rolled parser that admitted it
    /// was the second, laxer reader this crate carried. Upstream refuses the
    /// same insert at the door (`Z_EGENERIC`, measured at a real schema key);
    /// wz accepted it, emitted it, and then refused its own document.
    #[test]
    fn a_value_that_is_not_json5_is_refused_rather_than_stored() {
        for raw in [
            "{unbalanced: 1",
            "nested: 1}",
            "{\"quote: \"still open\"",
            "[\"unterminated",
            // A `[` closed by a `}`.
            "{\"a\":[}",
            "\"unbalanced'",
            "",
            // R2304 — an identifier where a VALUE belongs. Both delimiters.
            "{enabled: bare}",
            "[\"a\", bare]",
        ] {
            assert_eq!(parse_json5_value(raw), None, "must refuse {raw:?}");
        }
    }

    /// A value this crate does not decompose still round-trips, because the
    /// reader keeps its structure rather than its source text.
    ///
    /// R311y573 established the rule — upstream accepts an object at any config
    /// path and `ze_publication_cache` REQUIRES one (`timestamping`), so
    /// refusing objects made a whole upstream family unusable on wz. R2303
    /// added arrays: upstream's own `zc_config_to_string` writes
    /// `plugins_loading/search_dirs`, which mixes an object with strings, and it
    /// was the ONLY leaf of 116 in a default document wz refused.
    ///
    /// The assertion is now the ROUND TRIP rather than "stored verbatim",
    /// because R2304 stopped storing text: what comes back is the same VALUE,
    /// whose spelling is the emitter's canonical one.
    #[test]
    fn a_compound_value_survives_the_round_trip() {
        for raw in [
            "{nested: 1}",
            "{\"enabled\":{\"router\":true,\"peer\":true,\"client\":true}}",
            // A brace INSIDE a string must not close the object early.
            "{\"body\":\"}\"}",
            // Upstream's `plugins_loading/search_dirs`, trimmed.
            "[{\"kind\":\"current_exe_parent\",\"value\":null},\".\"]",
            "[1,2,3]",
            "[[\"a\"],[\"b\"]]",
        ] {
            let parsed = parse_json5_value(raw).unwrap_or_else(|| panic!("{raw:?} must parse"));
            let rendered = parsed.to_json5_text();
            assert_eq!(
                parse_json5_value(&rendered),
                Some(parsed),
                "{raw:?} rendered to {rendered:?}, which is a different value"
            );
        }
    }

    /// Build an owned config through the C doors, as a caller does.
    unsafe fn config_of(entries: &[(&str, &str)]) -> z_owned_config_t {
        // SAFETY: a zeroed owned config is the gravestone this ABI defines.
        let mut cfg: z_owned_config_t = unsafe { std::mem::zeroed() };
        // SAFETY: a writable owned slot.
        assert_eq!(unsafe { z_config_default(&mut cfg) }, Z_OK);
        for (key, value) in entries {
            let k = std::ffi::CString::new(*key).expect("key has no NUL");
            let v = std::ffi::CString::new(*value).expect("value has no NUL");
            // SAFETY: a live config and two NUL-terminated strings.
            let rc = unsafe {
                zc_config_insert_json5(z_config_loan_mut(&mut cfg), k.as_ptr(), v.as_ptr())
            };
            assert_eq!(rc, Z_OK, "the C insert path refused {key} = {value}");
        }
        cfg
    }

    /// Read an owned string out and free it, the way a C caller must.
    unsafe fn take_text(out: &mut crate::abi::z_owned_string_t) -> String {
        let text = if out.ptr.is_null() {
            String::new()
        } else {
            // SAFETY: an owned string this crate minted, `len` bytes long.
            let bytes = unsafe { std::slice::from_raw_parts(out.ptr, out.len) };
            String::from_utf8(bytes.to_vec()).expect("wz emits UTF-8")
        };
        // SAFETY: a live owned string; freeing it is the caller's contract.
        unsafe {
            crate::string::z_string_drop(
                (out as *mut crate::abi::z_owned_string_t).cast::<crate::abi::z_moved_string_t>(),
            );
        }
        text
    }

    /// `zc_config_get_from_str`, as a C caller reads it.
    unsafe fn get_text(cfg: &z_owned_config_t, key: &str) -> (ZResult, String) {
        let k = std::ffi::CString::new(key).expect("key has no NUL");
        // SAFETY: a zeroed owned string is this ABI's gravestone.
        let mut out: crate::abi::z_owned_string_t = unsafe { std::mem::zeroed() };
        // SAFETY: a live config, a NUL-terminated key, a writable out-param.
        let rc = unsafe { zc_config_get_from_str(z_config_loan(cfg), k.as_ptr(), &mut out) };
        // SAFETY: the out-param the call just wrote.
        (rc, unsafe { take_text(&mut out) })
    }

    /// The session `id` is refused where upstream refuses it, and with the code
    /// each door answers.
    ///
    /// The lists are what `libzenohc.so` 1.10.0 answered to the same values, taken
    /// by `zenoh_c_open_zid_twice_and_diff` (which asks the real library and diffs
    /// it against this one); this test is the same expectation held where no
    /// oracle is installed. Two doors, two codes, and that is upstream's:
    /// `zc_config_insert_json5` answers `Z_EGENERIC`, and a DOCUMENT holding the
    /// same id answers `Z_EPARSE` because there it is one field of a document
    /// that did not read. The counted insert is the insert door's twin.
    ///
    /// REFUSED means nothing was stored: the key reads back exactly as it did
    /// before the attempt, so a config that took the value and refused it later,
    /// at the open, is not what this asserts. The accepted list is the half that
    /// keeps a refuse-everything door from passing: an odd number of digits and a
    /// leading `+` look wrong and are taken.
    #[test]
    fn an_id_zenoh_refuses_is_refused_at_each_door_with_that_doors_code() {
        let refused = [
            "\"\"",
            "\"0\"",
            "\"01\"",
            "\"0a0b\"",
            "\"ABC\"",
            "\"zz\"",
            "\"1ffffffffffffffffffffffffffffffff\"",
            "123",
        ];
        let accepted = [
            "\"1\"",
            "\"c11e47c11e49\"",
            "\"abc\"",
            "\"ffffffffffffffffffffffffffffffff\"",
            "\"+1\"",
        ];
        let key = std::ffi::CString::new(SESSION_ZID_KEY).expect("no NUL");
        for value in refused {
            let v = std::ffi::CString::new(value).expect("no NUL");
            // SAFETY: a config built through the C doors, and NUL-terminated strings.
            let mut cfg = unsafe { config_of(&[]) };
            let before = unsafe { get_text(&cfg, SESSION_ZID_KEY) };

            let rc = unsafe {
                zc_config_insert_json5(z_config_loan_mut(&mut cfg), key.as_ptr(), v.as_ptr())
            };
            assert_eq!(rc, Z_EGENERIC, "insert `{value}`");
            assert_eq!(
                unsafe { get_text(&cfg, SESSION_ZID_KEY) },
                before,
                "insert `{value}` was refused and must have stored nothing"
            );

            let rc = unsafe {
                zc_config_insert_json5_from_substr(
                    z_config_loan_mut(&mut cfg),
                    key.as_ptr().cast(),
                    SESSION_ZID_KEY.len(),
                    v.as_ptr().cast(),
                    value.len(),
                )
            };
            assert_eq!(rc, Z_EGENERIC, "counted insert `{value}`");
            assert_eq!(
                unsafe { get_text(&cfg, SESSION_ZID_KEY) },
                before,
                "counted insert `{value}` was refused and must have stored nothing"
            );

            let document = std::ffi::CString::new(format!("{{\"id\":{value}}}")).expect("no NUL");
            let mut owned: z_owned_config_t = unsafe { std::mem::zeroed() };
            let rc = unsafe { zc_config_from_str(&mut owned, document.as_ptr()) };
            assert_eq!(rc, Z_EPARSE, "document holding `{value}`");
        }
        for value in accepted {
            let v = std::ffi::CString::new(value).expect("no NUL");
            let mut cfg = unsafe { config_of(&[]) };
            let rc = unsafe {
                zc_config_insert_json5(z_config_loan_mut(&mut cfg), key.as_ptr(), v.as_ptr())
            };
            assert_eq!(rc, Z_OK, "insert `{value}`");
            assert_eq!(
                unsafe { get_text(&cfg, SESSION_ZID_KEY) }.1,
                value,
                "insert `{value}` must read back as it was written"
            );
            let document = std::ffi::CString::new(format!("{{\"id\":{value}}}")).expect("no NUL");
            let mut owned: z_owned_config_t = unsafe { std::mem::zeroed() };
            assert_eq!(
                unsafe { zc_config_from_str(&mut owned, document.as_ptr()) },
                Z_OK,
                "document holding `{value}`"
            );
        }
    }

    /// `scouting/multicast/address` is a socket address in zenoh's config
    /// (`commons/zenoh-config/src/lib.rs` @ `address: Option<SocketAddr>,`), so each door refuses
    /// a value that is not one, a zenoh-pico locator or a group with no port among them, as it
    /// refuses an id zenoh cannot type, and takes one that is, or `null`. Turned red by a door that
    /// stores the value and leaves its refusal to the scout and the open (`ConfigState::refuses`).
    #[test]
    fn a_group_address_zenoh_cannot_type_is_refused_at_each_door() {
        let refused = [
            "\"udp/224.0.0.231:7493\"",
            "\"224.0.0.231\"",
            "\"\"",
            "7446",
            "true",
        ];
        let accepted = ["\"224.0.0.231:7493\"", "\"[ff05::231]:7493\"", "null"];
        let key = std::ffi::CString::new(MULTICAST_ADDRESS_KEY).expect("no NUL");
        let parent = std::ffi::CString::new("scouting/multicast").expect("no NUL");
        for value in refused {
            let v = std::ffi::CString::new(value).expect("no NUL");
            // SAFETY: a config built through the C doors, and NUL-terminated strings.
            let mut cfg = unsafe { config_of(&[]) };
            let before = unsafe { get_text(&cfg, MULTICAST_ADDRESS_KEY) };
            let rc = unsafe {
                zc_config_insert_json5(z_config_loan_mut(&mut cfg), key.as_ptr(), v.as_ptr())
            };
            assert_eq!(rc, Z_EGENERIC, "insert `{value}`");
            let object =
                std::ffi::CString::new(format!("{{\"address\":{value}}}")).expect("no NUL");
            let rc = unsafe {
                zc_config_insert_json5(
                    z_config_loan_mut(&mut cfg),
                    parent.as_ptr(),
                    object.as_ptr(),
                )
            };
            assert_eq!(rc, Z_EGENERIC, "insert of an object holding `{value}`");
            assert_eq!(
                unsafe { get_text(&cfg, MULTICAST_ADDRESS_KEY) },
                before,
                "the inserts of `{value}` were refused and must have stored nothing"
            );
            let document = std::ffi::CString::new(format!(
                "{{\"scouting\":{{\"multicast\":{{\"address\":{value}}}}}}}"
            ))
            .expect("no NUL");
            let mut owned: z_owned_config_t = unsafe { std::mem::zeroed() };
            let rc = unsafe { zc_config_from_str(&mut owned, document.as_ptr()) };
            assert_eq!(rc, Z_EPARSE, "document holding `{value}`");
        }
        for value in accepted {
            let v = std::ffi::CString::new(value).expect("no NUL");
            // SAFETY: as above.
            let mut cfg = unsafe { config_of(&[]) };
            let rc = unsafe {
                zc_config_insert_json5(z_config_loan_mut(&mut cfg), key.as_ptr(), v.as_ptr())
            };
            assert_eq!(rc, Z_OK, "insert `{value}`");
        }
    }

    /// `null` is how zenoh's own config spells an `id` it was never given: the
    /// default document opens `{"id":null,"metadata":null,...}`, and measured on
    /// `libzenohc.so` 1.10.0 both `zc_config_insert_json5(cfg, "id", "null")` and
    /// `zc_config_from_str("{\"id\":null}")` answer `Z_OK`. The refusal above is
    /// for an id that names an identity zenoh cannot make; a null names none, so
    /// there is nothing to refuse. The cross-implementation oracle failed all five
    /// reader doors on exactly this document, because its reference side writes
    /// `"id":null` for every config whose id was left alone.
    #[test]
    fn a_null_id_is_zenohs_spelling_of_no_id_and_every_door_takes_it() {
        let key = std::ffi::CString::new(SESSION_ZID_KEY).expect("no NUL");
        let null = std::ffi::CString::new("null").expect("no NUL");
        // SAFETY: a config built through the C doors, and NUL-terminated strings.
        let mut cfg = unsafe { config_of(&[]) };

        let rc = unsafe {
            zc_config_insert_json5(z_config_loan_mut(&mut cfg), key.as_ptr(), null.as_ptr())
        };
        assert_eq!(rc, Z_OK, "insert `null`");
        let rc = unsafe {
            zc_config_insert_json5_from_substr(
                z_config_loan_mut(&mut cfg),
                key.as_ptr().cast(),
                SESSION_ZID_KEY.len(),
                null.as_ptr().cast(),
                4,
            )
        };
        assert_eq!(rc, Z_OK, "counted insert `null`");

        let document = std::ffi::CString::new("{\"id\":null}").expect("no NUL");
        let mut owned: z_owned_config_t = unsafe { std::mem::zeroed() };
        assert_eq!(
            unsafe { zc_config_from_str(&mut owned, document.as_ptr()) },
            Z_OK,
            "document holding `null`"
        );
    }

    /// The keys THIS MODULE declares as upstream's `Z_CONFIG_*`, paired with a
    /// value each. The population is the constant list itself, so a key added
    /// beside them is covered here without an edit; the cross-implementation
    /// half derives its own population from upstream's header instead
    /// (`zenoh_c_config_document_oracle`).
    fn declared_keys() -> Vec<(&'static str, &'static str)> {
        vec![
            (MODE_KEY, "\"client\""),
            (CONNECT_KEY, "[\"tcp/127.0.0.1:17447\"]"),
            (LISTEN_KEY, "[\"tcp/127.0.0.1:17448\"]"),
            (MULTICAST_ADDRESS_KEY, "\"224.0.0.224:7446\""),
            (SCOUTING_TIMEOUT_KEY, "1234"),
            // No leading `0`: zenoh refuses one at the insert, so a fixture that
            // wrote `0102030405` was inserting a value the real config would not
            // take and this round trip was grading a config no upstream holds.
            (SESSION_ZID_KEY, "\"102030405\""),
        ]
    }

    /// R2303 (open-debt item 636) — the DOCUMENT round trip through the C
    /// doors: what `zc_config_to_string` writes, `zc_config_from_str` reads,
    /// with every value intact.
    ///
    /// Asserted per KEY rather than by comparing the two documents, because a
    /// document comparison passes when both are empty. The multi-segment keys
    /// are what carry the test: those are the ones the flat spelling used to
    /// emit and the nested reader now has to walk back, and the assertion below
    /// refuses to run if the population has lost them.
    #[test]
    fn the_emitted_document_reads_back_through_the_c_doors() {
        let keys = declared_keys();
        assert!(
            keys.iter().filter(|(k, _)| k.contains('/')).count() >= 2,
            "without multi-segment keys this proves nothing about nesting"
        );
        // SAFETY: the fixture drives the same doors a C caller does.
        let cfg = unsafe { config_of(&keys) };

        // SAFETY: a zeroed owned string is this ABI's gravestone.
        let mut doc: crate::abi::z_owned_string_t = unsafe { std::mem::zeroed() };
        // SAFETY: a live config and a writable out-param.
        assert_eq!(
            unsafe { zc_config_to_string(z_config_loan(&cfg), &mut doc) },
            Z_OK
        );
        // SAFETY: the out-param just written.
        let document = unsafe { take_text(&mut doc) };
        assert!(
            document.contains("\"connect\": {"),
            "the emitted document must NEST, got {document}"
        );

        let text = std::ffi::CString::new(document.clone()).expect("no interior NUL");
        // SAFETY: a zeroed owned config is the gravestone this ABI defines.
        let mut back: z_owned_config_t = unsafe { std::mem::zeroed() };
        // SAFETY: a writable slot and a NUL-terminated document.
        assert_eq!(
            unsafe { zc_config_from_str(&mut back, text.as_ptr()) },
            Z_OK,
            "wz must read its own document back:\n{document}"
        );
        for (key, _) in &keys {
            // SAFETY: two live configs.
            let (want_rc, want) = unsafe { get_text(&cfg, key) };
            // SAFETY: as above.
            let (got_rc, got) = unsafe { get_text(&back, key) };
            assert_eq!((want_rc, &want), (got_rc, &got), "{key} did not survive");
        }
        // SAFETY: both configs are live and owned here.
        unsafe {
            z_config_drop((&mut { cfg } as *mut z_owned_config_t).cast());
            z_config_drop((&mut { back } as *mut z_owned_config_t).cast());
        }
    }

    /// R2303 (open-debt item 636) — the FLAT spelling still loads, and loads to
    /// the same state as the nested one.
    ///
    /// A deliberate superset over upstream, which refuses flat: every config
    /// file wz's own `zc_config_to_string` wrote before this round is flat, and
    /// a reader that could not open them would strand them. Stated as a
    /// predicate here rather than as a sentence in the door's doc, because a
    /// sentence is what nobody re-measures.
    #[test]
    fn the_flat_spelling_this_crate_used_to_emit_still_loads() {
        let keys = declared_keys();
        // SAFETY: the fixture drives the C doors.
        let nested_src = unsafe { config_of(&keys) };
        let state =
            unsafe { config_state(z_config_loan(&nested_src) as *mut _) }.expect("a live state");
        let flat = flat_document(state);
        assert!(
            flat.contains("\"connect/endpoints\""),
            "the fixture must be FLAT, got {flat}"
        );

        let text = std::ffi::CString::new(flat.clone()).expect("no interior NUL");
        // SAFETY: a zeroed owned config is the gravestone this ABI defines.
        let mut back: z_owned_config_t = unsafe { std::mem::zeroed() };
        // SAFETY: a writable slot and a NUL-terminated document.
        assert_eq!(
            unsafe { zc_config_from_str(&mut back, text.as_ptr()) },
            Z_OK,
            "the flat spelling must still load:\n{flat}"
        );
        for (key, _) in &keys {
            // SAFETY: two live configs.
            let (want_rc, want) = unsafe { get_text(&nested_src, key) };
            // SAFETY: as above.
            let (got_rc, got) = unsafe { get_text(&back, key) };
            assert_eq!((want_rc, &want), (got_rc, &got), "{key} did not survive");
        }
        // SAFETY: both configs are live and owned here.
        unsafe {
            z_config_drop((&mut { nested_src } as *mut z_owned_config_t).cast());
            z_config_drop((&mut { back } as *mut z_owned_config_t).cast());
        }
    }

    /// An interior path answers with the subtree beneath it, as upstream's does: every member of
    /// it, the stated ones in their place among the defaults.
    ///
    /// The three cases are asserted together because each one alone can pass
    /// with the others broken: an exact leaf, an interior node above it, and a
    /// path that names nothing at all.
    #[test]
    fn an_interior_path_answers_with_the_subtree_beneath_it() {
        // SAFETY: the fixture drives the C doors.
        let cfg = unsafe {
            config_of(&[
                (CONNECT_KEY, "[\"tcp/127.0.0.1:17447\"]"),
                (SCOUTING_TIMEOUT_KEY, "1234"),
                (MULTICAST_ADDRESS_KEY, "\"224.0.0.224:7446\""),
            ])
        };
        // The exact leaf.
        // SAFETY: a live config.
        assert_eq!(
            unsafe { get_text(&cfg, CONNECT_KEY) },
            (Z_OK, String::from("[\"tcp/127.0.0.1:17447\"]"))
        );
        // The interior node ABOVE two leaves, compact.
        // SAFETY: as above.
        assert_eq!(
            unsafe { get_text(&cfg, "scouting") },
            (
                Z_OK,
                String::from(concat!(
                    r#"{"timeout":1234,"delay":null,"multicast":{"enabled":null,"#,
                    r#""address":"224.0.0.224:7446","interface":null,"ttl":null,"#,
                    r#""autoconnect":null,"autoconnect_strategy":null,"listen":null},"#,
                    r#""gossip":{"enabled":null,"multihop":null,"target":null,"#,
                    r#""autoconnect":null,"autoconnect_strategy":null}}"#
                ))
            )
        );
        // And a path naming nothing is still absent — the widening must not
        // turn every string into a hit.
        // SAFETY: as above.
        assert_eq!(unsafe { get_text(&cfg, "scout") }.0, Z_EUNAVAILABLE);
        // SAFETY: as above.
        assert_eq!(
            unsafe { get_text(&cfg, "connect/endpoints/0") }.0,
            Z_EUNAVAILABLE
        );
        // SAFETY: the config is live and owned here.
        unsafe { z_config_drop((&mut { cfg } as *mut z_owned_config_t).cast()) };
    }

    /// A key a config does not state answers upstream's default, and one upstream's config has no
    /// value at names nothing: `libzenohc.so` 1.10.2's answers for `z_config_default`, which
    /// `a_config_get_answers_the_default_of_what_the_config_does_not_state` asks of the library
    /// itself, held here where no oracle is installed. Turned red by a get that answers from what
    /// was stated alone, or by one that answers below a value upstream holds whole.
    #[test]
    fn a_default_config_answers_upstreams_defaults() {
        let state = ConfigState::default();
        for (key, answer) in [
            (
                "connect",
                r#"{"timeout_ms":null,"endpoints":[],"exit_on_failure":null,"retry":null}"#,
            ),
            (MODE_KEY, "null"),
            (
                LISTEN_KEY,
                r#"{"router":["tcp/[::]:7447"],"peer":["tcp/[::]:0"]}"#,
            ),
            ("gateway", r#"{"south":null}"#),
            ("plugins", "{}"),
            (
                "adminspace",
                r#"{"enabled":false,"permissions":{"read":true,"write":false}}"#,
            ),
        ] {
            assert_eq!(rendered(&state, key).as_deref(), Some(answer), "{key}");
        }
        for key in [
            "",
            "scout",
            "connect/endpoints/0",
            "mode/router",
            "gateway/south",
            "listen/endpoints/router",
            "wz-fixture",
        ] {
            assert_eq!(rendered(&state, key), None, "{key:?}");
        }
    }

    /// The transmit threads, which upstream counts on the host, are a count wherever a get meets
    /// them, unless they were stated. Turned red by the `null` the checked-in document has there.
    #[test]
    fn the_transmit_threads_are_counted_on_the_host_unless_stated() {
        let path = ["transport", "link", "tx", "threads"];
        let whole = path.join("/");
        let threads = |state: &ConfigState, key: &str| {
            let text = rendered(state, key).expect("a value");
            let value = parse_json5_value(&text).expect("json5");
            let below = path_below(&whole, key).unwrap_or("");
            value.get(below).map(Json5Value::to_json5_text)
        };
        let mut state = ConfigState::default();
        let counted = threads(&state, &whole).expect("a count");
        assert!(
            counted.parse::<usize>().is_ok_and(|count| count > 0),
            "{counted}"
        );
        for depth in 1..path.len() {
            assert_eq!(
                threads(&state, &path[..depth].join("/")).as_ref(),
                Some(&counted)
            );
        }
        state.insert_value(&whole, Json5Value::Number(String::from("300")));
        for depth in 1..=path.len() {
            assert_eq!(
                threads(&state, &path[..depth].join("/")).as_deref(),
                Some("300")
            );
        }
    }

    /// A value by the node's role is one value of upstream's config: the roles stated replace the
    /// default whole, whether it is an array, unset or roles of its own, and no role is a key. An
    /// object stated with no member leaves the members of a section at their defaults and is a
    /// by-role value of no role. Turned red by the roles joined to the default's, a default that
    /// is no object refusing them, or an empty statement emptying a section.
    #[test]
    fn a_statement_by_role_replaces_the_default_whole() {
        for (key, stated, above, answer) in [
            (
                LISTEN_KEY,
                r#"{"router":["tcp/127.0.0.1:1"]}"#,
                "listen",
                concat!(
                    r#"{"timeout_ms":null,"endpoints":{"router":["tcp/127.0.0.1:1"]},"#,
                    r#""exit_on_failure":null,"retry":null}"#
                ),
            ),
            (
                CONNECT_KEY,
                r#"{"peer":["tcp/127.0.0.1:1"]}"#,
                "connect",
                concat!(
                    r#"{"timeout_ms":null,"endpoints":{"peer":["tcp/127.0.0.1:1"]},"#,
                    r#""exit_on_failure":null,"retry":null}"#
                ),
            ),
            (
                LISTEN_KEY,
                "{}",
                "listen",
                r#"{"timeout_ms":null,"endpoints":{},"exit_on_failure":null,"retry":null}"#,
            ),
            (
                "connect",
                "{}",
                "connect",
                r#"{"timeout_ms":null,"endpoints":[],"exit_on_failure":null,"retry":null}"#,
            ),
        ] {
            let mut state = ConfigState::default();
            state.insert_value(key, parse_json5_value(stated).expect("json5"));
            assert_eq!(
                rendered(&state, above).as_deref(),
                Some(answer),
                "{key}={stated}"
            );
            for role in ["router", "peer"] {
                assert_eq!(rendered(&state, &format!("{key}/{role}")), None);
            }
        }
        let mut state = ConfigState::default();
        state.insert_value(LISTEN_KEY, parse_json5_value(r#"{"peer":[]}"#).unwrap());
        assert_eq!(
            rendered(&state, LISTEN_KEY).as_deref(),
            Some(r#"{"peer":[]}"#)
        );
    }

    /// The roles of a by-role value are answered in upstream's order, whichever way they were
    /// stated. Turned red by the store's key order, which is another.
    #[test]
    fn the_roles_of_a_value_are_answered_in_upstreams_order() {
        let mut state = ConfigState::default();
        for (role, value) in [("client", "3"), ("router", "1"), ("peer", "2")] {
            state.insert_value(
                &format!("connect/timeout_ms/{role}"),
                Json5Value::Number(String::from(value)),
            );
        }
        let answer = r#"{"router":1,"peer":2,"client":3}"#;
        assert_eq!(
            rendered(&state, "connect/timeout_ms").as_deref(),
            Some(answer)
        );
        let above = rendered(&state, "connect").expect("a section");
        assert!(above.contains(answer), "{above}");
    }

    /// Key material stated as text is answered at its own key and in no subtree above it, so a
    /// section a program logs shows none of it. Turned red by a subtree that writes it.
    #[test]
    fn key_material_is_answered_at_its_own_key_alone() {
        let mut state = ConfigState::default();
        let tls = ["transport", "link", "tls"].join("/");
        for member in [
            "root_ca_certificate_base64",
            "listen_private_key_base64",
            "listen_certificate_base64",
            "connect_private_key_base64",
            "connect_certificate_base64",
        ] {
            let key = format!("{tls}/{member}");
            assert_eq!(rendered(&state, &key).as_deref(), Some("null"), "{member}");
            state.insert_value(&key, scalar_of("a2V5").expect("a scalar"));
            assert_eq!(
                rendered(&state, &key).as_deref(),
                Some("\"a2V5\""),
                "{member}"
            );
        }
        state.insert_value(&format!("{tls}/enable_mtls"), Json5Value::Bool(true));
        for above in ["transport", "transport/link", &tls] {
            let text = rendered(&state, above).expect("a section");
            assert!(!text.contains("base64"), "{above}: {text}");
            assert!(text.contains("\"enable_mtls\":true"), "CONTROL: {text}");
        }
    }

    /// Two stated keys that cannot both stand in a subtree leave it with no answer, and the keys
    /// beside them answered. Turned red by one of the two dropped from the answer.
    #[test]
    fn a_subtree_two_stated_keys_cannot_share_is_not_answered() {
        let mut state = ConfigState::default();
        let leaf = |text: &str| scalar_of(text).expect("a scalar");
        state.insert_value("wz-fixture/a/b", leaf("deep"));
        state
            .put(String::from("wz-fixture/a"), leaf("shallow"))
            .expect("room for the key");
        state.insert_value("wz-fixture/c", leaf("beside"));
        assert_eq!(rendered(&state, "wz-fixture"), None);
        assert_eq!(
            rendered(&state, "wz-fixture/c").as_deref(),
            Some("\"beside\"")
        );
    }

    /// `ZENOH_CONFIG` is read from the host's environment, and an open of the configuration it names
    /// that does not succeed is refused with `Z_EIO` and the config left a gravestone, whatever
    /// failed: zenoh-c answers `Z_EIO` for every error of `Config::from_env`
    /// (`zenoh-c/src/config.rs` @ `match Config::from_env() {`), which is one for a variable that is
    /// unset or not text (`zenoh/src/api/config.rs` @ `let path = env::var(Self::DEFAULT_CONFIG_PATH_ENV)?;`)
    /// and one for a path, the empty one among them, that reads no document
    /// (`zenoh/src/api/config.rs` @ `Ok(Config(zenoh_config::Config::from_file(Path::new(&path))?))`).
    /// Turned red by a door that gives the default config for an unset or empty variable, answers
    /// another code, or reads another variable.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens the file ZENOH_CONFIG names, a host file the interpreter \
                  keeps from its run"
    )]
    fn the_environment_s_config_path_is_read_and_every_failure_is_an_io_error() {
        let document = tempfile::NamedTempFile::new().expect("a file of the test's own");
        std::fs::write(document.path(), "{ mode: \"client\" }").expect("the document");
        let named = document.path().to_str().expect("a path that is text");
        for (value, answer, what) in [
            (Some(named.as_bytes()), Z_OK, "CONTROL: a document"),
            (
                Some(b"/no-such-directory/zenoh.json5".as_slice()),
                Z_EIO,
                "a path that reads nothing",
            ),
            (Some(b"".as_slice()), Z_EIO, "an empty path"),
            (Some(b"\xff".as_slice()), Z_EIO, "a value that is not text"),
            (None, Z_EIO, "no variable"),
        ] {
            let mut config = z_owned_config_t::null_value();
            // SAFETY: a writable owned config.
            let rc = unsafe {
                config_from_variable(&mut config, |name, read| {
                    assert_eq!(name, c"ZENOH_CONFIG");
                    read(value)
                })
            };
            assert_eq!(rc, answer, "{what}");
            // SAFETY: an owned config the door wrote, dropped once here.
            unsafe {
                assert_eq!(z_internal_config_check(&config), answer == Z_OK, "{what}");
                z_config_drop((&mut config as *mut z_owned_config_t).cast());
            }
        }
    }

    /// A key a get cannot read is told apart from a key that names nothing, as zenoh-c tells them
    /// apart: a null key and a key that is not UTF-8 answer `Z_EINVAL` (`zenoh-c/src/config.rs` @
    /// `crate::report_error!("Key should not be null");` and
    /// `crate::report_error!("Config key is not a valid utf-8 string: {}", e);`, each followed by
    /// `return result::Z_EINVAL;`), and a key that names no value `Z_EUNAVAILABLE` (zenoh-c
    /// `src/config.rs` @ `crate::report_error!("No value was found in the config for key: '{}'", key);`,
    /// followed by `result::Z_EUNAVAILABLE`); the out string is a gravestone for each. Turned red by
    /// a door that answers a parse error for any of them.
    #[test]
    fn a_get_tells_a_key_it_cannot_read_from_a_key_that_names_nothing() {
        // SAFETY: the fixture drives the C doors.
        let cfg = unsafe { config_of(&[(SCOUTING_TIMEOUT_KEY, "1234")]) };
        // SAFETY: a zeroed owned string is this ABI's gravestone, and every call below is given a
        // live config, a key as its door requires and a writable out-param.
        unsafe {
            let mut out: crate::abi::z_owned_string_t = std::mem::zeroed();
            assert_eq!(
                zc_config_get_from_str(z_config_loan(&cfg), core::ptr::null(), &mut out),
                Z_EINVAL
            );
            assert_eq!(take_text(&mut out), "");
            assert_eq!(
                zc_config_get_from_substr(z_config_loan(&cfg), core::ptr::null(), 0, &mut out),
                Z_EINVAL
            );
            assert_eq!(take_text(&mut out), "");
            let not_utf8 = [0xFFu8, b'a'];
            assert_eq!(
                zc_config_get_from_substr(
                    z_config_loan(&cfg),
                    not_utf8.as_ptr().cast(),
                    not_utf8.len(),
                    &mut out
                ),
                Z_EINVAL
            );
            assert_eq!(take_text(&mut out), "");
            assert_eq!(
                get_text(&cfg, "no_such_key"),
                (Z_EUNAVAILABLE, String::new())
            );
            assert_eq!(
                get_text(&cfg, SCOUTING_TIMEOUT_KEY),
                (Z_OK, String::from("1234")),
                "CONTROL: a key the config holds"
            );
            z_config_drop((&mut { cfg } as *mut z_owned_config_t).cast());
        }
    }

    /// R2303 (open-debt item 636) — a config that cannot BE a document is
    /// refused by the emit door rather than emitted lossily.
    ///
    /// The state is reachable only because `ConfigState` is a flat map, which
    /// upstream's tree is not; `render_nested`'s refusal is what keeps the door
    /// from picking a winner between two keys the caller stated.
    #[test]
    fn a_config_that_cannot_nest_is_refused_by_the_emit_door() {
        // SAFETY: the fixture drives the C doors.
        let cfg = unsafe { config_of(&[("mode", "\"client\""), ("mode/router", "\"peer\"")]) };
        // SAFETY: a zeroed owned string is this ABI's gravestone.
        let mut out: crate::abi::z_owned_string_t = unsafe { std::mem::zeroed() };
        // SAFETY: a live config and a writable out-param.
        let rc = unsafe { zc_config_to_string(z_config_loan(&cfg), &mut out) };
        assert_eq!(rc, Z_EGENERIC, "a config that cannot nest must not emit");
        // SAFETY: the out-param, left as the gravestone the door installed.
        assert!(unsafe { take_text(&mut out) }.is_empty());
        // SAFETY: the config is live and owned here.
        unsafe { z_config_drop((&mut { cfg } as *mut z_owned_config_t).cast()) };
    }

    /// R2304 (open-debt item 642) — STATING A SUBTREE AS AN OBJECT AND STATING
    /// ITS LEAF BUILD THE SAME CONFIG.
    ///
    /// This is what the item was about, at the store rather than at the ABI.
    /// `ConfigState` used to keep whatever key it was HANDED, so
    /// `insert("connect", "{\"endpoints\":[…]}")` left one opaque entry at
    /// `connect` and nothing answered `connect/endpoints` — the very key
    /// `session.rs` reads to find where to connect. Upstream answers either
    /// spelling, measured.
    ///
    /// The population is DERIVED: every key here that carries a `/` is split at
    /// its last separator and stated both ways, and a fixture with no such key
    /// fails rather than passing on nothing.
    #[test]
    fn stating_an_object_and_stating_its_leaf_build_the_same_config() {
        let cases = [
            (CONNECT_KEY, "[\"tcp/127.0.0.1:17447\"]"),
            (LISTEN_KEY, "[\"tcp/127.0.0.1:17448\"]"),
            (SCOUTING_TIMEOUT_KEY, "1234"),
            (MULTICAST_ADDRESS_KEY, "\"224.0.0.224:7446\""),
        ];
        let multi = cases.iter().filter(|(k, _)| k.contains('/')).count();
        assert!(
            multi >= 3,
            "only {multi} multi-segment key(s), so this proves little"
        );

        for (path, value) in cases {
            let Some((parent, leaf)) = path.rsplit_once('/') else {
                continue;
            };
            let mut by_leaf = ConfigState::default();
            by_leaf.insert_value(path, parse_json5_value(value).expect("a value"));

            let mut by_object = ConfigState::default();
            let object = format!("{{\"{leaf}\": {value}}}");
            by_object.insert_value(parent, parse_json5_value(&object).expect("an object"));

            assert_eq!(
                rendered(&by_object, path),
                rendered(&by_leaf, path),
                "stating `{object}` at {parent} must reach {path}"
            );
            assert_eq!(
                by_object.value(path),
                by_leaf.value(path),
                "a reader of the leaf at {path} must see the same either way"
            );
            assert_eq!(
                by_object.render_nested().expect("no conflict"),
                by_leaf.render_nested().expect("no conflict"),
                "the two spellings must emit the same document"
            );
        }
    }

    /// R2304 (open-debt item 642) — re-stating a key REPLACES its subtree,
    /// which is upstream's own semantics rather than a choice made here.
    ///
    /// Measured on `libzenohc.so` 1.10.0 at zenoh's scouting subtree: stating
    /// it with one member and then re-stating it with another leaves the first
    /// member back at `null`. A merge would make wz remember an instruction
    /// upstream forgot, and a caller clearing a subtree by re-stating it would
    /// find the old members still there.
    ///
    /// The FIXTURE path is deliberately not an upstream config key. This test
    /// is about the store's replace semantics and the key's identity is
    /// immaterial to it, while naming a real key here is read — correctly — by
    /// the unhonoured-kind evidence gate as wz's source claiming that key. That
    /// gate refused this round's first push for exactly that reason, and it was
    /// right to: "wz mentions the key" and "wz honours the key" are the two
    /// things it exists to keep apart.
    #[test]
    fn re_stating_a_key_replaces_its_subtree() {
        let mut state = ConfigState::default();
        state.insert_value(
            "wz-fixture",
            parse_json5_value("{\"alpha\": 99, \"beta\": 1}").expect("an object"),
        );
        assert_eq!(rendered(&state, "wz-fixture/alpha").as_deref(), Some("99"));
        state.insert_value(
            "wz-fixture",
            parse_json5_value("{\"beta\": 77}").expect("an object"),
        );
        assert_eq!(
            rendered(&state, "wz-fixture/alpha"),
            None,
            "a member the second statement did not mention must be gone"
        );
        assert_eq!(rendered(&state, "wz-fixture/beta").as_deref(), Some("77"));
    }

    /// The document's `zext` member through the config doors: what the inserts and the document
    /// doors store, the open reads as the policy-document resolution reads the same text, and
    /// the export reads back to the same member.
    mod wz_member {
        use super::*;
        use wz_open_plan::zenoh_config::ZenohNodeConfig;
        use wz_session_core::policy::{SessionPolicy, SubscriberOverload};
        use wz_session_core::policy_binding::PolicyValue;
        use wz_session_core::policy_document::{resolve_document, Origin, Resolved};

        /// A value of `subscriber-overload` other than the build default that the build's
        /// domain allows, by its id; the build default itself where the build allows one value.
        fn a_chosen_overload() -> &'static str {
            <SubscriberOverload as PolicyValue>::ALL
                .iter()
                .copied()
                .find(|value| {
                    *value != <SubscriberOverload as PolicyValue>::DEFAULT
                        && <SubscriberOverload as PolicyValue>::DOMAIN.contains(*value)
                })
                .unwrap_or(<SubscriberOverload as PolicyValue>::DEFAULT)
                .id()
        }

        /// What the open resolves the policies of `cfg` to: the document the open renders, read
        /// by the one reader the open reads it with; `None` when the reader refuses it.
        unsafe fn resolved_at_open(cfg: &z_owned_config_t) -> Option<Resolved> {
            // SAFETY: a live owned config, only read here.
            let state =
                unsafe { config_state(z_config_loan(cfg) as *mut _) }.expect("a live state");
            let document = state.read_nested().expect("the config nests");
            ZenohNodeConfig::from_json5(document.expose())
                .ok()
                .map(|ingest| ingest.config.policies)
        }

        /// What the policy-document resolution, which every ABI shares, makes of `text`;
        /// `None` when it refuses it.
        fn resolved_as_document(text: &str) -> Option<Resolved> {
            let tree = wz_session_core::json5::parse(text).expect("a JSON5 document");
            resolve_document(SessionPolicy::defaults(), &tree).ok()
        }

        /// A config read by `zc_config_from_str` from `text`, and the code it answered.
        unsafe fn from_str(text: &str) -> (ZResult, z_owned_config_t) {
            let text = std::ffi::CString::new(text).expect("no NUL");
            // SAFETY: a zeroed owned config is the gravestone this ABI defines.
            let mut cfg: z_owned_config_t = unsafe { std::mem::zeroed() };
            // SAFETY: a writable slot and a NUL-terminated document.
            let rc = unsafe { zc_config_from_str(&mut cfg, text.as_ptr()) };
            (rc, cfg)
        }

        /// Each spelling of the member through the insert door resolves at the open as the
        /// document it spells; a second insert of a path replaces the first, so the policy is
        /// stated once and not refused as stated twice.
        #[test]
        fn the_inserts_resolve_as_the_document_they_spell() {
            let value = a_chosen_overload();
            let quoted = format!("\"{value}\"");
            let quoted = quoted.as_str();
            let object = format!(
                r#"{{ profile: "standard", policies: {{ "subscriber-overload": "{value}" }} }}"#
            );
            let object = object.as_str();
            let with_profile = format!(r#"{{ "zext": {object} }}"#);
            let with_profile = with_profile.as_str();
            let policy_alone = format!(
                r#"{{ "zext": {{ "policies": {{ "subscriber-overload": "{value}" }} }} }}"#
            );
            let policy_alone = policy_alone.as_str();
            let cases: Vec<(Vec<(&str, &str)>, &str)> = vec![
                (
                    vec![("zext/policies/subscriber-overload", quoted)],
                    policy_alone,
                ),
                (
                    vec![
                        ("zext/profile", "\"standard\""),
                        ("zext/policies/subscriber-overload", quoted),
                    ],
                    with_profile,
                ),
                (vec![("zext", object)], with_profile),
                (
                    vec![
                        ("zext/policies/subscriber-overload", "\"block\""),
                        ("zext/policies/subscriber-overload", quoted),
                    ],
                    policy_alone,
                ),
                (
                    vec![
                        ("zext", r#"{ policies: { "key-set": "open" } }"#),
                        ("zext", object),
                    ],
                    with_profile,
                ),
                (
                    vec![
                        ("zext", "null"),
                        ("zext/policies/subscriber-overload", quoted),
                    ],
                    policy_alone,
                ),
            ];
            for (inserts, document) in &cases {
                // SAFETY: a config built through the C doors.
                let cfg = unsafe { config_of(inserts) };
                let want = resolved_as_document(document);
                // SAFETY: a live config.
                assert_eq!(unsafe { resolved_at_open(&cfg) }, want, "{inserts:?}");
                // SAFETY: the config is live and owned here.
                unsafe { z_config_drop((&mut { cfg } as *mut z_owned_config_t).cast()) };
            }
            // The statement alone is one the build allows, so the cases above compare snapshots
            // and not two refusals.
            let alone = resolved_as_document(policy_alone).expect("a value the build allows");
            assert_eq!(alone.policy.subscriber_overload().id(), value);
            assert_eq!(
                alone.provenance.origin("subscriber-overload"),
                Some(Origin::Document)
            );
        }

        /// The member reads back through the get door, at the member, an interior path and a
        /// leaf, and a path it does not hold answers as any absent key does.
        #[test]
        fn the_get_door_answers_the_paths_of_the_member() {
            // SAFETY: a config built through the C doors.
            let cfg = unsafe {
                config_of(&[
                    ("zext/profile", "\"standard\""),
                    ("zext/policies/key-set", "\"open\""),
                ])
            };
            // SAFETY: a live config.
            unsafe {
                assert_eq!(
                    get_text(&cfg, "zext/profile"),
                    (Z_OK, String::from("\"standard\""))
                );
                assert_eq!(
                    get_text(&cfg, "zext/policies"),
                    (Z_OK, String::from("{\"key-set\":\"open\"}"))
                );
                assert_eq!(
                    get_text(&cfg, "zext"),
                    (
                        Z_OK,
                        String::from(
                            "{\"profile\":\"standard\",\"policies\":{\"key-set\":\"open\"}}"
                        )
                    )
                );
                assert_eq!(
                    get_text(&cfg, "zext/policies/event-ring-full").0,
                    Z_EUNAVAILABLE
                );
                z_config_drop((&mut { cfg } as *mut z_owned_config_t).cast());
            }
        }

        /// A member a JSON5 document states twice, or a policy it states twice, is kept as
        /// stated, so the open refuses the text as the resolution every ABI shares refuses it;
        /// a store of leaves would keep the later one and open on it.
        #[test]
        fn a_member_the_document_states_twice_is_refused_at_the_open_as_elsewhere() {
            for document in [
                r#"{ zext: { policies: { "key-set": "open", "key-set": "closed" } } }"#,
                r#"{ zext: { profile: "standard" }, zext: {} }"#,
                r#"{ zext: { policies: { "key-set": "open" }, policies: {} } }"#,
            ] {
                assert_eq!(resolved_as_document(document), None, "{document}");
                // SAFETY: a document read through the C door.
                let (rc, cfg) = unsafe { from_str(document) };
                assert_eq!(rc, Z_OK, "{document}");
                // SAFETY: a live config.
                assert_eq!(unsafe { resolved_at_open(&cfg) }, None, "{document}");
                // SAFETY: the config is live and owned here.
                unsafe { z_config_drop((&mut { cfg } as *mut z_owned_config_t).cast()) };
            }
        }

        /// A statement the member can hold is stored and judged at the open; a path through a
        /// value that is not an object has no place in the member, and the door refuses it
        /// with nothing stored, as a document holding it is refused by its door.
        #[test]
        fn a_path_through_a_value_is_refused_at_the_door_and_stores_nothing() {
            // SAFETY: a config built through the C doors, and NUL-terminated strings.
            unsafe {
                let mut cfg = config_of(&[("zext/profile", "\"standard\"")]);
                let key = std::ffi::CString::new("zext/profile/id").expect("no NUL");
                let value = std::ffi::CString::new("\"standard\"").expect("no NUL");
                let rc = zc_config_insert_json5(
                    z_config_loan_mut(&mut cfg),
                    key.as_ptr(),
                    value.as_ptr(),
                );
                assert_eq!(rc, Z_EGENERIC);
                let rc = zc_config_insert_json5_from_substr(
                    z_config_loan_mut(&mut cfg),
                    key.as_ptr(),
                    "zext/profile/id".len(),
                    value.as_ptr(),
                    "\"standard\"".len(),
                );
                assert_eq!(rc, Z_EGENERIC);
                assert_eq!(
                    get_text(&cfg, "zext"),
                    (Z_OK, String::from("{\"profile\":\"standard\"}")),
                    "a refused insert stores nothing"
                );
                z_config_drop((&mut { cfg } as *mut z_owned_config_t).cast());

                let (rc, _) =
                    from_str(r#"{ zext: { profile: "standard" }, "zext/profile/id": 1 }"#);
                assert_eq!(rc, Z_EPARSE);

                // A member that is no object is a statement the door stores and the open refuses.
                let cfg = config_of(&[("zext", "\"standard\"")]);
                assert_eq!(resolved_at_open(&cfg), None);
                z_config_drop((&mut { cfg } as *mut z_owned_config_t).cast());
            }
        }

        /// The member's `version` and `transport` reach the open through the insert door as a
        /// document's do: the version this build reads and the system's sockets open, and another
        /// version, or a transport of the program's, which this ABI is never handed, refuse the
        /// open. Turned red by an open that drops either member.
        #[test]
        fn the_version_and_the_transport_reach_the_open() {
            // SAFETY: configs built through the C doors, each dropped here.
            unsafe {
                let cfg = config_of(&[("zext/version", "1"), ("zext/transport", "\"system\"")]);
                assert!(resolved_at_open(&cfg).is_some());
                z_config_drop((&mut { cfg } as *mut z_owned_config_t).cast());
                for refused in [("zext/version", "2"), ("zext/transport", "\"application\"")] {
                    let cfg = config_of(&[refused]);
                    assert_eq!(resolved_at_open(&cfg), None, "{refused:?}");
                    z_config_drop((&mut { cfg } as *mut z_owned_config_t).cast());
                }
            }
        }

        /// What `zc_config_to_string` writes, `zc_config_from_str` reads back to the same member:
        /// the open resolves both alike, a member stated twice included.
        #[test]
        fn the_member_survives_the_document_round_trip() {
            let value = a_chosen_overload();
            let quoted = format!("\"{value}\"");
            // An image whose domain leaves out a value of the profile refuses it, and the round
            // trip then compares two refusals.
            let standard_allowed =
                resolved_as_document(r#"{ zext: { profile: "standard" } }"#).is_some();
            for inserts in [
                vec![
                    ("zext/profile", "\"standard\""),
                    ("zext/policies/subscriber-overload", quoted.as_str()),
                    ("mode", "\"peer\""),
                ],
                vec![("zext/policies/subscriber-overload", quoted.as_str())],
            ] {
                // SAFETY: a config built through the C doors, its export read back by the
                // document door; both are dropped here.
                unsafe {
                    let cfg = config_of(&inserts);
                    let mut out: crate::abi::z_owned_string_t = std::mem::zeroed();
                    assert_eq!(zc_config_to_string(z_config_loan(&cfg), &mut out), Z_OK);
                    let document = take_text(&mut out);
                    let (rc, back) = from_str(&document);
                    assert_eq!(rc, Z_OK, "{document}");
                    let resolved = resolved_at_open(&cfg);
                    let names_the_profile = inserts.iter().any(|(key, _)| *key == "zext/profile");
                    assert_eq!(
                        resolved.is_some(),
                        standard_allowed || !names_the_profile,
                        "{document}"
                    );
                    assert_eq!(resolved_at_open(&back), resolved, "{document}");
                    assert_eq!(resolved_as_document(&document), resolved, "{document}");
                    assert_eq!(
                        get_text(&back, "zext"),
                        get_text(&cfg, "zext"),
                        "{document}"
                    );
                    z_config_drop((&mut { cfg } as *mut z_owned_config_t).cast());
                    z_config_drop((&mut { back } as *mut z_owned_config_t).cast());
                }
            }
            // A member stated twice is written twice and still refused once read back.
            let twice = r#"{ zext: { profile: "standard" }, zext: { policies: {} } }"#;
            // SAFETY: as above.
            unsafe {
                let (rc, cfg) = from_str(twice);
                assert_eq!(rc, Z_OK);
                let mut out: crate::abi::z_owned_string_t = std::mem::zeroed();
                assert_eq!(zc_config_to_string(z_config_loan(&cfg), &mut out), Z_OK);
                let document = take_text(&mut out);
                assert_eq!(document.matches("\"zext\":").count(), 2, "{document}");
                let (rc, back) = from_str(&document);
                assert_eq!(rc, Z_OK, "{document}");
                assert_eq!(resolved_at_open(&back), None, "{document}");
                z_config_drop((&mut { cfg } as *mut z_owned_config_t).cast());
                z_config_drop((&mut { back } as *mut z_owned_config_t).cast());
            }
        }

        /// The key ids the open of `cfg` hands its session: the document the open renders, read
        /// by the reader the open's plan reads it with, through what the session applies above
        /// its links (`session_defaults_of`); `None` when the reader refuses the document.
        #[cfg(feature = "shared-key-ids")]
        unsafe fn key_ids_at_open(
            cfg: &z_owned_config_t,
        ) -> Option<wz_session_core::shared_key_ids::KeyIdsAtOpen> {
            // SAFETY: a live owned config, only read here.
            let state =
                unsafe { config_state(z_config_loan(cfg) as *mut _) }.expect("a live state");
            let document = state.render_nested().expect("the config nests");
            let node = ZenohNodeConfig::from_json5(&document).ok()?.config;
            wz_open_plan::open_plan::session_defaults_of(&node)
                .ok()
                .map(|defaults| defaults.key_ids)
        }

        /// The document the pico ABI's key-id tests hand its document door (the twin is in
        /// `wz-capi-pico`'s `key_ids` tests), and the key ids it states: one document gives both
        /// ABIs equal key ids.
        #[cfg(feature = "shared-key-ids")]
        const KEY_IDS_DOCUMENT: &str = r#"{ mode: "peer", zext: { "key-ids": {
            dictionary: [ { id: 40, key: "lab/rig" }, { id: 41, key: "lab/rig/alpha" } ],
            links: [ { locator: "tcp/192.0.2.7:7447", form: "literal" } ] } } }"#;

        #[cfg(feature = "shared-key-ids")]
        fn document_key_ids() -> wz_session_core::shared_key_ids::KeyIdsAtOpen {
            use wz_session_core::policy::KeyWireForm;
            use wz_session_core::shared_key_ids::{KeyIds, KeyIdsAtOpen};

            KeyIdsAtOpen {
                ids: Some(std::sync::Arc::new(
                    KeyIds::new([(40, "lab/rig"), (41, "lab/rig/alpha")]).expect("valid"),
                )),
                links: vec![("tcp/192.0.2.7:7447".to_owned(), KeyWireForm::Literal)],
            }
        }

        /// The document's key ids reach the open whether the document is read whole or its
        /// `zext/key-ids` is inserted, as the member or as its two lists.
        #[cfg(feature = "shared-key-ids")]
        #[test]
        fn a_documents_key_ids_reach_the_open_through_each_door() {
            let dictionary = r#"[ { id: 40, key: "lab/rig" }, { id: 41, key: "lab/rig/alpha" } ]"#;
            let links = r#"[ { locator: "tcp/192.0.2.7:7447", form: "literal" } ]"#;
            let member = format!("{{ dictionary: {dictionary}, links: {links} }}");
            // SAFETY: configs built through the C doors, live until dropped here.
            unsafe {
                let (rc, read) = from_str(KEY_IDS_DOCUMENT);
                assert_eq!(rc, Z_OK);
                let inserted = config_of(&[("zext/key-ids", member.as_str())]);
                let by_list = config_of(&[
                    ("zext/key-ids/dictionary", dictionary),
                    ("zext/key-ids/links", links),
                ]);
                for (cfg, door) in [
                    (&read, "zc_config_from_str"),
                    (&inserted, "the member inserted"),
                    (&by_list, "the lists inserted"),
                ] {
                    assert_eq!(key_ids_at_open(cfg), Some(document_key_ids()), "{door}");
                }
                for cfg in [read, inserted, by_list] {
                    z_config_drop((&mut { cfg } as *mut z_owned_config_t).cast());
                }
            }
        }

        /// A refused part of `zext/key-ids` is taken by the insert door and refused at the open, in
        /// the list that refuses the member's policies.
        #[cfg(feature = "shared-key-ids")]
        #[test]
        fn a_refused_key_ids_member_refuses_the_open() {
            // SAFETY: a config built through the C doors, live until dropped here.
            unsafe {
                let cfg = config_of(&[(
                    "zext/key-ids/dictionary",
                    r#"[ { id: 0, key: "lab/rig" } ]"#,
                )]);
                assert_eq!(key_ids_at_open(&cfg), None);
                assert_eq!(resolved_at_open(&cfg), None);
                z_config_drop((&mut { cfg } as *mut z_owned_config_t).cast());
            }
        }

        /// A build without the capability refuses `zext/key-ids` at the open by name.
        #[cfg(not(feature = "shared-key-ids"))]
        #[test]
        fn a_key_ids_member_is_refused_at_the_open_without_the_capability() {
            // SAFETY: a config built through the C doors, live until dropped here.
            unsafe {
                let cfg = config_of(&[(
                    "zext/key-ids/dictionary",
                    r#"[ { id: 40, key: "lab/rig" } ]"#,
                )]);
                assert_eq!(resolved_at_open(&cfg), None);
                z_config_drop((&mut { cfg } as *mut z_owned_config_t).cast());
            }
        }
    }
}
