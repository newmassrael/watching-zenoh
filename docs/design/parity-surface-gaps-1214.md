# Triage of ten extension-surface gaps

Status: design, 2026-12-14.

Ten generic gaps of the host library's extension surface (`zext/*.h`), A to K, over 26 rows, read
on 2026-12-14. This note reads each against what wz already has, so that each can be decided before
any code is written. Each row ends with its next step or the question its decision answers.

Verdicts: **(1)** exists under another name; **(2)** partly exists; **(3)** absent. "Host profile"
says whether the profile `host-peer-ext-admin` (`configs/profiles/host-peer-ext-admin.conf`, the
build `scripts/lib/ship_image.py` links) carries the capability today; a door that exists in wz but
not in that profile reads to a program as absent.

Read for it: `crates/wz-capi-core/include/zext/*.h`, `deploy/Kconfig.capabilities`,
`deploy/Kconfig.policies`, `deploy/Kconfig.limits`, the host profile, and the engine code each
row cites. Design documents searched by keyword (task attributes, poll period, deadlines, crossing,
path, readiness, dispatch, history gate, locality, metadata, targets, link report, prepared session,
lost counts): every file of `docs/design/`, `docs/c-abi-*.md`, `docs/c-abi-migration/` and
`docs/size/steps/`. The ones that cover a row are named in it.

## Summary

