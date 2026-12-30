// The News room: your feeds as a paper. Its Rust half (native/news) is the desktop
// room's own; this is how it looks and what you do with it on a phone.
package tubcal.news

import androidx.annotation.Keep
import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import java.time.LocalDate
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import tubcal.core.Choices
import tubcal.core.Core
import tubcal.core.Entry
import tubcal.core.Fmt
import tubcal.core.Found
import tubcal.core.Module
import tubcal.core.Nav
import tubcal.core.Prefs
import tubcal.core.Rust
import tubcal.core.Say
import tubcal.core.Shared
import tubcal.core.Waiting
import tubcal.core.asList
import tubcal.core.asObj
import tubcal.core.int
import tubcal.core.io
import tubcal.core.obj
import tubcal.core.of
import tubcal.core.s
import tubcal.core.text
import tubcal.core.texts
import tubcal.core.to
import tubcal.core.words

@Keep
object Lib : Rust("news") {
    external override fun open(context: android.content.Context, state: String, cache: String): String
    external override fun call(what: String, body: String): String
}

@Serializable
data class Story(
    val id: String, val feed: String = "", val source: String = "", val title: String = "", val dek: String = "", val link: String = "", val comments: String = "",
    val author: String = "", val at: Long = 0, val counts: String = "", val image: String = "", val small: Boolean = false, val read: Boolean = false,
) {
    /** As Saved keeps it, here and on the computer. */
    fun item(): JsonObject = of(
        "id" to id, "platform" to "news", "title" to title, "url" to link, "thumbnail" to image.ifEmpty { null }, "source" to source, "published_at" to at, "summary" to dek,
        "extra" to of("kind" to "article", "site" to Fmt.host(link), "comments" to comments, "feed" to feed, "excerpt" to dek),
    )
}

@Serializable
data class Feed(val id: String, val url: String = "", val name: String = "", val title: String = "", val site: String = "", val error: String = "", val checked: Long = 0, val unread: Int = 0, val stories: Int = 0)

@Serializable
data class Part(val feed: Feed, val lead: Story? = null, val rest: List<Story> = emptyList(), val under: List<Story> = emptyList())

@Serializable
data class Paper(val lede: Story? = null, val brief: List<Story> = emptyList(), val parts: List<Part> = emptyList(), val feeds: List<Feed> = emptyList(), val unread: Int = 0, val stories: Int = 0) {
    /** Every story in it, in order: what the reader goes on through. */
    val every: List<Story> by lazy { listOfNotNull(lede) + brief + parts.flatMap { listOfNotNull(it.lead) + it.rest + it.under } }
}

/** A list of stories, under the days they're from. */
class Days(val all: List<Story>, val days: List<Pair<String, List<Story>>>, internal val turn: Int, internal val day: LocalDate)

object Set {
    private val c = Choices("news")

    /** Minutes between looks at the feeds; 0 is only when asked. */
    var every by c("every", 30)
    var whole by c("whole", "short")
    var ahead by c("ahead", true)
    var keep by c("keep", 30)

    /** The reader's words: a share of their usual size. */
    var size by c("size", 1f)
}

/** The room as it stands: the paper as it was laid out, and what's going on. */
object Desk {
    var paper by mutableStateOf<Paper?>(null)
        private set
    var busy by mutableStateOf("")
        private set

    /** Goes up when a read mark or a feed changes, for the lists to follow. */
    var turn by mutableStateOf(0)

    /** What's been read since the paper was laid out: it dims where it is. */
    var read by mutableStateOf<Map<String, Boolean>>(emptyMap())
        private set

    /** The stories the reader was opened among, to go on with. */
    var among: List<Story> = emptyList()

    fun isRead(s: Story) = read[s.id] ?: s.read

    suspend fun lay() {
        val p = Lib.ask("paper").to<Paper>()
        read = emptyMap()
        paper = p
        turn++
    }

    /** Pictures and first lines that reading ahead found, without moving anything. */
    private suspend fun fill() {
        val p = paper ?: return
        val now = Lib.ask("rows", "ids" to p.every.map { it.id }).to<List<Story>>().associateBy { it.id }
        fun List<Story>.now() = map { now[it.id] ?: it }
        paper = p.copy(lede = p.lede?.let { now[it.id] ?: it }, brief = p.brief.now(), parts = p.parts.map { x -> x.copy(lead = x.lead?.let { now[it.id] ?: it }, rest = x.rest.now(), under = x.under.now()) })
        turn++
    }

    suspend fun look(force: Boolean) {
        if (busy.isNotEmpty()) return
        busy = "Checking your feeds"
        try {
            val fresh = Lib.ask("look", "force" to force, "every" to Set.every * 60, "keep" to Set.keep).text().toIntOrNull() ?: 0
            if (fresh > 0 || force) lay()
            if (Set.ahead) {
                busy = "Loading articles"
                Lib.ask("ahead")
                fill()
            }
        } finally {
            busy = ""
        }
    }

    fun again() = Core.scope.launch { look(true) }.let {}

