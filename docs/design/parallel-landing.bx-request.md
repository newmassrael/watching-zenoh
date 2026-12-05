# Request to bx: the landing bundle's plan sees the range, and a shorthand names its arch

From watching-zenoh, 2026-12-05. Design: `parallel-landing.md` (this directory). Withdrawn the
same day with the steps that needed it (`parallel-landing.md`, section 8); nothing here is asked
of bx any more.

## What

1. **The plan of the landing bundle receives `BX_LAND_BASE` and `BX_LAND_TIP`.** This holds when
   the integrator judges a candidate (`land/attempt.rs` `judge`) and when it plans one dry
   (`land/reach.rs` `dry_plan`). The values may come as the two variables, or as arguments
   appended to the declared plan command; bx chooses.
2. **A shorthand declaration can name its architecture.** For example, `arch = "x86_64"` at the top
   level would be read as the `linux` platform's `arch`. Another form would also serve: a set of
   checks naming the architecture its kept verdicts are of.

## Why

### 1. The range does not reach the plan

- RFC 0024 (the judgement by a set of checks) and RFC 0083 (4.2, step 4, and step 5 for the
  target's own plan) run the planner with `BX_LAND_BASE=R` and `BX_LAND_TIP=R+X`. RFC 0020,
  section 10, tells a repository whose checks are scoped by such a value to have the planner read
  it and print the scope as the unit list.
- RFC 0066 (4.4) gives a confined plan only the variables it names, and excludes `BX_*`. That is
  `crates/bx-fleet/src/confine.rs:85` `CARRIED`, applied by `environment`, together with
  bwrap's `--clearenv`. `check_cmd.rs:176` and `fanout_cmd.rs:1489` call `confine::run_plan(top,
  &set.plan)` and give the plan no other channel.
- So the integrator sets the two variables on `bx --checks <set>` (`attempt.rs:754`,
  `reach.rs:139`), and the plan never sees them. A planner that plans the lanes a change moved
  (wz's `scripts/lib/land_plan.py`) cannot tell R from R+X: the dry plans at R and at R+X are
  made with no range at all.
- RFC 0066's reason holds for a value that changes a unit's command and stays out of its key. It
  does not hold for these two. The unit list is the function of them, and RFC 0020, section 10,
  already says that suffices. So RFC 0066 4.4 and RFC 0083 4.2 disagree, and the code follows
  RFC 0066.

wz's planner refuses to plan without a base. Until this is met, a dry plan of wz's landing bundle
fails, and every item conflicts with every other (RFC 0083, principle 5), as it does today.

### 2. No unit of a shorthand declaration can be kept

- `Shorthand::as_declaration` (`declaration.rs:2417`) makes one `linux` platform with
  `arch: None`.
- Validation refuses `cache` on a set whose platform names no `arch` (`declaration.rs:3156`), and
  `verdicts.rs:150` `platform_properties` makes no key without one.
- wz's `bx.toml` is a shorthand. A plan line with `cache = true` therefore gets no key, and each
  unit is `Every::Uncached`: reached by every item, a cause of no conflict and of no cache hit.
- wz could restate `bx.toml` as platform tables, moving every `[tools.*]` and requirement under
  `[platform.<name>]` and naming the platform in each set. That rewrites the whole declaration to
  supply one value. If bx prefers that, say so and wz does it.

## Acceptance

- `BX_LAND_BASE=<R> BX_LAND_TIP=<T> bx --checks land --keys` in a wz checkout prints the lanes
  that moved between R and T, with a `key` on every D lane.
- With `BX_LAND_BASE = BX_LAND_TIP = R`, the same call prints no unit.
