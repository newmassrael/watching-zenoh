// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A library loaded through the wz library ABI (`wz-library-abi`), from the host's side.
//!
//! What a host may do with a library follows from the type it holds:
//!
//! * [`Opened`]: the library is loaded, its entry passed the gate and its table is copied. Nothing of
//!   it was begun. Its names are there to be read.
//! * [`Running`]: an instance the library began, with the host's table it was handed. Dropping it is
//!   the one way to end the instance, so it is ended once, and nothing calls into one that ended.
//!
//! Each step has its own refusal. A [`LibraryOpenError`] says the file is no library this host runs,
//! where another file may be; [`Refused`] is what the library itself said to the configuration it was
//! given.

#[cfg(test)]
use wz_test_panics as _;

use std::ffi::{c_int, c_void};
use std::fmt;
use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::ptr::{self, NonNull};
use std::sync::Arc;

use libloading::Library;
use wz_library_abi::{
    read_sized, Compatibility, Entry, HostTable, Instance, Line, Sink, Table, Text, LOG_DEBUG,
    LOG_ERROR, LOG_TRACE, LOG_WARN, OK,
};

/// Why a file is no library this host runs. Each one names the file.
#[derive(Debug)]
pub enum LibraryOpenError {
    /// The host's loader refused it: no such file, no library, or one that needs another.
    Load {
        /// The file.
        path: PathBuf,
        /// The loader's words.
        reason: String,
    },
    /// It exports no such entry.
    NoEntry {
        /// The file.
        path: PathBuf,
        /// The symbol looked for.
        symbol: String,
        /// The loader's words.
        reason: String,
    },
    /// Its entry function answered null.
    NullEntry {
        /// The file.
        path: PathBuf,
    },
    /// The gate refused its entry.
    Incompatible {
        /// The file.
        path: PathBuf,
        /// What differs, with both sides' numbers.
        verdict: Compatibility,
    },
    /// Its entry carries a null table.
    NullTable {
        /// The file.
        path: PathBuf,
    },
    /// Its table lacks a field the host cannot do without, or has a text there that is no UTF-8.
    Missing {
        /// The file.
        path: PathBuf,
        /// The field.
        field: &'static str,
    },
}

impl fmt::Display for LibraryOpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Load { path, reason } => {
                write!(f, "{} could not be loaded: {reason}", path.display())
            }
            Self::NoEntry {
                path,
                symbol,
                reason,
            } => write!(f, "{} exports no `{symbol}`: {reason}", path.display()),
            Self::NullEntry { path } => {
                write!(f, "{}'s entry function answered null", path.display())
            }
            Self::Incompatible { path, verdict } => {
                write!(f, "{} does not fit this host: ", path.display())?;
                match verdict {
                    // The gate that answers `Ok` refuses nothing.
                    Compatibility::Ok => f.write_str("nothing differs"),
                    Compatibility::MajorMismatch { host, library } => {
                        write!(f, "it was built for ABI {library}, and the host has {host}")
                    }
                    Compatibility::MinorTooNew { host, library } => write!(
                        f,
                        "it relies on minor {library} of the ABI, and the host has {host}"
                    ),
                    Compatibility::TableTooSmall { first, library } => write!(
                        f,
                        "its table has {library} bytes, and the ABI's first has {first}"
                    ),
                    Compatibility::AlignMismatch { host, library } => write!(
                        f,
                        "its table is aligned to {library} bytes, and the host's to {host}"
                    ),
                }
            }
            Self::NullTable { path } => {
                write!(f, "{}'s entry carries a null table", path.display())
            }
            Self::Missing { path, field } => {
                write!(f, "{} states no usable `{field}`", path.display())
            }
        }
    }
}

impl std::error::Error for LibraryOpenError {}

/// What a library said when it refused a call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    /// Its reason, or the number it answered where it gave none.
    pub reason: String,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.reason)
    }
}

impl std::error::Error for Refused {}

impl Refused {
    /// Makes a call that says lines to the sink it is handed, and reads its answer: what it said, or
    /// that as the reason where it refuses.
    pub fn unless_ok(call: impl FnOnce(Sink<Line>) -> c_int) -> Result<Vec<Said>, Self> {
        /// Keeps one line.
        unsafe extern "C" fn take(ctx: *mut c_void, line: *const Line) -> c_int {
            // SAFETY: `ctx` is the list below, which outlives the call and is reached through this
            // pointer alone while it runs; the line is the library's, lent for this call, and says
            // its size in its first field.
            unsafe {
                let line = read_sized(line, (&raw const (*line).size).read());
                (*ctx.cast::<Vec<Said>>()).push(Said {
                    key: line.key.bytes().map(<[u8]>::to_vec),
                    value: line.value.bytes().map(<[u8]>::to_vec),
                });
            }
            OK
        }
        let mut lines: Vec<Said> = Vec::new();
        let code = call(Sink {
            ctx: ptr::from_mut(&mut lines).cast(),
            say: take,
        });
        if code == OK {
            return Ok(lines);
        }
        let reasons: Vec<_> = lines
            .iter()
            .filter_map(|line| line.value.as_deref().map(String::from_utf8_lossy))
            .filter(|reason| !reason.is_empty())
            .collect();
        let reason = if reasons.is_empty() {
            format!("it gave no reason (code {code})")
        } else {
            reasons.join("; ")
        };
        Err(Self { reason })
    }
}

