# The get's order: one record written where it is read (replacement get-order)

Kind: a structural replacement, `get-order` (`GO`), of the get doors' reading and the core's
issue glue in the api image (`pico-api-coop-nostd`). `QP-1` (`query-path.md`) made every get door
one body and gave the core one issue of an order, and measured that the reading was moved, not
deleted: on api `QP-1` with `GI-1` read +340 against the base without them (the size receipt
`bcafa0db6526-f29f6820dd27-api`), the door's side -293 and the engine's +752. This replacement
deletes the records the reading is carried in. Its rows are `GO-1` to `GO-3` of
`deploy/size-steps/register/`.

Every wz figure is a line of the explain of `45543c07c9` (main after `QP-1`, `GI-1` and `GI-4`,
2026-12-18) on api, each byte by the file and line its owner is read from, cited at that commit.
zenoh-pico's are the explain of the same build (zenoh-pico `6a881c21dad1`) and
`query-path.md` section 1. The client and the peer link none of the get doors; ship is not read.

## 1. The cell

| | wz, api | zenoh-pico, api |
|---|---:|---:|
| the door's body | `order_get` 3,456 | `z_get_with_parameters_substr` 335, `z_querier_get_with_parameters_substr` 624 |
| the options' reader | `GetMoved::of` 541, with `GetShape::of` inlined | inlined in each door |
| the options' tables | `GET_MOVED` 104, `QUERIER_GET_MOVED` 24, `LIVELINESS_GET_MOVED` 24, `GET_SHAPE`, `QUERIER_SHAPE` | none |
| the door shells | `z_get` 126 and six more of 20 to 30 | `z_get` 69, `z_querier_get` 67 |
| the core's issue before the legs | `Session::issue_get` 483, its closure 222, `Session::issue_on` 320 | `_z_query`'s lines 545 to 578, 268 |
| the key's canon form | `in_canon_form` 171 (shared with the put) | none (zenoh-pico sends the key as given) |

## 2. `order_get` by what each line asks

| what | bytes | lines |
|---|---:|---|
| records built and moved | 1,063 | `request = query` 211 (`get.rs:1657`), `GetOrder` 191 (`:1670`), the drop of `GetMoved` and `Asked` at the end 126 (`:1527`), `Asked` 82 (`:1728`), `Through` 80 (`querier.rs:666`), the `Result`s of `session_asked` and `through` 148 (`:1590`, `:1593`), `WireKey`'s default 72 (`capi-port/src/lib.rs:1799`), the rest of the `GetFrom` match |
| the frame | 598 | no line: the body's frame and spills, sized by the records above |
| the options into the request's parts | 683 | encoding 145 (`:1160`, `:1161`), the lent bytes 59 (`:1167`), source info 34, target, timeout, consolidation, `_time`, `_anyke`, the QoS |
| the session, the key and the engine's hold | 561 | `open_session_handle`, `outbound_keyexpr`, `declared_form`, `wire_key_of`, the engine's hold and its let go |
| the closure, the token and the issue's call | 363 | `adopt`, `reply_callback`, `TokenRef::shared`, `issue_get`'s call and its refusal |
| the querier | 171 | `through`'s session read and its write filter |

zenoh-pico's door reads each field of its own options struct into a local and calls `_z_query`
once with the locals as arguments (`vendor/zenoh-pico/src/api/api.c` @ `z_result_t z_get_with_parameters_substr(`):
no record, no table, no copy of a record. Its 335 B are the options' reads, the session's upgrade
and the call.

## 3. The cause

The reading is done once (`QP-1`'s gain), but through five records, each written from the one
before and moved: the options into `GetMoved` through a table of offsets (`GetFacts`,
`ShapeFacts`), the source into `Asked` or `Through`, the parts into a `QueryAsk`, that
`QueryAsk` into `request` so it outlives its branch, and all of them into `GetOrder`. The table
of offsets was chosen so that no door holds a copy of the reader; it costs a load, a test and an
add per field and a reader out of line, where a typed read of a field is one load in the arm that
knows the struct. In the core, `issue_get`, its closure and `issue_on` hand the order on through
`GetAsk` to `get_on`, which writes it into `GetAsked`: three bodies and two more records between the
order and the legs.

## 4. The structure

**One record, written where it is read.** `order_get` opens with the order and its query on its
own frame (`GetOrder` and `QueryAsk` at their plain values) and each step writes its fields there
once: the arm of `GetFrom` that knows the options struct reads each field typed and writes it into
the query's slots (payload, encoding, attachment, source info, token, target, consolidation,
timeout, accept, QoS, destination); the session's arm writes the key, its form and its wire form
into the order; the querier's arm writes its key, its wire form, its owner, its filter and its
links into the order and its kept slots into the query. Nothing is returned by value through a
`Result` but the refusal's code, and nothing is copied after it is written. The querier keeps the
slots it fixes in the form the query holds them (the target, the consolidation, the timeout and
the QoS of `QueryParts`, the destination and the accept), written once at its declaration, so its
get writes them with one copy.

The core's issue is one body: `issue_get` reads the session's life, writes the key's canon form on
its cold frame where the door asked one (`in_canon_form`), reads the querier's filter, and calls
the legs' walk with the order's fields; `issue_on` and `get_on` go into it, and `GetAsked` is
written from the order where the walk begins.

What goes, whole:

| step | bodies deleted |
|---|---|
| `GO-1` | `GetMoved` (`none`, `of`, `adopt`, `ask`), `GetShape` (`defaults`, `of`), `ShapeFacts`, `GET_SHAPE`, `QUERIER_SHAPE`, `GetFacts`, `GET_MOVED`, `QUERIER_GET_MOVED`, `LIVELINESS_GET_MOVED`, `PicoQueryQos` as a record, `Asked`, `session_asked` as a record's writer, `ask_order`, `querier::Through`, `querier::through` as a record's writer, the `request` copy |
| `GO-2` | `Session::issue_on`, `issue_get`'s closure as a second record of the token and the callback, `Session::get_on` as a body of its own |
| `GO-3` | `wz_capi_port::GetAsk` and `SessionApi::get`'s forwarding: every ABI's get door (`wz-capi-c`'s `get.rs` and `liveliness.rs`, `wz-zenoh`'s query glue) writes `GetOrder` |

## 5. Targets per case

| case | now | target | zenoh-pico | how it is read |
|---|---:|---:|---:|---|
| api, the doors (`order_get`, the reader, the tables, the shells) | about 4,450 | 1,095, plus only the lines of the table below | 1,095 | the explain's line table of each step |
| api, the core's issue glue (`issue_get`, its closure, `issue_on`) | 1,025 | 268, plus only the lines of the table below | 268 | as above |
| pdef | read at `GO-1` | the api figures' share | | the size verdict |
| nostd, client, peer | 0 | 0 | | not linked |
| RAM | | not grown: the querier's kept slots are no larger than `GetShape` | | the querier's row |

The replacement is finished at zenoh-pico's figures. A byte above them is allowed only for work wz
does beyond zenoh-pico, each named in this table with its lines and its bytes in the explain of
the step that leaves it; a line not in it is a debt of this replacement. Section 6's estimates are
the steps' own and are not targets.

| work beyond zenoh-pico | where | bytes |
|---|---|---:|
| the liveliness snapshot asked through the same door (zenoh-pico's `z_liveliness_get` is a door of its own, not in its 1,095) | the liveliness arm of `order_get` | read at `GO-1` |
| the cancellation token and the told end of a get (`get_end.rs`) | the token's take and the end's callback | read at `GO-1` |
| the key's gate and its canon form in a dialect | `declared_form`, `in_canon_form` (171, shared with the put) | read at `GO-1`, `GO-2` |
| the set of links a get is asked on, and the session's refusal of a set | `EntityLinks`, `refuses_links` | read at `GO-1`, `GO-2` |
| the querier's write filter's scope over the links | `order.filter` in the issue | read at `GO-2` |

## 6. Steps

Each step deletes its old path whole in the commit that writes the new one and keeps every test
green; it lands when ready and is measured on the four images against its merge-base. The
replacement is judged when `GO-3` lands: the doors and the issue glue at or under section 5, no old
body beside its new one, RAM not grown.

`GO-1` as written (`go1-1218`): each arm of `order_get` reads its options struct typed
(`moved_at`, five pointers it hands on in registers, and for a get of the session
`query_stated!`), and the moved values are taken once, as locals of the door's frame, where the
query lends them. What the options state of the query is read into `QueryStated` (target,
named consolidation, timeout, any-key flag, packed QoS, destination) by one out-of-line reader,
`QueryStated::of`, shared by a get of the session and a querier's declaration; the querier's
block keeps that, where it kept `GetShape` (12 bytes on a 64-bit host where `GetShape` was 32). The query and the
order are written once on `order_get`'s frame (`write_query`, `lend_value`, both inline), and
the querier's handle is read in place (`querier_of`, `QuerierHandle::asked`, `wire`): no record
is returned through a `Result`.

`GO-3` as written (`go3-1218`): `SessionApi` asks every get by one provided method,
`issue_get(&GetOrder, token, callback)`, and every ABI writes the order: `wz-capi-c`'s get and
liveliness doors, `wz-zenoh`'s query glue and liveliness, `wz-ext-pubsub`'s gap and group gets.
`GetOrder::plain` writes an order of no canon, set or filter, and `GetOrder::in_form` the same
order on its key's canon form, which `in_canon_form` (now the port's) writes on the stack. The
cooperative engine reads it in one body, `Session::issue_order`, the shm get among its callers
(which now passes the life checks and an unlinked write as the plain get does); the tokio engine
and the router node read the order's form, set and filter as the cooperative one does. Deleted:
`GetAsk`; `SessionApi::get`, `get_through_filter`, `get_on_link_set`; the cooperative
`Session::get`, `get_on`, its inherent `get_through_filter` and `get_on_link_set` and their
forwarders; `SharedSession`'s `get`, `get_through_filter`, `get_on_link_set` and
`get_reaching`; `RouterState::get`.

| step | structure | estimate, api | held by |
|---|---|---:|---|
| `GO-1` | the door writes one order in place, each options struct read typed in its arm | 1,800 to 2,300 | `get.rs` (`a_get_from_a_querier_and_from_a_session_adopt_alike`, `a_get_adopts_its_closure_before_a_refusal_for_room`), `querier.rs`, `liveliness.rs`, the NULL options tests, the pico it tests of the get doors |
| `GO-2` | one issue body in the core | 500 to 700 | `tests/get.rs`, `local_query.rs`, the querier filter tests |
| `GO-3` | every ABI's get door writes `GetOrder` | 0 on api, read on the zenoh-c images | `wz-capi-c`'s get tests, `wz-zenoh`'s query tests |
