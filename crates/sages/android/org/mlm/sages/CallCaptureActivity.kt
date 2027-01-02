package org.mlm.sages

import android.Manifest
import android.app.Activity
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.graphics.ImageFormat
import android.graphics.PixelFormat
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.hardware.display.DisplayManager
import android.hardware.display.VirtualDisplay
import android.media.ImageReader
import android.media.projection.MediaProjection
import android.media.projection.MediaProjectionManager
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.HandlerThread
import android.os.IBinder
import android.util.Size
import android.view.Surface
import android.view.WindowManager
import java.nio.ByteBuffer
import java.nio.ByteOrder

class CallCaptureActivity : Activity() {

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val id = intent.getLongExtra(EXTRA_ID, NO_ID)
        val source = intent.getIntExtra(EXTRA_SOURCE, SOURCE_MICROPHONE)
        if (id == NO_ID) {
            finish()
            return
        }
        if (source == SOURCE_SCREEN_SHARE) {
            val manager = getSystemService(MEDIA_PROJECTION_SERVICE) as MediaProjectionManager
            startActivityForResult(manager.createScreenCaptureIntent(), REQUEST_PROJECTION)
        } else {
            val permission = if (source == SOURCE_CAMERA) {
                Manifest.permission.CAMERA
            } else {
                Manifest.permission.RECORD_AUDIO
            }
            requestPermissions(arrayOf(permission), REQUEST_PERMISSION)
        }
    }

    override fun onRequestPermissionsResult(
        requestCode: Int,
        permissions: Array<out String>,
        grantResults: IntArray,
    ) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (requestCode != REQUEST_PERMISSION) {
            finish()
            return
        }
        val id = intent.getLongExtra(EXTRA_ID, NO_ID)
        val source = intent.getIntExtra(EXTRA_SOURCE, SOURCE_MICROPHONE)
        val granted = grantResults.isNotEmpty() && grantResults[0] == PackageManager.PERMISSION_GRANTED
        if (id != NO_ID) {
            if (granted) {
                CallCaptureEngine.enableSource(this, id, source)
            } else {
                CallCaptureEngine.notify(id, source, false)
            }
        }
        finish()
    }

    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode != REQUEST_PROJECTION) {
            finish()
            return
        }
        val id = intent.getLongExtra(EXTRA_ID, NO_ID)
        if (resultCode == RESULT_OK && data != null && id != NO_ID) {
            val service = Intent(this, CallProjectionService::class.java).apply {
                putExtra(EXTRA_ID, id)
                putExtra(EXTRA_RESULT_CODE, resultCode)
                putExtra(EXTRA_RESULT_DATA, data)
            }
            startForegroundService(service)
        } else if (id != NO_ID) {
            CallCaptureEngine.notify(id, SOURCE_SCREEN_SHARE, false)
        }
        finish()
    }

    companion object {
        const val EXTRA_ID = "id"
        const val EXTRA_SOURCE = "source"
        const val EXTRA_RESULT_CODE = "result_code"
        const val EXTRA_RESULT_DATA = "result_data"
        const val NO_ID = Long.MIN_VALUE
        const val SOURCE_MICROPHONE = 0
        const val SOURCE_CAMERA = 1
        const val SOURCE_SCREEN_SHARE = 2
        private const val REQUEST_PERMISSION = 4101
        private const val REQUEST_PROJECTION = 4102

        @JvmStatic
        external fun nativeInitialize(context: Context): Boolean

        @JvmStatic
        external fun nativeActive(id: Long): Boolean

        @JvmStatic
        external fun nativeMedia(id: Long, source: Int, enabled: Boolean)

        @JvmStatic
        external fun nativeVideo(
            id: Long,
            source: Int,
            width: Int,
            height: Int,
            rotation: Int,
            timestampNs: Long,
            y: ByteBuffer,
            yStride: Int,
            u: ByteBuffer,
            uStride: Int,
            v: ByteBuffer,
            vStride: Int,
        )

        @JvmStatic
        fun initialize(context: Context): Boolean {
            return nativeInitialize(context)
        }

        @JvmStatic
        fun change(context: Context, id: Long, source: Int, enabled: Boolean) {
            CallCaptureEngine.change(context, id, source, enabled)
        }

        @JvmStatic
        fun stopAll(context: Context, id: Long) {
            CallCaptureEngine.stopAll(context, id)
        }
    }
}

private object CallCaptureEngine {

    @Volatile
    private var activeId: Long = CallCaptureActivity.NO_ID

