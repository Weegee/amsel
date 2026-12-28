#!/usr/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Sign the APK of Amsel and check that it carries the certificate of Amsel. This script never makes
# a key.
#   tools/sign-apk.sh UNSIGNED.apk SIGNED.apk
# From the environment: AMSEL_KEYSTORE (path), AMSEL_KEYSTORE_PASSWORD, AMSEL_KEY_ALIAS,
# AMSEL_KEY_PASSWORD, ANDROID_HOME. AMSEL_CERT_SHA256 replaces the certificate, for the tests.
# Exit: 0 signed, 1 failed, 2 usage.
set -euo pipefail

[[ $# -eq 2 ]] || {
    echo "Usage: tools/sign-apk.sh UNSIGNED.apk SIGNED.apk" >&2
    exit 2
}
for name in AMSEL_KEYSTORE AMSEL_KEYSTORE_PASSWORD AMSEL_KEY_ALIAS AMSEL_KEY_PASSWORD ANDROID_HOME; do
    [[ -n ${!name:-} ]] || {
        echo "sign-apk.sh: error: $name is not set" >&2
        exit 2
    }
done
expected=${AMSEL_CERT_SHA256:-1B:68:1D:DC:EA:15:D2:F0:3C:06:CA:42:CA:F1:A5:F8:40:AC:7A:0D:86:EF:64:36:09:B9:93:F7:1F:24:3D:3F}
expected=${expected//:/}
apksigner=$(find "$ANDROID_HOME/build-tools" -maxdepth 2 -name apksigner | sort -V | tail -n 1)
[[ -n $apksigner ]] || {
    echo "sign-apk.sh: error: no apksigner in $ANDROID_HOME/build-tools" >&2
    exit 1
}

"$apksigner" sign --ks "$AMSEL_KEYSTORE" --ks-key-alias "$AMSEL_KEY_ALIAS" \
    --ks-pass env:AMSEL_KEYSTORE_PASSWORD --key-pass env:AMSEL_KEY_PASSWORD --out "$2" "$1"
found=$("$apksigner" verify --print-certs "$2" | sed -n 's/^.*certificate SHA-256 digest: //p' | sort -u)
if [[ ${found,,} != "${expected,,}" ]]; then
    rm -f -- "$2" "$2.idsig"
    echo "sign-apk.sh: error: the key in the keystore is not the key of Amsel; nothing was kept" >&2
    exit 1
fi
rm -f -- "$2.idsig"
