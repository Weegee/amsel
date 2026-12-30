// SPDX-License-Identifier: GPL-3.0-or-later
package de.wg.amsel

import android.content.Context
import android.os.Build
import org.json.JSONObject
import java.io.File
import java.time.Instant
import java.time.temporal.ChronoUnit

/**
 * The debug log of the app, see docs/debug-log.md. A line holds only what is named here: words and
 * numbers about a call. Never a link, check code, address or name, and nothing said or shown; the
 * cause of a failure may name an address, so only its one word is kept.
 */
object Journal {
    private const val SIZE = 1L shl 20
    private const val DAYS = 14L
    /** How `write` begins a line: the time comes first. */
    private const val AT = "{\"at\":\""
    private val WORD = Regex("[a-z-]{0,32}")
    private val PLAIN = Regex("[A-Za-z0-9 _+-]{0,40}|DTLS 1\\.[23]|[A-Z0-9_]{0,64}")
    private val STATS = listOf(
        "height_in", "fps_in", "kbit_in", "height_out", "fps_out", "kbit_out", "rtt_ms", "loss_in",
        "path", "opened", "refused", "dtls", "group", "cipher",
    )

    /** The older file first. */
    private fun files(context: Context) =
        File(context.filesDir, "log").let { listOf(File(it, "amsel.1.jsonl"), File(it, "amsel.jsonl")) }

    private fun now() = Instant.now().truncatedTo(ChronoUnit.SECONDS)

    /** Takes away what is older than two weeks, and notes which app runs on which Android. */
    fun start(context: Context) {
        val oldest = now().minus(DAYS, ChronoUnit.DAYS)
        // A copy made for “Share” is no older than the log itself.
        copies(context).filter { it.lastModified() < oldest.toEpochMilli() }.forEach { it.delete() }
        // Times of this one form sort as text in their order. No line is read as JSON: with a full log that
        // took longer than all the rest of the start. A line cut off or of another form goes as well.
        val since = oldest.toString()
        for (file in files(context).filter { it.exists() }) {
            val lines = file.readLines()
            val kept = lines.filter { it.startsWith(AT) && it.endsWith("}") && it.drop(AT.length).take(since.length) >= since }
            if (kept.size == lines.size) continue
            if (kept.isEmpty()) file.delete() else file.writeText(kept.joinToString("") { "$it\n" })
        }
        val version = context.packageManager.getPackageInfo(context.packageName, 0).versionName
        write(context, "start", listOf("version" to version, "api" to Build.VERSION.SDK_INT))
    }

    /** An event of the core, already split; one which is not named here is left out. */
    fun event(context: Context, said: List<String>) {
        fun value(at: Int): Any? = said.getOrNull(at)?.let {
            it.toLongOrNull() ?: it.toDoubleOrNull()?.takeIf(Double::isFinite) ?: it.toBooleanStrictOrNull()
                ?: it.takeIf(PLAIN::matches)
        }
        fun word(at: Int) = said.getOrNull(at)?.takeIf(WORD::matches)
        val fields: List<Pair<String, Any?>> = when (said[0]) {
            "link", "ready", "ringing", "accepted", "picture", "interrupted", "resumed", "camera-failed",
            "expired", "report", "report-sent", "report-unsent",
            -> emptyList()
            // The check code stays out.
            "connected" -> listOf("first" to value(2))
            "size" -> listOf("width" to value(1), "height" to value(2))
            "stats" -> STATS.mapIndexed { i, name -> name to value(i + 1) }
            "health" -> listOf("loss_out" to value(1), "limited" to value(2))
            "trouble" -> listOf("trouble" to said.getOrNull(1)?.takeIf { it in RULES }, "step" to word(2), "do" to word(3))
            "ended" -> listOf("reason" to word(1), "seconds" to said.getOrNull(2)?.toDoubleOrNull())
            "failed" -> listOf("reason" to word(1))
            else -> return
        }
        write(context, said[0], fields)
    }

    private fun write(context: Context, event: String, fields: List<Pair<String, Any?>>) {
        val (older, file) = files(context)
        val line = JSONObject().put("at", now().toString()).put("event", event)
        for ((name, value) in fields) if (value != null) line.put(name, value)
        runCatching {
            file.parentFile?.mkdirs()
            if (file.length() > SIZE) file.renameTo(older)
            file.appendText("$line\n")
        }
    }

    /** All of it, oldest first; empty if there is none. */
    fun all(context: Context) = files(context).filter { it.exists() }.joinToString("") { it.readText() }

    private fun copies(context: Context) = File(context.cacheDir, "share").listFiles().orEmpty()

    /** The log, and the copy of it which was made for “Share”. */
    fun delete(context: Context) {
        files(context).forEach { it.delete() }
        copies(context).filter { it.name == Shared.LOG }.forEach { it.delete() }
    }
}
