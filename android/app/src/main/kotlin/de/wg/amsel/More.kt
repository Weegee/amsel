// SPDX-License-Identifier: GPL-3.0-or-later
package de.wg.amsel

import android.app.AlertDialog
import android.content.Context
import android.graphics.Insets
import android.graphics.Typeface
import android.media.AudioDeviceInfo
import android.media.AudioManager
import android.text.SpannableString
import android.text.SpannableStringBuilder
import android.text.Spanned
import android.text.style.ForegroundColorSpan
import android.util.TypedValue
import android.view.View
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.view.ViewStub
import android.view.WindowInsets
import android.widget.Button
import android.widget.CompoundButton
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
        MAIN(R.string.more), CODE(R.string.check_code), HELP(R.string.manual), SETTINGS(R.string.settings),
        GUEST(R.string.guest_page), RELAYS(R.string.relays), HEALTH(R.string.health), CONTACTS(R.string.contacts),
        PASTE(R.string.paste_link)
    }

    private val sheet: View = activity.findViewById(R.id.sheet)
    private val scroll: ScrollView = activity.findViewById(R.id.sheet_scroll)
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

    private var bars = Insets.NONE

    /** Whether it lies over the picture of a talk, not over the whole window. */
    private val over get() = Call.stage == Call.Stage.TALKING
    val settings get() = open && page == Page.SETTINGS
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
        val help = activity.findViewById<LinearLayout>(R.id.sheet_help)
        val titles = activity.resources.getStringArray(R.array.help_titles)
        activity.resources.getStringArray(R.array.help_texts).forEachIndexed { i, words ->
            help.addView(text(titles[i], R.dimen.text_body).apply {
                setTypeface(typeface, Typeface.BOLD)
                isAccessibilityHeading = true
                setPadding(0, gap(if (i == 0) R.dimen.gap_8 else R.dimen.gap_24), 0, gap(R.dimen.gap_4))
            })
            help.addView(text(words, R.dimen.text_body))
        }
        on(R.id.sheet) { close() }
        on(R.id.sheet_close) { close() }
        on(R.id.sheet_back) { back() }
        on(R.id.page_open) { show(Page.GUEST) }
        on(R.id.mode_open) { chooseMode() }
        // For the tests, which know only where a view lies in its page.
        scroll.setOnScrollChangeListener { _, _, y, _, _ -> Call.seen("scroll\t$y") }
        on(R.id.help_open) { help(Page.MAIN) }
        on(R.id.settings_help) { help(Page.SETTINGS) }
        on(R.id.settings_open) { show(Page.SETTINGS) }
        on(R.id.health_open) { health(Page.MAIN) }
        on(R.id.settings_health) { health(Page.SETTINGS) }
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
        activity.findViewById<CompoundButton>(R.id.values_open).setOnCheckedChangeListener { _, on ->
            shown(R.id.values, on)
            shown(R.id.seen_by, false)
            refresh()
            if (on) scroll.post { scroll.fullScroll(View.FOCUS_DOWN) }
        }
        box(R.id.black, activity::black) { activity.black = it }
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

    private fun chooseMode() {
        AlertDialog.Builder(activity).setTitle(R.string.mode)
            .setSingleChoiceItems(Mode.entries.map { activity.getString(it.title) }.toTypedArray(), activity.mode.ordinal) { box, at ->
                box.dismiss()
                activity.mode = Mode.entries[at]
                drawSettings()
                Call.seen("mode\t${activity.mode.name}")
            }
            .setNegativeButton(R.string.cancel, null).show()
    }

    /** What the rows of the settings say about what lies behind them. */
    private fun drawSettings() {
        fun words(id: Int, words: CharSequence) {
            activity.findViewById<TextView>(id).text = words
        }
        val page = activity.guestPage.removePrefix("https://").removeSuffix("/")
        words(R.id.page_open, twoLines(activity, activity.getString(R.string.guest_page), page))
        words(R.id.mode, activity.getString(activity.mode.title))
        words(R.id.black, twoLines(activity, activity.getString(R.string.black), activity.getString(R.string.black_text)))
        words(R.id.outside_text, outside())
    }

    private fun box(id: Int, now: () -> Boolean, set: (Boolean) -> Unit) {
        val box = activity.findViewById<CompoundButton>(id)
        box.isChecked = now()
        box.setOnCheckedChangeListener { _, checked -> set(checked) }
    }

    private fun on(id: Int, action: () -> Unit) = activity.findViewById<View>(id).setOnClickListener { action() }

    private fun gap(size: Int) = activity.resources.getDimensionPixelSize(size)

    private fun text(words: CharSequence, size: Int) = TextView(activity).apply {
        text = words
        setTextSize(TypedValue.COMPLEX_UNIT_PX, activity.resources.getDimension(size))
    }

    private fun line(words: Int) = text(activity.getString(words), R.dimen.text_small)

    /** Keeps clear of the bars of the system and of the edges of a wide screen. */
    fun fit(bars: Insets, side: Int) {
        this.bars = bars
        val inside = scroll.getChildAt(0)
        inside.setPadding(side, 0, side, gap(R.dimen.gap_24))
        // The words of the bar begin at the same edge as those below it.
        activity.findViewById<View>(R.id.sheet_bar).setPadding(side - gap(R.dimen.gap_16), 0, side - gap(R.dimen.gap_16), 0)
        place()
    }

    /** The lower part of the window in a talk, all of it before and after. */
    private fun place() {
        val panel = activity.findViewById<View>(R.id.panel)
        sheet.setPadding(bars.left, if (over) bars.top + gap(R.dimen.gap_24) else 0, bars.right, 0)
        panel.setPadding(0, if (over) gap(R.dimen.gap_8) else bars.top, 0, bars.bottom)
        val high = if (over) WRAP_CONTENT else MATCH_PARENT
        if (panel.layoutParams.height == high) return
        panel.layoutParams.height = high
        panel.setBackgroundResource(if (over) R.drawable.sheet else R.drawable.page)
        panel.requestLayout()
    }

    /** The page behind this one; null where the sheet closes. */
    private fun behind() = when (page) {
        Page.HELP -> helpFrom
        Page.HEALTH -> healthFrom
        Page.GUEST, Page.RELAYS -> Page.SETTINGS
        // Outside a talk there is no “More” behind the settings.
        Page.SETTINGS -> Page.MAIN.takeIf { over }
        else -> null
    }

    /** The bar, the same on every page: back on the left, on the right what closes or adds. */
    fun head() {
        val title = contacts.title.takeIf { page == Page.CONTACTS } ?: activity.getString(page.title)
        val back = when {
            page == Page.CONTACTS && contacts.deeper -> activity.getString(R.string.contacts)
            behind() != null -> activity.getString(behind()!!.title)
            over -> ""
            Call.stage == Call.Stage.START -> activity.getString(R.string.app_name)
            else -> activity.getString(R.string.back)
        }
        activity.findViewById<Button>(R.id.sheet_back).run {
            visibility = if (back.isEmpty()) View.GONE else View.VISIBLE
            text = back
            contentDescription = activity.getString(R.string.back_to, back)
        }
        // A sheet has its name in the bar as long as there is room for it, a page below in large letters.
        val name = activity.findViewById<TextView>(R.id.sheet_name)
        val used = (name.paint.measureText(back) + name.paint.measureText(title)) * 1.1f +
            name.paint.measureText(activity.getString(R.string.tour_done)) + 6 * gap(R.dimen.gap_24)
        val small = over && used < activity.resources.displayMetrics.widthPixels
        name.visibility = if (small) View.VISIBLE else View.INVISIBLE
        name.text = title
        activity.findViewById<TextView>(R.id.sheet_title).text = title
        shown(R.id.sheet_title, !small)
        shown(R.id.sheet_close, over)
        shown(R.id.contact_add, page == Page.CONTACTS && contacts.canAdd)
    }

    fun show(wanted: Page) {
        val opening = !open
        // Coming back from the help, what was typed stays.
        if (wanted == Page.GUEST) {
            address.setText(activity.guestPage)
            shown(R.id.page_said, false)
        }
        keyboardAway()
        if (wanted == Page.SETTINGS) drawSettings()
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
            activity.findViewById<CompoundButton>(R.id.values_open).isChecked = false
            speakers()
        }
        place()
        shown(R.id.sheet_code, page == Page.MAIN || page == Page.CODE)
        shown(R.id.sheet_main, page == Page.MAIN)
        shown(R.id.sheet_settings, page == Page.SETTINGS)
        shown(R.id.sheet_guest, page == Page.GUEST)
        shown(R.id.sheet_paste, page == Page.PASTE)
        if (relays != null) shown(R.id.sheet_relays, page == Page.RELAYS)
        shown(R.id.sheet_help, page == Page.HELP)
        shown(R.id.sheet_health, page == Page.HEALTH)
        shown(R.id.sheet_contacts, page == Page.CONTACTS)
        if (page == Page.CONTACTS) contacts.draw()
        head()
        scroll.scrollTo(0, 0)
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
            .show().getButton(AlertDialog.BUTTON_POSITIVE).setTextColor(activity.getColor(R.color.red))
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
        shown(R.id.health_parts_head, parts.isNotEmpty())
        val lines = SpannableStringBuilder()
        for (line in health.lines.asReversed()) {
            if (lines.isNotEmpty()) lines.append('\n')
            val end = if (line.end != 0) " · ${activity.getString(line.end)}" else ""
            lines.append(marked(line.mood, "${line.clock} ${activity.getString(line.words)}$end"))
        }
        if (lines.isEmpty()) lines.append(activity.getText(R.string.nothing_yet))
        words(R.id.health_lines, lines)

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
            behind() != null -> show(behind()!!)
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
            else -> ""
        }
        activity.findViewById<TextView>(R.id.version).text = own
        val said = activity.findViewById<TextView>(R.id.updates_said)
        if (said.text.toString() != words) said.text = words
        shown(R.id.updates_said, words.isNotEmpty())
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
            val button = RadioButton(activity, null, 0, R.style.Row_Choice)
            button.id = View.generateViewId()
            button.text = name(device)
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
