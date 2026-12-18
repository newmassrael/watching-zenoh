# The doors area of the api image by job: owners, zenoh-pico's bodies, and the jobs no step holds (doors-by-job)

Status: reading, 2026-12-18, lane preset-wire, on main `e640aec122`. Nothing was built or measured by
this lane. Every figure is the size ledger's explain report of main `40e52bfc6e` for
`pico-api-coop-nostd` (api), and for `pico-client-coop-nostd` (client) and `pico-peer-coop` (peer)
where a column says so: a body's bytes in the `doors` area (the area's share), or its whole linked
bytes over every area where a table says "whole". A body's job is read from the module that defines
it (wz) or from its name and file (zenoh-pico); a body's owner is the register row whose `deletes`
names it, or whose design reaches its job in this image. The bytes writer and the serialiser
(`wz_capi_pico::bytes`, `::serde`) are the doors lane's BW and TB steps and are left out of every
reading past section 1.

It reads the area the same way `docs/c-abi-migration/doors-l4.md` section 11 read the doors by work
on 2026-12-14. That count crossed the areas (zenoh-pico's doors call its collections and its
session layer, wz's door crates do that work themselves) and found the doors at zenoh-pico's bytes
once `left-doors` landed (`73a05d3e2e`, on main). This note reads the area as the register measures
it, so its excess is in part that difference of where the work is counted; section 2 says, job by
job, which part is that.

## 1. The area by job

| job | wz | zenoh-pico | wz bodies a row names | rows (owner) |
|---|---:|---:|---:|---|
| advanced publisher and subscriber | 35,558 | 25,738 | 5,510 | ADV-1, ADV-2, ADV-3, ADV-B (doors-struct-1218), WS-4 (ws-adv-1216), OL-8h (preset-api-b), abi-6a-1d (sessionsback), left-advanced (unowned); edge-AV2, edge-AV3 landed |
| bytes and serialisation (BW, left out) | 16,823 | 1,702 | 0 | BW-1 to BW-4, TB-1 to TB-4, TB-PUT (doors-struct-1218) |
| open, close, config, scout | 12,618 | 2,106 | 68 | none in api; D4 of left-doors-small (doors-struct-1218) in client and peer |
| query, get, reply | 11,132 | 4,140 | 0 | edge-DR1, edge-DR2 landed (sz-edge); the rest no row |
| put, publisher, subscriber, sample | 9,458 | 3,547 | 136 | edge-DR3, edge-DR4, edge-DS1 landed (sz-edge); D2, D3, D5 of left-doors-small in client and peer |
| ownership, closures, the port | 8,506 | 1,523 | 747 | lines of engine bodies whose rows are the engine's (G0-L, GQ-4, OL-3a); D6 of left-doors-small in client and peer |
| connectivity, info, liveliness | 4,895 | 8,246 | 654 | OL-8f (ws-conn-1216) |
| admin space | 4,613 | 12,060 | 0 | - |
| key expressions | 4,450 | 1,632 | 0 | KH-1, KH-2 (doors-struct-1218); D1 of left-doors-small in client and peer |
| strings, encoding | 2,842 | 1,780 | 66 | - |
| the rest (platform, sync, handles) | 1,216 | 474 | 0 | - |
| **the area** | **112,111** | **62,948** | **7,181** | |

Only 7,181 B of the area lie in bodies a row's `deletes` names; the advanced rows and the doors
lane's rows reach their jobs by their design notes, not by body. The doors lane works on BW alone
now; the other rows it holds (left-doors-small, ADV-1 to ADV-3, ADV-B) wait on the coordinating
session's ruling of who takes them.

Register rows whose stated state no longer read true, set right in the commit after this note's:

- `left-doors` stated `branch`; its change landed in `73a05d3e2e` on main and nothing filed it, so a
  pending record files it late.
- `edge-DR1` to `edge-DR4`, `edge-DS1`, `edge-AV2`, `edge-AV3` stated `branch` on branches no clone
  holds; each was landed and filed late on 2026-12-13 (`deploy/size-steps/landed.toml`), so their
  rows state no status now. The figures of this note are the image after them: what section 3 reads
  in the query, the declarations and the write is the rest they left.

## 2. Where zenoh-pico counts the same work

The jobs where wz loses in the area, with zenoh-pico's bodies of the same work that lie in other
areas (the session layer and the collections its doors call), api, whole bytes:

| job | wz in the area | zenoh-pico in the area | zenoh-pico's same work elsewhere |
|---|---:|---:|---|
| open, close, config | 12,618 | 2,106 | `_z_open` 691, `_z_open_locators` 410, `_z_open_locators_peer` 427, `_z_open_locators_client` 150, `_z_config_client` 207, `_zp_config_insert` 202, `_z_locator_from_string` 453, `_z_config_copy` 56: 2,596 |
| query, get, reply | 11,132 | 4,140 | `_z_send_reply` 489, `_z_send_reply_err` 151, `_z_reply_data_copy` 107, `_z_reply_move` 99, `_z_query_clear` 254, `_z_trigger_query_reply_partial_inner` 704 (the reply handed to the closure): 1,804 |
| declarations (in put and query above) | 4,741 whole | 1,359 | `_z_write_filter_create` 1,142, `_z_declare_publisher` 266: 1,408 |
| write and the kept sample (in put above) | 5,335 whole | 1,550 | `_z_write` 255, `_z_sample_copy` 306: 561 |
| ownership, closures | 8,506 | 1,523 | the collections' and the counts' bodies (`_z_svec_*`, `_z_slist_*`, `_z_rc_*`, `language` area) |
| advanced | 35,558 | 25,738 | `_z_sample_copy` and the collections it allocates in |

The engine's own work at a door (the session's registration of a declaration, the get's send,
`Session::get_on`, `Session::assemble`) is on neither side, as in doors-l4 section 11.1.

