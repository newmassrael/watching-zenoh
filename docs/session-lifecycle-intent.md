# Session lifecycle: one intent contract, verified identity, three transports

Status: in progress, 2026-12-20.

What is built, what is measured, what is decided and what is still open for opening, closing and
resetting a session by command. Decisions here follow the standing criterion of this tree (the
long-term correct design, cost not counted); the reason for each is next to it. It continues
open-debt item 761 and amends the meaning, not the grammar, of the verbs that item fixed on
2026-09-17.

## 1. The question

A command on the rail can close a running session, and on the AP profile it can
ask for a session to be opened (atom `session-close-ingress`). On the
fixed-memory MCU profile an open is refused, because no opener is bound there.
The question is what the shape is so that opening, closing and resetting a
session is correct on every profile, on every channel the command can arrive
by, and on a profile whose peers are fixed when the image is built, while the
node stays interoperable with zenoh 1.10.1 and zenoh-pico 1.10.1 peers.

## 2. What is built, and what is measured (2026-10-23)

- **The ingress, the authority and the opener port exist once, in
  `wz-session-core`.** `drive::SessionLifecycleInjector` takes a
  `SessionLifecycleAuthority` and an `Option<&dyn SessionOpener>`
  (`crates/wz-session-core/src/drive.rs` @ `pub trait SessionOpener {`). A host
  with no opener refuses an open and logs that it did.
- **The AP opener drops the identity it resolved.** `LinkstateOpener` finds the
  key's zid in the link-state directory and sends
  `ConnectReconcile::Add(Vec<AnyLocator>)`
  (`crates/wz-runtime-tokio/src/session_lifecycle_open.rs` @
  `impl SessionOpener for LinkstateOpener {`). The desired connect set is keyed
  by locator, so the dial it causes carries no expected zid: nothing on that
  path can tell the node it was meant to reach from another node now answering
  at the same locator.
- **The C ABI checks the peer, but after the session is open.**
  `open_scouted` compares the peer's zid once the handshake has completed and
  then drains the session (`crates/wz-capi-core/src/drive.rs` @
  `async fn open_scouted(`).
- **The fixed-memory profile has the host an opener needs.**
  `wz_session_mcu::slot_host::SessionHost` opens sessions in `S` static slots
  (`pub fn dial<F>(`), and the lwIP host delegates to it. One slot is
  36,776 B on `thumbv7m-none-eabi` (`deploy/session_slot_bytes.json`).
  `wz-session-lwip` does not forward `session-close-ingress`.
- **Upstream already holds most of this, internally.** In zenoh 1.10.1:
  - `Runtime::connect_peer` is idempotent: a peer already connected is
    reported as success and not dialled again
    (`zenoh/src/net/runtime/orchestrator.rs` @ `pub async fn connect_peer(`).
  - The dial carries the expected zid. The establishment compares it with the
    InitAck's zid and closes with `close::reason::INVALID` before OpenSyn
    (`io/zenoh-transport/src/unicast/establishment/open.rs` @
    `pub(crate) async fn open_link(`).
  - The admin write plane inserts configuration values and nothing else, and
    has no session verb (`zenoh/src/net/runtime/adminspace.rs` @
    `fn send_push_consume(`).
  - The public-key authentication proves the INITIATOR's key only. The
    responder reads back a challenge sealed under the initiator's key, while
    the initiator's last stage checks the OpenAck for presence alone
    (`io/zenoh-transport/src/unicast/establishment/ext/auth/pubkey.rs` @
    `async fn recv_open_ack(`), so a responder presenting another node's
    public key completes the handshake. The initiator's lookup admits the
    responder's key; nothing proves it.
  - The public-key authentication names no zid. Its allow list is a set of
    keys, so a holder of a known key can claim any zid
    (`io/zenoh-transport/src/unicast/establishment/ext/auth/pubkey.rs` @
    `lookup: Option<HashSet<ZPublicKey>>,`).
  - zenoh-pico 1.10.1 has no authentication extension; TLS with mutual
    authentication is its only credential. Its TLS stream is Mbed TLS written
    against POSIX socket headers (`src/link/transport/upper/tls_stream.c` in
    the zenoh-pico tree).
  - The TLS configuration takes certificates, not raw public keys: a root,
    a certificate and key per side, a switch for mutual authentication and
    one for name verification (`commons/zenoh-config/src/lib.rs` @
    `enable_mtls: Option<bool>,`).
- **A public-key proof is not bound to the channel it was made on.**
  `peer_identity_verified` accepts the zid the acceptor's public-key stage
  proved (`crates/wz-session-core/src/session_actions.rs` @
  `pub fn peer_identity_verified(`), and on a TCP link the frames after the
  handshake carry no integrity protection. A party on the path can let the
  handshake complete and then insert a Push carrying a verb, and the session
  it arrives on still reports a verified peer.

## 3. Decisions

**D1. A zid that takes part in lifecycle verbs is derived from the public key
of the credential it authenticates with.** The zid is the first 16 bytes of
SHA-256 over the DER `SubjectPublicKeyInfo` of that key, and the key is the
one the peer's certificate carries on a secure channel (D9), so the rule
covers peers whose only credential is TLS, zenoh-pico among them. A node can
then claim a zid only by holding the private key, and no certificate authority
is needed. This is the
self-certifying identifier of HIP (RFC 7401, the Host Identity Tag) and of SFS
(Mazières et al., 1999). A peer whose zid is not derived this way still
exchanges data as before; it cannot command a lifecycle verb or be the
verified target of one. A key counts as a credential only when it is proven
inside a channel whose every frame is integrity-protected under keys the
same handshake derived (D9). An authenticated handshake followed by
unprotected frames proves who started the session, not who sent a later
message (Canetti and Krawczyk, 2001; channel binding, RFC 5056). The
public-key extension is therefore an admission check, not a credential for
the verbs. Rejected: the upstream rule, a known key with any zid,
because the ACL decides on the zid and the zid would then be unauthenticated.
Rejected: binding the zid to a name in the certificate, because that needs a
public-key infrastructure the self-certifying form does not.

**D2. Lifecycle verbs are accepted only from an authenticated peer, and a
profile with no secure channel does not compile them.** The authority judges
the zid verified under D1, so a verb is taken only from a link of D9's kind,
and the build-time guard is keyed on the secure-channel features (TLS and QUIC
on AP, D9's channel on the fixed-memory profile), not on the authentication
extension. Authorization is meaningful only over authentication
(Lampson, Abadi, Burrows and Wobber, 1992). A build without a secure
channel fails closed rather than exposing a destructive verb that cannot be
recalled, which is the reason item 761 put the ACL first.

**D3. Identity and location are separate.** A `LocatorDirectory` maps a zid to
candidate locators, each with its source and the time it was last confirmed.
The sources are the build-time declaration, scouting `Hello` messages and the
link-state flood (AP). Entries are soft state: they expire unless refreshed
(Clark, 1988; Raman and McCanne, 1999). A locator is a hint for reaching an
identity, never the identity itself (LISP, RFC 9300 and RFC 9301; ILNP,
RFC 6740). The AP opener's link-state lookup becomes one source.

**D4. Every dial made for an identity carries the expected zid, and the check
is at InitAck.** On a mismatch the link closes with the INVALID reason before
OpenSyn, at the same point as upstream. This applies to the AP reconcile path,
the C ABI's scouted open (whose later check moves to this point) and the MCU
opener. Without it, D3's hints could connect to a node that was not asked for.

**D5. Each peer has a connection state machine, and the verbs are its
administrative events.** The model is the BGP peer state machine (RFC 4271,
section 8): a configured neighbour, `ManualStart` and `ManualStop`, a connect
retry timer, and damping of an oscillating peer. `open` is `ManualStart` and
`close` is `ManualStop`. The states are Idle, Resolving, Connecting,
Established, Backoff and Refused; Refused names its cause (no slot, no
locator, identity mismatch, authority refused). The machine is SCXML generated
by SCE, like the session machine. The retry waits are upstream's
`connect.retry` schedule, already transcribed once
(`crates/wz-session-core/src/retry_period.rs` @ `pub struct RetryPeriod {`).
The peer table is bounded by a compile-time capacity on the fixed-memory
profile, and a session slot is a resource the machine acquires and releases.

**D6. Intent and status are separate, and every verb is idempotent.** The node
holds the set of peers it should be connected to (intent) apart from the
sessions it has (status), and the machines of D5 converge status to intent.
The grammar of item 761 stays, `@/<zid>/<whatami>/session/<verb>/<peer-zid>`:

| verb | effect on intent | effect on sessions |
|---|---|---|
| `open` | adds the peer | the machine connects; a second `open` changes nothing |
| `close` | removes the peer | the session closes and is not re-dialled |
| `reset/<generation>` | none | closes once per generation; a peer still in intent reconnects |

The reason is the channel. The port answers nothing (R2670), so a sender
learns the outcome only by observing it and can only retransmit; a
retransmission is safe only if the operation is idempotent (Saltzer, Reed and
Clark, 1984). `reset` is the one operation that is not idempotent by nature,
so it carries a generation, the duplicate suppression of at-most-once calls
(Birrell and Nelson, 1984). Each peer's machine state is readable by a GET on
`@/<zid>/<whatami>/session/status/<peer-zid>`, so the outcome of a reply-less
verb is observable. The intent's baseline is the build-time declaration;
runtime edits are volatile and do not survive a restart.

This amends the meaning of decision 2 of item 761. That decision put the verbs
under `session/` rather than `config/` so that they would not carry the meaning
"writing the same value again is harmless". The verbs stay under `session/`:
intent is run-time state of the session layer, not node configuration. What
changes is that each verb is idempotent, because on a channel without a reply
nothing else is safe to retransmit.

**D7. One contract, three transports.** The semantics of D5 and D6 are one
contract that does not depend on how a command arrives. A target is either a
zid, resolved through D3 and verified through D4, or a locator with an optional
expected zid. A target without an expected zid is accepted only when the
authority admits locator targets.

1. **In-band:** a Push on the keyexpr of D6.
2. **Out-of-band:** a test agent hosting the node drives it through the
   agent's own control channel and maps each command onto the contract. The
   agent's protocol must keep the contract's idempotency: a repeated open of
   an open session is success, not an error, or a retransmission reads as a
   failure. The agent writes the session's intent and nothing else: the
   application calls (declare, put, get) it makes through the node's own
   client interface, so the control boundary is one and not two. 7d built
   the `open` command on the fixed-memory profile; step 8 (section 6) added
   `close <peer>`, `reset <peer> <generation>`, `status <peer>` and `whoami`,
   so the control port reads the commands the contract has and answers each
   in the words of the in-band verb (`control_port`, held by
   `deploy/host-slot-node/tests/control_channel.rs`).
3. **Build-time declaration only:** the verbs are off, the intent is the
   declared peer set, and the machines only reconnect.

The transport is a value of a build configuration axis, so a fixed profile
whose peers are known when it is built is the third value of the same design,
not a separate one.

**D8. On zenoh this is a wz extension.** The wire is unchanged (a Push, the
standard Init and Open exchange, a 16-byte zid), so zenoh and zenoh-pico nodes
interoperate as peers and as targets. A zenohd that should accept the verbs
needs either an upstream change or a plugin calling `Runtime::connect_peer` and
closing the transport. Proposing either upstream is the owner's decision.

**D9. The credential is a secure channel, and every profile uses one
protocol for it: TLS 1.3 with mutual authentication (RFC 8446).** Each side
signs the handshake transcript with its key, so each proves possession to the
other, including the side that dialled; this is the SIGMA design (Krawczyk,
2003), and TLS 1.3's handshake has been verified formally (Cremers et al.,
2016 and 2017). The record layer then protects every frame under keys that
handshake derived, which is the binding D1 requires.

- **The key and the identity.** A certificate is only the container of the
  key. It is self-signed, and a peer is trusted by pinning the zid D1 derives
  from its key, never through a certificate authority. The semantic ideal is
  a raw public key (RFC 7250); the container is X.509 because upstream's TLS
  configuration takes certificates. The same construction is the libp2p TLS
  handshake, where a peer's identifier is the hash of the key in a
  self-signed certificate. The baseline algorithms are ECDSA over P-256 and
  ECDHE, which every stack this tree meets supports; the algorithm is named
  inside the SubjectPublicKeyInfo, so a later algorithm changes no identity
  rule.
- **One port, one implementation per profile.** The session tier owns a
  secure-channel port whose handshake yields the peer's
  SubjectPublicKeyInfo and a protected stream. AP implements it with the
  existing TLS and QUIC links. The fixed-memory profile implements it with a
  TLS 1.3 stack that plays both roles, authenticates both sides and runs in
  static memory, placed under the session as an upper transport over its
  link, where zenoh-pico places its own TLS stream. The stack is chosen on
  those properties, on constant-time arithmetic, on active maintenance and on
  a permissive licence compatible with this tree's licence; Mbed TLS 3.6 LTS
  is the candidate, and its fit is measured first. Writing a TLS stack here is
  rejected (cryptography is not re-implemented), and the port lets a mature
  Rust stack with no heap replace the choice later.
