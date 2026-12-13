package dev.sharee.app

/** The Rust engine (backend/mobile, libsharee.so). */
object Native {
    init {
        System.loadLibrary("sharee")
    }

    /** Starts the engine; returns "" or what went wrong. */
    external fun start(config: String, downloads: String, name: String): String
    external fun stop()

    /** The next event for the service, or null when there is none for a moment. */
    external fun nextEvent(): String?
    external fun reply(id: Long, error: String)
    external fun action(arg: String)
    external fun caps(bluetooth: Boolean, bluetoothOn: Boolean, bleAllowed: Boolean, wifiDirect: Boolean)
    external fun beacon(data: ByteArray, rssi: Int)
    external fun networkChanged()

    /** These take over the (detached) file descriptor. */
    external fun registerFd(fd: Int, name: String, size: Long, mtime: Long): String
    external fun registerFolder(name: String): String
    external fun addToFolder(folder: String, rel: String, fd: Int, size: Long, mtime: Long)
}
