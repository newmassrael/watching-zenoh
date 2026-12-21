# A QUIC link of fixed memory for the slot profile

Status: design, 2026-12-17.

An image of the slot profile, and an MCU image, carry no `quic/` link today
(`docs/design/tokio-engine-exit.md`, 3.8, the debt "`quic/` on an image"):
`quic_link` is built without `session-slot` alone
(`crates/wz-runtime-coop/src/lib.rs:219`), the `quic` feature takes `alloc`
(`crates/wz-runtime-coop/Cargo.toml:308`), and the only connections in the tree are
quinn-proto's over `std` (`crates/wz-link-quic/Cargo.toml:16`).

This note is the design of the link that pays it: a QUIC connection and its TLS 1.3 handshake
written in wz, with no allocator, over the primitives of the crypto library the image already
links. It is a design and holds no measurement: every byte count below is reckoned from field
sizes and stated capacities, and the stage that makes each structure pins its size in the build.
Upstream paths are relative to the zenoh checkout at the pinned version; `a @ b` cites the
line of `a` that holds `b`. RFC numbers are the IETF's.

## 0. Why written here, and not carried or left out

- **Not left out.** zenoh-pico has no QUIC link (its link configurations are Bluetooth, raw
  Ethernet, serial, TCP, TLS, UDP and WebSocket), so there is no parity cell to hold. That is
  not a reason to keep the link off an image: an upstream is a preset of wz, and the framework
  carries what a deployment needs. A node that reaches a router over a lossy or roaming
  datagram path wants a secured, ordered link that does not stall every priority behind one
  lost segment, and that is this link.
- **Not quinn-proto on a fixed arena.** quinn-proto keeps its streams, its sent packets and its
  reassembly in collections that grow. Over a fixed arena a growth past the arena is an
  allocation failure, and Rust's answer to one is to abort: on an image that is a correctness
  defect, not a refusal. A bound that holds must be in the types, which is what a table of
  fixed rows is.
- **Not the TLS layer of Mbed TLS.** The pinned library (4.1.0, TF-PSA-Crypto 1.1.0, the
  revision `wz-tls-mbedtls` builds) runs TLS 1.3 over records. QUIC carries the handshake
  with no record layer, in CRYPTO frames at three encryption levels, and takes the traffic
  secrets of each level from the handshake (RFC 9001, 4). The library's TLS interface hands a
  caller neither, so the handshake is written over the library's primitives, and the TLS layer
  is not linked for this link.

## 1. The subset

### 1.1 What zenoh's `quic/` link asks of a connection (1.10.2)

- **TLS 1.3 alone, the provider's defaults.** The listener is built for TLS 1.3
  (`io/zenoh-link-commons/src/quic/utils.rs` @
  `ServerConfig::builder_with_protocol_versions(&[&TLS13])`) over rustls's ring provider
  (`io/zenoh-link-commons/src/quic/utils.rs` @ `rustls::crypto::ring::default_provider()`),
  whose suites include TLS_AES_128_GCM_SHA256 and whose groups include secp256r1.
- **An application protocol by ALPN, always.** The offer is computed from the locator's
  `multistream` and `mixed_rel` keys
  (`io/zenoh-link-commons/src/quic/unicast.rs` @ `fn compute_alpn_protocols(`). The
  defaults are `multistream=auto`
  (`io/zenoh-link-commons/src/quic/unicast.rs` @
  `match metadata.get(Metadata::MULTISTREAM).unwrap_or("auto") {`) and `mixed_rel=0`
  (`io/zenoh-link-commons/src/quic/unicast.rs` @
  `match metadata.get(Metadata::MIXED_RELIABILITY).unwrap_or("0") {`), so a stock end
  offers `zenoh-ms`, `zenoh` and `hq-29`, in that order. A rustls listener takes the
  first protocol of its own list that the dialer offered, so an end that offers `zenoh` and
  `hq-29` alone agrees on `zenoh` with a stock end in either role
  (`io/zenoh-link-commons/src/quic/utils.rs` @
  `pub const PROTOCOL_SINGLE_STREAM: &[u8] = b"zenoh";`).
