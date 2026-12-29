package io.github.hellcatxyz.openlink.webcam

import android.content.Context
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraManager
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaCodecList
import android.media.MediaFormat
import android.util.Range
import android.util.Size
import android.view.Surface

/** The same wire-mode ordering is documented in protocol §11.13. Enumeration never opens a camera. */
internal data class CameraMode(
    val index: Int, val camera: String, val size: Size, val fps: Int,
    val range: Range<Int>, val encoders: List<MediaCodecInfo>,
    val highSpeed: Boolean = false,
) {
    val bitrate get() = when (size.height) {
        1080 -> 4_000_000
        720 -> 2_000_000
        else -> 1_000_000
    } * if (fps == 60) 2 else 1

    fun startEncoder(): Triple<MediaCodec, Surface, MediaCodecInfo> {
        for (info in encoders) {
            val codec = runCatching { MediaCodec.createByCodecName(info.name) }.getOrNull() ?: continue
            var input: Surface? = null
            try {
                val rates = info.getCapabilitiesForType("video/avc").videoCapabilities!!.bitrateRange
                val format = MediaFormat.createVideoFormat("video/avc", size.width, size.height).apply {
                    setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface)
                    setInteger(MediaFormat.KEY_BIT_RATE, rates.clamp(bitrate))
                    setInteger(MediaFormat.KEY_FRAME_RATE, fps)
                    // Rate-limit raw surface input, never discard encoded reference pictures.
                    if (highSpeed) setFloat(MediaFormat.KEY_MAX_FPS_TO_ENCODER, fps.toFloat())
                    setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 1)
                    setInteger(MediaFormat.KEY_MAX_B_FRAMES, 0)
                }
                codec.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
                input = codec.createInputSurface()
                codec.start()
                return Triple(codec, input, info)
            } catch (_: RuntimeException) {
                runCatching { codec.release() }
                input?.release()
            }
        }
        error("Camera encoders unavailable")
    }
}

internal fun cameraControls(context: Context, front: Boolean): Int {
    val manager = context.getSystemService(CameraManager::class.java)
    val facing = if (front) CameraCharacteristics.LENS_FACING_FRONT else CameraCharacteristics.LENS_FACING_BACK
    val id = manager.cameraIdList.firstOrNull {
        manager.getCameraCharacteristics(it)[CameraCharacteristics.LENS_FACING] == facing
    } ?: return 0
    return cameraControls(manager.getCameraCharacteristics(id))
}

internal fun cameraControls(chars: CameraCharacteristics): Int {
    var bits = 0
    if ((chars[CameraCharacteristics.SCALER_AVAILABLE_MAX_DIGITAL_ZOOM] ?: 1f) > 1f && chars[CameraCharacteristics.SENSOR_INFO_ACTIVE_ARRAY_SIZE] != null) bits = bits or 1
    val exposure = chars[CameraCharacteristics.CONTROL_AE_COMPENSATION_RANGE]
    if (exposure != null && exposure.lower < exposure.upper) bits = bits or 2
    if (chars[CameraCharacteristics.FLASH_INFO_AVAILABLE] == true) bits = bits or 4
    return bits
}

internal fun cameraModes(context: Context, front: Boolean): List<CameraMode> {
    val manager = context.getSystemService(CameraManager::class.java)
    val facing = if (front) CameraCharacteristics.LENS_FACING_FRONT else CameraCharacteristics.LENS_FACING_BACK
    val camera = manager.cameraIdList.firstOrNull {
        manager.getCameraCharacteristics(it)[CameraCharacteristics.LENS_FACING] == facing
    } ?: return emptyList()
    val chars = manager.getCameraCharacteristics(camera)
    val map = chars[CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP] ?: return emptyList()
    val sizes = map.getOutputSizes(MediaCodec::class.java).orEmpty()
    val ranges = chars[CameraCharacteristics.CONTROL_AE_AVAILABLE_TARGET_FPS_RANGES].orEmpty()
    val highSpeed = chars[CameraCharacteristics.REQUEST_AVAILABLE_CAPABILITIES]
        ?.contains(CameraCharacteristics.REQUEST_AVAILABLE_CAPABILITIES_CONSTRAINED_HIGH_SPEED_VIDEO) == true
    val encoders = MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos.filter {
        it.isEncoder && it.supportedTypes.any { mime -> mime.equals("video/avc", true) }
    }.sortedByDescending { it.isHardwareAccelerated && !it.isSoftwareOnly }
    return buildList {
        for ((resolution, size) in listOf(Size(640, 480), Size(1280, 720), Size(1920, 1080)).withIndex()) {
            if (size !in sizes) continue
            val duration = map.getOutputMinFrameDuration(MediaCodec::class.java, size)
            for ((rate, fps) in listOf(24, 30, 60).withIndex()) {
                // Prefer the regular path. Some cameras (e.g. Samsung) expose 120 fps
                // only via a constrained session; use its raw frames at a capped 60 fps.
                val regular = ranges.filter { it.upper == fps }.maxByOrNull { it.lower }
                    ?.takeIf { duration > 0L && duration <= (1_000_000_000L + fps - 1) / fps }
                val fast = if (regular == null && fps == 60 && highSpeed && size in map.highSpeedVideoSizes.orEmpty()) {
                    map.getHighSpeedVideoFpsRangesFor(size).filter { it.lower == it.upper && it.upper == 120 }.firstOrNull()
                } else null
                val range = regular ?: fast ?: continue
                val compatible = encoders.filter {
                    runCatching {
                        val caps = it.getCapabilitiesForType("video/avc")
                        MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface in caps.colorFormats &&
                            caps.videoCapabilities?.areSizeAndRateSupported(size.width, size.height, fps.toDouble()) == true
                    }.getOrDefault(false)
                }
                if (compatible.isNotEmpty()) add(CameraMode(resolution * 3 + rate, camera, size, fps, range, compatible, highSpeed = fast != null))
            }
        }
    }
}
