package io.github.hellcatxyz.openlink

import android.Manifest
import android.content.Context
import android.content.ContextWrapper
import android.content.pm.PackageManager
import android.os.Build
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.github.hellcatxyz.openlink.gallery.GalleryAccess
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class GalleryAccessRefreshTest {
    private class Permissions(context: Context) : ContextWrapper(context) {
        val allowed = mutableSetOf<String>()

        override fun checkSelfPermission(permission: String): Int =
            if (permission in allowed) PackageManager.PERMISSION_GRANTED else PackageManager.PERMISSION_DENIED
    }

    private val context = Permissions(InstrumentationRegistry.getInstrumentation().targetContext)
    private val access = GalleryAccess(context)

    @Test
    fun unchangedFullOrDeniedScopeDoesNotResetOnEveryResume() {
        assertFalse(access.current().available)
        access.refresh()
        val denied = access.changes.value
        access.refresh()
        assertEquals(denied, access.changes.value)

        if (Build.VERSION.SDK_INT >= 33) {
            context.allowed.add(Manifest.permission.READ_MEDIA_IMAGES)
            context.allowed.add(Manifest.permission.READ_MEDIA_VIDEO)
        } else {
            context.allowed.add(Manifest.permission.READ_EXTERNAL_STORAGE)
        }
        access.refresh()
        assertTrue(access.current().photos && access.current().videos)
        val full = access.changes.value
        assertEquals(denied + 1, full)
        access.refresh()
        assertEquals(full, access.changes.value)

        context.allowed.clear()
        access.refresh()
        assertEquals(full + 1, access.changes.value)
        assertFalse(access.current().available)
    }

    @Test
    fun selectedMediaResetsEvenWhenPermissionBitsStayTheSame() {
        assumeTrue(Build.VERSION.SDK_INT >= 34)
        context.allowed.add(Manifest.permission.READ_MEDIA_VISUAL_USER_SELECTED)
        access.refresh()
        val selected = access.changes.value
        assertEquals(GalleryAccess.Scope(false, false, true), access.current())
        access.refresh()
        assertEquals(selected + 1, access.changes.value)
        access.refresh(selectionChanged = true)
        assertEquals(selected + 2, access.changes.value)

        context.allowed.clear()
        access.refresh()
        assertEquals(selected + 3, access.changes.value)
        assertFalse(access.current().available)
    }

    @Test
    fun permissionResultForcesResetEvenWithUnchangedCoverage() {
        access.refresh()
        val before = access.changes.value
        access.refresh(selectionChanged = true)
        assertEquals(before + 1, access.changes.value)
    }

    @Test
    fun mixedFullAndSelectedCoverageStillResetsOnResume() {
        assumeTrue(Build.VERSION.SDK_INT >= 34)
        context.allowed.add(Manifest.permission.READ_MEDIA_IMAGES)
        context.allowed.add(Manifest.permission.READ_MEDIA_VISUAL_USER_SELECTED)
        access.refresh()
        assertEquals(GalleryAccess.Scope(true, false, true), access.current())
        val before = access.changes.value
        access.refresh()
        assertEquals(before + 1, access.changes.value)
    }
}
