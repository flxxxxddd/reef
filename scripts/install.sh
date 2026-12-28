#!/usr/bin/env bash
# Puts the built programs, their menu entries, icons and services in place, or takes them away.
#
#   scripts/install.sh install [--prefix DIR] [--destdir DIR]
#   scripts/install.sh uninstall [--prefix DIR] [--destdir DIR]
#
# --prefix   where it goes, ~/.local without it; /usr for a package
# --destdir  a folder in front of the prefix, for those who make packages
#
# It changes no defaults: which program opens what stays as it is. docs/install.md tells how to change that.
set -euo pipefail

root="$(cd "$(dirname "$(readlink -f "${BASH_SOURCE[0]}")")/.." && pwd)"
what="${1:-}"
[ $# -eq 0 ] || shift
prefix="${HOME:-}/.local"
destdir=""
while [ $# -gt 0 ]; do
    case "$1" in
        --prefix) prefix="${2:?--prefix wants a folder}"; shift 2 ;;
        --destdir) destdir="${2:?--destdir wants a folder}"; shift 2 ;;
        *) echo "install.sh: what is $1?" >&2; exit 2 ;;
    esac
done
case "$prefix" in
    /*) ;;
    *) echo "install.sh: the prefix has to begin with /" >&2; exit 2 ;;
esac

built="${CARGO_TARGET_DIR:-$root/target}/release"
bin="$destdir$prefix/bin"
share="$destdir$prefix/share"
# systemd looks for units of the user in share when they are not from a package
case "$prefix" in
    /usr | /usr/local) units="$destdir$prefix/lib/systemd/user" ;;
    *) units="$share/systemd/user" ;;
esac

apps=()
for f in "$root"/apps/*/Cargo.toml; do
    apps+=("$(basename "$(dirname "$f")")")
done

# a file with the folder of the programs written into it
fill() {
    mkdir -p "$(dirname "$2")"
    sed "s|@BINDIR@|$prefix/bin|g" "$1" >"$2"
    chmod 644 "$2"
}

refresh() {
    [ -z "$destdir" ] || return 0
    if command -v update-desktop-database >/dev/null; then
        update-desktop-database -q "$share/applications" 2>/dev/null || true
    fi
    if command -v gtk-update-icon-cache >/dev/null && [ -f "$share/icons/hicolor/index.theme" ]; then
        gtk-update-icon-cache -q "$share/icons/hicolor" 2>/dev/null || true
    fi
}

case "$what" in
    install)
        for a in "${apps[@]}"; do
            [ -x "$built/reef-$a" ] || {
                echo "install.sh: $built/reef-$a is not built, run: cargo build --release" >&2
                exit 1
            }
        done
        for a in "${apps[@]}"; do
            # beside the old one and then over it: a running program keeps its file
            install -Dm755 "$built/reef-$a" "$bin/.reef-$a.new"
            mv "$bin/.reef-$a.new" "$bin/reef-$a"
            install -Dm644 "$root/packaging/applications/cloud.cyka.reef.$a.desktop" -t "$share/applications"
            install -Dm644 "$root/packaging/icons/cloud.cyka.reef.$a.svg" -t "$share/icons/hicolor/scalable/apps"
        done
        for f in "$root"/packaging/dbus/*.in; do
            fill "$f" "$share/dbus-1/services/$(basename "$f" .in)"
        done
        fill "$root/packaging/systemd/reef-burrow.service.in" "$units/reef-burrow.service"
        install -Dm644 "$root/packaging/portal/reef.portal" -t "$share/xdg-desktop-portal/portals"
        install -Dm644 "$root"/LICENSE-MIT "$root"/LICENSE-APACHE "$root"/THIRD-PARTY.md -t "$share/licenses/reef"
        install -Dm644 "$root/crates/coral/icons/LICENSE" "$share/licenses/reef/LICENSE-TABLER"
        refresh
        echo "${#apps[@]} programs are in $destdir$prefix"
        case ":$PATH:" in
            *":$prefix/bin:"*) ;;
            *) [ -n "$destdir" ] || echo "$prefix/bin is not in your PATH, the menu will not find them" ;;
        esac
        ;;
    uninstall)
        for a in "${apps[@]}"; do
            rm -f "$bin/reef-$a" \
                "$share/applications/cloud.cyka.reef.$a.desktop" \
                "$share/icons/hicolor/scalable/apps/cloud.cyka.reef.$a.svg"
        done
        for f in "$root"/packaging/dbus/*.in; do
            rm -f "$share/dbus-1/services/$(basename "$f" .in)"
        done
        rm -f "$units/reef-burrow.service" "$share/xdg-desktop-portal/portals/reef.portal"
        for f in LICENSE-MIT LICENSE-APACHE LICENSE-TABLER THIRD-PARTY.md; do
            rm -f "$share/licenses/reef/$f"
        done
        [ ! -d "$share/licenses/reef" ] || rmdir --ignore-fail-on-non-empty "$share/licenses/reef"
        refresh
        echo "the programs are gone; settings and notes are still in ~/.config/reef and ~/.local/state/reef"
        ;;
    *)
        sed -n '2,11s/^# \{0,1\}//p' "$0"
        exit 2
        ;;
esac
