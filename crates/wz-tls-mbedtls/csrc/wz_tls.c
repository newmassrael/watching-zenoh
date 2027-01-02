/* SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * The secure channel of decision D9 over Mbed TLS: an identity (a P-256 key in the PSA key
 * store and a certificate self-signed over it, or a certificate chain an authority made) and a
 * TLS 1.3 session with mutual authentication, pinned by the zid of the peer's key or, by the
 * chain variant, verified against roots. The interface is
 * `wz_tls.h`; this file is compiled with the configuration of the Mbed TLS it links, so it is
 * built beside that library: by `build.rs` from the pinned source, or by an image's own build
 * where the platform carries Mbed TLS (Zephyr).
 */

#include "wz_tls.h"

#include <string.h>

#include <psa/crypto.h>

#if defined(WZ_TLS_PSK)
#include <mbedtls/constant_time.h>
#endif
#include <mbedtls/net_sockets.h>
#include <mbedtls/pk.h>
#include <mbedtls/platform.h>
#if defined(WZ_TLS_RSA) || defined(WZ_TLS_ARENA)
#include <mbedtls/asn1.h>
#include <mbedtls/pem.h>
#endif
#if defined(WZ_TLS_RSA) || defined(WZ_TLS_ARENA) || defined(WZ_TLS_PSK)
#include <mbedtls/platform_util.h>
#endif
#include <mbedtls/ssl.h>
#include <mbedtls/x509_crt.h>

/* A datagram build needs the library's DTLS, its cookie exchange, and the HMAC-SHA256 the port's
 * cookies are made with (`cookie_write`): a library configured without them is refused here, by
 * name, rather than at the first handshake. */
#if defined(WZ_TLS_DTLS) &&                                                                      \
	(!defined(MBEDTLS_SSL_PROTO_DTLS) || !defined(MBEDTLS_SSL_DTLS_HELLO_VERIFY) ||          \
	 !defined(PSA_WANT_ALG_HMAC) || !defined(PSA_WANT_ALG_SHA_256))
#error "wz_tls.c: WZ_TLS_DTLS needs a library with MBEDTLS_SSL_PROTO_DTLS, MBEDTLS_SSL_DTLS_HELLO_VERIFY, PSA_WANT_ALG_HMAC and PSA_WANT_ALG_SHA_256"
#endif

/* The certificate half (identities, trust, the sessions a certificate's key proves, and the ES256
 * of an identity's key) is compiled where the library carries X.509: a library configured for
 * pre-shared keys alone (an image whose one link is `dtls/`) has no certificate to read, and the
 * sessions of a key are all this file makes there. */
#if defined(MBEDTLS_X509_CRT_PARSE_C)
#define WZ_TLS_CERTIFICATES
#endif

#if defined(MBEDTLS_MEMORY_BUFFER_ALLOC_C)
#include <mbedtls/memory_buffer_alloc.h>
#endif

/* The largest certificate this file writes: a self-signed P-256 one is under 400 bytes. */
#define CERT_MAX 1024

static int started;

#if defined(WZ_TLS_ARENA)
/* The head of the arena `wz_tls_start` is handed, laid at its start by the crate's Rust side
 * (`src/arena.rs`, whose `Shared` it is): the two functions that carve Mbed TLS's allocations
 * from the allocator after the head and give them back, and the counts they keep. Reached through
 * the one word below, so the library's static memory holds no allocator. */
struct wz_tls_arena {
	void *(*take)(struct wz_tls_arena *arena, size_t count, size_t size);
	void (*give)(struct wz_tls_arena *arena, void *ptr);
	size_t used;
	size_t blocks;
	size_t peak_used;
	size_t peak_blocks;
};

static struct wz_tls_arena *arena_head;

/* Mbed TLS's allocator, as the configuration names it (`wz_tls_crypto_config.h`): the arena's,
 * and a refusal before the start, so nothing allocates from a heap. */
void *wz_tls_calloc(size_t count, size_t size)
{
	return arena_head != NULL ? arena_head->take(arena_head, count, size) : NULL;
}

void wz_tls_free(void *ptr)
{
	if (arena_head != NULL && ptr != NULL) {
		arena_head->give(arena_head, ptr);
	}
}
#endif

#if defined(_WIN32) && defined(MBEDTLS_PSA_DRIVER_GET_ENTROPY)
/* The process's random number generator (`bcryptprimitives.dll`), which no header or import
 * library of the Windows SDK has; the crate's `build.rs` writes its import library. Documented
 * never to fail. */
__declspec(dllimport) int __stdcall ProcessPrng(unsigned char *data, size_t len);

/* PSA Crypto's entropy on Windows, where the configuration selects the program's source
 * (`wz_tls_crypto_config.h`): `ProcessPrng`, which the library's own source reaches through
 * `BCryptGenRandom` and `bcrypt.dll`, and which the pico C library's other randomness draws from
 * directly. Each byte is a full byte of entropy. Should the generator report a failure all the same,
 * the library is told the source failed rather than handed a buffer that was not filled. */
int mbedtls_platform_get_entropy(psa_driver_get_entropy_flags_t flags, size_t *estimate_bits,
				 unsigned char *output, size_t output_size)
{
	if (flags != PSA_DRIVER_GET_ENTROPY_FLAGS_NONE) {
		return PSA_ERROR_NOT_SUPPORTED;
	}
	if (output_size > (size_t)-1 / 8) {
		return PSA_ERROR_INSUFFICIENT_ENTROPY;
	}
	if (!ProcessPrng(output, output_size)) {
		return PSA_ERROR_INSUFFICIENT_ENTROPY;
	}
	*estimate_bits = 8 * output_size;
	return 0;
}
#endif

#if defined(MBEDTLS_PSA_CRYPTO_EXTERNAL_RNG) && \
	(defined(MBEDTLS_PSA_BUILTIN_GET_ENTROPY) || defined(MBEDTLS_PSA_DRIVER_GET_ENTROPY))
/* PSA Crypto's random bytes, read for each request from the operating system's generator through
 * the platform's entropy source (`wz_tls_crypto_config.h`), which states each byte a full byte of
 * entropy or fails: a source that reports less has not filled the buffer, and the request fails
 * rather than hand back bytes it did not write. */
psa_status_t mbedtls_psa_external_get_random(mbedtls_psa_external_random_context_t *context,
					     uint8_t *output, size_t output_size,
					     size_t *output_length)
{
	size_t bits = 0;

	(void)context;
	if (mbedtls_platform_get_entropy(PSA_DRIVER_GET_ENTROPY_FLAGS_NONE, &bits, output,
					 output_size) != 0 ||
	    bits / 8 != output_size) {
		return PSA_ERROR_INSUFFICIENT_ENTROPY;
	}
	*output_length = output_size;
	return PSA_SUCCESS;
}
#endif

int wz_tls_start(unsigned char *arena, size_t len)
{
	if (started) {
		return WZ_TLS_E_STATE;
	}
	if (arena != NULL) {
#if defined(WZ_TLS_ARENA)
		/* The head the crate's Rust side laid at the arena's start, the allocator after it. */
		(void)len;
		arena_head = (struct wz_tls_arena *)(void *)arena;
#elif defined(MBEDTLS_MEMORY_BUFFER_ALLOC_C)
		mbedtls_memory_buffer_alloc_init(arena, len);
#else
		(void)len;
		return WZ_TLS_E_STATE;
#endif
	}
	/* NULL: the platform already serves Mbed TLS's allocations (Zephyr starts its own arena). */
	psa_status_t st = psa_crypto_init();
	if (st != PSA_SUCCESS) {
		return (int)st;
	}
	started = 1;
	return 0;
}

#if defined(WZ_TLS_ARENA)
int wz_tls_started(void)
{
	return started;
}
#endif

int wz_tls_arena_peak(size_t *bytes, size_t *blocks)
{
#if defined(WZ_TLS_ARENA)
	*bytes = arena_head != NULL ? arena_head->peak_used : 0;
	*blocks = arena_head != NULL ? arena_head->peak_blocks : 0;
	return 0;
#elif defined(MBEDTLS_MEMORY_BUFFER_ALLOC_C) && defined(MBEDTLS_MEMORY_DEBUG)
	mbedtls_memory_buffer_alloc_max_get(bytes, blocks);
	return 0;
#else
	*bytes = 0;
	*blocks = 0;
	return -1;
#endif
}

void wz_tls_arena_peak_reset(void)
{
#if defined(WZ_TLS_ARENA)
	if (arena_head != NULL) {
		arena_head->peak_used = arena_head->used;
		arena_head->peak_blocks = arena_head->blocks;
	}
#elif defined(MBEDTLS_MEMORY_BUFFER_ALLOC_C) && defined(MBEDTLS_MEMORY_DEBUG)
	mbedtls_memory_buffer_alloc_max_reset();
#endif
}

void wz_tls_key_store(size_t *slots, size_t *keys)
{
	mbedtls_psa_stats_t stats;

	/* The library walks the slots it holds as it was compiled and counts each one once: empty, or
	 * holding a volatile or a persistent key. */
	mbedtls_psa_get_stats(&stats);
	*keys = stats.MBEDTLS_PRIVATE(volatile_slots) + stats.MBEDTLS_PRIVATE(persistent_slots);
	*slots = stats.MBEDTLS_PRIVATE(empty_slots) + *keys;
}

#if defined(WZ_TLS_CERTIFICATES)
/* ── The zid of a key: the first 16 bytes of SHA-256 over its DER SubjectPublicKeyInfo (D1). ──
 *
 * Read from the certificate that carries the key, as the certificate holds it: the bytes a rustls
 * end hashes (`wz-tls-rustls`, `trust::zid_of`), and no key is written to name it, so an image
 * that makes no identity links no key writer. */

static int zid_of(const mbedtls_x509_crt *crt, uint8_t zid[WZ_TLS_ZID_BYTES])
{
	uint8_t digest[PSA_HASH_LENGTH(PSA_ALG_SHA_256)];
	size_t digest_len = 0;

	if (crt->pk_raw.len == 0) {
		return PSA_ERROR_INVALID_ARGUMENT;
	}
	psa_status_t st = psa_hash_compute(PSA_ALG_SHA_256, crt->pk_raw.p, crt->pk_raw.len, digest,
					   sizeof(digest), &digest_len);
	if (st != PSA_SUCCESS) {
		return (int)st;
	}
	memcpy(zid, digest, WZ_TLS_ZID_BYTES);
	return 0;
}

