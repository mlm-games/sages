package org.mlm.sages

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.PowerManager
import java.util.concurrent.atomic.AtomicInteger

class FetchPushForegroundService : Service() {
    private var wakeLock: PowerManager.WakeLock? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val manager = getSystemService(NOTIFICATION_SERVICE) as NotificationManager
        if (Build.VERSION.SDK_INT >= 26) {
            manager.createNotificationChannel(
                NotificationChannel(CHANNEL_ID, "Syncing messages", NotificationManager.IMPORTANCE_LOW)
            )
        }
        val notification = Notification.Builder(this, CHANNEL_ID)
            .setContentTitle("Syncing messages")
            .setSmallIcon(android.R.drawable.stat_notify_sync)
            .setOngoing(true)
            .build()
        try {
            if (Build.VERSION.SDK_INT >= 34) {
                startForeground(
                    NOTIFICATION_ID,
                    notification,
                    ServiceInfo.FOREGROUND_SERVICE_TYPE_SHORT_SERVICE
                )
            } else {
                @Suppress("DEPRECATION")
                startForeground(NOTIFICATION_ID, notification)
            }
        } catch (e: Exception) {
            android.util.Log.w(TAG, "could not start push foreground service", e)
        }
        val power = getSystemService(POWER_SERVICE) as PowerManager
        wakeLock = power.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "sages:fetch-push").apply {
            setReferenceCounted(false)
            acquire(WAKE_LOCK_MS)
        }
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        wakeLock?.let { if (it.isHeld) it.release() }
        wakeLock = null
        super.onDestroy()
    }

    companion object {
        private const val TAG = "sages-push"
        private const val CHANNEL_ID = "sages-fetch-push"
        private const val NOTIFICATION_ID = 7
        private const val WAKE_LOCK_MS = 60_000L
        private const val RELEASE_GRACE_MS = 30_000L
        private const val WORK_GRACE_MS = 25_000L

        private val inFlight = AtomicInteger(0)
        private val handler = Handler(Looper.getMainLooper())
        private var pendingStop: Runnable? = null

        fun acquire(context: Context): Boolean {
            pendingStop?.let { handler.removeCallbacks(it) }
            pendingStop = null
            val power = context.getSystemService(POWER_SERVICE) as PowerManager
            if (power.isInteractive) return false
            inFlight.incrementAndGet()
            return try {
                val intent = Intent(context, FetchPushForegroundService::class.java)
                if (Build.VERSION.SDK_INT >= 26) {
                    context.startForegroundService(intent)
                } else {
                    context.startService(intent)
                }
                true
            } catch (e: Exception) {
                inFlight.decrementAndGet()
                android.util.Log.w(TAG, "could not start fetch push service", e)
                false
            }
        }

        fun releaseAfterWork(context: Context) {
            handler.postDelayed({ release(context) }, WORK_GRACE_MS)
        }

        private fun release(context: Context) {
            synchronized(this) {
                if (inFlight.get() <= 0) return
                if (inFlight.decrementAndGet() > 0) return
            }
            pendingStop?.let { handler.removeCallbacks(it) }
            val stop = Runnable {
                pendingStop = null
                if (inFlight.get() == 0) {
                    try {
                        context.stopService(Intent(context, FetchPushForegroundService::class.java))
                    } catch (_: Exception) {
                    }
                }
            }
            pendingStop = stop
            handler.postDelayed(stop, RELEASE_GRACE_MS)
        }
    }
}