- **One bidirectional stream.** The dialer opens it and the listener accepts it
  (`io/zenoh-link-commons/src/quic/unicast.rs` @ `connection.open_bi().await`), each end
  lets its peer open one (`io/zenoh-link-commons/src/quic/unicast.rs` @
  `quic_transport_conf.max_concurrent_bidi_streams(1u8.into());`), and under `zenoh` and
  `hq-29` it carries every priority. It is stream 0, and it never ends while the link
  lives: the link closes the connection, with code 0
  (`io/zenoh-link-commons/src/quic/unicast.rs` @
  `self.conn.close(quinn::VarInt::from_u32(0), &[0]);`).
- **A stream per priority, only when agreed.** Under `zenoh-ms` each end opens seven
  unidirectional streams, in priority order
  (`io/zenoh-link-commons/src/quic/unicast.rs` @
  `_ => (Priority::NUM as u8 - 1).into(),`).
- **Datagrams, only when agreed.** Under `zenoh-mr` the best-effort batches leave on QUIC
  datagrams (RFC 9221); a link of `rel=0` opens no stream and offers `hq-29` alone
  (`io/zenoh-link-commons/src/quic/unicast.rs` @ `// No streams: QUIC DATAGRAM`).
- **No bound of the link's own on a batch.** The streamed link's MTU is the largest batch
  (`io/zenoh-links/zenoh-link-quic/src/lib.rs` @
  `const QUIC_MAX_MTU: BatchSize = BatchSize::MAX;`); a batch crosses behind its length, as over
  any stream.
- **quinn's defaults for the rest.** The dialer's transport is quinn's own but for the stream
  counts, the MTU keys and segmentation offload
  (`io/zenoh-link-commons/src/quic/unicast.rs` @
  `let mut transport_config = quinn::TransportConfig::default();`), and a listener takes each
  connection as it comes, with no Retry
  (`io/zenoh-link-commons/src/quic/unicast.rs` @
  `res = accept_connection(self.quic_endpoint.accept()) => {`).

Two things a quinn peer does by default decide the first stage that can meet one, and both were
read in quinn-proto 0.11.19, the release the pinned zenoh locks:

- It **updates its keys early**: a connection's first key phase lasts a number of packets drawn
  between 10 and 1000 ("key_phase_size: rng.random_range(10..1000)", in its connection module,
  with the comment that a peer which does not follow key updates should fail sooner rather
  than later). A link that cannot follow a key update loses its session within the first
  thousand packets, so key update is part of the first connection stage and not a later one.
- It **issues connection ids and sends tickets** once the handshake is done: NEW_CONNECTION_ID
  frames up to the limit its peer stated, and rustls's NewSessionTicket messages in CRYPTO
  frames of the application level. Both must be read; neither is used.

### 1.2 The subset of QUIC

| part | carried | read and answered with the least the RFC allows | not carried |
|---|---|---|---|
| versions | 1 (RFC 9000) | a Version Negotiation packet ends the dial | 2, drafts |
| packets | Initial, Handshake, 1-RTT, coalesced in one datagram | Retry (one, a token of bounded length; a longer one ends the dial) | 0-RTT (never sent; dropped unread) |
| handshake | the full 1-RTT handshake, each role | HelloRetryRequest (section 2.4) | resumption, early data, post-handshake authentication |
| streams | stream 0, both directions, flow-controlled | any other stream the peer opens ends the connection (STREAM_LIMIT_ERROR): the limits stated are 1 and 0 | unidirectional streams and datagrams until stage q6 |
| stream end | none: FIN, RESET_STREAM and STOP_SENDING on stream 0 are the link lost | | |
| loss recovery | RFC 9002 whole: packet and time thresholds, PTO with backoff, one RTT estimate | | ECN marking (counts in an ACK are read past) |
| congestion | NewReno of RFC 9002 appendix B, no pacing; a turn sends a bounded burst | | Cubic, BBR |
| flow control | MAX_DATA and MAX_STREAM_DATA both ways, raised as the link reads | the BLOCKED frames, read and ignored | |
| connection ids | the listener's own, of 8 bytes; a dialer's is empty | NEW_CONNECTION_ID stored to the stated limit of 2 and retired as told; a stateless reset recognised by its token | migration: the parameter that disables it is sent, PATH_CHALLENGE is echoed, a new path is never probed |
| path MTU | 1200 bytes, fixed; the maximum UDP payload stated is 1200, so a peer sends nothing longer | | discovery |
| keys | AES-128-GCM with AES header protection; key update followed and begun | | AES-256-GCM, ChaCha20-Poly1305 |
| close | CONNECTION_CLOSE sent once and the row freed; a peer's close or the idle timeout is the link lost, with its cause | | a closing period that answers late packets |

