package dev.sharee.app

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent

/** "Start Sharee when the phone starts", and again after an update. */
class BootReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val ours = intent.action == Intent.ACTION_BOOT_COMPLETED ||
            intent.action == Intent.ACTION_MY_PACKAGE_REPLACED
        // Off until the engine has run once and told us the setting.
        if (ours && EngineService.prefs(context).getBoolean("autostart", false)) {
            EngineService.start(context)
        }
    }
}
