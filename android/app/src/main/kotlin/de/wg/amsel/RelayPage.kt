// SPDX-License-Identifier: GPL-3.0-or-later
package de.wg.amsel

import android.graphics.Typeface
import android.text.method.PasswordTransformationMethod
import android.view.Gravity
import android.view.View
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.widget.AdapterView
import android.widget.ArrayAdapter
import android.widget.Button
import android.widget.CheckBox
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.Spinner
import android.widget.TextView
import kotlin.concurrent.thread

/**
 * The page for the servers of the person, as in the window on the PC: the list, a form below it and
 * one switch. The network and the keystore are asked beside the window.
 */
class RelayPage(private val activity: MainActivity) {
    private enum class Kind(val word: String, val title: Int, val purpose: Int) {
        TURN("turn", R.string.kind_turn, R.string.kind_turn_text),
        CLOUDFLARE("cloudflare", R.string.kind_cloudflare, R.string.kind_cloudflare_text),
        RELAY("amsel", R.string.kind_relay, R.string.kind_relay_text),
        STUN("stun", R.string.kind_stun, R.string.kind_stun_text);

        val secret get() = this == TURN || this == CLOUDFLARE
    }

    private val relays = Relays(activity.applicationContext)
    private val rows: LinearLayout = activity.findViewById(R.id.relay_list)
    private val kinds: Spinner = activity.findViewById(R.id.relay_kind)
    private val name: EditText = activity.findViewById(R.id.relay_name)
    private val key: EditText = activity.findViewById(R.id.relay_key)
    private val only: CheckBox = activity.findViewById(R.id.relay_only)
    private val add: View = activity.findViewById(R.id.relay_add)

    /** What each server said last, a word of the core. */
    private val found = mutableMapOf<Server, String>()
    private var removed: Triple<Int, Server, String?>? = null
    private var busy = false
    private val kind get() = Kind.entries[kinds.selectedItemPosition.coerceAtLeast(0)]

    init {
        val titles = Kind.entries.map { activity.getString(it.title) }
        kinds.adapter = ArrayAdapter(activity, android.R.layout.simple_spinner_item, titles).apply {
            setDropDownViewResource(android.R.layout.simple_spinner_dropdown_item)
        }
        kinds.onItemSelectedListener = object : AdapterView.OnItemSelectedListener {
            private var last = -1
            override fun onItemSelected(parent: AdapterView<*>?, view: View?, position: Int, id: Long) {
                if (last >= 0 && last != position) say("")
                last = position
                form()
            }
            override fun onNothingSelected(parent: AdapterView<*>?) {}
        }
        activity.findViewById<CheckBox>(R.id.relay_peek).setOnCheckedChangeListener { _, shown ->
            val at = key.selectionEnd
            key.transformationMethod = if (shown) null else PasswordTransformationMethod.getInstance()
            key.setSelection(at)
        }
        add.setOnClickListener { tryIt() }
        // From the address to the key, where there is one, and from the last field on to the check.
        name.setOnEditorActionListener { _, _, _ -> !kind.secret.also { if (!it) tryIt() } }
        key.setOnEditorActionListener { _, _, _ ->
            tryIt()
            true
        }
        activity.findViewById<View>(R.id.relay_again).setOnClickListener { askAll() }
        activity.findViewById<View>(R.id.relay_undo).setOnClickListener { bringBack() }
        only.isChecked = relays.only
        only.setOnCheckedChangeListener { _, on ->
            relays.only = on
            draw()
            Call.seen("relays\tonly\t$on")
        }
    }

    /** What calls from outside do without the person, for the page before this one. */
    fun automatic(): String =
        if (relays.only) activity.getString(R.string.outside_only)
        else activity.getString(R.string.outside_text, Core.publicServer())

    fun open() {
        gone(null)
        say("")
        askAll()
    }

    fun keyboardAway() {
        name.clearFocus()
        key.clearFocus()
    }

    private fun shown(id: Int, shown: Boolean) {
        activity.findViewById<View>(id).visibility = if (shown) View.VISIBLE else View.GONE
    }

    /** Beside the window, then what follows on it. */
    private fun <T> work(work: () -> T, done: (T) -> Unit) {
        thread(name = "relays") {
            val result = work()
            activity.runOnUiThread { done(result) }
        }
    }

    private fun askAll() {
        found.clear()
        draw()
        for (server in relays.list) {
            work({ Core.askServer(relays.line(server)) ?: "silent" }) {
                found[server] = it
                draw()
                Call.seen("relays\tasked\t$it")
            }
        }
    }

    private fun helps(word: String?) = word == "works" || word == "bare"

    private fun problem(server: Server, word: String) = activity.getString(
        when (word) {
            "unknown" -> R.string.relay_unknown
            "refused" -> R.string.relay_refused
            "forbidden" -> R.string.relay_forbidden
            else -> R.string.relay_silent
        }, server.name
    )

    private fun text(words: String, size: Float, bold: Boolean = false) = TextView(activity).apply {
        text = words
        textSize = size
        setTextColor(activity.getColor(R.color.ink))
        if (bold) typeface = Typeface.DEFAULT_BOLD
    }

