// SPDX-License-Identifier: GPL-3.0-or-later
package de.wg.amsel

import android.content.Context
import java.text.NumberFormat
import java.time.LocalTime
import java.time.format.DateTimeFormatter

/** How something is, shown by a sign and a colour; the signs differ without colour, too. */
enum class Mood(val sign: String, val colour: Int, val overPicture: Int) {
    GOOD("●", R.color.good, 0xff7fe0a0.toInt()),
    WARN("▲", R.color.warn, 0xffffc266.toInt()),
    BAD("✖", R.color.bad, 0xffff9a92.toInt()),
}

/**
 * How the call is doing, as src/health.rs keeps it for the window: which troubles there are, what
 * was tried against them, and the last values. What is a trouble is decided in the core.
 */
class Health {
    /** A line of what happened; `open` while the result of an attempt is not known yet. */
    class Line(val rule: String, val clock: String, val words: Int, var end: Int, var mood: Mood, var open: Boolean)

    /** A value over the picture: its name, what it is now, and its course. */
    class Row(val name: Int, val value: String, val mood: Mood, val course: String)

    private class Found(val rule: Rule, var told: Boolean)

    private val found = mutableListOf<Found>()
    private var hidden: String? = null
    private val kept = mutableListOf<Line>()
    private val values = ArrayDeque<List<String>>()
    val lines: List<Line> get() = kept

    fun step(id: String, step: String, attempt: String) {
        val rule = RULES[id] ?: return
        val clock = LocalTime.now().format(CLOCK)
        fun write(words: Int, end: Int, mood: Mood, open: Boolean = false) {
            kept += Line(id, clock, words, end, mood, open)
            if (kept.size > LINES) kept.removeAt(0)
        }
        fun failed() = kept.filter { it.rule == id && it.open }.forEach {
            it.end = R.string.no_help
            it.mood = Mood.BAD
            it.open = false
        }
        when (step) {
            "found" -> {
                found += Found(rule, false)
                found.sortBy { it.rule.rank }
            }
            "try" -> {
                failed()
                write(attempted(attempt), R.string.trying, Mood.WARN, true)
            }
            "advise" -> {
                failed()
                found.filter { it.rule.id == id }.forEach { it.told = true }
                write(rule.technical, 0, Mood.BAD)
            }
            "over" -> {
                found.removeAll { it.rule.id == id }
                if (hidden == id) hidden = null
                val line = kept.lastOrNull { it.rule == id && it.open }
                if (line == null) return write(rule.title, R.string.over, Mood.GOOD)
                line.end = R.string.helps
                line.mood = Mood.GOOD
                line.open = false
            }
        }
    }

    /** The guest has sent its report, which is part of the one of this call now. */
    fun reported() {
        kept += Line("", LocalTime.now().format(CLOCK), R.string.guest_report_arrived, 0, Mood.GOOD, false)
    }

    /** The trouble which needs the person: one at a time. */
    val card get() = found.firstOrNull { it.told && it.rule.level == Level.CARD && it.rule.id != hidden }?.rule

    /** The weightiest trouble the person was told of which did not end the call. */
    val told get() = found.firstOrNull { it.told && it.rule.level != Level.STOP }?.rule

    /** What to say while waiting: any trouble told of, also why a guest was turned away. */
    val hint get() = found.firstOrNull { it.told }?.rule

    fun hideCard() {
        hidden = card?.id
    }

    /** The line over all else. A trouble the core still works on is named as well. */
    fun title(context: Context): Pair<Mood, String> {
        val rule = told ?: found.firstOrNull { it.rule.level != Level.STOP }?.rule
            ?: return Mood.GOOD to context.getString(R.string.all_well)
        val bad = told != null && rule.level == Level.CARD
        return if (bad) Mood.BAD to context.getString(rule.technical) else Mood.WARN to context.getString(rule.title)
    }

