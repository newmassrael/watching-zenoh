/* SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * Mbed TLS's configuration for the secure channel of decision D9
 * (docs/session-lifecycle-intent.md), as the pinned source is built on the profiles that are not
 * Zephyr, stating what the kit image states in Kconfig (`deploy/zephyr-tls-fit/prj.conf`): TLS
 * 1.3 only, both roles, the ephemeral key exchange only, no session tickets, one cipher suite,
 * the certificate a device writes over its own key and the peer's it reads.
 */

#ifndef WZ_TLS_MBEDTLS_CONFIG_H
#define WZ_TLS_MBEDTLS_CONFIG_H

#define MBEDTLS_SSL_TLS_C
#define MBEDTLS_SSL_CLI_C
#define MBEDTLS_SSL_SRV_C
#define MBEDTLS_SSL_PROTO_TLS1_3
#define MBEDTLS_SSL_TLS1_3_KEY_EXCHANGE_MODE_EPHEMERAL_ENABLED
/* TLS 1.3 requires it; the pin reads the peer's certificate after the handshake. */
#define MBEDTLS_SSL_KEEP_PEER_CERTIFICATE

/* The one suite a session of TLS 1.3 offers and takes, of a certificate or of a key. */
#if !defined(WZ_TLS_TLS12_PSK)
#define MBEDTLS_SSL_CIPHERSUITES MBEDTLS_TLS1_3_AES_128_GCM_SHA256
#endif

/* Pre-shared keys (`psk` feature of the crate, which defines WZ_TLS_PSK): TLS 1.3's external
 * pre-shared key (RFC 8446 section 2.2) with the ephemeral exchange beside it (`psk_dhe_ke`,
 * section 4.2.9), on the suite above, so a key that leaks later opens no session recorded
 * before. The key alone (`psk_ke`) has no such secrecy and is not built; neither is any other
 * version for a stream session of a key (`csrc/wz_tls.c`). */
#if defined(WZ_TLS_PSK) && !defined(WZ_TLS_PSK_LEGACY)
#define MBEDTLS_SSL_TLS1_3_KEY_EXCHANGE_MODE_PSK_EPHEMERAL_ENABLED
#endif

/* TLS 1.2 is built for the sessions of a key alone, where the build defines WZ_TLS_TLS12_PSK:
 * RFC 4279's key exchange of a pre-shared key and its one suite, TLS_PSK_WITH_AES_128_GCM_SHA256
 * (RFC 5487). Two builds take it. Datagram sessions (`dtls` feature of the crate, which defines
 * WZ_TLS_DTLS): DTLS 1.2 (RFC 6347), as the library carries no DTLS 1.3
 * (`vendor/mbedtls/library/ssl_tls.c` @ `"DTLS 1.3 is not yet supported."`). And the legacy
 * suite of a stream's key (`psk-legacy-suite` feature, which defines WZ_TLS_PSK_LEGACY): a
 * stream session of a key on TLS 1.2 and that suite in place of TLS 1.3's, for a peer that speaks
 * no other; TLS 1.3's mode of a key is then not built (above). */
#if defined(WZ_TLS_TLS12_PSK)
#define MBEDTLS_SSL_PROTO_TLS1_2
#define MBEDTLS_KEY_EXCHANGE_PSK_ENABLED
/* The master secret bound to the whole handshake (RFC 7627), as the library's default does. */
#define MBEDTLS_SSL_EXTENDED_MASTER_SECRET
/* No session offers this key exchange's suites (the list below has none), but a TLS 1.2 client
 * hello of a build that verifies certificates always carries signature_algorithms
 * (`library/ssl_client.c` @ `write_sig_alg_ext = write_sig_alg_ext || propose_tls12;`), and
 * the library counts a TLS 1.2 scheme in it only where a TLS 1.2 key exchange of certificates is
 * built (`library/ssl_misc.h` @ `static inline int mbedtls_ssl_tls12_sig_alg_is_supported(`):
 * without one the hello holds none and the dial fails with MBEDTLS_ERR_SSL_INTERNAL_ERROR. The
 * ECDSA one is the build's own signature (the TLS 1.3 sessions' P-256), so it brings no algorithm
 * of its own. */
