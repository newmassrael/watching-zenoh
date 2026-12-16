#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# R311y619 (no register item) — confidential-vocabulary gate for the push path.
#
# The shebang is for SHELLCHECK, not for execution: this file is sourced, never
# run, and `scripts/lib/schema-pin-gate.sh` beside it carries one for the same
# reason. Without it shellcheck cannot know the dialect and raises SC2148 — which
# is exactly how this file first reached origin red.
#
# WHY THIS IS A HOOK AND NOT A RULE
#
# This repository is PUBLIC and its main branch is unprotected by deliberate
# decision. It has already leaked once: a client document was QUOTED into a
# commit, reached origin, and needed `git filter-repo` plus a force push to
# remove — after which the content had still been public. That class of loss is
# the one thing here that a revert does not undo.
#
# Until now the only thing standing between that document's vocabulary and
# origin was an agent remembering a rule. That is not a gate. Autonomous pushes
# make it less of one: an unattended loop drops attention-based rules first.
#
# WHERE THE TERMS LIVE, AND WHY NOT HERE
#
# `$GIT_DIR/wz-nda-terms.txt` — inside `.git/`, which is structurally
# unpushable. Putting the term list in a tracked file would BE the leak: the
# list is a verbatim extract of the protected vocabulary, and committing it
# publishes exactly what it exists to keep out. Override with `WZ_NDA_TERMS`.
#
# A clone the landing queue made has no `.git/` list of its own: the queue's
# integrator accounts receive their files from the fleet registry's
# `hook_files`, which names paths in the account's home. So the account's
# `~/.config/watching-zenoh/nda-terms.txt` is read too, and where both exist
# the scan matches the terms of BOTH. Neither list can take a term out of the
# other's: a list that lacks a term, or declares itself empty, beside one that
# holds it is how a protected word once passed an integrator's push, the
# account's list holding it and the clone's own list read in its place. Neither
# list is the same refusal as before, naming both places.
#
# Every verdict names the lists it read, each by where it was found (`git`,
# `home`, or `env` for `WZ_NDA_TERMS`) and its count of terms, so a
# judgement says which lists it matched. Never a path or a digest: an
# integrator's output can reach the queue's public log, and a short list's
# digest can be guessed from candidates (the queue's hook files say no digest
# either). The terms themselves are never printed but where one matched.
#
# WHY AN ABSENT LIST FAILS
#
# A gate that cannot read its input must not report green — the rule this repo
# already applies to the python3-backed schema pin. An empty word list is the
# same failure wearing a passing exit code: it matches nothing and greens every
# push -> [[feedback_a_vacuous_proof_passes_on_absence]]. So "no terms" has to
# be DECLARED (the `!acknowledged-empty` sentinel) rather than merely absent —
# an explicit statement that there is nothing to protect, made by the person who
# would know, instead of inferred from a missing file.
#
# WHAT IT SCANS
#
# Added lines of the pushed range AND the commit messages in it. The message is
# not a lesser vector: the incident this exists for put the material in a commit
# body. Only ADDED lines: a diff that deletes the vocabulary is a scrub, and
# blocking it would block the fix. Records that are frozen by design — the
# ledger, the acknowledgement rows — are therefore never asked to change.
#
# TWO KINDS OF TERM
#
# A plain line is a WORD: fixed-string, word-bounded, case-insensitive. A
# substring sweep over a repo this size is all false positives, and the same
# word-boundary rule is what the manual scrubs used.
#
# A line beginning `re:` is a SHAPE: an extended regular expression,
# case-sensitive, matched anywhere in the line, so it carries its own boundaries
# (`\b`). A word cannot say "this prefix followed by any digits": `grep -w` needs
# the character after the match to be a non-word character, and a digit is one.
# Vocabulary of that kind — a tracker's ticket ids, minted without end — is not a
# finite list. A pattern that does not compile matches nothing and would green
# every push, so it is REFUSED, not skipped; so is an empty one, which matches
# every line.
#
# `wz_nda_scan_message` is the same match applied to one commit message, so the
# refusal can come at commit time. Waiting for the push leaves the commits
# already made stranded behind a gate that will not open until they are reworded.

