#!/usr/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Build the Android app (make apk) and start it in an emulator (make check-apk). Runs in the
# container of tests/Containerfile.apk.
#   tests/apk.sh build   with a network the first time
#   tests/apk.sh test    without a network, needs /dev/kvm; started by tests/app-call.sh
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

jobs=${JOBS:-4}
export ANDROID_USER_HOME=$PWD/target/box/android-user
export GRADLE_USER_HOME=$PWD/target/box/gradle
out=target/android
abis=(-t arm64-v8a -t x86_64 -P 34)
manifest=(--manifest-path android/native/Cargo.toml --locked "-j$jobs")

build() {
    cargo fmt --manifest-path android/native/Cargo.toml --check
    # The sound codec needs no phone: its tests run on this computer.
    RUSTFLAGS="-D warnings" cargo test "${manifest[@]}" --release --target "$(rustc --print host-tuple)"
    cargo ndk "${abis[@]}" clippy "${manifest[@]}" --release -- -D warnings
    cargo ndk "${abis[@]}" -o "$PWD/$out/jniLibs" build "${manifest[@]}" --release
    # Android 15 and later may use memory pages of 16 KiB, and then loads nothing less aligned.
    local library parts align readelf=$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-readelf
    for library in "$out"/jniLibs/{arm64-v8a,x86_64}/libamsel_native.so; do
        parts=0
        for align in $("$readelf" -lW "$library" | sed -n 's/^ *LOAD .* //p'); do
            parts=$((parts + 1))
            ((align >= 0x4000)) || parts=-99
        done
        ((parts > 0)) || {
            echo "FAIL     apk: $library is not aligned to pages of 16 KiB" >&2
            exit 1
        }
    done
    gradle -p android --no-daemon --max-workers="$jobs" --project-cache-dir "$PWD/target/box/gradle-project" \
        :app:lintRelease :app:assembleRelease :app:assembleDebug
    # The target of docs/development/android.md: what a phone has to fetch.
    local size
    size=$(stat -c %s "$out/app/outputs/apk/release/app-arm64-v8a-release-unsigned.apk")
    ((size <= 13000000)) || {
        echo "FAIL     apk: the APK for the phone has $size bytes, more than 13000000" >&2
        exit 1
    }
    echo "INFO     apk: $size bytes for the phone"
    echo "PASS     apk: built and lint passed, $out/app/outputs/apk/release/app-arm64-v8a-release-unsigned.apk"
}

# Waits for the text on the screen of the emulator and keeps a picture of it as $2.
shows() {
    local i
    for ((i = 0; i < 30; i++)); do
        adb shell uiautomator dump /sdcard/view.xml >/dev/null 2>&1 || true
        if adb shell cat /sdcard/view.xml 2>/dev/null | grep -qF "$1"; then
            adb exec-out screencap -p >"$out/$2.png"
            return 0
        fi
        sleep 2
    done
    echo "FAIL     apk: the app does not show: $1" >&2
    adb exec-out screencap -p >"$out/$2-missing.png" || true
    adb logcat -d -b crash >&2
    return 1
}

# Restarts the service of adb on the emulator with “adb $1”, until it runs as the user $2. The answer
# to the command can get lost in this restart.
user() {
    local i
    for ((i = 0; i < 10; i++)); do
        adb "$1" >/dev/null 2>&1 || true
        sleep 1
        adb wait-for-device
        [[ $(adb shell id -u 2>/dev/null | tr -d '\r') != "$2" ]] || return 0
    done
    echo "FAIL     apk: adb $1 has no effect" >&2
    return 1
}

# Scrolls the page until the text $1 is on the screen and keeps a picture of it as $2.
scrolls() {
    local i
    for ((i = 0; i < 8; i++)); do
        adb shell uiautomator dump /sdcard/view.xml >/dev/null 2>&1 || true
        adb shell cat /sdcard/view.xml 2>/dev/null | grep -qF "text=\"$1\"" && break
        adb shell input swipe 168 600 168 350 800 # slow, so that the page stops with the finger
        sleep 1
    done
    shows "$1" "$2"
}

