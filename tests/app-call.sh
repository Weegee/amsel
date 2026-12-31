#!/usr/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Tests the Android app in an emulator, then its calls with the Linux program and a browser. The
# emulator and the other side run in two containers which share one network without a way out.
# Needs make apk and a release build of the program first. Names of cases as arguments run only those.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

name=amsel-app-$$
sign=target/android/calls
rm -f "$sign".*
AMSEL_BOX=apk AMSEL_BOX_NAME=$name tests/box.sh offline tests/apk.sh test &
emulator=$!
# The emulator stops by itself once this file is there.
trap 'touch "$sign.done"; wait "$emulator" || true' EXIT
until [[ -e $sign.ready ]]; do
    if ! kill -0 "$emulator" 2>/dev/null; then
        trap - EXIT
        wait "$emulator"
        exit
    fi
    sleep 1
done
status=0
tests/box.sh "beside:$name" bash -c '. tests/net.sh; exec timeout 1800 python3 tests/app_call.py "$@"' app-call "$@" || status=$?
exit "$status"