/// A line a library said, copied out of the call. A text it did not state is `None`, and one it did
/// is not known to be UTF-8.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said {
    pub key: Option<Vec<u8>>,
    pub value: Option<Vec<u8>>,
}

/// The call that begins an instance, as a table answers it.
type Begin = unsafe extern "C" fn(*const HostTable, Text, Sink<Line>, *mut Instance) -> c_int;
/// The call that ends one.
type End = unsafe extern "C" fn(Instance);

/// A library whose entry passed the gate, with the table it stated. Its clones are one library, which
/// stays loaded until the last of them and of what it runs is dropped.
pub struct Opened<T> {
    loaded: Arc<Loaded<T>>,
}

/// What [`Opened`] shares. The library is the last field, so it goes after the table that names it.
struct Loaded<T> {
    table: T,
    begin: Begin,
    end: End,
    path: PathBuf,
    _library: Library,
}

impl<T> Clone for Opened<T> {
    fn clone(&self) -> Self {
        Self {
            loaded: Arc::clone(&self.loaded),
        }
    }
}

impl<T> fmt::Debug for Opened<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Opened").field(&self.loaded.path).finish()
    }
}

impl<T: Table> Opened<T> {
    /// The library at `path`, whose entry is `symbol` (NUL-terminated, as `dlsym` takes it).
    ///
    /// Loading runs the library's initialisers, which is code of a file the caller names: that is the
    /// trust in it. Nothing else of it runs before the gate but its entry, which only answers an
    /// address.
    pub fn open(path: impl AsRef<Path>, symbol: &[u8]) -> Result<Self, LibraryOpenError> {
        let path = path.as_ref().to_path_buf();
        // SAFETY: the caller names the file, whose initialisers run.
        match unsafe { Library::new(&path) } {
            Ok(library) => Self::from_library(library, path, symbol),
            Err(error) => Err(LibraryOpenError::Load {
                path,
                reason: error.to_string(),
            }),
        }
    }

    /// A library that was loaded from `path` already.
    pub fn from_library(
        library: Library,
        path: PathBuf,
        symbol: &[u8],
    ) -> Result<Self, LibraryOpenError> {
        // SAFETY: every kind's entry has this signature under its symbol. Were the library to export
        // something else there, the gate is what stands before it.
        let entry =
            match unsafe { library.get::<unsafe extern "C" fn() -> *const Entry<T>>(symbol) } {
                // SAFETY: the entry function answers an address and does nothing else.
                Ok(entry) => unsafe { entry() },
                Err(error) => {
                    let symbol = symbol.strip_suffix(b"\0").unwrap_or(symbol);
                    return Err(LibraryOpenError::NoEntry {
                        path,
                        symbol: String::from_utf8_lossy(symbol).into_owned(),
                        reason: error.to_string(),
                    });
                }
            };
        // SAFETY: the address the library's own entry function answered.
        unsafe { Self::judged(entry, library, path) }
    }

    /// The library whose entry function answered `entry`.
    ///
    /// # Safety
    /// `entry` is null or names an entry that lives as long as `library` is loaded, whose table does
    /// too where the entry's numbers pass the gate.
    unsafe fn judged(
        entry: *const Entry<T>,
        library: Library,
        path: PathBuf,
    ) -> Result<Self, LibraryOpenError> {
        // SAFETY: the caller's contract. Only the entry's own fields are read before the gate.
        let Some(entry) = (unsafe { entry.as_ref() }) else {
            return Err(LibraryOpenError::NullEntry { path });
        };
        let verdict = entry.compatibility();
        if verdict != Compatibility::Ok {
            return Err(LibraryOpenError::Incompatible { path, verdict });
        }
        if entry.table.is_null() {
            return Err(LibraryOpenError::NullTable { path });
        }
        // SAFETY: the gate passed, and the table is not null.
        let table = unsafe { entry.read() };
        // SAFETY: the texts are the loaded library's, as the entry's table has them.
        if let Some(field) = unsafe { table.missing() } {
            return Err(LibraryOpenError::Missing { path, field });
        }
        // A table that is missing nothing has both, so the name is one no library is refused by.
        let (Some(begin), Some(end)) = (table.begin(), table.end()) else {
            let field = "call that begins or ends an instance";
            return Err(LibraryOpenError::Missing { path, field });
        };
        Ok(Self {
            loaded: Arc::new(Loaded {
                table,
                begin,
                end,
                path,
                _library: library,
            }),
        })
    }

