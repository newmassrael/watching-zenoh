// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A storage volume loaded from a library at run time, as an ordinary [`Volume`].
//!
//! `wz-library-host` opens the library, begins the volume and closes it. This module is what the calls
//! of a volume's table (`wz-volume-abi`) mean to the storage above: a manager registers a loaded
//! volume as it does any other, and strips prefixes, collects garbage and applies wildcard updates
//! over it as over any other.
//!
//! # What is read from memory
//!
//! A store ([`DynamicStore`]) answers reads from a copy it keeps of what its volume holds, since the
//! ABI has a store tell all it holds and no one key of it. A read in the process that wrote the value
//! says nothing of the volume, then. What an earlier process stored reaches this one through
//! [`store_entries`](VolumeTable::store_entries) alone, as the store is made.
//!
//! # Lifetime
//!
//! A store holds the volume it is of, so the volume is closed after the last of its stores was
//! dropped, whichever of them the host lets go of first, and the library is unloaded after that.

use std::collections::BTreeMap;
use std::ffi::{c_int, c_void};
use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use wz_library_abi::{read_sized, Instance, Line, Sink, Text, OK, STATUS_SPACE};
use wz_library_host::{said, OpenError, Opened, Refused, Running, Said};
use wz_session_core::json5;
use wz_session_core::sample::{EncodingHint, TimestampHint};
use wz_storage::storage_backend::{
    History, StorageBackend, StorageInsertionResult, StorageReadError, StorageWriteError,
    StorageWriteResult, StoredData,
};
use wz_storage::storage_config::StorageConfig;
use wz_storage::storage_volume::{Capability, Persistence, Volume, VolumeError};
use wz_volume_abi::{
    StoreConfig, StoredEntry, VolumeCapability, VolumeTable, DELETED, ENTRY_SYMBOL, HISTORY_ALL,
    INSERTED, PERSISTENCE_DURABLE, REPLACED,
};

/// The volume library at `path`, with no volume of it begun.
pub fn load(path: impl AsRef<Path>) -> Result<Opened<VolumeTable>, OpenError> {
    Opened::open(path, ENTRY_SYMBOL)
}

/// The name a [`StorageConfig`] mounts a storage on the library's volume by.
///
/// It is the library's own word and not the operator's, who would give two libraries one name and
/// have a storage hosted by whichever was loaded last.
pub fn declared_id(opened: &Opened<VolumeTable>) -> &str {
    // SAFETY: the library's text, which lives as long as `opened` holds the library.
    unsafe { opened.table().id.as_str() }.unwrap_or_default()
}

/// The calls of a volume's table, each a host needs there.
#[derive(Clone, Copy)]
struct Calls {
    capability: unsafe extern "C" fn(Instance) -> VolumeCapability,
    create_store:
        unsafe extern "C" fn(Instance, *const StoreConfig, Sink<Line>, *mut Instance) -> c_int,
    store_put: unsafe extern "C" fn(Instance, *const StoredEntry) -> c_int,
    store_delete: unsafe extern "C" fn(Instance, *const StoredEntry) -> c_int,
    store_entries: unsafe extern "C" fn(Instance, Sink<StoredEntry>) -> c_int,
    store_drop: unsafe extern "C" fn(Instance),
    /// The one a volume may leave out.
    status: Option<unsafe extern "C" fn(Instance, u32, Text, Text, Sink<Line>) -> c_int>,
}

impl Calls {
    fn of(table: &VolumeTable) -> Option<Self> {
        Some(Self {
            capability: table.capability?,
            create_store: table.create_store?,
            store_put: table.store_put?,
            store_delete: table.store_delete?,
            store_entries: table.store_entries?,
            store_drop: table.store_drop?,
            status: table.status,
        })
    }
}

/// A volume a library runs, usable wherever a [`Volume`] is.
pub struct DynamicVolume {
    id: String,
    path: PathBuf,
    calls: Calls,
    /// Locked for each call on the volume. Its stores hold it unlocked: a store is an instance of
    /// its own, whose calls may overlap the volume's.
    running: Arc<Mutex<Running<VolumeTable>>>,
}

