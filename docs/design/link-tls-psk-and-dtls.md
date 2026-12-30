# Pre-shared keys on `tls/` and a `dtls/` link

Status: reference, 2026-12-18.

Two link extensions of wz past its presets, each a switch that is off by default
(`deploy/wz-config.toml`): a `tls/` endpoint whose two ends prove one pre-shared key in place of
certificates (`link-tls-psk`, TLS 1.3's external key, RFC 8446), and a datagram link sealed by
DTLS 1.2 (`link-dtls`, RFC 6347). Neither changes a byte of a default build: every line of each
is behind its feature, in the Rust and in the Mbed TLS configuration (`WZ_TLS_PSK`,
`WZ_TLS_DTLS`).

Upstream check (2026-12-16): `rg -i '\bpsk\b|psk_identity|dtls'` over zenoh 1.10.2's `io/` and
`commons/`, and over zenoh-pico's `src/` and `include/` at the submodule pin, finds no key,
scheme or link of either (only base64 test data and `mbedtls` substrings): neither preset has
them, so they are wz's own and carry no parity cell.

## 1. `link-tls-psk`

### 1.1 The keys

A `tls/` endpoint states the key on its own locator, after `#`, beside the link's other keys:

| key | value | bounds |
| --- | --- | --- |
| `psk` | the key as hex, either case, two digits a byte | 16 to 32 bytes (32 to 64 digits) |
| `psk_identity` | the name a dial sends and a listener requires | 1 to 128 bytes |
| `min_tls_version` | the least version of TLS the link takes | `1.3`, as with none stated, or `1.2` (1.4) |

They are read from the endpoint alone, never from the session's config, and they are the whole
of that link's material: the session's roots, chains, keys and name check are not laid under them.
The 32-byte bound is the library's (`MBEDTLS_PSK_MAX_LEN` in a build whose hashes are SHA-256
alone); 16 bytes is the least a key of 128 bits holds. The identity's 128 bytes is the buffer the
channel keeps it in (`wz-tls-mbedtls`'s `PSK_IDENTITY_MAX`); the material's bounds
(`wz-platform`'s `TlsPsk`) are held equal to the channel's by a test.

### 1.2 What is refused

Each of these refuses the open with the config's invalid-value code
(`_Z_ERR_CONFIG_INVALID_VALUE`, -89), as a value no link can be made of:

- one of the two keys without the other;
- a key that is not hex, of an odd count of digits, or of fewer than 16 or more than 32 bytes;
- an identity of no bytes or of more than 128;
- either key beside `enable_mtls` read as yes on the same locator;
- either key beside any of the ten certificate and private key keys on the same locator
  (`root_ca_certificate`, `listen_certificate`, `listen_private_key`, `connect_certificate`,
  `connect_private_key`, each as a path and as `_base64`);
- `min_tls_version` of any other value, without a key, on a `dtls/` link, or of `1.2` in a build
  without `link-tls-psk-legacy-suite`: a link that ran on TLS 1.3 alone in its place would be
  found out by the peer it cannot meet.

`verify_name_on_connect` is no conflict: with no certificate there is no name to check, and it
is unread. The session's own `enable_mtls` is not the endpoint's. Without the feature the two keys
are keys the link does not know, which end the locator's reading as an unknown key always does.

### 1.3 The session

A link of a key is TLS 1.3 with its external pre-shared key (RFC 8446 section 2.2) and the
ephemeral exchange beside it (`psk_dhe_ke`, section 4.2.9) as its one mode, on the suite the
certificate sessions take, TLS_AES_128_GCM_SHA256; no certificate is asked for, sent or
verified. The ephemeral exchange is what keeps a session recorded today closed after its key
leaks (forward secrecy), so the key alone (`psk_ke`) is neither offered nor taken: a listener
refuses a hello of it before reading its binder, and a session of a key never falls back to a
certificate's. No TLS 1.2 is built for this link but by `link-tls-psk-legacy-suite` (1.4): a build
of keys without that and `link-dtls` carries none of it, and that is held by reading the library's
symbols. A peer of another key fails the handshake at its binder (section 4.2.11). A client naming
an identity the listener does not know fails it there too, with the same alert, `decrypt_error`:
the listener goes on under a key it draws on the spot, so its answer does not tell a stranger which
names it knows (section 6.2). On TLS 1.2 (1.4) and over `dtls/` such a client goes on to its
Finished as one of another key does (RFC 4279 section 2), where a `tls/` link ends and a `dtls/`
port says nothing. The listener draws a key for a name it knows too, so either costs it the same
work. The stream offers no credential zid, so the session takes the zid the peer states, as a
chain-verified link does: the key is the proof.

### 1.4 A peer that speaks no TLS 1.3

With `link-tls-psk-legacy-suite` an endpoint may state `min_tls_version=1.2`. Its link offers and
takes TLS 1.3 as above and, beside it, TLS 1.2 with RFC 4279's exchange of the key and the suite
TLS_PSK_WITH_AES_128_GCM_SHA256 (RFC 5487). The statement is the link's own, so one library, and
one session of it, holds links of either kind; a key two of them share is made once, and the
version is each link's policy's (`wz-tls-mbedtls`'s `PskVersions`).

It lowers no link both of whose ends speak TLS 1.3. A listener takes the highest version a hello
offers; one that answers on TLS 1.2 says in its random that it speaks TLS 1.3 (RFC 8446 section
4.1.3), at which a dial that offered it ends the handshake, so nobody between two such ends brings
them down to TLS 1.2 by changing a hello. A link met on TLS 1.2 has no forward secrecy.

Such an endpoint uses its key with both versions. RFC 8446 (Appendix E.7) asks that a key used
with TLS 1.2 be used with one hash alone in TLS 1.3, which holds here (SHA-256), knows of no way in
which the two versions' uses of a key produce related output, calls the analysis of it limited, and
names not reusing a key between them as what ensures safety. RFC 9257 has no rule of it; its
section 6 holds a key to two nodes, one client and one server. So the rule is the operator's, and
`zext/links.h` states it: an endpoint of `min_tls_version=1.2` has a key no other endpoint has.
Offering TLS 1.2 alone there would keep a key to one version and take forward secrecy from two ends
that both speak TLS 1.3, on every link, against a doubt nobody has shown a use of.

## 2. `link-dtls`

The scheme `dtls/`: the `udp/` datagram link's body with a DTLS 1.2 record layer between the
datagrams and the session, unreliable, a link MTU of 1024, and the listener's cookie exchange
(HelloVerifyRequest, RFC 6347, 4.2.1) always on. It is built only where the library has DTLS and
its cookie exchange (`MBEDTLS_SSL_PROTO_DTLS`, `MBEDTLS_SSL_DTLS_HELLO_VERIFY`, and the HMAC the
cookies are made with), on any target (`docs/design/dtls-one-engine.md` section 4).

### 2.1 Its ground

No upstream link is DTLS, so the link stands on the protocol itself: a link over a standard
protocol, in a use the protocol is made for. DTLS (RFC 6347 for version 1.2, RFC 9147 for 1.3,
which obsoletes it) is TLS's security for any application protocol that runs over datagrams, and
a session's batches are such a protocol: the `udp/` link already carries them one per datagram.
`dtls/` carries the same batches, each in a record of its own, and adds no message, field or
rule to the session's protocol; its peer is any end of the standard protocol that holds the key.

The version is 1.2 because the library carries no DTLS 1.3: a configuration of 1.3 alone over
datagrams is refused (`vendor/mbedtls/library/ssl_tls.c` @ `"DTLS 1.3 is not yet supported."`).
That limit is the one reason a `dtls/` link asks for TLS 1.2: its key exchange of a key (RFC 4279),
its suite TLS_PSK_WITH_AES_128_GCM_SHA256 (RFC 5487), the extended master secret (RFC 7627) and its
PRF are built with `link-dtls` (`WZ_TLS_DTLS`) for its sessions, and with
`link-tls-psk-legacy-suite` for the `tls/` links that state it (1.4); no other session of a stream
is offered or takes 1.2. A library that carries 1.3 moves the link to it with no change to the
scheme or its keys.

### 2.2 The keys and what is refused

A `dtls/` endpoint states its key as a `tls/` endpoint of a key does (`psk`, `psk_identity`, 1.1),
read from the endpoint alone, and the open is refused as in 1.2 for the same values. A `dtls/`
link has no certificate to be made of, so an endpoint that states neither key, or a certificate
key in place of one, is refused too. The engine is handed the endpoint without these keys, under
`dtls/` where it was written `tls/` with `transport=dtls`, so its link reads the rest as any other
link does: its batch and the waits between its tries.

### 2.3 The dial and the listen

A dial binds a UDP socket on an address of the peer's family and steps the handshake without
waiting, as each of the session's turns asks it again, until it is done or the session's bound on a
handshake has passed; its link is then one of the stack's own datagram links.

A listen binds one UDP socket at its address, the port, which holds a session of each peer it
hears, at most 32 at once. A client hello without the cookie the port made for its address is
answered with a cookie request and holds nothing; one with it begins a handshake, and a peer that
restarts on its address replaces its own session once that handshake is done (RFC 6347 section
4.2.8), its open session carrying datagrams until then. With an open session in every place one
handshake at a time waits beside them, and once done it takes the place of the session heard from
longest ago. The port hands each record up opened, from the address it came from, so the
stack tells its peers apart as it tells a `udp/` port's apart: a `dtls/` listen is a datagram port,
counted and lent the port's slots as a `udp/` one is, and a build of `link-dtls` carries the udp
listener (`udp-listen`).

A socket and a port each hold their datagram buffer, their key and their peers' sessions on the
heap, so the place every link of a stack is held in stays as long as it is without them.
