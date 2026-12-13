# The shared-memory transport

How a payload in shared memory crosses a link of wz without its bytes being copied: the contract
upstream's transport keeps at the pin, the state machine and the wire wz carries it with, the rules
by which it falls back to the bytes, the build switches, what is built today, and the stages left.
The summary of the slice in the API seam is `docs/zenoh-api-on-the-engine.md`, Z7t; this note is the
design it points at. Every upstream reference is written `path` @ `needle` against the pinned tree.

## 1. The contract, at the pin

### 1.1 Negotiation (unicast)

Shared memory is agreed per transport, in the establishment, by the `Shm` extension of the four
messages (`io/zenoh-transport/src/unicast/establishment/ext/shm/auth.rs` @ `pub(crate) struct InitSyn {`):

| message | what the extension carries |
|---|---|
| InitSyn | the initiator's (Alice's) auth segment id |
| InitAck | the challenge Bob read from Alice's segment, and Bob's auth segment id |
| OpenSyn | the challenge Alice read from Bob's segment, and Alice's handoff counters |
| OpenAck | Bob's handoff counters |

Each side proves it can map the other's segment by echoing a value only the segment holds. Both
commit only at the Open phase: an OpenSyn whose challenge does not match is refused
(`io/zenoh-transport/src/unicast/establishment/ext/shm/auth.rs` @
`bail!("{} Challenge mismatch: refusing the SHM proposal", S);`), an OpenAck that answers no offer is
ignored (`io/zenoh-transport/src/unicast/establishment/ext/shm/auth.rs` @ `async fn recv_open_ack(`),
and a segment that cannot be opened at the Init phase leaves the step plain. The handoff counters are
a back-pressure ledger per priority: a sender counts the buffers it handed a receiver and the
receiver counts them back as it maps them
(`io/zenoh-transport/src/unicast/establishment/ext/shm/handoff.rs` @
`pub struct TxHandoffStorage(HandoffConfig<TxHandoff>);`).

### 1.2 Multicast

A group negotiates nothing. Upstream builds its Join with no shared-memory extension
(`io/zenoh-transport/src/multicast/link.rs` @ `ext_shm: None,`) and treats every member as able to
read any protocol (`io/zenoh-transport/src/common/shm/interop.rs` @
`pub struct MulticastTransportShmConfig;`). A member whose session has a shared-memory context (its
configuration enables shared memory) maps every message it sends for that partner, a buffer to its
descriptor and a large payload to a copy, with the handoff counters disabled
(`io/zenoh-transport/src/multicast/tx.rs` @ `&TxHandoffStorage::new_disabled(),`), and maps every
descriptor it receives back into a buffer
(`io/zenoh-transport/src/multicast/rx.rs` @
`&RxHandoffChannel::Disabled, // Multicast transport is unreliable, so it don't support SHM handoff`).
A member with no context maps nothing on either side: it sends a buffer as its bytes, and a
descriptor it receives is handed up unmapped, in the place of the data. wz's member refuses such a
message instead, as it refuses a descriptor on any link that did not negotiate shared memory
(section 4, rule 5): neither crate hands the data to that member, and wz does not hand it the
descriptor as data either. This is the one difference the differential holds by name.

### 1.3 The wire

A buffer in shared memory is a slice of a payload `ZBuf` whose kind is a pointer into shared memory.
On the wire that slice is `ShmBufInfo` (`commons/zenoh-shm/src/lib.rs` @ `pub struct ShmBufInfo {`):
the length of the data, the metadata segment and the slot in it that names the chunk, and the slot's
generation, each as a variable-length integer
(`commons/zenoh-codec/src/core/shm.rs` @ `impl<W> WCodec<&ShmBufInfo, &mut W> for Zenoh080`). The body
of a Put, a Query, a Reply or an Err that carries such a slice says so with the unit extension `Shm`,
id 2 with the mandatory bit, so that a node that does not read shared memory refuses the message
rather than reading a descriptor as data (`commons/zenoh-protocol/src/zenoh/put.rs` @
`pub type Shm = zextunit!(0x2, true);`).

