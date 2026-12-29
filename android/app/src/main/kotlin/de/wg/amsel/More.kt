// SPDX-License-Identifier: GPL-3.0-or-later
package de.wg.amsel

import android.content.Context
import android.media.AudioDeviceInfo
import android.media.AudioManager
import android.view.View
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.widget.CheckBox
import android.widget.LinearLayout
import android.widget.RadioButton
import android.widget.RadioGroup
import android.widget.ScrollView
import android.widget.TextView
import java.text.NumberFormat

/** “More” of a talk, as on the guest page: one sheet with three pages. */
class More(private val activity: MainActivity) {
    enum class Page(val title: Int) { MAIN(R.string.more), CODE(R.string.check_code), HELP(R.string.help) }

    private val sheet: View = activity.findViewById(R.id.sheet)
    private val panel: ScrollView = activity.findViewById(R.id.panel)
    private val values: LinearLayout = activity.findViewById(R.id.values)
    private var page = Page.MAIN
    private val names = listOf(
        R.string.value_size, R.string.value_rate, R.string.value_kbit,
        R.string.value_delay, R.string.value_loss, R.string.value_path,
    )

    /** The right column of the values, in the order of the names. */
    private val told: List<TextView>

    val open get() = sheet.visibility == View.VISIBLE

    init {
        told = names.map { name ->
            val row = LinearLayout(activity)
            row.addView(line(name), LinearLayout.LayoutParams(0, WRAP_CONTENT, 1f))
            val value = line(R.string.unknown)
            row.addView(value)
            values.addView(row, MATCH_PARENT, WRAP_CONTENT)
            value
        }
        val help = activity.findViewById<LinearLayout>(R.id.help_list)
        val titles = activity.resources.getStringArray(R.array.help_titles)
        activity.resources.getStringArray(R.array.help_texts).forEachIndexed { i, words ->
            help.addView(text(titles[i], 17f).apply {
                typeface = android.graphics.Typeface.DEFAULT_BOLD
                isAccessibilityHeading = true
                setPadding(0, dp(16), 0, dp(4))
            })
            help.addView(text(words, 16f))
        }
        on(R.id.sheet) { close() }
        on(R.id.sheet_close) { close() }
        on(R.id.help_open) { show(Page.HELP) }
        on(R.id.help_back) { show(Page.MAIN) }
        on(R.id.switch_camera) { Call.flip() }
        on(R.id.checked) {
            Call.checked = true
            close()
        }
        on(R.id.tour_again) {
            close()
            activity.tour.open(again = true)
        }
        on(R.id.values_open) {
            values.visibility = if (values.visibility == View.VISIBLE) View.GONE else View.VISIBLE
            refresh()
            panel.post { panel.fullScroll(View.FOCUS_DOWN) }
        }
        box(R.id.always, activity::always) { activity.always = it }
        box(R.id.peek_on, activity::hinting) { activity.hinting = it }
    }

    private fun box(id: Int, now: () -> Boolean, set: (Boolean) -> Unit) {
        val box = activity.findViewById<CheckBox>(id)
        box.isChecked = now()
        box.setOnCheckedChangeListener { _, checked -> set(checked) }
    }

    private fun on(id: Int, action: () -> Unit) = activity.findViewById<View>(id).setOnClickListener { action() }

    private fun dp(value: Int) = (value * activity.resources.displayMetrics.density).toInt()

    private fun text(words: CharSequence, size: Float) = TextView(activity).apply {
        text = words
        textSize = size
        setTextColor(activity.getColor(R.color.ink))
    }

    private fun line(words: Int) = text(activity.getString(words), 16f)

    fun show(wanted: Page) {
        val opening = !open
        page = wanted
        sheet.visibility = View.VISIBLE
        if (opening) {
            values.visibility = View.GONE
            speakers()
        }
        activity.findViewById<TextView>(R.id.sheet_title).setText(page.title)
        shown(R.id.sheet_code, page != Page.HELP)
        shown(R.id.code_head, page == Page.MAIN)
        shown(R.id.sheet_main, page == Page.MAIN)
        shown(R.id.sheet_help, page == Page.HELP)
        panel.scrollTo(0, 0)
        refresh()
        activity.overlays()
        Call.seen("more\t${page.name}")
    }

