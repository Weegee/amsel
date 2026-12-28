// SPDX-License-Identifier: GPL-3.0-or-later
// Built in a container only: make apk
plugins {
    id("com.android.application") version "9.5.3" apply false
}

layout.buildDirectory = rootDir.resolve("../target/android/root")
