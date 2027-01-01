/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 */

/*
 * wz_open_table.h -- a host's library that makes an open table of a config document and tells one
 * as text. The library a device runs reads tables (zext_open_from) and makes none.
 * libwz_open_table.so / wz_open_table.dll; every name it exports begins wz_open_table_. It shares
 * no type, handle or result code with another library, and the two may be linked into one process.
 *
 * EVERY CALL may be made from any thread, at the same time as others and from inside a callback.
 * Nothing is kept from one call to the next, and no memory of the library's is handed to the
 * program: every output goes into memory the program provides.
 *
 * LENGTHS, the one rule of both calls. *len is always written: on WZ_OPEN_TABLE_OK and on
 * WZ_OPEN_TABLE_E_SHORT the bytes the whole output takes, on every other answer 0. An output of
 * NULL with a capacity of 0 asks the length and answers OK. A capacity short of *len answers
 * E_SHORT and writes nothing to the output. NULL with a capacity above 0, and a NULL len, answer
 * E_NULL.
 *
 * WHICH LIBRARY OPENS A TABLE. A table states its layout (table_format) and the conformance
 * digest of the library that made it. zext_open_from answers ZEXT_ERR_UNSUPPORTED for another
 * table_format than it reads, and for a part it does not have and may not pass over. A table of
 * another digest it opens all the same, and says so in its log, unless the table was made with
 * WZ_OPEN_TABLE_BOUND, which it then answers ZEXT_ERR_UNSUPPORTED. The digest is the build's
 * configuration: a BOUND table opens in a device library of the configuration and the platform
 * this library was built with (zext_library_get_conformance_digest there; the text of a table
 * names its maker's). Within one ABI major a later library reads the table_format of an earlier
 * one.
 */
#ifndef WZ_OPEN_TABLE_H
#define WZ_OPEN_TABLE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef int32_t wz_open_table_result_t;
#define WZ_OPEN_TABLE_OK 0
#define WZ_OPEN_TABLE_E_NULL (-1)        /* an argument that may not be NULL is */
#define WZ_OPEN_TABLE_E_INVALID (-2)     /* a flag only a table's head holds; bytes that are no table */
#define WZ_OPEN_TABLE_E_UNSUPPORTED (-3) /* a flag or a table_format this library does not know */
#define WZ_OPEN_TABLE_E_CONFIG (-4)      /* the document is refused, why says for what */
#define WZ_OPEN_TABLE_E_MEMORY (-5)      /* the heap has no room */
#define WZ_OPEN_TABLE_E_SHORT (-6)       /* the output is short, *len says what it takes */

/* Opened by the build it was made for alone. */
#define WZ_OPEN_TABLE_BOUND ((uint32_t)1)

#define WZ_OPEN_TABLE_ABI_VERSION 1
uint32_t wz_open_table_abi_version(void);

/* The table of what the config document of document_len bytes states: JSON5, as
 * zext_config_apply_document reads one, UTF-8, no NUL byte needed at its end. flags is 0 or
 * WZ_OPEN_TABLE_BOUND. len counts the table's bytes; a device's array of them lies at a multiple
 * of 4. A document an open would refuse, and one that states a secret, answer E_CONFIG. why,
 * where why_capacity is above 0, is always written as a NUL-terminated text, cut to fit: what was
 * refused, or empty. */
wz_open_table_result_t wz_open_table_from_document(
    const char *document, size_t document_len, uint32_t flags,
    void *table, size_t capacity, size_t *len, char *why, size_t why_capacity);

/* What the table of table_len bytes states, as text for a person, and what it leaves unsaid with
 * the value this library gives it. table may lie at any address. len counts the text's bytes WITH
 * its terminating NUL, and text receives both. No secret is told but by its length. */
wz_open_table_result_t wz_open_table_to_text(
    const void *table, size_t table_len, char *text, size_t capacity, size_t *len);

#ifdef __cplusplus
}
#endif

#endif /* WZ_OPEN_TABLE_H */