/* ── An identity. ── */

struct wz_tls_identity {
	mbedtls_svc_key_id_t key;
	mbedtls_pk_context pk;
	mbedtls_x509_crt crt;
	uint8_t zid[WZ_TLS_ZID_BYTES];
};

/* What an identity holds released, the identity itself left to its owner. */
static void identity_clear(struct wz_tls_identity *id)
{
	mbedtls_x509_crt_free(&id->crt);
	/* A generated key is wrapped around a PSA key this identity owns; a parsed one owns its
	 * own, which `mbedtls_pk_free` destroys. */
	mbedtls_pk_free(&id->pk);
	if (!mbedtls_svc_key_id_is_null(id->key)) {
		psa_destroy_key(id->key);
	}
}

/* Make into `id` a P-256 key in the key store, with the usage `also` beside signing, and a
 * certificate self-signed over it: the one making of an identity, whether it is kept in the store
 * (`wz_tls_identity_generate`) or written out for its owner's file
 * (`wz_tls_identity_make_der`). What it made is released by `identity_clear` on any result. */
static int make_self_signed(struct wz_tls_identity *id, const char *subject,
			    psa_key_usage_t also)
{
	/* Serial 1: a certificate is only the container of the key (D9), and one key has one. */
	static const unsigned char serial[] = { 1 };
	psa_key_attributes_t attr = PSA_KEY_ATTRIBUTES_INIT;
	mbedtls_x509write_cert w;
	unsigned char *der;
	int rc;

	mbedtls_pk_init(&id->pk);
	mbedtls_x509_crt_init(&id->crt);
	id->key = MBEDTLS_SVC_KEY_ID_INIT;
	psa_set_key_type(&attr, PSA_KEY_TYPE_ECC_KEY_PAIR(PSA_ECC_FAMILY_SECP_R1));
	psa_set_key_bits(&attr, 256);
	psa_set_key_usage_flags(&attr, PSA_KEY_USAGE_SIGN_HASH | PSA_KEY_USAGE_SIGN_MESSAGE | also);
	psa_set_key_algorithm(&attr, PSA_ALG_ECDSA(PSA_ALG_ANY_HASH));
	psa_status_t st = psa_generate_key(&attr, &id->key);
	if (st != PSA_SUCCESS) {
		return (int)st;
	}
	rc = mbedtls_pk_wrap_psa(&id->pk, id->key);
	if (rc != 0) {
		return rc;
	}
	der = mbedtls_calloc(1, CERT_MAX);
	if (der == NULL) {
		return MBEDTLS_ERR_X509_ALLOC_FAILED;
	}
	mbedtls_x509write_crt_init(&w);
	mbedtls_x509write_crt_set_version(&w, MBEDTLS_X509_CRT_VERSION_3);
	rc = mbedtls_x509write_crt_set_serial_raw(&w, (unsigned char *)serial, sizeof(serial));
	if (rc == 0) {
		/* No clock is assumed: the validity is not a verdict here (the pin is). */
		rc = mbedtls_x509write_crt_set_validity(&w, "20260101000000", "20991231235959");
	}
	if (rc == 0) {
		rc = mbedtls_x509write_crt_set_subject_name(&w, subject);
	}
	if (rc == 0) {
		rc = mbedtls_x509write_crt_set_issuer_name(&w, subject);
	}
	mbedtls_x509write_crt_set_subject_key(&w, &id->pk);
	mbedtls_x509write_crt_set_issuer_key(&w, &id->pk);
	mbedtls_x509write_crt_set_md_alg(&w, MBEDTLS_MD_SHA256);
	int n = rc == 0 ? mbedtls_x509write_crt_der(&w, der, CERT_MAX) : rc;
	mbedtls_x509write_crt_free(&w);
	if (n > 0) {
		rc = mbedtls_x509_crt_parse_der(&id->crt, der + CERT_MAX - n, (size_t)n);
	} else {
		rc = n == 0 ? MBEDTLS_ERR_X509_BAD_INPUT_DATA : n;
	}
	mbedtls_free(der);
	return rc;
}

int wz_tls_identity_generate(struct wz_tls_identity **out, const char *subject)
{
	struct wz_tls_identity *id;
	int rc;

	if (!started) {
		return WZ_TLS_E_STATE;
	}
	id = mbedtls_calloc(1, sizeof(*id));
	if (id == NULL) {
		return MBEDTLS_ERR_SSL_ALLOC_FAILED;
	}
	rc = make_self_signed(id, subject, 0);
	if (rc == 0) {
		rc = zid_of(&id->crt, id->zid);
	}
	if (rc != 0) {
		wz_tls_identity_free(id);
		return rc;
	}
	*out = id;
	return 0;
}

int wz_tls_identity_make_der(const char *subject, unsigned char *cert, size_t cert_cap,
			     size_t *cert_len, unsigned char *key, size_t key_cap, size_t *key_len)
{
	struct wz_tls_identity id;
	int rc;

	if (!started) {
		return WZ_TLS_E_STATE;
	}
	/* The key exportable once: it is written to the device's own file here and the store's copy
	 * is destroyed below, so it is in the key store only for the length of this call. */
	rc = make_self_signed(&id, subject, PSA_KEY_USAGE_EXPORT);
	if (rc == 0) {
		if (id.crt.raw.len > cert_cap) {
			rc = MBEDTLS_ERR_X509_BUFFER_TOO_SMALL;
		} else {
			memcpy(cert, id.crt.raw.p, id.crt.raw.len);
			*cert_len = id.crt.raw.len;
		}
	}
	if (rc == 0) {
		/* SEC1, which `wz_tls_identity_from_pem` reads back. DER is written backwards, from the
		 * end of the buffer, so it is moved to the front and what it leaves behind is wiped. */
		int n = mbedtls_pk_write_key_der(&id.pk, key, key_cap);
		if (n > 0) {
			memmove(key, key + key_cap - (size_t)n, (size_t)n);
			mbedtls_platform_zeroize(key + n, key_cap - (size_t)n);
			*key_len = (size_t)n;
		} else {
			rc = n == 0 ? MBEDTLS_ERR_PK_BAD_INPUT_DATA : n;
			mbedtls_platform_zeroize(key, key_cap);
		}
	}
	identity_clear(&id);
	return rc;
}

void wz_tls_identity_zid(const struct wz_tls_identity *id, uint8_t zid[WZ_TLS_ZID_BYTES])
{
	memcpy(zid, id->zid, WZ_TLS_ZID_BYTES);
}

void wz_tls_identity_cert(const struct wz_tls_identity *id, const uint8_t **der, size_t *len)
{
	*der = id->crt.raw.p;
	*len = id->crt.raw.len;
}

#if defined(WZ_TLS_RSA)
/* A PKCS#8 `BEGIN PRIVATE KEY` RSA key (what OpenSSL 3 writes by default) comes out of
 * `mbedtls_pk_parse_key` without its public half: the library's PKCS#8 branch for RSA never
 * calls `mbedtls_pk_set_pubkey_from_prv`, which its PKCS#1 branches do, so
 * `mbedtls_pk_check_pair` refuses the pair with PSA's invalid-argument code. A PKCS#8 key holds
 * the PKCS#1 RSAPrivateKey whole, as its privateKey OCTET STRING (RFC 5208, section 5), so that
 * inner key is read again, which takes the branch that sets the half, and nothing is written. A
 * key under another PEM label (PKCS#1's own) has the half already. */
static int pk_complete_public(mbedtls_pk_context *pk, const unsigned char *key)
{
	mbedtls_pem_context pem;
	unsigned char *p;
	const unsigned char *end;
	size_t used = 0;
	size_t len = 0;
	int version = 0;
	int rc;

	if (mbedtls_pk_get_key_type(pk) != PSA_KEY_TYPE_RSA_KEY_PAIR) {
		return 0;
	}
	mbedtls_pem_init(&pem);
	rc = mbedtls_pem_read_buffer(&pem, "-----BEGIN PRIVATE KEY-----",
				     "-----END PRIVATE KEY-----", key, NULL, 0, &used);
	if (rc == MBEDTLS_ERR_PEM_NO_HEADER_FOOTER_PRESENT) {
		mbedtls_pem_free(&pem);
		return 0;
	}
	if (rc == 0) {
		/* The decoded key is this context's own buffer, read in place. */
		p = (unsigned char *)mbedtls_pem_get_buffer(&pem, &len);
		end = p + len;
		/* PrivateKeyInfo ::= SEQUENCE { version, privateKeyAlgorithm, privateKey, ... } */
		rc = mbedtls_asn1_get_tag(&p, end, &len,
					  MBEDTLS_ASN1_CONSTRUCTED | MBEDTLS_ASN1_SEQUENCE);
	}
	if (rc == 0) {
		rc = mbedtls_asn1_get_int(&p, end, &version);
	}
	if (rc == 0) {
		rc = mbedtls_asn1_get_tag(&p, end, &len,
					  MBEDTLS_ASN1_CONSTRUCTED | MBEDTLS_ASN1_SEQUENCE);
	}
	if (rc == 0) {
		p += len;
		rc = mbedtls_asn1_get_tag(&p, end, &len, MBEDTLS_ASN1_OCTET_STRING);
	}
	if (rc == 0) {
		mbedtls_pk_free(pk);
		mbedtls_pk_init(pk);
		rc = mbedtls_pk_parse_key(pk, p, len, NULL, 0);
	}
	mbedtls_pem_free(&pem);
	return rc;
}
#endif

/* Whether the Certificate message that presents `crt` and every certificate after it fits the
 * library's send buffer, where it is written whole: 4 bytes of header, 1 for the request context,
 * which is empty in a handshake, 3 for the list's length, and for each certificate 3 for its
 * length and 2 for its extensions, of which the library sends none (RFC 8446 section 4.4.2;
 * `vendor/mbedtls/library/ssl_tls13_generic.c` @
 * `static int ssl_tls13_write_certificate_body(`). */
