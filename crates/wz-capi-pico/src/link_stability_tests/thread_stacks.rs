// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The stack of every other thread of the process, for the report of a run whose sessions stopped
//! moving on a Windows host, where no debugger is at hand: each thread is suspended alone, its
//! frames walked into an array that allocates nothing while it is held, and resumed before the
//! frames are named, so a thread suspended in the process heap holds up no naming.

use core::mem::{offset_of, size_of, zeroed};
use std::ffi::{CStr, CString};
use std::fmt::Write as _;

use windows_sys::Win32::Foundation::{CloseHandle, LocalFree, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::Debug::{
    AddrModeFlat, GetThreadContext, StackWalk64, SymFromAddr, SymFunctionTableAccess64,
    SymGetLineFromAddr64, SymGetModuleBase64, SymInitialize, SymSetOptions, CONTEXT,
    CONTEXT_FULL_AMD64, IMAGEHLP_LINE64, STACKFRAME64, SYMBOL_INFO, SYMOPT_DEFERRED_LOADS,
    SYMOPT_LOAD_LINES, SYMOPT_UNDNAME,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows_sys::Win32::System::SystemInformation::IMAGE_FILE_MACHINE_AMD64;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, GetCurrentThreadId, GetThreadDescription, OpenThread,
    ResumeThread, SuspendThread, THREAD_GET_CONTEXT, THREAD_QUERY_LIMITED_INFORMATION,
    THREAD_SUSPEND_RESUME,
};

/// The most frames of a thread named.
const FRAMES: usize = 40;

/// The most bytes of a frame's symbol name read.
const NAME_BYTES: usize = 480;

/// A thread's registers where the system writes them: 16-byte aligned, as `GetThreadContext`
/// needs on this target.
#[repr(C, align(16))]
struct Aligned(CONTEXT);

/// A symbol's record and the room its name runs on into.
#[repr(C)]
struct Symbol {
    info: SYMBOL_INFO,
    _room: [u8; NAME_BYTES],
}

/// Every thread of the process but the calling one: its id, its name and its frames, the
/// innermost first, each named by its function and line where the image's symbols say.
pub(super) fn every_other(why: &str) -> String {
    let mut out = format!("the stack of every other thread, {why}:\n");
    // SAFETY: the calls take this process's pseudo handle and the snapshot this call made, closed
    // once; each thread is opened, read and closed by `one`.
    unsafe {
        let process = GetCurrentProcess();
        SymSetOptions(SYMOPT_UNDNAME | SYMOPT_DEFERRED_LOADS | SYMOPT_LOAD_LINES);
        // The test's own symbols lie beside its executable, wherever the build put it. A second
        // initialize of the process is refused and leaves the first's symbols.
        let beside = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|dir| dir.display().to_string()))
            .and_then(|dir| CString::new(dir).ok());
        let _ = SymInitialize(
            process,
            beside
                .as_ref()
                .map_or(core::ptr::null(), |dir| dir.as_ptr().cast()),
            1,
        );
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            out.push_str("  the threads could not be listed\n");
            return out;
        }
        let mut entry: THREADENTRY32 = zeroed();
        entry.dwSize = u32::try_from(size_of::<THREADENTRY32>()).unwrap_or(u32::MAX);
        let (me, process_id) = (GetCurrentThreadId(), GetCurrentProcessId());
        let mut more = Thread32First(snapshot, &mut entry) != 0;
        while more {
            if entry.th32OwnerProcessID == process_id && entry.th32ThreadID != me {
                one(&mut out, process, entry.th32ThreadID);
            }
            more = Thread32Next(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
    }
    out
}

