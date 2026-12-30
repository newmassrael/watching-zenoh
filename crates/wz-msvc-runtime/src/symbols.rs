// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The C runtime's symbols, each an assembly label: a label is no item of the compiler's, so a
//! `cdylib` that links this crate exports none of them, where a `#[no_mangle]` function would be
//! exported and handed to every program that links the library's import library.
//!
//! In this crate's own test build the labels carry a `wzrt_` prefix: the test program links the C
//! runtime, whose symbols they would otherwise meet, and the tests call the labels by those names.

use core::arch::global_asm;
use core::mem::offset_of;

/// The symbol of the C name `$name`: x86 gives C names a leading underscore, x64 does not.
#[cfg(all(target_arch = "x86_64", not(test)))]
macro_rules! symbol {
    ($name:literal) => {
        $name
    };
}
#[cfg(all(target_arch = "x86_64", test))]
macro_rules! symbol {
    ($name:literal) => {
        concat!("wzrt_", $name)
    };
}
#[cfg(all(target_arch = "x86", not(test)))]
macro_rules! symbol {
    ($name:literal) => {
        concat!("_", $name)
    };
}
#[cfg(all(target_arch = "x86", test))]
macro_rules! symbol {
    ($name:literal) => {
        concat!("_wzrt_", $name)
    };
}

/// A label of the C name `$name` that jumps to `$target`, which takes its arguments where the
/// caller left them and returns to the caller itself.
macro_rules! jump_label {
    ($name:literal, $target:path) => {
        global_asm!(
            ".text",
            concat!(".globl ", symbol!($name)),
            ".p2align 4",
            concat!(symbol!($name), ":"),
            "jmp {target}",
            target = sym $target,
        );
    };
}

jump_label!("memcpy", crate::mem::memcpy);
jump_label!("memmove", crate::mem::memmove);
jump_label!("memset", crate::mem::memset);
jump_label!("memcmp", crate::mem::memcmp);
jump_label!("strlen", crate::mem::strlen);
jump_label!("wcslen", crate::mem::wcslen);
jump_label!("strchr", crate::string::strchr);
jump_label!("strstr", crate::string::strstr);
jump_label!("fmod", crate::math::fmod);
// x86's compiler widens an `f32` remainder to `fmod`, as that runtime has no `fmodf`.
#[cfg(target_arch = "x86_64")]
jump_label!("fmodf", crate::math::fmodf);

#[cfg(target_arch = "x86")]
jump_label!("_allmul", crate::int64::allmul);
#[cfg(target_arch = "x86")]
jump_label!("_aulldiv", crate::int64::aulldiv);
#[cfg(target_arch = "x86")]
jump_label!("_aullrem", crate::int64::aullrem);
#[cfg(target_arch = "x86")]
jump_label!("_alldiv", crate::int64::alldiv);
#[cfg(target_arch = "x86")]
jump_label!("_allrem", crate::int64::allrem);
#[cfg(target_arch = "x86")]
jump_label!("_allshl", crate::int64::allshl);
#[cfg(target_arch = "x86")]
jump_label!("_allshr", crate::int64::allshr);
#[cfg(target_arch = "x86")]
jump_label!("_aullshr", crate::int64::aullshr);

// `_fltused`: the marker every object that uses floating point names, read by nothing.
global_asm!(
    ".data",
    concat!(".globl ", symbol!("_fltused")),
    ".p2align 2",
    concat!(symbol!("_fltused"), ":"),
    ".long 0",
    ".text",
);

// The language handler the prebuilt `core` and `alloc` name in their unwind tables. Nothing
// unwinds in a library that aborts on a panic, so a frame of theirs handles no exception:
// `ExceptionContinueSearch` (1). On x86 the caller pops its arguments.
global_asm!(
    ".text",
    concat!(".globl ", symbol!("__CxxFrameHandler3")),
    ".p2align 4",
    concat!(symbol!("__CxxFrameHandler3"), ":"),
    "mov eax, 1",
    "ret",
);

