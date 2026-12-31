// SPDX-License-Identifier: GPL-3.0-or-later
package de.wg.amsel

import android.app.UiModeManager
import android.content.Context
import android.text.SpannableString
import android.text.Spanned
import android.text.style.AbsoluteSizeSpan
import android.text.style.ForegroundColorSpan

/** Light or dark. Android itself keeps it for the app, so the first picture of a start has it too. */
enum class Mode(val title: Int, val night: Int) {
    SYSTEM(R.string.mode_system, UiModeManager.MODE_NIGHT_AUTO),
    LIGHT(R.string.mode_light, UiModeManager.MODE_NIGHT_NO),
    DARK(R.string.mode_dark, UiModeManager.MODE_NIGHT_YES),
}

/** The words of a row with a second, quieter line. */
fun twoLines(context: Context, title: String, more: String) = SpannableString("$title\n$more").apply {
    val small = context.resources.getDimensionPixelSize(R.dimen.text_small)
    setSpan(AbsoluteSizeSpan(small), title.length + 1, length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
    setSpan(ForegroundColorSpan(context.getColor(R.color.soft)), title.length + 1, length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
}
