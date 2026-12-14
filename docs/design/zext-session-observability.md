# zext: what a session's links, declarations and gets tell the program

Within one ABI major the C ABI grows by additions alone (`docs/design/capi-abi-baseline.md`). This
note fixes the doors that pay `debt-capi-ext-session-observability` before they are written: what a
program reads of each link of its session (which side opened it, whether the two ends have told each
other what they hold, what it lost after the session took it), batching that a link made later
takes, one entity's declaration told again, a declaration watch narrowed to a key with the phase of
each event, how a get ended, a get addressed to one node on every engine with the group the node is
a member of as its way when no link reaches it, the node at the far end of the link each sample,
query and reply came in over, a hold of the links' transmit admission for a test, and a session
opened with its declarations as one step that is undone whole when a step of it fails.

Every door follows the sized-struct rule of `docs/design/zext-abi-extensibility.md` section 1
(`struct_size` first, a `size_t`; `crates/wz-capi-pico/src/sized.rs` and `sized_in.rs`), and a
struct the library hands a callback grows only at its end, which the baseline gate reads as an
addition (`scripts/lib/capi_abi_baseline_gate.py`, `grown`).

The items of the debt and the section that pays each:

| Item | Section | Capability |
|---|---|---|
| batching as a mode that later and reconnected links take | 1 | none (pico's own contract) |
| the role (dialled or accepted) of each link | 2 | `link-facts` |
| a current per-link declarations-synced state | 2 | `link-facts` |
| a count of data lost after acceptance per link | 2 | `link-facts` |
| redeclaring one subscriber | 3 | `redeclare` |
| declaration watches filtered by key, with an initial/live phase and the peer's zid | 4 | `decl-watch-options` |
| a terminal status for each liveliness get | 5 | `get-options` |
| a targeted get on the cooperative engine with a multicast fallback and a send report | 6 | `get-options` |
| the link peer's zid for each sample and query | 7 | `link-peer` |
| a test hold on transmit admission | 8 | `transmit-hold` |
| an all-or-nothing open-and-declare with unwind and a retryable close | 9 | `open-declared` |

Each capability is wz's own and off by default (`default = "off"` in `deploy/wz-config.toml`): a
build that names nothing, the zenoh-pico preset among them, has none of these doors and links none
of their code. Each implies `unstable-api`, as the other zext doors do; `zext.h` declares each door
under its `ZEXT_FEATURE_*` macro. Section 3 adds to the existing `redeclare` capability, whose door
tells a session's whole set again: one entity's is the same act narrowed to one row.

## 1. Batching that a later link takes

**Upstream.** zenoh-pico keeps the batching state in its transport's common part
(`vendor/zenoh-pico/include/zenoh-pico/transport/transport.h` @ `uint8_t _batch_state;`), one for
the whole unicast transport, whose peers are a list under it
(`_z_transport_peer_unicast_slist_t *_peers;`). `zp_batch_start` sets it
(`vendor/zenoh-pico/src/transport/transport.c` @ `ztc->_batch_state = _Z_BATCHING_ACTIVE;`), so a peer
the transport accepts or dials while the window is open sends batched from its first message, and
`zp_batch_stop` ends it for every peer at once.

**wz before this change.** Each engine kept the window in each link
(`SessionLinkActions::batch_start`, the link's conduits) and `batch_all` stepped the links that were
up when it was called (`crates/wz-capi-coop/src/engine.rs`, `fn batch_all`;
`crates/wz-capi-core/src/faces.rs`, `fn batch_start_all`). A link that came up later, a peer that
dialled in or a link redialled after a loss, sent unbatched while the program held the window open:
the window was a property of the links of a moment, where zenoh-pico's is the session's. That is the
root cause of the gap, and it is a departure from the preset's own contract, so it is paid in
`zp_batch_start` itself and needs no door.

**The change.** The window is the session's: `zp_batch_start` records it and opens the window of
every link that is up, `zp_batch_stop` withdraws it and closes and drains every link's, and a link
that comes up while it is recorded (a dial, an accept, a redial) opens its window as it is
established, before the first message the session sends over it. Groups are joined at the open
only, before a program can start a window, and `batch_all` already steps every group. `zp_batch_flush` is
unchanged. The answers of the three doors are unchanged.

**Engines.** The cooperative engine records the window before `batch_all` reads which faces are up
under the session's lock, which the bringing up of a face also holds, so a face is either up before
the window is recorded, and stepped by `batch_all`, or brought up after it, and opens its own. Where
the read steps each face itself the record is an atomic of the engine, so a step on a session none
of whose faces is up still takes the session's lock not once, and the face's window is opened through
the read's own handle on the link's actions; where the round holds every link the record is the
core's, written under that lock. The tokio engine
records it in its shared session beside the list of face sessions, and a face session that joins
the list while it is recorded opens its window before it is published to the senders.

**Tests.** On each engine: with the window open, a peer that dials in afterwards receives nothing of
a put until `zp_batch_flush` (turned red by a link that opens unbatched), and a window stopped before
the peer comes leaves its link unbatched (turned red by a recorded window that is never withdrawn).

## 2. What a program reads of each link

**Upstream.** zenoh-pico's `z_info_transports` and `z_info_links` hand a transport's peer zid and
role and a link's locators, MTU and flags
(`vendor/zenoh-pico/include/zenoh-pico/api/types.h` @ `typedef struct _z_info_transport_t {` and
`vendor/zenoh-pico/include/zenoh-pico/api/types.h` @ `typedef struct _z_info_link_t {`); they
say neither which end opened the link, nor whether the two ends have told each other what they hold,
nor what the link failed to write. zenoh 1.10.2 is the same.

**The doors.**

```c
#define ZEXT_LINK_ROLE_UNSTATED 0 /* the engine cannot say */
#define ZEXT_LINK_ROLE_DIALLED 1  /* this session opened it */
#define ZEXT_LINK_ROLE_ACCEPTED 2 /* the peer opened it, on a port the session listens on */
#define ZEXT_LINK_ROLE_GROUP 3    /* a member of a multicast group the session joined */

#define ZEXT_LINK_LOST_FRAMES_UNREAD UINT64_MAX /* the session keeps no count for the link */

typedef struct zext_link_facts_t {
  size_t struct_size;
  uint8_t role;                /* ZEXT_LINK_ROLE_* */
  uint8_t declarations_synced; /* 1 once both ends told each other what they held */
  uint8_t reserved[6];         /* zero */
  uint64_t lost_frames;        /* handed to the link and not written; past the base */
} zext_link_facts_t;

z_result_t zext_link_get_facts(const z_loaned_session_t *session, const z_loaned_link_t *link,
                           zext_link_facts_t *out);

typedef struct zext_session_links_t {
  size_t struct_size;
  size_t dialled;          /* unicast links up that the session dialled */
  size_t accepted;         /* unicast links up that it accepted */
  size_t dialled_synced;   /* of those, the ones whose declarations are synced */
  size_t accepted_synced;
  uint64_t lost_frames;    /* summed over the counted links, saturating; past the base */
} zext_session_links_t;

z_result_t zext_session_get_links(const z_loaned_session_t *session, zext_session_links_t *out);
```

`zext_link_get_facts` reads the link a `z_info_links` callback or a link event is handed (or a clone of
one), found among the session's links by its peer and its two ends as `z_info_links` writes them,
and answers what the session says of it now. pico's `z_loaned_link_t` is upstream's layout and
holds no handle on the session's link, so the door takes the session beside it. `zext_session_get_links`
walks the session's links once, as `z_info_links` does, and counts them; nothing is sent and nothing
waits. Both answer `Z_OK`; `Z_ERR_NULL` for a NULL argument; `Z_EINVAL` for a `struct_size` under
the base, nothing written; `_Z_ERR_SESSION_CLOSED` for a closed session. `zext_link_get_facts` answers
`ZEXT_ERR_LINK_UNKNOWN` when no link of the session is the one named (it went since, or its ends
were taken out of the value), and `_Z_ERR_SYSTEM_OUT_OF_MEMORY` when the heap has no room to write
a link's ends to compare them, as `z_info_links` answers a link it has no room for.

- **Role.** Read off the establishment the link ran: the session that sent the InitSyn dialled it,
  the one that answered accepted it (`SessionLinkActions::link_accepted`). A member of a group is
  `ZEXT_LINK_ROLE_GROUP` and is counted in neither of the session's two counts. A link whose
  handshake has not completed is not listed, as `z_info_links` lists none.
- **Declarations synced.** Both ends have told each other what they held when the link came up: the
  session's replay of its declarations over the link has sent its last turn (with the
  `DeclareFinal` of the initial interest where it owes one), and, where the two meet as the peer
  hat's two north-bound peers (`SessionLinkActions::meets_remote_as_peer_hat`, the rule that decides
  whether a replay ends with that Final), the peer's own initial declarations ended with theirs;
  where they do not, the session's side alone. One rule reads it for every engine
  (`wz_capi_port::LinkFacts::synced`). A declaration made after does not withdraw it. It is read
  when it is asked; a link can change after. A group's member reads 0: no exchange of a group marks
  its declarations told.