/// The thread `id`'s name and frames, written to `out`.
///
/// # Safety
/// `process` is this process's handle.
unsafe fn one(out: &mut String, process: HANDLE, id: u32) {
    // SAFETY: the handle opened here is closed once below; the context is the aligned record the
    // call fills, and the walk reads it and the suspended thread's stack.
    unsafe {
        let thread = OpenThread(
            THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_QUERY_LIMITED_INFORMATION,
            0,
            id,
        );
        if thread.is_null() {
            let _ = writeln!(out, "thread {id}: not opened");
            return;
        }
        let name = description(thread);
        let mut frames = [0u64; FRAMES];
        let mut walked = 0;
        if SuspendThread(thread) != u32::MAX {
            let mut context: Aligned = zeroed();
            context.0.ContextFlags = CONTEXT_FULL_AMD64;
            if GetThreadContext(thread, &mut context.0) != 0 {
                let mut frame: STACKFRAME64 = zeroed();
                frame.AddrPC.Offset = context.0.Rip;
                frame.AddrPC.Mode = AddrModeFlat;
                frame.AddrStack.Offset = context.0.Rsp;
                frame.AddrStack.Mode = AddrModeFlat;
                frame.AddrFrame.Offset = context.0.Rbp;
                frame.AddrFrame.Mode = AddrModeFlat;
                while walked < FRAMES
                    && StackWalk64(
                        u32::from(IMAGE_FILE_MACHINE_AMD64),
                        process,
                        thread,
                        &mut frame,
                        (&raw mut context.0).cast(),
                        None,
                        Some(SymFunctionTableAccess64),
                        Some(SymGetModuleBase64),
                        None,
                    ) != 0
                    && frame.AddrPC.Offset != 0
                {
                    frames[walked] = frame.AddrPC.Offset;
                    walked += 1;
                }
            }
            ResumeThread(thread);
        }
        CloseHandle(thread);
        let _ = writeln!(out, "thread {id} [{name}]:");
        for at in &frames[..walked] {
            let _ = writeln!(out, "    {}", named(process, *at));
        }
    }
}

/// The name the thread was given, empty where it has none.
///
/// # Safety
/// `thread` is an open handle with the right to query it.
unsafe fn description(thread: HANDLE) -> String {
    // SAFETY: the text the system allocates is read up to its NUL and freed once.
    unsafe {
        let mut text: *mut u16 = core::ptr::null_mut();
        if GetThreadDescription(thread, &mut text) < 0 || text.is_null() {
            return String::new();
        }
        let mut len = 0;
        while *text.add(len) != 0 {
            len += 1;
        }
        let name = String::from_utf16_lossy(core::slice::from_raw_parts(text, len));
        LocalFree(text.cast());
        name
    }
}

/// The file name of the module loaded at `base`.
///
/// # Safety
/// `base` is the base of a module of this process.
unsafe fn module_name(base: u64) -> String {
    let mut path = [0u16; 520];
    // SAFETY: the buffer is this frame's, its length the one passed.
    let len = unsafe {
        GetModuleFileNameW(
            base as usize as *mut core::ffi::c_void,
            path.as_mut_ptr(),
            u32::try_from(path.len()).unwrap_or(0),
        )
    };
    let path = String::from_utf16_lossy(path.get(..len as usize).unwrap_or_default());
    path.rsplit(['\\', '/'])
        .next()
        .unwrap_or_default()
        .to_owned()
}

/// The function and the line of the code at `at`, or the address where the symbols say neither.
///
/// # Safety
/// `process` is this process's handle, its symbols initialized.
unsafe fn named(process: HANDLE, at: u64) -> String {
    // SAFETY: the records are this frame's, sized as the calls are told; the name is read within
    // the record's room, through a pointer to the whole record.
    unsafe {
        let mut symbol: Symbol = zeroed();
        symbol.info.SizeOfStruct = u32::try_from(size_of::<SYMBOL_INFO>()).unwrap_or(0);
        symbol.info.MaxNameLen = u32::try_from(NAME_BYTES).unwrap_or(0);
        let mut displacement = 0u64;
        let mut text = if SymFromAddr(process, at, &mut displacement, &mut symbol.info) != 0 {
            let len = usize::try_from(symbol.info.NameLen)
                .unwrap_or(0)
                .min(NAME_BYTES);
            let name = (&raw const symbol)
                .cast::<u8>()
                .add(offset_of!(SYMBOL_INFO, Name));
            format!(
                "{}+{displacement:#x}",
                String::from_utf8_lossy(core::slice::from_raw_parts(name, len))
            )
        } else {
            "?".to_owned()
        };
        // The module and the offset in it, which the module's symbols name where these did not.
        let base = SymGetModuleBase64(process, at);
        if base != 0 {
            let _ = write!(text, " [{}+{:#x}]", module_name(base), at - base);
        } else {
            let _ = write!(text, " [{at:#x}]");
        }
        let mut line: IMAGEHLP_LINE64 = zeroed();
        line.SizeOfStruct = u32::try_from(size_of::<IMAGEHLP_LINE64>()).unwrap_or(0);
        let mut column = 0u32;
        if SymGetLineFromAddr64(process, at, &mut column, &mut line) != 0
            && !line.FileName.is_null()
        {
            let file = CStr::from_ptr(line.FileName.cast_const().cast());
            let _ = write!(text, " at {}:{}", file.to_string_lossy(), line.LineNumber);
        }
        text
    }
}