    private val lock = Any()
    private var cameraThread: HandlerThread? = null
    private var cameraDevice: CameraDevice? = null
    private var session: CameraCaptureSession? = null
    private var reader: ImageReader? = null
    private var cameraOn = false
    private var cameraGeneration = 0
    private var screenOn = false

    fun change(context: Context, id: Long, source: Int, enabled: Boolean) {
        if (!enabled) {
            if (source == CallCaptureActivity.SOURCE_CAMERA) {
                CallForegroundService.setCamera(context, false)
            }
            stopSource(context, source)
            notify(id, source, false)
            return
        }
        when (source) {
            CallCaptureActivity.SOURCE_MICROPHONE -> {
                if (hasPermission(context, Manifest.permission.RECORD_AUDIO)) {
                    enableSource(context, id, source)
                } else {
                    launchConsent(context, id, source)
                }
            }
            CallCaptureActivity.SOURCE_CAMERA -> {
                if (hasPermission(context, Manifest.permission.CAMERA)) {
                    enableSource(context, id, source)
                } else {
                    launchConsent(context, id, source)
                }
            }
            else -> launchConsent(context, id, source)
        }
    }

    fun enableSource(context: Context, id: Long, source: Int) {
        if (activeId != CallCaptureActivity.NO_ID && activeId != id) return
        activeId = id
        when (source) {
            CallCaptureActivity.SOURCE_MICROPHONE -> {
                CallForegroundService.start(context)
                notify(id, source, true)
            }
            CallCaptureActivity.SOURCE_CAMERA -> {
                CallForegroundService.start(context)
                CallForegroundService.setCamera(context, true)
                synchronized(lock) {
                    if (cameraOn) return
                    cameraOn = true
                }
                notify(id, source, true)
                startCamera(context.applicationContext, id)
            }
        }
    }

    fun stopAll(context: Context, id: Long) {
        if (activeId != id) return
        activeId = CallCaptureActivity.NO_ID
        stopCamera()
        CallForegroundService.stop(context)
        context.stopService(Intent(context, CallProjectionService::class.java))
    }

    fun noteScreenStarted() {
        synchronized(lock) { screenOn = true }
    }

    fun noteScreenStopped(id: Long) {
        val wasOn = synchronized(lock) {
            val was = screenOn
            screenOn = false
            was
        }
        if (wasOn) {
            notify(id, CallCaptureActivity.SOURCE_SCREEN_SHARE, false)
        }
    }

    fun notify(id: Long, source: Int, enabled: Boolean) {
        if (activeId == id && CallCaptureActivity.nativeActive(id)) {
            CallCaptureActivity.nativeMedia(id, source, enabled)
        }
    }

    private fun stopSource(context: Context, source: Int) {
        when (source) {
            CallCaptureActivity.SOURCE_CAMERA -> stopCamera()
            CallCaptureActivity.SOURCE_SCREEN_SHARE -> {
                context.stopService(Intent(context, CallProjectionService::class.java))
            }
        }
    }

    private fun hasPermission(context: Context, permission: String): Boolean {
        return context.checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED
    }

    private fun launchConsent(context: Context, id: Long, source: Int) {
        val intent = Intent(context, CallCaptureActivity::class.java).apply {
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            putExtra(CallCaptureActivity.EXTRA_ID, id)
            putExtra(CallCaptureActivity.EXTRA_SOURCE, source)
        }
        context.startActivity(intent)
    }

