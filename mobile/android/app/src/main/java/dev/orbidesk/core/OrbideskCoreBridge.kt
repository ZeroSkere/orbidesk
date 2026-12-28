package dev.orbidesk.core

import android.media.MediaCodec
import android.media.MediaFormat
import android.view.Surface
import java.nio.ByteBuffer

data class MobileSessionState(
    val sessionId: String,
    val peerId: String,
    val displayName: String,
    val transportMode: String,
    val sasCode: String,
    val keyEpoch: Long,
    val fps: Float = 0f,
    val rttMs: Float = 0f,
    val localInputLocked: Boolean = false,
    val monitorCount: Int = 1,
    val selectedMonitor: Int = 0,
)

/**
 * Hardware H.264 Annex-B decoder (`MediaCodec`) feeding a zero-copy `SurfaceView`.
 * Receives frames directly from `orbidesk-mobile-ffi` (`FrameCodec::H264AnnexB`).
 */
class HardwareH264Decoder(
    private val surface: Surface,
    width: Int = 1920,
    height: Int = 1080,
) {
    private var codec: MediaCodec? = null
    private var hasSeenKeyframe = false

    init {
        val format = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, width, height)
        format.setInteger(MediaFormat.KEY_LOW_LATENCY, 1)
        codec = MediaCodec.createDecoderByType(MediaFormat.MIMETYPE_VIDEO_AVC).apply {
            configure(format, surface, null, 0)
            start()
        }
    }

    fun decodeAnnexB(data: ByteArray, isKeyframe: Boolean, timestampUs: Long) {
        if (!hasSeenKeyframe) {
            if (!isKeyframe) return
            hasSeenKeyframe = true
        }
        val dec = codec ?: return
        val inIdx = dec.dequeueInputBuffer(10_000)
        if (inIdx >= 0) {
            val buf: ByteBuffer = dec.getInputBuffer(inIdx) ?: return
            buf.clear()
            buf.put(data)
            val flags = if (isKeyframe) MediaCodec.BUFFER_FLAG_KEY_FRAME else 0
            dec.queueInputBuffer(inIdx, 0, data.size, timestampUs, flags)
        }
        val info = MediaCodec.BufferInfo()
        var outIdx = dec.dequeueOutputBuffer(info, 0)
        while (outIdx >= 0) {
            dec.releaseOutputBuffer(outIdx, true)
            outIdx = dec.dequeueOutputBuffer(info, 0)
        }
    }

    fun release() {
        runCatching {
            codec?.stop()
            codec?.release()
        }
        codec = null
    }
}

/**
 * Kotlin bridge interface bound to `liborbidesk_mobile_ffi.so` via UniFFI.
 */
interface OrbideskCoreBridge {
    fun localPeerId(): String
    fun connect(target: String, profile: String, password: String?): MobileSessionState
    fun cancelConnect(attemptId: String): Boolean
    fun disconnect(sessionId: String)
    fun sendMouseMove(sessionId: String, xNorm: Float, yNorm: Float)
    fun sendMouseButton(sessionId: String, button: String, pressed: Boolean)
    fun setCodecMode(sessionId: String, mode: String, maxWidth: Int)
    fun selectMonitor(sessionId: String, index: Int)
    fun setLocalInputLock(sessionId: String, enabled: Boolean)
    fun sendChat(sessionId: String, text: String)
    fun rekeyNow(sessionId: String)
}
