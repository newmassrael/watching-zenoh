#!/usr/bin/env bash
# install.sh PREFIX [SCRATCH]: the host C and C++ compiler that pin.json (beside this script) pins, put whole at PREFIX.
#
# Every machine installs the same bytes (docs/design/pinned-host-cc.md, "The same bytes on every machine"): what PREFIX
# holds is a function of pin.json's sources and of the machine's C library and kernel headers, and of nothing else the
# machine has: not its compiler, its other libraries, its perl or texinfo, the account, the time, or where it builds.
#
# m4 (which gmp's configure runs) and a first binutils are built by the machine's compiler into the work directory, for
# the build alone; that binutils writes deterministic archives, so no archive GCC's build makes or indexes holds an
# owner, a mode or a date. GCC is bootstrapped with them: the machine's compiler builds stage 1 alone, stage 1 builds
# stage 2, stage 2 builds stage 3, the build holds stage 3 to stage 2 byte for byte, and stage 3 builds the target
# libraries. The binutils that is installed is built again by that GCC. Both are configured for a prefix no machine has
# (under /nonexistent, which Debian policy keeps absent) and installed under the work directory (DESTDIR); both find
# what they need relative to where they lie, which the checks below hold. Every compilation that is installed maps the
# work directory to one fixed name (-ffile-prefix-map), and configure is run by a relative path, so neither the debug
# information, nor a file name an assertion prints, nor `gcc -v` names where this machine built it.
#
# The compiler pins a release and nothing of how a build uses it: both are configured with the releases' defaults
# (no default PIE, stack protector, hash style, build id or deterministic archive: the installed ar keeps its release's
# default), and what a build needs of those its own definition says (2026-12-11). What is configured is where it finds
# the machine's libraries (multiarch, the machine's layout), the languages (C, C++), the triplet (no guess from the
# machine), and what it does not build or read: bootstrap is built, multilib, NLS, gdb, gold and gprofng are not, nor
# libcc1 (gdb's compile plugin) and c++tools (the C++ module mapper server), the two parts of GCC a bootstrap still
# builds with the machine's compiler, nor fixincludes, which copies headers of the machine's packages; zstd,
# debuginfod and msgpack, optional libraries a machine may or may not hold, are not linked, nor the machine's libfl
# (binutils' scanners are the release's). Neither are installed: the manuals (GCC regenerates its man pages with the
# machine's perl, and the info directory is written by the machine's install-info), nor libbfd, libopcodes, libctf
# and libsframe with their headers, binutils' libraries for programs that link it, whose libtool files name the build
# directory.
#
# Nothing fetched is used before its sha256 is the one pin.json names. The result is asked its version (held to
# "says"), made to compile, link and run a C and a C++ program, made to say that its as and ld are its own, and held
# to name no path of this build or this account, to hold no archive member or index with an owner or a date, to
# hold no code another compiler built, and to need no shared library of the machine's but the C library; only then is
# it copied to PREFIX, so PREFIX holds a whole compiler or nothing new. PREFIX/bin holds cc (a link to gcc) and c++
# (GCC's own), which a run puts first on PATH. Two installs are compared by scripts/lib/cc_manifest.py.
#
# Each repository that pins the compiler runs it as its bx declaration's [tools.cc]
# (install = "bash scripts/toolchain/cc/install.sh {prefix} {scratch}") with the same inputs, so bx's tool store
# builds it once a machine. The C library and the kernel headers it compiles against are the machine's.
#
# What it needs and does not install: curl, sha256sum, tar, xz, bzip2, gzip, make, od, python3 (to read pin.json), and
# a C and C++ compiler to build stage 1 with (the machine's). Exit 0, or 1 naming what failed.
set -euo pipefail
prefix=${1:?usage: install.sh PREFIX [SCRATCH]}
scratch_root=${2:-}
here=$(cd "$(dirname "$0")" && pwd)
pin="$here/pin.json"
refuse() { echo "install.sh (cc): $*" >&2; exit 1; }
[ "$(uname -s)-$(uname -m)" = Linux-x86_64 ] || refuse "the pin is for Linux x86-64; this is $(uname -s)-$(uname -m)"
case "$prefix" in
  /*) ;;
  *) refuse "PREFIX '$prefix' is not an absolute path" ;;
esac
for t in curl sha256sum tar xz bzip2 gzip make od python3 cc c++; do
  command -v "$t" > /dev/null || refuse "no $t"
done
read_pin() { python3 -I -c 'import json, sys; print(json.load(open(sys.argv[1]))[sys.argv[2]])' "$pin" "$1"; }
version=$(read_pin version)
says=$(read_pin says)
says=${says//\{version\}/$version}

# What the build reads of its environment is set here, not inherited from the run. The mode of a file it writes, the
# order a sorted list takes and the time a tool stamps (the release date of GCC 13.3.0, for any tool that stamps one)
# are the same on every machine; no variable of the run adds a flag, a header or a library to a compilation, or a
# variable to a make.
umask 022
export LC_ALL=C TZ=UTC SOURCE_DATE_EPOCH=1716249600 MAKEINFO=true
unset CC CXX CPP CXXCPP CFLAGS CXXFLAGS CPPFLAGS LDFLAGS LIBS CPATH C_INCLUDE_PATH CPLUS_INCLUDE_PATH LIBRARY_PATH \
  GCC_EXEC_PREFIX COMPILER_PATH PKG_CONFIG_PATH PKG_CONFIG_LIBDIR MAKEFLAGS MFLAGS GNUMAKEFLAGS
triplet=x86_64-pc-linux-gnu
# The prefix both are configured for, the same on every machine. A build reads what lies under it (GCC's build searches
# its tool directory there before PATH), so a machine that holds anything there is refused.
configured=/nonexistent/wz-cc/$version
[ ! -e "${configured%/*}" ] || refuse "${configured%/*} exists on this machine; the build would read what it holds"
work=$(mktemp -d ${scratch_root:+-p "$scratch_root"})
trap 'rm -rf -- "$work"' EXIT
# The one name every installed compilation gives the work directory, in place of its path on this machine.
flags="-g -O2 -ffile-prefix-map=$work=/nonexistent/wz-cc/build"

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

# GCC's cc1 and cc1plus hold a checksum (with which they accept a precompiled header) of their objects and of the line
# that links them, and that line names the build directory (the previous stage's driver, its -B and -L): the line is
# checksummed with the work directory mapped as the compilations map it. The edit is of the copy unpacked here.
case "$work" in
  *[!A-Za-z0-9/._-]*) refuse "the work directory '$work' holds a character a make function or a flag cannot carry" ;;
esac
python3 -I - "$work/gcc/gcc/Makefile.in" "$work" <<'EOF' ||
import sys
path, work = sys.argv[1], sys.argv[2]
words = "$(LINKER) $(ALL_LINKERFLAGS) $(LDFLAGS)"
line = '\techo "%s" > checksum-options.tmp \\\n'
mapped = "$(subst %s,/nonexistent/wz-cc/build,%s)" % (work, words)
with open(path) as f:
    text = f.read()
if text.count(line % words) != 1:
    sys.exit(1)
with open(path, "w") as f:
    f.write(text.replace(line % words, line % mapped))
EOF
  refuse "GCC's Makefile.in has no line that writes checksum-options"

# One compiler for every two GiB of what this build may use, at most one a CPU. What it may use is the least of the
# machine's free memory, each limit of the control groups it runs in, and what bx granted the run (BX_GRANT_MEM_MB,
# docs/rfc/0021 of bx, 4.1, which the run's own group need not show): a build bx starts has a ceiling of its own,
# under which the machine's free memory is not the build's. bx.toml declares the range `cc-repro` sizes itself in.
mem_mb=$(awk '/^MemAvailable:/ { print int($2 / 1024) }' /proc/meminfo)
case "${BX_GRANT_MEM_MB:-}" in
  ''|*[!0-9]*) ;;
  *) [ "$BX_GRANT_MEM_MB" -ge "$mem_mb" ] || mem_mb=$BX_GRANT_MEM_MB ;;
esac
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

echo "install.sh (cc): building m4 and binutils for the build, then GCC $version (bootstrap) and binutils with it," \
  "with $jobs job(s), $mem_mb MB to use" >&2

dest="$work/dest"
tree="$dest$configured"
tools="$work/tools"
# What both binutils builds are configured with; the first adds only that its archives are deterministic, so GCC's
# configure finds in it the assembler and linker features the installed one has. LEX=: as on a machine without flex:
# the release ships its scanners generated, and where configure finds flex it links ar and ranlib with the machine's
# libfl (LEXLIB).
binutils_options=(--build="$triplet" --host="$triplet" --disable-nls --disable-werror --disable-gdb --disable-gdbserver
  --disable-sim --disable-gprofng --disable-gold --disable-install-libbfd --without-zstd --without-debuginfod
  --without-msgpack MAKEINFO=true LEX=:)
# The m4, assembler, linker and archiver the build runs are the first binutils and the m4 built here.
export PATH="$tools/bin:$PATH"
# Its output goes on as it builds (a run that says nothing for long is ended as idle), and to build.log. The steps
# are joined by && because errexit does not hold inside a pipeline whose failure is tested: a failed step ends the
# build there, not hours later at a check that would name the wrong cause.
set -o pipefail
{
  mkdir -p "$work/build-m4" &&
    cd "$work/build-m4" &&
    ../m4/configure --prefix="$tools" --disable-nls MAKEINFO=true &&
    make -j "$jobs" MAKEINFO=true &&
    make install MAKEINFO=true &&
    mkdir -p "$work/build-binutils-first" &&
    cd "$work/build-binutils-first" &&
    ../binutils/configure --prefix="$tools" "${binutils_options[@]}" --enable-deterministic-archives &&
    make -j "$jobs" MAKEINFO=true &&
    make install MAKEINFO=true &&
    for t in m4 as ld ar ranlib readelf; do
      [ "$(command -v "$t")" = "$tools/bin/$t" ] ||
        refuse "the $t GCC's build would run is '$(command -v "$t")', not $tools/bin/$t"
    done &&
    # The flags reach every installed compilation through the environment, not configure's arguments, which `gcc -v`
    # prints: CFLAGS and CXXFLAGS for what is built after the bootstrap, *_FOR_TARGET for the target libraries,
    # BOOT_CFLAGS for stages 2 and 3 (C and C++ alike, as GCC bootstraps libstdc++). fixincludes would copy into
    # include-fixed whatever headers of /usr/include it finds to fix, which are the machine's packages (X11, boost,
    # nss, clang's): GCC installs its own limits.h and syslimits.h there alone.
    mkdir -p "$work/build-gcc" &&
    cd "$work/build-gcc" &&
    CFLAGS="$flags" CXXFLAGS="$flags" CFLAGS_FOR_TARGET="$flags" CXXFLAGS_FOR_TARGET="$flags" \
      ../gcc/configure --prefix="$configured" --build="$triplet" --host="$triplet" --enable-languages=c,c++ \
      --enable-bootstrap --disable-multilib --enable-multiarch --disable-nls --disable-werror --disable-libcc1 \
      --disable-c++tools --disable-fixincludes --without-zstd &&
    make -j "$jobs" BOOT_CFLAGS="$flags" &&
    make install DESTDIR="$dest" BOOT_CFLAGS="$flags" &&
    mkdir -p "$work/build-binutils" &&
    cd "$work/build-binutils" &&
    CC="$tree/bin/gcc" CXX="$tree/bin/g++" CFLAGS="$flags" CXXFLAGS="$flags" \
      ../binutils/configure --prefix="$configured" "${binutils_options[@]}" &&
    make -j "$jobs" MAKEINFO=true &&
    make install DESTDIR="$dest" MAKEINFO=true
} 2>&1 | tee "$work/build.log" >&2 || refuse "its build failed (its output is above)"
rm -rf -- "$tree/share/man" "$tree/share/info"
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

# What would make another machine's install differ, looked for in every file: a path of this build or this account
# (in the bytes, and in the debug strings, which the assembler compresses), an archive member or index with an owner,
# a mode or a date, a link that names an absolute path, code another compiler built (a .comment line other than
# the one this GCC writes and those of the C library's start files, which are linked into every program), and a
# program or library that needs a shared library neither the C library nor this install holds. All are named at once.
marks=(-e "$work" -e "$prefix")
c_library=" libc.so.6 libm.so.6 libdl.so.2 libpthread.so.0 librt.so.1 libutil.so.1 ld-linux-x86-64.so.2 "
held=" $(find "$tree" \( -type f -o -type l \) -name '*.so*' -printf '%f ') "
case "${HOME:-/}" in
  /) ;;
  *) marks+=(-e "$HOME/") ;;
esac
# The strings of the named sections of an ELF file or of each member of an archive, one a line. Only the string
# entries are kept: for an archive, readelf also prints each member's name after the archive's own path, which is a
# path of this build but is not in the file.
section_strings() {
  local f=$1 section
  local asked=()
  shift
  for section; do asked+=(-p "$section"); done
  readelf -z "${asked[@]}" -- "$f" 2> /dev/null | sed -n 's/^ *\[ *[0-9a-f]*\] *//p'
}
comments() { section_strings "$1" .comment; }
printf 'int ident;\n' > "$work/ident.c"
"$tree/bin/cc" -c -o "$work/ident.o" "$work/ident.c" || refuse "it cannot compile a C file"
{
  comments "$work/ident.o"
  for start in crt1.o crti.o crtn.o Scrt1.o libc_nonshared.a; do
    at=$("$tree/bin/cc" -print-file-name="$start")
    [ ! -f "$at" ] || comments "$at"
  done
} | sort -u > "$work/compilers"
find "$tree" -type l -lname '/*' -printf 'links to an absolute path: %P\n' > "$work/differs"
find "$tree" -type f -print0 > "$work/files"
while IFS= read -r -d '' f; do
  at=${f#"$tree"/}
  ! grep -qaF "${marks[@]}" -- "$f" || echo "names a path of this build: $at" >> "$work/differs"
  magic=$(od -An -N8 -c -- "$f" | tr -d ' ')
  case "$magic" in
    177ELF*|'!<arch>\n') ;;
    *) continue ;;
  esac
  section_strings "$f" .debug_str .debug_line_str > "$work/strings" || true
  ! grep -qaF "${marks[@]}" "$work/strings" ||
    echo "its debug information names a path of this build: $at" >> "$work/differs"
  comments "$f" | grep -vxF -f "$work/compilers" | sed "s|^|built by another compiler ($at): |" \
    >> "$work/differs" || true
  if [ "$magic" != '!<arch>\n' ]; then
    readelf -d -- "$f" 2> /dev/null | sed -n 's/^.*(NEEDED).*\[\(.*\)\]$/\1/p' | while IFS= read -r lib; do
      case "$c_library$held" in
        *" $lib "*) ;;
        *) echo "it needs a library of this machine ($at): $lib" ;;
      esac
    done >> "$work/differs" || true
  fi
  [ "$magic" = '!<arch>\n' ] || continue
  index=$(head -c 68 -- "$f" | tail -c 60)
  case "${index:0:16}" in
    "/ "*|"/SYM64/ "*) [ "${index:16:12}" = "0           " ] || echo "its index is dated: $at" >> "$work/differs" ;;
  esac
  ar tv "$f" > "$work/members" || refuse "ar cannot list $at"
  awk -v at="$at" '!($1 == "rw-r--r--" && $2 == "0/0" && $4 == "Jan" && $5 == "1" && $6 == "00:00" && $7 == "1970") {
    print "its member has an owner, a mode or a date: " at ": " $0 }' "$work/members" >> "$work/differs"
done < "$work/files"
[ ! -s "$work/differs" ] || refuse "another machine would install other bytes ($(wc -l < "$work/differs") finding(s)):
$(head -n 40 "$work/differs")"

mkdir -p "$prefix"
cp -a "$tree/." "$prefix/"
echo "install.sh (cc): GCC $version with binutils in $prefix"
