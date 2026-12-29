// Films & Series: what your add-ons list and stream, films that are free to share,
// your own files, and your lists. All of that is the desktop's own (native/films);
// here is how a phone shows and plays it.
package tubcal.films

import android.net.Uri
import androidx.annotation.Keep
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import java.io.File
import java.util.Locale
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.decodeFromJsonElement
import tubcal.core.Choices
import tubcal.core.Core
import tubcal.core.Entry
import tubcal.core.Fmt
import tubcal.core.Found
import tubcal.core.Load
import tubcal.core.Loose
import tubcal.core.Module
import tubcal.core.Modules
import tubcal.core.Nav
import tubcal.core.Releases
import tubcal.core.Resume
import tubcal.core.Rust
import tubcal.core.Saved
import tubcal.core.Say
import tubcal.core.Shared
import tubcal.core.Trouble
import tubcal.core.Waiting
import tubcal.core.asObj
import tubcal.core.b
import tubcal.core.list
import tubcal.core.main
import tubcal.core.obj
import tubcal.core.of
import tubcal.core.s
import tubcal.core.text
import tubcal.core.texts
import tubcal.core.words
import tubcal.player.Engine
import tubcal.player.Play
import tubcal.player.Rung
import tubcal.player.Stream
import tubcal.player.Words
import tubcal.ui.Window

@Keep
object Lib : Rust("films") {
    external override fun open(context: android.content.Context, state: String, cache: String): String
    external override fun call(what: String, body: String): String

    /** Where you are, for what may be shown freely and for JustWatch. */
    private val country get() = Locale.getDefault().country.takeIf { it.length == 2 } ?: "US"

    /** The tallest picture that's worth asking for, on this connection. 0: any. */
    private val cap get() = if (Releases.metered()) tubcal.player.Set.heightMobile else tubcal.player.Set.height

    suspend fun here(what: String, vararg p: Pair<String, Any?>) = ask(what, "country" to country, "cap" to cap, *p)
}

internal inline fun <reified T> JsonElement.to(): T = Loose.decodeFromJsonElement(this)

/** A film or a series as a list shows it. */
@Serializable
data class Card(
    val key: String, val saved: String = "", val title: String = "", val year: String = "", val poster: String = "", val still: String = "", val series: Boolean = false,
    // only of what you go on with: what plays, which episode that is, and the seconds left
    val plays: String = "", val label: String = "", val left: Double = 0.0, val at: Long = 0,
) {
    val line get() = listOf(year.trimEnd('–', '-'), if (series) "Series" else "").filter { it.isNotEmpty() }.joinToString(", ")
}

/** What the first page opens with. */
@Serializable
data class Lead(
    val key: String, val saved: String = "", val title: String = "", val year: String = "", val poster: String = "", val still: String = "", val series: Boolean = false, val plays: String = "", val label: String = "",
    val left: Double = 0.0, val `when`: String = "", val words: String = "", val band: List<String> = emptyList(),
) {
    val card get() = Card(key, saved, title, year, poster, still, series, plays, label, left)
}

@Serializable
data class Shelf(val key: String = "", val title: String = "", val items: List<Card> = emptyList())

@Serializable
data class Fact(val label: String, val values: List<String> = emptyList(), val search: Boolean = false)

/** A title's own page. */
@Serializable
data class Details(
    val key: String, val saved: String = "", val title: String = "", val year: String = "", val poster: String = "", val still: String = "", val series: Boolean = false, val band: List<String> = emptyList(),
    val words: String = "", val trailer: String = "", val facts: List<Fact> = emptyList(), val justwatch: String = "", val seasons: List<Long> = emptyList(),
) {
    val card get() = Card(key, saved, title, year, poster, still, series)
}

/** What's yours about it, and what Play plays. */
@Serializable
data class You(
    val plays: String = "", val left: Double = 0.0, val `when`: String = "", val season: Long? = null, val episode: Long? = null, val rating: Double = 0.0, val times: List<Long> = emptyList(),
    val seen: Boolean = false, val next: String? = null,
)

@Serializable
data class Episode(
    val plays: String, val n: Long = 0, val place: String = "", val name: String = "", val words: String = "", val still: String = "", val `when`: String = "", val out: Boolean = true, val next: Boolean = false,
    val watched: Boolean = false, val part: Float = 0f,
) {
    val title get() = name.ifEmpty { "Episode $n" }
}

/** One way to watch something. */
@Serializable
data class Way(val key: String, val quality: String = "", val words: String = "", val facts: String = "", val p2p: Boolean = false)

