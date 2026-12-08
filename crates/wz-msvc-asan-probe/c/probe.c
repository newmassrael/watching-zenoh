/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * The program of the control of a DLL under AddressSanitizer (crates/wz-msvc-asan-probe): reads the
 * last byte of the DLL's global ("inside") or the byte past its end ("past") and prints it. Under
 * AddressSanitizer with the DLL's globals registered, "past" ends in the sanitizer's report of a
 * global-buffer-overflow before anything is printed.
 */
#include <stddef.h>
#include <stdio.h>
#include <string.h>

size_t probe_global_len(void);
unsigned char probe_global_read(size_t index);

int main(int argc, char **argv) {
    if (argc != 2 || (strcmp(argv[1], "inside") != 0 && strcmp(argv[1], "past") != 0)) {
        fprintf(stderr, "usage: probe inside|past\n");
        return 2;
    }
    size_t len = probe_global_len();
    size_t index = strcmp(argv[1], "past") == 0 ? len : len - 1;
    printf("read %u\n", (unsigned)probe_global_read(index));
    return 0;
}
