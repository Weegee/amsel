// SPDX-License-Identifier: GPL-3.0-or-later
package de.wg.amsel

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import java.io.File
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * The contacts, in one file sealed with a key which never leaves the Android Keystore. The file is
 * outside the backup, and nothing here is ever logged: it holds keys and names.
 */
object Book {
    /** `keys` is the text of the core for one contact, see core/src/contact.rs. */
    class Contacts(val port: Int, val me: String, val all: Map<String, String>) {
        /** The argument `contacts` of `Core.run`. */
        fun lines() = all.entries.joinToString("\n") { "${it.key}\t${it.value}" }
    }

    private const val KEY = "contacts"
    private const val IV = 12

    private fun file(context: Context) = File(context.noBackupFilesDir, "contacts")

    private fun key(): SecretKey {
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (store.getKey(KEY, null) as SecretKey?)?.let { return it }
        val spec = KeyGenParameterSpec.Builder(KEY, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .build()
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
            .apply { init(spec) }.generateKey()
    }

    /** Null if there is a file which cannot be read: then nothing may be written over it. */
    @Synchronized
    fun load(context: Context): Contacts? = runCatching {
        val file = file(context)
        if (!file.exists()) return Contacts(0, "", emptyMap())
        val sealed = file.readBytes()
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, sealed, 0, IV))
        val rows = String(cipher.doFinal(sealed, IV, sealed.size - IV)).split('\n').map { it.split('\t', limit = 3) }
        fun value(word: String) = rows.firstOrNull { it[0] == word }?.getOrNull(1).orEmpty()
        val all = rows.filter { it[0] == "contact" && it.size == 3 }.associate { it[1] to it[2] }
        Contacts(value("port").toIntOrNull() ?: 0, value("me"), all)
    }.getOrNull()

    /** Changes the contacts and says whether that is stored. */
    @Synchronized
    fun change(context: Context, changed: (Contacts) -> Contacts): Boolean = runCatching {
        val next = changed(load(context) ?: return false)
        val rows = listOf("port\t${next.port}", "me\t${next.me}") +
            next.all.map { "contact\t${it.key}\t${it.value}" }
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, key())
        val sealed = cipher.iv + cipher.doFinal(rows.joinToString("\n").toByteArray())
        val file = file(context)
        val half = File(file.path + ".new")
        half.outputStream().use {
            it.write(sealed)
            it.fd.sync()
        }
        half.renameTo(file)
    }.getOrDefault(false)
}
