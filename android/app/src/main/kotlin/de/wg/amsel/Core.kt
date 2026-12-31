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

    /**
     * Runs the prepared call on this thread until it is over, and returns the last event. `ways` says
     * how a guest from outside may get in, see [Relays.ways].
     */
    external fun run(link: String, page: String, camera: String, test: Boolean, port: Int, ways: String, contacts: String, records: String, exchange: Boolean, version: String): String?

    /** Whether a server of this kind can have this name. */
    external fun serverOk(kind: String, name: String): Boolean

    /** Asks one server, a line of [Relays.ways], and says in one word what came of it. Takes a while. */
    external fun askServer(line: String): String?

    /** Where to ask Cloudflare for access with this key and what to send, two lines; null for no key. */
    external fun cloudflare(id: String, token: String): String?

    /** The public servers a call may ask, as the person reads them. */
    external fun publicServer(): String

    /** Waits for a phone to become a contact; 0 once it is one, see android/native/src/contacts.rs. */
    external fun addContact(page: String, me: String, name: String, port: Int, pairing: Pairing): Int

    /** Stops `addContact`, or clears that wish before the next one. */
    external fun stopAdding(stop: Boolean)

    /** The notification of a call to a contact as lines; null if the keys are of no use. */
    external fun ringContact(name: String, keys: String, link: String, body: String): String?

    /** The guest page this contact has. */
    external fun contactPage(name: String, keys: String): String?

    /** The QR code of a link, a line of 0 and 1 for each row. */
    external fun code(link: String): String?

    /** Waits for the next event; null once there will be none. */
    external fun next(): String?

    external fun command(command: String)

    /** Whether this can be the name of a contact. */
    external fun nameFits(name: String): Boolean

    /** The report of the running or the last call as JSON; null before the first one. */
    external fun report(version: String): String?

    /** Shows the own picture or the other one here. The old surface is free when this returns. */
    external fun show(own: Boolean, surface: Surface?)

    /** How far the screen is turned, in degrees. */
    external fun turn(degrees: Int)
}