- **Lost frames.** The frames the session handed the link that the link did not write, counted on
  the link's transmit half (`LinkTx::lost_frames`, session core feature `link-loss-count`, which the
  capability selects) where `TransportTx::emit_on_link`, the one seam every frame of a session
  leaves by, learns it: each write the driver answered dropped, whatever the cause (its writer gone,
  the frame past what one write holds, no buffer for it), and each frame a lend-only send gave up
  after it was encoded for the link. A send the session refused before it handed a frame over is
  its sender's error and the transport's refusal count, not the link's loss. Kept across a
  reconnect's placement, as the link's place is. A group's member reads
  `ZEXT_LINK_LOST_FRAMES_UNREAD`: the group's link sends its frames, not the member's. The session
  count sums the counted links and stays at its ceiling. Both members lie past the struct's base,
  which is the size of the struct before them (16 bytes for `zext_link_facts_t` and 40 for
  `zext_session_links_t` on a 64-bit target), so a program compiled before them is still written,
  to its size.

**Engines.** The facts are read where each engine reads a link's row for `z_info_links`, beside it
(`SessionEngine::face_link_facts_at`, whose provided answer states no fact), so both engines
answer them alike. The cooperative engine reads the role and the peer hat from what its face keeps of
the link as it came up (`UpFacts`), its own side from the face's replay, and the peer's Final from the
face's row of the session's tables; the tokio engine reads all three off the face's session
(`declarations_synced`, `peer_declarations_settled`). A group's rows carry their role and no sync.
The lost frames are read off the link's transmit half on both: the tokio engine through the face's
session (`SessionLinkActions::link_lost_frames_at`, the link at the row's place among the session's
links), the cooperative engine through what the face's wire keeps of its session
(`FaceSession::lost_frames`): in a form whose read steps each face where its parts lie, the handle
on the place of the parts keeps a handle on the link's actions (`FaceAt::counted_by`, as the
resource snapshot's count is kept), so the count is read with no lend of that place, which another
thread may hold while it steps the link, and a program never reads a count it could not take.

