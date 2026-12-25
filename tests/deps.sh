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
cargo-deny --manifest-path Cargo.toml --config deny.toml check || exit 1
log=$(mktemp)
if ! cargo-audit audit --deny warnings 2>&1 | tee "$log"; then
    grep -q "couldn't fetch advisory database" "$log" && blocked
    exit 1
fi