// The DLL's entry, which the linker names for a DLL: every notice the loader gives (attach, detach)
// is `DllMain`'s to answer, as Visual Studio's entry hands it on, and the library's last crate
// defines it (`wz_cdylib_runtime::c_library_runtime!`). The process's attach (reason 1) first draws
// the buffer security cookie (`attach`), before any function of the DLL runs; there is no C runtime
// to start.
#[cfg(target_arch = "x86_64")]
global_asm!(
    ".text",
    concat!(".globl ", symbol!("_DllMainCRTStartup")),
    ".p2align 4",
    concat!(symbol!("_DllMainCRTStartup"), ":"),
    "cmp edx, 1",
    "jne 2f",
    // The notice's arguments, kept over the call in the entry's own home area.
    "mov [rsp + 8], rcx",
    "mov [rsp + 16], rdx",
    "mov [rsp + 24], r8",
    // The 32 bytes of the callee's home area and the 8 that align the stack to 16 at the call.
    "sub rsp, 40",
    "call {attach}",
    "add rsp, 40",
    "mov rcx, [rsp + 8]",
    "mov rdx, [rsp + 16]",
    "mov r8, [rsp + 24]",
    "2:",
    concat!("jmp ", symbol!("DllMain")),
    attach = sym attach,
);
// x86: `stdcall`, three arguments, so the decorated name and `ret 12`; the reason is the second.
#[cfg(target_arch = "x86")]
global_asm!(
    ".text",
    concat!(".globl ", symbol!("_DllMainCRTStartup"), "@12"),
    ".p2align 4",
    concat!(symbol!("_DllMainCRTStartup"), "@12:"),
    "cmp dword ptr [esp + 8], 1",
    "jne 2f",
    "call {attach}",
    "2:",
    // The arguments lie where the loader pushed them, and `DllMain` pops them.
    concat!("jmp ", symbol!("DllMain"), "@12"),
    attach = sym attach,
);

// The buffer security check's runtime (`/GS`), which the C code the library links is compiled
// with: the cookie, its check at a function's return, the report of a refused index and, on x64,
// the handler that checks the cookie of a frame an exception passes through (`crate::gs`).

/// The symbol of the `fastcall` C name `$name` with `$bytes` of arguments, x86's decoration.
#[cfg(all(target_arch = "x86", not(test)))]
macro_rules! fastcall_symbol {
    ($name:literal, $bytes:literal) => {
        concat!("\"@", $name, "@", $bytes, "\"")
    };
}
#[cfg(all(target_arch = "x86", test))]
macro_rules! fastcall_symbol {
    ($name:literal, $bytes:literal) => {
        concat!("\"@wzrt_", $name, "@", $bytes, "\"")
    };
}

// The cookie: Visual Studio's default until the process's attach draws it (`crate::gs::DEFAULT_COOKIE`).
#[cfg(target_arch = "x86_64")]
global_asm!(
    ".data",
    concat!(".globl ", symbol!("__security_cookie")),
    ".p2align 3",
    concat!(symbol!("__security_cookie"), ":"),
    ".quad 0x00002B992DDFA232",
    ".text",
);
#[cfg(target_arch = "x86")]
global_asm!(
    ".data",
    concat!(".globl ", symbol!("__security_cookie")),
    ".p2align 2",
    concat!(symbol!("__security_cookie"), ":"),
    ".long 0xBB40E64E",
    ".text",
);

extern "C" {
    // The label above, read and written by name (x86's leading underscore is the target's own).
    #[cfg_attr(not(test), link_name = "__security_cookie")]
    #[cfg_attr(test, link_name = "wzrt___security_cookie")]
    static mut SECURITY_COOKIE: usize;
}

// The process's random generator, which the library's own random bytes come from too
// (`bcryptprimitives.dll`, one of the package's system imports).
#[cfg_attr(
    target_arch = "x86",
    link(
        name = "bcryptprimitives.dll",
        kind = "raw-dylib",
        modifiers = "+verbatim",
        import_name_type = "undecorated"
    )
)]
#[cfg_attr(
    not(target_arch = "x86"),
    link(
        name = "bcryptprimitives.dll",
        kind = "raw-dylib",
        modifiers = "+verbatim"
    )
)]
extern "system" {
    fn ProcessPrng(data: *mut u8, len: usize) -> i32;
}