static int chain_fits(const mbedtls_x509_crt *crt)
{
	size_t len = 4 + 1 + 3;

	for (; crt != NULL; crt = crt->next) {
		len += 3 + crt->raw.len + 2;
	}
	return len <= MBEDTLS_SSL_OUT_CONTENT_LEN;
}

int wz_tls_identity_from_pem(struct wz_tls_identity **out, const unsigned char *chain,
			     size_t chain_len, const unsigned char *key, size_t key_len)
{
	struct wz_tls_identity *id;
	int rc;

	if (!started) {
		return WZ_TLS_E_STATE;
	}
	if (chain_len == 0 || key_len == 0 || chain[chain_len - 1] != 0 || key[key_len - 1] != 0) {
		return WZ_TLS_E_NO_TRUST;
	}
	id = mbedtls_calloc(1, sizeof(*id));
	if (id == NULL) {
		return MBEDTLS_ERR_SSL_ALLOC_FAILED;
	}
	mbedtls_pk_init(&id->pk);
	mbedtls_x509_crt_init(&id->crt);
	id->key = MBEDTLS_SVC_KEY_ID_INIT;

	/* A positive result is the count of certificates that did not parse: a chain with a bad
	 * link is not the chain its owner meant, so it is a refusal. */
	rc = mbedtls_x509_crt_parse(&id->crt, chain, chain_len);
	if (rc > 0) {
		rc = MBEDTLS_ERR_X509_CERT_UNKNOWN_FORMAT;
	}
	if (rc == 0 && !chain_fits(&id->crt)) {
		rc = WZ_TLS_E_CHAIN_TOO_LONG;
	}
	if (rc == 0) {
		rc = mbedtls_pk_parse_key(&id->pk, key, key_len, NULL, 0);
	}
#if defined(WZ_TLS_RSA)
	if (rc == 0) {
		rc = pk_complete_public(&id->pk, key);
	}
#endif
	if (rc == 0) {
		/* The key must be the certificate's own, or a handshake fails at its end, which is
		 * a long way from the file that was wrong. */
		rc = mbedtls_pk_check_pair(&id->crt.pk, &id->pk);
	}
	if (rc == 0) {
		rc = zid_of(&id->crt, id->zid);
	}
	if (rc != 0) {
		wz_tls_identity_free(id);
		return rc;
	}
	*out = id;
	return 0;
}

void wz_tls_identity_free(struct wz_tls_identity *id)
{
	if (id == NULL) {
		return;
	}
	identity_clear(id);
	mbedtls_free(id);
}

/* ── The roots a chain session verifies against. ── */

struct wz_tls_trust {
	mbedtls_x509_crt roots;
	int check_dates;
	int64_t now;
};

int wz_tls_trust_from_pem(struct wz_tls_trust **out, const unsigned char *roots, size_t len,
			  int check_dates, int64_t now)
{
	struct wz_tls_trust *t;
	int rc;

	if (!started) {
		return WZ_TLS_E_STATE;
	}
	if (len == 0 || roots[len - 1] != 0) {
		return WZ_TLS_E_NO_TRUST;
	}
	t = mbedtls_calloc(1, sizeof(*t));
	if (t == NULL) {
		return MBEDTLS_ERR_SSL_ALLOC_FAILED;
	}
	mbedtls_x509_crt_init(&t->roots);
	t->check_dates = check_dates;
	t->now = now;
	rc = mbedtls_x509_crt_parse(&t->roots, roots, len);
	if (rc > 0) {
		rc = MBEDTLS_ERR_X509_CERT_UNKNOWN_FORMAT;
	}
	if (rc == 0 && t->roots.version == 0) {
		rc = WZ_TLS_E_NO_TRUST;
	}
	if (rc != 0) {
		wz_tls_trust_free(t);
		return rc;
	}
	*out = t;
	return 0;
}

void wz_tls_trust_free(struct wz_tls_trust *trust)
{
	if (trust == NULL) {
		return;
	}
	mbedtls_x509_crt_free(&trust->roots);
	mbedtls_free(trust);
}

void wz_tls_trust_set_now(struct wz_tls_trust *trust, int check_dates, int64_t now)
{
	if (trust == NULL) {
		return;
	}
	trust->check_dates = check_dates;
	trust->now = now;
}

/* Seconds since the Unix epoch of a certificate's calendar time (UTC), by the proleptic
 * Gregorian days-from-civil count. */
static int64_t unix_of(const mbedtls_x509_time *t)
{
	int64_t y = t->year - (t->mon <= 2);
	int64_t era = (y >= 0 ? y : y - 399) / 400;
	int64_t yoe = y - era * 400;
	int64_t doy = (153 * (t->mon + (t->mon > 2 ? -3 : 9)) + 2) / 5 + t->day - 1;
	int64_t doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
	int64_t days = era * 146097 + doe - 719468;

	return days * 86400 + (int64_t)t->hour * 3600 + (int64_t)t->min * 60 + t->sec;
}

/* The library is built without a clock (no MBEDTLS_HAVE_TIME_DATE), so it holds no certificate
 * to its dates. The caller that has a time states it, and this hook, called for every certificate
 * of the chain, holds each one to it. */
static void hold_to_dates(const struct wz_tls_trust *t, const mbedtls_x509_crt *crt,
			  uint32_t *flags)
{
	if (t == NULL || !t->check_dates) {
		return;
	}
	if (t->now < unix_of(&crt->valid_from)) {
		*flags |= MBEDTLS_X509_BADCERT_FUTURE;
	}
	if (t->now > unix_of(&crt->valid_to)) {
		*flags |= MBEDTLS_X509_BADCERT_EXPIRED;
	}
}

/* Whether the certificate names `address` among its IP addresses, compared byte for byte as
 * Mbed TLS compares an address it was handed as text (`x509_crt_check_san_ip`). */
static int covers_address(const mbedtls_x509_crt *crt, const unsigned char *address, size_t len)
{
	const mbedtls_x509_sequence *cur;

	for (cur = &crt->subject_alt_names; cur != NULL; cur = cur->next) {
		unsigned char type = (unsigned char)cur->buf.tag & MBEDTLS_ASN1_TAG_VALUE_MASK;

		if (type == MBEDTLS_X509_SAN_IP_ADDRESS && cur->buf.len == len &&
		    memcmp(cur->buf.p, address, len) == 0) {
			return 1;
		}
	}
	return 0;
}

#if defined(WZ_TLS_ARENA)
/* What a certificate this library does not read is refused for, told to a log. Mbed TLS answers a
 * code that names no algorithm, and drops a peer's certificate of an unknown signature without
 * one (`vendor/mbedtls/library/ssl_tls13_generic.c` @ `case MBEDTLS_ERR_X509_UNKNOWN_OID:`),
 * after which the chain only fails to verify. The refused certificate is read again here, up to
 * the algorithm. */

/* Go past the element at `p`, whatever it is. */
static int pass(unsigned char **p, const unsigned char *end)
{
	size_t len = 0;
	int rc;

	if (*p >= end) {
		return MBEDTLS_ERR_ASN1_OUT_OF_DATA;
	}
	rc = mbedtls_asn1_get_tag(p, end, &len, **p);
	if (rc == 0) {
		*p += len;
	}
	return rc;
}

/* Go into the sequence at `p`, its elements' end in `end`. */
static int enter(unsigned char **p, const unsigned char **end)
{
	size_t len = 0;
	int rc = mbedtls_asn1_get_tag(p, *end, &len,
				      MBEDTLS_ASN1_CONSTRUCTED | MBEDTLS_ASN1_SEQUENCE);

	if (rc == 0) {
		*end = *p + len;
	}
	return rc;
}

/* The algorithm the certificate `der` was refused for: its signature's, or its key's, or for a
 * key on a curve the library is built without, the curve (RFC 5280 section 4.1). */
static int unread_algorithm(const unsigned char *der, size_t len, int refused,
			    struct wz_tls_unread *out)
{
	unsigned char *p = (unsigned char *)der;
	const unsigned char *end = der + len;
	mbedtls_asn1_buf alg = { 0 };
	mbedtls_asn1_buf params = { 0 };
	int to_signature = 1;
	int rc = enter(&p, &end);

	if (rc == 0) {
		rc = enter(&p, &end);
	}
	if (rc == 0 && p < end &&
	    *p == (MBEDTLS_ASN1_CONTEXT_SPECIFIC | MBEDTLS_ASN1_CONSTRUCTED)) {
		to_signature = 2; /* The version, which a certificate of the first has not. */
	}
	/* Past the serial number to the signature's algorithm; then past it, the issuer, the dates and
	 * the subject to the key. */
	out->of_key = refused != MBEDTLS_ERR_X509_UNKNOWN_OID;
	for (int n = to_signature + (out->of_key ? 4 : 0); rc == 0 && n > 0; n--) {
		rc = pass(&p, end);
	}
	if (rc == 0 && out->of_key) {
		rc = enter(&p, &end);
	}
	if (rc == 0) {
		rc = mbedtls_asn1_get_alg(&p, end, &alg, &params);
	}
	if (rc == 0 && refused == MBEDTLS_ERR_PK_UNKNOWN_NAMED_CURVE) {
		alg = params;
	}
	if (rc == 0 && alg.len <= sizeof(out->oid)) {
		memcpy(out->oid, alg.p, alg.len);
		out->oid_len = alg.len;
	}
	return rc;
}

/* Whether `der`, the certificate `n` of those presented, is one this library reads no algorithm
 * of, and the algorithm in `out`. */
static int certificate_unread(const unsigned char *der, size_t len, unsigned n,
			      struct wz_tls_unread *out)
{
	mbedtls_x509_crt crt;
	int rc;

	mbedtls_x509_crt_init(&crt);
	rc = mbedtls_x509_crt_parse_der_nocopy(&crt, der, len);
	mbedtls_x509_crt_free(&crt);
	if (rc != MBEDTLS_ERR_X509_UNKNOWN_OID && rc != MBEDTLS_ERR_PK_UNKNOWN_PK_ALG &&
	    rc != MBEDTLS_ERR_PK_UNKNOWN_NAMED_CURVE) {
		return 0;
	}
	if (unread_algorithm(der, len, rc, out) != 0) {
		return 0;
	}
	out->certificate = n;
	return 1;
}

