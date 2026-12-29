// The Podcasts room: the shows you follow, where you stopped, what's up next, the
// moments you marked, and episodes kept for when there's no connection. Its shelf is
// the desktop's own (native/podcasts).
package tubcal.podcasts

import androidx.annotation.Keep
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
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
import tubcal.core.Loose
import tubcal.core.Module
import tubcal.core.Nav
import tubcal.core.Notices
import tubcal.core.Prefs
import tubcal.core.Resume
import tubcal.core.Rust
import tubcal.core.Say
import tubcal.core.Saved
import tubcal.core.Shared
import tubcal.core.Waiting
import tubcal.core.asList
import tubcal.core.asObj
import tubcal.core.i
import tubcal.core.int
import tubcal.core.list
import tubcal.core.main
import tubcal.core.obj
import tubcal.core.of
import tubcal.core.s
import tubcal.core.text
import tubcal.core.texts
import tubcal.player.Engine
import tubcal.player.Mark as Chapter

@Keep
object Lib : Rust("podcasts") {
    external override fun open(context: android.content.Context, state: String, cache: String): String
    external override fun call(what: String, body: String): String
}

internal inline fun <reified T> JsonElement.to(): T = Loose.decodeFromJsonElement(this)

@Serializable
data class Show(
    val id: Long, val feed: String = "", val title: String = "", val author: String = "", val about: String = "", val image: String = "", val site: String = "",
    val serial: Boolean = false, val explicit: Boolean = false, val followed: Boolean = false, val error: String = "", val speed: Float? = null, val trim: Boolean? = null,
    val even: Boolean? = null, val skip_start: Double = 0.0, val skip_end: Double = 0.0, val keep_newest: Int = 0, val oldest_first: Boolean = false,
    val episodes: Int = 0, val unheard: Int = 0, val fresh: Int = 0, val latest: Long = 0,
) {
    val own get() = speed != null || trim != null || even != null || skip_start > 0 || skip_end > 0
}

@Serializable
data class Episode(
    val id: Long, val show_id: Long = 0, val show: String = "", val title: String = "", val link: String = "", val image: String = "", val gist: String = "", val at: Long = 0,
    val duration: Double = 0.0, val label: String = "", val number: Int = 0, val position: Double = 0.0, val played: Long = 0, val heard: Boolean = false, val fresh: Boolean = false,
    val queued: Boolean = false, val kept: Boolean = false, val bytes: Long = 0, val transcript: Boolean = false, val marks: Int = 0,
) {
    val begun get() = position >= 5
    val part get() = if (duration > 0) (position / duration).toFloat().coerceIn(0f, 1f) else 0f

    /** "46 min left", or how long it is. */
    val long get() = if (duration <= 0) "" else if (begun) Fmt.left(duration - position) else Fmt.span(duration)
}

/** A moment you marked. */
@Serializable
data class Moment(
    val id: Long, val episode: Long = 0, val at: Double = 0.0, val note: String = "", val said: String = "", val made: Long = 0, val title: String = "", val show: String = "", val image: String = "",
)

@Serializable
data class Said(val at: Double = -1.0, val end: Double = 0.0, val who: String = "", val text: String = "")

object Set {
    private val c = Choices("podcasts")
    var speed by c("speed", 1f)
    var trim by c("trim", false)
    var even by c("even", false)
    var back by c("back", 15)
    var ahead by c("ahead", 30)

    /** What follows an episode: `queue`, then `show` its next one too, or `stop`. */
    var after by c("after", "queue")

    /** Minutes between looks at the feeds; 0 is only when asked. */
    var every by c("every", 60)
    var dropHeard by c("drop_heard", true)

    /** The sea moves. */
    var moving by c("moving", true)

    /** The longest episode you have time for, in minutes; 0 is any. */
    var longest by c("longest", 0)
    var order by c("order", "recent")
    var country by c("country", "")

    /** Shows that keep their newest do so on mobile data too. */
    var mobile by c("mobile", false)

    /** The feeds a notice comes for. */
    var tell by c("tell", JsonArray(emptyList()))

    fun country(): String = country.ifEmpty { java.util.Locale.getDefault().country.takeIf { it.length == 2 } ?: "US" }
}

/** The lists, as they stand. */
object Desk {
    var ready by mutableStateOf(false)
        private set
    var shows by mutableStateOf<List<Show>>(emptyList())
        private set
    var fresh by mutableStateOf<List<Episode>>(emptyList())
        private set
    var started by mutableStateOf<List<Episode>>(emptyList())
        private set
    var queue by mutableStateOf<List<Episode>>(emptyList())
        private set
    var kept by mutableStateOf<List<Episode>>(emptyList())
        private set
    var busy by mutableStateOf(false)
        private set

