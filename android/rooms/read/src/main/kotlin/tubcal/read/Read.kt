// The Read room: manga, webtoons and novels from their publishers' own sites. Its Rust
// half (native/read) is the desktop room's own: the sites, the chapters and what's on
// your desk. AniList is asked by the part rooms share (parts/anilist).
package tubcal.read

import androidx.annotation.Keep
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.decodeFromJsonElement
import tubcal.anilist.AniList
import tubcal.core.*
import tubcal.ui.Window

@Keep
object Lib : Rust("read") {
    external override fun open(context: android.content.Context, state: String, cache: String): String
    external override fun call(what: String, body: String): String
}

internal inline fun <reified T> JsonElement.to(): T = Loose.decodeFromJsonElement(this)

/** A book as a shelf or a list has it. */
@Serializable
data class Book(
    /** `rr:21220`: its site and the site's own number; or `anilist:30013`, on no site yet. */
    val key: String, val title: String = "", val native: String = "", val author: String = "", val cover: String = "", val kind: String = "", val word: String = "", val seal: String = "",
    val site: String = "", val note: String = "", val progress: Float = 0f, val fresh: Int = 0, val adult: Boolean = false, val kept: Boolean = false, val done: Boolean = false,
    val at: Long = 0, val added: Long = 0,
    /** Where you stopped, if you hadn't finished that chapter. */
    val chapter: String = "",
    val line: String = "", val summary: String = "", val status: String = "", val media: Long = 0,
) {
    /** "WEB NOVEL · ROYAL ROAD"; WEBTOON's webtoons say it once. */
    val origin get() = origin(word, site)

    fun open() = Nav.open("book:$key")

    /** Straight back to where you stopped; after a finished chapter, the contents. */
    fun on() = Nav.open(if (chapter.isNotEmpty()) "reading:$key:$chapter" else "book:$key")
}

internal fun origin(word: String, site: String) = listOf(word, site).filter { it.isNotEmpty() }.distinctBy { it.lowercase() }.joinToString("  ·  ")

@Serializable
data class Chapter(val id: String, val title: String = "", val number: String = "", val at: Long = 0, val part: String = "", val read: Boolean = false, val locked: Boolean = false, val fresh: Boolean = false) {
    /** Its name, beside a number that's already there: "Chapter 12: The Heart" is "The Heart". */
    val short: String by lazy { if (number.isEmpty()) title else title.replace(numbered, "").ifEmpty { title } }
}

private val numbered = Regex("^(?:(?:chapter|episode|ep\\.?|ch\\.?)\\s*)?#?\\d+(?:\\.\\d+)?\\s*[:.\\-–—]+\\s*", RegexOption.IGNORE_CASE)

@Serializable
data class Start(val id: String, val label: String, val note: String = "")

/** A book's own page. */
@Serializable
data class Contents(
    val key: String, val title: String = "", val native: String = "", val author: String = "", val cover: String = "", val kind: String = "", val word: String = "", val seal: String = "", val site: String = "",
    val summary: String = "", val state: String = "", val stats: String = "", val tags: List<String> = emptyList(), val about: String = "", val locked: String = "", val url: String = "",
    val adult: Boolean = false, val open: Int = 0, val kept: Boolean = false, val here: String = "", val start: Start? = null, val chapters: List<Chapter> = emptyList(), val seen: Long = 0,
    /** Its title on AniList: 0 not looked for, -1 none. */
    val media: Long = 0,
) {
    /** As Saved keeps it, here and on the computer. */
    fun item(): JsonObject = of(
        "id" to "read:$key", "platform" to "read", "title" to title, "url" to url, "thumbnail" to cover.ifEmpty { null }, "source" to author.ifEmpty { site },
        "summary" to if (summary.length <= 300) summary else summary.take(300).substringBeforeLast(' ') + "…",
        "extra" to of("kind" to "book", "key" to key, "book_kind" to kind, "site" to site, "author" to author, "native" to native),
    )
}

@Serializable
data class Listing(val id: String, val name: String)

@Serializable
data class Site(val id: String, val name: String, val seal: String, val about: String, val lists: List<Listing>)

@Serializable
data class Shelf(val status: String? = null, val books: List<Book> = emptyList())

object Set {
    private val c = Choices("read")