Why each "not carried" is safe against a stock peer:

- TLS_AES_128_GCM_SHA256 is the suite every TLS 1.3 end must carry (RFC 8446, 9.1), and Initial
  packets use it whatever is negotiated.
- A fixed 1200-byte path is the size every QUIC path must carry (RFC 9000, 14). The mixed
  carriage's batch bound, 1150 bytes (`MIXED_RELIABILITY_MTU`), fits a 1-RTT packet of that
  size with the longest connection id.
- An end may forget a connection once its close is sent where a late packet draws no answer
  from it (RFC 9000, 10.2). A dialer closes its socket, and a listener answers nothing from an
  address that has no connection but an Initial. The peer's idle timeout ends what a lost close
  did not.

What the subset costs, stated: a link of this profile does not survive a change of its peer's
address (the session dials again, as after a lease), and under loss it recovers as NewReno
does, slower than a stock end's Cubic.

## 2. The TLS 1.3 handshake over the library's primitives

### 2.1 What is called, and what is written

The primitives are the ones `config/wz_tls_crypto_config.h` of `wz-tls-mbedtls` already
states for the `tls/` channel: SHA-256, HMAC, HKDF extract and expand, ECDH and ECDSA over
P-256, AES-128-GCM, the random generator (the operating system's on a host, a DRBG over the
TRNG on the kit), and with the crate's `rsa` feature RSA-PSS and PKCS#1 v1.5
verification. One is new: a single AES block in ECB mode, for header protection (RFC 9001,
5.4.3), which the configuration and its Kconfig twin on the kit must state.

| step | written in wz | the primitive under it |
|---|---|---|
| transcript | which messages are hashed, the HelloRetryRequest substitution | a running SHA-256 (a PSA hash operation, cloned where a value is read mid-handshake) |
| key schedule (RFC 8446, 7.1) | the labels and the order of the secrets | HKDF extract and expand |
| key exchange | the key share of the hello, P-256 alone | a generated P-256 key, raw key agreement |
| packet keys (RFC 9001, 5) | Initial secrets from the connection id, "quic key", "quic iv", "quic hp", "quic ku" | HKDF expand; the keys imported as AEAD and cipher keys |
| packet protection | nonce, additional data, the header mask and the bytes it covers | AEAD seal and open; one AES block |
| the peer's certificate | which certificates a message holds, the policy asked | the library's X.509 parse and chain verification, with `channel::Trust` |
| CertificateVerify | the signed content (RFC 8446, 4.4.3) | verify a hash with the leaf's key; sign one with the `channel::Identity` key |
| Finished | the verify data and its comparison in constant time | HMAC |
| messages | every handshake message and extension, read and written | none |

The two policies of the `tls/` channel hold here unchanged: pinned, where each end proves the
key its self-signed certificate carries and is named by the zid of that key, and chain, where the
peer's chain verifies against the roots the program gave and its name is checked when one is
stated (`crates/wz-tls-mbedtls/src/stream.rs`). The material is read by the same doors.

### 2.2 The messages

- Dialer: ClientHello out; ServerHello, EncryptedExtensions, CertificateRequest when the
  listener asks for the dialer's certificate, Certificate, CertificateVerify, Finished in;
  Certificate and CertificateVerify when asked, Finished out. NewSessionTicket afterwards is
  read past, message by message, with nothing kept.