/** Where some of them come from: an add-on, your files, the Internet Archive. */
@Serializable
data class Place(val key: String, val name: String = "", val lines: List<Way> = emptyList())

@Serializable
data class Elsewhere(val name: String = "", val url: String = "")

@Serializable
data class Ways(val sources: List<Place> = emptyList(), val why: String = "", val elsewhere: List<Elsewhere> = emptyList()) {
    val peers get() = sources.any { s -> s.lines.any { it.p2p } }
    fun way(key: String) = sources.firstNotNullOfOrNull { s -> s.lines.find { it.key == key } }
}

object Set {
    private val c = Choices("films")

    /** The folders your own files are in, as Android's addresses. */
    var folders by c("folders", JsonArray(emptyList()))

    /** The shelf of your library you were on. */
    var list by c("list", "watchlist")

    /** P2P on mobile data, too. */
    var peersAnywhere by c("peers_anywhere", false)
}

/** What of yours every title on a list shows. It follows at once, wherever you change it. */
object Mine {
    var listed by mutableStateOf<kotlin.collections.Set<String>>(emptySet())
        private set
    var favourites by mutableStateOf<kotlin.collections.Set<String>>(emptySet())
        private set
    var seen by mutableStateOf<kotlin.collections.Set<String>>(emptySet())
        private set

    /** How far you are in a film, 0 to 1. */
    var places by mutableStateOf<Map<String, Float>>(emptyMap())
        private set

    /** Goes up with every change, for the pages that list. */
    var turn by mutableIntStateOf(0)
        private set

    suspend fun lay() {
        val m = Lib.ask("mine")
        fun keys(k: String) = m.list(k).texts().toSet()
        main {
            listed = keys("listed")
            favourites = keys("favourites")
            seen = keys("seen")
            places = m.obj("places").mapNotNull { (k, v) -> v.text().toFloatOrNull()?.let { k to it } }.toMap()
            turn++
        }
        Front.lay()
    }

    private fun mark(key: String, what: String, on: Boolean, vararg p: Pair<String, Any?>, then: () -> Unit = {}) = Core.scope.launch {
        Lib.ask("mark", "key" to key, "what" to what, "on" to on, *p)
        lay()
        then()
    }.let {}

    fun list(key: String) {
        val on = key !in listed
        mark(key, "watchlist", on) { Say.offer(if (on) "Added to To watch" else "Removed from To watch", "Undo") { mark(key, "watchlist", !on) } }
    }

    fun favourite(key: String) {
        val on = key !in favourites
        mark(key, "favourite", on) { Say.offer(if (on) "Added to favourites" else "Removed from favourites", "Undo") { mark(key, "favourite", !on) } }
    }

    fun rate(key: String, value: Double) = mark(key, "rating", value > 0, "value" to value)

    /** A film, an episode or a whole season. `times`: when a film was watched before, for Undo. */
    fun watched(key: String, plays: List<String>, on: Boolean, times: List<Long> = emptyList()) = mark(key, "watched", on, "plays" to plays) {
        Say.offer(if (on) "Marked as watched" else "Marked as not watched", "Undo") {
            if (on || times.isEmpty()) mark(key, "watched", !on, "plays" to plays) else times.forEach { mark(key, "watched", true, "plays" to plays, "at" to it) }
        }
    }
}

/** The first page. What's kept here stands at once; the catalogues come in as they answer. */
object Front {
    @Serializable
    data class Page(val lead: Lead? = null, val going: List<Card> = emptyList(), val listed: List<Card> = emptyList())

    var page by mutableStateOf<Page?>(null)
        private set
    var shelves by mutableStateOf<List<Shelf>>(emptyList())
        private set
    var busy by mutableStateOf(false)
        private set
    var trouble by mutableStateOf("")
        private set
    private var first: JsonArray = JsonArray(emptyList())
    private var asked = 0L

    suspend fun lay() {
        val p = Lib.here("home", "first" to first).to<Page>()
        main { page = p }
    }

    suspend fun look(again: Boolean) {
        if (busy || !again && Fmt.now() - asked < 3 * 3600) return
        main {
            busy = true
            trouble = ""
        }
        asked = Fmt.now()
        try {
            val r = Lib.here("rows")
            val all = r.list("rows").to<List<Shelf>>()
            first = r.list("rows").firstOrNull().list("items")
            main {
                if (all.isNotEmpty()) shelves = all
                trouble = r.s("trouble")
            }
            if (trouble.isNotEmpty()) asked = 0
            lay()
            if (Lib.ask("fill", "which" to "watchlist").text() != "0") lay()
            // a list says little of the one that's shown large
            page?.lead?.takeIf { it.words.isEmpty() }?.let {
                Lib.here("title", "key" to it.key)
                lay()
            }
        } catch (e: kotlinx.coroutines.CancellationException) {
            throw e
        } catch (e: Exception) {
            asked = 0
            main { trouble = e.words() }
        } finally {
            main { busy = false }
        }
    }

