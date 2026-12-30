#!/usr/bin/env bash
# R2575 (no register item) — a SEPARATE network stack for a witness, as a
# reusable topology. The citation is `no register item` because what this
# answers is the owner's decision of 2026-09-12 to GROW THE ENVIRONMENT for
# oracle-blocked atoms rather than grade their residuals out; that decision has
# no store `debt-` id for `gate_provenance_lint` to resolve, so naming it in
# prose here is the honest pair. (Added R2576: the header was written without
# one and hosted Layer C0 would have said so a round later.)
#
# ## Why this exists
#
# Four atoms in the REMAINING set are held open not by missing code but by a
# missing ORACLE: their claim needs a party this host cannot provide. The
# owner's decision (2026-09-12) was to GROW THE ENVIRONMENT rather than grade
# those residuals out, and this file is the cheap half of that.
#
# It gives a caller a second network stack: a named netns joined to this one by
# a veth pair, each end addressed. That is what a witness needs when the claim
# is about SEPARATION -- a peer whose link can be severed independently, a
# foreign implementation driven in a role wz cannot drive on loopback.
#
# ## ⛔ What it is NOT, measured rather than assumed
#
# It does NOT give a routed HOP, so it cannot witness anything that counts
# hops -- multicast TTL above all. MEASURED on this tree before this file was
# written: with two namespaces joined by a veth pair, a datagram sent at
# `IP_MULTICAST_TTL = 1` and one sent at `8` BOTH arrived. TTL counts router
# hops and a veth pair is one L2 link inside one subnet, so this topology fails
# to discriminate TTL for exactly the reason loopback does.
#
# A ttl witness that asserts DELIVERY on this substrate would therefore pass for
# EVERY ttl value, which is the "population of zero reports green" shape this
# tree has paid for more than once. Witnessing REACH needs a real
# multicast-routing hop -- a third namespace with the kernel's MFC populated by
# an `smcroute` / `pimd` class daemon -- which is a new dependency and a
# separate decision.
#
# R2587 — but reach is not what a `ttl` config key controls. The key sets the
# value the implementation writes into the IP header, and one link does not
# decrement it, so a receiver here reads it unchanged through `IP_RECVTTL`.
# Measured: zenohd told `ttl=5` arrived as 5 and without the key as 1.
# `wz_multicast_ttl_on_the_wire_netns_zenohd_interop` holds wz to the same values
# with zenohd as the adjudicator. Do not read that as covering reach, and do not
# read this paragraph's first half as ruling out the header witness.
#
# ## Verdict policy belongs to the CALLER
#
# This file reports FACTS through exit codes
# and `NETNS_TOPOLOGY_WHY`, and the lane decides whether an absence is a SKIP
# or a FAIL. The codes keep "this host cannot" apart from "this host can and it
# broke", because only the first is ever a legitimate skip:
#
#   0 — available (probe) / built (up)
#   3 — probe only: not with the privilege this process holds, but inside the
#       sandbox (`netns_sandbox_exec`): the lane wraps its witness in
#       `scripts/lib/netns-sandbox.sh`
#   2 — PROVISIONING absence: no `ip`, or neither non-interactive sudo nor a
#       sandbox. Skippable.
#   4 — a DEFECT: the tools are here, the attempt ran, and it failed. Never a
#       skip, anywhere, because something that used to work has stopped.
#
# The probe is a REAL construction, not a capability guess -- it builds a
# throwaway namespace and deletes it. A sysctl read would be exactly such a
# guess: this host permits userns by kernel knob
# (`kernel.unprivileged_userns_clone=1`) while AppArmor refuses it anyway
# (`apparmor_restrict_unprivileged_userns=1`), so the knob and the truth
# disagree here TODAY.

# shellcheck shell=bash

NETNS_TOPOLOGY_WHY=""

# Names are bounded by the kernel's IFNAMSIZ (15 usable chars), so a caller's
# tag is truncated rather than silently producing an `ip` error that reads as a
# defect.
_netns_ifname() {
    printf 'wz%.11s' "$1"
}

