#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# Build one zenoh-pico C program against the wz cdylib on THIS host, run it, and print
# one verdict line.
#
#   scripts/pico-c-program.sh <source.c> <what the program shows> [<features> [<argument>...]]
#
# The program is compiled against zenoh-pico's OWN headers for the host (the ones the
# vendored library's build installs), with the config.h of the wz library's arm in place of
# the vendored default one (`wz_config.py --pico-config-h`, from the same feature list the
# library is built with), linked against the wz library in place of libzenohpico, and run. It is the evidence a platform tag needs
# that a pico program, not only a Rust test through the exported symbols, sees the
# layout and the behaviour pico's headers promise.
#
# macOS compiles with `cc`. Windows compiles with MSVC's `cl` through the Visual Studio
# environment, the compiler pico's own build uses: pico's Windows header names an inline
# function `__asm__`, which a GNU-mode compiler reads as a keyword. Linux compiles with
# `cc`: the hosted runners of the `capi` job are macOS and Windows, and the C examples'
# job (`capi-examples`) runs on Linux and Windows.
#
# On a Unix the language is pico's own build's: its CMake asks for C11
# (`vendor/zenoh-pico/CMakeLists.txt` @ `set(CMAKE_C_STANDARD 11)`) and never turns CMake's
# compiler extensions off, so it compiles with `-std=gnu11`, which its Unix header relies on. That header types the clock as `struct timespec` and includes
# only `<sys/time.h>` for it, plus `<pthread.h>` in the multi-threaded arm; under strict
# `-std=c11` glibc's `<sys/time.h>` declares no `timespec`, so the single-threaded arm, which
# has no `<pthread.h>` to bring in `<time.h>`, does not compile, while pico's own build of the
# same header does.
#
# The library is built in the caller's environment, so a build default the caller states
# there (a `WZ_POLICY_<NAME>`, a `WZ_LIMIT_<NAME>`) is the library's, and a limit stated
# there is the value of the rendered header's switch too; a source file given with a feature
# list is linked against the library with those features.
#
# The library runs its sessions on the cooperative engine, the pico ABI's one
# (`--no-default-features` with `os-host` and the feature list), whose header arm is rendered with
# `--engine coop`. A list naming `default` is the crate's default build, the zenoh-pico preset its
# manifest declares (`[features] default` of crates/wz-capi-pico/Cargo.toml), and the rest of the
# list over it; an empty list is `default` alone. Any other list is the whole of the build's
# capabilities, as a profile resolves them, over `os-host`. The library is the C library's crate, `wz-capi-pico-lib`, each feature named
# through its dependency on the ABI crate (`abi/`). It has no `std` form
# (docs/size/win-budget/std-heap.md, S1), so it is built as the host library without `std` is: the
# `capi-nostd` profile and its configuration (`crates/.cargo/capi-nostd.toml`), for the host's
# own target, so it lives in a target directory of its own. WZ_PICO_ENGINE and WZ_PICO_FORM, when
# set, name that engine (`coop`) and that form (`nostd`); any other is refused.
#
# The words after the feature list are the program's own arguments, given to its one process as
# they are (the package's check program takes the digest of the build's statement and a catalog);
# a feature list must then be given, empty for the default build. A run of roles gives each process
# its role and port instead, and is refused arguments of its own.
#
# WZ_PICO_PROGRAM_ROLES, when set, is a list of words the program is run with, one process each,
# all at once, each given its role and one loopback port the script picks (`<exe> <role> <port>`):
# the shape of a program whose sessions cannot share a thread, as two single-threaded sessions
# that dial each other cannot. The program passes when every process exits 0.
#
# WZ_PICO_SANITIZER, when set, is `thread`, `address` or `undefined`, on Linux (scripts/verify.sh,
# Layers Vtsan and Vasan, run it).
# `undefined` is the C compiler's UndefinedBehaviorSanitizer over the program alone, every report
# fatal (`-fno-sanitize-recover`), and the library built as it is without a sanitizer: Rust has no
# such sanitizer, and its own undefined behaviour is the interpreter's lane (Layer Vmiri). With
# `thread` or `address` the library and the program are built under that sanitizer.
# The library is built by the nightly crates/wz-fuzz/rust-toolchain.toml pins, with `-Zsanitizer` and
# its standard library rebuilt under it (`-Zbuild-std`, for the host's own target), since rustc
# refuses to link crates built with another sanitizer. The library without `std` keeps its own
# profile and configuration (the dev profile unwinds, and a library without `std` cannot), so the
# standard library is rebuilt with the abort runtime that profile asks for, in a target directory
# of its own, which keeps the build without a sanitizer from being replaced by it. The program is
# compiled with the C compiler's `-fsanitize` and linked against the sanitizer runtime that nightly ships, linked whole and its symbols exported: the
# library's instrumentation calls into the runtime of the compiler that instrumented it, which a
# system compiler's own runtime can be older than.
#
# Reads RUNNER_OS and RUNNER_TEMP, which the Actions runner sets, and appends its verdict
# to GITHUB_STEP_SUMMARY when that is set. Exit status 0 means the program built, ran and
# passed. A failure to build is reported as NOT-MEASURED and is a non-zero exit too: a
# step that could not compile its program has not shown that the program passes.
#
# A program may state lines its run prints, one `expect-line: <line>` each in its source's comment
# (` * expect-line: ...`, crates/wz-capi-pico/examples/c/example_common.h): the run passes only when
# it exits 0 AND prints each as a whole line of its output, so a program that exits 0 without having
# done what it states fails. The roles' processes print together, so a program run with
# WZ_PICO_PROGRAM_ROLES states no such line, and one that does is refused.
#
# A program may state the files it reads, one `program-arg: <path>` each in its source's comment
# (` * program-arg: ...`), each a path relative to the source's directory: the run hands each to
# the program as an absolute path, in the order stated, so the program finds its data from any
# working directory (the Windows package's test hands the same, scripts/lib/pico_windows_package.py).
# A run of roles hands each process its role and port, so a program run with WZ_PICO_PROGRAM_ROLES
# states no such file, and one that does is refused.
#
# WZ_PICO_NODE=<declaration.toml> writes the C header of that node (`<id>.toml`) as "wz_node.h" into
# the program's include tree before it compiles: `wz_node.py --emit-c --library`, its plan asked of
# the library just built, loaded into the script's python, which carries no runtime of a library
# under a sanitizer, so such a run is refused.
#
# PICO_C_PROGRAM_OUT=<path> builds the program to <path> and does not run it, on Linux and
# macOS: for a caller that runs it itself, with arguments (scripts/app-plane-oracle.sh). The
# header tree of the library's arm is left beside it, as <dir>/pico-arm-include-<name>, so
# that caller can compile other programs against the same arm, and so is a copy of the library it
# links (<dir>/libwz_capi_pico.so, .dylib on macOS): the next build replaces the one in the target
# directory, and where that directory is stays this script's.

