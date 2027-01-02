#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# Merges lane commits onto an integration branch and moves it only to a result the landing's gates and
# builds pass: bash scripts/int-merge.sh <ref> <sha>... (scripts/lib/int_merge.py says how).
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
exec python3 -I -B "$here/lib/int_merge.py" "$@"
