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
        } else if (title() != shown) {
            shown = title()
            getSystemService(NotificationManager::class.java).notify(ID, notification())
        }
    }

    private fun title() = when (Call.stage) {
        Call.Stage.WAITING -> R.string.waiting
        Call.Stage.RINGING -> R.string.guest_is_here
        else -> R.string.call
    }

    private fun notification(): Notification {
        val open = PendingIntent.getActivity(
            this, 0, Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_IMMUTABLE
        )
        val end = PendingIntent.getService(
            this, 0, Intent(this, CallService::class.java).setAction(HANG_UP), PendingIntent.FLAG_IMMUTABLE
        )
        val ringing = Call.stage == Call.Stage.RINGING
        return Notification.Builder(this, if (ringing) GUEST else RUNNING)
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
        const val HANG_UP = "de.wg.amsel.HANG_UP"
        const val LONGEST = 6 * 60 * 60 * 1000L
    }
}
