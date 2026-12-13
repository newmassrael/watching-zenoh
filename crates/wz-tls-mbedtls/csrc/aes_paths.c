/* SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * AES and AES-GCM as the vendored library computes them, one path at a time, for
 * `tests/aes_paths.rs`. The library chooses its path by the processor it runs on, so a machine that
 * has AES instructions never runs the tables. `build.rs` compiles this file twice into an archive
 * only this crate's tests link:
 *
 * - as it is, its functions call the library the channel links, on the path that library chose;
 * - with `WZ_TLS_AES_TABLE_PATH`, it holds the library's own sources under other names, in the
 *   channel's configuration less the instructions, so the tables are what runs.
 */

#if defined(WZ_TLS_AES_TABLE_PATH)
#define mbedtls_aes_init wz_table_mbedtls_aes_init
#define mbedtls_aes_free wz_table_mbedtls_aes_free
#define mbedtls_aes_get_implementation wz_table_mbedtls_aes_get_implementation
#define mbedtls_aes_setkey_enc wz_table_mbedtls_aes_setkey_enc
#define mbedtls_aes_setkey_dec wz_table_mbedtls_aes_setkey_dec
#define mbedtls_aes_crypt_ecb wz_table_mbedtls_aes_crypt_ecb
#define mbedtls_block_cipher_setup wz_table_mbedtls_block_cipher_setup
#define mbedtls_block_cipher_setkey wz_table_mbedtls_block_cipher_setkey
#define mbedtls_block_cipher_encrypt wz_table_mbedtls_block_cipher_encrypt
#define mbedtls_block_cipher_free wz_table_mbedtls_block_cipher_free
#define mbedtls_gcm_init wz_table_mbedtls_gcm_init
#define mbedtls_gcm_setkey wz_table_mbedtls_gcm_setkey
#define mbedtls_gcm_starts wz_table_mbedtls_gcm_starts
#define mbedtls_gcm_update_ad wz_table_mbedtls_gcm_update_ad
#define mbedtls_gcm_update wz_table_mbedtls_gcm_update
#define mbedtls_gcm_finish wz_table_mbedtls_gcm_finish
#define mbedtls_gcm_crypt_and_tag wz_table_mbedtls_gcm_crypt_and_tag
#define mbedtls_gcm_auth_decrypt wz_table_mbedtls_gcm_auth_decrypt
#define mbedtls_gcm_free wz_table_mbedtls_gcm_free
#define PATH(name) wz_aes_tables_##name
#include "aes.c"
#include "block_cipher.c"
#include "gcm.c"
#else
#define PATH(name) wz_aes_library_##name
#include "tf_psa_crypto_common.h"

#include "mbedtls/private/aes.h"
#include "mbedtls/private/gcm.h"
#endif

int PATH(ecb)(int encrypt, const unsigned char *key, unsigned int bits, const unsigned char in[16],
	      unsigned char out[16]);
int PATH(gcm_seal)(const unsigned char *key, unsigned int bits, const unsigned char iv[12],
		   const unsigned char *aad, size_t aad_len, const unsigned char *in, size_t len,
		   unsigned char *out, unsigned char tag[16]);
int PATH(gcm_open)(const unsigned char *key, unsigned int bits, const unsigned char iv[12],
		   const unsigned char *aad, size_t aad_len, const unsigned char *in, size_t len,
		   const unsigned char tag[16], unsigned char *out);
int PATH(implementation)(void);

/* One block, encrypted or decrypted; 0 when done. */
int PATH(ecb)(int encrypt, const unsigned char *key, unsigned int bits, const unsigned char in[16],
	      unsigned char out[16])
{
	mbedtls_aes_context ctx;
	int ret;

	mbedtls_aes_init(&ctx);
	ret = encrypt ? mbedtls_aes_setkey_enc(&ctx, key, bits)
		      : mbedtls_aes_setkey_dec(&ctx, key, bits);
	if (ret == 0) {
		ret = mbedtls_aes_crypt_ecb(&ctx, encrypt ? MBEDTLS_AES_ENCRYPT : MBEDTLS_AES_DECRYPT,
					    in, out);
	}
	mbedtls_aes_free(&ctx);
	return ret;
}

int PATH(gcm_seal)(const unsigned char *key, unsigned int bits, const unsigned char iv[12],
		   const unsigned char *aad, size_t aad_len, const unsigned char *in, size_t len,
		   unsigned char *out, unsigned char tag[16])
{
	mbedtls_gcm_context ctx;
	int ret;

	mbedtls_gcm_init(&ctx);
	ret = mbedtls_gcm_setkey(&ctx, MBEDTLS_CIPHER_ID_AES, key, bits);
	if (ret == 0) {
		ret = mbedtls_gcm_crypt_and_tag(&ctx, MBEDTLS_GCM_ENCRYPT, len, iv, 12, aad, aad_len, in,
						out, 16, tag);
	}
	mbedtls_gcm_free(&ctx);
	return ret;
}

int PATH(gcm_open)(const unsigned char *key, unsigned int bits, const unsigned char iv[12],
		   const unsigned char *aad, size_t aad_len, const unsigned char *in, size_t len,
		   const unsigned char tag[16], unsigned char *out)
{
	mbedtls_gcm_context ctx;
	int ret;

	mbedtls_gcm_init(&ctx);
	ret = mbedtls_gcm_setkey(&ctx, MBEDTLS_CIPHER_ID_AES, key, bits);
	if (ret == 0) {
		ret = mbedtls_gcm_auth_decrypt(&ctx, len, iv, 12, aad, aad_len, tag, 16, in, out);
	}
	mbedtls_gcm_free(&ctx);
	return ret;
}

/* 1 when AES runs by the processor's instructions, 0 when by the tables, -1 when by neither. */
int PATH(implementation)(void)
{
	switch (mbedtls_aes_get_implementation()) {
	case MBEDTLS_AES_IMP_AESNI_ASM:
	case MBEDTLS_AES_IMP_AESNI_INTRINSICS:
	case MBEDTLS_AES_IMP_AESCE:
		return 1;
	case MBEDTLS_AES_IMP_SOFTWARE:
		return 0;
	default:
		return -1;
	}
}