| item | verdict | host profile today | nearest seam | design doc | new switch (default off) | estimate |
|---|---|---|---|---|---|---|
| A1 path, listener, group receive tasks | (1) | no: `link-tasks` not in the profile | `zext_config_set_path` (`links.h:576`) | `link-paths.md` 4 | none; profile carries `link-tasks` | profile line, size reading |
| A2 priority, stack, affinity | (2) | program-made threads yes; library-made no | task doors (`session.h:269`, `session.h:279`) | `zext-memory-and-topology.md` (198-199) | `task-attributes` | medium, 3 crates, ABI +1 |
| A3 start and stop deadlines | (3) | no | `zext_session_task_run` (`session.h:279`), `session_task.rs:10-12` | none | under `task-attributes` | small-medium, ABI +1 |
| A4 receive poll period | (3) | no | step wait (`session.h:103-106`) | none | under `task-attributes` | small, ABI +1 |
| A5 path receive without concurrent reads | (1) closed | a profile with path receive tasks turns `concurrent-reads` on | refusal at `links.h:568-570` | `link-paths.md` 4 | none | none |
| A6 cap of 8 path tasks | (1) | no (`link-tasks`) | `links.h:570` | `link-paths.md` 4 | none | none |
| B1 settings per accepted slot of a listener | (3) | no | `zext_config_set_node_settings` (`links.h:520`) is by node id; a port's accepted links share one link slot (`links.h:94-97`) | `link-paths.md` 3a (by node only) | under `link-settings` | medium, design first |
| B2 glare policy as a public setting | (1) | yes | `crossing` (`links.h:438`), policies `crossing-links` (`Kconfig.policies:1166`) and `link-admission` (`Kconfig.policies:2582`) | `link-paths.md` 3 | none | none |
| C group leaves under one path as one group | (2) | bundling yes (`link-settings`) | `zext_config_set_path` (`links.h:576`), link set slots (`links.h:91-100`) | `link-paths.md` 4 (bundling only) | under `link-settings` | small, ABI +1 |
| D dispatcher event and callback capacity, refuse and count | (2) | no: `link-dispatch` not in the profile | `dispatch.rs:151` fixes `Block` | `link-paths.md` 4 | under `link-dispatch` | small-medium, ABI +1 |
| E1 publisher's admission retry of a BLOCK put, microsecond interval | (1) | yes (`publish-retry`) | `zext_retry_t` (`publication.h:370-396`) | `zext-publication-options.md` | none | none |
| E2 per-link history gate of a publisher, drop while closed | (1) | yes (`link-history-gate`) | `memory.h:813`, `link_gate.rs:15`, `engine/history_gates.rs` | `entity-link-sets.md` 4 (188-195) | none | a test (groups not gated) |
| F locality ANY in entity and publisher settings | (1) in wz | no: `local-subscriber`, `local-queryable`, `entity-settings` not in the profile | `entity_settings.rs:142-143`, `publisher_settings.rs:219` | `behaviour-capabilities-as-policies.md` Q2, `release-proof-pico-windows.md` 9.1 | none; owner ruling needed | profile lines + size; code small |
| G metadata member off without erasing it | (2) | yes (`publisher-metadata`) | `publication.h:792` | `entity-settings-between-declarations.md` 2 | under `publisher-metadata` | small, ABI +1 |
| H1 group as a write target | (1) | yes | link set slot 32 + k (`links.h:91-100`), `ZEXT_WRITE_FALLBACK_GROUP` (`publication.h:288`) | `entity-link-sets.md` 4.2, `entity-node-sets.md` F4 | none | none |
| H2 send to the reachable part of a set | (1) | yes | `ZEXT_TARGETS_REACHED` (`publication.h:299`) | `zext-publication-options.md` 8.1 | none | none |
| H3 get report entry per live member of a failed group | (2) | yes (`link-report`) | `zext_link_report_t` (`publication.h:345`), "a group once" | `entity-node-sets.md` F5 | under `link-report` | small-medium, ABI +1 |
| H4 failure reasons aborted, acceptance uncertain, no peer | (2) | yes | `zext_send_outcome_t` (`publication.h:262-277`) | `zext-publication-options.md` 1 | under `publication-fallback` | small, ABI +1 |
| H5 operation result per entry | (2) | yes | `zext_link_outcome_t` (`publication.h:327`) | `entity-node-sets.md` F5 | under `link-report` | small, layout unchanged, ABI +1 |
| H6 broadcast reply set in group fallback | (3) | no | `ZEXT_GET_FALLBACK_GROUP` (`routing.h:281-287`) | `entity-node-sets.md` F4 (states the opposite target) | under `get-to-peer` | small-medium, ABI +1 |
| I1 prepared state creates no link, socket or read task | (1), verified | yes (`open-declared`) | `session.rs:5488`, `engine.rs:21495` | `zext-close-scout-channel-loss.md` 5 | none | tests only |
| I2 writes refused before start | (3) | no | write path has no prepared check | none | none (zext-only state) | small |
| I3 closing: new writes refused, close retried | (2) | declares and gets refused; writes not | `engine.rs:18683`, `engine.rs:19724`, `engine.rs:23161` | `zext-close-scout-channel-loss.md` 1 | none: in the put body every put goes through | small |
| K SESSION_LOCAL refused while the local-delivery policy is off | (2) | refused only in a build without the capability | `publisher_settings.rs:219`, `entity_settings.rs:142-143` | `behaviour-capabilities-as-policies.md` Q2 | none | small |
| J1 loss count of DATA lost to batch or fragment discard | (2) | yes (`link-facts`) | `links.h:793-798`, `transport_tx.rs:932` | `zext-close-scout-channel-loss.md` 4 | under `link-facts` | small-medium, ABI +1 |
| J2 link-drop count, 64-bit, initial declare and OPEN failures excluded | (2) | yes | `links.h:826`, `engine.rs:13564-13573` | `zext-close-scout-channel-loss.md` 4 | under `link-facts` | small, ABI wording |

"ABI +1" is one `@abi-revision` record (`docs/design/abi-revision-at-landing.md`): every change
here appends to a sized struct, adds a constant or adds a door, so none moves `ZEXT_ABI_MAJOR`
(`revision.h:21`). Every estimate is of code and tests; the size of the `ship` image is the
coordinator's reading, and each row that adds a capability to the host profile owes one.

## A. The tasks of links, paths, listeners and groups

**A1 (1).** A path bundles any endpoints the config dials, listens on or joins
(`zext_config_set_path`, `links.h:576`) and asks a receive task, a lease task and a dispatch task
(`zext_path_tasks_t`, `links.h:534`). A listener's own task is a path of the listener alone, a
group's a path of its endpoint (`docs/design/link-paths.md` section 4, last paragraph). The
receive task is `link-tasks` (`Kconfig.capabilities:944`), which the host profile does not turn
on: a program's call of the door answers `ZEXT_ERR_UNSUPPORTED` (`links.h:561-562`). Decision: carry
`link-tasks` (and `concurrent-reads`, which it implies, already carried) in the host profile.