### 1.4 Sending

At the link, per transport that negotiated shared memory, each message is mapped for its partner
(`io/zenoh-transport/src/common/shm/interop.rs` @
`pub fn map_zmsg_to_partner<ShmCfg: PartnerShmConfig>(`, called from
`io/zenoh-transport/src/unicast/universal/tx.rs` @ `crate::common::shm::interop::map_zmsg_to_partner(`):

- a slice that is a buffer of shared memory goes as its descriptor when the partner reads its
  protocol, and as its bytes when it does not;
- a slice of plain bytes at least `message_size_threshold` long is copied into the provider of the
  transport and sent as a descriptor (the implicit optimisation,
  `io/zenoh-transport/src/common/shm/interop.rs` @ `fn wrap_in_place<const ID: u8>(`), for the
  categories the configuration lists (`io/zenoh-transport/src/common/shm/interop.rs` @
  `pub struct ShmOptimizationPolicy {`: put, query, reply; an Err reply follows `reply`), and only
  when the provider is ready;
- anything else goes as it is.

A message delivered inside the node (to a subscriber or a queryable of the same session) passes no
link and is not mapped: the application gets what was given.

### 1.5 Receiving

Before a message is routed, every slice that is a descriptor is mapped back into a buffer by the
reader of the process and the receipt is counted on the handoff
(`io/zenoh-transport/src/common/shm/interop.rs` @ `pub fn map_zmsg_to_shmbuf(`, called from
`io/zenoh-transport/src/unicast/universal/rx.rs` @
`if let Err(e) = crate::common::shm::interop::map_zmsg_to_shmbuf(`). The application receives the
buffer itself (`ZBytes::as_shm` is `Some`).

### 1.6 Configuration

`transport/shared_memory`: `enabled` (true), `mode` (`lazy`; `init` initialises the subsystem at the
open), and `transport_optimization`: `enabled` (true), `pool_size` (16 MiB), `message_size_threshold`
(3072) and `messages` (`["put", "query", "reply"]`). The provider of the implicit optimisation is the
transport manager's (`io/zenoh-transport/src/common/shm/shm_context.rs` @ `pub struct ShmContext {`),
and it is the one `Session::get_shm_provider` hands out.

## 2. What wz has