impl std::fmt::Debug for DynamicVolume {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DynamicVolume")
            .field("id", &self.id)
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

impl DynamicVolume {
    /// Begins the volume of `opened` with `config`.
    ///
    /// A refusal leaves no volume: one that would not take its configuration was given nowhere to
    /// keep data, and a storage hosted on it would look durable and keep nothing.
    pub fn open(opened: Opened<VolumeTable>, config: Option<&str>) -> Result<Self, Refused> {
        // An opened table lacks none of them.
        let Some(calls) = Calls::of(opened.table()) else {
            return Err(Refused {
                reason: String::from("its table lacks a call"),
            });
        };
        let id = declared_id(&opened).to_owned();
        let running = opened.begin(&id, config)?;
        Ok(Self {
            path: opened.path().to_path_buf(),
            id,
            calls,
            running: Arc::new(Mutex::new(running)),
        })
    }

    /// The name a [`StorageConfig`] mounts a storage on this volume by.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The file it was loaded from.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The volume, with no other call on it until the guard is dropped.
    fn running(&self) -> MutexGuard<'_, Running<VolumeTable>> {
        // Nothing this side does under the lock leaves the instance half changed.
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What the volume states of itself in the admin space, if it does.
    fn stated(&self) -> Option<String> {
        let status = self.calls.status?;
        let running = self.running();
        let (code, lines) = said(|to| {
            // SAFETY: the table's call on its own instance, which is open and locked; the sink is
            // lent for the call.
            unsafe { status(running.instance(), STATUS_SPACE, Text::NONE, Text::NONE, to) }
        });
        (code == OK).then(|| as_json(&self.id, lines.first()?))?
    }
}

/// The value of a line the volume `id` said, as JSON, or nothing, said to the log, of one that is not.
///
/// It is read and written anew: the space's document has it in its midst, where a value that ends
/// early or late would make another document of it.
fn as_json(id: &str, line: &Said) -> Option<String> {
    let text = std::str::from_utf8(line.value.as_deref()?).ok();
    let json = text
        .and_then(|text| json5::parse(text).ok())
        .and_then(|value| value.to_upstream_value_json_text().ok());
    if json.is_none() {
        log::error!("volume `{id}` states {line:?}, which is no JSON");
    }
    json
}

impl Volume for DynamicVolume {
    fn admin_path(&self) -> Option<String> {
        Some(self.path.display().to_string())
    }

    fn admin_status(&self, _version: &str) -> String {
        self.stated()
            .unwrap_or_else(|| self.capability().to_admin_json())
    }

    fn capability(&self) -> Capability {
        let running = self.running();
        // SAFETY: the table's call on its own instance, which is open and locked.
        let said = unsafe { (self.calls.capability)(running.instance()) };
        Capability {
            // A code this host does not know is read as the lesser promise. Durable decides whether
            // an operator trusts data to the volume, and all versions whether the gate that keeps
            // the newer value is skipped.
            persistence: if said.persistence == PERSISTENCE_DURABLE {
                Persistence::Durable
            } else {
                Persistence::Volatile
            },
            history: if said.history == HISTORY_ALL {
                History::All
            } else {
                History::Latest
            },
        }
    }

