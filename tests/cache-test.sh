#!/usr/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# What tests/cache.sh keeps and hands on, with made-up files in a folder of its own.
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
fail() {
    echo "FAIL  cache: $1" >&2
    exit 1
}

project() {
    mkdir -p "$work/$1"/{tests,core,relay,fuzz}
    cp "$here/cache.sh" "$here/box.sh" "$here/Containerfile" "$work/$1/tests/"
    for file in Cargo.toml core/Cargo.toml relay/Cargo.toml fuzz/Cargo.toml Makefile; do
        echo 'version = "1.0.0"' >"$work/$1/$file"
    done
    printf '[[package]]\nname = "amsel-core"\n\n[[package]]\nname = "other"\nversion = "%s"\nsource = "registry"\n' \
        "${2:-1.0.0}" >"$work/$1/Cargo.lock"
    printf '[[package]]\nname = "amsel-fuzz"\n' >"$work/$1/fuzz/Cargo.lock"
}
# A podman of its own: it only tells which image there is.
mkdir "$work/bin"
# shellcheck disable=SC2016  # the stand-in expands it, not this script
printf '#!/usr/bin/bash\necho "${IMAGE:-first image}"\n' >"$work/bin/podman"
chmod +x "$work/bin/podman"
run() {
    PATH=$work/bin:$PATH AMSEL_CACHE=$work/cache "$work/$1/tests/cache.sh" "$2" >/dev/null
}

project first
box=$work/first/target/box
own=(target/release/amsel-core target/release/amsel-core.d target/release/libamsel_core.rlib
    target/release/deps/libamsel_core-1.rlib target/release/deps/amsel_core-1
    target/release/.fingerprint/amsel-core-1/lib target/release/build/amsel-core-1/out
    target/release/examples/visit target/release/incremental/x target/tmp/x
    fuzz/debug/.fingerprint/amsel-fuzz-1/lib fuzz/debug/deps/amsel_fuzz-1.d
    target/release/deps/post-2 target/release/deps/post-2.d target/release/deps/libpost-2.rmeta
    fuzz/debug/deps/first_packet-3.d fuzz/debug/deps/libfirst_packet-3.rmeta)
others=(target/release/deps/libother-1.rlib target/release/.fingerprint/other-1/lib
    fuzz/debug/deps/libother-1.rmeta cargo/registry/src/other/lib.rs target/release/deps/other-1.d)
for file in "${own[@]}" "${others[@]}" cargo/advisory-db/x; do
    mkdir -p "$(dirname "$box/$file")"
    echo "$file" >"$box/$file"
done
# What cargo notes down about the sources of each build.
dep_info() {
    echo "/amsel/target/box/$1: $2" >"$box/$1"
}
dep_info target/release/deps/post-2.d tests/post.rs
dep_info fuzz/debug/deps/first_packet-3.d "first_packet.rs ../core/src/link.rs"
dep_info target/release/deps/other-1.d /amsel/target/box/cargo/registry/src/other/lib.rs
touch -d '2001-02-03 04:05:06' "$box/cargo/registry/src/other/lib.rs"
run first keep

project second
run second fill
box=$work/second/target/box
for file in "${others[@]}"; do
    [[ -f $box/$file ]] || fail "$file of a dependency is missing"
done
for file in "${own[@]}"; do
    [[ ! -e $box/$file ]] || fail "$file was built from this project and was handed on"
done
[[ ! -e $box/cargo/advisory-db ]] || fail "the list of vulnerabilities was handed on, it has to be fetched anew"
[[ $(date -r "$box/cargo/registry/src/other/lib.rs" +%Y) == 2001 ]] || fail "the times of the files are not kept"

# What a folder has already is not overwritten.
echo mine >"$box/target/release/deps/libother-1.rlib"
run second fill
[[ $(cat "$box/target/release/deps/libother-1.rlib") == mine ]] || fail "an existing build was overwritten"

# Other dependencies, other key.
project third 2.0.0
run third fill
[[ ! -e $work/third/target/box ]] || fail "other dependencies got the same key"

# Another version of this project alone keeps the key.
project fourth
echo 'version = "2.0.0"' >"$work/fourth/Cargo.toml"
run fourth fill
[[ -d $work/fourth/target/box/target ]] || fail "a new version of the project changed the key"

# Another image, maybe another compiler, another key.
project rebuilt
IMAGE="second image" run rebuilt fill
[[ ! -e $work/rebuilt/target ]] || fail "a new container image got the same key"

# Switched off.
project fifth
AMSEL_CACHE=off "$work/fifth/tests/cache.sh" fill
[[ ! -e $work/fifth/target ]] || fail "AMSEL_CACHE=off was ignored"

# Only the last two states stay.
for version in 3 4 5; do
    project "v$version" "$version.0.0"
    mkdir -p "$work/v$version/target/box/target"
    sleep 0.05
    run "v$version" keep
done
kept=("$work"/cache/*/)
[[ ${#kept[@]} == 2 ]] || fail "${#kept[@]} states are kept instead of 2"
echo "PASS  cache: only dependencies are kept and handed on, under the right key"
