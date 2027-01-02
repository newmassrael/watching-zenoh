/* SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * The secure channel of decision D9 (docs/session-lifecycle-intent.md) over Mbed TLS, as the
 * few calls the Rust side of `wz-tls-mbedtls` makes. Every Mbed TLS structure stays on this side:
 * the Rust side holds pointers to objects this file allocates from the one static arena Mbed TLS
 * serves, so no structure's layout crosses the boundary and an object never moves once made.
 *
 * Errors are negative and are Mbed TLS's or PSA's own codes, passed through, or WZ_TLS_E_*.
 * Single-threaded by contract: the profile this serves runs one thread.
 */

#ifndef WZ_TLS_H
#define WZ_TLS_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/** The length of a zid derived from a key (decision D1). */
#define WZ_TLS_ZID_BYTES 16

/** A call that wants more bytes from the transport before it can go on. Negative, so a byte
 * count is never read as it, and outside every Mbed TLS and PSA code. */
#define WZ_TLS_WANT_READ (-0x10010)
/** A call that wants the transport to take bytes before it can go on. */
#define WZ_TLS_WANT_WRITE (-0x10011)

/** The transport failed; the Rust side holds its reason. */
#define WZ_TLS_E_TRANSPORT (-0x10001)
/** The peer completed the handshake without presenting a certificate. */
#define WZ_TLS_E_NO_PEER_CERT (-0x10002)
/** The library was already started, or not yet. */
#define WZ_TLS_E_STATE (-0x10003)
/** A chain session was asked for without the roots it verifies against, or a PEM held no
 * certificate or key. */
#define WZ_TLS_E_NO_TRUST (-0x10004)
/** A certificate chain is longer than one message of the handshake the library sends holds. */
#define WZ_TLS_E_CHAIN_TOO_LONG (-0x10005)

/** What the transport callbacks return besides a byte count. */
#define WZ_TLS_IO_WOULD_BLOCK (-1)
#define WZ_TLS_IO_FAILED (-2)

/**
 * The byte stream a session runs over. `send` takes up to `len` bytes and returns how many it
 * took, `recv` returns how many it read (0: the peer ended the stream); either returns
 * WZ_TLS_IO_WOULD_BLOCK or WZ_TLS_IO_FAILED instead.
 */
struct wz_tls_io {
	void *ctx;
	int (*send)(void *ctx, const unsigned char *buf, size_t len);
	int (*recv)(void *ctx, unsigned char *buf, size_t len);
};

/**
 * Serve every Mbed TLS allocation from `arena`, then start PSA Crypto. Once per program. In the
 * crate's own configuration (`WZ_TLS_ARENA`) `arena` is the head the crate's Rust side laid at the
 * arena's start (`src/arena.rs`) and `len` is not read; NULL: the platform serves the allocations.
 */
int wz_tls_start(unsigned char *arena, size_t len);

/** Whether `wz_tls_start` has started the library (`WZ_TLS_ARENA` only). */
int wz_tls_started(void);

/** The arena's peak use since the last reset, in bytes and blocks; -1 when not measured. */
int wz_tls_arena_peak(size_t *bytes, size_t *blocks);

/** Reset the arena's peak to its current use. */
void wz_tls_arena_peak_reset(void);

/**
 * The PSA key store as the linked library walks it now: in `slots` the slots it holds, empty or
 * not (a fixed store's, or every slice a store that grows took), in `keys` the keys in them.
 */
void wz_tls_key_store(size_t *slots, size_t *keys);

/** The longest object identifier of an algorithm `wz_tls_unread` holds. */
#define WZ_TLS_OID_MAX 16

/** A certificate refused for an algorithm this library is built without. */
struct wz_tls_unread {
	/** Which certificate, 1 for the first, or 0: none was refused for that. */
	unsigned certificate;
	/** Whether it is the certificate's own key's, or 0: its signature's. */
	int of_key;
	/** The algorithm's object identifier, DER without its tag and length, or the curve's for a
	 * key on one; `oid_len` is 0 for one longer than the place. */
	unsigned char oid[WZ_TLS_OID_MAX];
	size_t oid_len;
};

