# One rule for the CPUs a host measurement runs on

Status: reference, 2026-12-10.

The rule is judged by its selftest over made-up `/sys` trees, and the first run on each host is what shows the
layout it derives.

## 1. What is wrong now

Five runners carry a CPU layout as the default of their flags, measured once on one 20-thread host,
and the shell driver derives another from the host's topology. Two rules, and five copies of one of
them:

| runner | roles | fixed default | what a host of another shape gets |
|---|---|---|---|
| `scripts/host-bench/ap_matrix.py run` | client, server, router | 4-7, 8-11, 12-19 | every cell fails in `taskset` under 20 CPUs |
| `scripts/host-bench/heap_sites.py run` | client, server, router | 4-7, 8-11, 12-19 | the same |
| `scripts/host-bench/nodrop.py` | pub, sub | 6,7 and 10,11 | fails under 12 CPUs; on a 4-core SMT host 6,7 and 10,11 do not exist |
| `scripts/host-bench/parity.py` | client, server | 4-7, 8-11 | fails under 12 CPUs |
| `scripts/host-bench/perf_matrix.py run` | client, server | 4-7, 8-11 | fails under 12 CPUs |
| `scripts/pico-compare.sh` | ping/pong, pub/sub, client/server | none: `perf_matrix.py pin-sides` from the topology | correct, but a rule of its own |

A fixed layout also says nothing of the physical cores: 12-19 on a hybrid CPU can hold two threads of
one performance core and four efficiency cores, so the router side of the AP matrix's core-scaling
cells measured `N` CPUs, not `N` cores. And no reading says how its CPUs were chosen, so two readings
taken on two layouts are compared as if they were one.

`perf_matrix.py idle-cpus` is a third rule (the least busy cores first), whose layout moves from one
minute to the next.

## 2. The rule

`scripts/host-bench/cpu_layout.py` is the one place that chooses CPUs. Every runner and the shell
driver ask it; none holds a CPU number.

**The topology** is read from `/sys/devices/system/cpu`: the online CPUs, each CPU's core (its
`core_cpus_list`, else `thread_siblings_list`, else its package and core id), its NUMA node (the
`node<N>` entry of its directory), the CPUs that share its last-level cache (`cache/index*`, the
highest level), and its class: `cpu_capacity` where the kernel gives one, else the hybrid PMU it
belongs to (`/sys/devices/cpu_core/cpus`, `/sys/devices/cpu_atom/cpus`), else none. The CPUs this
process may run on are `sched_getaffinity`, read before anything is pinned.

**The system core.** The core of CPU 0 is left to the system (interrupts, timers, the kernel's
housekeeping threads) and to the HARNESS: the runner itself, which samples `/proc` and waits on its
programs. The harness is the system core's CPUs this process may run on, else the lowest-numbered core it
may run on, which no measured role then takes. A runner pins itself there once its build is done and
before its first measurement, so its own work is never counted as something else on a measured CPU.

**Whole cores.** A measured role is given whole physical cores: every thread of a core goes to one role,
so no two roles share a core (two measured programs on SMT siblings measure each other).

**The plan.** A runner names its roles and a plan: a list of tiers, each the cores of every role, the
largest first. The rule takes the first tier that fits.

| plan | roles (position) | tiers |
|---|---|---|
| `pair` | client side, server side | 2 and 2 cores; 1 and 1 |
| `routed` | client, server, router | 2, 2 and 8; 2, 2 and 4; 1, 1 and 3; 1, 1 and 2; 1, 1 and 1 |

Two cores a side where the host has them, because zenoh-c and zenoh run several threads a process and
one SMT pair would bind them where it binds pico's one (the reason `pin-sides` had).

**A run that times nothing.** The trace a library's text is laid out by reads which functions run and how
often. Where the `pair` plan does not fit and no CPUs are named, such a run puts both sides on every CPU it
may run on (`cpu_layout.shared`, plan `shared` in its record), so a host of two cores makes a plan too; every
other run is refused there.