# Taps what carries the text $1 on the screen seen last.
taps() {
    local left top right bottom
    read -r left top right bottom <<<"$(adb shell cat /sdcard/view.xml |
        grep -oE "(text|content-desc)=\"$1\"[^>]*bounds=\"[^\"]*\"" |
        sed -n '1s/.*bounds="\[\([0-9]*\),\([0-9]*\)\]\[\([0-9]*\),\([0-9]*\)\]"/\1 \2 \3 \4/p')"
    [[ -n $bottom ]] || {
        echo "FAIL     apk: nothing to tap with the text: $1" >&2
        return 1
    }
    sleep 1
    adb shell input tap $(((left + right) / 2)) $(((top + bottom) / 2))
}

# Pictures of the start of the app, light and dark. tools/app-colours.py measures the contrasts.
looks() {
    local shown=$1 name=$2 mode night
    for mode in light dark; do
        night=no
        [[ $mode == light ]] || night=yes
        adb shell cmd uimode night "$night" >/dev/null
        adb shell am force-stop de.wg.amsel
        adb shell am start -W -n de.wg.amsel/.MainActivity >/dev/null
        shows "$shown" "$name-$mode"
    done
    adb shell cmd uimode night no >/dev/null
}

# Pictures of the start of the app with large text, light and dark, where the logo takes its room
# too. With a third word it is tapped and what comes then is kept as well.
large() {
    local shown=$1 name=$2 button=${3:-} night
    adb shell settings put system font_scale 2.0
    for night in no yes; do
        adb shell cmd uimode night "$night" >/dev/null
        adb shell am force-stop de.wg.amsel
        adb shell am start -W -n de.wg.amsel/.MainActivity >/dev/null
        shows "$shown" "$name-large-$night"
        if [[ -n $button ]]; then
            taps "$button"
            shows "Waiting for your guest" "waiting-$name-large-$night"
        fi
    done
    adb shell cmd uimode night no >/dev/null
    adb shell settings put system font_scale 1.0
    adb shell am force-stop de.wg.amsel
    adb shell am start -W -n de.wg.amsel/.MainActivity >/dev/null
}

# Chooses a font in the settings; after a new start it must still be chosen.
choose() {
    local font=$1 name=$2
    shows "Create link" "before-$name"
    taps Settings
    scrolls "Font licences" "choosing-$name"
    taps "$font"
    sleep 2
    adb shell am force-stop de.wg.amsel
    adb shell am start -W -n de.wg.amsel/.MainActivity >/dev/null
    shows "Create link" "start-$name"
    taps Settings
    scrolls "Font licences" "settings-$name"
    if ! adb shell cat /sdcard/view.xml | grep -qE "text=\"$font\"[^>]* checked=\"true\""; then
        echo "FAIL     apk: the font $font is not kept over a new start" >&2
        return 1
    fi
    adb shell am force-stop de.wg.amsel
    adb shell am start -W -n de.wg.amsel/.MainActivity >/dev/null
}

# The other fonts with large text, to look at: the start, the waiting page and, for the widest,
# the introduction. Ends with the default again.
fonts() {
    local prefs=/data/data/de.wg.amsel/shared_prefs/MainActivity.xml
    choose "System font" system
    large "Create link" start-system "Create link"
    # The name has an invisible place to divide it at.
    choose 'Open[^"]*Dyslexic' opendyslexic
    large "Create link" start-opendyslexic "Create link"
    # Only root reaches the settings file, which has to say that nothing was introduced yet.
    user root 0
    adb shell am force-stop de.wg.amsel
    adb shell "sed -i '/introduced/s/true/false/' $prefs"
    # All permissions are granted here, so the introduction starts with the call.
    large "Buttons in the call" tour-opendyslexic
    adb shell am force-stop de.wg.amsel
    adb shell "sed -i '/introduced/s/false/true/' $prefs"
    user unroot 2000
    adb shell am start -W -n de.wg.amsel/.MainActivity >/dev/null
    choose "Atkinson Hyperlegible" atkinson
    echo "PASS     apk: each of the three fonts is kept over a new start"
}