# Print the term lists to read, one per line as `<where><TAB><path>`:
# `WZ_NDA_TERMS` alone where it is set (`env`); else the repository's (`git`)
# and the account's (`home`), each that can be read; else the repository's
# place, which the caller finds unreadable.
_wz_nda_terms_files() {
    if [[ -n "${WZ_NDA_TERMS:-}" ]]; then
        printf 'env\t%s\n' "$WZ_NDA_TERMS"
        return 0
    fi
    # The COMMON dir, not `--git-dir`: in a linked worktree the latter is
    # `.git/worktrees/<name>/`, which never holds this file, so every push from
    # a worktree failed here on a list it could not find rather than on a term.
    # The list is one per repository, and the common dir is where one lives.
    local in_repo in_home found=0
    in_repo="$(git rev-parse --git-common-dir)/wz-nda-terms.txt"
    in_home="${HOME:-}/.config/watching-zenoh/nda-terms.txt"
    if [[ -r "$in_repo" ]]; then
        printf 'git\t%s\n' "$in_repo"
        found=1
    fi
    if [[ -n "${HOME:-}" && -r "$in_home" ]]; then
        printf 'home\t%s\n' "$in_home"
        found=1
    fi
    if [[ $found -eq 0 ]]; then
        printf 'git\t%s\n' "$in_repo"
    fi
}

# wz_nda_terms_readable — 0 when a term list exists to be read. The commit-msg
# hook asks first: at commit time an absent list must not block every commit of
# a fresh clone. The push gate is the one that refuses on absence.
wz_nda_terms_readable() {
    local where file
    while IFS=$'\t' read -r where file; do
        [[ -r "$file" ]] || return 1
    done < <(_wz_nda_terms_files)
}

# _wz_nda_prepare <dir> — split the terms of every list into <dir>/fixed (words)
# and <dir>/patterns (shapes, `re:` stripped), and set WZ_NDA_TERM_COUNT and
# WZ_NDA_LISTS (each list read: where it was found and its count of terms).
#   0 = ready to scan     1 = refuse (unreadable, empty undeclared, bad pattern)
#   3 = every list declared empty: nothing to match, the caller passes
_wz_nda_prepare() {
    local dir="$1" terms_file where wheres=() terms_files=() one count live="" sentinel=0 rc=0
    while IFS=$'\t' read -r where terms_file; do
        wheres+=("$where")
        terms_files+=("$terms_file")
    done < <(_wz_nda_terms_files)
    terms_file="${terms_files[0]}"

    if [[ ! -r "$terms_file" ]]; then
        echo "nda-scan: no term list at $terms_file" >&2
        echo "  This gate stands between a public repo and the vocabulary of a" >&2
        echo "  client document that has already leaked here once. It refuses to" >&2
        echo "  report green on an input it could not read." >&2
        echo "" >&2
        echo "  Nor at ${HOME:-~}/.config/watching-zenoh/nda-terms.txt, where a landing queue's" >&2
        echo "  integrator account receives it (the fleet registry's hook_files)." >&2
        echo "" >&2
        echo "  Create it (it lives in .git/ so it can never be pushed):" >&2
        echo "    one protected term per line; '#' comments; blank lines ignored;" >&2
        echo "    a line 're:<pattern>' is an extended regular expression" >&2
        echo "  Or, if there is genuinely nothing to protect, declare that:" >&2
        echo "    echo '!acknowledged-empty' > $terms_file" >&2
        return 1
    fi

    # Strip comments and blanks once; the sentinel is looked for in the same
    # pass so a file holding ONLY comments cannot pass as "declared empty". A
    # list's sentinel declares that list empty, never another: the terms are the
    # union of every list read, so the scan passes as declared empty only where
    # no list holds a term.
    WZ_NDA_LISTS=""
    local i
    for i in "${!terms_files[@]}"; do
        terms_file="${terms_files[$i]}"
        one="$(grep -v '^[[:space:]]*#' "$terms_file" | grep -v '^[[:space:]]*$' || true)"
        if grep -qx '!acknowledged-empty' <<<"$one"; then
            sentinel=1
            one="$(grep -vx '!acknowledged-empty' <<<"$one" || true)"
        fi
        count=0
        if [[ -n "$one" ]]; then
            count="$(grep -c . <<<"$one" || true)"
            live+="${live:+$'\n'}$one"
        fi
        WZ_NDA_LISTS+="${WZ_NDA_LISTS:+, }${wheres[$i]} $count term(s)"
    done

    WZ_NDA_TERM_COUNT=0
    if [[ -n "$live" ]]; then
        live="$(sort -u <<<"$live")"
        WZ_NDA_TERM_COUNT="$(grep -c . <<<"$live" || true)"
    fi
    terms_file="$(printf '%s and ' "${terms_files[@]}")"
    terms_file="${terms_file% and }"

    if [[ "$WZ_NDA_TERM_COUNT" -eq 0 ]]; then
        if [[ $sentinel -eq 1 ]]; then
            return 3
        fi
        echo "nda-scan: $terms_file holds no terms and no '!acknowledged-empty'" >&2
        echo "  An empty word list matches nothing and greens every push, which is" >&2
        echo "  a passing exit code for a check that did not run." >&2
        return 1
    fi

    : > "$dir/fixed"
    : > "$dir/patterns"
    grep -v '^re:' <<<"$live" > "$dir/fixed" || true
    { grep '^re:' <<<"$live" || true; } | sed 's/^re://' > "$dir/patterns"

    if [[ -s "$dir/patterns" ]]; then
        # An empty pattern matches every line; one that does not compile makes
        # grep exit 2 and the caller's `|| true` would read that as "no match".
        if grep -q '^$' "$dir/patterns"; then
            echo "nda-scan: a 're:' term in $terms_file is empty; it would match every line" >&2
            return 1
        fi
        grep -E -f "$dir/patterns" </dev/null >/dev/null 2>&1 || rc=$?
        if [[ $rc -ge 2 ]]; then
            echo "nda-scan: a 're:' term in $terms_file is not a valid extended regular expression" >&2
            echo "  A pattern that cannot compile matches nothing, which would green every push." >&2
            return 1
        fi
    fi
    return 0
}