#define MBEDTLS_KEY_EXCHANGE_ECDHE_ECDSA_ENABLED
#define MBEDTLS_SSL_CIPHERSUITES MBEDTLS_TLS1_3_AES_128_GCM_SHA256, \
	MBEDTLS_TLS_PSK_WITH_AES_128_GCM_SHA256
#endif

/* A datagram session of a key on the TLS 1.2 above: the cookie exchange a server holds every
 * client hello to (RFC 6347 section 4.2.1, `MBEDTLS_SSL_DTLS_HELLO_VERIFY` and the cookies of
 * `MBEDTLS_SSL_COOKIE_C`) and the window that discards a record received twice (section
 * 4.1.2.6). */
#if defined(WZ_TLS_DTLS)
#define MBEDTLS_SSL_PROTO_DTLS
#define MBEDTLS_SSL_DTLS_HELLO_VERIFY
#define MBEDTLS_SSL_COOKIE_C
#define MBEDTLS_SSL_DTLS_ANTI_REPLAY
#endif

/* The host name a dial names goes into its hello (RFC 6066 section 3), as zenoh-pico's dial sends it
 * over the stock configuration, which defines this: without it the name is still checked against
 * the certificate and never sent, so a server that picks its certificate by name cannot. */
#define MBEDTLS_SSL_SERVER_NAME_INDICATION

#define MBEDTLS_X509_USE_C
#define MBEDTLS_X509_CRT_PARSE_C
#define MBEDTLS_X509_CREATE_C
#define MBEDTLS_X509_CRT_WRITE_C

/* RSA, for the host (`rsa` feature of the crate, which defines WZ_TLS_RSA; the crypto side is in
 * `wz_tls_crypto_config.h`). TLS 1.3 signs a handshake with an RSA key by RSA-PSS, and the TLS
 * layer offers `rsa_pss_rsae_sha256` in its signature algorithms, and takes it, only with this
 * defined: without it a peer whose certificate is RSA ends the handshake with "no suitable
 * signature algorithm" (measured against OpenSSL with the chain the zenoh-pico examples carry). */
#if defined(WZ_TLS_RSA)
#define MBEDTLS_X509_RSASSA_PSS_SUPPORT
#endif

/* The record buffers, decided in Round 3495. RECEIVE is the protocol's maximum, 2^14: a peer
 * that did not negotiate the record size limit (RFC 8449; rustls 0.23, which zenohd 1.10.1
 * links, does not implement it) may send a record that large.
 *
 * SEND is ours to bound, and it bounds this end's certificate chain: the library writes each
 * message of the handshake whole in this buffer, the Certificate message with every certificate of
 * the chain among them (`vendor/mbedtls/library/ssl_tls13_generic.c` @
 * `static int ssl_tls13_write_certificate_body(`). A chain that does not fit makes no session, so
 * `wz_tls_identity_from_pem` refuses it where it is read.
 *
 * On a host, whose authorities' chains are RSA (WZ_TLS_RSA), it is the longest message a record of
 * the protocol carries as this library writes one: the content and its type byte are padded to a
 * multiple of 16 (`MBEDTLS_SSL_CID_TLS1_3_PADDING_GRANULARITY`), so 16,384 bytes of content would go
 * out as 16,400, past the 2^14 + 1 a peer takes (RFC 8446 section 5.4). Elsewhere it is a
 * negotiated batch (1,024 on the fixed-memory profile) with its 2-byte length, or this end's own
 * handshake flight, whichever is larger.
 *
 * Each session holds one of each. While a record is encrypted the arena holds one more of SEND, the
 * copy PSA Crypto makes of the output it is given (`vendor/tf-psa-crypto/core/psa_crypto.c` @
 * `LOCAL_OUTPUT_ALLOC(ciphertext_external, ciphertext_size, ciphertext);`). */
#define MBEDTLS_SSL_IN_CONTENT_LEN  16384
#if defined(WZ_TLS_RSA)
#define MBEDTLS_SSL_OUT_CONTENT_LEN 16383
#else
#define MBEDTLS_SSL_OUT_CONTENT_LEN 1500
#endif

#endif /* WZ_TLS_MBEDTLS_CONFIG_H */