    private fun startCamera(context: Context, id: Long) {
        val generation = synchronized(lock) {
            cameraGeneration++
            cameraGeneration
        }
        val manager = context.getSystemService(Context.CAMERA_SERVICE) as CameraManager
        val cameraId = pickCamera(manager)
        if (cameraId == null) {
            notifyCameraFailed(id, generation)
            return
        }
        val characteristics = manager.getCameraCharacteristics(cameraId)
        val map = characteristics.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP)
        val sizes = map?.getOutputSizes(ImageFormat.YUV_420_888).orEmpty()
        if (sizes.isEmpty()) {
            notifyCameraFailed(id, generation)
            return
        }
        val size = pickSize(sizes.toList())
        val sensorOrientation = characteristics.get(CameraCharacteristics.SENSOR_ORIENTATION) ?: 0
        val facing = characteristics.get(CameraCharacteristics.LENS_FACING) ?: CameraCharacteristics.LENS_FACING_FRONT
        val thread = HandlerThread("sages-call-camera").apply { start() }
        val handler = Handler(thread.looper)
        val newReader = ImageReader.newInstance(size.width, size.height, ImageFormat.YUV_420_888, 4)
        var uBuffer: ByteBuffer? = null
        var vBuffer: ByteBuffer? = null
        newReader.setOnImageAvailableListener({ reader ->
            val image = try {
                reader.acquireLatestImage()
            } catch (e: Exception) {
                null
            } ?: return@setOnImageAvailableListener
            try {
                if (!CallCaptureActivity.nativeActive(id)) {
                    stopSource(context, CallCaptureActivity.SOURCE_CAMERA)
                    return@setOnImageAvailableListener
                }
                if (generation != synchronized(lock) { cameraGeneration }) {
                    return@setOnImageAvailableListener
                }
                val chromaWidth = (image.width + 1) / 2
                val chromaHeight = (image.height + 1) / 2
                val tightU = repackChroma(image.planes[1], chromaWidth, chromaHeight, uBuffer)
                uBuffer = tightU.second
                val tightV = repackChroma(image.planes[2], chromaWidth, chromaHeight, vBuffer)
                vBuffer = tightV.second
                val yPlane = image.planes[0]
                val rotation = rotationDegrees(context, sensorOrientation, facing)
                CallCaptureActivity.nativeVideo(
                    id,
                    CallCaptureActivity.SOURCE_CAMERA,
                    image.width,
                    image.height,
                    rotation,
                    image.timestamp,
                    directDuplicate(yPlane.buffer),
                    yPlane.rowStride,
                    tightU.first,
                    chromaWidth,
                    tightV.first,
                    chromaWidth,
                )
            } finally {
                image.close()
            }
        }, handler)
        synchronized(lock) {
            cameraThread = thread
            reader = newReader
        }
        try {
            manager.openCamera(cameraId, object : CameraDevice.StateCallback() {
                override fun onOpened(device: CameraDevice) {
                    try {
                        synchronized(lock) {
                            if (!cameraOn) {
                                device.close()
                                return
                            }
                            cameraDevice = device
                        }
                        val request = device.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW).apply {
                            addTarget(newReader.surface)
                        }
                        @Suppress("DEPRECATION")
                        device.createCaptureSession(listOf(newReader.surface), object : CameraCaptureSession.StateCallback() {
                            override fun onConfigured(captureSession: CameraCaptureSession) {
                                synchronized(lock) {
                                    if (!cameraOn || cameraDevice !== device) {
                                        captureSession.close()
                                        return
                                    }
                                    session = captureSession
                                }
                                try {
                                    captureSession.setRepeatingRequest(request.build(), null, handler)
                                } catch (e: Exception) {
                                    notifyCameraFailed(id, generation)
                                }
                            }

                            override fun onConfigureFailed(captureSession: CameraCaptureSession) {
                                notifyCameraFailed(id, generation)
                            }
                        }, handler)
                    } catch (e: Exception) {
                        notifyCameraFailed(id, generation)
                    }
                }

                override fun onDisconnected(device: CameraDevice) {
                    device.close()
                    notifyCameraFailed(id, generation)
                }

                override fun onError(device: CameraDevice, error: Int) {
                    device.close()
                    notifyCameraFailed(id, generation)
                }
            }, handler)
        } catch (e: Exception) {
            notifyCameraFailed(id, generation)
        }
    }

    private fun notifyCameraFailed(id: Long, generation: Int) {
        synchronized(lock) {
            if (generation != cameraGeneration) return
        }
        stopCamera()
        notify(id, CallCaptureActivity.SOURCE_CAMERA, false)
    }

    private fun stopCamera() {
        synchronized(lock) {
            cameraOn = false
            cameraGeneration++
        }
        closeCamera()
    }

    private fun pickCamera(manager: CameraManager): String? {
        var fallback: String? = null
        for (id in manager.cameraIdList) {
            val characteristics = manager.getCameraCharacteristics(id)
            val facing = characteristics.get(CameraCharacteristics.LENS_FACING)
            if (facing == CameraCharacteristics.LENS_FACING_FRONT) return id
            if (fallback == null) fallback = id
        }
        return fallback
    }

    private fun pickSize(sizes: List<Size>): Size {
        val targetPixels = 1280 * 720
        var best: Size? = null
        var bestScore = Long.MAX_VALUE
        for (size in sizes) {
            val pixels = size.width.toLong() * size.height.toLong()
            val within = size.width <= 1280 && size.height <= 720
            val score = kotlin.math.abs(pixels - targetPixels) + if (within) 0 else Long.MAX_VALUE / 4
            if (score < bestScore) {
                bestScore = score
                best = size
            }
        }
        return best ?: sizes.first()
    }

    private fun rotationDegrees(context: Context, sensorOrientation: Int, facing: Int): Int {
        val windowManager = context.getSystemService(Context.WINDOW_SERVICE) as WindowManager
        @Suppress("DEPRECATION")
        val displayRotation = when (windowManager.defaultDisplay.rotation) {
            Surface.ROTATION_90 -> 90
            Surface.ROTATION_180 -> 180
            Surface.ROTATION_270 -> 270
            else -> 0
        }
        return if (facing == CameraCharacteristics.LENS_FACING_FRONT) {
            (sensorOrientation + displayRotation) % 360
        } else {
            (sensorOrientation - displayRotation + 360) % 360
        }
    }

    private fun directDuplicate(buffer: ByteBuffer): ByteBuffer {
        val duplicate = buffer.duplicate()
        duplicate.clear()
        return duplicate
    }

    private fun repackChroma(
        plane: android.media.Image.Plane,
        cols: Int,
        rows: Int,
        reuse: ByteBuffer?,
    ): Pair<ByteBuffer, ByteBuffer> {
        if (plane.pixelStride == 1 && plane.rowStride == cols) {
            val direct = directDuplicate(plane.buffer)
            return direct to direct
        }
        val buffer = reuse?.takeIf { it.capacity() >= cols * rows } ?: ByteBuffer.allocateDirect(cols * rows).order(ByteOrder.nativeOrder())
        buffer.clear()
        val source = plane.buffer
        val rowBytes = plane.rowStride
        val pixelStride = plane.pixelStride
        val bytes = ByteArray(cols)
        for (row in 0 until rows) {
            val rowStart = row * rowBytes
            for (col in 0 until cols) {
                val index = rowStart + col * pixelStride
                bytes[col] = if (index < source.capacity()) source.get(index) else 0
            }
            buffer.put(bytes)
        }
        buffer.clear()
        return buffer to buffer
    }

    private fun closeCamera() {
        synchronized(lock) {
            try {
                session?.stopRepeating()
            } catch (e: Exception) {
            }
            session?.close()
            session = null
            cameraDevice?.close()
            cameraDevice = null
            reader?.close()
            reader = null
            cameraThread?.quitSafely()
            cameraThread = null
        }
    }
}

