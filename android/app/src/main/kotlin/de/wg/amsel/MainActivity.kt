// SPDX-License-Identifier: GPL-3.0-or-later
package de.wg.amsel

import android.text.SpannableStringBuilder
import android.text.Spanned
import android.text.style.ForegroundColorSpan
import android.Manifest.permission.CAMERA
import android.Manifest.permission.RECORD_AUDIO
import android.app.Activity
import android.app.AlertDialog
import android.app.UiModeManager
import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Intent
import android.content.pm.PackageManager.PERMISSION_GRANTED
import android.content.res.Configuration
import android.net.Uri
import android.os.Bundle
import android.os.PersistableBundle
import android.os.SystemClock
import android.provider.Settings
import android.text.format.DateUtils
import android.view.Gravity
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.View
import android.view.ViewGroup
import android.view.WindowInsets
import android.view.WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
import android.view.WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
import android.view.WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON
import android.view.accessibility.AccessibilityManager
import android.widget.CompoundButton
import android.widget.Button
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.ProgressBar
import android.widget.TextView
import android.window.OnBackInvokedCallback
import android.window.OnBackInvokedDispatcher
import de.wg.amsel.Call.Stage
import kotlin.math.max

/** An answer faster than this was given without a question on the screen. */
private const val SILENT_MILLIS = 500

class MainActivity : Activity() {
    private lateinit var root: View
    private lateinit var other: SurfaceView
    private lateinit var own: SurfaceView
    private lateinit var stack: View
    private lateinit var top: View
    private lateinit var peek: View
    private lateinit var held: View
    private lateinit var pictures: Pictures
    private lateinit var more: More
    lateinit var tour: Tour
        private set
    private var holding: Tool? = null
    private val fade = Runnable { peek.animate().alpha(0f).withEndAction { peek.visibility = View.GONE } }

    /** Back closes what is open over the call, one step at a time. */
    private val back = OnBackInvokedCallback { if (tour.open) tour.back() else more.back() }
    private var catching = false
    private lateinit var field: EditText
    private val listener: () -> Unit = ::draw
    private val hide = Runnable {
        showButtons(false)
        // For the tests: how long after the last touch or key the buttons went.
        if (stack.visibility != View.VISIBLE) Call.seen("buttons\tgone\t${SystemClock.uptimeMillis() - touched}")
    }
    private var touched = 0L
    private val tick = object : Runnable {
        override fun run() {
            val seconds = (SystemClock.elapsedRealtime() - Call.since) / 1000
            findViewById<TextView>(R.id.clock).text = DateUtils.formatElapsedTime(seconds)
            root.postDelayed(this, 1000)
        }
    }

    /** What is wrong with what the person typed or allowed; 0 for nothing. */
    private var problem = 0

    /** The link to join once the permissions are there; empty for a new one. */
    private var wanted = ""

    /** When Android was asked last, and for what it wanted the reason to be told then. */
    private var askedAt = 0L
    private var explainable = emptySet<String>()

    /** A link which waits for the end of the introduction. */
    private var later: String? = null
    private var drawn: Stage? = null

    /** The stage before this one; unlike `drawn` it stays while the app is not to be seen. */
    private var entered = Stage.START

    // What the app keeps between calls: that the introduction was seen, the two choices and the
    // guest page, if the person named one.
    private val kept by lazy { getPreferences(MODE_PRIVATE) }
    var introduced: Boolean
        get() = kept.getBoolean("introduced", false)
        set(value) = kept.edit().putBoolean("introduced", value).apply()
    var explained: Boolean
        get() = kept.getBoolean("explained", false)
        set(value) = kept.edit().putBoolean("explained", value).apply()
    var metContacts: Boolean
        get() = kept.getBoolean("met_contacts", false)
        set(value) = kept.edit().putBoolean("met_contacts", value).apply()
    var always: Boolean
        get() = kept.getBoolean("always", false)
        set(value) = kept.edit().putBoolean("always", value).apply()
    /** Whether a start of the app looks for a newer version. */
    var updating: Boolean
        get() = kept.getBoolean("updates", true)
        set(value) = kept.edit().putBoolean("updates", value).apply()
    var hinting: Boolean
        get() = kept.getBoolean("hint", true)
        set(value) = kept.edit().putBoolean("hint", value).apply()

    /** The guest page of new links. Nothing is kept for the default, which may change with the app. */
    var guestPage: String
        get() = kept.getString("page", null) ?: Core.defaultPage()
        set(value) = kept.edit().run {
            if (value == Core.defaultPage()) remove("page") else putString("page", value)
            apply()
        }

