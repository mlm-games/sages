package org.mlm.sages

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder

/**
 * Keeps the process in the foreground with the camera/microphone service types
 * while a call captures media, so Android does not cut the camera or silence
 * the microphone when the app is not visible.
 */
class CallForegroundService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val camera = intent?.getBooleanExtra(EXTRA_CAMERA, false) ?: false
        startForegroundWithType(camera)
        return START_NOT_STICKY
    }

    private fun startForegroundWithType(camera: Boolean) {
        val manager = getSystemService(NOTIFICATION_SERVICE) as NotificationManager
        if (Build.VERSION.SDK_INT >= 26) {
            manager.createNotificationChannel(
                NotificationChannel(CHANNEL_ID, "Calls", NotificationManager.IMPORTANCE_LOW)
            )
        }
        val notification = Notification.Builder(this, CHANNEL_ID)
            .setContentTitle("Call in progress")
            .setSmallIcon(android.R.drawable.ic_menu_call)
            .setOngoing(true)
            .build()
        if (Build.VERSION.SDK_INT >= 29) {
            var type = ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE
            if (camera) {
                type = type or ServiceInfo.FOREGROUND_SERVICE_TYPE_CAMERA
            }
            startForeground(NOTIFICATION_ID, notification, type)
        } else {
            @Suppress("DEPRECATION")
            startForeground(NOTIFICATION_ID, notification)
        }
    }

    companion object {
        private const val CHANNEL_ID = "sages-call-foreground"
        private const val NOTIFICATION_ID = 2
        private const val EXTRA_CAMERA = "camera"

        private var running = false
        private var camera = false

        fun start(context: Context) {
            if (running) return
            running = true
            camera = false
            post(context, false)
        }

        fun setCamera(context: Context, enabled: Boolean) {
            if (!running || camera == enabled) return
            camera = enabled
            post(context, enabled)
        }

        fun stop(context: Context) {
            if (!running) return
            running = false
            camera = false
            try {
                context.stopService(Intent(context, CallForegroundService::class.java))
            } catch (e: Exception) {
                android.util.Log.w("SagesCall", "could not stop the call service", e)
            }
        }

        private fun post(context: Context, cameraEnabled: Boolean) {
            try {
                val intent = Intent(context, CallForegroundService::class.java)
                intent.putExtra(EXTRA_CAMERA, cameraEnabled)
                context.startForegroundService(intent)
            } catch (e: Exception) {
                running = false
                camera = false
                android.util.Log.w("SagesCall", "could not start the call service", e)
            }
        }
    }
}
