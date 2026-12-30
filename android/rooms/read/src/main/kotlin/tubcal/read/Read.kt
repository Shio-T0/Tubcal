// The Read room: manga and webtoons. A title is AniList's, its chapters are from the
// sources you added or your own files. Its Rust half (native/read) is the desktop room's
// own: the sources, the chapters and what's on your desk. AniList is asked by the part
// rooms share (parts/anilist).
package tubcal.read

import androidx.annotation.Keep
import androidx.compose.runtime.Composable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import tubcal.anilist.AniList
import tubcal.core.*

@Keep
object Lib : Rust("read") {
    external override fun open(context: android.content.Context, state: String, cache: String): String
    external override fun call(what: String, body: String): String
}

/** A title as a shelf or a list has it. */
@Serializable
data class Book(
    /** `anilist:30013`; a book of your own files that AniList doesn't have goes by its own, `sumi:…`. */
    val key: String, val title: String = "", val native: String = "", val author: String = "", val cover: String = "", val kind: String = "", val line: String = "", val adult: Boolean = false,
    /** From your files, with no title on AniList. */
    val own: Boolean = false,
    val note: String = "", val progress: Float = 0f, val fresh: Int = 0, val kept: Boolean = false, val done: Boolean = false, val at: Long = 0, val added: Long = 0,
    /** Where you stopped, if you hadn't finished that chapter. */
    val chapter: String = "",
    val media: Long = 0, val score: Int = 0, val status: String = "",
    /** All that a title's page needs is known already. */
    val whole: Boolean = false,
) {
    fun open() = Nav.open("book:$key")

    /** Straight back to where you stopped; after a finished chapter, its page. */
    fun on() = Nav.open(if (chapter.isNotEmpty()) "reading:$key:$chapter" else "book:$key")
}

@Serializable
data class Chapter(
    val id: String, val title: String = "", val number: String = "", val at: Long = 0, val part: String = "", val read: Boolean = false, val locked: Boolean = false, val fresh: Boolean = false,
    /** Downloaded. */
    val here: Boolean = false,
) {
    /** Its name, beside a number that's already there: "Chapter 12: The Heart" is "The Heart". */
    val short: String by lazy { if (number.isEmpty()) title else title.replace(numbered, "").ifEmpty { title } }
}

private val numbered = Regex("^(?:(?:chapter|episode|ep\\.?|ch\\.?)\\s*)?#?\\d+(?:\\.\\d+)?\\s*[:.\\-–—]+\\s*", RegexOption.IGNORE_CASE)

@Serializable
data class Start(val id: String, val label: String, val note: String = "")

@Serializable
data class Listing(val id: String, val name: String)

/** A title's chapters, from the source it's read from. */
@Serializable
data class Contents(
    val key: String, val title: String = "", val native: String = "", val author: String = "", val cover: String = "", val kind: String = "", val adult: Boolean = false,
    /** The source's own book, and the source's name. */
    val from: String = "", val source: String = "",
    val summary: String = "", val state: String = "", val tags: List<String> = emptyList(), val locked: String = "", val latest: String = "", val url: String = "", val open: Int = 0,
    val kept: Boolean = false, val downloads: List<Listing> = emptyList(), val here: String = "", val start: Start? = null, val chapters: List<Chapter> = emptyList(), val seen: Long = 0,
    /** Its title on AniList: 0 not looked for, -1 none. */
    val media: Long = 0,
)

/** A source that has a title, and how much of it. */
@Serializable
data class Offer(val from: String, val title: String = "", val author: String = "", val cover: String = "", val source: String = "", val chapters: Int = 0, val line: String = "")

/** What the sources said of a title. */
@Serializable
data class Opened(
    /** ready, none (no source has it), bare (there are no sources), novel or trouble. */
    val state: String = "", val book: Contents? = null, val offers: List<Offer> = emptyList(), val asked: Int = 0, val silent: List<String> = emptyList(), val said: String = "",
    /** It's what they said a while ago. */
    val old: Boolean = false,
)

