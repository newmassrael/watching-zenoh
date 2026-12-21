# A session's declarations, sent once and transferred whole

Status: reference, 2026-12-13.

Design D4, built: read in main's code on 2026-12-13, every step of section 7, D4.0 to D4.5, is on
main, and none is left. Accepted as a design by the main session on 2026-12-02 with its ruling on
R1 (section 4); the sections below are the design as it was written. Lane D4 of the
whole-image structural lanes (D1 to D9). The structure is chosen as the owner asked on 2026-12-02:
the most correct long-term form, as the textbooks build it, whatever it costs to reach; the
measurement then decides each step against criteria written here before any code (section 8).

## 1. The problem, read on the images

### 1.1 The report's numbers

The whole-image breakdown of 2026-12-02 (claudedocs/size-whole-image-breakdown-2026-12-02.md, not
in the tree; its build is int-1202w2's sz-b) compares the jobs of the two libraries body by body
(its section 4):

| job | wz bodies (api) | wz (api) | wz (client) | zenoh-pico (about) | ratio |
|---|---|---:|---:|---:|---:|
| declare | `declare_row` 11,690; `undeclare_row` 3,657; `declare_entity` 2,992; `announce_row` 1,648; `declare_filtered` 1,410; `admit_to` 1,328; `undeclare_retracted` 1,242 | 38,323 | 17,209 | 19,000 | 2.0 |
| get/query | `get_on` 7,039; `get_door` 4,128; ... | 36,448 | 1 | 8,000 | 4.6 |

Its replacement row S4 ("send a declaration once on the transport and replay on an Interest, as
`_z_interest_replay_declare` does") estimates 10-20 KB on the api image and 0-3 KB on the client,
and names three wz designs it collides with: the per-entity link sets of 12-01
(`docs/design/entity-link-sets.md`), the write filter per link, and `interest-answer` /
`interest-future`. Its section 8.3 prices the contracts stronger than zenoh-pico's at 12,420 B
(strict) to about 23,800 B (wide) on the api image and about 2,000 B on the client.

### 1.2 What the report's row gets wrong, and what is left

Read again at the same build (the explain report
`.claude/worktrees/sz-b/crates/target/size-ledger/explain-pico-api-coop-nostd.json`, pin
`6a881c21dad1`, and its client twin), three corrections:

1. **The protocol is already zenoh-pico's.** The twin tells a declaration to each face that is up
   as it is made (`replay::announce_on`), and a face that comes up is told everything in one lap
   that ends with the `DeclareFinal` of the initial interest (`Core::tell_in_one_lap`,
   `end_initial_interest`), as zenoh-pico pushes its declarations to a new unicast peer
   (`vendor/zenoh-pico/src/session/interest.c` @
   `z_result_t _z_interest_push_declarations_to_peer(`, called by the accepting side,
   `vendor/zenoh-pico/src/transport/unicast/accept.c` @
   `_z_transport_common_get_session(&ztu->_common), (void *)new_peer);`, and by the opening side,
   `vendor/zenoh-pico/src/transport/manager.c` @
   `_z_transport_common_get_session(&zt->_transport._unicast._common), &peer->common);`). The
   function the row cites, `_z_interest_replay_declare`
   (`vendor/zenoh-pico/src/session/interest.c` @ `void _z_interest_replay_declare(`), replays the REMOTE declarations to a
   LOCAL interest's callback; it is not how zenoh-pico tells its own declarations to a peer.
2. **The stronger contracts are already out of the twin.** The source lines of
   `replay_cursor.rs` and `replay_pacing.rs` (the paced replay) and of `link_restriction.rs` (the
   link sets) hold 0 bytes in both images, and no symbol of `settle_links` (the links' Interest
   answer), `tell_turn` or `announce_or_undo` is linked out of line. What the switches can remove,
   they removed.
3. **The get/query row is not this job.** Its bodies are the get's and the queryable's (lanes D1
   and D3).

What is left is the SHAPE. The declaration's bytes at that build, by symbol (whole symbols,
every area summed):

| family | bodies (api) | api | client |
|---|---|---:|---:|
| the engine's two shells | `declare_row` 4,613; `undeclare_row` 7,446; `unwatch` 1,078; `undeclare_write_filter(_quietly)` 1,026 | 14,163 | 5,332 |
| the walks over the faces | `replay::told` 2,129; `announce_row` 1,626; `announce_on` 972; `retract_at` 938; `ask_liveliness_subscriber` 828; `settle_faces` 888; `end_interest` 49; `announce` 29 (the client: `declared_at` 224 besides) | 7,459 | 2,910 |
| the tables' admission | `declare_entity` 2,365; `declare_keyexpr_where` 1,998; `admit_to` 1,328; `bind_declared` 560; `retraction_names` 411; `acquire_keyexpr` 346 | 7,008 | 2,866 |
| the doors | `declare_on` 1,548; `declare_filtered` 1,664 + 628; `z_declare_keyexpr` 706; `z_undeclare_keyexpr` 110 (the client: `door::declare_entity` 783 for `declare_on`) | 4,656 | 2,934 |

and, inlined into those, the groups' own declaration arms (`GroupFace::announce`, `retract`,
`announce_keyexpr`, `retract_keyexpr`, `ask_liveliness`, `end_liveliness_ask`, `ask_filter`,
`end_filter`, all in `crates/wz-capi-coop/src/engine/group.rs`, whose lines hold 16,486 B
of the api image for every group job together). The same work in zenoh-pico is one register body
per kind, one `_z_send_declare`
(`vendor/zenoh-pico/src/net/primitives.c` @ `z_result_t _z_send_declare(_z_session_t *zn, const _z_network_message_t *n_msg) {`) and the four
`_z_interest_send_decl_*` of the push.

