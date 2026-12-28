#!/usr/bin/env bash
# Runs the tests in a home of their own, so that nothing of yours is read or written:
#
#   scripts/test.sh [words for cargo test]
set -euo pipefail

cd "$(dirname "$(readlink -f "${BASH_SOURCE[0]}")")/.."
# rust itself still lives in the real home
export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}"
export RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"

home="$(mktemp -d "${TMPDIR:-/tmp}/reef-test.XXXXXX")"
clean() {
    case "$home" in
        */reef-test.*) rm -rf -- "$home" ;;
    esac
}
trap clean EXIT
mkdir -m 700 "$home/run"
export HOME="$home"
export XDG_CONFIG_HOME="$home/.config" XDG_DATA_HOME="$home/.local/share"
export XDG_STATE_HOME="$home/.local/state" XDG_CACHE_HOME="$home/.cache"
export XDG_RUNTIME_DIR="$home/run"
# no way to the session either: no test may start a service or talk to a program that runs
export DBUS_SESSION_BUS_ADDRESS="unix:path=$home/run/none"
unset WAYLAND_DISPLAY DISPLAY

cargo test --locked "$@"