| piece | where | what it is |
|---|---|---|
| descriptor, body marker, establishment codecs, `ShmAuthDispatch` | `wz_session_core::extshm` | the no_std half: the wire and the state machine of section 3, and the seams `ShmSendBuffer`, `ShmReservation`, `ShmResolver`, `ShmHandoff` |
| receive state of a registry | `wz_session_core::extshm::ShmReceiveState` | the negotiated flag, the resolver, the handoff, the drop counters, the un-swap of a Put, a value and a reply |
| auth segment and handoff counters | `wz_shm_host::shm_auth_segment` | the transport's own segment and the counters; their poll runs on the reactor of `shm_buffer` |
| the engines' buffers | `wz_shm_host::shm_buffer` | the one send buffer over `zenoh-shm`'s `ShmBufInner` (`ShmBuffer`), the owner of a buffer a provider of the process issued (`IssuedBuffer`), which keeps that provider while a receiver still holds the buffer, and the transport's copy (`transport_copy`) |
| the reader of the process | `wz_shm_host::shm_reader` (`ShmReaderResolver`) | `zenoh-shm`'s `ShmReader` over a `ShmClientStorage`, as the engine's `ShmResolver`: what every session reads a descriptor with, the engine's, the C ABI's (whose client storages are `ShmClientStorage`s of `ShmClient`s, as zenoh-c's are) and the top crate's |
| the router's relay pass | `wz_runtime_tokio::shm_relay` | holds the chunks of a message while it is routed and re-expresses them per face |
| `zenoh-shm` | `crates/wz-zenoh-shm` | upstream's crate, by its name and surface: the segments, metadata, watchdog, providers (the Rust API's and the C ABI's `z_shm_provider_*`), buffers, and the reader and client storage of the process |
| the top crate's holder | `zenoh::api::shm::transport` (`crates/wz-zenoh/src/api/shm.rs`) | a `ZBytes` slice as the holder of the engine's `ShmBuffer`, handed back to a receiver of the session as itself, and `Promoter`, which asks for the engine's `transport_copy` of a put, a query value and a reply into the session's provider; its sessions read with the reader of the process, and a received buffer is handed to the application as the `ZShm` it is |
| what a session applies itself | `wz_capi_core::session_defaults` | `ShmInit` (the subsystem made at the end of every open, a node's as well, `init_shared_memory`) and `ShmPromotion` (which payloads are copied, the one decision the top crate and the C ABI take) |

What crosses a link without a copy, by path (registry = the registry of faces, node = a router node):

| path | send | receive |
|---|---|---|
| put, unicast | registry and node | registry and node |
| put, multicast group | registry (`publish_shm_on_group`) | registry |
| value of a get | registry and node | registry and node |
| reply | registry and node | registry and node |
| error reply | its bytes (section 4, rule 7) | its inline bytes |
| implicit optimisation, top crate | put, value of a get, reply; registry and node | - |
| implicit optimisation, zenoh-c ABI | `z_put` and `z_publisher_put`; registry and node | - |

Upstream's own `shm` test file passes 10 of 10 against the patched graph (`docs/z8-expected.tsv`).

### 2.1 The owner's reference of a put that consumes its buffer

A receiver is handed a buffer it may write exactly when the header counts one reference, its own
(`commons/zenoh-shm/src/lib.rs` @ `fn is_unique(&self) -> bool {`; the conversion,
`commons/zenoh-shm/src/api/buffer/zshmmut.rs` @ `impl TryFrom<&mut zshm> for &mut zshmmut {`).
Upstream's codec takes one reference for each frame that names the buffer
(`commons/zenoh-codec/src/core/zbuf.rs` @ `unsafe { shmb.inc_ref_count() };`), and the
message that held the owner's is let go of by the application's thread once it is pushed, while
the transport's own task writes the frame (`io/zenoh-transport/src/common/pipeline.rs` @
`fn try_pull_deep(&mut self) -> Pull {`). By the time a peer reads the frame the owner's
reference is almost always gone, and the one peer of a put sees a buffer it may write.

A wz session can write the frame on the sender's own thread, inside the put (a quiet link under a
paced window, `lease-beside-read`). A put that took one more reference for the frame and gave the
owner's back after it then leaves the header at two while the peer reads it. So a put whose
caller gave the buffer up (`IssuedBuffer::into_send_handle` of the owner's last `Arc`) consumes
it: the owner's reference is moved into a frame rather than copied beside it.

- Under the take that decides the put, the engine counts the references the put's legs may take:
  each face its legs go to, each group its group legs go to, and one for the session's own
  subscribers when one of them matches the key then (`Session::plan_shm_uses`). Every form of
  the session's locks plans so, whichever lock its legs are sent under. A face is read by
  the rule the legs walk the faces by: where the legs are sent under the session's lock, the faces
  found up that the put's reach takes (`up_wires_on`); where the take lets the session go first,
  the set it read (`leg_goes_to`), and a set of the faces reached that names a
  place it has no word for stands for every face, and then the legs, and so the count, go to each
  face whose link is up, and to no face whose link is not. A face is counted only when
  its leg sends the descriptor: the face's tables are stamped with what its link negotiated and
  the protocols its peer's reader resolves, and the count reads them by the rule the leg reads
  its link by (`extshm::admits_protocol`), so a face sent the bytes holds back no reference and
  the last receiver holds the buffer alone however the faces are made up.
- The buffer takes all but one of them at once, before any frame is written
  (`ShmSendBuffer::plan_receivers`), and holds them with the owner's. A receiver that lets go
  early then never brings the header to none while a later frame still names the buffer, which
  would hand the chunk back to its provider.
- Each leg is handed one of those references and takes none of its own; a frame not sent gives
  its reference back to the plan, and the next leg is handed it. The view the session's own
  subscribers share is handed one in place of its own. When every planned reference is handed,
  the owner's is among them, and the last receiver holds the buffer alone.
- What the plan did not hand goes back to the header when the owner's value drops. A value
  whose owner's reference was handed on drops without giving it back
  (`ShmBufInner::hand_over_reference`). The record that keeps the provider for the receivers
  (`Orphan`) holds no reference: it names the buffer and holds the provider, so the move leaves
  nothing that keeps the buffer alive.
- A subscriber of the session declared after the put was decided is not handed it once the plan
  holds nothing for it. A buffer its owner still holds, a put the router speaks for, and a put no
  take decided plan nothing: each reference is taken as its frame is, as before.

## 3. The state machine of the establishment, as wz runs it

`ShmAuthDispatch` (`crates/wz-session-core/src/extshm.rs`) is installed on a session that offers
shared memory; a session that does not install it offers nothing and answers an offer plain.

Initiator:

1. `send_init_syn`: the extension with its auth segment id.
2. `recv_init_ack`: with no extension the acceptor made no offer and the session goes on plain. An
   extension is an offer, and the offer is recorded before it is checked; a body that does not
   decode, a challenge that is not the initiator's own, or a segment of the acceptor's that cannot
   be mapped leave the initiator with nothing to propose.
3. `send_open_syn`: the acceptor's challenge and the counters the initiator leased (`Disabled` on a
   link that is not reliable, where a lost datagram would never be counted back), only when the
   initiator has something to propose.
