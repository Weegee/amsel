#!/usr/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Run a command inside the build and test container.
#   tests/box.sh online COMMAND...    with a network, to fetch crates
#   tests/box.sh offline COMMAND...   without any network, for the tests
set -euo pipefail

usage() {
    echo "Usage: tests/box.sh online|offline COMMAND..." >&2
    exit 2
}
[[ $# -ge 2 ]] || usage
case $1 in
online) net=() ;;
offline) net=(--network none --cap-add NET_ADMIN --cap-add NET_RAW) ;;
*) usage ;;
esac
shift

command -v podman >/dev/null || {
    echo "BLOCKED: podman is missing" >&2
    exit 3
}
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
image=localhost/amsel-box:$(sha256sum "$root/tests/Containerfile" | cut -c1-12)
if ! podman image exists "$image"; then
    echo "Building the container image, this takes a few minutes the first time." >&2
    mkdir -p "$root/target"
    podman build -t "$image" -f "$root/tests/Containerfile" "$root/tests" >"$root/target/image.log" 2>&1 || {
        tail -n 20 "$root/target/image.log" >&2
        echo "BLOCKED: the container image could not be built, see target/image.log" >&2
        exit 3
    }
fi
gpu=()
[[ -e /dev/dri/renderD128 ]] && gpu=(--device /dev/dri)
mkdir -p "$root/target/box"
exec podman run --rm --init "${net[@]}" "${gpu[@]}" --shm-size 1g --memory "${AMSEL_BOX_MEMORY:-6g}" \
    -v "$root:/amsel" -w /amsel \
    -e HOME=/tmp -e CARGO_HOME=/amsel/target/box/cargo -e CARGO_TARGET_DIR=/amsel/target/box/target \
    "$image" "$@"