# What tests/app_update.py offers to the app as its next version: APKs of nothing but a manifest, one
# as a release would be, one signed with another key and one older than the app.
updates() {
    local dir=$out/updates tools=$ANDROID_HOME/build-tools/36.0.0 name code version key
    rm -rf "$dir"
    mkdir -p "$dir"
    keytool -genkeypair -keystore "$dir/other.keystore" -storepass android -keypass android -alias other \
        -keyalg RSA -keysize 2048 -validity 2 -dname CN=other >/dev/null 2>&1
    for name in newer:999999:99.99.99 foreign:999999:99.99.99 older:1:0.0.1; do
        IFS=: read -r name code version <<<"$name"
        cat >"$dir/AndroidManifest.xml" <<END
<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="de.wg.amsel"
    android:versionCode="$code" android:versionName="$version">
    <uses-sdk android:minSdkVersion="34" android:targetSdkVersion="37" />
    <application android:hasCode="false" />
</manifest>
END
        "$tools/aapt2" link --manifest "$dir/AndroidManifest.xml" -I "$ANDROID_HOME/platforms/android-37.0/android.jar" \
            -o "$dir/$name.unaligned"
        "$tools/zipalign" -f -p 4 "$dir/$name.unaligned" "$dir/$name.apk"
        key=(--ks "$AMSEL_KEYSTORE" --ks-key-alias androiddebugkey)
        [[ $name != foreign ]] || key=(--ks "$dir/other.keystore" --ks-key-alias other)
        "$tools/apksigner" sign "${key[@]}" --ks-pass pass:android --key-pass pass:android "$dir/$name.apk"
    done
}