    /** Every part from the own camera to the keys: its name, how it is and a word for that. */
    fun parts(context: Context, camera: Boolean, microphone: Boolean): List<Triple<Int, Mood, String>> =
        PARTS.map { (name, rules) ->
            val mine = found.filter { it.rule.id in rules }
            val on = when (name) {
                R.string.camera -> camera
                R.string.part_sound -> microphone
                else -> true
            }
            val bad = mine.firstOrNull { it.told && it.rule.level != Level.HINT }
            val hint = mine.firstOrNull { it.told }
            val (mood, word) = when {
                bad != null -> Mood.BAD to context.getString(R.string.part_trouble)
                hint != null -> Mood.WARN to context.getString(hint.rule.title)
                mine.isNotEmpty() -> Mood.WARN to context.getString(R.string.part_repaired)
                !on -> Mood.WARN to context.getString(R.string.part_off)
                else -> Mood.GOOD to context.getString(R.string.part_fine)
            }
            Triple(name, mood, word)
        }

    /** The values of the event `stats`, see app.rs. They come every five seconds. */
    fun measured(stats: List<String>) {
        if (stats.size < 16) return
        values.addLast(stats)
        if (values.size > VALUES) values.removeFirst()
    }

    fun rows(context: Context): List<Row> {
        val now = values.lastOrNull() ?: return emptyList()
        val whole = NumberFormat.getIntegerInstance()
        val tenth = NumberFormat.getNumberInstance().apply { maximumFractionDigits = 1 }
        val unknown = context.getString(R.string.unknown)
        fun of(stats: List<String>, at: Int) = stats[at].toDoubleOrNull()?.takeIf { it >= 0 }
        fun said(at: Int, format: NumberFormat, unit: String) = of(now, at)?.let { format.format(it) + unit } ?: unknown
        fun judged(at: Int, warn: Double, bad: Double) = of(now, at).let {
            if (it == null || it <= warn) Mood.GOOD else if (it > bad) Mood.BAD else Mood.WARN
        }
        fun course(at: Int): String {
            val all = values.map { of(it, at) ?: 0.0 }
            val most = all.max()
            return all.joinToString("") { BARS[if (most > 0) (it / most * (BARS.size - 1)).toInt() else 0] }
        }
        fun picture(height: Int, fps: Int) = "${now[height]}p ${now[fps]}/s"
        val sending = if (now[15].toBoolean()) Mood.WARN else Mood.GOOD
        val seen = if (of(now, 1) == 0.0) Mood.WARN else Mood.GOOD
        return listOf(
            Row(R.string.row_sending, said(5, whole, " kbit/s"), sending, course(5)),
            Row(R.string.row_receiving, said(2, whole, " kbit/s"), Mood.GOOD, course(2)),
            Row(R.string.value_delay, said(6, whole, " ms"), judged(6, 200.0, 500.0), course(6)),
            Row(R.string.row_loss_out, said(14, tenth, " %"), judged(14, 2.0, 8.0), course(14)),
            Row(R.string.row_loss_in, said(7, tenth, " %"), judged(7, 2.0, 8.0), course(7)),
            Row(R.string.row_picture_out, picture(3, 4), sending, course(4)),
            Row(R.string.row_picture_in, picture(0, 1), seen, course(1)),
        )
    }

    /** What the core does by itself, for the names in core/troubles.json. */
    private fun attempted(name: String) = when (name) {
        "wait-for-guest" -> R.string.try_wait
        "keyframe" -> R.string.try_keyframe
        "ask-keyframe" -> R.string.try_ask_keyframe
        "reopen-camera" -> R.string.try_camera
        "restart-picture" -> R.string.try_picture
        else -> R.string.try_other
    }

    private companion object {
        const val LINES = 100

        /** A minute. */
        const val VALUES = 12
        val BARS = listOf("▁", "▂", "▃", "▄", "▅", "▆", "▇")
        val CLOCK: DateTimeFormatter = DateTimeFormatter.ofPattern("HH:mm:ss")
        val PARTS = listOf(
            R.string.camera to emptySet(),
            R.string.part_encoder to setOf("encoder-stuck", "device-busy", "network-narrow"),
            R.string.part_network to setOf("interrupted", "loss", "loss-out", "delay"),
            R.string.part_other to setOf("picture-stuck", "picture-small", "decoder-failed"),
            R.string.part_sound to setOf("microphone-silent"),
            R.string.part_keys to setOf("keys-refused"),
        )
    }
}
