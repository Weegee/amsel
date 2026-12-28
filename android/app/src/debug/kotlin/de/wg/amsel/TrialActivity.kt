// SPDX-License-Identifier: GPL-3.0-or-later
package de.wg.amsel

import android.app.Activity
import android.content.Intent
import android.os.Bundle
import java.io.File

/**
 * Only in the debug build: the next calls send a test tone and a test picture, or that of the camera with the
 * extra "films", and every event is written to files/events. If there is a file files/link, its link is opened as from a messenger.
 */
class TrialActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val events = File(filesDir, "events").apply { writeText("") }
        Call.trial = Call.Trial(intent.getIntExtra("port", 0), intent.getBooleanExtra("films", false)) {
            events.appendText(it + "\n")
        }
        val next = Intent(this, MainActivity::class.java)
        val link = File(filesDir, "link")
        if (link.exists()) {
            next.setAction(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, link.readText())
            link.delete()
        }
        startActivity(next)
        finish()
    }
}