@Serializable
data class Late(val offers: List<Offer> = emptyList(), val silent: List<String> = emptyList())

@Serializable
data class Fact(val label: String, val value: String, val sub: String = "")

@Serializable
data class Someone(val id: Long, val name: String, val native: String = "", val image: String = "", val role: String = "")

@Serializable
data class Neighbour(val key: String, val relation: String = "", val title: String = "", val cover: String = "", val line: String = "", val adult: Boolean = false)

@Serializable
data class Web(val name: String, val url: String)

/** What AniList says of a title. */
@Serializable
data class About(
    val key: String = "", val id: Long = 0, val title: String = "", val romaji: String = "", val native: String = "",
    /** Its own title sign by sign, when it can stand upright as on a book's spine. */
    val signs: List<String> = emptyList(),
    val cover: String = "", val over: String = "", val status: String = "", val stamp: String = "", val makers: List<Someone> = emptyList(), val summary: String = "", val facts: List<Fact> = emptyList(),
    val genres: List<String> = emptyList(), val themes: List<String> = emptyList(), val aka: List<String> = emptyList(), val characters: List<Someone> = emptyList(),
    val related: List<Neighbour> = emptyList(), val liked: List<Neighbour> = emptyList(), val links: List<Web> = emptyList(), val site: String = "", val adult: Boolean = false, val novel: Boolean = false,
)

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
    var awake by c("awake", true)
    var keys by c("keys", false)
    var sync by c("sync", true)
    var adult by c("adult", false)

    /** Minutes between looks for new chapters; 0 is only when asked. */
    var every by c("every", 180)
    var notices by c("notices", false)
}

/** The books on your desk, and what's new in them. */
object Desk {
    private var all by mutableStateOf<List<Book>?>(null)
    val laid get() = all != null
    val books: List<Book> by derivedStateOf { all.orEmpty().filter { Set.adult || !it.adult } }
    var busy by mutableStateOf(false)
        private set

    /** Goes up when a place or a mark changes: a title's page reads itself again. */
    var turn by mutableIntStateOf(0)
        private set

    /** What you're in the middle of, the last read first. */
    val going by derivedStateOf { books.filter { it.at > 0 && !it.done }.sortedByDescending { it.at } }
    val fresh by derivedStateOf { books.filter { it.fresh > 0 } }

    suspend fun lay() {
        val now = Lib.ask("desk").to<List<Book>>()
        main {
            all = now
            turn++
        }
    }

    /** Whether there are new chapters. The books that have some. */
    suspend fun look(force: Boolean): List<Book> {
        if (busy) return emptyList()
        main { busy = true }
        try {
            val v = Lib.ask("look", "force" to force, "every" to Set.every * 60)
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
        if (on) Say.it("Added to your desk")
        else Say.offer("Removed from your desk", "Undo") {
            Core.scope.launch {
                Lib.ask("put_back", "kept" to was)
                lay()
            }
        }
    }.let {}

    fun mark(key: String, ids: List<String>, on: Boolean, say: Boolean = false): Unit = Core.scope.launch {
        val changed = Lib.ask("mark", "key" to key, "ids" to ids, "on" to on).asList.texts()
        lay()
        if (say && changed.isNotEmpty()) Say.offer("${Fmt.many(changed.size, "chapter")} marked ${if (on) "as read" else "as unread"}", "Undo") { mark(key, changed, !on) }
    }.let {}
}

/** The sources, as far as the other pages need them. */
object Sources {
    /** How many there are; null until it's known. */
    var count by mutableStateOf<Int?>(null)
        private set
    val bare get() = count == 0

    suspend fun look() {
        val n = Lib.ask("sources").asList.size
        main { count = n }
    }
}

/** Where a title of yours stands on AniList. */
class Spot(val status: String, val progress: Long)

/** Your manga on AniList, and what it says of any title. */
object Lists {
    var shelves by mutableStateOf<List<Shelf>>(emptyList())
        private set
    var busy by mutableStateOf(false)
        private set
    var trouble by mutableStateOf<String?>(null)
        private set
    private var at = 0L