**Two CPUs a role at the least.** A derived role of fewer than two CPUs (one core of one thread, on a
host without SMT) takes the next core too: a process held to a single CPU measured a 2 ms scheduler tick
in both libraries. So an eight-CPU host without SMT gives the routed plan 2, 2 and 3 CPUs (tier 1, 1
and 3), and an eight-thread host of four SMT cores gives it one core, two CPUs, a role. A layout given
by hand may name one CPU a role; the floor is the rule's, not a check.

**Order.** The candidate cores (allowed in full, not the system core, not the harness core, not touched
by a role given by hand) are ordered by class (higher capacity, then performance before efficiency
cores, then more threads), then last-level cache, then package, then lowest CPU. For each tier, the
rule first tries each NUMA node alone, lowest first, then the host as a whole; the roles take
consecutive cores of that order in the plan's order. The same topology, affinity and plan give the same
layout every time.

**Spread order.** Within a role the CPUs are listed core by core. A cell that asks for `N` cores of a
role (the AP matrix's core-scaling cells) takes one CPU of each of its first `N` cores
(`Layout.spread`), and a role of fewer than `N` cores skips the cell.

## 3. A layout given by hand

A flag (`--client-cpus`, ...) or a variable (`PICO_CMP_CLIENT_CPUS`, ...) still names a role's CPUs;
an empty one leaves the role to the rule. A given role is refused, with the sentence that says why, when:

- it is not a CPU list (`6,7` or `4-7`);
- it names a CPU that is not online, or one this process may not run on;
- it names a CPU of the core of CPU 0 or of the harness core;
- it names a CPU another role names (overlap), or a CPU whose core another role touches (SMT sharing).

A given role may take part of a core (one thread of a pair); its record says so. The derived roles
avoid every core a given role touches.

## 4. Refusals

The rule refuses, before anything is built or run, a host on which no tier fits, naming the cores it
had and the fewest the plan needs. A runner that measures nothing (the AP matrix's static rows) asks
for no layout. A measurement that asks a floor (section 8) is refused alone, the same way, and the rest
of the run goes on.

## 5. The record

Every reading carries the layout it ran on, `record.layout` in `reading.json` (AP matrix) and
`perf.json` (pico matrix), `layout` in each boot's `host.json` (parity) and in `heap_sites.py`'s
`layout.json`, a `layout:` line in `nodrop.py`'s head and `layout=` in `pico-compare.sh`'s
`record.txt`:

```json
{"schema": "wz-cpu-layout/1", "plan": "pair",
 "roles": {"client": [2, 3, 10, 11], "server": [4, 5, 12, 13]},
 "cores": {"client": [[2, 10], [3, 11]], "server": [[4, 12], [5, 13]]},
 "classes": {"client": "uniform", "server": "uniform"},
 "origin": {"client": "derived", "server": "derived"},
 "harness": [0, 8], "tier": [2, 2],
 "how": "...",
 "topology": {"online": "0-15", "allowed": "0-15", "cores": 8, "threads_per_core": {"2": 8},
              "packages": 1, "nodes": 1, "llc_groups": 1, "classes": {"uniform": 8}, "model": "..."}}
```

The flag strings the runners recorded before (`client_cpus`, ...) stay beside it. A layout derived
with a floor (section 8) also states it, `"floor": {"server": {"cpus": 3, "why": "..."}}`; the AP
matrix records the layout of each cell that asked one under `record.cell_layouts`, and each stream
repetition's share of every side's CPUs under its `sides`.

## 6. Comparing two readings

Two readings are COMPARABLE when their measured roles are the same names on the same CPUs, grouped
in the same cores, of the same classes. A step that reads one reading against another refuses two
that are not, saying which role differs (`cpu_layout.comparable`):

- `perf_matrix.py lengths LONG SHORT` (it held `client_cpus` and `server_cpus` equal before; now the
  layout);
- `kit_compare.py` over a parity run: every boot of the run must carry one layout.

A reading made before the record (no `layout`) is read as the CPUs of its recorded flags where it has
them, else as its runner's old fixed default, and is marked LEGACY (`fixed layout of the old default`);
two legacy readings compare by their CPU numbers alone and say so.

Not in this step: the committed ratio tables (`deploy/pico_perf_ceiling.json`,
`deploy/ap_superiority.json`) state the platform, engine and standard library of the readings their
rows were filled from, not their layout. A row is a ratio of two arms read in one run on one layout,
so the gate compares a ratio with a ratio; binding a table to the layout its rows were filled on needs
the rows filled again on a recorded layout, a measurement this lane does not run. The gate prints the
layout of the reading it judges.

## 7. Saturation on a small host

`ap_matrix.harness_bound` refuses a stream whose figure read a side that is not the one under test. On
a small host a side has as few as one core, so it saturates sooner, and it must be caught on every side
that is not the subject:

- the router pair reads the router: both the subscribers' side (server) and the publishers' side
  (client) are harness, and either at `SIDE_SATURATED` of its CPUs over the window skips the cell
  (before, only the subscribers' side was read);
- the API pair reads the programs: the router side is harness, as before.

The core-scaling cells count the router side's cores, not its CPUs (section 2, spread order).

## 8. A fan-out's shape

A fan-out to N subscribers starts N programs on the server side, each taking the whole stream, so that
side does N times the work of one subscriber while the router does the fan-out once. The tiers give the
server side as many cores as the client side whatever N is: on a host of eight CPUs, one core of two
threads a side, every repetition of `router/fanout/r1/16` and `/128` of both arms was skipped as
bound by the subscribers (2026-12-09).

**A floor.** A measurement may ask a role a FLOOR: the fewest CPUs it is given, in whole cores, in every
tier, with the reason (`cpu_layout.Floor`). The first tier in which every role holds its cores and its
floor is taken; a role given by hand with fewer CPUs than its floor is refused.

**The fan-out floor** of the subscribers' side is `fanout_cpus(N)`: more than N times
`SUBSCRIBER_CPU` over `SIDE_SATURATED` (0.9, the share at which `ap_matrix.harness_bound` reads a
side as the bound). `SUBSCRIBER_CPU` is 1/8 of a CPU, measured: sixteen subscribers held their side's two
CPUs at 100% over the window in both arms, so each took 2/16 of a CPU or more. That is a lower bound, as
a saturated side says only that it wanted more: 1 subscriber asks 1 CPU (the plan's two already hold
it), 16 ask 3 and 128 ask 18. A side sized by it can still saturate; the runner's check still catches
that, and the share each repetition records (`sides`) is what raises the constant.

| host | `router/fanout/r1/16` | `router/fanout/r1/128` |
|---|---|---|
| 8 CPUs, 4 cores of 2 threads | refused: 3 cores past the core of CPU 0, the server side needs 2 of them | refused |
| 8 CPUs without SMT | client 2, server 3, router 2 (tier 4) | refused |
| 32 CPUs, 16 cores of 2 threads | server 2 cores, 4 CPUs (tier 1, the run's own layout) | server 9 cores, 18 CPUs; router 4 cores (tier 2) |

**In the AP matrix** each `fanout` cell, of either pair, asks this floor (`ap_matrix.cell_floor`)
and runs on the layout derived with it. A cell no layout of the host holds is refused before anything is
built, its reason under `not_measured`; its rows are NOT-MEASURED with that reason, so a run without
them is not green. `ap_matrix.py plan --cells ...` prints the same derivation and exits 3 when a cell
is refused; the fan-out lane's commands (`ap-fanout-m1`, `ap-fanout-m2` of `bx.toml`) ask it first.

## 9. What is out of this step

- The Windows runner (`scripts/host-bench/windows/perf_matrix.ps1`) has its own `-Mode idle-cpus`;
  Windows has no `/sys`, and its record keeps its flags, which a Linux reader marks LEGACY.
- `cpu_layout.py idle` replaces `perf_matrix.py idle-cpus`: it prints each CPU's busy share beside
  the derived layout and, when a derived core was busy, the layout the same rule derives with the busy
  cores left out. That is still the one rule, with the busy cores as one more input.
