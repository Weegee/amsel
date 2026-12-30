// SPDX-License-Identifier: GPL-3.0-or-later
package de.wg.amsel

import android.Manifest.permission.CAMERA
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Intent
import android.content.pm.PackageManager.PERMISSION_GRANTED
import android.content.pm.ServiceInfo
import android.os.PowerManager

/**
 * Keeps the call alive while another app is in front, for example the messenger the link is sent with.
 * A guest who has not joined has nothing to keep alive there.
 */
class CallService : Service() {
    private var awake: PowerManager.WakeLock? = null
    private var shown = 0

    /** The system may put the notification over the screen. */
    private var popsUp = false
    private val listener: () -> Unit = ::follow

    override fun onBind(intent: Intent?) = null

    override fun onCreate() {
        val manager = getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(
            NotificationChannel(RUNNING, getString(R.string.channel_running), NotificationManager.IMPORTANCE_LOW)
        )
        manager.createNotificationChannel(
            NotificationChannel(GUEST, getString(R.string.channel_guest), NotificationManager.IMPORTANCE_HIGH)
        )
        // It rings like the one above and stays off the screen.
        manager.createNotificationChannel(
            NotificationChannel(HERE, getString(R.string.channel_guest_open), NotificationManager.IMPORTANCE_DEFAULT)
        )
        // A link is valid for an hour. The limit is only for the case that nobody ends the call.
        awake = getSystemService(PowerManager::class.java)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "amsel:call").apply { acquire(LONGEST) }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == HANG_UP) Call.hangUp()
        // The system wants to see the notification even if the call is over by now.
        var types = ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE
        if (checkSelfPermission(CAMERA) == PERMISSION_GRANTED) types = types or ServiceInfo.FOREGROUND_SERVICE_TYPE_CAMERA
        shown = title()
        popsUp = mayPopUp()
        startForeground(ID, notification(), types)
        Call.listen(listener)
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        Call.forget(listener)
        awake?.release()
    }

    private fun follow() {
        if (!Call.stage.running || Call.idle) {
            Call.forget(listener)
            stopForeground(STOP_FOREGROUND_REMOVE)
            stopSelf()
        } else if (title() != shown || popsUp && Call.visible) {
            // Only taking the pop-up back must not ring a second time.
            val quietly = title() == shown
            shown = title()
            popsUp = mayPopUp()
            getSystemService(NotificationManager::class.java).notify(ID, notification(quietly))
        }
    }

    /**
     * Only a guest who arrives while the app is not to be seen. A pop-up takes the taps on the window
     * while it leaves the screen, also one on “Accept”.
     */
    private fun mayPopUp() = Call.stage == Call.Stage.RINGING && !Call.visible

    private fun title() = when (Call.stage) {
        Call.Stage.WAITING -> R.string.waiting
        Call.Stage.RINGING -> R.string.guest_is_here
        else -> R.string.call
    }

    private fun notification(quietly: Boolean = false): Notification {
        val open = PendingIntent.getActivity(
            this, 0, Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_IMMUTABLE
        )
        val end = PendingIntent.getService(
            this, 0, Intent(this, CallService::class.java).setAction(HANG_UP), PendingIntent.FLAG_IMMUTABLE
        )
        val ringing = Call.stage == Call.Stage.RINGING
        val channel = when {
            !ringing -> RUNNING
            popsUp -> GUEST
            else -> HERE
        }
        return Notification.Builder(this, channel)
            .setOnlyAlertOnce(quietly)
            .setSmallIcon(R.drawable.ic_camera)
            .setContentTitle(getString(shown))
            .setContentText(getString(if (ringing) R.string.tap_to_answer else R.string.tap_to_open))
            .setCategory(Notification.CATEGORY_CALL)
            .setContentIntent(open)
            .setOngoing(true)
            .addAction(Notification.Action.Builder(null, getString(R.string.hang_up), end).build())
            .setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE)
            .build()
    }

    private companion object {
        const val ID = 1
        const val RUNNING = "running"
        const val GUEST = "guest"
        const val HERE = "guest_open"
        const val HANG_UP = "de.wg.amsel.HANG_UP"
        const val LONGEST = 6 * 60 * 60 * 1000L
    }
}
