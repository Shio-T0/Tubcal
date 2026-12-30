package tubcal.read

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonObject
import tubcal.anilist.AniList
import tubcal.core.*

@Serializable
data class Near(val id: String, val name: String = "")

/** What the reader's bars say. */
@Serializable
data class Head(
    val book: String = "", val cover: String = "", val author: String = "", val kind: String = "", val lang: String = "", val name: String = "", val of: String = "", val url: String = "", val next: Near? = null, val prev: Near? = null,
    val skipped: String = "", val complete: Boolean = false,
    /** Its pages go left to right, whatever you've set. */
    val ltr: Boolean = false,
)

@Serializable
data class Leaf(val url: String, val w: Int = 0, val h: Int = 0) {
    val wide get() = w > h
    val shape get() = if (w > 0 && h > 0) w.toFloat() / h else 0.68f
}

@Serializable
data class Mark(val page: Int = 0, val pages: Int = 0, val fraction: Float = 0f)

/** A chapter: pictures or words, and where you were in it. */
@Serializable
data class Told(val mode: String, val minutes: Int = 0, val pages: List<Leaf> = emptyList(), val blocks: List<JsonObject> = emptyList(), val spreads: List<List<Int>> = emptyList(), val place: Mark? = null)

/** The chapter that's open, for as long as its page is. */
class Reading(val key: String, val id: String, private val scope: CoroutineScope) : AutoCloseable {
    var head by mutableStateOf(Head())
        private set
    var told by mutableStateOf<Told?>(null)
        private set
    var trouble by mutableStateOf<String?>(null)
        private set

    var bars by mutableStateOf(true)

    /** How far in: 0 to 1; and the page, where there are pages. */
    var part by mutableFloatStateOf(0f)
        private set
    var page by mutableIntStateOf(0)
        private set
    var pages = 0
        private set

    /** What AniList was told. */
    var note by mutableStateOf("")
        private set
    private var read = false
    private var saving: Job? = null
    private var waiting = false
    private var ahead = false

    init {
        load()
    }

    fun load() {
        trouble = null
        scope.launch {
            try {
                head = Lib.ask("head", "key" to key, "chapter" to id).to()
                val t = Lib.ask("chapter", "key" to key, "chapter" to id).to<Told>()
                part = t.place?.fraction ?: 0f
                page = t.place?.page?.coerceIn(0, (t.pages.size - 1).coerceAtLeast(0)) ?: 0
                pages = if (t.mode == "pages") t.pages.size else 0
                told = t
                // opening it is a place to come back to
                at(page, part)
                Desk.lay()
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                trouble = e.words()
            }
        }
    }

    /** Where you are now: kept a moment later, not at every step. */
    fun at(page: Int, part: Float) {
        this.page = page
        this.part = part.coerceIn(0f, 1f)
        if (part > 0.6f) lookAhead()
        waiting = true
        saving?.cancel()
        saving = scope.launch {
            delay(1500)
            keep()
        }
    }

    private suspend fun keep() {
        if (!waiting) return
        waiting = false
        Lib.ask("place", "key" to key, "chapter" to id, "page" to page, "pages" to pages, "fraction" to part)
        Desk.lay()
    }

    /** The next chapter comes while you're finishing this one. */
    private fun lookAhead() {
        val next = head.next ?: return
        if (ahead) return
        ahead = true
        scope.launch { runCatching { Lib.ask("ahead", "key" to key, "chapter" to next.id).asList.texts().forEach { Pictures.file(it) } } }
    }

    /** You got to its end: it's read, and AniList hears of it. */
    fun finished() {
        if (read || told == null) return
        read = true
        Core.scope.launch {
            val v = Lib.ask("finished", "key" to key, "chapter" to id)
            keep()
            Desk.lay()
            val (media, n) = (v.i("media") ?: 0) to (v.i("number") ?: 0)
            if (!Set.sync || !AniList.connected || media <= 0 || n < 1 || Prefs.private) return@launch
            note = try {
                Lists.advance(media, n, v.s("name").replaceFirstChar(Char::lowercase))
            } catch (e: Exception) {
                "AniList wasn't updated: ${e.words()}"
            }
        }
    }

    fun step(by: Int): Boolean {
        val to = (if (by > 0) head.next else head.prev) ?: return false.also { Say.it(if (by > 0) "This is the latest chapter" else "This is the first chapter") }
        Nav.replace("reading:$key:${to.id}")
        return true
    }

    override fun close() {
        Core.scope.launch { keep() }
    }
}

/** Which way a book's pages go: as you've set it, unless the book says so itself. */
internal object Way {
    /** The last book of those that was turned round by hand. */
    private var own by mutableStateOf<Pair<String, String>?>(null)

    fun of(r: Reading) = own?.takeIf { it.first == r.key }?.second ?: if (r.head.ltr && Set.turn == "rtl") "ltr" else Set.turn

    fun turn(r: Reading, way: String) {
        if (r.head.ltr) own = r.key to way else Set.turn = way
    }
}

/** A chapter's pictures, as files: a few at a time, and each site in the way it wants to be asked. */
object Pictures {
    private val doors = Semaphore(4)
    private val here = java.util.concurrent.ConcurrentHashMap<String, String>()

    fun known(url: String) = here[url]

    /** How wide a picture is for its height, for those whose site couldn't say before they came. */
    private val shapes = Ledger<String, Float>()
    fun shape(url: String): Float? = shapes[url]
    fun measured(url: String, shape: Float) {
        if (shape > 0f && shapes[url] == null) shapes[url] = shape
    }

    /** A file's path; or the address itself, when anybody can have it. */
    suspend fun file(url: String): String = here[url] ?: doors.withPermit { here[url] ?: Lib.ask("picture", "url" to url).text().also { here[url] = it } }

    fun forget(url: String) {
        here.remove(url)
    }
}
