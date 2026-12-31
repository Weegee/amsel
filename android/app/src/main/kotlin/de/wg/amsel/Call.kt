// SPDX-License-Identifier: GPL-3.0-or-later
package de.wg.amsel

import android.content.Context
import android.content.Intent
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraManager
import android.media.AudioAttributes
import android.media.AudioDeviceInfo
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.os.Handler
import android.os.Looper
import android.os.Process
import android.os.SystemClock
import kotlin.concurrent.thread

/** The one call of this app. It outlives the window; everything but the two threads is on the main thread. */
object Call {
    enum class Stage {
        START, PREPARING, WAITING, READY, CONNECTING, RINGING, TALKING, OVER;

        val running get() = this != START && this != OVER
    }

    /** Test tone and, unless it films, test picture on this port. Only the debug build sets it. */
    class Trial(val port: Int, val films: Boolean, val witness: (String) -> Unit)

    var trial: Trial? = null

    var stage = Stage.START
        private set
    var link = ""
        private set
    var code = ""
        private set

    /** Both sides have compared the check code. */
    var checked = false
        set(value) {
            field = value
            tell()
        }

    /** The person gave up before the two could talk: there is no call whose end to tell of. */
    private var cancelled = false

    /** The sentence for what is wrong, or for how the call ended; 0 for none. */
    var notice = 0
        private set

    /** Troubles, what was tried against them, and the values of this call or the last one. */
    var health = Health()
        private set

    /** The sentence about an own server which does not help this call, 0 if there is nothing. */
    var relay = 0
        private set

    /** Who has seen the address of this device while the link was made: a word of app.rs. */
    var seenBy = ""
        private set

    /** The names of the public servers among them. */
    var seenNames = ""
        private set

    /** The shape of the other picture; 0 before the first one. */
    var width = 0
        private set
    var height = 0
        private set
    /** What the other side has on. */
    var theirMicrophone = true
        private set
    var theirCamera = true
        private set

    var microphone = true
        private set
    var camera = true
        private set

    /** The time of `SystemClock.elapsedRealtime` at which the talk began. */
    var since = 0L
        private set

    /** The ids of the front and the back camera, as far as there are any. */
    var cameras = emptyList<String>()
        private set
    /** The last values of the core, in the order of its event `stats`; see app.rs. */
    var stats = emptyList<String>()
        private set

    /** The values of the event `health`, which belong to the next `stats`. */
    private var sending = emptyList<String>()
        private set
    private var chosen = 0

    /** Whether this side opened the link of the other one. */
    var guest = false
        private set

    /** Whether the connection to the other side is alive now. */
    var linked = false
        private set

    /** What came of sending the report to the other side as a guest. */
    enum class ReportState { NONE, SENDING, SENT, UNSENT }
    var reportState = ReportState.NONE
        private set

    /** The contact this call rings, and what became of the notification: a sentence, 0 before. */
    var ringing: String? = null
        private set
    var rung = 0
        private set

    /** Contacts can call while this call waits. */
    var reachable = false
        private set

    /** Another app has their port, so they cannot. */
    var blocked = false
        private set

    /** The contact who is calling; null for a guest with the link of this call. */
    var caller: String? = null
        private set
    private var focus: AudioFocusRequest? = null

    /** False while no window of the app is to be seen. */
    var visible = true
        private set

    /** The camera is off only because nobody sees the app. */
    private var rested = false

    /** The guest has not joined yet and looks elsewhere: nothing has to be kept alive then. */
    val idle get() = !visible && stage == Stage.READY

    private val listeners = mutableSetOf<() -> Unit>()
    private val main = Handler(Looper.getMainLooper())

    fun listen(listener: () -> Unit) {
        listeners += listener
        listener()
    }

    fun forget(listener: () -> Unit) {
        listeners -= listener
    }

    private fun tell() {
        rest()
        listeners.toList().forEach { it() }
    }

    /** The window came to be seen, or went. */
    fun look(context: Context, shown: Boolean) {
        val idled = idle
        visible = shown
        seen(if (shown) "shown" else "hidden")
        // While it can be seen, the service may take camera and microphone again.
        if (idled && shown) context.startForegroundService(Intent(context, CallService::class.java))
        tell()
    }

    /**
     * Before the guest joins or is let in, nothing films while nobody sees the app. What the person
     * chose for the camera stays. The host's camera is off from the waiting on, so that a guest who
     * arrives does not open it first.
     */
    private fun rest() {
        val unseen = !visible && (stage == Stage.WAITING || stage == Stage.READY || stage == Stage.RINGING)
        if (unseen && !rested && camera) {
            rested = true
            Core.command("camera\toff")
        } else if (!unseen && rested) {
            rested = false
            if (camera && stage.running) Core.command("camera\ton")
        }
    }