- **The fixed-memory stack, decided (owner, 2026-10-24).** Mbed TLS on its
  PSA Crypto line (4.x), at the one revision the Zephyr workspace pins, and
  the same revision as a pinned source for the profiles that are not Zephyr.
  The PSA line does every cryptographic operation through the PSA Crypto API,
  which is what lets the chip's crypto block serve as a driver and lets a
  private key be opaque to the application. The 3.6 line is the last of the
  older API, and on the kit it would be a second copy beside Zephyr's.
  zenoh-pico 1.10.1 refuses Mbed TLS 4 in its own build
  (`vendor/zenoh-pico/CMakeLists.txt`); that constrains building pico, not
  the TLS 1.3 wire both sides speak. The structure:
  - The identity key is a P-256 key the device generates in the PSA key store
    at its first boot. The key never leaves it, and the handshake's
    CertificateVerify is signed inside it. The certificate is self-signed on
    the device over that key, and the zid is derived from the key (D1).
  - A peer is accepted by pinning, not by a chain. Its certificate's key
    proves possession in the handshake, and the zid D1 derives from it must
    equal the zid the dial expected (D4). There is no certificate authority,
    so a chain error is not the verdict.
  - Memory is one static arena that Mbed TLS's buffer allocator serves. The
    tree has no heap. The record buffers are bounded by the record size limit
    (RFC 8449, which this line implements on both sides) and by the
    configured record lengths. A peer that ignores the limit still sends
    16 KiB records, so whether the receive buffer can shrink is measured
    against the peers, not assumed.
  - The session tier sees one port. The channel is a stream over a stream
    (`TlsStream<S: StreamSocket>: StreamSocket`), so the stream link's
    framing, loss handling and lent-slot send stay written once. The locator
    gains a TLS link kind, and a stack without it refuses the dial as
    unsupported. The backend is its own crate behind the port.
  - First, the fit is measured on the kit: an image runs a mutual TLS 1.3
    handshake between two in-memory peers. It reports code size, the arena's
    peak, and each role's handshake time, as a row of the kit lane.
  - **Measured (Round 3493, T2G kit, M7 at 350 MHz, image
    `deploy/zephyr-tls-fit`, Zephyr's Mbed TLS 4.1.0).** The lane image is
    `zephyr-tls-fit`.
    - Three rounds of mutual TLS 1.3 completed with
      TLS_AES_128_GCM_SHA256. Each side pinned the other's zid, and a wrong
      expected zid was refused.
    - Each role's handshake took about 1.76 s, in software P-256 with the
      NIST curve optimisation on.
    - Generating the two identities (key and self-signed certificate)
      took 1.56 s together.
    - The arena's peak was 14,368 B in 95 blocks for both peers together,
      with Zephyr's default record lengths of 1,500 B each way.
    - The main thread used 2,336 B of stack.
    - The link map puts Mbed TLS at about 72.7 KB of code and read-only
      data: crypto 42.4 KB, TLS 18.2 KB, X.509 12.2 KB.
  - **The record buffers, decided and measured (Round 3495).**
    - The receive buffer is the protocol's maximum of 2^14 bytes. rustls
      0.23, which zenohd 1.10.1 links, does not implement the record size
      limit (its source has no such extension). zenoh's TLS link sets its
      MTU to the largest batch and leaves rustls's fragment size at its
      16 kB default (`io/zenoh-links/zenoh-link-tls/src/lib.rs` @
      `const TLS_MAX_MTU: BatchSize = BatchSize::MAX;`).
    - Data records from a zenoh peer do stay within the negotiated batch,
      because both establishment sides take the smaller batch
      (`io/zenoh-transport/src/unicast/establishment/accept.rs` @
      `.min(init_syn.batch_size)`;
      `io/zenoh-transport/src/unicast/establishment/open.rs` @
      `state.transport.batch_size = state.transport.batch_size.min(init_ack.batch_size);`),
      and rustls writes a record per write. That is an implementation's
      behaviour, though, not a bound the protocol gives.
    - rustls also joins a whole handshake flight into one record
      (`HandshakeFlight`), so how large that record is depends on the
      certificate the peer presents.
    - The send buffer is ours to bound. The largest record this end wrote
      was 341 B, a certificate message over a 293 B self-signed P-256
      certificate. A data record is a batch of at most 1,024 B with its
      2-byte length, so 1,500 B holds both.
    - Measured on the kit with 16,384 B receive and 1,500 B send: the
      arena's peak is 44,136 B for both peers together, about 22 KB per
      session, against 14,368 B with 1,500 B both ways.
    - The handshake took about 1.45 s per role, and the identities 1.28 s.
      That is 18 % below the first run's figures, and the record lengths
      do not change the arithmetic, so the difference is not explained.
    - Negotiating the record size limit with peers that implement it, and
      then shrinking the receive buffer, is a later saving. It is not a
      bound the channel can rely on today.
  - **The channel behind the stream port, landed (Round 3502).**
    - The port. The cooperative runtime's stream seam is split in two:
      `StreamSocket` is the I/O of a connected stream and `StreamDial` the
      value a stack holds to open one
      (`crates/wz-runtime-coop/src/stream_link.rs`). The dial carries what
      opening needs besides an address, here the identity, so the channel
      is a stream like a plain connection and the stream link is unchanged.
    - The backend. `crates/wz-tls-mbedtls` builds the pinned source
      (`vendor/mbedtls`, `vendor/tf-psa-crypto`, the revisions `west.yml`
      pins) through its own CMake with a configuration that states the kit
      image's choices (`crates/wz-tls-mbedtls/config/`). Its C side keeps
      every Mbed TLS structure in the arena, and Rust holds only pointers,
      so no layout crosses the boundary. `TlsStream<S>` is a
      `StreamSocket` over `S`, and `TlsDial<D>` connects `D` and completes
      the handshake before the link sees a byte.
    - Measured on the host. Two sessions of the crate complete mutual
      TLS 1.3 and each derives the other's zid, which equals the session
      core's derivation over the same key
      (`wz_session_core::credential_identity::zid_from_spki_der`). The
      arena peak for both is 49,008 B on a 64-bit host.
    - Measured against the peer zenohd is. The test builds a rustls 0.23
      server the way zenohd 1.10.1 builds its TLS server with mutual TLS on
      (`io/zenoh-links/zenoh-link-tls/src/utils.rs` @
      `let client_auth = WebPkiClientVerifier::builder(root_cert_store.into()).build()?;`).
      Its root store holds only the device's own self-signed certificate.
      The dial completes, the device names the router by the key the router
      proved, and a batch crosses both ways. A router that pins another
      certificate refuses the device. This answers, at the rustls level,
      the open question of whether upstream admits a pinned self-signed
      certificate. A zenohd process over the link is the next measurement.
    - The locator kind, landed (Round 3505). `tls/a.b.c.d:port` names
      `LinkProto::Tls`. A stack carries a secure channel only when it is
      given one (`IpStack::with_tls`, `IpLinks::with_tls`); without one, a
      `tls/` dial is unsupported before any buffer is claimed, so it is
      never mistaken for a full table to retry. A stream names its own
      protocol (`StreamSocket::PROTO`), so the link's two ends read `tls/`
      over a channel. On the host, the posix links given the Mbed TLS
      channel open a `tls/` link to the rustls router above, and the
      router verifies the device.
    - The proven key reaches the session on every profile (Round 3510). A
      link driver answers `peer_credential_zid`, a value rather than the
      heap profile's `LinkSubject` reference, and
      `peer_identity_verified` reads only it. A stream link asks its
      stream, and `TlsStream` answers with the key its peer proved. The two
      reconnect seams hand on their live link's answer, so a reconnecting
      session over TLS is verified by the link it runs on now. Before this
      the seams answered nothing and such a session was never verified.
    - The verbs are back on the cooperative profile, through the channel
      (Round 3513). The runtime offers no lifecycle feature, because it
      cannot promise a channel. `wz-tls-mbedtls` offers
      `session-close-ingress` and always states `secure-channel`, so every
      cooperative build with the verbs has the channel too. The guard gate
      builds the runtime with the verbs and no channel, which is refused,
      and the channel crate with the verbs, which builds.
    - The witness step 1b names, on the host (Round 3520). The image is
      `deploy/host-slot-node` built with `tls`: the kit's session code as a
      Linux process with no allocator, which generates its identity at start
      and prints its certificate as PEM. The router is zenohd 1.10.1 with
      mutual TLS on, pinning that certificate as its `root_ca_certificate`.
      Three runs, each the control of another
      (`crates/wz-integration-tests/tests/wz_fixed_memory_tls_zenohd_interop.rs`,
      Layer Z):
      - A router whose zid its key names is admitted, and the image reads it
        as verified.
      - A router claiming another zid is admitted over the same channel and
        read as not verified, so the first verdict is the key binding, not
        the channel alone.
      - A router pinning another device admits no session, so the router did
        verify the image.

      The node's zid is the one its key names. Before `wz_tls_start` hands
      Mbed TLS the arena, its allocator is one that refuses, so the image
      references no C heap symbol and still names no Rust allocator (the
      no-allocator gate's `linux-x86_64-tls` build).
    - The same witness on the kit (Round 3524). The T2G kit's fixed-memory
      client, built with `CONFIG_WZ_TLS`
      (`deploy/zephyr-admin-node/overlays/t2g_client_tls.conf`), dials
      `tls/` over Zephyr's TCP (`wz_runtime_zephyr::stream`). Its channel's
      C side is compiled by the image's CMake against Zephyr's own Mbed TLS
      4.1.0, and its arena is the one Zephyr gives Mbed TLS. The kit lane's
      verify image (`scripts/kit-lane.sh`, `zephyr-client-fixed-tls`) does
      the rest:
      - It resets the kit with no router and reads the certificate the
        image prints.
      - It configures zenohd 1.10.1, built at the pin, to pin that
        certificate and to claim the zid its own key names.
      - It holds the run to the image's line, which on the first run read
        "session established, peer verified".
      - Against the same client without the channel, the image grew by
        109,604 B of code and 68,781 B of bss, of which 49,152 B is the
        Mbed TLS arena.
      - Past the verified line the lane asks the image's two documents
        through the router 2,000 times each, as for an answering image,
        and holds the run to the image's row in `deploy/resource_budget.json`
        (Round 3530). The row is set from 8 runs, alternated with the client
        without the channel:
        - The main thread's stack peak is 6,864 of 12,288 B in 8 of 8 runs,
          under the stack gate's static chain of 7,016 B.
        - The GET median is 644 us (the runs' medians span 0.583 to
          0.765 ms). The client without the channel gave 0.395 to 0.472 ms
          in the same sitting, so the channel costs about 0.25 ms on a GET
          at the median.
  - What this leaves open:
    - Mbed TLS 4.1 does not implement TLS 1.3 KeyUpdate. A KeyUpdate from
      the peer ends the session with an unexpected-message alert: the
      post-handshake dispatch takes a NewSessionTicket and refuses every
      other message (`vendor/mbedtls/library/ssl_msg.c` @
      `/* Fail in all other cases. */`). rustls updates its keys before
      AES-GCM's record limit,
      so a link that carries that many records from one peer is cut. The
      way out is upstream support or a link that reopens. Not measured.
    - The handshake time is software P-256 throughout. The p256-m driver
      and the chip's crypto block, which is reached as a PSA driver, are
      the two ways to shorten it.
    - The keys here are volatile. The persistent PSA key store is the
      production form.
    - The pin is checked after the handshake and before any data. The
      trusted-certificate callback would check it inside the handshake.
- **Rejected.** EDHOC (RFC 9528), the constrained-device design, because no
  zenoh or zenoh-pico peer speaks it and it needs OSCORE to protect messages,
  which would make a wz-only channel. Noise (XX or IK), for the same
  interoperation reason. Porting the public-key extension to fixed memory,
  because it is not bound to the channel (section 2), it proves only the
  initiator, and both of its roles need an RSA private-key operation.

## 4. Steps

Each step lands with its own done-when; sizes are not estimated here.

1. **D1 and D2.** In two parts.
   - **1a, landed (Round 3455), corrected (Round 3463).** The derivation
     (`wz_session_core::credential_identity`), the proof on the TLS and QUIC
     path (a link records the zid of its peer certificate's key),
     `peer_identity_verified` on the session, and the lifecycle injector
     refusing an unverified commander before its authority is asked. Round 3455
     also took the public-key stage's proof as a credential and carried it
     through the accept cookie; D9 rules that out, and Round 3463 removed it
     with the cookie member and the session field that held it. An earlier
     draft of this step also listed the initiator's check of the responder key;
     that check was built by R311y576, and it admits a key without proving it,
     which is why it is not a credential here.
   - **1a correction, landed (Round 3463).** A peer proven only by the
     public-key extension over plain TCP is refused; the same zid over mutual
     TLS is admitted, on both sides; over one-way TLS the client verifies the
     server and the server verifies nobody. Witnessed end to end over loopback
     in each case, and through the injector.
   - **1b.** The verbs do not compile in a build with no secure channel (D2),
     and the fixed-memory profile gets D9's channel. Done when a build with
     the lifecycle feature and no secure-channel feature fails to compile, and
     a fixed-memory image and a router each verify the other over it.
   - **1b, the D2 guard, landed (Round 3491).** `wz-session-core` has a
     `secure-channel` feature that adds no code. The AP's TLS and QUIC link
     features turn it on, and a `compile_error!` refuses `session-close-ingress`
     without it. The verbs are no longer forwarded to the cooperative runtime,
     which has no channel. Every lane that builds the verbs now names a channel.
     `lifecycle-channel-guard-gate.sh` builds the refused combinations, and it
     fails when the guard is removed. Left of 1b: D9's channel on the
     fixed-memory profile, which brings the verbs back to it.
   - **1b, the channel on the fixed-memory profile (Rounds 3502 to 3513).**
     `wz-tls-mbedtls` behind the stream port, the `tls/` locator kind, the
     proven key read by the session on every profile, and the verbs offered
     by the channel crate (D9 above). Done on the host (Round 3520): the
     fixed-memory image `host-slot-node` and zenohd 1.10.1 verify each other
     over the channel, with two controls. Done on the kit (Round 3524): the
     T2G kit's fixed-memory client and zenohd 1.10.1 verify each other over
     the channel. Step 1b is done. The kit image's stack and resource rows
     are set from its runs (Round 3530).
2. **D4.** The expected zid on every dial path. Done when a dial to a locator
   that answers with another zid closes at InitAck on AP, the C ABI and the MCU
   host.
   - **2a, the check in the session, on every profile (Round 3537).** An
     opener names the node with `SessionLinkActions::expect_peer_zid` before
     the handshake. The dispatcher compares it with the InitAck's zid in
     `SentInitSyn`, after the InitAck's extension checks and before the
     OpenSyn's bound is decided, as upstream does. On a mismatch it drives
     `framing.error`, so the session closes INVALID with no OpenSyn, and
     returns `DriverLoopOutcome::InitAckPeerMismatch`. The tokio open loop
     maps that to `OpenError::InitAckPeerMismatch`. Both spellings of one zid
     (the wire's trimmed bytes and the sixteen-byte form) are the same zid
     (`credential_identity::zid_from_wire`). A dial that names no node is
     unchanged. The slot grew by 24 B (36,776 B on `thumbv7m-none-eabi`).
     Witness: `crates/wz-session-core/tests/it/files/handshake/session_fsm_driver_loop.rs`, one
     InitAck refused for a dial made for another node and admitted for a dial
     made for it.
   - **2b, the AP opener (Round 3539).** `LinkstateOpener` sends
     `ConnectReconcile::AddNode`, the node's zid with the locators it
     advertised, and each becomes a dial plan for that zid
     (`MeshDialTarget::expected_zid`). The face template's staging installs
     it on the session of every dial and re-dial of that plan, the way
     upstream's `connect` dials each scouted locator for its zid. A plain
     `Add` and the startup seed still name no node. Witness:
     `an_init_ack_from_another_node_than_the_dial_named_closes_invalid_before_the_open`
     and `an_init_ack_from_the_node_the_dial_named_is_admitted_whatever_its_spelling`
     of `wz-session-core`, and `tests::node_dial` of `wz-capi-coop`. A dial
     made for another zid sends a Close carrying INVALID and no OpenSyn. A dial
     made for the zid it carries sends its OpenSyn.
   - **2c, the C ABI's scouted open (Round 3542).** `open_scouted` dials the
     locator a Hello gave for the node that sent it. Its check after the
     handshake (compare, then drain the session) is gone. The node's zid is
     installed by the dial's staging, so a link another node answers closes
     at its InitAck with no OpenSyn, and the open is `LinkFailed`, as before.
     Witness: `crates/wz-capi-core/src/drive.rs`, the two
     `a_scouted_open_*` tests over one far end. The cooperative engine of the
     C ABI has no scouting, so it has no scouted open to change.
   - **2d, the fixed-memory host (Round 3542).** `SessionHost::dial`
     (`wz_session_mcu::slot_host`) takes the node a dial is made for, and
     lwIP's host takes it as a `DialTarget` (an address, or an address and a
     zid). It is installed after the open and before the session's task first
     runs, which is before the InitSyn leaves. A configured endpoint names no
     node. Witness: `crates/wz-session-lwip/tests/it/files/session_dial_for_a_node.rs`
     on the lwIP loopback, on the node's real profile. The MCU opener of step
     6 dials through it.
   - The rule that two spellings of one zid are one zid is written once,
     `credential_identity::canonical_zid`, in the module every profile builds.
     `zid_hex` re-exports it.
   - D4 is done: on AP, on the C ABI and on the fixed-memory host, a dial
     made for a node closes at an InitAck from another zid, before any
     OpenSyn and with INVALID.
3. **D3.** The directory and its three sources, with expiry.
   - **3a, the directory (Round 3544).** `wz_session_core::locator_directory`
     holds a zid's candidate locators in a fixed number of rows, with no
     allocator, so every profile holds the same table. A row is one hint (a
     zid and a locator). Each of the three sources (`Declared`, `Hello`,
     `Linkstate`) confirms it with its own end, and a lookup never returns a
     hint whose every confirmation has ended. The directory is the mechanism
     only: each confirmation carries its `Lifetime`, because only the source
     knows how often it refreshes. A declared hint is `Permanent` and leaves
     only when it is withdrawn; a soft-state one must have a lifetime. A
     withdrawal takes one source's confirmations of a zid away and keeps the
     others. Candidates come declared first, as the operator's intent, then
     the most recently confirmed first. A full table displaces the soft-state
     hint whose last confirmation ends first, never a declared one, and a
     table of declared hints refuses and counts the refusal. Witness: its
     seven unit tests.
   - **3b, how each source's hints stop being true (Round 3546).** A Hello's
     must carry a lifetime, since nothing withdraws it. Upstream scouts again
     at most every 8 s (`zenoh/src/net/runtime/orchestrator.rs`
     @ `const SCOUT_MAX_PERIOD: Duration = Duration::from_millis(8_000);`), so
     a live node's Hello is confirmed at least that often. A link-state hint
     may last until its withdrawal, since the flood is event-driven and the
     graph drops a node it no longer reaches; a full table still displaces a
     timed hint before it. A declared hint stays permanent.
   - **D4 on AP's autoconnect (Round 3546).** A node a discovery plane found
     (the gossip flood or a Hello) was dialled at its first dialable locator
     for no node, so Round 3542's D4 had a fourth path it did not name. The
     dial is now made for the node the intent names
     (`accept_loop::dial_decision`), as upstream's `connect_peer` dials each
     locator for its zid.
   - **3c, the directory on AP (Round 3548).** The face loop holds one
     (`accept_loop::LoopDirectory`, 512 rows). The loop dials a node by zid
     at two points: a discovery intent and the lifecycle opener's `AddNode`.
     Each first takes what it carries into the directory
     (`learn_locators`):
     - A Hello's locators are taken for `HELLO_LIFETIME_MS`, 42 s. That is
       RSVP's soft-state rule, L >= (K + 0.5) * 1.5 * R with K = 3 (RFC 2205,
       section 3.7), over upstream's longest scout period of 8 s.
     - A link-state read replaces the graph's earlier set for the node.
     Each then dials the node's candidates for its zid, so a node both
     planes found is tried at either one's locators, newest first. A node
     the graph lost is never dialled from a link-state hint it no longer
     carries, because every read of a zid is preceded by a link-state read
     for that zid. So the discovery channel carries no withdrawal, and no
     plane needs to send one. `AddNode` carries the graph's text, since a
     parsed locator cannot be spelled back. Witness:
     `accept_loop::tests::the_loop_dials_a_node_at_the_hints_its_planes_gave_newest_first`.
   - D3 is done for every source that has a producer. The declared source
     is in the directory and has none yet. A declaration that names a node
     by zid with its locators is D6's intent baseline, "the build-time
     declaration" of the peers a node should hold, and D6 confirms it into
     the directory as `Declared`. Upstream's `connect/endpoints` names
     locators, not nodes, so it stays a plain `Add`. The fixed-memory
     profile holds a directory when the MCU opener of step 6 reads one.
4. **D5.** The peer machine in SCXML and the bounded peer table; the AP
   `ConnectReconcile` desired set is replaced by it.
   - **5a, the machine and the table (Round 3550).**
     `sources/session/peer_connection.scxml` is the machine. SCE generates
     it into `out/wz-session-core/peer_connection_sm.rs`.
     - Its states are Idle, Resolving, Connecting, Established and Backoff,
       plus Refused, whose child names the cause: `NoLocator`, `NoSlot`,
       `IdentityMismatch` or `AuthorityRefused`. A refusal is therefore
       read as a state, and it holds until the next `open`.
     - `open` is `manual.start` (or `manual.refused` when the authority
       says no) and `close` is `manual.stop`. A second `open` or a second
       `close` has no transition and changes nothing, so D6's idempotency
       is the machine's shape.
     - No transition has a cond: the host classifies each outcome and
       raises the event that names it.
     - Each effect is a duty the host performs after the event: resolve,
       dial, arm or cancel the retry, abandon an attempt, close a session,
       and reset the retry schedule once a session is up.
     `wz_session_core::peer_table::PeerTable<N>` holds one machine per peer
     zid, with no allocator. It reuses an `Idle` entry when it is full, and
     refuses and counts only when every entry holds a peer the node is told
     to hold. The duty record the multicast machines kept privately is now
     `duty_outbox`, shared with this machine. Witness: the table's seven
     unit tests.
   - **5b, the nodes an `open` names, on AP (Round 3557).** The face loop
     no longer puts a lifecycle `open`'s node (`ConnectReconcile::AddNode`)
     into the desired connect-set. `apply_connect_reconcile` hands the node
     back, and the loop holds it by its machine. The host of the machine is
     `wz_runtime_tokio::node_peers` (`loop_peers` since 5c), a planner: each call returns the dials,
     retry waits and drops for the loop to take, so the lifecycle is reachable
     by a unit test.
     - The planner resolves from the loop's directory. It dials the node's
       candidate for its zid as a fresh face, and arms the node's retry on
       upstream's `connect/retry` schedule (`RedialSchedule`, now generic
       over the key). It starts the schedule over once a session is up.
     - The loop reports every end of a node dial:
       - established, and the face is held;
       - the node already held by another face, which then holds it;
       - no room under `max_sessions` or the measured ceiling (`NoSlot`);
       - another node at the InitAck (`IdentityMismatch`, decision D4);
       - any other failure, which backs off.
     - The loss of the face that holds the node is reported too, and the
       node is dialled again.
     - A node dial is held single-link.
     - `PeerTable` is generic over the peer's key and has `forget`. It
       removes an entry with no duty, upstream's shape for an endpoint a
       config write stops listing.
     Witness: `crates/wz-runtime-tokio/tests/node_peer_open_e2e.rs`, two
     real loops. The node's own zid is held. Another zid fails once at the
     InitAck and is not dialled again, where the desired set re-dialled such
     a node for ever. An unreachable node is dialled again on the schedule.
   - **5c, the configured endpoints, on AP (Round 3563).** The loop's
     desired connect-set is gone. A configured endpoint (the startup
     `connect/endpoints` and each reconcile of them) is a peer of the same
     table, keyed by its locator, so one machine kind holds every peer the
     loop is told to hold (decision D7: a target is a zid or a locator). The
     planner is `wz_runtime_tokio::loop_peers` (it was `node_peers`), keyed
     by `PeerKey::{Node, Endpoint}`, and gated as the connect reconcile is.
     - `fold_connect_reconcile` folds a request into a plan, and
       `LoopPeers::set_endpoints` applies it: an add opens each member, and a
       replace also forgets each member it leaves out. A forgotten endpoint
       is not dialled again, a session it holds is left standing, and a dial
       of it that is running ends unowned. Its retry growth goes with it.
     - An endpoint is dialled as written, for no node, and is retried on its
       own `#` retry span laid over `connect/retry`. It is named by its
       address, so one address listed twice is one endpoint; the startup list
       dialled each entry before, and a reconcile already named it once. Two
       links to one node come from two of its endpoints, as upstream's do.
     - Each retry timer carries the generation of its arming. A timer whose
       arming is no longer its peer's (the peer was forgotten, or reached
       another way) dials nothing; the timer of the old address-keyed re-dial
       had no such guard and was a sleep inside the dial itself.
     - One face can hold several peers. An endpoint whose dial meets a remote
       already held (a gossip dial reached it first, or its multilink link
       joined that session) is held by the face that holds the remote, and is
       lost and dialled again with it. The address index that kept a gossip
       dial and an endpoint dial apart is gone.
     - With `max_links > 1` an endpoint's dial aggregates, and a reconcile's
       does too (it dialled single-link before). The link stays the per-link
       re-add's; the endpoint is the machine's, and the session's collapse,
       which the re-add does not answer, is now reported to it. A link the
       session refuses for its key is a failed dial.
     Witness: the planner's ten unit tests, the reconcile arity test on
     the planner, and `router_redial_backoff_e2e`, whose removal and re-add
     now arrive together, after which the endpoint's first retry is the
     initial wait. Layer E7b's re-dial witness now reads the dial itself (a
     face that failed at the dropped router's address) rather than a log
     line announcing one, and the multilink dial-side fixture dials its
     node at two endpoints.
   - D5 is done on AP: every peer the face loop is told to hold, by zid or by
     locator, is held by its machine. The `close` verb reaching the machine
     as `manual.stop` is D6's.
