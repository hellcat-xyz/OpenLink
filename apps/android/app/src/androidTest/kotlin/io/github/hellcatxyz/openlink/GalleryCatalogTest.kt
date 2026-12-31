package io.github.hellcatxyz.openlink

import android.content.ContentValues
import android.content.ContextWrapper
import android.content.pm.PackageManager
import android.os.Build
import android.os.CancellationSignal
import android.os.Environment
import android.provider.MediaStore
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.github.hellcatxyz.openlink.core.protocol.GalleryWire
import io.github.hellcatxyz.openlink.gallery.GalleryAccess
import io.github.hellcatxyz.openlink.gallery.GalleryCatalog
import io.github.hellcatxyz.openlink.gallery.MissingMedia
import java.util.UUID
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class GalleryCatalogTest {
    private val resolver = InstrumentationRegistry.getInstrumentation().targetContext.contentResolver
    private val scope = GalleryAccess.Scope(photos = true, videos = false, selected = false)
    private val signal = CancellationSignal()
    private val catalog = GalleryCatalog(resolver)

    @Test
    fun actualMediaStorePaginationAlbumsOriginalsAndStaleIds() {
        val folder = "OpenLinkGallery-${UUID.randomUUID()}"
        val path = "${Environment.DIRECTORY_PICTURES}/$folder/"
        val source = thumbnail()
        val inserted = mutableListOf<android.net.Uri>()
        try {
            repeat(101) { number ->
                val uri = requireNotNull(resolver.insert(MediaStore.Images.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY),
                    ContentValues().apply {
                        put(MediaStore.MediaColumns.DISPLAY_NAME, "$folder-${number.toString().padStart(3, '0')}.jpg")
                        put(MediaStore.MediaColumns.MIME_TYPE, "image/jpeg")
                        put(MediaStore.MediaColumns.RELATIVE_PATH, path)
                        put(MediaStore.MediaColumns.IS_PENDING, 1)
                    }))
                inserted.add(uri)
                requireNotNull(resolver.openOutputStream(uri)).use { it.write(source) }
                resolver.update(uri, ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }, null, null)
            }
            val albumRow = list(GalleryWire.View.ALBUMS, search = folder)["albums"]!!.jsonArray.single().jsonObject
            assertEquals(folder, albumRow["name"]!!.jsonPrimitive.content)
            assertEquals(101, albumRow["count"]!!.jsonPrimitive.int)
            val album = albumRow["id"]!!.jsonPrimitive.content
            val first = list(GalleryWire.View.PHOTOS, album = album)
            val firstPage = first["items"]!!.jsonArray
            assertEquals(96, firstPage.size)
            val offset = first["next"]!!.jsonPrimitive.int
            val second = list(GalleryWire.View.PHOTOS, album = album, offset = offset)["items"]!!.jsonArray
            assertEquals(5, second.size)
            val id = firstPage.first().jsonObject["id"]!!.jsonPrimitive.content
            assertNotEquals(id, second.first().jsonObject["id"]!!.jsonPrimitive.content)
            assertEquals(id, list(GalleryWire.View.PHOTOS, album = album)["items"]!!.jsonArray.first().jsonObject["id"]!!.jsonPrimitive.content)
            assertArrayEquals(source.copyOfRange(32, 160), catalog.read(GalleryWire.Request.Read(id, 32, 128), scope, signal))
            assertTrue(catalog.thumbnail(id, scope, signal).size > 200)
            val (firstOffer, next) = catalog.download(GalleryWire.Request.Download(emptyList(), album, 0), scope, signal)
            assertEquals(64, firstOffer.size)
            assertEquals(64, next)
            val (lastOffer, done) = catalog.download(GalleryWire.Request.Download(emptyList(), album, 64), scope, signal)
            assertEquals(37, lastOffer.size)
            assertEquals(null, done)
            resolver.delete(inserted.removeAt(0), null, null)
            val stale = runCatching { catalog.read(GalleryWire.Request.Read(id, 0, 1), scope, signal) }.exceptionOrNull()
            assertTrue(stale is MissingMedia)
        } finally {
            inserted.forEach { resolver.delete(it, null, null) }
        }
    }

    @Test
    fun emptySearchAndUnknownIdentifier() {
        val empty = list(GalleryWire.View.ALL, search = UUID.randomUUID().toString())
        assertTrue(empty["items"]?.jsonArray.orEmpty().isEmpty())
        val other = "AAAAAAAAAAAAAAAAAAAAAA"
        val failure = runCatching { catalog.read(GalleryWire.Request.Read(other, 0, 1), scope, signal) }.exceptionOrNull()
        assertTrue(failure is MissingMedia)
    }

    @Test
    fun permissionRefreshDistinguishesStableFullAccessFromSelectedMedia() {
        assumeTrue(Build.VERSION.SDK_INT >= 34)
        val permissions = mutableSetOf<String>()
        val context = object : ContextWrapper(InstrumentationRegistry.getInstrumentation().targetContext) {
            override fun checkSelfPermission(permission: String): Int =
                if (permission in permissions) PackageManager.PERMISSION_GRANTED else PackageManager.PERMISSION_DENIED
        }
        val access = GalleryAccess(context)
        assertEquals(0L, access.changes.value)
        access.refresh()
        assertEquals(1L, access.changes.value)
        permissions += android.Manifest.permission.READ_MEDIA_IMAGES
        permissions += android.Manifest.permission.READ_MEDIA_VIDEO
        access.refresh()
        assertEquals(2L, access.changes.value)
        access.refresh()
        assertEquals(2L, access.changes.value)
        permissions.clear()
        permissions += android.Manifest.permission.READ_MEDIA_VISUAL_USER_SELECTED
        access.refresh()
        assertTrue(access.current().selected)
        assertEquals(3L, access.changes.value)
        access.refresh()
        assertEquals(4L, access.changes.value)
        permissions.clear()
        access.refresh()
        assertTrue(!access.current().available)
        assertEquals(5L, access.changes.value)
    }

    private fun list(view: GalleryWire.View, album: String? = null, search: String = "", offset: Int = 0) =
        Json.parseToJsonElement(catalog.list(
            GalleryWire.Request.ListMedia(view, album, search, GalleryWire.Sort.NAME, offset), scope, signal,
        ).decodeToString()).jsonObject

    private fun thumbnail(): ByteArray {
        val bitmap = android.graphics.Bitmap.createBitmap(64, 48, android.graphics.Bitmap.Config.ARGB_8888)
        bitmap.eraseColor(0xff3355aa.toInt())
        return java.io.ByteArrayOutputStream().use {
            bitmap.compress(android.graphics.Bitmap.CompressFormat.JPEG, 90, it)
            bitmap.recycle()
            it.toByteArray()
        }
    }
}