    /**
     * Begins a call: as the guest of a link, or without one as the host with a new link to the
     * guest page `page`. A link is that address and a fragment, which no server ever sees.
     */
    fun start(context: Context, joined: String, mayFilm: Boolean, page: String, contact: String? = null) {
        if (stage.running) return
        val app = context.applicationContext
        val trial = trial
        link = ""
        code = ""
        checked = false
        cancelled = false
        notice = 0
        health = Health()
        relay = 0
        seenBy = ""
        seenNames = ""
        width = 0
        height = 0
        stats = emptyList()
        sending = emptyList()
        microphone = true
        theirMicrophone = true
        theirCamera = true
        guest = joined.isNotEmpty()
        linked = false
        reportState = ReportState.NONE
        ringing = contact
        rung = 0
        caller = null
        // A guest is nobody a contact could call.
        val book = if (guest) null else Book.load(app)
        val contacts = book?.lines().orEmpty()
        val port = trial?.port ?: book?.port ?: 0
        reachable = contacts.isNotEmpty()
        blocked = false
        rested = false
        cameras = if (mayFilm && trial?.films != false) camerasOf(app) else emptyList()
        chosen = 0
        camera = trial != null || cameras.isNotEmpty()
        if (!Core.prepare()) {
            notice = R.string.failed_other
            stage = Stage.OVER
            return tell()
        }
        stage = Stage.PREPARING
        app.startForegroundService(Intent(app, CallService::class.java))
        val first = cameras.firstOrNull().orEmpty()
        val events = thread(name = "events") {
            while (true) {
                val event = Core.next() ?: break
                main.post { heard(app, event) }
            }
        }
        thread(name = "call") {
            // Sound and pictures leave from this thread.
            Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO)
            val ways = if (joined.isEmpty()) Relays(app).ways() else Relays(app).public()
            val last = Core.run(joined, page, first, trial != null, port, ways, contacts,
                Records.folder(app).path, Records.exchange(app),
                app.packageManager.getPackageInfo(app.packageName, 0).versionName.orEmpty())
            // The next call has events of its own; this one has to have read all of its.
            events.join()
            main.post { heard(app, last ?: "failed\tother") }
        }
        tell()
    }

    /** The guest joins, or the host lets the guest in. */
    fun accept(context: Context) {
        if (stage != Stage.READY && stage != Stage.RINGING) return
        speak(context)
        if (stage == Stage.READY) stage = Stage.CONNECTING
        Core.command("accept")
        tell()
    }

    fun hangUp() {
        if (!stage.running) return
        cancelled = stage != Stage.TALKING
        Core.command("hang-up")
        seen("hang-up")
    }

    /** Leaves the last page of a call. */
    fun close() {
        if (stage != Stage.OVER) return
        stage = Stage.START
        notice = 0
        tell()
    }

    fun switchMicrophone() {
        microphone = !microphone
        Core.command("microphone\t" + if (microphone) "on" else "off")
        seen("microphone\t$microphone")
        tell()
    }

    fun switchCamera() {
        camera = !camera
        if (camera && notice == R.string.camera_failed) notice = 0
        Core.command("camera\t" + if (camera) "on" else "off")
        tell()
    }

    fun flip() {
        if (cameras.size < 2) return
        chosen = (chosen + 1) % cameras.size
        Core.command("choose-camera\t" + cameras[chosen])
        seen("flip")
    }

    /** Sends this report to the other side, as a guest in a living call. */
    fun sendReport(text: String) {
        if (!guest || !linked || stage != Stage.TALKING || reportState == ReportState.SENDING) return
        reportState = ReportState.SENDING
        Core.command("report\t" + text)
        tell()
    }

    /** Tells the tests what the person sees; only the debug build listens. */
    fun seen(what: String) {
        trial?.witness?.invoke("ui\t$what")
    }

    private fun heard(app: Context, event: String) {
        trial?.witness?.invoke(event)
        val said = event.split('\t')
        Journal.event(app, said)
        when (said[0]) {
            "link" -> {
                link = said[1]
                relay = when (said[2]) {
                    "silent" -> R.string.relay_one_silent
                    "lost" -> R.string.relay_all_silent
                    else -> 0
                }
                seenBy = said[4]
                seenNames = said.getOrElse(6) { "" }
                stage = Stage.WAITING
                ringing?.let { ring(app, it, said[1]) }
            }
            "contacts-blocked" -> {
                reachable = false
                blocked = true
            }
            "ready" -> stage = Stage.READY
            "ringing" -> {
                caller = said.getOrNull(1)?.takeIf(String::isNotEmpty)
                stage = Stage.RINGING
            }
            "connected" -> {
                code = said[1]
                // A new connection says it anew.
                theirMicrophone = true
                theirCamera = true
                linked = true
                val names = said.getOrElse(3) { "" }
                if (guest && names.isNotEmpty()) {
                    seenBy = "public"
                    seenNames = names
                }
                if (guest) talk()
            }
            "accepted" -> talk()
            "trouble" -> health.step(said[1], said[2], said[3])
            "report" -> health.reported()
            "report-sent" -> reportState = ReportState.SENT
            "report-unsent" -> reportState = ReportState.UNSENT
            "theirs" -> {
                theirMicrophone = said[1].toBoolean()
                theirCamera = said[2].toBoolean()
            }
            "interrupted" -> {
                linked = false
                notice = R.string.interrupted
            }
            "resumed" -> {
                linked = true
                notice = 0
            }
            "size" -> {
                width = said[1].toInt()
                height = said[2].toInt()
            }
            // Comes right before `stats`, see app.rs.
            "health" -> {
                sending = said.drop(1)
                return
            }
            "stats" -> {
                stats = said.drop(1)
                // Counted up to the cipher, so that what `stats` gets at its end moves nothing.
                health.measured(stats.take(14) + sending)
            }
            "camera-failed" -> {
                camera = false
                notice = R.string.camera_failed
            }
            "ended", "failed" -> {
                silence(app)
                linked = false
                stage = if (cancelled) Stage.START else Stage.OVER
                link = ""
                code = ""
                notice = when {
                    cancelled -> 0
                    said[0] == "ended" -> R.string.ended
                    else -> sentence(said[1])
                }
            }
            else -> return
        }
        tell()
    }

    private fun ring(app: Context, contact: String, url: String) {
        thread(name = "ring") {
            val became = Ring.send(app, contact, url)
            main.post {
                if (link != url) return@post
                rung = became
                seen("rung")
                tell()
            }
        }
    }

    private fun talk() {
        if (stage == Stage.TALKING) return
        stage = Stage.TALKING
        since = SystemClock.elapsedRealtime()
    }

    fun hideCard() {
        health.hideCard()
        tell()
    }

    private fun sentence(reason: String) = when (reason) {
        "network" -> R.string.failed_network
        "camera" -> R.string.camera_failed
        "expired" -> R.string.failed_expired
        "left" -> R.string.failed_left
        "no-answer" -> R.string.failed_no_answer
        "no-answer-vpn" -> R.string.failed_no_answer_vpn
        "unconfirmed" -> R.string.failed_unconfirmed
        else -> R.string.failed_other
    }

    /** Front first, then back. Others, such as a second lens, are not offered. */
    private fun camerasOf(context: Context): List<String> {
        val manager = context.getSystemService(CameraManager::class.java)
        return try {
            val facing = manager.cameraIdList.associateWith {
                manager.getCameraCharacteristics(it).get(CameraCharacteristics.LENS_FACING)
            }
            listOf(CameraCharacteristics.LENS_FACING_FRONT, CameraCharacteristics.LENS_FACING_BACK)
                .mapNotNull { side -> facing.entries.firstOrNull { it.value == side }?.key }
                .ifEmpty { facing.keys.take(1) }
        } catch (_: android.hardware.camera2.CameraAccessException) {
            emptyList()
        }
    }

    /** The device cancels its own echo in this mode. Without a headset the sound comes from the loudspeaker. */
    private fun speak(context: Context) {
        val audio = context.getSystemService(AudioManager::class.java)
        audio.mode = AudioManager.MODE_IN_COMMUNICATION
        val devices = audio.availableCommunicationDevices
        val builtIn = setOf(AudioDeviceInfo.TYPE_BUILTIN_EARPIECE, AudioDeviceInfo.TYPE_BUILTIN_SPEAKER)
        if (devices.all { it.type in builtIn }) {
            devices.firstOrNull { it.type == AudioDeviceInfo.TYPE_BUILTIN_SPEAKER }?.let(audio::setCommunicationDevice)
        }
        val attributes = AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_VOICE_COMMUNICATION)
            .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build()
        val request = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT)
            .setAudioAttributes(attributes).build()
        audio.requestAudioFocus(request)
        focus = request
    }

    private fun silence(context: Context) {
        val request = focus ?: return
        focus = null
        val audio = context.getSystemService(AudioManager::class.java)
        audio.abandonAudioFocusRequest(request)
        audio.clearCommunicationDevice()
        audio.mode = AudioManager.MODE_NORMAL
    }
}
