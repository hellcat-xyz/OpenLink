package io.github.hellcatxyz.openlink.spike

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Bundle
import android.widget.TextView

/**
 * M2.1 spike S3 launcher (debug builds only). Starts or stops [SpikeConnectionService] from the
 * foreground, where starting a foreground service is allowed, then finishes.
 *
 * ```
 * adb shell am start -n io.github.hellcatxyz.openlink/.spike.SpikeActivity \
 *   --es host <PC address> --ei port <port> --es fp <PC fingerprint hex>
 * adb shell am start -n io.github.hellcatxyz.openlink/.spike.SpikeActivity --ez stop true
 * ```
 */
class SpikeActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val log = SpikeLog(this)
        val granted = listOf(Manifest.permission.ACCESS_LOCAL_NETWORK, Manifest.permission.POST_NOTIFICATIONS)
            .associateWith { checkSelfPermission(it) == PackageManager.PERMISSION_GRANTED }
        log.write("activity permissions $granted")
        val service = Intent(this, SpikeConnectionService::class.java)
        if (intent.getBooleanExtra("stop", false)) {
            service.action = SpikeConnectionService.ACTION_STOP
            startService(service)
        } else {
            if (intent.getBooleanExtra("clear", false)) log.clear()
            service.putExtra(SpikeConnectionService.EXTRA_HOST, intent.getStringExtra("host"))
                .putExtra(SpikeConnectionService.EXTRA_PORT, intent.getIntExtra("port", 0))
                .putExtra(SpikeConnectionService.EXTRA_FP, intent.getStringExtra("fp"))
            startForegroundService(service)
        }
        setContentView(TextView(this).apply { text = "OpenLink S3 spike: $granted" })
        finish()
    }
}
