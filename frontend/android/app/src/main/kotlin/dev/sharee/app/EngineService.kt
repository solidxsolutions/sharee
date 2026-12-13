package dev.sharee.app

import android.annotation.SuppressLint
import android.app.ActivityManager
import android.app.Service
import android.content.BroadcastReceiver
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.bluetooth.BluetoothAdapter
import android.media.MediaScannerConnection
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Environment
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.PowerManager
import android.provider.Settings
import android.util.Log
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import org.json.JSONObject
import java.io.File
import kotlin.concurrent.thread

/**
 * Keeps the engine running, also while the app is not on screen, and carries out what
 * it asks for (see backend/platform-android).
 */
class EngineService : Service() {
    companion object {
        private const val TAG = "Sharee"
        const val EXTRA_ACTION = "action"

        /** null = not started yet, "" = running, anything else = why it failed. */
        @Volatile
        var status: String? = null
            private set

        @Volatile
        private var instance: EngineService? = null

        fun start(context: Context) {
            ContextCompat.startForegroundService(context, Intent(context, EngineService::class.java))
        }

        fun configDir(context: Context) = File(context.filesDir, "engine")

        /** The user answered the permission questions. */
        fun permissionsChanged() {
            instance?.radio?.reportCaps()
        }

        fun prefs(context: Context) =
            context.getSharedPreferences("service", Context.MODE_PRIVATE)!!
    }

    private val main = Handler(Looper.getMainLooper())
    private lateinit var notes: Notifications
    private lateinit var radio: Radio
    private lateinit var multicast: WifiManager.MulticastLock
    private lateinit var wifiLock: WifiManager.WifiLock
    private lateinit var wakeLock: PowerManager.WakeLock

    @Volatile
    private var running = true
    private var keepRunning = true

    private val bluetoothChanged = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) = radio.reportCaps()
    }

    private val networkChanged = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: Network) = Native.networkChanged()
        override fun onLost(network: Network) = Native.networkChanged()
        override fun onLinkPropertiesChanged(network: Network, link: LinkProperties) =
            Native.networkChanged()
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        notes = Notifications(this)
        goForeground()
        instance = this
        radio = Radio(this)

        val wifi = applicationContext.getSystemService(WIFI_SERVICE) as WifiManager
        // Without this Android drops the announcements other devices send.
        multicast = wifi.createMulticastLock("sharee:discovery").apply {
            setReferenceCounted(false)
            acquire()
        }
        @Suppress("DEPRECATION")
        wifiLock = wifi.createWifiLock(
            if (Build.VERSION.SDK_INT >= 29) WifiManager.WIFI_MODE_FULL_LOW_LATENCY
            else WifiManager.WIFI_MODE_FULL_HIGH_PERF,
            "sharee:transfer",
        ).apply { setReferenceCounted(false) }
        wakeLock = (getSystemService(POWER_SERVICE) as PowerManager)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "sharee:transfer")
            .apply { setReferenceCounted(false) }

        ContextCompat.registerReceiver(
            this,
            bluetoothChanged,
            IntentFilter(BluetoothAdapter.ACTION_STATE_CHANGED),
            ContextCompat.RECEIVER_EXPORTED,
        )
        connectivity().registerNetworkCallback(
            NetworkRequest.Builder()
                .addTransportType(NetworkCapabilities.TRANSPORT_WIFI)
                .removeCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
                .build(),
            networkChanged,
        )
        thread(name = "sharee-events") { run() }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        goForeground() // every startForegroundService() must be followed by this
        intent?.getStringExtra(EXTRA_ACTION)?.let { Native.action(it) }
        return START_STICKY
    }

    private fun goForeground() {
        try {
            ServiceCompat.startForeground(
                this,
                Notifications.SERVICE_ID,
                notes.service(),
                if (Build.VERSION.SDK_INT >= 29) ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE else 0,
            )
        } catch (e: Exception) {
            // Not allowed right now (restarted in the background): try again later.
            Log.w(TAG, "foreground: $e")
        }
    }

    /** The app was swiped away. */
    override fun onTaskRemoved(rootIntent: Intent?) {
        if (!keepRunning) {
            Native.action("quit")
        }
    }

    override fun onDestroy() {
        running = false
        instance = null
        connectivity().unregisterNetworkCallback(networkChanged)
        unregisterReceiver(bluetoothChanged)
        radio.close()
        Native.stop()
        status = null
        multicast.release()
        wifiLock.release()
        wakeLock.release()
        super.onDestroy()
    }

    private fun connectivity() = getSystemService(CONNECTIVITY_SERVICE) as ConnectivityManager

    // ------------------------------------------------------------------ engine

    private fun startEngine() {
        val downloads = File(
            @Suppress("DEPRECATION")
            Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS),
            "Sharee",
        )
        status = try {
            Native.start(configDir(this).path, downloads.path, deviceName())
        } catch (e: Throwable) {
            e.toString()
        }
        if (!status.isNullOrEmpty()) {
            Log.e(TAG, "engine: $status")
        }
        radio.reportCaps()
    }

    private fun deviceName(): String =
        Settings.Global.getString(contentResolver, "device_name")?.takeIf { it.isNotBlank() }
            ?: Build.MODEL

    /** The event thread. */
    private fun run() {
        Files.clearCopies(this)
        startEngine()
        while (running) {
            val event = Native.nextEvent() ?: continue
            try {
                handle(JSONObject(event))
            } catch (e: Exception) {
                Log.e(TAG, "event $event", e)
            }
        }
    }

    private fun handle(e: JSONObject) {
        when (e.getString("event")) {
            "notify" -> notes.show(e)
            "unnotify" -> notes.hide(e.getString("key"))
            "ble" -> radio.ble(e.getString("advertise"), e.getString("name"), e.getBoolean("scan"))
            "host" -> radio.host(e.getLong("id"), e.getString("ssid"), e.getString("pass"))
            "unhost" -> radio.unhost()
            "join" -> radio.join(e.getLong("id"), e.getString("ssid"), e.getString("pass"))
            "unjoin" -> radio.unjoin()
            "status" -> setStatus(e.getBoolean("active"), e.getBoolean("keep"))
            "autostart" -> prefs(this).edit().putBoolean("autostart", e.getBoolean("on")).apply()
            "received" -> {
                val paths = e.getJSONArray("paths")
                MediaScannerConnection.scanFile(
                    this, Array(paths.length()) { paths.getString(it) }, null, null,
                )
            }
            "copy" -> main.post {
                (getSystemService(CLIPBOARD_SERVICE) as ClipboardManager)
                    .setPrimaryClip(ClipData.newPlainText("Sharee", e.getString("text")))
            }
            "open" -> main.post { Files.open(this, e.getString("path")) }
            "show_folder" -> main.post { Files.showDownloads(this) }
            "show" -> main.post {
                startActivity(
                    Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                )
            }
            "restart" -> {
                status = null
                Native.stop()
                startEngine()
            }
            "stop" -> {
                running = false
                main.post { quit() }
            }
        }
    }

    @SuppressLint("WakelockTimeout") // released when the transfer ends
    private fun setStatus(active: Boolean, keep: Boolean) {
        keepRunning = keep
        if (active) {
            wakeLock.acquire()
            wifiLock.acquire()
        } else {
            wakeLock.release()
            wifiLock.release()
        }
    }

    private fun quit() {
        (getSystemService(ACTIVITY_SERVICE) as ActivityManager).appTasks
            .forEach { it.finishAndRemoveTask() }
        ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
        stopSelf()
    }
}
