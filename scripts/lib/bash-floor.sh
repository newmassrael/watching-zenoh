#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# R<landing> (no register item) -- bash-floor.sh: the oldest bash a script's own text reads,
# named by the script and held.
#
#   source scripts/lib/bash-floor.sh <major> <minor> || exit 2
#
# A script names the floor of the newest construct it uses: `mapfile` is bash 4.0 and its `-d`
# 4.4, a negative array subscript 4.3, and an array that may be empty, expanded under `set -u`,
# needs 4.4 or the `${a[@]+"${a[@]}"}` form. Which bash a machine gives a script is that
# machine's, so the script does not assume it: sourcing this file returns non-zero, with the
# reason on stderr, when the shell reading the script is not bash or is older than the floor the
# script names, rather than letting the script fail later on a construct that shell does not
# read. The two words are required, since a file sourced without words sees its caller's.

if [ -z "${BASH_VERSION:-}" ]; then
    echo "bash-floor: this script is written to bash, and the shell reading it is not bash" >&2
    return 1
fi
if [[ $# -ne 2 || ! "$1" =~ ^[0-9]+$ || ! "$2" =~ ^[0-9]+$ ]]; then
    echo "bash-floor: a script names its floor as <major> <minor>, not '$*'" >&2
    return 1
fi
if (( BASH_VERSINFO[0] < $1 || (BASH_VERSINFO[0] == $1 && BASH_VERSINFO[1] < $2) )); then
    echo "bash-floor: this script is written to bash $1.$2 or newer, and the shell reading it is bash ${BASH_VERSION}" >&2
    return 1
fi
