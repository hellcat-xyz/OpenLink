package io.github.hellcatxyz.openlink.media

import android.app.Notification
import android.content.ContentResolver
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.ColorSpace
import android.graphics.ImageDecoder
import android.graphics.drawable.BitmapDrawable
import android.graphics.drawable.Icon
import android.media.MediaMetadata
import android.media.session.MediaController
import android.media.session.MediaSession
import android.net.Uri
import android.service.notification.StatusBarNotification
import androidx.core.os.BundleCompat
import io.github.hellcatxyz.openlink.core.protocol.ExtLimits
import io.github.hellcatxyz.openlink.core.protocol.ExtMessage
import io.github.hellcatxyz.openlink.notifications.NotificationExtractor
import java.io.ByteArrayOutputStream
import java.io.IOException

internal object MediaArtwork {
    private val bitmapKeys = listOf(
        MediaMetadata.METADATA_KEY_ALBUM_ART,
        MediaMetadata.METADATA_KEY_ART,
        MediaMetadata.METADATA_KEY_DISPLAY_ICON,
    )
    private val uriKeys = listOf(
        MediaMetadata.METADATA_KEY_ALBUM_ART_URI,
        MediaMetadata.METADATA_KEY_ART_URI,
        MediaMetadata.METADATA_KEY_DISPLAY_ICON_URI,
    )
    private val sizes = listOf(ExtLimits.MAX_ARTWORK_DIMENSION, 192, 128, 96)

    fun fromMetadata(resolver: ContentResolver, metadata: MediaMetadata?): ExtMessage.MediaArtwork? {
        if (metadata == null) return null
        return bitmapKeys.firstNotNullOfOrNull { key ->
            attempt { metadata.getBitmap(key)?.let(::encode) }
        } ?: uriKeys.firstNotNullOfOrNull { key ->
            attempt { metadata.getString(key)?.let { readContent(resolver, Uri.parse(it)) } }
        }
    }

    fun fromNotifications(
        context: Context,
        controller: MediaController,
        title: String,
        notifications: List<StatusBarNotification>,
    ): ExtMessage.MediaArtwork? {
        if (title.isBlank()) return null
        return notifications.asSequence()
            .filter { it.packageName == controller.packageName && sessionToken(it) == controller.sessionToken }
            // A media notification can lag behind the controller when the track changes.
            .filter { sbn -> attempt { sbn.notification.extras?.getCharSequence(Notification.EXTRA_TITLE)?.toString() } == title }
            .sortedByDescending { it.postTime }
            .firstNotNullOfOrNull { sbn ->
                attempt { sbn.notification.getLargeIcon()?.let { fromIcon(context, it) } }
            }
    }

    fun sessionToken(sbn: StatusBarNotification): MediaSession.Token? = attempt {
        sbn.notification.extras?.let {
            BundleCompat.getParcelable(it, Notification.EXTRA_MEDIA_SESSION, MediaSession.Token::class.java)
        }
    }

    private fun fromIcon(context: Context, icon: Icon): ExtMessage.MediaArtwork? {
        if (icon.type == Icon.TYPE_URI || icon.type == Icon.TYPE_URI_ADAPTIVE_BITMAP) {
            return readContent(context.contentResolver, icon.uri)
        }
        val drawable = icon.loadDrawable(context) ?: return null
        if (drawable is BitmapDrawable) return encode(drawable.bitmap)
        val (w, h) = fit(drawable.intrinsicWidth.coerceAtLeast(1), drawable.intrinsicHeight.coerceAtLeast(1), sizes.first())
        val bitmap = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
        return try {
            drawable.setBounds(0, 0, w, h)
            drawable.draw(Canvas(bitmap))
            encode(bitmap)
        } finally {
            bitmap.recycle()
        }
    }

    private fun readContent(resolver: ContentResolver, uri: Uri): ExtMessage.MediaArtwork? {
        if (uri.scheme != ContentResolver.SCHEME_CONTENT) return null
        val bitmap = ImageDecoder.decodeBitmap(ImageDecoder.createSource(resolver, uri)) { decoder, info, _ ->
            val (w, h) = fit(info.size.width, info.size.height, sizes.first())
            decoder.setTargetSize(w, h)
            decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
            decoder.setTargetColorSpace(ColorSpace.get(ColorSpace.Named.SRGB))
        }
        return try {
            encode(bitmap)
        } finally {
            bitmap.recycle()
        }
    }

    private fun encode(bitmap: Bitmap): ExtMessage.MediaArtwork? {
        val (width, height) = bitmap.width to bitmap.height
        val dimensions = sizes.map { fit(width, height, it) }.distinct()
        for ((w, h) in dimensions) {
            val scaled = Bitmap.createScaledBitmap(bitmap, w, h, true)
            try {
                val out = ByteArrayOutputStream()
                if (scaled.compress(Bitmap.CompressFormat.PNG, 100, out) &&
                    out.size() in 1..ExtLimits.MAX_ARTWORK_BYTES
                ) {
                    val png = out.toByteArray()
                    return ExtMessage.MediaArtwork(NotificationExtractor.hash(png), png)
                }
            } finally {
                if (scaled !== bitmap) scaled.recycle()
            }
        }
        return null
    }

    private fun fit(w: Int, h: Int, max: Int): Pair<Int, Int> {
        val scale = minOf(1.0, max.toDouble() / maxOf(w, h))
        return (w * scale).toInt().coerceAtLeast(1) to (h * scale).toInt().coerceAtLeast(1)
    }

    // Providers and malformed metadata are outside our control. Try the next source.
    private inline fun <T> attempt(read: () -> T?): T? = try {
        read()
    } catch (_: IOException) {
        null
    } catch (_: RuntimeException) {
        null
    }
}