# _wz_nda_report_terms <matches> — the matched terms, one per line, on stderr.
_wz_nda_report_terms() {
    printf '%s\n' "$1" | sed 's/^/  term: /' >&2
}

# _wz_nda_matches <dir> — text on stdin; prints each distinct term it matched,
# one per line, and nothing when it matched none.
_wz_nda_matches() {
    local dir="$1" text
    text="$(cat)"
    {
        grep -oiwF -f "$dir/fixed" <<<"$text" || true
        grep -oE -f "$dir/patterns" <<<"$text" || true
    } | sort -u
}

# _wz_nda_hit_lines <dir> — text on stdin; prints the number of each line that holds a term,
# one per line, ascending: each half of the list matched once over the whole text.
_wz_nda_hit_lines() {
    local dir="$1" text
    text="$(cat)"
    {
        grep -niwF -f "$dir/fixed" <<<"$text" || true
        grep -nE -f "$dir/patterns" <<<"$text" || true
    } | cut -d: -f1 | sort -nu
}

# _wz_nda_added_lines <range> — every line the range adds, as `<file><TAB><line>`.
#
# The ledger is ONE append-only record across the store's main file and the segments
# its frozen entries are sealed into (mnemosyne Round 1344). A line the range removes
# from one ledger file and adds to another MOVED: it was published where it stood, and
# the move discloses nothing, so it is not an added line here. Exact lines, counted, so
# a line added once more than it was removed is still added. Every other file is read
# as before. One pass, because a sealing range is tens of megabytes of diff.
_wz_nda_added_lines() {
    git diff -U0 "$1" 2>/dev/null | awk '
        function ledger(f) {
            return f == "docs/.atomic/workspace.atomic.json" ||
                   f ~ /^docs\/\.atomic\/ledger\/[^\/]*\.json$/
        }
        /^diff --git / { file = $0; sub(/^.* b\//, "", file); hunk = 0; next }
        /^@@/ { hunk = 1; next }
        !hunk { next }
        /^-/ { if (ledger(file)) removed[substr($0, 2)]++; next }
        /^\+/ {
            if (ledger(file)) { n++; pfile[n] = file; pline[n] = substr($0, 2) }
            else print file "\t" substr($0, 2)
            next
        }
        END {
            for (i = 1; i <= n; i++) {
                if (removed[pline[i]] > 0) { removed[pline[i]]--; continue }
                print pfile[i] "\t" pline[i]
            }
        }'
}

# wz_nda_scan <range>  e.g. wz_nda_scan "origin/main..HEAD"
# 0 = clean, 1 = blocked, 2 = the term list, which is this machine's, gave nothing to match.
wz_nda_scan() {
    local range="$1" dir rc=0 hits=0 file="" line found
    dir="$(mktemp -d)"
    _wz_nda_prepare "$dir" || rc=$?
    case $rc in
        0) ;;
        3)
            rm -rf "$dir"
            echo "nda-scan: term list DECLARED EMPTY — nothing to match (lists: $WZ_NDA_LISTS)."
            return 0
            ;;
        *)
            rm -rf "$dir"
            return 2
            ;;
    esac

    # A range git cannot read (a commit this clone does not hold, a misspelt end)
    # gives no added line and no message below, which would read as clean.
    if ! git rev-list --count "$range" -- >/dev/null 2>&1; then
        rm -rf "$dir"
        echo "nda-scan: git cannot read the range $range, so nothing in it was scanned" >&2
        echo "  (lists: $WZ_NDA_LISTS)." >&2
        return 2
    fi

    # Added lines only: a diff that DELETES protected text is a scrub, and
    # blocking it would block the fix. The whole set is matched once, and only the
    # lines that match are read again, to name the file and the terms of each: a
    # range of many lines costs two greps, not three a line.
    local added hit_lines
    added="$(_wz_nda_added_lines "$range")"
    hit_lines="$(cut -f2- <<<"$added" | _wz_nda_hit_lines "$dir")"
    if [[ -n "$hit_lines" ]]; then
        while IFS=$'\t' read -r file line; do
            found="$(_wz_nda_matches "$dir" <<<"$line")"
            echo "nda-scan: BLOCKED — protected vocabulary in ${file:-<unknown>}" >&2
            _wz_nda_report_terms "$found"
            hits=1
        done < <(awk 'NR == FNR { hit[$1] = 1; next } FNR in hit' <(printf '%s\n' "$hit_lines") \
            <(printf '%s\n' "$added"))
    fi

    # The commit MESSAGES in the range, which is where the known incident put it.
    found="$(git log --format=%B "$range" 2>/dev/null | _wz_nda_matches "$dir" || true)"
    if [[ -n "$found" ]]; then
        echo "nda-scan: BLOCKED — protected vocabulary in a commit message" >&2
        _wz_nda_report_terms "$found"
        hits=1
    fi

    rm -rf "$dir"

    if [[ $hits -ne 0 ]]; then
        echo "" >&2
        echo "  Rewrite the material in this repo's OWN vocabulary — what it" >&2
        echo "  REQUIRES, not what it is called. Do not push and scrub after:" >&2
        echo "  origin is public, and a filter-repo does not un-publish." >&2
        echo "  (lists: $WZ_NDA_LISTS)" >&2
        return 1
    fi

    echo "nda-scan: clean ($WZ_NDA_TERM_COUNT term(s) checked over $range; lists: $WZ_NDA_LISTS)"
    return 0
}

# wz_nda_scan_message <file> — the same match over one commit message.
# 0 = clean (or declared empty), 1 = blocked or the list could not be used.
wz_nda_scan_message() {
    local msg_file="$1" dir rc=0 found
    dir="$(mktemp -d)"
    _wz_nda_prepare "$dir" || rc=$?
    case $rc in
        0) ;;
        3)
            rm -rf "$dir"
            return 0
            ;;
        *)
            rm -rf "$dir"
            return 1
            ;;
    esac

    found="$(_wz_nda_matches "$dir" < "$msg_file")"
    rm -rf "$dir"
    if [[ -n "$found" ]]; then
        echo "nda-scan: BLOCKED — protected vocabulary in this commit message" >&2
        _wz_nda_report_terms "$found"
        echo "  Say what the change REQUIRES in this repo's own words, not what the" >&2
        echo "  request was called elsewhere." >&2
        return 1
    fi
    return 0
}
