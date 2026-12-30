// SPDX-License-Identifier: GPL-3.0-or-later
package de.wg.amsel

import android.annotation.SuppressLint
import android.content.Context
import android.util.AttributeSet
import android.view.MotionEvent
import android.widget.ScrollView

/** The words of a call above its buttons. They scroll only where they do not fit; else a tap goes through to the picture. */
class Words(context: Context, attributes: AttributeSet) : ScrollView(context, attributes) {
    private val scrolls get() = getChildAt(0).height > height - paddingTop - paddingBottom

    // A scroll is no click.
    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(event: MotionEvent) = scrolls && super.onTouchEvent(event)

    override fun onLayout(changed: Boolean, left: Int, top: Int, right: Int, bottom: Int) {
        super.onLayout(changed, left, top, right, bottom)
        isFocusable = scrolls
    }
}