5. **D6.** Intent and status, `reset` with a generation, and the status GET.
   - **6a, close withdraws and reset is once per generation (Round 3579).**
     The close and reset verbs are queries (`wz_session_core::lifecycle_query`),
     where a reply says what was done.
     - A close takes the peer out of the intent before it orders the
       sessions closed. The intent is a port, `PeerIntent`, apart from the
       sessions' `SessionDirectory`. On AP the face loop's reconcile channel
       implements it: `ConnectReconcile::Withdraw` reaches
       `LoopPeers::withdraw`, which stops every machine that holds the node
       (`manual.stop`). That is the node's own machine and each configured
       endpoint's whose last session reached it. An endpoint has no zid of
       its own, so the planner keeps the zid each peer's last session named.
       A held session is closed by the machine's `close_session`, a running
       dial is dropped, and a wait is cancelled, its timer's generation no
       longer the peer's. The machine stays `Idle` until an `open` or a
       connect-list edit names the peer again.
     - `reset/<generation>` is the one verb whose key carries an argument,
       and the grammar (`LifecycleKey::parse`) says so, so a seven-chunk key
       of any other verb is still refused. The answerer keeps the latest
       generation taken per peer. A generation no later than it answers
       `duplicate` and closes nothing; a later one orders the sessions closed
       and leaves the intent, so the peer's machine backs off and dials
       again. A generation is taken even when no session was found, so its
       retransmission after the peer is back closes nothing.
     - The authority gains `admits_reset`, defaulted to refuse. The
       capability document lists `close` and `reset`. The ap-demo router hands
       its reconcile sender as the intent; the peer host has no run-time
       intent and says `NoIntent`.
     Witness: the reset and close-withdraw tests of `lifecycle_query`, the
     grammar's reset arm, the planner's two withdraw tests, and
     `node_peer_open_e2e`'s withdrawn node: one face, closed by the
     withdrawal, and none after it, where the retry wait is a tenth of the
     run.
   - **6b, the status GET (Round 3592).**
     `@/<zid>/<whatami>/session/status/<peer-zid>` is the fourth lifecycle
     query, and it only reads.
     - The reply holds the links of the node's sessions with the peer, open
       or with a close ordered (`SessionDirectory::links`, the enumeration the
       close uses), whether the peer is in the intent, and the state of each
       machine that holds it. A refusal state carries its cause, and an
       endpoint's machine carries its endpoint.
     - A machine's state is spelled in one place,
       `PeerConnectionState::words`, matched without a wildcard. The intent is
       `PeerConnectionState::in_intent`: every state but `Idle`, the state a
       full table already treated as free.
     - The machines are a port, `PeerMachines`. On AP the face loop owns them
       and changes them on every dial, loss and timer, so it publishes. After
       each planner call it replaces a `PeerBoard`, which the host made and
       handed to the loop (`FaceSources::peer_board`, the shape of the session
       ceiling), and the query reads the board. An endpoint is read by the zid
       its last session named, and one that never reached a node is on no
       board.
     - The authority gains `admits_status`, refused by default. A host with no
       machines (the peer host) answers from its sessions alone, with no
       machine and the peer out of the intent. The capability document lists
       `status`.
     Witness: the status tests of `lifecycle_query` and of
     `session_close_query` (a real session's link read open, then closing
     after a close), the planner's board test, the table's state-words test,
     `node_peer_open_e2e`, whose four runs read the board the real loop
     published (held, withdrawn to `idle`, refused with
     `identity_mismatch`, waiting to dial again), and Layer E6's status GET
     between two `wz-ap-demo` peers.
   - **6c, open as a query (Round 3597).**
     `@/<zid>/<whatami>/session/open/<peer-zid>` is the fifth lifecycle query.
     It asks the node to hold the peer, so the peer joins the intent and its
     machine connects, and it answers that the request was taken
     (`{"verdict":"opening"}`), not that a session is up: the status query
     reads how the dial ends. A second open of a held peer changes nothing and
     says the same, which is what makes a retransmission safe.
     - The opener is a port, `PeerOpener`, apart from the sessions, the
       intent and the machines. `LinkstateOpener` implements it and also the
       in-band `SessionOpener`, over one `ask`, so the Push and the query make
       one request (decision D7). The port answers with an outcome, not a bool,
       so the reply says which refusal it was: the key is not a zid, or the
       loop is gone (`opener_gone`). Round 3597 also had `peer_unknown` and
       `no_dialable_locator` here; D15 moved both to the status read, where
       the machine says `no_locator`.
     - A router keeps one graph per region, so the opener reads the routers
       region's graph and each peers region's (`NodeLocators`, minted by the
       forwarder), and asks for a node at the locators of every graph that
       holds it, each once. The peer host has no loop channel to ask through
       and passes `NoOpener`: it serves no open query and lists no `open` verb,
       since the capability document says what the node has bound.
     - Decision of Round 3597, replaced by D15 (section 5a): a peer the node
       has no locator for was refused at the opener and did not enter the peer
       table, which is bounded and kept a refused peer until the next `open`.
       The cost was that a locator the loop's directory learned later, from a
       `Hello`, was not found by an open the graphs could not place. The
       opener now takes the peer in, the machine says `no_locator`, and a hint
       learned later starts it.
     Witness: the open tests of `lifecycle_query` (each outcome its own word, a
     refused or pattern key asking the opener nothing, no opener serving
     nothing), `LinkstateOpener`'s query-form outcomes, its two-graph union and
     the join from the query key to the loop's dial request, and the loop's own
     handling of that request, `node_peer_open_e2e`.