    /** One step back: from a page to the sheet, from the sheet to the call. */
    fun back() {
        if (page == Page.HELP) show(Page.MAIN) else close()
    }

    fun close() {
        if (!open) return
        sheet.visibility = View.GONE
        activity.overlays()
        Call.seen("more\tclosed")
    }

    private fun shown(id: Int, shown: Boolean) {
        activity.findViewById<View>(id).visibility = if (shown) View.VISIBLE else View.GONE
    }

    /** What changes while the sheet is open. */
    fun refresh() {
        if (!open) return
        activity.findViewById<TextView>(R.id.digits).text = Call.code
        shown(R.id.switch_camera, Call.cameras.size > 1)
        if (values.visibility != View.VISIBLE) return
        val stats = Call.stats
        val whole = NumberFormat.getIntegerInstance()
        val tenth = NumberFormat.getNumberInstance().apply { maximumFractionDigits = 1 }
        fun number(at: Int, format: NumberFormat, unit: String, from: Double = 0.0) =
            stats.getOrNull(at)?.toDoubleOrNull()?.takeIf { it >= from }?.let { format.format(it) + unit }
        val path = when (stats.getOrNull(8).orEmpty()) {
            "" -> null
            "local" -> activity.getString(R.string.path_local)
            else -> activity.getString(R.string.path_internet)
        }
        val now = listOf(
            number(0, whole, "p", 1.0), number(1, whole, ""), number(2, whole, " kbit/s"),
            number(6, whole, " ms"), number(7, tenth, " %"), path,
        )
        told.forEachIndexed { i, view -> view.text = now[i] ?: activity.getString(R.string.unknown) }
        Call.seen("values\t" + told.joinToString("\t") { it.text })
    }

    /** Only where there is something to choose. */
    private fun speakers() {
        val audio = activity.getSystemService(Context.AUDIO_SERVICE) as AudioManager
        val devices = audio.availableCommunicationDevices
        val current = audio.communicationDevice?.id
        shown(R.id.speaker_row, devices.size > 1)
        Call.seen("speakers\t${devices.size}")
        val group = activity.findViewById<RadioGroup>(R.id.speakers)
        group.removeAllViews()
        for (device in devices) {
            val button = RadioButton(activity)
            button.id = View.generateViewId()
            button.text = name(device)
            button.textSize = 17f
            button.minHeight = dp(48)
            button.setTextColor(activity.getColor(R.color.ink))
            group.addView(button, MATCH_PARENT, WRAP_CONTENT)
            if (device.id == current) group.check(button.id)
            button.setOnClickListener {
                val done = audio.setCommunicationDevice(device)
                Call.seen("speaker\t${device.type}\t$done")
            }
        }
    }

    private fun name(device: AudioDeviceInfo): String = when (device.type) {
        AudioDeviceInfo.TYPE_BUILTIN_SPEAKER -> activity.getString(R.string.speaker_phone)
        AudioDeviceInfo.TYPE_BUILTIN_EARPIECE -> activity.getString(R.string.speaker_ear)
        AudioDeviceInfo.TYPE_WIRED_HEADSET, AudioDeviceInfo.TYPE_WIRED_HEADPHONES,
        AudioDeviceInfo.TYPE_USB_HEADSET,
        -> activity.getString(R.string.speaker_headset)
        AudioDeviceInfo.TYPE_BLUETOOTH_SCO, AudioDeviceInfo.TYPE_BLE_HEADSET, AudioDeviceInfo.TYPE_BLE_SPEAKER,
        -> activity.getString(R.string.speaker_bluetooth, device.productName)
        else -> activity.getString(R.string.speaker_other, device.productName)
    }
}
