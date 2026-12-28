// The Films room: every film on Wikidata and Wikipedia, your own lists and diary, and
// the films that play here. Its catalogue and its lists are the desktop's own
// (native/films).
package tubcal.films

import android.net.Uri
import androidx.annotation.Keep
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.async
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.decodeFromJsonElement
import tubcal.core.Choices
import tubcal.core.Releases
import tubcal.core.Core
import tubcal.core.Entry
import tubcal.core.Fmt
import tubcal.core.Found
import tubcal.core.Loose
import tubcal.core.Module
import tubcal.core.Modules
import tubcal.core.Nav
import tubcal.core.Resume
import tubcal.core.Rust
import tubcal.core.Say
import tubcal.core.Saved
import tubcal.core.Shared
import tubcal.core.Trouble
import tubcal.core.Waiting
import tubcal.core.asList
import tubcal.core.asObj
import tubcal.core.b
import tubcal.core.f
import tubcal.core.i
import tubcal.core.int
import tubcal.core.list
import tubcal.core.main
import tubcal.core.obj
import tubcal.core.of
import tubcal.core.s
import tubcal.core.text
import tubcal.core.words
import tubcal.player.Engine
import tubcal.player.Play
import tubcal.player.Rung
import tubcal.player.Stream
import tubcal.player.Words

@Keep
object Lib : Rust("films") {
    external override fun open(context: android.content.Context, state: String, cache: String): String
    external override fun call(what: String, body: String): String

    /** Where you are, for release days and what may be shown freely. */
    val country get() = java.util.Locale.getDefault().country.takeIf { it.length == 2 } ?: "US"

    suspend fun here(what: String, vararg p: Pair<String, Any?>) = ask(what, "country" to country, *p)
}

internal inline fun <reified T> JsonElement.to(): T = Loose.decodeFromJsonElement(this)

/** A film as a list shows it. */
@Serializable
data class Film(
    val id: Long, val title: String = "", val year: String = "", val line: String = "", val note: String = "", val poster: String = "", val still: String = "",
    val plays: Boolean = false, val left: Double = 0.0, val minutes: Int = 0, val at: Long = 0,
    // only on the first page
    val ends: String = "", val words: String = "", val with: String = "",
) {
    val caps get() = listOf(year, line).filter { it.isNotEmpty() }.joinToString(" · ")
}

@Serializable
data class Person(val id: Long = 0, val name: String = "", val role: String = "", val wiki: String = "", val face: String = "")

@Serializable
data class Crew(val role: String, val people: List<Person>)

@Serializable
data class Fact(val label: String = "", val value: String = "", val link: String = "")

@Serializable
data class Named(val id: Long, val name: String)

/** A film's own page. */
@Serializable
data class Details(
    val real: Long, val film: Film, val kicker: String = "", val original: String = "", val overview: String = "", val wide: String = "", val directed: String = "", val with: String = "",
    val cast: List<Person> = emptyList(), val crew: List<Crew> = emptyList(), val story: String = "", val reception: String = "", val scores: List<Fact> = emptyList(),
    val facts: List<Fact> = emptyList(), val links: List<Fact> = emptyList(), val releases: List<Fact> = emptyList(), val subjects: List<Named> = emptyList(), val series: List<Named> = emptyList(),
    val article: String = "", val elsewhere: String = "", val trailer: String = "", val free: String = "", val imdb: Boolean = false,
)

/** What's yours about it. */
@Serializable
data class You(
    val listed: Boolean = false, val favourite: Boolean = false, val rating: Double = 0.0, val times: List<Long> = emptyList(), val pos: Double = 0.0, val dur: Double = 0.0,
    val stopped: Long = 0, val ends: String = "", val start: Double = 0.0, val files: List<Own> = emptyList(),
)

/** A film file of yours. */
@Serializable
data class Own(val path: String, val size: Long = 0, val words: String = "")

@Serializable
data class Size(val height: Int, val url: String, val note: String = "")

@Serializable
data class Caption(val url: String, val label: String = "", val lang: String = "", val machine: Boolean = false)

/** The Internet Archive's copy. */
@Serializable
data class Copy(val page: String = "", val subs: List<Caption> = emptyList(), val rungs: List<Size> = emptyList())

@Serializable
data class Offer(val title: String = "", val choice: String = "", val note: String = "", val height: Int = 0, val p2p: Boolean = false)

object Set {
    private val c = Choices("films")

    /** The folders your own films are in, as Android's addresses. */
    var folders by c("folders", kotlinx.serialization.json.JsonArray(emptyList()))

    /** How the numbers and lists were last left. */
    var list by c("list", "watchlist")
    var anywhere by c("anywhere", false)

    /** Films from other people's computers on mobile data, too. */
    var peersAnywhere by c("peers_anywhere", false)
}