**Why this shape.** zenoh-pico's link is a struct of upstream's layout, which cannot grow, so wz's
facts of it ride beside it in a sized struct read through the session, and a fact added later is a
member past the base. The two session counts are the ones a program polls before it writes (are the
peers it waits for there and synced), so one door answers them without a callback.

**Tests.** On the cooperative engine over loopback: the listener reads its link accepted and a
client dialling it reads dialled, both synced (turned red by a role read from the face's place); two
peers where the listener sends no Final leave the dialler unsynced while the listener reads synced
(turned red by a sync of the session's side alone). Through the pico doors in the simulated world:
each end reads its role inside `z_info_links` and no frame lost, the counts agree, a link of no link
of the session is unknown, and a closed session refuses both doors. The session core counts a frame
its driver dropped as past one write and one sent through a retired link, and none written (turned red
by a cause the emit leaves uncounted); the cooperative runtime's handle reads the count with its place
held and once emptied (turned red by a read through a lend of the place); a program sized before the
lost frames is written to its size and no further (turned red by a base of the whole struct).

## 3. One entity's declarations told again

**Upstream.** Neither zenoh-pico nor zenoh 1.10.2 has a door that declares an entity again; a
receiver takes a declaration of an id it holds as the same entity
(`zenoh/src/net/routing/hat/peer/queries.rs` @ `.and_modify(|(_, old_info)| *old_info = *info)`).

**The doors.**

```c
z_result_t zext_subscriber_redeclare(const z_loaned_subscriber_t *subscriber);
z_result_t zext_queryable_redeclare(const z_loaned_queryable_t *queryable);
z_result_t zext_liveliness_token_redeclare(const z_loaned_liveliness_token_t *token);
```

Each tells the peer of every link that is up and that the entity's links admit (its link set, when it
was declared on one) the entity's declaration again, under its id, as `zext_session_redeclare` tells every
entity. Nothing the session holds changes. The answer is `zext_session_redeclare`'s: the number of links told
(0 when none is up), `Z_ERR_SESSION_CLOSED`, `ZEXT_ERR_UNSUPPORTED` for an engine that keeps no record
of its declarations, `Z_ERR_NULL`; and `ZEXT_ERR_ENTITY_UNKNOWN` for an entity that was undeclared.

**Engines.** The cooperative engine sends the row's declaration through each face's link as its replay
does (`tell`, judged by the row's links); a face whose replay has not yet passed the row is not told
twice, since its replay tells it, and no replay's cursor moves (`Core::reannounce`). The tokio
engine keeps no record it tells again for `zext_session_redeclare` either, and answers both doors
`ZEXT_ERR_UNSUPPORTED` (`SessionEngine::redeclare_entity`'s provided answer).

## 4. A declaration watch narrowed to a key, with the phase of each event

**Upstream.** Neither upstream has a declaration watch; wz's (`zext_declare_declaration_listener`) watches one
kind of entity on every key, and names the peer only in a build with `remote-declaration-watch`.

**The doors.**

```c
typedef struct zext_declaration_listener_options_t {
  size_t struct_size;
  const z_loaned_keyexpr_t *keyexpr; /* NULL: every key */
} zext_declaration_listener_options_t;

void zext_declaration_listener_options_default(zext_declaration_listener_options_t *options);
z_result_t zext_declare_declaration_listener(const z_loaned_session_t *session,
                                             zext_owned_declaration_listener_t *listener,
                                             zext_entity_kind_t entity,
                                             zext_moved_closure_declaration_event_t *callback,
                                             const zext_declaration_listener_options_t *options);

#define ZEXT_DECLARATION_PHASE_UNSTATED 0 /* a _LOST, which may span both */
#define ZEXT_DECLARATION_PHASE_INITIAL 1  /* held by the peer when the listener was declared */
#define ZEXT_DECLARATION_PHASE_LIVE 2     /* declared or retracted after, and every _SYNCED */
/* appended to zext_declaration_event_t: */
  uint8_t phase;
  uint8_t reserved_tail[7];       /* zero */
```

`zext_declare_declaration_listener` with NULL options listens on every key. The doors are in every
build with the listener (either capability); no capability of their own. A watch with a key is told a declaration whose key intersects it, the undeclaration of
each such declaration, and every `_SYNCED` and `_LOST`; the key is copied by the engine, so the
program's key may be dropped once the door returns. An event names its peer in a build with
`remote-declaration-watch`, as before. Every event carries its phase, the catch-up a watch is told as
it is declared `_INITIAL` and everything after `_LIVE`; the event grows at its end, so a program
built against revision 7 reads the event it always read.

An undeclaration now carries the key its declaration was made on (`keyexpr` of a `_UNDECLARED`), for
subscribers and queryables: the peer's table hands the row it unbinds to its observers
(`RemoteDeclPeer`'s undeclare, `UndeclSink::on_undeclared_of`), so the key is judged and told
rather than dropped with the id. A peer's tokens are kept in no such table (the liveliness plane
keeps none), so a token's undeclaration has no key, and a keyed watch of tokens is refused
(`ZEXT_ERR_UNSUPPORTED`): it could not be told the retraction of what it was told.

**Engines.** Both engines judge the key where they judge the plane: the cooperative engine in
`reaches` and in the catch-up's walk of the peers' tables, the tokio engine in the sink each face's
listener calls (`DeclWatchKey::tells`, the port's one rule). The cooperative engine keeps the key in
the session's store of keys (its key arena, or its key budget where the tables take their memory on
use), as every key a row of the session holds is kept, and the watch's row holds a count of that
block: the row stays a few words, an unkeyed watch costs nothing more, and a keyed one costs the
session's keys what its key's block does, let go of at the watch's undeclare or the close, under the
session's lock. A key longer than `MAX_KEYEXPR_BYTES`, or one the store has no room for, is refused
(`_Z_ERR_SYSTEM_OUT_OF_MEMORY`, the code pico's doors answer for a key the session cannot hold). The
tokio engine holds the key in the watch's registry entry, shared by each face's listener.

## 5. How a get ended

**Upstream.** zenoh-pico's get ends with the drop of its reply closure and says no more
(`vendor/zenoh-pico/src/net/liveliness.c` @ `_ZP_UNUSED(timeout_ms);  // Current interest in pico don't support timeout`);
zenoh 1.10.2 likewise ends a get's callback with its drop.

**The doors.**

```c
#define ZEXT_GET_ANSWERED 0  /* every asked leg is over (its Final, or its link gone), or none was asked */
#define ZEXT_GET_TIMED_OUT 1 /* its deadline passed first */
#define ZEXT_GET_CANCELLED 2 /* its cancellation token, or its querier's undeclaration */
#define ZEXT_GET_CLOSED 3    /* its session closed under it */
#define ZEXT_GET_REFUSED 4   /* the call refused it: nothing was asked */

typedef void zext_get_end_fn(void *context, uint8_t end);

typedef struct zext_get_options_t {
  size_t struct_size;
  zext_get_end_fn *ended;      /* called once, with the reply closure's context, before its drop */
  const z_id_t *destination;   /* section 6; NULL: every node, as the upstream twin */
  uint8_t fallback;            /* section 6; only 0 is taken until it lands */
  uint8_t reserved[7];         /* zero */
} zext_get_options_t;

void zext_get_options_default(zext_get_options_t *options);
z_result_t zext_get(const z_loaned_session_t *session, const z_loaned_keyexpr_t *keyexpr,
                    const char *parameters, z_moved_closure_reply_t *callback,
                    z_get_options_t *options, const zext_get_options_t *ext);
z_result_t zext_liveliness_get(const z_loaned_session_t *session, const z_loaned_keyexpr_t *keyexpr,
                               z_moved_closure_reply_t *callback,
                               z_liveliness_get_options_t *options, const zext_get_options_t *ext);
```

Each is its upstream twin when `ext` is NULL. `ended` is told once on every path the closure is
consumed on, and the closure's drop runs after it. The end is the get's, whatever the replies were: a
liveliness get that some peers answered and whose deadline passed is `_TIMED_OUT`. A call that
answers an error settles the get `_REFUSED` (`_CANCELLED` for a token cancelled before the call),
whatever the engine noted of a row it had begun; a refusal before the get was placed is told before
the call returns. A NULL closure is told nothing, and options the call cannot read (a short
`struct_size`) name no `ended`. A destination of a liveliness get, a non-zero `fallback` and a
reserved byte set are `ZEXT_ERR_UNSUPPORTED`. `report`, the outcome of the ask, is appended to the
struct once the publication options' `zext_send_report_t` lands.

**Engines.** The cooperative engine holds how a pending get stands
(`wz_session_core::session_tables::GetEnd`) and notes the end on the get's callback as it retires the
row (`wz_capi_port::ReplyCallback::note_end`): the delivery of an answered or timed-out get, a
cancellation (its fan, its owner, a fan cancelled before the first leg), the close. The ABI keeps the
end in the get's place, held by the engine's callback and by the door until the call returns;
whichever lets go last tells `ended` and runs the drop, so the end the call settles is never told
after the drop. The tokio engine keeps no end of a get apart from the drop of its callback
(`SessionEngine::tells_get_ends` is false) and answers `ZEXT_ERR_UNSUPPORTED`, nothing asked.

## 6. A get to one node, on every engine, by its group when no link reaches it, with a report

**Upstream.** Neither upstream addresses a get to one node. wz's get to one node (once a door of its own,
now the `destination` of `zext_get`'s options) did on the tokio engine and was refused on the
cooperative one.

**The members of `zext_get_options_t`.**

- `destination`: the get is asked of the node it names and of no other: on the link that reaches it,
  not of the session's own queryables, never widened. A node no link reaches is asked nothing, unless
  `fallback` says otherwise.
- `fallback`: `ZEXT_GET_FALLBACK_NONE` (0) or `ZEXT_GET_FALLBACK_GROUP` (1): a node no link reaches
  that is a member of a group the session joined is asked through that group, a multicast datagram
  every member reads and the others' queryables do not answer (the request names the node). A
  member's answer comes back over the group. `ZEXT_GET_FALLBACK_GROUP_EVERY_MEMBER` (2) asks the
  same groups and takes the answer of every member of them.
- `report`: written before the door returns, the outcome of the ask as `zext_send_report_t` states it
  (`docs/design/zext-publication-options.md` section 1), with the way it went: on a link, through a
  group, or not at all.

The destination is admitted by the session's `targeted-query` policy, in a build with `get-to-peer`;
without it a destination is `ZEXT_ERR_UNSUPPORTED`.

**Engines.** The cooperative engine honours the get's target (`QueryOptionsOf::target_peer`) in the
fan of its legs: one leg, on the face whose peer is the node, or on the group whose member table
holds it under the fallback; its link-set refusal of a target (`StatementNotHonoured::TargetPeer`)
is lifted where the engine's `get-to-peer` is built. The tokio engine adds the group fallback to
its existing target.

## 7. The node at the far end of each message's link

**Upstream.** zenoh-pico's sample carries the source's zid only where the publisher stated it
(`z_sample_source_info`); which link a sample, a query or a reply came in over is not said. A routed
message's source is not the node the link reaches.

**The doors.**

```c
z_result_t zext_sample_get_link_peer(const z_loaned_sample_t *sample, z_id_t *out);
z_result_t zext_query_get_link_peer(const z_loaned_query_t *query, z_id_t *out);
z_result_t zext_reply_get_link_peer(const z_loaned_reply_t *reply, z_id_t *out);
```

`Z_OK` with the zid the link's handshake gave; `ZEXT_ERR_NOT_FOUND` for a message that came from the
session itself or that the program made, `out` left as it was; `Z_ERR_NULL`. A clone keeps it.

**Engines.** The session's tables read a message off a face's records and do not know the zid the
face's link was given at its handshake; the engine that holds the face does, and states it on the
message it hands on, in a build with the session core's `link-peer`, which this capability selects.
A sample's, a query's and a reply's records carry it as a field (`SampleRef::link_peer`,
`QueryRef::link_peer`, `ReplyRef::link_peer`), which the engine fills over the record the tables
built. A reply a consolidating get holds keeps it in its row (`HeldReply`), and a record
with its timestamp hidden keeps it. The cooperative engine reads the
face's peer as it hands each record out (`hand_lent_push_held`, `hand_query`, `hand_reply`,
`hand_token`); a group's face names no node, so its messages answer `ZEXT_ERR_NOT_FOUND`. The form that
hands messages out of the session's round (`wz_round`) keeps no face with them
(`wz_capi_coop::LINK_PEER_CARRIED`), and the tokio engine's path of the C library is to be removed
(P5): both answer the doors `ZEXT_ERR_UNSUPPORTED`, not `ZEXT_ERR_NOT_FOUND`, so a program does not
read a message of a link as one of no link.

**Size.** The capability is off by default and named by no release profile. Without it no view,
marshal or held reply keeps a byte of the peer, so the default build's sample, query and reply
objects keep their sizes; with it each grows by the `Option<SessionZid>` it keeps. Measured on
x86_64 Linux at d74c07ffb8, the default build against the same build with `link-peer`:

| what | default | with `link-peer` | grows by |
|---|---:|---:|---:|
| kept sample (`KeptSample`), its pool slot | 560 | 576 | 16 |
| reply (`ReplyMarshal`), its pool slot | 624 | 640 | 16 |
| query (`QueryMarshal`); its pool slot | 392; 400 | 408; 416 | 16 |
| the process pools of the three, 18 slots each | | | 864 |
| library `.text` (`capi-nostd`, `size -A`) | 733,276 | 735,676 | 2,400 |
| library `.data.rel.ro` | 24,176 | 24,584 | 408 |
| library, all sections (`size -A` total) | 990,117 | 994,207 | 4,090 |
| library file | 1,517,008 | 1,526,752 | 9,744 |

The objects were read as each one's `size_of` in the build, with and without
`--features link-peer` (the pool plan's printed measurement that gave them is gone: each slot
is now its object's own size); the library is `wz-capi-pico-lib` built with
`--profile capi-nostd --config crates/.cargo/capi-nostd.toml --target x86_64-unknown-linux-gnu`,
with and without `--features abi/link-peer`.

## 8. A hold of the links' transmit admission, for a test

**The door.**

```c
z_result_t zext_session_hold_transmit(const z_loaned_session_t *session, bool hold,
                                      uint32_t timeout_ms);
```

`hold` true takes the transmit admission of every link up when it is called (the place each send on
the link holds), on the calling thread, waiting at most `timeout_ms` in all (0: one try each); a put
from another thread then finds every link held, as one behind a slow writer does, and answers as its
congestion control says. `hold` false lets them go, from the thread that took them. `Z_OK`;
`Z_ERR_GENERIC` (busy) when one was not taken in time, none then held; `Z_EINVAL` for a hold
already held, a release with none, or a release from another thread; `Z_ERR_SESSION_CLOSED`. A link
that comes up after is not held. A test door of `zext_testing.h` (rule H4 of
`docs/design/zext-conventions.md`), exported by a build with `testing-doors`, wz's test hooks; the
engine's hold is a capability of its own, `transmit-hold`, which implies `testing-doors`. No release
profile names either.

**Engines.** The cooperative engine keeps the hold where each link's send place is a lock of its own
that a read task beside the program's calls waits on: the multi-threaded arm without the round
(`wz_transmit_hold`), on the dial role's face alone or on every face of a listening session. The
take claims the session's holder word first, so two takes never interleave, then tries each face's
place in the order of the face table, with no session's lock held, sleeping a millisecond between
tries of a place another send holds, `timeout_ms` sleeps in all; each hold is kept in its face
(`TransmitKept`) and let go of by the thread that took it. The holding thread makes no send of its
own meanwhile: a blocking put or a declaration would wait for the hold it keeps. The session's close made by the
holding thread lets go of the hold before it stops the read task, which may wait on a held place; a
hold of another thread is that thread's to let go of, and one still kept when the face drops is
forgotten there rather than let go of by a thread that does not hold its lock. The single-threaded
arm has no other thread to hold a link against, and the round's sends hold the session's lock,
which no hold of the program may keep: both answer `ZEXT_ERR_UNSUPPORTED`, the port's provided
answer (`SessionDrive::hold_transmit`). The tokio engine answers it too: its path of the C library
is to be removed (`docs/c-abi-engine-and-memory.md`, P5).

## 9. A session opened with its declarations, as one step

**The doors.**

```c
#define ZEXT_DECLARE_SUBSCRIBER 0
#define ZEXT_DECLARE_QUERYABLE 1
#define ZEXT_DECLARE_PUBLISHER 2
#define ZEXT_DECLARE_TOKEN 3

typedef struct zext_declaration_t {
  size_t struct_size;
  /* uint32_t reserved_size on a 32-bit target (rule V3a) */
  zext_declaration_kind_t kind;   /* ZEXT_DECLARE_* */
  uint8_t reserved_kind[7];       /* zero */
  const z_loaned_keyexpr_t *keyexpr;
  zext_declaration_data_t data;   /* the kind's moved closure (none for a publisher, a token),
                                     its upstream options (NULL for the defaults) and its owned
                                     handle, written when the open succeeds */
} zext_declaration_t;

typedef struct zext_open_options_t {
  size_t struct_size;
  zext_declaration_t *declarations;
  size_t count;
} zext_open_options_t;           /* zext_close_options_t has the same members */

z_result_t zext_open(z_owned_session_t *session, z_moved_config_t *config,
                     const z_open_options_t *options, const zext_open_options_t *ext);
z_result_t zext_close(z_loaned_session_t *session, const z_close_options_t *options,
                      const zext_close_options_t *ext);
```

`zext_open` makes the session and declares every entity before the session's first link is
up, so every peer is told the whole set in its first replay; a step that fails undoes every step
before it, in reverse, and the session is not opened: every handle is left null and every closure is
dropped. `zext_close` undeclares the entities, the last first, and closes the session; every
step is made and the call answers the first step's code that was not `Z_OK`.

**Engines.** The cooperative engine assembles the session with its links held back
(`CoopEngine::assemble`), the pico open declares each element through its kind's own declare door,
and only then opens the links (`CoopDrive::open_links`), which is the open's own last step
(`open_assembled_until`) made later: no link exists while the entities are declared, so the replay
of each link reads them all off the tables. A refusal of the links, of the read task or of the admin
space after the declarations undoes them before the session is dropped. The tokio engine opens no
session held back and answers `ZEXT_ERR_UNSUPPORTED` (`docs/c-abi-engine-and-memory.md`, P5): the
door judges the array, drops every closure and consumes the config first, as on every refusal.

**Its switch.** `open-declared`, off by default and in the zenoh-pico preset, as zenoh-pico has no such
door; the capability is declared in `deploy/wz-config.toml` and the release library carries it once a
profile names it with its size row.

## 10. Order and what needs a ruling

- Sections 1, 2, 3 and 5 rest on facts each engine holds already; they land first, each in its own
  commit with its tests. Section 2's lost-frame count follows in a commit of its own, with the word
  of the link's transmit half it reads; section 5 lands without the report and with `fallback`
  taking 0 alone, as section 6 says.
- Section 6's destination is honoured on the cooperative engine: a get addressed to one node is asked
  of that node's face alone, of no group and of none of the session's own queryables, by the
  engine's own `get-to-peer` (which the pico `get-to-peer` selects), and a node no face reaches is
  asked nothing; a target that names no node is refused by name. The group fallback and
  the report (`zext_send_report_t` of the publication options' lane, appended to
  `zext_get_options_t` past the others) are not landed: `fallback` still takes 0 alone.
- Section 4 landed in its own commit: the key held by both engines, the phase carried from the
  catch-up and the live paths, the undeclaration's key handed to the observers by the peer tables.
- Sections 7, 8 and 9 change what an engine carries; each is its own commit, and what is not
  landed with this lane is carried by the debt under its section. What each needs:
  - 7: landed in its own commit behind its own capability, off by default (the ruling: the default
    build's objects keep their sizes, a build that names it grows), on the cooperative engine's
    form that reads each record off its face; the round and the tokio engine refuse it. An
    advanced subscriber's samples handed through its machine are not yet shown to carry it.
  - 8: landed in its own commit, on the forms section 8 names; the single-threaded arm, the round
    and the tokio engine refuse it.
  - 9: landed in its own commit on the cooperative engine; the tokio engine refuses it. Its close
    answers the first failed step's code rather than leaving the entities for a later call.
- The generated configuration (the Kconfig, the `ZEXT_FEATURE_*` defines) and the ABI baselines are
  written by the integration.

## 11. The id of the request a query came in

**Upstream.** A query arrives in a REQUEST whose id its sender chose for the link it sent it on
(`commons/zenoh-protocol/src/network/request.rs` @ `pub type RequestId = u32;`); every reply and the
final go back under that id. Neither zenoh-pico nor zenoh lets a queryable read it: it is the
library's correlator, held inside the query (zenoh-pico's `_z_query_t`), and a program that logs
or traces the queries it answers, or that matches them against a capture of the link, has nothing
to match by.

**The door.**

```c
z_result_t zext_query_get_request_id(const z_loaned_query_t *query, uint32_t *out);
```

`Z_OK` with the id of the REQUEST the query came in, as its sender wrote it on the link the query
came over; `ZEXT_ERR_NOT_FOUND` for a query the session asked of itself, which came in no
REQUEST, `out` left as it was; `Z_ERR_NULL` for a NULL query or `out`. A query kept past its
callback (`z_query_clone`, `z_query_take_from_loaned`) keeps it. The id is the sender's, unique
among the requests that sender has open on that link and no further: two peers, or one peer on two
links, may send the same id at once, so a program that keys on it keys on the link too
(`zext_query_get_link_peer`, section 7).

**Engines.** Every query's record already carries the id its replies are answered under
(`QueryRef::rid`, the marshal's `rid`), on both engines, and a local query is marked
(`QueryRef::is_local`); the door reads the two. Nothing is added to any object, so the capability,
`query-request-id`, costs the build only the door. It is off by default, as zenoh-pico has no such
door.

**Tests.** A query a peer sends reads back the id the peer's REQUEST carried (counted at the peer's
side of the link); a kept copy reads the same; a query the session asks of itself answers
`ZEXT_ERR_NOT_FOUND` and leaves `out` as it was; a NULL query and a NULL `out` answer
`Z_ERR_NULL`.
