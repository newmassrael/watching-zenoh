// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
// The heap a process held at its worst, for the host side of the parity matrix
// (docs/upstream-parity.md section 5b). It is preloaded (LD_PRELOAD) into a program of either arm,
// the original and wz alike, so the two are counted by the same code: both libraries and the
// programs above them allocate through the C library's allocator (no crate of either side installs
// a global allocator of its own), and this file stands in front of it.
//
//   cc -O2 -fno-omit-frame-pointer -shared -fPIC -o heap_peak.so heap_peak.c
//   HEAP_PEAK_FILE=<file> LD_PRELOAD=heap_peak.so <program> ...
//
// What it counts: the bytes of every block the program holds, as the allocator gives them
// (`malloc_usable_size`, which is at least what was asked for), summed; the peak of that sum over
// the life of the program, and the number of blocks it obtained. The figures live in <file>, a page
// mapped shared, two little-endian 64-bit words: the peak, then the count. They are written as they
// move and not at exit, because the programs of the matrix are ended by a signal (a subscriber, a
// queryable and a publisher of the throughput pair run until they are stopped), and a signal runs
// no exit handler.
//
// Each program the preload reaches truncates the file when it starts: a launcher that executes the
// program (taskset, stdbuf) leaves the program's figures, not its own.
//
// The performance probe (perf_probe.c, under perf_matrix.py run --heap-shim) maps the same file and reads
// the count at each end of its role's window, so the order of the two words is its interface too.
//
// What it does not count: memory a library maps itself (mmap), thread stacks, and the allocator's
// own overhead and free lists. RSS (getrusage) is the cell that sees those.
//
// Where the blocks come from, with HEAP_SITES_FILE=<file> (perf_matrix.py run --heap-sites): each block
// of at least HEAP_SITES_MIN bytes (1024 when unset) the program obtains is written to <file> as
//
//   a <block, hex> <usable bytes> <offset,offset,... hex>
//
// and each such block it gives back as `f <block, hex>`, one write a line, the file opened to append, so
// the probe's own `m` line (perf_probe.c) marks where its role ended. The offsets are the return
// addresses of the calls under way on the allocating thread that lie in the code of an object whose path
// holds one of the words of HEAP_SITES_OBJECTS (colon-separated: the arm's library), innermost first, each
// from the object's load address, so `nm` of that object names them. They are read off the chain of frame
// pointers from the allocator's entry the program called (`site_frames`), never off a scan of the stack,
// where a word a returned call left reads as a frame of a call under way: the arm's libraries are linked
// without unwind tables, so a run with sites builds them, their callers and this file with frame pointers
// (perf_matrix.py reference and wz-arm --frame-pointers, scripts/pico-compare.sh heap-count), a build of
// its own apart from the ones timed and sized. Code built without them ends the chain or hides the calls
// it makes, never names another.

#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <link.h>
#include <malloc.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>

extern void *__libc_malloc(size_t size);
extern void *__libc_calloc(size_t count, size_t size);
extern void *__libc_realloc(void *ptr, size_t size);
extern void __libc_free(void *ptr);
extern void *__libc_memalign(size_t alignment, size_t size);
extern void *__libc_valloc(size_t size);
extern void *__libc_pvalloc(size_t size);

struct figures {
    _Atomic int64_t peak;
    _Atomic int64_t blocks;
};

// Until the constructor maps the file (the loader and the constructors that run before it allocate
// too), the figures are kept here and copied over when the file is mapped.
static struct figures early;
static struct figures *figures = &early;
// What the program holds now. It is not in the file: only the peak is a figure of the run.
static _Atomic int64_t live;

static void account(int64_t delta) {
    const int64_t now = atomic_fetch_add_explicit(&live, delta, memory_order_relaxed) + delta;
    if (delta <= 0) {
        return;
    }
    int64_t seen = atomic_load_explicit(&figures->peak, memory_order_relaxed);
    while (now > seen && !atomic_compare_exchange_weak_explicit(&figures->peak, &seen, now, memory_order_relaxed,
                                                                memory_order_relaxed)) {
    }
}

// --- where the blocks come from (HEAP_SITES_FILE) ---------------------------------------------------

// Enough for the allocator's frames and the collections' own before the function that owns a block.
#define SITE_FRAMES 12
// How many frames of the chain are walked, those of no object named among them.
#define SITE_WALK_FRAMES 256
#define SITE_RANGES 8
#define SITE_OBJECTS 4

struct text_range {
    uintptr_t lo, hi, base;
};

static int sites_fd = -1;
static size_t sites_min = 1024;
static char site_object_text[256];
static const char *site_objects[SITE_OBJECTS];
static int site_object_count;
static struct text_range site_ranges[SITE_RANGES];
static _Atomic int site_range_count;
// Set while a site is written: what the writing allocates (the C library reading a thread's stack)
// is not a site.
static __thread __attribute__((tls_model("initial-exec"))) int in_site;
static __thread __attribute__((tls_model("initial-exec"))) uintptr_t stack_top;