/**
 * Which certificate of `pem` (its NUL counted in `len`) this library reads no algorithm of, the
 * first, for a chain or roots it refused. `WZ_TLS_ARENA` only, as is `wz_tls_session_refused`.
 */
void wz_tls_pem_unread(const unsigned char *pem, size_t len, struct wz_tls_unread *out);

struct wz_tls_identity;

/**
 * A new identity: a P-256 key generated in the PSA key store, a certificate self-signed over it
 * whose subject and issuer are `subject` (an X.509 name, "CN=..."), and the zid the key names.
 */
int wz_tls_identity_generate(struct wz_tls_identity **out, const char *subject);

/**
 * An identity made to be provisioned to the device that makes it: a P-256 key and a certificate
 * self-signed over it whose subject and issuer are `subject`, written out once, the certificate as
 * DER into `cert` and the key as SEC1 DER into `key` (what `wz_tls_identity_from_pem` reads back
 * once armoured as PEM). The key is generated in the PSA key store and destroyed there before this
 * returns: the caller's buffer holds the only copy, and the caller wipes it. On a failure `key` is
 * wiped and neither length is set.
 */
int wz_tls_identity_make_der(const char *subject, unsigned char *cert, size_t cert_cap,
			     size_t *cert_len, unsigned char *key, size_t key_cap, size_t *key_len);

/** The identity's zid. */
void wz_tls_identity_zid(const struct wz_tls_identity *id, uint8_t zid[WZ_TLS_ZID_BYTES]);

/** The identity's certificate, DER, valid for as long as the identity. */
void wz_tls_identity_cert(const struct wz_tls_identity *id, const uint8_t **der, size_t *len);

/**
 * An identity a certificate authority made: the certificate chain `chain` (PEM, the end's own
 * certificate first, then its intermediates) and the private key `key` (PEM, PKCS#8 or SEC1),
 * which must be the end's own. Both are NUL-terminated and the lengths count the NUL, as Mbed TLS
 * reads PEM. The zid is the one the end's key names, as for a generated identity. The key lives in
 * the PSA key store until the identity is freed. A chain no session could present, as its
 * Certificate message is longer than the library sends, is WZ_TLS_E_CHAIN_TOO_LONG.
 */
int wz_tls_identity_from_pem(struct wz_tls_identity **out, const unsigned char *chain,
			     size_t chain_len, const unsigned char *key, size_t key_len);

/** Destroy the key and free the identity. No session may still use it. */
void wz_tls_identity_free(struct wz_tls_identity *id);

struct wz_tls_trust;

/**
 * The roots a chain session verifies a peer's certificate against: `roots` (PEM, one or more
 * certificates, NUL-terminated, the length counting the NUL). With `check_dates` the validity
 * dates of every certificate in the chain are held to `now` (seconds since the Unix epoch); a
 * device that has no clock passes 0 and no date is a verdict, as the library is built without
 * one. The roots outlive no session: free the trust only after the sessions that use it.
 */
int wz_tls_trust_from_pem(struct wz_tls_trust **out, const unsigned char *roots, size_t len,
			  int check_dates, int64_t now);

/** Free the trust. No session may still use it. */
void wz_tls_trust_free(struct wz_tls_trust *trust);

/**
 * Move the time the trust holds every certificate of a chain to, as `wz_tls_trust_from_pem` states
 * it. A program that lives long and dials again states the time of each dial, so a certificate
 * that expired while it ran is refused at the next handshake and not accepted for as long as the
 * program lives. Not for a session in its handshake: the caller keeps the library's calls apart.
 */
void wz_tls_trust_set_now(struct wz_tls_trust *trust, int check_dates, int64_t now);

