# Congestion and reliability policies: what each does to a pico program, in numbers

This note designs the measurement that turns the session policies of
`deploy/wz-config.toml` that act on a full, stalled or cut link into numbers:
for each combination of their values and each fault, what a pico program's puts
answer, what arrives, what is lost and where, how long a blocking put waits,
whether the session survives and how long a re-dial takes. The table it
produces is the evidence a deployment chooses its values from. Until the table
lands, the register carries `debt-congestion-reliability-policies-unmeasured`.

The subject is the pico C library on the cooperative engine, built in the form
the drop-in legs link: zenoh-pico's reference header arm
(`pico_build_coop_reference` of `scripts/run-ci.sh`). Its features are those
`wz_config.py --features pico --engine coop` reads from the reference
`config.h`, with rustls for the host's secure channel; its policy values start
from those `wz_config.py --env pico` reads from the same header, and the row's
own follow them. The probe and the control are compiled against that header, so
the library has to carry what it states.

Why not the crate's default build. Until 2026-12-07 the default build was the
reference arm's, and the measurement built it. Commit `abb93b3823` ("Make a
pico build that names nothing zenoh-pico's own") took `advanced`,
`unstable-api` and `connectivity` out of the default, among others. The probe
calls the advanced publisher and subscriber, so from that commit on it no longer
linked against the row libraries, and no row could be measured until the build
moved to the reference form.

Why not a whole release profile (`host-peer-ext-admin`). It turns on
`admin-space`, a layout switch: its `z_open_options_t` carries
`auto_start_admin_space`, which the reference header does not declare
(`scripts/build-zenoh-pico-cli.sh` builds the reference arm without
`Z_FEATURE_ADMIN_SPACE`). A probe compiled against the reference header and
linked to that library would be a program of one arm on a library of another.
The one release switch the policies need, `publish-retry`, adds doors and no
layout, so row R6 adds it to the reference form alone.

There are two controls. The first is every policy at its
default, which is the `upstream` profile and zenoh-pico's behaviour. The second
is the real zenoh-pico 1.10.2 under the same harness. A policy's effect is the
difference from the first control. The second control checks that the harness
measures a library and not itself.

## The policies, and the fault each one acts on

| policy | values measured | acts on | engine reach on the release library |
|---|---|---|---|
| `tx-no-progress-deadline` | off, on | a blocking put on a link that takes nothing for `TX_NO_PROGRESS_WINDOW_US` (the whole wait unless a deployment states a shorter one; rows R1 and R3 state 1 s) | decided in `wz-session-core/src/tx_deadline.rs`; S1 and S2 show the release library honours it (Results) |
| `tx-expiry-keeps-session` | off, on | a blocking put that finds no room before its deadline (`wait_before_close`, 5 s, or the window above) | the same module; S2 shows it honoured, with a departure (Results) |
| `held-publish-drop` | held-faces, every-face | a droppable put while a blocking send on another face holds the session | the cooperative engine only (`wz-capi-coop/src/arena.rs`) |
| `reliable-gap-reconnect` | off, always | a forward jump of the reliable channel's sequence number | the gate is in the shared drive (`wz-session-core/src/drive.rs` `refuse_frame`). The 2026-12-01 Results show no effect: TCP never jumps, and the group path did not read it then. The group path reads it since `docs/design/publish-retry-and-group-gap.md` (a gap lets the member go and the group admits it again), which the S5 member columns measure |
| `publisher-admission-retry` | off, on (R6) | a put no link has room for | the pico ABI states a bounded retry through `zext_publisher_put` (`zext_retry_t`, with `publish-retry`), and the cooperative engine honours it (`docs/design/publish-retry-and-group-gap.md`). The 2026-12-01 Results predate both. R6 measures wz alone: zenoh-pico has no door to state a retry. Registered as `debt-coop-reads-no-retry-or-gap-reconnect` |

`multi-route-atomic-tx` also acts on a full link, but only for a put that asks
for it through a door the pico ABI does not have. It is left out for the same
reason as the retry, and it is named here so that leaving it out is a decision.

## Scenarios

Every scenario runs in client mode and in peer mode, over TCP. A relay in the
test process stands between a publisher that dials and a subscriber that
listens, as `pico_link_qos_on_wz_capi.rs` does. The relay injects the same
fault from the same code for every library. Two publishers in one program put
64-byte samples on their own keys: `block` (reliable, `Z_CONGESTION_CONTROL_BLOCK`)
and `drop` (reliable, `Z_CONGESTION_CONTROL_DROP`). Each runs on its own
thread at one put per millisecond for the whole run. Each payload carries the
put's sequence number.

| id | fault | why this length |
|---|---|---|
| S0 | none (control) | the baseline every row is read against |
| S1 | the relay stops reading for 2 s, then reads again | longer than the no-progress window (1 s), shorter than `wait_before_close` (5 s): `tx-no-progress-deadline` acts here and the default does not |
| S2 | the relay stops reading for 8 s, then reads again | longer than `wait_before_close`: `tx-expiry-keeps-session` decides whether the session survives |
| S3 | the relay cuts both sockets 2 s into the run and carries the next dial | a lost link: the gap, the re-dial and what is lost across it |
| S4 | peer mode only: the publisher also dials a second subscriber directly, and the relay to the first stops reading for 2 s | two faces, one held: `held-publish-drop` decides whether the healthy face keeps receiving `drop` samples |
| S5 | the multicast group relay of `pico_link_qos_on_wz_capi.rs` loses and reorders the publisher's frames | the only fault in this set that makes a reliable sequence number jump, which is what `reliable-gap-reconnect` reads |

