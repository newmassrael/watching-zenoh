#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# The MCU speed matrix of the pico C ABI (docs/mcu-speed-matrix.md): the program of
# deploy/zephyr-mcu-speed built against zenoh-pico (arm P) and linked to wz (arm W), in pico's two
# threading arms, booted cell by cell under QEMU with -icount against a host probe and a zenohd router,
# and judged by scripts/host-bench/mcu_speed.py's gate against deploy/pico_perf_ceiling_mcu.json.
#
#   scripts/mcu-speed.sh [--board mps2/an385] [--qemu-machine mps2-an385] [--reps 3] [--sizes 8,64,1024]
#                        [--zephyr-queue none|apply] [--no-build] [-- <more options of mcu_speed.py run>]
#   scripts/mcu-speed.sh --images-only [--arms P,W] [--board mps2/an385] [--zephyr-queue none|apply]
#
# It builds what it runs into target/mcu-speed under the artifact root: the images (west), one of each arm
# and threading arm and arm W's two of the pico preset's held values, which the hold cells run, and the
# host probe (scripts/host-bench/perf_probe.c against zenoh-pico from a copy of vendor/zenoh-pico, so the
# submodule is only read). Each image is kept with the source it was built from (images/<name>.source,
# mcu_speed.py --image-source), and a run refuses an image whose source is not the checkout's, by the
# paths that differ: with --no-build it runs what is there only when it is this checkout's build. With
# --images-only it builds the images
# of the arms --arms names (both by default), in both threading arms, and runs nothing: Layer Qzp of
# scripts/run-ci.sh builds arm W this way, so the lane and the matrix build the image one way. The hold
# cells' images are not among those: they differ from arm W's in the limits of one more Kconfig file.
#
# THE ZEPHYR TREE. The images are built from one of two trees, which --zephyr-queue names: `none`,
# the workspace's tree as provisioned, the pin; or `apply`, the pin with the patch queue
# of deploy/zephyr-patches, a tree of its own under WZ_ZEPHYR_QUEUE_HOME (default
# ~/.cache/wz/zephyr-queue) named by the queue's digest and built from the workspace's tree, which it
# only reads (scripts/lib/zephyr_patch_queue.py --materialize). Both build against the workspace's
# modules, named to CMake (ZEPHYR_MODULES, WEST_TOPDIR) so the two differ in the tree alone; every
# image is held to that module set, and the run records the tree (`zephyr` in mcu-speed.json, with the
# queue's digest) and the set (`zephyr_modules`, with its digest). A run builds on `apply` unless told
# otherwise: on the pin the guest's driver loses every frame of the MTU's full size, so a run there loses
# every fragmenting and hold cell and judges none of them (docs/mcu-speed-matrix.md section 8).
# --images-only builds on `none`, the pin Layer Qzp holds arm W's image to.
#
# What it needs: the Zephyr workspace (WZ_ZEPHYR_VENV and WZ_ZEPHYR_BASE, by default under
# ~/zephyrproject), qemu-system-arm, cmake and cc for the host probe, and a zenohd (WZ_ZENOHD_BIN, by
# default the oracle under the artifact root); --images-only needs the Zephyr workspace alone. A missing
# one is refused by name.
#
# Exit: the gate's (0 every row held, 1 a row failed, 2 an input refused, 3 a row not measured), and 2
# when something could not be built or the run was refused.
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# shellcheck source=scripts/lib/artifact-root.sh
source "$ROOT/scripts/lib/artifact-root.sh"
wz_artifact_root_init "$ROOT" || exit 2

board="mps2/an385"
machine=""
reps=3
sizes="8,64,1024"
build=1
images_only=0
arms="P,W"
zephyr_queue=""
extra=()
while (($# > 0)); do
    case "$1" in
        --board)
            board="${2:?--board names a board}"
            shift 2
            ;;
        --qemu-machine)
            machine="${2:?--qemu-machine names a machine}"
            shift 2
            ;;
        --reps)
            reps="${2:?--reps is a number}"
            shift 2
            ;;
        --sizes)
            sizes="${2:?--sizes is a comma list}"
            shift 2
            ;;
        --no-build)
            build=0
            shift
            ;;
        --images-only)
            images_only=1
            shift
            ;;
        --arms)
            arms="${2:?--arms is a comma list of P and W}"
            shift 2
            ;;
        --zephyr-queue)
            zephyr_queue="${2:?--zephyr-queue is none or apply}"
            shift 2
            ;;
        --)
            shift
            extra=("$@")
            break
            ;;
        *)
            echo "mcu-speed: unknown argument $1 (see this script's header)" >&2
            exit 2
            ;;
    esac
