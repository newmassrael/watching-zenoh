// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A real loadable storage volume, written the way a third party would write one.
//!
//! Its whole dependency list is the ABI's two crates: `wz-library-abi`, which every loaded
//! library shares, and `wz-volume-abi`. That is the demonstration: they are sufficient to author a
//! volume, with no session, no runtime and no wz internals behind it. If this file ever needs
//! another wz crate to compile, the ABI has leaked and the leak is the bug.
//!
//! ## Why it is durable
//!
//! The host keeps an in-memory read mirror over any backend, because the in-tree
//! `StorageBackend::get` returns a BORROWED value and a store that deserialised
//! on every read could not satisfy that borrow. A consequence is that a volatile
//! volume's proof is weak: every read inside one process is answered by the
//! host's mirror, so "the host called through the table of calls" and "the host answered
//! itself" look identical.
//!
//! Surviving a PROCESS restart is not like that. Only the `.so` can supply a
//! value the previous process stored, and it can only reach the new host through
//! `store_entries`. So this volume writes one file per key under the root the
//! host opens it with, and the witness discriminates on the restart.
//!
//! ## Format
//!
//! One file per key: `k<hex-of-utf8-key>.wzv`, or `r.wzv` for the mount-root
//! slot. Hex because a key legally contains `/`, and a distinct one-letter prefix
//! because the root slot is the ABSENCE of a key rather than the empty key —
//! encoding it as empty hex would make the two indistinguishable, and hex digits
//! can never collide with `r`.
//!
//! Each file is a little-endian record of the fields
//! [`wz_volume_abi::StoredEntry`] carries. Writes go to a temp file and are
//! renamed into place, so a reader never observes a half-written value.
//!
//! ## Observability, out of band
//!
//! [`wz_volume_example_puts`] and [`wz_volume_example_creates`] are exported
//! counters that are deliberately NOT in the table of calls. A test that read them
//! THROUGH the table of calls would be asking the mechanism under test to vouch for
//! itself; resolving a separate symbol makes the count evidence about the table of calls
//! rather than evidence from it.

#[cfg(test)]
use wz_test_panics as _;

use std::ffi::c_int;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use wz_library_abi::{read_sized, Entry, HostTable, Instance, Line, Sink, Text, ERR, LOG_INFO, OK};
use wz_volume_abi::{
    StoreConfig, StoredEntry, VolumeCapability, VolumeTable, DELETED, HISTORY_LATEST, INSERTED,
    PERSISTENCE_DURABLE, REPLACED,
};

/// Times `store_put` completed a write. Read via [`wz_volume_example_puts`].
static PUTS: AtomicU32 = AtomicU32::new(0);
/// Times `create_store` handed back a live store.
static CREATES: AtomicU32 = AtomicU32::new(0);

/// One open volume: the directory its stores live under. The host may open several of one library.
struct Volume {
    root: PathBuf,
    /// The host's table, which stands until the volume is closed.
    host: *const HostTable,
}

/// One live store: the directory the keys of one hosted storage live under.
struct Store {
    dir: PathBuf,
}

/// Writes one line to the host's log.
///
/// # Safety
/// `host` is the table the host hands `open`, of a volume that is not closed.
unsafe fn tell(host: *const HostTable, level: u32, line: &str) {
    // SAFETY: the caller's contract; a table says its size in its first field.
    let host = unsafe { read_sized(host, (&raw const (*host).size).read()) };
    if let Some(log) = host.log {
        // SAFETY: the host's, called while its table stands.
        unsafe { log(host.ctx, level, Text::lend(line)) };
    }
}

/// Says `reason` to the host and refuses.
///
/// # Safety
/// `why` is the sink of a call that has not returned.
unsafe fn refuse(why: Sink<Line>, reason: &str) -> c_int {
    let line = Line {
        size: size_of::<Line>() as u32,
        key: Text::NONE,
        value: Text::lend(reason),
    };
    // SAFETY: the caller's contract; the line outlives the call.
    unsafe { (why.say)(why.ctx, &line) };
    ERR
}