void wz_tls_pem_unread(const unsigned char *text, size_t len, struct wz_tls_unread *out)
{
	mbedtls_pem_context pem;
	const unsigned char *der;
	size_t der_len = 0;
	size_t used = 0;
	int found = 0;
	int rc = 0;

	memset(out, 0, sizeof(*out));
	if (!started || len == 0 || text[len - 1] != 0) {
		return;
	}
	for (unsigned n = 1; rc == 0 && !found; n++) {
		mbedtls_pem_init(&pem);
		rc = mbedtls_pem_read_buffer(&pem, "-----BEGIN CERTIFICATE-----",
					     "-----END CERTIFICATE-----", text, NULL, 0, &used);
		if (rc == 0) {
			der = mbedtls_pem_get_buffer(&pem, &der_len);
			found = certificate_unread(der, der_len, n, out);
			text += used;
		}
		mbedtls_pem_free(&pem);
	}
}

/* The certificate at `at` in a list of a Certificate message (RFC 8446 section 4.4.2) that ends at
 * `end`, its length in `len`; NULL past the last. */
static const unsigned char *listed(const unsigned char *at, const unsigned char *end, size_t *len)
{
	if (end - at < 3) {
		return NULL;
	}
	*len = (size_t)at[0] << 16 | (size_t)at[1] << 8 | at[2];
	return (size_t)(end - at) - 3 < *len ? NULL : at + 3;
}

/* The list of certificates in the Certificate message `ssl` read last, its end in `end`; NULL where
 * the last message was another. The buffer holds the message until the next is read. */
static const unsigned char *peer_list(const mbedtls_ssl_context *ssl, const unsigned char **end)
{
	const unsigned char *msg = ssl->MBEDTLS_PRIVATE(in_msg);
	size_t len = ssl->MBEDTLS_PRIVATE(in_hslen);
	size_t list;

	/* The header of 4 bytes, the request context with its length, the list's length. */
	if (ssl->MBEDTLS_PRIVATE(in_msgtype) != MBEDTLS_SSL_MSG_HANDSHAKE || msg == NULL ||
	    len < 5 || msg[0] != MBEDTLS_SSL_HS_CERTIFICATE) {
		return NULL;
	}
	list = 5 + (size_t)msg[4] + 3;
	if (len < list) {
		return NULL;
	}
	*end = msg + len;
	return msg + list;
}

/* Whether `crt`, the end of the chain being verified, is the certificate the peer presented first.
 * It is not where the library dropped that one for its unknown signature, and the certificate then
 * at its place proves nothing of the peer. */
static int presented_first(const mbedtls_ssl_context *ssl, const mbedtls_x509_crt *crt)
{
	const unsigned char *end = NULL;
	const unsigned char *at = peer_list(ssl, &end);
	size_t len = 0;

	if (at == NULL) {
		return 1;
	}
	at = listed(at, end, &len);
	return at != NULL && crt->raw.len == len && memcmp(crt->raw.p, at, len) == 0;
}
#endif

#endif

/* ── A session. ── */

struct wz_tls_session {
	mbedtls_ssl_config conf;
	mbedtls_ssl_context ssl;
	struct wz_tls_io io;
	/* The transport reported a failure; the call that saw it returns WZ_TLS_E_TRANSPORT. */
	int io_failed;
#if defined(WZ_TLS_CERTIFICATES)
	/* The peer is known by the key its certificate carries, so a handshake without one is no
	 * handshake; a chain session's server may ask for no client certificate at all. */
	int peer_cert_required;
	/* What a chain is verified against beyond its roots (`verify_peer`): the time the trust
	 * holds, the address a client dialled when it knows the server by no name, and whether the
	 * server's certificate must cover the name or the address at all. */
	const struct wz_tls_trust *trust;
	unsigned char address[16];
	size_t address_len;
	int check_name;
#endif
#if defined(WZ_TLS_DTLS)
	/* The retransmission timer of a datagram session (`mbedtls_ssl_set_timer_cb`): when it was
	 * set and its two delays, read against the caller's clock; a final delay of 0 is no timer. */
	wz_tls_now_ms now_ms;
	uint64_t timer_start;
	uint32_t timer_int_ms;
	uint32_t timer_fin_ms;
	/* A server's client transport address, bound into its cookies and set again after every
	 * HelloVerifyRequest (the reset that follows one forgets it), and how many it sent. */
	unsigned char peer[WZ_TLS_DTLS_PEER_MAX];
	size_t peer_len;
	unsigned cookie_requests;
	/* The id of the key a server's cookies are made and checked with (`cookie_write`,
	 * `cookie_check`), copied at the open: a session holds no pointer to the cookies, and one that
	 * outlives them fails a cookie's MAC, which the key store refuses for a destroyed key. */
	mbedtls_svc_key_id_t cookie_key;
#endif
};

#if defined(WZ_TLS_CERTIFICATES)
/* Called for every certificate of the chain, the server's own last (depth 0), whose flags carry
 * a name the certificate does not cover. A server known by its address was handed to Mbed TLS
 * with no name, so the address is checked here; a client that checks no name forgives the
 * mismatch alone, the chain still verified against the roots and its dates, as zenoh-pico reads
 * its verdict (`vendor/zenoh-pico/src/link/transport/upper/tls_stream.c` @
 * `uint32_t ignored_flags = verify_name ? 0u : MBEDTLS_X509_BADCERT_CN_MISMATCH;`). */
static int verify_peer(void *p, mbedtls_x509_crt *crt, int depth, uint32_t *flags)
{
	const struct wz_tls_session *s = p;

	hold_to_dates(s->trust, crt, flags);
	if (depth != 0) {
		return 0;
	}
#if defined(WZ_TLS_ARENA)
	if (!presented_first(&s->ssl, crt)) {
		*flags |= MBEDTLS_X509_BADCERT_BAD_PK;
	}
#endif
	if (s->check_name && s->address_len != 0 &&
	    !covers_address(crt, s->address, s->address_len)) {
		*flags |= MBEDTLS_X509_BADCERT_CN_MISMATCH;
	}
	if (!s->check_name) {
		*flags &= ~(uint32_t)MBEDTLS_X509_BADCERT_CN_MISMATCH;
	}
	return 0;
}
#endif

static int bio_send(void *ctx, const unsigned char *buf, size_t len)
{
	struct wz_tls_session *s = ctx;
	int n = s->io.send(s->io.ctx, buf, len);

	if (n >= 0) {
		return n;
	}
	if (n == WZ_TLS_IO_WOULD_BLOCK) {
		return MBEDTLS_ERR_SSL_WANT_WRITE;
	}
	s->io_failed = 1;
	return MBEDTLS_ERR_NET_SEND_FAILED;
}

static int bio_recv(void *ctx, unsigned char *buf, size_t len)
{
	struct wz_tls_session *s = ctx;
	int n = s->io.recv(s->io.ctx, buf, len);

	if (n >= 0) {
		/* 0 is the end of the stream, which Mbed TLS reads as such. */
		return n;
	}
	if (n == WZ_TLS_IO_WOULD_BLOCK) {
		return MBEDTLS_ERR_SSL_WANT_READ;
	}
	s->io_failed = 1;
	return MBEDTLS_ERR_NET_RECV_FAILED;
}

/* An Mbed TLS result as this interface states it. */
static int result(struct wz_tls_session *s, int rc)
{
	if (rc >= 0) {
		return rc;
	}
	if (s->io_failed) {
		/* What came before a failed write is there to be read by the next call. */
		s->io_failed = 0;
		return WZ_TLS_E_TRANSPORT;
	}
	switch (rc) {
	case MBEDTLS_ERR_SSL_WANT_READ:
		return WZ_TLS_WANT_READ;
	case MBEDTLS_ERR_SSL_WANT_WRITE:
		return WZ_TLS_WANT_WRITE;
	default:
		return rc;
	}
}

#if defined(WZ_TLS_DTLS)
/* The one suite a session of a pre-shared key on TLS 1.2 alone offers and takes. */
static const int psk_suites[] = { MBEDTLS_TLS_PSK_WITH_AES_128_GCM_SHA256, 0 };

/* A session of a pre-shared key on TLS 1.2 alone, RFC 4279's exchange of the key and its one
 * suite (`config/wz_tls_mbedtls_config.h`): a datagram session's. */
static void conf_tls12_psk(struct wz_tls_session *s)
{
	mbedtls_ssl_conf_min_tls_version(&s->conf, MBEDTLS_SSL_VERSION_TLS1_2);
	mbedtls_ssl_conf_max_tls_version(&s->conf, MBEDTLS_SSL_VERSION_TLS1_2);
	mbedtls_ssl_conf_ciphersuites(&s->conf, psk_suites);
}
#endif

#if defined(WZ_TLS_DTLS)
/* A cookie (RFC 6347 section 4.2.1) is the millisecond it was made at on the session's clock, four
 * bytes a port reads to order the hellos of one address (`hello_stamp`, `src/datagram.rs`), and an HMAC-SHA-256 of that stamp and the client's transport address cut to 28 bytes: the
 * form of the library's own cookies (`vendor/mbedtls/library/ssl_cookie.c` @ `COOKIE_LEN`), whose
 * stamp is a count of cookies made in a build without `MBEDTLS_HAVE_TIME` and is a time here. */
#define COOKIE_MAC_LEN 28
#define COOKIE_LEN (4 + COOKIE_MAC_LEN)
/* How long a cookie is taken back, in milliseconds of the session's clock: the library's default
 * (`MBEDTLS_SSL_COOKIE_TIMEOUT`), which it reads as seconds where it has the time. */
#define COOKIE_LIFE_MS 60000u
#define COOKIE_ALG PSA_ALG_TRUNCATED_MAC(PSA_ALG_HMAC(PSA_ALG_SHA_256), COOKIE_MAC_LEN)

struct wz_tls_cookies {
	mbedtls_svc_key_id_t key;
};

