// SPDX-License-Identifier: GPL-3.0-or-later
package de.wg.amsel

import android.view.Surface

/** The core of Amsel in Rust, see android/native/src/app.rs, which also lists commands and events. */
object Core {
    init {
        System.loadLibrary("amsel_native")
    }

    /** The version of the link format, or -1 if the core does not work on this device. */
    external fun selfTest(): Int

    /** 0 for a link this version can open, 1 for an incomplete one, 2 for one of another version. */
    external fun check(link: String): Int

    /** The guest page as long as the person names no other one. */
    external fun defaultPage(): String

    /** Whether this address can be the guest page of a link. */
    external fun checkPage(page: String): Boolean

    /** Makes room for the commands and events of a new call; false if the system refuses. */
    external fun prepare(): Boolean

    /** Runs the prepared call on this thread until it is over, and returns the last event. */
    external fun run(link: String, page: String, camera: String, test: Boolean, port: Int): String?

    /** Waits for the next event; null once there will be none. */
    external fun next(): String?

    external fun command(command: String)

    /** The report of the running or the last call as JSON; null before the first one. */
    external fun report(version: String): String?

    /** Shows the own picture or the other one here. The old surface is free when this returns. */
    external fun show(own: Boolean, surface: Surface?)

    /** How far the screen is turned, in degrees. */
    external fun turn(degrees: Int)
}
