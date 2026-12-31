// SPDX-License-Identifier: GPL-3.0-or-later
package de.wg.amsel

import android.app.AlertDialog
import android.content.Intent
import android.content.res.ColorStateList
import android.graphics.Bitmap
import android.graphics.Color
import android.view.KeyEvent
import android.view.View
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.widget.EditText
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.TextView
import kotlin.concurrent.thread

/** The page “Contacts” of the sheet: the list, a name for a new one, and the code its phone scans. */
class Contacts(private val activity: MainActivity) {
    private enum class Step { LIST, ONE, NAME, CODE }

    private var view = Step.LIST
    private var one = ""
    private var link = ""
    private var said = ""

    /** The number of the pairing on screen; what an older one still tells is dropped. */
    private var turn = 0
    private var adding: Thread? = null

    private val list: LinearLayout = find(R.id.contacts_rows)
    private val name: EditText = find(R.id.contact_name)
    private val me: EditText = find(R.id.contact_me)

    /** What the page is called at this step; null for the list itself. */
    val title
        get() = when (view) {
            Step.LIST -> null
            Step.ONE -> one
            else -> activity.getString(R.string.add_contact)
        }
    val deeper get() = view != Step.LIST
    val canAdd get() = view == Step.LIST && Book.load(activity)?.all?.isNotEmpty() == true

