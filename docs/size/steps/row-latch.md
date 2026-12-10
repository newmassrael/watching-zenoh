# A row's calls counted on one latch the row keeps, its kind a value (rem-U2)

Status: design, 2026-12-10. Step **rem-U2** of the register (`deploy/size_register.toml`), owner
sessionsback, after rem-U1 (`docs/design/sessions-remainder.md` 5). Families `declare` and
`inbound`: an entity's undeclaration, and every call begun and ended on an entity's row.

## 1. The reading, on the machine code

rem-U1 read a listener's row once as it is undeclared: client -359, `pico-default` -50, api twin
+38 (`scripts/size-verdict.sh --base 2077422432 --head f84427586e`). The api twin's
`SessionTables::undeclare_row` at `e72396c172` (2,580 B, disassembled by its address range)
shows why it did not shrink. After the row's slot is found (`find_row`), the body jumps on the
row's `Listener` variant (a jump table of five arms). Each arm:

- retires the row on its own kind's latch: a `lock cmpxchg` loop on the latch word, at a
  different offset of the row for each kind (`0xa8`, `0x60`, `0x9c`, `0x88`), since each kind's
  callback (`LatchedRow` in `wz-capi-coop`) keeps its latch among fields of its own;
- writes the kind's facts (its kind and table bytes);
- carries a copy of what follows the switch (the key expressions' lend, seven loads and stores),
  which the compiler moved into each arm once the rest of the undeclaration was in the same body.

The arms come to about 540 B of the body. Before rem-U1 the same five-arm switch stood in
`undeclare_retracted` (its four `cmpxchg` loops) and a second switch in `undeclare_row` read the
kind for the table and quota; rem-U1 merged the reads, and the merged switch took the copies.

The switch is not the undeclaration's alone. Every call begun and ended on an entity's row
(`RowCallback::begin`, `end`, `join`, `running` of `Listener`, `row_callback.rs`) matches the
kind to find the latch in the same way, in each hand-out of a sample, a query and a token.

## 2. The structure

What a row's calls are counted on is the row's, not its kind's: every kind counts its calls the
same way, on the latch its engine's thread form names (`ThreadForm::Latch`). So:

1. **The latch is the row's.** A row of the one table of entities and a pending get's row keep
   their callback as `Latched<Cb, Lt>` (`row_callback.rs`): the callback and one latch, of the
   type the build's callbacks name (`RowCallbacks::Latch: RowLatch`). `begin`, `end`, `retire`,
   `join` and `running` are `Latched`'s, one body for every kind and for the gets' rows, and
   read that one word at one offset, with no match on the kind. The kinds' callbacks keep no
   latch: a callback says only whether a call begins on it at all (`RowCallback::CALLED`; the
   session's own token and an aggregate's row call nothing) and what it is told as its row is
   retired or numbered.
2. **A call is the row's place.** `RowCall<Row>` is the address of the `Latched` a call was
   begun on: its end reads the latch there, and what it calls reads the kind's callback there.
   A pin of the one table of entities holds one address a call, with no tag of the kind; the
   delivery reads the kind off the row, which keeps it until the call ends.
3. **The kind is a value of the row.** What the kinds differ by in a row's undeclaration is one
   row of the kinds' facts table (`ListenerKind::facts`, `KindFacts`).

Each form's latch:

| Form | Crate | Its rows' latch (`RowCallbacks::Latch`) | A call reads the row |
|---|---|---|---|
| The engine's records (`CoopRows`: a subscriber's, a liveliness subscriber's, a queryable's, a matching listener's, a get's) | `wz-capi-coop` | `ThreadForm::Latch`, in the row: `CallLatch` where calls run on other threads, `LocalLatch` where they run on one | in place: the rows lie in the session's arena and never move |
| A C closure (`CClosure`), the tables' tests of calls | `wz-session-core` | `CallLatch`, in the row | in place |
| A callback the tables call while held (`()`, `BoxedSink`, `NoSink`; `CoreRows` of `wz-capi-core`, the tests' numbers) | `wz-session-core`, `wz-capi-core`, `wz-session-control` | `NoCalls`, of no bytes: no call begins, and a retired row is let go of at once | no call |
| A shared Rust closure (`ArcCallback`) | `wz-runtime-tokio` | none of the tables': its row's sink is called while held (`NoCalls`), and the closure keeps its own latch in the share, which each call holds, as its table moves its rows | no: the call holds the share |

The shared form is not a row's callback: the heap tables call a row's sink with the tables held,
and the sink begins a call on the closure it shares with the subscriber's handle. Its latch counts
that closure's calls, not a row's, so it stays in the share.

What does not change: a row is let go of by the call that ends last once it is retired, a reader
apart from the tables is told before the row is retired, and an undeclaration that joins waits on
the same latch it waited on.

## 3. Estimate and tests

Estimate: api twin -600 to -1,200 B (the undeclaration's arms, about 540 B, down to one path, and
the match in each begin and end of a hand-out), client -100 to -250 (its rows are of two kinds), and
`pico-default` between them. RAM: none moves; a kind's callback loses its latch and the row gains
one.

Tests:
- A row of each kind retires on the row's latch: a call begun before the retire keeps the row until
  it ends, and the last call's end says so. Red where a kind's retire reads another word.
- An undeclaration while a call of a queryable's row runs hands the row back at that call's end, as
  one of a subscriber's does. Red where only the subscriber's kind is let go by the last call.
- The kinds' facts table answers the retraction's table, the told reader and the named key for each
  kind. Red where a liveliness subscriber's retraction names its key.
- The existing latch tests (`row_callback.rs`) and undeclaration tests (`session_tables/tests.rs`)
  pass unchanged in meaning.