int wz_tls_cookies_new(struct wz_tls_cookies **out)
{
	psa_key_attributes_t attr = PSA_KEY_ATTRIBUTES_INIT;
	struct wz_tls_cookies *c;
	psa_status_t st;

	if (!started) {
		return WZ_TLS_E_STATE;
	}
	c = mbedtls_calloc(1, sizeof(*c));
	if (c == NULL) {
		return MBEDTLS_ERR_SSL_ALLOC_FAILED;
	}
	psa_set_key_usage_flags(&attr, PSA_KEY_USAGE_SIGN_MESSAGE | PSA_KEY_USAGE_VERIFY_MESSAGE);
	psa_set_key_algorithm(&attr, COOKIE_ALG);
	psa_set_key_type(&attr, PSA_KEY_TYPE_HMAC);
	psa_set_key_bits(&attr, 256);
	st = psa_generate_key(&attr, &c->key);
	if (st != PSA_SUCCESS) {
		mbedtls_free(c);
		return (int)st;
	}
	*out = c;
	return 0;
}

void wz_tls_cookies_free(struct wz_tls_cookies *cookies)
{
	if (cookies == NULL) {
		return;
	}
	psa_destroy_key(cookies->key);
	mbedtls_free(cookies);
}

/* The timer pair of `mbedtls_ssl_set_timer_cb`, over the caller's clock, which the session reads
 * through the context of the call under way (`wz_tls_session_set_io_ctx`). */
static void timer_set(void *ctx, uint32_t int_ms, uint32_t fin_ms)
{
	struct wz_tls_session *s = ctx;

	s->timer_int_ms = int_ms;
	s->timer_fin_ms = fin_ms;
	if (fin_ms != 0) {
		s->timer_start = s->now_ms(s->io.ctx);
	}
}

static int timer_get(void *ctx)
{
	const struct wz_tls_session *s = ctx;
	uint64_t elapsed;

	if (s->timer_fin_ms == 0) {
		return -1;
	}
	elapsed = s->now_ms(s->io.ctx) - s->timer_start;
	if (elapsed >= s->timer_fin_ms) {
		return 2;
	}
	return elapsed >= s->timer_int_ms ? 1 : 0;
}

/* The bytes a cookie's MAC covers: its stamp, then the client's transport address. */
static size_t cookie_input(unsigned char in[4 + WZ_TLS_DTLS_PEER_MAX], const unsigned char stamp[4],
			   const unsigned char *cli_id, size_t cli_id_len)
{
	memcpy(in, stamp, 4);
	memcpy(in + 4, cli_id, cli_id_len);
	return 4 + cli_id_len;
}

/* A cookie's stamp, big-endian as the library writes its own. */
static void stamp_put(unsigned char *at, uint32_t t)
{
	at[0] = (unsigned char)(t >> 24);
	at[1] = (unsigned char)(t >> 16);
	at[2] = (unsigned char)(t >> 8);
	at[3] = (unsigned char)t;
}

static uint32_t stamp_get(const unsigned char *at)
{
	return ((uint32_t)at[0] << 24) | ((uint32_t)at[1] << 16) | ((uint32_t)at[2] << 8) |
	       (uint32_t)at[3];
}

/* The milliseconds of the session's clock, read through the context of the call under way. */
static uint32_t cookie_now_ms(const struct wz_tls_session *s)
{
	return (uint32_t)s->now_ms(s->io.ctx);
}

/* `mbedtls_ssl_cookie_write_t` over the session `ctx`: a cookie stamped with the session's clock. */
static int cookie_write(void *ctx, unsigned char **p, unsigned char *end,
			const unsigned char *cli_id, size_t cli_id_len)
{
	const struct wz_tls_session *s = ctx;
	unsigned char in[4 + WZ_TLS_DTLS_PEER_MAX];
	size_t len;
	size_t mac_len = 0;
	psa_status_t st;

	if (mbedtls_svc_key_id_is_null(s->cookie_key) || cli_id == NULL ||
	    cli_id_len > WZ_TLS_DTLS_PEER_MAX) {
		return MBEDTLS_ERR_SSL_BAD_INPUT_DATA;
	}
	if (end < *p || (size_t)(end - *p) < COOKIE_LEN) {
		return MBEDTLS_ERR_SSL_BUFFER_TOO_SMALL;
	}
	stamp_put(*p, cookie_now_ms(s));
	len = cookie_input(in, *p, cli_id, cli_id_len);
	st = psa_mac_compute(s->cookie_key, COOKIE_ALG, in, len, *p + 4, COOKIE_MAC_LEN, &mac_len);
	if (st != PSA_SUCCESS || mac_len != COOKIE_MAC_LEN) {
		return st != PSA_SUCCESS ? (int)st : MBEDTLS_ERR_SSL_INTERNAL_ERROR;
	}
	*p += COOKIE_LEN;
	return 0;
}

/* `mbedtls_ssl_cookie_check_t` over the session `ctx`: 0 for a cookie this key made for
 * `cli_id` no more than `COOKIE_LIFE_MS` milliseconds ago on the session's clock, -1 for any other. A
 * stamp ahead of the clock reads as one made long ago. */
static int cookie_check(void *ctx, const unsigned char *cookie, size_t clen,
			const unsigned char *cli_id, size_t cli_id_len)
{
	const struct wz_tls_session *s = ctx;
	unsigned char in[4 + WZ_TLS_DTLS_PEER_MAX];
	size_t len;

	if (mbedtls_svc_key_id_is_null(s->cookie_key) || cli_id == NULL ||
	    cli_id_len > WZ_TLS_DTLS_PEER_MAX) {
		return MBEDTLS_ERR_SSL_BAD_INPUT_DATA;
	}
	if (cookie == NULL || clen != COOKIE_LEN) {
		return -1;
	}
	len = cookie_input(in, cookie, cli_id, cli_id_len);
	if (psa_mac_verify(s->cookie_key, COOKIE_ALG, in, len, cookie + 4, COOKIE_MAC_LEN) !=
	    PSA_SUCCESS) {
		return -1;
	}
	if ((uint32_t)(cookie_now_ms(s) - stamp_get(cookie)) > COOKIE_LIFE_MS) {
		return -1;
	}
	return 0;
}

/* A server's HelloVerifyRequest is sent: the hello it answered is forgotten with the session's
 * state (RFC 6347 section 4.2.1 keeps the server stateless until a cookie returns), the client's
 * address bound again, and the handshake waits for the hello that carries the cookie. */
static int hello_verified(struct wz_tls_session *s)
{
	int rc = mbedtls_ssl_session_reset(&s->ssl);

	if (rc == 0) {
		rc = mbedtls_ssl_set_client_transport_id(&s->ssl, s->peer, s->peer_len);
	}
	if (rc != 0) {
		return rc;
	}
	s->cookie_requests++;
	return WZ_TLS_WANT_READ;
}

int64_t wz_tls_dtls_timer_ms(const struct wz_tls_session *s)
{
	uint64_t elapsed;

	if (s->now_ms == NULL || s->timer_fin_ms == 0) {
		return -1;
	}
	elapsed = s->now_ms(s->io.ctx) - s->timer_start;
	/* The library sends the flight again when the final delay is out
	 * (`mbedtls_ssl_check_timer`); the intermediate one times a blocking read alone. */
	return elapsed >= s->timer_fin_ms ? 0 : (int64_t)(s->timer_fin_ms - elapsed);
}

unsigned wz_tls_dtls_cookie_requests(const struct wz_tls_session *s)
{
	return s->cookie_requests;
}

int wz_tls_dtls_payload_max(const struct wz_tls_session *s)
{
	return mbedtls_ssl_get_max_out_record_payload(&s->ssl);
}
#endif

/* Whether `how` asks for a session this build makes and names what its answer needs: 0, or the
 * error the open returns. */
static int opening_refused(const struct wz_tls_opening *how, int endpoint)
{
	if (how->transport != WZ_TLS_STREAM) {
#if defined(WZ_TLS_DTLS)
		const struct wz_tls_dtls_server *server = how->server;

		if (how->transport != WZ_TLS_DATAGRAMS || how->answer != WZ_TLS_BY_PSK ||
		    how->now_ms == NULL) {
			return MBEDTLS_ERR_SSL_BAD_INPUT_DATA;
		}
		if (endpoint == MBEDTLS_SSL_IS_SERVER &&
		    (server == NULL || server->cookies == NULL || server->peer == NULL ||
		     server->peer_len == 0 || server->peer_len > WZ_TLS_DTLS_PEER_MAX)) {
			return MBEDTLS_ERR_SSL_BAD_INPUT_DATA;
		}
#else
		return MBEDTLS_ERR_SSL_BAD_INPUT_DATA;
#endif
	}
	switch (how->answer) {
#if defined(WZ_TLS_CERTIFICATES)
	case WZ_TLS_BY_ZID:
		return how->own == NULL ? WZ_TLS_E_NO_TRUST : 0;
	case WZ_TLS_BY_CHAIN:
		if ((endpoint == MBEDTLS_SSL_IS_CLIENT && how->trust == NULL) ||
		    (endpoint == MBEDTLS_SSL_IS_SERVER && how->own == NULL)) {
			return WZ_TLS_E_NO_TRUST;
		}
		if (how->name != NULL && how->name->host == NULL && how->name->address_len != 4 &&
		    how->name->address_len != 16) {
			return MBEDTLS_ERR_SSL_BAD_INPUT_DATA;
		}
		return 0;
#endif
#if defined(WZ_TLS_PSK)
	case WZ_TLS_BY_PSK:
		if (how->psk == NULL || how->psk->key == NULL || how->psk->key_len == 0 ||
		    how->psk->identity == NULL || how->psk->identity_len == 0 ||
		    how->psk->configure == NULL) {
			return WZ_TLS_E_NO_TRUST;
		}
		return 0;
#endif
	default:
		return MBEDTLS_ERR_SSL_BAD_INPUT_DATA;
	}
}

#if defined(WZ_TLS_CERTIFICATES)
/* What a session that proves a certificate's key keeps to judge its peer by: whether the peer
 * must present a certificate, and the trust, the name and the address a chain is verified
 * against (`verify_peer`). */
static void certificate_answer(struct wz_tls_session *s, const struct wz_tls_opening *how)
{
	const struct wz_tls_server_name *name = how->name;

	s->peer_cert_required = how->answer == WZ_TLS_BY_ZID;
	if (how->answer != WZ_TLS_BY_CHAIN) {
		return;
	}
	s->trust = how->trust;
	if (name != NULL) {
		s->check_name = name->check != 0;
		if (name->host == NULL) {
			memcpy(s->address, name->address, name->address_len);
			s->address_len = name->address_len;
		}
	}
}

