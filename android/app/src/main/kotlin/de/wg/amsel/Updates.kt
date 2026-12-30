// SPDX-License-Identifier: GPL-3.0-or-later
package de.wg.amsel

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageInstaller
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import java.util.concurrent.ScheduledThreadPoolExecutor
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

/** The repository whose releases carry the app, see .github/workflows/release.yml. */
internal const val GITHUB = "https://github.com/Weegee/amsel"

/** HTTPS to GitHub and to the hosts it keeps the files of its releases on. */
internal fun fromGitHub(url: URL) = url.protocol == "https" && (url.port == -1 || url.port == 443) &&
    url.host.lowercase().let { it == "github.com" || it.endsWith(".githubusercontent.com") }

private const val ANSWER = "de.wg.amsel.UPDATE"

/** More than any APK of Amsel will have; the one for a phone stays below 13 MB. */
private const val LARGEST = 32L * 1024 * 1024

/** For the whole of a look and of a download: a trickling answer passes the limit of each read. */
private const val LOOK_LIMIT = 30_000L
private const val LOAD_LIMIT = 10 * 60_000L

/**
 * Looks for a newer release, loads its APK and hands it to Android, which only takes it if it is
 * signed like the app itself and not older. All of it on the main thread but the network and the
 * disk. Nothing but the requests themselves leaves the device.
 */
object Updates {
    enum class Step {
        /** Nothing to tell. */
        NONE,
        /** Only after “Check now”. */
        CHECKING, CURRENT, UNREACHABLE,
        /** There is a newer version, and these are the ways on from there. */
        AVAILABLE, ALLOW, LOADING, CONFIRM, FAILED,
    }

    var step = Step.NONE
        private set

    /** The newer version, "" before one was found. */
    var version = ""
        private set
    var percent = 0
        private set

    /** Android has the APK, so “Cancel” cannot take it back any more. */
    var committed = false
        private set

    /** What went wrong, with [Step.FAILED] and [Step.UNREACHABLE]. */
    var problem = 0
        private set

    /** This process has asked already. A new one does again, also with a restored activity. */
    var looked = false
        private set

    var listener: (() -> Unit)? = null

    /** The version for which “Later” was tapped, as long as the app runs. */
    private var putOff = ""
    private var digest = ""
    private var stop = AtomicBoolean()
    private var question: Intent? = null
    private var listening = false
    private val clock = ScheduledThreadPoolExecutor(1)
    private val main = Handler(Looper.getMainLooper())

    /** Whether the start page shows the notice. */
    val noticed get() = step >= Step.AVAILABLE && version != putOff

    private fun to(next: Step) {
        step = next
        committed = false
        listener?.invoke()
    }

    /**
     * Asks for the latest release. Without `asked` it says nothing unless there is a newer one:
     * no network or a strange answer is tried again at the next start.
     */
    fun check(context: Context, asked: Boolean = false, then: () -> Unit = {}) {
        if (step in listOf(Step.CHECKING, Step.ALLOW, Step.LOADING, Step.CONFIRM)) return
        val app = context.applicationContext
        looked = true
        if (asked) {
            putOff = ""
            to(Step.CHECKING)
        }
        abandon(app)
        Thread {
            val found = runCatching { latest(app) }
            main.post {
                if (step in listOf(Step.ALLOW, Step.LOADING, Step.CONFIRM)) return@post
                val release = found.getOrNull()
                if (release != null) {
                    version = release.first
                    digest = release.second
                    to(Step.AVAILABLE)
                    then()
                } else if (asked || step == Step.CHECKING) {
                    problem = if (found.exceptionOrNull() is NotReady) R.string.update_not_ready
                        else R.string.update_unreachable
                    to(if (found.isSuccess) Step.CURRENT else Step.UNREACHABLE)
                }
            }
        }.start()
    }

    fun later() {
        putOff = version
        // Put off, it must not go on by itself once the permission is there.
        if (step == Step.ALLOW) to(Step.AVAILABLE) else listener?.invoke()
    }

    /** A call comes first: what is loading is thrown away, and can be had again afterwards. */
    fun stop(context: Context) {
        if (step != Step.LOADING && step != Step.ALLOW) return
        stop.set(true)
        // Handed over already: an installation would end the app in the middle of the call.
        if (committed) abandon(context)
        to(Step.AVAILABLE)
    }

    /** The one button: loads and installs, or shows the question of Android again. */
    fun install(activity: MainActivity) {
        putOff = ""
        val asked = question
        when {
            Call.stage.running || step == Step.LOADING -> {}
            step == Step.CONFIRM && asked != null -> activity.startActivity(asked)
            version.isEmpty() -> {}
            !activity.packageManager.canRequestPackageInstalls() -> to(Step.ALLOW)
            else -> load(activity.applicationContext, step == Step.FAILED)
        }
    }

