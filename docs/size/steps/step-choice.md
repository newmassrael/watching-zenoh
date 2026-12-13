# Which size step is taken next

Status: rule, 2026-12-13 (coordinator), on the register's figures of that day. Sections 1 and 2 say
how a step is chosen and what the estimates before it came to; section 3 holds the losing rows the
steps landed until then leave to no design.

## 1. The rule

1. **An estimate of one body in place of several is counted again before code.** The estimate is
   read off the symbols of the image main builds now, not off the design that states it: the bodies
   the step deletes are named, each is looked up in the explain report of main's tip
   (`size_ledger_gate.py --explain <case>`), and what it holds there is the estimate. A body that is
   one instance already, that the case does not link, or that is inlined in its one caller counts
   as 0.
2. **A step whose count falls below half its estimate is ranked by the count**, and its design says
   so in the same commit.
3. **The larger count goes first**, and a step that deletes a body beside the one that replaced it
   goes before one that writes a new body.
4. **A step is measured as it lands** (`scripts/size-verdict.sh`), and its figure goes to the
   register's `measured` whatever it is, 0 and a growth included.

## 2. What the estimates came to

The steps landed by 2026-12-13 that hold both an estimate and a measure, on `pico-api-coop-nostd`
(bytes removed; the middle of an estimate is half its low and high together):

| steps | count | estimates, low to high | their middles | measured | measured over middle |
|---|---:|---:|---:|---:|---:|
| all | 22 | 14,690 to 39,433 | 27,062 | 23,456 | 0.87 |
| middle of 2,000 B or more | 6 | 10,800 to 28,983 | 19,892 | 11,281 | 0.57 |
| the same without codec-C10 | 5 | 8,800 to 24,983 | 16,892 | 3,430 | 0.20 |
| middle under 2,000 B | 16 | 3,890 to 10,450 | 7,170 | 12,175 | 1.70 |

The sum hides what it is made of. codec-C10 (2,000 to 4,000, measured 7,851) and D5-left (0 to
2,500, measured 4,311) hold more than half of it. The large estimates that were of one body in
place of several came to a fifth: AX-2a 1,976 of 4,000, D8-left 635 of 2,692, GK2 621 of 2,950,
get-G1 185 of 4,750, codec-C11 13 of 2,500. Over the 22 steps one by one, the middle ratio of
measured to estimated is 0.64.

What this does not say: 55 of the 99 steps that landed have no measure, so these ratios are of
the steps that were measured and not of all. Each figure is against its own base, so a sum of them
is not the difference of two images.

## 3. The rows the landed steps leave

46 steps had landed and stood in the register as waiting on a branch or not started, and D6-left was
closed with no code; filed, they reach no row any more, and 77 losing rows were left to no step. The rows are of `f4a5cf0e13`
(2026-12-10), before any of those 46 landed, so each step here begins with the same act: the
four cases read again (`size_register_gate.py --refresh`), and section 1 applied to what is left. A
row that reads at or under zenoh-pico then is closed with no code.

| step | rows | over zenoh-pico at `f4a5cf0e13`, api / client / peer | what is known of them |
|---|---|---:|---|
| left-doors | the doors area | 45,588 / 13,797 / 17,068 | the largest area with no step; the edge steps DR1 to DR4, DS1, SW1 and SW2 landed after the reading |
| left-read | the read turn, the inbound records and the transport | 54,204 / 14,301 / 27,957 | no body is there twice (`docs/design/receive-one-reader.md` 8.9): at `6e81be7263` the api image holds `Session::look` 9,083 B, `SessionState::look` 7,329, `session_turn` 6,161 and `pump` 4,693, and the client's 1,258 and 1,979 of the two looks; read by line, with their targets and the steps LR-1 to LR-5, in `docs/design/d6-one-lock.md` 14 |
| left-platform | the locks, the waits, the tasks and the admin space | 2,782 / 641 / 707 | each side lock has a reader outside the session's lock (`docs/design/d6-one-lock.md` 13); irb-R1 landed after the reading |
| left-advanced | the advanced planes of the session, driver and transport | 7,626 / 0 / 0 | AV2 and AV3 landed after the reading |
| left-matching | write filters and matching listeners | 2,252 / 1,202 / 1,159 | one told writer (S2-1 to S2-4) landed after the reading |
| left-lease | keep-alives, leases and the session's dues | 2,457 / 676 / 795 | one writer of a link's due (S1R-9) landed after the reading |
| left-scouting | scouting, and the walk of the host's interfaces | 6,242 / 0 / 6,315 | SW2 and B1b2 landed after the reading |
| left-heap | dynamic memory | 3,069 / 1,134 / 1,365 | the no-heap images link none of it; what an image of the default build needs of it is unread |
| left-text | locators, endpoints and addresses as text | 6,317 / 2,628 / 3,839 | rem-E4 landed after the reading; `core::fmt` is the G1 of `docs/design/api-one-body-per-job.md` 3.6 |
| left-reread | the handshake sieve, and the client's and the peer's 164 B of a group | 1,127 / 1,291 / 1,291 | sieve-W left the sieve out of the zenoh-pico preset, measured -2,018 and -2,009 |