    /** The values over the picture, for whoever wants them. */
    var advanced
        get() = kept.getBoolean("advanced", false)
        set(value) {
            kept.edit().putBoolean("advanced", value).apply()
            draw()
        }

    /** The contact to be rung by the call which is being prepared. */
    private var ringing: String? = null

    var font
        get() = Font.entries.find { it.name == kept.getString("font", null) } ?: Font.ATKINSON
        set(value) {
            if (value == font) return
            kept.edit().putString("font", value.name).apply()
            recreate()
        }

    var mode
        get() = Mode.entries.find { it.name == kept.getString("mode", null) } ?: Mode.SYSTEM
        set(value) {
            kept.edit().putString("mode", value.name).apply()
            // Starts the window anew if this changes its colours.
            getSystemService(UiModeManager::class.java).setApplicationNightMode(value.night)
        }

    /** In dark mode, whether what lies behind everything is black, which saves power on OLED. */
    var black
        get() = kept.getBoolean("black", true)
        set(value) {
            kept.edit().putBoolean("black", value).apply()
            if (dark) recreate()
        }
    private val dark get() = !resources.getBoolean(R.bool.light_bars)

    /** The card which was last there, for the tests. */
    private var carded = ""

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        Journal.start(this)
        if (font.style != 0) theme.applyStyle(font.style, true)
        if (dark && !black) theme.applyStyle(R.style.Grey, true)
        setContentView(R.layout.main)
        root = findViewById(R.id.root)
        other = findViewById(R.id.other)
        own = findViewById(R.id.own)
        stack = findViewById(R.id.stack)
        top = findViewById(R.id.top)
        field = findViewById(R.id.link)
        peek = findViewById(R.id.peek)
        held = findViewById(R.id.held)
        tour = Tour(this)
        more = More(this)
        pictures = Pictures(this)
        other.holder.addCallback(Picture(false))
        own.holder.addCallback(Picture(true))
        root.setOnApplyWindowInsetsListener { _, insets -> fit(insets) }
        // With large letters the words above the buttons would reach the top: they end below the lock and the clock.
        top.addOnLayoutChangeListener { _, _, _, _, bottom, _, _, _, _ ->
            val place = stack.layoutParams as FrameLayout.LayoutParams
            if (place.topMargin != bottom) top.post {
                place.topMargin = bottom
                stack.layoutParams = place
            }
        }
        root.addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ ->
            root.post { pictures.place() }
        }

        on(R.id.call) { if (Call.stage == Stage.TALKING) showButtons(stack.visibility != View.VISIBLE) }
        on(R.id.microphone) { Call.switchMicrophone() }
        on(R.id.camera) { Call.switchCamera() }
        on(R.id.flip) { Call.flip() }
        on(R.id.hang_up) { Call.hangUp() }
        on(R.id.accept) { Call.accept(this) }
        on(R.id.decline) { Call.hangUp() }
        on(R.id.check) { if (Call.code.isNotEmpty()) more.show(More.Page.CODE) }
        on(R.id.more) { more.show(More.Page.MAIN) }
        explains(R.id.microphone, R.string.microphone, R.string.microphone_explain)
        explains(R.id.camera, R.string.camera, R.string.camera_explain)
        explains(R.id.flip, R.string.flip, R.string.flip_explain)
        explains(R.id.more, R.string.more, R.string.more_explain)
        explains(R.id.hang_up, R.string.hang_up, R.string.hang_up_explain)
        on(R.id.first) { first() }
        on(R.id.second) { if (Call.stage == Stage.WAITING) copy() else settings() }
        on(R.id.third) { Call.hangUp() }
        on(R.id.settings) { more.show(More.Page.SETTINGS) }
        on(R.id.set_up) { more.show(More.Page.RELAYS) }
        on(R.id.contacts_open) {
            more.show(More.Page.CONTACTS)
            tour.contacts()
        }
        on(R.id.paste_open) { more.show(More.Page.PASTE) }
        on(R.id.open) { join(field.text.toString()) }
        field.setOnEditorActionListener { _, _, _ ->
            join(field.text.toString())
            true
        }
        if (Core.selfTest() < 0) problem = R.string.self_test_failed
        // Opened again from the recent apps, Android hands over the link of an earlier call once more.
        val again = intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0
        later = savedInstanceState?.getString("later")
        if (savedInstanceState == null && !again) opened(intent)
        if (!Call.stage.running && tour.due()) tour.open()
        if (savedInstanceState?.getBoolean("settings") == true) more.show(More.Page.SETTINGS)
        on(R.id.update_now) {
            if (Updates.step == Updates.Step.ALLOW) allowInstalls() else Updates.install(this)
        }
        on(R.id.update_later) { if (Updates.step == Updates.Step.LOADING) Updates.stop(this) else Updates.later() }
        // Gone to the settings of Android, the process may not live to see the answer.
        val asked = savedInstanceState?.getBoolean("update") == true
        // Only a start by the person themselves, not one by a link or for a call, not before the
        // introduction is done, and only once there is a picture, so that the start takes no longer.
        // Once in each process: Android may have ended the app and now bring it back as it was.
        val plain = intent.action == Intent.ACTION_MAIN || again
        if ((asked || !Updates.looked && plain && introduced) && updating && !Call.stage.running) {
            root.viewTreeObserver.registerFrameCommitCallback {
                root.post { Updates.check(this) { if (asked) Updates.install(this) } }
            }
        }
    }

    private fun allowInstalls() = startActivity(
        Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:$packageName")))

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        opened(intent)
    }

    override fun onStart() {
        super.onStart()
        forgetRefusals()
        turned()
        Call.look(this, true)
        Call.listen(listener)
        Updates.listener = listener
        // Back from the settings with the permission, it goes on by itself.
        if (Updates.step == Updates.Step.ALLOW && packageManager.canRequestPackageInstalls()) Updates.install(this)
        draw()
    }

    override fun onStop() {
        Call.forget(listener)
        if (Updates.listener === listener) Updates.listener = null
        root.removeCallbacks(tick)
        root.removeCallbacks(hide)
        drawn = null
        unexplain()
        if (!isChangingConfigurations) Call.look(this, false)
        super.onStop()
    }

    override fun onDestroy() {
        // Nobody sees the code any more, and what waits for the phone holds the port.
        if (isFinishing) more.contacts.leave()
        super.onDestroy()
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        turned()
    }

    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_DOWN) {
            unexplain()
            stir()
        }
        return super.dispatchTouchEvent(event)
    }

    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        if (event.keyCode == KeyEvent.KEYCODE_ESCAPE) unexplain()
        stir()
        return super.dispatchKeyEvent(event)
    }

    /** A touch or a key gives buttons which are about to go their whole time again, as on the guest page. */
    private fun stir() {
        touched = SystemClock.uptimeMillis()
        if (root.handler?.hasCallbacks(hide) != true) return
        root.removeCallbacks(hide)
        root.postDelayed(hide, QUIET_AFTER)
    }

    /** Holding a button says what it does; it never switches anything. */
    private fun explains(id: Int, title: Int, words: Int) {
        val button = findViewById<Tool>(id)
        button.setOnLongClickListener {
            unexplain()
            findViewById<TextView>(R.id.held_title).setText(title)
            findViewById<TextView>(R.id.held_text).setText(words)
            held.visibility = View.VISIBLE
            button.marked(true)
            holding = button
            Call.seen("held\t${resources.getResourceEntryName(id)}")
            true
        }
    }

    private fun unexplain() {
        val button = holding ?: return
        holding = null
        button.marked(false)
        held.visibility = View.GONE
    }

    /** After the sheet or the introduction opened or closed. */
    fun overlays() {
        val open = tour.open || more.open
        val behind =
            if (open) View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS else View.IMPORTANT_FOR_ACCESSIBILITY_AUTO
        // Neither a screen reader nor the keyboard reaches what lies behind.
        fun cover(id: Int, usual: Int) = findViewById<ViewGroup>(id).run {
            importantForAccessibility = behind
            descendantFocusability = if (open) ViewGroup.FOCUS_BLOCK_DESCENDANTS else usual
        }
        cover(R.id.call, ViewGroup.FOCUS_BEFORE_DESCENDANTS)
        cover(R.id.front, ViewGroup.FOCUS_BEFORE_DESCENDANTS)
        if (open && !catching) currentFocus?.clearFocus()
        if (open != catching) {
            catching = open
            if (open) {
                onBackInvokedDispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT, back)
            } else {
                onBackInvokedDispatcher.unregisterOnBackInvokedCallback(back)
            }
        }
        // They stay while something is open, and go a while after it closed.
        if (Call.stage == Stage.TALKING) showButtons(true)
    }

    private fun turned() = Core.turn(display.rotation * 90)

    private fun on(id: Int, action: () -> Unit) = findViewById<View>(id).setOnClickListener { action() }

    /** A link tapped in another app, or a text with one shared from there. */
    private fun opened(intent: Intent) {
        val text = when (intent.action) {
            Intent.ACTION_VIEW -> intent.dataString
            Intent.ACTION_SEND -> intent.getStringExtra(Intent.EXTRA_TEXT)
            else -> null
        } ?: return
        join(text)
    }

    private fun join(text: String) {
        if (Call.stage.running) {
            AlertDialog.Builder(this).setMessage(R.string.call_is_running)
                .setPositiveButton(R.string.close, null).show()
            return
        }
        Call.close()
        // A messenger may send words around the link, some with a "#" of their own, such as "C#" or "#2".
        val words = text.split(Regex("[\\s\\p{Z}]+")).filter { it.indexOf('#') in 1 until it.lastIndex }
        val link = words.firstOrNull { Core.check(it) == 0 } ?: words.firstOrNull { Core.check(it) == 2 }
            ?: words.firstOrNull() ?: text.trim()
        problem = when (Core.check(link)) {
            0 -> 0
            2 -> R.string.link_other_version
            else -> R.string.link_incomplete
        }
        if (problem == 0) begin(link) else draw()
    }

    fun keyboardAway() = more.keyboardAway()

    /** The page in the sheet has another step, name or way back. */
    fun renamed() = more.head()

    private fun first() {
        when (Call.stage) {
            Stage.WAITING -> {
                val send = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, Call.link)
                startActivity(Intent.createChooser(send, null))
            }
            Stage.OVER -> Call.close()
            Stage.START -> {
                ringing = null
                begin("")
            }
            else -> {}
        }
    }

    /** A call to a contact: a link as for a guest, which their phone gets in a notification. */
    fun callContact(name: String) {
        more.close()
        ringing = name
        begin("")
    }

    fun hideKeyboard() {
        currentFocus?.windowInsetsController?.hide(WindowInsets.Type.ime())
    }

    private fun begin(link: String) {
        if (!tour.due()) return ask(link)
        later = link
        tour.open()
        draw()
    }

    /** The link which came before the introduction goes on from here. */
    fun introductionDone() {
        val link = later ?: return draw()
        later = null
        ask(link)
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        later?.let { outState.putString("later", it) }
        // They stay open over the new start which a font or a colour takes.
        if (isChangingConfigurations && more.settings) outState.putBoolean("settings", true)
        if (Updates.step == Updates.Step.ALLOW) outState.putBoolean("update", true)
    }

    /** What is missing is explained once more before Android is asked, or the settings are offered. */
    private fun ask(link: String) {
        problem = 0
        wanted = link
        val missing = Ask.here().filter { lacking(it).isNotEmpty() }
        if (missing.isEmpty()) return go()
        val askable = missing.flatMap(::lacking).filterNot(::refused)
        val dialog = AlertDialog.Builder(this)
            .setMessage(missing.joinToString("\n\n") { getString(it.words) })
            .setPositiveButton(if (askable.isEmpty()) R.string.open_settings else R.string.next) { _, _ ->
                if (askable.isEmpty()) {
                    field.setText(wanted)
                    settings()
                } else {
                    request(askable.toTypedArray(), ASKED_FOR_CALL)
                }
            }
            .setNegativeButton(R.string.not_now) { _, _ -> go() }
            // Closed without an answer: no call, and the link is not lost.
            .setOnCancelListener { field.setText(wanted) }
        // For what Android asks no more, only the settings help, also beside another question.
        if (askable.isNotEmpty() && missing.flatMap(::lacking).any(::refused)) {
            dialog.setNeutralButton(R.string.open_settings) { _, _ ->
                field.setText(wanted)
                settings()
            }
        }
        dialog.show()
    }

    private fun may(permission: String) = checkSelfPermission(permission) == PERMISSION_GRANTED

    fun lacking(one: Ask) = one.permissions.filterNot(::may)

    /** Denied so often that Android does not show its question any more. */
    private fun refused(permission: String) =
        kept.getBoolean("denied $permission", false) && !shouldShowRequestPermissionRationale(permission)

    /** Allowed in the meantime, for example in the settings: an earlier refusal counts no more. */
    private fun forgetRefusals() {
        Ask.here().flatMap { it.permissions.toList() }.filter(::may)
            .forEach { kept.edit().remove("denied $it").apply() }
    }

    fun request(permissions: Array<String>, code: Int) {
        askedAt = SystemClock.elapsedRealtime()
        explainable = permissions.filter(::shouldShowRequestPermissionRationale).toSet()
        requestPermissions(permissions, code)
    }

    override fun onRequestPermissionsResult(code: Int, permissions: Array<out String>, results: IntArray) {
        super.onRequestPermissionsResult(code, permissions, results)
        // Empty when the question was interrupted, for example by turning the device.
        if (results.isEmpty()) return
        // Once Android asks no more, it answers at once, without a question on the screen.
        val silent = SystemClock.elapsedRealtime() - askedAt < SILENT_MILLIS
        permissions.forEachIndexed { i, permission ->
            // A question closed without a choice is no refusal: no reason is wanted before or after it.
            val refusal = silent || permission in explainable || shouldShowRequestPermissionRationale(permission)
            if (results[i] != PERMISSION_GRANTED && refusal) {
                kept.edit().putBoolean("denied $permission", true).apply()
            }
        }
        forgetRefusals()
        if (code == ASKED_IN_TOUR) tour.answered() else go()
    }

    private fun go() {
        val link = wanted
        wanted = ""
        if (!may(RECORD_AUDIO)) {
            problem = R.string.microphone_blocked
            field.setText(link)
            // The start page says what helps, and that the link is still there.
            more.close()
            return draw()
        }
        field.setText("")
        val contact = ringing?.takeIf { link.isEmpty() }
        ringing = null
        // The contact has the guest page which was in use when they were added.
        val theirs = contact?.let { name -> Book.load(this)?.all?.get(name)?.let { Core.contactPage(name, it) } }
        Call.start(this, link, may(CAMERA), theirs ?: guestPage, contact)
    }

    private fun settings() {
        startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", packageName, null)))
    }

    /** The system confirms it on the screen by itself, and is told not to show the link there. */
    private fun copy() {
        val clip = ClipData.newPlainText(getString(R.string.link), Call.link)
        clip.description.extras = PersistableBundle().apply { putBoolean(ClipDescription.EXTRA_IS_SENSITIVE, true) }
        getSystemService(ClipboardManager::class.java).setPrimaryClip(clip)
    }

    /** Shows the state of the call. */
    private fun draw() {
        val stage = Call.stage
        val pictures = stage in setOf(Stage.READY, Stage.CONNECTING, Stage.RINGING, Stage.TALKING)
        show(R.id.call, pictures)
        show(R.id.front, !pictures)
        if (stage.running) window.addFlags(FLAG_KEEP_SCREEN_ON) else window.clearFlags(FLAG_KEEP_SCREEN_ON)
        val light = if (!pictures && resources.getBoolean(R.bool.light_bars)) LIGHT_BARS else 0
        window.insetsController?.setSystemBarsAppearance(light, LIGHT_BARS)
        if (pictures) drawCall(stage) else drawPage(stage)
        if (stage != entered) {
            // Only an introduction opened during a call ends with it.
            if (!pictures && entered.running) tour.dismiss()
            entered = stage
            unexplain()
            if (stage != Stage.TALKING) {
                more.close()
                this.pictures.reset()
            }
        }
        more.refresh()
        if (stage != drawn) {
            drawn = stage
            root.removeCallbacks(tick)
            if (stage == Stage.TALKING) tick.run()
            showButtons(true)
        }
        this.pictures.place()
        if (stage != Stage.START) Updates.stop(this)
    }

    private fun drawPage(stage: Stage) {
        val start = stage == Stage.START
        // Elsewhere the name beside the logo says all a title would.
        show(R.id.settings, start)
        show(R.id.brand, start)
        show(R.id.told, !start)
        show(R.id.title, stage == Stage.WAITING)
        set(R.id.title, R.string.waiting)
        // Without this permission a call in the same Wi-Fi finds no way.
        val shut = stage == Stage.OVER && Ask.HOME in Ask.here() && lacking(Ask.HOME).isNotEmpty() &&
            (Call.notice == R.string.failed_no_answer || Call.notice == R.string.failed_no_answer_vpn)
        // What to know before anybody is there, also that a guest was turned away for its keys.
        val told = Call.health.hint?.takeIf { stage == Stage.WAITING }
        val relay = if (stage == Stage.WAITING && told == null) Call.relay else 0
        val others = if (told == null) contactWords(stage) else null
        if (told != null || others != null) {
            val words = others ?: when (told!!.id) {
                "keys-refused" -> getString(R.string.keys_refused_waiting)
                "nobody-heard" -> getString(R.string.nobody_heard)
                else -> "${getString(told.title)} ${getString(told.text)}"
            }
            val view = findViewById<TextView>(R.id.text)
            if (view.text.toString() != words) view.text = words
        } else {
            set(
                R.id.text, when {
                    stage == Stage.WAITING -> R.string.waiting_text
                    stage == Stage.PREPARING -> R.string.preparing
                    stage == Stage.OVER -> Call.notice
                    else -> R.string.create_text
                },
                // Only one possible reason among others, so the usual advice stays in front of it.
                if (shut) R.string.failed_home_network else relay
            )
        }
        set(R.id.hint, if (problem != 0) problem else R.string.create_text)
        findViewById<TextView>(R.id.hint).setTextColor(getColor(if (problem != 0) R.color.ink else R.color.soft))
        show(R.id.hint, start)
        val refused = start && problem != 0 && problem != R.string.microphone_blocked
        show(R.id.paste_said, refused)
        if (refused) set(R.id.paste_said, problem)
        val paste = findViewById<TextView>(R.id.paste_open)
        paste.text = if (field.text.isEmpty()) getString(R.string.paste_link)
        else twoLines(this, getString(R.string.paste_link), getString(R.string.link_kept))
        // Where an own server would help, or the one there is does not.
        show(R.id.set_up, told?.id == "nobody-heard" || relay != 0)
        show(R.id.first, stage != Stage.PREPARING)
        set(
            R.id.first, when (stage) {
                Stage.WAITING -> R.string.share_link
                Stage.OVER -> R.string.done
                else -> R.string.create_link
            }
        )
        val blocked = start && problem == R.string.microphone_blocked
        show(R.id.second, stage == Stage.WAITING || blocked || shut)
        set(R.id.second, if (blocked || shut) R.string.open_settings else R.string.copy_link)
        show(R.id.page_rows, listOf(R.id.second, R.id.set_up).any { findViewById<View>(it).visibility == View.VISIBLE })
        show(R.id.third, stage == Stage.WAITING || stage == Stage.PREPARING)
        show(R.id.start_rows, start)
        show(R.id.will_ask, start && lacking(Ask.CALL).isNotEmpty())
        drawUpdate(start)
    }

    /** The notice of a newer version, only on the start page. */
    private fun drawUpdate(start: Boolean) {
        val step = Updates.step
        val shown = start && Updates.noticed
        show(R.id.update, shown)
        if (!shown) return
        val title = getString(R.string.update_available, Updates.version)
        val heading = findViewById<TextView>(R.id.update_title)
        if (heading.text.toString() != title) heading.text = title
        val words = when (step) {
            Updates.Step.ALLOW -> getString(R.string.update_allow)
            Updates.Step.LOADING -> getString(R.string.update_loading, Updates.percent)
            Updates.Step.CONFIRM -> getString(R.string.update_confirm)
            Updates.Step.FAILED -> getString(Updates.problem)
            else -> getString(R.string.update_closes)
        }
        val text = findViewById<TextView>(R.id.update_text)
        if (text.text.toString() != words) text.text = words
        show(R.id.update_progress, step == Updates.Step.LOADING)
        findViewById<ProgressBar>(R.id.update_progress).progress = Updates.percent
        show(R.id.update_now, step != Updates.Step.LOADING)
        set(
            R.id.update_now, when (step) {
                Updates.Step.ALLOW -> R.string.open_settings
                Updates.Step.FAILED -> R.string.update_again
                else -> R.string.update_now
            }
        )
        show(R.id.update_later, !Updates.committed)
        set(R.id.update_later, if (step == Updates.Step.LOADING) R.string.cancel else R.string.update_later)
    }

    /** The words of the waiting page when contacts play a part; null without. */
    private fun contactWords(stage: Stage): String? {
        if (stage != Stage.WAITING) return null
        val contact = Call.ringing
        return when {
            contact != null -> getString(Call.rung.takeIf { it != 0 } ?: R.string.ring_sending, contact)
            Call.reachable -> getString(R.string.waiting_text) + "\n\n" + getString(R.string.contacts_can_call)
            Call.blocked -> getString(R.string.waiting_text) + "\n\n" + getString(R.string.contacts_blocked)
            else -> null
        }
    }

    private fun drawCall(stage: Stage) {
        val talking = stage == Stage.TALKING
        val ringing = stage == Stage.RINGING
        val card = Call.health.card
        val hint = Call.health.told?.takeIf { it.level == Level.HINT }
        val state = when {
            ringing -> R.string.accept_question
            hint != null && card == null -> hint.title
            // The card says it, and what helps.
            card?.id == "interrupted" && Call.notice == R.string.interrupted -> 0
            Call.notice != 0 -> Call.notice
            stage == Stage.CONNECTING -> R.string.connecting
            stage == Stage.READY -> if (Call.camera) R.string.ready else R.string.ready_no_camera
            Call.width == 0 -> R.string.waiting_for_picture
            !Call.microphone -> R.string.microphone_is_off
            !Call.camera -> R.string.camera_is_off
            else -> 0
        }
        show(R.id.state, state != 0)
        val caller = Call.caller
        if (ringing && caller != null) {
            val view = findViewById<TextView>(R.id.state)
            val words = getString(R.string.contact_calls, caller)
            if (view.text.toString() != words) view.text = words
        } else if (state != 0) {
            set(R.id.state, state)
        }
        show(R.id.trouble, card != null)
        if (card != null) {
            findViewById<TextView>(R.id.trouble_title).text = getString(R.string.trouble_mark, getString(card.title))
            set(R.id.trouble_text, card.text)
        }
        show(R.id.trouble_remedy, card?.id == "encoder-stuck" && Call.camera)
        if (card?.id.orEmpty() != carded) {
            carded = card?.id.orEmpty()
            // A new one is read from its start.
            findViewById<View>(R.id.words).scrollTo(0, 0)
            // It lies with the buttons, so they come back with it.
            if (card != null) showButtons(true)
            Call.seen("card\t$carded")
        }
        drawValues(talking)
        show(R.id.explain, ringing)
        set(R.id.explain, if (Call.caller == null) R.string.accept_text else R.string.contact_explain)
        show(R.id.tip, stage == Stage.READY)
        // Said before anybody joins, and switched off there.
        show(R.id.exchange, ringing || stage == Stage.READY || stage == Stage.WAITING)
        findViewById<CompoundButton>(R.id.exchange).run {
            setOnCheckedChangeListener(null)
            isChecked = Records.exchange(this@MainActivity)
            setOnCheckedChangeListener { _, on -> Records.setExchange(this@MainActivity, on) }
        }
        show(R.id.accept, ringing || stage == Stage.READY)
        set(R.id.accept, if (ringing) R.string.accept else R.string.join)
        show(R.id.decline, ringing)
        show(R.id.other, talking)
        show(R.id.own, Call.camera)
        show(R.id.their_microphone, talking && !Call.theirMicrophone)
        show(R.id.their_camera, talking && !Call.theirCamera)
        // Without the own picture the other one is the large one again.
        if (!Call.camera) this.pictures.reset()

        val microphone = findViewById<Tool>(R.id.microphone)
        if (Call.microphone) microphone.set(R.drawable.ic_microphone, R.string.microphone)
        else microphone.set(R.drawable.ic_microphone_off, R.string.microphone_off, R.color.off, R.color.on_off)
        val camera = findViewById<Tool>(R.id.camera)
        if (Call.camera) camera.set(R.drawable.ic_camera, R.string.camera)
        else camera.set(R.drawable.ic_camera_off, R.string.camera_off, R.color.off, R.color.on_off)
        findViewById<Tool>(R.id.flip).set(R.drawable.ic_flip, R.string.flip)
        findViewById<Tool>(R.id.more).set(R.drawable.ic_more, R.string.more)
        findViewById<Tool>(R.id.hang_up).set(R.drawable.ic_hang_up, R.string.hang_up, R.color.hang_up)
        // In a talk the camera is turned on the own picture, or under “More”.
        show(R.id.flip, !talking && Call.cameras.size > 1)
        show(R.id.more, talking)
        show(R.id.hang_up, !ringing)

        val check = findViewById<Button>(R.id.check)
        check.text = if (Call.checked) "" else getText(R.string.check)
        check.contentDescription = getText(if (Call.checked) R.string.encrypted else R.string.check)
    }

    /** The values over the picture, each with a sign, a colour and its course of the last minute. */
    private fun drawValues(talking: Boolean) {
        val rows = if (advanced && talking) Call.health.rows(this) else emptyList()
        show(R.id.live, rows.isNotEmpty())
        if (rows.isEmpty()) return
        val said = SpannableStringBuilder()
        for (row in rows) {
            if (said.isNotEmpty()) said.append('\n')
            val from = said.length
            said.append(row.mood.sign)
            said.setSpan(ForegroundColorSpan(row.mood.overPicture), from, said.length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
            said.append(" ${getString(row.name)} ${row.value}  ${row.course}")
        }
        val live = findViewById<TextView>(R.id.live)
        live.text = said
        live.contentDescription = rows.joinToString { "${getString(it.name)} ${it.value}" }
    }

    /** The buttons of a talk go after a while, unless someone or something needs them. */
    fun showButtons(shown: Boolean) {
        val talking = Call.stage == Stage.TALKING
        val reader = getSystemService(AccessibilityManager::class.java).isTouchExplorationEnabled
        val stay = shown || reader || Call.notice != 0 || Call.width == 0 || Call.health.card != null ||
            always || more.open || tour.open || holding != null
        val were = stack.visibility == View.VISIBLE
        stack.visibility = if (stay || !talking) View.VISIBLE else View.INVISIBLE
        top.visibility = if (talking && stay) View.VISIBLE else View.INVISIBLE
        // For the tests: from now on a tap reaches them.
        if (!were && stack.visibility == View.VISIBLE) Call.seen("buttons\tback")
        if (stay || !talking) hint(false) else if (were && hinting) hint(true)
        root.removeCallbacks(hide)
        if (talking && stay && !reader) root.postDelayed(hide, QUIET_AFTER)
        pictures.place()
    }

    /** How the buttons come back, for a moment after they went. */
    private fun hint(shown: Boolean) {
        root.removeCallbacks(fade)
        peek.animate().cancel()
        peek.visibility = if (shown) View.VISIBLE else View.GONE
        if (!shown) return
        peek.alpha = 1f
        root.postDelayed(fade, 3000)
        Call.seen("peek")
    }

    private fun fit(insets: WindowInsets): WindowInsets {
        val bars = insets.getInsets(
            WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout() or WindowInsets.Type.ime()
        )
        val density = resources.displayMetrics.density
        fun dp(value: Int) = (value * density).toInt()
        pictures.bars = bars
        findViewById<View>(R.id.front).setPadding(bars.left, bars.top, bars.right, bars.bottom)
        stack.setPadding(bars.left + dp(16), dp(40), bars.right + dp(16), bars.bottom + dp(16))
        (top.layoutParams as FrameLayout.LayoutParams).apply {
            gravity = Gravity.TOP or Gravity.START
            setMargins(bars.left + dp(8), bars.top + dp(8), bars.right + dp(8), 0)
        }
        top.requestLayout()
        findViewById<View>(R.id.live).let {
            (it.layoutParams as FrameLayout.LayoutParams).setMargins(bars.left + dp(8), bars.top + dp(64), bars.right + dp(8), 0)
            it.requestLayout()
        }
        // Lines and buttons do not grow over a wide screen.
        val side = max(dp(16), (resources.displayMetrics.widthPixels - bars.left - bars.right - dp(560)) / 2)
        findViewById<ViewGroup>(R.id.page).getChildAt(0).setPadding(side, dp(8), side, dp(8))
        findViewById<View>(R.id.page_buttons).setPadding(side, 0, side, dp(16))
        more.fit(bars, side)
        findViewById<View>(R.id.tour).setPadding(bars.left, bars.top, bars.right, bars.bottom)
        return WindowInsets.CONSUMED
    }

    private fun show(id: Int, shown: Boolean) {
        findViewById<View>(id).visibility = if (shown) View.VISIBLE else View.GONE
    }

    private fun set(id: Int, text: Int, more: Int = 0) {
        val view = findViewById<TextView>(id)
        val words = if (more == 0) getString(text) else "${getString(text)} ${getString(more)}"
        // An unchanged sentence is not read out again.
        if (view.text.toString() != words) view.text = words
    }

    /** Gives the surface of a view to the core as long as it exists. */
    private class Picture(private val own: Boolean) : SurfaceHolder.Callback {
        override fun surfaceCreated(holder: SurfaceHolder) {}
        override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) =
            Core.show(own, holder.surface)
        override fun surfaceDestroyed(holder: SurfaceHolder) = Core.show(own, null)
    }

    private companion object {
        const val QUIET_AFTER = 4000L
        const val LIGHT_BARS = APPEARANCE_LIGHT_STATUS_BARS or APPEARANCE_LIGHT_NAVIGATION_BARS
    }
}
