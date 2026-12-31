package org.mlm.sages

import android.content.Context
import android.util.Log
import org.unifiedpush.android.connector.FailedReason
import org.unifiedpush.android.connector.PushService
import org.unifiedpush.android.connector.data.PushEndpoint
import org.unifiedpush.android.connector.data.PushMessage
import rust.rlobkit.RlobKitMainActivity
import rust.rlobkit.UnifiedPushBridge

class SagesPushService : PushService() {
    override fun onMessage(message: PushMessage, instance: String) {
        Log.i(TAG, "onMessage instance=$instance bytes=${message.content.size}")
        val held = FetchPushForegroundServiceManager.acquire(applicationContext)
        try {
            RlobKitMainActivity.ensureNativeLibrary(applicationContext)
            BackgroundPush.onMessage(message.content, applicationContext)
        } catch (t: Throwable) {
            Log.w(TAG, "notification delivery failed", t)
        } finally {
            if (held) FetchPushForegroundServiceManager.releaseAfterWork(applicationContext)
        }
    }

    override fun onNewEndpoint(endpoint: PushEndpoint, instance: String) {
        Log.i(TAG, "onNewEndpoint instance=$instance")
        RlobKitMainActivity.ensureNativeLibrary(applicationContext)
        try {
            UnifiedPushBridge.saveEndpoint(applicationContext, endpoint.url)
        } catch (t: Throwable) {
            Log.w(TAG, "saving endpoint failed", t)
        }
        try {
            BackgroundPush.onEndpoint(endpoint.url, applicationContext)
        } catch (t: Throwable) {
            Log.w(TAG, "endpoint registration failed", t)
        }
    }

    override fun onRegistrationFailed(reason: FailedReason, instance: String) {
        Log.w(TAG, "registration failed for $instance: $reason")
    }

    override fun onUnregistered(instance: String) {
        Log.i(TAG, "unregistered for $instance")
    }

    companion object {
        private const val TAG = "sages-push"
    }
}

object BackgroundPush {
    @JvmStatic
    fun onMessage(message: ByteArray, context: Context): Boolean = nativeOnMessage(message, context)

    @JvmStatic
    fun onEndpoint(endpoint: String, context: Context): Boolean = nativeOnEndpoint(endpoint, context)

    @JvmStatic
    private external fun nativeOnMessage(message: ByteArray, context: Context): Boolean

    @JvmStatic
    private external fun nativeOnEndpoint(endpoint: String, context: Context): Boolean
}