    fn create_storage(
        &self,
        config: &mut StorageConfig,
    ) -> Result<Box<dyn StorageBackend + Send>, VolumeError> {
        let history = self.capability().history;
        let asked = StoreConfig {
            size: size_of::<StoreConfig>() as u32,
            name: Text::lend(&config.name),
            key_expr: Text::lend(&config.key_expr),
            strip_prefix: config
                .strip_prefix
                .as_deref()
                .map_or(Text::NONE, Text::lend),
        };
        let mut instance: Instance = ptr::null_mut();
        let running = self.running();
        Refused::unless_ok(|why| {
            // SAFETY: the table's call on its own instance, which is open and locked; what `asked`
            // points at outlives the call.
            unsafe { (self.calls.create_store)(running.instance(), &asked, why, &mut instance) }
        })
        .map_err(|refused| {
            VolumeError::CreateFailed(format!(
                "volume `{}` ({}) refused to make a store for `{}`: {refused}",
                self.id,
                self.path.display(),
                config.name
            ))
        })?;
        drop(running);
        let mut store = DynamicStore {
            storage: config.name.clone(),
            store: Store(instance),
            calls: self.calls,
            mirror: Mirror::new(),
            history,
            _volume: Arc::clone(&self.running),
        };
        store.load_mirror();
        Ok(Box::new(store))
    }
}

/// A store's instance.
struct Store(Instance);

// SAFETY: the ABI lets a store be called from any thread, one call at a time, and the one value that
// has it calls it with itself borrowed.
unsafe impl Send for Store {}

/// What a store holds, by the key in it: none for the value of the storage's own prefix.
type Mirror = BTreeMap<Option<String>, StoredData>;

/// One store of a [`DynamicVolume`], with the copy of what it holds that answers reads.
pub struct DynamicStore {
    /// The storage it was made for.
    storage: String,
    store: Store,
    calls: Calls,
    mirror: Mirror,
    history: History,
    /// The volume, held so that it is closed after the store was dropped.
    _volume: Arc<Mutex<Running<VolumeTable>>>,
}

impl std::fmt::Debug for DynamicStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DynamicStore")
            .field("storage", &self.storage)
            .field("keys", &self.mirror.len())
            .field("history", &self.history)
            .finish_non_exhaustive()
    }
}

/// What [`take`] adds to.
struct Taking<'a> {
    storage: &'a str,
    mirror: &'a mut Mirror,
}

/// Adds one value a store tells to the mirror. One that cannot be served is left out and said, and
/// the rest is asked for still.
///
/// # Safety
/// `ctx` is a [`Taking`] nothing else reaches during the call, and `said` a record that stands for it.
unsafe extern "C" fn take(ctx: *mut c_void, said: *const StoredEntry) -> c_int {
    // SAFETY: the caller's contract; a record says its size in its first field.
    let (taking, entry) = unsafe {
        (
            &mut *ctx.cast::<Taking<'_>>(),
            read_sized(said, (&raw const (*said).size).read()),
        )
    };
    // SAFETY: the record's pointers stand for this call, by the caller's contract.
    match unsafe { row(&entry) } {
        Ok((key, data)) => {
            taking.mirror.insert(key, data);
        }
        Err(why) => log::error!(
            "wz dynamic volume: a value held for storage `{}` is not served: {why}",
            taking.storage
        ),
    }
    OK
}

/// The key and value of a record, or why it cannot be served.
///
/// # Safety
/// What the record points at stands for the call.
unsafe fn row(entry: &StoredEntry) -> Result<(Option<String>, StoredData), &'static str> {
    let bytes = |ptr, len| {
        // SAFETY: the caller's contract.
        unsafe { Text { ptr, len }.bytes() }.map(<[u8]>::to_vec)
    };
    let key = match bytes(entry.key.ptr, entry.key.len) {
        None => None,
        Some(key) => Some(String::from_utf8(key).map_err(|_| "its key is not UTF-8")?),
    };
    let zid = bytes(entry.ts_zid, entry.ts_zid_len).unwrap_or_default();
    let timestamp = TimestampHint::new(entry.ts_time, &zid)
        .ok_or("the id in its timestamp is longer than an id is")?;
    let encoding = (entry.has_encoding != 0).then(|| EncodingHint {
        packed_id: entry.encoding_packed_id,
        schema: bytes(entry.encoding_schema.ptr, entry.encoding_schema.len),
    });
    let data = StoredData {
        payload: bytes(entry.payload, entry.payload_len).unwrap_or_default(),
        encoding,
        timestamp,
    };
    Ok((key, data))
}