    /// Begins an instance with `config`. Its log lines are told under `name`.
    pub fn begin(&self, name: &str, config: Option<&str>) -> Result<Running<T>, Refused> {
        let host = Host::of(name);
        let mut instance: Instance = ptr::null_mut();
        Refused::unless_ok(|why| {
            // SAFETY: the table's own call. The host's table stands until `host` is dropped, which a
            // refusal does after the call, and an instance after its end; the rest is this call's.
            unsafe {
                (self.loaded.begin)(
                    host.table(),
                    config.map_or(Text::NONE, Text::lend),
                    why,
                    &mut instance,
                )
            }
        })?;
        Ok(Running {
            instance,
            _host: host,
            opened: self.clone(),
        })
    }
}

impl<T> Opened<T> {
    /// The library's table. Its texts are the library's, and live as long as this value does.
    pub fn table(&self) -> &T {
        &self.loaded.table
    }

    /// The file it was loaded from, as the one who loaded it names it.
    pub fn path(&self) -> &Path {
        &self.loaded.path
    }
}

/// An instance a library began. Dropping it ends the instance, once, and only then lets go of the
/// host's table the library was handed and of the library.
///
/// Calls on one instance must not overlap, so this value is shared between threads behind a lock.
pub struct Running<T> {
    instance: Instance,
    _host: Host,
    opened: Opened<T>,
}

// SAFETY: the ABI lets an instance be called from any thread, one call at a time, and the host's table
// is read-only and owned by this value. The table and the library are `Send` and shared as such. The
// value is not `Sync`: two threads with a reference to it could call the instance at once.
unsafe impl<T: Send + Sync> Send for Running<T> {}

impl<T> Running<T> {
    /// The instance, for the calls of [`Opened::table`].
    pub fn instance(&self) -> Instance {
        self.instance
    }

    /// The library it is of.
    pub fn opened(&self) -> &Opened<T> {
        &self.opened
    }
}

impl<T> fmt::Debug for Running<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Running").field(&self.opened).finish()
    }
}

impl<T> Drop for Running<T> {
    fn drop(&mut self) {
        // SAFETY: the library began the instance, no call of it runs while this value is borrowed for
        // its end, and none follows. The host's table and the library go after this call.
        unsafe { (self.opened.loaded.end)(self.instance) };
    }
}

/// The host's table of one instance and what its context names, at one address for as long as the
/// library may hold it.
struct Host(NonNull<Offered>);

struct Offered {
    table: HostTable,
    /// Whose lines the log writes.
    name: String,
}

impl Host {
    fn of(name: &str) -> Self {
        let offered = Box::into_raw(Box::new(Offered {
            table: HostTable {
                size: size_of::<HostTable>() as u32,
                ctx: ptr::null_mut(),
                log: Some(log),
            },
            name: name.to_owned(),
        }));
        // SAFETY: just made, and named by nobody else yet.
        unsafe {
            (*offered).table.ctx = offered.cast();
            Self(NonNull::new_unchecked(offered))
        }
    }

    /// The address a library is handed.
    fn table(&self) -> *const HostTable {
        // SAFETY: the value lives until this one is dropped.
        unsafe { &raw const (*self.0.as_ptr()).table }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        // SAFETY: made of a `Box` in `of`, and dropped once. The library's calls are over.
        drop(unsafe { Box::from_raw(self.0.as_ptr()) });
    }
}

/// The body of [`HostTable::log`].
unsafe extern "C" fn log(ctx: *mut c_void, level: u32, text: Text) {
    // SAFETY: the ABI has the library hand back the context of a table that stands, which nothing
    // writes while it does, and lend the text for this call.
    let (name, text) = unsafe { (&(*ctx.cast::<Offered>()).name, text.bytes()) };
    let text = String::from_utf8_lossy(text.unwrap_or_default());
    match level {
        LOG_ERROR => tracing::error!("`{name}`: {text}"),
        LOG_WARN => tracing::warn!("`{name}`: {text}"),
        LOG_DEBUG => tracing::debug!("`{name}`: {text}"),
        LOG_TRACE => tracing::trace!("`{name}`: {text}"),
        _ => tracing::info!("`{name}`: {text}"),
    }
}

#[cfg(all(test, unix))]
mod tests;
