# The key's naming and the site's lends, read by line (site-W1)

Status: design, 2026-12-10. The reading asked after close-D1 (`close-drain.md`): whether the
client's large session bodies hold one job in two bodies, the naming of a key first. Its one step,
**site-W1**, is built on `sessionsback-faces-1210` and measured (section 2). Family `links`.

## 1. The reading

`size_ledger_gate.py --explain --lines` of pico-client-coop-nostd at `b9051a1047`, each body's
bytes by the file and line its owner is read from.

**The key's naming is one body per job already.** A key the program names is read in three
bodies, each a different job, none a second reading of another:

| body | B | its job |
|---|---:|---|
| `declare_keyexpr_on` (`session_tables.rs`) | 1,112 | the table's find, then insert: the key looked up once (`KeyMaker::lookup`), the row found by it held again, or a row and an id made |
| `declare_own_key` (`engine.rs`) | 1,248 | the session's declaration over it: a full table's retired row given up, the outbound key gate, the announce |
| `name_key` (`engine.rs`) | 1,033 | a request's key step: the link set, the closed key set, the entity's id, the tell of the declaration its first entity names |

`tell_named_key` (289) is the move of a held-back declaration onto the wire, which `name_key`
calls for both of its paths. `look` (1,833) reads no key: it is the link supervisor's read of
its faces (`link_life.rs`, `faces.rs`), the read turn's job. A key the wire names is resolved
by three bodies of one job (`resolve_parts`, `resolve_parts_lent`, `_apart`), which is step
rem-P4's (`docs/design/sessions-remainder.md` 4b), not read again here.

**The table core's lines are in every body that reaches a row.** At `2333f1fd17` the lines of
`slot_map.rs` inlined into the session's bodies come to 2,674 B in more than fifteen bodies
(`declare_row` 551, `undeclare_row` 352, `declare_keyexpr_on` 303, `declare_own_key` 297,
`unwatch_filter` 289): step rem-P8's residue (`sessions-remainder.md` 4), not a step of this
document.

**What is in several bodies is the site's waker.** The lines of `FaceSite::tell_asked`
(`faces.rs`) and the waker lock it takes (`wz-host-sync` `raw.rs`) are inlined into each body
that lets go of a site's place:

| body | B of the take |
|---|---:|
| `end_links` | about 110 |
| `lend_wire` | about 100 |
| `drop_link` | about 95 |
| the placing's drop | about 90 |
| `hold_send` | about 70 |

## 2. site-W1: the take of the site's waker in one body (built)

A let go looks at the site's word for a sender's ask; only a sender whose try found the place
held asks, so the look is all most let goes do. `tell_asked` keeps the look inline and calls
`wake_asked`, out of line and cold, for the ask: the take of the bit, the waker's lock and its
wake, one body for every lend, as the change left to the place is (`carry_next` and
`carry_late`). The behaviour is the same at every let go.

Tests, unchanged: `faces::tests::a_sender_that_found_the_place_held_is_told_as_its_holder_lets_go`
(an ask told once as the holder lets go, at once on a free place, never by a try) and
`faces::tests::a_one_thread_place_tells_an_ask_made_inside_its_hold_as_it_lets_go`.

Estimate: the take once against five copies, less a call and the look at each, 150..350 B.

Measured at `2333f1fd17` against `b9051a1047`, the whole image: pico-client-coop-nostd -286
(driver -256, sessions -31), pico-client-coop-nostd-on-use -258, pico-peer-coop -245,
pico-api-coop-nostd -118. In the client `wake_asked` is one body of 91 B; `end_links` 970 to
900, `lend_wire` 334 to 239, `drop_link` 310 to 250, `hold_send` 166 to 118, and the
placing's drop, 211, is no body of its own any more.

## 3. site-W2: no waker in the site

The ask had one asker, a router's leg that tried the place. The leg waits for the place
(`docs/design/t5-router-on-coop.md` R10), so the site's waker, its bit, the look each let go made
and `wake_asked` are gone, with the two tests above. Not measured yet.