/// Opens a volume over the directory `config` names.
///
/// One with nowhere to write is refused: who asks for this volume asks for durability, and one that
/// quietly kept nothing would be found out by the loss.
unsafe extern "C" fn open(
    host: *const HostTable,
    config: Text,
    why: Sink<Line>,
    out: *mut Instance,
) -> c_int {
    // SAFETY: the host's text, of this call.
    let root = unsafe { config.as_str() }.map_or("", str::trim);
    if root.is_empty() {
        // SAFETY: this call's sink.
        return unsafe { refuse(why, "the configuration names no directory") };
    }
    if let Err(error) = fs::create_dir_all(root) {
        // SAFETY: this call's sink.
        return unsafe { refuse(why, &format!("{root} cannot be made: {error}")) };
    }
    // SAFETY: the table of the volume being opened.
    unsafe { tell(host, LOG_INFO, &format!("opened over {root}")) };
    let volume = Box::new(Volume {
        root: PathBuf::from(root),
        host,
    });
    // SAFETY: `out` is the host's place for the instance.
    unsafe { out.write(Box::into_raw(volume).cast()) };
    OK
}

/// Closes a volume.
unsafe extern "C" fn close(volume: Instance) {
    // SAFETY: `open` made it of a `Box`, and the host closes it once.
    let volume = unsafe { Box::from_raw(volume.cast::<Volume>()) };
    // SAFETY: the host's table stands until this call returns.
    unsafe {
        tell(
            volume.host,
            LOG_INFO,
            &format!("closed over {}", volume.root.display()),
        );
    }
}

/// Durable: a volume that is open has somewhere to write.
unsafe extern "C" fn capability(_volume: Instance) -> VolumeCapability {
    VolumeCapability {
        persistence: PERSISTENCE_DURABLE,
        history: HISTORY_LATEST,
    }
}

/// `k<hex>` for a key, `r` for the mount-root slot; see the module doc.
fn file_stem(key: Option<&str>) -> String {
    match key {
        None => String::from("r"),
        Some(k) => {
            let mut s = String::with_capacity(1 + k.len() * 2);
            s.push('k');
            for b in k.as_bytes() {
                s.push(char::from_digit((b >> 4) as u32, 16).unwrap_or('0'));
                s.push(char::from_digit((b & 0x0f) as u32, 16).unwrap_or('0'));
            }
            s
        }
    }
}

/// Inverse of [`file_stem`]: `Some(None)` is the root slot, `None` is "not one of
/// ours" (a stray file, which is skipped rather than guessed at).
fn key_from_stem(stem: &str) -> Option<Option<String>> {
    let mut chars = stem.chars();
    match chars.next()? {
        'r' if chars.next().is_none() => Some(None),
        'k' => {
            let hex: Vec<char> = chars.collect();
            if !hex.len().is_multiple_of(2) {
                return None;
            }
            let mut bytes = Vec::with_capacity(hex.len() / 2);
            for pair in hex.chunks(2) {
                let hi = pair[0].to_digit(16)?;
                let lo = pair[1].to_digit(16)?;
                bytes.push((hi * 16 + lo) as u8);
            }
            String::from_utf8(bytes).ok().map(Some)
        }
        _ => None,
    }
}

/// A length-prefixed byte block.
fn put_block(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(bytes);
}

/// Read a length-prefixed byte block, advancing `at`.
fn take_block<'a>(buf: &'a [u8], at: &mut usize) -> Option<&'a [u8]> {
    let end = at.checked_add(4)?;
    let len = u32::from_le_bytes(buf.get(*at..end)?.try_into().ok()?) as usize;
    let body_end = end.checked_add(len)?;
    let body = buf.get(end..body_end)?;
    *at = body_end;
    Some(body)
}

/// What a file says of the value's encoding. A schema that is empty is not one that is absent.
const NO_ENCODING: u8 = 0;
const ENCODING: u8 = 1;
const ENCODING_WITH_SCHEMA: u8 = 2;

/// Serialise one value, its fields in the order [`decode`] reads them.
fn encode(entry: &StoredEntry, value: &Lent<'_>) -> Vec<u8> {
    let mut out = Vec::with_capacity(value.payload.len() + value.zid.len() + 32);
    out.extend_from_slice(&entry.ts_time.to_le_bytes());
    put_block(&mut out, value.zid);
    out.push(match (entry.has_encoding != 0, value.schema) {
        (false, _) => NO_ENCODING,
        (true, None) => ENCODING,
        (true, Some(_)) => ENCODING_WITH_SCHEMA,
    });
    out.extend_from_slice(&entry.encoding_packed_id.to_le_bytes());
    put_block(&mut out, value.schema.unwrap_or_default());
    put_block(&mut out, value.payload);
    out
}

/// One decoded value, borrowed of the file's bytes.
struct Decoded<'a> {
    ts_time: u64,
    zid: &'a [u8],
    has_encoding: bool,
    packed_id: u32,
    schema: Option<&'a [u8]>,
    payload: &'a [u8],
}