**A2 (2).** A program that places its own threads (stack, priority, affinity, an RTOS task) arms
each task and runs it on its own thread (`zext_session_task_arm`, `session.h:269`;
`zext_session_task_run`, `session.h:279`; `crates/wz-capi-pico/src/session_task.rs:7-13`), the
read task and every path task alike. A thread the library makes takes the system's defaults:
`zp_start_read_task` ignores pico's `zp_task_read_options_t::task_attributes`
(`crates/wz-capi-pico/src/session.rs:6355-6357`, `_options` unread), and on Windows pico's own
`z_task_attr_t` is unused (`crates/wz-capi-pico/src/os/windows.rs:330`). Missing: attributes the
library applies to the threads it makes. Minimal word: a task's **attributes** (priority, stack
bytes, affinity mask), appended to `zext_path_tasks_t` for a path's tasks and stated once for the
read task. Switch `task-attributes`, default off. Crates: `wz-platform` (the thread spawn per OS),
`wz-capi-coop` (where the reader and the path tasks start), `wz-capi-pico` (the door and its
refusals); medium, with a test per OS that reads the attribute back from the running thread.
Question: whether pico's `task_attributes` should also be honoured on the POSIX arms, which pico
does (a parity item of the pico preset, apart from this switch).

**A3 (3).** A stop waits for the run to return without a bound (`session_task.rs:10-12`), and a
start returns once the thread is made. Missing: a start deadline (the task's first turn within it,
else the start answers a timeout and withdraws) and a stop deadline (the stop answers a timeout
and the task ends on its own afterwards; no thread is killed). No design document covers it.
Under `task-attributes`; small-medium.

**A4 (3).** The read task waits for input, bounded by the session's next due time; a program
stepping the session bounds each wait itself (`zext_session_step`'s `timeout_ms`,
`session.h:103-106`). Missing: a **poll period**, the longest a library task waits before it turns
again. No design document covers it. Under `task-attributes`; small.

**A5 (1), closed.** A path receive task reads only its own path's faces, beside the session's
other reads and with no hold over the whole reader, a group's as a link's. That is the session's
`concurrent-reads` policy with path receive tasks (`links.h:568-570` refuses the task only while
the policy is off), and a profile that asks path receive tasks turns the policy on. Nothing in the
core changes.

**A6 (1).** Past 8 paths that ask a task the open refuses with
`ZEXT_ERR_CONFIG_INVALID_VALUE` (`links.h:570`). Host profile: as A1.

## B. Listener and transport settings

**B1 (3): settings per accepted slot of a listener.** The settings of a peer taken on a listener
keyed neither by its zid nor by its address but by the listener's accepted slot: an accept takes
the first free slot, and that slot's peer settings apply (allowed keys, declarations, interest,
capacity, send filter); a datagram listener has one shared slot, and the link settings (times,
batch) stay one per listener. wz has the listener's link
settings (`zext_config_set_link_settings`, one per endpoint) and a node's
(`zext_config_set_node_settings`, `links.h:520`, by zid), and a port's accepted links share one
link slot (`links.h:94-97`), so neither the node statement nor a link set can tell two accepted
peers of one listener apart. Missing: a table of accept slots per listener, each slot a peer
statement, the accept taking the first free row and the link's end freeing it. Next step: a design
note (`docs/design/`) that names the slot table and its bound (a new limit in `deploy/Kconfig.limits`), maps
each member of a slot onto the seam that already carries it per link or per entity (the key policy
of a face, entity link rules, interest, the face's capacity, the write filter), states the datagram
listener's one slot and what an accept past the last free slot answers, then a coordinator decision.

**B2 (1).** A glare setting on or off per transport, with a fixed election, is what the core's `crossing-links` (`Kconfig.policies:1166`, `tie-by-zid` or
`keep-each`), the per-link `crossing` (`links.h:51-58`, `links.h:438`) and `link-admission`
(`Kconfig.policies:2582`) cover it. The remaining question was whether a profile that turns
`link-admission` on needs a way to turn the admission off for one link. The core's answer is no:
the admission is the session's one-link-per-node rule, and a link exempt from it would be a second
face to a node the session holds, which is what the rule refuses; a link that must stand beside
another to its node is a session with `link-admission` off, where each link's `crossing` judges
it (`tie-by-zid` is the lower-zid election link by link). Next step: none in code; a test that a
link stating `ZEXT_LINK_CROSSING_KEEP_EACH` under `link-admission` on is still judged by the
admission, if the coordinator wants the answer held.