/** What of yours every film on a list shows. It follows at once, wherever you change it. */
object Mine {
    var listed by mutableStateOf<kotlin.collections.Set<Long>>(emptySet())
        private set
    var favourites by mutableStateOf<kotlin.collections.Set<Long>>(emptySet())
        private set
    var watched by mutableStateOf<kotlin.collections.Set<Long>>(emptySet())
        private set
    var stars by mutableStateOf<Map<Long, Double>>(emptyMap())
        private set
    var places by mutableStateOf<Map<Long, Float>>(emptyMap())
        private set

    /** Goes up with every change, for the pages that count and list. */
    var turn by mutableIntStateOf(0)
        private set

    suspend fun lay() {
        val m = Lib.ask("mine")
        fun ids(k: String) = m.list(k).mapNotNull { it.text().toLongOrNull() }.toSet()
        main {
            listed = ids("listed")
            favourites = ids("favourites")
            watched = ids("watched")
            stars = m.obj("stars").mapNotNull { (k, v) -> v.text().toDoubleOrNull()?.let { k.toLong() to it } }.toMap()
            places = m.obj("places").mapNotNull { (k, v) -> v.text().toFloatOrNull()?.let { k.toLong() to it } }.toMap()
            turn++
        }
    }

    private fun mark(id: Long, what: String, on: Boolean, vararg p: Pair<String, Any?>, then: () -> Unit = {}) = Core.scope.launch {
        Lib.ask("mark", "id" to id, "what" to what, "on" to on, *p)
        lay()
        then()
    }.let {}

    fun list(id: Long, title: String) {
        val on = id !in listed
        mark(id, "watchlist", on) { Say.offer(if (on) "$title is on your watchlist" else "$title is off your watchlist", "Undo") { mark(id, "watchlist", !on) } }
    }

    fun favourite(id: Long, title: String) {
        val on = id !in favourites
        mark(id, "favourite", on) { Say.offer(if (on) "$title is a favourite" else "$title isn't a favourite any more", "Undo") { mark(id, "favourite", !on) } }
    }

    fun rate(id: Long, value: Double) = mark(id, "rating", value > 0, "value" to value)
    fun watched(id: Long, at: Long) = mark(id, "watched", true, "at" to at) { Say.offer("In your diary", "Undo") { mark(id, "watched", false, "at" to at) } }
    fun notWatched(id: Long, at: Long) = mark(id, "watched", false, "at" to at) { Say.offer("Out of your diary", "Undo") { mark(id, "watched", true, "at" to at) } }
    fun begin(id: Long) = mark(id, "place", false)
}

/** The first page. What's known stands at once; the rest comes in as it's fetched. */
object Tonight {
    @Serializable
    data class Page(
        val features: List<Film> = emptyList(), val own: Boolean = false, val going: List<Film> = emptyList(), val listed: List<Film> = emptyList(), val free: List<Film> = emptyList(),
        val yours: List<Film> = emptyList(), val lately_title: String = "", val lately: List<Film> = emptyList(), val chart: List<Film> = emptyList(),
    )

    var page by mutableStateOf<Page?>(null)
        private set
    var busy by mutableStateOf(false)
        private set

    /** The free films are looked up one by one the first time, which takes a while. */
    var freeing by mutableStateOf(false)
        private set
    var trouble by mutableStateOf("")
        private set
    private var asked = 0L

    suspend fun lay() {
        val p = Lib.here("tonight").to<Page>()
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
            if (again) Lib.ask("fetch", "part" to "again")
            // three lookups that don't wait for each other
            kotlinx.coroutines.coroutineScope {
                val parts = listOf("chart", "lately", "free").map { part ->
                    async {
                        if (part == "free") main { freeing = true }
                        runCatching { Lib.here("fetch", "part" to part) }.onFailure { x ->
                            asked = 0
                            if (part == "chart") main { trouble = x.words() }
                        }
                        lay()
                        if (part == "free") main { freeing = false }
                        more()
                    }
                }
                parts.forEach { it.await() }
            }
        } finally {
            main { busy = false }
        }
    }

    /** Who tonight's films star, and what they're about. */
    suspend fun more() {
        val ids = page?.features.orEmpty().filter { it.with.isEmpty() }.map { it.id }
        runCatching { Lib.here("fetch", "part" to "more", "ids" to ids) }
        lay()
    }
}

object Films : Module {
    override val id = "films"
    override val pages = setOf("films", "film", "film-people", "film-story", "film-person", "film-set", "films-years", "films-find")

    override suspend fun start() {
        Lib.ask("peers", "on" to (Modules.all.any { it.peers != null }))
        Mine.lay()
        Tonight.lay()
        Folders.look()
        Tonight.look(false)
    }

    override suspend fun check() {
        Folders.look()
    }