6. **The MCU opener** over `SessionHost`, `wz-session-lwip` forwarding the
   feature, and a witness on the fixed-memory image.
   - **The opener is the same host as AP's, so the host is written once
     (decision, owner, 2026-10-25: the structure that is right in the long
     run, whatever it costs).** The connection machine of D5 was already
     shared. What AP's face loop did around it (which face a dial opened,
     which peer each held face is held for, which retry timer is still its
     peer's, which zid a peer's last session named) is the machine's host, and a
     fixed-memory node needs the same host without an allocator. Two copies
     would drift, so the bookkeeping moves down into one.
   - **6.1, the planner, once for every profile (Round 3604).**
     `wz_session_core::peer_planner::PeerPlanner<K, I, N, D>` is `LoopPeers`'
     bookkeeping in fixed-capacity tables: `N` bounds the peers, and with
     them the held faces, the armed timers and the remembered zids (one per
     peer each), and `D` bounds the dials in flight together with the ones a
     peer stopped wanting while they ran. It builds for `thumbv7m-none-eabi`
     with no allocator.
     - What differs between profiles is a port, `PeerPorts`: what a peer is
       dialled at, the next retry wait, and starting the schedule over. AP
       answers them from its loop's directory, its configured endpoints and
       `RedialSchedule`. The planner mints a dial's face from the counter the
       host gives it, and hands its actions to a sink the caller gives, so no
       output size is guessed.
     - A dial the planner has no room to track is not made: the machine is
       told the host has no slot, which it already refuses by (`NoSlot`).
     - A peer is one session, so the planner holds one face per peer (the
       primary's, for a session of several links), and a face can hold several
       peers. That bounds the table by the peers, with no overflow to decide.
     - `wz_runtime_tokio::loop_peers::LoopPeers` is the AP wrapper: its
       endpoints, its retry schedule, the directory lookups and the log lines.
       Its public surface is unchanged.
     Witness: the planner's eight tests over a fake host (dial, hold, loss and
     retry; a refusal; a stale timer; a released and an abandoned dial; one
     face holding two peers; a withdrawal; the machines read with their zid; a
     dial the planner cannot track), `LoopPeers`' own thirteen, which now run
     through it, and `node_peer_open_e2e` and `router_redial_backoff_e2e`
     unchanged.
   - **6.2a, the fixed-memory host is the connect manager, on the planner
     (Round 3613).** The fixed-memory profile already had a host for peers
     it dials: `wz_session_mcu::connect_manager::ConnectManager`, one row per
     configured endpoint, a retry schedule per row and a dialer port
     (`SlotDialer` over `SessionHost::dial` on the slot profile). It predates
     the machines, as AP's desired connect-set did, so it is rebuilt on the
     planner the way D5c rebuilt AP's. The MCU opener is therefore not a
     second host: it is this manager, with nodes held by zid beside the
     endpoints (6.2b).
     - Its surface and what it promises outside are unchanged. An endpoint the
       list drops is hung up. One the build cannot dial is refused and not
       retried until the list is written again. Failures before a session is
       up are one outage and grow the wait; a session that was up and drops
       starts the schedule again.
     - An endpoint is a peer keyed by its text, so one written twice is one
       endpoint, as on AP. What the build cannot dial is a peer with no
       candidate (`NoLocator`); the reason the node reports at
       `status/connect` (`unsupported`, `bad_address`, `multi_link_group`) is
       read off the dialer when asked, not stored.
     - The `Dialer` port gains three questions with defaults, so a dialer that
       answers none behaves as before: what it cannot dial (`classify`, asked
       before any dial), whether a session is up (`established`) and which node
       it reached (`remote`). `UdpDialer` and `SlotDialer` answer all three. A
       dialer that does not say when a session comes up is told of at its end,
       as established and then lost, which gives the same schedule.
     - The planner gains `stop` for one key, and its close action and `withdraw`
       are no longer behind the lifecycle seam: a host that stops holding a
       peer it dialled hangs the session up with no verb in the build.
     - No call of the manager is its own callee: a dial that does not start is
       reported in the next turn of a loop, because the stack gate reads the
       worst chain of direct calls under a tick and a cycle is no bound.
     Witness: the manager's eight tests (the five it had, and a session seen up
     and then lost, a dropped endpoint with a session up hung up and dialled
     afresh on a rewrite, an endpoint written twice), `wz-session-mcu`'s own
     suite and clippy over all features, the slot-profile shape for the
     bare-metal target, and the lwIP slot admin node test.
   - Repair of 6.2a (stack): the manager had taken the planner's tables
     inside itself, and on the Zephyr image the manager is a local of the
     node's run function, so about 14 KB of peer tables and machines sat on
     a 9216 B main-thread stack. The tables now live in a `PeerStore`, a
     static the image owns beside the rest of its node storage, and the
     manager holds a reference to it (`ConnectManager::in_static_store`);
     only the heap build boxes its own. The peer machine declares
     `sce:capacity="2"`, because the host raises one event at a time and
     nothing in the machine raises or sends, so its queue is 16 B instead of
     the engine default. A test holds the bound: the store is over 8 KiB and
     the manager under 4 KiB. The Zephyr stack figure can be read only on
     the hosted run; the image edit there is not buildable here.
   - 6.2b-1, the nodes held by zid beside the endpoints, in the same manager.
     A peer is keyed by an enum, an endpoint by its text or a node by its
     zid, so the one table, the one planner and the one retry schedule serve
     both, as the AP loop's `PeerKey` does. A node is dialled at the first
     live hint of the locator directory (D3) that the build can dial, FOR its
     zid: the dial target carries the zid, the dialer's `dial_for` makes a
     session whose handshake closes at the InitAck when another node answers
     (D4), and the manager hangs up a session that comes up naming another
     node whatever the dialer let through, which the machine reads as an
     identity mismatch and does not dial again until the node is opened. The
     port refuses by default: `Dialer::VERIFIES_NODES` is false, and a dialer
     that does not say so opens no node, because a session to whichever node
     answers a stale hint is not a session to the zid. The slot dialer says
     so, since the slot host already took the expected zid; the heap UDP
     dialer says so too since the round after 7d (`dial_for` sets
     `expect_peer_zid` on the session's actions before the session is
     spawned, the same call the slot host makes, so the InitAck of another
     node closes it `Invalid` before any OpenSyn; its test dials three
     acceptors, all node `a1`, for `a1`, for another zid and for no node).
     A peer's name is an identity and not a copy of what it names: seventeen
     bytes, an endpoint's row slot or a node's zid, where the endpoint's text
     is sixty-four and more. Round 3613 keyed the machines by that text, and
     the planner holds a name in every table, in every action and in the sort
     of a `withdraw`, so the frames the dial passes through under the node's
     loop carried several copies of it: the Zephyr kit's worst chain read
     8900 of 9216 bytes with the manager's dial in it. The action now names the
     peer and nothing else, and the dial reads the locator where it lives (the
     endpoint's row, or the directory's hint) when it is made, out of the
     critical section. Read off the lwIP fixed-memory image for the bare-metal
     target, the frames of the manager's own methods fell (the one that takes
     an action list from 1184 to 368 bytes, the planner's step from 600 to 200)
     and the sort of names, which this step would have grown to 3544 bytes, is
     912; the Zephyr figure is read on the hosted run.
     The cost is a limit, `MAX_PEER_NODES`, whose default is 0: a node is a
     machine of some 930 bytes and its share of the tables, and an image that
     is never asked to open a peer by its zid declares none of it. The
     directory is sized at two hints per node and lives in the same store, so
     it is under the one critical section the planner is. An open that cannot
     be served takes no row: no room, or a dialer that cannot verify a node,
     each by its own name (`NodeRefusal`). (Round 3629 also refused an open
     with no hint, or none this build could dial, so that a flood of opens
     for zids nobody advertised could not fill the table; D15 moved that to
     the status read, and the room bounds the flood.) Tests that hold nodes run in a leg
     that states two (`C1m mcu peer nodes`); under the default they assert the
     refusal for want of room.
   - 6.2b-2 (landed): the request to hold a node by its zid, made where the
     manager is not (`NodeOpener`, from `ConnectManager::node_opener`, which a
     static store has). A query a node answers is served beside its loop, so
     the opener answers at once with what the node knows without the loop (can
     this dialer verify a node, is there room, is there a live hint, can this
     build dial one), keeps a request that passes in the store, and the next
     tick holds the node. The store also mirrors the nodes the manager holds,
     so an open of a held node is the same open and does not ask for room. What
     a build can dial is now asked of the dialer TYPE (`Dialer::classify` takes
     no `self`): the opener holds no dialer, which the manager owns, and the
     fact was always the build's. How a refusal is said (decision): the open
     outcome and the refused reasons gain two words, `NoRoom` (the node holds
     as many peers by their zid as it was built for) and `Unverifiable` (its
     links do not hold a session to the node a dial was made for), because
     each is a different thing an operator can do something about and neither
     is a missing locator. (D15 later removed `NodeRefusal::NoLocator` and
     `NoDialableLocator`: a node nothing can be dialled for takes its row.)
     The mapping onto `OpenOutcome` is not in
     this crate: `lifecycle_query` is compiled only with an allocator, and the
     fixed-memory profile has neither it nor the in-band switchboard
     (`drive`, same gate), so the verbs there need the query's wire written
     without `alloc`, which is the next piece, not a mapping.
   - 6.2b-3 (landed, first half): the open query on the fixed-memory profile.
     Decision: the vocabulary is split from the heap, not the query ported.
     `lifecycle_wire` (always compiled, no allocator) holds what a verb says:
     the open verdict, the refused reasons, the open key and the capability
     document; `lifecycle_query` re-exports it, so the heap profile's paths and
     words are unchanged, and the zid a key spells is read by one function in
     `credential_identity` that `zenoh_hex_to_zid` now calls. The node's admin
     queryable (`host_admin_queryable_fixed_with_open`) answers
     `GET @/<zid>/<whatami>/session/open/<peer-zid>` for a literal key that
     names this node, its role and one peer, in the heap profile's words, from
     the arena at zero allocations (`NodeOpening`; the node's own is
     `ControlledOpener`, the manager's `NodeOpener` under the node's write
     permit, with `NodeRefusal` mapped onto the open outcome), and the
     capability document `session/verbs` lists `open`, which is all this
     profile binds. Close, reset and status stay on the heap profile: a close
     walks a table of sessions a host lists, reset keeps a record per peer, and
     the status document is a list of machines, and none of them is what the
     question was. The Push form of a verb (the in-band switchboard) is not
     bound here either.
   - 6.2b-4 (landed, first half): the two fixed-memory admin images bind the
     verb (the lwIP bare-metal one and the Zephyr one). The opener is no longer
     typed by the dialer: what the dialer can do (whether it holds a session to
     the node it dials for, which locators it can dial) is written into the
     peer store by the manager when it is made, so `NodeOpener::in_store` and
     `ControlledOpener::new` are `const` and an image declares its opener in a
     `static` beside the store and the control, before any manager exists; until
     there is one the opener says `Unverifiable`. Each image declares it as a
     `static` of its own and not a member of its table of statics, because the
     opener holds references: a table whose initial value is not all zero
     bytes moves from `.bss` into `.data` and takes a copy into flash (the
     Zephyr image's `Statics` says what that cost once, 131 KB), and for the
     same reason the store's classification is an `Option` of a function and
     not a function. At the default `MAX_PEER_NODES` of zero the images answer
     the open `refused` for want of room, by name, which is the honest answer
     of a node that was built to hold none; a build that states more, and has
     hints, holds the node. The lwIP image builds, and the no-allocator link
     gate holds it; the Zephyr image is read on the hosted run.
   - 6.2b-5 (landed, first half): a node held by its zid is a session of the
     node like any other. It was dialled and held, but nothing declared the
     admin space on it and no node reported it: the slot node and the slot
     client read the manager's `sessions()`, which is the endpoints' (and
     must stay so, since the status pairs it with `states()` by position).
     `ConnectManager::node_sessions()` is the nodes', and both read it beside
     the others, so the open of a node ends in a session whose declarations
     went out and which the admin root lists. The node (`SlotAdminNode`)
     gains the build's source of hints, `declare_node(zid, locator)` (a hint
     is where the zid may be, kept until the node is given another table),
     `open_node`, `node_opener`, and `for_each_dialled_node` /
     `for_each_node`. Witnessed on the lwIP loopback with two nodes: B,
     built with room for two nodes, is told A's locator, refused a zid it has
     no hint for (`NoLocator`), opens A by its zid, dials it FOR that zid,
     and both report one session (leg `C1m admin node slot nodes`).
     Decision: `wz-session-lwip` needs nothing forwarded (it re-exports the
     manager's module whole, and the images build over it).
   - Not done in step 6, and why. The Hello source of hints: no scouting
     receive exists on the fixed profile (the slot node never reads a Hello),
     so it waits on the scouting work on the cooperative engine and is that
     track's to hand over. The witness on a built image: it is a step of the
     lane (`admin_node_verdict.py`), whose grammar the board shares, so it is
     the lane owner's to agree (an image built with room for one node and a
     declared hint for the peer the lane runs, an open by its zid, then the
     admin root's `sessions[]` read). The node's STATE (`NodeState`) is not in
     the status documents: the heap profile has a status verb for it, the
     fixed profile has none, and the sessions row is what an operator reads.
7. **D7** transports 2 and 3 as values of the build configuration axis.
   - **The structure (decision; the owner delegated the choice on
     2026-10-26 with "cost ignored, the most correct long-term, textbook,
     ultimate"; 7a to 7d are landed; where what landed differs from
     the first draft below, the paragraph after the steps says how).**
     - The contract is the port the fixed profile already has,
       `NodeOpening` (open a peer by its zid, answered with an outcome and
       not a bool). The three transports differ only in what feeds the
       port, so no transport owns a copy of the semantics.
     - By the build configuration's rule that cargo features only add
       code, a switch that adds code is a capability, an additive cargo feature, and a choice is an axis.
       Transports 1 and 2 add code, so each is a capability:
       `lifecycle-open-query` (in-band: the `session/open` leg and the
       `session/verbs` document of `admin_fixed`) and `lifecycle-control`
       (out-of-band: a control port that maps an agent's commands onto
       `NodeOpening`, idempotent because the port is). Transport 3 is the
       absence of both. The axis, `lifecycle-transport` with the options
       `in-band`, `out-of-band` and `declared`, is what an image selects, and
       each option's `cargo_rule` adds its capability. An axis holds one
       value, so an image has one transport; a host that tests every
       transport builds the capabilities it needs.
     - The declared intent is a node declaration's, since D6 puts the
       intent's baseline in the build: `[[endpoint]]` with `role = "peer"`,
       a zid and the locators it may be found at, checked as the other
       endpoints are (a count above `MAX_PEER_NODES` is refused by name).
       The node confirms each into its directory as `Declared` and holds it
       by its machine, which is all transport 3 does.
     - Steps. 7a: gate the in-band leg behind its capability in
       `wz-session-mcu` and forward it through `wz-session-lwip` and the
       images, with the gates that census a feature fed in the same commit;
       the `declared` value then carries no `serve_open`. 7b: the axis in
       `deploy/wz-config.toml` and its generated Kconfig. 7c: the declared
       peers in `wz_node.py`. 7d: the control port, and its agent in the
       host that hosts the node.
     - What landed, and how it differs from that draft.
       - **7a is a type, not a feature.** The in-band verb is not a cargo
         feature: cargo features only add code, so a choice that changes
         the shape of the code is a type parameter, monomorphised at no
         run-time cost, and a feature would also have been a new atom of the
         catalog (open question below). `admin_fixed`'s queryable is generic
         over `NodeOpening`, whose constant `BOUND` is false only for
         `NoOpening`; the answer serves `session/open` only if `BOUND`, so the
         third transport's image carries none of that code. The capability
         names above stay the vocabulary, as the types the images name.
       - **7b** is the axis `lifecycle-transport` of `zephyr-admin-node` with
         `in-band` (the default) and `declared` (selectable on the fixed
         admin node over lwIP), and the image selector `lifecycle-declared`.
         `out-of-band` is declared with its control port in 7d and not
         before: an option that cannot be built is not declared. The
         no-allocator gate carries the declared build as a row, clean.
         What the value saves, measured on pc2 as the sum of the text
         symbols of the LTO staticlib (`llvm-nm -S`, the gate's two fixed
         admin node builds, thumbv7em, release): 288,386 B in-band and
         286,096 B declared, so 2,290 B. It is the archive's code, not the
         linked image's `.text`, which the Zephyr link and its garbage
         collection decide.
       - **7c** is two halves. The node: `ConnectManager::hold_declared` hints
         each `DeclaredPeer` (`Declared`, permanent) and opens it by its zid;
         `ClientNode` takes the list and stops at start, naming the peer,
         when one cannot be held (exit 4), since a node that silently lost a
         peer it was built to hold would run and be wrong. The declaration:
         `[[endpoint]] role = "peer"` with a `zid` (the text zenoh prints, as
         `zid_from_key_text` reads it) and a `tls/` locator, because a plain
         stream cannot prove the node that answered is the one the zid names
         (D4): a dialer that does not verify refuses it `Unverifiable`.
         Each peer is a session of the node and raises `MAX_PEER_NODES` when
         the declaration states none. Witness: the manager's test of the
         declared list, `wz_node.py --selftest`, and the declared node
         compiling over the generated table. Not run: a declared node holding
         a declared peer over a real secure channel.
       - **7d is a port, a line protocol and an agent, and not an axis value.**
         The three transports share one function. `node_opening` (a module of
         its own, no feature gates it) holds `NodeOpening`, `NoOpening` and
         `open_verdict`: the permit, the spelling of the zid, the outcome and
         its words, written once. The in-band `session/open` leg of
         `admin_fixed` was changed to call it, so that no transport owns a copy
         of the semantics, and its test (5) did not move. `control_port` is the
         out-of-band transport over it: one line is one command, `open <peer>`
         (the peer as a key spells it), and one command is answered with one
         JSON object, the verdict `session/open` answers or an error word
         (`unknown-command`, `open-takes-one-peer`, `line-too-long`) for a line
         that is no command and so names no peer. Repeating `open` is safe
         because the opener is idempotent. The channel is the host's:
         `wz_runtime_posix::control` reads standard input without blocking (one
         `poll(2)` a round) in a fixed buffer, and `host-slot-node`'s `control`
         feature wraps the node's application in `WithControl`, whose opener
         permits what the pipe asks, since whoever holds the pipe started the
         node. Both host binaries take it (`host-slot-node`, `declared-node`).
       - **`out-of-band` is not a value of the axis `lifecycle-transport`.**
         The axis belongs to `zephyr-admin-node`, whose image has no agent
         channel (no standard input), so the option could not be built there,
         and an option that cannot be built is not declared. It is a feature of
         the host that hosts the node, which a test agent builds with, as the
         draft above said for a host that tests every transport. The axis keeps
         its two values.
       - Witness of 7d: the unit tests of the three modules (5 and 5 in the
         crate, 4 in the posix seam), and `deploy/host-slot-node/tests/
         control_channel.rs`, which starts the node as a process, writes lines
         to it and reads the answers (2). The node there is built for no peers
         by their zid, so a well-formed request is refused for room; the answer
         is the in-band one, repeated. Not run: an out-of-band open that
         succeeds, which needs a build with room and the secure channel
         (decision D4), the same gap as 7c's.
       - **7e, the contract as a table (conformance).** Each transport had a
         test of its own and nothing held those tests to the same cases, so a
         transport could drift from the others with every test green. The
         remedy of protocol engineering is a conformance suite: one table of
         cases, one adapter per implementation. The table is
         `wz_session_core::lifecycle_contract` (the feature
         `lifecycle-contract`, never in a production build), beside the
         verdict's words so that an adapter of either profile is written in
         the crate that has its transport; `wz_session_mcu::contract`
         re-exports it and adds the opener an adapter serves through. It has
         fifteen cases, each with the literal document the contract
         answers and the zid the opener must be asked for (the answers are
         written out and not computed by the code under test, or the table
         would agree with it by construction). A case is run twice, because
         idempotency is the contract's. The adapters: the verdict function
         and the control port (unit tests of the crate), the in-band query of
         the fixed-memory profile (`admin_open_query`, no heap touched as
         before), the in-band query of the heap profile (`lifecycle_query`'s
         tests; it was asserted to speak in the same words and is now held to
         it, its opener being told the zid in this profile's wire form, which
         the judge reads in the sixteen-byte one), and the node as a
         process, which can be seen to answer the cases a node with no room
         shows (five of the fifteen: its opener is its own, and it is asked
         about nothing it cannot be seen to be). The third transport has a
         case, a node that binds no opener opens nothing by request, answered
         with silence or with the refusal. The judge is itself tested to fail
         on a drifting transport. A transport added later is done when it has
         an adapter and passes the table; the commands of the out-of-band
         remainder (Open) enter as rows. Not run: the two cases that need an
         opener a process cannot be given (an accepted open, and a node that
         does not permit) through the process.

## 5. Open, and what the rulings of 2026-11-01 closed

- The out-of-band remainder. Step 7d built one command, `open <peer>`, because
  the port it maps onto, `NodeOpening`, was open-only on the fixed-memory
  profile. Step 8 (section 6) closed that: the control port reads `close`,
  `reset <peer> <generation>`, `status <peer>` and `whoami` as well, over
  `StoreNode`, the verbs over the node's own store, and the host node answers
  them on standard input. They are held to the table of every verb on the
  cases a fixed node can be put in (`connect_manager` with a room for peers,
  `admin_open_query`, and `control_channel` through a real process). What is
  still not reachable out of band is a locator target with no expected zid,
  which D7 admits "when the authority admits locator targets" and which the
  fixed profile has no path for (a plain stream is refused `Unverifiable`,
  D4). A control channel whose owner holds the pipe is such an authority, and
  D12 (section 5a) rules that only such a channel admits it.
  A hold that succeeds over a secure channel is run by the fourth leg of
  `wz_fixed_memory_tls_zenohd_interop`: the host image, built with `control`
  and room for one node and told a router by `--peer ZID=LOCATOR` (peers a
  command line names, held from the first tick as a declaration holds them),
  holds it over mutual TLS against zenohd, and `status`, `close`, `open` and
  `reset` with a generation on the control channel do what the contract says.
  What is not run is a Zephyr image that binds the verbs.
- A listen intent (a node told to open a session as the accepting side):
  ruled in D10, section 5a.
- Whether the catalog records this scope as a regrade or as a new atom: ruled
  in D11, section 5a.
- Whether a Push on an `@/` key reaches a zenohd plugin's subscriber. The
  router routes `@/` keys as admin space; not measured, and not a ruling.
- Whether upstream zenoh admits a pinned self-signed certificate with name
  verification off as D9 uses it: measured on the listening side, not on the
  dialling side (section 5a, last paragraph).
- The memory and handshake time of D9's channel on the fixed-memory profile:
  measured on the kit at Round 3493 (section 3, D9).
- Whether an `open` for a peer the link-state graphs do not hold enters the peer
  table: ruled in D15, section 5a, and built there.

### 5a. Rulings (owner, 2026-11-01)

The owner's criterion ("cost ignored, the most correct long-term, textbook,
ultimate") is the one of D1 to D9 and of step 8, applied to the questions above
and to what the close-ingress atom still lacked. Each ruling names its model;
none is implemented by this section, and the work each leaves is listed after
them.

**D10. A listen intent is the passive form of `open`, not a new verb.** RFC 4271
section 8.1.2 gives the BGP peer two administrative start events, `ManualStart`
and `ManualStart_with_PassiveTcpEstablishment`: the same machine, started
either to dial or to wait for the remote's connection and never dial. D5 took
the first for `open`; the second is the passive form, spelled as the modifier
chunk before the peer that `reset` already uses for its generation
(`.../session/open/passive/<peer-zid>`; a zid is lower-case hex, so the word
cannot be taken for one). A passive intent admits an inbound session whose
proven zid (D1, D9) is the peer's and dials nothing; the machine reports
`passive` in the status read. A node with no intent for a peer admits or refuses
its inbound session as its accept policy already says, and a passive intent
neither widens nor narrows that. Two ends that both dial are the connection
collision `link_admission` already resolves (RFC 4271 section 6.8: compare
the two zids, keep the link the lower one opened), so this adds no new rule.

Built (Round 4049). The machine gains `Passive` and `PassiveUp` and the events
`manual.start_passive` and `inbound.established`; a passive peer arms no retry and
dials nothing, the peer's session is held under it, and its loss goes back to
`Passive` and not to `Backoff`. A dialling `open` of a passive peer is the other
start event and dials as well; a passive `open` of a peer already dialled changes
nothing, since the dialling intent is the stronger. The key reader of every
profile (`LifecycleKey`, `OpenKey`, `VerbKey`) has one tail reader, which admits
`passive` before the peer of an open and nothing else there. The control port
spells it `open passive <peer>`, the status read says `passive` for the waiting
state and `established` with the cause `passive` for a held session, and the
contract table has two cases, one taken and one refused by the permit, both
judged on the mode the opener was asked in. AP: the opener sends
`AddNodePassive`, the loop's peers wait, and an accepted session whose key proved
the peer's zid is claimed by the waiting peer (an unverified claim of the zid is
not). Fixed profile: `ConnectManager::open_node_passive`, and `inbound_sessions`,
which the slot node calls each tick with the verified accepted sessions' zids.
Witnessed by the machine, planner, manager and loop tests; not yet witnessed over
a real secure channel with a peer that connects in, which needs a verified
inbound session (carried).