# ## Two ways to hold the privilege a namespace needs
#
# A namespace takes CAP_NET_ADMIN, and a host gives it in one of two ways:
#
#   * sudo -n -- the default. Namespaces are the HOST's, and the veth pair joins
#     the host's own stack to the new one.
#   * a sandbox -- `netns_sandbox_exec`: the command runs under `bwrap` in a
#     network namespace of its own, with the capabilities granted inside that
#     user namespace, and `WZ_NETNS_SANDBOX=1` says so. "This side" is then the
#     sandbox's stack, and the veth pair joins THAT to the new namespace. It
#     needs no sudo, which is what the build machines have: they carry the
#     AppArmor profile that lets bwrap own a user namespace (owner, 2026-10-28),
#     and the facility oracle's raw Ethernet runs already stand on it.
#
# `netns_priv` is the one place that decides which; every privileged `ip` call
# here and every Rust call (`NetnsPair`) goes through it, so the two cannot
# disagree about the privilege a topology was built with.
netns_priv() {
    if [[ "${WZ_NETNS_SANDBOX:-}" == 1 ]]; then
        "$@"
    else
        sudo -n "$@"
    fi
}

netns_topology_down() {
    local tag="$1" ns="wzns$1" host
    host="$(_netns_ifname "$tag")0"
    # Deleting the host end takes the peer with it; the netns delete is what
    # reclaims the name. Both are idempotent on purpose: teardown runs from a
    # trap, which fires whether or not `up` got that far.
    netns_priv ip link del "$host" 2>/dev/null
    netns_priv ip netns del "$ns" 2>/dev/null
    return 0
}

# Whether `ip` and the privilege a namespace needs are here: the absence (code
# 2) half of `up` and `reattach`, with NETNS_TOPOLOGY_WHY set when they are not.
_netns_tools_present() {
    if ! command -v ip >/dev/null 2>&1; then
        NETNS_TOPOLOGY_WHY="no \`ip\` on PATH (iproute2 absent)"
        return 1
    fi
    if [[ "${WZ_NETNS_SANDBOX:-}" != 1 ]] && ! sudo -n true 2>/dev/null; then
        NETNS_TOPOLOGY_WHY="no non-interactive sudo; a netns needs CAP_NET_ADMIN"
        return 1
    fi
    return 0
}