## 3. The three largest jobs no step holds in this image

Each with the structural cause the bodies' lines suggest, the one structure, and an upper bound of
what it deletes: the whole linked bytes of the bodies the structure deletes, less zenoh-pico's bytes
for the same work (its door and the session-layer bodies of section 2) as the least the new path
costs. A bound is not an estimate: what wz keeps that zenoh-pico does not have comes off it, and
the line reading under each says how much of it is the cause itself.

### 3.1 Query, get, reply (api only: client and peer build no query door)

| body | whole api |
|---|---:|
| `Getting::ask` | 1,513 |
| `get::get_family` | 1,314 |
| `get::session_get` | 833 |
| `GetMoved::of` | 380 |
| `z_owned_query_t::keep_copy` | 1,627 |
| `z_owned_reply_t::keep_copy` | 244 |
| `QueryMarshal::reply` | 1,022 |
| `query::send_reply` | 496 |
| `query::take_reply` | 627 |
| `get::hand_reply` (its closure) | 856 |
| `RowRecord::hand` | 890 |
| **these** | **9,802** |

zenoh-pico for the same work: the gets (`z_get_with_parameters_substr` 318,
`z_querier_get_with_parameters_substr` 372, `z_get` 69, `z_querier_get` 67), the replies
(`z_query_reply` 212, `_z_query_reply_sample` 205, `z_query_reply_del` 180, `z_query_reply_err` 151),
the takes and the clone (`z_reply_take` 200, `z_query_take_from_loaned` 95, `z_query_clone` 67) and
section 2's 1,804: 3,740.

Cause, by the lines: a query and a reply have a form of the door's beside the engine's. A kept
query is a copy of the query's fields (`keep_copy` 1,121 B of its lines in `query.rs`) where
zenoh-pico's `z_query_clone` (67) counts the session's one record; a reply is marshalled for the
closure (`QueryMarshal::reply`) where zenoh-pico's closure reads `_z_reply_t`; a get carries what
it was asked in `Getting` and its moved parts in `GetMoved` before the engine reads them.

Structure: one form, the engine's row. A kept query or reply is a count of its row; the reply's
closure reads the row's fields; a get is one body that reads its options where they lie and hands the
engine the moved parts once. edge-DR1 and edge-DR2 (edge-parity-2 8.8, 8.9) landed a first piece
of that shape; the bodies above are what they left.

Bound: api **-6,062** (9,802 - 3,740). The line reading puts the cause at about -4,400: the kept copy
-1,550, the marshal -600, the get's carriers -1,150, the hand to the closure -1,100.

### 3.2 Open, close, config (scout left out: wz's 2,787 there stand under zenoh-pico's `z_scout` 414 and `_z_scout_inner` 2,906)