static int note_object(struct dl_phdr_info *info, size_t size, void *data) {
    (void)size;
    int *found = data;
    const char *name = info->dlpi_name;
    int wanted = 0;
    for (int i = 0; name != NULL && i < site_object_count && !wanted; i++) {
        wanted = strstr(name, site_objects[i]) != NULL;
    }
    for (int i = 0; wanted && i < info->dlpi_phnum && *found < SITE_RANGES; i++) {
        const ElfW(Phdr) *ph = &info->dlpi_phdr[i];
        if (ph->p_type == PT_LOAD && (ph->p_flags & PF_X) != 0) {
            const uintptr_t lo = info->dlpi_addr + ph->p_vaddr;
            site_ranges[*found] = (struct text_range){lo, lo + ph->p_memsz, info->dlpi_addr};
            (*found)++;
        }
    }
    return 0;
}

// The code of the objects named, looked for until it is found: the program's own libraries are mapped
// before its first allocation of its own.
static int site_range_total(void) {
    int count = atomic_load_explicit(&site_range_count, memory_order_acquire);
    if (count == 0) {
        dl_iterate_phdr(note_object, &count);
        atomic_store_explicit(&site_range_count, count, memory_order_release);
    }
    return count;
}

static uintptr_t thread_stack_top(void) {
    if (stack_top == 0) {
        pthread_attr_t attr;
        void *lo = NULL;
        size_t bytes = 0;
        if (pthread_getattr_np(pthread_self(), &attr) == 0) {
            if (pthread_attr_getstack(&attr, &lo, &bytes) == 0) stack_top = (uintptr_t)lo + bytes;
            pthread_attr_destroy(&attr);
        }
        // A stack whose top is not known is scanned for nothing.
        if (stack_top == 0) stack_top = 1;
    }
    return stack_top;
}

// The frame of the allocator's entry the program called (malloc, calloc, realloc, ...), taken there and
// handed down, so the chain starts at the record the entry's own call made: the caller's frame pointer,
// then the return address into the caller. Taking it makes the entry keep a frame pointer of its own,
// whatever this file is compiled with.
#define ENTRY_FRAME() ((const uintptr_t *)__builtin_frame_address(0))

// The calls under way from `entry` (`ENTRY_FRAME`) outward whose return addresses lie in the code of the
// objects named, innermost first, each from its object's load address. Each frame of a build with frame
// pointers holds, at its frame pointer, its caller's frame pointer and then the address its call returns
// to, so a record walked is a call not yet returned. The walk only climbs the thread's stack: a record
// below the last, past the stack's top or out of alignment ends it, which the thread's first frame (its
// saved pointer zero) and a frame of code built without frame pointers (whose register holds no record)
// do. Frames of code not named are walked past and not written.
static int site_frames(const uintptr_t *entry, uintptr_t *frames) {
    const uintptr_t top = thread_stack_top();
    const int ranges = site_range_total();
    const uintptr_t *record = entry;
    int n = 0;
    for (int walked = 0; walked < SITE_WALK_FRAMES && n < SITE_FRAMES; walked++) {
        const uintptr_t at = (uintptr_t)record;
        if (at % sizeof(uintptr_t) != 0 || at > top || top - at < 2 * sizeof(uintptr_t)) {
            break;
        }
        const uintptr_t back = record[1];
        for (int r = 0; r < ranges; r++) {
            if (back > site_ranges[r].lo && back <= site_ranges[r].hi) {
                frames[n++] = back - site_ranges[r].base;
                break;
            }
        }
        const uintptr_t outer = record[0];
        if (outer <= at) {
            break;
        }
        record = (const uintptr_t *)outer;
    }
    return n;
}

static char *put_hex(char *at, uintptr_t value) {
    char digits[2 * sizeof(uintptr_t)];
    int n = 0;
    do {
        digits[n++] = "0123456789abcdef"[value & 15];
        value >>= 4;
    } while (value != 0);
    while (n > 0) *at++ = digits[--n];
    return at;
}

static char *put_dec(char *at, size_t value) {
    char digits[24];
    int n = 0;
    do {
        digits[n++] = (char)('0' + value % 10);
        value /= 10;
    } while (value != 0);
    while (n > 0) *at++ = digits[--n];
    return at;
}

static void site_obtained(void *block, size_t bytes, const uintptr_t *entry) {
    if (sites_fd < 0 || in_site || bytes < sites_min) return;
    in_site = 1;
    uintptr_t frames[SITE_FRAMES];
    const int n = site_frames(entry, frames);
    char line[32 + 24 + SITE_FRAMES * 20];
    char *at = line;
    *at++ = 'a';
    *at++ = ' ';
    at = put_hex(at, (uintptr_t)block);
    *at++ = ' ';
    at = put_dec(at, bytes);
    *at++ = ' ';
    for (int i = 0; i < n; i++) {
        if (i > 0) *at++ = ',';
        at = put_hex(at, frames[i]);
    }
    *at++ = '\n';
    (void)!write(sites_fd, line, (size_t)(at - line));
    in_site = 0;
}

