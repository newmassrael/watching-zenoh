# The size cases audited, 2026-11-25

Every size case of the C libraries as it stood on 2026-11-25 (base `d1f43c118`): the rows of
`deploy/pico_host_ceiling.json`, the cases of `scripts/lib/capability_cost_gate.py`, the MCU cells
of `deploy/upstream_parity.json`, and the PDB of the x64 std release package of a hosted Platform
run. Nothing was built for it. It is history: the tokio engine has since left the C libraries
(`docs/c-abi-engine-and-memory.md`), and the cases the size work grades now are the size ledger's
(`deploy/size_ledger.json`), whose rows the register holds.

## 1. The pico cases (wz text against the same build's zenoh-pico)

| case | engine and form | wz | zenoh-pico | ratio |
|---|---|---:|---:|---:|
| pico-default | tokio, std, every default feature | 4,718,596 | 607,197 | 7.771 |
| pico-peer | tokio, std, base and peer | 3,224,282 | 415,599 | 7.758 |
| pico-release-windows-x86 | coop, Windows | 1,793,955 | 317,739 | 5.646 |
| pico-client-udp | tokio, std, base and link-udp | 2,057,617 | 403,086 | 5.105 |
| pico-client | tokio, std, base | 1,989,401 | 398,645 | 4.990 |
| pico-release-windows-x64 | coop, Windows | 1,963,810 | 409,384 | 4.797 |
| pico-client-small | tokio, std, panic=abort | 1,627,962 | 398,645 | 4.084 |
| pico-client-coop-admin-space | coop, std and heap | 1,402,968 | 444,356 | 3.157 |
| pico-client-coop-local-queryable | coop, std and heap | 1,372,000 | 440,232 | 3.117 |
| pico-client-coop-query | coop, std and heap | 1,355,836 | 437,696 | 3.098 |
| pico-peer-coop | coop, std and heap | 1,178,807 | 415,599 | 2.836 |
| pico-client-coop-unstable | coop, std and heap | 1,142,449 | 404,952 | 2.821 |
| pico-client-coop-connectivity | coop, std and heap | 1,212,769 | 439,863 | 2.757 |
| pico-client-coop-scout | coop, std and heap | 1,114,853 | 410,463 | 2.716 |
| pico-client-coop-local | coop, std and heap | 1,037,194 | 405,486 | 2.558 |
| pico-client-coop | coop, std and heap | 1,030,646 | 403,086 | 2.557 |
| pico-client-coop-nostd | coop, no_std | 565,295 | 403,086 | 1.402 |

Every row lost and was held by a ratchet at its reading; none was locked as a win.

## 2. The zenoh-c preset cases

The `capic-*` cases held an absolute budget each and no ratio against zenoh-c: zenoh-c's side was
not judged at all. Budgets then: capic-default 11,252,900, capic-default-lean 9,454,348,
capic-router-node 6,404,412, capic-peer 4,061,504, capic-scout 3,309,288, capic-client 3,021,848,
capic-client-small 2,009,228. A judgment needs a row with the same build's zenoh-c as denominator.

## 3. The MCU images

`zephyr-pico-queryable` (wz's pico C ABI) against `zephyr-pico-queryable-st`: text 1.0555, flash
1.0560, RAM 1.2885, stack reserved 1.4812, stack used 1.3904, heap peak 1.0112, turnaround 1.0414,
all lost; `zephyr-client-fixed` (text 0.979) and `zephyr-client-heap` (0.991) won. The RAM work
since is `docs/size/steps/mcu-heap-over-pico.md`'s.

## 4. The largest loss, pico-default (7.77), by case differences

| cause | wz | zenoh-pico | the difference read |
|---|---:|---:|---|
| the tokio engine itself | 1,026,971 | 0 | pico-client-udp less pico-client-coop |
| the peer plane on tokio | 1,234,881 | 16,954 | pico-peer less pico-client |
| the rest of the default features on tokio | 1,494,314 | 191,598 | pico-default less pico-peer |
| unwinding (landing pads) | 361,439 | 0 | pico-client less pico-client-small |
| the std runtime and unwind tables (coop) | 465,351 | 0 | pico-client-coop less pico-client-coop-nostd |

Most of it was the tokio engine and the planes on it, which the owner's 2026-11-21 decision removed
from the C libraries; shrinking inside it would have been work on code to be deleted.

## 5. The coop cases by feature (against pico-client-coop)

| feature | wz increment | zenoh-pico increment | times |
|---|---:|---:|---:|
| query and queryable | 325,190 | 34,610 | 9.4 |
| and admin space | 372,322 | 41,270 | 9.0 |
| and local queryable | 341,354 | 37,146 | 9.2 |
| peer | 148,161 | 12,513 | 11.8 |
| unstable-api | 111,803 | 1,866 | 59.9 |
| scout | 84,207 | 7,377 | 11.4 |
| connectivity | 70,320 | 34,911 | 2.0 |
| local subscriber | 6,548 | 2,400 | 2.7 |

The query plane was the largest feature cause; the size ledger's client case held none of it, so
the area lanes did not see it.

## 6. The query plane by function (x64 std release DLL)

About 145 KB of query modules; the largest: `get_on_wire` 10,787, `ResponseReplyBuilder::build`
6,769, `issue_get` 6,490, `ReplyRegistry::dispatch_iteration_event` 6,229,
`QueryReply::into_response` 5,674, `ResponseWriter::write_direct` 4,939,
`declare_queryable_on` 4,740, `ResponseErrBuilder::build` 3,979. The owned reply path
(`QueryReply::from_parts().into_response()` and its builders, about 20 KB) was the candidate
needing a design ruling; the audit's own commit made the three legs of `get_on_wire` one body,
`CoopEngine::hold_leg`, the start of the get's life that `docs/size/steps/get-one-life.md` carries.
