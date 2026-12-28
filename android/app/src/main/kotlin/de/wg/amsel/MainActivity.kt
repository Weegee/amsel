// SPDX-License-Identifier: GPL-3.0-or-later
package de.wg.amsel

import android.app.Activity
import android.os.Bundle
import android.widget.TextView

class MainActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContentView(R.layout.main)
        val format = Core.selfTest()
        findViewById<TextView>(R.id.status).text =
            if (format > 0) getString(R.string.self_test_passed, format) else getString(R.string.self_test_failed)
    }
}
