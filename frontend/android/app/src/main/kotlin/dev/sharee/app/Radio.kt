package dev.sharee.app

import android.Manifest
import android.annotation.SuppressLint
import android.bluetooth.BluetoothManager
import android.bluetooth.BluetoothDevice
import android.bluetooth.le.AdvertiseCallback
import android.bluetooth.le.AdvertiseData
import android.bluetooth.le.AdvertiseSettings
import android.bluetooth.le.AdvertisingSetCallback
import android.bluetooth.le.AdvertisingSetParameters
import android.bluetooth.le.BluetoothLeAdvertiser
import android.bluetooth.le.BluetoothLeScanner
import android.bluetooth.le.ScanCallback
import android.bluetooth.le.ScanFilter
import android.bluetooth.le.ScanResult
import android.bluetooth.le.ScanSettings
import android.content.Context
import android.content.pm.PackageManager
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.net.wifi.WifiNetworkSpecifier
import android.net.wifi.p2p.WifiP2pConfig
import android.net.wifi.p2p.WifiP2pManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.util.Log
import androidx.annotation.RequiresApi
import androidx.core.content.ContextCompat

/**
 * Bluetooth LE beacons (finding devices only: files never go over Bluetooth) and
 * Wi-Fi Direct links. Everything runs on the main thread.
 */
@SuppressLint("MissingPermission") // reportCaps() checks; the rest is in safely { }
class Radio(private val context: Context) {
    private companion object {
        const val TAG = "Sharee"
        const val COMPANY = 0xFFFF // same as core/src/ble_payload.rs
        const val MAGIC: Byte = 0x53
    }

    private val main = Handler(Looper.getMainLooper())
    private val bluetooth =
        (context.getSystemService(Context.BLUETOOTH_SERVICE) as BluetoothManager?)?.adapter
    private val connectivity =
        context.getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager

    private fun granted(permission: String) =
        ContextCompat.checkSelfPermission(context, permission) == PackageManager.PERMISSION_GRANTED

    private fun safely(what: String, block: () -> Unit) {
        main.post {
            try {
                block()
            } catch (e: Exception) {
                Log.w(TAG, "$what: $e")
            }
        }
    }

    fun reportCaps() {
        val location = granted(Manifest.permission.ACCESS_FINE_LOCATION)
        val ble = if (Build.VERSION.SDK_INT >= 31) {
            granted(Manifest.permission.BLUETOOTH_SCAN) &&
                granted(Manifest.permission.BLUETOOTH_ADVERTISE)
        } else {
            location
        }
        val p2p = Build.VERSION.SDK_INT >= 29 &&
            context.packageManager.hasSystemFeature(PackageManager.FEATURE_WIFI_DIRECT) &&
            if (Build.VERSION.SDK_INT >= 33) {
                granted(Manifest.permission.NEARBY_WIFI_DEVICES)
            } else {
                location
            }
        Native.caps(bluetooth != null, bluetooth?.isEnabled == true, ble, p2p)
    }

    fun close() {
        main.post {
            stopBle()
            unjoin()
            unhost()
        }
    }

    // --------------------------------------------------------------- Bluetooth

    private var advertiser: BluetoothLeAdvertiser? = null
    private var beacon: AdvertiseCallback? = null
    private var nameSet: AdvertisingSetCallback? = null
    private var scanner: BluetoothLeScanner? = null

    private val scan = object : ScanCallback() {
        override fun onScanResult(type: Int, result: ScanResult) {
            val data = result.scanRecord?.getManufacturerSpecificData(COMPANY) ?: return
            Native.beacon(data, result.rssi)
        }

        override fun onScanFailed(error: Int) {
            Log.w(TAG, "Bluetooth scan failed: $error")
        }
    }

    private fun stopBle() {
        try {
            beacon?.let { advertiser?.stopAdvertising(it) }
            nameSet?.let { advertiser?.stopAdvertisingSet(it) }
            scanner?.stopScan(scan)
        } catch (e: Exception) {
            Log.w(TAG, "Bluetooth: $e") // turned off meanwhile
        }
        beacon = null
        nameSet = null
        scanner = null
    }

    private fun data(hex: String) = AdvertiseData.Builder()
        .addManufacturerData(COMPANY, hex.chunked(2).map { it.toInt(16).toByte() }.toByteArray())
        .build()

    fun ble(advertise: String, name: String, scanning: Boolean) = safely("Bluetooth") {
        stopBle()
        val adapter = bluetooth ?: return@safely
        val extended = adapter.isLeExtendedAdvertisingSupported
        advertiser = adapter.bluetoothLeAdvertiser
        val adv = advertiser
        if (adv != null && advertise.isNotEmpty()) {
            beacon = object : AdvertiseCallback() {
                override fun onStartFailure(error: Int) {
                    Log.w(TAG, "Bluetooth advertising failed: $error")
                }
            }
            adv.startAdvertising(
                AdvertiseSettings.Builder()
                    .setAdvertiseMode(AdvertiseSettings.ADVERTISE_MODE_BALANCED)
                    .setTxPowerLevel(AdvertiseSettings.ADVERTISE_TX_POWER_HIGH)
                    .setConnectable(false)
                    .build(),
                data(advertise),
                beacon,
            )
            if (extended) {
                nameSet = object : AdvertisingSetCallback() {}
                adv.startAdvertisingSet(
                    AdvertisingSetParameters.Builder()
                        .setLegacyMode(false)
                        .setConnectable(false)
                        .setScannable(false)
                        .setInterval(AdvertisingSetParameters.INTERVAL_HIGH)
                        .setPrimaryPhy(BluetoothDevice.PHY_LE_1M)
                        .setSecondaryPhy(BluetoothDevice.PHY_LE_1M)
                        .build(),
                    data(name), null, null, null, nameSet,
                )
            }
        }
        if (scanning) {
            scanner = adapter.bluetoothLeScanner
            val settings = ScanSettings.Builder().setScanMode(ScanSettings.SCAN_MODE_BALANCED)
            if (extended) {
                settings.setLegacy(false).setPhy(ScanSettings.PHY_LE_ALL_SUPPORTED)
            }
            // Filtered scans also work with the screen off.
            val filter = ScanFilter.Builder()
                .setManufacturerData(COMPANY, byteArrayOf(MAGIC), byteArrayOf(-1))
                .build()
            scanner?.startScan(listOf(filter), settings.build(), scan)
        }
    }

