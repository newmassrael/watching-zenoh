# D4: a session's declarations, sent once and transferred whole

Status: design, 2026-12-02, for the main session's ruling. Nothing here is built. Lane D4 of the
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
   `z_result_t _z_interest_push_declarations_to_peer(`, called from
   `src/transport/unicast/accept.c:149` and `src/transport/manager.c:245`). The function the row
   cites, `_z_interest_replay_declare` (`interest.c:597`), replays the REMOTE declarations to a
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
per kind, one `_z_send_declare` (`src/net/primitives.c:52`) and the four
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
  `_z_send_declare` once (`src/net/primitives.c:230-245`). `_z_send_n_msg`
  (`src/transport/common/tx.c:486`) writes it once into the transport's one buffer under one
  sequence number and `_z_transport_tx_flush_buffer` (`tx.c:139-152`) hands the same bytes to
  each peer's socket, ignoring each peer's result. On a multicast transport the one send is the
  group's.
- **A refused send.** A client returns the send's error and unregisters the row
  (`primitives.c:242-245`, `_z_declare_resource` at `primitives.c:106-109`); a peer's send to
  its peers fails only when the message cannot be written, since the flush drops each peer's
  result.
- **A new unicast peer** is pushed key expressions, subscribers, queryables, tokens, then
  `DeclareFinal(0)` (`interest.c:194-200`). A client that reconnects sends its cached list
  of declaration messages again (`Z_FEATURE_AUTO_RECONNECT`, `_z_cache_declaration` at
  `primitives.c:56-60`).
- **An Interest** is ignored on unicast (`interest.c:535`, "Nothing to do on unicast"); on a
  multicast transport its CURRENT part is answered with the matching declarations and a Final,
  and its FUTURE part keeps nothing (`interest.c:531-590`).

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

    admits(row, dest) = dest.up && dest.synced
                        && row.links.admits(dest.slot)        // link-sets
                        && dest.asked(row)                    // interest-future

Each factor is the build's: without `link-sets` the row's links are zero-sized and `admits` is
`true` by type; without `interest-future` `asked` is `true`; where the transfer runs inline
under the session's lock (one send place, `wz_one_send_place`) `synced` is `true` by type.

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
  Interest's kinds and key, end: Final(id)), and by `zext_redeclare` (every destination). It
  replaces `tell_lap`, `emit`, `declared_at`, `redeclare_on` and the group stage's answer to
  a CURRENT Interest. Under a reachable `declaration-sync-pacing` the transfer runs in turns, its
  place kept by the destination's `ReplayCursor` (as now, and only there).
