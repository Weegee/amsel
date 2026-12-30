// SPDX-License-Identifier: GPL-3.0-or-later
package de.wg.amsel

import android.Manifest.permission.ACCESS_LOCAL_NETWORK
import android.Manifest.permission.CAMERA
import android.Manifest.permission.POST_NOTIFICATIONS
import android.Manifest.permission.RECORD_AUDIO
import android.annotation.SuppressLint
import android.os.Build
import android.view.View
import android.widget.TextView
import kotlin.math.min

/** Which question of Android an answer belongs to. */
const val ASKED_FOR_CALL = 0
const val ASKED_IN_TOUR = 1

/** What Amsel asks Android for, and the words which say what for. */
@SuppressLint("InlinedApi") // HOME is left out below API 37, see here().
enum class Ask(val title: Int, val words: Int, vararg val permissions: String) {
    CALL(R.string.ask_camera_title, R.string.ask_camera, CAMERA, RECORD_AUDIO),
    NOTICE(R.string.ask_notice_title, R.string.ask_notice, POST_NOTIFICATIONS),

    // From Android 17 on, without it a call in the same Wi-Fi finds no way.
    HOME(R.string.ask_home_title, R.string.ask_home, ACCESS_LOCAL_NETWORK);

    companion object {
        fun here() = entries.filter { it != HOME || Build.VERSION.SDK_INT >= 37 }
    }
}

/**
 * The introduction at the first start, five steps at most: what Amsel may do, each step followed by
 * the question of Android, then two steps about a call.
 */
class Tour(private val activity: MainActivity) {
    private class Step(val title: Int, val words: Int, val ask: Ask? = null)

    private val tour: View = activity.findViewById(R.id.tour)
    private val about = listOf(
        Step(R.string.tour_2_title, R.string.tour_2),
        Step(R.string.tour_3_title, R.string.tour_3),
    )
    private var steps = about
    private val card: View = activity.findViewById(R.id.tour_card)
    private var step = 0

    val open get() = tour.visibility == View.VISIBLE

    init {
        tour.addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> tour.post(::fit) }
        activity.findViewById<View>(R.id.tour_next).setOnClickListener {
            val missing = steps[step].ask?.let(activity::lacking).orEmpty()
            if (missing.isEmpty()) forward()
            else activity.request(missing.toTypedArray(), ASKED_IN_TOUR)
        }
        activity.findViewById<View>(R.id.tour_skip).setOnClickListener { close() }
    }

    /** As wide as on the guest page, and narrower where the screen is. */
    private fun fit() {
        val density = activity.resources.displayMetrics.density
        val room = tour.width - tour.paddingLeft - tour.paddingRight - (30 * density).toInt()
        val width = min((330 * density).toInt(), room)
        if (width <= 0 || card.layoutParams.width == width) return
        card.layoutParams.width = width
        card.requestLayout()
    }

    /**
     * Whether it has to come by itself: at the first start, and once after an update if Android has
     * not been asked for something yet.
     */
    fun due(): Boolean {
        if (!activity.introduced) return true
        if (activity.explained) return false
        if (Ask.here().any { activity.lacking(it).isNotEmpty() }) return true
        activity.explained = true
        return false
    }

    /**
     * The step about contacts, on their page at the first visit. The introduction at the start stays
     * at five steps.
     */
    fun contacts() {
        if (open || activity.metContacts) return
        activity.metContacts = true
        steps = listOf(Step(R.string.tour_contacts_title, R.string.tour_contacts))
        tour.visibility = View.VISIBLE
        show(0)
        activity.overlays()
    }

    /** With `again` the person wants to see it once more, all of it. */
    fun open(again: Boolean = false) {
        if (open) return
        val asks = Ask.here().filter { again || activity.lacking(it).isNotEmpty() }
            .map { Step(it.title, it.words, it) }
        steps = asks + if (again || !activity.introduced) about else emptyList()
        tour.visibility = View.VISIBLE
        show(0)
        activity.overlays()
    }

    private fun show(wanted: Int) {
        step = wanted
        activity.findViewById<View>(R.id.tour_scroll).scrollTo(0, 0)
        val now = steps[step]
        val last = step == steps.lastIndex
        activity.findViewById<View>(R.id.tour_brand).visibility = if (step == 0) View.VISIBLE else View.GONE
        activity.findViewById<TextView>(R.id.tour_title).setText(now.title)
        activity.findViewById<TextView>(R.id.tour_text).setText(now.words)
        activity.findViewById<TextView>(R.id.tour_step).text =
            if (steps.size == 1) "" else activity.getString(R.string.step, step + 1, steps.size)
        activity.findViewById<TextView>(R.id.tour_next).setText(if (last) R.string.tour_done else R.string.next)
        activity.findViewById<View>(R.id.tour_skip).visibility = if (last) View.INVISIBLE else View.VISIBLE
        Call.seen("tour\t${step + 1}")
    }

    private fun forward() {
        if (step < steps.lastIndex) show(step + 1) else close()
    }

    /** Android's question is answered, either way. */
    fun answered() {
        if (open) forward()
    }

    fun back() {
        if (step > 0) show(step - 1) else close()
    }

    /** The person has seen or skipped it: it does not come again by itself. */
    fun close() {
        if (!open) return
        activity.introduced = true
        activity.explained = true
        dismiss()
        activity.introductionDone()
    }

    /** Takes it away, because the call it belongs to is over. */
    fun dismiss() {
        if (!open) return
        tour.visibility = View.GONE
        activity.overlays()
        Call.seen("tour\tclosed")
    }
}
