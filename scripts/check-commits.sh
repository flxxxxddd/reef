#!/usr/bin/env bash
# Whether the commits follow CONTRIBUTING.md:
#
#   scripts/check-commits.sh [RANGE]   all of HEAD without a range
set -euo pipefail

types='feat|fix|docs|style|refactor|perf|test|build|ci|chore|revert'
bad=0
while IFS= read -r line; do
    subject="${line#* }"
    if ! grep -qE "^($types)(\([a-z0-9-]+\))?!?: [^ ].*[^.]$" <<<"$subject"; then
        echo "not a conventional commit: $line" >&2
        bad=1
    elif [ "${#subject}" -gt 72 ]; then
        echo "longer than 72 letters: $line" >&2
        bad=1
    fi
done < <(git log --no-merges --format='%h %s' "${1:-HEAD}")
if git log --format=%B "${1:-HEAD}" | grep -iE '^co-authored-by:' >&2; then
    echo "no co-author lines, please" >&2
    bad=1
fi
exit "$bad"
