package org.mlm.sages

import android.content.Context
import androidx.core.content.FileProvider
import java.io.File
import java.util.concurrent.atomic.AtomicInteger

object NotificationMedia {
    private const val DIR = "notification-media"
    private val seq = AtomicInteger(0)

    @JvmStatic
    fun save(context: Context, bytes: ByteArray, mime: String): String? {
        if (bytes.isEmpty() || !mime.startsWith("image/")) return null
        return try {
            prune(context)
            val dir = File(context.cacheDir, DIR).apply { mkdirs() }
            val ext = when {
                mime.contains("gif") -> "gif"
                mime.contains("webp") -> "webp"
                mime.contains("png") -> "png"
                else -> "jpg"
            }
            val file = File(dir, "preview_${System.currentTimeMillis()}_${seq.incrementAndGet()}.$ext")
            file.writeBytes(bytes)
            FileProvider.getUriForFile(context, "${context.packageName}.provider", file).toString()
        } catch (e: Exception) {
            android.util.Log.w("sages-push", "could not save notification media", e)
            null
        }
    }

    @JvmStatic
    fun prune(context: Context) {
        try {
            val dir = File(context.cacheDir, DIR)
            val cutoff = System.currentTimeMillis() - 24 * 60 * 60 * 1000L
            dir.listFiles()?.forEach { if (it.lastModified() < cutoff) it.delete() }
        } catch (_: Exception) {
        }
    }
}