# netns_topology_up <tag> <host-cidr> <peer-cidr> [<qdisc>...]
#
# Leaves a netns `wzns<tag>` reachable at <peer-cidr> from <host-cidr> on this
# side. The caller is responsible for `netns_topology_down <tag>`, and should
# arm it with a trap BEFORE calling this.
#
# Words after the addresses are a `tc` qdisc (`tbf rate 800kbit burst 16kb
# limit 8mb`), installed as the root qdisc of the host end: what this side sends
# into the namespace leaves at the qdisc's pace, so a sender's socket fills from
# the link's own back-pressure, which loopback never gives. A qdisc asked of a
# host with no `tc` is an absence (2); one `tc` refuses is a defect (4).
netns_topology_up() {
    local tag="$1" host_cidr="$2" peer_cidr="$3"
    local ns="wzns$1"

    _netns_tools_present || return 2
    if (( $# > 3 )) && ! command -v tc >/dev/null 2>&1; then
        NETNS_TOPOLOGY_WHY="no \`tc\` on PATH for the qdisc asked of the link (iproute2 incomplete)"
        return 2
    fi

    # From here the tools ARE present, so every failure below is a defect (4)
    # rather than an absence (2). That boundary is the whole point of the split.
    netns_topology_down "$tag"
    if ! netns_priv ip netns add "$ns" 2>/dev/null; then
        NETNS_TOPOLOGY_WHY="\`ip netns add $ns\` failed with the privilege available"
        return 4
    fi
    _netns_topology_link "$tag" "$host_cidr" "$peer_cidr" || return 4
    _netns_topology_shape "$tag" "${@:4}" || return 4
    if ! netns_priv ip netns exec "$ns" ip link set lo up 2>/dev/null; then
        NETNS_TOPOLOGY_WHY="\`ip link set lo up\` failed in $ns"
        return 4
    fi
    NETNS_TOPOLOGY_WHY=""
    return 0
}

# The qdisc <qdisc>... as the root qdisc of the host end of `wzns<tag>`'s pair;
# nothing when no word is given. Returns 1 with NETNS_TOPOLOGY_WHY set.
_netns_topology_shape() {
    local tag="$1" host
    shift
    if (( $# == 0 )); then
        return 0
    fi
    host="$(_netns_ifname "$tag")0"
    if ! netns_priv tc qdisc add dev "$host" root "$@" 2>/dev/null; then
        NETNS_TOPOLOGY_WHY="\`tc qdisc add dev $host root $*\` failed"
        return 1
    fi
    return 0
}

# The veth pair of `wzns<tag>` and the addressing of both ends: one shape for the
# first build and for a re-attach, so a re-attached link is the link `up` built.
# Returns 1 with NETNS_TOPOLOGY_WHY set; its callers decide the code.
_netns_topology_link() {
    local tag="$1" host_cidr="$2" peer_cidr="$3"
    local ns="wzns$1" host peer
    host="$(_netns_ifname "$tag")0"
    peer="$(_netns_ifname "$tag")1"
    if ! netns_priv ip link add "$host" type veth peer name "$peer" netns "$ns" 2>/dev/null; then
        NETNS_TOPOLOGY_WHY="\`ip link add $host type veth\` failed"
        return 1
    fi
    if ! netns_priv ip addr add "$host_cidr" dev "$host" 2>/dev/null \
        || ! netns_priv ip link set "$host" up 2>/dev/null \
        || ! netns_priv ip netns exec "$ns" ip addr add "$peer_cidr" dev "$peer" 2>/dev/null \
        || ! netns_priv ip netns exec "$ns" ip link set "$peer" up 2>/dev/null; then
        NETNS_TOPOLOGY_WHY="addressing $host/$peer failed after both links existed"
        return 1
    fi
    return 0
}

# netns_topology_reattach <tag> <host-cidr> <peer-cidr> [<qdisc>...]
#
# Puts the veth pair of an existing `wzns<tag>` back after its host end was
# deleted, as an interface that was unplugged is plugged in again: the same
# names and addresses, new devices, and the qdisc `up` was given, which went
# with the device. The namespace, and whatever runs in it, are kept. Codes as
# `up`'s: 2 when the tools are absent, 4 when there is no such namespace or the
# pair is still there (a re-attach of a link that was never removed is a
# caller's defect, not something to paper over) or the build failed.
netns_topology_reattach() {
    local tag="$1" host_cidr="$2" peer_cidr="$3"
    local ns="wzns$1" host
    host="$(_netns_ifname "$tag")0"

    _netns_tools_present || return 2
    if (( $# > 3 )) && ! command -v tc >/dev/null 2>&1; then
        NETNS_TOPOLOGY_WHY="no \`tc\` on PATH for the qdisc asked of the link (iproute2 incomplete)"
        return 2
    fi
    if ! netns_priv ip netns exec "$ns" true 2>/dev/null; then
        NETNS_TOPOLOGY_WHY="no namespace $ns to re-attach a link to"
        return 4
    fi
    if netns_priv ip link show "$host" >/dev/null 2>&1; then
        NETNS_TOPOLOGY_WHY="$host still exists; only a removed link is re-attached"
        return 4
    fi
    _netns_topology_link "$tag" "$host_cidr" "$peer_cidr" || return 4
    _netns_topology_shape "$tag" "${@:4}" || return 4
    NETNS_TOPOLOGY_WHY=""
    return 0
}

# Run <command...> inside the sandbox, replacing this shell.
#
# The sandbox is `bwrap` with the host's files, a network namespace of its own
# and a user namespace that carries exactly the capabilities a topology needs:
#
#   CAP_NET_ADMIN  create and address a namespace and a veth pair
#   CAP_SYS_ADMIN  `ip netns add` bind-mounts the namespace under /run/netns
#   CAP_NET_RAW    `ping`, and a raw socket of a witness that wants one
#
# `/run` is a tmpfs of the sandbox's own, because `ip netns` writes
# /run/netns and a user's /run is not theirs to write. Its children are not
# lost: `bwrap` resolves a source path on the HOST, so `--bind /run/user` puts
# the host's /run/user back (the build machines keep their compiler cache
# socket there). MEASURED on a build machine (bwrap 0.9.0, which has no
# overlay option to do this with): the namespace, the veth pair, the addressing
# and a ping across it all work with no sudo, and the cache socket stays
# visible.
#
# A host has an interface its default route leaves by, and a witness may stand on
# that (the scout fan-out leg: a Scout on the default route must NOT reach a peer
# only the veth hears). A fresh network namespace has `lo` and nothing else, so
# the sandbox's first act is to give itself the host's shape: one multicast
# capable interface with an address and a default route (`--sandbox-init`).
netns_sandbox_exec() {
    _netns_bwrap --sandbox-init "$@"
}

# The one bwrap a sandbox is made with: its own user and network namespace, the capabilities a
# topology needs held inside it, and this script's `--sandbox-init` as its first command.
_netns_bwrap() {
    exec bwrap --bind / / --dev-bind /dev /dev --proc /proc \
        --tmpfs /run --bind-try /run/user /run/user \
        --unshare-user --unshare-net \
        --cap-add CAP_NET_ADMIN --cap-add CAP_SYS_ADMIN --cap-add CAP_NET_RAW \
        --setenv WZ_NETNS_SANDBOX 1 -- bash "${BASH_SOURCE[0]}" "$@"
}

# Inside the sandbox: an interface the default route leaves by, standing for the
# host's. Not every kernel offers a dummy device to a user namespace, and a
# witness that needs the route states that premise itself, so a refusal is said
# on stderr and the command still runs.
_netns_sandbox_host_side() {
    # zenoh-pico's own CI turns multicast on for the loopback before its tests
    # (vendor/zenoh-pico/.github/workflows/integration.yaml @ `ip link set lo multicast on`):
    # its peer-to-peer cases meet on a group bound to `lo`. A fresh namespace's `lo` has
    # the flag off, so the sandbox gives it the flag the programs are written against.
    ip link set lo multicast on 2>/dev/null \
        || echo "netns sandbox: lo takes no multicast flag; a program that meets on a group over lo will say so" >&2
    if ip link add wzhost0 type dummy 2>/dev/null \
        && ip link set wzhost0 multicast on 2>/dev/null \
        && ip addr add 10.250.255.1/24 dev wzhost0 2>/dev/null \
        && ip link set wzhost0 up 2>/dev/null \
        && ip route add default via 10.250.255.254 dev wzhost0 onlink 2>/dev/null; then
        return 0
    fi
    echo "netns sandbox: no default-route interface could be made; a witness that needs the host's default route will say so" >&2
    return 1
}

# The sandbox's own sysfs on `/sys`: a sysfs shows the network devices of the namespace that
# mounted it, so the host's, bound in with `/`, would name devices this stack does not have and
# none it does. `ip netns exec` remounts `/sys` the same way on the sudo path. `mount(8)` refuses
# a caller whose uid is not 0 even when it holds CAP_SYS_ADMIN, so the system call is made
# directly.
_netns_sandbox_sysfs() {
    local why
    if why="$(python3 -I -c '
import ctypes, os, sys
libc = ctypes.CDLL(None, use_errno=True)
if libc.mount(b"sysfs", b"/sys", b"sysfs", 0, None) != 0:
    sys.exit(os.strerror(ctypes.get_errno()))
' 2>&1)"; then
        return 0
    fi
    NETNS_TOPOLOGY_WHY="the sandbox could not mount its own sysfs on /sys: ${why}"
    return 1
}

# Can this host build a topology in a sandbox? The same measurement as the
# direct probe, taken inside one: 0 = yes, 2 = no `bwrap`, or this host's policy
# does not let one make its namespaces (the AppArmor profile is a provisioning
# step, so its absence is a skip), 4 = the sandbox came up and the build broke.
netns_sandbox_probe() {
    if ! command -v bwrap >/dev/null 2>&1; then
        NETNS_TOPOLOGY_WHY="no \`bwrap\` on PATH"
        return 2
    fi
    if ! bwrap --bind / / --unshare-user --unshare-net -- true 2>/dev/null; then
        NETNS_TOPOLOGY_WHY="bwrap cannot make a user and network namespace here (no AppArmor profile for it?)"
        return 2
    fi
    local rc
    (netns_sandbox_exec bash "${BASH_SOURCE[0]}" --probe-inner) 2>/dev/null
    rc=$?
    if (( rc == 0 )); then
        NETNS_TOPOLOGY_WHY=""
        return 0
    fi
    NETNS_TOPOLOGY_WHY="a topology built inside bwrap failed (rc $rc)"
    return 4
}

# Can this host build one at all? Builds a throwaway and deletes it, so the
# answer is a measurement rather than a reading of a knob. Four answers, and the
# caller owns what each means:
#
#   0  built with the privilege this process already holds (sudo, or already
#      inside the sandbox): run the witness as it is
#   3  not that way, but inside the sandbox: run the witness under
#      `scripts/lib/netns-sandbox.sh`
#   2  neither: a provisioning absence
#   4  the tools are here and a build broke: a defect, never a skip
netns_topology_probe() {
    local rc
    netns_topology_up probe 10.253.0.1/30 10.253.0.2/30
    rc=$?
    netns_topology_down probe
    if (( rc != 2 )); then
        return $rc
    fi
    local direct_why="$NETNS_TOPOLOGY_WHY"
    netns_sandbox_probe
    rc=$?
    if (( rc == 0 )); then
        return 3
    fi
    NETNS_TOPOLOGY_WHY="$direct_why; $NETNS_TOPOLOGY_WHY"
    return $rc
}

# ## Networks a test runs in (docs/design/test-fixtures.md, "Network fixtures")
#
# A test whose verdict depends on the network states the network it needs, and runs in a fresh
# stack built for that run, so its verdict is about wz and not about the host's routing or
# filtering. Each network is declared by name in scripts/lib/fixtures.toml and built by the
# function `netns_net_<name>` here, run with the namespace's privilege inside the new stack.
# Its failure is a DEFECT (4): the namespace was made and the profile would not build in it.

# multicast-loopback: every group on one device, the stack's default-route device `wzhost0` (a
# dummy with multicast on), so a datagram sent to a group loops back to every member in this
# stack and to nothing outside it. The device is the default route's because a socket that
# joins or sends with no interface named is put on the route's device, and a scouting socket
# joins on the interfaces it lists, which leave out the loopback: both must land on the one
# device every sender uses, or a group member and a sender meet on different devices. `lo` has
# multicast on as well, for a program pinned to it (`#iface=lo`, zenoh-pico's own CI). With
# every group on one device, `IP_MULTICAST_ALL` sees every group a socket of the stack joined.
netns_net_multicast_loopback() {
    if ! ip link set lo up 2>/dev/null || ! ip link set lo multicast on 2>/dev/null; then
        NETNS_TOPOLOGY_WHY="\`lo\` would not come up with multicast on"
        return 4
    fi
    if ! ip link show wzhost0 >/dev/null 2>&1 && ! _netns_sandbox_host_side; then
        NETNS_TOPOLOGY_WHY="no default-route device \`wzhost0\` could be made (a dummy device)"
        return 4
    fi
    if ! ip route replace 224.0.0.0/4 dev wzhost0 metric 1 2>/dev/null; then
        NETNS_TOPOLOGY_WHY="\`ip route replace 224.0.0.0/4 dev wzhost0\` failed"
        return 4
    fi
    if [[ -d /proc/sys/net/ipv6 ]] \
        && ! ip -6 route replace multicast ff00::/8 dev wzhost0 table local metric 1 2>/dev/null; then
        NETNS_TOPOLOGY_WHY="\`ip -6 route replace multicast ff00::/8 dev wzhost0 table local\` failed"
        return 4
    fi
    return 0
}

# scouting-interfaces: the stack of multicast-loopback, its default-route device holding an IPv6
# address as well, and beside it `wzbare0` (a dummy, up, multicast on), which holds no IPv4 address:
# the devices a node is told to scout by, by name or by address, in every form a name can end in.
# A stack with no IPv6 is a defect of this network: a test in it names the address.
netns_net_scouting_interfaces() {
    netns_net_multicast_loopback || return
    if ! ip -6 addr add fd00:250:255::1/64 dev wzhost0 nodad 2>/dev/null; then
        NETNS_TOPOLOGY_WHY="\`wzhost0\` takes no IPv6 address"
        return 4
    fi
    if ! ip link add wzbare0 type dummy 2>/dev/null || ! ip link set wzbare0 multicast on 2>/dev/null \
        || ! ip link set wzbare0 up 2>/dev/null; then
        NETNS_TOPOLOGY_WHY="no dummy device \`wzbare0\` could be made beside \`wzhost0\`"
        return 4
    fi
    return 0
}

# isolated: `lo` alone, up, with no other device, no route off the loopback and no multicast flag.
# The stack a lane runs every test in (NETNS_BASE_NETWORK): a test that opens a group or reaches
# past the loopback without entering a network of its own fails there, at the call, instead of
# passing or failing by the host's routes.
netns_net_isolated() {
    if ! ip link set lo up 2>/dev/null; then
        NETNS_TOPOLOGY_WHY="\`lo\` would not come up"
        return 4
    fi
    return 0
}

# device-beside-loopback: `lo` up and one more device, `wzdev0` (a dummy, up, with no address
# and no route), for a test that binds a socket to a device that is not the loopback and holds that
# what the loopback carries never arrives on it. Nothing routes to `wzdev0`, so the device is
# there to be named and nothing else.
netns_net_device_beside_loopback() {
    if ! ip link set lo up 2>/dev/null; then
        NETNS_TOPOLOGY_WHY="\`lo\` would not come up"
        return 4
    fi
    if ! ip link add wzdev0 type dummy 2>/dev/null || ! ip link set wzdev0 up 2>/dev/null; then
        NETNS_TOPOLOGY_WHY="no dummy device \`wzdev0\` could be made beside \`lo\`"
        return 4
    fi
    return 0
}

# no-interface: a stack with no device up and no address. A fresh one's only device is `lo`, which a
# sandbox brings up with its address as it makes the stack and `ip netns` leaves down with none.
netns_net_no_interface() {
    if ! ip link set lo down 2>/dev/null || ! ip addr flush dev lo 2>/dev/null; then
        NETNS_TOPOLOGY_WHY="\`lo\` would not go down and give up its address"
        return 4
    fi
    return 0
}

# The network a process may leave for another: a door asked for in it gets a fresh stack of its
# own, where a process in any other network is refused another (a test runs in one network).
NETNS_BASE_NETWORK=isolated

# _netns_build_network <network>: run its function here; 4 with the reason on stderr when it
# fails or no function builds it.
_netns_build_network() {
    local net="$1" setup
    setup="netns_net_${net//-/_}"
    if ! declare -F "$setup" >/dev/null; then
        echo "netns-topology: no network '$net': this script defines no $setup" >&2
        return 4
    fi
    if ! "$setup"; then
        echo "netns-topology: the $net network did not build: $NETNS_TOPOLOGY_WHY" >&2
        return 4
    fi
}

# netns_fixture_exec <network> [--] <command>...: run <command> in a fresh network stack built as
# <network>, with `WZ_NET_FIXTURE=<network>` saying so. The stack is a bwrap sandbox when this
# host lets one be made (no sudo, and torn down with the command), else a named namespace made
# with `sudo -n`, entered as the tree's owner with this environment and deleted after. A process
# already in that network runs <command> as it is; one already in a sandbox makes the stack in
# it with `unshare`; one in the base network (`$NETNS_BASE_NETWORK`) leaves it for the new stack,
# and one in any other is refused. Before <command> runs the codes are this file's: 2, no way to make a
# stack here; 4, one was made and the network would not build. Then they are <command>'s.
netns_fixture_exec() {
    local net="$1"
    shift
    [[ "${1:-}" == -- ]] && shift
    if [[ "${WZ_NET_FIXTURE:-}" == "$net" ]]; then
        exec "$@"
    fi
    if [[ -n "${WZ_NET_FIXTURE:-}" && "${WZ_NET_FIXTURE}" != "$NETNS_BASE_NETWORK" ]]; then
        echo "netns-topology: this process runs in the ${WZ_NET_FIXTURE} network and asks for $net" >&2
        return 4
    fi
    # The base stack is shared by every test of the binary that runs in it, so a network asked
    # for from it is a fresh stack of its own, as one asked for from anywhere else is.
    unset WZ_NET_FIXTURE
    # In a sandbox the stack is shared too (a lane's wrap, or a base stack), and the process holds
    # CAP_SYS_ADMIN over its user namespace: it makes the fresh stack, and a mount namespace for
    # that stack's own /sys, without another user namespace.
    if [[ "${WZ_NETNS_SANDBOX:-}" == 1 ]]; then
        if ! command -v unshare >/dev/null 2>&1; then
            echo "netns-topology: no \`unshare\` to make a stack for the $net network inside the" \
                 "sandbox" >&2
            return 2
        fi
        exec unshare --net --mount -- bash "${BASH_SOURCE[0]}" --sandbox-init --net "$net" "$@"
    fi
    if command -v bwrap >/dev/null 2>&1 \
        && bwrap --bind / / --unshare-user --unshare-net -- true 2>/dev/null; then
        _netns_bwrap --sandbox-init --net "$net" "$@"
    fi
    if ! _netns_tools_present; then
        echo "netns-topology: no network stack for the $net network here: no bwrap sandbox" \
             "(no bwrap, or a policy that refuses its namespaces) and $NETNS_TOPOLOGY_WHY" >&2
        return 2
    fi
    local ns="wzfx$$" owner rc
    owner="${USER:-$(id -un)}"
    if ! netns_priv ip netns add "$ns" 2>/dev/null; then
        echo "netns-topology: \`ip netns add $ns\` failed with the privilege available" >&2
        return 4
    fi
    if ! netns_priv ip netns exec "$ns" bash "${BASH_SOURCE[0]}" --build-network "$net"; then
        netns_priv ip netns del "$ns" 2>/dev/null
        return 4
    fi
    local -a vars
    mapfile -d '' vars < <(env -0)
    netns_priv ip netns exec "$ns" runuser -u "$owner" -- \
        env -i "${vars[@]}" WZ_NET_FIXTURE="$net" "$@"
    rc=$?
    netns_priv ip netns del "$ns" 2>/dev/null
    return $rc
}

# The first command inside the sandbox: give it a host's default route, build the network a
# caller asked for (`--net <network>`), then run what was asked.
if [[ "${BASH_SOURCE[0]}" == "${0}" && "${1:-}" == "--sandbox-init" ]]; then
    shift
    # A plain sandbox stands for the host; a network's own function gives its stack its shape.
    if [[ "${1:-}" != --net ]]; then
        _netns_sandbox_host_side || true
    fi
    if ! _netns_sandbox_sysfs; then
        if [[ "${1:-}" == --net ]]; then
            echo "netns-topology: the $2 network is not this stack's: $NETNS_TOPOLOGY_WHY" >&2
            exit 4
        fi
        echo "netns sandbox: $NETNS_TOPOLOGY_WHY; /sys/class/net names the host's devices" >&2
    fi
    if [[ "${1:-}" == --net ]]; then
        _netns_build_network "$2" || exit 4
        export WZ_NET_FIXTURE="$2"
        shift 2
    fi
    exec "$@"
fi

# Inside a named namespace, with its privilege: build a network there.
if [[ "${BASH_SOURCE[0]}" == "${0}" && "${1:-}" == "--build-network" ]]; then
    _netns_build_network "$2"
    exit $?
fi

# `bash netns-topology.sh --fixture-exec <network> -- <command>...`: the entry a test's door uses.
if [[ "${BASH_SOURCE[0]}" == "${0}" && "${1:-}" == "--fixture-exec" ]]; then
    shift
    netns_fixture_exec "$@"
    exit $?
fi

# The inner half of the sandbox probe: it runs INSIDE the sandbox, where the
# privilege is held, and builds and deletes the throwaway there.
if [[ "${BASH_SOURCE[0]}" == "${0}" && "${1:-}" == "--probe-inner" ]]; then
    netns_topology_probe_inner() {
        local rc
        netns_topology_up probe 10.253.0.1/30 10.253.0.2/30
        rc=$?
        netns_topology_down probe
        return $rc
    }
    netns_topology_probe_inner
    exit $?
fi

# The body of the selftest, in whichever place holds the privilege: the real
# construction, the REACHABILITY that makes it a topology rather than two
# unrelated interfaces, and the teardown leaving nothing behind.
_netns_selftest_body() {
    local rc
    trap 'netns_topology_down st' EXIT
    netns_topology_up st 10.252.0.1/30 10.252.0.2/30
    rc=$?
    if (( rc == 0 )); then
        if netns_priv ip netns exec wznsst ping -c1 -W2 10.252.0.1 >/dev/null 2>&1; then
            echo "  netns-topology selftest: built wznsst, peer reaches the host end"
        else
            echo "  netns-topology selftest FAIL: built, but the peer cannot reach 10.252.0.1" >&2
            return 1
        fi
        # A re-attach: refused while the link stands, then the removed link back
        # and reachable again from the namespace that outlived it.
        if netns_topology_reattach st 10.252.0.1/30 10.252.0.2/30; then
            echo "  netns-topology selftest FAIL: re-attached a link that was never removed" >&2
            return 1
        fi
        netns_priv ip link del "$(_netns_ifname st)0" 2>/dev/null
        if ! netns_topology_reattach st 10.252.0.1/30 10.252.0.2/30; then
            echo "  netns-topology selftest FAIL: re-attach: $NETNS_TOPOLOGY_WHY" >&2
            return 1
        fi
        if netns_priv ip netns exec wznsst ping -c1 -W2 10.252.0.1 >/dev/null 2>&1; then
            echo "  netns-topology selftest: re-attached the removed link, peer reaches the host end"
        else
            echo "  netns-topology selftest FAIL: re-attached, but the peer cannot reach 10.252.0.1" >&2
            return 1
        fi
        netns_topology_down st
        if netns_priv ip netns list 2>/dev/null | grep -q '^wznsst'; then
            echo "  netns-topology selftest FAIL: teardown left wznsst behind" >&2
            return 1
        fi
        echo "  netns-topology selftest: teardown left nothing behind"
        _netns_selftest_shaped
        return $?
    fi
    if (( rc == 4 )); then
        echo "  netns-topology selftest FAIL: $NETNS_TOPOLOGY_WHY" >&2
        return 1
    fi
    echo "  netns-topology selftest SKIP: $NETNS_TOPOLOGY_WHY"
    return 0
}

# The shaped half of the selftest: a qdisc asked of the link is the host end's
# root qdisc, at the first build and at a re-attach, the link still carries
# traffic, and a qdisc `tc` refuses is a defect (4), never an absence.
_netns_selftest_shaped() {
    local host shape=(tbf rate 1mbit burst 32kb limit 1mb)
    if ! command -v tc >/dev/null 2>&1; then
        echo "  netns-topology selftest SKIP: no \`tc\` here, so no shaped link"
        return 0
    fi
    trap 'netns_topology_down st; netns_topology_down sq' EXIT
    host="$(_netns_ifname sq)0"
    if ! netns_topology_up sq 10.252.1.1/30 10.252.1.2/30 "${shape[@]}"; then
        echo "  netns-topology selftest FAIL: shaped build: $NETNS_TOPOLOGY_WHY" >&2
        return 1
    fi
    if ! netns_priv tc qdisc show dev "$host" 2>/dev/null | grep -q '^qdisc tbf'; then
        echo "  netns-topology selftest FAIL: $host carries no tbf root qdisc" >&2
        return 1
    fi
    if ! netns_priv ip netns exec wznssq ping -c1 -W2 10.252.1.1 >/dev/null 2>&1; then
        echo "  netns-topology selftest FAIL: shaped, but the peer cannot reach 10.252.1.1" >&2
        return 1
    fi
    netns_priv ip link del "$host" 2>/dev/null
    if ! netns_topology_reattach sq 10.252.1.1/30 10.252.1.2/30 "${shape[@]}" \
        || ! netns_priv tc qdisc show dev "$host" 2>/dev/null | grep -q '^qdisc tbf'; then
        echo "  netns-topology selftest FAIL: the re-attached link lost its qdisc: $NETNS_TOPOLOGY_WHY" >&2
        return 1
    fi
    echo "  netns-topology selftest: the shaped link carries its tbf, built and re-attached"
    netns_topology_down sq
    local rc=0
    netns_topology_up sq 10.252.1.1/30 10.252.1.2/30 no-such-qdisc || rc=$?
    netns_topology_down sq
    if (( rc != 4 )); then
        echo "  netns-topology selftest FAIL: a qdisc tc refuses gave rc $rc, not 4" >&2
        return 1
    fi
    echo "  netns-topology selftest: a qdisc tc refuses is a defect (4)"
    return 0
}

# `bash netns-topology.sh --selftest` -- the body above, once with the host's
# own privilege when it has one, and once in the sandbox when that is available.
# A host with neither skips, and one whose build broke fails.
if [[ "${BASH_SOURCE[0]}" == "${0}" && "${1:-}" == "--selftest" ]]; then
    if [[ "${WZ_NETNS_SANDBOX:-}" == 1 ]]; then
        _netns_selftest_body
        exit $?
    fi
    netns_topology_probe
    case $? in
        0)
            _netns_selftest_body
            exit $?
            ;;
        3)
            echo "  netns-topology selftest: no sudo here, so inside the sandbox"
            netns_sandbox_exec bash "${BASH_SOURCE[0]}" --selftest
            ;;
        4)
            echo "  netns-topology selftest FAIL: $NETNS_TOPOLOGY_WHY" >&2
            exit 1
            ;;
        *)
            echo "  netns-topology selftest SKIP: $NETNS_TOPOLOGY_WHY"
            exit 0
            ;;
    esac
fi
