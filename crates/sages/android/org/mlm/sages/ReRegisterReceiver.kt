package org.mlm.sages

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.util.Log
import org.unifiedpush.android.connector.UnifiedPush
import rust.rlobkit.RlobKitMainActivity
import rust.rlobkit.UnifiedPushBridge

class ReRegisterReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != Intent.ACTION_BOOT_COMPLETED &&
            intent.action != Intent.ACTION_MY_PACKAGE_REPLACED
        ) {
            return
        }
        val saved = UnifiedPush.getSavedDistributor(context)
        val distributors = UnifiedPush.getDistributors(context)
        val distributor = when {
            !saved.isNullOrBlank() && distributors.contains(saved) -> saved
            distributors.size == 1 -> distributors.first().also {
                UnifiedPush.saveDistributor(context, it)
            }
            else -> {
                Log.w(TAG, "cannot re-register: ${distributors.size} distributors, none saved")
                return
            }
        }
        Log.i(TAG, "re-registering with $distributor on ${intent.action}")
        RlobKitMainActivity.ensureNativeLibrary(context)
        UnifiedPush.register(context, "default")
        val endpoint = UnifiedPushBridge.endpoint(context)
        if (endpoint.isNotBlank()) {
            BackgroundPush.onEndpoint(endpoint, context)
        }
    }

    companion object {
        private const val TAG = "sages-push"
    }
}