    /** Goes up when something about an episode changed, for the pages to follow. */
    var turn by mutableStateOf(0)
        private set
    var marks by mutableStateOf<List<Moment>?>(null)
        private set

    suspend fun lay() {
        val l = Lib.ask("lists")
        val s = Lib.ask("shows").to<List<Show>>()
        main {
            shows = s
            fresh = l.list("fresh").to()
            started = l.list("started").to<List<Episode>>().sortedByDescending { it.played }
            queue = l.list("queue").to()
            kept = l.list("kept").to()
            ready = true
            turn++
            Track.follow()
        }
    }

    suspend fun layMarks() {
        val m = Lib.ask("marks").to<List<Moment>>()
        main { marks = m }
    }

    /** Something to do, and then the lists again. */
    fun act(what: String, vararg p: Pair<String, Any?>, then: () -> Unit = {}) = Core.scope.launch {
        Lib.ask(what, *p)
        lay()
        then()
    }.let {}

    /** Look at the feeds. New episodes come back, for a notice. */
    suspend fun look(force: Boolean): List<Episode> {
        if (busy) return emptyList()
        main { busy = true }
        try {
            val r = Lib.ask("look", "seconds" to if (force) 0 else Set.every * 60)
            val new = r.list("new").to<List<Episode>>()
            if (r.int("looked") > 0) lay()
            if (force) {
                val bad = r.int("bad")
                val said = if (new.isEmpty()) "Nothing new" else Fmt.many(new.size, "new episode")
                Say.it(if (bad > 0) "$said. ${Fmt.many(bad, "feed")} didn't answer" else said)
            }
            Keeper.newest()
            return new
        } finally {
            main { busy = false }
        }
    }

    fun again() = Core.scope.launch { look(true) }.let {}

    fun follow(show: Show, on: Boolean) = act("follow", "id" to show.id, "on" to on) {
        if (on) Say.it("Following ${show.title}") else Say.offer("Unfollowed ${show.title}", "Undo") { act("follow", "id" to show.id, "on" to true) }
    }

    fun queue(e: Episode) {
        val ids = queue.map { it.id }
        if (e.id in ids) act("queue", "ids" to ids - e.id) { Say.offer("Removed from queue", "Undo") { act("queue", "ids" to ids) } }
        else if (Track.now?.e?.id == e.id) Say.it("This is already playing")
        else act("queue", "ids" to ids + e.id) { Say.it(if (ids.isEmpty()) "Playing next" else "Added to queue, number ${ids.size + 1}") }
    }

    fun playNext(e: Episode) = act("queue", "ids" to listOf(e.id) + (queue.map { it.id } - e.id)) { Say.it("Playing next") }

    /** In another order: shown at once, written after. */
    fun order(new: List<Episode>) {
        queue = new
        Track.follow()
        act("queue", "ids" to new.map { it.id })
    }

    fun clearQueue() {
        val ids = queue.map { it.id }
        act("queue", "ids" to emptyList<Long>()) { Say.offer("Queue cleared", "Undo") { act("queue", "ids" to ids) } }
    }

    fun aside(list: List<Episode>) {
        val ids = list.map { it.id }
        act("fresh", "ids" to ids, "on" to false) { Say.offer(if (ids.size == 1) "Removed from New" else "${Fmt.many(ids.size, "episode")} removed from New", "Undo") { act("fresh", "ids" to ids, "on" to true) } }
    }

    fun heard(list: List<Episode>, on: Boolean) {
        val ids = list.map { it.id }
        if (on && Track.now?.e?.id in ids) Engine.close()
        act("heard", "ids" to ids, "on" to on) {
            if (on) ids.forEach(Keeper::heard)
            val said = if (ids.size == 1) "Marked as ${if (on) "" else "un"}played" else "${Fmt.many(ids.size, "episode")} marked as played"
            Say.offer(said, "Undo") { act("heard", "ids" to ids, "on" to !on) }
        }
    }

    // ── moments ─────────────────────────────────────────────────────────────

    fun note(m: Moment, words: String) = Core.scope.launch {
        Lib.ask("mark_note", "id" to m.id, "note" to words)
        layMarks()
        turn++
    }.let {}

