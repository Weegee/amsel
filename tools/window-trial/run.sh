#!/usr/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Builds the trial windows and measures them against the GTK window, everything in the container.
#   tools/window-trial/run.sh [ROUNDS]    six rounds without a number, about three minutes each
# Nothing appears on the screen. Leave the computer alone meanwhile: disturbed rounds are repeated.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
rounds=${1:-6}
[[ $rounds =~ ^[1-9][0-9]*$ ]] || {
    echo "Usage: tools/window-trial/run.sh [ROUNDS]" >&2
    exit 2
}
box=tests/box.sh
$box online cargo fetch --locked
$box offline cargo build --release --locked --offline -j"${JOBS:-4}"
for name in wayland slint; do
    tools/window-trial/stage.sh "$name"
    $box online cargo fetch --manifest-path "target/window-trial/$name/Cargo.toml"
    $box offline cargo build --release --offline -j"${JOBS:-4}" --manifest-path "target/window-trial/$name/Cargo.toml"
done
rm -f target/window-trial/results.jsonl
for ((round = 1; round <= rounds; round++)); do
    $box offline bash -c ". tests/net.sh && python3 tools/window-trial/trial.py $round"
done
$box offline python3 tools/window-trial/trial.py --summary