    @Composable
    override fun Page(entry: Entry) = when (entry.page) {
        "film" -> FilmPage(entry)
        "film-people" -> PeoplePage(entry)
        "film-story" -> StoryPage(entry)
        "film-person" -> PersonPage(entry)
        "film-set" -> SetPage(entry)
        "films-years" -> YearsPage(entry)
        "films-find" -> FindPage(entry)
        else -> Room(entry)
    }

    @Composable override fun Settings() = FilmSettings()

    override fun today(): Waiting? = Tonight.page?.features?.takeIf { it.isNotEmpty() }?.let { f -> Waiting(2) { Slip(f[Fmt.day(Fmt.now()).dayOfYear % f.size], Tonight.page?.own == true) } }

    override fun resumes(): List<Resume> = Tonight.page?.going.orEmpty().filter { it.id in Mine.places }.take(6).map { f ->
        Resume(id, f.caps, f.title, Fmt.left(f.left), f.poster, Mine.places[f.id] ?: 0f, f.at, tall = true) { resume(f) }
    }

    override suspend fun find(words: String): List<Found> =
        Lib.here("find", "words" to words, "kind" to "films", "from" to 0).list("items").to<List<Film>>().take(6).map { f -> Found(f.title, f.caps, f.poster, tall = true, sure = if (f.id in Mine.listed) 1.3f else 0.9f) { Nav.open("film:${f.id}") } }

    override fun openSaved(item: JsonObject): Boolean {
        val x = item.obj("extra")
        val id = x.i("film_id") ?: Regex("^wikidata:film:Q(\\d+)$").find(item.s("id"))?.groupValues?.get(1)?.toLongOrNull()
        if (x.s("kind") != "film" || id == null || id == 0L) return false
        Nav.open("film:$id")
        return true
    }

    suspend fun saved(id: Long): JsonObject = Lib.ask("saved", "id" to id).asObj
    fun savedId(id: Long) = if (id < 0) "imdb:film:tt${"%07d".format(-id)}" else "wikidata:film:Q$id"
    fun save(id: Long) = Core.scope.launch { Saved.toggle(saved(id)) }.let {}

    /** On from where you stopped: your own file first, then the Archive's copy; else its page says what there is. */
    fun resume(f: Film) = Core.scope.launch {
        copy(f)?.let { Engine.play(Showing(f, it.first)) } ?: Nav.open("film:${f.id}")
    }.let {}

    override fun shows(page: String, words: String): Boolean {
        val list = mapOf("Film watchlist" to "watchlist", "Film diary" to "diary", "Rated films" to "rated", "Favourite films" to "favourites", "Film numbers" to "numbers", "Film files" to "files")[page]
        when {
            page == "Films" -> Nav.tab(id, "Tonight")
            page == "Film calendar" -> Nav.tab(id, "Calendar")
            page == "Films by year" -> span(words)?.let { (from, year) -> Nav.open("films-years:$from" + if (year > 0) "/$year" else "") } ?: Nav.tab(id, "Decades")
            page == "Search films" -> Nav.open(if (words.isBlank()) "films-find" else "films-find:$words")
            list != null -> {
                Set.list = list
                Nav.tab(id, "Your films")
            }
            else -> return false
        }
        return true
    }

    /** "1994", "the nineties", "1950s": the decade, and the year if it's one. */
    private fun span(words: String): Pair<Int, Int>? {
        val y = Regex("\\b(1[89]\\d\\d|20\\d\\d)(s?)\\b").find(words)
        if (y != null) return y.groupValues[1].toInt().let { it / 10 * 10 to if (y.groupValues[2].isEmpty()) it else 0 }
        val named = listOf("twenties", "thirties", "forties", "fifties", "sixties", "seventies", "eighties", "nineties").indexOfFirst { it in words.lowercase() }
        val short = Regex("\\b(\\d)0'?s\\b").find(words)?.groupValues?.get(1)?.toInt()
        return if (named >= 0) 1920 + named * 10 to 0 else short?.let { (if (it < 2) 2000 else 1900) + it * 10 to 0 }
    }

    override suspend fun play(item: JsonObject, episode: Int?): String? {
        val x = item.obj("extra")
        val id = x.i("film_id") ?: Regex("^wikidata:film:Q(\\d+)$").find(item.s("id"))?.groupValues?.get(1)?.toLongOrNull() ?: return null
        if (item.s("route").isNotEmpty()) return null
        val f = Lib.here("film", "id" to id).obj("film").to<Film>()
        val name = if (f.year.isEmpty()) f.title else "${f.title} (${f.year})"
        val (from, where) = copy(f) ?: run {
            main { Nav.open("film:$id") }
            throw Trouble("$name isn't among your own films on this phone, and there's no copy that's free to show. Its page is on the screen, with where to look for it.")
        }
        return if (Engine.begin(Showing(f, from))) "$name is playing, $where." else "$name is still loading, and plays by itself once it's there."
    }