/// The record of one value, which points at what it is made of.
fn record(
    key: Option<&str>,
    payload: &[u8],
    encoding: Option<&EncodingHint>,
    timestamp: &TimestampHint,
) -> StoredEntry {
    let zid = timestamp.zid_prefix();
    StoredEntry {
        size: size_of::<StoredEntry>() as u32,
        has_encoding: c_int::from(encoding.is_some()),
        encoding_packed_id: encoding.map_or(0, |encoding| encoding.packed_id),
        ts_time: timestamp.time,
        key: key.map_or(Text::NONE, Text::lend),
        payload: payload.as_ptr(),
        payload_len: payload.len(),
        encoding_schema: encoding
            .and_then(|encoding| encoding.schema.as_deref())
            .map_or(Text::NONE, |schema| Text {
                ptr: schema.as_ptr(),
                len: schema.len(),
            }),
        ts_zid: zid.as_ptr(),
        ts_zid_len: zid.len(),
    }
}

impl DynamicStore {
    /// Makes the mirror what the volume holds and nothing else.
    fn load_mirror(&mut self) {
        self.mirror.clear();
        let mut taking = Taking {
            storage: &self.storage,
            mirror: &mut self.mirror,
        };
        let to = Sink {
            ctx: ptr::from_mut(&mut taking).cast(),
            say: take,
        };
        // SAFETY: the table's call on its own store, which this value has alone; `taking` outlives it
        // and is reached through the sink alone while it runs.
        let code = unsafe { (self.calls.store_entries)(self.store.0, to) };
        if code != OK {
            // The storage is hosted with what was told: refusing it would take away the node an
            // operator reads this from.
            log::error!(
                "wz dynamic volume: the store of `{}` did not tell all it holds (code {code}); \
                 what it left out is not served",
                self.storage
            );
        }
    }
}

impl Drop for DynamicStore {
    fn drop(&mut self) {
        // SAFETY: the table's call on a store it made, once, and none follows it. The volume is closed
        // after this call at the earliest.
        unsafe { (self.calls.store_drop)(self.store.0) };
    }
}

impl StorageBackend for DynamicStore {
    fn put(
        &mut self,
        key: Option<&str>,
        payload: Vec<u8>,
        encoding: Option<EncodingHint>,
        timestamp: TimestampHint,
    ) -> StorageWriteResult {
        let entry = record(key, &payload, encoding.as_ref(), &timestamp);
        // SAFETY: the table's call on its own store, which this value has alone; what `entry` points
        // at outlives it.
        let code = unsafe { (self.calls.store_put)(self.store.0, &entry) };
        // Any other answer says nothing was stored, and what is served is what a volume opened again
        // would tell: a value it did not take would be advertised to peers that can never get it.
        if code != INSERTED && code != REPLACED {
            log::error!(
                "wz dynamic volume: the store of `{}` did not take the value of {key:?} (code \
                 {code}); it keeps what it held",
                self.storage
            );
            return Err(StorageWriteError);
        }
        let data = StoredData {
            payload,
            encoding,
            timestamp,
        };
        // Whether it replaced one is said of what this host serves.
        Ok(match self.mirror.insert(key.map(String::from), data) {
            Some(_) => StorageInsertionResult::Replaced,
            None => StorageInsertionResult::Inserted,
        })
    }

    fn delete(&mut self, key: Option<&str>, timestamp: TimestampHint) -> StorageWriteResult {
        let entry = record(key, &[], None, &timestamp);
        // SAFETY: as in `put`.
        let code = unsafe { (self.calls.store_delete)(self.store.0, &entry) };
        if code != DELETED {
            log::error!(
                "wz dynamic volume: the store of `{}` did not delete {key:?} (code {code}); it \
                 holds it still",
                self.storage
            );
            return Err(StorageWriteError);
        }
        self.mirror.remove(&key.map(String::from));
        Ok(StorageInsertionResult::Deleted)
    }

    fn get(&self, key: Option<&str>) -> Result<Vec<StoredData>, StorageReadError> {
        Ok(self
            .mirror
            .get(&key.map(String::from))
            .cloned()
            .into_iter()
            .collect())
    }

    fn get_all_entries(&self) -> Result<Vec<(Option<String>, TimestampHint)>, StorageReadError> {
        Ok(self
            .mirror
            .iter()
            .map(|(k, v)| (k.clone(), v.timestamp.clone()))
            .collect())
    }

    fn history(&self) -> History {
        self.history
    }
}

#[cfg(test)]
mod tests;