set -u
# shellcheck source=scripts/lib/bash-floor.sh
source "$(dirname "$0")/lib/bash-floor.sh" 3 2 || exit 2

if [ "$#" -lt 2 ]; then
    echo "usage: $0 <source.c> <what the program shows> [<wz-capi-pico features> [<argument>...]]" >&2
    exit 2
fi
src="$1"
what="$2"
# The program's capabilities (a comma list of wz-capi-pico features): `default` and the ones beyond
# it its doors need, or a build's whole list; none for a program of the default build.
features="${3:-}"
if [ -z "$features" ]; then
    features=default
fi
program_args=("${@:4}")
if [ "${WZ_PICO_ENGINE:-coop}" != coop ]; then
    echo "pico-c-program: the pico library's one engine is \`coop\`, not \`$WZ_PICO_ENGINE\`" >&2
    exit 2
fi
if [ "${WZ_PICO_FORM:-nostd}" != nostd ]; then
    echo "pico-c-program: the pico library is built \`nostd\`, not \`$WZ_PICO_FORM\`" >&2
    exit 2
fi
roles="${WZ_PICO_PROGRAM_ROLES:-}"
# wz's extension header, for a program that uses a zext_* door.
# shellcheck source=scripts/lib/zext-include.sh
source "$(dirname "$0")/lib/zext-include.sh"
ext_inc="$(zext_include_of "$PWD")" || exit 2
# The examples' own headers, for a program a package carries beside them that lives in another
# directory of the tree (tests/c/pico_app_transport.c, which reads their number reader).
example_inc="$PWD/crates/wz-capi-pico/examples/c"
os="${RUNNER_OS:-$(uname -s)}"
# Products of this checkout, under the artifact root (scripts/lib/artifact-root.sh).
# shellcheck source=scripts/lib/artifact-root.sh
source "$(dirname "$0")/lib/artifact-root.sh"
wz_artifact_root_init "$PWD" || exit 2
sanitizer="${WZ_PICO_SANITIZER:-}"
node="${WZ_PICO_NODE:-}"
if [ -n "$node" ] && [ ! -f "$node" ]; then
    echo "pico-c-program: no such node declaration: $node" >&2
    exit 2