Where the shape costs: a declaration is told by TWO fan-outs, one over the unicast faces and one
over the groups, each with its own walk, its own test of the entity's links
(`link_sets::face_link`, `link_sets::reaches_group`), its own message builders (the faces'
lent writer, the groups' `multicast_tx_group_*`) and its own call site in each of
`declare_row`, `undeclare_row`, `unwatch`, `ask_liveliness_subscriber`, `end_interest`; a refused
send is answered two ways (`OnRefusal::Forget` for an entity, `OnRefusal::Undo` for a key
expression); and the state a face is told when it comes up is read by a body of its own
(`tell_lap`, `emit`, `declared_at`) while a group's member that asks is answered by another
(the group stage's answer, `answer_asks`).

## 2. The reference: what zenoh-pico does

- **Live change.** `_z_declare_subscriber` registers the row, builds the message and calls
  `_z_send_declare` once (`vendor/zenoh-pico/src/net/primitives.c` @
  `_z_declaration_t declaration = _z_make_decl_subscriber(&wire_expr, s._id);`). `_z_send_n_msg`
  (`vendor/zenoh-pico/src/transport/common/tx.c` @ `z_result_t _z_send_n_msg(_z_session_t *zn,`) writes it once
  into the transport's one buffer under one sequence number and `_z_transport_tx_flush_buffer`
  (`vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_flush_buffer(`) hands the same bytes to
  each peer's socket, ignoring each peer's result. On a multicast transport the one send is the
  group's.
- **A refused send.** A client returns the send's error and unregisters the row
  (`vendor/zenoh-pico/src/net/primitives.c` @ `_z_unregister_subscription(_Z_RC_IN_VAL(zn), _Z_SUBSCRIBER_KIND_SUBSCRIBER, &sp_s);`, and `_z_declare_resource` at
  `vendor/zenoh-pico/src/net/primitives.c` @ `_z_unregister_resource(zn, *out_id, NULL);`); a peer's send to
  its peers fails only when the message cannot be written, since the flush drops each peer's
  result.
- **A new unicast peer** is pushed key expressions, subscribers, queryables, tokens, then
  `DeclareFinal(0)` (`vendor/zenoh-pico/src/session/interest.c` @
  `_Z_RETURN_IF_ERR(_z_interest_send_declare_final(zn, 0, peer));`). A client that reconnects sends its cached list
  of declaration messages again (`Z_FEATURE_AUTO_RECONNECT`, `_z_cache_declaration` at
  `vendor/zenoh-pico/src/net/primitives.c` @ `_z_cache_declaration(zn, n_msg);`).
- **An Interest** is ignored on unicast
  (`vendor/zenoh-pico/src/session/interest.c` @ `return _Z_RES_OK;  // Nothing to do on unicast`); on a
  multicast transport its CURRENT part is answered with the matching declarations and a Final,
  and its FUTURE part keeps nothing (`vendor/zenoh-pico/src/session/interest.c` @
  `z_result_t _z_interest_process_interest(_z_session_t *zn, const _z_wireexpr_t *wireexpr,`).

## 3. The structure

### 3.1 The model and its sources

A session's declarations (its key expressions, entities and the Interests it asks) are one state,
the session's tables; every peer behind a link or a group holds a REPLICA of the part of it that
reaches it. Keeping replicas of a state that one writer changes is a solved problem with a
textbook form, and the form has two operations and one failure rule:

1. **Delta.** A change of the state is sent to every replica in the current view as it is made:
   Demers et al.'s "direct mail" (A. Demers, D. Greene, C. Hauser, W. Irish, J. Larson, S. Shenker,
   H. Sturgis, D. Swinehart, D. Terry, "Epidemic Algorithms for Replicated Database Maintenance",
   PODC 1987), the delta of delta-state replication (P. S. Almeida, A. Shoker, C. Baquero, "Delta
   State Replicated Data Types", J. Parallel Distrib. Comput. 111, 2018).
2. **State transfer.** A replica that joins the view, or comes back, is sent the whole state once,
   after which deltas keep it: the state transfer of virtual synchrony (K. Birman, T. Joseph,
   "Exploiting Virtual Synchrony in Distributed Systems", SOSP 1987) and Demers et al.'s
   anti-entropy reduced to its one-sided form, since only one side writes. A replica that asks
   for a part of the state (an Interest) is sent that part by the same transfer, filtered: the
   subscription forwarding of content-based publish/subscribe, where a neighbour's filter decides
   what is forwarded to it (A. Carzaniga, D. S. Rosenblum, A. L. Wolf, "Design and Evaluation of a
   Wide-Area Event Notification Service", ACM TOCS 19(3), 2001).
3. **Fail-stop exclusion.** A replica that cannot take a delta leaves the view, and its return is
   a join (Birman and Joseph; F. B. Schneider, "Byzantine Generals in Action: Implementing
   Fail-Stop Processors", ACM TOCS 2(2), 1984). No other repair is needed, because the transfer
   at the return is complete.

The state is the tables and nothing else: no list of sent messages beside them (zenoh-pico's
reconnect cache is such a list) and no per-replica copy of what it holds. Order is the state's
dependency order (key expressions before what names them), which zenoh-pico's push keeps too.

### 3.2 The three pieces

**A destination** is one place a replica is reached through, numbered by its `LinkSlot` (the one
name space of `docs/design/entity-link-sets.md` section 3): the dialled face (slot 0), a
listener's faces (slot n+1), a group (slot 32+k), an attached link (the slot it states). It
answers four things: whether it is up, its slot, whether it has had its transfer (`synced`), and
`send(&Delta) -> Sent`. A group sends in its own dialect (the ids and keys its
`GroupDeclarations` give, whether it is told retractions, key expressions, liveliness and filter
asks); a unicast face in the row's. The set of destination types is closed, one enum chosen by
the build's features (U3's rule, `docs/design/u3-closed-link-set.md`); a build with one kind of
destination has one variant and no tag test.

**A delta** is read once off a row, before any destination is walked: `Declare(row)`,
`Retract(retraction)`, `Ask(interest)`, `EndAsk(id)`, `Final(id)`. It is the lent declaration of
entity-machine E1 (`docs/c-abi-migration/entity-machine.md` section 5a) widened to the Interests the
session asks and to the retractions. `replay::Declared`, `Retract` and the groups'
`GroupEntity` become this one value.

**One admit predicate** says whether a delta of a row goes to a destination:

    admits(row, dest) = dest.up && dest.synced && !dest.excluded
                        && row.links.admits(dest.slot)        // link-sets
                        && dest.asked(row)                    // interest-future

Each factor is the build's: without `link-sets` the row's links are zero-sized and `admits` is
`true` by type; without `interest-future` `asked` is `true`; where the transfer runs inline
under the session's lock (one send place, `wz_one_send_place`) `synced` is `true` by type;
without the capability `declaration-refusal-excludes` (section 4) no refusal sets `excluded`,
which is then no field and `false` by type. `excluded` is a factor of its own, not `up`, because
the end of a link is carried out after the session's lock (`wire.abort`): from the refusal to
that end, no later delta may reach the destination.

### 3.3 The three operations

- **`fan_out(delta)`**, one body, out of line: walk the destinations once, send the delta to
  each the predicate admits. It replaces `announce_on`, `retract_at`'s two loops, the group
  loops of `announce_row`, `declare_row` (the filter's ask), `unwatch` (the filter's end),
  `ask_liveliness_subscriber` and `end_interest`.
- **`transfer(dest, filter, end)`**, one body, out of line: scan the tables in dependency
  order, send each row the filter and the predicate's link factor admit, then `end` (the
  `DeclareFinal` of the initial interest, or of the Interest answered, or none), and mark the
  destination synced. It is called by a face coming up (filter: everything, end: Final(0) where
  the peer hat applies, as now), by a group member's or a linked peer's Interest (filter: the
  Interest's kinds and key, end: Final(id)), and by `zext_session_redeclare` (every destination). It
  replaces `tell_lap`, `emit`, `declared_at`, `redeclare_on` and the group stage's answer to
  a CURRENT Interest. Under a reachable `declaration-sync-pacing` the transfer runs in turns, its
  place kept by the destination's `ReplayCursor` (as now, and only there).
- **The failure rule**, in `fan_out` alone, one path in every build (contract K6, the ruling on
  R1): a destination's refusal is that destination's state, not the operation's, and vetoes no
  other replica; nothing is taken back from a destination that took the delta, in any form. Where
  the capability `declaration-refusal-excludes` is on, the refusal sets the destination's
  `excluded` factor and its link is ended; its return is a join, which its transfer repairs.
  Where it is off (the zenoh-pico preset) the refusal sets nothing and the destination misses the
  delta, as zenoh-pico's peer drops each peer's send result
  (`vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_flush_buffer(`). The caller is
  refused only when the declaration fails as a whole: by local admission (room, key, id; a key no
  link could carry, judged by the outbound key gate, is refused before the walk), or in a client
  session, whose one destination refusing is every destination it has, where the row is removed
  and the refusal is the caller's error, as zenoh-pico's client does
  (`vendor/zenoh-pico/src/net/primitives.c` @ `_z_unregister_resource(zn, *out_id, NULL);` for a key expression,
  `vendor/zenoh-pico/src/net/primitives.c` @ `_z_unregister_subscription(_Z_RC_IN_VAL(zn), _Z_SUBSCRIBER_KIND_SUBSCRIBER, &sp_s);` for an entity). Such a
  refusal excludes nothing: the declaration goes back whole, so the destination missed nothing
  that stands, and the client's one link stays in the view.

The engine's `declare_row` and `undeclare_row` become: the tables' operation, one
`fan_out`, and what is let go of after the lock. The per-kind ask they build stays until D9's
one relation (its design `docs/design/d9-entity-relation.md`, on branch `d9-entity-1202`) takes
it.

### 3.4 How the link sets' intent survives

The 12-01 ruling's intent is that a stated set decides, for each signal, which links and groups
carry it, in every engine. In this structure that is one factor of one predicate: the row's
`RowLinks` tested against the destination's `LinkSlot`, in the one fan-out and the one transfer.
Because groups are destinations with slots, the group exception (`link_sets::reaches_group`)
disappears into the same test, and the rows of section 4.3 of the link-sets design that read
"announce and retract on the allowed faces and groups only" and "replay a row to the face only if
its set allows the face's slot" are each one line, not four call sites. Nothing of the link sets'
behaviour changes; the pico preset builds none of it, as now.

## 4. Contracts

The contract ruling of 2026-12-02: a preset's contract is exactly the contract of what it
replaces; a stronger guarantee is a switch, off in the pico preset, on where a wz profile states
it.

| | contract | zenoh-pico | wz today | after D4 | switch |
|---|---|---|---|---|---|
| K1 | a declaration is sent once to every destination that is up | yes (one send on the transport) | yes, by two fan-outs | yes, by one | none |
| K2 | a unicast peer that comes up is told the state, then Final(0) | yes (`vendor/zenoh-pico/src/session/interest.c` @ `z_result_t _z_interest_push_declarations_to_peer(`) | yes (`tell_in_one_lap`) | yes (`transfer`) | none |
| K3 | a group member's CURRENT Interest is answered, then Final(id) | yes (`vendor/zenoh-pico/src/session/interest.c` @ `if (_Z_HAS_FLAG(flags, _Z_INTEREST_FLAG_CURRENT)) {`) | yes (group stage) | in zenoh-pico's dialects, from the tables by the transfer's scan, filtered; nothing in zenoh's (section 4.1) | none |
| K4 | a linked peer's Interest is answered | no (`vendor/zenoh-pico/src/session/interest.c` @ `return _Z_RES_OK;  // Nothing to do on unicast`) | under `interest-answer` | the same, the filter of `transfer` and the `asked` factor | `interest-answer` (exists), off in the preset |
| K5 | a FUTURE Interest filters later deltas | no | under `interest-future` | the `asked` factor | `interest-future` (exists), off |
| K6 | a refused send | client: error, row removed; peer: ignored | entity: row kept, link kept (`Forget`); keyexpr: taken back from every face, error (`Undo`); a lap: the link ends | nothing undone in any build: the declaration stands at every other destination (the client: error, row removed); the refusing destination excluded where the switch is on, missed where it is off | `declaration-refusal-excludes`, off in the preset, on in wz's release profiles |
| K7 | the transfer paced in turns | no | `declaration-sync-pacing` | the same | the policy (exists), its domain off in the preset |
| K8 | per-entity link sets | no | `link-sets` | one factor | `link-sets` + `entity-link-restriction` (exist), off |
| K9 | a declaration made while a destination's transfer is owed is told once, by the transfer | n/a (the push runs at once) | `lap_owed` | `synced`, only where the transfer is deferred | none (a correctness rule) |
| K10 | a retraction goes only where the declaration went | no (sent to all; unknown ids are ignored) | yes | yes, the same predicate | none (no peer can tell the two apart) |
| K11 | `zext_session_redeclare` | no | `redeclare` | `transfer` to every destination | `redeclare` (exists), off |
| K12 | an undeclaration joins the calls in flight (P11) | yes | yes | unchanged; not this lane's | none |

**Ruling R1 (2026-12-02).** The standing rule decides it: a preset matches what it replaces, and
a stronger guarantee is a switch. The structure stays one predicate: "excluded on refusal" is the
`excluded` factor of section 3.2, and the switch decides only whether a refusal sets it; there is
no second path. The zenoh-pico preset leaves it off and diverges as zenoh-pico's peer does
(`vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_flush_buffer(`, the model's run without
`Exclusion`, section 8.1); wz's release profiles turn it
on. A destination's refusal vetoes no other replica in either form: there is no undo, and a key
expression a peer refused is not taken back from the peers that took it, as zenoh-pico's peer
takes nothing back (it unregisters a key expression only when its one send fails whole,
`vendor/zenoh-pico/src/net/primitives.c` @ `_z_unregister_resource(zn, *out_id, NULL);`). The caller is refused only when the declaration fails as a whole: local
admission, or a client whose one destination refused, which takes zenoh-pico's form in that
preset: the error, and the row removed. A client's refused key expression is refused so from
D4.1, and a client's refused entity from D4.4, which ends the entity kept and reported made.

The switch is recorded as wz's switches are (`docs/c-abi-migration/contract-switches.md`,
section 1), and lands with D4.4:

- the capability `declaration-refusal-excludes` of `deploy/wz-config.toml` (`[[capability]]`,
  `upstream_off = ["zenoh-pico"]`, on in a build that names nothing), whose Kconfig symbol
  `scripts/lib/wz_config.py` generates into `deploy/Kconfig.capabilities`:
  `CONFIG_WZ_CAP_DECLARATION_REFUSAL_EXCLUDES` (`kconfig = "WZ_CAP_DECLARATION_REFUSAL_EXCLUDES"`),
  the cargo feature of the same name in `wz-capi-coop` and `wz-capi-pico`;
- its census row, C75 of `docs/c-abi-migration/contract-switches.md` (the next free row after
  C74), with the zenoh-pico evidence (`vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_flush_buffer(`,
  which drops each peer's `_z_link_send_wbuf` result), the
  value in each preset (zp n; the release profiles y), what breaks off (a peer that refused a
  delta keeps a stale or missing row until its lease ends) and the tests of each form;
- the gate rows of section 8.4.

### 4.1 A group member's Interest, by dialect

A group's dialect (`wz_capi_port::GroupDeclarations`) is the preset of what the group replaces,
and a member's Interest is answered exactly as that preset answers it
(`GroupDeclarations::answers_interests`). There is no switch for a stronger answer in a zenoh
dialect: it is added when a profile has a use for it.

- **zenoh's dialects (`None`, `Subscribers`) send a member nothing**: no JOIN, no declaration,
  no `DeclareFinal`. A member's Interest is answered through the face it came on
  (`zenoh/src/net/routing/hat/peer/interests.rs` @ `&ctx.src_face.primitives,`), its Final too
  (the same file, `fn send_declare_final(`, which sends through `hat_remote(dst).primitives`),
  and a multicast member's face is made with `DummyPrimitives`
  (`zenoh/src/net/routing/gateway.rs` @ `Arc::new(DummyPrimitives),`), which drops every
  declaration handed to it (`zenoh/src/net/primitives/mod.rs` @
  `fn send_declare(&self, _msg: &mut Declare) {}`). A zenoh dialect also refuses a CURRENT
  Interest that is not for tokens alone
  (`zenoh/src/net/routing/dispatcher/interests.rs` @
  `"Current interests may only refer to tokens (illegal)"`), and a peer ignores AGGREGATE; this
  is the contract of those dialects, which an answer of nothing meets for every Interest.
- **zenoh-pico's dialects (`Entities`, `Mapped`) answer a CURRENT Interest**: a JOIN ahead of
  the answer, so a member that has not yet seen the session admits it
  (`vendor/zenoh-pico/src/session/interest.c` @ `// Push a join in case it's a new node`), then
  the session's declarations that meet the Interest's kinds and key, in the group's dialect, then
  its `DeclareFinal` (`vendor/zenoh-pico/src/session/interest.c` @
  `_Z_SET_IF_OK(ret, _z_interest_send_declare_final(zn, id, NULL));`). The answer is read from
  the tables by the transfer's scan, in its order (`replay::answer_member`, key expressions
  first, and only under `Mapped`, the one dialect that tells the group the session's keyexprs);
  an entity is answered by the id the group is told it by (`GroupDeclarations::announced_id`),
  so one of the session alone, or one a link set keeps from the group, is not.
- **AGGREGATE is answered entity by entity.** zenoh-pico's answer reads no AGGREGATE flag
  (`vendor/zenoh-pico/src/session/interest.c` @
  `ret = _z_interest_send_decl_subscriber(zn, id, NULL, restr_key_opt);`), and the group keeps nothing of an
  Interest: a declaration made for the aggregate would outlive the last entity it stood for,
  while each entity's own retraction reaches the group.
- **The FUTURE of a group is met by announce.** The contract: a group's FUTURE is met by its
  announce, which may send wider than the restricting key, as a group always did. Every
  declaration and retraction
  reaches the group as a delta (section 3.3), so a member's FUTURE Interest needs no state of its
  own; the group keeps none, with `interest-future` or without, as zenoh-pico's multicast answer
  keeps nothing (`vendor/zenoh-pico/src/session/interest.c` @
  `z_result_t _z_interest_process_interest(_z_session_t *zn, const _z_wireexpr_t *wireexpr,`). A delta is told the group whatever key the
  Interest restricted, wider than the Interest asked.

The answer is the engine's: the session core's transport (`session-multicast`) no longer brings
its answer (`interest-answer`), and the engines that answer a group through the core's observer
name it themselves (`wz-runtime-tokio` and `wz-session-lwip`'s `transport-multicast`,
`wz-mcu-multicast-e2e`).

## 5. Alternatives rejected

- **Replay on Interest alone (S4 read literally).** zenoh-pico itself pushes to a new unicast peer,
  and a zenoh peer's open waits for Final(0) (`zenoh/src/net/routing/hat/peer/mod.rs` @
  `let do_initial_interest =`). Dropping the push would break both.
- **A list of sent messages as the replay source** (zenoh-pico's reconnect cache). A second copy of
  the state that can drift from the tables and needs the heap.
- **A per-destination record of what each replica holds** (a bit per row and destination, the
  full anti-entropy digest). RAM of rows times destinations, needed only to pace, where the
  cursor (one word a destination) suffices because the scan order is total.
- **Two families kept, the walk made generic over them.** Two instances, two walks, and the
  group's exception stays; U3's closed set is one enum.
- **Encoding once and copying the bytes to each face** (zenoh-pico's one buffer). zenoh-pico's
  buffer carries one sequence number for every peer
  (`vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_flush_buffer(`), which a zenoh unicast
  transport does not share; wz frames each face with its own. Writing the delta per destination
  through the one lent writer costs instructions per extra face, not bytes; the opprofile cells
  of section 8 decide whether a later step tries it.
- **A second path for the excluding form.** The ruling keeps one predicate: the switch sets a
  factor and adds no walk.
- **Undoing a declaration a destination refused** (taking it back from the destinations that took
  it, as a key expression was until D4.1). In delta-state replication one replica's refusal is
  that replica's state, not the operation's (Almeida, Shoker, Baquero, section 3.1); zenoh-pico's
  peer takes nothing back either. The caller hears a refusal only where the declaration failed
  whole.

## 6. The zero-overhead principle

What is not used is not paid for (B. Stroustrup, "The Design and Evolution of C++", 1994):
each generality is kept in the structure and cut, where a build does not use it, by
the build's type or a constant, so that the pico preset's image holds none of its code.

| generality | kept as | cut by | in the pico preset |
|---|---|---|---|
| several kinds of destination | one closed enum | features (`listen`, `group`, `app-transport`) | the kinds the preset builds |
| link sets | the `links` factor | `link-sets`: `RowLinks` zero-sized, `admits` true | absent |
| FUTURE Interests | the `asked` factor | `interest-future` (`wz_interest_future`) | absent |
| a linked peer's Interest | `transfer`'s filter on a face | `interest-answer` (`wz_interest_answer` and the crate's feature) | absent; a group's answer present |
| a paced transfer | the replay's pace over what the face is owed | `ReplayPacing::REACHABLE`, a constant | absent |
| a deferred transfer | `synced` | `wz_one_send_place`: true by type | as its send places say |
| exclusion | the `excluded` factor and its setter | `declaration-refusal-excludes`: no field, the factor `false` by type | absent |
| the caller's error (local admission; a client's one destination refusing) | the declaration's caller, on `fan_out`'s answer | none: every build | present |
| redeclare | a call of `transfer` | `redeclare` | absent |

The check that the preset image lacks what it does not use is part of the acceptance (section 8,
criterion 7).

## 7. Steps

Each step lands alone, behind no flag, with its tests, and is judged by section 8 against its own
base. The main session reads each with its readings helper.

| step | what | deletes | waits on |
|---|---|---|---|
| D4.0 | the main session's baseline readings of section 8 on the base; the model `docs/formal/DeclarationReplicas.tla` with its configurations (8.1); the pin of 8.2 that did not exist; the gate rows of 8.4 that hold on the base | nothing | none |
| D4.1 | `Delta` and `fan_out` over the unicast faces; the failure rule without exclusion: no undo, a key no link could carry refused at admission, a client's refused key expression its caller's error | `announce_on`, `retract_at`, `Declared`/`Retract` as two types, `OnRefusal` and the take-back of a key expression | D4.0 |
| D4.2 | `transfer`, the one turn of a destination's transfer, a lap of a destination that joins and a paced burst alike: the replay plans the turn (its places, and the initial interest's `Final` as its end change once nothing else is owed), `transfer_rows` tells it by one scan of the tables in their order and one send, and the replay settles it; a change is its own `SendTo`, the one body `fan_out` sends too; the redeclare reaches it through `begin_replay` | `tell_in_one_lap`, `tell_lap`, `emit`, `declared_at`, the per-place search of the tables, `replay_turn`, `tell_turn`, `end_initial_interest`, `Delta::tell` and its per-caller send closures | D4.1 |
| D4.3a | groups as destinations, in the coop engine alone: `GroupFace::tell`, the group's dialect as one body over a `Delta`, told by one walk of the groups beside `fan_out` (`Core::tell_groups`) for every declaration, ask and key expression change; a `Delta` carries what a group is told beside what a link is (an entity's `GroupDeclaration` and origin, a write filter's ask of the groups, which only its declaration names, `FilterAsk`, and which asks an Interest's end closes, `Asked`); a join again asks its liveliness subscribers by the same body | the group loops of section 3.3 but the entity's retraction, `announce_keyexpr`/`retract_keyexpr`/`ask_filter`/`end_filter`/`ask_liveliness`/`end_liveliness_ask` and `GroupFace::announce` as separate bodies, `replay::tell_group`, `Delta::tell_group` | D4.2 |
| D4.3b | the rest of D4.3: an entity's retraction told the groups by the same walk after its row went (`Delta::EntityGone`, its arm of `GroupFace::tell`), from the facts the undeclaration hands back, `Retracting<Key>` (D9's work taken by cherry-pick, Change-Id `Ic4d358e046dec6fe8e71f6112da88a096a5f0ad5`), which hands the entity's kind, origin, key, retraction key and the form its key was named by on the wire (`wire_form`) by value, an entity retracted by its id alone included; a group's half of them is `group::Gone` | `retract_from_group`, `with_group_entity`, `GroupFace::retract` as a body apart, `GroupEntity`, and `remove_row`'s group loop | D4.3a and D9's `Retracting<Key>`; built on D2's one transport where D2 has landed |
| D4.3c | a member's CURRENT Interest answered by the engine from the tables, in the group's dialect (section 4.1): `replay::answer_member` by the transfer's scan, the JOIN ahead where the dialect answers; the session core's `session-multicast` without `interest-answer` | the group stage's CURRENT answer (`answer_asks`, the engine's use of `GroupKeyexprAnswers`) and the observer's answer to a coop group's member | D4.3a |
| D4.4 | the rest of the failure rule of R1: the `excluded` factor behind `declaration-refusal-excludes`, a client's refused entity its caller's error with its row removed by the undeclaration's own body (`remove_row`, nothing of the entity told); the capability, its census row C75 and its gate row | a client's refused entity kept and reported made | D4.1 |
| D4.5 | a linked peer's Interest and FUTURE as the filter and the `asked` factor (section 7.1); built by lane D1 after D1.9's query half (`docs/design/receive-one-reader.md` section 8.5), on a main that holds D6.5b (no round left to answer in), and its answer is written in the Interest's arm | `settle_links` and the kept Interests' own reconcile walk | D4.2; judged on a wz profile with the switches on and on the preset (no change) |