    private fun draw() {
        val list = relays.list
        val density = activity.resources.displayMetrics.density
        rows.removeAllViews()
        list.forEachIndexed { at, server ->
            val word = found[server]
            val about = LinearLayout(activity).apply { orientation = LinearLayout.VERTICAL }
            about.addView(text(server.name, 17f, bold = true))
            val title = Kind.entries.firstOrNull { it.word == server.kind }?.title ?: R.string.unknown
            about.addView(text(activity.getString(title), 15f))
            about.addView(
                text(
                    when {
                        word == null -> activity.getString(R.string.relay_checking)
                        helps(word) -> "✓\u2002" + activity.getString(R.string.relay_works)
                        else -> "✗\u2002" + problem(server, word)
                    }, 15f
                )
            )
            val button = Button(activity, null, 0, R.style.Pill).apply {
                setText(R.string.remove)
                contentDescription = activity.getString(R.string.remove_one, server.name)
                setBackgroundResource(R.drawable.pill_soft)
                setTextColor(activity.getColor(R.color.ink))
                isEnabled = !busy
                setOnClickListener { takeAway(at, server) }
            }
            // For the tests, which know views by their names.
            if (at == 0) button.id = R.id.relay_remove
            val row = LinearLayout(activity).apply {
                gravity = Gravity.CENTER_VERTICAL
                setPadding(0, (12 * density).toInt(), 0, 0)
            }
            row.addView(about, LinearLayout.LayoutParams(0, WRAP_CONTENT, 1f).apply { marginEnd = (12 * density).toInt() })
            row.addView(button, WRAP_CONTENT, WRAP_CONTENT)
            rows.addView(row, MATCH_PARENT, WRAP_CONTENT)
        }
        shown(R.id.relay_none, list.isEmpty())
        shown(R.id.relay_again, list.isNotEmpty())
        add.isEnabled = !busy
        val hope = list.any { found[it] == null || helps(found[it]) }
        activity.findViewById<TextView>(R.id.relay_only_text).text = when {
            !relays.only -> activity.getString(R.string.only_off, Core.publicServer())
            hope -> activity.getString(R.string.only_on)
            else -> activity.getString(R.string.only_on_none)
        }
    }

    /** The form asks only for what this kind needs. */
    private fun form() {
        val account = kind == Kind.CLOUDFLARE
        fun set(id: Int, words: Int) = activity.findViewById<TextView>(id).setText(words)
        set(R.id.relay_purpose, kind.purpose)
        set(R.id.relay_name_label, if (account) R.string.key_id else R.string.address)
        set(R.id.relay_key_label, if (account) R.string.api_token else R.string.key)
        set(R.id.relay_key_text, if (account) R.string.api_token_text else R.string.key_text)
        shown(R.id.relay_secret, kind.secret)
    }

    /** What came of the last action stands at the button. */
    private fun say(words: String) {
        activity.findViewById<TextView>(R.id.relay_said).text = words
        shown(R.id.relay_said, words.isNotEmpty())
    }

    private fun gone(what: Triple<Int, Server, String?>?) {
        removed = what
        shown(R.id.relay_gone, what != null)
        if (what != null) {
            activity.findViewById<TextView>(R.id.relay_gone_text).text =
                activity.getString(R.string.relay_removed, what.second.name)
        }
    }

    private fun refuse(words: String, field: View?) {
        say("✗\u2002$words")
        field?.requestFocus()
        Call.seen("relays\trefused")
    }

    /** Asks the server which was typed, and keeps it if it works. */
    private fun tryIt() {
        if (busy) return
        val server = Server(kind.word, name.text.toString().trim())
        if (!Core.serverOk(server.kind, server.name)) {
            val words = if (kind == Kind.CLOUDFLARE) R.string.bad_key_id else R.string.bad_address
            return refuse(activity.getString(words), name)
        }
        val secret = key.text.toString().trim().takeIf { kind.secret }
        if (secret != null && (secret.isEmpty() || secret.any(Char::isISOControl))) {
            return refuse(activity.getString(R.string.no_key), key)
        }
        busy = true
        gone(null)
        say(activity.getString(R.string.relay_checking_one, server.name))
        draw()
        work({
            val word = Core.askServer(relays.line(server, secret)) ?: "silent"
            word to (helps(word) && relays.put(server, secret))
        }) { (word, done) ->
            busy = false
            if (done) {
                found[server] = word
                name.text.clear()
                key.text.clear()
                activity.keyboardAway()
                val words = if (word == "bare") R.string.relay_added_bare else R.string.relay_added
                say("✓\u2002" + activity.getString(words, server.name))
                Call.seen("relays\tadded\t$word")
            } else {
                val why = if (helps(word)) activity.getString(R.string.relay_unkept) else problem(server, word)
                refuse("$why ${activity.getString(R.string.nothing_added)}", null)
            }
            draw()
        }
    }

    private fun takeAway(at: Int, server: Server) {
        if (busy) return
        busy = true
        say("")
        work({
            val secret = if (server.secret) relays.key(server) else null
            relays.remove(server)
            secret
        }) { secret ->
            busy = false
            gone(Triple(at, server, secret))
            draw()
            Call.seen("relays\tremoved")
        }
    }

    private fun bringBack() {
        val (at, server, secret) = removed ?: return
        if (busy) return
        busy = true
        work({ relays.put(server, secret, at) }) { done ->
            busy = false
            if (done) gone(null) else say(activity.getString(R.string.relay_unkept))
            draw()
            Call.seen("relays\tback")
        }
    }
}
