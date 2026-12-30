// SPDX-License-Identifier: GPL-3.0-or-later
package de.wg.amsel

import android.content.ClipData
import android.content.ContentProvider
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.database.MatrixCursor
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.provider.OpenableColumns
import java.io.File
import java.io.FileNotFoundException

/**
 * Hands the report or the log to the app the person chooses under “Share”, and to no other: the
 * right to read goes with that one message.
 */
class Shared : ContentProvider() {
    private fun file(uri: Uri): File {
        val name = uri.lastPathSegment
        if (name != REPORT && name != LOG && name != RECORDS) throw FileNotFoundException()
        return File(folder(context!!), name)
    }

    override fun onCreate() = true

    override fun getType(uri: Uri) = TYPE

    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor {
        if (mode != "r") throw FileNotFoundException()
        return ParcelFileDescriptor.open(file(uri), ParcelFileDescriptor.MODE_READ_ONLY)
    }

    override fun query(uri: Uri, columns: Array<out String>?, where: String?, args: Array<out String>?, order: String?) =
        MatrixCursor(arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE)).apply {
            val file = file(uri)
            addRow(arrayOf<Any>(file.name, file.length()))
        }

    override fun insert(uri: Uri, values: ContentValues?): Uri? = null

    override fun update(uri: Uri, values: ContentValues?, where: String?, args: Array<out String>?) = 0

    override fun delete(uri: Uri, where: String?, args: Array<out String>?) = 0

    companion object {
        const val REPORT = "amsel-report.json"
        const val LOG = "amsel-log.jsonl"
        const val RECORDS = "amsel-call-reports.json"
        private const val TYPE = "application/json"

        private fun folder(context: Context) = File(context.cacheDir, "share")

        /** Opens Android’s “Share” with these words as a file. Nothing leaves before an app is chosen. */
        fun send(context: Context, name: String, words: String) {
            val file = File(folder(context).apply { mkdirs() }, name)
            file.writeText(words)
            val uri = Uri.parse("content://${context.packageName}.share/$name")
            val send = Intent(Intent.ACTION_SEND).setType(TYPE).putExtra(Intent.EXTRA_STREAM, uri)
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            send.clipData = ClipData.newRawUri(name, uri)
            Call.seen("shared\t$name\t${words.trim().replace('\n', ' ')}")
            context.startActivity(Intent.createChooser(send, null))
        }
    }
}