/* The configuration of a session that proves a certificate's key, TLS 1.3 alone. */
static int conf_certificate(struct wz_tls_session *s, const struct wz_tls_opening *how)
{
	mbedtls_ssl_conf_min_tls_version(&s->conf, MBEDTLS_SSL_VERSION_TLS1_3);
	mbedtls_ssl_conf_max_tls_version(&s->conf, MBEDTLS_SSL_VERSION_TLS1_3);
	if (how->answer == WZ_TLS_BY_ZID) {
		/* The peer must present a certificate and prove its key in CertificateVerify, which
		 * Mbed TLS checks in every mode; OPTIONAL keeps an untrusted chain from ending the
		 * handshake, because no chain is the verdict here: the zid of the key is, and the
		 * caller reads it before any data (`wz_tls_session_peer_zid`). */
		mbedtls_ssl_conf_authmode(&s->conf, MBEDTLS_SSL_VERIFY_OPTIONAL);
	} else if (how->trust != NULL) {
		/* The chain is the verdict: a client always asks it of the server, a server only
		 * under mutual TLS, when it was given roots to verify the client by. */
		mbedtls_ssl_conf_authmode(&s->conf, MBEDTLS_SSL_VERIFY_REQUIRED);
		mbedtls_ssl_conf_ca_chain(&s->conf, (mbedtls_x509_crt *)&how->trust->roots, NULL);
		mbedtls_ssl_conf_verify(&s->conf, verify_peer, s);
	} else {
		mbedtls_ssl_conf_authmode(&s->conf, MBEDTLS_SSL_VERIFY_NONE);
	}
	if (how->own == NULL) {
		return 0;
	}
	return mbedtls_ssl_conf_own_cert(&s->conf, (mbedtls_x509_crt *)&how->own->crt,
					 (mbedtls_pk_context *)&how->own->pk);
}
#endif

#if defined(WZ_TLS_DTLS)
/* A datagram session of a pre-shared key: DTLS 1.2 and its one suite, as the library carries no
 * DTLS 1.3 (`config/wz_tls_mbedtls_config.h`), a server holding every client hello to its
 * cookie, made and checked with its listener's key (`cookie_write`, `cookie_check`). */
static void conf_datagram_psk(struct wz_tls_session *s, const struct wz_tls_opening *how,
			      int endpoint)
{
	conf_tls12_psk(s);
	if (endpoint == MBEDTLS_SSL_IS_SERVER) {
		s->cookie_key = how->server->cookies->key;
		mbedtls_ssl_conf_dtls_cookies(&s->conf, cookie_write, cookie_check, s);
	}
}
#endif

#if defined(WZ_TLS_PSK)
/* A stream session of a pre-shared key: TLS 1.3 with the ephemeral exchange beside the
 * key (`psk_dhe_ke`) as its one mode, so a client offers no other and a server takes no other: a
 * hello of the key alone finds no mode and is refused before its binder is read, and no session
 * of a key falls back to a certificate's.
 *
 * A key that asks for TLS 1.2 too (`tls12`) offers and takes it beside TLS 1.3, on the library's
 * one suite of it. Two ends that speak TLS 1.3 never meet on TLS 1.2: a server takes the highest
 * version a hello offers, and tells of itself in the random of a TLS 1.2 answer, for which a
 * client that offered TLS 1.3 ends the handshake (RFC 8446 section 4.1.3,
 * `vendor/mbedtls/library/ssl_tls13_client.c` @
 * `static int ssl_tls13_is_downgrade_negotiation(`). */
static void conf_stream_psk(struct wz_tls_session *s, const struct wz_tls_psk *psk)
{
	mbedtls_ssl_protocol_version least = MBEDTLS_SSL_VERSION_TLS1_3;

#if defined(WZ_TLS_PSK_LEGACY)
	if (psk->tls12) {
		least = MBEDTLS_SSL_VERSION_TLS1_2;
	}
#else
	(void)psk;
#endif
	mbedtls_ssl_conf_min_tls_version(&s->conf, least);
	mbedtls_ssl_conf_max_tls_version(&s->conf, MBEDTLS_SSL_VERSION_TLS1_3);
	mbedtls_ssl_conf_tls13_key_exchange_modes(&s->conf,
						  MBEDTLS_SSL_TLS1_3_KEY_EXCHANGE_MODE_PSK_EPHEMERAL);
}

/* Whether the TLS 1.3 hello `ssl` is reading offers a key past the one whose identity ends at
 * `next` less its ticket age. The offer is the hello's last extension (RFC 8446 section 4.2.11), so
 * what follows its identities, the binders, ends the message, which no identity does. */
static int offers_another(const mbedtls_ssl_context *ssl, const unsigned char *next)
{
	const unsigned char *end = ssl->MBEDTLS_PRIVATE(in_msg) + ssl->MBEDTLS_PRIVATE(in_hslen);

	return end - next > 2 && end - (next + 2) != ((next[0] << 8) | next[1]);
}

/* The key of the identity a client names (`mbedtls_ssl_conf_psk_cb`): a server's own for its own
 * name, and for any other one drawn here. The handshake of a name the server does not know then
 * goes on to where one of another key ends and ends there the same way (RFC 4279 section 2; RFC 8446
 * section 6.2, `decrypt_error` in place of `unknown_psk_identity`), after the same work: no answer
 * tells a stranger which names there are. The library's own check tells it. Of the several keys a
 * TLS 1.3 hello may offer the library asks for each in turn until one is known, so the last alone
 * is answered so. */
static int psk_named(void *ctx, mbedtls_ssl_context *ssl, const unsigned char *identity,
		     size_t identity_len)
{
	const mbedtls_ssl_config *conf = ctx;
	const unsigned char *key = conf->MBEDTLS_PRIVATE(psk);
	size_t key_len = conf->MBEDTLS_PRIVATE(psk_len);
	unsigned char drawn[MBEDTLS_PSK_MAX_LEN];
	int known = identity_len == conf->MBEDTLS_PRIVATE(psk_identity_len) &&
		    mbedtls_ct_memcmp(conf->MBEDTLS_PRIVATE(psk_identity), identity,
				      identity_len) == 0;
	int rc;

	if (!known && mbedtls_ssl_get_version_number(ssl) == MBEDTLS_SSL_VERSION_TLS1_3 &&
	    offers_another(ssl, identity + identity_len + 4)) {
		return MBEDTLS_ERR_SSL_UNKNOWN_IDENTITY;
	}
	/* Drawn for a known name too, so that both cost the same. */
	if (psa_generate_random(drawn, sizeof(drawn)) != PSA_SUCCESS) {
		return MBEDTLS_ERR_SSL_HW_ACCEL_FAILED;
	}
	rc = mbedtls_ssl_set_hs_psk(ssl, known ? key : drawn, key_len);
	mbedtls_platform_zeroize(drawn, sizeof(drawn));
	return rc;
}

/* The configuration of a session that proves a pre-shared key: the key is the proof, so no
 * certificate is asked for or read. */
int wz_tls_conf_psk(struct wz_tls_session *s, const struct wz_tls_opening *how, int endpoint)
{
	mbedtls_ssl_conf_authmode(&s->conf, MBEDTLS_SSL_VERIFY_NONE);
#if defined(WZ_TLS_DTLS)
	if (how->transport == WZ_TLS_DATAGRAMS) {
		conf_datagram_psk(s, how, endpoint);
	} else {
		conf_stream_psk(s, how->psk);
	}
#else
	conf_stream_psk(s, how->psk);
#endif
	if (endpoint == MBEDTLS_SSL_IS_SERVER) {
		mbedtls_ssl_conf_psk_cb(&s->conf, psk_named, &s->conf);
	}
	return mbedtls_ssl_conf_psk(&s->conf, how->psk->key, how->psk->key_len,
				    how->psk->identity, how->psk->identity_len);
}
#endif

/* The configuration of the answer `how` names, one `opening_refused` has let through. */
static int conf_answer(struct wz_tls_session *s, const struct wz_tls_opening *how, int endpoint)
{
	switch (how->answer) {
#if defined(WZ_TLS_CERTIFICATES)
	case WZ_TLS_BY_ZID:
	case WZ_TLS_BY_CHAIN:
		return conf_certificate(s, how);
#endif
#if defined(WZ_TLS_PSK)
	case WZ_TLS_BY_PSK:
		return how->psk->configure(s, how, endpoint);
#endif
	default:
		(void)s;
		(void)endpoint;
		return MBEDTLS_ERR_SSL_BAD_INPUT_DATA;
	}
}

#if defined(WZ_TLS_DTLS)
/* What a datagram session needs once its context is set up: the caller's clock for the
 * retransmission timer, the size of a datagram, and a server's client transport address, which
 * its cookies are bound to. */
static int datagrams_ready(struct wz_tls_session *s, const struct wz_tls_opening *how,
			   int endpoint)
{
	s->now_ms = how->now_ms;
	mbedtls_ssl_set_timer_cb(&s->ssl, s, timer_set, timer_get);
	mbedtls_ssl_set_mtu(&s->ssl, WZ_TLS_DTLS_DATAGRAM_MAX);
	if (endpoint != MBEDTLS_SSL_IS_SERVER) {
		return 0;
	}
	memcpy(s->peer, how->server->peer, how->server->peer_len);
	s->peer_len = how->server->peer_len;
	return mbedtls_ssl_set_client_transport_id(&s->ssl, s->peer, s->peer_len);
}
#endif

