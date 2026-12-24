package io.github.hellcatxyz.openlink.connection

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.BatteryManager
import android.os.Build
import android.provider.Settings
import io.github.hellcatxyz.openlink.core.protocol.Message
import io.github.hellcatxyz.openlink.core.protocol.PowerSource
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.flow.distinctUntilChanged

/** Real device facts and battery state from Android APIs. Nothing is invented. */
object DeviceReporter {
    /** The user-visible device name (Settings, About phone), else the model. 1–63 bytes. */
    fun deviceName(context: Context): String {
        val name = Settings.Global.getString(context.contentResolver, Settings.Global.DEVICE_NAME)?.trim()
        return truncate(if (name.isNullOrEmpty()) Build.MODEL.orEmpty().ifEmpty { "Android phone" } else name, 63)
    }

    fun deviceInfo(): Message.DeviceInfo = Message.DeviceInfo(
        model = truncate(Build.MODEL.orEmpty().ifEmpty { "Unknown" }, 64),
        manufacturer = truncate(Build.MANUFACTURER.orEmpty().ifEmpty { "Unknown" }, 64),
        osVersion = truncate(Build.VERSION.RELEASE.orEmpty().ifEmpty { Build.VERSION.SDK_INT.toString() }, 32),
        apiLevel = Build.VERSION.SDK_INT.takeIf { it in 1..1000 },
    )

    private fun truncate(text: String, maxBytes: Int): String {
        var end = text.length
        while (text.substring(0, end).encodeToByteArray().size > maxBytes) end--
        return text.substring(0, end)
    }

    private fun battery(intent: Intent): Message.Battery? {
        val level = intent.getIntExtra(BatteryManager.EXTRA_LEVEL, -1)
        val scale = intent.getIntExtra(BatteryManager.EXTRA_SCALE, -1)
        if (level < 0 || scale <= 0) return null
        val status = intent.getIntExtra(BatteryManager.EXTRA_STATUS, -1)
        val plugged = when (intent.getIntExtra(BatteryManager.EXTRA_PLUGGED, 0)) {
            0 -> PowerSource.NONE
            BatteryManager.BATTERY_PLUGGED_AC -> PowerSource.AC
            BatteryManager.BATTERY_PLUGGED_USB -> PowerSource.USB
            BatteryManager.BATTERY_PLUGGED_WIRELESS -> PowerSource.WIRELESS
            8 -> PowerSource.DOCK // BATTERY_PLUGGED_DOCK, API 33
            else -> PowerSource.UNKNOWN
        }
        val charging = status == BatteryManager.BATTERY_STATUS_CHARGING ||
            (status == BatteryManager.BATTERY_STATUS_FULL && plugged != PowerSource.NONE)
        return Message.Battery((level * 100 / scale).coerceIn(0, 100), charging, plugged)
    }

    /** Battery changes as Android broadcasts them (event-driven, no polling). */
    fun batteryUpdates(context: Context): Flow<Message.Battery> = callbackFlow {
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) {
                battery(intent)?.let { trySend(it) }
            }
        }
        val sticky = context.registerReceiver(receiver, IntentFilter(Intent.ACTION_BATTERY_CHANGED))
        sticky?.let { battery(it) }?.let { trySend(it) }
        awaitClose { context.unregisterReceiver(receiver) }
    }.distinctUntilChanged()
}
