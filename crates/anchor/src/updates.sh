#!/usr/bin/env bash
# Pending updates of pacman, the AUR and flatpak, without root and without touching the package lists of the system.
#   check     fetch fresh lists (up to ~15 MB) into the cache and count
#   recount   count again from the lists already here, no network
#   upgrade   update everything in this terminal: it asks before doing anything, then the flatpaks, then recount
# What was found goes into $REEF_NEWS. Every tool may be missing: what it knows about is left out.
set -uo pipefail
export LC_ALL=C CHECKUPDATES_DB="${XDG_CACHE_HOME:-$HOME/.cache}/reef/updates"
state="${REEF_NEWS:?}"
has() { command -v "$1" >/dev/null; }
helper=; for h in paru yay; do if has "$h"; then helper=$h; break; fi; done
mkdir -p "$CHECKUPDATES_DB" "${state%/*}"

in_snapshot() { grep -q 'subvol=/@/.snapshots' /proc/cmdline || findmnt -no FSTYPE,OPTIONS / | grep -qE '^overlay|subvol=/@/\.snapshots'; }
as_json() { jq -Rn '[inputs | split(" ") | select(length >= 4) | {name: .[0], old: .[1], new: .[3]}]'; }
save() { jq "$@" > "$state.new" && mv "$state.new" "$state"; }
old() { jq -c "$1" "$state" 2>/dev/null || echo "$2"; }

# flathub as it was looked at last; with "fresh" it is asked again. a new build may have the same version
flats() {
    has flatpak || { echo '[]'; return; }
    local how=--cached

    [ "${1:-}" = fresh ] && { how=; timeout 120 flatpak update --system --appstream --noninteractive >/dev/null 2>&1; }

    # shellcheck disable=SC2086
    timeout 60 flatpak remote-ls --app --updates $how --columns=application,name,version 2>/dev/null |
        jq -Rnc --argjson have "$(flatpak list --app --columns=application,version 2>/dev/null | jq -Rn '[inputs | split("\t") | {(.[0]): (.[1] // "")}] | add // {}')" \
            '[inputs | split("\t") | select(length >= 2) | {id: .[0], name: .[1], old: ($have[.[0]] // ""), new: (.[2] // "")}] | unique_by(.id)'
}

# "name old -> new" lines; an aur package updated since the last check drops out
count() {
    local checked="$1" error="$2" aur="$3" repo flatpak
    flatpak=$(flats "${4:-}")
    repo='[]'; if has checkupdates; then repo=$(checkupdates --nocolor --nosync 2>/dev/null | as_json); fi
    aur=$(jq -c --argjson have "$(pacman -Qm 2>/dev/null | jq -Rn '[inputs | split(" ") | {(.[0]): .[1]}] | add // {}')" \
        '[.[] | select($have[.name] == .old)]' <<< "$aur")
    save -n --argjson checked "$checked" --arg error "$error" --argjson repo "$repo" --argjson aur "${aur:-[]}" --argjson flatpak "${flatpak:-[]}" \
        --argjson snapshot "$(in_snapshot && echo true || echo false)" '$ARGS.named'
}

check() {
    local error="" aur code
    if has checkupdates; then
        timeout 600 checkupdates --nocolor >/dev/null 2>&1; code=$?
        [ "$code" = 0 ] || [ "$code" = 2 ] || error="some package lists did not download"
    elif has pacman; then error="pacman-contrib is needed to look for updates of packages"; fi
    # exits 1 both for "nothing" and for a failure: only the failure talks
    : > "$CHECKUPDATES_DB/aur.err"; aur=
    # only paru has to be told that packages built from git are not asked about
    if [ "$helper" = paru ]; then aur=$(timeout 60 paru -Qua --nodevel --color never 2>"$CHECKUPDATES_DB/aur.err")
    elif [ -n "$helper" ]; then aur=$(timeout 60 "$helper" -Qua --color never 2>"$CHECKUPDATES_DB/aur.err"); fi
    if [ -z "$aur" ] && grep -qi '^error' "$CHECKUPDATES_DB/aur.err"; then
        error="${error:+$error, }the aur did not answer"
        aur=$(old '.aur // []' '[]')
    else
        aur=$(as_json <<< "$aur")
    fi
    # a failed check does not count as fresh, but it is not retried at every bar start either
    count "$(date +%s)" "$error" "$aur" fresh
}

recount() { count "$(old '.checked // 0' 0)" "$(jq -r '.error // ""' "$state" 2>/dev/null)" "$(old '.aur // []' '[]')"; }

has jq || { echo "jq is needed to look for updates" >&2; exit 1; }
case "${1:-}" in
    check) exec 9> "$CHECKUPDATES_DB/lock"; flock -n 9 || exit 0; check ;;
    recount) recount ;;
    upgrade)
        if in_snapshot; then
            echo "!! this is a snapshot: updates would be gone after a reboot. start the system itself first."
        else
            if [ -n "$helper" ]; then "$helper" -Syu; elif has pacman; then sudo pacman -Syu; fi
            if has flatpak && [ "$(old '.flatpak // [] | length' 0)" -gt 0 ]; then echo; flatpak update; fi
            recount
        fi
        printf '\nenter to close '; read -r _ ;;
    *) echo "check | recount | upgrade" >&2; exit 2 ;;
esac
