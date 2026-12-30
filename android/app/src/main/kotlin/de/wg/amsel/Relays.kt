// SPDX-License-Identifier: GPL-3.0-or-later
package de.wg.amsel

import android.Manifest.permission.ACCESS_LOCAL_NETWORK
import android.content.Context
import android.content.pm.PackageManager.PERMISSION_GRANTED
import android.net.ConnectivityManager
import android.net.NetworkCapabilities.NET_CAPABILITY_NOT_VPN
import android.os.Build
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import java.io.IOException
import java.net.NetworkInterface
import java.net.URL
import java.security.GeneralSecurityException
import java.security.KeyStore
import java.security.ProviderException
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import javax.net.ssl.HttpsURLConnection

/** A server the person has set up. The kind is a word of the core: amsel, turn, stun or cloudflare. */
data class Server(val kind: String, val name: String) {
    val secret get() = kind == "turn" || kind == "cloudflare"
}

/**
 * How guests from outside get in, as the settings keep it: the own servers, the first ones first, and
 * whether only these are asked. A key is encrypted with one which never leaves the keystore of
 * Android, and is written neither to a log nor into a report.
 */
class Relays(private val context: Context) {
    private val kept = context.getSharedPreferences("relays", Context.MODE_PRIVATE)

    var only: Boolean
        get() = kept.getBoolean("only", false)
        set(value) = kept.edit().putBoolean("only", value).apply()

    val list: List<Server>
        get() = kept.getString("list", "").orEmpty().lines().mapNotNull { line ->
            line.split('\t').takeIf { it.size == 2 }?.let { Server(it[0], it[1]) }
        }

    private fun text(list: List<Server>) = list.joinToString("\n") { "${it.kind}\t${it.name}" }

    private fun place(server: Server) = "key ${server.kind} ${server.name}"

    /** Keeps a server and its key, at this place of the list or as the last one. */
    fun put(server: Server, key: String?, at: Int = Int.MAX_VALUE): Boolean {
        val sealed = if (key == null) null else seal(server, key) ?: return false
        val rest = list - server
        val now = rest.toMutableList().apply { add(at.coerceIn(0, rest.size), server) }
        return kept.edit().putString("list", text(now)).run {
            if (sealed != null) putString(place(server), sealed)
            commit()
        }
    }

    fun remove(server: Server) =
        kept.edit().putString("list", text(list - server)).remove(place(server)).commit()

    private fun master(): SecretKey {
        val store = KeyStore.getInstance(STORE).apply { load(null) }
        (store.getKey(NAME, null) as? SecretKey)?.let { return it }
        val use = KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, STORE).run {
            init(
                KeyGenParameterSpec.Builder(NAME, use).setKeySize(256)
                    .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                    .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE).build()
            )
            generateKey()
        }
    }

    /** What the keystore does, or null if it refuses. */
    private fun <T> tried(work: () -> T): T? = try {
        work()
    } catch (_: GeneralSecurityException) {
        null
    } catch (_: ProviderException) {
        null
    } catch (_: IOException) {
        null
    }

    /** The key is bound to its server: it opens for no other one. */
    private fun seal(server: Server, key: String) = tried {
        val cipher = Cipher.getInstance(CIPHER).apply { init(Cipher.ENCRYPT_MODE, master()) }
        cipher.updateAAD(place(server).toByteArray())
        Base64.encodeToString(cipher.iv + cipher.doFinal(key.toByteArray()), Base64.NO_WRAP)
    }

    fun key(server: Server): String? = tried {
        val sealed = Base64.decode(kept.getString(place(server), null) ?: return@tried null, Base64.NO_WRAP)
        if (sealed.size <= IV) return@tried null
        val cipher = Cipher.getInstance(CIPHER)
        cipher.init(Cipher.DECRYPT_MODE, master(), GCMParameterSpec(128, sealed, 0, IV))
        cipher.updateAAD(place(server).toByteArray())
        String(cipher.doFinal(sealed, IV, sealed.size - IV))
    }

    /** One server as the core reads it, see `server` in outside.rs. May ask Cloudflare, so not on the main thread. */
    fun line(server: Server, key: String? = key(server)): String {
        val access = when {
            key == null -> ""
            server.kind == "cloudflare" -> cloudflare(server.name, key)
            else -> key
        }
        return "${server.kind}\t${server.name}\t$access"
    }

    /** Whether public servers may help, for a guest the only question: its other ways are in the link. */
    fun public() = if (only) "" else "public"

    /** Everything which may help the next call, a line each, see `plan` in outside.rs. */
    fun ways(): String {
        return (listOf(public()) + routers() + list.map { line(it) }).joinToString("\n")
    }

    /**
     * The routers of this network, which only the system knows. None with a VPN: they would open a
     * port of the connection the VPN hides.
     */
    private fun routers(): List<String> {
        if (Build.VERSION.SDK_INT >= 37 && context.checkSelfPermission(ACCESS_LOCAL_NETWORK) != PERMISSION_GRANTED) {
            return emptyList()
        }
        val manager = context.getSystemService(ConnectivityManager::class.java)
        val network = manager.activeNetwork ?: return emptyList()
        if (manager.getNetworkCapabilities(network)?.hasCapability(NET_CAPABILITY_NOT_VPN) != true) return emptyList()
        val routes = manager.getLinkProperties(network)?.routes.orEmpty().filter { it.isDefaultRoute && it.hasGateway() }
        return routes.mapNotNull { route ->
            val address = route.gateway?.hostAddress?.substringBefore('%') ?: return@mapNotNull null
            val number = tried { route.`interface`?.let(NetworkInterface::getByName)?.index } ?: 0
            "router\t$address\t$number"
        }
    }

    /** What Cloudflare answers to the lasting key: the status, 0 for none, and the text in one line. */
    private fun cloudflare(id: String, token: String): String {
        val (address, body) = Core.cloudflare(id, token)?.split('\n') ?: return "401 "
        return try {
            val asked = URL(address).openConnection() as HttpsURLConnection
            asked.connectTimeout = PATIENCE
            asked.readTimeout = PATIENCE
            // The token goes to this host and no other one.
            asked.instanceFollowRedirects = false
            asked.requestMethod = "POST"
            asked.doOutput = true
            asked.setRequestProperty("Authorization", "Bearer $token")
            asked.setRequestProperty("Content-Type", "application/json")
            asked.outputStream.use { it.write(body.toByteArray()) }
            val status = asked.responseCode
            val text = if (status in 200..299) asked.inputStream.use { String(it.readNBytes(LONGEST)) } else ""
            asked.disconnect()
            "$status ${text.replace(Regex("\\s+"), " ")}"
        } catch (_: IOException) {
            "0 "
        }
    }

    private companion object {
        const val STORE = "AndroidKeyStore"
        const val NAME = "relays"
        const val CIPHER = "AES/GCM/NoPadding"
        const val IV = 12
        const val PATIENCE = 4000
        const val LONGEST = 65536
    }
}
