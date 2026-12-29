#!/usr/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Run a command inside the build and test container.
#   tests/box.sh online COMMAND...    with a network, to fetch crates
#   tests/box.sh offline COMMAND...   without any network, for the tests
#   tests/box.sh networks COMMAND...  the same, and may make networks of its own inside
#   tests/box.sh beside:NAME COMMAND...   in the network of the container NAME, see AMSEL_BOX_NAME
# AMSEL_BOX=android takes the container which builds the core for Android, AMSEL_BOX=apk the one
# which builds the Android app and starts it in an emulator.
set -euo pipefail

usage() {
    echo "Usage: tests/box.sh online|offline|networks|beside:NAME COMMAND..." >&2
    exit 2
}
[[ $# -ge 2 ]] || usage
case $1 in
online) net=() ;;
offline) net=(--network none --cap-add NET_ADMIN --cap-add NET_RAW) ;;
beside:?*) net=(--network "container:${1#beside:}" --cap-add NET_ADMIN --cap-add NET_RAW) ;;
# Without root outside, these rights and settings reach the namespaces of the container alone.
networks) net=(--network none --cap-add NET_ADMIN --cap-add NET_RAW --cap-add SYS_ADMIN --security-opt unmask=/proc/sys) ;;
*) usage ;;
esac
[[ -n ${AMSEL_BOX_NAME:-} ]] && net+=(--name "$AMSEL_BOX_NAME")
shift

command -v podman >/dev/null || {
    echo "BLOCKED: podman is missing" >&2
    exit 3
}
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
case ${AMSEL_BOX:-desktop} in
desktop) file=$root/tests/Containerfile image=localhost/amsel-box ;;
android) file=$root/tests/Containerfile.android image=localhost/amsel-android ;;
apk) file=$root/tests/Containerfile.apk image=localhost/amsel-apk ;;
*)
    echo "BLOCKED: there is no container for AMSEL_BOX=$AMSEL_BOX, only desktop, android and apk" >&2
    exit 3
    ;;
esac
image=$image:$(sha256sum "$file" | cut -c1-12)
if ! podman image exists "$image"; then
    echo "Building the container image, this takes a few minutes the first time." >&2
    mkdir -p "$root/target"
    podman build -t "$image" -f "$file" "$root/tests" >"$root/target/image.log" 2>&1 || {
        tail -n 20 "$root/target/image.log" >&2
        echo "BLOCKED: the container image could not be built, see target/image.log" >&2
        exit 3
    }
fi
gpu=()
[[ -e /dev/dri/renderD128 ]] && gpu=(--device /dev/dri)
# The emulator of Android is too slow without it.
[[ ${AMSEL_BOX:-} == apk && -w /dev/kvm ]] && gpu+=(--device /dev/kvm)
mkdir -p "$root/target/box"
exec podman run --rm --init "${net[@]}" "${gpu[@]}" --shm-size 1g --memory "${AMSEL_BOX_MEMORY:-6g}" \
    -v "$root:/amsel" -w /amsel \
    -e HOME=/tmp -e CARGO_HOME=/amsel/target/box/cargo -e CARGO_TARGET_DIR=/amsel/target/box/target \
    "$image" "$@"
