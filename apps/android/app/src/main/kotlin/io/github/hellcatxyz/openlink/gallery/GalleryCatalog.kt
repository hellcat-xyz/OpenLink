package io.github.hellcatxyz.openlink.gallery

import android.content.ContentResolver
import android.content.ContentUris
import android.database.Cursor
import android.graphics.Bitmap
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.CancellationSignal
import android.provider.MediaStore
import android.provider.MediaStore.Files.FileColumns
import android.provider.MediaStore.MediaColumns
import android.util.Size
import io.github.hellcatxyz.openlink.core.protocol.FeatureLimits
import io.github.hellcatxyz.openlink.core.protocol.FileLimits
import io.github.hellcatxyz.openlink.core.protocol.GalleryWire
import io.github.hellcatxyz.openlink.core.protocol.GalleryWire.Sort
import io.github.hellcatxyz.openlink.core.protocol.GalleryWire.View
import io.github.hellcatxyz.openlink.core.protocol.key16
import io.github.hellcatxyz.openlink.files.PickedFile
import io.github.hellcatxyz.openlink.core.files.FileNames
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.security.SecureRandom
import javax.crypto.Mac
import javax.crypto.spec.SecretKeySpec
import kotlinx.serialization.Serializable
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json

internal class MissingMedia : IOException()
internal class UnsupportedMedia : IOException()

/** No filenames or untrusted request values are interpolated into MediaStore SQL or URIs. */
internal class GalleryCatalog(private val resolver: ContentResolver) {
    @Serializable
    private data class Item(
        val id: String,
        val name: String,
        val album: String,
        val mime: String,
        val video: Boolean,
        val size: Long,
        val width: Int,
        val height: Int,
        val added: Long,
        val captured: Long,
        val duration: Long,
    )

    @Serializable
    private data class Album(val id: String, val name: String, val cover: String, val count: Int)

    @Serializable
    private data class Page(
        val items: List<Item> = emptyList(),
        val albums: List<Album> = emptyList(),
        val next: Int? = null,
        val scope: String,
    )

    private data class Locator(val id: Long, val volume: String, val video: Boolean, val added: Long) {
        fun uri(): Uri {
            val collection = if (video) MediaStore.Video.Media.getContentUri(volume)
                else MediaStore.Images.Media.getContentUri(volume)
            return ContentUris.withAppendedId(collection, id)
        }
    }