## What is measured, per run

- Puts that returned `Z_OK`, and puts that returned an error, by code, for each stream.
- Samples delivered, lost (as ranges of sequence numbers), delivered out of order, and delivered twice, for each stream. The subscriber keeps a bitmap of seen sequence numbers, so a duplicate and a reordering are counted apart.
- The wait of every `block` put: p50, p90, p99 and the maximum.
- Whether the session survived: the publisher's peer count after the fault, and whether a put failed with a transport error.
- S3: the time from the cut to the first sample delivered after it, and from the cut to the publisher's peer count returning to 1.
- S5: the transports the subscriber's session lost and gained from before the impairment to the end of the run ("member lost", "member rejoined"), counted by a transport events listener: the publisher's member let go of and admitted again. Both libraries are read by the same code.

Each (row, scenario, mode) runs at least three times (`WZ_LINK_POLICY_REPEATS`,
3 when unset). The table gives the median and the range of the runs.

## Rows

| row | values off the default |
|---|---|
| R0 standard | none: every policy at its default, the `upstream` profile |
| R1 | `tx-no-progress-deadline=on` |
| R2 | `tx-expiry-keeps-session=on` |
| R3 | both of R1 and R2 |
| R4 | `held-publish-drop=every-face` |
| R5 | `reliable-gap-reconnect=always` |
| R6 | `publisher-admission-retry=on`, built with `publish-retry`; the `drop` and `drop64` puts state a retry of 10 attempts 1 ms apart. wz alone: zenoh-pico cannot state a retry |
| P | the real zenoh-pico 1.10.2 (no policy applies) |

A row is one build of the library in the reference form, with its values given
to the build as `WZ_POLICY_<NAME>=<value>` after the reference header's. This is how a Kconfig preset states them
(`wz_config.py --resolve-env`). Each build has a target directory of its own.

## How it runs

- `crates/wz-integration-tests/tests/it/files/pico_link_policy_effects.rs`: an ignored measurement. It takes the library to measure from `WZ_LINK_POLICY_CDYLIB` and its row name from `WZ_LINK_POLICY_ROW`, runs every scenario in both modes, and writes one JSON line per run to `WZ_LINK_POLICY_OUT`. It holds no verdict beyond the control: a P run that does not complete means the harness cannot carry the measurement.
- The probe and the relays move out of `pico_link_qos_on_wz_capi.rs` into a module both files use. The probe program gains the per-put wait record and the seen-bitmap, and its existing commands keep their output.
- `scripts/measure-link-policies.sh` builds each row's library, runs the measurement once per row, and prints the table with `scripts/wz-verify.sh link_policy_table`. It runs as one `bx` command, on a host `bx` chooses at that moment. Its build words repeat those of run-ci.sh's `pico_coop_reference_features`, `pico_lib_args` and `pico_build_coop_reference`: run-ci.sh runs its lanes when read and cannot be sourced, so the two copies stay in step by hand until those functions move to a library both read.
- The table lands in this note with the command that reproduced it, the host and the commit. Its ledger round closes `debt-congestion-reliability-policies-unmeasured`.

## Results

Measured on the pico C library on the cooperative engine, in the crate's default build, which was the reference form until commit `abb93b3823` (2026-12-07), at commit `b1377b6227`, three runs of each row, scenario and mode, against the real zenoh-pico 1.10.2 (row P) under the same harness. Reproduce with:

```
bx --label lp-measure -- bash -c 'bash scripts/build-zenoh-pico-cli.sh && bash scripts/measure-link-policies.sh --repeats 3'
```

### What the numbers say

The block stream is 64-byte samples put with `Z_CONGESTION_CONTROL_BLOCK` at ten a millisecond, and the drop stream is the same with `Z_CONGESTION_CONTROL_DROP`. "Lost" counts samples that never arrived, so the gap from "ok" is what the library told its caller it sent and did not deliver. A stall is timed from the moment the link is full ("fill ms", about 1.3 s after the relay stopped reading).

