# The pinned host C compiler of the measurements

The runs that build C, or link through `cc`, and read what they built against a reference, a
receipt or a baseline build with one compiler on every machine: the release
`scripts/toolchain/cc/pin.json` pins (GCC 13.3.0 with binutils 2.42, built from the GNU source
releases with upstream's defaults by `scripts/toolchain/cc/install.sh`). bx builds it into its
tool store and lays it at `~/.local/gcc/<version>` (bx.toml `[platform.linux.tools.cc]`).

## Why

A reading of these runs is a reading of the compiler as much as of the code. Before the pin each
run used the machine's own `cc`: a distribution's release with its patches and its configured
defaults (default PIE, stack protector, fortified sources on Ubuntu), different from machine to
machine and told apart only by a version line in a record. Two readings of one tree on two machines
could differ by the compiler alone.

## How a run is given it

`scripts/lib/pinned_cc.py` is the one place that chooses it. It reads the entry's place from the
pin, checks that its `cc` says the pinned version, and gives the run the entry's `bin` first on
PATH, with `CC` and `CXX` naming its `cc` and `c++`. Every program the run starts then finds the
pinned compiler: a `cc` a script calls by name, cargo's linker `cc`, cmake, a build script's C
compiler, and the pinned `ld`, `ld.bfd` and `as`, which are in the same directory. bx itself tells
a run nothing of where a tool is, so the place is read from the pin and not written in each script.

A machine without the compiler, or whose entry says another version, is refused by name, with the
path and how bx builds it (`bx --prepare-tools`, or `bx-provision <host> --tree <checkout>
--apply`). It is never given the machine's `cc` instead: that reading would stand beside the
others as if it were one of them.

The runs that ask for it, and the declaration's `needed_by` that places them on a machine that
holds it:

| run | where it asks | `needed_by` |
|---|---|---|
| the size verdict's images of the cost gate (nostd, pdef, api) | `scripts/lib/size_image.py`, the program of the products `size-nostd`, `size-pdef` and `size-api`, which the verdict's commit drives, so a base older than the pin is built with it too; the actions declare the tool `cc` | `size_image.py build nostd`, `... pdef`, `... api` |
| the size ledger's explanation | `scripts/size-explain.sh --here` | `size-explain.sh` |
| the zenoh-pico comparison and the measurements (perf, parity, opprofile, opcount, fan-in, the arms of a landing's pair) | `scripts/pico-compare.sh`, every mode but `selftest` and `subprofile-calls` | `pico-compare.sh` |
| the AP matrix | `scripts/host-bench/ap_matrix.py build` and `run` | `ap_matrix.py` |

## What is read again

A reading made with the pinned compiler is not comparable with one made before it, and is not
compared with one:

- **Size verdict receipts.** The fingerprint of a receipt names the C driver, the linkers and the
  start files, so a receipt built after the pin pairs with no receipt built before it: the first
  verdict after the pin builds both sides again under the pinned compiler.
- **Measurement baselines.** The perf matrix, the parity, the instruction counts, the fan-in and
  the AP matrix were read with each machine's `cc`. Their tables and the readings of landings
  before the pin are read again under the pinned compiler before a new reading is judged against
  them; an opprofile run's record names its compiler (`cc=`).
- **Explanations of the size ledger** made before the pin read the machine's `cc`.

## Not yet under the pin

The cost gate's lane and the size ledger's check and landing grade rows (`deploy/pico_host_ceiling.json`,
`deploy/size_ledger.json`) that hosted jobs read too, and no hosted job holds the pinned compiler
yet. They go on with the compiler of the machine or image that runs them, which each row states, until
the hosted job (or the build image, docs/build-image.md) holds the same entry.

A size verdict builds its base and its head as products of the commit it runs from (bx.toml
`[actions.size-*]`), so both are placed and built under that commit's declaration and pin, whatever
the base's own declaration says. The release DLL is linked by its own toolchain and asks for none.
