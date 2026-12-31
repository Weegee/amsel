// SPDX-License-Identifier: GPL-3.0-or-later
package de.wg.amsel

import android.app.AlertDialog
import android.content.Context
import android.graphics.Typeface
import android.media.AudioDeviceInfo
import android.media.AudioManager
import android.text.SpannableString
import android.text.SpannableStringBuilder
import android.text.Spanned
import android.text.style.ForegroundColorSpan
import android.text.style.StyleSpan
import android.view.View
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.view.ViewStub
import android.view.WindowInsets
import android.widget.CompoundButton
import android.widget.Button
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
        MAIN(R.string.more), CODE(R.string.check_code), HELP(R.string.help), SETTINGS(R.string.settings),
        RELAYS(R.string.relays), HEALTH(R.string.health), CONTACTS(R.string.contacts)
    }

    private val sheet: View = activity.findViewById(R.id.sheet)
    private val panel: ScrollView = activity.findViewById(R.id.panel)
    private val values: LinearLayout = activity.findViewById(R.id.values)
    private var page = Page.MAIN
    private var helpFrom = Page.MAIN
    private var healthFrom = Page.MAIN
    private val address: EditText = activity.findViewById(R.id.page_address)
    /** The page of the own relays, built when it is opened for the first time. */
    private var relays: RelayPage? = null
    private val names = listOf(
        R.string.value_size, R.string.value_rate, R.string.value_kbit,
        R.string.value_delay, R.string.value_loss, R.string.value_path,
    )

    /** The right column of the values, in the order of the names. */
    private val told: List<TextView>

    val open get() = sheet.visibility == View.VISIBLE

    val contacts = Contacts(activity)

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
                setTypeface(typeface, Typeface.BOLD)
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
        on(R.id.health_open) { health(Page.MAIN) }
        on(R.id.settings_health) { health(Page.SETTINGS) }
        on(R.id.health_back) { back() }
        on(R.id.report_send) { sendReport() }
        on(R.id.report_share) { shareReport() }
        on(R.id.log_share) {
            val log = Journal.all(activity)
            if (log.isEmpty()) said(R.string.log_empty) else Shared.send(activity, Shared.LOG, log)
        }
        on(R.id.log_delete) { askToDelete() }
        activity.findViewById<CompoundButton>(R.id.keep_reports).run {
            isChecked = Records.exchange(activity)
            setOnCheckedChangeListener { _, on -> Records.setExchange(activity, on) }
        }
        on(R.id.records_share) {
            val records = Records.all(activity)
            if (records.isEmpty()) said(R.string.records_empty) else Shared.send(activity, Shared.RECORDS, records)
        }
        on(R.id.records_delete) { askToDeleteRecords() }
        on(R.id.trouble_hide) { Call.hideCard() }
        on(R.id.trouble_remedy) {
            Call.switchCamera()
            Call.switchCamera()
        }
        box(R.id.advanced, activity::advanced) { activity.advanced = it }
        val fonts = activity.findViewById<RadioGroup>(R.id.fonts)
        fonts.check(activity.font.button)
        fonts.setOnCheckedChangeListener { _, chosen -> activity.font = Font.entries.first { it.button == chosen } }
        on(R.id.font_licences) { showLicences() }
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
        box(R.id.updates_on, activity::updating) { activity.updating = it }
        on(R.id.updates_now) {
            if (Updates.step < Updates.Step.AVAILABLE) {
                Updates.check(activity, asked = true)
            } else {
                // The notice on the start page shows how it goes on.
                close()
                Updates.install(activity)
            }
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
        if (wanted == Page.SETTINGS) activity.findViewById<TextView>(R.id.outside_text).text = outside()
        if (wanted == Page.RELAYS) {
            val own = relays ?: run {
                activity.findViewById<ViewStub>(R.id.relays_stub).inflate()
                RelayPage(activity).also { relays = it }
            }
            own.open()
        }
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
        if (relays != null) shown(R.id.sheet_relays, page == Page.RELAYS)
        shown(R.id.sheet_help, page == Page.HELP)
        shown(R.id.sheet_health, page == Page.HEALTH)
        shown(R.id.sheet_contacts, page == Page.CONTACTS)
        if (page == Page.CONTACTS) contacts.draw()
        panel.scrollTo(0, 0)
        refresh()
        activity.overlays()
        Call.seen("more\t${page.name}")
    }

    private fun help(from: Page) {
        helpFrom = from
        show(Page.HELP)
    }

    private fun health(from: Page) {
        healthFrom = from
        shown(R.id.health_said, false)
        show(Page.HEALTH)
    }

    private fun said(words: Int) {
        activity.findViewById<TextView>(R.id.health_said).setText(words)
        shown(R.id.health_said, true)
    }

    private fun reportText(version: String) = Core.report(version) ?: run {
        said(R.string.report_none)
        null
    }

    private fun sendReport() {
        val version = activity.packageManager.getPackageInfo(activity.packageName, 0).versionName.orEmpty()
        val report = reportText(version) ?: return
        Call.sendReport(report)
    }

    private fun shareReport() {
        val version = activity.packageManager.getPackageInfo(activity.packageName, 0).versionName.orEmpty()
        val report = reportText(version) ?: return
        Shared.send(activity, Shared.REPORT, report)
    }

    /** The licence of each font the app brings, as its authors wrote it. */
    private fun showLicences() {
        val words = listOf(R.raw.licence_atkinson, R.raw.licence_opendyslexic).joinToString("\n\n") { id ->
            activity.resources.openRawResource(id).bufferedReader().use { it.readText() }
        }
        AlertDialog.Builder(activity).setMessage(words).setPositiveButton(android.R.string.ok, null).show()
    }

    private fun askToDelete() {
        AlertDialog.Builder(activity)
            .setMessage(R.string.delete_log_question)
            .setNegativeButton(R.string.cancel, null)
            .setPositiveButton(R.string.delete) { _, _ ->
                Journal.delete(activity)
                said(R.string.log_deleted)
                Call.seen("log\tdeleted")
            }
            .show()
    }

    private fun askToDeleteRecords() {
        AlertDialog.Builder(activity)
            .setMessage(R.string.delete_records_question)
            .setNegativeButton(R.string.cancel, null)
            .setPositiveButton(R.string.delete) { _, _ ->
                Records.delete(activity)
                said(R.string.records_deleted)
                Call.seen("records\tdeleted")
            }
            .show()
    }

    /** How the call is doing, or did: what is wrong, every part, and what happened. */
    private fun drawHealth() {
        val health = Call.health
        fun words(id: Int, words: CharSequence) = activity.findViewById<TextView>(id).run {
            text = words
            visibility = if (words.isEmpty()) View.GONE else View.VISIBLE
        }
        fun marked(mood: Mood, words: String) = SpannableString("${mood.sign} $words").apply {
            setSpan(ForegroundColorSpan(activity.getColor(mood.colour)), 0, 1, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
        }
        val running = Call.stage.running
        val (mood, title) = health.title(activity)
        words(R.id.health_title, if (running) marked(mood, title) else activity.getText(R.string.no_call))
        words(R.id.health_text, health.told?.takeIf { running }?.let { activity.getText(it.text) } ?: "")
        val parts = SpannableStringBuilder()
        if (running) {
            for ((name, state, word) in health.parts(activity, Call.camera, Call.microphone)) {
                if (parts.isNotEmpty()) parts.append('\n')
                parts.append(marked(state, "${activity.getString(name)}: $word"))
            }
        }
        words(R.id.health_parts, parts)
        val lines = SpannableStringBuilder()
        for (line in health.lines.asReversed()) {
            lines.append('\n')
            val end = if (line.end != 0) " · ${activity.getString(line.end)}" else ""
            lines.append(marked(line.mood, "${line.clock} ${activity.getString(line.words)}$end"))
        }
        if (lines.isEmpty()) lines.append('\n').append(activity.getText(R.string.nothing_yet))
        val history = SpannableStringBuilder(activity.getText(R.string.history))
        history.setSpan(StyleSpan(Typeface.BOLD), 0, history.length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
        words(R.id.health_lines, history.append(lines))

        // A guest in a living call may send the report to the other side, as on the guest page.
        val canSend = Call.guest && Call.linked && Call.stage == Call.Stage.TALKING
        shown(R.id.report_send, canSend)
        activity.findViewById<Button>(R.id.report_send).isEnabled = Call.reportState != Call.ReportState.SENDING
        val share = activity.findViewById<Button>(R.id.report_share)
        if (canSend) {
            share.setBackgroundResource(R.drawable.pill_soft)
            share.setTextColor(activity.getColor(R.color.ink))
        } else {
            share.setBackgroundResource(R.drawable.pill_main)
            share.setTextColor(activity.getColor(R.color.icon_ink))
        }
        val reportWords = when (Call.reportState) {
            Call.ReportState.SENDING -> R.string.report_sending
            Call.ReportState.SENT -> R.string.report_sent
            Call.ReportState.UNSENT -> R.string.report_unsent
            else -> 0
        }
        words(R.id.report_said, if (reportWords != 0) activity.getText(reportWords) else "")
        Call.seen("report\t" + when (Call.reportState) {
            Call.ReportState.SENDING -> "sending"
            Call.ReportState.SENT -> "sent"
            Call.ReportState.UNSENT -> "unsent"
            else -> "none"
        })
    }

    /** What calls from outside do without the person. */
    private fun outside() =
        if (Relays(activity.applicationContext).only) activity.getString(R.string.outside_only)
        else activity.getString(R.string.outside_text, Core.publicServer())

    /** One step back: from a page to the one before, from the first of them to what lies behind. */
    fun back() {
        when {
            page == Page.CONTACTS && contacts.back() -> {}
            page == Page.HELP -> show(helpFrom)
            page == Page.RELAYS -> show(Page.SETTINGS)
            page == Page.HEALTH -> show(healthFrom)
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
        relays?.keyboardAway()
        activity.window.insetsController?.hide(WindowInsets.Type.ime())
    }

    fun close() {
        if (!open) return
        contacts.leave()
        keyboardAway()
        sheet.visibility = View.GONE
        activity.overlays()
        Call.seen("more\tclosed")
    }

    private fun shown(id: Int, shown: Boolean) {
        activity.findViewById<View>(id).visibility = if (shown) View.VISIBLE else View.GONE
    }

    private fun drawUpdates() {
        // Never during a call.
        shown(R.id.updates, !Call.stage.running)
        val own = activity.packageManager.getPackageInfo(activity.packageName, 0).versionName
        val newer = Updates.step >= Updates.Step.AVAILABLE
        val words = when {
            newer -> activity.getString(R.string.update_available, Updates.version)
            Updates.step == Updates.Step.CHECKING -> activity.getString(R.string.update_checking)
            Updates.step == Updates.Step.CURRENT -> activity.getString(R.string.update_current, own)
            Updates.step == Updates.Step.UNREACHABLE -> activity.getString(Updates.problem)
            else -> activity.getString(R.string.version_is, own)
        }
        val said = activity.findViewById<TextView>(R.id.updates_said)
        if (said.text.toString() != words) said.text = words
        activity.findViewById<TextView>(R.id.updates_now)
            .setText(if (newer) R.string.update_now else R.string.check_now)
    }

    /** What changes while the sheet is open. */
    fun refresh() {
        if (!open) return
        if (page == Page.HEALTH) drawHealth()
        drawUpdates()
        activity.findViewById<TextView>(R.id.report_note).setText(R.string.report_note)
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
            Call.seenBy == "public" -> activity.getString(R.string.seen_public, Call.seenNames)
            Call.seenBy == "both" -> activity.getString(R.string.seen_both, Call.seenNames)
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