- Listener: the mirror, with the request for the dialer's certificate when the channel's
  policy wants one (zenoh's `enable_mtls`).
- Extensions written and required: supported_versions (1.3), supported_groups and key_share
  (secp256r1), signature_algorithms (ecdsa_secp256r1_sha256, and rsa_pss_rsae_sha256 with
  `rsa`), server_name when the endpoint names a host, the ALPN offer of the locator's
  carriage (`QuicCarriage`), and quic_transport_parameters. A hello without an agreed
  application protocol is refused with the alert QUIC requires (RFC 9001, 8.1).
- A peer whose certificate key is neither P-256 nor, with `rsa`, RSA is refused: the limit the
  `tls/` channel of this profile has.

### 2.3 Where the handshake's bytes lie

The handshake runs in the buffers of the link it makes, as a `ws/` link's opening does
(`crates/wz-runtime-coop/src/ws_link/slot.rs`):

- **Received.** The CRYPTO bytes of a level are put in order in the link's receive buffer. A
  message is hashed and read once it is whole, and the buffer is the bound: a certificate
  message longer than it refuses the dial. The certificates are parsed where they lie; the
  parsed chain is the library's, in the arena `channel::start` was given, and is freed when
  the handshake ends.
- **Sent.** A flight must be sent again byte for byte when it is lost. The hello and the short
  messages are kept in the link's transmit buffer until the level is acknowledged; the end's own
  certificate chain is sent from the program memory it is held in, by offset.
- **The arena.** QUIC allocates nothing. What the library allocates under these calls (the big
  numbers of a signature, the parsed chain) comes from its arena, as for `tls/`, and a call
  that finds none returns an error, which refuses the dial; it does not abort. The peak is
  measured by a test of the kind `crates/wz-tls-mbedtls/tests/arena_exhaustion.rs` is.

### 2.4 The listener's key share

The first group of a rustls dialer is X25519, with secp256r1 and secp384r1 behind it. To a hello
whose shares hold no P-256 key, a listener that carries P-256 alone answers with a
HelloRetryRequest naming secp256r1, one more round trip. The other way is to carry X25519 as well. The first
costs code in the transcript and a second hello; the second costs a curve in the image. Which
is smaller is a measurement of stage q4, and until it is made the design is the retry: the
image carries one curve, as it does today. A wz dialer sends a P-256 share and meets no retry
from a stock listener.

## 3. The state machines, as charts

The logic is SCE's: each machine is a chart under `sources/quic/`, compiled, and hosted by a value
with no I/O, as the link life is (`sources/session/unicast_link.scxml`, hosted by
`wz_session_core::link_life::UnicastLink`): the host is handed an input and the time, raises
the one event that input comes to, and returns the duties the machine asked for. Rust written
by hand is the seam: the bytes of a table row, a call into the crypto library, a socket.

| chart | states | events in | duties out |
|---|---|---|---|
| connection | Idle; Initial; Handshaking; Established, unconfirmed then confirmed; Closing; Closed | open as dialer or listener; a packet of each kind opened; keys of a level ready; the handshake done; HANDSHAKE_DONE; a close frame; the idle deadline; the owner's close; a transport error | discard the Initial keys, then the Handshake keys; say the link is writable; send the close; say the link is lost, with its cause |
| TLS 1.3, dialer | the client states of RFC 8446 appendix A.1: start, wait for the server's hello, for its extensions, for its certificate or request, for its verification, for its Finished, connected | each handshake message by its type; a message out of order | derive a level's keys; verify the chain; verify the signature; check the Finished; write the dialer's flight; send an alert |
| TLS 1.3, listener | those of appendix A.2, with the wait for a second hello | the same | the same, and write the retry |
| recovery | slow start, recovery, congestion avoidance; beside them the timer's mode: none, loss time, probe | an acknowledgement of new packets; a loss found; the timer; an ack-eliciting packet sent; persistent congestion | send again the ranges of a lost packet; send one or two probes; set the timer; lower or raise the window |
| key phase | steady; update sent, not yet acknowledged; update received, the old keys kept | a packet opened under the next keys; the packet count near its limit; an acknowledgement in the new phase; the discard deadline | install the next keys; derive the ones after; drop the old |
| stream, sending and receiving | the states of RFC 9000, 3.1 and 3.2 | bytes written; a range acknowledged; a frame in order or ahead; the end or a reset | none but the link lost: a stream of this link has no end |
| admission (listener) | address not validated, validated | a datagram received; a Handshake packet opened | hold what is sent to three times what was received |

Beside the charts, the other kinds of `sources/` carry the data:

- **Codecs** (`sources/quic/`): the variable-length integer, the long and short headers, every
  frame of RFC 9000 and the DATAGRAM frames, the transport parameters, and the TLS handshake
  header, messages and extensions. The same codecs are what a reader of a captured QUIC flow
  needs past packet protection, the step `crates/wz-tls-record/src/quic.rs` names as its
  next and does not have.
- **Bounded collections**: the sent-packet rows, the acknowledged-range rows and the handshake
  rows are tables of a stated capacity (section 4).

The variable-length integer is the codec kind's `quic-varint` width (SCE ADR 0198): every length
of it is read, an encoding wider than its type is refused, a truncated one asks for more bytes,
and one is written in its shortest form. Another shape the codec kind cannot say is asked of the
SCE lane when a stage meets it. It is not a reason to write that reader by hand.

Each chart is explored before its host is written, as the transport charts are
(`sources/session/proposed/transport_properties.scxml`): no state without a way out, every
deadline armed in a state has a transition there, and the keys of a level are never used after
the duty that discards them.

## 4. The bytes, fixed for each connection

Nothing here is measured. The two rows the tables are made of are `wz_quic::table`'s, a sent row
of 20 bytes and a range row of 8, each holding a packet number or a stream offset by its low 32
bits against a base the connection moves forward, and their sizes are asserted where they are
compiled. The rest is reckoned from the fields listed until stage q1, which replaces this table
with `size_of` assertions of the structure it makes.

Capacities, each a constant of the image and a limit of `deploy/wz-config.toml`, which an
image's Kconfig states (`WZ_LIMIT_<name>`) and `wz-quic` reads:

| capacity | limit | what it bounds | default |
|---|---|---|---|
| S, sent rows | `QUIC_SENT_ROWS` | ack-eliciting packets in flight; with 1200-byte packets the most the window can be | 16 |
| G, range rows | `QUIC_RANGE_ROWS` | gaps kept in what was received, for each of: packet numbers, stream 0, a CRYPTO stream | 4 |
| T, the send ring | `QUIC_SEND_RING_BYTES` | bytes of stream 0 written and not yet acknowledged | 2,920, the slot `tcp/` link's send buffer (`TCP_SND_BUF`), one batch and a packet |
| R, the receive ring | `QUIC_RECEIVE_RING_BYTES` | bytes of stream 0 received and not yet read by the link; the window stated to the peer | 3,072, the slot `tcp/` link's receive ring, more than two packets |
| H, handshake rows | | handshakes in flight at once in a stack | 1 for a dialer |

The rows of a connection once it is established:

| part | fields | bytes |
|---|---|---|
| connection ids | the listener's own (8); two of the peer's, each a length, 20 bytes, a sequence number and a reset token of 16 | 84 |
| 1-RTT keys | four key handles; two IVs of 12; the two traffic secrets of 32, from which the next keys come; the next receive key's handle and IV; the phase | 122 |
| packet numbers | the next to send, the largest acknowledged, the largest received and when; G ranges of 8 | 30 + 8 G |
| sent rows | each: packet number, time sent, size, flags, the stream range it carried, the control frames it carried | 20 S |
| recovery | four RTT values, the loss time, the probe deadline and count, the window, its threshold, the bytes in flight, the start of recovery | 48 |
| flow control | for the connection and for stream 0: the limit given, the amount sent, the limit stated, the amount read | 64 |
| stream 0 | sending: written, sent, acknowledged; receiving: delivered, G ranges of 8 | 34 + 8 G |
| deadlines | idle, acknowledgement | 8 |
| the peer | its address, what its transport parameters stated, the protocol agreed, the state | 48 |
| **the structure** | with S = 16 and G = 4 | **822** |
| the send ring | from the image's byte tables, as a link's buffers are | T |
| the receive ring | from the image's byte tables | R |

Three things are outside the connection's own bytes:

- **The handshake row**, held only while a handshake runs and counted H times for the stack,
  as a WebSocket acceptor's handshake table is (`WsAcceptor`): the transcript's hash
  operation (the library's size, read in stage q1), the handshake and traffic secrets (128), the
  key agreement's handle, the keys of the Initial and Handshake levels (eight handles and four
  IVs, 80), their two packet-number spaces, the three CRYPTO cursors (36), the two connection
  ids the transport parameters are checked against (40), and the room for a Retry token.
- **The stack's two packets**: one of 1200 bytes a packet is built and sealed in, one a
  received packet is opened into. One task on one core runs every connection, so a stack has
  one of each whatever its connections.
- **The key store.** A key handle is a slot of the PSA key store, whose count the image states.
  An established connection holds five (send and receive, packet and header, and the next
  receive key); a handshake in flight holds the eight of its two levels and its key agreement
  beside them. The `tls/` channel's count was found by measurement (four for a session), and
  this one is measured the same way before an image's store is sized.

Why two rings, and not the link's own buffers:

- **Sending.** A frame handed to a TCP stream leaves the link's slot at once, because the stack
  keeps it until it is acknowledged. A QUIC connection is that stack: what it sent and may send
  again must lie somewhere, and the slots of a session are too few to be held for a round trip.
  The send ring is the connection's send buffer, as a TCP's is, and a write takes what the ring
  and the window have room for and leaves the rest owed in its slot, as a full stream does.
- **Receiving.** Writing stream bytes straight into the room the link reads into was weighed
  and refused. A link whose buffer is a pool's reads no further than the unit it is in, down to
  the two bytes of a length, and a peer cannot be made to send a frame that fits such a room:
  the packet would be dropped unacknowledged for ever. The ring holds at least one packet's
  payload whatever the link asks for, and the window stated never passes its room.
- A range ahead of the next byte is written in the ring where it belongs and noted in a range
  row. A packet whose bytes would need a row the table does not have, or lie past the ring, is
  dropped whole and not acknowledged, which a receiver may always do; the peer sends it again.
  When the sent rows are full the connection sends nothing ack-eliciting until one is
  acknowledged or lost: the table is a bound on the window, never an overflow.

## 5. Where it goes in the tree

- **The protocol**, `wz-quic`, with no `std`, no allocator and no I/O: the generated codecs
  and charts, their hosts, the tables, and the handshake's messages, TLS 1.3 in its `tls13`. It asks for its
  cryptography through one trait (hash, HKDF, AEAD, the header block, key agreement, signing,
  chain and signature verification, random bytes).
- **The cryptography**: `wz-tls-mbedtls` implements that trait over PSA behind a feature, with
  its C side beside the channel's (`csrc/wz_tls.c`), and builds no TLS layer for it. The tests
  of the protocol crate implement the trait over ring as well, so every vector and every
  exchange is run over two libraries.
- **The link.** A QUIC connection is a `StreamSocket`, as quinn's is to the host's link, so
  the stream link carries batches over it unchanged. On the slot profile the stack is a wrapper
  of `IpStack` in the shape of `WsStack`: a `quic/` dial binds a datagram socket, claims
  the link's buffers and the two rings, sends the first Initial and returns. The handshake runs
  on the session's turns: every read of the link drives the connection (datagrams in, deadlines,
  datagrams out); the stream takes no write until the handshake is done, so what the session
  hands the link is owed; and a handshake that does not finish is the session's handshake
  timing out. Nothing waits inside the bind.
