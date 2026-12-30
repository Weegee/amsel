// SPDX-License-Identifier: GPL-3.0-or-later
package de.wg.amsel

import android.content.Context
import java.io.File

/**
 * What calls leave here: one file per call with the reports of both sides, written by the core
 * (core/src/records.rs). They stay on the phone, outside every backup, until the person shares or
 * deletes them.
 */
object Records {
    fun folder(context: Context) = File(context.noBackupFilesDir, "reports")

    private fun kept(context: Context) = context.getSharedPreferences("reports", Context.MODE_PRIVATE)

    /** On before 1.0.0 unless the person says otherwise; a choice stays through updates. */
    fun exchange(context: Context): Boolean {
        val version = context.packageManager.getPackageInfo(context.packageName, 0).versionName.orEmpty()
        return kept(context).getBoolean("exchange", version.startsWith("0."))
    }

    fun setExchange(context: Context, on: Boolean) {
        if (on == exchange(context)) return
        kept(context).edit().putBoolean("exchange", on).apply()
        // Before the first call there is none to tell.
        if (Call.stage.running) Core.command("exchange\t" + if (on) "on" else "off")
    }

    private fun files(context: Context) =
        folder(context).listFiles { file -> NAME.matches(file.name) }.orEmpty().sortedBy { it.name }

    /** All records as one list, oldest first; empty without any. */
    fun all(context: Context): String {
        val files = files(context)
        return if (files.isEmpty()) "" else files.joinToString(",\n", "[\n", "]\n") { it.readText().trim() }
    }

    fun delete(context: Context) = files(context).forEach { it.delete() }

    private val NAME = Regex("[0-9]+-[0-9a-f]{16}\\.json")
}
