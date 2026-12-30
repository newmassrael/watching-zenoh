// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A file of the host read whole into the heap, each piece of memory the read takes asked for and
//! its refusal answered: the path's copy the host's call reads and the bytes themselves.
//! `std::fs` takes the path's copy from the heap the infallible way (on Windows for every path,
//! on a POSIX host for a long one), so a library that opens a file through it ends its program
//! when the heap is full, where its caller was to be told.

use alloc::vec::Vec;
use core::mem::MaybeUninit;

use crate::wipe_room;

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix::File;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows::File;

/// Why a file was not read whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadRefused {
    /// The path names no file that opens, or the file does not read to its end: the system's own
    /// number for it (`errno`, `GetLastError`'s bit for bit), 0 where the system gave none.
    Unreadable(i32),
    /// The file holds more bytes than the read's bound.
    PastBound,
    /// The heap has no room for the path's copy or for the file's bytes.
    NoMemory,
}

/// The bytes of the file at `path`, at most `most` of them: the read stops one byte past `most`,
/// so a larger file is refused after no more than that. The path is opened as `std::fs` opens it:
/// its bytes as they are on a POSIX host, and on Windows as the UTF-8 it is, through the wide API,
/// a path longer than that API's plain form takes included.
pub fn read(path: &str, most: usize) -> Result<Vec<u8>, ReadRefused> {
    whole(File::open(path)?, most)
}

/// [`read`] of a path named as the C library's `fopen` names a file: on Windows its bytes are in
/// the process's ANSI code page, where a program in C would write them; on a POSIX host it is
/// [`read`].
pub fn read_as_fopen(path: &str, most: usize) -> Result<Vec<u8>, ReadRefused> {
    whole(File::open_as_fopen(path)?, most)
}

/// The least room a read of the file is made with, as the bytes grow.
const ROOM: usize = 512;

/// The bytes read so far. A file may hold a private key, so the block they lie in is wiped before
/// it is given back: as they grow out of it, and where the read is refused.
struct Growing(Vec<u8>);

impl Growing {
    /// Room for [`ROOM`] bytes past those read. The bytes are copied to a larger block here, as a
    /// `Vec` that grows leaves its old block as it was.
    fn make_room(&mut self) -> Result<(), ReadRefused> {
        let len = self.0.len();
        if self.0.capacity().saturating_sub(len) >= ROOM {
            return Ok(());
        }
        let mut larger = Vec::new();
        larger
            .try_reserve_exact(len.saturating_add(len.max(ROOM)))
            .map_err(|_| ReadRefused::NoMemory)?;
        larger.extend_from_slice(&self.0);
        *self = Self(larger);
        Ok(())
    }
}

impl Drop for Growing {
    fn drop(&mut self) {
        self.0.clear();
        wipe_room(self.0.spare_capacity_mut());
    }
}

/// The bytes of `file` from where it stands to its end, at most `most`.
fn whole(mut file: File, most: usize) -> Result<Vec<u8>, ReadRefused> {
    let mut growing = Growing(Vec::new());
    loop {
        growing.make_room()?;
        let bytes = &mut growing.0;
        let left = most.saturating_add(1).saturating_sub(bytes.len());
        let got = file.read(bytes.spare_capacity_mut(), left)?;
        if got == 0 {
            return Ok(core::mem::take(bytes));
        }
        let len = bytes.len().saturating_add(got);
        // SAFETY: the read wrote `got` bytes at the start of the spare capacity, which holds them.
        unsafe { bytes.set_len(len) };
        if len > most {
            return Err(ReadRefused::PastBound);
        }
    }
}

/// `path`'s `units` and the NUL the host's call ends a name at, or the refusal: a path that holds
/// a NUL names no file. The units are no more than the path's bytes.
fn name_of<U: Default>(path: &str, units: impl Iterator<Item = U>) -> Result<Vec<U>, ReadRefused> {
    if path.as_bytes().contains(&0) {
        return Err(ReadRefused::Unreadable(0));
    }
    let mut name = Vec::new();
    name.try_reserve_exact(path.len().saturating_add(1))
        .map_err(|_| ReadRefused::NoMemory)?;
    name.extend(units.chain(core::iter::once(U::default())));
    Ok(name)
}

/// The units from which a Windows path, its NUL counted, must be in its verbatim form to open
/// (`MAX_PATH`).
#[cfg(any(windows, test))]
const MAX_PATH: usize = 260;

/// Whether `name` is already in a form Windows resolves no further: verbatim (`\\?\`), an object's
/// own name (`\??\`) or a device's (`\\.\`).
#[cfg(any(windows, test))]
fn is_resolved(name: &[u16]) -> bool {
    [r"\\?\", r"\??\", r"\\.\"]
        .iter()
        .any(|form| name.iter().copied().take(4).eq(form.encode_utf16()))
}

/// The verbatim form of the whole path `full` (`GetFullPathNameW`'s, without its NUL), ended by a
/// NUL: `\\?\` before a drive's path and `\\?\UNC\` in place of a share's `\\`. `None` for a path
/// the plain form opens.
#[cfg(any(windows, test))]
fn verbatim(full: &[u16]) -> Result<Option<Vec<u16>>, ReadRefused> {
    if full.len() < MAX_PATH - 1 || is_resolved(full) {
        return Ok(None);
    }
    let (form, rest) = match full.strip_prefix(&[u16::from(b'\\'); 2]) {
        Some(share) => (r"\\?\UNC\", share),
        None => (r"\\?\", full),
    };
    let mut name = Vec::new();
    name.try_reserve_exact(form.len().saturating_add(rest.len()).saturating_add(1))
        .map_err(|_| ReadRefused::NoMemory)?;
    name.extend(form.encode_utf16());
    name.extend_from_slice(rest);
    name.push(0);
    Ok(Some(name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::string::String;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    /// A whole path of `start` that is `units` long.
    fn of_units(start: &str, units: usize) -> String {
        let mut path = String::from(start);
        while path.len() < units {
            path.push('a');
        }
        path
    }

    /// A path is put in its verbatim form from the length the plain form no longer opens, a
    /// drive's path after the prefix and a share's after the share's own, and a path already
    /// resolved stays as it is at any length. Turned red by the bound moved by one, by a share
    /// put after a drive's prefix, or by a prefix put before a path that has one.
    #[test]
    fn a_windows_path_too_long_for_the_plain_form_is_made_verbatim() {
        let plain = of_units(r"C:\", MAX_PATH - 2);
        assert_eq!(verbatim(&wide(&plain)), Ok(None));
        let long = of_units(r"C:\", MAX_PATH - 1);
        let mut named = wide(r"\\?\");
        named.extend(wide(&long));
        named.push(0);
        assert_eq!(verbatim(&wide(&long)), Ok(Some(named)));
        let share = of_units(r"\\host\share\", MAX_PATH);
        let mut named = wide(r"\\?\UNC\");
        named.extend(wide(share.trim_start_matches('\\')));
        named.push(0);
        assert_eq!(verbatim(&wide(&share)), Ok(Some(named)));
        for form in [r"\\?\", r"\??\", r"\\.\"] {
            let resolved = wide(&of_units(form, MAX_PATH));
            assert!(is_resolved(&resolved), "{form}");
            assert_eq!(verbatim(&resolved), Ok(None), "{form}");
        }
        assert!(!is_resolved(&wide(r"C:\a")) && !is_resolved(&wide("a")));
    }
}