- **The listener** shares one socket among the connections it took, by the lanes a `udp/`
  listener of the profile already has (`SharedPort`, `LaneSocket`): each connection is lent
  the datagrams its peer's address sent, and a datagram from an address with no lane is an
  Initial for a handshake row, or dropped.
- **The features.** `quic` of `wz-runtime-coop` stops implying `alloc`: the locator and the
  link are the profile's, and the host's stack over quinn asks for `alloc` itself. The
  session core's ALPN offer is a growable vector today (`QuicCarriage::offer`) and becomes a
  fixed list of at most five. A build without the feature refuses a `quic/` endpoint by its
  key, as now; a build with it and without stage q6 refuses `multistream=1`, `mixed_rel=1` and
  `rel=0` as links it does not carry, and reads `auto` as the single stream.
- **The host keeps quinn.** The heap profile's `quic/` link is unchanged, and is the peer every
  stage is tested against. Whether the host moves to this connection later is a question for
  measurements this note does not have.

## 6. Stages, and the test of each

Each stage lands alone, behind the feature, and no image offers `quic/` before q3 is done:
until then the endpoint is refused by its key.

| stage | what lands | tests | the peer |
|---|---|---|---|
| q0, the wire | codecs; packet protection over the trait; the table rows with their sizes asserted | the vectors of RFC 9001 appendix A (keys, the dialer's Initial, the listener's, the Retry tag); every packet sealed here opened by `wz-tls-record`'s opener and by rustls's, and theirs opened here; frames and parameters read back against quinn-proto's coder under a fuzz target; a truncated or overlong field refused at every offset | rustls, quinn-proto (as libraries) |
| q1, the handshake as dialer | the TLS dialer chart and its host | a handshake to rustls's QUIC server end, bytes handed across in memory: a P-256 chain, an RSA chain, the dialer's certificate asked for, the pinned policy against wz's own identity; refused: an untrusted root, a wrong name, no common protocol, a bad Finished, a certificate message longer than the buffer, an exhausted arena (refused, not aborted); tickets read past. CONTROL: a rustls dialer against the same server | rustls |
| q2, the connection as dialer | the connection, recovery, key-phase and stream charts; flow control; the rings | a dial to a quinn-proto endpoint in one process, the datagrams crossing a scripted pipe (drop, duplicate, reorder, delay, by seed): the handshake with each of its first datagrams lost in turn; batches both ways on stream 0; quinn's first key update followed, and one begun here; a stalled window that resumes; full sent rows and full range rows; a blackout that ends in the idle timeout with its cause; the peer's close; no datagram longer than 1200 bytes from the peer. CONTROL: a quinn dialer through the same scripts | quinn-proto |
| q3, the link | the slot stack and its bind; the session core's fixed offer; the feature split | a slot session over this link and a heap session over quinn's, on the host's sockets: open, a put each way, a message longer than a batch, close; the same against zenohd at the pinned version listening on `quic/` with a certificate chain: a subscriber and a publisher through the router; a build without the feature refuses the endpoint by its key; the carriages of q6 refused; the no-allocator link gate on the slot build with the feature | wz on quinn, zenohd 1.10.2 |
| q4, the listener | the TLS listener chart, admission, the lanes, the handshake rows | a quinn dialer and zenohd dial a slot listener; the retry for a dialer whose first share is X25519; no more than three times the bytes received sent before the address is validated; with every handshake row held, the next Initial is left for its sender to send again; the size of the retry against the size of X25519, measured | quinn-proto, zenohd |
| q5, the rest a peer may do | Retry, the stateless reset, PATH_CHALLENGE, a connection id retired | a quinn listener told to answer with Retry; a reset token recognised and the link lost at once; a challenge echoed | quinn-proto |
| q6, the other carriages | a stream for each priority (`zenoh-ms`), the mixed carriage (`zenoh-mr`), datagrams alone (`rel=0`) | each against the heap link's same carriage and against zenohd; the bytes of seven more streams reckoned and asserted before they are offered | wz on quinn, zenohd |
| q7, the image | the lwIP image and the kit with the feature | flash and RAM against the same image with `tls/` and with neither; the stack bound of the handshake's deepest call; the handshake's time on the kit; a session from the kit to zenohd | zenohd |