static void site_given_back(void *block, size_t bytes) {
    if (sites_fd < 0 || in_site || bytes < sites_min) return;
    char line[32];
    char *at = line;
    *at++ = 'f';
    *at++ = ' ';
    at = put_hex(at, (uintptr_t)block);
    *at++ = '\n';
    (void)!write(sites_fd, line, (size_t)(at - line));
}

static void *obtained(void *block, const uintptr_t *entry) {
    if (block != NULL) {
        const size_t bytes = malloc_usable_size(block);
        atomic_fetch_add_explicit(&figures->blocks, 1, memory_order_relaxed);
        account((int64_t)bytes);
        site_obtained(block, bytes, entry);
    }
    return block;
}

void *malloc(size_t size) { return obtained(__libc_malloc(size), ENTRY_FRAME()); }

void *calloc(size_t count, size_t size) { return obtained(__libc_calloc(count, size), ENTRY_FRAME()); }

void free(void *block) {
    if (block != NULL) {
        const size_t bytes = malloc_usable_size(block);
        account(-(int64_t)bytes);
        site_given_back(block, bytes);
        __libc_free(block);
    }
}

void *realloc(void *block, size_t size) {
    const uintptr_t *entry = ENTRY_FRAME();
    if (block == NULL) {
        return obtained(__libc_realloc(NULL, size), entry);
    }
    const int64_t before = (int64_t)malloc_usable_size(block);
    // Given back before the C library can hand the place to another thread; obtained again below.
    site_given_back(block, (size_t)before);
    void *moved = __libc_realloc(block, size);
    if (moved != NULL) {
        const size_t after = malloc_usable_size(moved);
        account((int64_t)after - before);
        site_obtained(moved, after, entry);
    } else if (size == 0) {
        // The C library frees the block and returns nothing for a size of zero.
        account(-before);
    } else {
        // A failed realloc leaves the block where it was.
        site_obtained(block, (size_t)before, entry);
    }
    // A failed realloc leaves the block where it was: nothing moved.
    return moved;
}

int posix_memalign(void **out, size_t alignment, size_t size) {
    if (alignment % sizeof(void *) != 0 || (alignment & (alignment - 1)) != 0) {
        return EINVAL;
    }
    void *block = obtained(__libc_memalign(alignment, size), ENTRY_FRAME());
    if (block == NULL) {
        return ENOMEM;
    }
    *out = block;
    return 0;
}

void *aligned_alloc(size_t alignment, size_t size) {
    return obtained(__libc_memalign(alignment, size), ENTRY_FRAME());
}

void *memalign(size_t alignment, size_t size) { return obtained(__libc_memalign(alignment, size), ENTRY_FRAME()); }

void *valloc(size_t size) { return obtained(__libc_valloc(size), ENTRY_FRAME()); }

void *pvalloc(size_t size) { return obtained(__libc_pvalloc(size), ENTRY_FRAME()); }

static void open_sites(void) {
    const char *path = getenv("HEAP_SITES_FILE");
    const char *objects = getenv("HEAP_SITES_OBJECTS");
    if (path == NULL || *path == '\0' || objects == NULL || *objects == '\0') return;
    const char *least = getenv("HEAP_SITES_MIN");
    if (least != NULL && *least != '\0') sites_min = (size_t)strtoull(least, NULL, 10);
    strncpy(site_object_text, objects, sizeof site_object_text - 1);
    for (char *word = site_object_text; word != NULL && *word != '\0' && site_object_count < SITE_OBJECTS;) {
        site_objects[site_object_count++] = word;
        word = strchr(word, ':');
        if (word != NULL) *word++ = '\0';
    }
    sites_fd = open(path, O_WRONLY | O_CREAT | O_TRUNC | O_APPEND | O_CLOEXEC, 0644);
}

__attribute__((constructor)) static void map_figures(void) {
    open_sites();
    const char *path = getenv("HEAP_PEAK_FILE");
    if (path == NULL || *path == '\0') {
        return;
    }
    const int fd = open(path, O_RDWR | O_CREAT | O_TRUNC | O_CLOEXEC, 0644);
    if (fd < 0) {
        return;
    }
    if (ftruncate(fd, (off_t)sizeof(struct figures)) != 0) {
        close(fd);
        return;
    }
    void *page = mmap(NULL, sizeof(struct figures), PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    close(fd);
    if (page == MAP_FAILED) {
        return;
    }
    struct figures *mapped = page;
    atomic_store_explicit(&mapped->peak, atomic_load_explicit(&early.peak, memory_order_relaxed),
                          memory_order_relaxed);
    atomic_store_explicit(&mapped->blocks, atomic_load_explicit(&early.blocks, memory_order_relaxed),
                          memory_order_relaxed);
    figures = mapped;
}