### 7.1 D4.5's form

Fixed before its code, by lane D1, which builds D4.5 with D1.9: the answer to a linked peer's
Interest is written where the Interest is read, with no stage between them.

- **The Interest's arm.** A linked peer's Interest is read by its own arm of the one dispatch,
  where the session answers its links' Interests (`interest-answer` and its policy); otherwise
  the link drops it unread, as now. An Interest with neither CURRENT nor FUTURE (its end) retires
  what the face keeps of it. A CURRENT one is answered by `answer_link`, the transfer's scan of
  the tables in their order filtered by the Interest's kinds and key: each entity it asks for and
  the face's link admits, written through the face's actions stamped with the Interest's id, then
  its `DeclareFinal`. An AGGREGATE Interest is answered, for each kind it asks, by one
  declaration under its own key where an entity of that kind meets it, by id 0 where the
  Interest is not FUTURE, as zenoh answers one
  (`zenoh/src/net/routing/hat/peer/interests.rs` @ `fn send_current_subscribers(`) and as a
  zenoh-pico client's write filter reads it (it matches an aggregate's reply by key equality).
- **The `asked` factor.** Under `interest-future` a face whose peer is a client, of a session
  that is not one, is told a subscriber only where one of the FUTURE Interests it keeps asks for
  it, as zenoh's peer and router tell a south-bound face only what its remote Interests ask
  (`zenoh/src/net/routing/hat/peer/pubsub.rs` @ `fn maybe_propagate_subscriber(`); every other
  face is told every delta, as without the switch. A delta it asks for by a plain Interest is told
  as the declaration itself, with no Interest's id, as zenoh tells a FUTURE one; one it asks for by
  an AGGREGATE Interest is told as that Interest's declaration under its own key, once, at the
  first subscriber that meets it, and retracted after the last that met it went. The face keeps a
  FUTURE Interest in the session core's rows of its peer's Interests (`interest-future`'s rows,
  their pools and quotas); nothing is staged.