/** The two ends of a handshake. */
#define WZ_TLS_CLIENT 0
#define WZ_TLS_SERVER 1

struct wz_tls_session;

/** What a client knows its server by (`WZ_TLS_BY_CHAIN`); copied by the open. */
struct wz_tls_server_name {
	/** A host name, NUL-terminated: sent as the server's name and matched against the
	 * certificate's names. NULL for a server known by its address. */
	const char *host;
	/** The address dialled, 4 or 16 bytes in network order, read when `host` is NULL: matched
	 * against the certificate's IP addresses and never sent, as no address is a server name. */
	const unsigned char *address;
	size_t address_len;
	/** Whether the certificate must cover the name or the address; 0 forgives that mismatch
	 * alone, the chain still verified against the roots. */
	int check;
};

#if defined(WZ_TLS_PSK)
/** A pre-shared key and the identity a client names it by, `key_len` and `identity_len` bytes. */
struct wz_tls_opening;

struct wz_tls_psk {
	const unsigned char *key;
	size_t key_len;
	const unsigned char *identity;
	size_t identity_len;
#if defined(WZ_TLS_PSK_LEGACY)
	/** Of a stream session: whether it takes TLS 1.2 and TLS_PSK_WITH_AES_128_GCM_SHA256
	 * (RFC 4279, RFC 5487) with a peer that speaks no TLS 1.3. Two ends that speak TLS 1.3 run
	 * it whatever either states here (RFC 8446 section 4.1.3). 0 runs TLS 1.3 alone. */
	int tls12;
#endif
	/** What configures a session of this key, `wz_tls_conf_psk`, stated by what makes the key:
	 * a program that makes no key refers to none of it. */
	int (*configure)(struct wz_tls_session *s, const struct wz_tls_opening *how, int endpoint);
};

/** The configuration of a session that proves the key `how` names (`struct wz_tls_psk`). */
int wz_tls_conf_psk(struct wz_tls_session *s, const struct wz_tls_opening *how, int endpoint);
#endif

#if defined(WZ_TLS_DTLS)
/**
 * The largest datagram a DTLS session sends (RFC 6347 section 4.1.1.1): every record and every
 * fragment of a handshake flight fits one datagram of this many bytes, UDP's and IP's headers
 * aside. A record of application data carries at most this less its own expansion
 * (`wz_tls_dtls_payload_max`).
 */
#define WZ_TLS_DTLS_DATAGRAM_MAX 1024

/** The longest transport address a DTLS server binds its cookies to: an IPv6 address and a port
 * are 18 bytes. */
#define WZ_TLS_DTLS_PEER_MAX 32

/** The clock a DTLS session times its retransmissions by: milliseconds of a monotonic clock,
 * read with the context the session's io holds when a call reaches it. */
typedef uint64_t (*wz_tls_now_ms)(void *ctx);

struct wz_tls_cookies;

/**
 * The key a DTLS server's cookies (RFC 6347 section 4.2.1) are made and checked with: one for a
 * listener and every session it accepts, a fresh random key in the PSA key store. A session
 * keeps the key's id, not the cookies: one that outlives them fails every cookie, which the key
 * store refuses to make or check with a destroyed key.
 */
int wz_tls_cookies_new(struct wz_tls_cookies **out);

/** Destroy the key and free the cookies. */
void wz_tls_cookies_free(struct wz_tls_cookies *cookies);

/** What a DTLS server binds the cookies it requires to: the listener's key, and the client's
 * transport address, `peer_len` bytes (1 to WZ_TLS_DTLS_PEER_MAX). */
struct wz_tls_dtls_server {
	const struct wz_tls_cookies *cookies;
	const unsigned char *peer;
	size_t peer_len;
};

/** Milliseconds until the session's retransmission timer runs out (its final delay, after which
 * the next handshake call sends the flight again), 0 when it has, or -1 when no timer runs: the longest the caller may wait for a datagram before it asks the handshake
 * again. Read with the context of the session's last call. */
