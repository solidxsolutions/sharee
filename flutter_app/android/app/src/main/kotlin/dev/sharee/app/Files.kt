package dev.sharee.app

import android.app.DownloadManager
import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import android.provider.OpenableColumns
import android.system.Os
import android.system.OsConstants
import android.util.Log
import android.webkit.MimeTypeMap
import android.widget.Toast
import androidx.core.content.FileProvider
import java.io.File
import java.io.IOException

/** Getting files into the engine, and showing the ones it received. */
object Files {
    private const val TAG = "Sharee"

    /** Most files a picked folder may hold (each one stays open until it is sent). */
    private const val MAX_FOLDER = 7000

    private fun copies(context: Context) = File(context.cacheDir, "outgoing")

    fun clearCopies(context: Context) {
        copies(context).deleteRecursively()
    }

    // ---------------------------------------------------------------- outgoing

    /**
     * Opens a document another app handed us and returns the path by which the engine
     * knows it, or null. Call it off the main thread: the file may be in the cloud.
     */
    fun register(context: Context, uri: Uri): String? {
        // Only other apps' content: a file:// link could point into our own data.
        if (uri.scheme != ContentResolver.SCHEME_CONTENT ||
            uri.authority == "${context.packageName}.files"
        ) {
            return null
        }
        return try {
            var name = uri.lastPathSegment ?: "file"
            var mtime = 0L
            context.contentResolver.query(uri, null, null, null, null)?.use { c ->
                if (c.moveToFirst()) {
                    c.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                        .takeIf { it >= 0 }?.let { c.getString(it) }?.let { name = it }
                    c.getColumnIndex(Document.COLUMN_LAST_MODIFIED)
                        .takeIf { it >= 0 }?.let { mtime = c.getLong(it) / 1000 }
                }
            }
            val fd = context.contentResolver.openFileDescriptor(uri, "r") ?: return null
            if (isRegular(fd)) {
                val size = fd.statSize
                Native.registerFd(fd.detachFd(), name, size, mtime)
            } else {
                copy(context, fd, name).path
            }
        } catch (e: Exception) {
            Log.w(TAG, "open $uri: $e")
            null
        }
    }

    /** The engine reads at any position, which streams (some cloud apps) can't do. */
    private fun isRegular(fd: ParcelFileDescriptor): Boolean = try {
        Os.lseek(fd.fileDescriptor, 0, OsConstants.SEEK_CUR)
        fd.statSize >= 0
    } catch (e: Exception) {
        false
    }

    private fun newCopy(context: Context, name: String): File {
        val dir = File(copies(context), System.nanoTime().toString())
        if (!dir.mkdirs()) throw IOException("no space")
        val safe = name.replace(Regex("[/\\\\\u0000]"), "_").trim('.').ifEmpty { "file" }
        return File(dir, safe)
    }

    private fun copy(context: Context, fd: ParcelFileDescriptor, name: String): File {
        val out = newCopy(context, name)
        ParcelFileDescriptor.AutoCloseInputStream(fd).use { input ->
            out.outputStream().use { input.copyTo(it, 1 shl 20) }
        }
        return out
    }

    fun text(context: Context, text: String): String =
        newCopy(context, "Shared text.txt").apply { writeText(text) }.path

    /** Registers every file of a picked folder. */
    fun registerFolder(context: Context, tree: Uri): String {
        val root = DocumentsContract.getTreeDocumentId(tree)
        val resolver = context.contentResolver
        val name = resolver.query(
            DocumentsContract.buildDocumentUriUsingTree(tree, root),
            arrayOf(Document.COLUMN_DISPLAY_NAME), null, null, null,
        )?.use { if (it.moveToFirst()) it.getString(0) else null } ?: "Folder"

        class Item(val id: String, val rel: String, val mtime: Long)

        val files = ArrayList<Item>()
        val folders = ArrayDeque(listOf(Item(root, "", 0)))
        while (folders.isNotEmpty()) {
            val dir = folders.removeFirst()
            resolver.query(
                DocumentsContract.buildChildDocumentsUriUsingTree(tree, dir.id),
                arrayOf(
                    Document.COLUMN_DOCUMENT_ID,
                    Document.COLUMN_DISPLAY_NAME,
                    Document.COLUMN_MIME_TYPE,
                    Document.COLUMN_LAST_MODIFIED,
                ),
                null, null, null,
            )?.use { c ->
                while (c.moveToNext()) {
                    val child = (c.getString(1) ?: continue).replace('/', '_')
                    val rel = if (dir.rel.isEmpty()) child else "${dir.rel}/$child"
                    val item = Item(c.getString(0), rel, c.getLong(3) / 1000)
                    if (c.getString(2) == Document.MIME_TYPE_DIR) folders += item else files += item
                }
            }
            if (files.size > MAX_FOLDER) {
                throw IOException("That folder has more than $MAX_FOLDER files. Send it as a zip instead.")
            }
        }
        val path = Native.registerFolder(name)
        for (f in files) {
            val fd = resolver.openFileDescriptor(
                DocumentsContract.buildDocumentUriUsingTree(tree, f.id), "r",
            ) ?: throw IOException("Couldn't open ${f.rel}")
            if (!isRegular(fd)) {
                fd.close()
                throw IOException("Couldn't open ${f.rel}")
            }
            val size = fd.statSize
            Native.addToFolder(path, f.rel, fd.detachFd(), size, f.mtime)
        }
        return path
    }

    // ---------------------------------------------------------------- received

    fun open(context: Context, path: String) {
        val file = File(path)
        when {
            file.isDirectory && file.startsWith(context.filesDir) -> shareLog(context, file)
            file.isDirectory -> showDownloads(context)
            !file.exists() -> toast(context, "That file was moved or deleted.")
            else -> {
                val type = MimeTypeMap.getSingleton()
                    .getMimeTypeFromExtension(file.extension.lowercase()) ?: "*/*"
                launch(
                    context,
                    Intent(Intent.ACTION_VIEW)
                        .setDataAndType(uriFor(context, file), type)
                        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION),
                    "No app on this phone opens ${file.name}.",
                )
            }
        }
    }

    fun showDownloads(context: Context) = launch(
        context,
        Intent(DownloadManager.ACTION_VIEW_DOWNLOADS),
        "Look in Download/Sharee in your files app.",
    )

    /** "Open logs": the newest log file, for any app that takes text. */
    private fun shareLog(context: Context, dir: File) {
        val log = dir.listFiles()?.filter { it.isFile }?.maxByOrNull { it.lastModified() } ?: return
        val send = Intent(Intent.ACTION_SEND)
            .setType("text/plain")
            .putExtra(Intent.EXTRA_STREAM, uriFor(context, log))
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        launch(context, Intent.createChooser(send, log.name), "")
    }

    private fun uriFor(context: Context, file: File) =
        FileProvider.getUriForFile(context, "${context.packageName}.files", file)

    private fun launch(context: Context, intent: Intent, otherwise: String) {
        try {
            context.startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        } catch (e: Exception) {
            Log.w(TAG, "$intent: $e")
            toast(context, otherwise)
        }
    }

    private fun toast(context: Context, text: String) =
        Toast.makeText(context, text, Toast.LENGTH_LONG).show()
}
