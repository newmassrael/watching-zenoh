# The pinned host C compiler of the measurements

Status: reference, 2026-12-18.

The runs that build C, or link through `cc`, and read what they built against a reference, a
receipt or a baseline build with one compiler on every machine: the GCC release
`scripts/toolchain/cc/pin.json` pins (GCC 13.3.0 with binutils 2.42, built from the GNU source
releases with upstream's defaults by `scripts/toolchain/cc/install.sh`). bx builds it into its
tool store and lays it at `~/.local/gcc/<version>` (bx.toml `[platform.linux.tools.cc]`).

## 1. Why

A reading of these runs is a reading of the compiler as much as of the code. Before the pin each
run used the machine's own `cc`: a distribution's release with its patches and its configured
defaults (default PIE, stack protector, fortified sources on Ubuntu), different from machine to
machine and told apart only by a version line in a record. Two readings of one tree on two machines
could differ by the compiler alone.

## 2. How a run is given it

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
| the zenoh-pico comparison and the measurements (perf, parity, opprofile, opcount, fan-in, the arms of a landing's pair) | `scripts/pico-compare.sh`, every mode but `selftest` and `subprofile-calls`; `opcount-pair`, whose two arms one run builds and counts, and `package-plan`, whose plan is an order of functions and no figure, take the machine's own compiler where the pinned one is absent | `pico-compare.sh` |
| the AP matrix | `scripts/host-bench/ap_matrix.py build` and `run` | `ap_matrix.py` |
| the manifest of a machine's install (below) | `scripts/lib/cc_manifest.py --pinned`, `--digest --pinned` | `cc_manifest.py --pinned`, `cc_manifest.py --digest --pinned` |

## 3. The same bytes on every machine

A reading pairs with a reading of another machine only when the two compilers are the same bytes:
the fingerprint of a size receipt holds the digests of the files the C driver links
(`scripts/lib/build_tools.py`). On 2026-12-18 three machines held three different `libgcc.a`,
`bin/ld` and `bin/cc` under one tool key (their `crti.o`, `crtn.o` and `crtbeginS.o` alike), and
the size verdict refused about half of that day's pairs as built by different tools. The recipe
read the machine where an install must not. Each source, the line of `install.sh` before the
change that let it in, and what the recipe does now:

| what differed | where it came from | what the recipe does |
|---|---|---|
| the path of the work directory (`mktemp` under bx's scratch): the file names assertions print in `cc1`, `gcc` and `ld`, the DWARF names and `comp_dir` of `libgcc.a` and every library, `gcc -v`'s configure line, the machine description named in the plugin headers | `work=$(mktemp -d ...)`, and configure run by its absolute path (`"$work/gcc/configure"`, `"$work/binutils/configure"`) | every installed compilation maps the work directory to `/nonexistent/wz-cc/build` (`-ffile-prefix-map` in `CFLAGS`, `CXXFLAGS`, `CFLAGS_FOR_TARGET`, `CXXFLAGS_FOR_TARGET` and `BOOT_CFLAGS`, given through the environment and make, which `gcc -v` does not print); configure is run by a relative path |
| the prefix bx gives (under the account's home and the tool key): the driver's search paths, `ld`'s search directories and scripts, `auto-host.h`, the `.la` files | `--prefix="$prefix"` of both | both are configured for `/nonexistent/wz-cc/<version>` (Debian policy keeps `/nonexistent` absent; a machine that holds `/nonexistent/wz-cc` is refused, since GCC's build searches its tool directory there), installed under the work directory and copied to the prefix; both find their parts relative to where they lie, which the install holds (its `as` and `ld` are its own, and it compiles, links and runs a C and a C++ program) |
| the owner, mode and date of each archive member and the date of each archive index (`libgcc.a`, `libstdc++.a`, `libbfd.a`, ...) | the `ar` GCC's build ran was the installed binutils', whose release default is not deterministic | GCC's build, and the installed binutils' own, run a first binutils configured `--enable-deterministic-archives`, built for the build alone; the installed `ar` keeps the release's default (2026-12-11) |
| the machine's compiler: with `--disable-bootstrap` the installed `cc1`, `gcc`, `collect2` and `lto1` were what the machine's compiler built, and binutils too, with its version and its distribution's defaults (PIE, stack protector, fortified sources, CET); Ubuntu updates it (one workstation's `bin/ld` says `GCC: (Ubuntu 13.3.0-6ubuntu2~24.04.1)` in `.comment` while that machine's compiler is now `~24.04.2`) | `--disable-bootstrap`; binutils built first, by the machine's compiler | GCC is bootstrapped: the machine's compiler builds stage 1 alone, stage 3 is held to stage 2 by the build's own compare and builds the target libraries; the installed binutils is built by that GCC; libcc1 (gdb's compile plugin) and c++tools (the C++ module mapper server), which a bootstrap still builds with the machine's compiler, are not built (`--disable-libcc1`, `--disable-c++tools`) |
| optional libraries a machine may or may not hold: `cc1` and `lto1` linked `libzstd` where `libzstd-dev` is installed, and binutils links zstd, libdebuginfod and msgpack the same way | configure's probes | `--without-zstd` for both, `--without-debuginfod` and `--without-msgpack` for binutils (none is a package the declaration installs) |
| the triplet | `config.guess` on the machine | `--build` and `--host` `x86_64-pc-linux-gnu` |
| the build directory in the libtool files of binutils' libraries (`libbfd.la` lists `-L<work>/build-binutils/zlib`), which no compiler flag reaches | binutils installs libbfd, libopcodes, libctf and libsframe on a native build | `--disable-install-libbfd`: those libraries and their headers, for programs that link binutils, are not installed; the tools link them statically |
| the manuals: GCC regenerates its man pages with the machine's perl (Pod::Man 5.01 on one workstation, against the release's 4.14 pages), its info pages with the machine's `makeinfo` where there is one, and `install-info` writes the info directory | GCC's documentation rules | no manual is installed (`share/man`, `share/info`); `MAKEINFO=true` for every configure |
| the headers of `/usr/include` that `fixincludes` finds to fix, which are the machine's packages: one machine's `include-fixed` held `X11/Xw32defs.h`, `boost/predef/os/unix.h`, `nodejs/deps/uv` and `nss/secport.h`, another's neither, and both a fixed `pthread.h` and clang's headers | `fixincludes`, which GCC's build runs over the native system header directory | `--disable-fixincludes`: `include-fixed` holds GCC's own `limits.h` and `syslimits.h` alone, as a distribution's GCC ships it |
| `ar` and `ranlib` linked the machine's `libfl` where flex is installed | binutils' configure finds flex and links its library (`LEXLIB`) into `ar` and `ranlib`, though the release ships its scanners generated | both binutils are configured `LEX=:`, as on a machine without flex |
| the checksum `cc1` and `cc1plus` hold of their objects and of the line that links them (a precompiled header is accepted by the compiler of the same checksum): that line names the previous stage's driver and its `-B` and `-L` under the work directory | GCC's `checksum-options` rule (`gcc/Makefile.in`) | the unpacked `Makefile.in` writes that line with the work directory mapped to `/nonexistent/wz-cc/build`, as the compilations map it |
| what the run carries: the umask, the locale, the time zone, the time, and `CC`, `CFLAGS`, `MAKEFLAGS` and the other variables that reach a compilation or a make | inherited | `umask 022`, `LC_ALL=C`, `TZ=UTC`, `SOURCE_DATE_EPOCH` (GCC 13.3.0's release date), and those variables unset |

What stays the machine's: the C library and the kernel headers. glibc's start files are linked into
every program, and libstdc++ and libsanitizer are configured against both. Two machines of one distribution release and update level hold the same
ones; a size receipt names the C library's version (`FP glibc`) beside the digests.

**Held on every install.** Before it copies anything to the prefix, `install.sh` refuses an install
in which any file names the work directory, the prefix or the home (in its bytes, or in its debug
strings, which the assembler compresses and `readelf -z` reads), any archive member or index has an
owner, a mode or a date, any link names an absolute path, any `.comment` line is not the one this
GCC writes or one of the C library's start files (a distribution's compiler writes its own), or any
program or library needs a shared library that is neither the C library's nor one the install holds.
It names every finding at once. These find a source of difference on one machine; whether two machines agree
is the manifest's to say.

**Comparing two installs.** `scripts/lib/cc_manifest.py` writes one line a path of an install, the
kind, whether the owner may run it, its SHA-256 or link target, and the path (times, owner and the
rest of the mode are the copy's: bx makes a finished entry read-only). On each machine,
`python3 scripts/lib/cc_manifest.py --pinned > <machine>.manifest` (or `--digest --pinned`, one
line); then `python3 scripts/lib/cc_manifest.py --compare a.manifest b.manifest` exits 0 when they
are the same and 1 with each path that differs, which names what is still read from the machine.
To build the recipe itself on a machine instead of reading its tool store, `bx --host <machine>
--command cc-repro` (bx.toml, `scripts/toolchain/cc/repro.sh`) installs it under a directory of
the run's own and brings back `target/cc-repro/manifest` and its digest, for `--compare` against
another machine's. It declares the memory it sizes its jobs to, so bx grants it that range.

## 4. What is read again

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
- **Receipts of a compiler built before it installed the same bytes everywhere** name the digests
  of that machine's `libgcc.a`, which no install since holds, so they pair with no receipt made
  after: the first verdict after the change builds both sides again.

## 5. Not yet under the pin

The cost gate's lane and the size ledger's check and landing grade rows (`deploy/pico_host_ceiling.json`,
`deploy/size_ledger.json`) that hosted jobs read too, and no hosted job holds the pinned compiler
yet. They go on with the compiler of the machine or image that runs them, which each row states, until
the hosted job (or the build image, docs/build-image.md) holds the same entry.

A size verdict builds its base and its head as products of the commit it runs from (bx.toml
`[actions.size-*]`), so both are placed and built under that commit's declaration and pin, whatever
the base's own declaration says. The Windows build of the pico C library is linked by its own
toolchain and asks for none.