4. `recv_open_ack`: an extension from an acceptor that made no offer is ignored. After an offer, an
   OpenAck the initiator cannot honour refuses the link (`ShmAuthError`): it proposed nothing (the
   segment was not mapped), the body does not decode, or the counters cannot be opened. Otherwise
   the session is negotiated and its receive state is stamped so.

Acceptor:

1. `recv_init_syn`: an extension that does not decode, or a segment that cannot be mapped, is
   ignored and the session goes on plain; this step never refuses the link.
2. `send_init_ack`: the initiator's challenge and the acceptor's segment, only when the initiator's
   segment was mapped.
3. `recv_open_syn`: an OpenSyn with no extension, or one over a segment the acceptor never mapped, is
   ignored. Otherwise a body that does not decode, a challenge that is not the acceptor's own, or
   counters that cannot be opened refuse the link.
4. `send_open_ack`: the acceptor's counters, only when it accepted the OpenSyn (upstream sends it
   whenever the extension is engaged; wz's acceptor that refused stays silent); the session is
   negotiated.

The negotiated flag is restamped on the receive state of every registry of the session
(`ShmReceiveState::set_negotiated`), and a descriptor that arrives on a session that did not
negotiate is refused and counted, never mapped and never handed up as data.

## 4. When a buffer goes as its bytes

The rules, each of which is a copy and never a loss:

1. The link did not negotiate shared memory: a buffer goes as its bytes (`ShmSendHandle::bytes`).
2. The partner's reader does not take the buffer's protocol (`shm_admits`): its bytes.
3. The implicit optimisation finds the provider not ready, the payload under the threshold, or its
   category not listed: the payload goes as it is.
4. A router routes a descriptor it holds no chunk for: the message is dropped and counted, as
   upstream drops one it cannot map; a face that does not read shared memory is sent the bytes of
   the chunk the pass holds.
5. On receipt, a descriptor that does not resolve drops the message and is counted; the descriptor
   is never handed up in place of the data.
6. A subscriber or a getter of the same session is handed the buffer the application gave, and for
   a payload the implicit optimisation copied, the bytes it was given, as upstream (which maps at the
   link) does.
