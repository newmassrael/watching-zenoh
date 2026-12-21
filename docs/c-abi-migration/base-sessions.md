# Structural lane base-sessions: the sessions area of the smallest case, body by body

Status: the reading and the design of the lane, with its first step (S-KEY) carried in beside it.
Nothing here was built or measured by this lane: every byte figure is either **read** from the size
ledger's explain document named below or an **estimate** from the code, to be read on that
document after the merge.

## 1. The reading

The explain document of `pico-client-coop-nostd` (`wz-capi-pico-lib`, `os-host,link-udp`,
profile `capi-nostd`) dated 2026-11-27 (schema 5, pin `6a881c21dad1`), read on `main` with the
put lane (`arch-engine-own.md` section 6) landed: the case is 205,921 against zenoh-pico's 170,500 (1.21), and the
sessions area is **61,712 against 27,508 (+34,204, 2.24)**. Bytes are each body's bytes in this area
(the area rule of `deploy/size_ledger.json`: every line of `wz_capi_coop` and `wz_session_core`,
and pico's `src/net`, `src/session` and their headers). Generic copies are 312 bytes in all
(`SlotMap::add_free_slot` four times, `OneThreadLock::lock` twice, `BoundedString`'s key writer);
lines inlined from other functions are 19,800 of the 61,712.

The case builds no `listen`, `group`, `threads`, `query`, `queryable`, `liveliness`,
`local-subscriber`, `connectivity` or `advanced`, and every policy holds its default alone
(`DEFAULTS_ONLY`), so the code of a wz behaviour that a capability or a policy domain carries is
already out of it: the paced replay (`ReplayPacing::REACHABLE` is false), the derived zid
(`zid-derivation` holds `random` alone), the send switches (`tx-probe`, `tx-expiry-run`,
`tx-fragment-credit`, `tx-held-wait`), the key-matching listener's engine side
(`key-matching-listener`), the shared sinks (`shared-sinks`). What is left is read below.

## 2. The bodies, job by job

Kinds: **shape** (the same job, written larger: *layers* held twice, a *generic copy*, an *inline
copy* of one body in many callers, an *over-generalization* the case never takes, a value *moved*
by value through layers), **work** (wz does something zenoh-pico does not; under the owner's ruling
of 2026-11-27 each such behaviour is a switch the zenoh-pico preset turns off), **area** (the job
is pico's too, but its rules count it in another area), **hot** (on the receive or the put, judged
on their instructions too: no step adds a call to them), **won**.

| job | wz bodies (bytes) | wz | zenoh-pico functions (bytes) | pico | wz - pico | kind |
|-----|-------------------|---:|------------------------------|-----:|----------:|------|
| open, arena, assembly, zid, endpoints | `assemble` 3,528, `lend_session` 3,351, `open_links` 902, `engine_of` 655, `session_zid` 517, `z_open` 485, `OpenEndpoints::write_into` 423, `Shared::last_placed` 380, `write_text` 307, `kept_text` 251, `kept_span` 220, `group_endpoint` 159, `state_over` 133, `rowless_over_zero` 130 | 11,963 | `_z_open_connect_locator` 1,138, `_z_open_locators` 427, `_z_session_init` 369, `_z_open` 353, `_z_open_locators_peer` 349, `_z_open_bind_listener` 338, `_z_config_client` 215, `_zp_start_transport_tasks` 202, `_z_open_locators_client` 180, `_z_info` 178 | 4,351 | +7,612 | shape (moved: the `Core` built in the frame and moved into `engine_of`; layers: each layer's tables placed by its own call), of which about 4,000 is the no-heap contract's lay-out (decided, kept) |
| close | `SessionDrive::close` 931, `Core::end_links` 95 | 1,034 | `_z_session_clear` 98, `_z_session_close` 62, the cancellation tokens 853, `z_session_drop` 50 | 1,320 | -286 | won |
| a subscriber's declaration and undeclaration | `CoopEngine::undeclare_subscriber` 1,563, `Declaring::declare::<Subscriber>` 1,497, `declare_subscriber_on_wire` 1,260, `Declaring::keyed` 1,032, `SessionTables::undeclare_subscriber` 779, `SessionTables::declare_subscriber` 209, `prefix_retraction` 77 | 6,417 | `_z_register_subscriber` 657, `_z_register_subscription` 623, `_z_undeclare_subscriber` 473, `_z_unregister_subscription` 183, `_z_declare_subscriber` 178, the list bodies and `_z_send_(un)declare` | 3,057 | +3,360 | shape (layers: engine, tables, `Declaring`, `keyed`; moved: the callback row through `Result<_, Refused<C>>`; the id walk and the key's second count, H2 and H3 of `arch-l3-rows`) |
| a key expression's declaration and its holds | `declare_keyexpr_where` 1,190, `SessionKeys::key` 614, `KeySpace::key` 437, `KeyRef::drop` 289, `acquire_keyexpr` 252, `retain_keyexpr` 183, `release_keyexpr` 171 and 115, `lent_key` 156, `keyexpr_row_at` 147, `keyexpr_row_by_id` 108 | 3,949 | `_z_register_resource_inner` 621, `_z_declare_resource` 273, `_z_unregister_resource` 220, `_z_undeclare_resource` 209, the lookups by id and key 171 | 1,858 | +2,091 | shape (inline copy: a key's last-holder release and its merge walk in each body that drops a key: S-KEY) |
| write filters and matching listeners | `declare_write_filter` 2,003, `undeclare_write_filter_quietly` 820, `read_matching` 632, `declare_filter_matching_listener` 587, `SessionTables::undeclare_matching_listener` 511, `CoopEngine::undeclare_matching_listener` 351, `write_filter_row_open` 304, `keep_write_filter_plain` 299, `undeclare_write_filter` 290, `local_declares` 182, `z_publisher_get_matching_status` 130 | 6,166 | `_z_write_filter_create` 895, `_z_write_filter_callback` 487, `_z_add_interest` 451, `__z_get_interest_by_key_and_flags` 344, `_z_write_filter_session_unregister` 311, `_z_register_interest` 282, `_z_declare_publisher` 266, `_z_remove_interest` 263, `_z_write_filter_clear` 241, the matching listener's bodies 600 | 4,852 | +1,314 | shape; work: the listener declared on a key with no entity, whose rows and branches stay in the session core's tables (`for_listener`, `owns_filter`) though the engine refuses it in this build (W1) |
| a peer's declarations and Interests, the replay | `RemoteSubscriberTable::dispatch_iteration_event_with_local` 1,032, `replay::told` 996, `take_control_of_event` 763, `apply_undeclared` 405, `declared_at` 208, the dispatch beside the samples 317, `Retract::tell` 135, `bind_within` 135, `announce_on` 99, `retract_at` 79 | 4,206 | `_z_client_reopen_task_fn` 798, `_z_interest_send_decl_subscriber` 770, `_z_interest_send_decl_resource` 756, `_z_interest_process_declares` 693, `_z_interest_process_undeclares` 540, `_z_interest_replay_declare` 324, the rest of `interest.c` and the declaration cache | 5,355 | -1,149 | won |
| the receive and the delivery | `DirectSink::event` 2,012, `deliver` closure 917, `hand_row_by_row` closure 828, `pin_subscribers` 438, `resolve_parts` 347, `encoding_hint::ref_from_bytes` 320, `PinnedFanOut::new` 319, `read_direct` 312, `own_append` 309, `lent_body` 267 | 6,843 | `_z_trigger_subscriptions_impl` 1,527, `_z_handle_network_message` 635, `_z_handle_request` 538, the sample bodies 1,424, `_z_get_keyexpr_from_wireexpr` 236, `_z_trigger_push` 203, the liveliness triggers 333 | 5,986 | +857 | hot |
| the put | `put_on_links` 2,830, `decide_alone` 481, `send_on_links` 387, `plain_put_params` 241, `live_to_publish` 141, `push_metadata` 126, `PutCarried::fold` 122, `publish_on_wire_all` 115, `write_push` 114 | 4,891 | `_z_write` 328, `_z_publisher_put_impl` 130, `_z_publisher_delete_impl` 60 | 535 | +4,356 | hot (`arch-put.md`) |
| a face's link life and dial, in the engine | `link_turn` 2,683, `drive_link` 1,006, `place_link_session` 736, `DirectSlot::dial_row` 517, `take_dial_answer` 266, `keep_refusal` 196, `next_peer` 171, `hold_dial` 141, `batch_door` 112, `has_router_peer` 98, `drop_link` 97 | 6,221 | `_z_session_has_router_peer` 90, `_zp_unicast_failed_result` 47 (the read and lease tasks are pico's transport area) | 180 | +6,041 | shape (layers: L0 holds L2's facts, `arch-l0-driver.md` section 2); over-generalization: the walk's refusal kept with its endpoint's text, which the pico ABI reads only as `Z_ERR_TRANSPORT_OPEN_FAILED` (`coop_open_refusal`) |
| transport jobs whose lines are the session core's | `UnicastLink::input` 1,173 and its other bodies 498, `fragment_in_place` 739, `read_control_in_place` 316, `UdpDriver::admit` 218, `record_established_at` 191, `service_due` 169, `due_ms` 161, the handshake's and the send's small bodies | 4,234 | (`src/transport`: pico's transport area) | 0 | +4,234 | area |
| key expression matching | `keyexpr_match::relate` 726, `keyexpr_walk` 489, `keyexpr_relation_dp` 232 | 1,447 | (`_z_keyexpr_intersects` and its kin: pico's keyexpr area) | 0 | +1,447 | area |
| extension admission | `ext_admit::judge_entry` 989, `push_read::read_chain` 404, `read_declare` 347, `read_push` 230, `read_folded` 201, `read_interest` 181, `read_oam` 181, `read_walk` 77 | 2,610 | (pico reads extensions in its codec: 911 there) | 0 | +2,610 | area, and shape (2,610 against 911); work to be read: the body rules (`BodyRule`) follow upstream zenoh's reader, and a rule zenoh-pico's reader does not have is a refusal the preset does not make (W3) |
| the slot map's own bodies and the rest | `RawSlots::take` 226, `Core::unpin` 156, `nth_live` 126, `NamedKey::under_or_whole` 169, `remove` 98, `take_free` 95, the rest under 80 | 1,731 | | 14 | +1,717 | shape (the generational slots of P10, against pico's lists) |
| **all** | | **61,712** | | **27,508** | **+34,204** | |

