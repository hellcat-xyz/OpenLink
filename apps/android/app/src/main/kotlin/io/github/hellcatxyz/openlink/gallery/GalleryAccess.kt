package io.github.hellcatxyz.openlink.gallery

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager.PERMISSION_GRANTED
import android.os.Build
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update

internal class GalleryAccess(private val context: Context) {
    private val revision = MutableStateFlow(0L)
    val changes = revision.asStateFlow()

    data class Scope(val photos: Boolean, val videos: Boolean, val selected: Boolean) {
        val available: Boolean get() = photos || videos || selected
    }

    fun current(): Scope {
        if (Build.VERSION.SDK_INT < 33) {
            val granted = granted(Manifest.permission.READ_EXTERNAL_STORAGE)
            return Scope(granted, granted, false)
        }
        return Scope(
            granted(Manifest.permission.READ_MEDIA_IMAGES),
            granted(Manifest.permission.READ_MEDIA_VIDEO),
            Build.VERSION.SDK_INT >= 34 && granted(Manifest.permission.READ_MEDIA_VISUAL_USER_SELECTED),
        )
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

    fun refresh() {
        revision.update { it + 1 }
    }

    private fun granted(permission: String) = context.checkSelfPermission(permission) == PERMISSION_GRANTED
}