    private data class Folder(val volume: String, val path: String?)
    private data class Group(val name: String, val cover: Locator, var count: Int = 1)
    private val key = SecretKeySpec(ByteArray(32).also(SecureRandom()::nextBytes), "HmacSHA256")
    private val handles = object : LinkedHashMap<String, Locator>(64, 0.75f, true) {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<String, Locator>?) = size > 4096
    }
    private var groups: Map<Folder, Group>? = null
    private var albumHandles: Map<String, Folder> = emptyMap()

    // Only the gallery socket worker uses this catalog. An observer increments its revision
    // separately, allowing the worker to refresh the index without sharing cursor state.
    fun invalidateAlbums() {
        groups = null
        albumHandles = emptyMap()
    }

    private fun opaque(value: String): String {
        val mac = Mac.getInstance("HmacSHA256")
        mac.init(key)
        return key16(mac.doFinal(value.encodeToByteArray()).copyOf(16))
    }

    private fun remember(locator: Locator): String {
        val id = opaque("media:${locator.volume}:${locator.id}:${locator.video}:${locator.added}")
        handles[id] = locator
        return id
    }

    private fun albumId(folder: Folder) = opaque("album:${folder.volume}:${folder.path ?: ""}")

    fun list(request: GalleryWire.Request.ListMedia, scope: GalleryAccess.Scope, signal: CancellationSignal): ByteArray {
        val coverage = when {
            scope.photos && scope.videos -> "full"
            scope.selected -> "selected"
            scope.photos -> "photos"
            else -> "videos"
        }
        val page = if (request.view == View.ALBUMS) {
            val index = albumIndex(scope, signal)
            val matching = index.entries.asSequence()
                .filter { it.value.name.contains(request.search, ignoreCase = true) }
                .drop(request.offset).take(GalleryWire.PAGE_SIZE + 1).toList()
            Page(
                albums = matching.take(GalleryWire.PAGE_SIZE).map { (folder, group) ->
                    Album(albumId(folder), group.name, remember(group.cover), group.count)
                },
                next = nextOffset(request.offset, matching.size, GalleryWire.PAGE_SIZE),
                scope = coverage,
            )
        } else {
            val folder = request.album?.let { findAlbum(it, scope, signal) }
            val items = ArrayList<Item>(GalleryWire.PAGE_SIZE + 1)
            query(scope, signal, request.view, folder, request.search, request.sort, request.offset, GalleryWire.PAGE_SIZE + 1)?.use { rows ->
                while (rows.moveToNext() && items.size <= GalleryWire.PAGE_SIZE) items.add(item(rows))
            }
            Page(
                items = items.take(GalleryWire.PAGE_SIZE),
                next = nextOffset(request.offset, items.size, GalleryWire.PAGE_SIZE),
                scope = coverage,
            )
        }
        return Json.encodeToString(page).encodeToByteArray().also { require(it.size <= GalleryWire.MAX_CATALOG) }
    }

    fun thumbnail(id: String, scope: GalleryAccess.Scope, signal: CancellationSignal): ByteArray {
        val (locator, _) = resolve(id, scope, signal)
        val bitmap = resolver.loadThumbnail(locator.uri(), Size(320, 320), signal)
        try {
            val output = ByteArrayOutputStream(32 * 1024)
            if (!bitmap.compress(Bitmap.CompressFormat.JPEG, 82, output) || output.size() > GalleryWire.MAX_THUMBNAIL) {
                throw UnsupportedMedia()
            }
            return output.toByteArray()
        } finally {
            bitmap.recycle()
        }
    }

    fun read(request: GalleryWire.Request.Read, scope: GalleryAccess.Scope, signal: CancellationSignal): ByteArray {
        val (locator, item) = resolve(request.id, scope, signal)
        if (request.offset >= item.size) throw MissingMedia()
        val count = minOf(request.length.toLong(), item.size - request.offset).toInt()
        return resolver.openAssetFileDescriptor(locator.uri(), "r", signal)?.use { descriptor ->
            descriptor.createInputStream().use { input ->
                // The file channel seeks directly. A provider backed by a pipe fails this operation.
                val channel = input.channel
                channel.position(Math.addExact(descriptor.startOffset, request.offset))
                val bytes = ByteArray(count)
                val target = java.nio.ByteBuffer.wrap(bytes)
                while (target.hasRemaining()) {
                    signal.throwIfCanceled()
                    // Reading through the channel preserves the exact range for asset slices.
                    if (channel.read(target) <= 0) throw MissingMedia()
                }
                bytes
            }
        } ?: throw MissingMedia()
    }

    fun download(request: GalleryWire.Request.Download, scope: GalleryAccess.Scope, signal: CancellationSignal): Pair<List<PickedFile>, Int?> {
        val album = request.album
        if (album == null) {
            return request.ids.map { id ->
                val (locator, item) = resolve(id, scope, signal)
                picked(locator, item)
            } to null
        }
        val folder = findAlbum(album, scope, signal)
        val result = ArrayList<PickedFile>(FileLimits.MAX_FILES + 1)
        query(scope, signal, folder = folder, offset = request.offset, limit = FileLimits.MAX_FILES + 1)?.use { cursor ->
            while (cursor.moveToNext() && result.size <= FileLimits.MAX_FILES) {
                val locator = locator(cursor)
                result.add(picked(locator, item(cursor, locator)))
            }
        }
        return result.take(FileLimits.MAX_FILES) to nextOffset(request.offset, result.size, FileLimits.MAX_FILES)
    }

    private fun picked(locator: Locator, item: Item): PickedFile =
        PickedFile(locator.uri(), FileNames.sanitize(item.name), item.size, item.mime)

    private fun resolve(id: String, scope: GalleryAccess.Scope, signal: CancellationSignal): Pair<Locator, Item> {
        val locator = handles[id] ?: throw MissingMedia()
        val result = query(scope, signal, locator = locator, limit = 1)?.use { cursor ->
            if (cursor.moveToFirst() && locator(cursor) == locator) locator to item(cursor, locator) else null
        }
        return result ?: throw MissingMedia()
    }

    private fun findAlbum(id: String, scope: GalleryAccess.Scope, signal: CancellationSignal): Folder {
        albumIndex(scope, signal)
        return albumHandles[id] ?: throw MissingMedia()
    }

    private fun albumIndex(scope: GalleryAccess.Scope, signal: CancellationSignal): Map<Folder, Group> {
        groups?.let { return it }
        val grouped = LinkedHashMap<Folder, Group>()
        query(scope, signal, albumScan = true)?.use { rows ->
            while (rows.moveToNext()) {
                signal.throwIfCanceled()
                val locator = locator(rows)
                val folder = Folder(locator.volume, rows.text(4))
                val name = rows.text(5)?.takeIf(String::isNotBlank)
                    ?: folder.path?.trimEnd('/')?.substringAfterLast('/')?.takeIf(String::isNotBlank)
                    ?: locator.volume
                val previous = grouped[folder]
                if (previous == null) {
                    if (grouped.size >= 4096) throw UnsupportedMedia()
                    grouped[folder] = Group(name.take(160), locator)
                } else {
                    previous.count++
                }
            }
        }
        albumHandles = grouped.keys.associateBy(::albumId)
        groups = grouped
        return grouped
    }

    private fun query(
        scope: GalleryAccess.Scope,
        signal: CancellationSignal,
        view: View = View.ALL,
        folder: Folder? = null,
        search: String = "",
        sort: Sort = Sort.DATE,
        offset: Int = 0,
        limit: Int? = null,
        locator: Locator? = null,
        albumScan: Boolean = false,
    ): Cursor? {
        val photos = view != View.VIDEOS && (scope.photos || scope.selected)
        val videos = view != View.PHOTOS && (scope.videos || scope.selected)
        if (!photos && !videos) return null
        val types = buildList {
            if (photos) add(FileColumns.MEDIA_TYPE_IMAGE.toString())
            if (videos) add(FileColumns.MEDIA_TYPE_VIDEO.toString())
        }
        val conditions = mutableListOf(
            "${FileColumns.MEDIA_TYPE} IN (${types.joinToString { "?" }})",
            "${MediaColumns.IS_PENDING} = 0",
        )
        val args = types.toMutableList()
        if (Build.VERSION.SDK_INT >= 30) conditions += "${MediaColumns.IS_TRASHED} = 0"
        if (folder != null) {
            conditions += "${MediaColumns.VOLUME_NAME} = ?"
            args += folder.volume
            if (folder.path == null) conditions += "${MediaColumns.RELATIVE_PATH} IS NULL"
            else {
                conditions += "${MediaColumns.RELATIVE_PATH} = ?"
                args += folder.path
            }
        }
        if (locator != null) {
            conditions += "${MediaColumns.VOLUME_NAME} = ? AND ${MediaColumns._ID} = ?"
            args += locator.volume
            args += locator.id.toString()
        }
        if (search.isNotBlank()) {
            conditions += "(INSTR(LOWER(${MediaColumns.DISPLAY_NAME}), LOWER(?)) > 0 OR INSTR(LOWER(${MediaColumns.BUCKET_DISPLAY_NAME}), LOWER(?)) > 0)"
            args += search
            args += search
        }
        if (view == View.RECENT) {
            conditions += "${MediaColumns.DATE_ADDED} >= ?"
            args += (System.currentTimeMillis() / 1000 - 30 * 86400).toString()
        }
        conditions += "${MediaColumns.SIZE} BETWEEN 1 AND ${FeatureLimits.MAX_SAFE_INTEGER}"
        val order = when (sort) {
            Sort.DATE -> "${MediaColumns.DATE_ADDED} DESC"
            Sort.NAME -> "${MediaColumns.DISPLAY_NAME} COLLATE NOCASE ASC"
            Sort.SIZE -> "${MediaColumns.SIZE} DESC"
            Sort.TYPE -> "${FileColumns.MEDIA_TYPE} ASC, ${MediaColumns.DATE_ADDED} DESC"
        }
        return resolver.query(COLLECTION, if (albumScan) ALBUM_COLUMNS else ITEM_COLUMNS, Bundle().apply {
            putString(ContentResolver.QUERY_ARG_SQL_SELECTION, conditions.joinToString(" AND "))
            putStringArray(ContentResolver.QUERY_ARG_SQL_SELECTION_ARGS, args.toTypedArray())
            putString(ContentResolver.QUERY_ARG_SQL_SORT_ORDER, "$order, ${MediaColumns.VOLUME_NAME}, ${MediaColumns._ID} DESC")
            if (limit != null) {
                putInt(ContentResolver.QUERY_ARG_LIMIT, limit)
                putInt(ContentResolver.QUERY_ARG_OFFSET, offset)
            }
        }, signal)
    }

    private fun locator(row: Cursor): Locator {
        val volume = row.getString(1)
        require(volume.matches(VOLUME))
        return Locator(row.getLong(0), volume, row.getInt(2) == FileColumns.MEDIA_TYPE_VIDEO, row.getLong(3))
    }

    private fun item(row: Cursor, locator: Locator = locator(row)): Item = Item(
        remember(locator),
        row.text(6)?.take(160) ?: "Media",
        row.text(5)?.take(160) ?: "",
        row.text(7)?.takeIf { it.matches(MIME) } ?: "application/octet-stream",
        locator.video,
        row.getLong(8),
        row.getInt(9).coerceIn(0, 100_000),
        row.getInt(10).coerceIn(0, 100_000),
        locator.added.coerceIn(0, 253402300799) * 1000,
        row.getLong(11).coerceIn(0, 253402300799999),
        row.getLong(12).coerceIn(0, FeatureLimits.MAX_SAFE_INTEGER),
    )

    private fun Cursor.text(index: Int): String? = if (isNull(index)) null else getString(index)

    companion object {
        val COLLECTION: Uri = MediaStore.Files.getContentUri(MediaStore.VOLUME_EXTERNAL)
        private val VOLUME = Regex("[a-zA-Z0-9_-]{1,64}")
        private val MIME = Regex("(image|video)/[a-zA-Z0-9.+_-]{1,64}")
        private val ALBUM_COLUMNS = arrayOf(
            MediaColumns._ID, MediaColumns.VOLUME_NAME, FileColumns.MEDIA_TYPE, MediaColumns.DATE_ADDED,
            MediaColumns.RELATIVE_PATH, MediaColumns.BUCKET_DISPLAY_NAME,
        )
        private val ITEM_COLUMNS = ALBUM_COLUMNS + arrayOf(
            MediaColumns.DISPLAY_NAME, MediaColumns.MIME_TYPE, MediaColumns.SIZE, MediaColumns.WIDTH,
            MediaColumns.HEIGHT, MediaColumns.DATE_TAKEN, MediaColumns.DURATION,
        )

        private fun nextOffset(offset: Int, count: Int, limit: Int): Int? =
            if (count > limit && offset <= Int.MAX_VALUE - limit) offset + limit else null
    }
}
