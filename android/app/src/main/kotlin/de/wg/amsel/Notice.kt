// SPDX-License-Identifier: GPL-3.0-or-later
package de.wg.amsel

import android.content.Context
import android.util.AttributeSet
import android.widget.ScrollView

/**
 * A bar below the page which takes at most half of the height they share and scrolls beyond that,
 * so that large text or an open keyboard push nothing out of reach.
 */
class Notice(context: Context, attributes: AttributeSet?) : ScrollView(context, attributes) {
    override fun onMeasure(width: Int, height: Int) = super.onMeasure(
        width, MeasureSpec.makeMeasureSpec(MeasureSpec.getSize(height) / 2, MeasureSpec.AT_MOST))
}