    /** Your own file of it, else the Archive's copy, and what to say of that. */
    private suspend fun copy(f: Film): Pair<Source, String>? {
        val you = Lib.ask("you", "id" to f.id).to<You>()
        you.files.firstOrNull()?.let { return Source.File(it) to "from your own files" }
        suspend fun copy(ask: String) = Lib.ask(ask, "id" to f.id).let { if (it is JsonObject) it.to<Copy>() else null }
        // it's looked for once the film's whole record is here, which says if it may be
        val copy = copy("copy_of") ?: runCatching {
            Lib.here("page", "id" to f.id)
            copy("free_copy")
        }.getOrNull()
        return copy?.takeIf { it.rungs.isNotEmpty() }?.let { Source.Archive(it) to "from the Internet Archive" }
    }

    override val shares: List<Shared> = listOf("watchlist", "favourites", "ratings", "watched", "places").map { Half("films.$it") }

    private class Half(override val kind: String) : Shared {
        override suspend fun all() = Lib.ask("shares", "kind" to kind).asObj.mapValues { it.value.asObj }
        override suspend fun take(changes: Map<String, JsonObject?>) {
            Lib.ask("take", "kind" to kind, "changes" to changes)
            Mine.lay()
            Tonight.lay()
        }
    }
}

// ── playing it ──────────────────────────────────────────────────────────────

/** Where a film can come from. */
sealed interface Source {
    class File(val own: Own) : Source
    class Archive(val copy: Copy) : Source
    class Found(val at: Int, val stream: Offer) : Source
}

/** A film, in the player. */
class Showing(val film: Film, private val from: Source) : Play() {
    override val id = "film:${film.id}"
    override val module = "films"
    override val title get() = film.title
    override val by get() = film.caps
    override val picture get() = film.still.ifEmpty { film.poster }.ifEmpty { null }
    override var item by mutableStateOf(of("id" to Films.savedId(film.id)))
        private set
    override val kept get() = false
    private var said = false

    override suspend fun from(): Double = Lib.ask("you", "id" to film.id).f("start") ?: 0.0

    override suspend fun stream(): Stream {
        item = Films.saved(film.id)
        return when (from) {
            is Source.File -> Stream(from.own.path, words = Folders.beside(from.own.path))
            is Source.Archive -> Stream(
                from.copy.rungs.first().url, rungs = from.copy.rungs.map { Rung("${it.height}p", it.height, it.url) },
                words = from.copy.subs.map { Words(it.url, if (it.machine) "${it.label}, made by a machine" else it.label, if (it.machine) "x-machine" else it.lang, mime(it.url)) },
            )
            is Source.Found -> {
                val lang = java.util.Locale.getDefault().language
                val s = Lib.ask("stream", "id" to film.id, "at" to from.at, "lang" to lang)
                val more = s.list("subs").to<List<Caption>>()
                if (!s.obj("peer").isEmpty()) {
                    val peers = Modules.all.firstNotNullOfOrNull { it.peers } ?: throw Trouble("This one comes from other people's computers. The P2P module isn't on this phone.")
                    if (!Set.peersAnywhere && Releases.metered()) throw Trouble("This one comes from other people's computers and would use your mobile data. Settings, Films, has a switch to allow that.")
                    val (url, subs) = peers.open(s.obj("peer"))
                    Stream(url, words = (subs.map { Caption(it.s("url"), it.s("label"), it.s("lang")) } + more).map(::words))
                } else Stream(s.s("url"), words = more.map(::words))
            }
        }
    }

    private fun words(c: Caption) = Words(Uri.fromFile(java.io.File(c.url)).toString(), c.label.ifEmpty { c.lang }.ifEmpty { "Subtitles" }, c.lang, mime(c.url))

    override val patience get() = if ((from as? Source.Found)?.stream?.p2p == true) "Looking for computers that have it. It can take a minute." else ""
    override fun left() = Modules.all.forEach { it.peers?.close() }

    override fun at(position: Double, duration: Double) {
        Core.scope.launch {
            val r = Lib.ask("progress", "id" to film.id, "position" to position, "duration" to if (duration > 0) duration else film.minutes * 60.0)
            if (r.b("watched") && !said) {
                said = true
                Say.it(if (r.b("off")) "In your diary, and off your watchlist" else "In your diary")
            }
            if (r.b("watched") || Engine.paused) {
                Mine.lay()
                Tonight.lay()
            }
        }
    }

    @Composable override fun Below() = Under(this)
}

internal fun mime(url: String) = if (url.substringBefore('?').endsWith(".vtt", true)) "text/vtt" else if (url.substringBefore('?').let { it.endsWith(".ass", true) || it.endsWith(".ssa", true) }) "text/x-ssa" else "application/x-subrip"