done

refuse() {
    echo "mcu-speed: refused: $*" >&2
    exit 2
}

# The arms to build, each P or W, once each.
build_arms=()
IFS=',' read -r -a arm_list <<<"$arms"
for arm in "${arm_list[@]}"; do
    case "$arm" in
        P | W) [[ " ${build_arms[*]} " == *" $arm "* ]] || build_arms+=("$arm") ;;
        *) refuse "--arms names $arm; an arm is P or W" ;;
    esac
done
((${#build_arms[@]} > 0)) || refuse "--arms names no arm"
if ((images_only)); then
    ((build)) || refuse "--images-only builds the images, and --no-build builds nothing"
elif [[ "$arms" != "P,W" ]]; then
    refuse "--arms is for --images-only: a run compares both arms"
fi
case "$zephyr_queue" in
    none | apply) ((build)) || refuse "--zephyr-queue chooses the tree images are built from; --no-build builds none" ;;
    "") if ((images_only)); then zephyr_queue=none; else zephyr_queue=apply; fi ;;
    *) refuse "--zephyr-queue is none or apply, not $zephyr_queue" ;;
esac

venv="${WZ_ZEPHYR_VENV:-$HOME/zephyrproject/.venv}"
zephyr_base="${WZ_ZEPHYR_BASE:-$HOME/zephyrproject/zephyr}"
zenohd="${WZ_ZENOHD_BIN:-$WZ_ARTIFACTS/target/zenohd/zenohd}"
out="$WZ_ARTIFACTS/target/mcu-speed"
images="$out/images"
peer="$out/bin/perf_probe"
pacer="$out/bin/paced_pub"
logs="$out/logs"

# python3 runs the stack gate on arm W's images; QEMU and the router only a run.
command -v python3 >/dev/null 2>&1 || refuse "python3 is not on PATH"
if ((!images_only)); then
    command -v qemu-system-arm >/dev/null 2>&1 || refuse "qemu-system-arm is not on PATH"
    # The router at the pin is the zenohd test fixture (scripts/lib/fixtures.toml): taken from the
    # machine's oracle store, which every worktree shares, or built into it once.
    if [[ -z "${WZ_ZENOHD_BIN:-}" ]]; then
        python3 "$ROOT/scripts/lib/fixtures.py" ensure zenohd >/dev/null \
            || refuse "the zenohd fixture could not be made (its reason is above)"
    fi
    [[ -x "$zenohd" ]] || refuse "no zenohd at $zenohd (WZ_ZENOHD_BIN names another)"
fi
mkdir -p "$images" "$out/bin" "$logs" || refuse "$out cannot be made"