## C. Group leaves under one path as one group (2)

A leaf's readiness is the reader's own and no program reads it, so no path state is owed. What
remains is several group leaves
under one path name acting as one group. A path already bundles any endpoints the config joins
(`zext_config_set_path`, `links.h:576`; `link-settings`, carried), and each group is a link
set slot, 32 + k (`links.h:94-97`), so a write or a declaration limited to a path's groups is the
link set of their slots, which a program can compose only by counting rows itself. Missing: the
path name read as that set. Next step: a door that hands a path's link set by its name
(`zext_session_get_path_links`, under `link-settings`), so every link-set door takes a path as
one group; a test that a write limited to that set reaches each leaf and no other link.

## D. Dispatcher capacity: refuse and count, never block (2)

A path's dispatch lane is bounded by bytes alone (`dispatch_bytes`, `links.h:542`), and a full
lane holds the path's read back (`docs/design/link-paths.md` section 4). The lane itself already
has an event bound, a callback budget and the overload choices `block`, `reject` and
`keep-latest` with refused samples counted by reason and reliability
(`crates/wz-session-core/src/delivery_lane/copied.rs`, `Admission` and `CopiedStats`;
`Kconfig.policies:555`), but the path's lane is admitted with `SubscriberOverload::Block`
fixed (`crates/wz-capi-coop/src/engine/path_tasks/dispatch.rs:151`), and its event bound and
callback budget are the session's delivery-lane limits (`Kconfig.limits:114`; the event slots
are a build constant, so a path may state fewer events than the build's, never more). Missing:
`dispatch_events`, `dispatch_callbacks` and `dispatch_overload` appended to `zext_path_tasks_t`,
and a reader of each path's refused counts. Under `link-dispatch` (default off; not in the host
profile, as A1). Small-medium.

## E. Publication history gate and admission retry

**E1 (1).** An admission retry of a PUT under BLOCK congestion on the publisher's side, at an
interval in microseconds. wz's `zext_retry_t` (`publication.h:370-396`, policy `publisher-admission-retry`,
`publish-retry` carried) offers the frame without waiting and offers it again after `delay_us`
for up to `attempts` passes, whatever the write's congestion control, BLOCK included; a
subscriber's settings have no retry member, so there is nothing to refuse there. Next step: none.

**E2 (1).** A publisher's history gate per link and per link life: while a link's gate is closed
the publisher's live PUTs are dropped on that link alone, not held; the gate opens when that
link's history query is answered or its clock ends; a multicast group's link is not gated. wz's publisher gate (`memory.h:813`, `link-history-gate` carried)
is per link, drops (`crates/wz-session-core/src/link_gate.rs:15`: "A gate here does not hold"),
and opens when the publisher's cache answered a query that came over the link or
`link_history_ms` passed; its closed gates are one per face the session holds
(`crates/wz-capi-coop/src/engine/history_gates.rs:22-31`). Next step: a test that a link of a
multicast group is never gated while a unicast link to the same node is, so the last clause is
held by a test rather than read from the code.

## F. Locality ANY in publisher, queryable and subscriber settings

**(1) in wz, absent in the host profile.** `zext_subscriber_set_settings` / `zext_queryable_set_settings`
(`routing.h:669`, `entity-settings`) and `zext_publisher_set_settings` take `Z_LOCALITY_ANY` in a
build with `local-subscriber` / `local-queryable` (`Kconfig.capabilities:362`, `:369`); without
them the door answers `ZEXT_ERR_UNSUPPORTED`
(`crates/wz-capi-pico/src/entity_settings.rs:89`, `:142-143`;
`crates/wz-capi-pico/src/publisher_settings.rs:219`). The host profile turns on none of
`local-subscriber`, `local-queryable` and `entity-settings`: the first two by the owner's
delegated ruling of 2026-12-03 (`docs/release-proof-pico-windows.md` section 9.1, rows
`local-queryable` and `local-subscriber`), because pico's switch of the same name adds
`allowed_origin` / `allowed_destination` to option structs a program allocates.

