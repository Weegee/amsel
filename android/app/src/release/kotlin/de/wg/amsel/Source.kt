// SPDX-License-Identifier: GPL-3.0-or-later
package de.wg.amsel

import android.content.Context
import java.net.URL

/** Where the updates come from. Fixed here: nothing on the device can point a release build elsewhere. */
internal object Source {
    fun base(context: Context) = GITHUB

    /** Only HTTPS, and only hosts of GitHub, also for where a download is forwarded to. */
    fun allows(context: Context, url: URL) = fromGitHub(url)
}
