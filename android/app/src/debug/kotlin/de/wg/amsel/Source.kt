// SPDX-License-Identifier: GPL-3.0-or-later
package de.wg.amsel

import android.content.Context
import java.io.File
import java.net.URL

/** For tests/app_update.py: the debug build takes its updates from the address in a file, if there is one. */
internal object Source {
    fun base(context: Context) = test(context) ?: GITHUB

    fun allows(context: Context, url: URL) =
        fromGitHub(url) || test(context)?.let { url.toString().startsWith("$it/") } == true

    private fun test(context: Context) =
        File(context.filesDir, "update-source").takeIf { it.exists() }?.readText()?.trim()
}