run_test() {
    local release=$out/app/outputs/apk/release/app-x86_64-release-unsigned.apk signed=$out/amsel-test.apk
    [[ -e $release ]] || {
        echo "apk.sh: error: there is no APK yet; run 'make apk' first" >&2
        exit 1
    }
    [[ -w /dev/kvm ]] || {
        echo "BLOCKED  apk: the emulator needs /dev/kvm" >&2
        exit 3
    }

    # The emulator takes no unsigned APK. It gets the release build, signed with the throwaway key
    # the build of the debug APK made; this is also the test of tools/sign-apk.sh.
    export AMSEL_KEYSTORE=$ANDROID_USER_HOME/debug.keystore
    export AMSEL_KEYSTORE_PASSWORD=android AMSEL_KEY_PASSWORD=android AMSEL_KEY_ALIAS=androiddebugkey
    if tools/sign-apk.sh "$release" "$signed" 2>/dev/null || [[ -e $signed ]]; then
        echo "FAIL     apk: an APK signed with the wrong key was not refused" >&2
        exit 1
    fi
    AMSEL_CERT_SHA256=$(keytool -list -v -keystore "$AMSEL_KEYSTORE" -storepass android |
        sed -n 's/^.*SHA256: //p')
    export AMSEL_CERT_SHA256
    tools/sign-apk.sh "$release" "$signed"

    updates

    export ANDROID_AVD_HOME=/tmp/avd
    mkdir -p "$ANDROID_AVD_HOME"
    echo no | avdmanager create avd -n test -k "system-images;android-37.0;default;x86_64" >/dev/null
    emulator -avd test -no-window -no-audio -no-boot-anim -no-snapshot -gpu swiftshader_indirect \
        -camera-back emulated -camera-front emulated >"$out/emulator.log" 2>&1 &
    local emulator=$!
    # shellcheck disable=SC2064 # the process id of now
    trap "kill $emulator 2>/dev/null || true" EXIT
    # shellcheck disable=SC2016 # expands on the device
    timeout 600 adb wait-for-device shell 'while [ "$(getprop sys.boot_completed)" != 1 ]; do sleep 2; done' || {
        tail -n 30 "$out/emulator.log" >&2
        echo "BLOCKED  apk: the emulator did not start, see $out/emulator.log" >&2
        exit 3
    }
    # On a busy computer the freshly booted system says “System UI isn't responding” in a dialog which
    # covers the app. Its own crashes and hangs are still in the log, which tests/app_call.py reads.
    adb shell settings put global hide_error_dialogs 1

    adb install "$signed" >/dev/null
    adb logcat -c
    adb shell am start -W -n de.wg.amsel/.MainActivity >/dev/null
    shows "Camera and microphone" tour-en
    looks "Camera and microphone" tour
    large "Camera and microphone" tour
    shows "Camera and microphone" tour-en
    taps Skip
    shows "Create link" screen-en
    looks "Create link" start
    # With all it asks for, no dialog stands between the button and the waiting page.
    local permission
    for permission in CAMERA RECORD_AUDIO POST_NOTIFICATIONS ACCESS_LOCAL_NETWORK; do
        adb shell pm grant de.wg.amsel "android.permission.$permission"
    done
    large "Create link" start "Create link"
    fonts
    # What follows is tried without them again.
    for permission in CAMERA RECORD_AUDIO POST_NOTIFICATIONS ACCESS_LOCAL_NETWORK; do
        adb shell pm revoke de.wg.amsel "android.permission.$permission"
    done
    adb shell am start -W -n de.wg.amsel/.MainActivity >/dev/null
    # Cold starts until the window is drawn. The emulator draws in software, so this says how one
    # build compares with another, not what a phone needs.
    local times=() run
    for run in 1 2 3 4 5; do
        adb shell am force-stop de.wg.amsel
        # As from the launcher: only then the app looks for an update.
        times[run]=$(adb shell am start -W -a android.intent.action.MAIN -c android.intent.category.LAUNCHER \
            -n de.wg.amsel/.MainActivity | sed -n 's/^TotalTime: \([0-9]*\).*/\1/p')
    done
    echo "INFO     apk: cold start $(printf '%s\n' "${times[@]}" | sort -n | sed -n 3p) ms, median of 5 (emulator)"
    shows "Create link" screen-en
    adb shell cmd uimode night yes >/dev/null
    adb shell cmd locale set-app-locales de.wg.amsel --locales de-DE
    adb shell am start -W -n de.wg.amsel/.MainActivity >/dev/null
    shows "Link erzeugen" screen-de-dark
    # What a messenger hands over; this link has lost its secret.
    adb shell am start -W -a android.intent.action.SEND -t text/plain -n de.wg.amsel/.MainActivity \
        --es android.intent.extra.TEXT https://example.org/ >/dev/null
    shows "Der Link ist unvollständig." screen-de-incomplete
    # Opened again from the recent apps, the same text is not taken for a new link.
    adb shell am force-stop de.wg.amsel
    adb shell am start -W -f 0x00100000 -a android.intent.action.SEND -t text/plain -n de.wg.amsel/.MainActivity \
        --es android.intent.extra.TEXT https://example.org/ >/dev/null
    shows "Link erzeugen" screen-de-again
    if adb shell cat /sdcard/view.xml | grep -qF "unvollständig"; then
        echo "FAIL     apk: an old link is used again from the recent apps" >&2
        return 1
    fi
    echo "PASS     apk: the app starts on Android $(sed -n 's/.*targetSdk = //p' android/app/build.gradle.kts) and the core answers"

    # The calls: tests/app_call.py taps through them from the container next to this one.
    adb uninstall de.wg.amsel >/dev/null
    adb install -g "$out/app/outputs/apk/debug/app-x86_64-debug.apk" >/dev/null
    adb shell cmd uimode night no >/dev/null
    # Nothing answers its search for the internet here, and it would restart the network again and
    # again. Without the search it takes the network as it is.
    adb shell settings put global captive_portal_mode 0
    # A port is forwarded only to the network card of the mobile network.
    adb shell svc wifi disable
    adb shell svc data disable
    adb shell svc data enable
    adb emu redir add udp:40000:40000 >/dev/null
    cp "$(command -v adb)" "$out/adb"
    adb logcat -c
    touch "$out/calls.ready"
    timeout 1860 sh -c "until [ -e $out/calls.done ]; do sleep 1; done" || true
    adb logcat -d -b crash,main '*:W' >"$out/calls.log" || true
    adb emu kill >/dev/null 2>&1 || true
}

case ${1:-} in
build) build ;;
test) run_test ;;
*)
    echo "Usage: tests/apk.sh build|test" >&2
    exit 2
    ;;
esac