fn decode(buf: &[u8]) -> Option<Decoded<'_>> {
    let mut at = 0usize;
    let ts_time = u64::from_le_bytes(buf.get(0..8)?.try_into().ok()?);
    at += 8;
    let zid = take_block(buf, &mut at)?;
    let encoding = *buf.get(at)?;
    at += 1;
    let end = at.checked_add(4)?;
    let packed_id = u32::from_le_bytes(buf.get(at..end)?.try_into().ok()?);
    at = end;
    let schema = take_block(buf, &mut at)?;
    let payload = take_block(buf, &mut at)?;
    Some(Decoded {
        ts_time,
        zid,
        has_encoding: encoding != NO_ENCODING,
        packed_id,
        schema: (encoding == ENCODING_WITH_SCHEMA).then_some(schema),
        payload,
    })
}

/// Write `bytes` to `path` via a temp file + rename, so a concurrent reader sees
/// either the old value or the new one and never a partial record.
fn write_atomically(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut tmp = path.to_path_buf();
    tmp.set_extension("wzv.tmp");
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)
}

/// A store's file for `key`.
fn key_path(dir: &Path, key: Option<&str>) -> PathBuf {
    dir.join(format!("{}.wzv", file_stem(key)))
}

/// Makes one store under the volume's root.
unsafe extern "C" fn create_store(
    volume: Instance,
    config: *const StoreConfig,
    why: Sink<Line>,
    out: *mut Instance,
) -> c_int {
    // SAFETY: `open` made the volume, and it is not closed.
    let volume = unsafe { &*volume.cast::<Volume>() };
    // SAFETY: the host's record, of this call, which says its size in its first field.
    let config = unsafe { read_sized(config, (&raw const (*config).size).read()) };
    // SAFETY: the host's text, of this call.
    let Some(name) = (unsafe { config.name.as_str() }) else {
        // SAFETY: this call's sink.
        return unsafe { refuse(why, "the storage states no name") };
    };
    // The storage NAME picks the subdirectory, so two storages on one volume do
    // not share a key space. Non-alphanumerics are mapped rather than rejected:
    // the name arrives over the wire, and a volume that panics on an odd byte is
    // a volume a foreign client can take down.
    let safe: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let dir = volume.root.join(safe);
    if let Err(error) = fs::create_dir_all(&dir) {
        // SAFETY: this call's sink.
        return unsafe { refuse(why, &format!("{} cannot be made: {error}", dir.display())) };
    }
    CREATES.fetch_add(1, Ordering::SeqCst);
    // SAFETY: `out` is the host's place for the instance.
    unsafe { out.write(Box::into_raw(Box::new(Store { dir })).cast()) };
    OK
}

/// What a record of the host points at, lent for one call.
struct Lent<'a> {
    key: Option<&'a str>,
    payload: &'a [u8],
    zid: &'a [u8],
    schema: Option<&'a [u8]>,
}

/// The `len` bytes at `from`, which may be null where there are none.
///
/// # Safety
/// As [`Text::bytes`]'s.
unsafe fn lent_bytes<'a>(from: *const u8, len: usize) -> &'a [u8] {
    // SAFETY: the caller's contract.
    unsafe { Text { ptr: from, len }.bytes() }.unwrap_or_default()
}

/// The host's record and what it points at, or `None` where the key is no UTF-8: a value kept under
/// another key than its own is worse than one refused.
///
/// # Safety
/// `entry` is the host's, of a call that has not returned.
unsafe fn read_entry<'a>(entry: *const StoredEntry) -> Option<(StoredEntry, Lent<'a>)> {
    // SAFETY: the caller's contract, for the record, which says its size in its first field, and for
    // what it points at.
    unsafe {
        let entry = read_sized(entry, (&raw const (*entry).size).read());
        let key = match entry.key.bytes() {
            None => None,
            Some(bytes) => Some(std::str::from_utf8(bytes).ok()?),
        };
        let lent = Lent {
            key,
            payload: lent_bytes(entry.payload, entry.payload_len),
            zid: lent_bytes(entry.ts_zid, entry.ts_zid_len),
            schema: entry.encoding_schema.bytes(),
        };
        Some((entry, lent))
    }
}