fi
if [ -n "$node" ] && [ -n "$sanitizer" ] && [ "$sanitizer" != undefined ]; then
    echo "pico-c-program: WZ_PICO_NODE loads the library in python, which carries no $sanitizer runtime" >&2
    exit 2
fi
case "$sanitizer" in
    "") ;;
    undefined)
        if [ "$os" != Linux ]; then
            echo "pico-c-program: WZ_PICO_SANITIZER is read on Linux" >&2
            exit 2
        fi
        ;;
    thread | address)
        if [ "$os" != Linux ]; then
            echo "pico-c-program: WZ_PICO_SANITIZER is read on Linux" >&2
            exit 2
        fi
        RUSTUP_TOOLCHAIN="$(sed -n 's/^channel = "\(.*\)"$/\1/p' crates/wz-fuzz/rust-toolchain.toml)"
        if [ -z "$RUSTUP_TOOLCHAIN" ]; then
            echo "pico-c-program: crates/wz-fuzz/rust-toolchain.toml names no channel" >&2
            exit 2
        fi
        export RUSTUP_TOOLCHAIN
        export RUSTFLAGS="-Zsanitizer=$sanitizer -Cforce-frame-pointers=yes"
        ;;
    *)
        echo "pico-c-program: WZ_PICO_SANITIZER is \`thread\`, \`address\` or \`undefined\`, not \`$sanitizer\`" >&2
        exit 2
        ;;
esac

say() {
    echo "$1"
    if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
        echo "$1" >> "$GITHUB_STEP_SUMMARY"
    fi
}

if [ ! -f "$src" ]; then
    echo "pico-c-program: no such source: $src" >&2
    exit 2
fi
# A list is read with `while read`, which the bash floor has (scripts/lib/bash-floor.sh);
# [[:space:]] takes a CR of a source checked out with CRLF line ends too.
expected=()
while IFS= read -r line; do
    expected+=("$line")
done < <(sed -n 's/^[[:space:]]*\*[[:space:]]*expect-line: \(.*[^[:space:]]\)[[:space:]]*$/\1/p' "$src")
if [ -n "$roles" ] && [ "${#expected[@]}" -gt 0 ]; then
    echo "pico-c-program: $src states the lines its run prints, which a run of roles does not read" >&2
    exit 2
fi
src_dir="$(cd "$(dirname "$src")" && pwd)"
stated_files=()
while IFS= read -r arg; do
    stated_files+=("$src_dir/$arg")
done < <(sed -n 's/^[[:space:]]*\*[[:space:]]*program-arg: \(.*[^[:space:]]\)[[:space:]]*$/\1/p' "$src")
# The files the source states come first, so a program reads its own data at the same place
# whatever the caller adds after it.
program_args=(${stated_files[@]+"${stated_files[@]}"} ${program_args[@]+"${program_args[@]}"})
if [ -n "$roles" ] && [ "${#program_args[@]}" -gt 0 ]; then
    echo "pico-c-program: a run of roles gives each process its role and port, not arguments of the caller's or files its source states" >&2
    exit 2
fi

# The cooperative engine is `os-host` in front of the program's capabilities alone, built
# without `std`, and the header renderer is told that engine.
build_features="os-host${features:+,$features}"
header_engine=(--engine coop)
host_triple="$(rustc -vV | sed -n 's/^host: //p' | tr -d '\r')"
if [ -z "$host_triple" ]; then
    say "pico-program-probe on ${os}: rustc named no host target NOT-MEASURED"
    exit 1