    fun mark(s: Story, on: Boolean) {
        read = read + (s.id to on)
        Core.scope.launch {
            Lib.ask("read", "id" to s.id, "on" to on)
            counts()
        }
    }

    private suspend fun counts() {
        val feeds = Lib.ask("feeds").to<List<Feed>>()
        paper = paper?.copy(feeds = feeds, unread = feeds.sumOf { it.unread })
    }

    /** The lists as they were last shown: a tab you come back to has its own at once. */
    private val lists = HashMap<String, Days>()
    fun last(feed: String, unread: Boolean): Days? = lists["$feed $unread"]?.takeIf { it.day == Core.today }

    suspend fun list(feed: String, unread: Boolean): Days {
        val turn = turn
        last(feed, unread)?.takeIf { it.turn == turn }?.let { return it }
        val all = Lib.ask("list", "feed" to feed, "unread" to unread).to<List<Story>>()
        // some hundred stories, each with its day: not on the main thread
        return io { Days(all, all.groupBy { Fmt.dayLabel(it.at) }.toList(), turn, LocalDate.now()) }.also { lists["$feed $unread"] = it }
    }

    fun markAll(feed: String = "") {
        Core.scope.launch {
            val ids = Lib.ask("mark", "feed" to feed).asList.texts()
            if (ids.isEmpty()) return@launch
            read = read + ids.associateWith { true }
            counts()
            turn++
            Say.offer("${Fmt.many(ids.size, "story", "stories")} marked as read", "Undo") {
                Core.scope.launch {
                    Lib.ask("unmark", "ids" to ids)
                    read = read + ids.associateWith { false }
                    counts()
                    turn++
                }
            }
        }
    }
}

object News : Module {
    override val id = "news"
    override val pages = setOf("news", "feed", "story")
    override val note get() = Desk.paper?.unread?.takeIf { it > 0 }?.let { if (it > 99) "99" else "$it" } ?: ""

    override fun init() {
        // what was read in a private session is new again once it's over
        Core.scope.launch {
            snapshotFlow { Prefs.private }.drop(1).filter { !it }.collect {
                Lib.ask("private", "on" to false)
                Desk.lay()
            }
        }
    }

    override suspend fun start() {
        Desk.lay()
        try {
            Desk.look(false)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            android.util.Log.w("tubcal", "news", e)
        }
    }

    override suspend fun check() {
        if (Set.every == 0) return
        val fresh = Lib.ask("look", "every" to Set.every * 60, "keep" to Set.keep).text().toIntOrNull() ?: 0
        if (fresh > 0) {
            if (Set.ahead) Lib.ask("ahead")
            Desk.lay()
        }
    }

    @Composable
    override fun Page(entry: Entry) = when (entry.page) {
        "story" -> Reader(entry)
        "feed" -> FeedPage(entry)
        else -> Room(entry)
    }

    @Composable
    override fun Settings() = Column { NewsSettings() }

    override fun today(): Waiting? {
        val p = Desk.paper ?: return null
        if (p.lede == null || p.unread == 0) return null
        return Waiting(1) { Slip(p) }
    }

    override suspend fun find(words: String): List<Found> = Lib.ask("list", "words" to words).asList.take(6).map {
        val s = it.to<Story>()
        Found(s.title, "${s.source} · ${Fmt.ago(s.at)}", s.image.ifEmpty { null }) { open(s) }
    }

    fun open(s: Story, among: List<Story> = listOf(s)) {
        Desk.among = among
        if (s.link.isNotEmpty() || s.dek.isNotEmpty()) Nav.open("story:${s.id}")
    }

    override fun openSaved(item: JsonObject): Boolean {
        // a feed, as the Assistant names it
        if (item.s("platform") == "news" && item.obj("extra").s("kind") == "feed") {
            val f = Desk.paper?.feeds?.find { it.url == item.s("url") }
            if (f != null) Nav.open("feed:${f.id}") else Say.it("You don't follow ${item.s("title").ifEmpty { "that feed" }} on this phone.")
            return true
        }
        if (item.obj("extra").s("kind") != "article") return false
        open(Story(item.s("id"), title = item.s("title"), source = item.s("source"), link = item.s("url"), image = item.s("thumbnail"), at = item.int("published_at").toLong(), dek = item.s("summary"), comments = item.obj("extra").s("comments")))
        return true
    }

    override fun shows(page: String, words: String): Boolean {
        when (page) {
            "News" -> Nav.tab(id, "Front page")
            "Latest stories" -> Nav.tab(id, "Latest")
            else -> Nav.open("feed:${Desk.paper?.feeds?.find { f -> page in setOf(f.name, f.title) }?.id ?: return false}")
        }
        return true
    }

    override val shares: List<Shared> = listOf(Half("news.feeds"), Half("news.read"))

    private class Half(override val kind: String) : Shared {
        override suspend fun all() = Lib.ask("shares", "kind" to kind).asObj.mapValues { it.value.asObj }
        override suspend fun take(changes: Map<String, JsonObject?>) {
            Lib.ask("take", "kind" to kind, "changes" to changes)
            Desk.lay()
            if (kind == "news.feeds") Desk.look(false)
        }
    }
}
