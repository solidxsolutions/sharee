package dev.sharee.app

import android.app.Activity
import android.content.Intent
import android.os.Bundle

/**
 * A tapped notification. Not exported, so other apps can't answer requests by sending
 * the same intents.
 */
class ActionActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val arg = intent.getStringExtra(EngineService.EXTRA_ACTION) ?: "show"
        val opensFile = arg.startsWith("show:") && EngineService.status == ""
        if (!opensFile) {
            startActivity(
                Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
            )
        }
        if (arg != "show") {
            Native.action(arg)
        }
        finish()
    }
}