    /** Your add-ons changed: what they said before doesn't count. */
    fun afresh() {
        Streams.forget()
        asked = 0
        Core.scope.launch { look(true) }
    }
}

/** What there is to play, for each film or episode you looked at. A page and the player share it. */
object Streams {
    private class Held(val at: Long, val load: Load<Ways>)

    private val all = object : LinkedHashMap<String, Held>(16, 0.75f, true) {
        override fun removeEldestEntry(e: Map.Entry<String, Held>) = size > 12
    }

    /** Some addresses don't last longer than these ten minutes. */
    fun of(plays: String): Load<Ways> {
        all[plays]?.takeIf { Fmt.now() - it.at < 540 }?.let { return it.load }
        return Load(Core.scope) { again -> Lib.here("ways", "plays" to plays, "again" to again).to<Ways>() }.also { all[plays] = Held(Fmt.now(), it) }
    }

    suspend fun wait(plays: String): Ways {
        val l = main { of(plays) }
        snapshotFlow { l.busy }.first { !it }
        return l.value ?: throw Trouble(l.trouble ?: "Your add-ons didn't answer. Check your connection.")
    }

    fun forget() = all.clear()
}

object Films : Module {
    override val id = "films"
    override val pages = setOf("films", "film", "films-search", "films-addons")

    override suspend fun start() {
        Lib.ask("peers", "on" to Modules.all.any { it.peers != null })
        Mine.lay()
        Folders.look()
        Front.look(false)
        // films an older version kept under other numbers
        runCatching { if (Lib.ask("settle").text() != "0") Mine.lay() }
    }

    override suspend fun check() {
        Folders.look()
    }

    @Composable
    override fun Page(entry: Entry) = when (entry.page) {
        "film" -> TitlePage(entry)
        "films-search" -> SearchPage(entry)
        "films-addons" -> AddonsPage(entry)
        else -> Room(entry)
    }

    @Composable override fun Settings() = FilmSettings()

    override fun today(): Waiting? = Front.page?.lead?.let { Waiting(2) { Slip(it) } }

    override fun resumes(): List<Resume> = Front.page?.going.orEmpty().filter { it.left > 0 }.take(6).map { c ->
        Resume(id, c.label.ifEmpty { c.year }, c.title, Fmt.left(c.left), c.poster, Mine.places[c.plays] ?: 0f, c.at, tall = true) { play(c, c.plays) }
    }

    override suspend fun find(words: String): List<Found> =
        Lib.here("search", "words" to words).to<List<Card>>().take(6).map { c -> Found(c.title, c.line, c.poster, tall = true, sure = if (c.key in Mine.listed) 1.3f else 0.9f) { Nav.open("film:${c.key}") } }

    private val saves = listOf("imdb:film:", "imdb:series:", "stremio:", "wikidata:film:", "tmdb:movie:")

    override fun openSaved(item: JsonObject): Boolean {
        if (saves.none { item.s("id").startsWith(it) }) return false
        Core.scope.launch { keyOf(item)?.let { Nav.open("film:$it") } ?: Say.bad("Couldn't find that film.") }
        return true
    }

    private suspend fun keyOf(item: JsonObject): String? = runCatching { Lib.ask("of_saved", "item" to item).text().ifEmpty { null } }.getOrNull()

    fun save(key: String) = Core.scope.launch { Saved.toggle(Lib.ask("saved", "key" to key).asObj) }.let {}

    /** Plays it, on from where you stopped. Without `way`, whatever is most like the last one you chose. */
    fun play(c: Card, plays: String, way: Way? = null) {
        val now = Engine.now as? Showing
        val same = now?.plays == plays
        // it's on already
        if (same && Engine.trouble == null && (way == null || way.key == now.way)) return Engine.play(now)
        Engine.play(Showing(c, plays, way), Engine.position.takeIf { same && it > 5 })
    }

