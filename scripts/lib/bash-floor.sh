#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# R<landing> (no register item) -- bash-floor.sh: the oldest bash a script that runs on every
# hosted runner is written to, held.
#
#   source scripts/lib/bash-floor.sh || exit 2
#
# Such a script is written to bash 3.2: it reads a list with `while read`, not `mapfile`;
# lower-cases with `tr`, not `${var,,}`; and expands an array that may be empty as
# `${a[@]+"${a[@]}"}`, which a bash before 4.4 needs under `set -u`. Which bash a runner gives a
# step is the runner's, so the script does not assume it: sourcing this file returns non-zero,
# with the reason on stderr, when the shell reading the script is not bash or is a bash older
# than 3.2, rather than letting the script fail later on a construct that shell does not read.

if [ -z "${BASH_VERSION:-}" ]; then
    echo "bash-floor: this script is written to bash 3.2 or newer, and the shell reading it is not bash" >&2
    return 1
fi
if (( BASH_VERSINFO[0] < 3 || (BASH_VERSINFO[0] == 3 && BASH_VERSINFO[1] < 2) )); then
    echo "bash-floor: this script is written to bash 3.2 or newer, and the shell reading it is bash ${BASH_VERSION}" >&2
    return 1
fi
