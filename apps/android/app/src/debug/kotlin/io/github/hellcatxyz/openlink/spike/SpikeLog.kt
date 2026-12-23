package io.github.hellcatxyz.openlink.spike

import android.content.Context
import android.os.SystemClock
import android.util.Log
import java.io.File
import java.time.Instant

/**
 * Spike log: logcat (tag `OpenLinkS3`) and an append-only file in the app's private storage, so
 * results survive while the phone is disconnected. Read with
 * `adb shell run-as io.github.hellcatxyz.openlink cat files/s3-log.txt`. Synthetic data only.
 */
class SpikeLog(context: Context) {
    private val file = File(context.filesDir, FILE)

    @Synchronized
    fun write(message: String) {
        val line = "${Instant.now()} up=${SystemClock.elapsedRealtime() / 1000}s $message"
        Log.i(TAG, message)
        try {
            file.appendText(line + "\n")
        } catch (e: java.io.IOException) {
            Log.w(TAG, "log file write failed: ${e::class.java.simpleName}")
        }
    }

    fun clear() {
        file.delete()
    }

    companion object {
        const val TAG = "OpenLinkS3"
        const val FILE = "s3-log.txt"
    }
}
