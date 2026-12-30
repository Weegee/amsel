#!/usr/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Keeps the built dependencies of the checks, so that a fresh work folder does not compile them
# again. Nothing built from this project is kept, and no release is built from this cache.
#   tests/cache.sh fill   copies them into target/box, where there are none yet
#   tests/cache.sh keep   stores those of target/box under a key of their own
# The key names the dependencies of the lock files, the container image with its compiler, the
# build switches and this script. AMSEL_CACHE=off switches the cache off, AMSEL_CACHE=DIR keeps it elsewhere; without
# it the cache is in ~/.cache/amsel/deps (XDG_CACHE_HOME). The last two states are kept.
# A cache which cannot be read or written never fails the checks.
set -uo pipefail

[[ $# == 1 && ($1 == fill || $1 == keep) ]] || {
    echo "Usage: tests/cache.sh fill|keep" >&2
    exit 2
}
cache=${AMSEL_CACHE:-${XDG_CACHE_HOME:-${HOME:-}/.cache}/amsel/deps}
[[ $cache == off ]] && exit 0
[[ $cache == /?* ]] || {
    echo "cache: warning: not used, $cache is no absolute path" >&2
    exit 0
}
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd) || exit 0
cd "$root" || exit 0
locks=(Cargo.lock fuzz/Cargo.lock)
# Where each part is in target/box, and its name in the cache.
parts=(cargo/registry:registry target:target fuzz:fuzz)

# The packages of the lock files: from a registry, or without one those of this project.
packages() {
    awk -v RS= -v own="$1" '/^\[\[package\]\]/ && (own == 1) != /\nsource = /' "${locks[@]}"
}

# The image as tests/box.sh names it. Its ID changes when it is built again, and with it maybe the
# compiler. Without the image there is nothing which was built with it.
image=$(podman image inspect --format '{{.Id}}' \
    "localhost/amsel-box:$(sha256sum tests/Containerfile | cut -c1-12)" 2>/dev/null) || exit 0

key=$({
    echo "$image"
    cat tests/Containerfile tests/box.sh tests/cache.sh
    # Without the versions of this project, so that a release does not start from nothing.
    grep -hv '^version = ' Cargo.toml core/Cargo.toml relay/Cargo.toml fuzz/Cargo.toml
    grep -E 'FLAGS|CARGO_PROFILE' Makefile
    packages 0
} 2>/dev/null | sha256sum | cut -c1-16)
[[ $key =~ ^[0-9a-f]{16}$ ]] || exit 0

fill() {
    local part from to
    [[ -d $cache/$key ]] || return 0
    for part in "${parts[@]}"; do
        from=$cache/$key/${part#*:} to=target/box/${part%:*}
        [[ -d $from && ! -e $to ]] || continue
        rm -rf "$to.new"
        # With the times of the files: cargo compares them.
        if mkdir -p "$(dirname "$to")" && cp -a --reflink=auto "$from" "$to.new" && mv "$to.new" "$to"; then
            echo "cache: ${part#*:} of the dependencies copied into $to"
        else
            rm -rf "$to.new"
            echo "cache: warning: ${part#*:} could not be copied, it is built anew" >&2
        fi
    done
    touch "$cache/$key"
}

# Removes what was built from this project under the folder $1: cargo compares the times of its
# sources, so an old build of another work folder could pass for theirs.
strip() {
    local name lib file stem dir
    [[ -d $1 ]] || return 0
    for name in $(packages 1 | sed -n 's/^name = "\(.*\)"$/\1/p' | sort -u); do
        lib=${name//-/_}
        find "$1" -depth \( -path "*/.fingerprint/$name-*" -o -path "*/build/$name-*" \
            -o -path "*/deps/$name-*" -o -path "*/deps/$lib-*" -o -path "*/deps/lib$lib-*" \
            -o -name "$name" -o -name "$name.d" -o -name "lib$lib.*" \) -exec rm -rf {} + || return 1
    done
    # Integration tests and fuzz targets have names of their own. Their dep-info gives them away:
    # it names sources of this project, a dependency only files below target/.
    find "$1" -type f -path '*/deps/*.d' -exec awk 'FNR == 1 {
            for (i = 2; i <= NF; i++)
                if ($i !~ /^\// || ($i ~ /^\/amsel\// && $i !~ /^\/amsel\/target\//)) { print FILENAME; nextfile }
        }' {} + | while read -r file; do
        stem=${file##*/}
        stem=${stem%.d}
        dir=${file%/*}
        rm -rf "${dir:?}/$stem" "${dir:?}/$stem".* "${dir:?}/lib$stem".*
    done
    # Examples, tests and the state between two builds are all of this project.
    find "$1" -depth -type d \( -name examples -o -name incremental -o -path "$1/tmp" \) -exec rm -rf {} +
}

copy_parts() {
    local part from
    for part in "${parts[@]}"; do
        from=target/box/${part%:*}
        [[ ! -d $from ]] || cp -a --reflink=auto "$from" "$1/${part#*:}" || return 1
    done
}

keep() {
    local new old
    if [[ -d $cache/$key ]]; then
        touch "$cache/$key"
        return 0
    fi
    [[ -d target/box/target ]] || return 0
    if ! { mkdir -p "$cache" && new=$(mktemp -d "$cache/new.XXXXXX"); }; then
        echo "cache: warning: not stored, $cache cannot be written" >&2
        return 0
    fi
    if ! { copy_parts "$new" && strip "$new/target" && strip "$new/fuzz" && mv -T "$new" "$cache/$key"; }; then
        rm -rf "$new"
        # Another run may have stored the same state in the meantime.
        [[ -d $cache/$key ]] || echo "cache: warning: the dependencies could not be stored in $cache" >&2
        return 0
    fi
    touch "$cache/$key"
    echo "cache: dependencies stored in $cache/$key"
    # The two used last stay; half copies of runs which were cut off go after a day.
    find "$cache" -mindepth 1 -maxdepth 1 -name '????????????????' -printf '%T@ %p\n' | sort -rn | tail -n +3 |
        cut -d ' ' -f 2- | while read -r old; do rm -rf "$old"; done
    find "$cache" -mindepth 1 -maxdepth 1 -name 'new.??????' -mtime +0 -exec rm -rf {} +
}

case $1 in
fill) fill ;;
keep) keep ;;
esac
exit 0
