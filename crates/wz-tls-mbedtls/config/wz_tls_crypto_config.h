/* SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * TF-PSA-Crypto's configuration for the secure channel of decision D9
 * (docs/session-lifecycle-intent.md), as the pinned source is built on the profiles that are not
 * Zephyr. It states the same choices the kit image states in Kconfig
 * (`deploy/zephyr-tls-fit/prj.conf`): P-256 keys in the PSA key store, ECDSA and ECDH over them,
 * the TLS 1.3 key schedule (HKDF over HMAC-SHA-256) and AES-128-GCM records, the operating
 * system's random generator, and every allocation from one static arena. Nothing else is built.
 */

#ifndef WZ_TLS_CRYPTO_CONFIG_H
#define WZ_TLS_CRYPTO_CONFIG_H

/* The algorithms and key types the channel uses. */
#define PSA_WANT_ALG_ECDH                       1
#define PSA_WANT_ALG_ECDSA                      1
#define PSA_WANT_ALG_GCM                        1
#define PSA_WANT_ALG_HKDF_EXTRACT               1
#define PSA_WANT_ALG_HKDF_EXPAND                1
#define PSA_WANT_ALG_HMAC                       1
#define PSA_WANT_ALG_SHA_256                    1
#define PSA_WANT_ECC_SECP_R1_256                1
#define PSA_WANT_KEY_TYPE_AES                   1
#define PSA_WANT_KEY_TYPE_DERIVE                1
#define PSA_WANT_KEY_TYPE_HMAC                  1
#define PSA_WANT_KEY_TYPE_ECC_PUBLIC_KEY        1
#define PSA_WANT_KEY_TYPE_ECC_KEY_PAIR_BASIC    1
#define PSA_WANT_KEY_TYPE_ECC_KEY_PAIR_IMPORT   1
#define PSA_WANT_KEY_TYPE_ECC_KEY_PAIR_EXPORT   1
#define PSA_WANT_KEY_TYPE_ECC_KEY_PAIR_GENERATE 1

/* RSA, for the host (`rsa` feature of the crate, which defines WZ_TLS_RSA): a certificate
 * authority's chain as the stock zenoh-pico examples and zenoh's own tests carry it is RSA-2048,
 * the authority's signature `sha256WithRSAEncryption` (PKCS#1 v1.5, read to verify a chain) and
 * the end's key `RSA PRIVATE KEY`; TLS 1.3 signs a handshake with an RSA key by RSA-PSS. The kit
 * image configures the channel by Kconfig and does not define this.
 *
 * The hashes and the curve of the certificates a host meets beside those, its own among them:
 * SHA-384 and SHA-512 under either kind of key, and P-384. An authority signs with them, and a peer
 * of rustls or of the platform's Mbed TLS takes them, so a library without one refuses a chain its
 * peers accept. No suite is added (`wz_tls_mbedtls_config.h`). */
#if defined(WZ_TLS_RSA)
#define PSA_WANT_ALG_SHA_384                    1
#define PSA_WANT_ALG_SHA_512                    1
#define PSA_WANT_ECC_SECP_R1_384                1
/* Both curves are the library's own code then, as they are in its default configuration
 * (MBEDTLS_PSA_P256M_DRIVER_ENABLED below), its reduction by each curve's prime with them: without
 * it every multiplication ends in a general division. */
#define MBEDTLS_ECP_NIST_OPTIM
#define PSA_WANT_KEY_TYPE_RSA_PUBLIC_KEY        1
#define PSA_WANT_KEY_TYPE_RSA_KEY_PAIR_BASIC    1
#define PSA_WANT_KEY_TYPE_RSA_KEY_PAIR_IMPORT   1
#define PSA_WANT_ALG_RSA_PKCS1V15_SIGN          1
#define PSA_WANT_ALG_RSA_PSS                    1
/* The TLS layer's RSA-PSS signature algorithms (`MBEDTLS_X509_RSASSA_PSS_SUPPORT`, in
 * `wz_tls_mbedtls_config.h`) are refused by Mbed TLS's configuration check without OAEP beside
 * them (`mbedtls_check_config.h`); the channel does not use it. */
#define PSA_WANT_ALG_RSA_OAEP                   1
#endif

