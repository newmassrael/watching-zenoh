# One read of a get's moved values at the door

Status: in progress, 2026-12-19.

Step 1 of replacement ONE-query. The get doors of the pico C ABI (`z_get`, `z_get_with_parameters_substr`, `z_querier_get`,
`z_querier_get_with_parameters_substr`, `z_liveliness_get` and the wz twins) are rows of one
body, `order_get` (`crates/wz-capi-pico/src/get.rs`), which writes the get once where the engine
reads it. That body is the largest of the third axis of `docs/size/steps/one-owner.md` (3.6, the
door a type mapping). This note reads it line by line beside zenoh-pico's same path, names what
of it is a second body of work another body already does, and states the step that deletes it.

All figures are the api image (`pico-api-coop-nostd`) at main 88695c4b12, read from the size
ledger's explain report and its `--lines` reading of the bodies named below (the coordinating
session's run of `scripts/size-explain.sh`, 2026-12-19).

## 1. zenoh-pico's get, line by line

| body | bytes | its lines (bytes) |
|---|---:|---|
| `z_get_with_parameters_substr` (`vendor/zenoh-pico/src/api/api.c` @ `z_result_t z_get_with_parameters_substr(`) | 335 | the call of `_z_query` 78 (line 1808), the options copied or defaulted 54+14+15 (lines 1788-1791), the closure taken 35+11 (lines 1782-1785), the timeout default 14+10 (lines 1793-1794), the QoS packed 8+17 (line 1803), the moved values dropped 10+10+10+17 (lines 1814-1818), the return 27 (line 1820) |
| `z_querier_get_with_parameters_substr` (`vendor/zenoh-pico/src/api/api.c` @ `z_result_t z_querier_get_with_parameters_substr(`) | 615 | the session's weak hold upgraded 100 (`_z_session_weak_upgrade_if_open`, inlined) and checked 19+12+5 (1912-1914), the call of `_z_query` 81 (1933), the options 34+29+14+10 (1890-1898), the querier's encoding aliased or stolen 25+29+19+8+7+4 (lines 1902-1906 and the encoding's inlined helpers), the write filter read 13+13 (1922-1924), the drop on refusal 6+6 (1938-1939), the clean-up 10+10+10+29 (1945-1951) |
| `_z_query` (`vendor/zenoh-pico/src/net/primitives.c` @ `z_result_t _z_query(`) | 1,061 | the pending query registered and filled 15 lines of 8 to 19 (585-608), the message made and sent 89+22+19+13+8 (614-621), the key copied 36+16 (`_z_keyexpr_copy`, inlined), AUTO consolidation resolved 53+14+11 (567-571), `_anyke` 15+19+12 (575-578), the lock 57+40 (`_z_session_mutex_lock_if_open`, inlined), the destination and the peers counted 15+10 (551-553) |

zenoh-pico's door copies the options struct and reads its fields straight into one call of
`_z_query`, which owns everything after; its moved payload and attachment are taken by
`_z_bytes_from_moved`, a field read, and dropped at the end.

## 2. wz's get, line by line

| body | bytes | its lines (bytes) |
|---|---:|---|
| `order_get` | 3,103 | no line, the frame and its spills 233; no line of get.rs 190; the moved values', closure's and token's drops at the end 180+22 (line 1721 of `get.rs` at 88695c4b12); the wire form of the key 102 (1614); the closure adopted 81+28+19+16+11 (1443-1453); the order handed to the engine 73+22+10 (1707-1719); `_anyke` 73+25+24+10+7 (`parameters_has_anyke` and `write_query`); the moved values taken 66+13+13 (1540-1543); the cancellation token and source info 40+8+6+4 (line 1549); the querier's refusal, key and filter 31+23+15+14+12+9 (`QuerierHandle`); the value lent 46+46+16+14+12 (1325-1339); the time selector 17+17+10+3 (1091); the options read 34+18+13 (1515-1527); the write filter's verdict 54+20+14+10 (`Session::write_filter_holds_back`, inlined) |
| `take_moved_bytes` (`crates/wz-capi-pico/src/pubsub.rs`) | 193 | a moved payload read, joined, and a borrow copied (`MovedBytes::kept`, `SentBytes::kept`, `Flat::try_clone` inlined) |
| `stated_by` | 127 | the options' target, consolidation, timeout, acceptance, QoS and destination written into the query |
| `z_get` / `z_get_with_parameters_substr` | 126 / 79 | each a row of `order_get` of its own |
| `z_querier_get` / `z_querier_get_with_parameters_substr` | 101 / 64 | the same, through a querier |
| `in_canon_form` (`wz-capi-port`) | 381 | a key asked in its canon form, written on a cold frame |
| `issue_order` (`wz-capi-coop`) | 7,407 | of which `ask_legs` 6,574: the engine's half, carried by the drive lane, not by this note |

The door's own bytes against zenoh-pico's: 3,793 B (`order_get`, `take_moved_bytes`,
`stated_by` and the four doors) against 950 B (the two doors). Most of the over is lines wz has
and zenoh-pico has not: the canon form of a key, the link set and the node a get is addressed to,
the told end of a get, a querier's filter read off its row. They are judged by their own rows of
the register. The step below takes the lines that are a second body of work.

## 3. What is a second body

1. **The moved value, kept.** `order_get` took a moved payload and attachment through
   `take_moved_bytes`, which copied a borrow (a payload the program moved out of a delivered
   sample) into a block of the get's own (`MovedBytes::kept`, `SentBytes::kept`). Nothing of a
   get is read past the call: the query the engine reads (`QueryAsk`) borrows the frame of
   `order_get`, and every engine that keeps a query copies what it keeps
   (`QueryAsk::to_owned_options`). The put already reads a moved value for the call alone, where
   it lies (`MovedBytes::joined_for_send`, `crates/wz-capi-pico/src/pubsub.rs`): one body, the
   get's copy a second. zenoh-pico's get reads the moved value as a field
   (`_z_bytes_from_moved`) and copies nothing either.
2. **The doors of a NUL-terminated parameter string.** `z_get` and `z_querier_get` each built the
   get's `GetFrom` and called `order_get` of their own, beside their substring twins. zenoh-pico's
   `z_get` is the `strlen` delegation to `z_get_with_parameters_substr`
   (`vendor/zenoh-pico/src/api/api.c` @ `z_result_t z_get(`), and its querier's get the same.

What is not a second body, read and left: the querier's write filter is read once, at the door
(`QuerierHandle::asked`), as zenoh-pico reads `_z_write_filter_active` once; the engine reads
the filter's row for its links and plane, not its verdict. `state_defaults` and the options'
`*_default` doors write the same values into two different places (the query and the C
struct), each the one write of its place.

## 4. The step and its target

ONE-query-door-1 (register row `deploy/size-steps/register/ONE-query-door-1.toml`): the get takes
a moved payload and attachment as the put does, `read_moved_bytes` then `joined_for_send`, in its
one out-of-line take (`take_moved_bytes`, now with no copy), and `z_get` and `z_querier_get`
delegate to their substring doors.

Deleted: `MovedBytes::kept`, `SentBytes::kept`, `Flat::try_clone` (the copy of a borrow, inlined
into `take_moved_bytes`); the bodies of `z_get` and `z_querier_get` as rows of `order_get` of
their own. The take stays one body out of line: written at its two calls in `order_get` it grew
that body by 153 B (api) and 247 B (ship) against the 193 B of the take it deleted, measured
at 6f2c8b2980.

Target, api: of `take_moved_bytes`'s 193 B the copy of a borrow and its drop, the drops of a
moved value now the put's one out-of-line `Moved::drop`: 50 to 200 B. The NUL doors were
already one body each in the api image (the substring door inlined into each), so their
delegation is 0 B there. The client and the peer cases
link the same door; the nostd, pdef and ship images take the same bodies where they link a get.
RAM: none (no static moves; a get's frame holds a `SentBytes` where it held a `Flat`, the same
words).

## 5. What follows, and what this note does not touch

The kept forms of a query and of a sample are the next steps of the door: `keep_query` (1,127)
and `z_owned_query_t::keep_copy` against zenoh-pico's `z_query_take_from_loaned` (298) and
`_z_query_rc` clone; `SampleParts::write_kept` (1,152) and `lend_runs` (1,462) against
`_z_sample_copy` (306) and `_z_sample_copy_data` (285); `send_reply` (1,459 + 565) against
`z_query_reply` (212), `_z_query_reply_sample` (205) and `_z_send_reply` (440). Each is read
line by line in its own step before it is written.

Not touched here, listed for the table only: `send_on_advanced` (1,712) and `walk_machine`
(2,152), the advanced publisher's and subscriber's; `write_family`, `SendParts::fold` and
`SendParts::of`, the put's, which the key lane replaces; `issue_order` and `ask_legs`, the
drive lane's.