Tests that hold a refusal run their control first: the same script with a stock dialer must
pass before the refusal means anything about the subject.

## 7. Decisions

Decided by the coordinator on 2026-12-07:

1. **The crate** is `wz-quic`, one crate: the protocol, its tables and the handshake's messages,
   with TLS 1.3 in a module of it (`tls13`) and no cipher. `wz-tls-mbedtls` fills its crypto
   trait over PSA behind its `quic` feature. No TLS crate is split out ahead of a second user.
2. **The charts** lie under `sources/quic/`, with the codec documents of section 3. The TLS
   charts are reviewed by another session before they land.
3. **NewReno**, as written here.
4. **The capacities' defaults**: S = 16 and G = 4; T and R the send buffer and the receive ring
   of the slot profile's `tcp/` link over lwIP (2,920 and 3,072 bytes). The four are limits of
   `deploy/wz-config.toml` (section 4), stated by an image's Kconfig.
5. **The connection ids** a connection issues are of one fixed length, 8 bytes.
6. **The variable-length integer** is the codec kind's own width, `quic-varint` (SCE ADR 0198),
   usable wherever its `vle` is: no reader of it is written by hand.
7. **Stage q0 is split**: q0a, the crate, the crypto trait, the keys, packet protection and its
   vectors, the PSA implementation and the table rows with their sizes and capacities; q0b, the
   codec documents, the differential against quinn-proto's coder and the refusals at every offset,
   once the SCE pin carries the width above.

The listener's key share (section 2.4) is not decided here: q4's measurement decides it.

## 8. What this note does not know

- No size of code or of state is measured: the table is arithmetic but for its two rows.
- That a quinn peer sends nothing above the 1200 bytes stated is read from its path discovery,
  which holds itself to the size its peer stated, and is a test of q2, not an observation.
- That a rustls dialer's first hello holds no P-256 share is read from its order of groups; q4
  observes it.
- The key-store slots of a connection (five, and nine more in a handshake) are counted from the
  design, not from the store.
- Whether the codec kind says every shape of section 3 is not established.
- The handshake's stack depth on the kit, where the library's P-256 arithmetic is the deepest
  frame of the `tls/` channel today, is not known for this path.