fi
engine_args=(--no-default-features --profile capi-nostd --config .cargo/capi-nostd.toml
    --target "$host_triple")
lib_dir="$WZ_ARTIFACTS/target/$host_triple/capi-nostd"
if [ "$sanitizer" = thread ] || [ "$sanitizer" = address ]; then
    sanitized_dir="$WZ_ARTIFACTS/target/sanitizer-$sanitizer"
    engine_args+=("-Zbuild-std=std,panic_abort" --target-dir "$sanitized_dir")
    lib_dir="$sanitized_dir/$host_triple/capi-nostd"
fi
feature_args=()
if [ -n "$build_features" ]; then
    feature_args=(--features "abi/${build_features//,/,abi/}")
fi
# Cargo's own report of the build names the include directory: the vendored library's build script
# installs the headers of the arm THIS feature list selects into its own out directory, and a tree
# built with another feature list holds others beside it. Picking the newest of them by time read
# the wrong arm whenever cargo kept this build's script output from an earlier run, and a program
# compiled against another arm's struct sizes than the library's smashed its stack.
build_report="$(mktemp)"
# Expanded as `${a[@]+...}`: a bash before 4.4, the floor among them, reads an empty array as
# unbound under `set -u`.
if ! (cd crates && cargo build --message-format=json-render-diagnostics -p zenoh-pico-sys \
    -p wz-capi-pico-lib ${engine_args[@]+"${engine_args[@]}"} \
    ${feature_args[@]+"${feature_args[@]}"}) > "$build_report"; then
    say "pico-program-probe on ${os}: the pico headers and the cdylib did not build NOT-MEASURED"
    exit 1
fi

# On Windows `python` first: a `python3` there may be the store's launcher stub, which runs nothing.
if [ "$os" = Windows ]; then
    py="$(command -v python || command -v python3 || true)"
else
    py="$(command -v python3 || command -v python || true)"
fi
if [ -z "$py" ]; then
    say "pico-program-probe on ${os}: no python to read cargo's build report NOT-MEASURED"
    exit 1
fi
inc="$("$py" - "$build_report" <<'PY'
import json, os, sys
found = set()
for line in open(sys.argv[1], encoding="utf-8"):
    if not line.startswith("{"):
        continue
    msg = json.loads(line)
    if msg.get("reason") == "build-script-executed" and "zenoh-pico-sys" in msg.get("package_id", ""):
        found.add(os.path.join(msg["out_dir"], "include"))
if len(found) != 1:
    sys.exit(f"cargo reported {len(found)} zenoh-pico-sys build(s) for this feature list, not one")
print(found.pop())
PY
)" || {
    say "pico-program-probe on ${os}: the build named no single pico header arm NOT-MEASURED"
    exit 1
}
rm -f "$build_report"

# A program that states `links-library: zext_tablegen` also calls the host's library of open
# tables, which is built apart from the device's, in an invocation of its own so that neither takes
# the other's features, and with the same capabilities so that the two state one digest.
tool_inc=""
tool_dir=""
tool_link=()
if grep -q '^[[:space:]]*\*[[:space:]]*links-library: zext_tablegen[[:space:]]*$' "$src"; then
    if ! (cd crates && cargo build -p wz-capi-open-table --no-default-features \
        ${feature_args[@]+"${feature_args[@]}"}); then
        say "pico-program-probe on ${os}: the library of open tables did not build NOT-MEASURED"
        exit 1
    fi
    tool_inc="$PWD/crates/wz-capi-open-table/include"
    tool_dir="$WZ_ARTIFACTS/target/debug"
    tool_link=(-I"$tool_inc" -L"$tool_dir" -lzext_tablegen -Wl,-rpath,"$tool_dir")
fi
if command -v cygpath > /dev/null 2>&1; then
    inc="$(cygpath -u "$inc")"
fi
echo "pico headers: $inc"

out_exe="${PICO_C_PROGRAM_OUT:-}"
if [ -n "$out_exe" ]; then
    if [ "$os" = Windows ]; then
        echo "pico-c-program: PICO_C_PROGRAM_OUT is read on Linux and macOS only" >&2
        exit 2
    fi
    temp="$(dirname "$out_exe")"
    mkdir -p "$temp"
