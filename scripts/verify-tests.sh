#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# verify-tests.sh -- the test units of one lane of the measured verification:
#
#   bash scripts/verify-tests.sh LANE [UNIT...] [-- TEST...]
#
# LANE is miri, asan or tsan; scripts/verify.sh says what a UNIT and a TEST are and what each lane
# is, and runs the same functions for its own commands of these names (scripts/lib/verify-units.sh).
# Exit codes: those of scripts/verify.sh.

set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=scripts/lib/verify-units.sh
source "$here/lib/verify-units.sh"

lane="${1:-}"
case "$lane" in
    miri)
        shift
        interpret "$@"
        ;;
    asan | tsan) sanitized_tests "$@" ;;
    *)
        echo "verify-tests.sh: '$lane' is no lane of tests: miri, asan or tsan" >&2
        exit 2
        ;;
esac
