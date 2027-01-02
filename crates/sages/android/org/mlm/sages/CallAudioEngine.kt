package org.mlm.sages

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.media.AudioAttributes
import android.media.AudioDeviceInfo
import android.media.AudioFocusRequest
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioRecord
import android.media.AudioTrack
import android.media.MediaRecorder
import android.os.Build
import java.nio.ByteBuffer
import java.nio.ByteOrder

object CallAudioEngine {
    private const val RATE = 48000
    private const val ENCODING = AudioFormat.ENCODING_PCM_16BIT
    private const val FRAME_BYTES = 2

    private var activeId: Long = CallCaptureActivity.NO_ID
    private var manager: AudioManager? = null
    private var focus: AudioFocusRequest? = null
    private var record: AudioRecord? = null
    private var track: AudioTrack? = null
    private var thread: Thread? = null
    private var running = false
    private var speaker = false

    @JvmStatic
    external fun nativeMicrophone(id: Long, pcm: ByteBuffer, frames: Int)

    @JvmStatic
    fun start(context: Context, id: Long): Boolean {
        synchronized(this) {
            if (activeId == id && running) return true
            stopLocked()
            if (context.checkSelfPermission(Manifest.permission.RECORD_AUDIO)
                != PackageManager.PERMISSION_GRANTED
            ) {
                return false
            }
            val audio = context.getSystemService(Context.AUDIO_SERVICE) as? AudioManager
                ?: return false
            val attributes = AudioAttributes.Builder()
                .setUsage(AudioAttributes.USAGE_VOICE_COMMUNICATION)
                .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
                .build()
            if (Build.VERSION.SDK_INT >= 26) {
                val request = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
                    .setAudioAttributes(attributes)
                    .setWillPauseWhenDucked(false)
                    .build()
                if (audio.requestAudioFocus(request) != AudioManager.AUDIOFOCUS_REQUEST_GRANTED) {
                    return false
                }
                focus = request
            } else {
                @Suppress("DEPRECATION")
                val result = audio.requestAudioFocus(
                    null,
                    AudioManager.STREAM_VOICE_CALL,
                    AudioManager.AUDIOFOCUS_GAIN,
                )
                if (result != AudioManager.AUDIOFOCUS_REQUEST_GRANTED) {
                    return false
                }
            }
            manager = audio
            audio.mode = AudioManager.MODE_IN_COMMUNICATION
            val recordSize = maxOf(
                AudioRecord.getMinBufferSize(RATE, AudioFormat.CHANNEL_IN_MONO, ENCODING),
                RATE / 10 * FRAME_BYTES,
            )
            val rec = try {
                AudioRecord(
                    MediaRecorder.AudioSource.VOICE_COMMUNICATION,
                    RATE,
                    AudioFormat.CHANNEL_IN_MONO,
                    ENCODING,
                    recordSize,
                )
            } catch (e: Exception) {
                android.util.Log.w("SagesCall", "could not open voice microphone", e)
                releaseLocked()
                return false
            }
            val trackSize = maxOf(
                AudioTrack.getMinBufferSize(RATE, AudioFormat.CHANNEL_OUT_MONO, ENCODING),
                RATE / 10 * FRAME_BYTES,
            )
            val trk = try {
                AudioTrack(
                    attributes,
                    AudioFormat.Builder()
                        .setEncoding(ENCODING)
                        .setSampleRate(RATE)
                        .setChannelMask(AudioFormat.CHANNEL_OUT_MONO)
                        .build(),
                    trackSize,
                    AudioTrack.MODE_STREAM,
                    AudioManager.AUDIO_SESSION_ID_GENERATE,
                )
            } catch (e: Exception) {
                rec.release()
                android.util.Log.w("SagesCall", "could not open voice speaker", e)
                releaseLocked()
                return false
            }
            if (rec.state != AudioRecord.STATE_INITIALIZED ||
                trk.state != AudioTrack.STATE_INITIALIZED
            ) {
                rec.release()
                trk.release()
                releaseLocked()
                return false
            }
            try {
                applyDeviceLocked(audio)
                rec.startRecording()
                trk.play()
            } catch (e: Exception) {
                android.util.Log.w("SagesCall", "could not start voice audio", e)
                rec.release()
                trk.release()
                releaseLocked()
                return false
            }
            activeId = id
            record = rec
            track = trk
            running = true
            val worker = Thread({
                val chunk = ByteArray(recordSize)
                val buffer = ByteBuffer.allocateDirect(recordSize).order(ByteOrder.nativeOrder())
                while (running) {
                    val read = rec.read(chunk, 0, chunk.size)
                    if (read <= 0) {
                        if (read < 0) break
                        Thread.sleep(5)
                        continue
                    }
                    val frames = read / FRAME_BYTES
                    buffer.clear()
                    buffer.put(chunk, 0, frames * FRAME_BYTES)
                    buffer.flip()
                    try {
                        nativeMicrophone(id, buffer, frames)
                    } catch (e: Exception) {
                        android.util.Log.w("SagesCall", "call microphone callback failed", e)
                    }
                }
            }, "sages-call-audio")
            thread = worker
            worker.start()
            return true
        }
    }

    @JvmStatic
    fun write(pcm: ByteArray): Boolean {
        val output = synchronized(this) { track }
        if (output == null || !running || pcm.isEmpty()) return false
        return try {
            output.write(pcm, 0, pcm.size) == pcm.size
        } catch (e: Exception) {
            false
        }
    }

    @JvmStatic
    fun setSpeaker(enabled: Boolean) {
        synchronized(this) {
            speaker = enabled
            manager?.let { applyDeviceLocked(it) }
        }
    }

    @JvmStatic
    fun stop(id: Long) {
        synchronized(this) {
            if (activeId != id) return
            stopLocked()
        }
    }

    private fun applyDeviceLocked(audio: AudioManager) {
        if (Build.VERSION.SDK_INT >= 31) {
            val type = if (speaker) {
                AudioDeviceInfo.TYPE_BUILTIN_SPEAKER
            } else {
                AudioDeviceInfo.TYPE_BUILTIN_EARPIECE
            }
            val device = audio.availableCommunicationDevices.firstOrNull { it.type == type }
            if (device != null) {
                audio.setCommunicationDevice(device)
            }
        } else {
            @Suppress("DEPRECATION")
            audio.isSpeakerphoneOn = speaker
        }
    }

    private fun stopLocked() {
        running = false
        thread?.interrupt()
        thread = null
        try {
            record?.stop()
        } catch (_: Exception) {
        }
        record?.release()
        record = null
        try {
            track?.stop()
        } catch (_: Exception) {
        }
        track?.release()
        track = null
        releaseLocked()
    }

    private fun releaseLocked() {
        focus?.let { request ->
            if (Build.VERSION.SDK_INT >= 26) {
                manager?.abandonAudioFocusRequest(request)
            }
        }
        focus = null
        manager?.mode = AudioManager.MODE_NORMAL
        manager = null
        activeId = CallCaptureActivity.NO_ID
    }
}
