// SPDX-License-Identifier: GPL-3.0-or-later
plugins {
    id("com.android.application")
}

layout.buildDirectory = rootDir.resolve("../target/android/app")

// One version for the program and the app, from the root Cargo.toml.
// versionCode = MAJOR*10000 + MINOR*100 + PATCH.
val amselVersion = rootDir.resolve("../Cargo.toml").readLines()
    .first { it.startsWith("version = ") }
    .substringAfter('"').substringBefore('"')
val (major, minor, patch) = amselVersion.split(".").map { it.toInt() }

android {
    namespace = "de.wg.amsel"
    compileSdk {
        version = release(37) { minorApiLevel = 0 }
    }
    buildToolsVersion = "36.0.0"

    defaultConfig {
        applicationId = "de.wg.amsel"
        minSdk = 34
        targetSdk = 37
        versionCode = major * 10000 + minor * 100 + patch
        versionName = amselVersion
    }

    // One APK for each processor: a phone gets no library which only the emulator needs.
    splits.abi {
        isEnable = true
        reset()
        include("arm64-v8a", "x86_64")
        isUniversalApk = false
    }

    // Signed after the build by tools/sign-apk.sh, so that no key is near Gradle.
    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"))
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    // The library of the core, built by cargo-ndk before Gradle runs.
    sourceSets.getByName("main").jniLibs.directories.add(rootDir.resolve("../target/android/jniLibs").path)

    // The fonts, which the program on the PC installs as well.
    sourceSets.getByName("main").res.directories.add(rootDir.resolve("../fonts").path)

    lint {
        abortOnError = true
        warningsAsErrors = true
        // These depend on what was published since, not on this code.
        disable += listOf("GradleDependency", "NewerVersionAvailable", "AndroidGradlePluginVersion", "OldTargetApi")
    }
}