    fun drop(m: Moment) = Core.scope.launch {
        Lib.ask("unmark", "id" to m.id)
        layMarks()
        turn++
        Say.offer("Moment deleted", "Undo") {
            Core.scope.launch {
                Lib.ask("remark", "id" to m.id, "episode" to m.episode, "at" to m.at, "note" to m.note, "said" to m.said, "made" to m.made)
                layMarks()
                turn++
            }
        }
    }.let {}

    // ── opening ─────────────────────────────────────────────────────────────

    fun play(id: Long, at: Double? = null, show: Boolean = true) = Core.scope.launch {
        val e = Lib.ask("episode", "id" to id).to<Episode>()
        val s = Lib.ask("show", "id" to e.show_id).to<Show>()
        Track.play(Track(e, s), at, show)
    }.let {}

    fun press(e: Episode) = if (Track.now?.e?.id == e.id && Engine.trouble == null) Engine.toggle() else play(e.id, show = false)

    suspend fun save(e: Episode) {
        val r = Lib.ask("ref", "id" to e.id)
        Saved.toggle(
            of(
                "id" to savedId(e.id), "platform" to "podcast", "title" to e.title, "url" to e.link, "thumbnail" to e.image.ifEmpty { null }, "source" to e.show,
                "summary" to e.gist.take(300), "published_at" to e.at,
                "extra" to of("kind" to "podcast", "episode_id" to e.id, "feed" to r.s("feed"), "guid" to r.s("guid"), "duration" to e.duration),
            ),
        )
    }

    fun savedId(id: Long) = "podcast:$id"
}

object Podcasts : Module {
    override val id = "podcasts"
    override val pages = setOf("podcasts", "podcast", "episode", "podcasts-find", "podcasts-queue")
    override val note get() = Desk.fresh.size.takeIf { it > 0 }?.let { if (it > 99) "99" else "$it" } ?: ""

    // a note is written wherever you are when you mark something
    override val over get() = Writing.of != null
    override val covers get() = false
    @Composable override fun Over() = NoteSheet()

    override suspend fun start() {
        Notices.channel("podcasts", "New episodes")
        Keeper.start()
        Desk.lay()
        Desk.layMarks()
        runCatching { Desk.look(false) }.onFailure { android.util.Log.w("tubcal", "podcasts", it) }
        Lib.ask("tidy")
    }

    override suspend fun check() {
        if (Set.every == 0) return
        val tell = Set.tell.texts()
        for (e in Desk.look(false).filter { e -> Desk.shows.find { it.id == e.show_id }?.feed in tell }.take(6))
            Notices.show("podcast:${e.id}", Notices.make("podcasts", e.show, e.title, "episode:${e.id}").build())
    }

    @Composable
    override fun Page(entry: Entry) = when (entry.page) {
        "podcast" -> ShowPage(entry)
        "episode" -> EpisodePage(entry)
        "podcasts-find" -> FindPage(entry)
        "podcasts-queue" -> QueuePage(entry)
        else -> Room(entry)
    }

    @Composable override fun Settings() = PodcastSettings()

    override fun today(): Waiting? = Desk.fresh.take(4).takeIf { it.isNotEmpty() }?.let { new -> Waiting(1) { Slip(new, Desk.fresh.size) } }

    override fun resumes(): List<Resume> = Desk.started.filter { it.begun && !it.heard }.take(6).map { e ->
        Resume(id, e.show, e.title, Fmt.left(e.duration - e.position), e.image, e.part, e.played, tall = false, verb = "Play") { Desk.play(e.id) }
    }

    override suspend fun find(words: String): List<Found> {
        val w = words.lowercase()
        val mine = Desk.shows.filter { w in it.title.lowercase() || w in it.author.lowercase() }.map { Found(it.title, "A show you follow", it.image, sure = 1.4f) { Nav.open("podcast:${it.id}") } }
        val eps = (Desk.fresh + Desk.started + Desk.queue + Desk.kept).distinctBy { it.id }.filter { w in it.title.lowercase() }.take(4).map { Found(it.title, it.show, it.image, sure = 1.2f) { Nav.open("episode:${it.id}") } }
        val rest = Lib.ask("search", "words" to words, "country" to Set.country().lowercase()).to<List<Hit>>().filter { h -> Desk.shows.none { it.feed == h.feed } }.take(4)
        return mine + eps + rest.map { h -> Found(h.title, h.author, h.image) { h.open() } }
    }