Corrected and witnessed over a secure channel (the round that adds this
paragraph). On the fixed profile the session a waiting node opens is the
shell's, which accepted it, and the connect manager held no handle of it: a
`close` or a `reset` of a node held that way stopped or reset its machine and
left the session up, the status read counted no link for it, the end of a
session a dialling `open` had taken over (`PassiveUp` to `Established`) was told
to no machine, and the client node with a listener (`SlotClientNode`) did not
tell the manager of its accepted sessions at all. The manager now keeps the face
each such session is held as, counts it as the node's link, hands the shell the
order to end it when the machine lets go of it
(`ConnectManager::take_inbound_hang_ups`), and tells the machine of its end in
whatever state the machine is; both shells (`AdminCore`, `SlotClientNode`) report
their running proven sessions and end the ones let go of, through one pair of
functions (`slot_dial::report_inbound`, `slot_dial::end_released_inbound`). On
AP the loop held a waiting node's session only when it was accepted after the
intent; it now keeps every accepted session whose key proved its zid, so a
passive `open` that comes after the session holds it at once, as the fixed
profile's tick does. The AP witness is
`crates/wz-runtime-tokio/tests/it/files/passive_hold_over_mtls_e2e.rs`: two
loops over mutual TLS, the waiting node's lifecycle queries asked in process,
the hold and the status read, a reset (the next session held again, the same
generation ending nothing) and a close (the peer's next session admitted and
held by no machine), and a passive `open` after the session; the control is a
peer that claims a zid its key does not name, admitted over the same channel and
not held. The fixed profile's correction is witnessed by the connect manager's
tests; no fixed image has yet been run with a peer connecting in under a passive
intent.

**D11. One atom.** `session-close-ingress` stays one atom, PARTIAL while it has
residuals. A second atom would carry a second cargo feature gating the same
verbs, the phantom split of catalog invariant 1 that Round 3450 declined when
it lowered the grade instead; the per-verb features `lifecycle-close`,
`lifecycle-reset` and `lifecycle-status` are the MCU crate's size selectors of
one capability (6.10) and are not capabilities of their own. Round 2697 is the
precedent for lowering a grade when scope widens.

**D12. Authority is a function of the verified commander, per verb, default
deny.** Mechanism is separated from policy and each verb carries the least
authority it needs (Saltzer and Schroeder, 1975). The port `permits(verb)`
becomes `permits(verb, commander)`, where `commander` is the zid the link's key
proved (`peer_identity_verified`, D1), so a grant can name who may act as well
as, through the key expression, what it may act on. A fixed image states its
commanders in its declaration, per verb, as a compiled-in list of zids (a
`commander` role beside `peer` in `wz_node.py`); an image with none binds no
verb, which is today's default, and a wildcard commander does not exist.
`status` is a verb of its own: it reads and changes nothing, and it still needs
a permit because it reveals which peers a node holds. On the control channel
the authority is possession of the pipe (the process that starts a node owns
it, and a pipe proves no zid), so `HostPermits` stands and a node meant to be
driven that way is built with `control`. The Zephyr image has no pipe, so its
only authority is the in-band commander list. A locator target with no expected
zid (D7) is admitted only on a channel whose owner holds the pipe, never in
band.

The order of building it, because the in-band open of a fixed image is permitted
today by the write permit and a permit that denies an unproven commander would
break it before anything proves one: (1) the requester's proof reaches the
queryable, with no behaviour change; (2) the port becomes `permits(verb,
commander)`, default deny; (3) the `commander` role and the compiled-in lists;
(4) an image that binds the verbs. The authority of the heap profile is keyed on
the key expression alone and stays so until the owner rules whether it also
takes the commander.

Step (1) built (Round 4052). `QueryView::requester()` answers the zid the key of
the link proved, and `None` otherwise (a claimed zid is `source_info`'s and
proves nothing); the queryable registry hands every sink a `ProvenQuery` that
answers that zid (it wraps the view, so no literal of `BorrowedQuery` changes);
`SessionLinkActions::verified_peer_zid` is the session's answer, and the slot
profile's `SlotDispatch::on_event` says it to the process's observer before each
dispatch and clears it after. Nothing reads it yet. The heap profile's dispatch
does not say it yet; that waits for the ruling above.

Step (2) built (the round that files this paragraph). `LifecycleNode::permits` takes the commander, a
closed `Commander`: the owner of the control `Pipe`, a `Verified(zid)` the link's
key proved, or `Unproven`, and every transport says which it is (the control
port says `Pipe`, the in-band query says what `QueryView::requester` answers).
`Commanders` is the compiled-in list, one per verb, empty by default, and a zid
on the list of one verb commands no other; it names only a verified zid, so
`Pipe` and `Unproven` are on no list, and `PipeOr<P>` is the permit of a node
commanded over a pipe as well, which gives the pipe every verb and every other
commander to `P`. `HostPermits` is the pipe's alone now. Nothing about what a
node does today changed: the write permit (`WritePermit`, `ControlledOpener`) and
the heap profile's key authority judge every commander alike, which is what they
did, and an image that names its commanders gives `Commanders` in their place.

Step (3) built (the round that files this paragraph). A declaration names a
commander as `[[endpoint]] role = "commander"` with a `zid` and the `verbs` it
may command (docs/target-build-contract.md, section 5b). It is no endpoint the
node reaches, so it has no locator, holds no session and raises no budget; a
pair of a zid and a verb is declared once; and the validator refuses a commander
for a node with no `tls` router or peer, since only a secure channel proves a
zid. The generator emits `COMMANDERS_OPEN`, `_CLOSE`, `_RESET` and `_STATUS`,
each a list of sixteen-byte zids, only for a node that names one. No registered
node names a commander, so no generated file changed.

Step (4) is not buildable on the images that exist, and the reason is a missing
capability and not a missing zid. A commander is a zid a link's key proved, and
only the secure channel proves one (D1). The two admin images are over UDP: the
Zephyr admin node on lwIP (`deploy/zephyr-admin-node`) and the QEMU node
(`deploy/mcu-admin-node`) both accept datagrams from a router, and neither
holds a TLS listener. The TLS of `deploy/zephyr-admin-node` is the client
node's (`CONFIG_WZ_TLS` depends on the client role over Zephyr's sockets, and
`fixed_tls.rs` is the client's), and the socket stack has no listener of the
slot profile yet. A query that reaches such a node through a router is asked by
no proven zid, so the node would judge every query `Unproven` and deny every
verb, whatever list the build stated. An image that bound the verbs there would
be bound and unusable, and D14's witness (an open by zid on the built image)
could not pass. The order therefore has a step before (4): the admin node holds a
secure channel on its accepting side, which is the slot profile's TLS listener on
the lwIP stack; then (4) takes the lists from the build (the generated
`COMMANDERS_*` of a node declaration, or a text the image's configuration
states, read when the image is compiled so that a malformed list does not
build), and D14 follows. A node that already holds a secure channel and an
admin queryable has no image yet: the host slot node is a client with no admin
queryable.

The declared slot node binds the verbs since the round that adds this paragraph
(docs/target-build-contract.md, section 5b): a node whose declaration names a
commander registers one queryable more, `@/<zid>/client/session/**`, decided by
`lifecycle_verdict` over the store of its connect manager, for the zid the
link's key proved, by `Commanders` built from the generated lists. It holds the
secure channel on both sides: it dials `tls/` and may listen on `tls/`, so a
node it grants a verb to can hold the session that proves its zid. The
commander is one hop: through a router it is the router's key, and a grant to a
node behind a router is not used until that node holds a session with this one.
It is not the admin node (it answers no admin GET), so the order above stands
for the admin images.

The first two pieces of that channel are built and witnessed on the target.
Zephyr's sockets have a listener (`ZephyrTcpListener`), and the IP stack turns
what a secure listener completes into the stack's `tls/` link
(`IpStack::tls_acceptor`), which carries the zid the peer's key proved. The
witness is `deploy/zephyr-tls-loopback`, an image Layer Qz builds and boots
beside `deploy/zephyr-app`: under QEMU one thread plays a listener
(`TlsListener<ZephyrTcpListener>`) and a dial (`TlsDial<ZephyrTcpDial>`) over
the board's loopback interface, because the channel's arena has no lock. It holds
that a peer that is no secure channel is dropped and served no stream, that a real
peer is then taken with each end naming the zid of the other end's key, and that
a message crosses each way; a control that expects the wrong zid fails the
image. The witness found a limit of the stack that the admin node inherits: a TLS
server's first flight is five records, Zephyr's TCP keeps each segment as a
packet until it is acknowledged, and at the default of four TX packets the fifth
`send` failed, so the server was dropped before its Finished and the peer read an
end of stream (the dial reported only that the handshake was refused). The image
states 16 packets and 64 buffers; the admin node that takes the listener must
state at least as much. The admin node over
Zephyr's sockets is built and witnessed in the same lane.

The admin node is written once for every stack (`wz_session_mcu::slot_admin`:
`AdminCore` holds the connect manager, the admin declarations and the report;
`AcceptingAdminNode` takes its sessions through `Accept`, and lwIP's node is the
same core around its datagram listener). `deploy/zephyr-admin-loopback` is an
`AcceptingAdminNode` on Zephyr's sockets with no allocator, its sessions taken from
`tls_acceptor(TlsListener<ZephyrTcpListener>)` and its admin queryable registered
with `Verbs(StoreNode<Commanders>)`; the fixed-memory client node dials it over
`tls/` on the board's loopback interface. Layer Qz boots it and holds that the
admin node's accepted session is established with its peer verified, that the zid
the node observed on that live session is the zid of the client's key, and that
the node's verdicts for that zid are an answer for `status` (the one verb the list
names it for), a refusal for `close`, and a refusal of `status` for a zid nobody
listed. A control that lists another zid as the commander fails the image at the
status answer. The verbs are also asked the way they are used: the client
asks two GETs through its TLS session, `session/status/<peer>` and
`session/close/<peer>` under the admin node's zid, and holds what comes back. The
`status` its key is listed for is answered with a status document, and the `close`
it is not listed for is refused by name (`{"verdict":"refused",...}`), so the zid
the node decided by is the one the session's key proved and the step (1) plumbing
of the requester carries it through a real session on the target. The pair
discriminates both ways: a requester that arrived unproven would be refused the
`status`, and a node that took the requester for anyone would answer the `close`.
(A verb the build did not compile in is answered with nothing at all: the first
build of the witness bound `status` alone, and the GET for `close` came back
empty, not refused. It binds all four, as the fixed-profile image does.) Step (4) is
therefore built and witnessed for the commander list on a node of the sockets
profile.