    /** With `again`, after a failure, it asks anew: the release may have changed meanwhile. */
    private fun load(app: Context, again: Boolean) {
        var wanted = version
        var sum = digest
        val stopped = AtomicBoolean()
        stop = stopped
        percent = 0
        to(Step.LOADING)
        listen(app)
        Thread {
            val installer = app.packageManager.packageInstaller
            var id = 0
            val outcome = runCatching {
                if (again) {
                    val release = latest(app) ?: throw Gone()
                    wanted = release.first
                    sum = release.second
                    main.post {
                        version = release.first
                        digest = release.second
                        listener?.invoke()
                    }
                    // Cancelled meanwhile, it must not touch what a later try has begun.
                    if (stopped.get()) throw IOException("stopped")
                }
                abandon(app)
                id = installer.createSession(
                    PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL).apply {
                        setAppPackageName(app.packageName)
                        setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED)
                    })
                installer.openSession(id).use { session ->
                    val apk = "${Source.base(app)}/releases/download/v$wanted/amsel-$wanted.apk"
                    val read = fetch(app, apk, SystemClock.elapsedRealtime() + LOAD_LIMIT) { from ->
                        session.openWrite("amsel.apk", 0, -1).use { out ->
                            copy(from, out, stopped).also { session.fsync(out) }
                        }
                    }
                    if (read != sum) throw Damaged()
                }
            }
            main.post {
                // A call may have begun in the meantime, also while the last bytes came.
                val dropped = stopped.get() || Call.stage.running
                val failed = outcome.exceptionOrNull()
                    ?: if (dropped) null else runCatching { commit(app, id) }.exceptionOrNull()
                if (failed != null || dropped) runCatching { installer.abandonSession(id) }
                if (!dropped && failed != null) {
                    // Taken back meanwhile, there is nothing to tell.
                    if (failed is Gone) to(Step.CURRENT) else fail(when (failed) {
                        is Damaged -> R.string.update_damaged
                        is NotReady -> R.string.update_not_ready
                        else -> R.string.update_not_loaded
                    })
                } else if (dropped) {
                    if (!stopped.get()) to(Step.AVAILABLE)
                } else {
                    committed = true
                    listener?.invoke()
                }
            }
        }.start()
    }

    private class Damaged : IOException()

    /** There is a newer release, its files are not all attached yet. */
    private class NotReady : IOException()

    private class Gone : IOException()

    private fun copy(from: HttpURLConnection, out: java.io.OutputStream, stopped: AtomicBoolean): String {
        val length = from.contentLengthLong
        if (length > LARGEST) throw IOException("too large")
        val sum = MessageDigest.getInstance("SHA-256")
        val buffer = ByteArray(64 * 1024)
        var done = 0L
        from.inputStream.use { input ->
            while (true) {
                if (stopped.get()) throw IOException("stopped")
                val count = input.read(buffer)
                if (count < 0) break
                done += count
                if (done > LARGEST) throw IOException("too large")
                sum.update(buffer, 0, count)
                out.write(buffer, 0, count)
                if (length > 0) {
                    val now = (done * 100 / length).toInt()
                    if (now != percent) main.post {
                        if (!stopped.get() && step == Step.LOADING) {
                            percent = now
                            listener?.invoke()
                        }
                    }
                }
            }
        }
        if (length >= 0 && done != length) throw IOException("cut off")
        return hex(sum.digest())
    }

    private fun hex(bytes: ByteArray) = bytes.joinToString("") { "%02x".format(it) }

    private fun commit(app: Context, id: Int) {
        val answer = PendingIntent.getBroadcast(
            app, id, Intent(ANSWER).setPackage(app.packageName),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_MUTABLE)
        app.packageManager.packageInstaller.openSession(id).use { it.commit(answer.intentSender) }
    }

    private fun fail(words: Int) {
        problem = words
        to(Step.FAILED)
    }

    /** What Android says about the APK it was handed. After a success this process is gone. */
    private fun listen(app: Context) {
        if (listening) return
        listening = true
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) {
                when (intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)) {
                    PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                        val asked = intent.getParcelableExtra(Intent.EXTRA_INTENT, Intent::class.java)
                        if (asked == null || Call.stage.running) {
                            abandon(app)
                            to(Step.AVAILABLE)
                            return
                        }
                        question = asked.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                        to(Step.CONFIRM)
                        app.startActivity(question)
                    }
                    PackageInstaller.STATUS_SUCCESS -> {}
                    PackageInstaller.STATUS_FAILURE_ABORTED -> to(Step.AVAILABLE)
                    PackageInstaller.STATUS_FAILURE_STORAGE -> fail(R.string.update_no_room)
                    else -> {
                        val why = intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE).orEmpty()
                        // Signed with another key than the app.
                        fail(if (why.startsWith("INSTALL_FAILED_UPDATE_INCOMPATIBLE")) R.string.update_foreign
                            else R.string.update_refused)
                    }
                }
            }
        }
        app.registerReceiver(receiver, IntentFilter(ANSWER), Context.RECEIVER_NOT_EXPORTED)
    }

    /** Nothing stays of a download which was broken off, also by the end of the process. */
    private fun abandon(app: Context) {
        val installer = app.packageManager.packageInstaller
        installer.mySessions.forEach { runCatching { installer.abandonSession(it.sessionId) } }
    }

    /**
     * The newer version and the SHA-256 of its APK; null if there is none. [NotReady] while the
     * files of a release are not attached yet.
     */
    private fun latest(app: Context): Pair<String, String>? {
        val base = Source.base(app)
        val until = SystemClock.elapsedRealtime() + LOOK_LIMIT
        // Not the API of GitHub, which counts the requests of an address: the page of the latest
        // release forwards to its tag.
        val page = open(app, URL("$base/releases/latest"))
        val target = try {
            limited(until, page) {
                if (page.responseCode !in 300..399) throw IOException("no forwarding")
                page.getHeaderField("Location") ?: throw IOException("no forwarding")
            }
        } finally {
            page.disconnect()
        }
        val tag = URL(URL("$base/releases/latest"), target).toString()
        if (!tag.startsWith("$base/releases/tag/v")) throw IOException("no tag")
        val found = tag.removePrefix("$base/releases/tag/v")
        val own = app.packageManager.getPackageInfo(app.packageName, 0).versionName.orEmpty()
        val latest = number(found) ?: throw IOException("no version")
        val running = number(own) ?: return null
        if (latest <= running) return null
        val name = "amsel-$found.apk"
        val words = try {
            fetch(app, "$base/releases/download/v$found/$name.sha256", until) { from ->
                // Far more than the one line has.
                val text = from.inputStream.use { it.readNBytes(256) }
                String(text, Charsets.US_ASCII).trim().split(Regex("\\s+"))
            }
        } catch (_: Missing) {
            throw NotReady()
        }
        if (words.size != 2 || words[1] != name || !words[0].matches(Regex("[0-9a-f]{64}"))) {
            throw IOException("no sum")
        }
        return found to words[0]
    }

    /** As versionCode is counted in build.gradle.kts, so that 0.10.0 comes after 0.9.9. */
    private fun number(version: String): Int? {
        val parts = Regex("(\\d{1,3})\\.(\\d{1,2})\\.(\\d{1,2})").matchEntire(version) ?: return null
        val (major, minor, patch) = parts.destructured
        return major.toInt() * 10000 + minor.toInt() * 100 + patch.toInt()
    }

    private class Missing : IOException()

    private fun open(app: Context, url: URL): HttpURLConnection {
        if (!Source.allows(app, url)) throw IOException("another host")
        return (url.openConnection() as HttpURLConnection).apply {
            instanceFollowRedirects = false
            connectTimeout = 5_000
            readTimeout = 10_000
            useCaches = false
            // The usual one names the phone and its system.
            setRequestProperty("User-Agent", "Amsel")
        }
    }

    /** Breaks the connection off at `until`, also while it waits for bytes. */
    private inline fun <T> limited(until: Long, connection: HttpURLConnection, take: () -> T): T {
        val left = until - SystemClock.elapsedRealtime()
        if (left <= 0) throw IOException("too long")
        val end = clock.schedule({ connection.disconnect() }, left, TimeUnit.MILLISECONDS)
        try {
            return take()
        } finally {
            end.cancel(false)
        }
    }

    /** A file, followed to where it is kept, as long as that stays at GitHub. */
    private fun <T> fetch(app: Context, address: String, until: Long, take: (HttpURLConnection) -> T): T {
        var url = URL(address)
        repeat(5) {
            val connection = open(app, url)
            try {
                limited<Unit>(until, connection) {
                    when (connection.responseCode) {
                        200 -> return take(connection)
                        301, 302, 303, 307, 308 ->
                            url = URL(url, connection.getHeaderField("Location") ?: throw IOException("no target"))
                        404 -> throw Missing()
                        else -> throw IOException("answer ${connection.responseCode}")
                    }
                }
            } finally {
                connection.disconnect()
            }
        }
        throw IOException("forwarded too often")
    }
}