7. An error reply goes as its bytes, whatever its payload is. Upstream's codec writes the payload of
   an Err flat (`commons/zenoh-codec/src/zenoh/err.rs` @ `let bodec = Zenoh080Bounded::<u32>::new();`),
   so a buffer that upstream maps into an Err leaves as its data in line, with the marker set and
   the buffer counted on the sender's handoff
   (`io/zenoh-transport/src/common/shm/interop.rs` @ `handoff_transaction.on_tx(shmb.into());`),
   and the receiver, which reads a slice in line, maps nothing and counts nothing back
   (`io/zenoh-transport/src/common/shm/interop.rs` @ `if zs.kind == ZSliceKind::ShmPtr {`). wz
   sends the bytes without the marker: the receiver reads the same value, upstream's or wz's, and no
   count is left owed on the ledger of the link. An Err that arrives with the marker is read in line.

wz promotes per session and not per link: `Promoter` copies a put, the value of a get or a reply
into the provider when some peer of the session could read it (`has_shm_peer`), and the engine then
sends the descriptor to each face that negotiated shared memory and the bytes to the others, which is
upstream's result per link. A reply to a query of the session itself is not copied. The copy is the
transport's and not the application's (`transport_copy`, a `ShmBuffer` whose `ReceiverView` is
the bytes): its `ShmSendBuffer::receiver_view` answers none, and every place the engine hands a receiver of the
sending session a buffer (its own subscribers, queryables and getters, on the registry and on a
node) hands the bytes instead, which is rule 6 by one mechanism. What per session costs is a copy
that a face without shared memory is then sent the bytes of, where upstream would not have copied
for that link.

## 5. Build switches

| crate | feature | what it carries |
|---|---|---|
| `zenoh` (wz-zenoh) | `shared-memory` | `zenoh-shm`, the adapter, the engine's handshake (`wz-capi-core/session-extshm`) |
| `zenoh` (wz-zenoh) | `unstable` with `shared-memory` | the provider of the session (`get_shm_provider`) and `Promoter`; the two keys of the optimisation it acts on |
| `wz-capi-core` | `transport-shm`, `session-extshm` | the data path, and the handshake with the reader of the host |
| `wz-runtime-tokio` | `transport-shm`, `session-extshm` | the relay pass, and the engine's use of the two crates below |
| `wz-shm-host` | default, `session-extshm` | the buffers and the reader of the process; with the feature, the auth segment and counters |
| `wz-session-core` | `transport-shm`, `session-extshm` | the descriptors and the receive state, and the establishment codec |

A build without them offers nothing in the handshake, answers an offer plain, and refuses a message
that carries the mandatory marker.

`mode`, `message_size_threshold` and `messages` are a session's keys (`SESSION_HONOURED_KEYS`): the
reader reads them, the open plan compiles them into the session's `SessionDefaults`, and every
session that publishes through the engine decides by that value. Whether a session acts on each is
its own build's fact, asked with `key_state(path, SessionReach)`:

| session | `mode` | `message_size_threshold` | `messages` |
|---|---|---|---|
| top crate, `shared-memory` and `unstable` | acted on | acted on, for a put, a query value and a reply | acted on |
| top crate, `shared-memory` alone | acted on | unmapped: refused by name when not the default (D6) | unmapped, likewise |
| zenoh-c ABI, shared-memory arm with the unstable API | acted on | acted on, for a put, a query value and a reply | acted on |
| a build without shared memory | inert, as upstream's built so | inert | inert |

