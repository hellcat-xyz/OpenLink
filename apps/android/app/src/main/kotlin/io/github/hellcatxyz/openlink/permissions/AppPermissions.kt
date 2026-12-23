package io.github.hellcatxyz.openlink.permissions

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.core.content.ContextCompat

/** A runtime permission OpenLink uses, with the reason shown before it is requested. */
enum class AppPermission(
    val manifestName: String,
    /** First API level where the permission is a runtime permission. */
    val sinceSdk: Int,
    val title: String,
    val reason: String,
    val required: Boolean,
) {
    LOCAL_NETWORK(
        manifestName = "android.permission.ACCESS_LOCAL_NETWORK",
        sinceSdk = 37,
        title = "Local network",
        reason = "Needed to find your PC and connect to it on your Wi-Fi network. Without it, Android blocks the connection.",
        required = true,
    ),
    NOTIFICATIONS(
        manifestName = Manifest.permission.POST_NOTIFICATIONS,
        sinceSdk = 33,
        title = "Notifications",
        reason = "Shows the connection status notification that keeps OpenLink connected in the background.",
        required = false,
    ),
    CAMERA(
        manifestName = Manifest.permission.CAMERA,
        sinceSdk = 23,
        title = "Camera",
        reason = "Used only to scan the pairing QR code shown on your PC.",
        required = false,
    ),
    ;

    /** Whether the permission exists as a runtime permission on this device. */
    val applies: Boolean get() = Build.VERSION.SDK_INT >= sinceSdk

    fun isGranted(context: Context): Boolean =
        !applies || ContextCompat.checkSelfPermission(context, manifestName) == PackageManager.PERMISSION_GRANTED
}

/** Opens this app's system settings page, where denied permissions can be granted again. */
fun openAppSettings(context: Context) {
    val intent = Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", context.packageName, null))
        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    context.startActivity(intent)
}