/* The keys PSA Crypto holds take their slots from the arena as they are made, in slices of 16, 32,
 * 64 and on, each kept for later keys once taken: the library's own default (`MBEDTLS_PSA_KEY_STORE_DYNAMIC` in
 * `vendor/tf-psa-crypto/include/psa/crypto_config.h`), which zenoh-pico's TLS link runs on, as it
 * links the platform's Mbed TLS as built. An established TLS 1.3 session holds four keys and a
 * handshake in flight four more, so a fixed store would be a second bound on sessions beside the
 * arena, and static memory of every program whether it holds a key or not. Here the arena is the
 * one bound: what a program gives the channel is what its keys and sessions share, nothing of the
 * store is in the library's static memory, and a store the arena has no room to grow is the same
 * out-of-memory as any other allocation. The fixed count left is the cache of persistent and
 * built-in keys, one slice taken at the start; the channel holds neither (no
 * `MBEDTLS_PSA_CRYPTO_STORAGE_C`, no `MBEDTLS_PSA_CRYPTO_BUILTIN_KEYS`), so it is one slot. The kit
 * image configures its store by Kconfig and does not read this. */
#define MBEDTLS_PSA_KEY_STORE_DYNAMIC
#define MBEDTLS_PSA_KEY_SLOT_COUNT 1

/* QUIC's packet protection (`quic` feature of the crate, which defines WZ_TLS_QUIC): a header
 * mask is one AES block of the packet's sample (RFC 9001, 5.4.3), which PSA computes in ECB mode.
 * The keys, HKDF and AES-128-GCM are the channel's own above. */
#if defined(WZ_TLS_QUIC)
#define PSA_WANT_ALG_ECB_NO_PADDING             1
#endif

/* TLS 1.2's key schedule for a pre-shared key, which a session of a key on TLS 1.2 runs (a
 * datagram one, or a stream one that takes the legacy suite: WZ_TLS_TLS12_PSK, `wz_tls_mbedtls_config.h`):
 * the master secret derived from the key (RFC 4279, 2) and the keys of the records from the
 * master secret, each by TLS 1.2's PRF over HMAC-SHA-256 (RFC 5246, 5). A stream session of a key
 * is otherwise TLS 1.3, whose schedule is the HKDF above. */
#if defined(WZ_TLS_TLS12_PSK)
#define PSA_WANT_ALG_TLS12_PRF                  1
#define PSA_WANT_ALG_TLS12_PSK_TO_MS            1
#endif

/* PSA Crypto itself, its random bytes the operating system's generator's, read for each request
 * (`MBEDTLS_PSA_CRYPTO_EXTERNAL_RNG`, `mbedtls_psa_external_get_random` in `csrc/wz_tls.c`).
 * Every target this file is built for is a host that has one, as the library's own source refuses
 * any other (`vendor/tf-psa-crypto/platform/platform_util.c` @
 * `"The built-in entropy sources only work on Unix and Windows. "`). That generator is seeded and
 * reseeded by the kernel, so a DRBG of the library's in front of it would be a second generator
 * over the first, and a DRBG's state lives in the process, which a fork copies into the child,
 * where the kernel's does not: no DRBG and no entropy module are built. The generator is reached
 * through the library's own source of the platform's (`getrandom` on Linux, else its device); on
 * Windows, where that source calls `BCryptGenRandom` and so loads `bcrypt.dll`, through the
 * channel's (`mbedtls_platform_get_entropy` in `csrc/wz_tls.c`): the process's generator,
 * `ProcessPrng`, that the library's other randomness draws from with no layer between. An MCU
 * image configures its own generator by Kconfig, a DRBG over the entropy its TRNG's driver
 * injects (`RNG_SOURCE`, `src/lib.rs`). */
#define MBEDTLS_PSA_CRYPTO_C
#define MBEDTLS_PSA_CRYPTO_EXTERNAL_RNG
#if defined(_WIN32)
#define MBEDTLS_PSA_DRIVER_GET_ENTROPY
#else
#define MBEDTLS_PSA_BUILTIN_GET_ENTROPY
#endif

/* No copy of a caller's buffers. Without this, PSA works on a copy it takes from the arena of each
 * input and of the whole output, against a caller that writes them while a call runs: two copies
 * for each record, the one of the output as long as the send buffer whatever the record's length.
 * No caller here can: a buffer is a session's own record buffer, a local, or a slice the Rust side
 * lends for the call, and none is shared with another party. The one overlap of an input with an
 * output is a record sealed or opened in place, by the library itself (`vendor/mbedtls/library/ssl_msg.c` @
 * `status = psa_aead_encrypt(transform->psa_key_enc,`) and by the channel's QUIC, where the two
 * start at the same byte, which AES-GCM takes
 * (`vendor/tf-psa-crypto/drivers/builtin/src/gcm.c` @
 * `if (output > input && (size_t) (output - input) < input_length) {`). A cipher added here is
 * read for the same before it is built. */
#define MBEDTLS_PSA_ASSUME_EXCLUSIVE_BUFFERS

/* The key and certificate encodings the channel reads and writes. */
#define MBEDTLS_ASN1_PARSE_C
#define MBEDTLS_ASN1_WRITE_C
#define MBEDTLS_PK_C
#define MBEDTLS_PK_PARSE_C
#define MBEDTLS_PK_WRITE_C
/* A certificate authority's certificates and keys arrive as PEM (the form a peer's files and
 * the pico configuration hold them in); the generated identity never needs it. */