- **Standard (R0) against zenoh-pico (P), peer mode, which is the mode a peer deployment runs.** zenoh-pico's peer does not wait on a full link: its longest Block put wait is 0.5 ms (S1, median of the runs), and 50,267 of 139,906 Block samples arrive. Its Drop puts answer `Z_OK` 139,900 times while 50,201 arrive, so a caller cannot tell what was lost. Across a cut (S3) the peer session ends and does not come back (0 of 3 runs kept it), and none of the 59,963 reliable samples it lost is reported missed. wz's peer waits up to the end of the stall (2.8 s in S1) and delivers every Block sample (50,050 of 50,050). Its Drop answers agree with what arrived (each `Z_OK` is a delivered sample, each refusal is `TX_FAILED`). Across a cut it reconnects in 20 ms or less: its peer count never read zero at a 10 ms poll, which is why "peers back ms" is empty. It reports every reliable sample it lost as missed (9,162 of 9,162).
- **Client mode.** Both libraries wait on a full link (2.8 s in S1) and deliver every Block sample, and both Drop streams answer truthfully. Across a cut zenoh-pico's client reopens its session after 5.1 s and wz's after 20 ms or less. Both report every lost reliable sample as missed (zenoh-pico 52,701, wz 8,436).
- **`tx-expiry-keeps-session` (R2).** In S2, a stall past `wait_before_close` (5 s), the standard row answers `Z_OK` to Block puts that never arrive: up to 32,984 (client) and 33,120 (peer) in one run. With the policy on, the expired Block put is refused, the session stays open, and the losses fall to 0-2 a run.
- **`tx-no-progress-deadline` (R1).** It cuts a Block put's wait to 1.0 s when the link takes nothing: in S2 the median longest wait falls from 7.3 s to 1.0 s. In S1 only one run of three was cut (the others' longest wait stayed 2.8 s); the table does not say why. On its own it closes the session as unresponsive, as upstream does at the end of the total wait, so in S2 it loses up to 73,309 Block samples answered `Z_OK`. With `tx-expiry-keeps-session` beside it (R3) the wait stays at 1.0 s and the session stays. But up to 7 Block samples a run in S2 answered `Z_OK` and did not arrive, which is a departure of its own: `debt-tx-expiry-loses-answered-samples`.
- **`held-publish-drop` (R4).** With one face it changes nothing (S0-S3 match R0). Its subject is two faces with one held. S4 measures that on zenoh-pico (the second subscriber receives every Drop sample, 49,937 of 49,937), but S4 cannot run on wz: its peer dials only the last connect endpoint (`debt-pico-connect-keeps-one-endpoint`).
- **`reliable-gap-reconnect` (R5).** On TCP the sequence numbers do not jump (a cut opens a new transport), so S3 matches R0. On the lossy multicast group (S5), where they do jump, `always` changes nothing either: 33,694 reliable samples lost and all reported, as at R0. The release library's group path does not read the policy (`debt-coop-reads-no-retry-or-gap-reconnect`).
- **`publisher-admission-retry`.** It is not reachable on the release library (`debt-coop-reads-no-retry-or-gap-reconnect`).
- **Across every row, a cut (S3) loses about 15 Block samples that were answered `Z_OK`.** These were in the old transport's buffers, which zenoh defines as gone with it. The Block stream carries no sequence detection, so no miss is reported for them. The reliable advanced stream beside it reports every loss.

- commit: b1377b62275a7fc386124183ac7038aa2c8e5676
- host: pc2 (the fleet machine bx chose), 2026-12-01
- command: scripts/measure-link-policies.sh --repeats 3 --out target/lpm-full
- repeats: 3

#### Summary

Each cell: the median of the repeats and their range; a drop cell says whether the puts that answered Z_OK are the samples that arrived.

| row | library | client: block put max wait ms (S1) | client: block delivered / sent (S1) | client: drop ok / tx_failed / delivered (S1) | client: rel lost / missed reported (S3) | peer: block put max wait ms (S1) | peer: block delivered / sent (S1) | peer: drop ok / tx_failed / delivered (S1) | peer: rel lost / missed reported (S3) |
|---|---|---|---|---|---|---|---|---|---|
| P | zenoh-pico | 2806 (2805-2809) | 50284 (50263-50632) / 50284 (50263-50632) | 47910 (47844-48639) / 29707 (2678-30425) / 47910 (47844-48639); agrees | 52701 (51104-53519) / 52701 (51104-53519) | 0 (0-15) | 50267 (49988-50339) / 139906 (138804-139914) | 139900 (138808-139934) / 0 / 50201 (49935-50235); ok - delivered 89665 (88873-89733) | 59963 (59955-59984) / 0 |
| R0 | wz | 2806 (2805-2807) | 50173 (50045-50324) / 50173 (50045-50324) | 48321 (45759-48528) / 4527 (1493-29864) / 48321 (45759-48528); agrees | 8436 (7901-9647) / 8436 (7888-9647) | 2806 (2802-2810) | 50050 (50030-50120) / 50050 (50030-50120) | 48731 (48168-48783) / 1897 (1308-29118) / 48731 (48168-48783); agrees | 9162 (7203-9358) / 9162 (7203-9358) |
| R1 | wz | 2807 (1001-2810) | 50088 (47499-50283) / 50283 (50088-68247) | 47786 (46648-67154) / 3615 (2277-11114) / 46648 (46422-47786); ok - delivered 0 (0-20732) | 9113 (7280-10510) / 9113 (7280-10510) | 2803 (1001-2809) | 50038 (47542-50164) / 50164 (50038-68269) | 48681 (47798-67408) / 2314 (1440-10864) / 47798 (46672-48681); ok - delivered 0 (0-20736) | 9821 (9460-10294) / 9821 (9460-10294) |
| R2 | wz | 2806 (2802-2808) | 50182 (50132-50196) / 50182 (50132-50196) | 48287 (47015-48410) / 3120 (1729-29928) / 48287 (47015-48410); agrees | 9591 (7082-12962) / 9589 (7082-12962) | 2803 (2801-2807) | 50105 (50018-50136) / 50105 (50018-50136) | 47437 (46710-48890) / 30670 (1244-31224) / 47437 (46710-48890); agrees | 9632 (9203-10715) / 9632 (9203-10715) |
| R3 | wz | 2802 (1001-2803) | 50068 (49954-50954) / 50068 (49954-50956) | 48690 (44584-48829) / 5362 (1230-30283) / 48690 (44584-48829); agrees | 10928 (9791-11472) / 10928 (9791-11472) | 2810 (1001-2812) | 47488 (35432-50080) / 47488 (35432-50082) | 44164 (33423-47269) / 3357 (2362-30597) / 44164 (33423-47269); agrees | 5282 (3268-9607) / 5282 (3268-9606) |
| R4 | wz | 2808 (2803-2810) | 50133 (50124-50838) / 50133 (50124-50838) | 48772 (47982-48947) / 1351 (1186-30859) / 48772 (47982-48947); agrees | 6830 (5970-10377) / 6830 (5970-10377) | 2804 (2801-2810) | 50211 (50048-50611) / 50211 (50048-50611) | 48588 (48320-49149) / 29860 (29007-30079) / 48588 (48320-49149); agrees | 7294 (5848-10856) / 7292 (5848-10856) |
| R5 | wz | 2809 (2804-2810) | 50051 (49972-50173) / 50051 (49972-50173) | 48676 (48018-48834) / 29266 (2000-29363) / 48676 (48018-48834); agrees | 7754 (7523-12209) / 7754 (7523-12209) | 2805 (2805-2807) | 50204 (49501-50447) / 50204 (49501-50447) | 47414 (46134-49160) / 4425 (1097-30494) / 47414 (46134-49160); agrees | 8910 (8814-9469) / 8910 (8812-9469) |