    init {
        on(R.id.contact_add) { begin() }
        on(R.id.contact_first) { begin() }
        on(R.id.contact_call_one) { activity.callContact(one) }
        on(R.id.contact_remove) { askToRemove(one) }
        on(R.id.contact_show) { add(name.text.toString().trim(), me.text.toString().trim()) }
        on(R.id.contact_share) {
            val send = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, link)
            activity.startActivity(Intent.createChooser(send, null))
        }
        on(R.id.contact_cancel) { back() }
        me.setOnEditorActionListener { _, _, event ->
            // A key of a keyboard comes twice, going down and up.
            if (event == null || event.action == KeyEvent.ACTION_DOWN) find<View>(R.id.contact_show).performClick()
            true
        }
    }

    private fun <T : View> find(id: Int): T = activity.findViewById(id)

    private fun on(id: Int, action: () -> Unit) = find<View>(id).setOnClickListener { action() }

    private fun shown(id: Int, shown: Boolean) {
        find<View>(id).visibility = if (shown) View.VISIBLE else View.GONE
    }

    /** True if there was a step to go back from. */
    fun back(): Boolean {
        if (view == Step.LIST) return false
        leave()
        said = ""
        draw()
        return true
    }

    /** Stops what waits for a phone. */
    fun leave() {
        if (adding != null) Core.stopAdding(true)
        turn++
        link = ""
        view = Step.LIST
    }

    private fun begin() {
        said = ""
        name.setText("")
        me.setText(Book.load(activity)?.me.orEmpty())
        go(Step.NAME)
        name.requestFocus()
    }

    private fun go(wanted: Step) {
        view = wanted
        draw()
    }

    fun draw() {
        val book = Book.load(activity)
        shown(R.id.contacts_list, view == Step.LIST)
        shown(R.id.contacts_one, view == Step.ONE)
        shown(R.id.contacts_new, view == Step.NAME)
        shown(R.id.contacts_code, view == Step.CODE)
        // The other phone needs a moment to scan it.
        find<View>(R.id.contacts_code).keepScreenOn = view == Step.CODE
        find<TextView>(R.id.contacts_said).text = if (book == null) activity.getString(R.string.contacts_unreadable) else said
        shown(R.id.contacts_said, book == null || said.isNotEmpty())
        val names = book?.all?.keys?.sortedBy { it.lowercase() }.orEmpty()
        shown(R.id.contact_first, book != null && names.isEmpty())
        list.removeAllViews()
        for (contact in names) list.addView(row(contact))
        shown(R.id.contacts_rows, names.isNotEmpty())
        activity.renamed()
    }

    private fun row(contact: String): View {
        val row = activity.layoutInflater.inflate(R.layout.contact, list, false)
        row.findViewById<TextView>(R.id.contact_row_name).text = contact
        row.setOnClickListener {
            one = contact
            said = ""
            go(Step.ONE)
        }
        row.findViewById<TextView>(R.id.contact_letter).run {
            text = contact.substring(0, contact.offsetByCodePoints(0, 1)).uppercase()
            backgroundTintList = ColorStateList.valueOf(activity.getColor(AVATARS[Math.floorMod(contact.hashCode(), AVATARS.size)]))
        }
        row.findViewById<View>(R.id.contact_call).run {
            contentDescription = activity.getString(R.string.call_contact, contact)
            setOnClickListener { activity.callContact(contact) }
        }
        return row
    }

    private fun askToRemove(contact: String) {
        AlertDialog.Builder(activity)
            .setMessage(activity.getString(R.string.remove_question, contact))
            .setNegativeButton(R.string.cancel, null)
            .setPositiveButton(R.string.remove) { _, _ ->
                val gone = Book.change(activity) { Book.Contacts(it.port, it.me, it.all - contact) }
                said = if (gone) "" else activity.getString(R.string.contacts_unwritten)
                go(Step.LIST)
                Call.seen("contact\tremoved")
            }
            .show().getButton(AlertDialog.BUTTON_POSITIVE).setTextColor(activity.getColor(R.color.red))
    }

    private fun add(contact: String, own: String) {
        val book = Book.load(activity)
        said = when {
            book == null -> ""
            !Core.nameFits(contact) || !Core.nameFits(own) -> activity.getString(R.string.name_needed)
            contact in book.all -> activity.getString(R.string.name_taken, contact)
            // One at a time: the one before may still hold the port.
            adding?.isAlive == true -> activity.getString(R.string.preparing)
            else -> ""
        }
        if (book == null || said.isNotEmpty()) return draw()
        Book.change(activity) { Book.Contacts(it.port, own, it.all) }
        val mine = ++turn
        val app = activity.applicationContext
        val port = Call.trial?.port?.takeIf { it != 0 } ?: book.port
        val page = activity.guestPage
        val pairing = object : Pairing {
            private var held = "" to 0

            override fun link(url: String) {
                activity.runOnUiThread { if (mine == turn) code(url, contact) }
            }

            override fun hold(keys: String, port: Int): Boolean {
                held = keys to port
                // A trial write: if the keys cannot be kept, the phone is not told that they are.
                return Book.change(app) { it }
            }

            override fun keep() = Book.change(app) {
                Book.Contacts(held.second, own, it.all + (contact to held.first))
            }
        }
        Core.stopAdding(false)
        adding = thread(name = "contact") {
            val end = Core.addContact(page, own, contact, port, pairing)
            activity.runOnUiThread { if (mine == turn) ended(end, contact) }
        }
        activity.hideKeyboard()
    }

    private fun code(url: String, contact: String) {
        link = url
        said = ""
        find<TextView>(R.id.contact_code_text).text = activity.getString(R.string.code_text, contact)
        find<ImageView>(R.id.contact_code).setImageBitmap(Core.code(url)?.let(::picture))
        go(Step.CODE)
        Call.seen("pair\t$url")
    }

    private fun ended(end: Int, contact: String) {
        link = ""
        said = activity.getString(
            when (end) {
                0 -> R.string.contact_added
                2 -> R.string.contact_expired
                3 -> R.string.contact_left
                4 -> R.string.failed_network
                5 -> R.string.contact_port
                else -> R.string.contact_failed
            }, contact
        )
        go(Step.LIST)
        Call.seen("contact\t$end")
    }

    /** One pixel for each module, with the quiet margin; scaled up without smoothing. */
    private fun picture(code: String): Bitmap {
        val rows = code.split('\n')
        val edge = 4
        val side = rows.size + 2 * edge
        val pixels = IntArray(side * side) { Color.WHITE }
        rows.forEachIndexed { y, row ->
            row.forEachIndexed { x, c -> if (c == '1') pixels[(y + edge) * side + x + edge] = Color.BLACK }
        }
        val small = Bitmap.createBitmap(pixels, side, side, Bitmap.Config.ARGB_8888)
        val scale = 8
        return Bitmap.createScaledBitmap(small, side * scale, side * scale, false)
    }

    private companion object {
        /** Behind the first letter of a name: always the same one for the same name. */
        val AVATARS = listOf(R.color.avatar_1, R.color.avatar_2, R.color.avatar_3, R.color.avatar_4, R.color.avatar_5)
    }
}