int wz_tls_session_open(struct wz_tls_session **out, const struct wz_tls_opening *how,
			const struct wz_tls_io *io)
{
	int endpoint = how->role == WZ_TLS_SERVER ? MBEDTLS_SSL_IS_SERVER : MBEDTLS_SSL_IS_CLIENT;
	int transport = how->transport == WZ_TLS_STREAM ? MBEDTLS_SSL_TRANSPORT_STREAM
							 : MBEDTLS_SSL_TRANSPORT_DATAGRAM;
	struct wz_tls_session *s;
	int rc;

	if (!started) {
		return WZ_TLS_E_STATE;
	}
	rc = opening_refused(how, endpoint);
	if (rc != 0) {
		return rc;
	}
	s = mbedtls_calloc(1, sizeof(*s));
	if (s == NULL) {
		return MBEDTLS_ERR_SSL_ALLOC_FAILED;
	}
	mbedtls_ssl_config_init(&s->conf);
	mbedtls_ssl_init(&s->ssl);
	s->io = *io;
#if defined(WZ_TLS_CERTIFICATES)
	certificate_answer(s, how);
#endif

	rc = mbedtls_ssl_config_defaults(&s->conf, endpoint, transport, MBEDTLS_SSL_PRESET_DEFAULT);
	if (rc == 0) {
		rc = conf_answer(s, how, endpoint);
	}
	if (rc == 0) {
		rc = mbedtls_ssl_setup(&s->ssl, &s->conf);
	}
#if defined(WZ_TLS_CERTIFICATES)
	/* A library without X.509 reads no certificate and has no name to send or check. */
	if (rc == 0 && endpoint == MBEDTLS_SSL_IS_CLIENT) {
		const struct wz_tls_server_name *name =
			how->answer == WZ_TLS_BY_CHAIN ? how->name : NULL;

		/* By the zid or a key: the identity is never a name, so none is sent or checked. By a
		 * chain: a host name is sent whether or not it is checked, as zenoh-pico sends it
		 * (`vendor/zenoh-pico/src/link/transport/upper/tls_stream.c` @
		 * `mbedret = mbedtls_ssl_set_hostname(&sock->_tls_ctx->_ssl, hostname);`), and whether
		 * the certificate must cover it is `verify_peer`'s; an address is no server name
		 * (RFC 6066 section 3), so none is sent for it. Stating no name is a choice Mbed TLS
		 * is told, not a name forgotten. */
		rc = mbedtls_ssl_set_hostname(&s->ssl, name != NULL ? name->host : NULL);
	}
#endif
#if defined(WZ_TLS_DTLS)
	if (rc == 0 && how->transport == WZ_TLS_DATAGRAMS) {
		rc = datagrams_ready(s, how, endpoint);
	}
#endif
	if (rc != 0) {
		wz_tls_session_free(s);
		return rc;
	}
	mbedtls_ssl_set_bio(&s->ssl, s, bio_send, bio_recv, NULL);
	*out = s;
	return 0;
}

void wz_tls_session_set_io_ctx(struct wz_tls_session *s, void *ctx)
{
	s->io.ctx = ctx;
}

/* Whether PSA's key store has no empty slot left: a fixed store full, or a store that grows whose
 * every slice is full because the arena had no room for the next. Mbed TLS reports a handshake that
 * could not get a key as its generic handshake failure, whatever PSA refused (measured against a
 * fixed store of 1,024 slots: the 256th held session's handshake failed with -0x6E00), so the
 * caller learns the store was full by asking it. The session that failed still holds the keys it
 * took, so a store its own handshake filled reads as full here. */
static int key_store_is_full(void)
{
	mbedtls_psa_stats_t stats;

	mbedtls_psa_get_stats(&stats);
	return stats.MBEDTLS_PRIVATE(empty_slots) == 0;
}

int wz_tls_session_handshake(struct wz_tls_session *s)
{
	int rc = result(s, mbedtls_ssl_handshake(&s->ssl));

#if defined(WZ_TLS_DTLS)
	if (rc == MBEDTLS_ERR_SSL_HELLO_VERIFY_REQUIRED) {
		return hello_verified(s);
	}
#endif

	if (rc == MBEDTLS_ERR_SSL_HANDSHAKE_FAILURE && key_store_is_full()) {
		/* A refused peer gives the same code; with no slot free, a later try can still succeed. */
		return PSA_ERROR_INSUFFICIENT_MEMORY;
	}

#if defined(WZ_TLS_CERTIFICATES)
	if (rc == 0 && s->peer_cert_required && mbedtls_ssl_get_peer_cert(&s->ssl) == NULL) {
		/* OPTIONAL lets a client finish without one; a channel without a key proves nobody. */
		return WZ_TLS_E_NO_PEER_CERT;
	}
#endif
	return rc;
}

#if defined(WZ_TLS_CERTIFICATES) && defined(WZ_TLS_ARENA)
void wz_tls_session_refused(const struct wz_tls_session *s, struct wz_tls_refused *out)
{
	const mbedtls_ssl_context *ssl = &s->ssl;
	const unsigned char *end = NULL;
	const unsigned char *at;
	size_t len = 0;

	memset(out, 0, sizeof(*out));
	out->alert = mbedtls_ssl_get_fatal_alert(ssl);
	out->message = -1;
	if (ssl->MBEDTLS_PRIVATE(in_msgtype) == MBEDTLS_SSL_MSG_HANDSHAKE &&
	    ssl->MBEDTLS_PRIVATE(in_hslen) != 0) {
		out->message = ssl->MBEDTLS_PRIVATE(in_msg)[0];
	}
	out->verdict = mbedtls_ssl_get_verify_result(ssl);
	at = peer_list(ssl, &end);
	for (unsigned n = 1; at != NULL && out->unread.certificate == 0; n++) {
		at = listed(at, end, &len);
		if (at == NULL || certificate_unread(at, len, n, &out->unread)) {
			break;
		}
		/* The certificate's extensions, after their length of 2 bytes. */
		at += len;
		if (end - at < 2 || (size_t)(end - at) - 2 < ((size_t)at[0] << 8 | at[1])) {
			break;
		}
		at += 2 + ((size_t)at[0] << 8 | at[1]);
	}
}
#endif

#if defined(WZ_TLS_CERTIFICATES)
int wz_tls_session_peer_zid(const struct wz_tls_session *s, uint8_t zid[WZ_TLS_ZID_BYTES])
{
	const mbedtls_x509_crt *peer = mbedtls_ssl_get_peer_cert(&s->ssl);

	if (peer == NULL) {
		return WZ_TLS_E_NO_PEER_CERT;
	}
	return zid_of(peer, zid);
}

int wz_tls_session_peer_end(const struct wz_tls_session *s, const unsigned char **der, size_t *len)
{
	/* The session keeps the certificate itself (MBEDTLS_SSL_KEEP_PEER_CERTIFICATE), its DER
	 * as the peer sent it in `raw`. */
	const mbedtls_x509_crt *peer = mbedtls_ssl_get_peer_cert(&s->ssl);

	if (peer == NULL || peer->raw.p == NULL) {
		return WZ_TLS_E_NO_PEER_CERT;
	}
	*der = peer->raw.p;
	*len = peer->raw.len;
	return 0;
}
#endif

const char *wz_tls_session_suite(const struct wz_tls_session *s)
{
	if (!mbedtls_ssl_is_handshake_over((mbedtls_ssl_context *)&s->ssl)) {
		return NULL;
	}
	return mbedtls_ssl_get_ciphersuite(&s->ssl);
}

int wz_tls_session_write(struct wz_tls_session *s, const unsigned char *buf, size_t len)
{
	return result(s, mbedtls_ssl_write(&s->ssl, buf, len));
}

int wz_tls_session_read(struct wz_tls_session *s, unsigned char *buf, size_t len)
{
	int rc = mbedtls_ssl_read(&s->ssl, buf, len);

	if (rc == MBEDTLS_ERR_SSL_PEER_CLOSE_NOTIFY || rc == MBEDTLS_ERR_SSL_CONN_EOF) {
		return 0;
	}
	return result(s, rc);
}

int wz_tls_session_pending(const struct wz_tls_session *s)
{
	return mbedtls_ssl_get_bytes_avail(&s->ssl) > 0 || mbedtls_ssl_check_pending(&s->ssl);
}

void wz_tls_session_close_notify(struct wz_tls_session *s)
{
	(void)mbedtls_ssl_close_notify(&s->ssl);
}

void wz_tls_session_free(struct wz_tls_session *s)
{
	if (s == NULL) {
		return;
	}
	mbedtls_ssl_free(&s->ssl);
	mbedtls_ssl_config_free(&s->conf);
	mbedtls_free(s);
}

/* ES256 of a sealed lifecycle command (docs/command-seal.md): PSA's import format for a P-256
 * public key is the uncompressed point and its signature format for ECDSA is r then s, which are
 * the forms the command carries, so nothing is converted. A point not on the curve is refused by
 * the import and verifies nothing. */
int wz_tls_es256_verify(const uint8_t *point, const uint8_t *message, size_t len,
			const uint8_t *signature)
{
	if (!started) {
		return WZ_TLS_E_STATE;
	}
	psa_key_attributes_t attributes = PSA_KEY_ATTRIBUTES_INIT;
	psa_set_key_type(&attributes, PSA_KEY_TYPE_ECC_PUBLIC_KEY(PSA_ECC_FAMILY_SECP_R1));
	psa_set_key_bits(&attributes, 256);
	psa_set_key_usage_flags(&attributes, PSA_KEY_USAGE_VERIFY_MESSAGE);
	psa_set_key_algorithm(&attributes, PSA_ALG_ECDSA(PSA_ALG_SHA_256));
	mbedtls_svc_key_id_t key = MBEDTLS_SVC_KEY_ID_INIT;
	psa_status_t st = psa_import_key(&attributes, point, 65, &key);
	psa_reset_key_attributes(&attributes);
	if (st == PSA_ERROR_INVALID_ARGUMENT || st == PSA_ERROR_NOT_SUPPORTED) {
		return 0;
	}
	if (st != PSA_SUCCESS) {
		return (int)st;
	}
	st = psa_verify_message(key, PSA_ALG_ECDSA(PSA_ALG_SHA_256), message, len, signature, 64);
	(void)psa_destroy_key(key);
	if (st == PSA_SUCCESS) {
		return 1;
	}
	if (st == PSA_ERROR_INVALID_SIGNATURE || st == PSA_ERROR_INVALID_ARGUMENT) {
		return 0;
	}
	return (int)st;
}

int wz_tls_random(uint8_t *out, size_t len)
{
	if (!started) {
		return WZ_TLS_E_STATE;
	}
	psa_status_t st = psa_generate_random(out, len);
	return st == PSA_SUCCESS ? 0 : (int)st;
}

#if defined(WZ_TLS_CERTIFICATES)
/* The algorithm a sealed reply is signed with: ES256 (RFC 9053, section 2.1), which a commander
 * verifies with any ECDSA, deterministic or not. */
#define ES256_ALG PSA_ALG_ECDSA(PSA_ALG_SHA_256)

