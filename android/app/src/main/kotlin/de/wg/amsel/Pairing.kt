// SPDX-License-Identifier: GPL-3.0-or-later
package de.wg.amsel

/** What the core asks of the app while a phone becomes a contact, see android/native/src/contacts.rs. */
interface Pairing {
    /** The link to show as a code and to send. */
    fun link(url: String)

    /** Puts the keys away, with the port which the link of this contact names. */
    fun hold(keys: String, port: Int): Boolean

    /** The phone has stored the contact, so it counts now. */
    fun keep(): Boolean
}