elif command -v cygpath > /dev/null 2>&1 && [ -n "${RUNNER_TEMP:-}" ]; then
    temp="$(cygpath -u "$RUNNER_TEMP")"
else
    temp="${RUNNER_TEMP:-$(mktemp -d)}"
fi

# The vendored library installs the config.h of pico's DEFAULT configuration (no unstable API, no
# advanced plane, no connectivity events), and the wz library this program links is the arm its
# feature list builds: the default build has all three. Against the vendored header a program
# allocates the option structs of the other arm and the library's `*_options_default` writes past
# them. So the program is compiled against the header of the library's own arm, rendered from the
# same feature list (`wz_config.py --pico-config-h`). It is a copy of the installed tree with that
# one file replaced, and the only include directory of pico's: a header found beside another
# vendored header first (MSVC searches the directories of the open includes before /I) would
# otherwise still be the vendored one.
arm_inc="$temp/pico-arm-include-$(basename "${src%.c}")"
rm -rf "$arm_inc"
mkdir -p "$arm_inc"
cp -R "$inc"/. "$arm_inc"/
if ! "$py" scripts/lib/wz_config.py --pico-config-h ${header_engine[@]+"${header_engine[@]}"} \
    "$features" > "$arm_inc/zenoh-pico/config.h"; then
    say "pico-program-probe on ${os}: the header of the library's arm did not render NOT-MEASURED"
    exit 1
fi
inc="$arm_inc"
echo "pico headers of this build's arm: $inc"
if [ -n "$node" ]; then
    case "$os" in
        Windows) node_lib="$(cygpath -w "$lib_dir/wz_capi_pico.dll")" ;;
        macOS) node_lib="$lib_dir/libwz_capi_pico.dylib" ;;
        *) node_lib="$lib_dir/libwz_capi_pico.so" ;;
    esac
    if ! "$py" scripts/lib/wz_node.py --emit-c "$node" --library "$node_lib" > "$arm_inc/wz_node.h"; then
        say "pico-program-probe on ${os}: the node's header was not written from the library NOT-MEASURED"
        exit 1
    fi
    echo "node header: $arm_inc/wz_node.h"
