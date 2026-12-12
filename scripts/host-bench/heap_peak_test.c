// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
// The heap shim's site of a block (heap_peak.c, HEAP_SITES_FILE) where the stack below the allocating call
// holds the return addresses of calls that have returned: the block's innermost frame is the call that
// obtained it, and no frame is a call that had returned before. One file, built twice: as the library whose
// code the shim names frames in (-DHEAP_SITE_TEST_LIBRARY), whose call leaves its return addresses deep in the
// stack and returns before the same function allocates, and as the program that calls it and reads what the
// shim wrote. Built with frame pointers, as a run with sites builds the arms (scripts/pico-compare.sh
// heap-count):
//
//   cc -O2 -fno-omit-frame-pointer -shared -fPIC -DHEAP_SITE_TEST_LIBRARY -o DIR/libheap_site_test.so heap_peak_test.c
//   cc -O2 -fno-omit-frame-pointer -o DIR/heap_peak_test heap_peak_test.c -LDIR -lheap_site_test -Wl,-rpath,DIR
//   HEAP_SITES_FILE=FILE HEAP_SITES_OBJECTS=libheap_site_test HEAP_SITES_MIN=1 LD_PRELOAD=heap_peak.so
//       DIR/heap_peak_test FILE    (one command)
//
// Exit 0 when the block's frames are the calls under way, 1 when one is not, 2 when the shim wrote no site of
// the block or the library's functions were not found.

#define _GNU_SOURCE
#include <dlfcn.h>
#include <link.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

void *heap_site_test_alloc(size_t bytes);
int heap_site_test_leave(int depth);

#ifdef HEAP_SITE_TEST_LIBRARY

static volatile int sink;

// Each level a frame with room of its own, the call not in tail position so no level is folded into the one
// above it. The room holds copies of the level's return address, which follows a call in this function, as a
// spilled register or a pointer to code does: words that read as a frame of a call that has returned.
__attribute__((noinline)) int heap_site_test_leave(int depth) {
    volatile uintptr_t room[8];
    for (int i = 0; i < 8; i++) {
        room[i] = (uintptr_t)__builtin_return_address(0);
    }
    if (depth > 0) {
        sink += heap_site_test_leave(depth - 1);
    }
    return (int)(room[0] & 1);
}

// The deep call returns before the allocation, so the words it left lie where the allocator's own frames
// go next; the allocation is not in tail position, so this frame is under way while it runs.
__attribute__((noinline)) void *heap_site_test_alloc(size_t bytes) {
    sink += heap_site_test_leave(64);
    void *block = malloc(bytes);
    sink += 1;
    return block;
}

#else

// The offsets in its object of the function at `fn`, from its symbol's size.
static int extent(void *fn, uintptr_t *start, uintptr_t *end) {
    Dl_info info;
    const ElfW(Sym) *symbol = NULL;
    if (dladdr1(fn, &info, (void **)&symbol, RTLD_DL_SYMENT) == 0 || symbol == NULL || symbol->st_size == 0) {
        return 0;
    }
    *start = (uintptr_t)fn - (uintptr_t)info.dli_fbase;
    *end = *start + symbol->st_size;
    return 1;
}

int main(int argc, char **argv) {
    if (argc != 2) {
        fprintf(stderr, "usage: heap_peak_test SITES_FILE (under the heap shim, HEAP_SITES_FILE=SITES_FILE)\n");
        return 2;
    }
    uintptr_t alloc_lo, alloc_hi, leave_lo, leave_hi;
    if (!extent((void *)heap_site_test_alloc, &alloc_lo, &alloc_hi)
        || !extent((void *)heap_site_test_leave, &leave_lo, &leave_hi)) {
        fprintf(stderr, "heap_peak_test: the library's functions were not found\n");
        return 2;
    }
    void *block = heap_site_test_alloc(4096);
    char want[40];
    snprintf(want, sizeof want, "a %lx ", (unsigned long)(uintptr_t)block);
    FILE *sites = fopen(argv[1], "r");
    char line[1024], site[1024];
    char *frames = NULL;
    while (sites != NULL && fgets(line, sizeof line, sites) != NULL) {
        if (strncmp(line, want, strlen(want)) == 0) {
            // After the block and its bytes: the frames, innermost first.
            memcpy(site, line, sizeof site);
            frames = strchr(site + strlen(want), ' ');
        }
    }
    if (sites != NULL) {
        fclose(sites);
    }
    if (frames == NULL) {
        fprintf(stderr, "heap_peak_test: the shim wrote no site of the block %s\n", want + 2);
        free(block);
        return 2;
    }
    free(block);
    int n = 0, held = 1;
    for (char *word = strtok(frames + 1, ",\n"); word != NULL; word = strtok(NULL, ",\n"), n++) {
        const uintptr_t frame = (uintptr_t)strtoull(word, NULL, 16);
        if (n == 0 && !(frame > alloc_lo && frame <= alloc_hi)) {
            printf("heap_peak_test: the innermost frame %lx is not the allocating call (heap_site_test_alloc at "
                   "%lx-%lx)\n", (unsigned long)frame, (unsigned long)alloc_lo, (unsigned long)alloc_hi);
            held = 0;
        }
        if (frame > leave_lo && frame <= leave_hi) {
            printf("heap_peak_test: frame %d, %lx, is a call that had returned (heap_site_test_leave at %lx-%lx)\n", n,
                   (unsigned long)frame, (unsigned long)leave_lo, (unsigned long)leave_hi);
            held = 0;
        }
    }
    if (n == 0) {
        printf("heap_peak_test: the site of the block names no frame\n");
        held = 0;
    }
    if (held) {
        printf("heap_peak_test: the block's %d frame(s) are the calls under way, the allocating call innermost\n", n);
    }
    return held ? 0 : 1;
}

#endif