    /** Which way pages go: "rtl", "ltr", or "down" in one strip. */
    var turn by c("turn", "rtl")

    /** Two pages side by side: "auto" when the phone is held wide, "single", "double". */
    var layout by c("layout", "auto")
    var size by c("size", 1)
    var margin by c("margin", 1)
    var serif by c("serif", true)
    var tone by c("tone", "auto")
    var ruby by c("ruby", "after")
    var awake by c("awake", true)
    var keys by c("keys", false)
    var sync by c("sync", true)
    var adult by c("adult", false)

    /** Minutes between looks for new chapters; 0 is only when asked. */
    var every by c("every", 180)
    var notices by c("notices", false)

    /** The sites that are switched off, with a comma between. */
    private var without by c("off", "")
    var off: List<String>
        get() = without.split(',').filter { it.isNotEmpty() }
        set(v) {
            without = v.joinToString(",")
        }
}

/** The books on your desk, and what's new in them. */
object Desk {
    private var all by mutableStateOf<List<Book>?>(null)
    val laid get() = all != null
    val books: List<Book> get() = all.orEmpty().filter { Set.adult || !it.adult }
    var busy by mutableStateOf(false)
        private set

    /** Goes up when a place or a mark changes: a book's page reads itself again. */
    var turn by mutableIntStateOf(0)
        private set

    /** What you're in the middle of, the last read first. */
    val going get() = books.filter { it.at > 0 && !it.done }.sortedByDescending { it.at }
    val fresh get() = books.filter { it.fresh > 0 }

    suspend fun lay() {
        val now = Lib.ask("desk").to<List<Book>>()
        main {
            all = now
            turn++
        }
    }

    /** Whether the sites have new chapters. The books that do. */
    suspend fun look(force: Boolean): List<Book> {
        if (busy) return emptyList()
        main { busy = true }
        try {
            val v = Lib.ask("look", "force" to force, "every" to Set.every * 60, "off" to Set.off)
            lay()
            return v.list("books").to()
        } finally {
            main { busy = false }
        }
    }

    fun again(): Unit = Core.scope.launch {
        val new = look(true).sumOf { it.fresh }
        Lists.load(true)
        if (new > 0) Say.it("${Fmt.many(new, "new chapter")} on your desk")
    }.let {}

    fun keep(key: String, on: Boolean): Unit = Core.scope.launch {
        val was = Lib.ask("keep", "key" to key, "on" to on)
        lay()
        if (on) Say.it("On your desk")
        else Say.offer("Taken off your desk", "Undo") {
            Core.scope.launch {
                Lib.ask("put_back", "kept" to was)
                lay()
            }
        }
    }.let {}

    fun mark(key: String, ids: List<String>, on: Boolean, say: Boolean = false): Unit = Core.scope.launch {
        val changed = Lib.ask("mark", "key" to key, "ids" to ids, "on" to on).asList.texts()
        lay()
        if (say && changed.isNotEmpty()) Say.offer("${Fmt.many(changed.size, "chapter")} marked ${if (on) "read" else "not read"}", "Undo") { mark(key, changed, !on) }
    }.let {}
}

/** Where a title of yours stands on AniList. */
class Spot(val status: String, val progress: Long)

/** Your manga and novels on AniList. */
object Lists {
    var shelves by mutableStateOf<List<Shelf>>(emptyList())
        private set
    var busy by mutableStateOf(false)
        private set
    var trouble by mutableStateOf<String?>(null)
        private set
    private var at = 0L

    /** What AniList said of a title, for its page and for where you are in it. */
    private val media = HashMap<Long, JsonObject>()

    fun of(status: String) = shelves.filter { it.status == status }.flatMap { it.books }.filter { Set.adult || !it.adult }
    val reading get() = of("CURRENT") + of("REPEATING")

    suspend fun load(force: Boolean = false) {
        if (!AniList.connected) return main { shelves = emptyList() }
        if (busy || !force && Fmt.now() - at < 600) return
        main { busy = true }
        try {
            if (force) AniList.forget()
            val raw = AniList.get("/anime/reading").list("lists")
            val now = Lib.ask("lists", "lists" to raw).to<List<Shelf>>()
            main {
                raw.objs().flatMap { it.list("entries").objs() }.forEach { m -> m.i("id")?.let { media[it] = m } }
                shelves = now
                trouble = null
                at = Fmt.now()
            }
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            main { trouble = e.words() }
        } finally {
            main { busy = false }
        }
    }

