#!/usr/bin/env bash
# install.sh PREFIX [SCRATCH]: the host C and C++ compiler that pin.json (beside this script) pins, put whole at PREFIX.
#
# binutils (as, ld and the rest) is built first and GCC after it, both configured for PREFIX and installed under the
# work directory (DESTDIR), so the compiler finds its own assembler and linker in PREFIX/x86_64-pc-linux-gnu/bin
# wherever the prefix lies and no path of the build is left in either. GCC builds gmp, mpfr, mpc and isl in its tree.
# The m4 gmp's configure runs is built before both from its pinned release into the work directory, put on PATH for
# GCC's build only, and is no part of PREFIX: a tool a build step runs is pinned as the sources are, not the machine's.
# The compiler pins a release and nothing of how a build uses it: both are configured with the releases' defaults
# (no default PIE, stack protector, hash style, build id or deterministic archive), and what a build needs of those
# its own definition says (2026-12-11). What is configured is where it finds the machine's libraries (multiarch,
# the machine's layout), the languages (C, C++) and what it does not build (bootstrap, multilib, NLS, gdb, gold).
# Nothing fetched is used before its sha256 is the one pin.json names. The result is asked its version (held to
# "says"), made to compile, link and run a C and a C++ program, and made to say that its as and ld are its own; only
# then is it copied to PREFIX, so PREFIX holds a whole compiler or nothing new. PREFIX/bin holds cc (a link to gcc)
# and c++ (GCC's own), which a run puts first on PATH.
#
# Each repository that pins the compiler runs it as its bx declaration's [tools.cc]
# (install = "bash scripts/toolchain/cc/install.sh {prefix} {scratch}") with the same inputs, so bx's tool store
# builds it once a machine. The C library and the kernel headers it compiles against are the machine's.
#
# What it needs and does not install: curl, sha256sum, tar, xz, bzip2, gzip, make, python3 (to read pin.json),
# and a C and C++ compiler to build with (the machine's). Exit 0, or 1 naming what failed.
set -euo pipefail
prefix=${1:?usage: install.sh PREFIX [SCRATCH]}
scratch_root=${2:-}
here=$(cd "$(dirname "$0")" && pwd)
pin="$here/pin.json"
refuse() { echo "install.sh (cc): $*" >&2; exit 1; }
[ "$(uname -s)-$(uname -m)" = Linux-x86_64 ] || refuse "the pin is for Linux x86-64; this is $(uname -s)-$(uname -m)"
for t in curl sha256sum tar xz bzip2 gzip make python3 cc c++; do
  command -v "$t" > /dev/null || refuse "no $t"
done
read_pin() { python3 -I -c 'import json, sys; print(json.load(open(sys.argv[1]))[sys.argv[2]])' "$pin" "$1"; }
version=$(read_pin version)
says=$(read_pin says)
says=${says//\{version\}/$version}
work=$(mktemp -d ${scratch_root:+-p "$scratch_root"})
trap 'rm -rf -- "$work"' EXIT

# Each source, fetched, held to its digest, and unpacked at its place under the work directory, in pin.json's order.
python3 -I -c '
import json, sys
for s in json.load(open(sys.argv[1]))["sources"]:
    print("\t".join((s["url"], s["sha256"], s["into"])))' "$pin" > "$work/sources.tsv"
mkdir -p "$work/fetched"
while IFS=$'\t' read -r url sha256 into; do
  archive="$work/fetched/${url##*/}"
  curl -fsSL --retry 3 -o "$archive" "$url" || refuse "cannot fetch $url"
  echo "$sha256  $archive" | sha256sum --quiet -c - || refuse "$url is not the release pin.json names"
  mkdir -p "$work/$into"
  tar xf "$archive" -C "$work/$into" --strip-components=1 || refuse "cannot unpack $archive"
done < "$work/sources.tsv"

# One compiler for every two GiB of what this build may use, at most one a CPU. What it may use is the least of the
# machine's free memory and each limit of the control groups it runs in: a build bx starts has a ceiling of its own,
# under which the machine's free memory is not the build's.
mem_mb=$(awk '/^MemAvailable:/ { print int($2 / 1024) }' /proc/meminfo)
cg=$(awk -F: '$1 == "0" { print $3 }' /proc/self/cgroup)
while [ -n "$cg" ]; do
  for limit in memory.max memory.high; do
    lim=$(cat "/sys/fs/cgroup$cg/$limit" 2> /dev/null) || continue
    case "$lim" in ''|max) ;; *) [ $(( lim / 1048576 )) -ge "$mem_mb" ] || mem_mb=$(( lim / 1048576 )) ;; esac
  done
  [ "$cg" != / ] || break
  cg=$(dirname "$cg")