The delivery and the layout are already two switches: `locality-options-sub` selects
`local-subscriber` and not the reverse (`Kconfig.capabilities:376-381`), and the policy
`local-subscriber` opens off under run-time selection (`Kconfig.policies:1701-1705`).
`docs/design/behaviour-capabilities-as-policies.md` Q2 recommends exactly that split for the
host profile: carry the delivery as a behaviour, its policy at pico's off, and keep pico's default
layout. No new switch. Change: the host profile carries `local-subscriber`,
`local-queryable` and `entity-settings`; code only if an entity's `ANY` must deliver locally
while the session's policy stays off (today the session policy decides). Question for the owner:
reopen the 2026-12-03 ruling for the delivery half, layout unchanged.

## G. A metadata member turned off without erasing it (2)

`zext_publisher_set_metadata` (`publication.h:805`) holds an encoding, an attachment and a source
per publisher; a member stated and NULL "is carried no more" and its bytes are let go
(`publication.h:792`). `docs/design/entity-settings-between-declarations.md` section 2 names the
missing part: "The switch that leaves a default's bytes in place while off". Minimal word: a
member **muted**, a `ZEXT_METADATA_*` mask appended to `zext_publisher_metadata_t`
(`publication.h:712`): a muted member is held and not carried, unmuted it is carried again with
nothing restated. Under `publisher-metadata` (`Kconfig.capabilities:572`, carried); no new switch
unless the coordinator wants one. Small.

## H. Targeted put and get

**H1 (1).** A write limited to a group is a link set naming the group's slot, 32 + k
(`links.h:91-100`; `docs/design/entity-link-sets.md` 4.2: "skip a face or group whose slot the set
does not allow"); a write to one node falls back to its group with `ZEXT_WRITE_FALLBACK_GROUP`
(`publication.h:288`). Question: if "group target" means the members of a group as a node list,
that is H2 over the group's member table.

**H2 (1).** `targets_mode = ZEXT_TARGETS_REACHED` (`publication.h:299`,
`publication-reached-targets`, carried) sends to each node of the list an established link
reaches and reports `ZEXT_SEND_PARTIAL` (`publication.h:277`). The claim "today all or nothing"
reads the default `ZEXT_TARGETS_ALL_OR_NONE`.

**H3 (2).** A get's link report has one entry per face or group, "a group once"
(`publication.h:345`, `docs/design/entity-node-sets.md` F5), the group's entry with no node. The
group's member table exists (the fallback reads it, `routing.h:281-287`). Missing: an entry per
member known alive when the group's send failed. Under `link-report`; small-medium.

**H4 (2).** `zext_send_outcome_t` names sent, held back, no route, dropped, refused and partial
(`publication.h:262-277`). A link lost after a write began is "a lost link as any other ... the
node at its end may have received none of the write", not reported. Missing outcomes: aborted (the
write was cut off on a link), uncertain (the link went after the write began), no peer (a group or
a set with no member to send to, apart from no route). New constants; a program built before them
reads an unknown value, which `docs/design/zext-conventions.md` must allow for an outcome (to be
checked before coding). Small.

**H5 (2).** `zext_link_outcome_t` (`publication.h:327`) has `reserved[6]` between its outcome and
its node: a 32-bit result code fits at offset 4 with the struct's size unchanged. Under
`link-report`; small.