#### S0

| row | mode | runs | block ok | block delivered | block lost | drop ok | drop delivered | drop lost | block wait p50 us | block wait p99 us | block wait max us | session kept |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| P | client | 3 | 39909 (39678-39944) | 39909 (39678-39944) | 0 | 38147 (38007-38828) | 38147 (38007-38828) | 1617 (1111-1897) | 5 (5-6) | 23 (15-51) | 291 (262-465) | 3 of 3 |
| P | peer | 3 | 38462 (37701-39141) | 38462 (37701-39141) | 0 | 38539 (37675-39002) | 38539 (37675-39002) | 0 | 4 (3-8) | 23 (20-41) | 3349 (2964-4100) | 3 of 3 |
| R0 | client | 3 | 39915 (39913-39937) | 39915 (39913-39937) | 0 | 37137 (34955-38915) | 37137 (34955-38915) | 2788 (1013-4972) | 5 (4-5) | 14 (13-26) | 612 (379-1712) | 3 of 3 |
| R0 | peer | 3 | 39961 (39819-39975) | 39961 (39819-39975) | 0 | 38063 (37842-39175) | 38063 (37842-39175) | 1681 (771-2129) | 5 (4-5) | 13 (11-16) | 534 (185-1505) | 3 of 3 |
| R1 | client | 3 | 39975 (39949-39984) | 39975 (39949-39984) | 0 | 38922 (38173-39220) | 38922 (38173-39220) | 1069 (726-1794) | 5 (4-5) | 13 (12-14) | 376 (149-2092) | 3 of 3 |
| R1 | peer | 3 | 39981 (39968-39982) | 39981 (39968-39982) | 0 | 38920 (37685-39246) | 38920 (37685-39246) | 1056 (744-2288) | 4 | 13 (10-13) | 255 (227-273) | 3 of 3 |
| R2 | client | 3 | 39819 (39777-39908) | 39819 (39777-39908) | 0 | 37557 (37394-37569) | 37557 (37394-37569) | 2403 (2364-2460) | 5 (4-5) | 13 (13-14) | 563 (312-591) | 3 of 3 |
| R2 | peer | 3 | 39910 (39627-39926) | 39910 (39627-39926) | 0 | 37998 (36568-38264) | 37998 (36568-38264) | 1620 (1590-3356) | 5 | 15 (13-18) | 261 (258-3641) | 3 of 3 |
| R3 | client | 3 | 39740 (39733-39874) | 39740 (39733-39874) | 0 | 38343 (37354-38890) | 38343 (37354-38890) | 1276 (920-2545) | 5 (4-5) | 14 (12-15) | 3417 (1073-10516) | 3 of 3 |
| R3 | peer | 3 | 37074 (36650-37683) | 37074 (36650-37683) | 0 | 34210 (33644-34851) | 34210 (33644-34851) | 2969 (2920-3299) | 6 (6-7) | 39 (39-40) | 2070 (1455-2429) | 3 of 3 |
| R4 | client | 3 | 39944 (39935-39981) | 39944 (39935-39981) | 0 | 38325 (36150-38928) | 38325 (36150-38928) | 1653 (1041-3770) | 4 | 12 (12-13) | 362 (192-1317) | 3 of 3 |
| R4 | peer | 3 | 39955 (39853-39980) | 39955 (39853-39980) | 0 | 37357 (37307-38116) | 37357 (37307-38116) | 2408 (1860-2671) | 4 | 13 (13-15) | 323 (261-1049) | 3 of 3 |
| R5 | client | 3 | 39872 (39863-39918) | 39872 (39863-39918) | 0 | 38036 (36801-38881) | 38036 (36801-38881) | 1810 (992-3064) | 5 (4-5) | 15 (12-16) | 236 (185-1047) | 3 of 3 |
| R5 | peer | 3 | 39948 (39924-39971) | 39948 (39924-39971) | 0 | 38588 (38452-39097) | 38588 (38452-39097) | 1396 (869-1509) | 5 (4-5) | 13 (13-15) | 386 (272-1546) | 3 of 3 |