- **The failure rule**, in `fan_out` alone: a destination that refuses a delta is excluded
  (its link ends; the transfer at its return repairs it). A delta that cannot be made at all
  (a key past the codec's bound) is refused before the walk, to the caller. In a build of one
  destination (a client: no `listen`, no `group`) the destination's refusal is the caller's
  error and the row is removed, as zenoh-pico's client does. `OnRefusal` and the key
  expression's `Undo` go (contract K6, ruling R1).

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
| K2 | a unicast peer that comes up is told the state, then Final(0) | yes (`interest.c:194`) | yes (`tell_in_one_lap`) | yes (`transfer`) | none |
| K3 | a group member's CURRENT Interest is answered, then Final(id) | yes (`interest.c:550`) | yes (group stage) | yes (`transfer`, filtered) | none |
| K4 | a linked peer's Interest is answered | no (`interest.c:535`) | under `interest-answer` | the same, the filter of `transfer` and the `asked` factor | `interest-answer` (exists), off in the preset |
| K5 | a FUTURE Interest filters later deltas | no | under `interest-future` | the `asked` factor | `interest-future` (exists), off |
| K6 | a refused send | client: error, row removed; peer: ignored | entity: row kept, link kept (`Forget`); keyexpr: taken back from every face, error (`Undo`); a lap: the link ends | client: error, row removed; otherwise the refusing destination is excluded | ruling R1 |
| K7 | the transfer paced in turns | no | `declaration-sync-pacing` | the same | the policy (exists), its domain off in the preset |
| K8 | per-entity link sets | no | `link-sets` | one factor | `link-sets` + `entity-link-restriction` (exist), off |
| K9 | a declaration made while a destination's transfer is owed is told once, by the transfer | n/a (the push runs at once) | `lap_owed` | `synced`, only where the transfer is deferred | none (a correctness rule) |
| K10 | a retraction goes only where the declaration went | no (sent to all; unknown ids are ignored) | yes | yes, the same predicate | none (no peer can tell the two apart) |
| K11 | `zext_redeclare` | no | `redeclare` | `transfer` to every destination | `redeclare` (exists), off |
| K12 | an undeclaration joins the calls in flight (P11) | yes | yes | unchanged; not this lane's | none |

**Ruling R1 (asked).** Two choices for a destination's refusal on a session of more than one
destination. (a) Exclude the destination in every build, as section 3.3 says: zenoh-pico's peer
ignores the refusal and keeps a peer that now lacks a declaration until its lease ends, a replica
divergence the ruling of 12-02 on self-undeclaration treats as a defect not copied. (b) Copy it:
ignore the refusal in the preset, exclude under a switch. This design recommends (a): one path,
and the only one whose replicas are provably equal to the state (section 8.1, the model). Either
way `Undo` goes: a retraction sent after a peer may have routed by the declaration does not
make the declaration unseen, so it gives no atomicity a caller can rely on (the compensation of
H. Garcia-Molina, K. Salem, "Sagas", SIGMOD 1987, restores semantic consistency only where a step's
effect is not observed in between). The client's contract changes to zenoh-pico's: today a refused
declaration of an entity is kept and reported made.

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
  buffer carries one sequence number for every peer (`tx.c:139-152`), which a zenoh unicast
  transport does not share; wz frames each face with its own. Writing the delta per destination
  through the one lent writer costs instructions per extra face, not bytes; the opprofile cells
  of section 8 decide whether a later step tries it.
- **Keeping `Undo` as a switch.** It is offered only if R1 asks for it (section 4).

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
| a paced transfer | the destination's cursor | `ReplayPacing::REACHABLE`, a constant | absent |
| a deferred transfer | `synced` | `wz_one_send_place`: true by type | as its send places say |
| exclusion | `fan_out`'s refusal arm | a build of one destination compiles the caller's error alone | the arm of its destinations |
| redeclare | a call of `transfer` | `redeclare` | absent |

The check that the preset image lacks what it does not use is part of the acceptance (section 8,
criterion 7).

## 7. Steps

Each step lands alone, behind no flag, with its tests, and is judged by section 8 against its own
base. The main session reads each with its readings helper.

| step | what | deletes | waits on |
|---|---|---|---|
| D4.0 | the baseline readings of section 8 on the base; the model `docs/formal/DeclarationReplicas.tla` with its configurations (8.1); the behaviour pins of 8.2 that do not exist yet | nothing | none |
| D4.1 | `Delta` and `fan_out` over the unicast faces | `announce_on`, `retract_at`'s face loop, `Declared`/`Retract` as two types | D4.0 |
| D4.2 | `transfer`; the redeclare and the paced turns call its per-row body | `tell_lap`, `emit`, `declared_at`, `redeclare_on`'s own walk | D4.1 |
| D4.3 | groups as destinations: `GroupFace`'s dialect behind the destination's send; a member's CURRENT Interest answered by `transfer` | the group loops of section 3.3, `announce_keyexpr`/`retract_keyexpr`/`ask_filter`/`end_filter`/`ask_liveliness`/`end_liveliness_ask` as separate bodies, the stage's CURRENT answer | D4.2; built on D2's one transport where D2 has landed |
| D4.4 | the failure rule of R1 | `OnRefusal`, `announce_or_undo`, the keyexpr's undo | R1, D4.1 |
| D4.5 | a linked peer's Interest and FUTURE as the filter and the `asked` factor | `settle_links` and the kept Interests' own reconcile walk | D4.2; judged on a wz profile with the switches on and on the preset (no change) |

## 8. Acceptance (fixed before any code of D4)

A step is accepted when, measured as ADR 0168 (`vendor/sce/docs/adr/0168-...`, section
"Acceptance") measures, its tree DOMINATES its base: both sides one toolchain, one host, one run
of each harness, the base being the step's merge base and nothing else. No axis may be worse, and
criterion 1 must fall on the api image, with two stated exceptions: D4.0 changes no byte of either
image (byte-identical to its base), and D4.5, which the preset does not build, leaves both
preset images byte-identical and must fall on a wz profile's image built with `interest-answer`. "Not higher" keeps no tolerance; a figure that differs
between two runs of one build is a defect of the measure, reported as such, not a verdict.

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
7. **What the preset does not use is not linked.** On both pico-preset images: the explain report
   attributes 0 bytes to the source lines of `replay_cursor.rs`, `replay_pacing.rs` and
   `link_restriction.rs` (as on the base); no symbol named `settle_links`,
   `tell_turn`, `announce_or_undo` or `OnRefusal` exists (after D4.4, none in any build); and
   `fan_out` and `transfer` are each exactly one out-of-line symbol per destination enum (`nm`
   of the unstripped library). After D4.3 no body named for a group's declaration
   (`announce_keyexpr`, `retract_keyexpr`, `ask_filter`, `end_filter`) is in the source.

### 8.1 The model

`docs/formal/DeclarationReplicas.tla`, written in D4.0 and checked as the models beside it are:
one writer, N destinations (unicast and group), deltas, a transfer that may be deferred, refusal,
exclusion and return, link sets as a per-row mask. Invariant: every destination that is up and
synced holds exactly the rows its link factor admits, each once, a key expression before what
names it. Each `_without_` configuration must give a counterexample: `_without_synced` (a
delta to a destination whose transfer is owed: a row told twice), `_without_exclusion` (a
refusal ignored: a replica lacks a row), `_without_order` (an entity before its key
expression).

### 8.2 The behaviour pins

Kept passing at every step (most exist; D4.0 adds the missing ones, each failing on a mutation
named in its comment): the transfer's order and its one Final(0) (`engine/replay.rs`'s tests);
a declaration made while a transfer is owed told once; a retraction not sent where the
declaration was not; the link sets' declare, retract and transfer cases
(`crates/wz-capi-coop/src/tests/link_sets.rs`); a member's CURRENT Interest answered with the
matching rows and Final(id); a client's refused declaration returned as an error with its row
gone (after D4.4); a refusing destination's link ended and its return transferred (after D4.4);
the groups' regions tests.

### 8.3 Prediction (accepts nothing, rejects nothing)

Of the 33,286 B (api) and 14,042 B (client) of section 1.2 and the group arms inside `group.rs`:
D4.1 and D4.2 -2,000 to -4,000 B api, -500 to -1,500 B client; D4.3 -2,000 to -5,000 B api, 0
client; D4.4 -300 to -1,000 B on both; D4.5 0 on the preset. In all, -4 to -10 KB api and -0.5
to -2.5 KB client, below the report's S4 range, for the reasons of section 1.2. A step whose
measurement leaves its band is followed by a correction of this model, recorded here; the verdict
is the criteria's.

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
