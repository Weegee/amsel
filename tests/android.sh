#!/usr/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Build the core for Android and run its tests on an emulated ARM processor: make check-android
# Runs in the Android container. There is no Android system in it, so what this cannot show is
# the linker, the sandbox and the scheduler of a real device.
set -euo pipefail

target=aarch64-linux-android
clang=${CC_aarch64_linux_android:?is set in tests/Containerfile.android}
readelf=${NDK:?is set in tests/Containerfile.android}/bin/llvm-readelf
jobs=${JOBS:-4}
core=(-p amsel-core --release --locked --offline "-j$jobs" --target "$target")

# As in an app: a program which loads the C library of the device.
build() {
    cargo clippy "${core[@]}" --all-targets --target-dir target/box/android -- -D warnings
    cargo test "${core[@]}" --lib --no-run --message-format=json --target-dir target/box/android |
        sed -n 's/.*"executable":"\([^"]*\)".*/\1/p' >target/android-program
    program=$(cat target/android-program)
    "$readelf" -hW "$program" | grep -q 'Machine: *AArch64'
    # Android 15 and later may use memory pages of 16 KiB, and then loads nothing less aligned.
    local parts=0 align
    for align in $("$readelf" -lW "$program" | sed -n 's/^ *LOAD .* //p'); do
        parts=$((parts + 1))
        ((align >= 0x4000)) || parts=-99
    done
    ((parts > 0)) || {
        echo "FAIL     android: the program is not aligned to pages of 16 KiB" >&2
        return 1
    }
    echo "PASS     android: the core is built and linked, for pages of 16 KiB"
}

# With the C library inside, as the emulator has no Android. The C library of the NDK has some of
# Rust in it, hence the two definitions, and needs the parts of the compiler Rust leaves out.
run() {
    flags="-C target-feature=+crt-static -C link-arg=-Wl,--allow-multiple-definition"
    flags+=" -C link-arg=$("$clang" -print-libgcc-file-name)"
    CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS=$flags CARGO_PROFILE_RELEASE_LTO=off \
        cargo test "${core[@]}" --lib --target-dir target/box/android-static
    echo "PASS     android: the tests of the core pass on an emulated processor"
}

build &
first=$!
run &
second=$!
status=0
wait "$first" || status=1
wait "$second" || status=1
exit "$status"
