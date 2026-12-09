package org.mlm.sages

import android.app.Activity
import android.content.Intent
import android.os.Bundle

class AuthCallbackActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        deliver(intent)
        finish()
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        deliver(intent)
        finish()
    }

    private fun deliver(intent: Intent?) {
        deliverCallback(intent?.data?.toString() ?: "")
    }

    companion object {
        @JvmStatic
        external fun deliverCallback(raw: String): Boolean
    }
}
