package io.github.hellcatxyz.openlink.gallery

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager.PERMISSION_GRANTED
import android.os.Build
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow

internal class GalleryAccess(private val context: Context) {
    private val revision = MutableStateFlow(0L)
    val changes = revision.asStateFlow()
    private var lastScope: Scope? = null

    data class Scope(val photos: Boolean, val videos: Boolean, val selected: Boolean) {
        val available: Boolean get() = photos || videos || selected
    }

    fun current(): Scope = when {
        Build.VERSION.SDK_INT >= 34 -> Scope(
            photos = granted(Manifest.permission.READ_MEDIA_IMAGES),
            videos = granted(Manifest.permission.READ_MEDIA_VIDEO),
            selected = granted(Manifest.permission.READ_MEDIA_VISUAL_USER_SELECTED),
        )
        Build.VERSION.SDK_INT >= 33 -> Scope(
            photos = granted(Manifest.permission.READ_MEDIA_IMAGES),
            videos = granted(Manifest.permission.READ_MEDIA_VIDEO),
            selected = false,
        )
        else -> {
            val storage = granted(Manifest.permission.READ_EXTERNAL_STORAGE)
            Scope(storage, storage, false)
        }
    }

    fun permissions(): Array<String> = when {
        Build.VERSION.SDK_INT >= 34 -> arrayOf(
            Manifest.permission.READ_MEDIA_IMAGES,
            Manifest.permission.READ_MEDIA_VIDEO,
            Manifest.permission.READ_MEDIA_VISUAL_USER_SELECTED,
        )
        Build.VERSION.SDK_INT >= 33 -> arrayOf(Manifest.permission.READ_MEDIA_IMAGES, Manifest.permission.READ_MEDIA_VIDEO)
        else -> arrayOf(Manifest.permission.READ_EXTERNAL_STORAGE)
    }

    /**
     * Permission results and activity resumes are security boundaries. The selected
     * set can change without its permission bit changing (including in Settings).
     * Ordinary resumes with unchanged full or denied access need not close a lease.
     */
    @Synchronized
    fun refresh(selectionChanged: Boolean = false) {
        val scope = current()
        val partial = scope.selected && !(scope.photos && scope.videos)
        if (selectionChanged || scope != lastScope || partial) {
            lastScope = scope
            revision.value += 1
        }
    }

    private fun granted(permission: String) = context.checkSelfPermission(permission) == PERMISSION_GRANTED
}
