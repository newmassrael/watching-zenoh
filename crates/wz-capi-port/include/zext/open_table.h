/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * zext/open_table.h -- the constant bytes a session is opened from: what they
 * hold, and the head a program may read of them.
 *
 * Part of zext.h, whose opening comment states the rules every declaration
 * here follows; a program includes zext.h after zenoh-pico.h.
 */

#ifndef INCLUDE_ZEXT_OPEN_TABLE_H
#define INCLUDE_ZEXT_OPEN_TABLE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* ================================================ a table of what a config states
 *
 * What a config states, written once as constant bytes, so that the program
 * that opens a session reads no config text: a library of its own, built for a
 * host, makes them from a config document, and a small program of the build
 * prints them as a const
 * array. They hold no pointer and are the same on every target, little-endian,
 * so one array in flash serves every device that runs the program.
 *
 * A table holds what the config states and nothing it leaves unsaid, each under
 * a name or a number that is never given to anything else. So it is opened by
 * every library of its ABI major that knows what it states, whichever library
 * made it, and what a table leaves unsaid takes the defaults of the library that
 * opens it; a library of another major answers ZEXT_ERR_UNSUPPORTED for it, and
 * the table is made again. The whole of it is judged at the open, by the body
 * z_open judges a config by.
 *
 * zext_open_table_t is its head and all of it a program may read; the bytes
 * after it are told by no header. An array that is a member of a union with the
 * head lies where the head may, and needs no cast:
 *   static const union {
 *     uint32_t words[SIZE / 4];
 *     zext_open_table_t head;
 *   } table = {{...}};
 *   zext_open_from(&session, &table.head, sizeof table.words, NULL, NULL, NULL);
 * Since revision @abi-revision(open-table). */
typedef uint32_t zext_open_table_flags_t;
/* Opened by the build it was made for alone: a library of another conformance
 * digest refuses it. Without it, such a library opens it and says so in its log. */
#define ZEXT_OPEN_TABLE_BOUND ((zext_open_table_flags_t)1)
/* It waits for the program's transport (the document's zext/transport). */
#define ZEXT_OPEN_TABLE_ASKS_TRANSPORT ((zext_open_table_flags_t)2)
/* It names values the device brings (zext_open_value_t). */
#define ZEXT_OPEN_TABLE_ASKS_VALUES ((zext_open_table_flags_t)4)

/* The bytes are where the numbers say, and 56 of them, on every target.
 * digest is the conformance digest of the library that made the table: its
 * bytes in their order, each as two lowercase hex digits, are the 64 digits
 * after "sha256:" in what zext_library_get_conformance_digest answers of that
 * library, in one built with conformance-digest. */
typedef struct zext_open_table_t {
  size_t struct_size; /*  0 sizeof this struct */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  uint32_t table_format; /*  8 how the bytes after this struct are laid out */
  uint32_t table_size;   /* 12 every byte, this struct included */
  zext_open_table_flags_t flags; /* 16 ZEXT_OPEN_TABLE_* */
  uint8_t digest[32];            /* 20 */
  uint8_t reserved[4];           /* 52 zero */
} zext_open_table_t;

#ifdef __cplusplus
}
#endif

#endif /* INCLUDE_ZEXT_OPEN_TABLE_H */
