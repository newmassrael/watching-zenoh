# Congestion and reliability policies: what each does to a pico program, in numbers

This note designs the measurement that turns the session policies of
`deploy/wz-config.toml` that act on a full, stalled or cut link into numbers:
for each combination of their values and each fault, what a pico program's puts
answer, what arrives, what is lost and where, how long a blocking put waits,
whether the session survives and how long a re-dial takes. The table it
produces is the evidence a deployment chooses its values from. Until the table
lands, the register carries `debt-congestion-reliability-policies-unmeasured`.

The subject is the release form of the pico C library: the cooperative engine
(`WZ_PICO_ENGINE=coop`, built by `wz_config.py --build-cargo-args coop`) at the
reference header arm. There are two controls. The first is every policy at its
default, which is the `upstream` profile and zenoh-pico's behaviour. The second
is the real zenoh-pico 1.10.2 under the same harness. A policy's effect is the
difference from the first control. The second control checks that the harness
measures a library and not itself.

## The policies, and the fault each one acts on

| policy | values measured | acts on | engine reach on the release library |
|---|---|---|---|
| `tx-no-progress-deadline` | off, on | a blocking put on a link that takes nothing for `TX_NO_PROGRESS_WINDOW_US` (1 s) | decided in `wz-session-core/src/tx_deadline.rs`. Whether the release library's blocking send goes through it is not settled by reading the code, so S1 measures it |
| `tx-expiry-keeps-session` | off, on | a blocking put that finds no room before its deadline (`wait_before_close`, 5 s, or the window above) | the same module; S2 measures it |
| `held-publish-drop` | held-faces, every-face | a droppable put while a blocking send on another face holds the session | the cooperative engine only (`wz-capi-coop/src/arena.rs`) |
| `reliable-gap-reconnect` | off, always | a forward jump of the reliable channel's sequence number | the gate is in the shared drive (`wz-session-core/src/drive.rs` `refuse_by_sn`). The help says only the tokio engine reconnects; the table measures what the release library does after the link ends |
| `publisher-admission-retry` | off | a put no link has room for | not reachable: the cooperative engine refuses a publish that states a retry, and the pico ABI has no door to state one. Registered as `debt-coop-reads-no-retry-or-gap-reconnect` |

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
| P | the real zenoh-pico 1.10.2 (no policy applies) |

A row is one build of the library, with its values given to the build as
`WZ_POLICY_<NAME>=<value>`. This is how a Kconfig preset states them
(`wz_config.py --resolve-env`). Each build has a target directory of its own.

## How it runs

- `crates/wz-integration-tests/tests/it/files/pico_link_policy_effects.rs`: an ignored measurement. It takes the library to measure from `WZ_LINK_POLICY_CDYLIB` and its row name from `WZ_LINK_POLICY_ROW`, runs every scenario in both modes, and writes one JSON line per run to `WZ_LINK_POLICY_OUT`. It holds no verdict beyond the control: a P run that does not complete means the harness cannot carry the measurement.
- The probe and the relays move out of `pico_link_qos_on_wz_capi.rs` into a module both files use. The probe program gains the per-put wait record and the seen-bitmap, and its existing commands keep their output.
- `scripts/measure-link-policies.sh` builds each row's library, runs the measurement once per row, and prints the table with `scripts/lib/link_policy_table.py`. It runs as one `bx` command, on a host `bx` chooses at that moment.
- The table lands in this note with the command that reproduced it, the host and the commit. Its ledger round closes `debt-congestion-reliability-policies-unmeasured`.

## Results

None yet. This section receives the table.