/// The process's attach: the cookie drawn from the process's random generator. `ProcessPrng` is
/// documented never to fail; were it to, the cookie would be the default's successor, which
/// `fresh_cookie` makes of the default.
extern "C" fn attach() {
    let mut random = 0usize;
    // SAFETY: the generator writes `size_of::<usize>()` bytes into `random`, which holds them.
    let drawn = unsafe {
        ProcessPrng(
            core::ptr::addr_of_mut!(random).cast(),
            core::mem::size_of::<usize>(),
        )
    };
    let cookie = crate::gs::fresh_cookie(if drawn != 0 {
        random
    } else {
        crate::gs::DEFAULT_COOKIE
    });
    // SAFETY: the loader calls the entry with its lock held, before any function of the DLL runs,
    // so nothing reads the cookie while it is written.
    unsafe { core::ptr::addr_of_mut!(SECURITY_COOKIE).write(cookie) };
}

/// Ends the process with the fast-fail `code`, which nothing in the process can intercept, as
/// Visual Studio's runtime ends it on a failed check. The labels above and below raise it in their
/// own instructions; the x64 frame handler, a Rust function, raises it here.
#[cfg(target_arch = "x86_64")]
fn fast_fail(code: u32) -> ! {
    // SAFETY: the fast-fail interrupt ends the process; nothing returns.
    unsafe { core::arch::asm!("int 0x29", in("ecx") code, options(noreturn, nostack)) }
}

// `__security_check_cookie`: the stored value in `rcx` (x64) or `ecx` (x86, `fastcall`). Equal
// to the cookie, it returns with every register but the flags as it found them, the function's
// return value among them; otherwise the process ends.
#[cfg(target_arch = "x86_64")]
global_asm!(
    ".text",
    concat!(".globl ", symbol!("__security_check_cookie")),
    ".p2align 4",
    concat!(symbol!("__security_check_cookie"), ":"),
    concat!(
        "cmp rcx, qword ptr [rip + ",
        symbol!("__security_cookie"),
        "]"
    ),
    "jne 2f",
    "ret",
    "2:",
    "mov ecx, 2",
    "int 0x29",
);
#[cfg(target_arch = "x86")]
global_asm!(
    ".text",
    concat!(".globl ", fastcall_symbol!("__security_check_cookie", "4")),
    ".p2align 4",
    concat!(fastcall_symbol!("__security_check_cookie", "4"), ":"),
    concat!("cmp ecx, dword ptr [", symbol!("__security_cookie"), "]"),
    "jne 2f",
    "ret",
    "2:",
    "mov ecx, 2",
    "int 0x29",
);

// `__report_rangecheckfailure`: an index the compiler's range check refused ends the process.
global_asm!(
    ".text",
    concat!(".globl ", symbol!("__report_rangecheckfailure")),
    ".p2align 4",
    concat!(symbol!("__report_rangecheckfailure"), ":"),
    "mov ecx, 8",
    "int 0x29",
);

/// `__GSHandlerCheck`, the x64 language handler of a `/GS` frame: the frame's cookie checked
/// (`crate::gs::frame_cookie`) and the search for a handler continued (`ExceptionContinueSearch`,
/// 1), since the frame handles no exception itself.
///
/// # Safety
/// Called by the system's exception dispatcher with its context for such a frame.
#[cfg(target_arch = "x86_64")]
unsafe extern "C" fn gs_handler_check(
    _record: *mut core::ffi::c_void,
    establisher_frame: u64,
    _context: *mut core::ffi::c_void,
    dispatcher: *const crate::gs::DispatcherContext,
) -> i32 {
    if crate::gs::frame_cookie(establisher_frame, dispatcher)
        != core::ptr::addr_of!(SECURITY_COOKIE).read()
    {
        fast_fail(crate::gs::FAST_FAIL_STACK_COOKIE_CHECK_FAILURE);
    }
    1
}
#[cfg(target_arch = "x86_64")]
jump_label!("__GSHandlerCheck", gs_handler_check);

