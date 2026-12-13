package dev.sharee.app

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import androidx.core.content.ContextCompat
import androidx.core.content.IntentCompat
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel
import java.util.concurrent.Executors

class MainActivity : FlutterActivity() {
    private companion object {
        const val PICK_FILES = 10
        const val PICK_FOLDER = 11
        const val PERMISSIONS = 12
    }

    private val worker = Executors.newSingleThreadExecutor()
    private var channel: MethodChannel? = null
    private var picking: MethodChannel.Result? = null

    /** Files shared from another app that the UI has not taken yet. */
    private val shared = ArrayList<String>()
    private var uiReady = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        EngineService.start(this)
        if (savedInstanceState == null) {
            askPermissions()
            receive(intent)
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        receive(intent)
    }

    override fun onDestroy() {
        worker.shutdown()
        super.onDestroy()
    }

    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
        channel = MethodChannel(flutterEngine.dartExecutor.binaryMessenger, "sharee/android")
            .apply { setMethodCallHandler(::onCall) }
    }

    private fun onCall(call: MethodCall, result: MethodChannel.Result) {
        when (call.method) {
            "start" -> start(result)
            "takeShared" -> {
                uiReady = true
                result.success(ArrayList(shared))
                shared.clear()
            }
            "pickFiles" -> pick(
                result,
                PICK_FILES,
                Intent(Intent.ACTION_OPEN_DOCUMENT)
                    .addCategory(Intent.CATEGORY_OPENABLE)
                    .setType("*/*")
                    .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true),
            )
            "pickFolder" -> pick(result, PICK_FOLDER, Intent(Intent.ACTION_OPEN_DOCUMENT_TREE))
            else -> result.notImplemented()
        }
    }

    /** Waits for the engine; answers with its folder, or an error. */
    private fun start(result: MethodChannel.Result) {
        EngineService.start(this)
        worker.execute {
            var waited = 0
            while (EngineService.status == null && waited < 15_000) {
                Thread.sleep(50)
                waited += 50
            }
            val status = EngineService.status ?: "it took too long"
            runOnUiThread {
                if (status.isEmpty()) {
                    result.success(EngineService.configDir(this).path)
                } else {
                    result.error("engine", status, null)
                }
            }
        }
    }

    // ------------------------------------------------------------------- files

    private fun pick(result: MethodChannel.Result, code: Int, intent: Intent) {
        picking?.success(emptyList<String>())
        picking = result
        try {
            @Suppress("DEPRECATION")
            startActivityForResult(intent, code)
        } catch (e: Exception) {
            picking = null
            result.error("pick", "This phone has no file picker.", null)
        }
    }

    @Deprecated("Deprecated in Java")
    override fun onActivityResult(code: Int, resultCode: Int, data: Intent?) {
        if (code != PICK_FILES && code != PICK_FOLDER) {
            @Suppress("DEPRECATION")
            super.onActivityResult(code, resultCode, data)
            return
        }
        val result = picking ?: return
        picking = null
        val uris = ArrayList<Uri>()
        if (resultCode == Activity.RESULT_OK && data != null) {
            val clip = data.clipData
            if (clip != null) {
                for (i in 0 until clip.itemCount) clip.getItemAt(i).uri?.let { uris += it }
            } else {
                data.data?.let { uris += it }
            }
        }
        worker.execute {
            try {
                val paths = if (code == PICK_FOLDER) {
                    uris.map { Files.registerFolder(this, it) }
                } else {
                    uris.mapNotNull { Files.register(this, it) }
                }
                runOnUiThread {
                    if (paths.size < uris.size) {
                        result.error("pick", "Some files couldn't be opened.", null)
                    } else {
                        result.success(paths)
                    }
                }
            } catch (e: Exception) {
                runOnUiThread { result.error("pick", e.message ?: "That folder couldn't be opened.", null) }
            }
        }
    }

    /** "Share > Sharee" in another app. */
    private fun receive(intent: Intent?) {
        if (intent?.action != Intent.ACTION_SEND && intent?.action != Intent.ACTION_SEND_MULTIPLE) {
            return
        }
        if (intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0) {
            return
        }
        val uris = if (intent.action == Intent.ACTION_SEND_MULTIPLE) {
            IntentCompat.getParcelableArrayListExtra(intent, Intent.EXTRA_STREAM, Uri::class.java)
                .orEmpty()
        } else {
            listOfNotNull(IntentCompat.getParcelableExtra(intent, Intent.EXTRA_STREAM, Uri::class.java))
        }
        val text = intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString()
        worker.execute {
            val paths = uris.mapNotNull { Files.register(this, it) }.toMutableList()
            if (uris.isEmpty() && !text.isNullOrEmpty()) {
                paths += Files.text(this, text)
            }
            runOnUiThread {
                if (paths.isEmpty()) return@runOnUiThread
                if (uiReady) {
                    channel?.invokeMethod("shared", paths)
                } else {
                    shared += paths
                }
            }
        }
    }

    // ------------------------------------------------------------- permissions

    private fun askPermissions() {
        val wanted = ArrayList<String>()
        if (Build.VERSION.SDK_INT >= 33) {
            wanted += Manifest.permission.POST_NOTIFICATIONS
            wanted += Manifest.permission.NEARBY_WIFI_DEVICES
        } else {
            wanted += Manifest.permission.ACCESS_COARSE_LOCATION
            wanted += Manifest.permission.ACCESS_FINE_LOCATION
        }
        if (Build.VERSION.SDK_INT >= 31) {
            wanted += Manifest.permission.BLUETOOTH_SCAN
            wanted += Manifest.permission.BLUETOOTH_ADVERTISE
        }
        if (Build.VERSION.SDK_INT <= 29) {
            wanted += Manifest.permission.WRITE_EXTERNAL_STORAGE
        }
        val missing = wanted.filter {
            ContextCompat.checkSelfPermission(this, it) != PackageManager.PERMISSION_GRANTED
        }
        if (missing.isNotEmpty()) {
            requestPermissions(missing.toTypedArray(), PERMISSIONS)
        }
    }

    override fun onRequestPermissionsResult(code: Int, permissions: Array<out String>, results: IntArray) {
        super.onRequestPermissionsResult(code, permissions, results)
        EngineService.permissionsChanged()
    }
}
