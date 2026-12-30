// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A file opened and read by the Win32 calls.

use alloc::vec::Vec;
use core::ptr;

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_BROKEN_PIPE, GENERIC_READ, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileA, CreateFileW, GetFullPathNameW, ReadFile, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};

use super::{MaybeUninit, ReadRefused};

/// What another program may do with the file while it is read: anything, as `std::fs` opens one.
const SHARED: u32 = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;

/// An open file, closed when dropped.
pub(super) struct File(HANDLE);

impl File {
    /// The file at the UTF-8 `path`, opened through the wide API: a narrow open reads the bytes in
    /// the process's ANSI code page and names another file, or none, for a path with a character
    /// outside ASCII.
    pub(super) fn open(path: &str) -> Result<Self, ReadRefused> {
        let name = super::name_of(path, path.encode_utf16())?;
        let long = verbatim_of(&name)?;
        let name = long.as_ref().unwrap_or(&name);
        // SAFETY: `name` is NUL-terminated and lives across the call; no security attributes and no
        // template are passed.
        Self::opened(unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_READ,
                SHARED,
                ptr::null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                ptr::null_mut(),
            )
        })
    }

    /// The file the C runtime's `fopen` opens for `path`, whose narrow path is in the process's
    /// ANSI code page.
    pub(super) fn open_as_fopen(path: &str) -> Result<Self, ReadRefused> {
        let name = super::name_of(path, path.bytes())?;
        // SAFETY: as in `open`.
        Self::opened(unsafe {
            CreateFileA(
                name.as_ptr(),
                GENERIC_READ,
                SHARED,
                ptr::null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                ptr::null_mut(),
            )
        })
    }

    fn opened(file: HANDLE) -> Result<Self, ReadRefused> {
        if file == INVALID_HANDLE_VALUE {
            return Err(ReadRefused::Unreadable(last_error()));
        }
        Ok(Self(file))
    }

    /// Read into the start of `into`, at most `most` bytes: how many were written there, none at
    /// the file's end.
    pub(super) fn read(
        &mut self,
        into: &mut [MaybeUninit<u8>],
        most: usize,
    ) -> Result<usize, ReadRefused> {
        let room = u32::try_from(into.len().min(most)).unwrap_or(u32::MAX);
        let mut got = 0u32;
        // SAFETY: the first `room` bytes of `into` are writable, `got` receives the count, and the
        // handle is open for synchronous reading (no `OVERLAPPED`).
        let read = unsafe {
            ReadFile(
                self.0,
                into.as_mut_ptr().cast(),
                room,
                &mut got,
                ptr::null_mut(),
            )
        };
        if read == 0 {
            let error = last_error();
            // A pipe whose writer is gone is at its end.
            if error == i32::from_ne_bytes(ERROR_BROKEN_PIPE.to_ne_bytes()) {
                return Ok(0);
            }
            return Err(ReadRefused::Unreadable(error));
        }
        usize::try_from(got).map_err(|_| ReadRefused::Unreadable(0))
    }
}

impl Drop for File {
    fn drop(&mut self) {
        // SAFETY: the handle is this value's own, closed once.
        unsafe { CloseHandle(self.0) };
    }
}

/// The number of the call that just failed, bit for bit.
fn last_error() -> i32 {
    // SAFETY: no argument; the calling thread's own last error.
    i32::from_ne_bytes(unsafe { GetLastError() }.to_ne_bytes())
}

/// The verbatim form of the NUL-terminated `name`, resolved against the process's current
/// directory, when the plain form is too long to open; `None` when `name` opens as it is.
fn verbatim_of(name: &[u16]) -> Result<Option<Vec<u16>>, ReadRefused> {
    if super::is_resolved(name) {
        return Ok(None);
    }
    let mut full = Vec::new();
    loop {
        let room = u32::try_from(full.capacity()).unwrap_or(u32::MAX);
        // SAFETY: `name` is NUL-terminated, `full` is writable for `room` units, and no pointer to
        // the file's part is asked for.
        let units =
            unsafe { GetFullPathNameW(name.as_ptr(), room, full.as_mut_ptr(), ptr::null_mut()) };
        if units == 0 {
            return Err(ReadRefused::Unreadable(last_error()));
        }
        let written = units < room;
        let units = usize::try_from(units).map_err(|_| ReadRefused::Unreadable(0))?;
        if written {
            // SAFETY: the call wrote `units` units and a NUL after them in the capacity.
            unsafe { full.set_len(units) };
            return super::verbatim(&full);
        }
        full.try_reserve_exact(units.saturating_add(1))
            .map_err(|_| ReadRefused::NoMemory)?;
    }
}