// `__chkstk` on x64: touches each page from the caller's stack pointer down by `rax` bytes, in
// order, so the system's guard page grows the stack; `rsp` is left alone, the caller lowers it.
// Every register but the flags is kept.
#[cfg(target_arch = "x86_64")]
global_asm!(
    ".text",
    concat!(".globl ", symbol!("__chkstk")),
    ".p2align 4",
    concat!(symbol!("__chkstk"), ":"),
    "push rcx",
    "push rax",
    "cmp rax, 0x1000",
    "lea rcx, [rsp + 24]",
    "jb 3f",
    "2:",
    "sub rcx, 0x1000",
    "test qword ptr [rcx], rcx",
    "sub rax, 0x1000",
    "cmp rax, 0x1000",
    "ja 2b",
    "3:",
    "sub rcx, rax",
    "test qword ptr [rcx], rcx",
    "pop rax",
    "pop rcx",
    "ret",
);

// `_chkstk` on x86: the same probe, and it lowers `esp` by `eax` itself before it returns. Every
// register but `esp` and the flags is kept.
#[cfg(target_arch = "x86")]
global_asm!(
    ".text",
    concat!(".globl ", symbol!("_chkstk")),
    ".p2align 4",
    concat!(symbol!("_chkstk"), ":"),
    "push ecx",
    "cmp eax, 0x1000",
    "lea ecx, [esp + 8]",
    "jb 3f",
    "2:",
    "sub ecx, 0x1000",
    "test dword ptr [ecx], ecx",
    "sub eax, 0x1000",
    "cmp eax, 0x1000",
    "ja 2b",
    "3:",
    "sub ecx, eax",
    "test dword ptr [ecx], ecx",
    "lea eax, [esp + 4]",
    "mov esp, ecx",
    "mov ecx, dword ptr [eax - 4]",
    "push dword ptr [eax]",
    "sub eax, esp",
    "ret",
);

// Control Flow Guard (`/guard:cf`, which the build of the library asks for in
// `crates/.cargo/capi-nostd.toml`): a call through a pointer calls the check pointer with the target
// (x86, in `ecx`) or the dispatch pointer with it (x64, in `rax`), which the loader of a process that
// enforces the guard writes with its own routine before the image runs; until it does, or where the
// process does not enforce it, they hold the routines below, which check nothing: the check
// returns and the dispatch jumps to the target. The pointers are read-only to the image's own code
// (`.00cfg`, which the linker merges into `.rdata`), as Visual Studio's runtime places them.

/// The symbol of a name the linker defines, which the test build names as the program's link does.
#[cfg(target_arch = "x86_64")]
macro_rules! linker_symbol {
    ($name:literal) => {
        $name
    };
}
#[cfg(target_arch = "x86")]
macro_rules! linker_symbol {
    ($name:literal) => {
        concat!("_", $name)
    };
}

#[cfg(target_arch = "x86_64")]
global_asm!(
    ".section .00cfg,\"dr\"",
    concat!(".globl ", symbol!("__guard_check_icall_fptr")),
    ".p2align 3",
    concat!(symbol!("__guard_check_icall_fptr"), ":"),
    concat!(".quad ", symbol!("_guard_check_icall_nop")),
    concat!(".globl ", symbol!("__guard_dispatch_icall_fptr")),
    concat!(symbol!("__guard_dispatch_icall_fptr"), ":"),
    concat!(".quad ", symbol!("_guard_dispatch_icall_nop")),
    ".text",
    ".p2align 4",
    concat!(symbol!("_guard_check_icall_nop"), ":"),
    "ret",
    ".p2align 4",
    concat!(symbol!("_guard_dispatch_icall_nop"), ":"),
    "jmp rax",
);
// x86 has no dispatch: its call sites call the check, then the target themselves.
#[cfg(target_arch = "x86")]
global_asm!(
    ".section .00cfg,\"dr\"",
    concat!(".globl ", symbol!("__guard_check_icall_fptr")),
    ".p2align 2",
    concat!(symbol!("__guard_check_icall_fptr"), ":"),
    concat!(".long ", symbol!("_guard_check_icall_nop")),
    ".text",
    ".p2align 4",
    concat!(symbol!("_guard_check_icall_nop"), ":"),
    "ret",
);