The fixed-profile image binds the same assembly. The `zephyr-admin-node` crate takes the
sockets backend as the admin role of the fixed-memory profile (the feature
`fixed-admin`, `fixed_admin.rs`; the axes of `deploy/wz-config.toml` admit a peer
role beside the client, and the generated Kconfig and CMake follow). It takes a
session only through the secure channel (`CONFIG_WZ_TLS`, which the build requires
of it), and its commanders are stated by the build: `CONFIG_WZ_COMMANDERS_OPEN`,
`_CLOSE`, `_RESET` and `_STATUS`, each a comma-separated list of lowercase hex
zids, read when the image is compiled (`CommanderList`, so a text that is no list of
zids does not build) and empty for nobody. The Zephyr images state their
configuration in Kconfig, so the Kconfig strings are their declaration; the
`commander` role of `wz_node.py` is the declaration of the host nodes. The image
is built for the QEMU board by `overlays/qemu_admin_fixed_tls.conf`, with no
allocator (the no-allocator gate holds its build, `zephyr-admin-fixed-sockets`),
and Layer Qz boots it and runs a stock TLS 1.3 client against it
(`scripts/lib/admin_tls_probe.py`, OpenSSL through Python, with nothing of wz's):
the node completes the mutual handshake with a client it had never heard of, and
the certificate it presented is the key whose zid its READY line names. A control
that falsifies the announced zid fails the probe. The query transport through a
real session is witnessed on the loopback image above, which is the same node with
the same verbs; what no witness yet has is a session of a real router reaching the
verbs of the fixed-profile image, which is D14's witness on the kit.

Building it showed the arena the fixed client builds its host, factory and node
in (832 bytes, 960 asking, 1,792 over the channel) to be refused by the
no-allocator gate's row for that image, and the first reading was that the
connect manager's intent for a node nothing can dial yet (D15), its passive form
(D10) and its lists of commanders (D12) had outgrown it. That reading was wrong,
and the arenas were raised to 2,560, 2,688 and 3,584 on it (234aaf84f8) and put
back in the round that wrote this paragraph. The arena is sized by the limits of the build
(`CONFIG_WZ_LIMIT_*`, which the overlays state): the gate's stand-in build left
them at the crates' defaults, which need more than 2,432 bytes, and the board's
own build holds 832. Two facts stand from it. The assertion that holds the number
is evaluated when the node's code is generated, so `cargo check` does not see it
and only a build does; and the stand-in now builds with the overlays' limits
(`FIXED_CLIENT_LIMITS` in `scripts/lib/no_allocator_link_gate.py`), so the row
reads what the board holds. The mistake survived a push because no hosted lane
built the variants: Layer Qzk now builds every client image the way the kit
lane does, and it found the stack-bound contract's three line pins stale and the
asking image's bound at 4,324 bytes, over three quarters of its stack, which is
5,824 bytes now.

**D13. The Hello source is the scouting capability's to supply.** D3 gives the
directory three sources (the build-time declaration, scouting `Hello`, the
link-state flood), and a profile has the sources its build holds: AP has all
three, a fixed profile has the declaration and never the flood, since it holds
no routing graph. A `Hello` on a fixed profile needs a scouting receive there,
which is the cooperative engine's scouting work; this atom depends on it and
does not own it, so its completion no longer waits for it. When it lands, the
`Hello` is one more producer into the directory and the verbs do not change.

**D14. The witness on a built Zephyr image follows the image that binds the
verbs.** The two residuals are one step in one order. An image first binds
`Verbs` with a commander list (D12), because an image should not bind verbs
before it says who may use them; then the kit lane (`admin_node_verdict.py`)
gains the open by zid and the read of the admin root's `sessions[]` on that
image, built with room for one node and a declared hint for the peer the lane
runs. The lane's grammar change is the kit lane's file; this ruling is the
instruction for it.

Witnessed on the kit (2026-11-02, first part). `scripts/kit-lane.sh` has an
admin image, `zephyr-admin-fixed-tls`: the node of `fixed_admin.rs` on
the T2G board over Zephyr's sockets and the secure channel
(`overlays/t2g_admin_fixed_tls.conf` after `qemu_admin_fixed_tls.conf`, which is
not the QEMU board's alone). The build makes the router's key first and lists
the zid it names as the commander of `status` and of no other verb; the run
flashes the image, reads its certificate and READY line (the key of the
certificate must name the zid the line claims), has a stock `zenohd` dial it
with mutual TLS and the certificate as the root it pins, and asks the verbs
through the router's REST plugin: `status` is answered with a status document,
`close` is refused by name, and the control, a second router whose key is not
listed, is refused `status`. All held on the first two runs, and again on a
third against the pinned router (`zenohd` 1.10.2; the first two ran against the
lab's 1.10.0, and the kit lane's preflight now refuses a router that is not the
pinned version), with no `wz: FAIL` line; the node's own console reported one session and a stack peak
of 22,189 of 32,768 bytes. The requester the verbs decided by is the one the
link's key proved, on silicon, through a real router.

Witnessed on the kit (2026-11-02, second part): the open by zid and the read of
`sessions[]`. The image is built with a hint for a second peer
(`CONFIG_WZ_PEER_NODE_ZID` and `_LOCATOR`, read when the image is compiled and
declared to the node's directory at start as a permanent hint) and with the
router's key listed for `open` as well as `status`. The run starts that peer, a
second stock `zenohd` listening on the cable for `tls/` with the image's
certificate as the root it pins, and checks in order: before the open the admin
root of the image (`@/<zid>/peer`) lists the router's session and not the
peer's, so a hint dials nobody; the router's `open/<peer>` is taken
(`"verdict":"opening"`); and the admin root then lists both sessions, the second
with the link from the image's own port to the peer's `tls/` port, so the image
dialled the peer for its zid. The control of the first part stays (a router
whose key is not listed is refused `status`). Held on the first run and on the
repeat with the before-open check, against the pinned router.

The image's rows (2026-11-02). The stack gate read the image's worst chain of
direct calls at 35,272 bytes against the 32,768-byte stack the first runs had
used, which the kit's reading (22,189, then 22,949 once the node had also
dialled the peer) had not shown: the chain is a path the node takes when it
accepts or dials, and 19,104 bytes of it is one frame, `spawn_pump`, which
builds a session pump's future on the stack before it moves it into its task
cell (the client images do not reach it). The stack was first set to 47,104
bytes, a quarter free over that chain in units of 64, and sized to the chain and
not to the reading because the chain is what a path the run did not take can
still use. The frame was then taken away, not sized for: the pump's future holds
the session's event sink, and the sink the registries of pending queries and of
liveliness snapshots, which an image states the limits of; the admin node asks no
query and no snapshot, and it had left both at their defaults (16 and 8).
Stating them as zero in `overlays/qemu_admin_fixed_tls.conf` (the overlay both
the QEMU and the kit images build after) took the chain from 35,272 to 14,684
bytes, the reading from 22,949 to 13,608 (in three of three runs on the kit,
every step of the witness held) and the `.bss` by 27,504 bytes. The node's other
limits it does not use were then stated as the client images state theirs
(keyexpr bytes 128, locator length 32, static connects 2, queryables 2,
subscriptions 2, no inbound interests and no remote declarations, 4 peer key
aliases, 2 pending replies and finals): the chain is 9,588 bytes, the reading
7,744 (three of three runs, every step held), the `.bss` 298,391 bytes (385,207
before them) and the stack 12,800 bytes, a quarter free over the chain and 39
percent over the reading. The write of the connect endpoints (the config
subscriber) is a step of the kit run too: a third peer listens on the cable, the
router writes its locator as the image's endpoint (HTTP 200), the image dials it
with no zid hinted for it, reports the endpoint live in `status/connect`, and
its admin root lists the session; the peer opened by zid goes first, since the
image holds two sessions at most. Held on two runs with the limits above. The
task cells were sized for an application layer that carried 4.8 KB of pending-query
registries (12,288 bytes each, three of them); with the limits stated the pump's
future is under 1,024 bytes (a cell of 1,024 ran the whole witness on the kit),
the cells are 2,048 bytes, and the `.bss` is 267,671 bytes. The channel's arena,
which the node now reports (`tls arena: peak N of M bytes`) and the kit lane holds
to a quarter free, peaks at 45,304 of 98,304 bytes over a run that accepts a
router, opens a peer by its zid and dials a written endpoint; it is 65,536 bytes
now (31 percent free) and the `.bss` 234,903. The
image has a
stack-chain row, a text row (324,728 bytes) and a
resource row whose `latency_source` is `none`, a kind of row the resource gate
learned for an image that makes no claim about a round trip; the kit run is held
to the stack reading. Layer Qzk builds the image on the hosted runner as it
builds the client images.

**D15. An `open` for a peer the graphs do not hold enters the table.** An
intent is declarative state: a configured BGP neighbour exists whether or not
it is reachable, and a desired state in a reconciliation loop is recorded
before it is satisfied. The machine reports `Refused` with cause `no_locator`
in the status read, and a `Hello` or a hint learned later satisfies it with no
second open. The table is bounded, so a flood of opens is refused by `NoRoom`
and not by the opener's guess about reachability, and a `close` removes the
row. This replaces the refusal at the opener of step 6c.

Built (Round 4044). Both openers take the intent: `NodeOpener::open` and
`ConnectManager::open_node` on the fixed profile, `LinkstateOpener::ask` on the
AP, which sends the node with no locators when the graphs hold none. The open
vocabulary lost `peer_unknown` and `no_dialable_locator`, which were facts about
reachability and so about the status read, and gained `NotAZid` for a target
that is no zid (it reads as the key's `PeerNotAZid`). The wake-up is the host's,
since `Refused` leaves only on a start: the fixed manager starts a node waiting
in `NoLocator` when `confirm_locator` gives it a hint, and the AP loop does the
same when a discovery (a `Hello` or the flood) lands (`LoopPeers::locator_learned`).
A peer a build declares with a locator it cannot dial is still refused at start
(`DeclaredRefusal::Undialable`), since that is a defect of the build. The room
is refused as `NoRoom` on the fixed profile; on the AP the table's refusal is
the loop's and is logged, because the opener answers before the loop sees the
request (carried).

What the rulings left to build, in order, was D12 (the commander in the permit
port, the `commander` role, the image that binds the verbs) and D14 (the lane's
step on the image); both are built and witnessed, as the paragraphs under each
say. What is left of them is a question and a carried item: whether the heap
profile's authority takes the commander (D12 leaves it to the owner), and the
table-full refusal of an AP `open`, which is the loop's and logged (D15). D11
and D13 change what the atom is graded against and need no code.

What is measured of the one question left, upstream zenohd and D9's pinned
self-signed certificate: the reference router built at the pin, with mutual TLS
on and the device's self-signed certificate as its `root_ca_certificate`,
admits the device and refuses another device (`wz_fixed_memory_tls_zenohd_interop`,
which Layer Z runs; its fourth leg drives the verbs over the same channel). The
dialling side, a zenohd that connects to a device with name verification
off, is not measured.

### 5b. Rulings (owner, 2026-11-27)

The criterion of 5a, applied to the question D12 left and to what a command
crossing a router can prove. Each ruling names its model; the work each leaves is
built in the lanes after it, which this section records as they land.

**D16. One reference monitor decides every verb on both profiles.** The
reference monitor of Anderson (1972) over Lampson's access matrix (1971): one
function judges a request (subject, verb, object, context), every entry point
calls it (complete mediation), and it refuses by default (Saltzer and Schroeder,
1975, fail-safe defaults). The subject is the `Commander` D12 defined: the owner
of the pipe, a zid a link's key proved, a zid a sealed command proved (D17), or
nobody shown. The verb is the `Verb`. The object is the parsed
`LifecycleKey` (the peer, and the generation of a reset). The context is the
channel the request came over. The heap profile's authority, keyed on the key
expression alone until now, takes the commander: the two profiles keep one
mechanism and differ only in where the policy lives, a table compiled from the
node's declaration on the fixed profile, the same declaration's grants read at
run time on the heap profile. The pipe, the in-band query, the admin write and
the connect manager are entry points of that one function, and none judges a
request apart from it. Upstream's access control judges subjects (zids,
certificate names, user names, interfaces, link protocols) per message kind
against a default permission (`commons/zenoh-config/src/lib.rs` @
`pub cert_common_names: Option<NEVec<CertCommonName>>,`); this is that model
at the granularity of a verb, with a subject only a key can prove.

**D17. A command proves its commander end to end: object security.** A grant to
a node behind a router is unusable today, because a channel proves only the
next hop and the router's key stands for every commander behind it. The textbook
answer is security of the object, not of the channel (OSCORE, RFC 8613, over
COSE, RFC 9052): a command is a signed object, (verb, the commanded node's zid,
the object, a counter), signed with the commander's key, which the object
carries as its SubjectPublicKeyInfo, so the node derives the commander's zid
from the key it verifies (the zid of D1 is the first sixteen bytes of the
SHA-256 of that SPKI; a self-certifying name, as in SFS, with no certificate
authority). A counter per commander that only rises refuses a replay (the
replay window of RFC 8613, section 7.4). The router carries the object and
holds no authority of its own over it. A sealed command's commander is the
subject D16 judges, beside the commander a channel proves.

**D18. A witness runs on the image itself.** A behaviour of the fixed profile is
witnessed on the image that carries it, not only on a host process built from the
same profile. The same scenario is one test over a matrix of targets: the host
process, the Zephyr image under QEMU, the kit. Residue (c) of the close-ingress
atom closes on the Zephyr image; the host witness stays as the witness of the
profile's logic. That needs the image that holds a secure listener and binds the
verbs to its commanders, which is D12's step (4).

Order: D16 first (the port every later piece feeds), D17 beside it (its codec
and verification stand alone until D16's subject takes it), D18 beside both.

**D16 built.** One function decides every lifecycle request on both profiles:
`decide` over a `Request` of subject (the `Commander`), verb, object (the
peer, a reset's generation and the key the request arrived on) and context (the
`Channel`), answering a `Decision` that names its reason, permit or refusal
(`crates/wz-session-core/src/lifecycle_monitor.rs` @ `pub fn decide<P: Policy + ?Sized>`).
It refuses a verb the node does not bind, then reads the policy: the node's own
statement about its pipe, the grants of the verb (a grant names a zid a key
proved, and may be narrowed to a key expression the arriving key must lie in),
and last the write permission of the configuration, which names no subject and
stands only for the admin images that hold no secure channel (D12, step 4). The
policy is data behind `Policy`: the fixed profile's compiled `Commanders`
lists (`crates/wz-session-mcu/src/connect_manager.rs` @ `impl Policy for Commanders`),
`PipeOr` for a node commanded over a pipe as well, and the heap profile's
`HeapGrants`, read at run time in the declaration's shape `<zid>=<verb>[,<verb>...]`
with an optional `=<key expression>` (`lifecycle_monitor.rs` @ `pub fn parse(text: &str) -> Result<Self, GrantError>`;
the demo's `--session-commander`). `Monitor` is the one type both profiles judge
through: the policy and a `DecisionRecord` that every decision is written to
before it is answered (`lifecycle_monitor.rs` @ `let decision = decide(self.policy, bound, request);`).
The record is bounded on the fixed profile, the latest decisions and the count
of all (`crates/wz-session-mcu/src/decision_log.rs` @ `pub struct DecisionLog<const N: usize>`,
held by `StoreNode` and `ControlledOpener`), and the process's log on the heap
profile (`LogRecord`). `Commander::Sealed` names the commander a sealed command
proved (D17); nothing constructs it yet, and the lists judge it as they judge a
verified zid.

Every entry point reaches a verb through it. `LifecycleNode` no longer judges:
its `permits` became `monitor`, and `lifecycle_verdict` asks the monitor
first for every verb (`crates/wz-session-core/src/lifecycle_node.rs` @ `node.monitor().decide(node.binds(verb), &request).permits()`),
so the pipe (`control_port`), the in-band queries of both profiles
(`admin_fixed`, `lifecycle_query`) and the connect manager's store
(`StoreNode`) share it. `NodeOpening::permitted` became `monitor` too. The heap
profile's Push ingress decides with the zid the session proved
(`crates/wz-session-core/src/drive.rs` @ `subject: Commander::of_requester(proven.as_ref()),`),
and `SessionLifecycleAuthority`, which judged the key alone, is gone. The heap
profile's dispatch now says who asks: a hosted queryable is handed the query as
a `ProvenQuery` that answers the zid the asking face's link proved
(`crates/wz-runtime-tokio/src/router_forward.rs` @ `.and_then(|face| face.runtime.actions.verified_peer_zid());`),
which step (1) of D12 left open. An unproven or unlisted commander is refused
on the heap profile, a listed zid commands only its verbs, and both records
carry every decision (the tests beside each piece).

What remains. The admin write of the fixed profile (`ConnectControl::apply`,
the configuration's `connect/endpoints`) is still gated by the write permission
inside the parse and does not yet ask the monitor; it is the one entry point
left, and it waits on a ruling, because its object is a list of locators and not
a peer, so it is none of the four verbs as they stand. No test drives a lifecycle query over the wire through the heap dispatch
with a proven commander: the demo's end-to-end test reaches the node over plain
TCP and now witnesses the refusal, and a permitted close over the wire needs a
client whose TLS key names its zid. The heap profile reads its grants from the
command line in the declaration's shape, not from a node declaration file. The
Zephyr loopback image names a `Commander` where `lifecycle_verdict` now takes an
`Asker` (lane D18's file).

**D17 built.** A sealed command reaches the monitor as its commander on both profiles' in-band
entry points. The object travels as the lifecycle query's attachment, which a router hands on as
it received it (upstream's router clones the request body that holds it,
`zenoh/src/net/routing/dispatcher/queries.rs` @ `payload: msg.payload.clone(),`; wz's clones the
whole request, `crates/wz-runtime-tokio/src/router_forward.rs` @ `let mut carrier = request.clone();`).
One function reads it for both profiles (`crates/wz-session-core/src/sealed_command.rs` @
`pub fn claim<'v>(`): the object is verified against the node's zid, held to the verb, the peer
and the generation the key names, and checked fresh; then the monitor judges the request with
`Commander::Sealed`, and the counter is taken by an `Admission` the monitor asks only after a
grant permits the commander (`crates/wz-session-core/src/lifecycle_monitor.rs` @
`pub fn with_admission(self, admission: &'a dyn Admission) -> Self {`), before any effect, so an
object no grant permits takes no counter; a monitor given no admission refuses a sealed commander
(`Refusal::NotFresh`). A query whose object fails is refused by name, never judged as the link's
commander, and a node with no verifier refuses every query that carries an attachment. The heap
profile verifies in `LifecycleQueries::with_seal`; the fixed profile in `admin_fixed::FixedSeal`,
handed to the client's verbs by `VerbLegs::verify_sealed_with`, over ES256 by the TLS library's
PSA Crypto (`crates/wz-tls-mbedtls/src/es256.rs`, `wz_tls_es256_verify`), so it links no
`ring`. Across a restart the node uses OSCORE's echo (RFC 8613, appendix B.1.2): it draws one
when it starts, refuses a commander it holds no counter for with
`{"verdict":"refused","reason":"...","echo":"<hex>"}` until the repeated command carries it, and
a port may give back a persisted window instead (appendix B.1.1;
`crates/wz-command-seal/src/fresh.rs`). The format, the reply and the ports are
`docs/command-seal.md`. What remains: no host wires a verifier yet (the heap binding in
`wz-runtime-tokio` and the declared node of `deploy/host-slot-node` each construct their
`LifecycleQueries` or `VerbLegs` without one, and draw no echo), so the end-to-end case over a
stock zenohd, a commander behind a router whose own key no grant names, is witnessed at both entry
points with the router's zid as the link's proof and not yet over the wire; and stock zenoh's
`z_get` carries no attachment, so that witness needs a commander of wz's.

**D16 follow-up.** The three entries the paragraph above left are built.

The admin write is an entry point of the monitor. Writing the node's configuration is the
fifth verb, `Verb::Configure` (`crates/wz-session-core/src/lifecycle_node.rs` @ `Configure,`),
whose object is the node the written key names and the key itself
(`crates/wz-session-core/src/lifecycle_monitor.rs` @ `pub fn configure(asker: Asker<'a>) -> Self {`);
the value is no part of the object, since no grant is narrowed to a value and a record of
fixed size could not keep one, and the parse reads it only after a permit. A write arrives as
a sample, and a sample carries no proof of its writer, so it is asked by nobody shown over
`Channel::AdminWrite` (`Asker::admin_write`). The write permission is no longer a fallback
the function reads for every refusal: it is a grant of a verb to anyone, which a policy states
per verb (`Policy::grants_anyone`, `Grounds::GrantedToAnyone`), and the configuration's write
permission is the policy `WritePermission`, which grants `Configure` and nothing else. The
fixed profile's `ConnectControl::apply` decides every write through the monitor before it
reads the value and keeps the decision in a `DecisionLog` of its own
(`crates/wz-session-mcu/src/admin_host.rs` @ `let permitted = Monitor::new(&policy, &self.record)`);
the heap profile's three hosts of the config-write surface (the session's
`apply_admin_config_write` and the demo's peer and router) ask
`admin_write_permitted`, which decides the same request into the process's log
(`crates/wz-runtime-tokio/src/lib.rs` @ `pub fn admin_write_permitted(`). The admin images
keep working because their declaration states the grant: `ConnectControl::new(true)`, the
configuration's `adminspace.permissions.write`, is the grant of `Configure` to anyone, and
through `ControlledOpener` and `WritePermit` the grant of `open` to anyone, in
`deploy/mcu-admin-node` (`main.rs`, `fixed.rs`, `fixed_tcp.rs`), `deploy/zephyr-admin-node`
(`lib.rs`, `fixed_node.rs`, `fixed_tcp.rs`, `fixed_admin.rs`) and
`deploy/zephyr-admin-loopback`; none of them changed. A grant of `Configure` to a zid is
expressible (a grant narrowed to a key names the keys it may write) and permits nothing yet,
because no sample says who wrote it; that waits on the sample path carrying the proof of the
link it came over, as a query's does.

The heap profile reads its grants from the node's declaration. `--node-declaration <file>`
names the declaration a fixed node of the same policy is built from, and its `[[endpoint]]`
rows whose `role` is `commander` are the grants (`crates/wz-runtime-tokio/src/node_declaration.rs`
@ `pub fn commander_grants(text: &str) -> Result<HeapGrants, DeclarationError> {`), so one
declaration states the policy of both profiles. `--session-commander` is gone: no test needs
it, since the end-to-end tests write a declaration.

The end-to-end witness has its positive leg again
(`crates/wz-integration-tests/tests/it/files/wz_peer_session_lifecycle_query.rs`): the node
listens on TCP and on mutual TLS (`--tls-mtls`, the demo's `enable_mtls`), its declaration
grants `close` and `status` to the zid of a key the test makes, and a client that presents that
key (`--tls-connect-cert`, `--tls-connect-key`) and claims the zid it names reads the peer's
status and closes its session, whose face goes down. A key on no row of the declaration is
refused the same close over the same listener, and the refusal over plain TCP and the refusal
with no declaration stand beside it.

**D17 wired.** The hosts of both profiles verify a sealed command, and the end-to-end
case is witnessed over the wire through a stock zenohd whose own key no grant names.

The heap profile's verifier is `HeapSeal`, `SealedCommands<RingEs256, HEAP_SEALED_COMMANDERS>`
(`crates/wz-runtime-tokio/src/lifecycle_seal.rs` @ `pub fn lifecycle_seal_from_os_entropy(`):
the node's zid, ES256 by `ring`, which the TLS links the verbs need already link, and an echo of
sixteen bytes drawn from the OS when the node starts. It comes with `session-close-ingress`,
which now turns on `wz-session-core/sealed-commands` and `wz-command-seal`, so a heap node that
hosts the verbs always verifies. The window holds 64 commanders: it evicts none, so it must hold
every commander the declaration grants, and a declaration that grants more is refused when the
node starts, by name, rather than found out when a granted commander is refused for room; the
demo then hosts no lifecycle query, as it does when it has no entropy
(`crates/wz-ap-demo/src/runner.rs` @ `.with_seal(seal),`).

The fixed profile's declared node holds `static SEAL: FixedSeal<PsaEs256, SEALED_COMMANDERS>`,
where `SEALED_COMMANDERS` is computed when the node is built: the zids its declaration's
commander lists name, each once, so the window is exactly the commanders it may permit. It is
started with the node's zid and an echo from the TLS library's generator once the identity is
made, and handed to the verbs before their queryable is registered
(`deploy/host-slot-node/src/bin/declared_node.rs` @ `fn start_seal(zid: [u8; 16])`). The
node's `verbs` feature brings `wz-session-mcu/sealed-commands` and, beside the channel a
commander needs, `wz-tls-mbedtls/es256`; it links no `ring`. The node now says its record:
every decision of the verbs' monitor is a console line, `HOST-WZ-DECISION` and the record's line
in the words of D24, the subject `sealed:<zid>` for a sealed command.

The Zephyr admin image (`deploy/zephyr-admin-node`, `fixed_admin.rs`) does not verify one yet:
its in-band verbs are the admin node's `Verbs`, which take no verifier
(`crates/wz-session-mcu/src/admin_fixed.rs` @ `impl<N: wz_session_core::lifecycle_node::LifecycleNode + Sync + 'static> InBand for InBandVerbs<N>`),
so it needs `Verbs` to carry one as `VerbLegs` does, a change of `wz-session-mcu`. Its PSA
configuration already states what `PsaEs256` needs (`overlays/qemu_admin_fixed_tls.conf` and
`overlays/t2g_client_tls.conf`: `CONFIG_PSA_WANT_ALG_ECDSA`, `CONFIG_PSA_WANT_ECC_SECP_R1_256`,
`CONFIG_PSA_WANT_ALG_SHA_256`, `CONFIG_PSA_WANT_KEY_TYPE_ECC_PUBLIC_KEY`).

The witness is `crates/wz-integration-tests/tests/it/files/wz_sealed_commander_zenohd_interop.rs`.
The router dials the node over mutual TLS with a key of its own, so its own query is refused,
and the commander is a wz client of the router, since stock zenoh's `z_get` sends no attachment:
it seals each command with `wz_command_seal::seal` and a `RingSigner` over a key the test makes
and sends it as the attachment of the lifecycle GET. On the declared node (`zenohd_lane_fixed_`):
a listed commander's sealed `status` and `close` are permitted after the echo, and the record
says `sealed:<zid>`; the same object again is a replay; an unlisted key's object is refused by
the lists and takes no counter; and after the node restarts with the same provisioned identity, a
command sealed before and one carrying the old echo are refused with a new echo, and the repeat
carrying it is permitted. On the demo's peer (`zenohd_lane_heap_`), the first three, the record
read off its log. What remains: the admin image above, and the questions
`docs/command-seal.md` left for the owner, which 5c rules.

### 5c. Rulings (owner, 2026-11-28)

The owner delegated the questions 5b and `docs/command-seal.md` left open: rule on the structure
that is right for the long term and as the literature teaches it, cost not counted. Seven rulings
follow. None is built yet; the order of work closes the subsection.

**D19. The replay state is a recipient context per granted commander, made with the policy.** OSCORE
keeps the replay state of a sender in the recipient context, which exists before the first message
because it is established with the security context (RFC 8613, sections 3 and 7.4). A sealed
command's counter slot is therefore made when the policy is: one slot per distinct commander the
declaration grants, at build time on the fixed profile (as `SEALED_COMMANDERS` already is) and once,
when the declaration is read, on the heap profile. The table of free slots goes, and with it
`SealError::WindowFull`, the heap profile's bound of 64 commanders (`HEAP_SEALED_COMMANDERS`) and
its refusal at start: a commander with no slot is one no grant names, which the monitor refuses
before it asks the admission. No slot is evicted, as now.

**D20. Across a restart, the echo alone; no node persists its window.** RFC 8613 recovers a lost
replay window with the Echo option (appendix B.1.2, "Replay Window") and does not persist the
window; appendix B.1.1, which `docs/command-seal.md` and `crates/wz-command-seal/src/fresh.rs` cite
for a persisted window, is the sender's sequence number. A persisted window is also unsafe when the
storage is rolled back: a copy older than the last command taken accepts that command again, while
the echo refuses it whatever the storage holds. `Restart::Persisted`, `Freshness::persisted` and
`FixedSeal::start_persisted` go, and the citation is corrected. Appendix B.1.1 belongs to the
commander: a commander keeps its counter in nonvolatile memory in steps of K and starts above the
stored value (SSN2 = SSN1 + K + F), so it never needs a node to tell it its last counter.

**D21. Every reply to a sealed command whose signature verified is sealed by the node and bound to
the request.** In OSCORE the 4.01 that carries the Echo option is itself protected (RFC 8613,
appendix B.1.2), a response is bound to its request by the request's `kid` and Partial IV in its
additional data (sections 5.4 and 7.1), and an echo used for freshness must be integrity protected
(RFC 9175, section 2.3). The plain reply of today costs more than one round trip: a router that
forges the `"last"` of a replay refusal can move a commander's counter to the top of its range,
after which the node refuses every command that key seals, for good. So the node answers such a
request (permit, refusal, echo, last) with a COSE_Sign1 under its own key, whose zid is the `node`
the commander sealed for, with external data naming the request: the commander's zid and the
request's counter. The commander takes a reply only when the key's zid is that node and the external
data is its own request. A request refused before its signature verified (a malformed object, a bad
signature) is answered unsealed as now and carries no echo and no counter, as OSCORE answers its own
errors unprotected (section 8.2). A build that verifies sealed commands holds the key of its zid; a
build without one is refused when it is built.

**D22. `configure` is a sealed verb, and its sealed object carries the written key and the digest of
the value.** The monitor's object for a write stays the node and the key (D16 follow-up): a grant is
narrowed to keys, never to values. A signature is a different matter: an object that named the key
and not the value would let a router write another value under the commander's authority. A sealed
write therefore travels as a lifecycle query `configure` whose payload is the value and whose
attachment is the sealed object, with `configure` among the verbs and its object `[key: tstr, value:
bstr .size 32]`, the key as written and the SHA-256 of the value; the node checks the digest against
the payload before the monitor. A query and not a sample, because the sealed reply of D21 needs a
request to answer. The decision record keeps the first sixteen bytes of the digest, so a row of
fixed size still names what was written.

**D23. A grant to anyone is the preset of an image that proves no subject; an image that holds a
secure channel cannot state it.** Fail-safe defaults and least privilege (Saltzer and Schroeder,
1975): a node that can prove who asks grants by name. Upstream's `adminspace.permissions.write`
stays the preset of the images with no channel. On an image with a secure channel,
`Policy::grants_anyone` is refused when the image is built (by the capability check and by the
declaration's parser), and `configure` is granted to zids, proven by a sealed write (D22) or, for a
writer on a direct link, by the key that link proved: a sample carries the proven zid of the face it
arrived on, as a query does (`ProvenQuery`). The admin images with a TLS overlay move from the grant
to anyone to declared commanders.

**D24. The decision record is a stream in one vocabulary; a node's ring is its cache.** One table of
words in `lifecycle_wire`, written once for both profiles and every reader: the console line, the
heap log and any later reader. Not the `Debug` spelling of Rust's enums, which changes whenever an
enum does. The fields are `made` (the decision's sequence number), `subject` (`pipe`, `nobody`,
`link:<zid>`, `sealed:<zid>`), `verb` (the key's word: `open`, `open_passive`, `close`, `reset`,
`status`, `configure`), the object (`peer`, `generation`, `key`, the value's digest), `channel`,
`decision` (`permit` or `deny`) and `reason` (the grounds or the refusal in lower snake case). A
test pins the table. `made` lets a reader count the rows it missed; overwriting the oldest row and
counting all is the audit storage of Common Criteria FAU_STG.4 (prevention of audit data loss). The
rows a fixed node keeps are a build parameter (`CONFIG_WZ_DECISION_ROWS`, default 4), and their RAM
is a measured row of the image's size table.

**D25. One in-band entry type on the fixed profile, and it verifies.** Complete mediation: every
entry point that takes an attachment verifies it. `Verbs<N>` and `VerbLegs`
(`crates/wz-session-mcu/src/admin_fixed.rs`) become one type that holds the node, its name and a
verifier. The admin image (`deploy/zephyr-admin-node`, `fixed_admin.rs`) gets a window sized by its
declaration (D19) and an echo from the TLS library's generator, and joins the target matrix of D18
with the sealed scenario.

D19 and D20 are built (2026-11-28): `ReplayWindow<S>` holds a `Slot` per granted commander, made
by `FixedSeal::new` from the image's declaration and by `lifecycle_seal_from_os_entropy` from the
heap node's; `SealError::NoContext` names a key with no slot; `Freshness::started` is the one start,
and `fresh.rs` cites appendix B.1.1 as the sender's.

D24 is built (2026-11-28): the table of words is `crates/wz-session-core/src/lifecycle_wire/decision_words.rs`,
re-exported by `lifecycle_wire` (`verb_word`, `channel_word`, `grounds_word`, `refusal_word`,
`decision_word`, `reason_word`, `write_subject`), and `DecisionLine` writes one decision as
`made=<n> subject=<who> verb=<verb> [peer=<zid>] [generation=<n>] channel=<channel>
decision=<permit|deny> reason=<reason> [key=<key>]`, its test pinning every word and two lines byte for
byte. The fixed node's ring (`crates/wz-session-mcu/src/decision_log.rs`, `DecisionLog<N>`) keeps the
number each row was made under, `DECISION_ROWS` is `CONFIG_WZ_DECISION_ROWS` (default 4, handed to
cargo as `WZ_DECISION_ROWS`), and `session_slot_bytes.py` measures one ring as
`decision_ring_bytes` from the probe `WZ_DECISION_RING_BYTES`. The declared node's console
(`HOST-WZ-DECISION <line>`) and the heap profile's `LogRecord` (`lifecycle monitor: <line>`, numbered
per process) both write `DecisionLine`, and a `Commander` displays as its subject word. The table
has no `open_passive`: the monitor decides an open the same in either mode, so its record carries no
mode, and the key and the value's digest of a write wait on D22.

D21 is built on the heap profile (2026-11-28): `seal_reply` and `open_reply` of `wz-command-seal`
seal a reply's document with the node's key over the request `[commander, counter]` and open it
only under the key of the node the command was sealed for, a commander's `Sequence` moves past a
`"last"` only with a reply it opened, `LifecycleQueries` answers every command whose signature
verified with a sealed reply (`application/cbor`) and every one refused before it with the plain
document, and the heap node's sealed commands are made only with the key of its zid (its TLS
identity's), so one without it verifies none.

D21 is built on the fixed profile too (2026-11-28): `wz_tls_mbedtls::es256::PsaSigner` signs with
the key of the node's TLS identity through the PSA Crypto API's message signature
(`wz_tls_identity_es256_sign`; a generated identity signs with its own PSA key, a parsed one with a
volatile copy made for the call), `FixedSeal<E, K, N>` is a `SealHost` whose `start` takes the
key and refuses one of another zid (`SealStartRefused::WrongNode`), and `InBandVerbs` reads every
attachment with `claim_bound`: a command whose signature verified is answered with its document
sealed in `SEALED_REPLY` (the longest verb document, 1024 bytes, and `REPLY_OVERHEAD`), encoded
`application/cbor`, and one refused before it with the plain document. `claim` and `Claimed` are
gone. The Zephyr admin image and the declared host node start their `FixedSeal` with a
`PsaSigner` over the identity their secure channel proves, so a build that verifies sealed
commands cannot be built without the key of its zid, and one whose key is not a P-256 key stops at
start.

D25 is built (2026-11-28): `InBandVerbs<N>` is the one in-band entry of the verbs on the fixed
profile, holding the node, the name of its own queryable and the verifier that reads every
attachment (none given, or a build without `sealed-commands`, refuses it by name), and the
Zephyr admin image verifies with a window of `distinct_commanders` slots from its lists and an
echo from the TLS library's generator; the sealed scenario joins D18's matrix.

D22 is built in part (2026-11-28): `wz-command-seal` seals `configure` with the object `[key,
digest]` (`Object::Write`, `digest_of`, a key of at most `MAX_KEY_LEN` 128 bytes, so
`MAX_SEALED_LEN` is 375), `lifecycle_node::Command::Configure` carries the key and the value,
`claim_bound` holds a sealed write to the key it names and to the SHA-256 of the value before the
monitor (`SealRefused::NotTheValue`), `lifecycle_verdict` judges it with `Request::write` (the node
and the key; the digest recorded, judged by no grant) and applies it through
`LifecycleNode::configure`, a declaration grants `configure` to a zid, and a decision row keeps the
first sixteen bytes of the digest (`Decided::digest`, written `digest=<hex>` before the key, which
grows a ring row by the 17 bytes of an `Option<[u8; 16]>` before padding). Not built yet: the
`configure` word in `VERBS` and the key of the query, the effect on each profile
(`LifecycleQueries` and `InBandVerbs` bind `Verb::Configure` to no write path), and D23.

Order of work: D19 and D20 (one change of `wz-command-seal` and its two hosts), D24 (independent of
the others), D25, D21 (a signer on each profile: `ring` on the heap profile, the PSA Crypto API's
message signature with the identity key on the fixed one), then D22 and D23 together, since the
admin images of D23 keep a writer only through the sealed write of D22 or the proof a sample
carries. The kit row of D18's matrix runs when a board lane is free; it waits on no ruling.

## 6. The contract for every verb (step 8; A, B and D built, C in part)

Step 7e held the transports to one table for `open`. The other verbs of D6
(`close`, `reset <generation>`, `status`) and a node's own identity were not
on the table then, because the fixed-memory profile had no port for them. This
section is the design that closed it, written before the code so that the
owner could rule on the questions at its end (6.5). Steps A, B and D are built
and C in part (6.4); the port, the control channel and the in-band query now
serve all four verbs.

### 6.1 What exists, measured by reading the code

- The words of `open` are alloc-free and shared (`lifecycle_wire`:
  `OpenOutcome`, `RefusedReason`, `OpenVerdict`). The words of `close`,
  `reset` and `status` are not: `CloseVerdict`, `ResetVerdict`,
  `StatusVerdict`, `CloseOrder` and `SessionLinks` live in `lifecycle_query`,
  which needs a heap. Their `write_json` methods use only the text-out trait
  and `core::fmt`, so nothing in them needs the heap; the status document
  alone builds a `String` and escapes with `json::escape_into`.
- The heap profile answers through five ports (`SessionLifecycleAuthority`,
  `SessionDirectory`, `PeerMachines`, `PeerIntent`, `PeerOpener`) and a
  per-peer generation record of its own (a map behind a `RefCell`). Each
  verb's order of checks is written in its method: the permit, then the
  spelling of the peer, then (for `reset`) the spelling of the generation,
  then the effect.
- The fixed-memory profile has `NodeOpening` (open only), and a manager whose
  tables are static: the machines, the directory, a request queue an opener
  fills from outside the loop (`PeerStore.requests`, served by the next
  tick), and a mirror of the nodes held (`held`). `close_node` and
  `node_states` exist on the manager; nothing outside the loop can ask for
  them.

### 6.2 The structure

1. **One vocabulary.** Move the verdict types, `CloseOrder`, `SessionLinks`
   and the `write_json` methods of the three verbs into `lifecycle_wire`, and
   write the status document over the text-out trait with an escaper that
   allocates nothing. `lifecycle_query` re-exports them, as it does for
   `open`. The words of every verb are then written once.
2. **One function.** `Command` (`Open`, `Close`, `Reset` with its generation,
   `Status`) and `lifecycle_verdict(node, command, out)`, which is the
   order of checks above, written once, over one port, `LifecycleNode`:
   the permit per verb, `open`, `close` (a `CloseOrder`), the generation
   record (`take_generation(peer, generation)`, answering the latest taken
   when the generation is no later), the links, and the machines. The heap
   profile's four ports and its map become one implementation of
   `LifecycleNode`; `LifecycleQueries::answer` parses the key into a
   `Command` and calls the function. `open_verdict` becomes the `Open` arm.
3. **Parsers per transport.** In-band: the key parser that exists. Out-of-band:
   the line parser of `control_port` gains `close <peer>`, `reset <peer>
   <generation>` and `status <peer>`, each answered with the verb's JSON. A
   line that is no command keeps its error words.
4. **The node's own identity, out of band only.** In-band, the key names the
   node (`@/<zid>/<whatami>/session/...`), so it needs no verb. An agent
   driving a node through a pipe has no key, so `whoami` answers the node's
   zid, spelled as `z_id_to_string` prints it (the hex a wire capture of the
   node's InitSyn can be compared with, byte for byte; its length follows
   from the text). A role is not needed by the agent that asked for this and
   is left out. It is a query and changes nothing, so it is idempotent by
   construction and has no row of its own in the cases of D6. Asked of the
   agent's side on 2026-10-26: the zid alone is enough.
5. **The fixed-memory node's side.** Every request a node serves outside its
   loop reaches the loop as a typed request in the existing queue, and its
   answer is what the node knows without the loop, accepted and not
   completed, as `open` already is:
   - `close`: the request queue takes a close for a node held or asked for;
     the tick calls `close_node`. The verdict's `links` is read from the
     mirror, which becomes `(zid, links)` rather than the zid alone, so a
     node held by its zid says one link and one reached through an endpoint
     says what the manager counted. A node neither held nor asked for is
     `not_found`; a close already ordered is `already_closed`.
   - `reset`: a bounded record of `(zid, latest generation)` per node the
     store has room for, in the store. A generation no later than the latest
     is `duplicate`; otherwise it is taken and a close is ordered, and the
     machine connects again because the peer stays in the intent.
   - `status`: the mirror of node states and the planner's states, written
     as the heap profile writes them: `links`, `intent`, and one row per
     machine. What the agent that asked needs out of band is smaller, the
     one state word of each machine, to see that a session intent took
     effect (its application calls go through the node's own client
     interface); the in-band document stays the whole one, so the out-of-band
     answer is the same document and a reader may use only its machine rows.
6. **Capabilities, not defaults.** Each verb adds code to an image that has no
   spare flash, so by the rule that cargo features only add code each is an
   additive capability of the build (`lifecycle-close`, `lifecycle-reset`,
   `lifecycle-status`), and an image that binds none keeps today's size. The
   capability document lists what the build bound, as it lists `open`.

### 6.3 The table, extended

The cases of `lifecycle_contract` gain a verb column and rows for each verb,
on the same three rules: the answers are literal words, each request is made
twice, and a transport that cannot express a case says so by name instead of
being skipped. The rows:

- `close`: a held peer is closed with its links; the same close again is
  `already_closed`; a peer never held is `not_found`; a node that does not
  permit is refused and nothing is ordered; a text that names no zid is
  refused after the permit.
- `reset`: a first generation resets and the same one again is `duplicate`
  with the latest taken; a later one resets again; a generation that is no
  number is refused after the peer's spelling; the peer stays in the
  intent (a following `status` says so).
- `status`: a held peer reports its links, its intent and one row per
  machine; a peer the node knows nothing of reports none; the refusals.
- Cross-verb: `close` then `status` (the peer left the intent), `reset` then
  `status` (it did not).

### 6.4 Order of work

1. Step A (built, 6.6): the vocabulary into `lifecycle_wire` and the status
   writer over the text-out trait; the heap profile's tests are the witness
   and nothing else moves.
2. Step B (built, 6.7): `LifecycleNode` and `lifecycle_verdict`; the heap
   profile implements it; the rows for the three verbs run on the heap
   adapter. This proves the function on the profile that already has every
   effect.
3. Step C (built in part, 6.8): the fixed-memory store gains the typed
   requests, the link mirror and the generation record; the control port
   gains the commands; the rows run on the fixed node and on the process.
4. Step D (built, 6.9 and 6.10): the fixed in-band query serves the verbs
   (`Verbs`), the capability document lists the ones bound, and each verb is
   a capability of the build.

### 6.5 Decisions (owner, 2026-10-26)

- **The generation record's bound: refuse.** A heap node takes a generation
  even for a peer it holds no session with, so a retransmission after the
  peer returns closes nothing. A fixed node has a record per peer it has
  room for, and for a peer outside that room it refuses by `NoRoom`: the
  request is not taken and the sender learns why. At-most-once is the verb's
  whole reason to carry a generation (Birrell and Nelson, 1984), and an
  answer of `not_found` that took nothing would let a retransmission close
  the peer once more after it returned. The table is never grown and never
  evicts, since eviction breaks the same guarantee. The limit is written
  where the verb is: a session reached by a configured endpoint has no node
  row, so it cannot be reset by its zid on a fixed node.
- **The authority of an out-of-band channel: one permit per verb**, as the
  heap profile's authority has (least privilege, default deny). A channel
  that may open a peer is not thereby one that may close every session. The
  permit question widens from `NodeOpening::permitted` to a question per
  verb on `LifecycleNode` (step B).
- **The fixed in-band profile binds no new verb by default.** Each verb is a
  capability of the build (6.2 item 6), so an image chooses against its own
  flash budget and a default would only penalise the images that have the
  budget. The code lands with no image selecting it, and the choice is the
  image owner's.
- **The two items already filed in section 5** (a locator target with no
  expected zid, and the listen intent) stay the owner's.

### 6.6 Step A, built

The words of `close`, `reset` and `status` are in `lifecycle_wire` beside
those of `open`: `CloseOrder`, `SessionLinks`, `MachineReport`,
`CloseVerdict`, `ResetVerdict`, `StatusVerdict`, the verb names, `VERBS` and
`write_verbs_json`. `lifecycle_query` re-exports them, so no caller's path
moved, and `drive::RESET_VERB` is the same constant. Two things differ from
the sketch of 6.2:

- The status document is written from the rows it lists. `StatusVerdict::of`
  reads the intent and the count out of a slice of `MachineReport`, and
  `write_json(out, machines)` writes those same rows, so the two figures the
  document opens with cannot disagree with its list. The heap profile copies
  the rows a machine lends it into owned ones first and writes from the
  copies; a node with a fixed table builds the slice on its stack.
- The writer is `storage-profile` only, because the escaper it calls is, and
  both profiles that have a session tier select that feature. It takes any
  text-out sink and a test writes it into a fixed buffer, so it allocates
  nothing; the bytes are those the heap profile wrote before, which the
  existing `lifecycle_query` tests, unchanged, hold.

### 6.7 Step B, built

`lifecycle_node` (under `storage-profile`) holds the whole contract of the
four verbs once: `Command` (the peer and the generation as the text a
transport carried), the port `LifecycleNode`, and `lifecycle_verdict(node,
command, out)`, which writes the document through any text sink and returns
a `Verdict`. The order of checks is the same for every verb and is written
once: the node's permit for the verb, the spelling of the peer, for a reset
the spelling of the generation, then the effect. Where it differs from the
sketch of 6.2:

- The port is eight small methods, none of which checks a permit or spells a
  zid: `permits(Verb)`, `open`, `withdraw`, `order_close`,
  `take_generation` (answering `Taken`, `Duplicate { last }` or `NoRoom`),
  `links` and `read_machines`. The last lends the rows to a callback as one
  slice, so a node with a fixed table lends a slice of its own stack and the
  heap profile lends copies; the document's intent and count come from those
  rows.
- `LifecycleQueries::answer` parses the key into a `Command` and calls the
  function through `Asked`, the node of one query: the host's five ports and
  the parsed key, because the heap profile's authority judges a target. The
  four per-verb methods it had are gone. The heap body is a string for every
  verb now, since the function writes through a sink and no verb needs a
  fixed bound.
- `NoRoom` from `take_generation` is what a fixed node answers for a peer
  outside its room (6.5); the function turns it into a refusal, and a heap
  node never says it.
- The fixed profile's `open_verdict` and `NodeOpening` remain until step C,
  when the fixed node implements `LifecycleNode` and the open arm is the
  function's.

The table is extended in `lifecycle_contract::verbs`: nine sequences of
requests, each with the literal document of every request and the number of
times the node must be told to order a close, so that "a refused request
touches nothing" is a number. They are sequences rather than repeated
requests because the idempotency of these verbs is itself the sequence (a
close is `closing` and the same close again is `already_closed`). One case
differs by profile, and the table says so by name: a reset for a peer the
node holds nothing of is `not_found` and then `duplicate` on the heap
profile, and `NoRoom` on a fixed node with no room for that peer. The heap
adapter (`lifecycle_query` tests) conforms to all nine.

### 6.8 Step C, built in part

What the fixed-memory node holds for the verbs is in the store of its
connect manager (`PeerStore`), and `StoreNode` is the `LifecycleNode` over
it, so `lifecycle_verdict` decides on the fixed node what it decides on the
heap node. What was built and how it differs from the sketch of 6.2:

- **Behind the feature `lifecycle-verbs` of `wz-session-mcu`.** Measured on
  the Zephyr client images (`kit-lane.sh build`, stack gate on the ELF), the
  first version, with nothing gated, cost an image that binds no verb 352
  bytes of worst chain (6,956 to 7,308) and 1,988 bytes of flash. The
  feature takes the flags, the mirror's links and states, the record of
  generations, `reset_node`, `NodeDesk`, `StoreNode` and the permits out; with
  it off the chain is 6,956, 6,956, 7,108 and 7,448 bytes on the four client
  images, the parent's exactly, and the text is 4 bytes smaller. It is one
  feature for the three verbs; the split per verb is step D. The host node
  turns it on with its `control` feature.
- **One entry per node, not a queue.** A request made outside the loop
  becomes flags on the node's entry (`open`, `withdraw`, `closing`,
  `reopen`), and the manager's next tick carries them out in that order. The
  table is the size of the room the node was built with (`MAX_PEER_NODES`),
  because an entry exists only for a node that is held or was asked for, and
  those are counted against that room: no request is lost for want of a
  place. A close of a node that is not known makes no entry and answers
  `not_found`; an open after a close is taken again once the close has run.
- **The link mirror is `(zid, links, state)`.** A node row holds one session,
  so `links` is 0 or 1; a session an endpoint's dial reached is the
  endpoint's row and is not counted for a node. While a close or a reset is
  ordered and not yet carried out, the link counts as `closing`; a close
  takes the machine's row out of the status (the intent has left), a reset
  keeps it.
- **A reset is a verb of the manager** (`reset_node`): the session is hung
  up and told to the planner as down (`face_down` if it was up, a failed dial
  if it was not), so the machine waits and dials again. A test holds that it
  dials again after its wait and that a close does not.
- **The generation record is bounded and does not evict** (6.5): one place per
  peer up to the room, `NoRoom` for a peer outside it, and a peer already in
  it keeps its answer. The default build (`MAX_PEER_NODES` is 0) has no
  place, so every reset is refused by name, which the host process shows.
- **Permits per verb.** `LifecyclePermits` answers per `Verb`; `WritePermit`
  is the permit of a node whose only authority is the configuration's write
  permit, and it permits `open` and nothing else. Who may close, reset and
  read the status of a fixed node is stated by the image that binds those
  verbs, and none does by default.
- **The control port reads five commands** (`open`, `close`, `reset <peer>
  <generation>`, `status`, `whoami`) and answers `whoami` with the node's zid
  as the host spells it, `{"zid":"..."}`, when the host knows it. The host
  node answers all of them over its standard input; a node that binds only
  open (`OpeningOnly`) refuses the other three by name.
- **The table's cases on the fixed node.** `SessionCase` says which cases a
  node that holds one session per peer can be put in
  (`reachable_with_one_link_per_peer`); the two with two links to one peer
  are not run on it. A new case with one link says the same of a close, a
  repeated close and the status after them. The reset of a peer with nothing
  held is run twice on the fixed node, with room in the record and with it
  full.

The in-band query (6.9) and the split per verb (6.10) were built after this
step. Not built: the count of links a node reached through an endpoint holds is
not kept per node.

### 6.9 Step D, built in part: the verbs in band on the fixed node

The in-band transport of the fixed node reaches the same function. What an
image states of the verbs it serves in band is the type its admin queryable
is made with, as it was for `open` alone (decision D7): `InBand` is what the
queryable asks of it. Any `NodeOpening` is `InBand` and binds `open` only, as
before, and `NoOpening` binds nothing. `Verbs<N>` makes any `LifecycleNode`
`InBand` and binds all four; the node of a fixed image is
`Verbs(StoreNode::new(&STORE, permits))`, and an image that does not name it
carries none of its code.

- **Keys.** `VerbKey` (in `lifecycle_wire`, no allocator) reads
  `@/<zid>/<role>/session/<verb>/<peer>` for `open`, `close` and `status`
  and `.../reset/<generation>/<peer>` for `reset`. A chunk that names the
  node, the role, the generation or the peer is literal, as on the heap
  profile: a pattern is never a target of a verb, and a key that merely
  intersects one gets no reply from it.
- **The documents are the function's.** The leg writes
  `lifecycle_verdict` into the reply arena, so the permit, the order of
  checks and the words are the ones of every other transport. The capability
  document lists `close`, `reset`, `status`, `open`, in the heap profile's
  order, and says what the node knows and not whether the caller may use it.
- **Held to the table, at zero allocations.** `admin_open_query` (feature
  `lifecycle-verbs`) puts a store in each case's world with a test seam
  (`PeerStore::seed_node_for_test`), asks every request as a GET, counts the
  closes the node was told to order, and counts the allocations of each GET:
  none. It runs the cases the fixed node can be put in, and the reset of a
  peer with nothing held twice, with room in the record and with it full.
  Both patterns and the capability document have tests of their own.

### 6.10 Step D, the capability per verb

A verb is a capability of the build (the kind of switch that adds code): an image
takes the ones it needs and pays for those. `lifecycle-close`,
`lifecycle-reset` and `lifecycle-status` each turn on `lifecycle-verbs`, which
is the machinery they share (the store's entries for requests made outside
the loop, the mirror of each node's links, `NodeDesk`, `StoreNode`,
`LifecyclePermits`) and binds no verb by itself; a build names the verbs and
not it. What each gates:

- `reset`: the record of generations, `NodeDesk::take_generation` (without
  it a node has no place for any, `NoRoom`) and `ConnectManager::reset_node`.
- `status`: the mirror of each machine's state, `NodeDesk::read_machines` and
  the links read.
- `close`: the withdrawal and the reopen, and the manager's carrying out of a
  close. A close and a reset share the ordering of sessions closed, so
  either turns it on.

`LifecycleNode` gains `binds(verb)`: whether the build compiled the verb in.
`StoreNode` answers it from the features, and it permits only what it binds. A
transport serves only the bound verbs: the in-band query lists exactly them in
the capability document and gives a key of an unbound verb no reply, as for a
node with no opener; the function refuses an unbound verb it is asked anyway
by its own name. Held by tests that run for any subset (`binding` in
`admin_open_query`), and by a compile and clippy check of all nine subsets
(none, the machinery alone, each verb, each pair, all three).

Not built: a Zephyr image that binds `Verbs`, and who may close, reset and read
the status of a fixed image, which is still the image owner's. The cost of
binding one verb alone, against all three, is not measured, since no image
binds any: the next image that does should record its chain and flash for the
verbs it takes.

## 7. The session's own zid as a type (2026-11-18)

Step 1 was already landed when this note was written: the derivation and the
check of a peer's key (1a), the guard that keeps the verbs out of a build with
no secure channel (1b), and the channel on the fixed-memory profile (1b).
What follows is the session's side of D1, the zid a node presents for itself.

`SessionInitParams::zid` is a `SessionZid` (`wz_session_core::session_zid`):
one to sixteen bytes held by value, with no allocator, so every profile keeps
the same type. A length outside that range is refused once, where the
parameters are made, and the session never meets one: the C ABI's and the
cooperative engine's openers refuse a configured zid whose wire form is not
one to sixteen bytes, the demo refuses an operator's `--zid` before it opens a
session, and a board whose zid does not fit stops before it builds a node.
The checks further in that this made unreachable are gone: the advanced
publisher takes its zid from its session (`Session::zid`) and refuses none,
and the advanced subscriber's identity is `EntityGlobalId::of_session`, which
cannot fail. A zid derived from a credential (sixteen bytes) is a
`SessionZid` through `From<[u8; 16]>`.

The D2 guard's message now names the fixed-memory profile's channel
(`wz-tls-mbedtls`) instead of saying that profile has none.

A `SessionZid` is also never zero, as upstream's id is a non-zero `u128`. The
peer's zid a session records (`remote_peer_zid`, and the accept cookie that
carries it) is a `SessionZid`: an INIT whose zid is zero is
refused where it is parsed (`InboundParseError::InvalidZid`), as zenoh's
decoder refuses it. The C ABI engines state their zid as one
(`SessionEngine::session_zid`, with the padded form derived from it), so the
advanced subscriber's host has no zid to refuse either, and the storage
services take their stamping zid as one.

The multicast and scouting parameters' zids are typed too:
`MulticastParams::zid` is a `SessionZid` and so is every member of the group
peer table, and `ScoutParams::zid` is an `Option<SessionZid>` (a Scout names
its asker optionally). A participant refuses a JOIN, Scout or Hello whose zid
is out of range or zero where it reads it (`decode_join_named`,
`parse_scouting`, `decode_scouted_hello`), and a scouted Hello holds the zid
it checked (`ScoutedHello::zid`). zenoh-c's `z_scout` and the Rust API's
`scout` name no asker whatever the config states, as upstream's scout writes
`zid: None`; a node's own autoconnect scout still names the node, which a wz
responder's self-echo gate compares. zenoh-pico's `z_scout` names the id its
config states, read as its open reads it and refused with the open's
`Z_EINVAL`, and nobody when it states none, as pico's `z_scout` does.

An observer is not a participant: a capture of a peer that sends a zero zid
must still dissect. The refusal therefore lives in the participant's entry
points (`parse_inbound*`, `parse_scouting`), and the passive reader uses the
lenient parse (`parse_inbound_observed`) and reports the frame on its row
(`PassiveFrame::names_no_zid`) instead of failing the capture. A scouting row
does the same (`ScoutingDatagram::names_no_zid` in `wz-capture`).
