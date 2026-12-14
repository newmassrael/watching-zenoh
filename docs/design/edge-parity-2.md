# Edge parity 2: doors, scouting, links and advanced at zenoh-pico's bytes in the worst case

Status: design, 2026-11-30, on `6e0274026f`. It closes what the second closure analysis of the byte plan
(closure 2, 2026-11-30) found no step owns, for `pico-api-coop-nostd` (the twin, bar 280,287 B) and
`pico-client-coop-nostd` (the client, bar 170,500 B). Four jobs of the size ledger's job ratchet:

| job | case | wz B | zenoh-pico B | budget B | after every designed step, best / worst (closure 2) |
|---|---|---:|---:|---:|---:|
| doors | twin | 53,586 | 26,222 | 26,080 | 26,985 / 36,495 |
| doors | client | 26,341 | 18,508 | 18,344 | 21,635 / 25,534 |
| scouting | twin | 8,983 | 3,197 | 3,180 | 4,749 / 5,909 |
| links | twin | 16,573 | 6,712 | 6,676 | 6,381 / 10,657 |
| links | client | 8,813 | 6,559 | 6,501 | 6,937 / 8,537 |
| advanced | twin | 38,504 | 29,361 | 29,203 | 27,079 / 32,617 |

A job's budget is zenoh-pico's bytes times the bar over zenoh-pico's sum (0.9946 twin, 0.9912 client), as
closure 2 sets it. Nothing here was built or measured by this note.

**Measured** means read from the size ledger's explain reports of `6e0274026f` (the twin 582,558 B, the
client 182,125 B; zenoh-pico `6a881c21dad1` in the same reports) or from the ledger's job ceilings.
**Estimated** means a range this note or another design gives, with its basis beside it.

Inputs, read whole: closure 2 and its body table (each wz body's bytes split by the ledger's job rules,
each body given to at most one step group); `u2-doors-as-data.md` (branch u2-doors-1130);
`edge-parity.md` (edge-parity-1130); `u456-advanced-group-kinds.md` (u456-design-1130);
`u3-closed-link-set.md` (u3-links-1130); `u1-one-session-core.md` (u1-core-1130); zenoh-pico's sources at
the pin (`vendor/zenoh-pico`).

## 0. Why the designed steps stop above the budget

Closure 2 prices a step by spreading its range over the jobs of the bodies it owns, at the low end of the
range for the worst case. Two things follow for these four jobs, and this note answers both.

1. **A range is not a shape.** U2's range (-17,300 at its low end over 40,708 B of bodies, 79 % of them doors
   lines) leaves 57.5 % of every family's doors lines in place at worst, whatever the family's zenoh-pico
   counterpart is. The answer is a target body list per family at zenoh-pico's bytes, a ceiling the step
   that rewrites the family meets, and a step of this note where the ceiling is tighter than the step's
   own design.
