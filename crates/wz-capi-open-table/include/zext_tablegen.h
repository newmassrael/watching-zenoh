/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 */

/*
 * zext_tablegen.h -- a host's library that makes an open table of a config document and tells one
 * as text. The library a device runs reads tables (zext_open_from) and makes none.
 * libzext_tablegen.so / zext_tablegen.dll; every name it exports begins zext_tablegen_. It shares
 * no type, handle or result code with another library, and the two may be linked into one process.
 *
 * EVERY CALL may be made from any thread, at the same time as others and from inside a callback.
 * Nothing is kept from one call to the next, and no memory of the library's is handed to the
 * program: every output goes into memory the program provides.
 *
 * LENGTHS, the one rule of both calls. *len is always written: on ZEXT_TABLEGEN_OK and on
 * ZEXT_TABLEGEN_E_SHORT the bytes the whole output takes, on every other answer 0. An output of
 * NULL with a capacity of 0 asks the length and answers OK. A capacity short of *len answers
 * E_SHORT and writes nothing to the output. NULL with a capacity above 0, and a NULL len, answer
 * E_NULL.
 *
 * WHICH LIBRARY OPENS A TABLE. A table states its layout (table_format) and the conformance
 * digest of the library that made it. zext_open_from answers ZEXT_ERR_UNSUPPORTED for another
 * table_format than it reads, and for a part it does not have and may not pass over. A table
 * made with no flag is tied to no build: one of another digest opens all the same, each thing it
 * leaves unsaid taking the opener's default, and the opener says so in its log. Within one ABI
 * major a later library reads the table_format of an earlier one.
 *
 * ZEXT_TABLEGEN_BOUND ties a table to one configuration: zext_open_from of a library of another
 * digest answers ZEXT_ERR_UNSUPPORTED. The digest is the configuration's, the threading arm, the
 * default limits of the target's address width and the platform among it, so a BOUND table is
 * made by this library built as the device's is (the same features, arm and target width), one
 * build of it for each such form. The open's answer is the test of a match in every build;
 * zext_library_get_conformance_digest tells a device library's digest only where that library
 * was built with conformance-digest.
  */
#ifndef ZEXT_TABLEGEN_H
#define ZEXT_TABLEGEN_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef int32_t zext_tablegen_result_t;
#define ZEXT_TABLEGEN_OK 0
#define ZEXT_TABLEGEN_E_NULL (-1)        /* an argument that may not be NULL is */
#define ZEXT_TABLEGEN_E_INVALID (-2)     /* a flag only a table's head holds; bytes that are no table */
#define ZEXT_TABLEGEN_E_UNSUPPORTED (-3) /* a flag or a table_format this library does not know */
#define ZEXT_TABLEGEN_E_CONFIG (-4)      /* the document is refused, why says for what */
#define ZEXT_TABLEGEN_E_MEMORY (-5)      /* the heap has no room */
#define ZEXT_TABLEGEN_E_SHORT (-6)       /* the output is short, *len says what it takes */

/* Opened by the build it was made for alone. */
#define ZEXT_TABLEGEN_BOUND ((uint32_t)1)

#define ZEXT_TABLEGEN_ABI_VERSION 1
uint32_t zext_tablegen_abi_version(void);

/* The table of what the config document of document_len bytes states: JSON5, as
 * zext_config_apply_document reads one, UTF-8, no NUL byte needed at its end. flags is 0 or
 * ZEXT_TABLEGEN_BOUND. len counts the table's bytes; a device's array of them lies at a multiple
 * of 4. A document an open would refuse, and one that states a secret, answer E_CONFIG. why,
 * where why_capacity is above 0, is always written as a NUL-terminated text, cut to fit: what was
 * refused, or empty. */
zext_tablegen_result_t zext_tablegen_from_document(
    const char *document, size_t document_len, uint32_t flags,
    void *table, size_t capacity, size_t *len, char *why, size_t why_capacity);

/* What the table of table_len bytes states, as text for a person, and what it leaves unsaid with
 * the value this library gives it. table may lie at any address. len counts the text's bytes WITH
 * its terminating NUL, and text receives both. No secret is told but by its length. */
zext_tablegen_result_t zext_tablegen_to_text(
    const void *table, size_t table_len, char *text, size_t capacity, size_t *len);

#ifdef __cplusplus
}
#endif

#endif /* ZEXT_TABLEGEN_H */