### 2.1 Sums

| kind | wz - pico |
|------|----------:|
| shape (open, subscriber, key, filter, face, slot map rows; less the work below) | about +21,300 to +21,800, of which about 4,000 is the no-heap contract's lay-out at the open |
| work (W1, W2 by bytes; W3 to be read) | about +350 to +800 |
| area (pico's job counted in its transport, keyexpr and codec areas) | +8,291 |
| hot (receive +857, put +4,356) | +5,213 |
| won (close, a peer's declarations and the replay) | -1,435 |

The area rows move nothing of the case's total: a rule of `deploy/size_ledger.json` that names
`keyexpr_match` for keyexpr, `link_life` and the session drive's read for transport and
`ext_admit` for codec would read sessions at about 53,400 (1.94) and the case unchanged. That is
the ledger's decision, not a step of this lane.

### 2.2 The 2026-11-25 reading of this area, read again

That reading measured 91,252 by symbol (a body inlined into an engine method was the engine's),
against today's 61,712 by line: its ratios are not comparable to these. Its items:

| item | then | now |
|------|------|-----|
| S1 a build-time region | designed | landed: an open by a region lays out no row (`arena.rs`, the preset's region a const of `wz-capi-pico`) |
| S2 one face for a dial-only build | designed | landed (`faces::OneFace`) |
| S3 one link state, one dial, one init | designed | partly: `arch-l0-driver.md` 6b-1 landed; 6b-2 to 6b-6 open (section 3, other lanes) |
| S4 the session's state one value of the region, no count inside | designed | landed in the region form (`StateRegion`, `RegistryRegion`, `LinkRooms` placed in the arena); what is left of the open is the `Core`'s moves (T-OPEN, section 3) |
| S5 the write filter and the listeners in zenoh-pico's form | designed | landed: one Interest a filter, in its row (`cb9ea0afa0`). The listeners' own table stays: without a heap a filter's row cannot hold its listeners without a bound per filter, which multiplies the rows; not a shape |
| S6 one sample representation | designed | not in this area's bodies: the sample views are the doors' and the receive's |
| S7 an unpaced replay in one lap | designed | landed (`ReplayPacing::REACHABLE`) |
| S8 a key held once | designed | partly: H3 and H4 of `arch-l3-rows` remain (B3, B4 below) |
| C2 callbacks outside the lock | | landed in the single-thread form (`pin_subscribers`, `PinnedFanOut`) |
| C3 the session's lock in a one-thread build | | landed (`OneThreadLock`, 344 bytes in this area) |
| C8 a row's latch | | kept (P11) |
| C9 generation-checked handles | | an owner's decision (W4): leaving them out leaves a stale handle undefined, as in zenoh-pico |

## 3. Steps, by expected bytes

"Receive" is the receive's instructions a sample (about 3,066, perf matrix arm W); no step adds a
call to the receive, the delivery or the put. Each step is read on the case's total and sessions
row and reverted when they do not move by its expectation.

### 3.1 Shape, this lane

What landed of these, and what replaced B3 and B4 (landed before as D3 and D5), is section 5.5.

| step | change | expected (estimate) | receive | basis |
|------|--------|--------------------:|---------|-------|
| **B1 S-KEY (carried here)** | a key's last-holder release (`used` and the merge walk of `give_back`) is one cold body, `KeyStore::release`; `KeyRef`'s drop keeps only the count's exchange in line. Cherry-picked from branch `sz-sessions2` (`2e3073bc1f`, Change-Id `Icc89ee80e84a`), which was not on `main` | -300 to -800 | expected 0: a drop whose block keeps a holder takes no call, and a sample's receive is not expected to drop a block's last holder | `key_arena`'s lines in 25 bodies, 3,142 bytes, against its own bodies of about 840 |
| B2 W1's residue | the session core's tables keep the key listener (`WriteFilterRow::for_listener`, `MatchingRow::owns_filter`, `declare_matching_listener_on`, the owned filter's undeclaration and its rank in the engine) only under a session-core feature that `wz-capi-coop/key-matching-listener` names | -150 to -300 | 0 | `undeclare_matching_listener` 511 and 351, `plane_has_room`, `PlaneBounds::of_filter` |
| B3 D3 (H3) | the subscriber's undeclaration names its retraction from the key the removed row hands back, not from a second count of its block | -60 to -200 | 0 | `undeclare_subscriber`'s 188 `key_arena` bytes |
| B4 D5 (H4) | `KeyAnchor` of no size where no ABI keeps an anchor (the pico ABI fills one only on its advanced plane) | -100 to -200, and 32 bytes a row | 0 | the anchor's field and drop in each callback row |
| B5 E5 | the close's and the drop's shared part one body | -50 to -150 | 0 | `close` 931, the engine's drop |

Before a design: the open (T-OPEN). `assemble`'s 3,528 bytes are 3,055 of `engine.rs`'s lines,
`lend_session`'s 3,351 are 1,204 of `arena.rs`'s and 1,143 of `engine.rs`'s: which lines (the
`Core`'s moves, the drops of a partly moved `SessionLent` on each refusal after `lend_session`,
the inlined makers) is read with `objdump -d -l --inlines` on the case before a step is written.
`docs/size/win-budget/rss.md` A2 found writing the values field by field where they live cost text,
so no step is claimed here before that read.

### 3.2 Shape, other lanes' designs on this area's bytes

| step | design | expected | note |
|------|--------|---------:|------|
| 6b-6 | `arch-l0-driver.md`: the face's life in the transport value | -1,000 to -2,000 | the largest on this area's bytes; the look at an up link must not rise |
| 6b-4 | `arch-l0-driver.md`: the walk's refusal is L2's, `OpenError` built once | -200 to -500 | carries W2 |
| D7 | `arch-l3-rows` (branch): the registry into the session core, with 6d | -300 to -800 | |
| D4 | `arch-l3-rows` (branch): an undeclaration by the row's handle, with the façade lane | -150 to -300 | |
| D1 | `arch-l3-rows` (branch `90e0deffd6`): the subscriber's id read once | -15 to -40 | not on `main` |

### 3.3 Work, the switches

| id | behaviour wz has and zenoh-pico does not | bytes | the switch |
|----|------------------------------------------|------:|------------|
| W1 | a matching listener declared on a key with no publisher or querier | 150 to 300 (B2) | the engine's side is `wz-capi-coop/key-matching-listener` already, off in the pico ABI; B2 carries it into the session core. No pico-ABI door declares one, so no `[[capability]]` is asked until an ABI of the preset family does |
| W2 | the walk's refusal kept with its endpoint's text | 200 to 500 | not a behaviour the pico ABI shows (`coop_open_refusal` answers the code alone): an over-generalization, gone with 6b-4 |
| W3 | extension body rules that zenoh-pico's reader lacks | at most `judge_entry`'s 989, to be read | read each `BodyRule` against `vendor/zenoh-pico/src/protocol/codec`; a rule pico's reader does not refuse becomes a `[[capability]]` with `upstream_off = ["zenoh-pico"]` |
| W4 | a stale handle refused, not undefined | 1,600 to 2,100 over sessions and doors (2026-11-25 estimate) | an owner's decision: not proposed as a switch without one |

## 4. B1 as carried

`crates/wz-session-core/src/key_arena.rs`: `KeyStore::release(&self, at)` (`#[cold]`,
`#[inline(never)]`) gives a block whose last holder went back to the free list and takes its
bytes off `used`; `impl Drop for KeyRef` is `#[inline]` and calls it only when the count it
lowered was the last. The test `only_the_last_holder_of_a_block_gives_it_back` holds a block kept
by a dropped and a let-go holder, freed by the last, and the bump area given back whole.

What the main session reads to land it: the case's total and the sessions row against section 1;
`KeyRef::drop` and the `key_arena` lines of `declare_write_filter`, `SessionKeys::key`,
`declare_keyexpr_where`, `Declaring::keyed`, `undeclare_subscriber` and `put_on_links` in the
explain document; the receive at arm W, which should not move.

## 5. One declaration path (owner, 2026-11-28: structure, not trims)

Read on the explain document of `pico-client-coop-nostd` dated 2026-11-28 and on
`objdump -d -l --inlines` of that case's `libwz_capi_pico.so` (built 2026-11-28 10:39 from
the tree of the integration branch before `920b8a619f`; its line numbers are that tree's).

### 5.1 What the brief named, read again

The brief named two causes of the subscriber row's +3,360: the id walk and the key's second
count, H2 and H3 of `arch-l3-rows`. Both premises are false on today's tree: H1 (the id minted
by the tables, D1 and D2), H2 (the row's handle across the port, D4), H3 (the retraction read off
the row, D3, D3q, D3t) and H4 (`KeyAnchor` of no size, D5) are landed. B3 and B4 of section 3
are therefore done by those steps and are not steps of this lane.

### 5.2 The layers a subscriber's declaration passes now

| layer | body (bytes, symbol) | what it does |
|-------|---------------------:|--------------|
| the door `declare_subscriber_with`, `declare_subscriber_in` | 1,411 | the closure, the slot, the own key's declaration (`EntityKey::non_wild_prefix`), the wire key |
| `CoopEngine::declare_subscriber_on_wire` | 1,115 | the key's form (`key_form`, `keyexpr_by_id` of the own declaration), the callback row, the announce |
| `SessionTables::declare_subscriber` | 235 | builds `Declaring`, moves the epoch, copies the `Result` |
| `Declaring::declare::<Subscriber, ..>` | 1,613 | `keyed`, the row in its slot, the holds, `Declared`; a refusal writes the callback back |
| `Declaring::keyed` | 1,128 | room, the key in the arena, the declarations held, the id |

What the objdump reading attributes to the shape, not to the job:

- C1 **the callback through the refusal by value.** `Refused<C>` carries the callback row
  (`LatchedRow`, 56 bytes) back up three layers: in `Declaring::declare` the two refusal writes
  and the `keyed` answer's copy are about 300 bytes of moves (lines 2443 to 2464 of that tree);
  `SessionTables::declare_subscriber` copies the `Result` once more; the engine moves it into
  `refused_row` and drops it after the lock.
- C2 **the own declaration named by its id across the port.** The door holds the declaration of
  the subscription's own key by its row (`KeyHold`), but `WireKey::with_own` passes the id, and
  the engine finds the row again by a walk of the declarations (`keyexpr_by_id`).
- C3 **the own declaration counted twice.** The door's hold and the row's hold are two counts of
  one declaration: the row takes one (`Declaring::hold`, a compare-exchange), then the door's is
  given back (`release_keyexpr` through the engine).
- C4 **a layer that only forwards.** `SessionTables::declare_subscriber` builds `Declaring` and
  moves the epoch.

`KeyFacts::of` inlined in the subscriber's row (390 bytes, an unrolled scan) is the receive's
fact, read once at the declaration so the receive scans nothing: kept.

### 5.3 The path after

A declaration is two operations of the kind's table, the textbook entry form
(`HashMap::entry`, `VacantEntry::insert`):

1. **admit**, the one fallible step: the table has a slot (taken now, `slot_map::Vacant`), the
   key is kept, the declarations it names have room for one more holder, an id is left. It holds
   no callback, so a refusal moves nothing the caller owns; the caller still holds its callback in
   its own place and lets it go there, outside the lock (P11 unchanged).
2. **put**, infallible: the row is built once, in the slot taken for it, and the declarations it
   names are held; the answer is the row's `Declared`.

| layer | after | where the removed duty goes |
|-------|-------|-----------------------------|
| `SessionTables::admit_subscriber` | room, key, id, the slot: `Declaring::admit` (generic only in the table it reserves in) over `keyed` (one body for every kind) | |
| `SubscriberPlace::put` | the row and the holds (`EntityPlace::put`), the epoch | the epoch, from `declare_subscriber` |
| `SessionTables::declare_subscriber` | an adapter over admit and put for callers that hand a callback by value (the tests, `Declaring::declare` for the other kinds) | the refusal's hand-back of the callback (`Refused<C>`): the caller's own place, which a refusal never moves |
| the engine | reads the wire key in place, admits, then takes the wire key and the sink out of its frame and puts | `refused_row`: gone; what a refusal leaves is what the frame held, let go of after the lock as before |

Invariants each table keeps:

- a slot taken by a `Vacant` is live with no row only while the `Vacant` borrows the table, so
  no walk of the table meets it; a `Vacant` dropped unwritten frees the slot at the next
  generation, as `RawSlots::take` frees one it could not name;
- the declarations a row names are held only once its row is written: no refusal gives a hold
  back (unchanged);
- an id minted by an admit whose place is dropped is spent, as one minted before a refused insert
  was.

### 5.4 Steps

| step | change | expected (estimate, `pico-client-coop-nostd` sessions) | receive |
|------|--------|-----------------------------------------------------------:|---------|
| D-ENTRY | admit and put (C1, C4); `Declaring::declare` an adapter over them, so every kind takes the one path | -200 to -450 | 0: no body of the receive changes |
| D-OWN | the own declaration named across the port by its row (`KeyexprRef`), found with no walk (C2) | -20 to -60 | 0 |
| D-HOLD | the door's hold of the own declaration moves into the row (C3): one count, no retain and release pair | -100 to -250 | 0 |

### 5.5 Landed in this lane (branch `sessions-shape-1128`), not built or measured by it

Every figure is an estimate the main session reads on the explain document of
`pico-client-coop-nostd` and `pico-api-coop-nostd` after the merge; a step that does not move by
its expectation is reverted. None changes a body of the receive, the delivery or the put.

| step | commit | what it did | tests that hold it | expected |
|------|--------|-------------|--------------------|---------:|
| B1 S-KEY | `ad9776068c` (cherry-pick of `2e3073bc1f`, same Change-Id) | a key's last-holder release is one cold body, `KeyStore::release` | `key_arena::tests::only_the_last_holder_of_a_block_gives_it_back` | -300 to -800 |
| S-UND | `753e6012f2` | `undeclare_entity` hands its reading and the row to one closure, so the undeclaration's answer is built once; the tables hand a subscriber's (un)declaration back as made | `session_tables::tests::only_a_change_of_the_subscribers_moves_their_epoch`; the retraction tests of `session_tables/tests.rs` unchanged | -150 to -350 |
| B2 (W1) | `1885dd6391` | `FilterOwner` names a write filter's owner; the key listener's variant, `MatchingRow::owns_filter`, `PlaneBounds`'s listeners' bound and `declare_matching_listener_on` only under `wz-session-core/key-matching-listener` (on by default), which `wz-capi-coop/key-matching-listener` names and the pico ABI leaves off | `session_tables::tests::a_listener_on_a_filter_leaves_the_filter_standing` (its size assertion in a build without the feature); the two key-listener tests under the feature; `entity_tables::a_build_without_key_listeners_refuses_one_as_not_built` unchanged | -150 to -300 |
| design | `4187dcd17b` | sections 5.1 to 5.4 | | |
| D-ENTRY | `745a356f9c` | `SlotMap::vacant` and `Vacant`; `Declaring::admit` and `EntityPlace::put`; `SessionTables::admit_subscriber` and `SubscriberPlace::put`; `Declaring::declare` and `declare_subscriber` adapters over them; the engine admits, then takes the wire key and the sink out of its frame and puts (`refused_row` gone) | `slot_map::tests::a_slot_taken_and_dropped_unwritten_is_free_again`, `session_tables::tests::a_subscriber_admitted_and_dropped_unput_declares_nothing`; every declaration test of `session_tables/tests.rs` and `wz-capi-coop` unchanged | -200 to -450 |
| D-OWN | `4b8c2e37ae` | `WireKey` names the own declaration as a `KeyexprRef` (`with_own`, `own_declared`); the engine reads it at its row (`keyexpr_at`), and the queryable's and liveliness entities' declarations, whose own id is `0`, no longer walk the declarations for it | `wz-capi-port` `a_key_names_its_entitys_own_declaration_apart_from_the_wire`; `wz-capi-pico` `a_prefix_declaration_names_the_rest_of_the_key_as_suffix` (the row named); `held_keys` unchanged | -20 to -60 |

D-HOLD (C3): stopped, section 5.6.

### 5.6 D-HOLD, stopped: its premise does not hold on bytes

The step handed the door's hold of the own declaration (`EntityKey::taken`) to the row, so the
declaration is counted once. Read in the code, it does not take the bytes 5.4 expected:

- The pair it removes is one compare-exchange at the row in `EntityPlace::put` (`hold_keyexpr`)
  and one call of `EntityKey`'s drop on the door's success path. That drop is one out-of-line
  body every door shares, and it stays for every refusal; `put` gains the test of which
  declaration came held, since the row names one or two (`EntityKey::holds`) and the held one may
  be either. Expected 0 to -50 bytes, not -100 to -250.
- The hold crosses the port. Only the cooperative engine reads the own declaration
  (`WireKey::own_declared`); the engines of `wz-capi-core` (`engine_port.rs`,
  `drive/router_node/engine.rs`) and the advanced subscriber host's test engine do not, so a door
  that forgets its hold on their success leaves the declaration held for good. Every engine would
  have to answer whether its record took the hold: a contract of the port for a pair of atomics.

The structure that would pay is another: the entity's declaration declares its own key itself,
in its one hold of the session's lock, and the door holds nothing (the wire key names the own
key's prefix by its length, not a declaration already made). That removes the door's
`acquire_keyexpr`, its `EntityKey` hold and drop and the engine's look for the own row, but it
moves zenoh-pico's order (the `DeclKexpr` before the `DeclSubscriber`) and the undoing of a new
own declaration under a refused entity into each engine of the port. It is T-OWN in section 6.3,
and waits on the reading of 6.2 for its bytes.

## 6. Generic copies and inline copies (owner, 2026-11-28: plan by structure)

### 6.1 Generic copies, read on the explain document

Read on the explain document of `pico-client-coop-nostd` dated 2026-11-28 (schema 5, pin
`6a881c21dad1`), sessions 62,759 against 27,508. Its `generics` field groups a function's bodies
under its name with every generic argument taken off (`generic_key` of
`scripts/lib/size_ledger_gate.py`), so a function linked for two types is one row of two bodies.

- **Per link and per clock: none.** The case links one engine,
  `CoopEngine<IpLinks<PosixUdpSocket, PosixTcpDial, NoDial, NoGroups, OneTask, WaitedByOwner,
  ClosedSet>, PosixClock>`; each of its generic bodies, `assemble::<PosixEntropy>` among them, is
  one body. A case linking two link stacks or two clocks would hold copies; a zenoh-pico preset
  fixes both, so none of its cases does.
- **Per kind: none in this case.** The kind-generic bodies of the tables (`Declaring::admit`,
  `EntityPlace::put`, `undeclare_retracted`) are no family of more than one body: each is one
  copy or inlined into its one caller. `pico-api-coop-nostd`, which declares more kinds, is read
  in 6.2.
- **The families of more than one body in the area:**

| family | bodies | bytes | largest | what differs between the bodies |
|--------|-------:|------:|--------:|----------------------------------|
| `SlotMap::add_free_slot` | 4 | 112 | 28 | the row's stride and its `None`; the work is one body already (`add_free_lent_slot`) |
| `OneThreadLock::lock` | 2 | 70 | 35 | where the flag lies beside each locked type |
| `BoundedString`'s key writer (`push_str`, `as_str`, `clear`) | 2 each | 52 | 37 | the capacity `N` |
| `slot_map::write_none` | 4 | 28 | 8 | the row type's `None` (a niche of that type) |
| drop glue | 3 | 18 | 8 | the dropped type |
| **all** | | **280** | | at most **164** beyond each family's largest |

Each family differs only where its type does, and each already keeps its work in one body over a
stride or a pointer. One body per family would be paid back at its callers (an argument or a
field offset at each call site of an inlined caller), so the 164 bytes are a ceiling, not an
expectation: about -30 to -100 bytes in all, the sign unsure per family. No step is taken on them
before 6.2 counts their call sites.

The other areas of the case, for the record of the same question (not this lane's bytes):
transport holds 1,119 bytes beyond each family's largest, the SCE runtime's `Engine` once per
machine (`run_turn`, `new_in_place`, `process_event`, `initialize`), which is SCE's code, read
only from wz; codec 540, `pull::lend_body` once per record kind, whose view's default and read are
the kind's own; driver 386 and language, `kept::Shared::last_placed` once per kept type with that
type's drop inlined in it, and `bounded::drop_row` once per row type. None is a part independent
of its type held in several copies.

**Verdict.** The area's +34 KB is not monomorphization: outlining the generic-independent part
has at most 164 bytes to take here. What the area holds more than once is **inline copies**:
19,936 of its bytes are lines inlined from other functions, in 185 bodies. By source file:
`session_tables.rs` 6,788 bytes over 42 bodies, `slot_map.rs` 5,975 over 54, `key_arena.rs`
3,075 over 27, `wireexpr_resolve.rs` 1,059 over 14, `runtime_cell.rs` 434 over 31,
`engine/registry.rs` 403 over 16, `region.rs` 350 over 22, `one_thread_lock.rs` 339 over 13.
Those are the families the structure is read for.

### 6.2 The reading, per inlined function

The listings handed over first were of the shipped, stripped `libwz_capi_pico.so`, which carries no
line table: `--inlines` names no frame in them (no `inlined by` line). The lane read instead the
library of the same build that keeps its debug sections (the size gate's
`capability-cost/<case>/x86_64-unknown-linux-gnu/capi-nostd/libwz_capi_pico.so`, whose code the
shipped file carries unchanged), with `objdump -d -l --inlines --no-show-raw-insn -C`. Each run of
instructions is put in the sessions area by its innermost wz source line, as the explain document
does (52,412 bytes read this way against its 51,857 for `pico-client-coop-nostd`; 266,847 against
268,078 for `pico-api-coop-nostd`), and counted to every wz function of its inline chain but the
body's own; the lines of a closure handed to a function are its caller's, not that function's. A
function inlined in another is counted in both rows.

Copies / bytes / bytes beyond the largest copy, client case then api case; "hot" names the copies
that lie in a body of the receive, the delivery or the put (`face_turn`, `read_direct`, `event`,
the delivery's `deliver`, `hand_row_by_row`, `pin_subscribers`, the put's `put_on_links`,
`decide_alone`, `decide_put`, `keep_plan`, `lent_key`).

| family (function, file:line) | client | api | hot copies | step |
|------------------------------|-------:|----:|------------|------|
| `KeyRef::as_str`, key_arena.rs:854 (with `KeyBacking::as_str`, :958) | 23 / 1,248 / 1,083 | 57 / 3,396 / 3,223 | `put_on_links`, `decide_alone`, `keep_plan`, `event`, `pin_subscribers`, `lent_key` | kept in line: the put reads the key |
| `live_on_link`, engine/direct.rs:4136 (api :3939) | 11 / 644 / 513 | 22 / 3,421 / 3,022 | `face_turn` | L-LIVE, next |
| `SlotMap::get`, slot_map.rs:1286 | 21 / 1,382 / 1,198 | 40 / 3,235 / 2,900 | `deliver`, `put_on_links`, `decide_alone`, `keep_plan`, `lent_key` | kept: its work is `find_row` already, what is copied is the call's arguments and the row's `None` |
| `KeyRef`'s drop, key_arena.rs:932 | 20 / 1,226 / 1,045 | 42 / 2,654 / 2,455 | only on the release of a row undeclared during its call (`hand_row_by_row`, `deliver`) and on control records (`take_control_of_event`, `dispatch_iteration_event_with_local`) | I-DROP |
| `row_pool::lent_space`, row_pool.rs:2477 | none | 26 / 2,596 / 2,232 | five | not read further (api case only) |
| `SlotMap::iter`, slot_map.rs:1521 | 6 / 528 / 325 | 23 / 2,028 / 1,637 | three (api) | not read further |
| `Declaring::declare`, `admit`, `EntityPlace::put`, `undeclare_retracted`, session_tables.rs:2494, 2473, 2522, 2282 | one copy each | 3 / 2,507 / 1,582; 4 / 1,700 / 1,219; 4 / 1,488 / 1,046; 5 / 2,095 / 948 | none | G-KIND, next: one copy per kind, so one body over what the kind decides |
| `SessionTables`' key `text`, session_tables.rs:2024 | 10 / 483 / 383 | 34 / 1,593 / 1,492 | three | kept: the put reads it |
| `LentKeys::shared`, key_arena.rs:828 (with `KeySpace::kept`, :500) | 4 / 1,041 / 734 | 5 / 1,288 / 1,000 | none | I-KEY |
| `SlotMap::next_in`, `next_from`, slot_map.rs:1463, 1451 | 5 / 610 / 388 | 13 / 1,568 / 1,237 | `deliver`, `pin_subscribers`, `hand_row_by_row` | kept: the fan's walk |
| `SlotMap::vacant` (with `raw_for_insert`), slot_map.rs:1210, 1234 | 4 / 492 / 355 | 8 / 1,016 / 869 | none | I-SLOT, next: one copy per table type |
| `split_once_byte` (with `find_byte`), locator_grammar.rs:34, 26 | 3 / 553 / 284 | 7 / 1,100 / 724 | none | I-LOC |
| `Entry::remove`, slot_map.rs:1030 | 3 / 387 / 220 | 7 / 874 / 721 | none | I-SLOT, next |
| `write_filter_row_open`, session_tables.rs:3509 | 3 / 532 / 231 | 5 / 982 / 703 | `put_on_links`, `decide_alone` | kept: the put |
| `drop_pump`, `let_go`, engine/direct.rs:1267, 1350 | 4 / 434 / 288; 3 / 408 / 204 | none; 5 / 654 / 466 | `read_direct` | kept: the receive |
| registry `faces_declare`, `peers_declare`, `declared_intersects`, `has_matching` | 3 / about 380 / about 230 each | one copy | `put_on_links` | kept: the put |
| a declaration's holds, session_tables.rs:669 (I-HOLD) | 3 / 152 / 93 | 10 / 609 / 535 | none | below the rule in the client case; with G-KIND in the api case |

The leaves of the key arena (`KeyStore::word`, `set_word`, `text`; 22 copies, 324, 228 and 430
bytes beyond the largest in the client case) are counted inside the rows above and are not steps of
their own.

### 6.3 Candidates read in the code, each waiting on 6.2

| id | family | where its copies lie | expected (estimate) |
|----|--------|----------------------|--------------------:|
| I-HOLD | a declaration's hold and its release: `hold_keyexpr`'s look and compare-exchange, twice in each `EntityPlace::put`; `release_keyexpr` in each undeclaration and in the engine's `let_go_of_keyexpr` | the row's two holds made by one body over the pair `EntityKey::holds` answers, and the release by one | -60 to -150 |
| I-KEY | the key arena's maker (`KeyMaker::shared`, `KeySpace::key`, `SessionKeys::key`) inlined in `declare_keyexpr_where`, `Declaring::entity_key` and the door's key: the key row of section 2 reads `SessionKeys::key` 614 and `KeySpace::key` 437 against zenoh-pico's 1,858 for the whole row | one body that keeps a key's text, every declaration calling it | -150 to -400 |
| I-SLOT | the slot map's typed readers (`get`, `get_mut`, `entry`, `next_in`, `live_handle_at`) around the bodies already out of line (`find_row`, `next_row`, `Core`): 5,975 bytes over 54 bodies | the reader's part that does not depend on the row type (the handle's check and the place's address) over `RawSlots` | to be read |
| T-OWN | 5.6: an entity's own key declared inside its declaration | the door's `EntityKey::up_to`, its drop, `acquire_keyexpr`'s call and the engine's look for the own row | -150 to -350 |

The receive and the delivery (+857, hot) are read in the same listing, for the copies of the
fan's start (`PinnedFanOut::new` and `hand_row_by_row` in each of `hand_lent_push`,
`hand_copied_records` and `hand_plain_puts`), but no step is proposed on them before the reading
separates the copies from the receive's own instructions.

Read against 6.2: I-KEY and T-OWN stand; I-HOLD is below the family rule in the client case (152
bytes in 3 copies) and goes with G-KIND in the api case; I-SLOT is two steps, the insert
(`vacant`, `raw_for_insert`) and `Entry::remove`, each one copy per table type, so a gain needs
their part apart from the type in one body (G-KIND's shape), not an attribute. T-OWN, read on the
client listing: the door's `EntityKey::up_to` (320 bytes, its own body), `EntityKey`'s drop (96),
`WireKey::with_own` (15) and the engine's `keyexpr_at` in `declare_subscriber_on_wire` (27) go;
the engine gains the own key's declaration in its hold of the lock and its undoing under a refused
entity, in every engine of the port. Expected -150 to -300, unchanged; not in this group.

### 6.4 Landed from 6.2 (branch `sessions-shape-1128`), not built or measured by the lane

Each is the attribute on the one function whose copies the table counts; none adds a call where a
sample passes. Expected: the family's bytes less one body and about 10 to 15 bytes a call site.

| step | commit | what it did | tests that hold it | client | api | receive |
|------|--------|-------------|--------------------|-------:|----:|---------|
| I-KEY | `dd683434da` | `LentKeys::shared` out of line: the walk of the blocks (`KeySpace::kept`) and the new block (`KeySpace::key`) one body every declaration calls | `key_arena::tests` of the locked and shared keys, unchanged | -650 to -700 | -900 to -950 | 0: no copy in a hot body |
| I-DROP | `f05dbfbe20` | `KeyRef`'s drop out of line, `KeyStore::release` still its cold tail | `key_arena::tests::only_the_last_holder_of_a_block_gives_it_back`, unchanged | -600 to -900 | -1,500 to -2,100 | 0 per sample: its copies in hot bodies lie on the release of a row undeclared during its call and on control records |
| I-LOC | `960b87f951` | `find_byte` out of line: one search every cut of a locator's or a config's text calls | `locator_grammar::tests`, unchanged | -150 to -250 | -450 to -600 | 0: read at open only |

### 6.5 The line between size and speed: attributes at the control's entry points, not a crate

The ship profile builds every crate at `opt-level = 3` with fat LTO (`crates/Cargo.toml`,
`[profile.capi-nostd]`); only `wz-app-schema`, `wz-auth` and `wz-tls-pem` are built for size, by
crate. A crate's level applies to its own code: a generic it defines is built at the level of the
crate that instantiates it (the profile's own note). Every family of 6.2 but I-LOC's lies in a
generic body instantiated in `wz-capi-pico` (the engine's `CoopEngine<L, C>` methods, the tables'
`SessionTables<R, P>`, `SlotMap<K, T, N, P>`), so moving the control code to a crate built at
`"s"` would build none of it for size: the instantiating crate decides. The crate boundary fits
only non-generic code run once (the schema, the auth methods, the PEM reader), which it already
holds.

The textbook fit here is the one the code uses for `find_row`, `next_row`, `add_free_lent_slot`
and `KeyStore::release`: the control's work is one non-generic body, out of line, taking what the
type decides (the stride, the row's `None`) as arguments, and the control's entry points
(`#[inline(never)]`, `#[cold]` for the refusals) keep it out of the bodies that call them; the
receive, the delivery and the put keep their inlining. Next, by bytes: L-LIVE (`live_on_link`'s
lock and link hold one non-generic body around the caller's closure, `face_turn` keeping its own),
G-KIND (the declaration's admit, put and undeclaration per kind over one body), I-SLOT, T-OWN.

### 6.6 The hold: each inlined function's copies under a ratchet

The steps of 6.4 take a family out of line with one attribute, and nothing kept it there: a change
that inlines the same work again, or a new function written into twenty callers, reached the size
ledger only as an area grown by its sum, and only past the area's tolerance.
`scripts/lib/inline_copies_gate.py` reads the copies themselves, so such a change is refused by
the family's name in the commit that makes it.

**What it reads.** Each case of `deploy/inline_copies.json` (each a case of the size ledger),
from the build that keeps its debug sections (the cost gate's case target, as in 6.2), as the size
ledger's own reader of `.debug_info` read it (`dwarf_reading`), which names each frame's
function (its linkage name through DW_AT_abstract_origin and DW_AT_specification where an entry
states one, else its DW_AT_name), gives each frame its own entry and places its function in the
source (`placed_frames`): the file it is written in and the first line of it the copy holds. The ledger parses a case's debug sections once, for its areas, and writes the
wz frames it read as the case's frames record (`frames-<case>.json.gz` beside its explain reports,
with the sha256 of the library it read); the gate reads that record and parses no debug section,
so Layer C1cs, whose shard reads 1,114 s of its 1,200 s, pays one parse per case, not two. A
record of another build than the case's target holds, of another case or of no function is
refused, so a record an earlier build left is never read as this build's; the gate's leg runs
after the ledger's and leans on its record, not its verdict. 6.2 read the text of `objdump -d -l --inlines`; the gate reads the same inline trees
from the entries the ledger already places every byte by, so the fact has one reader, the extent of
a copy is the ranges DWARF states for it rather than runs of instructions grouped by line, and no
tool's text format is parsed.

- A **copy** is one inlined call (one DW_TAG_inlined_subroutine entry, however many ranges).
- Its **family** is the function's name without rustc's generic arguments in the module its code
  is written in: `wz_session_core::slot_map::get` is every instantiation of `SlotMap::get`. The
  case builds have line tables only (`wz_package.SHIP_DEBUG`), which state no linkage name, no
  namespace and no declared file of a Rust function, only its DW_AT_name (`get<Keyexpr, ...>`);
  the file is read from the line table, the one the rows of the copy's own bytes name, else the
  one its own inlined calls are written in. The functions of one name in one file are therefore
  one family: `key_arena::as_str` is `KeyRef::as_str` with the `KeyBacking` form that inlines
  it (as 6.2 counted them), and `slot_map::get` holds the other `get`s of `slot_map.rs` with
  `SlotMap::get`. A function named by its linkage name (a build with more debug information,
  the prebuilt `core`) is that name demangled with every generic argument list taken off.
- Its **bytes** are its ranges less a closure its caller handed it: a closure is the code of the
  function it is written in (6.2's rule), so its bytes are taken off every frame between it and its
  writer in the byte's inline chain, and a closure is no family. A DW_AT_name does not name the
  writer, so it is read from the text: the frame of the closure's file whose first line is the last
  at or before the closure's (a function the closure is handed to begins after it, or before its
  writer). A family counts each byte once however its copies nest.
- A function written in the language runtime is no family: its inlined code is its caller's, as
  in the ledger's areas. Its file is read the same way, so `core`'s generic functions
  instantiated in the wz build are no family either.

**The rule.** A family with at least 4 copies and 600 bytes (`threshold`) has a row in its case,
`{"copies", "bytes"}`, moving down only. A family over the threshold with no row fails with
"outline it: one body, or name it hot with the reason"; a family over its row fails, a hot one with
the reason its row moves up only in a commit that says why the hot path needs the copies; a reading
under its row prints the tighter row, and a row whose family fell under the threshold prints that
it can go. `hot` names the families the receive, the delivery or the put keeps in line, each with
its reason: the "kept" rows of 6.2, as families (`key_arena::as_str`, `slot_map::get`,
`slot_map::next_in`, `slot_map::next_from`, `session_tables::text`,
`session_tables::write_filter_row_open`, `engine::direct::drop_pump` and `engine::direct::let_go`). A hot name no copy of a case is read under is printed with the case. A row not hot is
carried under `debt-pico-host-size-ceiling`. Every family 6.4 took out of line reads at or over
the threshold in the API twin in 6.2 (the smallest, I-LOC's `split_once_byte`, 7 copies and 1,100
bytes), so a step of 6.4 undone is refused there even where the client case holds too few copies.

**Where it runs.** Layer C1cs, the leg after the size ledger's (`--check`, sharded as the ledger
is); Layer C0 runs `--selftest`. By hand, `size_ledger_gate.py --measure ID` writes the record the
gate's `--measure ID` reads.

**Landed** (branch `inline-gate-1128`, built and run by no lane yet):

| step | commit | what it did | tests that hold it | size, receive Ir |
|------|--------|-------------|--------------------|------------------|
| H-GATE | `2005a9a5d6` | the gate, its table with the four cases' rows null (unfilled), the C0 and C1cs legs, the frame reader's function names and entries | `--selftest`: the family names; the frame reader on a synthetic DWARF 4 unit (a linkage name through the abstract origin, a C name with none, one copy of two ranges); a handed closure taken off and an own closure kept; a runtime function no family; nested copies counted once; an unnamed call apart; the grade (new family, over its row, hot over its row, hot with no row, unfilled, under its row, a row that can go); the hot names read under no family; the table's shape; the committed table | 0 and 0: no library code changes |
| H-ONE-READ | `b67aea878b` | the ledger keeps the frames of its one reading of each case's wz build (`dwarf_reading`, `keep_frames`) as a gzip JSON record keyed by the library's sha256; the gate reads the record (`frames_of`) and no longer runs cargo or parses `.debug_info`; the table's cases are held to the ledger's | the ledger's `--selftest`: the record reads back as the frames it was written from, the same reading writes the same bytes, and a record that does not inflate, of another schema, with a row that is no frame or a string it lacks is refused; the gate's `--selftest`: the record of the same build and case is read, one of another build, another case, of no function or that does not read is refused; a table case outside the ledger is refused | 0 and 0; C1cs: one `.debug_info` parse per case instead of two |

The rows are set from a measurement, never by hand: until the gate's `--measure` is run on the
merged build and its rows committed, the C1cs leg fails each case with the rows it reads. That run is also where the hot names are read against the build's names, and a hot
name printed as read under no family is corrected in the same commit.

**The first run on a merged build read no family of 6.2** (`8c6d3c1f1f`, every case): the
frames reached the gate (pico-client-coop-nostd: 1,957 functions, 15,538 copies), but every frame
of wz code named its function by a bare DW_AT_name (`load`, `get<u8>`, `{closure#0}<..>`)
with no file. The case builds have line tables only, the one build the shipped file is stripped
from, and LLVM writes such a unit's subprograms with a name and `DW_AT_inline` alone: no linkage
name, no namespace, no DW_AT_decl_file (read with `readelf --debug-dump=info` on the case's
library). So no family carried a path, the hot names matched none, the families of one bare name
(`get`, 478 copies) merged across every crate, `core`'s generics instantiated in the build were
read as wz families (their file unknown), and the closure rule never found a writer. H-PLACE reads
what such a build does state: the line table names the file of each copy's own bytes, and
DW_AT_call_file the file of the calls in it. Read ad hoc with the new reader on the client case's library
(the build the vb-14 target held, sha256 `96cf3078..`, 20,564 frames as in the record): 2,133
families, 6,275 copies, 31 calls with no file; over the threshold `slot_map::get` 40 copies
2,580 B, `key_arena::as_str` 68 / 1,173, `engine::direct::drop_pump` 6 / 614 and 21 more;
every hot name is read under a family (`next_in` 5 / 599, `live_on_link` 11 / 559 with the
closures its callers hand it taken off). The gate's rows still come from `--measure` on the
merged build.

| step | commit | what it did | tests that hold it | size, receive Ir |
|------|--------|-------------|--------------------|------------------|
| H-PLACE | `01bbed3bf6` | the ledger reads each inlined call's DW_AT_call_line and places each frame's function (`placed_frames`: the declared file, else the file of its own rows by bytes, else of its inlined calls; its least line there); the frames record carries the call line, the file and the line (schema 2); the gate names a function known only by its DW_AT_name by that name in its file's module (`source_module` over the ledger's `RustSources`), finds a closure's writer by its text (`writer_at`) and leaves out a function written in the runtime by that file; the hot names are the families' | the ledger's `--selftest`: placement by declaration, by own rows, by inlined calls and none, the least line of the file including call lines; the record of schema 2 reads back, one of schema 1 or with a 7-column row or a non-number line is refused; the gate's `--selftest`: the frame reader reads call lines; a placed family drops rustc's generic arguments; a closure's writer is the nearest preceding frame of its file whether the function it is handed to begins after it or before its writer; a slice of pico-client-coop-nostd's frames (four bodies) reads `slot_map::get` as one family of two instantiations (2 copies, 167 B), `key_arena::as_str` as one of the trait's form and the inherent one (2, 31 B, counted once), `live_on_link` 24 B with the closure `release_keyexpr` hands it taken off, and no runtime function; `source_module` on the checkout | 0 and 0: no library code changes |

Open: the families of one name in one file are one, since the build states nothing more. A build
with `debug = "limited"` would state linkage names and declared files, at the cost of changing the
one build every size figure and the shipped file come from, which is not this lane's to decide.

## 7. One body per table operation (owner, 2026-11-28: the no-heap tables' bodies)

The no-heap ruling (owner, 2026-11-23) keeps the fixed-capacity tables (`SlotMap`, the key arena,
the id maps, the pools). This section reads what each of their operations leaves in its callers and
plans one non-generic body per operation, taking what the type decides as arguments.

### 7.1 The reading

Read on the unstripped libraries of the `sessions-shape-1128` build (6.2's method: `objdump -d -l
--inlines` of `capability-cost/<case>/x86_64-unknown-linux-gnu/capi-nostd/libwz_capi_pico.so`),
each inlined frame put in the `slot_map.rs` function whose lines hold it (`slot_map.rs` is the same
on this lane's base). Every table of both cases is of the region policy (`Meta, N, Region` in every
frame), so both of its columns are lent tables (`LentSeq`, the `LaidOut` bound).

Copies / bytes / bytes beyond the largest copy:

| operation (`slot_map.rs`) | client | api | hot copies |
|---------------------------|-------:|----:|------------|
| `SlotMap::get` | 21 / 2,406 / 2,095 | 40 / 5,749 / 5,172 | `deliver`, `put_on_links`, `decide_alone`, `keep_plan`, `lent_key` |
| `SlotMap::get_mut` | 4 / 368 / 227 | 10 / 1,073 / 908 | `deliver` |
| `SlotMap::vacant` (with `raw_for_insert`, `raw`) | 4 / 602 / 425 | 8 / 1,280 / 1,095 | none |
| `SlotMap::is_full` | 3 / 179 / 94 | 8 / 575 / 491 | none |
| `SlotMap::next_in` (`next_from`, `next_retired_from`) | 5 / 598 / 376 | 13 / 1,551 / 1,220 | `deliver`, `pin_subscribers`, `hand_row_by_row`, `face_turn` |
| `SlotMap::entry`, `Entry::get`, `Entry::remove` | 4 / 146 / 100; 4 / 153 / 107; 3 / 418 / 239 | 8 / 306 / 259; 8 / 454 / 363; 7 / 1,055 / 861 | none |
| `SlotMap::iter` | 6 / 892 / 517 | 23 / 2,991 / 2,372 | the api case's event dispatch (`dispatch_event_beside_subscribers`, `dispatch_event_but_samples`, `any_subscription`) |

What a copy holds, read on `SlotMap::get` in `replay::told` (76 bytes): 49 bytes make the
arguments of `find_row` (each column's `LentSeq` read with its `None`-to-dangling select, the
handle's place and generation, the stride), 14 call it and test its answer, 13 read the row's
`Option`. The work is out of line already; what is copied is the reading of the columns, which only
the type's layout decides, and the row's `None`, which only the row's type decides.

The key arena's families of 6.2 are I-KEY's and I-DROP's (6.4), on this base already;
`KeyRef::as_str` stays in line (the put reads the key). The id maps (`FixedIdMap::find`, `remove`,
`unbind`: 4, 2 and 2 copies, 134, 110 and 98 bytes beyond the largest in the client case) are below
the rows above and wait for this section's steps to be measured.

### 7.2 The structure

A table whose two columns are lent tables (the lent and the region policies) hands its columns'
places, not their contents: one non-generic body per operation reads the columns where they lie,
with the stride and the handle as arguments, as `add_free_lent_slot` already grows them. The typed
wrapper is the choice of the body (the column answers `as_lent_ref` / `lent_seq`, a constant
after inlining, as `add_free_slot` chooses today), the call, and the row's `Option` read by its
own type. A table of the fixed, growable or on-use policy keeps the slice form (`find_row`,
`next_row`), its columns read by their own type. The work of each operation is one
`#[inline(always)]` function inside both bodies, so no step adds a call where a sample passes: the receive, the
delivery and the put keep the wrapper in line and call the same one body they call now.

| step | operation | body | expected client | expected api | receive Ir |
|------|-----------|------|----------------:|-------------:|-----------|
| T-FIND | `get`, `get_mut`, `pinned` | `find_lent_row(meta, rows, stride, handle, retired_too)` | -600 to -750 | -1,250 to -1,500 | 0 to -3 a lookup: the same reads, done in the callee, with fewer arguments |
| T-TAKE | `vacant` (and so `insert`, `insert_with`, `insert_with_row`), `is_full` | `take_lent_slot`: a free slot added when none is, then taken; `lent_is_full` | -350 to -500 | -900 to -1,200 | 0: no copy in a hot body |
| T-WALK | `next_from`, `next_retired_from` | `next_lent_row(meta, rows, stride, cursor, state)` | -150 to -250 | -450 to -650 | 0 to -3 a step |
| T-ENTRY | `entry` and its `Entry` | the entry keeps the row's place `find_lent_row` answered; its read is the row's `Option` alone | -200 to -300 | -600 to -900 | 0: no copy in a hot body |
| T-ITER | `iter` | read after T-WALK is measured: a walk by cursor would add a call a row where the api case's dispatch walks the subscribers | open | open | open |

Each step is measured by the main session against the same base and reverted when it does not
shrink.

### 7.3 Landed (branch `table-bodies-1128`), not built or measured by the lane

Each step adds one non-generic body for the lent columns and leaves the fixed, growable and on-use
tables on the slice bodies they had; the receive, the delivery and the put call the same number of
bodies they called before. Expected bytes are the plan's (7.2), on both cases' region tables.

| step | commit | what it did | tests that hold it | client | api | receive Ir |
|------|--------|-------------|--------------------|-------:|----:|-----------|
| T-FIND | `0d1f5ae505` | `find_lent_row` reads both lent columns (`as_lent_ref`, `lent_seq`, `first_erased`); `get`, `get_mut`, `pinned` hand it the columns' places, the stride and the handle; `find_row` and it share `find_in` | `slot_map::tests::the_lent_policies_alone_hand_their_columns_to_the_lent_bodies`, `a_lent_tables_lookup_finds_its_rows_by_their_stride`; the table contract on every policy, unchanged | -600 to -750 | -1,250 to -1,500 | 0 to -3 a lookup |
| T-TAKE | `df926031c8`, `efb83d4701` | `take_lent_slot` adds a slot when none is free (`add_free_lent_slot`) and takes it (`RawSlots::take`); `lent_is_full` answers `is_full` (`has_room_erased`); `vacant`, so every insert, and `is_full` call them | `slot_map::tests::a_lent_tables_insert_takes_a_freed_slot_before_it_adds_one` | -350 to -500 | -900 to -1,200 | 0 |
| T-WALK | `74e33ee661` | `next_lent_row` steps a walk over the lent columns and hands the slot's handle; `next_from`, `next_retired_from` call it; `next_row` and it share `next_in_slots` | `slot_map::tests::a_lent_tables_walk_steps_by_its_rows_stride`; the cursor tests on the fixed policy, unchanged | -150 to -250 | -450 to -650 | 0 to -3 a step |
| T-ENTRY | `b1bd550a12` | `entry` keeps the row's place `find_lent_row` answered; `Entry::get`, `get_mut`, `remove`, `discard` work at it | `slot_map::tests::a_lent_tables_entry_works_on_the_place_its_look_found`; the entry tests on the fixed policy, unchanged | -200 to -300 | -600 to -900 | 0 |

Left in each copy, by design: the row's `Option` read by its own type (13 bytes in `get`), which
only the row's type decides; and in `Entry::remove`, `discard` and `pin` the metadata column's
slice handed to `Core::retire_at` / `pin_at` (about 16 bytes), below the rule for a body of its
own. T-ITER stays open: `iter` walks two slices in line, and one body would add a call a row in the
api case's event dispatch; it is read again once T-WALK is measured.

## 8. The next group read on the listing (branch `sessions-next-1128`)

### 8.1 The reading

Read with `objdump -d -l --inlines --no-show-raw-insn -C` on the libraries that keep their debug
sections (`capability-cost/<case>/x86_64-unknown-linux-gnu/capi-nostd/libwz_capi_pico.so`) of
the build of the integration branch at `5c0700393c` (2026-11-28 18:31 and 18:34), whose code is
this branch's base but for one docs merge. A run of instructions is counted to a function of its
inline chain but the body's own, and not when a closure lies between that function and the
instructions: the closure's lines and what it inlined are its caller's, as in 6.2. Copies / bytes
/ bytes beyond the largest copy:

| family | client | api | what a copy is |
|--------|-------:|----:|----------------|
| `live_on_link` (face places) | | 22 / 1,828 / 1,657 | the call of `hold_faces` and the test of its answer, the `FaceTx` of the hold (four stores), the call of `f`'s glue, and two out-of-line drops: `FacesHeld`'s (a five-byte jump to `LiveCore`'s) and `FacesMark`'s, its arguments loaded from the hold |
| `live_on_link` (dial only) | 9 / 282 / 228 | | the call of `hold_dial`, the test, the wire, one drop |
| `SlotMap::vacant` (`raw_for_insert`, `raw`) | 2 / 288 / 139 | 14 / 1,185 / 952 | the look at the free list, the call of the table's own `add_free_slot` (one 28-byte body per row type), the raw face built on the stack, the call of `RawSlots::take` |
| `Declaring::admit` | 1 | 5 / 1,009 / 545 | `keyed`'s call, `is_full`, `vacant` above, the place |
| `Declaring::declare` | | 3 / 361 / 213 | the adapter's moves |
| `EntityPlace::put` | 1 | 4 / 418 / 282 | the kind's row written, the two holds |
| `hold_keyexpr` | 2 / 131 / 40 | 5 / 368 / 276 | a look at the declaration's row and its count's compare-exchange, twice a put |
| `undeclare_entity` | 1 body | 4 bodies / 1,357 / 944 | one out-of-line body per kind; `release_keyexpr` is one body already |

The 3,421 and 3,022 bytes of 6.2 for `live_on_link` counted the bodies a closure inlined under it;
1,828 is what the hold itself costs its callers.

### 8.2 L-LIVE: the hold's one drop, not a body around the closure

The non-generic body around the caller's closure (6.5) takes from each api copy the hold's call and
test, the `FaceTx` and the drops, 50 to 70 bytes, and gives each call site a closure behind
`&mut dyn FnMut`: its environment stored for the call, the call through the table, the answer
written back through the environment and read again, and a body of its own with its prologue,
60 to 110 bytes read on the same listing's closures. The sign is the one AS-3 measured for dyn
dispatch, so that form is not taken. What the hold costs a caller apart from its closure is taken
instead: `FacesHeld`'s drop lets the session's lock and then every face's place go in its one
out-of-line body (`faces` a `ManuallyDrop` of the hold), so a caller's drop is one call.

### 8.3 I-SLOT: the insert, not the removal

Not landed: integration m took the table-bodies lane's T-TAKE (section 7), the same body (`take_lent_slot`) measured larger in its saving on the same base (client -1,534 B and api -3,253 B for that lane's four steps against -346 B and -2,200 B for this lane's three), so this step was reverted on its branch before the merge.

`SlotMap::vacant` reaches one body for every table whose columns are lent tables (the lent and
the region policies), `take_lent_slot`: the look at the free list, the slot's addition
(`add_free_lent_slot`) and the take, the rows' first place read off the erased column
(`bounded::erased_rows`). A table of another policy takes it through its own raw face as before.
On the two policies `as_lent` answers `Some` by type, so the typed path and each row type's
`add_free_slot` leave those builds. `Entry::remove` is not a step: its copies move the row out
of its slot, the row's own bytes by its type, around `Core::retire_at`, which is one body already.

### 8.4 G-KIND: the shared part out of each kind's put, no descriptor

What each kind's `admit`, `declare` and `put` keep is the kind's own: its row built and written
into its table. What they shared was the slot's take (7.3) and the put's two holds, now one body
per storage policy, `hold_keyexprs`, over the pair `EntityKey::holds` answers. A kind
descriptor over `undeclare_entity` would read a row's id, holds and latch at offsets it names:
unchecked field reads standing in for the `Entity` trait, for at most the 944 bytes beyond its
largest body; not taken. The release's pair as one body was read and left: `release_keyexpr` is
out of line already, so the pair saves about 15 bytes in each of the api's four bodies and adds a
layer to the client's one.

### 8.5 T-OWN: not in this group

Read on the client listing: `EntityKey::up_to` 310 bytes and `EntityKey`'s drop 88, in both
cases, against the engine's look for the own row. The step moves the own key's declaration and its
undoing under a refused entity into `SessionEngine`'s contract (`wz-capi-port` `WireKey`), so
every engine of the port changes in the same commit: `wz-capi-coop`, `wz-capi-core`
(`engine_port.rs`, `drive/router_node/engine.rs`) and the advanced subscriber host's test
engine, with zenoh-pico's order of the `DeclKexpr` before the entity's declaration kept by each.
A contract of four engines changed without a build of any of them is the change this lane cannot
check before the merge; it goes to a lane that builds them, with 5.6's design and the expectation
there (-150 to -300).

### 8.6 Landed in this lane, not built or measured by it

| step | commit | what it did | tests that hold it | client | api | receive |
|------|--------|-------------|--------------------|-------:|----:|---------|
| L-LIVE | `ef9b6d3b5f` | `FacesHeld`'s drop lets the session and then the faces' places go; `faces` a `ManuallyDrop` | `tests::listen::an_operation_holds_every_face_with_a_link_and_lets_each_go` (no place held after: red if the drop forgets the faces), `an_operation_on_a_closed_listener_runs_nothing_and_holds_nothing` | 0 | -300 to -450 | 0: `face_turn`'s copy loses a call |
| I-SLOT | `021b8b5859` | `take_lent_slot` and `erased_rows`; `SlotMap::take_slot` the insert's one call | `slot_map::tests::a_lent_table_takes_a_rows_slot_by_the_one_body` (new); `a_slot_taken_and_dropped_unwritten_is_free_again`, `a_lent_table_adds_its_free_slots_by_its_rows_stride` unchanged | -200 to -350 | -450 to -700 | 0: no insert on the receive |
| G-KIND | `4a70793095` | `hold_keyexprs`, one body per storage policy for the put's two holds | `session_tables::tests::every_kind_of_entity_holds_its_prefix_declaration_alike`, `an_entity_holds_the_declaration_of_its_own_key_its_form_states`, `one_declaration_named_twice_by_an_entity_is_held_once` | 0 to -40 | -150 to -250 | 0 |
