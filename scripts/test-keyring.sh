#!/usr/bin/env bash
# Runs the keyring tests of store/secrets.rs on Linux against a throwaway GNOME Keyring: its own D-Bus session and
# its own home folder, so your real keyring is not touched. Needs gnome-keyring, dbus and procps.
# It ends the gnome-keyring-daemon processes of its user, so it only runs in a container or on CI.
set -euo pipefail
[ -n "${CI:-}" ] || [ -e /.dockerenv ] || [ -e /run/.containerenv ] || { echo "Run this in a container: it ends your keyring" >&2; exit 1; }
cd "$(dirname "$0")/../desktop/src-tauri"
cargo test --locked --lib --no-run
CARGO_HOME=${CARGO_HOME:-$HOME/.cargo} RUSTUP_HOME=${RUSTUP_HOME:-$HOME/.rustup}
export CARGO_HOME RUSTUP_HOME
run() { # <setup command> <test name>
  local home; home=$(mktemp -d)
  HOME=$home XDG_DATA_HOME=$home/data XDG_RUNTIME_DIR=$home dbus-run-session -- bash -c \
    "$1; cargo test --locked --lib -- --ignored --exact store::secrets::tests::$2" | tee "$home.log"
  pkill -u "$(id -u)" gnome-keyring-d || true
  grep -q '^test result: ok. 1 passed' "$home.log"  # a renamed test must not pass by not running
  rm -rf -- "$home" "$home.log"
}
unlock='printf test | gnome-keyring-daemon --unlock --components=secrets >/dev/null; sleep 1'
run true new_keyring_without_a_default_collection_is_unavailable
run "$unlock" keyring_keeps_changes_and_deletes_a_password
run "$unlock" restarted_keyring_is_used_again
