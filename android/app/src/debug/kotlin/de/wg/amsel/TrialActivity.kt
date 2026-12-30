// SPDX-License-Identifier: GPL-3.0-or-later
package de.wg.amsel

import android.app.Activity
import android.app.Application
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.graphics.Rect
import android.os.Bundle
import android.view.View
import android.widget.ScrollView
import java.io.File

/**
 * Only in the debug build: the next calls send a test tone and a test picture, or that of the camera with the
 * extra "films", and every event is written to files/events. If there is a file files/link, its link is opened as from a messenger.
 */
class TrialActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        Show.listen(application)
        val events = File(filesDir, "events").apply { writeText("") }
        Call.trial = Call.Trial(intent.getIntExtra("port", 0), intent.getBooleanExtra("films", false)) {
            events.appendText(it + "\n")
        }
        val next = Intent(this, MainActivity::class.java)
        val link = File(filesDir, "link")
        if (link.exists()) {
            next.setAction(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, link.readText())
            link.delete()
        }
        startActivity(next)
        finish()
    }
}

/**
 * For tests/app_call.py, which taps the screen: `am broadcast -a de.wg.amsel.SHOW --es view NAME` scrolls to that
 * view as a finger would and answers "left top right bottom" on the screen, only if all of the view can be seen then.
 */
private object Show : BroadcastReceiver(), Application.ActivityLifecycleCallbacks {
    private var window: Activity? = null
    private var listening = false

    fun listen(application: Application) {
        if (listening) return
        listening = true
        application.registerActivityLifecycleCallbacks(this)
        application.registerReceiver(this, IntentFilter("de.wg.amsel.SHOW"), Context.RECEIVER_EXPORTED)
    }

    override fun onReceive(context: Context, intent: Intent) {
        val activity = window ?: return
        val id = activity.resources.getIdentifier(intent.getStringExtra("view"), "id", activity.packageName)
        val view = activity.findViewById<View>(id)?.takeIf { it.isShown } ?: return
        scroll(view)
        val seen = Rect()
        if (!view.getGlobalVisibleRect(seen) || seen.width() < view.width || seen.height() < view.height) return
        val origin = IntArray(2).also { view.rootView.getLocationOnScreen(it) }
        seen.offset(origin[0], origin[1])
        resultData = "${seen.left} ${seen.top} ${seen.right} ${seen.bottom}"
    }

    /** Puts the view in the middle of what scrolls it. `requestRectangleOnScreen` leaves it under the lower padding. */
    private fun scroll(view: View) {
        var above = view.parent
        while (above is View && above !is ScrollView) above = above.parent
        val scroller = above as? ScrollView ?: return
        val place = Rect(0, 0, view.width, view.height)
        scroller.offsetDescendantRectToMyCoords(view, place)
        val room = scroller.height - scroller.paddingTop - scroller.paddingBottom
        scroller.scrollTo(0, place.centerY() - scroller.paddingTop - room / 2)
    }

    override fun onActivityResumed(activity: Activity) {
        if (activity is MainActivity) window = activity
    }

    override fun onActivityDestroyed(activity: Activity) {
        if (window === activity) window = null
    }

    override fun onActivityCreated(activity: Activity, state: Bundle?) = Unit
    override fun onActivityStarted(activity: Activity) = Unit
    override fun onActivityPaused(activity: Activity) = Unit
    override fun onActivityStopped(activity: Activity) = Unit
    override fun onActivitySaveInstanceState(activity: Activity, state: Bundle) = Unit
}
