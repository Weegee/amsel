// SPDX-License-Identifier: GPL-3.0-or-later
package de.wg.amsel

import android.content.Context
import android.media.AudioDeviceInfo
import android.media.AudioManager
import android.view.View
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.view.WindowInsets
import android.widget.CheckBox
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.RadioButton
import android.widget.RadioGroup
import android.widget.ScrollView
import android.widget.TextView
import java.text.NumberFormat

/** “More” of a talk, as on the guest page: one sheet with its pages. Before a call it holds the settings. */
class More(private val activity: MainActivity) {
    enum class Page(val title: Int) {
        MAIN(R.string.more), CODE(R.string.check_code), HELP(R.string.help), SETTINGS(R.string.settings), RELAYS(R.string.relays)
    }

    private val sheet: View = activity.findViewById(R.id.sheet)
    private val panel: ScrollView = activity.findViewById(R.id.panel)
    private val values: LinearLayout = activity.findViewById(R.id.values)
    private var page = Page.MAIN
    private var helpFrom = Page.MAIN
    private val address: EditText = activity.findViewById(R.id.page_address)
    private val relays = RelayPage(activity)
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
        on(R.id.help_open) { help(Page.MAIN) }
        on(R.id.settings_help) { help(Page.SETTINGS) }
        on(R.id.help_back) { back() }
        on(R.id.settings_open) { show(Page.SETTINGS) }
        on(R.id.page_save) { save(address.text.toString().trim().ifEmpty { Core.defaultPage() }) }
        on(R.id.relays_open) { show(Page.RELAYS) }
        on(R.id.page_default) { save(Core.defaultPage()) }
        address.setOnEditorActionListener { _, _, _ ->
            activity.findViewById<View>(R.id.page_save).performClick()
            true
        }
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
            shown(R.id.seen_by, false)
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
        // Coming back from the help, what was typed stays.
        if (wanted == Page.SETTINGS && (opening || page == Page.MAIN)) {
            address.setText(activity.guestPage)
            shown(R.id.page_said, false)
        }
        keyboardAway()
        if (wanted == Page.SETTINGS) activity.findViewById<TextView>(R.id.outside_text).text = relays.automatic()
        if (wanted == Page.RELAYS) relays.open()
        page = wanted
        sheet.visibility = View.VISIBLE
        if (opening) {
            values.visibility = View.GONE
            shown(R.id.seen_by, false)
            speakers()
        }
        activity.findViewById<TextView>(R.id.sheet_title).setText(page.title)
        shown(R.id.sheet_code, page == Page.MAIN || page == Page.CODE)
        shown(R.id.code_head, page == Page.MAIN)
        shown(R.id.sheet_main, page == Page.MAIN)
        shown(R.id.sheet_settings, page == Page.SETTINGS)
        shown(R.id.sheet_relays, page == Page.RELAYS)
        shown(R.id.sheet_help, page == Page.HELP)
        panel.scrollTo(0, 0)
        refresh()
        activity.overlays()
        Call.seen("more\t${page.name}")
    }

    private fun help(from: Page) {
        helpFrom = from
        show(Page.HELP)
    }

    /** One step back: from a page to the one before, from the first of them to what lies behind. */
    fun back() {
        when {
            page == Page.HELP -> show(helpFrom)
            page == Page.RELAYS -> show(Page.SETTINGS)
            // Outside a talk there is no “More” behind the settings.
            page == Page.SETTINGS && Call.stage == Call.Stage.TALKING -> show(Page.MAIN)
            else -> close()
        }
    }

    /** Keeps the address if a link can point there, and says which of the two happened. */
    private fun save(wanted: String) {
        val good = Core.checkPage(wanted)
        if (good) {
            activity.guestPage = wanted
            address.setText(wanted)
            keyboardAway()
        }
        activity.findViewById<TextView>(R.id.page_said).setText(if (good) R.string.page_saved else R.string.page_refused)
        shown(R.id.page_said, true)
        Call.seen(if (good) "page\tsaved" else "page\trefused")
    }

    fun keyboardAway() {
        address.clearFocus()
        relays.keyboardAway()
        activity.window.insetsController?.hide(WindowInsets.Type.ime())
    }

    fun close() {
        if (!open) return
        keyboardAway()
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
            "relay" -> activity.getString(R.string.path_relay)
            else -> activity.getString(R.string.path_internet)
        }
        val now = listOf(
            number(0, whole, "p", 1.0), number(1, whole, ""), number(2, whole, " kbit/s"),
            number(6, whole, " ms"), number(7, tenth, " %"), path,
        )
        told.forEachIndexed { i, view -> view.text = now[i] ?: activity.getString(R.string.unknown) }
        val seen = activity.findViewById<TextView>(R.id.seen_by)
        seen.text = when {
            // A guest takes the relay from the link.
            Call.seenBy.isEmpty() && stats.getOrNull(8) == "relay" -> activity.getString(R.string.seen_relay)
            Call.seenBy.isEmpty() -> ""
            Call.seenBy == "own" -> activity.getString(R.string.seen_own)
            Call.seenBy == "public" -> activity.getString(R.string.seen_public, Core.publicServer())
            Call.seenBy == "both" -> activity.getString(R.string.seen_both, Core.publicServer())
            else -> activity.getString(R.string.seen_guest)
        }
        shown(R.id.seen_by, seen.text.isNotEmpty())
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