# check_modules <arm> <threads> <build dir>: the modules CMake resolved for the image are the shared
# workspace's (each one of ZEPHYR_MODULES, none found through the tree under test) besides the
# program's own (arm P's zenoh-pico, under this checkout), and the workspace's are the same for every
# image of the build; they are kept as images/zephyr-modules, which the run records, so the two
# trees' runs are read against one module set.
check_modules() {
    local arm="$1" threads="$2" resolved="$3/zephyr_modules.txt" set="$logs/modules-$1-$2.txt" path
    [[ -f "$resolved" ]] || refuse "the image of arm $arm ($threads) left no module list ($resolved)"
    : >"$set"
    while read -r path; do
        if [[ ";$zephyr_modules;" == *";$path;"* ]]; then
            echo "$path" >>"$set"
        elif [[ "$path" != "$ROOT"/* ]]; then
            refuse "the image of arm $arm ($threads) was built with $path, a module the workspace does not list"
        fi
    done < <(sed -E 's/^"[^"]*":"([^"]*)":.*$/\1/' "$resolved" | LC_ALL=C sort)
    [[ -s "$set" ]] || refuse "the image of arm $arm ($threads) was built with none of the workspace's modules"
    if [[ -f "$images/zephyr-modules" ]]; then
        cmp -s "$set" "$images/zephyr-modules" \
            || refuse "the image of arm $arm ($threads) was built with other modules than the first image ($set)"
    else
        cp "$set" "$images/zephyr-modules" || refuse "$images/zephyr-modules cannot be written"
    fi
}

# build_image <arm> <threads> [preset]: the image of one arm and threading arm, built from nothing, its
# ELF kept under the name the run looks for (image_name of scripts/host-bench/mcu_speed.py). With
# `preset`, arm W's image of the pico preset's held values, which the hold cells run.
build_image() {
    local arm="$1" threads="$2" held="${3:-program}" name="$1-$2${3:+-$3}"
    local dir="$out/build-$name" log="$logs/west-$name.log"
    if ! (
        # shellcheck source=/dev/null  # the Zephyr workspace's own venv
        source "$venv/bin/activate"
        export ZEPHYR_BASE="$zephyr_base"
        # west runs in the workspace for its commands; the tree is named to it and to CMake.
        cd "$west_topdir" || exit 1
        west -z "$zephyr_base" build -p always -b "$board" -d "$dir" "$ROOT/deploy/zephyr-mcu-speed" -- \
            -DWEST_TOPDIR="$west_topdir" -DZEPHYR_MODULES="$zephyr_modules" \
            -DWZ_MCU_SPEED_ARM="$arm" -DWZ_MCU_SPEED_THREADS="$threads" -DWZ_MCU_SPEED_HELD="$held"
    ) >"$log" 2>&1; then
        tail -n 60 "$log" >&2
        refuse "the image $name did not build (see $log)"
    fi
    check_modules "$arm" "$threads" "$dir"
    cp "$dir/zephyr/zephyr.elf" "$images/$name.elf" || refuse "the image $name has no ELF"
    printf '%s\n' "$source_now" >"$images/$name.source" || refuse "$images/$name.source cannot be written"
    # Arm W's frames and its chain under `z_open` are held to the main stack (row zephyr-mcu-speed-w of
    # scripts/lib/stack_frame_gate.py): an image that would overflow it at the open is refused here,
    # by the frame that does it, and not left to a cell that never answers.
    if [[ "$arm" == W ]]; then
        local stack_log="$logs/stack-$name.log"
        if ! python3 "$ROOT/scripts/lib/stack_frame_gate.py" --check zephyr-mcu-speed-w \
            --elf "$images/$name.elf" >"$stack_log" 2>&1; then
            cat "$stack_log" >&2
            refuse "the image $name has a frame or a chain over its stack (see $stack_log)"
        fi
    fi
    echo "mcu-speed: built $name for $board"
}

# build_peer: zenoh-pico for the host from a copy of the submodule (its CMake writes a header into the
# source tree it configures), and the host probe against it, the same build for both arms' cells. Its
# unstable API is on for the publisher's reliability, which the pacer's -u sets for the best-effort
# fragmenting cells (frag-be); every other cell publishes reliable, the default either way.
build_peer() {
    local src="$out/pico-src" build="$out/pico-build" log="$logs/pico-host.log" lib
    command -v cmake >/dev/null 2>&1 || refuse "cmake is not on PATH (the host probe's zenoh-pico)"
    command -v cc >/dev/null 2>&1 || refuse "cc is not on PATH (the host probe)"
    [[ -f "$ROOT/vendor/zenoh-pico/CMakeLists.txt" ]] \
        || refuse "vendor/zenoh-pico is empty (git submodule update --init vendor/zenoh-pico)"
    rm -rf "$src"
    mkdir -p "$src" || refuse "$src cannot be made"
    tar -C "$ROOT/vendor/zenoh-pico" --exclude=./.git -cf - . | tar -C "$src" -xf - \
        || refuse "vendor/zenoh-pico did not copy to $src"
    chmod -R u+w "$src"
    if ! {
        cmake -S "$src" -B "$build" -DCMAKE_BUILD_TYPE=Release -DCMAKE_C_STANDARD=11 -DBUILD_SHARED_LIBS=OFF \
            -DBUILD_EXAMPLES=OFF -DBUILD_TESTING=OFF -DZ_FEATURE_MATCHING=1 -DZ_FEATURE_BATCHING=1 \
            -DZ_FEATURE_UNSTABLE_API=1 \
            && cmake --build "$build" -j "$(nproc)"
    } >"$log" 2>&1; then
        tail -n 40 "$log" >&2
        refuse "zenoh-pico for the host did not build (see $log)"
    fi
    lib="$(find "$build" -name libzenohpico.a -print -quit)"
    [[ -n "$lib" ]] || refuse "the host build of zenoh-pico left no libzenohpico.a under $build"
    if ! cc -std=gnu11 -O2 "$ROOT/scripts/host-bench/perf_probe.c" -DZENOH_LINUX -I"$src/include" \
        -I"$build/include" -o "$peer" "$lib" -lpthread -lm >>"$log" 2>&1; then
        tail -n 40 "$log" >&2
        refuse "the host probe did not build (see $log)"
    fi
    # The publisher of a throughput cell offers a stated rate: one that puts as fast as its session
    # takes them floods the emulator's user network until the guest's session is ended.
    if ! cc -std=gnu11 -O2 "$ROOT/scripts/host-bench/paced_pub.c" -DZENOH_LINUX -I"$src/include" \
        -I"$build/include" -o "$pacer" "$lib" -lpthread -lm >>"$log" 2>&1; then
        tail -n 40 "$log" >&2
        refuse "the host pacer did not build (see $log)"
    fi
    echo "mcu-speed: built the host probe and pacer against zenoh-pico"
}

if ((build)); then
    [[ -f "$venv/bin/activate" ]] || refuse "no Zephyr venv at $venv (WZ_ZEPHYR_VENV names another)"
    [[ -d "$zephyr_base" ]] || refuse "no Zephyr tree at $zephyr_base (WZ_ZEPHYR_BASE names another)"
    # The physical path: Zephyr writes linker snippets relative to the tree, and a path through a link
    # resolves them wrong (the reason is written at _qz_toolchain in scripts/run-ci.sh).
    zephyr_base="$(cd "$zephyr_base" && pwd -P)"
    # The workspace and its modules, read from the provisioned tree whichever tree builds.
    west_topdir="$(cd "$zephyr_base" && "$venv/bin/west" topdir 2>/dev/null)" \
        || refuse "the Zephyr tree at $zephyr_base is not in a west workspace"
    west_topdir="$(cd "$west_topdir" && pwd -P)"
    zephyr_modules=""
    while read -r name path; do
        [[ "$name" == manifest ]] || zephyr_modules+="${zephyr_modules:+;}$path"
    done < <(cd "$west_topdir" && "$venv/bin/west" list -f '{name} {abspath}')
    [[ -n "$zephyr_modules" ]] || refuse "the west workspace at $west_topdir lists no module"
    if [[ "$zephyr_queue" == apply ]]; then
        zephyr_base="$(python3 "$ROOT/scripts/lib/zephyr_patch_queue.py" --materialize "$zephyr_base" \
            "${WZ_ZEPHYR_QUEUE_HOME:-$HOME/.cache/wz/zephyr-queue}")" \
            || refuse "the pin with the patch queue could not be made (above)"
    fi
    # What the images are built from, against the pin and its patch queue: a run records it, so a cell
    # lost to a defect the queue fixes is read as a tree without the fix.
    python3 "$ROOT/scripts/lib/zephyr_patch_queue.py" --describe "$zephyr_base" >"$images/zephyr-tree" \
        || refuse "the Zephyr tree at $zephyr_base cannot be described against the pin"
    echo "mcu-speed: zephyr $(cat "$images/zephyr-tree")"
    # What the checkout builds the images from, read before they build: the run holds each image to it.
    source_now="$(python3 "$ROOT/scripts/host-bench/mcu_speed.py" --image-source)" \
        || refuse "the checkout's source cannot be named (above)"
    rm -f "$images/zephyr-modules"
    ((images_only)) || build_peer
    for arm in "${build_arms[@]}"; do
        for threads in st mt; do
            build_image "$arm" "$threads"
            # A run's hold cells; a build of the images alone runs none.
            [[ "$arm" != W ]] || ((images_only)) || build_image W "$threads" preset
        done
    done
fi
if ((images_only)); then
    echo "mcu-speed: built the images of arm(s) ${build_arms[*]} under $images; nothing was run"
    exit 0
fi

run="$out/runs/$(date -u +%Y%m%dT%H%M%S)"
args=(run --images "$images" --peer "$peer" --pacer "$pacer" --zenohd "$zenohd" --run "$run" --board "$board"
    --reps "$reps" --sizes "$sizes" --zephyr-tree "$(cat "$images/zephyr-tree" 2>/dev/null || echo "not recorded")"
    --zephyr-modules "$images/zephyr-modules")
[[ -n "$machine" ]] && args+=(--qemu-machine "$machine")
if ! python3 "$ROOT/scripts/host-bench/mcu_speed.py" "${args[@]}" ${extra[@]+"${extra[@]}"}; then
    refuse "the run did not finish (above)"
fi
echo "$run" >"$out/last-run"
python3 "$ROOT/scripts/host-bench/mcu_speed.py" --gate "$run/mcu-speed.json" \
    --table "$ROOT/deploy/pico_perf_ceiling_mcu.json"