int64_t wz_tls_dtls_timer_ms(const struct wz_tls_session *s);

/** How many HelloVerifyRequests a server session has sent. */
unsigned wz_tls_dtls_cookie_requests(const struct wz_tls_session *s);

/** The most bytes of application data one record of the session carries, once the handshake is
 * done: a write of more is refused whole, as a datagram is sent whole or not at all. */
int wz_tls_dtls_payload_max(const struct wz_tls_session *s);
#endif

/** How a session answers "who is the peer". */
/** The zid of the key the peer proves with its certificate, which the caller reads once the
 * handshake is done; no chain is the verdict. Each end presents `own` (required). */
#define WZ_TLS_BY_ZID 0
/** A certificate chain that verifies against `trust`, as a TLS client verifies a server and a
 * server verifies a client under mutual TLS. A client verifies the server's chain against
 * `trust` (required) and presents `own` only if it has one (mutual TLS); it knows the server by
 * `name` (see `struct wz_tls_server_name`), and by none when that is NULL, sending no name and
 * checking none. An address of neither 4 nor 16 bytes is MBEDTLS_ERR_SSL_BAD_INPUT_DATA. A
 * server presents `own` (required) and, when `trust` is not NULL, requires the client's chain
 * to verify against it; with NULL it asks for none. */
#define WZ_TLS_BY_CHAIN 1
/** One pre-shared key both ends prove, `psk`, and no certificate: over a stream TLS 1.3's
 * external key (RFC 8446 section 2.2) with the ephemeral exchange beside it, its one mode
 * (`psk_dhe_ke`), on the suite TLS_AES_128_GCM_SHA256, or, where the key asks for it (`tls12`)
 * and the peer speaks no TLS 1.3, TLS 1.2 and the suite of a datagram session; over datagrams
 * DTLS 1.2 and the suite TLS_PSK_WITH_AES_128_GCM_SHA256 (RFC 4279, RFC 5487), as the library
 * carries no DTLS 1.3. The key and the identity a
 * client sends for it and a server requires are copied by the open; a key or an identity of no
 * bytes is WZ_TLS_E_NO_TRUST, a key longer than the library holds
 * MBEDTLS_ERR_SSL_BAD_INPUT_DATA. A peer that proves another key, or names another identity,
 * fails the handshake. A build without WZ_TLS_PSK refuses it with
 * MBEDTLS_ERR_SSL_BAD_INPUT_DATA. */
#define WZ_TLS_BY_PSK 2

/** What a session runs over. */
/** A byte stream (`struct wz_tls_io`). */
#define WZ_TLS_STREAM 0
/**
 * Datagrams, by a pre-shared key alone: each `io.send` takes one whole datagram of at most
 * WZ_TLS_DTLS_DATAGRAM_MAX bytes and each `io.recv` returns one whole datagram; `now_ms`
 * (required) times the retransmission of a flight the peer did not answer. A server requires a
 * cookie of every client hello: it answers a hello without a valid one with a
 * HelloVerifyRequest and nothing more, and `wz_tls_session_handshake` then reads the next hello,
 * so a hello from a forged address takes nothing but that answer. `server` (required for a
 * server) names the listener's cookies and the client's transport address; a client reads none.
 * A build without WZ_TLS_DTLS refuses it with MBEDTLS_ERR_SSL_BAD_INPUT_DATA.
 */
#define WZ_TLS_DATAGRAMS 1

/** What a session is opened as: its role, what it runs over, how it answers who the peer is, and
 * what that answer reads; a field the answer does not read is not read. `own` and `trust` must
 * outlive the session, and so must a datagram server's cookies. */
