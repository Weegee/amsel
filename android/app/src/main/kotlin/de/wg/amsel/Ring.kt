// SPDX-License-Identifier: GPL-3.0-or-later
package de.wg.amsel

import android.content.Context
import android.util.Base64
import java.net.URL
import javax.net.ssl.HttpsURLConnection

/** The notification which makes the phone of a contact ring. */
object Ring {
    private const val PATIENCE = 10_000

    /**
     * Sends the link of a call and gives the sentence which says what became of it. On its own
     * thread. The core names the address, which is one of the three push services it knows.
     */
    fun send(context: Context, name: String, link: String): Int {
        val keys = Book.load(context)?.all?.get(name) ?: return R.string.ring_keys
        val body = context.getString(R.string.ring_body)
        val lines = Core.ringContact(name, keys, link, body)?.split('\n') ?: return R.string.ring_keys
        // The new state has to be kept before the message leaves.
        // Not for a contact who was removed meanwhile: that would bring them back.
        val stored = Book.change(context) {
            if (name in it.all) Book.Contacts(it.port, it.me, it.all + (name to lines[0])) else it
        }
        if (!stored) return R.string.ring_keys
        return runCatching {
            val connection = URL(lines[1]).openConnection() as HttpsURLConnection
            try {
                connection.connectTimeout = PATIENCE
                connection.readTimeout = PATIENCE
                connection.instanceFollowRedirects = false
                connection.requestMethod = "POST"
                connection.doOutput = true
                for (header in lines.subList(2, lines.size - 1)) {
                    connection.setRequestProperty(header.substringBefore('\t'), header.substringAfter('\t'))
                }
                connection.outputStream.use { it.write(Base64.decode(lines.last(), Base64.DEFAULT)) }
                when (connection.responseCode) {
                    in 200..202 -> R.string.ring_sent
                    404, 410 -> R.string.ring_gone
                    429 -> R.string.ring_silent
                    in 400..499 -> R.string.ring_refused
                    else -> R.string.ring_silent
                }
            } finally {
                connection.disconnect()
            }
        }.getOrDefault(R.string.ring_silent)
    }
}