- **What it deletes.** The settles of the faces after a declaration and after a run of Pushes
  (`settle_faces`, `settle_links`, `Dispatch::settle`, `settle_set`), the reconcile of the
  kept Interests (`reconcile_face`), and every drain of a stage by the engine
  (`flush_pending_replies`, `drain_after`): the engine links none of the session core's stage of
  answers (`drain_declare_replies`, `drain_query_replies`, the staged chains) in any build.
- **What it leaves.** A FUTURE Interest of queryables or tokens is not kept: a face is told every
  queryable and token as without the switch, so the `asked` factor reads subscribers alone. A
  later step keeps them in the same rows.
- **Its tests**, each in the commit of the branch it judges:
  - `a_links_current_interest_is_answered_in_its_arm_with_its_final`: the declarations its kinds
    and key ask, stamped with its id, then its `DeclareFinal`, and nothing left staged after the
    record (the CONTROL is an Interest of no kind, answered by its Final alone).
  - `an_aggregate_current_interest_is_answered_under_its_own_key_by_id_zero`, and its FUTURE twin
    answered by the id its kept row took.
  - `a_client_face_is_told_a_subscriber_only_where_a_kept_future_interest_asks_for_it`: a peer's
    face beside it is told every subscriber (the CONTROL), the client's only the asked one, as
    the declaration with no Interest's id.
  - `an_aggregate_future_interest_is_told_once_and_retracted_after_the_last_match`.
  - `an_interests_end_retires_what_the_face_keeps`: a subscriber declared after it is not told to
    the client's face.
  - restated on the arm: `tests.rs`'s `a_subscriber_declared_after_a_peers_interest_is_answered_by_the_declaration`
    (on a client's face) and `tests/link_interest.rs`'s answers to a pico client's write filter and
    querier; the preset's images byte-identical (no `interest-future`, every face told every
    delta).