class CallProjectionService : Service() {

    private var projection: MediaProjection? = null
    private var display: VirtualDisplay? = null
    private var reader: ImageReader? = null
    private var callId: Long = CallCaptureActivity.NO_ID
    private var yBuffer: ByteBuffer? = null
    private var uBuffer: ByteBuffer? = null
    private var vBuffer: ByteBuffer? = null
    private var screenThread: android.os.HandlerThread? = null
    private var lastFrameNs: Long = 0L

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        callId = intent?.getLongExtra(CallCaptureActivity.EXTRA_ID, CallCaptureActivity.NO_ID)
            ?: CallCaptureActivity.NO_ID
        val resultCode = intent?.getIntExtra(CallCaptureActivity.EXTRA_RESULT_CODE, 0) ?: 0
        @Suppress("DEPRECATION")
        val data = if (Build.VERSION.SDK_INT >= 33) {
            intent?.getParcelableExtra(CallCaptureActivity.EXTRA_RESULT_DATA, Intent::class.java)
        } else {
            intent?.getParcelableExtra(CallCaptureActivity.EXTRA_RESULT_DATA)
        }
        if (callId == CallCaptureActivity.NO_ID || data == null) {
            stopSelf()
            return START_NOT_STICKY
        }
        startForegroundNotification()
        display?.release()
        display = null
        reader?.close()
        reader = null
        projection?.stop()
        projection = null
        val manager = getSystemService(MEDIA_PROJECTION_SERVICE) as MediaProjectionManager
        val newProjection = try {
            manager.getMediaProjection(resultCode, data)
        } catch (e: Exception) {
            null
        }
        if (newProjection == null) {
            stopSelf()
            return START_NOT_STICKY
        }
        projection = newProjection
        newProjection.registerCallback(object : MediaProjection.Callback() {
            override fun onStop() {
                CallCaptureEngine.noteScreenStopped(callId)
                stopSelf()
            }
        }, null)
        val metrics = resources.displayMetrics
        val scale = minOf(
            1280.0 / maxOf(metrics.widthPixels, 1),
            1280.0 / maxOf(metrics.heightPixels, 1),
            1.0,
        )
        val width = ((metrics.widthPixels * scale).toInt() and -2).coerceAtLeast(2)
        val height = ((metrics.heightPixels * scale).toInt() and -2).coerceAtLeast(2)
        val density = (metrics.densityDpi * scale).toInt().coerceAtLeast(72)
        screenThread?.quitSafely()
        val thread = android.os.HandlerThread("sages-call-screen").apply { start() }
        screenThread = thread
        val handler = Handler(thread.looper)
        val newReader = ImageReader.newInstance(width, height, PixelFormat.RGBA_8888, 4)
        reader = newReader
        newReader.setOnImageAvailableListener({ pending ->
            val image = try {
                pending.acquireLatestImage()
            } catch (e: Exception) {
                null
            } ?: return@setOnImageAvailableListener
            try {
                if (!CallCaptureActivity.nativeActive(callId)) {
                    CallCaptureEngine.noteScreenStopped(callId)
                    stopSelf()
                    return@setOnImageAvailableListener
                }
                val now = System.nanoTime()
                if (now - lastFrameNs >= 66_000_000L) {
                    lastFrameNs = now
                    convertToI420(image, width, height)
                }
            } finally {
                image.close()
            }
        }, handler)
        display = try {
            newProjection.createVirtualDisplay(
                "sages-screen",
                width,
                height,
                density,
                DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR,
                newReader.surface,
                null,
                null,
            )
        } catch (e: Exception) {
            stopSelf()
            return START_NOT_STICKY
        }
        CallCaptureEngine.noteScreenStarted()
        CallCaptureEngine.notify(callId, CallCaptureActivity.SOURCE_SCREEN_SHARE, true)
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        display?.release()
        display = null
        reader?.close()
        reader = null
        projection?.stop()
        projection = null
        screenThread?.quitSafely()
        screenThread = null
        CallCaptureEngine.noteScreenStopped(callId)
        super.onDestroy()
    }

    private fun startForegroundNotification() {
        val manager = getSystemService(NOTIFICATION_SERVICE) as NotificationManager
        val channelId = "sages-calls"
        if (Build.VERSION.SDK_INT >= 26) {
            manager.createNotificationChannel(
                NotificationChannel(channelId, "Calls", NotificationManager.IMPORTANCE_LOW)
            )
        }
        val launch = packageManager.getLaunchIntentForPackage(packageName)
            ?: Intent(this, CallCaptureActivity::class.java)
        val flags = PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        val pending = PendingIntent.getActivity(this, 0, launch, flags)
        val notification = android.app.Notification.Builder(this, channelId)
            .setContentTitle("Sharing your screen")
            .setContentIntent(pending)
            .setSmallIcon(android.R.drawable.ic_menu_share)
            .build()
        if (Build.VERSION.SDK_INT >= 29) {
            startForeground(1, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION)
        } else {
            @Suppress("DEPRECATION")
            startForeground(1, notification)
        }
    }

    private fun convertToI420(image: android.media.Image, width: Int, height: Int) {
        val plane = image.planes[0]
        val buffer = plane.buffer
        val rowStride = plane.rowStride
        val y = allocate(yBuffer, width * height).also { yBuffer = it }
        val u = allocate(uBuffer, width * height / 4).also { uBuffer = it }
        val v = allocate(vBuffer, width * height / 4).also { vBuffer = it }
        y.clear()
        u.clear()
        v.clear()
        val chromaWidth = width / 2
        for (row in 0 until height) {
            val rowStart = row * rowStride
            for (col in 0 until width) {
                val index = rowStart + col * 4
                val r = buffer.get(index).toInt() and 0xFF
                val g = buffer.get(index + 1).toInt() and 0xFF
                val b = buffer.get(index + 2).toInt() and 0xFF
                val luma = ((66 * r + 129 * g + 25 * b + 128) shr 8) + 16
                y.put(luma.coerceIn(0, 255).toByte())
                if (row % 2 == 0 && col % 2 == 0) {
                    val cb = ((-38 * r - 74 * g + 112 * b + 128) shr 8) + 128
                    val cr = ((112 * r - 94 * g - 18 * b + 128) shr 8) + 128
                    u.put(cb.coerceIn(0, 255).toByte())
                    v.put(cr.coerceIn(0, 255).toByte())
                }
            }
        }
        y.flip()
        u.flip()
        v.flip()
        CallCaptureActivity.nativeVideo(
            callId,
            CallCaptureActivity.SOURCE_SCREEN_SHARE,
            width,
            height,
            0,
            image.timestamp,
            y,
            width,
            u,
            chromaWidth,
            v,
            chromaWidth,
        )
    }

    private fun allocate(current: ByteBuffer?, size: Int): ByteBuffer {
        return current?.takeIf { it.capacity() >= size }
            ?: ByteBuffer.allocateDirect(size).order(ByteOrder.nativeOrder())
    }
}