/// Stores one value.
unsafe extern "C" fn store_put(store: Instance, entry: *const StoredEntry) -> c_int {
    // SAFETY: `create_store` made the store, and it is not dropped; the record is this call's.
    let (store, read) = unsafe { (&*store.cast::<Store>(), read_entry(entry)) };
    let Some((entry, value)) = read else {
        return ERR;
    };
    let path = key_path(&store.dir, value.key);
    let existed = path.exists();
    if write_atomically(&path, &encode(&entry, &value)).is_err() {
        return ERR;
    }
    PUTS.fetch_add(1, Ordering::SeqCst);
    if existed {
        REPLACED
    } else {
        INSERTED
    }
}

/// Deletes one key.
unsafe extern "C" fn store_delete(store: Instance, entry: *const StoredEntry) -> c_int {
    // SAFETY: as `store_put`'s.
    let (store, read) = unsafe { (&*store.cast::<Store>(), read_entry(entry)) };
    let Some((_, value)) = read else {
        return ERR;
    };
    match fs::remove_file(key_path(&store.dir, value.key)) {
        Ok(()) => DELETED,
        // An absent key is still Deleted; anything else is a real I/O failure.
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => DELETED,
        Err(_) => ERR,
    }
}

/// Tells every value the store holds.
unsafe extern "C" fn store_entries(store: Instance, to: Sink<StoredEntry>) -> c_int {
    // SAFETY: `create_store` made the store, and it is not dropped.
    let store = unsafe { &*store.cast::<Store>() };
    let Ok(entries) = fs::read_dir(&store.dir) else {
        return ERR;
    };
    for dirent in entries.flatten() {
        let path = dirent.path();
        // Only this volume's own records, and only well-formed ones. A stray
        // file is SKIPPED rather than reported as an empty value: inventing a
        // key the host never stored would be worse than losing a file nobody
        // wrote through this ABI.
        if path.extension().and_then(|e| e.to_str()) != Some("wzv") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let Some(key) = key_from_stem(stem) else {
            continue;
        };
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        let Some(value) = decode(&bytes) else {
            continue;
        };
        let entry = StoredEntry {
            size: size_of::<StoredEntry>() as u32,
            has_encoding: c_int::from(value.has_encoding),
            encoding_packed_id: value.packed_id,
            ts_time: value.ts_time,
            key: key.as_deref().map_or(Text::NONE, Text::lend),
            payload: value.payload.as_ptr(),
            payload_len: value.payload.len(),
            encoding_schema: value.schema.map_or(Text::NONE, |schema| Text {
                ptr: schema.as_ptr(),
                len: schema.len(),
            }),
            ts_zid: value.zid.as_ptr(),
            ts_zid_len: value.zid.len(),
        };
        // SAFETY: the host's sink, of this call; what the record points at outlives it.
        if unsafe { (to.say)(to.ctx, &entry) } != OK {
            return ERR;
        }
    }
    OK
}

/// Drops a store. Its files stay.
unsafe extern "C" fn store_drop(store: Instance) {
    // SAFETY: `create_store` made it of a `Box`, and the host drops it once.
    drop(unsafe { Box::from_raw(store.cast::<Store>()) });
}

static TABLE: VolumeTable = VolumeTable {
    id: Text::from_static("wzvol_example"),
    name: Text::from_static("wz-volume-example (durable file volume)"),
    version: Text::from_static(env!("CARGO_PKG_VERSION")),
    long_version: Text::NONE,
    open: Some(open),
    close: Some(close),
    capability: Some(capability),
    create_store: Some(create_store),
    store_put: Some(store_put),
    store_delete: Some(store_delete),
    store_entries: Some(store_entries),
    store_drop: Some(store_drop),
};

static ENTRY: Entry<VolumeTable> = Entry::new(&TABLE);

/// The one symbol the host resolves ([`wz_volume_abi::ENTRY_SYMBOL`]).
#[no_mangle]
pub extern "C" fn wz_volume_entry() -> *const Entry<VolumeTable> {
    &ENTRY
}

/// Out-of-band witness: how many values this volume has written.
///
/// Deliberately NOT part of the table of calls — see the module doc.
///
/// # Safety
/// Reads a `static` atomic; safe to call from any thread at any time.
#[no_mangle]
pub unsafe extern "C" fn wz_volume_example_puts() -> u32 {
    PUTS.load(Ordering::SeqCst)
}

/// Out-of-band witness: how many stores this volume has created.
///
/// # Safety
/// As [`wz_volume_example_puts`].
#[no_mangle]
pub unsafe extern "C" fn wz_volume_example_creates() -> u32 {
    CREATES.load(Ordering::SeqCst)
}
