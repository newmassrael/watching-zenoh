# A config writes what it holds, not its bounds

Status: reference, 2026-12-02.

Why `ConfigEntries` (`crates/wz-capi-pico/src/config.rs`) writes only the rows and text it holds,
and what reading found the cost.

## 1. Reading

`scripts/pico-compare.sh` (opprofile open, tcp, arm W the pico ABI library on the cooperative
engine without `std`) read z_open at 37,903 Ir a call at `fa699854a4` and 55,220 at
`6b79f443e3`. The landing between them keeps in the pico preset only the bounds zenoh-pico has
itself (owner decision of 2026-12-01), so 37 wz-own limits take their default in that build. The
new cost is one function, `__memset_avx2_unaligned_erms`, 17,009 Ir a call, absent before.

Its callers (`callgrind_annotate --inclusive=yes --tree=caller` of the run's `open-W-120`):
`z_config_default` 2,016,240 Ir over 120 calls, 16,802 a call; every other caller under 100 a call,
the same in both runs. The probe makes the config of each open, so the open's cell carries it.

## 2. Cause

`ConfigEntries` (`crates/wz-capi-pico/src/config.rs`) is a table of `CONFIG_ENTRIES` rows and a
text of `CONFIG_TEXT_BYTES` bytes, laid in a slot of the process pool of configs. Its
`write_empty` wrote both whole: the rows as empty rows and the text as zeros. The preset held
`CONFIG_TEXT_BYTES` at 256 and `CONFIG_ENTRIES` at 8; at the build's defaults they are 16,384 and
32, so each `z_config_default` wrote 16,384 + 384 bytes (a `rep stosb`, one Ir a byte) for a
config that then holds a mode and an endpoint, a few dozen bytes. `write_copy` (`z_config_clone`)
copied the whole table the same way. Writing it also made every page of the slot resident.

Nothing reads the zeros: a read finds a key among the rows before `held`, and a value's bytes lie
before `end`.

## 3. Structure

The rows and the text are `MaybeUninit` storage written as it is taken, as `PinnedCalls`
(`crates/wz-session-core/src/bounded.rs`) keeps its rows:

- an empty table writes its two counts and nothing else;
- an insert writes its row and its value past every value held, as it did;
- a copy writes the rows its source holds and the text before the source's `end`, then the counts;
- every read goes through the rows before `held` and the text before `end`, the storage the
  table's invariant says is written.

The bounds stay the build's values; what a config costs is what it holds, as zenoh-pico's config,
which allocates each value at its own length. Relying on the pool's pages being handed zeroed was
not taken: a slot is given back and taken again, so a second config would find the first's bytes.

## 4. What holds it

Two tests of `config.rs` lay a table over a place whose every byte is a known pattern: an empty
table and an insert leave the rows past `held` and the text past `end` reading as the pattern,
and a copy leaves the copy's own pattern there, not its source's. A zeroing or a whole copy turns
each red.

## 5. Expected effect

The open's cell loses the memset of the config, about 16,800 Ir a call: about 38,400 against
zenoh-pico's 50,045. Of a config's slot (about 16.9 KiB at the defaults) only the pages its counts
and values reach become resident, one or two of its five, which the resident-set cell
(`PERF_SMAPS=1`) reads.