#### S1

| row | mode | runs | block ok | block delivered | block lost | drop ok | drop delivered | drop lost | block wait p50 us | block wait p99 us | block wait max us | fill ms | session kept |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| P | client | 3 | 50284 (50263-50632) | 50284 (50263-50632) | 0 | 47910 (47844-48639) | 47910 (47844-48639) | 29707 (2678-30425) | 5 | 15 (13-15) | 2806223 (2804773-2809267) | 1349 (1345-1375) | 3 of 3 |
| P | peer | 3 | 139906 (138804-139914) | 50267 (49988-50339) | 89575 (88816-89639) | 139900 (138808-139934) | 50201 (49935-50235) | 89665 (88873-89733) | 2 | 13 (11-21) | 485 (402-15187) | - | 3 of 3 |
| R0 | client | 3 | 50173 (50045-50324) | 50173 (50045-50324) | 0 | 48321 (45759-48528) | 48321 (45759-48528) | 4527 (1493-29864) | 4 | 14 (13-15) | 2806190 (2805181-2806981) | 1344 (1325-1347) | 3 of 3 |
| R0 | peer | 3 | 50050 (50030-50120) | 50050 (50030-50120) | 0 | 48731 (48168-48783) | 48731 (48168-48783) | 1896 (1308-29118) | 4 | 14 (12-16) | 2806120 (2802443-2809964) | 1328 (1326-1338) | 3 of 3 |
| R1 | client | 3 | 50283 (50088-68247) | 50088 (47499-50283) | 0 (0-20748) | 47786 (46648-67154) | 46648 (46422-47786) | 3615 (2277-31846) | 4 (2-4) | 13 (12-14) | 2807388 (1001024-2810276) | 1334 (1325-1346) | 3 of 3 |
| R1 | peer | 3 | 50164 (50038-68269) | 50038 (47542-50164) | 0 (0-20727) | 48681 (47798-67408) | 47798 (46672-48681) | 2314 (1440-31600) | 4 (2-4) | 11 (10-12) | 2803327 (1000503-2809391) | 1326 (1324-1334) | 3 of 3 |
| R2 | client | 3 | 50182 (50132-50196) | 50182 (50132-50196) | 0 | 48287 (47015-48410) | 48287 (47015-48410) | 3120 (1729-29928) | 4 (3-4) | 13 (12-14) | 2806116 (2802203-2808310) | 1337 (1327-1338) | 3 of 3 |
| R2 | peer | 3 | 50105 (50018-50136) | 50105 (50018-50136) | 0 | 47437 (46710-48890) | 47437 (46710-48890) | 30670 (1244-31224) | 4 (3-4) | 12 (11-15) | 2803154 (2800736-2806920) | 1329 (1328-1347) | 3 of 3 |
| R3 | client | 3 | 50068 (49954-50956) | 50068 (49954-50954) | 0 (0-2) | 48690 (44584-48829) | 48690 (44584-48829) | 5362 (1230-30283) | 3 (3-4) | 14 (11-15) | 2801889 (1001014-2802715) | 1317 (1316-1406) | 3 of 3 |
| R3 | peer | 3 | 47488 (35432-50082) | 47488 (35432-50080) | 0 (0-2) | 44164 (33423-47269) | 44164 (33423-47269) | 3357 (2362-30597) | 5 | 39 (23-164) | 2809856 (1000996-2812315) | 1443 (1381-1870) | 3 of 3 |
| R4 | client | 3 | 50133 (50124-50838) | 50133 (50124-50838) | 0 | 48772 (47982-48947) | 48772 (47982-48947) | 1351 (1186-30859) | 4 (3-4) | 11 (11-12) | 2808171 (2802823-2810084) | 1327 (1326-1397) | 3 of 3 |
| R4 | peer | 3 | 50211 (50048-50611) | 50211 (50048-50611) | 0 | 48588 (48320-49149) | 48588 (48320-49149) | 29860 (29007-30079) | 3 (3-4) | 11 (10-12) | 2804373 (2801145-2809593) | 1327 (1326-1375) | 3 of 3 |
| R5 | client | 3 | 50051 (49972-50173) | 50051 (49972-50173) | 0 | 48676 (48018-48834) | 48676 (48018-48834) | 29266 (2000-29363) | 4 (3-4) | 13 (13-14) | 2809449 (2804102-2810083) | 1327 (1325-1336) | 3 of 3 |
| R5 | peer | 3 | 50204 (49501-50447) | 50204 (49501-50447) | 0 | 47414 (46134-49160) | 47414 (46134-49160) | 4425 (1097-30494) | 4 | 14 (13-15) | 2805089 (2804938-2806574) | 1366 (1349-1439) | 3 of 3 |

#### S2