    // ------------------------------------------------------ hosting a direct link

    private val p2p = context.getSystemService(Context.WIFI_P2P_SERVICE) as WifiP2pManager?
    private var channel: WifiP2pManager.Channel? = null
    private var hosting = false

    fun host(id: Long, ssid: String, pass: String) {
        if (Build.VERSION.SDK_INT < 29 || p2p == null) {
            Native.reply(id, "this phone can't host one")
            return
        }
        main.post {
            try {
                val ch = channel ?: p2p.initialize(context, Looper.getMainLooper(), null)
                    .also { channel = it }
                if (ch == null) {
                    Native.reply(id, "Wi-Fi Direct is not available")
                    return@post
                }
                // A leftover group would make createGroup fail.
                p2p.removeGroup(ch, listener({ create(id, ch, ssid, pass, true) }, {
                    create(id, ch, ssid, pass, true)
                }))
            } catch (e: Exception) {
                Native.reply(id, e.toString())
            }
        }
    }

    private fun listener(ok: () -> Unit, failed: (Int) -> Unit) =
        object : WifiP2pManager.ActionListener {
            override fun onSuccess() = ok()
            override fun onFailure(reason: Int) = failed(reason)
        }

    @RequiresApi(29)
    private fun create(id: Long, ch: WifiP2pManager.Channel, ssid: String, pass: String, fast: Boolean) {
        try {
            val config = WifiP2pConfig.Builder()
                .setNetworkName(ssid)
                .setPassphrase(pass)
                .setGroupOperatingBand(
                    if (fast) WifiP2pConfig.GROUP_OWNER_BAND_5GHZ else WifiP2pConfig.GROUP_OWNER_BAND_AUTO,
                )
                .build()
            p2p!!.createGroup(ch, config, listener({
                hosting = true
                awaitGroup(id, ch, ssid, 20)
            }, { reason ->
                when {
                    fast -> create(id, ch, ssid, pass, false)
                    reason == WifiP2pManager.BUSY -> Native.reply(id, "Wi-Fi is busy; is it on?")
                    else -> Native.reply(id, "Wi-Fi Direct error $reason")
                }
            }))
        } catch (e: Exception) {
            Native.reply(id, e.toString())
        }
    }

    private fun awaitGroup(id: Long, ch: WifiP2pManager.Channel, ssid: String, tries: Int) {
        try {
            p2p!!.requestGroupInfo(ch) { group ->
                when {
                    group?.networkName == ssid -> {
                        Native.networkChanged()
                        Native.reply(id, "")
                    }
                    tries > 0 && hosting ->
                        main.postDelayed({ awaitGroup(id, ch, ssid, tries - 1) }, 500)
                    else -> Native.reply(id, "it did not come up")
                }
            }
        } catch (e: Exception) {
            Native.reply(id, e.toString())
        }
    }

    fun unhost() = safely("Wi-Fi Direct") {
        if (hosting) {
            hosting = false
            channel?.let { p2p?.removeGroup(it, null) }
        }
    }

    // ------------------------------------------------------ joining a direct link

    private var joined: ConnectivityManager.NetworkCallback? = null

    /** Android asks the user to confirm the network. */
    fun join(id: Long, ssid: String, pass: String) {
        if (Build.VERSION.SDK_INT < 29) {
            Native.reply(id, "this needs Android 10 or newer")
            return
        }
        main.post {
            leave()
            val callback = object : ConnectivityManager.NetworkCallback() {
                override fun onAvailable(network: Network) {
                    if (joined !== this) return
                    // The link has no internet, so Android would not use it by itself.
                    connectivity.bindProcessToNetwork(network)
                    Native.networkChanged()
                    Native.reply(id, "")
                }

                override fun onUnavailable() {
                    Native.reply(id, "the network was not found, or you declined")
                    if (joined === this) joined = null
                }

                override fun onLost(network: Network) {
                    if (joined === this) unjoin()
                }
            }
            joined = callback
            try {
                val request = NetworkRequest.Builder()
                    .addTransportType(NetworkCapabilities.TRANSPORT_WIFI)
                    .removeCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
                    .setNetworkSpecifier(
                        WifiNetworkSpecifier.Builder().setSsid(ssid).setWpa2Passphrase(pass).build(),
                    )
                    .build()
                connectivity.requestNetwork(request, callback, main, 50_000)
            } catch (e: Exception) {
                joined = null
                Native.reply(id, e.toString())
            }
        }
    }

    private fun leave() {
        joined?.let {
            joined = null
            connectivity.bindProcessToNetwork(null)
            connectivity.unregisterNetworkCallback(it)
            Native.networkChanged()
        }
    }

    fun unjoin() = safely("Wi-Fi") { leave() }
}