## 8. Acceptance (fixed before any code of D4)

A step is accepted when, measured as ADR 0168 (`vendor/sce/docs/adr/0168-...`, section
"Acceptance") measures, its tree DOMINATES its base: both sides one toolchain, one host, one run
of each harness, the base being the step's merge base and nothing else. No axis may be worse, and
criterion 1 must fall on the api image, with two stated exceptions: D4.0 changes no byte of either
image (byte-identical to its base), and D4.5, which the preset does not build, leaves both
preset images byte-identical and must fall on a wz profile's image built with `interest-answer`.
"Not higher" keeps no tolerance; a figure that differs between two runs of one build is a defect
of the measure, reported as such, not a verdict.

1. **Loaded bytes.** On `pico-api-coop-nostd` and `pico-client-coop-nostd`, the stripped
   library's bytes of every `SHF_ALLOC` section that holds contents (the 12-02 ruler) are lower in
   total on the api image and not higher on the client, and no area of the size ledger's
   classification is higher on either. Each figure is reported beside zenoh-pico's best build (its
   public exports only, the same optimisation, LTO, `--gc-sections`). Static RAM (`.data` +
   `.bss`) is not higher.
2. **Receive, open, fragment.** The callgrind of one received message, of one open and of one
   fragmented message, each collected by `--toggle-collect` on its entry and divided by the count
   (ADR 0168's amended measure), is not higher.
3. **Declare.** `scripts/pico-compare.sh opprofile declare-sub declare-pub declare-qbl`, on tcp
   and on multicast (`PICO_CMP_TRANSPORT`): the wz arm's instructions per operation, the stages' sum
   without the wait, are not higher; the zenoh-pico arm's figure is reported beside it.
4. **Stack.** The stack bound the stack gate derives for each image is not higher.
5. **MCU.** Every bare-metal image the size ledger holds: text + rodata + data not higher, and its
   static RAM not higher.
6. **Behaviour (a precondition, not a criterion).** The pins of 8.2 and the model of 8.1 pass.
7. **What the preset does not use is not linked.** The rows of section 8.4 pass in the
   capability-cost gate (`scripts/lib/capability_cost_gate.py`), each from the step it names on,
   and the explain report attributes 0 bytes to the source lines of `replay_cursor.rs`,
   `replay_pacing.rs` and `link_restriction.rs` on both pico-preset images, as on the base.

### 8.1 The model

`docs/formal/DeclarationReplicaService.tla` (the promise) and `DeclarationReplicas.tla` (the
protocol, which `Refines` the promise), written in D4.0 and declared in `docs/formal/models.json`:
one writer, two destinations, one key expression and two entities, one of them limited to one
destination; deltas, a transfer that may be deferred, refusal, exclusion and return, a reliable
ordered link per destination. Invariants: `AtMostOnce` (no peer told a row it holds), `InOrder`
(no entity before its key expression), `Exact` (a synced destination whose link is read to its end
holds exactly the state it admits). Run by hand with TLC 1.7.4: the base holds (1,482 distinct
states, `Refines` with it); `_without_synced` breaks `AtMostOnce`, `_without_order` breaks
`InOrder`, and `_without_exclusion`, the zenoh-pico preset's form, breaks `Exact` and still refines
the promise, which without the switch does not hold `Exact`. A refusal changes only the refusing
destination, in the model as in the ruling: no undo exists to model.

### 8.2 The behaviour pins

Kept passing at every step, in `crates/wz-capi-coop/src/tests/`:

- the transfer's order: `replay.rs` `every_form_of_the_replay_tells_the_new_peer_the_same_declarations_in_the_same_order`,
  and, added by D4.0, `the_replay_tells_a_key_expression_before_the_subscriber_that_names_it`
  (red under a transfer that tells the entities first, the model's run without `KeysFirst`);
- one Final(0): `replay.rs` `a_peer_face_is_sent_the_initial_final_once_after_its_replay`,
  `a_face_taken_off_a_port_is_sent_the_initial_final_once_after_its_replay`;
- a declaration made while a transfer is owed told once: `replay.rs`
  `a_declaration_made_before_the_first_lap_is_told_once`,
  `a_declaration_made_during_the_replay_is_told_once_in_its_turn`;
- a retraction not sent where the declaration was not: `replay.rs`
  `a_retraction_during_the_replay_is_sent_only_if_the_peer_was_told`;
- the link sets' declare, retract and transfer: `link_sets.rs`
  `a_subscriber_on_a_set_is_declared_replayed_and_retracted_on_the_faces_of_its_set`;
- the redeclare: `tests.rs`
  `a_session_redeclares_over_each_link_that_is_up_and_a_closed_one_refuses`;
- added with their steps: a key expression no link could carry refused at admission in a
  client's and a peer's session, and a refusal failing a declaration whole in a client's session
  alone (D4.1: `entity_tables.rs` `a_key_expression_no_link_could_carry_is_not_declared`,
  `engine/replay.rs` `a_refusal_fails_a_declaration_whole_in_a_clients_session_alone`); a
  member's CURRENT Interest answered with the matching rows and Final(id) in zenoh-pico's dialects and with nothing in zenoh's, an AGGREGATE one entity by entity, and a later declaration reaching a member under `interest-future` by announce (D4.3c: `tests/group.rs`); a client's
  refused entity returned as an error with its row gone, and a refusing destination excluded only
  under the capability (D4.4: `entity_tables.rs`
  `a_declaration_a_link_refuses_fails_a_clients_session_and_stands_in_a_peers`,
  `engine/replay.rs` `a_refusal_excludes_a_destination_until_its_link_is_gone`).

### 8.4 The gate rows

The absence and presence the acceptance reads are rows of the capability-cost gate
(`scripts/lib/capability_cost_gate.py`: `forbid`, `require` and `REMOVED` of its cases), each
landing with the step that makes it true. `scripts/lib` is the main session's: the lane hands
each row with its step's commit.

| row | pattern | how | cases | from |
|---|---|---|---|---|
| `LINK_INTEREST_ANSWER` (exists) | `wz_capi_coop::engine::Core\b.*::settle_links\b` | forbid | pico-api-coop-nostd | the base |
| `KEPT_INTEREST_RECONCILE` (exists) | `wz_capi_coop::engine::registry::reconcile_face\b` | forbid | pico-api-coop-nostd | the base |
| `PACED_TRANSFER` | `wz_session_core::replay_cursor::`; definition `\bReplayCursor\b` in `crates/wz-capi-coop/src` | `REMOVED` (S2-4: the tables keep what each face was told, so a replay counts no place) | every case of the engine (reading: pico-client-coop-nostd) | D4.0 |
| `TURN_BODIES` | definition `\bfn\s+(tell_turn\|replay_turn\|end_initial_interest)\b` | `REMOVED` | every case of the engine (reading: pico-api-coop-nostd) | D4.2 |
| `FAN_OUT` | `wz_capi_coop::engine::replay::fan_out\b` | forbid (removed, S2-1: the one writer of what a face is owed tells every change) | pico-api-coop-nostd | D4.1 |
| `ANNOUNCE_ON`, `RETRACT_AT` | `wz_capi_coop::engine::replay::(announce_on\|retract_at)\b`; definition `\bfn\s+(announce_on\|retract_at)\b` | `REMOVED` | every case of the engine (reading: pico-client-coop-nostd) | D4.1 |
| `TRANSFER` | `wz_capi_coop::engine::.*::transfer\b` (`#[inline(never)]`) | require | pico-api-coop-nostd, pico-client-coop-nostd | D4.2 |
| `TELL_LAP` | `wz_capi_coop::engine::.*::(tell_lap\|tell_in_one_lap\|declared_at)\b`; definition `\bfn\s+(tell_lap\|tell_in_one_lap\|declared_at)\b` | `REMOVED` | every case of the engine (reading: pico-client-coop-nostd) | D4.2 |
| `GROUP_DECLARATION_ARMS` | definition `\bfn\s+(announce_keyexpr\|ask_filter\|end_filter\|ask_liveliness\|end_liveliness_ask)\b`, and `\bfn\s+retract_keyexpr\b` in `crates/wz-capi-coop/src/engine/group.rs` (the engine's own `retract_keyexpr` is the walk of a key's retraction, which stays) | `REMOVED` | every case of the engine (reading: pico-api-coop-nostd) | D4.3a |
| `GROUP_RETRACTION_BEFORE_ROW` | definition `\bfn\s+(retract_from_group\|with_group_entity)\b` | `REMOVED` | every case of the engine (reading: pico-api-coop-nostd) | D4.3b |
| `GROUP_STAGE_ANSWER` | definition `\bfn\s+answer_asks\b` in `crates/wz-capi-coop/src/engine/group.rs` | `REMOVED` | every case of the engine (reading: pico-api-coop-nostd) | D4.3c |
| `REFUSAL_EXCLUDES` | `wz_capi_coop::engine::.*::exclude_refusing\b` (`#[inline(never)]`) | forbid; require in pico-default, whose defaults turn the capability on | forbid: pico-api-coop-nostd, pico-client-coop-nostd | D4.4 |
| `SETTLE_LINKS` | `LINK_INTEREST_ANSWER` and `KEPT_INTEREST_RECONCILE` move to `REMOVED` (definitions `\bfn\s+settle_links\b`, `\bfn\s+reconcile_face\b`) | `REMOVED` | every case of the engine | D4.5 |

### 8.3 Prediction (accepts nothing, rejects nothing)

Of the 33,286 B (api) and 14,042 B (client) of section 1.2 and the group arms inside `group.rs`:
D4.1 and D4.2 -2,000 to -4,000 B api, -500 to -1,500 B client; D4.3 -2,000 to -5,000 B api, 0
client; D4.4 -300 to -1,000 B on both; D4.5 0 on the preset. In all, -4 to -10 KB api and -0.5
to -2.5 KB client, below the report's S4 range, for the reasons of section 1.2. A step whose
measurement leaves its band is followed by a correction of this model, recorded here; the verdict
is the criteria's.

Correction after D4.2 and D4.4, read off the lane's twin of pico-api-coop-nostd (text symbols
of `nm -S`, same host as the D4.1 build): D4.2 and D4.4 land at the size D4.1 left, not in their
bands. D4.2 moved the transfer's bodies (`look` 6,068 to 5,210 B, `Delta::tell` 1,321 B and its
three send closures 150 B gone, `Delta`'s `send_to` 1,345 B, `transfer` 912 B, `fan_out` 594 to
510 B): -156 B, because D4.1 had already made the per-row body one. D4.4's client take-back cost
+1,430 B in `declare_row` as a body of its own; taken by the undeclaration's body (`remove_row`,
out of line) it costs +10 B there and +119 B in `remove_row` and `undeclare_row` together. The
two steps together: -27 B of text; the loaded bytes of the image equal D4.1's before the last
step of D4.2 (one reach of the face per turn), which a second host reads as -80 B more. What
remains of the bands is D4.3's.

