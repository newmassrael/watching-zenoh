# The API twin's advanced plane, read by body, and the steps it gives

Status: a reading and the steps it gives, 2026-12-09. Two runs of
`size_ledger_gate.py --explain --bodies 'wz_ext_pubsub::|[Aa]dvanced|advanced_|...'` on
`pico-api-coop-nostd`, zenoh-pico `6a881c21dad1` as the same build: at `656ffb75fd` (main's
plane, `f5d1102e86`) and at `533721acc5` (branch `m2b-1209`, the subscriber's hold-back and
the cache in chunk chains of the session's table, on the same base). Nothing here was built or
measured beyond those runs. It follows `feat-adv.md`, `twin-advanced.md` and
`advanced-as-kind.md` and reads what is left of their parts today.

## 1. The reading

A body counts whole where its name says advanced, and by its owners' bytes where one of its owners
does (the M4 rule of the size lane's reading of 2026-12-08). zenoh-pico's plane is its
`advanced_*` files and the headers they inline.

| part | wz, main | wz, `m2b-1209` | zenoh-pico | over, main | the largest wz bodies (main) |
|---|---:|---:|---:|---:|---|
| subscriber: declare, its gets, its machine, hold-back, late publishers, misses | 32,021 | 41,753 | 19,622 | +12,399 | `declare_subscriber_state` 6,075, `hand_machine` 4,834, `walk_machine` 3,642, `State::admit` 2,218, `Outlet::hold_back` 2,093, `ask` 1,149 |
| publisher: declare, put, retract, its plain entities | 13,824 | 12,944 | 6,643 | +7,181 | `declare_advanced_in` 4,797, `Block::publish` 2,962, `detect_publishers_on` 980, `declare_advanced_publisher` 828 |
| cache: keep, answer, its selector | 8,341 | 9,326 | 2,879 | +5,462 | `RecordRing::keep_at` 1,592, `CacheRows::answer_in` 1,261, `held_in` 819 |
| the `_time` range and its text | 2,784 | 2,784 | 0 (in its base: `time_range.c`) | +2,784 | `age_seconds_text` 1,744, `parse` 513 |
| the `@adv` keys | 1,719 | 1,719 | 663 | +1,056 | `parse_pico_adv_key` 800, `write_entity_adv_ke` 482 |
| rest | 437 | 1,377 | 121 | +316 | |
| **total** | **59,126** | **69,903** | **29,928** | **+29,198** | |

`m2b-1209` moves the hold-back and the cache from the rings to chunk chains of the session's table
(no heap, one store for both), and adds to the case, whole, +15,675 (sessions +7,586, doors
+9,446, language -1,389, the rest +32): +10,777 in the bodies this rule reads (the subscriber
+9,732, the cache +985, the publisher -880, `sample_head` +859), the rest in bodies named for
neither (the table's chunks in sessions, the doors that hand a walked sample).

## 2. What the reading says

- **The subscriber is the excess.** Its machine is two walks (`hand_machine`, `walk_machine`,
  8,476 together on main) over one state, and its declaration a body of 6,075 where zenoh-pico's is
  3,297: the steps of `advanced-as-kind.md` 10 (B8, S5, U4) are this part's, and what they reach
  is read again after them.
- **The publisher's declaration is a second door.** `declare_advanced_in` (4,797) declares the
  plain entities and lays the cache, where zenoh-pico's publisher is a plain publisher with a cache
  pointer (`advanced-as-kind.md` 2.1, P1).
- **The `_time` text is exact.** `age_seconds_text` writes a C `double`'s seconds to six
  places by its own binary-to-decimal arithmetic over `u128` (1,744), as zenoh-pico's text of the
  same value comes from the C library's `printf`, outside this rule.
- **`m2b-1209` is a structure the plane keeps and a size it does not.** Its growth is the step
  this reading registers first (AV-1).

## 3. Steps

| step | change | part | expected |
|---|---|---|---:|
| AV-1 | `m2b-1209`'s structure (the hold-back and the cache in chunk chains, no heap) kept, its growth taken back: each body's growth placed (a generic instance repeated, a copy in line, a new body) and the bodies that do the same job made one, to main's 600,873 or under | subscriber, cache, the table | -15,675 to reach main; what is left is reported with its reasons |
| AV-2 | the subscriber's steps of `advanced-as-kind.md` 10 (B8, S5, U4), read again on AV-1's tip | subscriber | that document's |
| AV-3 | the `_time` text of an age under 2^41 ms (about 70 years), where the `double`'s rounding does not reach the sixth place, written from the milliseconds as integers by the session's decimal writer (`text_out`), the text the same to the byte; the exact arithmetic kept for an age past it only if a session can hold one, which is read first | time range | -800 to -1,200 if no age past 2^41 ms is held (est.: the `u128` arithmetic of `age_seconds_text`); none otherwise |

AV-1 is first, by the coordinator's order of 2026-12-09: `m2b-1209` does not land with its growth.