done
jobs=$(( mem_mb / 2048 ))
[ "$jobs" -ge 1 ] || jobs=1
[ "$jobs" -le "$(nproc)" ] || jobs=$(nproc)
echo "install.sh (cc): building m4, binutils and GCC $version with $jobs job(s), $mem_mb MB to use" >&2

dest="$work/dest"
tree="$dest$prefix"
# Its output goes on as it builds (a run that says nothing for long is ended as idle), and to build.log. The steps
# are joined by && because errexit does not hold inside a pipeline whose failure is tested: a failed step ends the
# build there, not hours later at a check that would name the wrong cause.
set -o pipefail
{
  # m4 (which gmp's configure runs) is the pinned release, installed into a prefix of the work directory and put on
  # PATH for GCC's build alone: what that build runs does not depend on whether, or which, m4 the machine has.
  tools="$work/tools"
  mkdir -p "$work/build-m4" &&
    cd "$work/build-m4" &&
    "$work/m4/configure" --prefix="$tools" --disable-nls MAKEINFO=true &&
    make -j "$jobs" MAKEINFO=true &&
    make install MAKEINFO=true &&
    mkdir -p "$work/build-binutils" &&
    cd "$work/build-binutils" &&
    "$work/binutils/configure" --prefix="$prefix" --disable-nls --disable-werror --disable-gdb --disable-gdbserver \
      --disable-sim --disable-gprofng --disable-gold MAKEINFO=true &&
    make -j "$jobs" MAKEINFO=true &&
    make install DESTDIR="$dest" MAKEINFO=true &&
    # GCC is configured and built with the assembler and linker it will run with, and the m4 built above.
    export PATH="$tools/bin:$tree/bin:$PATH" &&
    { [ "$(command -v m4)" = "$tools/bin/m4" ] ||
      refuse "the m4 GCC's build would run is '$(command -v m4)', not $tools/bin/m4"; } &&
    mkdir -p "$work/build-gcc" &&
    cd "$work/build-gcc" &&
    "$work/gcc/configure" --prefix="$prefix" --enable-languages=c,c++ --disable-bootstrap --disable-multilib \
      --enable-multiarch --disable-nls --disable-werror &&
    make -j "$jobs" &&
    make install DESTDIR="$dest"
} 2>&1 | tee "$work/build.log" >&2 || refuse "its build failed (its output is above)"
# GCC installs c++ beside g++ and no cc: cc is the one name a build calls that it does not install.
[ -x "$tree/bin/c++" ] || refuse "GCC installed no bin/c++"
ln -s gcc "$tree/bin/cc"

said=$("$tree/bin/cc" --version 2>&1) || refuse "bin/cc does not run: $said"
case "$said" in
  *"$says"*) ;;
  *) refuse "bin/cc says '${said%%$'\n'*}', pin.json says '$says'" ;;
esac
for prog in as ld; do
  got=$("$tree/bin/cc" -print-prog-name="$prog")
  case "$got" in
    "$tree"/*) ;;
    *) refuse "its $prog is '$got', not its own under $tree" ;;
  esac
done
printf '#include <stdio.h>\nint main(void) { puts("c"); return 0; }\n' > "$work/t.c"
printf '#include <iostream>\nint main() { std::cout << "c++" << std::endl; return 0; }\n' > "$work/t.cc"
"$tree/bin/cc" -O2 -o "$work/t-c" "$work/t.c" || refuse "it cannot compile and link a C program"
"$tree/bin/c++" -O2 -o "$work/t-cc" "$work/t.cc" || refuse "it cannot compile and link a C++ program"
[ "$("$work/t-c")" = c ] && [ "$("$work/t-cc")" = c++ ] || refuse "the programs it built do not run here"
mkdir -p "$prefix"
cp -a "$tree/." "$prefix/"
echo "install.sh (cc): GCC $version with binutils in $prefix"