Correction on pico-client-coop-nostd, which the main session read +481 B over D4.1 after D4.2
and D4.4: the loop of a turn's places in `transfer` and the walk of `fan_out` were each made more
than once, one copy for each answer of the hold that a test inside the loop read, though the
hold of the dial role's face alone gives one answer for the whole call. The hold now says before
any send whether it lends a link (`lends_no_link`, never in a build whose sends find the face's
place themselves): a turn it lends none stops at its first place, and a change with nothing to
send walks no face where no pace is kept. Text of the lane's twins: `transfer` 962 to 601 B and
`fan_out` 464 to 256 B on the client (-569 B), `fan_out` 510 to 409 B on the api (-101 B).

## 9. Documents this amends, and why

- `docs/c-abi-architecture.md`: the L3 row of section 3 (line 212, "what a face that comes up
  is told again (`replay`)") becomes the declarations' fan-out and transfer; section 8.6 (lines
  464-466, a redeclare as a debt of the face) becomes the transfer's `synced` mark; the
  `turn_replay` row of section 8.14.4 (line 829) holds only where a pace is reachable.
- `docs/design/entity-link-sets.md` section 4.3: the declare/retract and replay rows are one
  predicate in one fan-out and one transfer, the group's slot tested as a face's.
- `docs/c-abi-migration/entity-machine.md`: E1's one tell is the destination's send; the
  declaration part of E6 (the groups' legs) is D4.3.
- `docs/design/u1-one-session-core.md` section 3.4: the row "`turn_replay`, `engine/replay.rs`,
  `engine/told.rs` go to the core's tell" splits: `told.rs` is the faces' watch, not the
  declarations', and `replay.rs` becomes this note's fan-out and transfer.
- `docs/formal/README.md` and `models.json`: the two modules and their runs (D4.0).
- The module notes of `crates/wz-capi-coop/src/engine/replay.rs` and the `interest-answer` /
  `interest-future` comments of `crates/wz-capi-coop/Cargo.toml`, in the step that changes them.

## 10. Interlocks

- **D2** (multicast as one transport): D4.3 is built on D2's transport where D2 landed first;
  otherwise on today's `GroupFace`, and D2 inherits the destination's send.
- **D9** (one entity relation): `transfer`'s scan is a scan of D9's relation in dependency order
  once it lands, of the per-kind lists until then.
- **D1** (one reader, one dispatch): the received Interest is handed to `transfer`; nothing else
  is shared.
- **D3** (the layers collapsed): the doors' per-kind `declare_on` / `declare_filtered` are D3's.

## 11. What this note does not claim

- That D4 alone closes the report's S4 range: section 8.3 predicts less, and why.
- Any figure for zenoh-pico's declaration bodies beyond the report's job sum.
- That the client's change of K6 is free on the wire: it is zenoh-pico's contract, judged by
  section 8 like the rest.
