#!/usr/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Checks the dependencies for known vulnerabilities, licences and sources. Runs in the container,
# with a network. Exit: 0 passed, 1 a finding, 3 the advisory database cannot be loaded.
set -uo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.." || exit 3

blocked() {
    echo "BLOCKED  the advisory database cannot be loaded" >&2
    exit 3
}

cargo-deny --manifest-path Cargo.toml fetch db || blocked
# The program and, with a lock file of its own, the library of the Android app.
for manifest in Cargo.toml android/native/Cargo.toml; do
    cargo-deny --manifest-path "$manifest" --config "$PWD/deny.toml" check || exit 1
done
log=$(mktemp)
for lock in Cargo.lock android/native/Cargo.lock; do
    if ! cargo-audit audit --deny warnings --file "$lock" 2>&1 | tee "$log"; then
        grep -q "couldn't fetch advisory database" "$log" && blocked
        exit 1
    fi
done