    override fun shows(page: String, words: String): Boolean {
        val list = mapOf(
            "Films to watch" to "watchlist", "Films in progress" to "watching", "Watched films" to "watched", "Rated films" to "rated", "Favourite films" to "favourites", "Film files" to "files",
        )[page]
        when {
            page == "Films & Series" -> Nav.tab(id, "Home")
            page == "Discover films" -> Nav.tab(id, "Discover")
            page == "Film calendar" -> Nav.tab(id, "Calendar")
            page == "Film add-ons" -> Nav.open("films-addons")
            page == "Search films" -> Nav.open(if (words.isBlank()) "films-search" else "films-search:$words")
            list != null -> {
                Set.list = list
                Nav.tab(id, "Library")
            }
            else -> return false
        }
        return true
    }

    override suspend fun play(item: JsonObject, episode: Int?): String? {
        if (saves.none { item.s("id").startsWith(it) } || item.s("route").isNotEmpty()) return null
        val key = keyOf(item) ?: return null
        val d = Lib.here("title", "key" to key).to<Details>()
        val you = Lib.ask("you", "key" to key).to<You>()
        var name = if (d.year.isEmpty()) d.title else "${d.title} (${d.year})"
        var plays = you.plays
        if (d.series) {
            val season = you.season ?: d.seasons.firstOrNull { it > 0 } ?: throw Trouble("The user's add-ons list no episodes of $name.")
            val all = Lib.ask("episodes", "key" to key, "season" to season).to<List<Episode>>()
            val e = (if (episode != null) all.find { it.n == episode.toLong() } else all.find { it.plays == plays }) ?: throw Trouble(if (episode != null) "Season $season of $name has no episode $episode." else "There's no episode of $name to play yet.")
            if (!e.out) throw Trouble("Episode ${e.n} of season $season of $name isn't out yet.")
            plays = e.plays
            name = "${e.place} of ${d.title}"
        }
        val found = Streams.wait(plays)
        val way = Lib.here("pick", "plays" to plays)
        if (way.b("peers")) {
            main { Nav.open("film:$key") }
            throw Trouble("Nothing plays. There are only P2P streams for $name, which show the user's IP address to other people, so they have to choose one themselves. Its page is on the screen.")
        }
        return if (Engine.begin(Showing(d.card, plays, found.way(way.s("way"))))) "$name is playing, from ${way.s("whose")}." else "$name is still loading, and plays by itself once it's there."
    }

    override val shares: List<Shared> = listOf("watchlist", "favourites", "ratings", "watched", "places").map { Half("films.$it") }

    private class Half(override val kind: String) : Shared {
        override suspend fun all() = Lib.ask("shares", "kind" to kind).asObj.mapValues { it.value.asObj }
        override suspend fun take(changes: Map<String, JsonObject?>) {
            Lib.ask("take", "kind" to kind, "changes" to changes)
            Mine.lay()
        }
    }
}

// ── playing it ──────────────────────────────────────────────────────────────

internal const val PEERS = "P2P shares your IP with peers."

/** A film or an episode, in the player. `asked`: the stream you chose, else one is chosen for you. */
class Showing(val card: Card, val plays: String, private val asked: Way? = null) : Play() {
    @Serializable
    data class Near(val plays: String, val title: String = "", val still: String = "")

    @Serializable
    data class About(
        val title: String = "", val show: String = "", val place: String = "", val year: String = "", val label: String = "", val words: String = "", val minutes: Int = 0, val start: Double = 0.0, val season: Long? = null,
        val after: Near? = null, val before: Near? = null, val goes_on: Boolean = true, val saved: JsonObject? = null, val extra: JsonObject? = null,
    )

    companion object {
        /** P2P was turned off: what comes that way stops. */
        fun stopPeers() {
            if ((Engine.now as? Showing)?.peers == true) Engine.close()
        }
    }

    var about by mutableStateOf<About?>(null)
        private set

    /** The stream that plays, for the list to show. */
    var way by mutableStateOf(asked?.key ?: "")
        private set
    private var peers by mutableStateOf(asked?.p2p == true)
    private var said = false

    override val id = plays
    override val module = "films"
    override val voice = asked?.key ?: ""
    override val title get() = about?.title?.ifEmpty { null } ?: card.label.ifEmpty { card.title }
    override val by get() = if (!card.series) card.year else about?.takeIf { it.place.isNotEmpty() }?.let { "${it.show}, ${it.place.replaceFirstChar(Char::lowercase)}" } ?: card.title
    override val picture get() = (about?.extra.s("still").ifEmpty { card.still }.ifEmpty { card.poster }).removePrefix("wide:").ifEmpty { null }
    override val item get() = about?.saved ?: of("id" to card.saved)
    override val kept get() = false