fi
exe="${out_exe:-$temp/$(basename "${src%.c}")}"
compiled=FAIL
compiler=none
case "$os" in
    macOS)
        compiler=cc
        cc -std=gnu11 -DZENOH_MACOS -I"$inc" -I"$ext_inc" -I"$example_inc" "$src" -o "$exe" -L"$lib_dir" -lwz_capi_pico -Wl,-rpath,"$lib_dir" ${tool_link[@]+"${tool_link[@]}"} && compiled=PASS
        ;;
    Linux)
        compiler=cc
        if [ "$sanitizer" = undefined ]; then
            cc -std=gnu11 -DZENOH_LINUX -fsanitize=undefined -fno-sanitize-recover=undefined \
                -fno-omit-frame-pointer -g -I"$inc" -I"$ext_inc" -I"$example_inc" "$src" -o "$exe" \
                -L"$lib_dir" -lwz_capi_pico -Wl,-rpath,"$lib_dir" && compiled=PASS
        elif [ -n "$sanitizer" ]; then
            case "$sanitizer" in
                thread) runtime_name=tsan ;;
                *) runtime_name=asan ;;
            esac
            runtime=""
            for candidate in "$(rustc --print sysroot)/lib/rustlib/$host_triple/lib"/librustc*_rt."$runtime_name".a; do
                if [ -f "$candidate" ]; then
                    runtime="$candidate"
                fi
            done
            if [ -z "$runtime" ]; then
                say "pico-program-probe on ${os}: the pinned nightly ships no ${runtime_name} runtime NOT-MEASURED"
                exit 1
            fi
            cc -std=gnu11 -DZENOH_LINUX -fsanitize="$sanitizer" -fno-omit-frame-pointer -g -I"$inc" -I"$ext_inc" -I"$example_inc" \
                -c "$src" -o "$exe.o" &&
                cc "$exe.o" -o "$exe" -L"$lib_dir" -lwz_capi_pico -Wl,-rpath,"$lib_dir" \
                    -Wl,--whole-archive "$runtime" -Wl,--no-whole-archive -Wl,--export-dynamic \
                    -lpthread -lm -ldl -lrt && compiled=PASS
        else
            cc -std=gnu11 -DZENOH_LINUX -I"$inc" -I"$ext_inc" -I"$example_inc" "$src" -o "$exe" -L"$lib_dir" -lwz_capi_pico -Wl,-rpath,"$lib_dir" ${tool_link[@]+"${tool_link[@]}"} && compiled=PASS
        fi
        ;;
    Windows)
        compiler=cl
        vswhere="/c/Program Files (x86)/Microsoft Visual Studio/Installer/vswhere.exe"
        vsroot="$("$vswhere" -latest -products '*' -property installationPath)"
        bat="$temp/build_$(basename "${src%.c}").bat"
        {
            printf '@echo off\r\n'
            printf 'call "%s\\VC\\Auxiliary\\Build\\vcvars64.bat" > nul\r\n' "$vsroot"
            printf 'cd /d "%s"\r\n' "$(cygpath -w "$temp")"
            # The device's library is named first, so a name both declare is taken from it.
            tool_cl=""
            if [ -n "$tool_inc" ]; then
                tool_cl="/I\"$(cygpath -w "$tool_inc")\" \"$(cygpath -w "$tool_dir/zext_tablegen.dll.lib")\""
            fi
            printf 'cl /nologo /std:c11 /DZENOH_WINDOWS /I"%s" /I"%s" /I"%s" "%s" "%s" %s /Fe:"%s"\r\n' \
                "$(cygpath -w "$inc")" "$(cygpath -w "$ext_inc")" "$(cygpath -w "$example_inc")" \
                "$(cygpath -w "$PWD/$src")" \
                "$(cygpath -w "$lib_dir/wz_capi_pico.dll.lib")" "$tool_cl" "$(cygpath -w "$exe.exe")"
        } > "$bat"
        cmd.exe //c "$(cygpath -w "$bat")" && compiled=PASS
        exe="$exe.exe"
        ;;
esac

if [ "$compiled" != PASS ]; then
    say "pico-program-probe on ${os} (${compiler}): the program did not compile or link NOT-MEASURED"
    exit 1
fi

if [ -n "$out_exe" ]; then
    lib_file=libwz_capi_pico.so
    if [ "$os" = macOS ]; then
        lib_file=libwz_capi_pico.dylib
    fi
    if ! cp "$lib_dir/$lib_file" "$temp/"; then
        say "pico-program-probe on ${os} (${compiler}): ${what}: the library did not copy beside the program NOT-MEASURED"
        exit 1
    fi
    say "pico-program-probe on ${os} (${compiler}): ${what}: built ${exe} against ${lib_dir}, the library copied beside it"
    exit 0
fi

result=FAIL
if [ -z "$roles" ]; then
    run_log="$temp/$(basename "${src%.c}").out"
    PATH="$lib_dir${tool_dir:+:$tool_dir}:$PATH" "$exe" ${program_args[@]+"${program_args[@]}"} | tee "$run_log"
    [ "${PIPESTATUS[0]}" -eq 0 ] && result=PASS
    for line in ${expected[@]+"${expected[@]}"}; do
        if ! tr -d '\r' < "$run_log" | grep -Fqx -- "$line"; then
            echo "pico-c-program: the program printed no line \`$line\`, which its source states"
            result=FAIL
        fi
    done
    rm -f "$run_log"
else
    # One loopback port for every process of the run, picked here as the session programs pick
    # theirs: a fixed number would collide with a second run on the same host.
    port=$((20000 + RANDOM % 20000))
    read -r -a role_list <<< "$roles"
    pids=()
    for role in "${role_list[@]}"; do
        PATH="$lib_dir:$PATH" "$exe" "$role" "$port" &
        pids+=("$!")
    done
    result=PASS
    i=0
    for role in "${role_list[@]}"; do
        if ! wait "${pids[$i]}"; then
            echo "pico-c-program: the \`$role\` process of the program failed"
            result=FAIL
        fi
        i=$((i + 1))
    done
fi
say "pico-program-probe on ${os} (${compiler}): ${what}: ${result}"
[ "$result" = PASS ]