/* Whether the identity's key is a P-256 key pair that signs messages: 0, or the refusal. Read
 * through the attributes the key would be copied with, which name its type and its size whether
 * the key was generated in the store or parsed from a file. */
static int es256_key(const struct wz_tls_identity *id)
{
	psa_key_attributes_t attr = PSA_KEY_ATTRIBUTES_INIT;
	int rc = mbedtls_pk_get_psa_attributes(&id->pk, PSA_KEY_USAGE_SIGN_MESSAGE, &attr);

	if (rc == 0 &&
	    (psa_get_key_type(&attr) != PSA_KEY_TYPE_ECC_KEY_PAIR(PSA_ECC_FAMILY_SECP_R1) ||
	     psa_get_key_bits(&attr) != 256)) {
		rc = MBEDTLS_ERR_PK_TYPE_MISMATCH;
	}
	psa_reset_key_attributes(&attr);
	return rc;
}

int wz_tls_identity_es256_point(const struct wz_tls_identity *id, uint8_t point[65])
{
	/* A P-256 SubjectPublicKeyInfo is 91 bytes and ends in the uncompressed point (RFC 5480,
	 * section 2.2): the same DER the zid is the hash of, as the identity's certificate holds it. */
	const mbedtls_x509_buf *spki = &id->crt.pk_raw;
	int rc;

	if (!started) {
		return WZ_TLS_E_STATE;
	}
	rc = es256_key(id);
	if (rc != 0) {
		return rc;
	}
	if (spki->len != 91 || spki->p[spki->len - 65] != 0x04) {
		return MBEDTLS_ERR_PK_TYPE_MISMATCH;
	}
	memcpy(point, spki->p + spki->len - 65, 65);
	return 0;
}

int wz_tls_identity_es256_sign(const struct wz_tls_identity *id, const uint8_t *message, size_t len,
			       uint8_t signature[64])
{
	size_t written = 0;
	psa_status_t st;
	int rc;

	if (!started) {
		return WZ_TLS_E_STATE;
	}
	rc = es256_key(id);
	if (rc != 0) {
		return rc;
	}
	if (!mbedtls_svc_key_id_is_null(id->key)) {
		/* A generated key is a PSA key whose policy signs a message by ECDSA over any hash. */
		st = psa_sign_message(id->key, ES256_ALG, message, len, signature, 64, &written);
	} else {
		/* A parsed key is the pk context's own, whose policy is the library's choice: a volatile
		 * copy whose policy is this signature alone signs, and is gone before the call returns. */
		psa_key_attributes_t attr = PSA_KEY_ATTRIBUTES_INIT;
		mbedtls_svc_key_id_t key = MBEDTLS_SVC_KEY_ID_INIT;

		rc = mbedtls_pk_get_psa_attributes(&id->pk, PSA_KEY_USAGE_SIGN_MESSAGE, &attr);
		if (rc == 0) {
			psa_set_key_usage_flags(&attr, PSA_KEY_USAGE_SIGN_MESSAGE);
			psa_set_key_algorithm(&attr, ES256_ALG);
			rc = mbedtls_pk_import_into_psa(&id->pk, &attr, &key);
		}
		psa_reset_key_attributes(&attr);
		if (rc != 0) {
			return rc;
		}
		st = psa_sign_message(key, ES256_ALG, message, len, signature, 64, &written);
		(void)psa_destroy_key(key);
	}
	if (st != PSA_SUCCESS) {
		return (int)st;
	}
	return written == 64 ? 0 : PSA_ERROR_GENERIC_ERROR;
}
#endif

#if defined(WZ_TLS_QUIC)
/* QUIC's packet protection (`wz_tls.h`). Its secrets are bytes the caller holds, as the TLS 1.3
 * key schedule's are (`ssl_tls13_keys.c`), so HKDF takes them as input bytes and imports nothing;
 * the keys are imported once and held, since a connection uses each for every packet. */

/* The tag of TLS_AES_128_GCM_SHA256, which every payload ends with. */
#define QUIC_TAG_LEN 16

/* A key the caller names by its id; ids are what a volatile key is imported under, with no owner. */
static mbedtls_svc_key_id_t quic_key(uint32_t id)
{
	return mbedtls_svc_key_id_make(0, id);
}

/* Runs one HKDF step whose two inputs are bytes; the derivation is aborted whatever happened. */
static int quic_hkdf(psa_algorithm_t alg, psa_key_derivation_step_t first_step, const uint8_t *first,
		     size_t first_len, psa_key_derivation_step_t second_step, const uint8_t *second,
		     size_t second_len, uint8_t *out, size_t out_len)
{
	if (!started) {
		return WZ_TLS_E_STATE;
	}
	psa_key_derivation_operation_t operation = PSA_KEY_DERIVATION_OPERATION_INIT;
	psa_status_t st = psa_key_derivation_setup(&operation, alg);
	if (st == PSA_SUCCESS) {
		st = psa_key_derivation_input_bytes(&operation, first_step, first, first_len);
	}
	if (st == PSA_SUCCESS) {
		st = psa_key_derivation_input_bytes(&operation, second_step, second, second_len);
	}
	if (st == PSA_SUCCESS) {
		st = psa_key_derivation_output_bytes(&operation, out, out_len);
	}
	psa_status_t aborted = psa_key_derivation_abort(&operation);
	if (st == PSA_SUCCESS) {
		st = aborted;
	}
	return st == PSA_SUCCESS ? 0 : (int)st;
}

int wz_tls_quic_extract(const uint8_t *salt, size_t salt_len, const uint8_t *input,
			size_t input_len, uint8_t secret[32])
{
	return quic_hkdf(PSA_ALG_HKDF_EXTRACT(PSA_ALG_SHA_256), PSA_KEY_DERIVATION_INPUT_SALT, salt,
			 salt_len, PSA_KEY_DERIVATION_INPUT_SECRET, input, input_len, secret, 32);
}

int wz_tls_quic_expand(const uint8_t secret[32], const uint8_t *info, size_t info_len, uint8_t *out,
		       size_t out_len)
{
	return quic_hkdf(PSA_ALG_HKDF_EXPAND(PSA_ALG_SHA_256), PSA_KEY_DERIVATION_INPUT_SECRET, secret,
			 32, PSA_KEY_DERIVATION_INPUT_INFO, info, info_len, out, out_len);
}

/* Imports a 16-byte AES key whose policy is `alg` and `usage` alone. */
static int quic_import(const uint8_t key[16], psa_algorithm_t alg, psa_key_usage_t usage,
		       uint32_t *id)
{
	if (!started) {
		return WZ_TLS_E_STATE;
	}
	psa_key_attributes_t attributes = PSA_KEY_ATTRIBUTES_INIT;
	psa_set_key_type(&attributes, PSA_KEY_TYPE_AES);
	psa_set_key_bits(&attributes, 128);
	psa_set_key_usage_flags(&attributes, usage);
	psa_set_key_algorithm(&attributes, alg);
	mbedtls_svc_key_id_t imported = MBEDTLS_SVC_KEY_ID_INIT;
	psa_status_t st = psa_import_key(&attributes, key, 16, &imported);
	psa_reset_key_attributes(&attributes);
	if (st != PSA_SUCCESS) {
		return (int)st;
	}
	*id = MBEDTLS_SVC_KEY_ID_GET_KEY_ID(imported);
	return 0;
}

int wz_tls_quic_packet_key(const uint8_t key[16], uint32_t *id)
{
	return quic_import(key, PSA_ALG_GCM, PSA_KEY_USAGE_ENCRYPT | PSA_KEY_USAGE_DECRYPT, id);
}

int wz_tls_quic_header_key(const uint8_t key[16], uint32_t *id)
{
	return quic_import(key, PSA_ALG_ECB_NO_PADDING, PSA_KEY_USAGE_ENCRYPT, id);
}

void wz_tls_quic_key_destroy(uint32_t id)
{
	if (started) {
		(void)psa_destroy_key(quic_key(id));
	}
}

/* In place, as Mbed TLS seals and opens its own records (`ssl_msg.c`): PSA reads each input
 * byte before it writes the output byte at the same place. */
int wz_tls_quic_seal(uint32_t id, const uint8_t nonce[12], const uint8_t *header, size_t header_len,
		     uint8_t *payload, size_t payload_len)
{
	if (!started) {
		return WZ_TLS_E_STATE;
	}
	if (payload_len < QUIC_TAG_LEN) {
		return PSA_ERROR_INVALID_ARGUMENT;
	}
	size_t written = 0;
	psa_status_t st = psa_aead_encrypt(quic_key(id), PSA_ALG_GCM, nonce, 12, header, header_len,
					   payload, payload_len - QUIC_TAG_LEN, payload, payload_len,
					   &written);
	if (st != PSA_SUCCESS) {
		return (int)st;
	}
	return written == payload_len ? 0 : PSA_ERROR_GENERIC_ERROR;
}

int wz_tls_quic_open(uint32_t id, const uint8_t nonce[12], const uint8_t *header, size_t header_len,
		     uint8_t *payload, size_t payload_len)
{
	if (!started) {
		return WZ_TLS_E_STATE;
	}
	if (payload_len < QUIC_TAG_LEN) {
		return PSA_ERROR_INVALID_ARGUMENT;
	}
	size_t written = 0;
	psa_status_t st = psa_aead_decrypt(quic_key(id), PSA_ALG_GCM, nonce, 12, header, header_len,
					   payload, payload_len, payload, payload_len - QUIC_TAG_LEN,
					   &written);
	if (st == PSA_SUCCESS) {
		return 1;
	}
	if (st == PSA_ERROR_INVALID_SIGNATURE) {
		return 0;
	}
	return (int)st;
}

int wz_tls_quic_header_mask(uint32_t id, const uint8_t sample[16], uint8_t mask[5])
{
	if (!started) {
		return WZ_TLS_E_STATE;
	}
	uint8_t block[16];
	size_t written = 0;
	psa_status_t st = psa_cipher_encrypt(quic_key(id), PSA_ALG_ECB_NO_PADDING, sample, 16, block,
					     sizeof(block), &written);
	if (st != PSA_SUCCESS) {
		return (int)st;
	}
	memcpy(mask, block, 5);
	return 0;
}
#endif