    private suspend fun known(): About = about ?: Lib.here("item", "plays" to plays).to<About>().also { main { about = it } }

    override suspend fun from(): Double = runCatching { known().start }.getOrDefault(0.0)

    override suspend fun stream(): Stream {
        known()
        Streams.wait(plays)
        val key = asked?.key ?: Lib.here("pick", "plays" to plays).let {
            if (it.b("peers")) throw Trouble("There are only P2P streams for this. $PEERS Choose one under Streams.")
            main { peers = it.b("p2p") }
            it.s("way")
        }
        main { way = key }
        if (peers && !Set.peersAnywhere && Releases.metered()) throw Trouble("P2P is off on mobile data. Turn it on in Settings → Films & Series.")
        val s = Lib.here("stream", "plays" to plays, "way" to key, "lang" to Locale.getDefault().language)
        val whose = s.s("whose")
        val more = s.list("subs").map { it.words(whose) }
        val stream = when {
            s.s("file").isNotEmpty() -> Stream(s.s("file"), words = Folders.beside(s.s("file")))
            s.obj("peer").isNotEmpty() -> {
                val p2p = Modules.all.firstNotNullOfOrNull { it.peers } ?: throw Trouble("This stream needs the P2P streams module.")
                val (url, subs) = p2p.open(s.obj("peer"))
                Stream(url, words = subs.map { it.words("With the video") } + more)
            }
            else -> {
                val rungs = s.list("rungs").map { Rung("${it.s("height")}p", it.s("height").toIntOrNull() ?: 0, it.s("url")) }
                Stream(s.s("url").ifEmpty { rungs.firstOrNull()?.url ?: "" }, rungs = rungs, words = more)
            }
        }
        Core.scope.launch { captions(key) }
        return stream
    }

    /** The add-ons' subtitles. Each is fetched only when it's chosen. */
    private suspend fun captions(way: String) {
        val all = runCatching { Lib.ask("subtitles", "plays" to plays, "way" to way, "lang" to tubcal.player.Set.lang, "locale" to Locale.getDefault().toString()) }.getOrNull() ?: return
        val words = (all as? JsonArray).orEmpty().map { x ->
            Words("addon:${x.s("at")}", x.s("label"), x.s("lang"), "application/x-subrip", x.s("from")) { Uri.fromFile(File(Lib.ask("subtitle", "plays" to plays, "at" to x.s("at").toInt()).text())).toString() }
        }
        main { Engine.offer(this@Showing, words) }
    }

    /** One that's a file here, or at an address of its own. */
    private fun JsonElement.words(from: String): Words {
        val at = s("url")
        return Words(if (at.startsWith("/")) Uri.fromFile(File(at)).toString() else at, s("label").ifEmpty { s("lang") }.ifEmpty { "Subtitles" }, s("lang"), mime(at), s("from").ifEmpty { from })
    }

    override val patience get() = if (peers) "Looking for peers. This can take a minute." else ""

    override fun left() {
        Modules.all.forEach { it.peers?.close() }
        Core.scope.launch { if (Engine.now !is Showing) Lib.ask("stop") }
    }

    private fun near(n: Near?) = n?.let { Showing(card.copy(label = it.title, still = it.still.ifEmpty { card.still }), it.plays) }
    override fun next() = near(about?.after)
    override fun before() = near(about?.before)
    override val goesOn get() = about?.goes_on != false

    override fun at(position: Double, duration: Double) {
        Core.scope.launch {
            val r = Lib.ask("progress", "plays" to plays, "position" to position, "duration" to if (duration > 0) duration else (about?.minutes ?: 0) * 60.0, "label" to (about?.label ?: ""))
            if (r.b("off") && !said) Say.it("Removed from To watch")
            if (r.b("watched")) said = true
            if (r.b("watched") || Engine.paused) Mine.lay()
        }
    }

    @Composable override fun Below() = Under(this)
}

/** YouTube has the trailers: in Videos when it's here, else in the browser. */
internal fun trailer(d: Details) {
    val url = "https://www.youtube.com/watch?v=${d.trailer}"
    // its name comes along, for when YouTube won't say it
    if (!Modules.openSaved(of("id" to "yt:${d.trailer}", "platform" to "youtube", "title" to "${d.title} (trailer)", "url" to url))) Window.web(url)
}

internal fun mime(url: String) = url.substringBefore('?').lowercase().let { if (it.endsWith(".vtt")) "text/vtt" else if (it.endsWith(".ass") || it.endsWith(".ssa")) "text/x-ssa" else "application/x-subrip" }
