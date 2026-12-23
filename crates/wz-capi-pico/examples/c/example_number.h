/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * How the C examples of the pico C ABI read a number out of the text a sample carries: one
 * reader, over strtol, which checks where the number ends and that it fits an int. The scanf
 * family is not used: MSVC holds it unsafe (C4996), which a program built with /W4 /WX, as the
 * package builds the examples, refuses to compile.
 *
 * example_common.h includes this file; a program that does not share the rest of that header
 * includes this one alone.
 */

#ifndef ZEXT_EXAMPLE_NUMBER_H
#define ZEXT_EXAMPLE_NUMBER_H

#include <errno.h>
#include <limits.h>
#include <stdlib.h>
#include <string.h>

/* The number `text` holds after `prefix`: 1, with the number in *out, when `text` is `prefix`
 * then a decimal number that fits an int, an optional '-' and digits, then the character `ends`
 * ('\0' where the number ends the text, any other where the sender writes more after it); 0, with
 * *out left as it was, for any other text. The end is the caller's, as the sender's format is. */
static inline int ex_number_after(const char *text, const char *prefix, char ends, int *out) {
    size_t at = strlen(prefix);
    if (strncmp(text, prefix, at) != 0) return 0;
    const char *digits = text + at;
    const char *first = digits[0] == '-' ? digits + 1 : digits;
    if (*first < '0' || *first > '9') return 0;
    char *end = NULL;
    errno = 0;
    long value = strtol(digits, &end, 10);
    if (*end != ends || errno == ERANGE) return 0;
#if LONG_MAX > INT_MAX
    if (value < INT_MIN || value > INT_MAX) return 0;
#endif
    *out = (int)value;
    return 1;
}

#endif /* ZEXT_EXAMPLE_NUMBER_H */