    /** What AniList said of a title, for its page and for where you are in it. */
    private val media = Ledger<Long, JsonObject>()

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
            // a title whose page was open is known better than from a list
            val entries = raw.objs().flatMap { it.list("entries").objs() }.mapNotNull { m -> m.i("id")?.let { id -> id to (media[id]?.with("entry" to m.obj("entry")) ?: m) } }.toMap()
            main {
                media.putAll(entries)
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

    /** Its page: all that isn't its chapters. */
    suspend fun about(id: Long): About = Lib.ask("sheet", "media" to title(id)).to()

    /** What AniList has by this name: in its own script first, that's the surer one. */
    suspend fun search(title: String, native: String, novel: Boolean = false): JsonArray {
        val format = if (novel) "NOVEL" else null
        suspend fun ask(q: String): JsonArray = AniList.get("/anime/reading/search", "q" to q, "format" to format).list("items")
        val found = ask(native.ifEmpty { title })
        return if (found.isEmpty() && native.isNotEmpty() && title.isNotEmpty()) ask(title) else found
    }

    /** The title a book of your own files is: matched before, or looked for by its name. 0: none. */
    suspend fun match(b: Contents): Long = when {
        b.media != 0L -> b.media.coerceAtLeast(0)
        else -> Lib.ask("match", "key" to b.key, "found" to search(b.title, b.native)).text().toLongOrNull() ?: 0
    }

    /** A wall of titles, or what's found by a name: a page of it, and whether there's another. */
    suspend fun wall(wall: String, q: String, genre: String, page: Int): Pair<List<Book>, Boolean> {
        val asks = Lib.ask("wall", "wall" to wall, "q" to q, "genre" to genre, "page" to page).asList.map { p -> p.asList.let { it[0].text() to it[1].text() } }
        val v = AniList.get("/anime/reading/search", *asks.toTypedArray())
        return Lib.ask("titles", "items" to v.list("items")).to<List<Book>>() to v.b("has_next")
    }

    /** Books from the sites Read had before find their titles, one after the other. */
    suspend fun moveIn() {
        var any = false
        // AniList answers thirty times a minute, to every room together
        suspend fun rest() {
            any = true
            delay(2000)
        }
        try {
            for (id in Lib.ask("undressed").asList) {
                about(id.text().toLong())
                rest()
            }
            while (true) {
                val k = Lib.ask("moving").asObj
                if (k.s("key").isEmpty()) break
                Lib.ask("moved", "key" to k.s("key"), "found" to search(k.s("title"), k.s("native"), k.b("novel")))
                rest()
            }
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            // the rest of them another time
            android.util.Log.w("tubcal", "read", e)
        }
        if (any) Desk.lay()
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

    val words = listOf("CURRENT" to "Reading", "PLANNING" to "Planned", "COMPLETED" to "Finished", "PAUSED" to "Paused", "DROPPED" to "Dropped", "REPEATING" to "Rereading")
    fun word(status: String) = words.firstOrNull { it.first == status }?.second ?: ""
}

object Read : Module {
    override val id = "read"
    override val pages = setOf("read", "read-find", "read-files", "read-sources", "read-source", "book", "reading")
    override val note get() = Desk.fresh.size.takeIf { it > 0 }?.toString() ?: ""

    override fun pictures(to: coil3.ComponentRegistry.Builder) {
        to.covers()
    }

    override suspend fun start() {
        Desk.lay()
        try {
            Lib.ask("speak", "lang" to java.util.Locale.getDefault().language)
            Sources.look()
            Lists.moveIn()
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
        new.forEach { b -> Notices.show("read:${b.key}", Notices.make("read", b.title, if (b.fresh == 1) "New chapter" else "${b.fresh} new chapters", "book:${b.key}").build()) }
    }

    override fun full(entry: Entry) = entry.page == "reading"

    @Composable
    override fun Page(entry: Entry) = when (entry.page) {
        "book" -> BookPage(entry)
        "reading" -> Reader(entry)
        "read-find" -> FindPage(entry)
        "read-files" -> FilesPage(entry)
        "read-sources" -> SourcesPage(entry)
        "read-source" -> SourcePage(entry)
        else -> Room(entry)
    }

    @Composable
    override fun Settings() = ReadSettings()

    override fun today(): Waiting? = Desk.fresh.takeIf { it.isNotEmpty() }?.let { l -> Waiting(1) { TodayShelf(l) } }

    override fun resumes(): List<Resume> = Desk.going.filter { it.chapter.isNotEmpty() }.take(6).map { b ->
        val where = b.note.split(" · ", limit = 2)
        Resume(id, where[0], b.title, where.getOrElse(1) { b.author }, b.cover.ifEmpty { null }, b.progress, b.at, tall = true, verb = "Read") { b.on() }
    }

    override suspend fun find(words: String): List<Found> {
        val w = words.lowercase().split(' ').filter { it.isNotEmpty() }
        val mine = Desk.books.filter { b -> w.all { it in b.title.lowercase() || it in b.author.lowercase() || it in b.native } }.take(4)
        val there = runCatching { Lists.wall("", words, "", 1).first.filter { Set.adult || !it.adult }.take(4) }.getOrDefault(emptyList())
        return mine.map { found(it, 1.4f) } + there.filter { t -> mine.none { it.key == t.key } }.map { found(it, 0.8f) }
    }

    private fun found(b: Book, sure: Float) = Found(b.title, listOf(if (b.kept) "On your desk" else b.line, b.author).firstOrNull { it.isNotEmpty() } ?: "", b.cover, tall = true, sure = sure) { b.open() }

    override fun openSaved(item: JsonObject): Boolean {
        val key = item.obj("extra").s("key")
        if (item.obj("extra").s("kind") != "book" || ':' !in key) return false
        Nav.open("book:$key")
        return true
    }

    override fun shows(page: String, words: String): Boolean {
        when (page) {
            "Read" -> Nav.tab(id, "Your desk")
            "Reading list" -> Nav.tab(id, "Your list")
            "Manga downloads" -> Nav.tab(id, "Downloads")
            "Manga sources" -> Nav.tab(id, "Sources")
            "Find manga" -> {
                // "manga about …": what kind isn't part of a name
                val w = words.split(' ').filter { it.lowercase() !in setOf("manga", "book", "books", "webtoon", "webtoons") }.joinToString(" ").trim()
                if (w.isEmpty()) Nav.tab(id, "Search") else Nav.open("read-find:$w")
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
            return if (b != null && b.chapter.isNotEmpty()) "${b.title} is open where you stopped." else "Its page is on the screen, to pick a chapter from."
        }
        val o = Lib.ask("book", "key" to key, "force" to false, "seen" to 0).to<Opened>()
        val c = o.book ?: throw Trouble(o.said)
        val ch = c.chapters.find { it.number.toDoubleOrNull() == episode.toDouble() } ?: throw Trouble("${c.source} has no chapter $episode of ${c.title}.")
        if (ch.locked) throw Trouble("Chapter $episode of ${c.title} is locked on the site it comes from.")
        main { Nav.open("reading:${c.key}:${ch.id}") }
        return "Chapter $episode of ${c.title} is on the screen."
    }

    override val shares: List<Shared> = listOf(Half("read.books", "books"), Half("read.places", "places"))

    private class Half(override val kind: String, private val key: String) : Shared {
        override suspend fun all() = Lib.ask("shares").obj(key).mapValues { it.value.asObj }
        override suspend fun take(changes: Map<String, JsonObject?>) {
            Lib.ask("take", key to changes)
            Desk.lay()
        }
    }
}