| body | whole api / client / peer |
|---|---:|
| `session::place_session` | 6,006 / 2,604 / 3,798 |
| `session::declaration_prologue` | 545 / 347 / 437 |
| `z_open` | 475 / 213 / 213 |
| `endpoint::kept_text` | 403 / 957 / 387 |
| `ConfigEntries::write`, `ConfigEntries::stored` | 508 / 508 / 508 |
| `zp_start_read_task` | 371 / 0 / 0 |
| `z_config_clone`, `zp_config_insert` | 457 / 435 / 435 |
| `Walk::next` | 253 / 253 / 253 |
| `session::pico_uuid_wire` | 217 / 217 / 217 |
| `place_session`'s closure, `coop_open_refusal` | 343 / 73 / 122 |
| **these** | **9,578 / 5,607 / 6,370** |

zenoh-pico: `z_open` 528 / 445 / 445 and section 2's open bodies: 3,201 / 2,712 / 3,115.

Cause, by the lines of `place_session` (4,102 B of it in `session.rs`): the config is read into
values of the door's (the request, `LinkStage`, `OpenStorage`) and each is taken apart again as the
arguments of the engine's assemble; the call alone is 1,000 B of lines (`session.rs:5485`), the
storage and the link stage 281, and 520 B have no line. zenoh-pico's `_z_open` reads its locators
and its config where they lie.

Structure: the config's entries read once into the engine's open plan where the plan lies, as D4
of left-doors-small designs it for client and peer (doors-l4 section 12.3), and the assemble handed
the plan by reference.

Bound: api **-6,377**, client -2,895, peer -3,255. What wz's open reads that zenoh-pico's does not
(groups, policies, limits, the arena's places) stays, so the cause by the lines is about -1,800 to
-2,500 in api; D4's own estimate is -1,200 to -1,700 client, -3,200 to -3,900 peer.

### 3.3 Declarations at the door (but the advanced and the key's)

| body | whole api / client / peer |
|---|---:|
| `PlainPublisher::declare` | 894 / 1,289 / 1,289 |
| `querier::declare_querier_into` | 645 / 0 / 0 |
| `door::declare` | 642 / 0 / 0 |
| `write_filter::declare_filtered` | 632 / 0 / 0 |
| `pubsub::declare_publisher_into` | 536 / 0 / 0 |
| `door::declare_by` | 513 / 0 / 0 |
| `EntityHandle::declared` | 282 / 0 / 0 |
| `PublisherQos::declared_by` | 241 / 0 / 0 |
| `matching::declare_on_filter` | 212 / 212 / 212 |
| `write_filter::door_entity` | 117 / 114 / 114 |
| `z_declare_publisher` | 27 / 753 / 753 |
| **these** | **4,741 / 2,368 / 2,368** |

zenoh-pico: the declaration doors (`z_declare_publisher` 178, `z_declare_subscriber` 190,
`z_declare_queryable` 181, `z_declare_querier` 237, the two matching listeners 183 each,
`z_liveliness_declare_subscriber` 207) and section 2's 1,408: 2,767 / 1,815 / 1,815.

Cause: a declaration passes three layers of the door: the door's entry (`door::declare`,
`declare_by`), the kind's own declare (`PlainPublisher::declare`, `declare_publisher_into`,
`declare_querier_into`) and the write filter's door (`declare_filtered`, `door_entity`,
`declare_on_filter`). zenoh-pico's door checks its out-parameter and calls the session once.

Structure: zenoh-pico's shape (D5 of left-doors-small): one engine declare with the kind as data,
which makes the write filter, and a door that writes the handle.

Bound: api **-1,974**, client -553, peer -553.

### 3.4 Next after the three

The write and the kept sample (`write_family` 1,248, `SendParts::of` and `fold` 1,021,
`SampleParts::write_kept` 1,179, the sample's views 658 and five more: 5,335 / 4,442 / 4,442 whole)
against zenoh-pico's 2,322 in api: bound about -3,000. D2 and D3 of left-doors-small design it for
client and peer; edge-DR4 and edge-DS1 landed a first piece of it.

## 4. What this note proposes

- The api image joins D4 and D5, or a row of its own is made for each; the bodies are the same in
  the three images. The doors lane takes them or hands them on after the coordinating session's
  ruling.
- Query, get and reply get a row of their own, after the landed edge-DR1 and edge-DR2.

## 5. What this note does not claim

- No figure here is measured by this lane, and no step is built.
- A bound is the bodies' whole bytes less zenoh-pico's; it is not a target. Each structure's own
  completion proof (its new path measured by a spike) is its step's to make.
- A job is read from the module that defines a body; a body that does two jobs is counted in its
  module's.
- zenoh-pico's line tables were not read; its bodies are read by the explain reports' bytes.
