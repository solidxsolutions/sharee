package dev.sharee.app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import androidx.core.app.NotificationCompat
import org.json.JSONObject

class Notifications(private val context: Context) {
    companion object {
        const val SERVICE_ID = 1
        private const val EVENT_ID = 2
        private const val SERVICE = "service"
        private const val REQUESTS = "requests"
        private const val TRANSFERS = "transfers"
    }

    private val manager =
        context.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager

    init {
        fun channel(id: String, name: Int, importance: Int) = manager.createNotificationChannel(
            NotificationChannel(id, context.getString(name), importance),
        )
        channel(SERVICE, R.string.channel_service, NotificationManager.IMPORTANCE_MIN)
        channel(REQUESTS, R.string.channel_requests, NotificationManager.IMPORTANCE_HIGH)
        channel(TRANSFERS, R.string.channel_transfers, NotificationManager.IMPORTANCE_DEFAULT)
    }

    /** The one Android requires while Sharee runs in the background. */
    fun service(): Notification = NotificationCompat.Builder(context, SERVICE)
        .setSmallIcon(R.drawable.ic_notification)
        .setContentTitle(context.getString(R.string.service_title))
        .setContentIntent(tap("show"))
        .addAction(0, context.getString(R.string.service_stop), background("quit"))
        .setOngoing(true)
        .setShowWhen(false)
        .setPriority(NotificationCompat.PRIORITY_MIN)
        .build()

    fun show(e: JSONObject) {
        val urgent = e.getBoolean("urgent")
        val b = NotificationCompat.Builder(context, if (urgent) REQUESTS else TRANSFERS)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(e.getString("title"))
            .setContentText(e.getString("body"))
            .setStyle(NotificationCompat.BigTextStyle().bigText(e.getString("body")))
            .setContentIntent(tap(e.getString("launch")))
            .setPriority(
                if (urgent) NotificationCompat.PRIORITY_HIGH else NotificationCompat.PRIORITY_DEFAULT,
            )
            .setAutoCancel(true)
            .setSilent(!e.getBoolean("sound"))
            // On its own: Android would fold several into one without buttons.
            .setGroup(e.getString("key"))
        val buttons = e.getJSONArray("buttons")
        for (i in 0 until buttons.length()) {
            val button = buttons.getJSONObject(i)
            val arg = button.getString("arg")
            // Opening a file or joining a network needs the app on screen.
            val opens = arg.startsWith("show") || arg == "invite:yes"
            b.addAction(0, button.getString("label"), if (opens) tap(arg) else background(arg))
        }
        manager.notify(e.getString("key"), EVENT_ID, b.build())
    }

    fun hide(key: String) = manager.cancel(key, EVENT_ID)

    // The data makes every action's intent distinct.
    private fun intent(target: Class<*>, arg: String) = Intent(context, target)
        .setData(Uri.fromParts("sharee", arg, null))
        .putExtra(EngineService.EXTRA_ACTION, arg)

    private val flags = PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT

    private fun tap(arg: String): PendingIntent =
        PendingIntent.getActivity(context, 0, intent(ActionActivity::class.java, arg), flags)

    private fun background(arg: String): PendingIntent =
        PendingIntent.getForegroundService(context, 0, intent(EngineService::class.java, arg), flags)
}