// The image's load configuration directory (`crate::load_config`), which the linker finds by this
// name and points the image's header at: Visual Studio 2022's C runtime's, field for field. The
// tables, counts and flags are the linker's own symbols, which it defines for every image, as the
// address of a table it made or as an absolute value (a count, the flags), zero where it made none;
// the cookie and the pointers are this crate's. A field the runtime leaves zero is zero here.
#[cfg(target_arch = "x86_64")]
global_asm!(
    ".section .rdata,\"dr\"",
    concat!(".globl ", symbol!("_load_config_used")),
    ".p2align 3",
    concat!(symbol!("_load_config_used"), ":"),
    ".long {size}",
    ".zero {to_cookie}",
    concat!(".quad ", symbol!("__security_cookie")),
    // SEHandlerTable and SEHandlerCount: x86's alone.
    ".quad 0",
    ".quad 0",
    concat!(".quad ", symbol!("__guard_check_icall_fptr")),
    concat!(".quad ", symbol!("__guard_dispatch_icall_fptr")),
    concat!(".quad ", linker_symbol!("__guard_fids_table")),
    concat!(".quad ", linker_symbol!("__guard_fids_count")),
    concat!(".long ", linker_symbol!("__guard_flags")),
    ".zero {code_integrity}",
    concat!(".quad ", linker_symbol!("__guard_iat_table")),
    concat!(".quad ", linker_symbol!("__guard_iat_count")),
    concat!(".quad ", linker_symbol!("__guard_longjmp_table")),
    concat!(".quad ", linker_symbol!("__guard_longjmp_count")),
    ".zero {to_eh_continuation}",
    concat!(".quad ", linker_symbol!("__guard_eh_cont_table")),
    concat!(".quad ", linker_symbol!("__guard_eh_cont_count")),
    ".zero {to_end}",
    ".text",
    size = const size_of::<Directory>(),
    to_cookie = const offset_of!(Directory, security_cookie) - 4,
    code_integrity = const size_of::<crate::load_config::CodeIntegrity>(),
    to_eh_continuation = const offset_of!(Directory, guard_eh_continuation_table)
        - offset_of!(Directory, guard_long_jump_target_count)
        - 8,
    to_end = const size_of::<Directory>() - offset_of!(Directory, guard_eh_continuation_count) - 8,
);
#[cfg(target_arch = "x86")]
global_asm!(
    ".section .rdata,\"dr\"",
    concat!(".globl ", symbol!("_load_config_used")),
    ".p2align 2",
    concat!(symbol!("_load_config_used"), ":"),
    ".long {size}",
    ".zero {to_cookie}",
    concat!(".long ", symbol!("__security_cookie")),
    concat!(".long ", linker_symbol!("__safe_se_handler_table")),
    concat!(".long ", linker_symbol!("__safe_se_handler_count")),
    concat!(".long ", symbol!("__guard_check_icall_fptr")),
    // GuardCFDispatchFunctionPointer: x64's alone.
    ".long 0",
    concat!(".long ", linker_symbol!("__guard_fids_table")),
    concat!(".long ", linker_symbol!("__guard_fids_count")),
    concat!(".long ", linker_symbol!("__guard_flags")),
    ".zero {code_integrity}",
    concat!(".long ", linker_symbol!("__guard_iat_table")),
    concat!(".long ", linker_symbol!("__guard_iat_count")),
    concat!(".long ", linker_symbol!("__guard_longjmp_table")),
    concat!(".long ", linker_symbol!("__guard_longjmp_count")),
    ".zero {to_eh_continuation}",
    concat!(".long ", linker_symbol!("__guard_eh_cont_table")),
    concat!(".long ", linker_symbol!("__guard_eh_cont_count")),
    ".zero {to_end}",
    ".text",
    size = const size_of::<Directory>(),
    to_cookie = const offset_of!(Directory, security_cookie) - 4,
    code_integrity = const size_of::<crate::load_config::CodeIntegrity>(),
    to_eh_continuation = const offset_of!(Directory, guard_eh_continuation_table)
        - offset_of!(Directory, guard_long_jump_target_count)
        - 4,
    to_end = const size_of::<Directory>() - offset_of!(Directory, guard_eh_continuation_count) - 4,
);

/// The directory of the target's width, whose offsets the directory above is laid out by.
#[cfg(target_arch = "x86_64")]
type Directory = crate::load_config::LoadConfigDirectory64;
#[cfg(target_arch = "x86")]
type Directory = crate::load_config::LoadConfigDirectory32;
