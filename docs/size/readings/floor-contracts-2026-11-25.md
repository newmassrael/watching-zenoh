# The floor of the zenoh-pico preset's C ABI size, by contract, 2026-11-25

A summary of a design lane of 2026-11-25: how close to 1.0 the same-feature image could come, and
what each contract wz keeps costs. Same-feature totals then: wz 259,637 against zenoh-pico 170,500
(1.523); the winning areas (keyexpr, codec, language) -25.1 KB, the losing (sessions, transport,
doors, driver) +114.2 KB. zenoh-pico's reference build carried CET and stack canaries (.text about
13.8 KB) that wz's did not.

| stage | total | ratio |
|---|---:|---:|
| then | 259,637 | 1.523 |
| after the designed sessions and transport changes | about 209,600 | 1.230 |
| and the cheaper forms that keep the contracts (DR, DV, C1, C2, C4, C5, C7, C8, C9) | 176,100-187,200 | 1.033-1.098 |
| and the removals with no change of behaviour or that match zenoh-pico (C3, C5, C6, C9, C10) | 166,400-179,900 | 0.976-1.055 |

The floor with every area in zenoh-pico's form: about 154 to 157 KB (0.90 to 0.92).

**The doors (DR):** one declaration core (-2 to 3 KB), the sample reference in C layout (-0.7 to
1), one owned sample block (-0.6 to 0.7), a door holding only the L3 key row's handle (-1 to 1.5),
one fixed-block allocator (-1 to 1.5), the port trait's residue gone (-0.5 to 0.8).
**The driver (DV):** the session task's static slot in a one-face build (-1.2 to 1.8), fixed timer
cells (-0.5 to 0.8), the link supervisor and the transport state one (-1 to 1.5), one transmit path
(-0.8 to 1.2), the layout at build time (in C1).

**By contract** (cost / a cheaper form / leaving it out of the preset):

- C1, no heap after open: 21.9 KB / the layout in driver and doors and one fixed-block allocator
  -2 to 3 / conflicts with E3.
- C2, callbacks outside the lock: 6.9 KB / a single-thread pin list -2 to 2.5 / not removable.
- C3, the session lock of a single-thread build: 3.1 to 3.6 KB / - / -3 to 3.5, no behaviour
  change (as zenoh-pico with MULTI_THREAD 0).
- C4, the SCXML residue: 5 to 6.4 KB after lowering / a direct match per machine -1.5 to 2.5 /
  a hand-written machine conflicts with P8.
- C5, refusal counts and diagnostic sentences: 2.5 to 3.5 KB / an index array of cause enums -1 to
  1.5 / -1.5 to 2 more where no export reads them (visibility alone lost).
- C6, the policy's residue: fixed to one value -0.5 to 1, no difference.
- C7, bounds and overflow checks: 4 to 8 KB (est.) and panic formatting 4.7 KB / checked views -2
  to 4, the panic sites removed -4.5 to 6 / not removable.
- C8, the lifetime latch: 1.4 KB / a single-thread form -0.6 to 0.9 / not removable.
- C9, generation-checked handles: 1.6 to 2.1 KB / checked once at the door -0.5 to 0.8 / leaving
  it out loses stale-handle detection (undefined, as zenoh-pico's).
- C10, non-blocking I/O: 1.5 to 2.2 KB / - / blocking lets a slow peer hold a call (as zenoh-pico).

The structural readings after it (`docs/size/readings/closure-2026-11-30.md`,
`docs/size/readings/whole-image-2026-12-02.md`) found the designed changes far smaller than this
stage table assumed.