| row | mode | runs | block ok | block delivered | block lost | drop ok | drop delivered | drop lost | block wait p50 us | block wait p99 us | block wait max us | fill ms | session kept |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| P | client | 3 | 50274 (50261-50365) | 50274 (50261-50365) | 0 | 48098 (47313-49530) | 48098 (47313-49530) | 75287 (719-75870) | 5 | 13 (13-17) | 7305145 (7305100-7309873) | 1345 (1335-1347) | 3 of 3 |
| P | peer | 3 | 139946 (139928-139974) | 50244 (20361-50318) | 89610 (0-89730) | 139976 (139918-139982) | 50158 (20415-50238) | 89738 (0-89760) | 2 | 12 (8-12) | 235 (76-289) | - | 2 of 3 |
| R0 | client | 3 | 50267 (50104-73141) | 50104 (40157-50267) | 0 (0-32984) | 47943 (47450-72247) | 47449 (39260-47942) | 25722 (25189-83892) | 4 (1-5) | 13 (11-14) | 7300983 (5004191-7309611) | 1327 (1324-1336) | 3 of 3 |
| R0 | peer | 3 | 50505 (50210-73548) | 50210 (40428-50505) | 0 (0-33120) | 47580 (46554-71999) | 46553 (38891-47579) | 26656 (25917-84638) | 4 (2-5) | 13 (10-14) | 7309525 (5004611-7310169) | 1366 (1335-1367) | 3 of 3 |
| R1 | client | 3 | 113005 (63168-113391) | 40082 (40055-43155) | 72950 (20013-73309) | 109190 (61969-111925) | 38977 (36281-41956) | 84486 (31170-86714) | 1 (1-2) | 10 (9-11) | 1001020 (1000621-6005190) | 1326 (1315-1355) | 3 of 3 |
| R1 | peer | 3 | 61606 (52758-94529) | 37432 (31415-42047) | 19559 (15326-63114) | 60238 (50771-92443) | 35318 (29153-40610) | 31130 (26456-74856) | 2 (1-4) | 54 (19-83) | 6005381 (1000569-6006296) | 1632 (1316-1736) | 3 of 3 |
| R2 | client | 3 | 50109 (50069-50158) | 50109 (50068-50156) | 1 (0-2) | 49265 (47961-49273) | 49265 (47960-49273) | 51002 (25147-73509) | 4 (3-4) | 11 (10-13) | 5004840 (5004077-7307164) | 1325 (1314-1326) | 3 of 3 |
| R2 | peer | 3 | 50098 (50036-50211) | 50098 (50035-50210) | 1 (0-1) | 47213 (46659-47520) | 47212 (46659-47520) | 75536 (25762-76002) | 5 (4-5) | 15 (14-16) | 5005146 (5005022-7302334) | 1337 (1327-1359) | 3 of 3 |
| R3 | client | 3 | 49977 (49885-49983) | 49970 (49883-49976) | 7 (2-7) | 46394 (46076-48345) | 46394 (46076-48344) | 76337 (24413-76694) | 5 (4-5) | 15 (14-16) | 1001030 (1001012-6005142) | 1330 (1325-1355) | 3 of 3 |
| R3 | peer | 3 | 48703 (47803-49770) | 48696 (47796-49763) | 7 | 45774 (44818-47188) | 45774 (44818-47188) | 74661 (72572-75142) | 5 | 27 (21-34) | 1001175 (1001124-1003962) | 1372 (1358-1618) | 3 of 3 |
| R4 | client | 3 | 50165 (50145-72743) | 50145 (39941-50165) | 0 (0-32802) | 49465 (47309-70175) | 47308 (37334-49464) | 23666 (2873-85464) | 3 (1-3) | 13 (9-13) | 7306785 (5004294-7307935) | 1324 (1323-1327) | 3 of 3 |
| R4 | peer | 3 | 73008 (50055-73160) | 40153 (39977-50055) | 33007 (0-33031) | 72079 (49554-72360) | 39329 (39055-49553) | 83891 (23489-83896) | 1 (1-3) | 11 (7-11) | 5004816 (5004163-7305579) | 1314 (1314-1329) | 3 of 3 |
| R5 | client | 3 | 50602 (50190-73763) | 50190 (40825-50602) | 0 (0-32938) | 48993 (48843-70225) | 48842 (37299-48992) | 24783 (24276-86071) | 4 (1-4) | 11 (11-13) | 7304321 (5005028-7309425) | 1375 (1335-1393) | 3 of 3 |
| R5 | peer | 3 | 72995 (50110-73173) | 40104 (40040-50110) | 32955 (0-33069) | 71910 (49359-72660) | 39590 (38942-49358) | 83603 (23709-84042) | 1 (1-5) | 11 (8-12) | 5004686 (5004238-7303599) | 1323 (1316-1326) | 3 of 3 |

#### S3

