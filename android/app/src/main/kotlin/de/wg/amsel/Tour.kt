// SPDX-License-Identifier: GPL-3.0-or-later
package de.wg.amsel

import android.view.View
import android.widget.TextView
import kotlin.math.min

/** The introduction of the first call, in three steps as on the guest page. */
class Tour(private val activity: MainActivity) {
    private val tour: View = activity.findViewById(R.id.tour)
    private val steps = listOf(
        R.string.tour_1_title to R.string.tour_1,
        R.string.tour_2_title to R.string.tour_2,
        R.string.tour_3_title to R.string.tour_3,
    )
    private val card: View = activity.findViewById(R.id.tour_card)
    private var step = 0

    val open get() = tour.visibility == View.VISIBLE

    init {
        tour.addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> tour.post(::fit) }
        activity.findViewById<View>(R.id.tour_next).setOnClickListener {
            if (step < steps.lastIndex) show(step + 1) else close()
        }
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

    fun open() {
        tour.visibility = View.VISIBLE
        show(0)
        activity.overlays()
    }

    private fun show(wanted: Int) {
        step = wanted
        val (title, words) = steps[step]
        activity.findViewById<TextView>(R.id.tour_title).setText(title)
        activity.findViewById<TextView>(R.id.tour_text).setText(words)
        activity.findViewById<TextView>(R.id.tour_step).text = activity.getString(R.string.step, step + 1, steps.size)
        activity.findViewById<TextView>(R.id.tour_next).setText(
            if (step < steps.lastIndex) R.string.next else R.string.tour_done
        )
        Call.seen("tour\t${step + 1}")
    }

    fun back() {
        if (step > 0) show(step - 1) else close()
    }

    /** The person has seen it: it does not come again by itself. */
    fun close() {
        if (!open) return
        activity.introduced = true
        dismiss()
    }

    /** Takes it away, because the call it belongs to is over. */
    fun dismiss() {
        if (!open) return
        tour.visibility = View.GONE
        activity.overlays()
        Call.seen("tour\tclosed")
    }
}