The C ABI's copy goes, through the engine's `shm_buffer::transport_copy`, into the session's own
provider (`z_obtain_shm_provider`'s), which the first large message asks for and so starts making; that message and every one while it is made go as
bytes, as upstream's do. A put, a get, a querier's get, a publisher's put and a queryable's Put
reply each decide through `SessionShm::promote` (`crate::shm::Promotion` for the entities, which
are used without the session handle). Neither API copies an error reply: upstream's transport
copies one under `reply` (`io/zenoh-transport/src/common/shm/interop.rs` @
`ResponseBody::Err(b) => {`), and its codec then writes the payload in line, so the receiver reads
the same bytes (section 4, rule 7). The top crate's copy goes into the provider of its session
(`Promoter`). Both are `zenoh-shm`'s providers, both copies are the engine's one `transport_copy`,
and the decision they copy by is one.

## 6. One shared-memory system per process

The process holds two implementations of upstream's segment protocol: the family crate `zenoh-shm`,
whose types the application holds, and the engine's (`shm_provider`, `shm_backend`,
`shm_posix_backend`, `posix_shm`, the segment watchdog of `shm_watchdog`), which the C ABI
allocates from. They agree on the segments, the metadata slots, the reference counts and the
descriptor, so a buffer of either is carried by the engine through the seams of section 2 and never
converted. That is correct, and it is still two of everything: two metadata storages and two
watchdogs in a process that uses both APIs, and every repair of the protocol (a reference count, a
generation check, a watchdog race) to be made twice. The reader is already one (step 2 below).

The structure this ends in is upstream's own: one implementation of segments, metadata, watchdog,
provider, reader and client storage in the process, and it is `zenoh-shm`, because that crate carries
upstream's name and surface and is the one an application and an ecosystem crate link (one crate per
package name in a graph). The transport keeps what upstream keeps in its transport and not in
`zenoh-shm`: the auth segment, the handoff counters and the relay pass. The engine's seams
(`ShmSendBuffer`, `ShmResolver`) then have one implementation each, over `ShmBufInner` and
`ShmReader`, owned by the engine behind `transport-shm`; the top crate's adapter becomes that
implementation, and the C ABI's provider (`z_shm_provider_*`) becomes `ShmProvider` over the POSIX
backend, as zenoh-c's is. The cooperative and MCU engines carry no shared memory and are untouched.

The order, each step landing whole with its tests:

1. Measure what each system holds in a process (threads, segments created, lines, the C images'
   sizes with shared memory), so that the result can be compared.
   Measured on 2026-11-26 at the tree before step 2 (one build host, `cargo build --profile ship -p
   wz-capi-c` with and without `zenoh-c-shared-memory`, `size -A`): the C library's `.text` is
   8,790,752 bytes and 9,131,760 with the shared-memory arm (total 11,556,494 and 11,998,520). The
   engine's half is 5,196 lines (`shm_provider` 3,538, `shm_posix_backend` 497, `shm_backend` 447,
   `shm_clients` 330, `shm_watchdog` 304, `posix_shm` 80), `zenoh-shm` 6,970. A process that uses
   both APIs runs three threads for them: the engine's watchdog, one thread that confirms and
   validates (`shm_watchdog`), and `zenoh-shm`'s confirmator and validator, a periodic task each;
   each system creates its own metadata segments. After step 2, by the same command, the arm's
   `.text` is 9,267,456 (+135,696): `zenoh-shm`'s reader is linked beside the engine's provider,
   allocator and watchdog until steps 3 and 4 take those out.
2. The reader: the engine's resolver becomes `ShmReader` over `ShmClientStorage`; `shm_clients` goes.
   Landed: `wz_shm_host::shm_reader` is the one `ShmResolver`, the engine's, the C ABI's and the
   top crate's, and a session not given a storage reads through the process's global one. The
   repairs the engine's reader had are made in `zenoh-shm`'s: the generation is checked before the
   header is touched, the reference is given back on every failure once it is the reader's, and a
   release stops at zero. One was not at first: the reader kept a data segment it mapped for the life
   of its storage, as upstream's does, where the engine's let go of the segment of a provider that was
   gone. Paid on 2026-11-27, by ownership rather than by watching providers: a segment a reader maps,
   data or metadata, is held by the buffers that point into it, the reader's table finds it by a
   `Weak`, and the table keeps by itself only the last ones used, sixteen by default
   (`crates/wz-zenoh-shm/src/segment_cache.rs`). Whether another process's provider lives is not
   something a reader can observe without a liveness protocol the wire does not carry; whether a
   buffer of the segment is held is, and a gone provider sends no new descriptor, so its segment goes
   with the last buffer once readers of others have pushed it out of the recent set.
