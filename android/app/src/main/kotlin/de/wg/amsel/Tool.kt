// SPDX-License-Identifier: GPL-3.0-or-later
package de.wg.amsel

import android.content.Context
import android.content.res.ColorStateList
import android.graphics.Paint
import android.util.AttributeSet
import android.util.TypedValue
import android.view.Gravity
import android.view.accessibility.AccessibilityNodeInfo
import android.widget.Button
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.TextView
import kotlin.math.ceil

/** A round button of the call with its name below, as on the guest page. */
class Tool(context: Context, attributes: AttributeSet?) : LinearLayout(context, attributes) {
    private val icon: ImageView
    private val name: TextView

    init {
        orientation = VERTICAL
        gravity = Gravity.CENTER_HORIZONTAL
        isClickable = true
        isFocusable = true
        inflate(context, R.layout.tool, this)
        icon = findViewById(R.id.tool_icon)
        name = findViewById(R.id.tool_name)
    }

    fun set(drawable: Int, text: Int, back: Int = R.color.tool, ink: Int = android.R.color.white) {
        icon.setImageResource(drawable)
        icon.backgroundTintList = ColorStateList.valueOf(context.getColor(back))
        icon.imageTintList = ColorStateList.valueOf(context.getColor(ink))
        name.setText(text)
        contentDescription = context.getText(text)
    }

    /** The width the longest word of the name needs with letters of this size in pixels. */
    fun room(size: Float): Int {
        val paint = Paint(name.paint).apply { textSize = size }
        val widest = name.text.split(' ').maxOf { paint.measureText(it) }
        return ceil(widest + 4 * resources.displayMetrics.density).toInt()
    }

    fun letters(size: Float) {
        if (name.textSize != size) name.setTextSize(TypedValue.COMPLEX_UNIT_PX, size)
    }

    /** Larger while what it does is shown. */
    fun marked(marked: Boolean) {
        val scale = if (marked) 1.15f else 1f
        icon.scaleX = scale
        icon.scaleY = scale
    }

    override fun onInitializeAccessibilityNodeInfo(info: AccessibilityNodeInfo) {
        super.onInitializeAccessibilityNodeInfo(info)
        info.className = Button::class.java.name
    }
}
