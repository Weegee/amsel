// SPDX-License-Identifier: GPL-3.0-or-later
package de.wg.amsel

/** The font of every text the app draws itself; `style` lays it over the theme, which has Atkinson. */
enum class Font(val button: Int, val style: Int) {
    ATKINSON(R.id.font_atkinson, 0),
    SYSTEM(R.id.font_system, R.style.Font_System),
    OPENDYSLEXIC(R.id.font_opendyslexic, R.style.Font_OpenDyslexic),
}
