// SPDX-License-Identifier: GPL-3.0-or-later
package de.wg.amsel

import android.content.Context
import android.util.AttributeSet
import android.view.View
import android.view.ViewGroup
import kotlin.math.max
import kotlin.math.min

/**
 * The round buttons of a call: beside each other, with room before hanging up on a wide screen. Where
 * their names do not fit in the size the system asks for, they take two rows of equal columns; only
 * if a word is wider than half of the screen, the letters get smaller.
 */
class Tools(context: Context, attributes: AttributeSet?) : ViewGroup(context, attributes) {
    private val gap = resources.getDimensionPixelSize(R.dimen.gap_16)
    private var rows = listOf<List<Tool>>()

    override fun onMeasure(width: Int, height: Int) {
        val room = MeasureSpec.getSize(width)
        val density = resources.displayMetrics.density
        val least = (56 * density).toInt()
        val usual = (80 * density).toInt()
        val tools = (0 until childCount).map { getChildAt(it) as Tool }.filter { it.visibility != View.GONE }
        var size = resources.getDimension(R.dimen.text_tool)
        fun needs() = tools.map { max(it.room(size), least) }
        var widths = needs()
        if (widths.sum() <= room) {
            rows = listOf(tools)
            val even = min(usual, room / max(tools.size, 1))
            val wider = widths.map { max(it, even) }
            widths = if (wider.sum() <= room) wider else widths.map { it + (room - widths.sum()) / tools.size }
        } else {
            rows = tools.chunked((tools.size + 1) / 2)
            val column = room / rows[0].size
            while (needs().max() > column && size > 8 * density) size -= density
            widths = tools.map { min(column, max(needs().max(), usual)) }
        }
        val free = MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED)
        for ((tool, wide) in tools.zip(widths)) {
            tool.letters(size)
            tool.measure(MeasureSpec.makeMeasureSpec(wide, MeasureSpec.EXACTLY), free)
        }
        val high = rows.sumOf { row -> row.maxOfOrNull { it.measuredHeight } ?: 0 } + (rows.size - 1) * gap / 2
        setMeasuredDimension(room, high)
    }

    override fun onLayout(changed: Boolean, left: Int, top: Int, right: Int, bottom: Int) {
        var y = 0
        for (row in rows) {
            val used = row.sumOf { it.measuredWidth }
            val apart = if (rows.size == 1 && row.size > 1) min(gap, max(0, right - left - used)) else 0
            var x = (right - left - used - apart) / 2
            for (tool in row) {
                if (tool.id == R.id.hang_up) x += apart
                tool.layout(x, y, x + tool.measuredWidth, y + tool.measuredHeight)
                x += tool.measuredWidth
            }
            y += (row.maxOfOrNull { it.measuredHeight } ?: 0) + gap / 2
        }
    }
}