3. The provider: the C ABI allocates from `ShmProvider`; `shm_provider`'s allocator, `shm_backend`,
   `shm_posix_backend` and `posix_shm` go.
   Landed: a `z_shm_provider_*` is `zenoh-shm`'s `ShmProvider` over the POSIX backend or over a C
   program's callbacks (`ForeignBackend` implements `zenoh-shm`'s backend trait), as zenoh-c's
   `CSHMProvider` is, and its policies are zenoh-c's compositions of upstream's. The engine keeps
   `shm_buffer`: `IssuedBuffer`, the owner of a buffer a provider issued (what the C ABI's chunks,
   the engine's sessions and their tests publish), and `ShmBuffer`, the one send buffer over a
   `ShmBufInner`, which the relay pass now holds a received chunk with as well. The auth segment
   is `zenoh-shm`'s `StructInSHM`, as upstream's transport makes it, and the transmit handoff
   keeps a sent chunk confirmed with `zenoh-shm`'s `ShmBufHardRef` until its receiver
   acknowledges it. The engine's segment watchdog lost every user with the engine's segments, and
   went in this step; its thread is left with the poll of the handoff counters (step 4).
   Three behaviours of the engine's provider that upstream's lacks are kept, two of them as
   repairs of `zenoh-shm`: a blocking policy fails where nothing is outstanding (the original
   waits for ever), a pool refuses to map a chunk it did not issue (the original's later
   collection would corrupt its allocator), and a provider stays with the process while a
   receiver holds one of its buffers (`IssuedBuffer`; upstream's provider reclaims every slot it
   issued when it drops, which turns a descriptor in flight stale).
4. The watchdog: the segment watchdog of `shm_watchdog` goes in favour of `zenoh-shm`'s confirmator
   and validator; the poll of the handoff counters stays, it is the transport's.
   Landed: `shm_watchdog` is gone. A holder confirms through `zenoh-shm`'s confirmator and a
   provider's slots are validated by its validator, the sender's hold of a chunk until it is
   acknowledged included (`ShmBufHardRef`). What the transport runs beside them is one reactor
   in `shm_buffer`, started by the first transmit handoff or kept provider and ended, its thread
   joined, when the last of them goes, at the validator's interval: the poll of the handoff
   counters and the release of a provider kept for a receiver in another process. A provider kept for a receiver in this process goes the moment that
   receiver lets go, without the reactor.
5. The adapter of the top crate folds into the engine's implementation.
   Landed: the engine's `ShmBuffer` is the one `ShmSendBuffer` (and its reservation the one
   `ShmReservation`) and `ShmReaderResolver` the one `ShmResolver`. The top crate keeps the
   holder of an application's buffer (its slice of a `ZBytes`, handed back to a receiver of the
   session as itself through the engine's `SharedView`) and asks for the engine's
   `transport_copy` for the implicit optimisation; its own send buffer, reservation, view storage
   and copy went. S6 is landed.
   Measured on 2026-11-27 by the command of step 1, on one build host, main `f5a045229` against
   the same main with steps 3 to 5: the C library's `.text` is 8,776,704 without the
   shared-memory arm on both (`zenoh-shm` is not linked there), and 9,254,592 against 9,289,296
   with it (+34,704). The engine's half lost 7,131 lines and gained 1,922 (`shm_buffer`, the C
   ABI's provider over `zenoh-shm`); the text grows because `zenoh-shm`'s provider is generic
   over its backend and its allocation policies, and the C ABI instantiates zenoh-c's five
   policy compositions over two backends, where the engine's provider was one type.
   Measured again on 2026-11-27 by symbol, that guess was wrong: the second backend's provider was
   5,550 bytes beside the pool's 3,537, and most of the growth is `zenoh-shm`'s own reader,
   subscription and watchdog. The C ABI's providers now share one boxed backend
   (`ShmProvider<DynBackend>`), and the reader's table of mapped segments, which the paid debt
   above made, is a short list rather than three search trees (13,842 bytes of text down to
   2,156): the arm reads 9,274,704 against 9,288,720 on main `9136bec74` by step 1's command
   (-14,016).