| row | mode | runs | block ok | block delivered | block lost | drop ok | drop delivered | drop lost | block wait p50 us | block wait p99 us | block wait max us | reconnect ms | peers back ms | rel lost | rel missed reported | session kept |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| P | client | 3 | 29820 (29479-29932) | 29820 (29478-29932) | 49970 (48312-50059) | 26524 (26462-27145) | 26523 (26461-27144) | 53403 (50666-53458) | 2 (2-3) | 18 (13-20) | 2462 (1604-3045) | 5092 (5056-5099) | 5014 (5009-5014) | 52701 (51104-53519) | 52701 (51104-53519) | 3 of 3 |
| P | peer | 3 | 79915 (79893-79961) | 19994 (19964-19995) | 0 | 79923 (79905-79938) | 19994 (19987-19996) | 0 | 1 | 13 (10-14) | 232 (81-324) | - | - | 59963 (59955-59984) | 0 | 0 of 3 |
| R0 | client | 3 | 79890 (79644-79923) | 79876 (79629-79908) | 15 (14-15) | 73052 (71562-73620) | 73038 (71547-73605) | 6850 (6291-8160) | 5 | 15 (14-16) | 1043 (542-1820) | 20 | - | 8436 (7901-9647) | 8436 (7888-9647) | 3 of 3 |
| R0 | peer | 3 | 79768 (79661-79773) | 79752 (79646-79755) | 16 (15-18) | 72223 (66401-73408) | 72209 (66385-73391) | 7362 (6395-13359) | 5 | 17 (16-18) | 1130 (1080-1214) | 20 | - | 9162 (7203-9358) | 9162 (7203-9358) | 3 of 3 |
| R1 | client | 3 | 79887 (79864-79928) | 79871 (79849-79914) | 15 (14-16) | 69563 (67967-75447) | 69548 (67952-75433) | 10331 (4502-11893) | 5 (4-5) | 15 (15-18) | 295 (294-1983) | 20 | - | 9113 (7280-10510) | 9113 (7280-10510) | 3 of 3 |
| R1 | peer | 3 | 63844 (61315-78075) | 63825 (61299-78062) | 16 (13-19) | 55233 (51873-69108) | 55214 (51857-69094) | 10336 (9209-11141) | 7 (5-7) | 165 (20-181) | 13132 (2992-22695) | 20 | - | 9821 (9460-10294) | 9821 (9460-10294) | 3 of 3 |
| R2 | client | 3 | 79800 (79651-79907) | 79785 (79634-79892) | 15 (15-17) | 72026 (68963-72221) | 72011 (68947-72203) | 7816 (7565-10982) | 5 | 15 (15-16) | 1121 (288-1795) | 20 | - | 9591 (7082-12962) | 9589 (7082-12962) | 3 of 3 |
| R2 | peer | 3 | 79859 (77751-79934) | 79844 (77736-79917) | 15 (15-17) | 67904 (66807-75883) | 67889 (66790-75868) | 9948 (4084-13166) | 4 (4-5) | 16 (12-24) | 1030 (305-6923) | 20 | - | 9632 (9203-10715) | 9632 (9203-10715) | 3 of 3 |
| R3 | client | 3 | 79598 (70958-79781) | 79584 (70942-79765) | 16 (14-16) | 71714 (60472-74997) | 71700 (60456-74982) | 7873 (4848-10933) | 5 (5-7) | 17 (16-53) | 1214 (328-2404) | 20 | - | 10928 (9791-11472) | 10928 (9791-11472) | 3 of 3 |
| R3 | peer | 3 | 79872 (79323-79924) | 79855 (79309-79910) | 14 (14-17) | 73253 (68566-74623) | 73236 (68552-74608) | 6416 (5336-10769) | 5 (3-5) | 14 (12-22) | 388 (259-1280) | 20 | - | 5282 (3268-9607) | 5282 (3268-9606) | 3 of 3 |
| R4 | client | 3 | 79821 (79761-79908) | 79807 (79745-79893) | 15 (14-16) | 71564 (68943-72519) | 71549 (68928-72504) | 8325 (7422-10955) | 4 (4-5) | 14 (14-17) | 843 (375-1319) | 20 | - | 6830 (5970-10377) | 6830 (5970-10377) | 3 of 3 |
| R4 | peer | 3 | 79814 (79738-79916) | 79800 (79724-79901) | 14 (14-15) | 68777 (67023-73599) | 68762 (67008-73584) | 11159 (6315-12816) | 5 (4-5) | 16 (14-17) | 298 (269-1143) | 20 | - | 7294 (5848-10856) | 7292 (5848-10856) | 3 of 3 |
| R5 | client | 3 | 79427 (79364-79654) | 79425 (79342-79639) | 15 (2-22) | 71344 (68420-71625) | 71329 (68406-71603) | 8477 (8075-11191) | 5 | 17 (16-18) | 3035 (2873-3394) | 20 | - | 7754 (7523-12209) | 7754 (7523-12209) | 3 of 3 |
| R5 | peer | 3 | 79911 (79887-79927) | 79897 (79873-79911) | 14 (14-16) | 72293 (70790-75069) | 72279 (70777-75054) | 7632 (4911-9112) | 4 (4-5) | 15 (14-15) | 418 (275-507) | 20 | - | 8910 (8814-9469) | 8910 (8812-9469) | 3 of 3 |

#### S4