    override fun openSaved(item: JsonObject): Boolean {
        val x = item.obj("extra")
        if (x.s("kind") != "podcast" || x.s("feed").isEmpty()) return false
        Core.scope.launch { goTo(x.s("feed"), x.s("guid")) }
        return true
    }

    /** An episode by what's the same everywhere: its feed and its own id. */
    internal suspend fun goTo(feed: String, guid: String) {
        if (guid.isEmpty()) return Nav.open("podcast:${Lib.ask("open", "url" to feed).text()}")
        val r = Lib.ask("by_guid", "feed" to feed, "guid" to guid)
        r.i("id")?.let { Nav.open("episode:$it") } ?: run {
            Say.it("This episode is no longer in the show's feed.")
            Nav.open("podcast:${r.i("show")}")
        }
    }

    override fun shows(page: String, words: String): Boolean {
        when (page) {
            "Podcasts" -> Nav.tab(id, "Listen")
            "Podcast shows" -> Nav.tab(id, "Shows")
            "Marked moments" -> Nav.tab(id, "Moments")
            "Kept episodes" -> Nav.tab(id, "Downloads")
            "Find podcasts" -> Nav.open(if (words.isBlank()) "podcasts-find" else "podcasts-find:$words")
            else -> return false
        }
        return true
    }

    /** An episode, or of a show its newest one or the one with that number. */
    override suspend fun play(item: JsonObject, episode: Int?): String? {
        val x = item.obj("extra")
        if (x.s("kind") != "podcast" || x.s("feed").isEmpty()) return null
        val id = if (x.s("guid").isNotEmpty()) Lib.ask("by_guid", "feed" to x.s("feed"), "guid" to x.s("guid")).i("id") ?: throw tubcal.core.Trouble("The show doesn't list this episode any more.")
        else {
            val show = Lib.ask("open", "url" to x.s("feed")).text().toLong()
            val all = Lib.ask("of_show", "id" to show, "from" to 0, "count" to if ((episode ?: 0) > 0) 5000 else 1).list("items").to<List<Episode>>()
            (if ((episode ?: 0) > 0) all.find { it.number == episode } ?: throw tubcal.core.Trouble("The show has no episode numbered $episode.") else all.firstOrNull() ?: throw tubcal.core.Trouble("The show has no episodes yet.")).id
        }
        val e = Lib.ask("episode", "id" to id).to<Episode>()
        val t = Track(e, Lib.ask("show", "id" to e.show_id).to())
        val there = Engine.begin(t)
        main { Track.follow() }
        return "The episode \"${e.title}\" of ${e.show}, published ${Fmt.date(e.at)}, " + if (there) "is playing." else "is still loading, and plays by itself once it's there."
    }

    override suspend fun forget() = Keeper.forget()

    override val shares: List<Shared> = listOf("shows", "places", "queue", "marks").map { Half("podcasts.$it") }

    private class Half(override val kind: String) : Shared {
        override suspend fun all() = Lib.ask("shares", "kind" to kind).asObj.mapValues { it.value.asObj }
        override suspend fun take(changes: Map<String, JsonObject?>) {
            Lib.ask("take", "kind" to kind, "changes" to changes)
            Desk.lay()
            if (kind == "podcasts.marks") Desk.layMarks()
        }
    }
}

/** A show in Apple's directory. */
@Serializable
data class Hit(val feed: String, val title: String = "", val author: String = "", val image: String = "", val genre: String = "", val episodes: Int = 0, val latest: Long = 0, val explicit: Boolean = false) {
    fun open() = Core.scope.launch { Nav.open("podcast:${Lib.ask("open", "url" to feed).text()}") }.let {}
}

@Serializable
data class EpisodeHit(val feed: String, val guid: String = "", val title: String = "", val show: String = "", val image: String = "", val about: String = "", val at: Long = 0, val duration: Double = 0.0)

/** An episode, as the player has it. */
class Track(val e: Episode, show: Show) : tubcal.player.Play() {
    var show by mutableStateOf(show)
    override val id = "podcast:${e.id}"
    override val module = "podcasts"
    override val title get() = e.title
    override val by get() = e.show
    override val picture get() = e.image.ifEmpty { null }
    override val item get() = of("id" to id)
    override val sound get() = true
    override val kept get() = false
    override val speed get() = show.speed ?: Set.speed
    override val quiet get() = show.trim ?: Set.trim
    override val even get() = show.even ?: Set.even
    override val short get() = show.skip_end
    override val back get() = Set.back
    override val ahead get() = Set.ahead

