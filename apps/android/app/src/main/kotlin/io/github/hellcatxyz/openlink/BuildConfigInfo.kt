package io.github.hellcatxyz.openlink

import android.content.Context
import android.content.pm.PackageManager

/** App version from the installed package (BuildConfig generation is disabled by default in AGP 9). */
object BuildConfigInfo {
    private var cached: String = "?"

    fun init(context: Context) {
        cached = try {
            val pm = context.packageManager
            val info = if (android.os.Build.VERSION.SDK_INT >= 33) {
                pm.getPackageInfo(context.packageName, PackageManager.PackageInfoFlags.of(0))
            } else {
                @Suppress("DEPRECATION")
                pm.getPackageInfo(context.packageName, 0)
            }
            info.versionName ?: "?"
        } catch (_: PackageManager.NameNotFoundException) {
            "?"
        }
    }

    fun versionName(): String = cached
}
