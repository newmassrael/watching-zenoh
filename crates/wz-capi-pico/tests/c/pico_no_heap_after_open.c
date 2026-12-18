/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * What the pico C ABI library without std allocates after a session opens, for Layer C1nh and for
 * the package test of a Windows package (scripts/lib/pico_windows_package.py --test). That library
 * brings its own allocator and panic handler, so no Rust test can link it; this program is built
 * against it and stands between the library and the heap it allocates from:
 *
 *   on Linux with glibc   in front of the C library's allocator, which the library's allocator
 *                         calls: every allocation of the process is counted;
 *   on Windows            in the import address table of each DLL of the library, the one this
 *                         program imports the open from and, where the doors of the additional
 *                         features are a DLL of their own, that one too: each slot of an allocator
 *                         it imports (the process heap's, the C runtime's, the system's pages) made
 *                         to call a counting function first: every allocation a DLL of the library
 *                         asks of the system is counted, on whichever thread it asks, in one count
 *                         of the process. What a system DLL
 *                         allocates inside a call the library makes of it (Winsock's own
 *                         bookkeeping) is the system's and is not seen, where glibc's interposition
 *                         sees the C library's own. A DLL that imports an allocator this program
 *                         does not count, imports an allocator late (delay-load) or by ordinal, or
 *                         imports a way to find a function by name at run time (GetProcAddress,
 *                         LdrGetProcedureAddress), which could reach an allocator no slot shows,
 *                         is refused: the run fails and the family prints not-built.
 *
 * Every allocation from the open of the session to the end of its rounds is counted, with no
 * warm-up left out: a table that grows once at its first use after open is counted too.
 *
 * One session per process, as two single-threaded sessions that dial each other cannot share a
 * thread, so the program is run twice, as two processes on one port:
 *
 *   pico_no_heap_after_open listen <port>   a listening session on tcp/127.0.0.1:<port> with a
 *                                           subscriber; its rounds are the puts it is handed
 *   pico_no_heap_after_open dial <port>     a client of that session that puts; its rounds are
 *                                           its puts. Once it closed, a peer of that session
 *                                           that puts, outside the count of this role
 *
 * The listener counts through both of the dialler's sessions, so its family holds what a client's
 * face costs it and what a peer's does: a peer's face is one its gossip takes, where the library
 * is built with one, and a client's is not. The dialler's second session is opened after its
 * count ended, as an open reserves the session's memory: what that peer allocates is not read.
 *
 * A library that hands its own log to a program (the log-sink capability) is read once more: once
 * the listener's count ended it sets a sink at the most detailed level and counts again, through a
 * third session of the dialler, a client, and the end of a link, whose records the sink is handed
 * within that count, as its own family; a library without the capability prints that family as
 * not-built.
 *
 * What ends a role is an event, never the time a run took: each of the dialler's sessions puts a
 * count of times and closes, and the listener leaves once it was handed what it counts and the
 * last of those sessions left it. In the single-threaded arm a step waits for input as long as the
 * library's read does, so how long a count of puts takes is the host's.
 *
 * In the single-threaded arm the program steps its session itself; in the multi-threaded arm the
 * library's own read task runs it, started before the count, so an allocation of that task's
 * thread in a round is counted as the caller's is. Each arm reads families of its own.
 *
 * Each role prints one line the gate reads (scripts/lib/no_heap_ratchet_gate.py), and appends it
 * to the file WZ_NO_HEAP_READING names when it is set:
 *
 *   no-heap: <family> allocs=<n> bytes=<b> rounds=<r> windows=1 max_allocs=<n> grown=0
 *
 * One window of every round, so the least and the most are one; nothing is left out of it, so no
 * block is kept outside the count and grown is 0. A host this program cannot stand in front of
 * the allocator on prints its family as not-built.
 *
 * With WZ_NO_HEAP_SITES set, each counted allocation also records its size and its stack, which
 * neither allocates nor reaches a counted slot, and each role prints them after its line, the
 * first SITE_RECORDS of them:
 *
 *   no-heap-site: <family> #<i> size=<n>
 *   no-heap-site: <family> #<i>   <module>+0x<rva>        (Windows, a frame each)
 *
 * On Windows a frame is its module's file name and its address relative to the module's base,
 * which llvm-symbolizer --relative-address reads against the DLL and its PDB; on Linux glibc's
 * backtrace_symbols_fd prints each frame after the record's line. The gate reads no site line.
 *
 * Exit status 0 means every check of the role held. A listener that is handed no put for STALL_MS
 * gives up, and the dialler makes a count of puts, so a run never hangs its caller.
 */

#define _GNU_SOURCE
#include <errno.h>
#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#if defined(__GLIBC__)
#include <execinfo.h>
#endif

#include <zenoh-pico.h>

/* The interface the library that holds the doors of the additional features answers, asked before
 * the open (ask_additional), so that this program imports from that library: where it is a DLL of
 * its own, the count stands in front of it only then. The header declares the question under the
 * condition written again here. */
#include "zext_spi.h"
/* The doors of the library's log (zext/node.h), declared where the build carries them. */
#include "zext.h"

#if defined(ZEXT_FEATURE_LOG_SINK) && ZEXT_FEATURE_LOG_SINK == 1
#define NO_HEAP_LOG 1
#endif

#if (defined(ZEXT_FEATURE_E2E_SENDER) && ZEXT_FEATURE_E2E_SENDER == 1) ||               \
    (defined(ZEXT_FEATURE_E2E_RECEIVER) && ZEXT_FEATURE_E2E_RECEIVER == 1) ||             \
    (defined(ZEXT_FEATURE_E2E_SUPERVISION) && ZEXT_FEATURE_E2E_SUPERVISION == 1) ||       \
    (defined(ZEXT_FEATURE_INSTANCE_KEY) && ZEXT_FEATURE_INSTANCE_KEY == 1) ||             \
    (defined(ZEXT_FEATURE_MESSAGE_CATALOG) && ZEXT_FEATURE_MESSAGE_CATALOG == 1) ||       \
    (defined(ZEXT_FEATURE_REPLAY_CACHE) && ZEXT_FEATURE_REPLAY_CACHE == 1) ||               \
    (defined(ZEXT_FEATURE_TRANSFER_ENDPOINT) && ZEXT_FEATURE_TRANSFER_ENDPOINT == 1)
#define NO_HEAP_ADDITIONAL 1
#endif

#if defined(_WIN32)
#include <windows.h>
#else
#include <stdatomic.h>
#endif

/* The families this program reads, one a role and arm, and the listener's again with a sink of the
 * library's log set; --declared reads their names from these lines, and a name whose macro ends in
 * _MT is one of the multi-threaded arm. */
#define NO_HEAP_FAMILY_LISTEN "nostd-subscriber"
#define NO_HEAP_FAMILY_DIAL "nostd-put"
#define NO_HEAP_FAMILY_LOG_LISTEN "nostd-log-subscriber"
#define NO_HEAP_FAMILY_LISTEN_MT "nostd-mt-subscriber"
#define NO_HEAP_FAMILY_DIAL_MT "nostd-mt-put"
#define NO_HEAP_FAMILY_LOG_LISTEN_MT "nostd-mt-log-subscriber"

/* A count shared by the threads of the process: the library's own in the multi-threaded arm, and
 * on Windows a thread a system DLL runs the library's code on. */
#if defined(_WIN32)
typedef volatile LONG shared_int;
typedef volatile LONG64 shared_wide;
#define SHARED_ADD(p, n) InterlockedExchangeAdd((p), (LONG)(n))
#define SHARED_GET(p) InterlockedCompareExchange((p), 0, 0)
#define SHARED_SET(p, v) InterlockedExchange((p), (LONG)(v))
#define WIDE_ADD(p, n) InterlockedExchangeAdd64((p), (LONG64)(n))
#define WIDE_GET(p) InterlockedCompareExchange64((p), 0, 0)
#else
typedef atomic_long shared_int;
typedef atomic_ullong shared_wide;
#define SHARED_ADD(p, n) atomic_fetch_add((p), (long)(n))
#define SHARED_GET(p) atomic_load(p)
#define SHARED_SET(p, v) atomic_store((p), (long)(v))
#define WIDE_ADD(p, n) atomic_fetch_add((p), (unsigned long long)(n))
#define WIDE_GET(p) atomic_load(p)
#endif

static shared_int counting;
static shared_wide counted_allocs;
static shared_wide counted_bytes;
/* Whether this process stands in front of the allocator, so that a count means what it says. */
static int in_front;

/* Where the counted allocations are made, when WZ_NO_HEAP_SITES asks: the first SITE_RECORDS,
 * each its size and the innermost SITE_FRAMES frames of its stack, in memory the program holds
 * from its start, so a record allocates nothing a count would read. */
#define SITE_RECORDS 64
#define SITE_FRAMES 24
struct site {
    size_t size;
    int frames;
    void *frame[SITE_FRAMES];
};
static struct site sites[SITE_RECORDS];
static shared_wide sites_taken;
static int sites_asked;

/* The return addresses of the calling stack, at most most of them, innermost first. */
static int capture_frames(void **frame, int most) {
#if defined(_WIN32)
    return (int)RtlCaptureStackBackTrace(0, (DWORD)most, frame, NULL);
#elif defined(__GLIBC__)
    return backtrace(frame, most);
#else
    (void)frame;
    (void)most;
    return 0;
#endif
}

static void record_site(size_t size) {
    unsigned long long at = (unsigned long long)WIDE_ADD(&sites_taken, 1);
    if (at >= SITE_RECORDS) return;
    sites[at].size = size;
    sites[at].frames = capture_frames(sites[at].frame, SITE_FRAMES);
}

static void count(size_t size) {
    if (SHARED_GET(&counting)) {
        WIDE_ADD(&counted_allocs, 1);
        WIDE_ADD(&counted_bytes, size);
        if (sites_asked) record_site(size);
    }
}

#if defined(__GLIBC__)
/* The C library's own allocator, which the definitions below stand in front of. */
extern void *__libc_malloc(size_t size);
extern void *__libc_calloc(size_t count, size_t size);
extern void *__libc_realloc(void *ptr, size_t size);
extern void *__libc_memalign(size_t alignment, size_t size);

void *malloc(size_t size) {
    count(size);
    return __libc_malloc(size);
}

void *calloc(size_t count_of, size_t size) {
    count(count_of * size);
    return __libc_calloc(count_of, size);
}

/* A block grown or moved is an allocation after open as much as a new one. */
void *realloc(void *ptr, size_t size) {
    if (size > 0) count(size);
    return __libc_realloc(ptr, size);
}

void *memalign(size_t alignment, size_t size) {
    count(size);
    return __libc_memalign(alignment, size);
}

void *aligned_alloc(size_t alignment, size_t size) {
    count(size);
    return __libc_memalign(alignment, size);
}

int posix_memalign(void **out, size_t alignment, size_t size) {
    if (alignment == 0 || (alignment & (alignment - 1)) != 0 || alignment % sizeof(void *) != 0) {
        return EINVAL;
    }
    count(size);
    void *block = __libc_memalign(alignment, size);
    if (block == NULL) return ENOMEM;
    *out = block;
    return 0;
}
#endif

#if Z_FEATURE_PUBLICATION == 1 && Z_FEATURE_SUBSCRIPTION == 1

#define PUT_KEY "wz/no-heap/put"
/* What the dialler's client puts and what its peer puts: the listener tells the two apart by
 * their lengths, which it reads with no copy. */
#define PUT_PAYLOAD "no-heap-after-open"
#define PEER_PUT_PAYLOAD "no-heap-after-open-as-a-peer"
/* The puts of the dialler's third session, read by the listener's count with a sink of the log. */
#define LOG_PUT_PAYLOAD "no-heap-after-open-with-the-log"
/* The puts each of the dialler's sessions makes, and how many of each the listener counts: fewer,
 * as the first puts may leave before the listener's subscriber reached the dialler's write
 * filter. */
#define PUTS 100
#define RECEIVED 50
/* How long the listener waits for the next put of a dialler that brings none before it fails, and
 * how long the dialler steps after a session's last put before it closes. */
#define STALL_MS 60000ul
#define DIAL_TAIL_MS 500ul
/* In the multi-threaded arm, the pause of the program's loop, in which the library's task runs:
 * a put every PUT_GAP_MS leaves the listener's subscriber time to reach the dialler. */
#define PAUSE_MS 1u
#define PUT_GAP_MS 10u

#if Z_FEATURE_MULTI_THREAD == 1
#define FAMILY_LISTEN NO_HEAP_FAMILY_LISTEN_MT
#define FAMILY_DIAL NO_HEAP_FAMILY_DIAL_MT
#define FAMILY_LOG_LISTEN NO_HEAP_FAMILY_LOG_LISTEN_MT
#else
#define FAMILY_LISTEN NO_HEAP_FAMILY_LISTEN
#define FAMILY_DIAL NO_HEAP_FAMILY_DIAL
#define FAMILY_LOG_LISTEN NO_HEAP_FAMILY_LOG_LISTEN
#endif

static const char *role = "?";
static int checks = 0;
static int failures = 0;

#define CHECK(cond, ...)                                                             \
    do {                                                                             \
        checks++;                                                                    \
        if (!(cond)) {                                                               \
            failures++;                                                              \
            printf("pico-no-heap-after-open %s: FAIL at line %d: ", role, __LINE__); \
            printf(__VA_ARGS__);                                                     \
            printf("\n");                                                            \
        }                                                                            \
    } while (0)

#if defined(_WIN32)
/* ---- the counting slots of the library DLL's import address table -------------------------- */

static LPVOID(WINAPI *real_HeapAlloc)(HANDLE, DWORD, SIZE_T);
static LPVOID(WINAPI *real_HeapReAlloc)(HANDLE, DWORD, LPVOID, SIZE_T);
static LPVOID(WINAPI *real_VirtualAlloc)(LPVOID, SIZE_T, DWORD, DWORD);
static void *(__cdecl *real_malloc)(size_t);
static void *(__cdecl *real_calloc)(size_t, size_t);
static void *(__cdecl *real_realloc)(void *, size_t);
static void *(__cdecl *real__aligned_malloc)(size_t, size_t);
static void *(__cdecl *real__aligned_realloc)(void *, size_t, size_t);

static LPVOID WINAPI counted_HeapAlloc(HANDLE heap, DWORD flags, SIZE_T size) {
    count(size);
    return real_HeapAlloc(heap, flags, size);
}

static LPVOID WINAPI counted_HeapReAlloc(HANDLE heap, DWORD flags, LPVOID block, SIZE_T size) {
    count(size);
    return real_HeapReAlloc(heap, flags, block, size);
}

/* Pages reserved or committed after open are memory taken after open as much as a heap block. */
static LPVOID WINAPI counted_VirtualAlloc(LPVOID at, SIZE_T size, DWORD type, DWORD protect) {
    count(size);
    return real_VirtualAlloc(at, size, type, protect);
}

static void *__cdecl counted_malloc(size_t size) {
    count(size);
    return real_malloc(size);
}

static void *__cdecl counted_calloc(size_t count_of, size_t size) {
    count(count_of * size);
    return real_calloc(count_of, size);
}

static void *__cdecl counted_realloc(void *block, size_t size) {
    if (size > 0) count(size);
    return real_realloc(block, size);
}

static void *__cdecl counted__aligned_malloc(size_t size, size_t alignment) {
    count(size);
    return real__aligned_malloc(size, alignment);
}

static void *__cdecl counted__aligned_realloc(void *block, size_t size, size_t alignment) {
    if (size > 0) count(size);
    return real__aligned_realloc(block, size, alignment);
}

struct hook {
    const char *name;
    void *counted;
    void **real;
};

/* The allocators this program counts, by the name the DLL imports them by;
 * scripts/lib/pico_windows_package.py holds its own list to this one. */
#define HOOK(name) {#name, (void *)counted_##name, (void **)&real_##name}
static const struct hook HOOKS[] = {
    HOOK(HeapAlloc), HOOK(HeapReAlloc), HOOK(VirtualAlloc),    HOOK(malloc),
    HOOK(calloc),    HOOK(realloc),     HOOK(_aligned_malloc), HOOK(_aligned_realloc),
};

/* Allocators of the system and the C runtime this program has no counting slot for: a DLL that
 * imports one allocates where no count reaches. */
static const char *const UNCOUNTED_ALLOCATORS[] = {
    "RtlAllocateHeap", "RtlReAllocateHeap", "RtlCreateHeap", "HeapCreate", "LocalAlloc",
    "LocalReAlloc", "GlobalAlloc", "GlobalReAlloc", "VirtualAllocEx", "VirtualAllocExNuma",
    "VirtualAlloc2", "NtAllocateVirtualMemory", "ZwAllocateVirtualMemory", "CoTaskMemAlloc",
    "CoTaskMemRealloc", "_recalloc", "_expand", "_malloc_base", "_calloc_base", "_realloc_base",
    "_aligned_offset_malloc", "_aligned_offset_realloc", "_aligned_recalloc", "_malloc_dbg",
    "_calloc_dbg", "_realloc_dbg",
};

/* The ways to find a function by name at run time: what they find has no slot of the import
 * table, so an allocator reached through one would not be counted. */
static const char *const DYNAMIC_RESOLVERS[] = {
    "GetProcAddress",
    "LdrGetProcedureAddress",
    "LdrGetProcedureAddressEx",
    "LdrGetProcedureAddressForCaller",
};

static int named_in(const char *name, const char *const *names, size_t count_of) {
    for (size_t i = 0; i < count_of; i++) {
        if (strcmp(name, names[i]) == 0) return 1;
    }
    return 0;
}

static const struct hook *hook_of(const char *name) {
    for (size_t i = 0; i < sizeof HOOKS / sizeof HOOKS[0]; i++) {
        if (strcmp(name, HOOKS[i].name) == 0) return &HOOKS[i];
    }
    return NULL;
}

/* The bytes of the image loaded at module, at the address rva. */
static void *at_rva(HMODULE module, DWORD rva) { return (BYTE *)module + rva; }

static IMAGE_DATA_DIRECTORY image_directory(HMODULE module, int index) {
    const IMAGE_DOS_HEADER *dos = (const IMAGE_DOS_HEADER *)module;
    const IMAGE_NT_HEADERS *nt = (const IMAGE_NT_HEADERS *)at_rva(module, (DWORD)dos->e_lfanew);
    return nt->OptionalHeader.DataDirectory[index];
}

/* Whether the functions this program imports from one DLL (d, a row of the program's own import
 * table, whose names the loader leaves as they were linked) make it a DLL of the library: the
 * session's open, which the core exports, or one of wz's own doors, which the doors' library
 * exports where it is a DLL of its own. *opens is whether the open is among them. */
static int of_the_library(HMODULE exe, const IMAGE_IMPORT_DESCRIPTOR *d, int *opens) {
    int named = 0;
    *opens = 0;
    if (d->OriginalFirstThunk == 0) return 0;
    const IMAGE_THUNK_DATA *names = (const IMAGE_THUNK_DATA *)at_rva(exe, d->OriginalFirstThunk);
    for (; names->u1.AddressOfData != 0; names++) {
        if (IMAGE_SNAP_BY_ORDINAL(names->u1.Ordinal)) continue;
        const char *name =
            (const char *)((const IMAGE_IMPORT_BY_NAME *)at_rva(exe, (DWORD)names->u1.AddressOfData))->Name;
        if (strcmp(name, "z_open") == 0) {
            *opens = 1;
            named = 1;
        } else if (strncmp(name, "zext_", 5) == 0) {
            named = 1;
        }
    }
    return named;
}

/* Point the import slot at counted, keeping what it pointed at. */
static int redirect(void **slot, const struct hook *hook) {
    DWORD was;
    if (!VirtualProtect(slot, sizeof *slot, PAGE_READWRITE, &was)) return 0;
    if (*hook->real == NULL) *hook->real = *slot;
    *slot = hook->counted;
    DWORD unused;
    VirtualProtect(slot, sizeof *slot, was, &unused);
    return 1;
}

/* Whether one import of dll by the library's DLL file, named name (NULL for one by ordinal),
 * leaves the count whole; a counted allocator imported in place (slot not NULL) is redirected to
 * its counter. */
static int import_held(const char *file, const char *dll, const char *name, void **slot) {
    if (name == NULL) {
        CHECK(0, "%s imports a function of %s by ordinal, which this program cannot name", file, dll);
        return 0;
    }
    const struct hook *hook = hook_of(name);
    if (hook != NULL && slot == NULL) {
        CHECK(0, "%s imports %s of %s late (delay-load), whose slot the loader writes", file, name, dll);
        return 0;
    }
    if (hook != NULL) {
        int redirected = redirect(slot, hook);
        CHECK(redirected, "the import slot of %s of %s in %s cannot be written", name, dll, file);
        return redirected;
    }
    if (named_in(name, UNCOUNTED_ALLOCATORS, sizeof UNCOUNTED_ALLOCATORS / sizeof UNCOUNTED_ALLOCATORS[0])) {
        CHECK(0, "%s imports %s of %s, an allocator this program does not count", file, name, dll);
        return 0;
    }
    if (named_in(name, DYNAMIC_RESOLVERS, sizeof DYNAMIC_RESOLVERS / sizeof DYNAMIC_RESOLVERS[0])) {
        CHECK(0, "%s imports %s of %s, which finds a function no import slot shows", file, name, dll);
        return 0;
    }
    return 1;
}

/* Every import of one DLL of the library (library, loaded from file) read, the allocators it
 * imports redirected to their counters: whether the count of what it asks is whole. */
static int library_held(HMODULE library, const char *file) {
    int held = 1;
    IMAGE_DATA_DIRECTORY imports = image_directory(library, IMAGE_DIRECTORY_ENTRY_IMPORT);
    if (imports.VirtualAddress != 0) {
        const IMAGE_IMPORT_DESCRIPTOR *d =
            (const IMAGE_IMPORT_DESCRIPTOR *)at_rva(library, imports.VirtualAddress);
        for (; d->Name != 0; d++) {
            const char *dll = (const char *)at_rva(library, d->Name);
            if (d->OriginalFirstThunk == 0) {
                CHECK(0, "the imports of %s by %s carry no names", dll, file);
                held = 0;
                continue;
            }
            const IMAGE_THUNK_DATA *names = (const IMAGE_THUNK_DATA *)at_rva(library, d->OriginalFirstThunk);
            void **slots = (void **)at_rva(library, d->FirstThunk);
            for (size_t i = 0; names[i].u1.AddressOfData != 0; i++) {
                const char *name = IMAGE_SNAP_BY_ORDINAL(names[i].u1.Ordinal)
                                       ? NULL
                                       : (const char *)((const IMAGE_IMPORT_BY_NAME *)at_rva(
                                                            library, (DWORD)names[i].u1.AddressOfData))
                                             ->Name;
                held &= import_held(file, dll, name, &slots[i]);
            }
        }
    }
    IMAGE_DATA_DIRECTORY late = image_directory(library, IMAGE_DIRECTORY_ENTRY_DELAY_IMPORT);
    if (late.VirtualAddress != 0) {
        const IMAGE_DELAYLOAD_DESCRIPTOR *d =
            (const IMAGE_DELAYLOAD_DESCRIPTOR *)at_rva(library, late.VirtualAddress);
        for (; d->DllNameRVA != 0; d++) {
            const char *dll = (const char *)at_rva(library, d->DllNameRVA);
            const IMAGE_THUNK_DATA *names = (const IMAGE_THUNK_DATA *)at_rva(library, d->ImportNameTableRVA);
            for (size_t i = 0; names[i].u1.AddressOfData != 0; i++) {
                const char *name = IMAGE_SNAP_BY_ORDINAL(names[i].u1.Ordinal)
                                       ? NULL
                                       : (const char *)((const IMAGE_IMPORT_BY_NAME *)at_rva(
                                                            library, (DWORD)names[i].u1.AddressOfData))
                                             ->Name;
                held &= import_held(file, dll, name, NULL);
            }
        }
    }
    return held;
}

/* Every DLL of the library this program imports from, held as library_held holds one: whether the
 * count is whole. One of them is the DLL the open comes from; a DLL of the library the program
 * names no function of is not among them, so the package's test reads the program's imports
 * (scripts/lib/pico_windows_package.py, unnamed_libraries). */
static int stand_in_front(void) {
    HMODULE exe = GetModuleHandleW(NULL);
    IMAGE_DATA_DIRECTORY imports = image_directory(exe, IMAGE_DIRECTORY_ENTRY_IMPORT);
    int core = 0;
    int held = 1;
    if (imports.VirtualAddress != 0) {
        const IMAGE_IMPORT_DESCRIPTOR *d = (const IMAGE_IMPORT_DESCRIPTOR *)at_rva(exe, imports.VirtualAddress);
        for (; d->Name != 0; d++) {
            int opens;
            if (!of_the_library(exe, d, &opens)) continue;
            const char *file = (const char *)at_rva(exe, d->Name);
            HMODULE library = GetModuleHandleA(file);
            CHECK(library != NULL, "%s, which this program imports from, is no loaded module", file);
            if (library == NULL) {
                held = 0;
                continue;
            }
            core |= opens;
            held &= library_held(library, file);
        }
    }
    CHECK(core, "no loaded module is the one this program imports z_open from");
    return held && core;
}
#elif defined(__GLIBC__)
static int stand_in_front(void) { return 1; }
#else
static int stand_in_front(void) { return 0; }
#endif

#if Z_FEATURE_MULTI_THREAD == 0
/* One turn of the program's own loop over its session: read what arrived (callbacks run here),
 * keep the lease, and run what is due. The read's and the KeepAlive's codes tell a transport with
 * no peer and a read that found nothing, as zenoh-pico's do, and end no loop; a closed session is
 * the loop's end, which the spin answers. */
static int step(const z_owned_session_t *s) {
    (void)zp_read(z_session_loan(s), NULL);
    (void)zp_send_keep_alive(z_session_loan(s), NULL);
    return zp_spin_once(z_session_loan(s)) ? 1 : 0;
}
#endif

/* One turn of the program's loop: a step of the session it drives in the single-threaded arm, a
 * pause of at least ms in which the library's task drives it in the multi-threaded one. */
static int turn(const z_owned_session_t *s, unsigned ms) {
#if Z_FEATURE_MULTI_THREAD == 0
    (void)ms;
    return step(s);
#else
    (void)s;
    z_sleep_ms(ms);
    return 1;
#endif
}

/* In the multi-threaded arm, the library's own tasks, started before the count as a program of
 * that arm starts them (pico's examples call both); the single-threaded arm has none. */
static void start_tasks(z_owned_session_t *s) {
#if Z_FEATURE_MULTI_THREAD == 1
    z_result_t read_task = zp_start_read_task(z_session_loan_mut(s), NULL);
    CHECK(read_task == Z_OK, "zp_start_read_task (rc %d)", (int)read_task);
    z_result_t lease_task = zp_start_lease_task(z_session_loan_mut(s), NULL);
    CHECK(lease_task == Z_OK, "zp_start_lease_task (rc %d)", (int)lease_task);
#else
    (void)s;
#endif
}

/* The library that holds the doors of the additional features, asked what interface it needs
 * before the open. The answer is not what is read: the call is this program's import from that
 * library, which where the doors are a DLL of their own is what puts that DLL among the ones the
 * count stands in front of. A build with none of those features has no such library. */
static void ask_additional(void) {
#if defined(NO_HEAP_ADDITIONAL)
    zext_interface_version_t needed;
    needed.struct_size = sizeof needed;
    z_result_t bound = zext_additional_interface(&needed);
    CHECK(bound == Z_OK, "the doors of the additional features do not run over this core (rc %d)", (int)bound);
#endif
}

static void start_counting(void) { SHARED_SET(&counting, 1); }

/* One frame of a recorded stack, as its module's file name and its address in that module. */
#if defined(_WIN32)
static void print_frame(const char *family, size_t record, void *at) {
    HMODULE module = NULL;
    char path[MAX_PATH] = "?";
    if (GetModuleHandleExA(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                           (LPCSTR)at, &module)) {
        GetModuleFileNameA(module, path, (DWORD)sizeof path);
    }
    const char *name = strrchr(path, '\\');
    name = name != NULL ? name + 1 : path;
    size_t offset = module != NULL ? (size_t)((const BYTE *)at - (const BYTE *)module) : (size_t)at;
    printf("no-heap-site: %s #%zu   %s+0x%zx\n", family, record, name, offset);
}
#endif

/* The sites recorded since the count started, when they were asked for; printed once the count
 * stopped, as printing allocates. */
static void print_sites(const char *family) {
    if (!sites_asked) return;
    unsigned long long taken = (unsigned long long)WIDE_GET(&sites_taken);
    size_t kept = taken < SITE_RECORDS ? (size_t)taken : SITE_RECORDS;
    printf("no-heap-site: %s %llu recorded, %zu kept\n", family, taken, kept);
    for (size_t i = 0; i < kept; i++) {
        printf("no-heap-site: %s #%zu size=%zu\n", family, i, sites[i].size);
#if defined(_WIN32)
        for (int f = 0; f < sites[i].frames; f++) print_frame(family, i, sites[i].frame[f]);
#elif defined(__GLIBC__)
        backtrace_symbols_fd(sites[i].frame, sites[i].frames, fileno(stdout));
#endif
    }
}

/* Stop counting, and print the family's line, appended to the reading when one is named; the
 * line is written after the count ends, as writing it allocates. */
static void report(const char *family, int rounds) {
    SHARED_SET(&counting, 0);
    char line[160];
    if (in_front) {
        unsigned long long allocs = (unsigned long long)WIDE_GET(&counted_allocs);
        unsigned long long bytes = (unsigned long long)WIDE_GET(&counted_bytes);
        snprintf(line, sizeof line,
                 "no-heap: %s allocs=%llu bytes=%llu rounds=%d windows=1 max_allocs=%llu grown=0", family,
                 allocs, bytes, rounds, allocs);
    } else {
        snprintf(line, sizeof line, "no-heap: %s not-built", family);
    }
    printf("%s\n", line);
    print_sites(family);
    const char *path = getenv("WZ_NO_HEAP_READING");
    if (path != NULL && path[0] != '\0') {
        FILE *reading = fopen(path, "a");
        CHECK(reading != NULL, "the reading %s cannot be opened", path);
        if (reading != NULL) {
            fprintf(reading, "%s\n", line);
            fclose(reading);
        }
    }
}

#if !defined(NO_HEAP_LOG)
/* The line of a family the library was built without: read as not measured. */
static void report_not_built(const char *family) {
    char line[160];
    snprintf(line, sizeof line, "no-heap: %s not-built", family);
    printf("%s\n", line);
    const char *path = getenv("WZ_NO_HEAP_READING");
    if (path != NULL && path[0] != '\0') {
        FILE *reading = fopen(path, "a");
        CHECK(reading != NULL, "the reading %s cannot be opened", path);
        if (reading != NULL) {
            fprintf(reading, "%s\n", line);
            fclose(reading);
        }
    }
}
#endif

/* ---- the listening role ------------------------------------------------------------------- */

/* The puts the listener was handed: the dialler's client's first, its peer's second, its third
 * session's last. */
static void on_put(z_loaned_sample_t *sample, void *arg) {
    shared_int *received = (shared_int *)arg;
    size_t len = z_bytes_len(z_sample_payload(sample));
    int of = len == sizeof PEER_PUT_PAYLOAD - 1 ? 1 : len == sizeof LOG_PUT_PAYLOAD - 1 ? 2 : 0;
    SHARED_ADD(&received[of], 1);
}

#if defined(NO_HEAP_LOG)
/* What the sink of the library's log was handed: every record, and the ends of links among them.
 * It reads the record in place and keeps nothing, so whatever the count sees is the library's. */
static shared_int log_records;
static shared_int log_link_ends;

static void ZEXT_CALL on_log(void *context, const zext_log_record_t *record) {
    (void)context;
    SHARED_ADD(&log_records, 1);
    if (record->message != NULL && strstr(record->message, "ended: ") != NULL) SHARED_ADD(&log_link_ends, 1);
}
#endif

/* Whether the listener was handed no put for STALL_MS, read from the puts it was handed so far
 * (received) and those of the turn before (*seen), the last new one at *since. */
static int stalled(shared_int *received, long *seen, z_clock_t *since) {
    long now = SHARED_GET(&received[0]) + SHARED_GET(&received[1]) + SHARED_GET(&received[2]);
    if (now != *seen) {
        *seen = now;
        *since = z_clock_now();
    }
    return z_clock_elapsed_ms(since) >= STALL_MS;
}

static void on_node(const z_id_t *id, void *arg) {
    (void)id;
    ++*(int *)arg;
}

/* Whether a session of the dialler is linked to the listener, a client's or a peer's: a peer
 * lists it among its peers and a client among its routers. Asked only outside a count. */
static int linked(const z_owned_session_t *s) {
    int nodes = 0;
    z_owned_closure_zid_t each;
    z_closure_zid(&each, on_node, NULL, &nodes);
    z_result_t asked = z_info_peers_zid(z_session_loan(s), z_closure_zid_move(&each));
    CHECK(asked == Z_OK, "z_info_peers_zid (rc %d)", (int)asked);
    z_closure_zid(&each, on_node, NULL, &nodes);
    asked = z_info_routers_zid(z_session_loan(s), z_closure_zid_move(&each));
    CHECK(asked == Z_OK, "z_info_routers_zid (rc %d)", (int)asked);
    return nodes > 0;
}

static void run_listener(const char *locator) {
    static shared_int received[3];
    z_owned_config_t config;
    z_config_default(&config);
    zp_config_insert(z_config_loan_mut(&config), Z_CONFIG_LISTEN_KEY, locator);
    z_owned_session_t s;
    z_result_t opened = z_open(&s, z_config_move(&config), NULL);
    CHECK(opened == Z_OK, "the listening session did not open on %s (rc %d)", locator, (int)opened);
    if (opened != Z_OK) return;
    start_tasks(&s);
    start_counting();

    z_view_keyexpr_t put_ke;
    z_view_keyexpr_from_str(&put_ke, PUT_KEY);
    z_owned_closure_sample_t on_sample;
    z_closure_sample(&on_sample, on_put, NULL, (void *)received);
    z_owned_subscriber_t sub;
    z_result_t declared = z_declare_subscriber(z_session_loan(&s), &sub, z_view_keyexpr_loan(&put_ke),
                                               z_closure_sample_move(&on_sample), NULL);

    z_clock_t since = z_clock_now();
    long seen = 0;
    int alive = 1;
    while (alive && (SHARED_GET(&received[0]) < RECEIVED || SHARED_GET(&received[1]) < RECEIVED) &&
           !stalled(received, &seen, &since)) {
        alive = turn(&s, PAUSE_MS);
    }
    int of_client = (int)SHARED_GET(&received[0]);
    int of_peer = (int)SHARED_GET(&received[1]);
    report(FAMILY_LISTEN, of_client + of_peer);
    CHECK(declared == Z_OK, "z_declare_subscriber (rc %d)", (int)declared);
    CHECK(alive, "the session ended under the program's loop");
    CHECK(of_client >= RECEIVED, "the subscriber was handed %d put(s) of a client's %d", of_client, RECEIVED);
    CHECK(of_peer >= RECEIVED, "the subscriber was handed %d put(s) of a peer's %d", of_peer, RECEIVED);

#if defined(NO_HEAP_LOG)
    /* The same subscriber with the library's log handed to a sink at its most detailed level, set
     * before this count: the dialler's third session's puts, and the end of a link, the peer's
     * or that session's, handed to the sink within it. */
    zext_log_sink_t sink = {sizeof sink, NULL, on_log, NULL};
    z_result_t sink_set = zext_log_set_callback(&sink);
    z_result_t level_set = zext_log_set_level(ZEXT_LOG_LEVEL_TRACE);
    start_counting();
    while (alive && (SHARED_GET(&received[2]) < RECEIVED || SHARED_GET(&log_link_ends) < 1) &&
           !stalled(received, &seen, &since)) {
        alive = turn(&s, PAUSE_MS);
    }
    int of_log = (int)SHARED_GET(&received[2]);
    report(FAMILY_LOG_LISTEN, of_log);
    CHECK(sink_set == Z_OK, "zext_log_set_callback (rc %d)", (int)sink_set);
    CHECK(level_set == Z_OK, "zext_log_set_level (rc %d)", (int)level_set);
    CHECK(alive, "the session ended under the program's loop with a sink of the log");
    CHECK(of_log >= RECEIVED, "the subscriber was handed %d put(s) of the third session's %d", of_log, RECEIVED);
    CHECK(SHARED_GET(&log_link_ends) >= 1, "no link's end reached the sink within the count (%ld record(s))",
          (long)SHARED_GET(&log_records));
#else
    report_not_built(FAMILY_LOG_LISTEN);
#endif

    /* The rest of the puts of the dialler's last session and its close come after the count. That
     * session put by now, so once none is linked it left, and this one closes after it. */
    while (alive && linked(&s) && !stalled(received, &seen, &since)) {
        alive = turn(&s, PAUSE_MS);
    }
    CHECK(!linked(&s), "the dialler's last session did not leave the listener");
    if (declared == Z_OK) z_subscriber_drop(z_subscriber_move(&sub));
#if defined(NO_HEAP_LOG)
    CHECK(zext_log_set_callback(NULL) == Z_OK, "zext_log_set_callback(NULL)");
#endif
    CHECK(z_close(z_session_loan_mut(&s), NULL) == Z_OK, "z_close");
    z_session_drop(z_session_move(&s));
}

/* ---- the dialling role -------------------------------------------------------------------- */

/* One session of the dialler, opened in mode to the listener, which puts payload PUTS times:
 * whether it opened. Its allocations from its open to its last put are counted and reported as
 * family; a session given no family is not counted, as the one opened after the role's count
 * ended is not. */
static int dial_and_put(const char *locator, const char *mode, const char *payload, const char *family) {
    /* The listener is another process, which may not be listening yet: a refused open is tried
     * again. */
    z_owned_session_t s;
    z_result_t opened = -1;
    for (int attempt = 0; attempt < 100 && opened != Z_OK; attempt++) {
        z_owned_config_t config;
        z_config_default(&config);
        zp_config_insert(z_config_loan_mut(&config), Z_CONFIG_MODE_KEY, mode);
        zp_config_insert(z_config_loan_mut(&config), Z_CONFIG_CONNECT_KEY, locator);
        opened = z_open(&s, z_config_move(&config), NULL);
        if (opened != Z_OK) z_sleep_ms(100);
    }
    CHECK(opened == Z_OK, "the dialling %s did not open to %s (rc %d)", mode, locator, (int)opened);
    if (opened != Z_OK) return 0;
    start_tasks(&s);
    if (family != NULL) start_counting();

    z_view_keyexpr_t put_ke;
    z_view_keyexpr_from_str(&put_ke, PUT_KEY);
    int puts = 0;
    int refused = 0;
    z_clock_t started = z_clock_now();
    int alive = 1;
    while (alive && puts + refused < PUTS) {
        z_owned_bytes_t bytes;
        z_bytes_copy_from_str(&bytes, payload);
        if (z_put(z_session_loan(&s), z_view_keyexpr_loan(&put_ke), z_bytes_move(&bytes), NULL) == Z_OK) {
            puts++;
        } else {
            refused++;
        }
        alive = turn(&s, PUT_GAP_MS);
    }
    unsigned long took = z_clock_elapsed_ms(&started);
    if (family != NULL) report(family, puts);
    printf("pico-no-heap-after-open %s: the %s made %d put(s) in %lu ms\n", role, mode, puts, took);
    CHECK(alive, "the %s's session ended under the program's loop", mode);
    CHECK(refused == 0, "%d put(s) of the %s were refused", refused, mode);
    CHECK(puts == PUTS, "%d put(s) of the %s's %d were made", puts, mode, PUTS);

    z_clock_t ended = z_clock_now();
    while (alive && z_clock_elapsed_ms(&ended) < DIAL_TAIL_MS) {
        alive = turn(&s, PAUSE_MS);
    }
    CHECK(z_close(z_session_loan_mut(&s), NULL) == Z_OK, "z_close of the %s", mode);
    z_session_drop(z_session_move(&s));
    return 1;
}

static void run_dialer(const char *locator) {
    if (!dial_and_put(locator, "client", PUT_PAYLOAD, FAMILY_DIAL)) return;
    /* A peer's face on the listener, within the listener's count: this role's own count ended
     * with its client's puts, and an open after that reserves a session's memory anew. */
    dial_and_put(locator, "peer", PEER_PUT_PAYLOAD, NULL);
#if defined(NO_HEAP_LOG)
    /* The listener's count with a sink of its log: a client again, outside this role's count. */
    dial_and_put(locator, "client", LOG_PUT_PAYLOAD, NULL);
#endif
}

int main(int argc, char **argv) {
    /* Two processes write to one console: unbuffered, so the lines of each come out whole, and
     * the console takes no buffer from the heap while a count runs. */
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc != 3 || (strcmp(argv[1], "listen") != 0 && strcmp(argv[1], "dial") != 0)) {
        printf("usage: %s listen|dial <port>\n", argv[0]);
        return 2;
    }
    role = argv[1];
    int port = atoi(argv[2]);
    if (port <= 0 || port > 65535) {
        printf("pico-no-heap-after-open: the port '%s' is not one\n", argv[2]);
        return 2;
    }
    /* The first capture of a stack may load what it unwinds with, which allocates: taken here,
     * before any count, when the sites are asked for. */
    const char *asked = getenv("WZ_NO_HEAP_SITES");
    sites_asked = asked != NULL && asked[0] != '\0';
    if (sites_asked) {
        void *warm[2];
        (void)capture_frames(warm, 2);
    }
    /* Before the library runs anything, so no call of it is under way while a slot changes. */
    in_front = stand_in_front();
    ask_additional();
    char locator[64];
    snprintf(locator, sizeof locator, "tcp/127.0.0.1:%d", port);
    if (strcmp(role, "listen") == 0) {
        run_listener(locator);
    } else {
        run_dialer(locator);
    }
    printf("pico-no-heap-after-open %s: %d check(s), %d failure(s)\n", role, checks, failures);
    return failures == 0 ? 0 : 1;
}

#else
int main(void) {
    printf("pico-no-heap-after-open: the library's header arm has no publication or subscription\n");
    return 2;
}
#endif