    fun known(id: Long) = media[id]
    fun spot(id: Long): Spot? = media[id]?.obj("entry")?.takeIf { it.s("status").isNotEmpty() }?.let { Spot(it.s("status"), it.i("progress") ?: 0) }

    suspend fun title(id: Long): JsonObject {
        val m = AniList.get("/anime/reading/$id").asObj
        main { media[id] = m }
        return m
    }

    /** The title a book is on AniList: matched before, or looked for by its name. */
    suspend fun match(b: Contents): JsonObject? {
        if (b.media < 0) return null
        if (b.media > 0) return title(b.media)
        val format = if (b.kind == "novel" || b.kind == "webnovel") "NOVEL" else null
        suspend fun search(q: String): JsonArray = AniList.get("/anime/reading/search", "q" to q, "format" to format).list("items")
        var found = search(b.native.ifEmpty { b.title })
        if (found.isEmpty() && b.native.isNotEmpty()) found = search(b.title)
        val id = Lib.ask("match", "key" to b.key, "found" to found).text().toLongOrNull() ?: 0
        return if (id > 0) title(id) else null
    }

    /** `n` chapters in, if that's further than your list has it: never back. What to say about it. */
    suspend fun advance(id: Long, n: Long, name: String): String {
        val now = spot(id) ?: run {
            title(id)
            spot(id)
        }
        if (now != null && now.progress >= n && now.status != "PLANNING") return ""
        val body = if (now == null || now.status in listOf("PLANNING", "PAUSED", "DROPPED")) of("media_id" to id, "progress" to n, "status" to "CURRENT") else of("media_id" to id, "progress" to n)
        hear(id, AniList.post("/anime/list", body).asObj)
        return "Your AniList progress is now $name."
    }

    suspend fun put(id: Long, status: String) {
        hear(id, AniList.post("/anime/list", "media_id" to id, "status" to status).asObj)
        load(true)
    }

    private suspend fun hear(id: Long, v: JsonObject) = main {
        val m = media[id] ?: of("id" to id)
        media[id] = m.with("entry" to m.obj("entry").with("status" to v.s("status").ifEmpty { "CURRENT" }, "progress" to (v.i("progress") ?: 0)))
        at = 0
    }

    val words = listOf("CURRENT" to "Reading", "PLANNING" to "Planning", "COMPLETED" to "Finished", "PAUSED" to "Paused", "DROPPED" to "Dropped", "REPEATING" to "Rereading")
    fun word(status: String) = words.firstOrNull { it.first == status }?.second ?: ""
}

object Read : Module {
    override val id = "read"
    override val pages = setOf("read", "read-find", "book", "reading")
    override val note get() = Desk.fresh.size.takeIf { it > 0 }?.toString() ?: ""

    override suspend fun start() {
        Desk.lay()
        try {
            Desk.look(false)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            android.util.Log.w("tubcal", "read", e)
        }
    }

    override suspend fun check() {
        if (Set.every == 0) return
        val new = Desk.look(false)
        if (!Set.notices) return
        Notices.channel("read", "New chapters")
        new.forEach { b -> Notices.show("read:${b.key}", Notices.make("read", b.title, if (b.fresh == 1) "A new chapter is out" else "${b.fresh} new chapters are out", "book:${b.key}").build()) }
    }

    override fun full(entry: Entry) = entry.page == "reading"

    @Composable
    override fun Page(entry: Entry) = when (entry.page) {
        "book" -> if (entry.arg.startsWith("anilist:")) TitlePage(entry) else BookPage(entry)
        "reading" -> Reader(entry)
        "read-find" -> FindPage(entry)
        else -> Room(entry)
    }

    @Composable
    override fun Settings() = ReadSettings()

    override fun today(): Waiting? = Desk.fresh.takeIf { it.isNotEmpty() }?.let { l -> Waiting(1) { TodayShelf(l) } }

    override fun resumes(): List<Resume> = Desk.going.filter { it.chapter.isNotEmpty() }.take(6).map { b ->
        val where = b.note.split(" · ", limit = 2)
        Resume(id, where[0], b.title, where.getOrElse(1) { b.author }, b.cover.ifEmpty { null }, b.progress, b.at, tall = true, verb = "Read on", referer = referer(b.cover)) { b.on() }
    }