    /** The show's next one, once it's known. */
    private var following: Track? = null

    /** What's said, line by line; null while it isn't here. */
    var lines by mutableStateOf<List<Said>?>(null)
    var noLines by mutableStateOf("")

    override suspend fun from(): Double {
        val x = Lib.ask("episode", "id" to e.id).to<Episode>()
        if (x.heard || !x.begun || x.duration > 0 && x.position > x.duration - 5) return show.skip_start
        // a little before where you stopped, more so when that was long ago
        val gone = Fmt.now() - x.played
        return (x.position - if (gone < 3600) 3 else if (gone < 86_400) 8 else 15).coerceAtLeast(0.0)
    }

    override suspend fun stream(): tubcal.player.Stream {
        val at = Lib.ask("audio", "id" to e.id).text()
        val chapters = runCatching { Lib.ask("chapters", "id" to e.id).asList.map { Chapter(it.s("at").toDoubleOrNull() ?: 0.0, it.s("title")) } }.getOrDefault(emptyList())
        if (Set.after == "show") Core.scope.launch {
            Lib.ask("after", "id" to e.id).text().toLongOrNull()?.let { n -> following = Track(Lib.ask("episode", "id" to n).to(), show) }
        }
        return tubcal.player.Stream(if (at.startsWith("/")) android.net.Uri.fromFile(java.io.File(at)).toString() else at, marks = chapters)
    }

    override val goesOn get() = Set.after != "stop"
    override fun next(): Track? = up?.takeIf { it.e.id != e.id } ?: following

    override fun at(position: Double, duration: Double) {
        if (Prefs.private || Engine.over) return
        Core.scope.launch {
            Lib.ask("progress", "id" to e.id, "position" to position, "duration" to if (duration > 0) duration else e.duration)
            if (Engine.paused) Desk.lay()
        }
    }

    override fun ended() {
        if (Prefs.private) return
        Desk.act("finished", "id" to e.id) { Keeper.heard(e.id) }
    }

    suspend fun read() {
        if (lines != null) return
        noLines = ""
        try {
            lines = Lib.ask("lines", "id" to e.id).to()
        } catch (x: Exception) {
            if (x is kotlinx.coroutines.CancellationException) throw x
            noLines = x.message ?: "The transcript couldn't be loaded."
        }
    }

    /** What's being said at `t`, when the transcript is here and has times. */
    fun saidAt(t: Double): Int = lines?.takeIf { it.isNotEmpty() && it[0].at >= 0 }?.let { l -> l.indexOfLast { it.at <= t + 0.35 } } ?: -1

    @Composable override fun Below() = Listening(this)

    companion object {
        val now get() = Engine.now as? Track

        /** The first in the queue, ready to follow. */
        private var up by mutableStateOf<Track?>(null)

        fun play(t: Track, at: Double? = null, show: Boolean = true) {
            Engine.play(t, at, show)
            follow()
            if (Desk.queue.any { it.id == t.e.id }) Desk.act("queue", "ids" to (Desk.queue.map { it.id } - t.e.id))
        }

        /** The queue changed. */
        fun follow() {
            val first = Desk.queue.firstOrNull { it.id != now?.e?.id }
            if (up?.e?.id == first?.id) return
            up = null
            if (first != null) Core.scope.launch { up = Track(first, Lib.ask("show", "id" to first.show_id).to()) }
        }

        /** Mark this moment: a few seconds back, so what you just heard is in it. */
        fun mark() {
            val t = now ?: return
            val at = (Engine.position - 5).coerceAtLeast(0.0)
            Core.scope.launch {
                val said = t.saidAt(at + 0.15)
                val id = Lib.ask("mark", "id" to t.e.id, "at" to at, "said" to (t.lines?.getOrNull(said)?.text ?: "")).text().toLongOrNull()
                Desk.layMarks()
                val m = Desk.marks?.find { it.id == id }
                Say.offer("Marked at ${Fmt.clockOf(at)}", "Add a note") { if (m != null) Writing.of = m }
                if (said < 0 && t.e.transcript) {
                    // its words come after, once the transcript is here
                    t.read()
                    val line = t.saidAt(at + 0.15)
                    if (line >= 0 && m != null) {
                        Lib.ask("mark_said", "id" to m.id, "said" to t.lines!![line].text)
                        Desk.layMarks()
                    }
                }
            }
        }
    }
}

/** The note being written, over whatever page you're on. */
object Writing {
    var of by mutableStateOf<Moment?>(null)
}
