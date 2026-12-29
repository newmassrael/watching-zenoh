/* SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * What the Rust layer of wz-capi-pico writes into the storage a pico program allocates, pinned
 * against zenoh-pico's own header as the image that links the layer compiles it.
 *
 * On a 64-bit host the crate pins each type to the byte against pico's header (src/lib.rs). On
 * any other target the numbers it pinned are not the header's, so an image compiles this file
 * with pico's include directory and the `zenoh-pico/config.h` its switches made: a type the Rust
 * layer writes more of than the program's header gives it fails this build, which is the one
 * direction that writes past a program's storage. The Windows package's test compiles it the same
 * way against the package's headers, once with the compiler of each width the package carries
 * (scripts/lib/pico_windows_package.py). The Rust layer's owned and view types are
 * `repr(C)` over pointer-sized words, and each line below states how many; the crate's test
 * `layout_pins` holds every count to the Rust declaration it names, so the two cannot drift.
 *
 * An owned element is a cell (`Cell` in src/abi.rs): the Rust layer's handle in its first word,
 * after it the fields of pico's element a program reads as fields, and inert padding. An error
 * reply is the handle alone, so what it needs of the program's storage is that word; a query and a
 * reply are the handle and the word a refused take leaves in an empty one for the channel it is
 * pushed into (`RefusedTake` in src/handlers.rs). An advanced publisher and an advanced subscriber are the words of their blocks
 * (`AdvPubBlock` and `AdvBlock` in src/advanced.rs). A sample's cell also holds the payload a program reads as `sample->payload`, so it
 * needs the words up to that field's end, and the field has to sit where pico's header puts it.
 */

#include <stddef.h>
#include <zenoh-pico.h>

#define WZ_PIN_WORDS_CHECK(type, words)                                                          \
	_Static_assert(sizeof(type) >= (words) * sizeof(void *),                                 \
		       #type " holds fewer words than the wz Rust layer writes into it")
#define WZ_PIN_HANDLE_CHECK(type)                                                                \
	_Static_assert(sizeof(type) >= sizeof(void *),                                           \
		       #type " cannot hold the wz Rust layer's handle")
#define WZ_PIN_FIELD_CHECK(type, field, words)                                                   \
	_Static_assert(offsetof(type, field) == (words) * sizeof(void *),                        \
		       #type "." #field " is not where the wz Rust layer writes it")

/* One line per type: the test reads `WZ_PIN_WORDS(<type>, <words>);`, `WZ_PIN_HANDLE(<type>);`
 * and `WZ_PIN_FIELD(<type>, <field>, <words>);` as written here, so each stays on one line.
 */
#define WZ_PIN_WORDS(type, words) WZ_PIN_WORDS_CHECK(type, words)
#define WZ_PIN_HANDLE(type) WZ_PIN_HANDLE_CHECK(type)
#define WZ_PIN_FIELD(type, field, words) WZ_PIN_FIELD_CHECK(type, field, words)

WZ_PIN_WORDS(z_owned_session_t, 2);
WZ_PIN_WORDS(z_owned_config_t, 4);
WZ_PIN_WORDS(z_owned_bytes_t, 4);
WZ_PIN_WORDS(z_owned_string_t, 4);
WZ_PIN_WORDS(z_view_keyexpr_t, 6);
WZ_PIN_WORDS(z_view_string_t, 4);
WZ_PIN_WORDS(z_owned_encoding_t, 5);
WZ_PIN_WORDS(z_owned_sample_t, 10);
WZ_PIN_FIELD(_z_sample_t, payload, 6);

/* The advanced publisher holds its key's loan past its session, beside the two words of each. */
#if Z_FEATURE_ADVANCED_PUBLICATION == 1
WZ_PIN_WORDS(ze_owned_advanced_publisher_t, 3);
#endif
#if Z_FEATURE_ADVANCED_SUBSCRIPTION == 1
WZ_PIN_WORDS(ze_owned_advanced_subscriber_t, 2);
#endif

#if Z_FEATURE_QUERYABLE == 1
WZ_PIN_WORDS(z_owned_closure_query_t, 3);
WZ_PIN_WORDS(z_owned_queryable_t, 4);
WZ_PIN_WORDS(z_owned_query_t, 2);
#endif

/* The querier is the Rust layer's only where the build asks queries. */
#if Z_FEATURE_QUERY == 1
WZ_PIN_WORDS(z_owned_querier_t, 23);
WZ_PIN_WORDS(z_owned_reply_t, 2);
WZ_PIN_HANDLE(z_owned_reply_err_t);
#endif
