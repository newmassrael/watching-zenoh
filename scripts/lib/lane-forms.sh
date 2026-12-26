#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# R<landing> (no register item) -- lane-forms.sh: the feature lists a lane builds, read from the
# tables of lane forms (scripts/lib/lane_forms.toml, which a person writes, and
# scripts/lib/lane_forms_derived.toml, which `wz_config.py --write` derives), through
# `lane_forms.py`. The tables are the one place a lane's feature lists are written: the lane
# builds them, and what reads a lane's builds without running it (lane_digest.py,
# form_coverage_gate.py) reads the same rows, so a lane builds no form a reader cannot name. A
# set, a base or a form the tables do not hold fails here, never as a build of the defaults.
#
# Sourced by scripts/run-ci.sh, scripts/lib/wz-builds.sh and the gates that build forms; the
# caller runs from the checkout's root.

_RUNCI_FORMS_TABLES=(scripts/lib/lane_forms.toml scripts/lib/lane_forms_derived.toml)

# _runci_forms_into NAMES FEATURES SET [BASE]: NAMES and FEATURES become the member and the
# feature list of each form of SET, the features of BASE first when it is given, in key order.
# Loop over the forms with `for i in "${!FEATURES[@]}"; do`, the shape those readers unroll.
_runci_forms_into() {
    local -n _runci_forms_names_="$1" _runci_forms_features_="$2"
    local _runci_forms_out _runci_forms_name _runci_forms_list
    _runci_forms_out="$(python3 scripts/lib/lane_forms.py --forms "${_RUNCI_FORMS_TABLES[@]}" "${@:3}")" || return 1
    _runci_forms_names_=()
    _runci_forms_features_=()
    while IFS=$'\t' read -r _runci_forms_name _runci_forms_list; do
        _runci_forms_names_+=("$_runci_forms_name")
        _runci_forms_features_+=("$_runci_forms_list")
    done <<<"$_runci_forms_out"
}

# _runci_form_of VAR SET MEMBER: VAR becomes the feature list of the form MEMBER of SET. Bind it
# once in a function and pass it to cargo as it is (`--features "$VAR"`), the shape the readers
# take it in: a MEMBER that is a word is read as its form; one a variable holds, as the one list
# every form of the set holds, or else by the word each call of the function gives.
_runci_form_of() {
    local -n _runci_form_of_var_="$1"
    local _runci_form_of_got_
    _runci_form_of_got_="$(python3 scripts/lib/lane_forms.py --form "${_RUNCI_FORMS_TABLES[@]}" "$2" "$3")" || return 1
    _runci_form_of_var_="$_runci_form_of_got_"
}

# _runci_form_holds SET MEMBER ACTUAL WHAT: fails, naming the row, its file and line, what it says
# and ACTUAL, unless the form MEMBER of SET is ACTUAL, the feature list WHAT names (a resolution of
# cargo's, the features a header states). A lane whose form a tool decides builds the row and
# holds the tool's answer to it, so the row cannot say one thing while the tool says another.
_runci_form_holds() {
    python3 scripts/lib/lane_forms.py --hold "${_RUNCI_FORMS_TABLES[@]}" "$@"
}
