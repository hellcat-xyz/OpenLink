package io.github.hellcatxyz.openlink

import android.app.Notification
import android.content.ContentValues
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Color
import android.media.MediaMetadata
import android.media.session.MediaSession
import android.provider.MediaStore
import android.service.notification.StatusBarNotification
import androidx.core.app.NotificationManagerCompat
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.github.hellcatxyz.openlink.core.protocol.ExtLimits
import io.github.hellcatxyz.openlink.core.protocol.ExtMessage
import io.github.hellcatxyz.openlink.core.protocol.Message
import io.github.hellcatxyz.openlink.media.MediaArtwork
import io.github.hellcatxyz.openlink.media.MediaHub
import io.github.hellcatxyz.openlink.notifications.NotificationExtractor
import java.io.ByteArrayOutputStream
import kotlin.random.Random
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class MediaArtworkDeviceTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext

    @Test
    fun publishesBitmapAndContentArtworkAfterStateAndResendsAfterEviction(): Unit = runBlocking {
        assumeTrue(NotificationManagerCompat.getEnabledListenerPackages(context).contains(context.packageName))
        val app = context.applicationContext as OpenLinkApplication
        val hub = MediaHub(context, app.notifications)
        val out = Channel<Message>(Channel.UNLIMITED)
        val random = Random(42)
        val noisy = Bitmap.createBitmap(
            IntArray(256 * 256) { random.nextInt() or Color.BLACK }, 256, 256, Bitmap.Config.ARGB_8888,
        )
        val source = ByteArrayOutputStream().also { assertTrue(noisy.compress(Bitmap.CompressFormat.PNG, 100, it)) }
        assertTrue(source.size() > ExtLimits.MAX_ARTWORK_BYTES)
        val resolver = context.contentResolver
        val uri = requireNotNull(resolver.insert(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, ContentValues().apply {
            put(MediaStore.Images.Media.DISPLAY_NAME, "openlink-test-artwork.png")
            put(MediaStore.Images.Media.MIME_TYPE, "image/png")
            put(MediaStore.Images.Media.IS_PENDING, 1)
        }))
        val session = withContext(Dispatchers.Main) { MediaSession(context, "openlink-artwork-test") }
        val cover = Bitmap.createBitmap(256, 192, Bitmap.Config.ARGB_8888).apply { eraseColor(Color.RED) }
        suspend fun update(title: String, populate: MediaMetadata.Builder.() -> Unit = {}) =
            withContext(Dispatchers.Main) {
                session.setMetadata(MediaMetadata.Builder().putString(MediaMetadata.METADATA_KEY_TITLE, title).apply(populate).build())
            }

        suspend fun stateArtwork(title: String): String? = withTimeout(5_000) {
            var message = out.receive()
            while (message !is ExtMessage.MediaState || message.sessions.none { it.title == title }) {
                check(message !is ExtMessage.MediaArtwork) { "Unexpected artwork before state for $title" }
                message = out.receive()
            }
            message.sessions.first { it.title == title }.artwork
        }

        suspend fun expectArtwork(title: String): ExtMessage.MediaArtwork {
            val id = requireNotNull(stateArtwork(title))
            val art = withTimeout(5_000) { out.receive() } as ExtMessage.MediaArtwork
            assertEquals(id, art.art)
            assertEquals(NotificationExtractor.hash(art.png), art.art)
            assertTrue(art.png.size <= ExtLimits.MAX_ARTWORK_BYTES)
            return art
        }

        try {
            requireNotNull(resolver.openOutputStream(uri)).use { source.writeTo(it) }
            resolver.update(uri, ContentValues().apply { put(MediaStore.Images.Media.IS_PENDING, 0) }, null, null)
            update("Album bitmap") { putBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART, cover) }
            withContext(Dispatchers.Main) { session.isActive = true }
            hub.activate { out.send(it) }
            val albumId = expectArtwork("Album bitmap").art

            for (key in listOf(MediaMetadata.METADATA_KEY_ART, MediaMetadata.METADATA_KEY_DISPLAY_ICON)) {
                update(key) { putBitmap(key, cover) }
                // Same content, still referenced: the state keeps the ID without another PNG.
                assertEquals(albumId, stateArtwork(key))
            }

            for (key in listOf(
                MediaMetadata.METADATA_KEY_ALBUM_ART_URI,
                MediaMetadata.METADATA_KEY_ART_URI,
                MediaMetadata.METADATA_KEY_DISPLAY_ICON_URI,
            )) {
                update("No artwork") {
                    putString(MediaMetadata.METADATA_KEY_ALBUM_ART_URI, "content://io.github.openlink.missing/image")
                    putString(MediaMetadata.METADATA_KEY_ART_URI, "https://example.invalid/cover.png")
                }
                assertNull(stateArtwork("No artwork"))
                update(key) { putString(key, uri.toString()) }
                val fromUri = expectArtwork(key)
                assertNotEquals(albumId, fromUri.art)
                val decoded = requireNotNull(BitmapFactory.decodeByteArray(fromUri.png, 0, fromUri.png.size))
                try {
                    assertTrue(decoded.width in 1 until ExtLimits.MAX_ARTWORK_DIMENSION)
                    assertEquals(decoded.width, decoded.height)
                } finally {
                    decoded.recycle()
                }
            }

            update("Album bitmap again") { putBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART, cover) }
            assertEquals(albumId, expectArtwork("Album bitmap again").art)
            hub.deactivate()
            hub.activate { out.send(it) }
            assertEquals(albumId, expectArtwork("Album bitmap again").art)
        } finally {
            hub.deactivate()
            withContext(Dispatchers.Main) { session.release() }
            resolver.delete(uri, null, null)
            cover.recycle()
            noisy.recycle()
        }
    }

    @Test
    fun notificationFallbackRequiresMatchingSessionAndTrack() {
        val session = MediaSession(context, "openlink-artwork-notification")
        val other = MediaSession(context, "openlink-other-player")
        val cover = Bitmap.createBitmap(64, 64, Bitmap.Config.ARGB_8888).apply { eraseColor(Color.BLUE) }
        try {
            val n = Notification.Builder(context, "test")
                .setSmallIcon(android.R.drawable.ic_media_play)
                .setContentTitle("Blue track")
                .setStyle(Notification.MediaStyle().setMediaSession(session.sessionToken))
                .setLargeIcon(cover)
                .build()
            @Suppress("DEPRECATION")
            val sbn = StatusBarNotification(context.packageName, context.packageName, 1, null,
                android.os.Process.myUid(), 0, 0, n, android.os.Process.myUserHandle(), 1L)
            assertNull(MediaArtwork.fromNotifications(context, other.controller, "Blue track", listOf(sbn)))
            assertNull(MediaArtwork.fromNotifications(context, session.controller, "Next track", listOf(sbn)))
            val art = requireNotNull(MediaArtwork.fromNotifications(context, session.controller, "Blue track", listOf(sbn)))
            val decoded = requireNotNull(BitmapFactory.decodeByteArray(art.png, 0, art.png.size))
            try {
                assertEquals(Color.BLUE, decoded.getPixel(0, 0))
            } finally {
                decoded.recycle()
            }
        } finally {
            other.release()
            session.release()
            cover.recycle()
        }
    }
}
