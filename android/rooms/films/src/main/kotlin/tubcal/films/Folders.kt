package tubcal.films

import android.content.Intent
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import androidx.activity.result.contract.ActivityResultContracts
import kotlinx.coroutines.launch
import tubcal.core.Core
import tubcal.core.Fmt
import tubcal.core.Say
import tubcal.core.int
import tubcal.core.io
import tubcal.core.json
import tubcal.core.of
import tubcal.core.texts
import tubcal.player.Words
import tubcal.ui.Window

/** Your own films and episodes, in the folders you gave Tubcal: Android lets it see those and no others. */
object Folders {
    private const val MB = 1024L * 1024
    private val episode = Regex("s\\d{1,2}[ ._-]?e\\d{1,3}|\\b\\d{1,2}x\\d{2}\\b", RegexOption.IGNORE_CASE)
    private val words = setOf("srt", "vtt", "ass", "ssa")
    private val aside = setOf("sample", "extras", "featurettes")

    private class Thing(val at: Uri, val name: String, val size: Long, val time: Long, val folder: Boolean)

    fun add() = Window.ask(ActivityResultContracts.OpenDocumentTree(), null) { uri ->
        if (uri == null) return@ask
        Core.app.contentResolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
        Set.folders = json((Set.folders.texts() + uri.toString()).distinct()) as kotlinx.serialization.json.JsonArray
        Core.scope.launch {
            val (all, unknown) = look() ?: return@launch
            Say.it(if (all == 0) "No films or episodes in this folder" else Fmt.many(all, "file") + if (unknown > 0) ", $unknown not recognised" else "")
        }
    }

    fun drop(folder: String) {
        runCatching { Core.app.contentResolver.releasePersistableUriPermission(Uri.parse(folder), Intent.FLAG_GRANT_READ_URI_PERMISSION) }
        Set.folders = json(Set.folders.texts() - folder) as kotlinx.serialization.json.JsonArray
        Core.scope.launch { look() }
    }

    /** "Films", or "SD card, Films". */
    fun name(folder: String): String = Uri.parse(folder).lastPathSegment?.let { p -> (p.substringAfter(':').ifEmpty { "All files" }) } ?: folder

    suspend fun look(): Pair<Int, Int>? {
        val folders = Set.folders.texts()
        val found = io {
            folders.flatMap { f ->
                val tree = Uri.parse(f)
                // one that can't be read now (a card that's out) doesn't lose the others
                runCatching { walk(tree, DocumentsContract.buildDocumentUriUsingTree(tree, DocumentsContract.getTreeDocumentId(tree)), name(f), 4) }.getOrDefault(emptyList())
            }
        }
        val r = Lib.ask("files", "files" to found)
        Streams.forget()
        Mine.lay()
        return r.int("all") to r.int("unknown")
    }

    private fun walk(tree: Uri, at: Uri, name: String, deep: Int): List<Any> = inside(tree, at).flatMap { t ->
        when {
            t.name.startsWith(".") -> emptyList()
            t.folder -> if (deep > 0 && t.name.lowercase() !in aside) walk(tree, t.at, t.name, deep - 1) else emptyList()
            t.size < (if (episode.containsMatchIn(t.name)) 40 else 150) * MB || "sample" in t.name.lowercase() -> emptyList()
            else -> listOf(of("path" to t.at.toString(), "name" to t.name, "folder" to name, "size" to t.size, "mtime" to t.time / 1000))
        }
    }

    private fun inside(tree: Uri, at: Uri): List<Thing> {
        val out = ArrayList<Thing>()
        val list = DocumentsContract.buildChildDocumentsUriUsingTree(tree, DocumentsContract.getDocumentId(at))
        val want = arrayOf(Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME, Document.COLUMN_SIZE, Document.COLUMN_LAST_MODIFIED, Document.COLUMN_MIME_TYPE)
        Core.app.contentResolver.query(list, want, null, null, null)?.use { c ->
            while (c.moveToNext()) out += Thing(DocumentsContract.buildDocumentUriUsingTree(tree, c.getString(0)), c.getString(1) ?: "", c.getLong(2), c.getLong(3), c.getString(4) == Document.MIME_TYPE_DIR)
        }
        return out
    }

    /** Subtitles beside a file: "Film.srt", "Film.en.srt", and anything in "Subs". */
    suspend fun beside(path: String): List<Words> = io {
        runCatching {
            val uri = Uri.parse(path)
            val tree = DocumentsContract.buildTreeDocumentUri(uri.authority, DocumentsContract.getTreeDocumentId(uri))
            val id = DocumentsContract.getDocumentId(uri)
            // the phone's own storage and cards name a file by its path
            val parent = DocumentsContract.buildDocumentUriUsingTree(tree, id.substringBeforeLast('/', DocumentsContract.getTreeDocumentId(uri)))
            val stem = id.substringAfterLast('/').substringBeforeLast('.').lowercase()
            val near = inside(tree, parent)
            fun words(t: Thing, own: Boolean): Words? {
                val end = t.name.substringAfterLast('.', "").lowercase()
                val bare = t.name.substringBeforeLast('.')
                if (t.folder || end !in words || own && !bare.lowercase().startsWith(stem)) return null
                val tag = (if (own) bare.drop(stem.length) else bare).trim('.', '_', '-', ' ')
                val lang = tag.split('.', '_', '-', ' ').lastOrNull()?.lowercase().orEmpty()
                val known = java.util.Locale.forLanguageTag(lang).getDisplayLanguage(java.util.Locale.UK).takeIf { lang.length in 2..3 && it.lowercase() != lang }
                return Words(t.at.toString(), known ?: tag.ifEmpty { "Subtitle file" }, if (known != null) lang else "", mime(t.name), "Beside the file")
            }
            near.mapNotNull { words(it, true) } + near.filter { it.folder && it.name.lowercase() in setOf("subs", "subtitles") }.flatMap { inside(tree, it.at) }.mapNotNull { words(it, false) }
        }.getOrDefault(emptyList())
    }
}