**H6 (3).** A get's group fallback takes the destination member's replies and final alone; other
members' answers never reach the callback (`routing.h:281-287`), which
`docs/design/entity-node-sets.md` F4 states as its target. Missing: a fallback value that asks the
group and takes every member's answer. New `ZEXT_GET_FALLBACK_*` value under `get-to-peer`;
small-medium (the get's final is then the group's, not one member's).

## I. Session life

**I1 (1), verified in code.** `zext_open` with `ZEXT_OPEN_START_LATER` holds the links back
(`crates/wz-capi-pico/src/session.rs:5488-5503`, `Session::hold_links_to_start`,
`crates/wz-capi-coop/src/engine.rs:21495`: "nothing dialled, bound or joined"). Ports are bound
and groups joined only inside `open_links` (`crates/wz-capi-coop/src/engine/direct.rs:7347`,
`core.open_ports()`), which the start calls (`engine.rs` `start_held_links`); the open's link
stage makes the link kinds, not sockets (`session.rs:5603`). A read task is refused
`ZEXT_ERR_SESSION_NOT_STARTED` (`session.rs:6364-6366`), and so is a path task's run
(`crates/wz-capi-coop/src/engine/path_tasks.rs:526`). One thing starts at the open of a prepared
session: the admin space, when the open's options ask it (`session.rs:5536-5541`), a queryable
declared into the session that sends nothing while no link is up. Test gap: the prepared-session
tests open a dialler only (`crates/wz-capi-pico/tests/it/files/session_task_door.rs:644`); a
prepared listener that binds no port and a prepared group member that joins nothing are untested.

**I2 (3).** Only the read paths ask whether the session waits for its start; a put or a delete on
a prepared session goes to no face and answers `Z_OK`. Minimal: a write on a prepared session
answers `ZEXT_ERR_SESSION_NOT_STARTED` (`errors.h:139`), the code the read task gets; a new
`INVALID_STATE` code is not needed. The prepared state is wz's own, so no pico behaviour moves and
no switch is needed. Small.

**I3 (2).** Once a close begins (`engine.rs:23161`), a declaration (`engine.rs:18683`) and a get
(`engine.rs:19724`) are refused; a put or a delete is not. A close is retried after a refused step
(`ZEXT_CLOSE_KEEP_OPEN`, `session.h:388`) or a refusal for pending work
(`ZEXT_CLOSE_PENDING_REFUSE`), each leaving the session open, and a close of a closed session is
closed again (`engine.rs:23286`). Missing: writes refused while closing. Decided: no switch; the put
body every put goes through (`Session::put_on_links`) reads the same mark the declarations and
gets read. pico lets such a write through until its transport is cleared; the window is a write
racing the program's own close, which pico does not specify. Small.

## K. SESSION_LOCAL while the local-delivery policy is off (2)

A build without `local-subscriber` refuses `Z_LOCALITY_SESSION_LOCAL` (and `ANY`) in a publisher's
settings with `ZEXT_ERR_UNSUPPORTED` (`crates/wz-capi-pico/src/publisher_settings.rs:219`), and
a subscriber's or a queryable's origin likewise (`crates/wz-capi-pico/src/entity_settings.rs:142-143`).
A build that carries the capability with the session's policy off accepts it, and the entity then
delivers nothing locally. Asked: with the policy off, the three settings doors refuse
`SESSION_LOCAL` with `Z_EINVAL`; with it on they take it. Next step: read the session's policy
at each of the three doors beside the build's capability, with a test in a build whose policy
opens off (all three refused) and one where it is on (all three taken).

## J. Counters

**J1 (2).** `messages_lost_this_life` counts every message the session accepted for a link and did
not put on the wire, any cause on its own side, the want of room included (`links.h:793-798`,
`docs/design/zext-close-scout-channel-loss.md` section 4). Missing: a count of DATA messages (puts
and deletes) lost to a discarded batch or fragment chain alone. The counting point is one
(`crates/wz-session-core/src/transport_tx.rs:932`, `count_lost_messages`); it needs the cause and
the message kind passed in. Appended to `zext_link_facts_t` and `zext_session_links_t`; under
`link-facts` (carried). Small-medium.

**J2 (2).** `links_lost` is `uint64_t` already (`links.h:826`) and counts only a link that came up
(`engine.rs:13564-13573`: "one that never came up was no link of the session's"), so a failed
OPEN is excluded today. A link closed because its first telling of the declarations could not be
sent did come up and is counted. Missing: that cause excluded, which is a wording change of the
member and a cause test at the counting point. Small.