struct wz_tls_opening {
	int role;
	int transport;
	int answer;
	const struct wz_tls_identity *own;
	const struct wz_tls_trust *trust;
	const struct wz_tls_server_name *name;
#if defined(WZ_TLS_PSK)
	const struct wz_tls_psk *psk;
#endif
#if defined(WZ_TLS_DTLS)
	const struct wz_tls_dtls_server *server;
	wz_tls_now_ms now_ms;
#endif
};

/**
 * A session opened as `how` states, over `io` (copied: the session keeps its own). A role,
 * a transport or an answer this build does not make is MBEDTLS_ERR_SSL_BAD_INPUT_DATA, an answer
 * missing what it reads WZ_TLS_E_NO_TRUST.
 */
int wz_tls_session_open(struct wz_tls_session **out, const struct wz_tls_opening *how,
			const struct wz_tls_io *io);

/** Point the session at `io`'s context for the calls that follow. */
void wz_tls_session_set_io_ctx(struct wz_tls_session *s, void *ctx);

/** Advance the handshake: 0 when done, WZ_TLS_WANT_READ/WRITE to call again, or an error. */
int wz_tls_session_handshake(struct wz_tls_session *s);

/** What a session whose handshake failed was reading, for a log to say why. */
struct wz_tls_refused {
	/** The fatal alert the peer ended the handshake by, or -1. */
	int alert;
	/** The type of the handshake message read last (RFC 8446 section 4), or -1. */
	int message;
	/** What the peer's chain was refused for (`MBEDTLS_X509_BADCERT_*`), once it was verified. */
	uint32_t verdict;
	/** The first of the peer's certificates this library reads no algorithm of, where that
	 * message was its Certificate. */
	struct wz_tls_unread unread;
};

/** Say in `out` what `s`, whose handshake just failed, was reading. */
void wz_tls_session_refused(const struct wz_tls_session *s, struct wz_tls_refused *out);

/** The zid of the key the peer's certificate carries, once the handshake is done. */
int wz_tls_session_peer_zid(const struct wz_tls_session *s, uint8_t zid[WZ_TLS_ZID_BYTES]);

/**
 * The DER of the end certificate the peer presented, which the session keeps for its life: its
 * bytes at `*der`, `*len` of them, or WZ_TLS_E_NO_PEER_CERT for a peer that presented none.
 */
int wz_tls_session_peer_end(const struct wz_tls_session *s, const unsigned char **der, size_t *len);

/** The negotiated cipher suite's name, or NULL before the handshake is done. */
const char *wz_tls_session_suite(const struct wz_tls_session *s);

/** Protect and send up to `len` bytes: how many were taken, WZ_TLS_WANT_WRITE, or an error. */
int wz_tls_session_write(struct wz_tls_session *s, const unsigned char *buf, size_t len);

/**
 * Read up to `len` bytes of application data: how many, 0 when the peer ended the session
 * (close_notify or the end of the stream), WZ_TLS_WANT_READ, or an error.
 */
int wz_tls_session_read(struct wz_tls_session *s, unsigned char *buf, size_t len);

/** Whether bytes are held inside the session that a read would return without the transport. */
int wz_tls_session_pending(const struct wz_tls_session *s);

/** Tell the peer the session ends (close_notify); best effort. */
void wz_tls_session_close_notify(struct wz_tls_session *s);

/** Free the session. */
void wz_tls_session_free(struct wz_tls_session *s);

/** Whether `signature` (r then s, 32 bytes each) is an ES256 signature of `message` by the P-256
 * key `point` (65 bytes, uncompressed): 1 if it verifies, 0 if it does not or the point is not on
 * the curve, a negative error when the library could not judge (not started, no key slot free). The
 * key is imported for the call and destroyed before it returns. A sealed lifecycle command's
 * verification (docs/command-seal.md). */
int wz_tls_es256_verify(const uint8_t *point, const uint8_t *message, size_t len,
			const uint8_t *signature);

/** Fill `out` with `len` bytes of the library's random generator: 0, or a negative error (not
 * started). */
int wz_tls_random(uint8_t *out, size_t len);