    override suspend fun find(words: String): List<Found> {
        val w = words.lowercase().split(' ').filter { it.isNotEmpty() }
        val mine = Desk.books.filter { b -> w.all { it in b.title.lowercase() || it in b.author.lowercase() || it in b.native } }.take(4)
        val there = listOf("mplus", "webtoon", "rr").filter { it !in Set.off }.flatMap { s -> runCatching { Lib.ask("search", "site" to s, "q" to words).to<List<Book>>() }.getOrDefault(emptyList()).filter { Set.adult || !it.adult }.take(2) }
        return mine.map { found(it, 1.4f) } + there.filter { t -> mine.none { it.key == t.key } }.map { found(it, 0.8f) }
    }

    private fun found(b: Book, sure: Float) = Found(b.title, listOf(b.word, b.site).joinToString(" · "), b.cover, tall = true, sure = sure) { b.open() }

    override fun openSaved(item: JsonObject): Boolean {
        val key = item.obj("extra").s("key")
        if (item.obj("extra").s("kind") != "book" || ':' !in key) return false
        Nav.open("book:$key")
        return true
    }

    override fun shows(page: String, words: String): Boolean {
        when (page) {
            "Read" -> Nav.tab(id, "Your desk")
            "Reading list" -> Nav.tab(id, "AniList")
            "Find books" -> {
                // "manga about …": what kind isn't part of a name
                val w = words.split(' ').filter { it.lowercase() !in setOf("manga", "novel", "novels", "book", "books", "webtoon", "webtoons") }.joinToString(" ").trim()
                if (w.isEmpty()) Nav.tab(id, "Find") else Nav.open("read-find:$w")
            }
            else -> return false
        }
        return true
    }

    /** Reading on is what a book has for playing. */
    override suspend fun play(item: JsonObject, episode: Int?): String? {
        val key = item.obj("extra").s("key")
        if (item.obj("extra").s("kind") != "book" || ':' !in key) return null
        val b = Desk.books.find { it.key == key }
        if (episode == null || episode == 0) {
            main { b?.on() ?: Nav.open("book:$key") }
            return if (b != null && b.chapter.isNotEmpty()) "${b.title} is open where you stopped." else "Its contents are on the screen, to pick a chapter from."
        }
        val c = Lib.ask("book", "key" to key, "force" to false, "seen" to 0).to<Contents>()
        val ch = c.chapters.find { it.number.toDoubleOrNull() == episode.toDouble() } ?: throw Trouble("${c.title} has no chapter $episode here.")
        if (ch.locked) throw Trouble("Chapter $episode of ${c.title} isn't free to read on ${c.site}.")
        main { Nav.open("reading:$key:${ch.id}") }
        return "Chapter $episode of ${c.title} is on the screen."
    }

    private val hosts = setOf("mangaplus.shueisha.co.jp", "webtoons.com", "m.webtoons.com", "royalroad.com", "archiveofourown.org", "ncode.syosetu.com", "kakuyomu.jp")

    override fun address(url: String): Boolean {
        if (Fmt.host(url) !in hosts) return false
        Core.scope.launch {
            val key = Lib.ask("key_of", "url" to url).text()
            if (key.isEmpty()) Window.web(url) else Nav.open("book:$key")
        }
        return true
    }

    /** Links to the sites it reads, from other apps. */
    val links by lazy { tubcal.ui.Links("tubcal.read.Links") }

    override fun link(intent: android.content.Intent): Boolean = intent.action == android.content.Intent.ACTION_VIEW && address(intent.dataString ?: "")

    override val shares: List<Shared> = listOf(Half("read.books", "books"), Half("read.places", "places"))

    private class Half(override val kind: String, private val key: String) : Shared {
        override suspend fun all() = Lib.ask("shares").obj(key).mapValues { it.value.asObj }
        override suspend fun take(changes: Map<String, JsonObject?>) {
            Lib.ask("take", key to changes)
            Desk.lay()
        }
    }
}

/** WEBTOON's pictures are only for pages of its own. */
internal fun referer(url: String): String? = if ("webtoon" in Fmt.host(url)) "https://www.webtoons.com/" else null