`wz-runtime-tokio` then depends on `crates/wz-zenoh-shm`, which the layer gates allow (it is a crate
below the top crate, not the top crate), and the capability-cost budgets of the C images with shared
memory are measured again in the step that moves them.

## 7. Stages

| stage | what | state |
|---|---|---|
| S1 | establishment, put (unicast and group), value of a get, a router node's session, the implicit optimisation of a put | landed (seam note, Z7t) |
| S2 | a reply in shared memory through the Rust API: the registry stages a reply whose payload is a buffer as the buffer (`ReplyMeta::with_shared`), and a getter is handed it as one (`payload_shared`); a router node reads the chunk of a reply to its own get as it routes it (`LocalFaceEvent::ReplyRead`, `ReplyRegistry::dispatch_response_read`), where its face, which negotiates nothing, used to refuse the descriptor | landed |
| S3 | a reply of a queryable a node hosts as the buffer (`send_hosted_replies`): the chunk is adopted into the relay pass and the response names its descriptor (`QueryReply::into_response_naming`), as `publish_shm_with` does for a put, so that each face is sent the descriptor or the bytes; the node's own get is handed the buffer (`ReplyRead`) | landed |
| S4 | the implicit optimisation of a query's value and of a reply, by `messages` (`Promoter::lists`), with the copy the transport's so that a receiver of the session itself is handed the bytes (section 4); a put takes the same path, in one publication where it took two | landed |
| S5 | an error reply in shared memory | decided: its bytes, section 4, rule 7 |
| S6 | one shared-memory system per process (section 6) | landed: steps 2 to 5 |
| S7 | the cross-implementation differential over TCP (`conformance/differential-shm/tests/zenoh_transport_shm.rs`): sessions of both crates in one process, each pair of crates with either one listening, as a peer and as a router (a wz listener is a node, a wz dialler the registry), each direction, for a put, the value of a get and a reply, held equal to what two upstream sessions hand each other, with shared memory off on the dialler as the control (the bytes) | landed |
| S7g | the same differential over a multicast group, for a put between two members that join it, two peers and a router with a peer each way (a wz router there is a node, a wz peer the registry): each pair of crates held equal to two upstream members with the sender's shared memory on and off, and the member without shared memory (section 1.2) held by name, upstream's handed no data and wz's handed nothing | landed |
| S8 | a session in router mode with shared memory: it offers shared memory and reads a descriptor as its configuration says, as every other session of the top crate does (`Engine::open`), since upstream's transport manager makes its shared-memory context whatever the mode (`io/zenoh-transport/src/manager.rs` @ `let shm_context = ShmContext::new(self.shm, self.shm_reader)?;`) | landed |
| S8g | a router node that joins a multicast group carries shared memory there as its configuration says, as an upstream router with a context maps both ways (section 1.2): the group is attached as a shared-memory one (`attach_mcast_group`, from `GroupJoin::is_shm`, which `Engine::open` now reports for a node too); a chunk the relay pass holds goes to such a group as a descriptor with one reference for the group and to any other as its bytes (`ShmRelay::for_group`, the relay of the unicast faces); and a descriptor a member sends is held and mapped where the group is a shared-memory one and refused where it is not (`open_shm_relay_message`) | landed |
| S9 | the session's own keys on every session of the engine: `mode` makes the subsystem at the end of the open of the registry and of a node (`init_shared_memory`, `shm_provider::init`), and the zenoh-c ABI copies a large `z_put`, `z_publisher_put`, get value, querier value and Put reply into its session provider by the decision the top crate takes (`ShmPromotion::admits`, `SessionShm::promote`) | landed |