/** SHA-256 over `head` then `tail` into `out`, by the library's built-in compression: 0, or the
 * library's negative error. Keeps no state and allocates nothing, so it needs neither the
 * library's start nor its lock. Defined by `wz_tls_sha256.c`, which the pinned build compiles. */
int wz_tls_sha256_two(const uint8_t *head, size_t head_len, const uint8_t *tail, size_t tail_len,
		      uint8_t out[32]);

/** The uncompressed point (65 bytes: 0x04, x, y) of the identity's key: 0, or a negative error
 * (not started, or MBEDTLS_ERR_PK_TYPE_MISMATCH for a key that is not P-256). The key a node seals
 * its replies to sealed lifecycle commands with (docs/command-seal.md, decision D21), so its zid
 * is the zid the identity proves on a link. */
int wz_tls_identity_es256_point(const struct wz_tls_identity *id, uint8_t point[65]);

/** The ES256 signature (r then s, 32 bytes each) of `message` by the identity's key, through
 * PSA's message signature with ECDSA over SHA-256: 0, or a negative error (not started, a key
 * that is not P-256, no key slot free). A generated identity signs with its own PSA key; a parsed
 * one with a volatile copy of its key, made for the call and destroyed before it returns. */
int wz_tls_identity_es256_sign(const struct wz_tls_identity *id, const uint8_t *message, size_t len,
			       uint8_t signature[64]);

#if defined(WZ_TLS_QUIC)
/* QUIC's packet protection (RFC 9001, 5) with TLS_AES_128_GCM_SHA256, over PSA Crypto: what a
 * connection of fixed memory asks of its crypto library. Each call returns 0, or a negative error
 * (not started, a key slot or arena memory short, a length the call does not carry); the opening
 * returns 1 for a payload its tag verifies and 0 for one it does not. A key is named by the PSA
 * key id it was imported under and held until wz_tls_quic_key_destroy. */

/** HKDF-Extract with SHA-256 (RFC 5869, 2.2) into the 32 bytes of `secret`. */
int wz_tls_quic_extract(const uint8_t *salt, size_t salt_len, const uint8_t *input,
			size_t input_len, uint8_t secret[32]);

/** HKDF-Expand with SHA-256 (RFC 5869, 2.3) of the 32-byte `secret` into `out_len` bytes, at
 * most 255 hashes. */
int wz_tls_quic_expand(const uint8_t secret[32], const uint8_t *info, size_t info_len, uint8_t *out,
		       size_t out_len);

/** Imports a 16-byte AES-128-GCM key that seals and opens; its id in `id`. */
int wz_tls_quic_packet_key(const uint8_t key[16], uint32_t *id);

/** Imports a 16-byte AES-128 key that makes header masks; its id in `id`. */
int wz_tls_quic_header_key(const uint8_t key[16], uint32_t *id);

/** Gives the key `id` back to the key store. */
void wz_tls_quic_key_destroy(uint32_t id);

/** Seals in place: `payload` is the plaintext with the tag's 16 bytes behind it, and holds the
 * ciphertext and its tag afterwards; `header` is authenticated with it. */
int wz_tls_quic_seal(uint32_t id, const uint8_t nonce[12], const uint8_t *header, size_t header_len,
		     uint8_t *payload, size_t payload_len);

/** Opens in place: `payload` is the ciphertext with its tag, 16 bytes or more, and holds the
 * plaintext in all but its last 16 bytes when the tag verifies (1). */
int wz_tls_quic_open(uint32_t id, const uint8_t nonce[12], const uint8_t *header, size_t header_len,
		     uint8_t *payload, size_t payload_len);

/** The 5 bytes of a header mask: the first bytes of `sample` encrypted as one AES block. */
int wz_tls_quic_header_mask(uint32_t id, const uint8_t sample[16], uint8_t mask[5]);
#endif

#ifdef __cplusplus
}
#endif

#endif /* WZ_TLS_H */