| row | mode | runs | block ok | block delivered | block lost | drop ok | drop delivered | drop lost | block wait p50 us | block wait p99 us | block wait max us | 2nd sub drop64 delivered | 2nd sub drop64 lost | session kept |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| P | peer | 3 | 49947 (49919-49951) | 40099 (40080-40111) | 9840 (9839-9848) | 49937 (49907-49939) | 40092 (40070-40116) | 9837 (9821-9847) | 6 | 19 (18-20) | 719 (251-1216) | 49937 (49907-49939) | 0 | 3 of 3 |
| R0 | peer | 0 (3 error) | - | - | - | - | - | - | - | - | - | - | - | 0 of 0 |
| R1 | peer | 0 (3 error) | - | - | - | - | - | - | - | - | - | - | - | 0 of 0 |
| R2 | peer | 0 (3 error) | - | - | - | - | - | - | - | - | - | - | - | 0 of 0 |
| R3 | peer | 0 (3 error) | - | - | - | - | - | - | - | - | - | - | - | 0 of 0 |
| R4 | peer | 0 (3 error) | - | - | - | - | - | - | - | - | - | - | - | 0 of 0 |
| R5 | peer | 0 (3 error) | - | - | - | - | - | - | - | - | - | - | - | 0 of 0 |

client mode: no run (a client session holds one transport, so the publisher cannot hold the second face S4 puts beside the stalled one)

#### S5

| row | mode | runs | rel sent | rel received | rel missed reported | rel lost | rel disorder | be received | be lost | be disorder | session kept |
|---|---|---|---|---|---|---|---|---|---|---|---|
| P | peer | 3 | 39932 (39927-39987) | 6212 (5986-6388) | 33775 (33544-33941) | 33775 (33544-33941) | 0 | 6206 (6181-6355) | 33780 (33592-33806) | 0 | 3 of 3 |
| R0 | peer | 3 | 39939 (39928-39982) | 6040 (5922-6319) | 33899 (33663-34006) | 33899 (33663-34006) | 0 | 6124 (6122-6256) | 33751 (33704-33842) | 0 | 3 of 3 |
| R1 | peer | 3 | 39909 (39882-39953) | 6269 (6069-6366) | 33684 (33516-33840) | 33684 (33516-33840) | 0 | 6317 (5985-6332) | 33648 (33548-33956) | 0 | 3 of 3 |
| R2 | peer | 3 | 39779 (39409-39899) | 6139 (6102-6174) | 33640 (33307-33725) | 33640 (33307-33725) | 0 | 6049 (6008-6178) | 33693 (33250-33731) | 0 | 3 of 3 |
| R3 | peer | 3 | 39909 (39890-39923) | 6169 (6027-6240) | 33721 (33683-33882) | 33721 (33683-33882) | 0 | 6184 (6153-6420) | 33690 (33551-33748) | 0 | 3 of 3 |
| R4 | peer | 3 | 39986 (39984-40003) | 6432 (6269-6476) | 33554 (33527-33715) | 33554 (33527-33715) | 0 | 6376 (6145-6390) | 33607 (33592-33833) | 0 | 3 of 3 |
| R5 | peer | 3 | 40000 (39970-40002) | 6306 (6208-6339) | 33694 (33663-33762) | 33694 (33663-33762) | 0 | 6401 (6312-6522) | 33593 (33467-33668) | 0 | 3 of 3 |

client mode: no run (the group relay joins members of a multicast group, which only a peer joins)

#### Runs that could not be set up

- R0 peer S4 #1: R0 wz peer S4 #1: the publisher did not hold both subscribers within 10000 ms
- R0 peer S4 #2: R0 wz peer S4 #2: the publisher did not hold both subscribers within 10000 ms
- R0 peer S4 #3: R0 wz peer S4 #3: the publisher did not hold both subscribers within 10000 ms
- R1 peer S4 #1: R1 wz peer S4 #1: the publisher did not hold both subscribers within 10000 ms
- R1 peer S4 #2: R1 wz peer S4 #2: the publisher did not hold both subscribers within 10000 ms
- R1 peer S4 #3: R1 wz peer S4 #3: the publisher did not hold both subscribers within 10000 ms
- R2 peer S4 #1: R2 wz peer S4 #1: the publisher did not hold both subscribers within 10000 ms
- R2 peer S4 #2: R2 wz peer S4 #2: the publisher did not hold both subscribers within 10000 ms
- R2 peer S4 #3: R2 wz peer S4 #3: the publisher did not hold both subscribers within 10000 ms
- R3 peer S4 #1: R3 wz peer S4 #1: the publisher did not hold both subscribers within 10000 ms
- R3 peer S4 #2: R3 wz peer S4 #2: the publisher did not hold both subscribers within 10000 ms
- R3 peer S4 #3: R3 wz peer S4 #3: the publisher did not hold both subscribers within 10000 ms
- R4 peer S4 #1: R4 wz peer S4 #1: the publisher did not hold both subscribers within 10000 ms
- R4 peer S4 #2: R4 wz peer S4 #2: the publisher did not hold both subscribers within 10000 ms
- R4 peer S4 #3: R4 wz peer S4 #3: the publisher did not hold both subscribers within 10000 ms
- R5 peer S4 #1: R5 wz peer S4 #1: the publisher did not hold both subscribers within 10000 ms
- R5 peer S4 #2: R5 wz peer S4 #2: the publisher did not hold both subscribers within 10000 ms
- R5 peer S4 #3: R5 wz peer S4 #3: the publisher did not hold both subscribers within 10000 ms
