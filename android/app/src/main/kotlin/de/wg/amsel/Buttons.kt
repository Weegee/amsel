// SPDX-License-Identifier: GPL-3.0-or-later
package de.wg.amsel

import android.content.Context
import android.util.AttributeSet
import android.view.Gravity
import android.widget.Button
import android.widget.LinearLayout

/**
 * Words and buttons side by side, or one below the other where their words need the room. A row of
 * buttons alone then has each in the full width.
 */
class Buttons(context: Context, attributes: AttributeSet?) : LinearLayout(context, attributes) {
    /** The start margins of the layout, which count side by side only. */
    private var starts = emptyList<Int>()

    override fun onFinishInflate() {
        super.onFinishInflate()
        starts = (0 until childCount).map { (getChildAt(it).layoutParams as MarginLayoutParams).marginStart }
    }

    override fun onMeasure(width: Int, height: Int) {
        val free = MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED)
        var needed = paddingLeft + paddingRight
        var alone = true
        for (at in 0 until childCount) {
            val child = getChildAt(at)
            child.measure(free, free)
            needed += child.measuredWidth + starts[at] + (child.layoutParams as MarginLayoutParams).marginEnd
            alone = alone && child is Button
        }
        val beside = needed <= MeasureSpec.getSize(width)
        if (alone) {
            for (at in 0 until childCount) {
                val params = getChildAt(at).layoutParams as MarginLayoutParams
                params.width = if (beside) LayoutParams.WRAP_CONTENT else LayoutParams.MATCH_PARENT
                params.marginStart = if (beside) starts[at] else 0
            }
        }
        orientation = if (beside) HORIZONTAL else VERTICAL
        // Centred, LinearLayout adds the upper margin of buttons once more and cuts them off below.
        gravity = if (!beside) Gravity.END else if (alone) Gravity.TOP else Gravity.CENTER_VERTICAL
        super.onMeasure(width, height)
    }
}