2. **The owner rules give a step bodies its design does not name.** Of the 32,254 B of twin doors lines
   closure 2 gives U2, 12,059 B lie in bodies U2's design names nowhere (they reach U2 by their module):
   the get's reply call (`call` 960), the write filter (`FilteredKey::declare_at` 548,
   `WriteFilter::retract` 299, `declare_on_filter` 469), the plain publisher (`publish` 359,
   `declare_entity_at` 218, `declare` 166), the wire key (`wire_key_of` 189,
   `WireDeclaration::held` 182, `key_pair` 119), the sample views. In the client the share is
   6,892 of 13,354 B, led by `z_declare_publisher` (1,104, the publisher's declaration inlined into it) and
   `element_copy_into` (1,063, the sample's keep inlined into it). This note gives each of them a step.

Figures by body list are whole-body attributions (closure 2's body table) and run above the ledger's owner
lines by 5.3 % (twin doors: 56,435 against 53,586), 2.3 % (client doors), 5.3 % (scouting), 0.8 % (links).
Each target below is a body-list figure; the job's figure in ledger terms is the target times that ratio,
which is how the margins of section 6 are stated.

## 1. Doors

### 1.1 zenoh-pico's flow

A door of `src/api/api.c` checks its arguments, reads the session from the loaned handle, calls one
function of the net layer and maps its code: `z_get` is `z_get_with_parameters_substr` (372 B whole),
which defaults the options and calls `_z_query`; `z_query_reply` upgrades the query's weak session
and calls `_z_send_reply`; `z_declare_publisher` (223) calls `_z_declare_publisher` and makes the write
filter in `src/net/filtering.c` (the session job); `z_put` (222) calls `_z_write`. A value a door hands out
is a `_z_*` collection type (bytes are a vector of reference-counted slices; a clone is a count), whose
bodies are the collections job's, not the doors'. An owned key expression is a `_z_declared_keyexpr_t`:
the text and the declared id, no second copy of the text. `serialization.c` and `encoding.c` are doors.

zenoh-pico's doors by family (owner lines, edge-parity 2.2's reading moved by the ledger's E0 rows, within
about 300 B a family): query and get 5,000, pubsub 4,050, payload values and serde 10,550, key expressions
1,725, session 2,240, liveliness 1,000, ownership 1,040, other 620. Its whole door shells (bodies of
`api.c`, `liveliness.c`): query and get 3,058, pubsub 2,400, key expressions 2,334, session 1,130,
liveliness 812.

### 1.2 Where the excess is

The twin's doors lines by family, the step closure 2 gives each body, and the worst case after every
designed step (closure 2's pricing applied to each family's bodies), body-list figures:

| family | now | owned by (B) | after, best / worst | zenoh-pico |
|---|---:|---|---:|---:|
| query and get | 18,207 | U2 12,602, U6 5,482, U4 123 | 8,167 / 11,460 | 5,000 |
| pubsub | 7,876 | U2 7,579, U6 120, EDGE-C 122 | 3,172 / 4,574 | 4,050 |
| payload values | 8,995 | none 6,026, EDGE-DP 2,748 | 7,627 / 8,190 | 10,550 with serde |
| advanced (serde and advanced lines) | 3,639 | U4 1,683, none 1,592 (serde), U2 364 | 2,978 / 3,260 | in the line above, and advanced |
| key expressions | 4,875 | U2 4,702, EDGE-DP 173 | 1,956 / 2,832 | 1,725 |
| session | 4,703 | U2-OPEN 3,364, U2 1,069, EDGE-S 194 | 1,225 / 2,192 | 2,240 |
| liveliness | 2,044 | U2 2,007 | 831 / 1,191 | 1,000 |
| ownership | 551 | U2 539 | 225 / 322 | 1,040 |
| other | 5,145 | U2 3,259, none 770, U4 569, GROUP 185 | 2,672 / 3,476 | 620 |
| connectivity | 400 | EDGE-C 366 | 181 / 246 | 0 |

Two findings:

- **Payload values, serde and the channels are at parity by work and need no structure.** Their bodies are
  families already (`slice_from` one constructor body by mode, `push`, `take_one`, `clear` one body
  for both channel kinds, `one_shot` and `deserialize_record` one body each for serde), and wz's doors
  figure holds the storage zenoh-pico keeps in collections (`bytes.c`, `slice.c`, `string.c`,
  `arc_slice.c`, `refcount.c`, `fifo_mt.c`, `ring_mt.c`, about 14,000 B). wz's payload, serde
  and channels together are 10,587 B of doors lines against zenoh-pico's 10,550 B without its storage.
  Edge's D-P1 and D-P3 (built) are the trim; the 8,522 B closure 2 found "no step owns" are these, and
  they stay.
- **The excess is query and get (+6,460 at worst), other (+2,860), key expressions (+1,100) and pubsub
  (+520).** All of it is in bodies U2, U6 and U4 rewrite or that reach U2 by module alone.

The client, the same way (body-list figures):

| family | now | owned by (B) | after, best / worst | zenoh-pico (whole shells) |
|---|---:|---|---:|---:|
| pubsub | 6,277 | U2 6,151 | 5,184 / 6,277 | 2,208, and query-get 829 |
| payload values | 8,371 | none 5,421, EDGE-DP 2,669 | 7,106 / 7,671 | 5,771 |
| advanced (serde) | 1,680 | none 1,544 | 1,656 / 1,680 | 5,608 (serializer) |
| key expressions | 4,489 | U2 4,316 | 3,644 / 4,445 | 2,326 |
| session | 2,980 | U2-OPEN 2,111, U2 530 | 1,908 / 2,943 | 1,014 |
| ownership | 1,413 | U2 1,413 | 1,162 / 1,413 | 177 |
| other | 1,735 | none 994, U2 602 | 1,580 / 1,709 | 405 |

The client stays over at worst only because closure 2 prices U2 and its open at 0 to -3,000 and 0 to -1,500
for the client: U2 states no client figure. The bodies are the twin's, so section 1.3 prices them for both.

### 1.3 The target, by body list

The doors lines each family keeps when its step lands, low / high. "Rows" are a family's exports, each a
facts row and a jump into the family's body (12 to 17 B an export, measured on the ownership family).

| family | bodies at the target (twin) | twin, low / high | client, low / high | step |
|---|---|---:|---:|---|
| query and get: the get | one body over `GetFacts` for `z_get`, `_with_parameters_substr`, `zext_get` (a destination), `z_querier_get` and its substring form, `z_liveliness_get`; the options read where they lie, the moved parts taken once | 800 / 1,200 | 0 | DR1 |
| query and get: a reply handed to the C closure, a query answered | the reply's call reads the reply row (no marshal); one reply body over the reply's kind for `z_query_reply`, `_err`, `_del`; a kept query and a kept reply a count of the row | 1,000 / 1,550 | 0 | DR2 |
| query and get: declare | the queryable a D1 facts row; the querier a DR3 facts row | 300 / 500 | 0 | U2 D1, DR3 |
| query and get: accessors, ids, defaults, undeclares | rows of the accessor, retire and options families | 900 / 1,250 | 0 | U2 A1, R1, O1 |
| pubsub: declare | the subscriber a D1 row; the publisher and the matching listener one filtered-entity body (DR3) | 650 / 1,050 | 500 / 800 | U2 D1, DR3 |
| pubsub: write | one write body for put, delete, a publisher's put and delete | 700 / 1,000 | 600 / 850 | DR4 |
| pubsub: sample views, matching status, ids, defaults | field rows over the sample row | 1,150 / 1,350 | 1,250 / 1,600 | U2 A1, R1 |
| key expressions | the owned key expression the key arena's handle; one composition body; rows | 1,300 / 1,800 | 1,300 / 1,800 | DK1 |
| session | `z_open` a plan's door, `z_close`, the read task's doors | 1,100 / 1,600 | 1,100 / 1,550 | U2 S1, U1 R1 |
| liveliness | D1 rows for the token and the liveliness subscriber | 850 / 1,180 | 0 | U2 D1 |
| ownership | the ownership rows; the kept sample (DS1) | 400 / 551 | 550 / 700 | DS1 |
| other | the result-code table, `zext_session_redeclare` (a wz door, kept), the recovery rows; the callback table gone (U2 X1) | 1,300 / 1,500 | 900 / 1,200 | U2 X1 |
| advanced lines and serde | serde as it is; U4's door lines at U4's own worst | 2,900 / 3,200 | 1,680 / 1,680 | U4 |
| payload values | as edge D-P left them | 7,627 / 8,190 | 7,106 / 7,671 | edge D-P |
| connectivity | edge C | 181 / 246 | 0 | edge C |
| the lock's calls in doors (TD4) | one take a family body, not one a door: about 40 sites | 300 / 600 | 0 (one-thread lock, edge Y3) | TD4 |
| **doors, body list** | | **21,458 / 26,767** | **14,986 / 17,851** | |
| **doors, ledger terms** | | **20,374 / 25,415** | **14,650 / 17,451** | |

The client's ownership row assumes DS1: `element_copy_into`'s 1,063 B are the sample's keep, inlined
because the client links one keeper. Without DS1 the row reads 1,413 and the client's high end 18,564
body-list, 18,148 in ledger terms, still under its 18,344 by 196.

TD4's own pricing puts +800 / +1,600 of call bytes into doors (one call a door). The families change that
count: a family body takes the lock once, so a call site is a family's, about 40 for the twin's
families, at 8 B a call.

### 1.4 The doors steps

**DR1, the get family (replaces U2 G1).** G1's range (-6,000 to -8,000) leaves 4,300 to 6,300 B of the get
in place at its ends; the get family's zenoh-pico shells are 1,459 B. The shape at that size:

- one `#[inline(never)]` body `get_family(session_or_querier, key, params, closure, options, &GetFacts)`: validate,
  adopt the closure once (`abi::ClosureBlock`'s three words), build the core's get request from the
  options where they lie (`GetFacts`: each option's `offset_of!` or absent, and which are moved), take the
  moved parts once on every path, one core call (U6-1's inherent get), the code through
  `refusal::refusal_code`;
- rows: `z_get`, `z_get_with_parameters_substr`, `zext_get` (session, its options' destination),
  `z_querier_get`, `z_querier_get_with_parameters_substr` (querier), `z_liveliness_get` (the liveliness
  plane);
- deleted: `get_door`, `get_options`, `GetMoved::take`, `GetMoved::adopt`, `asked_on_session`, the body of
  the get to one node, and the get halves of `take_recovery_row` and `give_back_recovery_row` (the
  recovery row is the core's get row after U6-1).

Ceiling: 800 / 1,200 doors lines for the body and its rows. Prerequisites: U1 P1, U6-1.

**DR2, the reply and the held query (replaces the door half of U6-3 and U2 W1's reply rows).** One body
over the reply kind (`Reply`, `Err`, `Del`) with the reply options' field table; the C closure of a
get is called with a view of the reply row (the reply's `call`, 960, and `flush_one`, 538, lose their
marshal); a query lent to a queryable is a view of the held query row and a kept query a count of it.
Deleted: `QueryMarshal::reply`, `QueryMarshal::bind`, `send_reply`, the bodies of `z_query_reply`, `_err`
and `_del` (rows), `marshal` (the query's), `z_owned_query_t::keep_copy`, `keep_reply_copy`.
Ceiling: 1,000 / 1,550. Prerequisites: U6-3 (its core half: the held query row), U6-2 (the reply stage
over the get row), U2 A1.

Owners (coordinator, 2026-12-03): the query half (a query lent to a queryable a view of its row, a kept
query a count of it, `QueryMarshal::reply`, `send_reply`, the reply doors' bodies, `keep_copy`) is carried by
D3-4 (`d3-one-call-path.md` 6.2). The get half (the reply's `call`, `flush_one`'s marshal for a get,
`keep_reply_copy`) is open, with no lane, and stays named here.

**DR3, the filtered entities (replaces U2 D2).** The publisher, the querier and the matching listener are
one body over `FilteredFacts`; the write filter's key and its interest are the entity row's (zenoh-pico's
write filter is made beside the declaration from the same key, `_z_write_filter_create`), so the filter
holds no declaration of its own. Deleted: `declare_publisher_row`, `declare_querier_row`,
`PlainPublisher::declare`, `PlainPublisher::declare_entity_at`, `declare_on_filter`,
`FilteredKey::declare_at`, `WriteFilter::retract`, `free_querier`'s body (a retire row's release).
Ceiling: 650 / 1,050 pubsub with the querier's 300 / 500 in query and get. Prerequisites: U2 D1, doors-g's
P1b and P1c (the publisher's and the querier's handle), U1 K1.

**DR4, the write family (replaces U2 W1's put rows).** One body over the put kind (put, delete) and the
source (session, publisher), the options read by `SendFacts`, one core call. Deleted: `session_write`,
`publisher_write`, `PutCarried::fold`, `PlainPublisher::publish`, `SampleParts::write_kept`,
`SampleMarshal::write_over`, `PublisherQos::apply`. Ceiling: 700 / 1,000. Prerequisites: U1 P1; the
option-field reader gate taught the table form (U2 section 6, its own commit).

**DK1, the key expressions (replaces U2 K1).** Edge parity 2.2 asks K1 to go 3,300 B past its range and no
step writes it. The owned key expression is the key arena's handle (its row id and the session's lock) and
nothing else: a key a door composes is written once into the arena by the core's key hold (U1 P1), the
owned block holds the handle, `z_keyexpr_as_view_string` lends the arena's bytes, and a clone is a hold.
One composition body (`concat`, `join`, a declared key's suffix) writes into the arena's place.
Deleted: `DeclaredKeyexpr::kept_with`, `KeyText` (its `kept` and drop), `key_from`, `extended_from`,
`key_compose`, `key_pair`, `WireDeclaration::held`, the text copy in `store_canonized` (it writes the
handle), `wire_key_of`'s second resolution. Ceiling: 1,300 / 1,800 in both cases (zenoh-pico 1,725 owner
lines, 2,334 whole shells). Prerequisites: U1 P1 (the core's key holds).

**DS1, the kept sample (no step owns it).** A sample kept by `z_sample_clone` or a channel is the
payload's count and the sample's fixed fields copied (zenoh-pico's `_z_sample_copy`: a count of each
slice, a copy of the rest), one body for the type's keeper; the timestamp source is called, not inlined.
Deleted: the sample's keep as the macro writes it per type (`z_owned_sample_t::keep_copy`), and with it the
1,063 B the client inlines into `element_copy_into`. Ceiling: 200 / 350. Prerequisites: U2 A1 (the
sample's fields as field rows), so the copy reads one layout.

**What U2 keeps, priced for the client.** U2's R1, D1, A1, X1 and S1 are the same bodies in the client:
`declare_subscriber_row` (760) to a D1 row, `SampleMarshal`'s views and `marshal_sample` (518) to field
rows, `enter` and `CountIn::let_go` (214) out, `z_open` and `open_request` (2,111) to the plan's door. The
table of 1.3 is their client figure; no client step is added for them.

## 2. Scouting

### 2.1 zenoh-pico's flow

`z_scout` (533 B whole) reads what, the multicast locator and the timeout from the options or the config
and calls `_z_scout_inner` (2,977 whole, `src/session/scout.c`): one UDP link per interface that carries
multicast (the interface iterator), one Scout encoded into a 32-byte buffer and sent on each, then until
the timeout a wait readable over the links and, for each ready one, one datagram decoded and, if a Hello,
prepended to a list (`_z_scout_process_hello` 380: the locators turned to strings). The list is handed to
the callback newest first after the window. A hello lent to the callback is the list's element; a clone
copies it. The hello doors and the hello closure are rows of the value and closure macros (about 350 B).

### 2.2 wz's bodies (scouting lines)

`z_scout` 2,423 (the window's run, the delivery and the lend inline), `window_hellos` 1,973,
`HelloRow::locator_views` 706, `HelloTable::stage` 667, `ScoutConfig::read` 653, `open_request` 583 (the
open's lookup), `z_hello_clone` 460, `hold_table` 424, `execute_transition_content` 386 and
`guard_holds` 73 (the interpreter's glue), `config_number` 225, `ScoutWindow::write_in` 190,
`parse_multicast_locator` 166, and about 250 B of hello doors and closure rows. Edge's S1 to S3
(-3,400 to -4,700) leave 5,006 / 5,993; edge's own target is 2,350 / 3,450 and the 2,000 to 3,000 B
between them (the door's inline run and lend, the hello doors, the delivery) have a target and no step.

### 2.3 The target, by body list

| body | now | target, low / high | step |
|---|---:|---:|---|
| `z_scout`: the keys through the open's reader, then one call of the window and one of the delivery | 2,423 | 250 / 350 | SW2 (with edge S1) |
| the config read | 878 | 0 / 100 | edge S1 |
| the window, one loop | 2,163 | 900 / 1,000 | edge S3 |
| a Hello decoded into the table's row | 667 | 250 / 400 | edge S2 |
| the hello's one form: lent as the row, cloned as a copy of the row, locator views made per call | 1,347 | 250 / 350 | edge S2 |
| the table's claim: a called lock and its wait | 424 | 100 / 150 | SW2 |
| the machine's glue | 459 | 0 / 50 | H1 (ADR 0168 stage 1) |
| the open's lookup through the same window and delivery | 635 | 150 / 300 | SW2, U2 S1 |
| the multicast locator through the one grammar | 212 | 50 / 100 | edge T4 |
| hello doors, the hello closure family and the lend, as rows over the one form | about 250, and the lend's lines in `z_scout` | 200 / 250 | SW1 |
| **scouting, body list** | **9,457** | **2,150 / 3,050** | |
| **scouting, ledger terms** | **8,983** | **2,042 / 2,897** | |

### 2.4 The scouting steps

**SW1, the hello doors as rows (no step owns them; it completes edge S2).** After S2 a hello has one row
layout. The hello's value doors (`z_hello_zid`, `_whatami`, `_locators`, `zp_hello_locators`, clone,
drop, take, loan, null, check) are rows of the value family (`ValueFacts`, twin-doors-data DD1) over the row,
and the hello closure's are rows of `impl_closure_doors!`. Deleted: `hello_state`, `lend_hello`, `loan_of`,
`locator_bytes`, the hand-written `z_closure_hello_drop` and `_take`, `z_hello_take_from_loaned`'s body.
Ceiling: 200 / 250 for the rows and the lend. Prerequisites: edge S2, U2 R1 (the facts form).

**SW2, the door and the lookup over one delivery (no step owns it).** `z_scout` reads its keys through the
open's reader (edge S1), runs the window once and hands the table to one `deliver(table, closure)` body,
newest first, which the open's lookup (`locators_by_scout`, `FirstHello`) also reads. The table's claim
takes a called lock (TD4's primitive) and waits on its condition variable as it does now. Deleted:
`run_scout`'s inline delivery in `z_scout`, `node_of`'s two forms, the claim's in-line take and release.
Ceiling: 250 / 350 for the door, 100 / 150 for the claim, 150 / 300 for the open's lookup. Prerequisites:
edge S1 and S3, TD4 D1.

## 3. Links

### 3.1 zenoh-pico's flow

A link is `_z_link_t`: the endpoint, the socket, the MTU and a table of eight functions set by the
scheme's `_z_new_link_*`. The open reads the endpoint (`_z_open_link` 356), makes the link
(`_z_new_link_tcp` 295, `_z_new_link_udp_unicast` 305) and opens its socket
(`_z_tcp_open` 390: `getaddrinfo`, `socket`, `connect`; `_z_udp_unicast_open` 643). A send is
`_z_link_send_wbuf` (276): each slice of the transport's write buffer written whole. A read is
`_z_link_recv_zbuf`: one read of the socket into the transport's read buffer, whose length-prefixed
batches the transport splits. The read task waits readable over the sockets (`_z_socket_wait_readable`
396). Listen and accept are `_z_listen_link` 502, `_z_tcp_listen` 484, `_z_tcp_accept` 329.

### 3.2 Where the excess is

The posix sockets are at parity and need no step: `PosixUdpSocket::open` 575 against
`_z_udp_unicast_open` 643, `accept` 400 against `_z_tcp_accept` 329, `receive` 273 against
`_z_udp_unicast_read` and `_read_exact` 287; the address conversions are one pair out of line already
(`RawAddr::of` 130, `socket_addr_at` 111, `name_of` 195, `call_at` 76). The excess is the link form
above the socket:

| what | twin bodies (links lines) | client | zenoh-pico counterpart |
|---|---|---|---|
| the open | `begin_initiator` 1,925, `dial::begin` 861, `dial_step` 314, `LinkPlace::tcp` 453 | 1,704, 861, 314, 263 | `_z_open_link`, `_z_new_link_*`, `_z_f_link_open_*`: about 1,100 |
| the send | U3's 26 tag-tested `tx_slot_*` and lender bodies: `StreamDriver::tx_slot_send` 833, `UdpDriver::tx_slot_send` 373, `TxLender::acquire` 281, `copied_send` 189, and 18 more (3,485) | 1,680 | `_z_link_send_wbuf` 276 and the writes |
| the stream's read and the waits | `step_pump`'s `stream_link` lines 1,731, `IdleWait::wait` 521, and the faces' link lines (`read_faces` 621, `open_links` 506, `tell_facts` 221) | `pump_turn` 1,718, `IdleWait::wait` 321 | `_z_link_recv_zbuf`, `_z_socket_wait_readable`: about 500 |
| the group's sockets | GROUP 1,649 (`drop_sent_by` 638, `open_group`'s 506) | 0 | zenoh-pico's multicast job |
| the runtime's small bodies | `claim_none`, `RuntimeTables::runtime`, `last_placed`, `try_draw`, `SiteSend`'s drop (about 1,100) | about 530 | none |

U3's own reading (section 4 there) says the closing steps read -1,650 to -3,600 and that what makes the
link job 2.2 times zenoh-pico's is "the faces' holding of their links and the open's text, not dispatch".
U3 prices no client figure for TL1 or TL3.

### 3.3 The target, by body list

| part | twin now | twin, low / high | client now | client, low / high | step |
|---|---:|---:|---:|---:|---|
| the open from its plan | 3,553 | 1,400 / 1,600 | 3,142 | 1,300 / 1,500 | LK1 |
| the send | 3,485 | 700 / 900 | 1,680 | 600 / 800 | LK2 |
| the posix sockets | 1,712 | 1,500 / 1,712 | 974 | 900 / 974 | none |
| the stream carriage's read and the wait | 3,780 | 700 / 900 | 2,171 | 700 / 900 | LK3, U1 S1 |
| the faces' send places | 664 | 100 / 200 | 0 | 0 | U3 TL1c, TL1d |
| the group's sockets | 1,649 | 400 / 500 | 0 | 0 | U5-4 |
| the scouting window's socket lines | 264 | 0 / 100 | 0 | 0 | edge S3 |
| the open's other lines (U2 S1, U1 R1, L2) | 462 | 100 / 200 | 386 | 100 / 200 | U1 R1 |
| the runtime's small bodies | about 1,140 | 400 / 600 | about 530 | 300 / 450 | U1 S1, K3b |
| **links, body list** | **16,706** | **5,300 / 6,712** | **8,886** | **3,900 / 4,824** | |
| **links, ledger terms** | **16,573** | **5,258 / 6,658** | **8,813** | **3,868 / 4,784** | |

### 3.4 The links steps

**LK1, the open from its plan at zenoh-pico's shape (replaces U3 TL3's pricing).** A link is opened from
its plan once into the row's place (TL3), and the plan is the open's one reading of the endpoint: the dial
is one body per carriage, `open_in(row, plan)`, which resolves (the host's `getaddrinfo` as now), opens the
socket, connects or binds and writes the link into the row; no `begin_initiator` over a set of dials and
no `LinkPlace` beside the row. Deleted: `IpLinks::begin_initiator`, `dial::begin`, `dial_step`,
`LinkPlace::tcp`. Ceiling: 1,400 / 1,600 twin, 1,300 / 1,500 client. Prerequisites: U3 TL1b (on U1
K4e), U1 R1.

**LK2, the send at zenoh-pico's shape (replaces U3 C1).** C1 shares the transmit lender between the two
drivers (-800 to -1,500). zenoh-pico's send is the transport's batch written whole. The shape: the session's
staging buffer (the L2 batch) is the only send buffer; the link's send is `write_all(bytes)` per carriage
(the stream's owed tail kept by the carriage, the datagram's whole send), called by the holder of the row's
send place (U1 K4c); no lender per link and no `tx_slot_*` entries. Deleted: `TxLender`, the drivers'
`tx_slot_acquire`, `_storage`, `_send`, `_abort`, `_spare`, `_claimable`, `copied_send`, `IpLink`'s tag
tests of them. Ceiling: 700 / 900 twin, 600 / 800 client. Prerequisites: U1 K4c, U3 TL1c, transport-l2's
TR1 (the staged batch). Read against `ir-send-query.md`'s send count before it lands: the lent slot is a
copy the send no longer makes, and the step is kept only if the send's instructions a message do not rise.

LK2 is a change of the session's send contract, not of the links alone, and stays a candidate structural
replacement on that ground. Read 2026-12-07 on the twin (explain at origin/main 8e0b3c7fac): the links' send
bodies come to 4,555 B, and the twin is `tx-lend-only`, so every frame the session sends, its handshake,
keep-alive and close included, is written in a slot the link lends, of memory the session's arena gave
the link. A session holds a slot per conduit for its open batch across calls, and one more for the frame
that leaves meanwhile (`SESSION_TX_SLOTS`, `crates/wz-session-core/src/link.rs` 1562-1574). A batch
flushed from a slot lent before a stream's short write must then be taken, since refusing it loses a batch
whose sequence number is already minted (`StreamFlow::send`, `crates/wz-runtime-coop/src/stream_link.rs`
2473-2480), so the stream's owed frames are bounded by the slots a session may hold at once and not by one
tail. zenoh-pico owes nothing because it writes its one buffer whole under its transmit lock. The two ways
to that shape are the session's staging buffer as the only send buffer (a third send form beside the lend
and the heap, over the 113 `transport-tx-lend` and 148 `tx-lend-only` sites of `wz-session-core`), or a
session that keeps no batch open across calls while its stream owes; either is this step, and neither is a
change of the links alone. Reducing the owed queue to one tail while the contract stands is unsound. The
structure taken for it is `link-tx-ring.md`: one transmit ring per transport, reserved before a message is
accepted, so a commit cannot be refused.

**LK3, the stream carriage's read (no step owns it).** The stream's read is one body of the carriage,
called by the pump: one read into the face's receive buffer and the length-prefixed batches split there
(zenoh-pico's `_z_link_recv_zbuf` and its transport's split); the pump's `stream_link` lines (1,731 twin,
1,718 client) are that body's call. `IdleWait::wait` is the pump's one wait (edge K1). Ceiling: 700 / 900
with the wait. Prerequisites: U1 S1.

## 4. Advanced

### 4.1 zenoh-pico's flow

`src/api/advanced_publisher.c` and `advanced_subscriber.c` (4,785 and 15,357 B by owner) declare plain
entities and keep their state in one reference-counted struct each. The cache is a ring of sample copies
(`src/collections/advanced_cache.c` 2,576, `lru_cache.c` 1,527). A cache query reads its `_time` range with
`_z_time_range_from_str` (`src/utils/time_range.c`, 2,369 B by owner): two bounds, each `now()` or
`now(<duration>)`, a duration `strtod`'s number scaled by its last character, each function one body. A
sample miss listener is an entry of an integer map in the subscriber's state
(`ze_advanced_subscriber_declare_sample_miss_listener`: `_ze_closure_miss_intmap_insert` under the state's
id). Held samples wait per source in a sorted map by sequence number.

### 4.2 Where U4 stops

U4's range (-6,800 to -13,400) leaves the job at 32,617 at worst, +3,414 over 29,203. By owner, wz's
subscriber (`advanced_subscriber::host`, `::state`, `::plans`, `::sources` and its doors, about 18,000) and
publisher (`advanced_block` and its doors, about 5,200) are at zenoh-pico's (18,696 and 5,491 with their
headers). The excess is three places:

| place | wz (advanced lines) | zenoh-pico | where |
|---|---:|---:|---|
| the time range | 3,979 (`answer_cache` 3,422 inlined, `bound` 343, `duration` 214) | 2,369 | the explain puts 3,422 B of the module's lines in the cache's answer; the source calls `bound` at three sites (two in the `..` form, one in the `;` form) and `duration` in `bound` and in the `;` form's span, so up to four copies once `bound` is inlined, and `resolve` once an end; each is small enough to be inlined where it is called |
| the miss listeners | about 2,700 (`ExtListenerRows::insert` 762, `::retract` 300, `fire_adv_miss` 539, the rows' other lines) | about 742 | a table of extension listener rows beside the subscriber's place, each row a hold of the place |
| the held samples and the ring | about 10,800 (`Block::publish` 2,111, `State::admit` 1,935, `drain_timestamped` 1,338, `Outlet::hold` 991, `hold_sequenced` 908, `flush_sequenced` 906, `RecordRing::write` 864, `held` 646, `Outlet::find` 543 and the ring's small bodies) | 4,103 and the subscriber's sorted map | U4-1, U4-5, U4-8 and U4-9 price -1,900 to -3,900 of it |

### 4.3 The advanced steps

**AV1, the time range as one copy of each part (no step owns it; it does not touch U4-2's parameter
reader).** `parse`, `bound`, `duration` and `resolve` of `wz_ext_pubsub::pico_time_range` each one body out of
line, as zenoh-pico's `_z_time_range_from_str`, `_z_time_range_parse_time_bound`,
`_z_time_range_parse_duration` and `_z_time_range_resolve_offset` are: the cache's answer calls `parse` once
a query and `resolve_at` calls `resolve` once an end. Removed: the inlined copies (up to three of `bound`,
four of `duration`, two of `resolve`). Estimate: the 3,979 B fall to 1,500 to 2,500 (one copy of about 150
lines of parsing and float arithmetic), -1,500 / -2,300. Prerequisites: none.

**AV2, a miss listener a row of the subscriber's place (no step owns it).** The subscriber's place holds its
miss listeners as zenoh-pico's state does: a small table of (id, closure) in the place, the id the place's
counter, fired by the one miss body under the subscriber's ordering lock; undeclaring is removing the id.
Deleted: `ExtListenerRows` (its `insert`, `retract`), the listener's hold of the place, `fire_adv_miss`'s
walk of the rows. `drop_advanced_subscriber`'s lodge lines are U4-4's. Ceiling: 600 / 900 for the
listeners (-1,100 / -1,600 of today's 2,700, at most the 1,846 the behaviour row D-API-1 allows).
Prerequisites: U4-4 (the place's one count), U1 P2.

**AV3, one admission over the source row (replaces U4-8 and U4-9).** U4-8 shares the search of an owner's
next held record (-400 to -900) and U4-9 heads a source's chain (-800 to -1,500). The shape at zenoh-pico's:
a source's row heads the chain of its held records in sequence order (U4-9's), and the sequenced and the
timestamped arms are one `admit` that inserts into the chain or hands on, and one `drain` that hands on the
chain's head while it is next; `hold_sequenced`, `hold_timestamped`, `flush_sequenced`,
`drain_timestamped`, `Outlet::find`, `Outlet::hand_on` and `State::admit`'s two arms go. Ceiling:
-2,300 / -3,700 of advanced lines against U4-8 and U4-9's -1,020 / -2,040 there, so -1,280 / -1,660 more.
Prerequisites: U4-1 (the ring's one writer).

### 4.4 The target

| | best | worst |
|---|---:|---:|
| after every designed step (closure 2) | 27,079 | 32,617 |
| AV1 | -2,300 | -1,500 |
| AV2 | -1,600 | -1,100 |
| AV3, beyond U4-8 and U4-9 | -1,660 | -1,280 |
| **advanced, after** | **21,519** | **28,737** |
| against the budget 29,203 | -7,684 | -466 |

## 5. Steps, in order

Each step is one commit, deletes the bodies it replaces in the same commit, keeps every existing test and
adds its own. "Red if" names the change of the step's code that turns the test red.

| step | change | prerequisites | job, est. B (ledger terms) | tests |
|---|---|---|---:|---|
| **AV1** | the time range's `parse`, `bound`, `duration` and `resolve` each one body | none | advanced -1,500 / -2,300 | `pico_time_range::tests`: `a_range_is_read_as_zenoh_pico_reads_it`, `text_after_the_number_is_left_unread`, `membership_is_read_in_ntp64_words_at_the_querys_moment` unchanged; new `each_bound_of_a_range_reads_its_own_text` (red if `bound` reads the other side's text, or the `;` form's span is read as a bound); new `a_resolved_end_moves_by_its_own_offset` (red if `resolve` drops the fraction or moves a negative offset forward); `advanced_cache::tests`' pico-reader test unchanged |
| DR1 | the get family | U1 P1, U6-1 | doors -2,650 / -3,000 | a row of each source issues with its own facts (red if a querier row reads the session's options); a refused get consumes the closure once and takes the moved payload and attachment (red if a refusal leaves a moved part); null options read as the defaults; `get_roundtrip.rs`, `a_get_is_answered_and_ends_with_its_final` unchanged |
| DR2 | the reply and the held query | U6-2, U6-3, U2 A1 | doors -3,700 / -4,200 | one reply body answers each kind with its own message (red if `_del` sends a put); a kept query's final leaves after its last count (red if a clone's drop sends it); a reply's call reads the row's fields (red if a field is read at another kind's offset); `queryable_roundtrip.rs`, `reply_options_roundtrip.rs` unchanged |
| DR3 | the filtered entities | U2 D1, doors-g P1b and P1c, U1 K1 | doors -1,050 / -1,400 twin, -1,300 / -1,500 client | the publisher, querier and matching rows each declare with their own filter plane (red if a querier's filter is the publisher's); a publisher's filter retracts with its row (red if the filter outlives its undeclare); `matching_listener_release.rs` unchanged |
| DR4 | the write family | U1 P1, the option-field gate's table form | doors -730 / -1,020 twin, -1,030 / -1,270 client | put and delete from the session and from a publisher, each with each option set and absent (red if a publisher's put reads the session's QoS); a refused put takes its moved payload; `pubsub_roundtrip.rs` unchanged |
| DK1 | the key expressions | U1 P1 | doors -1,300 / -1,780 twin, -2,920 / -3,400 client | a composed key is held once and its view is the arena's bytes (red if the owned block keeps a text); a clone is a hold dropped once; a full arena refuses with its code and writes the null key; the pure-function oracle's key rows unchanged |
| DS1 | the kept sample | U2 A1 | client doors -700 / -840, twin 0 / -50 | a kept sample's payload shares the block and counts it (red if the payload is copied or not counted); its fixed fields read as the lent sample's; a sample kept past its session reads the same |
| SW1 | the hello doors as rows | edge S2, U2 R1 | scouting -100 / -300 | each hello row reads its field from the row (red if a row reads another's offset); a clone outlives the scouted hello; the hello closure's drop runs once |
| SW2 | the scout door and the lookup over one delivery | edge S1, S3; TD4 D1 | scouting -2,500 / -2,800 | the delivery hands newest first (red if oldest first); the open's lookup and `z_scout` read one table; `two_threads_that_scout_at_once_both_complete` and `the_static_table_is_waited_for_and_refused_only_to_its_own_thread` unchanged |
| LK1 | the open from its plan | U3 TL1b (U1 K4e), U1 R1 | links -1,950 / -2,150 twin, -1,650 / -1,850 client | a plan of each carriage opens into its row (red if a datagram plan connects); a resolve that answers nothing refuses the open with no socket left; the dial tests of `ip_stack` unchanged |
| LK2 | the send | U1 K4c, U3 TL1c, transport-l2 TR1 | links -2,550 / -2,750 twin, -900 / -1,100 client | a stream's short write keeps the owed tail and sends it first (red if the tail is dropped or sent after the next batch); a datagram's send is whole or refused; the send's instruction count read before and after |
| LK3 | the stream carriage's read | U1 S1 | links -750 / -1,350 twin, -900 / -1,000 client, beyond U1 S1 | a batch split across two reads is handed once whole (red if handed at the first read); two batches in one read are handed in order; a length past the buffer closes the link |
| AV2 | a miss listener a row of the place | U4-4, U1 P2 | advanced -1,100 / -1,600 | two listeners on one subscriber each fire once for a miss (red if one fires twice); a listener undeclared from its own callback fires no more; a full table refuses with `_Z_ERR_SYSTEM_OUT_OF_MEMORY` and drops the closure |
| AV3 | one admission over the source row | U4-1 | advanced -1,280 / -1,660 beyond U4-8 and U4-9 | U4-8's and U4-9's tests; two sources interleaved hand per source in order (red if a chain is walked past another source's record); a timestamped and a sequenced source on one subscriber each hand by their own order |

The "est." column is, for a step that replaces another, the reduction from the replaced step's worst
(closure 2's pricing of the same bodies) to this note's ceiling, in ledger terms; the replaced step is no
longer counted. For a step that replaces none it is the reduction from today. The family targets of 1.3 also
hold U2's R1, D1, A1, X1 and S1 and U6's core halves, so the steps' figures do not add up to a family.

## 6. Summary

| job | case | wz B | zenoh-pico B | budget B | target B, low / high (ledger terms) | steps | prerequisite | worst-case margin |
|---|---|---:|---:|---:|---:|---|---|---:|
| doors | twin | 53,586 | 26,222 | 26,080 | 20,374 / 25,415 | DR1, DR2, DR3, DR4, DK1, DS1; U2 R1, D1, A1, X1, S1; U6; U4; edge D-P | U1 P1, K1; U6-1, U6-2, U6-3; U2 D1, A1; doors-g P1b, P1c | -665 |
| doors | client | 26,341 | 18,508 | 18,344 | 14,650 / 17,451 | the same, priced in 1.3; DS1 | as the twin's | -893 |
| scouting | twin | 8,983 | 3,197 | 3,180 | 2,042 / 2,897 | SW1, SW2; edge S1, S2, S3, T4; H1 | edge S1 to S3, T2, T4; TD4 D1; SCE ADR 0168 stage 1 | -283 |
| links | twin | 16,573 | 6,712 | 6,676 | 5,258 / 6,658 | LK1, LK2, LK3; U3 TL1; U5-4 | U3 TL1b to TL1d (U1 K4e); U1 K4c, R1, S1; transport-l2 TR1 | -18 |
| links | client | 8,813 | 6,559 | 6,501 | 3,868 / 4,784 | LK1, LK2, LK3 | as the twin's | -1,717 |
| advanced | twin | 38,504 | 29,361 | 29,203 | 21,519 / 28,737 | AV1, AV2, AV3; U4-1 to U4-7, U4-10, U4-11 | AV1 none; U4-1, U4-4, U1 P2 | -466 |

Every worst-case margin is a ceiling the steps meet, not a reading: the scouting, links and doors margins
hold only if each step lands at or under its ceiling's high end, and section 0's ratio of body-list to
ledger bytes holds after the step. A step whose reading on the main session's explain report at its SHA
is above its ceiling's high end is paid inside the step before the next lands.

## 7. What this note does not claim

- Nothing here was built or measured by this note. The readings are the explain reports of `6e0274026f`;
  every target is an estimate from the bodies named, each to be read on the main session's report.
- zenoh-pico's per-family doors figures are edge-parity 2.2's classifier by name moved by E0, within about
  300 B a family; only the doors job's total is the ledger's.
- AV1's range assumes the inlined copies are most of `answer_cache`'s 3,422 B of time-range lines; the
  explain names the owner of a line, not which call site it came from. Its reading is the first thing the
  main session takes from this note.
- LK2 changes the send's form. It is kept only if the send's instruction count a message does not rise, and
  this note does not know that it will not. Nor does it know the session side's size once the lend leaves
  the twin: the links' 4,555 B of send bodies are read, the session's change is not.
- The client's doors margin depends on DS1's reading of `element_copy_into`: its 1,063 B are the sample's
  keep in the client's image (one keeper linked) and 130 B in the twin's, and the step's figure is read on
  each.

## 8. The steps read again on `f84427586e` (lane sz-edge, 2026-12-10)

### 8.1 Reading

Sections 1 to 6 were written on `6e0274026f`; ten days of other lanes have landed since, some of them
on the bodies these steps delete. This section re-reads every step this lane holds on the explain
reports of `f84427586e` (2026-12-09, `pico-api-coop-nostd` and `pico-client-coop-nostd`, zenoh-pico
`6a881c21dad1`), states what of each step is already in the code, the structural cause of what is
left, and the stages that take it, each one commit with its red test first. Figures are whole bodies
summed over every area the line tables split them into, unless "lines" names an owner; nothing here
was built or measured by this section. Where a figure below and an earlier section disagree, this
section is the step's.

The cells: the doors area is one family (`doors`) of the register; the advanced subscriber's bodies
sit in the doors area of the twin (`wz_ext_pubsub::advanced_cache::ring` 8,241, `::state` 7,573,
`::host` 6,987 lines), so AV2 and AV3 reach the `doors` family as well as `advanced`.

| cell | wz | zenoh-pico | gap |
|---|---:|---:|---:|
| twin, doors | 122,248 | 74,440 | +47,808 |
| client, doors | 32,831 | 19,034 | +13,797 |
| twin, sessions, advanced | 7,417 | 942 | +6,475 |
| twin, driver, links | 10,311 | 6,409 | +3,902 |
| twin, driver + sessions, scouting | 7,000 | 2,601 | +4,399 |

### 8.2 Order and the lanes beside

The lane runs the steps in this order: SW1, DS1, DR4, DR3, DK1, DR2, DR1, AV2, AV3, SW2, LK1. The
first five read and write door bodies alone (`wz-capi-pico`), the next two the get's and the reply's
door halves, the advanced pair `wz-ext-pubsub` and the listener table of `wz-session-core`, and the
last two the scouting window and the dial of `wz-runtime-coop`. Overlaps, told to the lanes before
their files are edited:

- DR3 declares through the engine's write filter, which L3 E1's rest makes a kind of the one relation
  (sessionsback, `sessions-remainder.md` 4c): the door's one filtered-entity body calls whatever the
  engine's declaration is when DR3 lands, and edits none of `session_tables.rs` or `engine.rs`.
- DK1 keeps the door's owned key as the arena's hold; rem-P4 (sessionsback) makes the session core's
  table of declared keys one table with one resolve body. DK1 reads that table through the core's
  key hold and edits none of its bodies.
- SW2 follows B1b2 (`b1-read-turn.md` 8, branch `sizestruct-b1b2-code`): B1b2 makes the window one
  stepped driver for `z_scout` and the lookup; SW2 makes the delivery of its table one body over it.
- LK1 edits the dial (`wz-runtime-coop/src/dial.rs`, `ip_stack.rs`), which rem-P5's open
  (`lend_session`, `assemble`) does not; the open's other lanes are told before it starts.

### 8.3 SW1, the hello doors as rows

Already in the code: the hello closure's doors are rows of `impl_closure_doors!`
(`z_closure_hello_drop` and `_take` are one call each); a delivered hello is lent from the window's
table (`lend_hello` over `lend_locators`, one body for every delivery); a kept hello is one object in
the pool of kept hellos (`KeptHello`). Left: `z_hello_clone` (524 B) writes its own copy body
(`keep` and `KeptHello::write_at` inlined, with its own null, refusal and handle write), where
every other door that keeps a loaned element goes through `abi::element_copy_into` over its type's
facts; `z_hello_take_from_loaned` and `z_hello_locators` read the hello again each.

Stages: (a) red: `a_hello_cloned_and_taken_from_its_loan_reads_alike` (a clone and a take of one
loaned hello read the same zid, role and locators, and a refused clone leaves `dst` null; red if the
take reads another hello's locators or a refused clone writes a handle); (b) `z_hello_clone` and
`z_hello_take_from_loaned` rows of `element_copy_into` over the hello's facts and `keep`, the hand
written null and handle writes deleted. Estimate -100 / -250 (twin, peer).

Measured (89e2803e5d against 66025eb6bf): pico-api-coop-nostd -14, pico-default -14,
pico-client-coop-nostd 0. The copy body left the door, but as one out-of-line body of its own
(`keep_hello`, 497 B) against the door's 507: the door's own copy was already the only copy, so
routing it through the shared row saves the door's null and handle writes alone.

### 8.4 DS1, the kept sample

Already in the code: a kept sample is one object (`KeptSample`: its marshal over its parts) whose
bytes are copied into one block (`SampleParts::write_kept`, one body for the kept sample and the
kept reply), and every keeper goes through `element_copy_into`. Left, read in the client (one
keeper linked): `element_copy_into` is 1,121 B, of which 685 B are lines of `pubsub` and 263 of
`bytes`: the keep, the copy of every part including the payload, and the marshal's views bound one by
one. zenoh-pico's `_z_sample_copy` counts the payload (`_z_bytes_copy`, an arc of each slice) and
copies the rest. The structural cause is that a kept sample copies its payload: a sample the receive
lends from a counted cell (`SampleRef::payload_cell`, `byte_cells::PayloadCell`) can be kept by
a count of the cell, as the payload of a sample a program moves already is (`ByteBuf::lent_in`).

Stages: (a) red: `a_kept_sample_shares_its_counted_payload` (a sample lent over a counted cell, kept,
holds the cell's count and reads the same bytes at the same address; red if the payload is copied or
not counted) and `a_kept_sample_outlives_its_session` unchanged; (b) the keep: the payload a share of
its cell where it has one, copied where it has none; the key, the attachment, the schema and the
timestamp's id copied into the one block as now; the marshal's views written once at the keep
(`bind_views`, one call). Estimate client -400 / -700, twin 0 / -50.

### 8.5 DR4, the write family

Already in the code: the options are read by one table body (`SendParts::of` over `SendFacts`,
`fold`), the put and the delete are one body per source (`session_write`, `publisher_write`), and
`PutCarried` and `PublisherQos::apply` as section 1.4 named them are gone. Left: the two sources are
two bodies, each reading the payload, folding the options, admitting the door's statements and the
retry, judging the sample (`config-e2e`) and calling the core: twin `session_write` 491,
`publisher_write` 354, client 532 and 727.

Stages: (a) red: `a_put_and_a_delete_read_their_source_once` (each of put and delete, from a session
and from a publisher, with its options set and absent, reaches the core with its own key and QoS; red
if a publisher's put reads the session's QoS or a session's put the publisher's key); (b) one
`#[inline(never)]` body `write_family(source, payload, write, links, retry, stated)` over a
`WriteSource` (a session and its key, or a publisher), the four doors and the `zext_` forms rows of
it; `session_write` and `publisher_write` deleted. Estimate twin -300 / -500, client -350 / -600.

### 8.6 DR3, the filtered entities

Already in the code: the write filter is declared by one body (`write_filter::declare_filtered`),
the matching listener by `matching::declare_on_filter`. Left: three declarations of a filtered
entity, each in line in its own body: the publisher (`PlainPublisher::declare_on` 1,131 twin,
inlined into `z_declare_publisher` in the client, 1,740), the querier (`declare_querier_into` 596),
each calling `declare_filtered` (620) for its filter; zenoh-pico makes the filter beside the
declaration from the same key (`_z_write_filter_create`).

Stages: (a) red: `each_filtered_entity_declares_with_its_own_filter_plane` (a publisher and a querier
on one key each declare a filter of their own plane and retract it with their row; red if a querier's
filter is the publisher's or a filter outlives its undeclare); (b) one body over `FilteredFacts` (the
entity's kind, its options' table, its handle's place) for the publisher and the querier, the filter
made in it; `declare_on`'s and `declare_querier_into`'s bodies deleted. After L3 E1's rest the
engine's call is the relation's insert; this step does not wait on it. Estimate twin -700 / -1,100,
client -400 / -700.

What the landed step leaves: `declare_querier_into`, 366 B in the api image and 311 in `pdef`'s.
It goes with the declaration's one step in the core (S2-3), as `edge-DR3b`.

### 8.7 DK1, the key expressions (withdrawn)

Already in the code: the view constructors are one body over `how` flags (`key_from`), the relations
one (`key_pair`), concat and join one (`key_compose`), and an owned key is six words, no box
(`DeclaredKeyexpr`).

Read again before the first stage, the premises of the plan do not hold:

- A clone does not copy the text. `kept_with` shares the key's block in the session's key arena
  (`KeyAsk::Share`) for a key of a session; only a key of no session copies its text, which has
  no arena to share.
- An owned key holding its text and, when declared, the declaration beside it is the shape of
  zenoh-pico's own key (`_z_declared_keyexpr_t { _declaration, _inner }`). One hold for both
  would give the text a second form to read, more code, not less.
- A composed key written once into its hold needs the session core's key arena to hand out a block
  to write into, which is the session lane's arena work; what it saves is one copy of the text
  and a stack buffer of the longest key, not a body.

The door's key bodies in the twin (explain of the size base): `key_from` 638 B,
`z_declare_keyexpr` 632, `store_canonized` 599, `kept_with` 547, `judge_canon` 403,
`extended_from` 374, `key_compose` 330, `wire_key_on` 262. The large key bodies are not the
door's: the session core's canonizer walk (`CanonWalk::next` 2,630 B against zenoh-pico's
`_z_keyexpr_canonize` 872) and its matching walks (`keyexpr_walk` 1,129, `keyexpr_relation_dp`
1,046, `relate` 854, `keyexpr_chunk_intersects` 850). They are a step of the lane that owns
`keyexpr_canon` and `keyexpr_match`, not of this door layer. The step is withdrawn.

### 8.8 DR2, the reply's half

The query's half is D3-4's (`d3-one-call-path.md` 6.2), whose rest is D3-left. This lane holds the
get's half, which no lane holds.

Read again before the first stage: the plan's premise that the lent reply copies is stale. A reply
handed to a get's C closure is already read where its row lies, and a kept reply copies its parts
once through `SampleParts::write_kept`, as a kept sample does. What the lent reply's body
(`hand_reply::{closure#0}` 993 B in the twin of the size base, `marshal_reply` before) holds
beyond the conversion of the row into a sample: a second place for an error's payload (a
`ByteBuf` and its loaned view, written on every call, cloned on every keep, dropped on every
end), and the lent parts wrapped as a kept sample's (`SampleParts::lent`), whose block the lent
call drops though it holds none, and whose marshal is written over them by `write_over` with a
branch on whether they are kept. zenoh-pico's reply holds its sample or its error in one place
(`_z_reply_data_t`), an error being a payload and an encoding as a sample's value is.

Stages: (a) red: `a_reply_lent_reads_its_row_and_a_kept_one_its_copy` (each kind of reply, lent
and kept, read through its accessors; red while an error's payload is held apart from its sample's);
(b) an error's payload rides the reply's sample as its encoding already does
(`z_reply_err_payload` is the sample's payload); a lent reply is a view of its sample in the
caller's frame, made as a subscriber's sample is lent (`SampleMarshal::lent`), and a kept reply
is its marshal with its parts beside it (`KeptReply`, `KeptSample`'s shape); sample parts are
made only kept, so their block is never absent and `write_over` writes every view with no branch.
Estimate twin -150 / -400, client 0 / -20 (`write_over`'s branch alone).

### 8.9 DR1, the get family's residue

Already in the code: section 1.4's shape is built (`get_family` over `GetFacts`, `GetSource`,
`GetFor`; the six doors rows of 34 to 88 B; `get_door`, `get_options` and `asked_on_session`
gone). Left: `get_family` 3,023 B (2,258 lines of `get.rs`), `session_source` 593,
`GetMoved::of` 351, `GetShape::of` 120: the core's request is built by the door field by field
through `QueryOptionsOf`'s setters (`GetMoved::request`), in line in the one body, where zenoh-pico
hands `_z_query` its arguments.

Stages: (a) red: `a_get_hands_the_core_its_shape_as_read` (each field of a get's shape, set and
defaulted, reaches the query the core sends; red if a querier's shape is read for a session's get);
(b) the shape handed to the core as one value its one get body reads (U6-1's inherent get), the
setter chain deleted from the door. Estimate twin -600 / -1,200, client 0.

Built: the value is `QueryAsk` (`wz-session-core/src/query_parts.rs`), all borrowed and with
nothing to drop, which the port's `GetOf::Query` carries. The pico door writes it as one literal
(`GetMoved::ask`) from the shape it read, and the cooperative core copies nothing of it. A
holder that keeps its options past a call keeps `QueryOptions` and lends them as the same value
(`QueryOptionsOf::ask`), so a get has one form in the core whichever door asks it.

### 8.10 AV2, a miss listener a row of the subscriber's place

Today a sample-miss listener is a row of one table the session holds for every advanced subscriber
(`ExtListenerRows`, `wz-session-core/src/ext_listeners.rs`): its rows are named by an owner word
and walked whole to find one owner's; a table of an engine whose entities are bounded only by its
heap (`wz-capi-core`) grows by blocks, and the growth and the blocks' drops are compiled into every
build, the cooperative twin's too, as a run-time switch. The table is reached through the engine
(`SessionApi::ext_listeners`): the host's miss out (`out_miss`), the subscriber's teardown, and
the C ABI's listener doors (`advanced.rs` @ `unsafe fn listener_rows`). Bodies (twin):
`ExtListenerRows::insert` 1,124, the drops of its blocks 895, `each_locked` 292, `retract` 187,
`Stage::miss` 600, the doors about 600. zenoh-pico holds the handlers in its subscriber's state
(`_ze_closure_miss_intmap_t _miss_handlers`, `advanced_subscriber.h`), and a listener holds the
state weakly (`_ze_advanced_subscriber_state_weak_t _statesref`): its undeclare upgrades the weak
count and removes its id under the state's lock, a no-op once the subscriber is gone.

The structure: the listeners are a table of the subscriber's part (`Shared` of
`advanced_subscriber/host.rs`) of `MAX_SAMPLE_MISS_LISTENERS` rows, with no owner word and no
growth. A miss is told by the walk to that table directly. A listener is declared through its
subscriber, whose owner holds the part. A listener's handle names the part as zenoh-pico's names the
state weakly: by the subscription's row, whose generation the engine checks, so its retraction is
walked to the column of that row (`SessionApi::walk_column`, a new `Entry` that lends the
listener table) and is nothing once the row is gone, whose teardown retracted every row of the
table. A listener retracted from inside its own call is marked, and its call lets it go as it
returns: that holds in every build, so the switch that chose between that and zenoh-pico's
deadlock (`ext-listeners-reentrant`, the `advanced-miss-self-retract` capability and policy)
is deleted with the table (coordinator, 2026-12-10).
Deleted: the engine's table and its field (`wz-capi-coop`, `wz-capi-core`),
`SessionApi::ext_listeners`, the owner word, the blocks and the growth, the walk of the whole
table by owner.

Stages: (a) red: `two_listeners_on_one_subscriber_each_fire_once`,
`a_listener_retracted_after_its_subscriber_retracts_nothing`, `a_full_table_refuses_and_drops_the_closure`
and `a_listener_undeclared_from_its_own_callback_fires_no_more` (where the build lets a listener
retract itself); (b) the table in the part and the retraction walked to the column; (c) the engine's
table and the port's method deleted, with `wz-capi-core`'s side in the same commit (agreed with
the tokio exit lane, 2026-12-10). Crates: `wz-session-core`, `wz-capi-port`, `wz-capi-coop`,
`wz-capi-core`, `wz-ext-pubsub`, `wz-capi-pico`. Estimate twin -1,100 / -1,600.

### 8.11 AV3, one admission over the source row

Already in the code: a source's held records are one chain in the ring (`5644c73f5f`), held and
drained by one body over the order (`Outlet::hold`, `Outlet::drain` over `Order`), and the two
flushes are thin calls of that drain. So the premise that each arm has its own flush is stale.

The structural cause is one level up: the row itself has two shapes. `SourceRow` is an enum of
`SourceState` (a `u32` last number) and `TimestampedState` (a whole `TimestampHint` as the last
instant, plus a second form for a build without history). Each shape has its own admission:
`ingest_sequenced` and `deliver_unsequenced`, each with its own `sources.entry` and retention
touch. A third admission is the non-recovery `State::handle`. Every drain is reached through a
dyn closure (`in_order_goes`, `newer_goes`) that reads each held record's timestamp. The
host's get end then carries the kind again (`Finish::Sequenced` / `Finish::Timestamped`), so
`finish_recovery` and `finish_timestamped_recovery` are two bodies.

Why one shape is exact: a sample's place in its source's order is a number in either kind. A
sequence number, or an instant's time: every instant of one timestamped row carries that row's
timestamp id, so the time alone orders them as uhlc's `(time, id)` does. This is upstream's own
shape (`SourceState<T>` in both of its tables).

Stages: (a) guard `two_sources_interleaved_hand_each_in_its_order`, beside the existing
`a_timestamped_and_a_sequenced_source_each_hand_by_their_own_order`. Two sequenced sources with
holes and a timestamped one, interleaved; each get end releases its own source alone. It goes red
if a get end drains another source, or if a timestamped key is read in the sequenced order. (b)
one `SourceState` with `last_delivered: Option<u64>` in the source's order, `SourceRow` and
`TimestampedState` deleted. One fork (`ordered_by`) gives the source key and its key. One
admission (`State::admit`) works over it in the recovery build and `State::handle` without
recovery, both deciding through one `goes`. `Outlet::hold_back`, `drain` and `spill` take the
source and its row, with no closure and no per-record timestamp read. One `finish_recovery`
serves both kinds, and the host's `Finish` is `History | Source`. Estimate twin -1,280 / -1,660.

### 8.12 SW2, the scout's delivery over the stepped window

After B1b2 the window is one stepped driver, and `z_scout` is 2,138 B. Read by its inline frames
and its callees, four things are still said twice:

- A decimal integer is read by core's reader of each width: `config_number` 436 for the scout's two
  numbers, `open_timeout` 564 for the open's two, `selector_u32` 429 for a cache's. One reader
  (`wz_session_core::integer_text`) reads every width over the digits an address is read by.
- A host's interfaces reach the window through `&mut dyn Iterator`, whose table links `next`,
  `nth`, `size_hint` and `advance_by` of each adapter (1,294). The walk hands each address to a
  call instead (`walk_multicast_interface_addresses`, `ScoutMembers::open_asker`).
- A recorded Hello's locators are read into views of text and then into pico's views: `read_each`
  hands each to its reader, a delivery or the lookup's rows.
- `Scouting::begin` and the window it opens are inlined in the lookup's walk and in `z_scout`.

Tests: `a_scout_hands_its_hellos_newest_first` over the one `deliver(table, closure)`, and
`an_integer_is_read_as_cores_reader_reads_it`; `two_threads_that_scout_at_once_both_complete`
unchanged. The table the lookup reads stays its own record of one Hello (`FirstHello`), which holds
a Hello a table's arena would not. Estimate twin -600 / -1,200.

### 8.13 LK1, the open from its plan (withdrawn)

Already in the code: a dial is one plan of the endpoint (`dial::LinkPlan`), walked by `dial_step`.
Left: `IpLinks::begin_initiator_for` 2,102 twin / 2,461 client (lines of `ip_stack` 1,075, of
`udp_link` 488, of the posix stream 293), `dial::begin` 861, `LinkPlace::stream` 649, `dial_step`
314: the dial passes through three bodies that each choose by the protocol, where zenoh-pico's
`_z_open_link` reads the endpoint once and the scheme's `_z_new_link_*` opens it.

Stages: (a) red: `a_plan_of_each_carriage_opens_into_its_row` (red if a datagram plan connects) and
`a_resolve_that_answers_nothing_refuses_with_no_socket_left`; (b) one body per carriage
`open_in(row, plan)`, `begin_initiator_for`'s choice and `LinkPlace::stream`'s made one. Estimate
twin -1,200 / -2,000, client -1,000 / -1,700.

Read: the choice is one body by now (`IpLinks::made_now`, its buffers claimed at one site), and
what `begin_initiator_for` holds (2,319 in the nostd client) is the socket bound, the stream
connected and the link written into its cell, each once and each with one caller. The fold that was
left, `dial_step` into `dial::begin` with one walk over the plan's target, read +240 nostd and
+273 api: `dial_step` gives 310 back and `begin`, of one caller and one instantiation, grows by 658. The
step is withdrawn; the two tests of (a) are in.

### 8.14 The posix sockets read by line (lane peers-job-w, 2026-12-14)

3.3 gave the posix sockets 1,712 B and no step. That figure counted only the bodies named for the
posix crate, as listed on 2026-12-07. This reading counts every line of `wz_runtime_posix::net`,
`::stream` and `::resolve` wherever it was inlined:
`size_ledger_gate.py --explain --lines 'PosixUdpSocket|PosixTcp|posix::net' pico-api-coop-nostd`
at `9cb130d8cc`. The total is 5,133 B. zenoh-pico's counterparts in the same case are
`tcp_posix.c` 1,562, `udp_posix.c` 1,497, `system/unix/network.c` 444 (`_z_socket_set_blocking`,
`_z_socket_close`, `_z_socket_wait_readable`) and the two `address.c` 509, which come to 4,012.

| part | lines (at `9cb130d8cc`) | wz B | zenoh-pico's part |
|---|---|---:|---|
| the opens: datagram bind, stream connect, listen, accept, flags | `net.rs` 504-600, 880-920; `stream.rs` 92-330, 405-477 | 1,659 | `_z_*_posix_open`, `_listen`, `_accept`, `_z_socket_set_blocking` |
| the waits: the runtime's poll, the writer's wait for room, the wake from another thread | `net.rs` 150-480, 1137-1146; `stream.rs` 539-555 | 1,022 | `_z_socket_wait_readable` |
| the reads and writes | `net.rs` 921-1190; `stream.rs` 486-622 | 750 | `_z_*_posix_read`, `_read_exact`, `_write` |
| the address in two forms: `RawAddr::of` 139, `name_of` 182, `socket_addr_at` 111, `RawAddr::empty` 45, `call_at` 74 | `net.rs` 600-760, 843-879 | 585 | none: the endpoint keeps `getaddrinfo`'s `addrinfo` |
| the resolve | `resolve.rs`; `net.rs` 760-842 | 531 | `_z_*_posix_endpoint_init`, `_clear` |
| the closes | `net.rs` 1205; `stream.rs` 482, 627 | 258 | `_z_*_posix_close`, `_z_socket_close` |
| `errno()`, inlined at each failed call | `net.rs` 449-502 | 251 | `errno` at fewer sites |
| no line, and the rest | | 77 | |

Most of the difference, about 1,100 B, is behaviour that zenoh-pico does not have. A stream here
never blocks a send: `poll_writable` 179 and the writer's wait in `StreamFlow` are a wait for room,
where zenoh-pico blocks in `send`. A session's other threads wake the runtime's poll (`PosixWaits`,
`fd_waker_*`, about 175), where zenoh-pico's read task waits out a timeout. Every connection reads
its two ends from the kernel once it is made (`learn_ends`, `stream.rs` 128-133, inlined into the
connect, the accept and `connected`), because a link's locators name its real port. None of this is
an excess of shape.

One part is shape: the address in two forms, 585 B. The stacks' contract
(`DatagramSocket`, `StreamSocket` of `wz-runtime-coop`) speaks `core::net::SocketAddr`, so the
host stack converts at every call that names an address: `call_at` and `send_to` towards the
kernel, `name_of` and the datagram receive back from it, and `socket_addr_at` for each answer of
the resolve.

**PX1, the host's address kept in the kernel's form (not started).** The posix stack holds and
compares a peer as the `sockaddr` the kernel gave it. A `SocketAddr` is made only where a locator
is written: a link's ends, and the source of a datagram when its link is told apart. This needs an
address type the contract leaves to the stack, so the step is a change of `wz-runtime-coop`'s
socket traits and of every stack that implements them, not of the posix crate alone. Estimate
-300 / -450 B: `RawAddr::of` and the conversion at the receive go, one conversion stays for the
locator. Prerequisites: none. It is registered behind the larger steps of the links job (u3 8.5 J,
the counting step, and LK3b), since it is a contract change for less than a tenth of the job's
excess.

What stays, said plainly: the opens, the reads and writes, the resolve and the closes, 3,198 B,
are at zenoh-pico's: its parts less `network.c` come to 3,568.
