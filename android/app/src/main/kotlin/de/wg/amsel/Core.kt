// SPDX-License-Identifier: GPL-3.0-or-later
package de.wg.amsel

/** The core of Amsel in Rust, see android/native. */
object Core {
    init {
        System.loadLibrary("amsel_native")
    }

    /** The version of the link format, or -1 if the core does not work on this device. */
    external fun selfTest(): Int
}