#define MBEDTLS_PEM_PARSE_C
#define MBEDTLS_BASE64_C

/* Every allocation comes from the arena the program hands `wz_tls_start`, carved by the allocator the
 * crate's Rust side lays at its start (`src/arena.rs`), which counts its peak, through the two
 * functions of `csrc/wz_tls.c` named here. Before the start they refuse, so no allocation can reach a
 * heap: the arena is the only memory the channel can be given. */
#define MBEDTLS_PLATFORM_C
#define MBEDTLS_PLATFORM_MEMORY
#define WZ_TLS_ARENA
#include <stddef.h>
void *wz_tls_calloc(size_t count, size_t size);
void wz_tls_free(void *ptr);
#define MBEDTLS_PLATFORM_CALLOC_MACRO wz_tls_calloc
#define MBEDTLS_PLATFORM_FREE_MACRO wz_tls_free

/* P-256 by the p256-m driver (vendor/tf-psa-crypto/drivers/p256-m), a constant-time
 * implementation of the one curve, in place of the library's general elliptic curve and big number
 * code, where P-256 is the one curve. Every ECC choice above is one the driver accelerates (key
 * generation, import and export, ECDSA and ECDH on secp256r1,
 * crypto_adjust_config_enable_builtins.h), so none of the built-in ECC is compiled; a choice the
 * driver does not take (deterministic ECDSA, a compressed point read) would build it again beside
 * the driver. A host has P-384 as well (WZ_TLS_RSA), and the library takes no driver of one curve
 * among several where it reads certificates (`vendor/tf-psa-crypto/core/tf_psa_crypto_check_config.h` @
 * `#error "Unsupported partial support for ECC curves acceleration, see docs/driver-only-builds.md"`),
 * so its curves are both the library's own code, over the big numbers its RSA has there already. */
#if !defined(WZ_TLS_RSA)
#define MBEDTLS_PSA_P256M_DRIVER_ENABLED
#endif

/* AES's round tables as constants of the image (read-only data, flash on a device) rather than
 * tables the first AES operation computes into zeroed static memory: the library's own trade
 * (`MBEDTLS_AES_ROM_TABLES` in `vendor/tf-psa-crypto/include/psa/crypto_config.h`), about 8 KiB
 * of RAM for the same bytes of flash and no table generation before the first record. The kit
 * states it in Kconfig (`CONFIG_MBEDTLS_AES_ROM_TABLES`). */
#define MBEDTLS_AES_ROM_TABLES

/* AES and GCM's multiplication by the processor's own instructions on a host that has them: AES-NI
 * and PCLMULQDQ on x86, the cryptographic extension on 64-bit Arm. The library asks the processor
 * as it runs and takes the tables where the answer is no. The tables are looked up by secrets, so
 * the time a lookup takes in the cache tells of the key and the data; the instructions take the same
 * time for every value, and are faster. The library's own default configuration has them
 * (`MBEDTLS_AESNI_C`, `MBEDTLS_AESCE_C`), which this file replaces whole, so they are named here;
 * `build.rs` refuses a library built for one of these processors without them. `MBEDTLS_HAVE_ASM`
 * is what GCC and Clang build AES-NI by on 64-bit x86, and what a comparison in constant time and
 * RSA's multiplication take on any of these.
 *
 * On Arm only where the library can ask: elsewhere it takes the extension as there
 * (`drivers/builtin/src/aesce.h`), which every processor of Apple's has and others may lack.
 *
 * `WZ_TLS_AES_TABLE_PATH` builds the tables alone, for the test that holds them to the standard's
 * answers on a processor that never takes them (`csrc/aes_paths.c`). */
#if defined(__x86_64__) || defined(_M_X64) || defined(__i386__) || defined(_M_IX86)
#define MBEDTLS_HAVE_ASM
#define MBEDTLS_AESNI_C
#elif defined(__aarch64__) && (defined(__linux__) || defined(__APPLE__))
#define MBEDTLS_HAVE_ASM
#define MBEDTLS_AESCE_C
#endif

/* One round table in four where the instructions are there: the other three are its rotations, so
 * the tables, kept for a processor without the instructions, cost 6 KiB less of read-only data and
 * a rotation a lookup. A target whose only AES is the tables keeps all four. */
#if defined(MBEDTLS_AESNI_C) || defined(MBEDTLS_AESCE_C)
#define MBEDTLS_AES_FEWER_TABLES
#endif

#if defined(WZ_TLS_AES_TABLE_PATH)
#undef MBEDTLS_AESNI_C
#undef MBEDTLS_AESCE_C
#endif

#endif /* WZ_TLS_CRYPTO_CONFIG_H */
