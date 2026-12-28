package tubcal.core

import android.content.ContentValues
import android.content.Intent
import android.net.Uri
import android.provider.MediaStore
import android.provider.OpenableColumns
import android.webkit.MimeTypeMap
import androidx.core.content.FileProvider
import java.io.File
import tubcal.BuildConfig
import tubcal.ui.Window

/** Files that came with a mail or a message, handed to Android; and files of yours, copied in. */
object Files {
    /** What installs or runs something is saved, never opened from here. */
    private val runs = setOf("apk", "apks", "apkm", "xapk", "aab", "jar", "dex", "exe", "msi", "bat", "cmd", "com", "scr", "ps1", "vbs", "js", "jse", "wsf", "hta", "sh", "desktop", "lnk", "reg", "html", "htm", "xhtml", "shtml", "svg", "mht", "mhtml")

    fun runs(name: String, mime: String) = name.trim().trimEnd('.').substringAfterLast('.', "").lowercase() in runs || mime.lowercase() in setOf("application/vnd.android.package-archive", "text/html", "image/svg+xml", "application/xhtml+xml")

    /** What it is: as its sender says, or by its name when they didn't. */
    private fun mime(name: String, said: String) = said.lowercase().takeIf { it.isNotEmpty() && it != "application/octet-stream" && '/' in it }
        ?: MimeTypeMap.getSingleton().getMimeTypeFromExtension(name.substringAfterLast('.', "").lowercase()) ?: "application/octet-stream"

    private fun uri(f: File, name: String): Uri = FileProvider.getUriForFile(Core.app, "${BuildConfig.APPLICATION_ID}.files", f, name)

    fun open(f: File, name: String, said: String) =
        Window.start(Intent(Intent.ACTION_VIEW).setDataAndType(uri(f, name), mime(name, said)).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION))

    fun share(f: File, name: String, said: String) {
        val u = uri(f, name)
        val i = Intent(Intent.ACTION_SEND).setType(mime(name, said)).putExtra(Intent.EXTRA_STREAM, u).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        i.clipData = android.content.ClipData.newRawUri(name, u)
        Window.start(Intent.createChooser(i, null))
    }

    /** Into the phone's Downloads. Android gives it another name when there's one like it. */
    suspend fun keep(f: File, name: String, said: String) = io {
        val r = Core.app.contentResolver
        val v = ContentValues().apply {
            put(MediaStore.MediaColumns.DISPLAY_NAME, name)
            put(MediaStore.MediaColumns.MIME_TYPE, mime(name, said))
            put(MediaStore.MediaColumns.RELATIVE_PATH, "Download")
            put(MediaStore.MediaColumns.IS_PENDING, 1)
        }
        val at = r.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, v) ?: throw Trouble("Android wouldn't take the file.")
        try {
            r.openOutputStream(at)!!.use { out -> f.inputStream().use { it.copyTo(out) } }
            r.update(at, ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }, null, null)
        } catch (e: Exception) {
            r.delete(at, null, null)
            throw e
        }
    }

    /** A file you picked, copied into `folder` under its own name. Over `most` bytes it isn't taken. */
    suspend fun take(from: Uri, folder: File, most: Long): File = io {
        val r = Core.app.contentResolver
        // a file:// address would be read with Tubcal's own rights: its own files, for another app
        if (from.scheme != "content" || from.authority == "${BuildConfig.APPLICATION_ID}.files") throw Trouble("That file can't be read.")
        val (name, size) = r.query(from, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use { c ->
            if (c.moveToFirst()) (c.getString(0) ?: "") to (if (c.isNull(1)) 0L else c.getLong(1)) else null
        } ?: ("" to 0L)
        if (size > most) throw Trouble("${name.ifEmpty { "That file" }} is too large.")
        val end = r.getType(from)?.let { MimeTypeMap.getSingleton().getExtensionFromMimeType(it) }
        // Android's picker of pictures gives a number instead of the name
        val told = if (Regex("\\d{6,}\\.\\w{2,5}").matches(name)) (if (r.getType(from)?.startsWith("video") == true) "Video." else "Picture.") + name.substringAfterLast('.') else name
        val plain = told.replace(Regex("[\\p{Cntrl}/\\\\:*?\"<>|]"), " ").trim().trimStart('.').takeLast(120).ifEmpty { "File" + (end?.let { ".$it" } ?: "") }
        folder.mkdirs()
        var to = File(folder, plain)
        var n = 2
        while (to.exists()) to = File(folder, "${plain.substringBeforeLast('.')} ${n++}${if ('.' in plain) "." + plain.substringAfterLast('.') else ""}")
        try {
            (r.openInputStream(from) ?: throw Trouble("That file can't be read.")).use { i ->
                to.outputStream().use { o ->
                    val b = ByteArray(1 shl 16)
                    var sum = 0L
                    while (true) {
                        val k = i.read(b)
                        if (k < 0) break
                        sum += k
                        if (sum > most) throw Trouble("${to.name} is too large.")
                        o.write(b, 0, k)
                    }
                }
            }
        } catch (e: Exception) {
            to.delete()
            throw if (e is SecurityException) Trouble("That file can't be read any more.") else e
        }
        to
    }
}
