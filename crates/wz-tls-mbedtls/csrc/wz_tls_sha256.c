/* SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * SHA-256 by the library's own compression, for the MACs of the core an image links beside the
 * channel (`wz_tls.h`, `wz_tls_sha256_two`). The built-in hash is the one PSA's SHA-256 runs, so
 * the image carries one compression. It is called directly and not through PSA: a PSA hash copies
 * its input into the library's arena and so needs the library started and its lock held, where
 * this keeps no state and allocates nothing. Compiled by `build.rs` against the pinned library,
 * whose built-in functions are declared to a file that asks for them.
 */

#define MBEDTLS_DECLARE_PRIVATE_IDENTIFIERS

#include "wz_tls.h"

#include <mbedtls/private/sha256.h>

int wz_tls_sha256_two(const uint8_t *head, size_t head_len, const uint8_t *tail, size_t tail_len,
		      uint8_t out[32])
{
	mbedtls_sha256_context ctx;
	int rc;

	mbedtls_sha256_init(&ctx);
	rc = mbedtls_sha256_starts(&ctx, 0);
	if (rc == 0) {
		rc = mbedtls_sha256_update(&ctx, head, head_len);
	}
	if (rc == 0) {
		rc = mbedtls_sha256_update(&ctx, tail, tail_len);
	}
	if (rc == 0) {
		rc = mbedtls_sha256_finish(&ctx, out);
	}
	mbedtls_sha256_free(&ctx);
	return rc;
}
