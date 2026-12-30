// The Anime room: what's airing, your AniList, and episodes that play here. What
// AniList says comes through the part Read uses too (parts/anilist); the episodes and
// the reading of what people write are the desktop's own (native/anime).
package tubcal.anime

import android.net.Uri
import androidx.annotation.Keep
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.structuralEqualityPolicy
import androidx.compose.ui.graphics.Color
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.async
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import java.time.LocalDate
import tubcal.anilist.AniList
import tubcal.core.*
import tubcal.player.Engine
import tubcal.player.Mark
import tubcal.player.Play
import tubcal.player.Skip
import tubcal.player.Stream
import tubcal.player.Words
import tubcal.ui.Window

@Keep
object Lib : Rust("anime") {
    external override fun open(context: android.content.Context, state: String, cache: String): String
    external override fun call(what: String, body: String): String
}

object Set {
    private val c = Choices("anime")

    /** "sub" or "dub", for shows that weren't told otherwise. */
    var audio by c("audio", "sub")
    var audios by c("audios", JsonObject(emptyMap()))

    /** Past four fifths of an episode, AniList's count goes up. */
    var sync by c("sync", true)

    /** Titles and pictures of episodes you haven't reached stay covered. */
    var veil by c("veil", true)
    var notices by c("notices", false)
    var told by c("told", 0L)
    var weekMine by c("week_mine", false)
    var shelf by c("shelf", "CURRENT")
    var sort by c("sort", "recent")
    var rows by c("rows", false)

    fun audioOf(id: Long) = audios.s("$id").ifEmpty { audio }
    fun audioOf(id: Long, voice: String) {
        audios = audios.with("$id" to voice)
    }
}

// ── a title ─────────────────────────────────────────────────────────────────

/** A title, as fully as AniList has told it so far. */
@Stable
class Media(val raw: JsonObject) {
    val id = raw.i("id") ?: 0
    val title = raw.s("title")
    val cover = raw.s("cover").ifEmpty { raw.s("cover_xl") }
    val large = raw.s("cover_xl").ifEmpty { cover }
    val banner = raw.s("banner")
    val tint = colour(raw.s("color"))
    val score = raw.int("score")
    val year = raw.i("year") ?: raw.i("start_year")
    val season = raw.s("season")
    val format = raw.s("format")
    val status = raw.s("status")
    val episodes = raw.int("episodes")
    val minutes = raw.int("duration")
    val nextEpisode = raw.int("next_episode")
    val nextAt = raw.i("next_airing_at") ?: 0
    val genres by lazy { raw.list("genres").texts() }
    val studio by lazy { raw.list("studios").texts().firstOrNull() ?: "" }
    val anime get() = raw.s("type") != "MANGA"

    /** AniList's whole record, not just a card. */
    val whole get() = raw.has("characters")

    val whenOut get() = if (season.isNotEmpty() && year != null) "${Terms.season(season)} $year" else year?.toString() ?: ""

    /** "TV · 12 episodes · 24 min". */
    val facts
        get() = listOf(
            Terms.format(format), if (episodes > 1) "$episodes episodes" else "",
            if (minutes > 0) Fmt.span(minutes * 60.0) else "",
        ).filter { it.isNotEmpty() }

    /** A JsonObject compares all it holds, even with itself, so it's asked last. */
    private val hash by lazy { raw.hashCode() }
    override fun equals(other: Any?) = this === other || other is Media && (other.raw === raw || other.id == id && other.hash == hash && other.raw == raw)
    override fun hashCode() = id.hashCode()
}

internal fun colour(hex: String): Color? = runCatching { Color(android.graphics.Color.parseColor(hex)) }.getOrNull()

/** AniList's own words, in ours. */
object Terms {
    val shelves = listOf("CURRENT" to "Watching", "PLANNING" to "Planning", "COMPLETED" to "Completed", "REPEATING" to "Rewatching", "PAUSED" to "Paused", "DROPPED" to "Dropped")
    fun shelf(s: String) = shelves.firstOrNull { it.first == s }?.second ?: ""
    fun season(s: String) = when (s) {
        "WINTER" -> "Winter"
        "SPRING" -> "Spring"
        "SUMMER" -> "Summer"
        "FALL" -> "Autumn"
        else -> ""
    }

    fun format(f: String) = when (f) {
        "TV_SHORT" -> "TV short"
        "MOVIE" -> "Film"
        "SPECIAL" -> "Special"
        "ONA" -> "Online"
        "MUSIC" -> "Music video"
        else -> f
    }

    fun status(s: String) = when (s) {
        "FINISHED" -> "Finished"
        "RELEASING" -> "Airing"
        "NOT_YET_RELEASED" -> "Not yet aired"
        "CANCELLED" -> "Cancelled"
        "HIATUS" -> "On hiatus"
        else -> ""
    }

    fun relation(r: String) = when (r) {
        "SEQUEL" -> "Sequel"
        "PREQUEL" -> "Prequel"
        "SIDE_STORY" -> "Side story"
        "PARENT" -> "Main story"
        "SPIN_OFF" -> "Spin-off"
        "ALTERNATIVE" -> "Alternative version"
        "SUMMARY" -> "Recap"
        "COMPILATION" -> "Compilation"
        "CHARACTER" -> "Same characters"
        else -> "Related"
    }

    /** "SOME_THING" as "Some thing". */
    fun plain(s: String) = s.replace('_', ' ').lowercase().replaceFirstChar { it.uppercase() }

    /** "2027-01-10" as "10 January", with its year when it isn't this one or the next. */
    fun date(d: String): String = runCatching { LocalDate.parse(d) }.getOrNull()?.let { if (it.year in LocalDate.now().year..LocalDate.now().year + 1) Fmt.dayMonth(it) else "${Fmt.dayMonth(it)} ${it.year}" } ?: d

    /** When something airs: "today 16:28", "Thu 16:28", "3 Jan". */
    fun airs(t: Long): String {
        val days = java.time.temporal.ChronoUnit.DAYS.between(LocalDate.now(), Fmt.day(t))
        return when (days) {
            0L -> "today ${Fmt.clock(t)}"
            1L -> "tomorrow ${Fmt.clock(t)}"
            in 2..6 -> "${Fmt.weekday(Fmt.day(t)).take(3)} ${Fmt.clock(t)}"
            else -> Fmt.date(t)
        }
    }

    val seasons = listOf("WINTER", "SPRING", "SUMMER", "FALL")

    /** The season now, by the quarters of the year, as the shelves have it. */
    fun now(): Pair<String, Int> = LocalDate.now().let { seasons[(it.monthValue - 1) / 3] to it.year }
    fun step(s: Pair<String, Int>, by: Int): Pair<String, Int> = (seasons.indexOf(s.first) + s.second * 4 + by).let { seasons[it.mod(4)] to it.floorDiv(4) }

    fun score(format: String, v: Double): String = when {
        v <= 0 -> ""
        format == "POINT_10_DECIMAL" -> "%.1f".format(java.util.Locale.UK, v)
        format == "POINT_5" -> "${v.toInt()} of 5"
        format == "POINT_3" -> listOf("Not for me", "Fine", "Loved it")[(v.toInt() - 1).coerceIn(0, 2)]
        else -> "${Math.round(v)}"
    }
}

/** A title on your list. */
@Stable
class Kept(val raw: JsonObject, val media: Media) {
    val entry = raw.i("entry_id") ?: 0
    val status = raw.s("status")
    val progress = raw.int("progress")
    val score = raw.f("score") ?: 0.0
    val updated = raw.i("updated_at") ?: 0
    val created = raw.i("created_at") ?: 0
    private val hash by lazy { raw.hashCode() }
    override fun equals(other: Any?) = this === other || other is Kept && other.media == media && (other.raw === raw || other.hash == hash && other.raw == raw)
    override fun hashCode() = media.hashCode()
}

/** Where you are with a title (the desktop's `shape::watch`). */
class Where(
    val status: String, val watched: Int, /** 0 when nobody knows yet. */ val total: Int, val aired: Int, /** The first one you haven't seen; 0 when it isn't out. */ val next: Int,
    /** How far into it you are, 0 to 1, and in seconds. */ val part: Float, val at: Double, val long: Double, val airsAt: Long, val airs: Int, val each: Int,
    /** Finished here though not all before them were, for someone without a list. */ val odd: kotlin.collections.Set<Int> = emptySet(),
) {
    val left get() = (aired - seen).coerceAtLeast(0)
    val seen get() = watched + odd.size
    fun saw(n: Int) = n <= watched || n in odd
    val bump get() = status in setOf("CURRENT", "REPEATING", "PAUSED", "DROPPED") && (total == 0 || watched < total)
}

class Ep(val n: Int, val key: String, val title: String, val still: String)

// ── the room's desk ─────────────────────────────────────────────────────────

object Desk {
    /** Your list, by title. */
    val mine = Ledger<Long, Kept>()
    var listed by mutableStateOf(false)
        private set
    var busy by mutableStateOf(false)
        private set
    var trouble by mutableStateOf("")
        private set
    private var at = 0L
    private val drawer = Drawer("anime", "list")

    /** Every title met so far, as fully as it's known. */
    private val met = Ledger<Long, Media>()

    fun media(id: Long): Media? = met[id] ?: mine[id]?.media

    /** A card doesn't take the place of a whole record. */
    fun meet(l: Collection<Media>) = met.putAll(l.filter { it.id > 0 && it.anime && (it.whole || met[it.id]?.whole != true) }.associateBy { it.id })
    fun meet(m: Media) = m.also { meet(listOf(it)) }
    fun meet(raw: JsonElement): Media = meet(Media(raw.asObj))
    fun meetAll(l: JsonArray): List<Media> = l.objs().map(::Media).filter { it.id > 0 }.also(::meet)

    // ── where you are ───────────────────────────────────────────────────────

    /** The last one of these you saw here, for someone without a list. */
    private fun seenHere(id: Long): Int = (1..5000).takeWhile { Places["anime:$id:$it"]?.done == true }.lastOrNull() ?: 0

    fun where(m: Media): Where {
        val k = mine[m.id]
        val status = k?.status ?: ""
        val watched = k?.progress ?: seenHere(m.id)
        val total = m.episodes
        val aired = when {
            m.nextEpisode > 0 -> m.nextEpisode - 1
            m.status == "NOT_YET_RELEASED" -> 0
            total > 0 -> total
            else -> maxOf(watched, found[m.id]?.lastOrNull { it.key.isNotEmpty() }?.n ?: 0)
        }
        val odd = if (k != null) emptySet() else (watched + 2..aired).filterTo(HashSet()) { Places["anime:${m.id}:$it"]?.done == true }
        val n = if (status == "PLANNING") 1 else watched + 1
        val can = status != "COMPLETED" && n <= aired
        val p = if (can) Places["anime:${m.id}:$n"]?.takeIf { it.part > 0.02f && !it.done } else null
        return Where(status, watched, total, aired, if (can) n else 0, p?.part ?: 0f, p?.position ?: 0.0, p?.duration ?: 0.0, if (m.nextAt > Fmt.now()) m.nextAt else 0, m.nextEpisode, if (m.minutes > 0) m.minutes else 24, odd)
    }

    private val shelves by derivedStateOf(structuralEqualityPolicy()) { mine.values.groupBy { it.status } }
    fun shelf(status: String) = shelves[status].orEmpty()

    // The bar, the tabs, Today and the room itself ask for these at every look: they're worked out when something of theirs changes.
    private val goOn by derivedStateOf(structuralEqualityPolicy()) { Core.minute; toGoOnWith() }
    private val soon by derivedStateOf(structuralEqualityPolicy()) { Core.minute; toCome() }

    /** What you're in the middle of and could go on with now; the longest untouched ones apart. */
    fun ready(): Pair<List<Media>, List<Media>> = goOn

    /** Yours that air in the next week, the soonest first. */
    fun coming(): List<Media> = soon

    private fun toGoOnWith(): Pair<List<Media>, List<Media>> {
        val old = Fmt.now() - 60 * 86400
        val all = (shelf("CURRENT") + shelf("REPEATING")).map { it to (media(it.media.id) ?: it.media) }.filter { where(it.second).next > 0 }
            .sortedByDescending { (k, m) -> maxOf(k.updated, Places["anime:${m.id}:${where(m).next}"]?.at ?: 0, if (m.status == "RELEASING" && m.nextAt > 0) m.nextAt - 7 * 86400 else 0) }
        val (dusty, fresh) = all.partition { (k, m) -> m.status != "RELEASING" && k.updated < old && (Places["anime:${m.id}:${where(m).next}"]?.at ?: 0) < old }
        return fresh.map { it.second } to dusty.map { it.second }
    }

    private fun toCome(): List<Media> = (shelf("CURRENT") + shelf("REPEATING") + shelf("PLANNING")).map { media(it.media.id) ?: it.media }
        .filter { it.nextAt > Fmt.now() && it.nextAt < Fmt.now() + 7 * 86400 }.sortedBy { it.nextAt }

    // ── your list ───────────────────────────────────────────────────────────

    /** AniList's lists as titles by their number. Some hundred of them: not on the main thread. */
    private suspend fun sorted(v: JsonElement): Map<Long, Kept> = withContext(Dispatchers.Default) {
        val now = LinkedHashMap<Long, Kept>()
        for (l in v.list("lists").objs()) if (!l.b("custom")) for (e in l.list("entries").objs()) {
            val m = Media(e.obj("media"))
            // one that's as it was stays the same object, so that nobody looks at it again
            if (m.id > 0 && m.id !in now) now[m.id] = Kept(e, m).let { new -> mine[m.id]?.takeIf { it == new } ?: new }
        }
        now
    }

    private fun lay(now: Map<Long, Kept>) {
        mine.replace(now)
        meet(now.values.map { it.media })
        listed = true
    }

    /** What was there last time, at once. */
    suspend fun open() {
        val kept = (drawer.read() as? JsonObject)?.let { sorted(it) } ?: return
        main { if (AniList.connected && !listed) lay(kept) }
    }

    suspend fun lists(again: Boolean = false) {
        if (!AniList.connected) {
            main {
                mine.clear()
                listed = false
                trouble = ""
            }
            return
        }
        if (busy || !again && Fmt.now() - at < 600) return
        main { busy = true }
        try {
            if (again) AniList.forget()
            val v = AniList.get("/anime/lists")
            at = Fmt.now()
            val now = sorted(v)
            main {
                lay(now)
                trouble = ""
            }
            drawer.write(v)
        } catch (e: Exception) {
            main { trouble = e.words() }
        } finally {
            main { busy = false }
        }
    }

    private val fields = listOf("status", "progress", "score", "repeat", "notes", "private", "hidden", "started_at", "completed_at", "custom_lists")

    /** Changes your list here at once, then on AniList; it goes back if AniList won't have it. */
    fun change(m: Media, words: String, vararg to: Pair<String, Any?>, undo: Boolean = true, then: () -> Unit = {}): Job = Core.scope.launch {
        val was = mine[m.id]
        val now = (was?.raw ?: of("status" to "CURRENT", "progress" to 0, "created_at" to Fmt.now())).with(*to, "updated_at" to Fmt.now())
        mine[m.id] = Kept(now, was?.media ?: m)
        try {
            val r = AniList.post("/anime/list", "media_id" to m.id, *to).asObj
            mine[m.id] = Kept(now.with(*r.entries.filter { it.value !is JsonNull }.map { it.key to it.value }.toTypedArray()), was?.media ?: m)
            then()
            if (words.isNotEmpty()) {
                if (undo) Say.offer(words, "Undo") {
                    if (was == null) remove(m, false)
                    else change(m, "", *to.map { it.first to (if (it.first in fields) was.raw[it.first] ?: empty(it.first) else null) }.toTypedArray(), undo = false)
                } else Say.it(words)
            }
        } catch (e: Exception) {
            if (was == null) mine.remove(m.id) else mine[m.id] = was
            Say.failed(e)
        }
    }

    private fun empty(field: String): Any = when (field) {
        "notes", "started_at", "completed_at" -> ""
        "private", "hidden" -> false
        "custom_lists" -> emptyList<String>()
        else -> 0
    }

    fun status(m: Media, s: String) {
        val was = mine[m.id]
        val more = when {
            s == "COMPLETED" && m.episodes > 0 -> arrayOf<Pair<String, Any?>>("status" to s, "progress" to m.episodes)
            s == "REPEATING" && was?.status == "COMPLETED" -> arrayOf("status" to s, "progress" to 0)
            else -> arrayOf("status" to s)
        }
        change(m, "${m.title}: " + when (s) {
            "PLANNING" -> "planned"
            "CURRENT" -> "watching"
            "COMPLETED" -> "finished"
            "PAUSED" -> "paused"
            "DROPPED" -> "dropped"
            else -> "rewatching"
        }, *more)
    }

    fun bump(m: Media, by: Int) {
        val k = mine[m.id] ?: return if (by > 0) change(m, "Watched episode 1 of ${m.title}", "status" to "CURRENT", "progress" to 1).let {} else Unit
        val n = (k.progress + by).coerceAtLeast(0)
        if (m.episodes in 1..<n) return
        val words = if (by > 0) "Watched episode $n of ${m.title}" else "Back to episode ${n + 1}"
        if (k.status == "PLANNING" && n > 0) change(m, words, "progress" to n, "status" to "CURRENT") else change(m, words, "progress" to n)
    }

    fun remove(m: Media, tell: Boolean = true) = Core.scope.launch {
        val was = mine[m.id] ?: return@launch
        mine.remove(m.id)
        try {
            AniList.delete("/anime/list/${was.entry}")
            if (tell) Say.offer("${m.title} removed from your list", "Undo") { change(m, "", *fields.map { it to (was.raw[it] ?: empty(it)) }.toTypedArray(), undo = false) }
        } catch (e: Exception) {
            mine[m.id] = was
            Say.failed(e)
        }
    }

    // ── a title's page ──────────────────────────────────────────────────────

    /** AniList's whole record. */
    suspend fun whole(id: Long, again: Boolean = false): Media {
        if (!again) met[id]?.takeIf { it.whole }?.let { return it }
        if (again) AniList.forget()
        val m = Media(AniList.get("/anime/media/$id").asObj)
        main { meet(m) }
        return m
    }

    // ── episodes ────────────────────────────────────────────────────────────

    /** Those a source has, once it was asked. */
    val found = Ledger<Long, List<Ep>>()
    val finding = Ledger<Long, Job>()
    val lost = Ledger<Long, String>()

    private fun eps(v: JsonElement) = v.asList.objs().map { Ep(it.int("number"), it.s("key"), it.s("title"), it.s("still")) }

    /** What AniList knows of them, until a source has answered. */
    suspend fun listing(m: Media): List<Ep> = eps(Lib.ask("listing", "media" to m.raw))

    suspend fun episodes(m: Media, again: Boolean = false): List<Ep> {
        if (!again) found[m.id]?.let { return it }
        val going = finding[m.id] ?: Core.scope.launch {
            try {
                if (again) Lib.ask("forget")
                val whole = media(m.id)?.takeIf { it.whole } ?: runCatching { whole(m.id) }.getOrDefault(m)
                val l = eps(Lib.ask("episodes", "media" to whole.raw, "audio" to Set.audioOf(m.id)))
                found[m.id] = l
                lost.remove(m.id)
            } catch (e: Exception) {
                lost[m.id] = e.words()
            } finally {
                finding.remove(m.id)
            }
        }.also { if (it.isActive) finding[m.id] = it }
        going.join()
        return found[m.id] ?: throw Trouble(lost[m.id] ?: "No source has its episodes yet.")
    }

    fun play(m: Media, n: Int, from: Double? = null) = Engine.play(Episode(m, n), from)

    /** The first one you haven't seen. */
    fun next(m: Media) {
        val n = where(m).next
        if (n > 0) play(m, n) else Nav.open("title:${m.id}")
    }

    /** Far enough into one: it counts, here and on AniList. */
    fun counted(m: Media, n: Int, position: Double, duration: Double) {
        if (Prefs.private || !Set.sync) return
        val k = mine[m.id]
        Core.scope.launch {
            if (!AniList.connected) return@launch
            AniList.watched("anime:${m.id}:$n", position, duration)
            if (k == null) {
                // AniList puts it on Watching
                mine[m.id] = Kept(of("status" to "CURRENT", "progress" to n, "updated_at" to Fmt.now(), "created_at" to Fmt.now()), m)
                at = 0
            } else if (n > k.progress) {
                val end = m.episodes in 1..n
                mine[m.id] = Kept(k.raw.with("progress" to n, "status" to if (end) "COMPLETED" else "CURRENT", "updated_at" to Fmt.now()), k.media)
                if (end) Say.offer("That was the last episode of ${m.title}", "Rate it") {
                    tubcal.player.Stage.down()
                    Nav.open("title-mark:${m.id}")
                }
            }
        }
    }
}

// ── an episode, in the player ───────────────────────────────────────────────

class Episode(first: Media, val n: Int, audio: String? = null) : Play() {
    val media get() = Desk.media(show) ?: start
    private val start = first
    private val show = first.id
    override val id = "anime:$show:$n"
    override val module = "anime"
    private val ep get() = Desk.found[show]?.firstOrNull { it.n == n }
    override val title get() = ep?.title?.ifEmpty { null }?.let { "Episode $n · $it" } ?: if (media.format == "MOVIE") media.title else "Episode $n"
    override val by get() = if (media.format == "MOVIE") media.whenOut else media.title
    override val picture get() = ep?.still?.ifEmpty { null } ?: media.banner.ifEmpty { media.large }
    override val voice = audio ?: Set.audioOf(show)
    override var voices by mutableStateOf<List<Pair<String, String>>>(emptyList())
        private set
    private var said = false

    override val item get() = of(
        "id" to id, "platform" to "anime", "title" to "${media.title} — Episode $n", "thumbnail" to (ep?.still?.ifEmpty { null } ?: media.large), "url" to "https://anilist.co/anime/$show", "source" to media.title,
        "published_at" to 0,
        "extra" to of(
            "anilist_id" to show, "episode" to n, "episode_title" to (ep?.title ?: ""), "show" to media.title, "cover" to media.large, "banner" to media.banner, "color" to media.raw.s("color"), "duration" to media.minutes,
        ),
    )

    override suspend fun stream(): Stream {
        val e = Desk.episodes(media).firstOrNull { it.n == n && it.key.isNotEmpty() } ?: throw Trouble("No source has episode $n of ${media.title} yet.")
        val key = Lib.ask("key", "key" to e.key, "audio" to voice).text()
        val s = Lib.ask("stream", "media" to media.raw, "key" to key)
        fun span(k: String) = s.obj("skip").obj(k).let { (it.f("start") ?: 0.0) to (it.f("end") ?: 0.0) }.takeIf { it.second > it.first + 5 }
        val intro = span("intro")
        val outro = span("outro")
        val keys = s.obj("audio_keys")
        main { voices = listOf("sub" to "Subtitled", "dub" to "Dubbed").filter { (k, _) -> keys.s(k).isNotEmpty() || k in s.list("audio_options").texts() }.takeIf { it.size > 1 } ?: emptyList() }
        return Stream(
            s.list("streams").objs().firstOrNull()?.s("url") ?: throw Trouble("The source has no video for this episode."),
            mime = "application/x-mpegURL",
            words = s.list("subtitles").objs().sortedByDescending { it.b("default") }.map { Words(it.s("src"), it.s("label"), it.s("lang"), "text/vtt") },
            marks = buildList {
                if (intro != null) {
                    if (intro.first > 1) add(Mark(0.0, "Before the opening"))
                    add(Mark(intro.first, "Opening"))
                    add(Mark(intro.second, "Episode"))
                }
                if (outro != null) {
                    if (intro == null) add(Mark(0.0, "Episode"))
                    add(Mark(outro.first, "Ending"))
                    add(Mark(outro.second, "After the ending"))
                }
            },
            skips = listOfNotNull(intro?.let { Skip(it.first, it.second, "Skip opening") }, outro?.let { Skip(it.first, it.second, "Skip ending") }),
        )
    }

    private fun other(k: Int): Episode? = Desk.found[show]?.firstOrNull { it.n == k && it.key.isNotEmpty() }?.let { Episode(media, k, voice) }
    override fun next() = other(n + 1)
    override fun before() = other(n - 1)
    override val goesOn get() = true

    override fun with(voice: String): Play {
        Set.audioOf(show, voice)
        return Episode(media, n, voice)
    }

    override fun at(position: Double, duration: Double) {
        if (said || duration <= 0 || position / duration < 0.8) return
        said = true
        Desk.counted(media, n, position, duration)
    }

    @Composable override fun Below() = Beside(this)
}

// ── the module ──────────────────────────────────────────────────────────────

object Anime : Module {
    override val id = "anime"
    override val pages = setOf(
        "anime", "title", "title-mark", "title-cast", "character", "person", "studio", "user", "anime-find", "anime-browse", "anime-thread", "anime-activity", "anime-write", "anime-people", "anime-inbox", "anime-me",
    )

    override suspend fun start() {
        AniList.look()
        Desk.open()
        Desk.lists()
        Core.scope.launch {
            var was = AniList.turn
            androidx.compose.runtime.snapshotFlow { AniList.turn }.collect {
                if (it != was) {
                    was = it
                    Desk.lists(true)
                    Shelves.again()
                }
            }
        }
    }

    /** What has aired since the last look, of what you're watching. */
    override suspend fun check() {
        if (!Set.notices) return
        AniList.look()
        if (!AniList.connected) return
        Desk.open()
        val since = Set.told.takeIf { it > 0 } ?: Fmt.now()
        val now = Fmt.now()
        val out = main { Desk.shelf("CURRENT").map { it.media }.filter { it.nextAt in (since + 1)..now } }
        Set.told = now
        if (out.isEmpty()) {
            // a new look at the list only twice a day: it's a big page
            if (now / 43200 != since / 43200) Desk.lists(true)
            return
        }
        Notices.channel("anime", "Episodes")
        out.forEach { m -> Notices.show("anime:${m.id}", Notices.make("anime", m.title, "Episode ${m.nextEpisode} is out", "title:${m.id}").build()) }
        Desk.lists(true)
    }

    @Composable
    override fun Page(entry: Entry) = when (entry.page) {
        "title" -> TitlePage(entry)
        "title-mark" -> MarkPage(entry)
        "title-cast" -> CastPage(entry)
        "character" -> CharacterPage(entry)
        "person" -> PersonPage(entry)
        "studio" -> StudioPage(entry)
        "user" -> UserPage(entry)
        "anime-find" -> FindPage(entry)
        "anime-browse" -> BrowsePage(entry)
        "anime-thread" -> ThreadPage(entry)
        "anime-activity" -> ActivityPage(entry)
        "anime-write" -> WritePage(entry)
        "anime-people" -> PeoplePage(entry)
        "anime-inbox" -> InboxPage(entry)
        "anime-me" -> MePage(entry)
        else -> Room(entry)
    }

    @Composable override fun Settings() = AnimeSettings()

    override fun today(): Waiting? {
        val (ready, _) = Desk.ready()
        val coming = Desk.coming().filter { Fmt.day(it.nextAt) == LocalDate.now() }
        return when {
            ready.isNotEmpty() || coming.isNotEmpty() -> Waiting(1) { TodaySlip(ready, coming) }
            Shelves.season.value.isNotEmpty() -> Waiting(2) { SeasonSlip(Shelves.season.value) }
            else -> null
        }
    }

    override fun resumes(): List<Resume> = Places.of("anime").filter { !it.done && it.part > 0.02f }.distinctBy { it.item.obj("extra").s("anilist_id") }.take(6).map { p ->
        val x = p.item.obj("extra")
        Resume(id, "Episode ${x.s("episode")}", x.s("show").ifEmpty { p.item.s("title") }, Fmt.left(p.duration - p.position), x.s("cover").ifEmpty { p.item.s("thumbnail") }, p.part, p.at, tall = true) { again(p.item) }
    }

    private fun again(item: JsonObject): Boolean {
        val x = item.obj("extra")
        val show = x.i("anilist_id") ?: return false
        val n = x.int("episode")
        val m = Desk.media(show) ?: Media(of("id" to show, "title" to x.s("show"), "cover" to x.s("cover"), "cover_xl" to x.s("cover"), "banner" to x.s("banner"), "color" to x.s("color"), "duration" to x.i("duration")))
        if (n > 0) Desk.play(m, n) else Nav.open("title:$show")
        return true
    }

    override suspend fun find(words: String): List<Found> {
        val v = AniList.get("/anime/find", "q" to words)
        fun facts(m: Media) = listOf(Terms.format(m.format), m.whenOut).filter { it.isNotEmpty() }.joinToString(" · ")
        val titles = main { Desk.meetAll(v.list("titles")) }.take(6).map { m -> Found(m.title, facts(m), m.cover, tall = true, sure = if (m.id in Desk.mine) 1.4f else 1f) { Nav.open("title:${m.id}") } }
        val people = v.list("characters").objs().take(2).map { c -> Found(c.s("name"), "Character" + c.obj("from").s("title").let { if (it.isEmpty()) "" else " in $it" }, c.s("image"), round = true, sure = 0.6f) { Nav.open("character:${c.s("id")}") } }
        return titles + people
    }

    override fun openSaved(item: JsonObject): Boolean {
        val x = item.obj("extra")
        val page = mapOf("character" to "character", "staff" to "person", "studio" to "studio")[x.s("kind")]
        if (item.s("platform") == "anime" && page != null) return Nav.open("$page:${x.s("anilist_id")}").let { true }
        val show = x.i("anilist_id") ?: Regex("^anime:(\\d+)$").find(item.s("id"))?.groupValues?.get(1)?.toLongOrNull()
        if (item.s("platform") != "anime" || show == null) return address(item.s("url"))
        return if (x.has("episode")) again(item) else Nav.open("title:$show").let { true }
    }

    override fun address(url: String): Boolean {
        val u = Window.webAddress(url) ?: return false
        if (u.host?.removePrefix("www.") != "anilist.co") return false
        val p = u.pathSegments
        val to = when (p.firstOrNull()) {
            "anime" -> p.getOrNull(1)?.toLongOrNull()?.let { "title:$it" }
            "character" -> p.getOrNull(1)?.toLongOrNull()?.let { "character:$it" }
            "staff" -> p.getOrNull(1)?.toLongOrNull()?.let { "person:$it" }
            "studio" -> p.getOrNull(1)?.toLongOrNull()?.let { "studio:$it" }
            "user" -> p.getOrNull(1)?.takeIf { it.isNotEmpty() }?.let { "user:$it" }
            "activity" -> p.getOrNull(1)?.toLongOrNull()?.let { "anime-activity:$it" }
            "forum" -> if (p.getOrNull(1) == "thread") p.getOrNull(2)?.toLongOrNull()?.let { "anime-thread:$it" } else null
            else -> null
        } ?: return false
        tubcal.player.Stage.down()
        Nav.open(to)
        return true
    }

    /** AniList's links from other apps. */
    val links by lazy { tubcal.ui.Links("tubcal.anime.Links") }

    override fun link(intent: android.content.Intent): Boolean = intent.action == android.content.Intent.ACTION_VIEW && address(intent.dataString ?: "")

    override fun shows(page: String, words: String): Boolean {
        val shelf = Terms.shelves.find { "Anime list: ${it.second}" == page }?.first
        when {
            page == "Anime" -> Nav.tab(id, "Watching")
            page == "This week's episodes" -> Nav.tab(id, "Week")
            page == "Anime season" -> asked("$words anime") { v ->
                val i = listOf("WINTER", "SPRING", "SUMMER", "FALL").indexOf(v.s("season"))
                val now = Terms.now()
                Shelves.wanted = if (i < 0 || v.int("year") == 0) 0 else v.int("year") * 4 + i - now.second * 4 - listOf("WINTER", "SPRING", "SUMMER", "FALL").indexOf(now.first)
                Nav.tab(id, "Season")
            }
            page == "Their anime list" -> Nav.tab(id, "Your list")
            shelf != null -> {
                Set.shelf = shelf
                Nav.tab(id, "Your list")
            }
            page == "Browse anime" && words.isBlank() -> Nav.tab(id, "Browse")
            page == "Browse anime" -> asked(words) { v -> Nav.open(if (v.has("args")) "anime-browse:${v.s("args")}" else "anime-find:titles/${v.s("name")}") }
            page == "Anime community" || page == "Anime forum" -> {
                Shelves.side = if (page == "Anime forum") "forum" else "everyone"
                Nav.tab(id, "Social")
            }
            page == "AniList inbox" -> Nav.open("anime-inbox")
            page == "Their AniList profile" -> Nav.open("user:${AniList.me?.name ?: return false}")
            else -> return false
        }
        return true
    }

    /** What some words want from AniList: "romance of 2023". */
    private fun asked(words: String, then: (JsonObject) -> Unit): Unit = Core.scope.launch {
        val (genres, tags) = runCatching { genres() }.getOrDefault(emptyList<String>() to emptyList())
        then(Lib.ask("plan", "words" to words, "genres" to genres, "tags" to tags.map { it.name }).asObj)
    }.let {}

    /** An episode of a title: the one asked for, the newest there is (0), or the next they haven't seen. */
    override suspend fun play(item: JsonObject, episode: Int?): String? {
        val id = item.obj("extra").i("anilist_id") ?: return null
        val m = Desk.whole(id)
        val w = main { Desk.where(m) }
        val n = when {
            episode == 0 -> w.aired
            episode != null -> episode
            w.next > 0 -> w.next
            w.status == "COMPLETED" -> 1
            else -> 0
        }
        if (n <= 0 || w.aired in 1..<n) throw Trouble(
            when {
                episode == null && w.aired > 0 && w.airsAt > 0 -> "They're up to date with ${m.title}: episode ${w.airs} comes out on ${Fmt.date(w.airsAt)}."
                episode == null && w.aired > 0 -> "They've seen every episode of ${m.title} there is."
                w.aired > 0 -> "${m.title} has only ${Fmt.many(w.aired, "episode")} so far."
                else -> "${m.title} isn't out yet."
            },
        )
        main { Nav.open("title:$id") }
        val there = try {
            Engine.begin(Episode(m, n))
        } catch (e: Trouble) {
            throw Trouble("No source here has episode $n of ${m.title} right now, so it isn't playing. Its page is on the screen.")
        }
        val name = if (m.format == "MOVIE") m.title else "Episode $n of ${m.title}"
        return if (there) "$name is playing." else "$name is still being looked for, and plays by itself if it's found."
    }

    suspend fun saved(m: Media): JsonObject = Lib.ask("saved", "media" to m.raw).asObj

    override val shares: List<Shared> = listOf(Places.Of("anime", "anime.places"))
}

/** Rows that are AniList's, not yours: each asked for once, and again when pulled. */
object Shelves {
    /** The season to turn to, counted from this one, and the part of Social: asked for from elsewhere. */
    var wanted by mutableStateOf<Int?>(null)
    var side by mutableStateOf<String?>(null)

    class Shelf(private val fetch: suspend () -> List<Media>) {
        var value by mutableStateOf<List<Media>>(emptyList())
            private set
        var busy by mutableStateOf(false)
            private set
        var trouble by mutableStateOf<String?>(null)
            private set
        private var at = 0L

        fun ask(again: Boolean = false) {
            if (busy || !again && Fmt.now() - at < 3600) return
            busy = true
            Core.scope.launch {
                try {
                    val l = fetch()
                    Desk.meet(l)
                    value = l
                    trouble = null
                    at = Fmt.now()
                } catch (e: Exception) {
                    trouble = e.words()
                } finally {
                    busy = false
                }
            }
        }
    }

    private suspend fun items(path: String, vararg q: Pair<String, Any?>) = AniList.get(path, *q).let { v -> withContext(Dispatchers.Default) { v.list("items").objs().map(::Media).filter { it.id > 0 } } }

    val season = Shelf { items("/anime/browse", "kind" to "seasonal") }
    val trending = Shelf { items("/anime/browse", "kind" to "trending") }
    val best = Shelf { items("/anime/browse", "sort" to "score") }
    val loved = Shelf { items("/anime/browse", "sort" to "popular") }

    /** The next part of what you finished. */
    val sequels = Shelf { AniList.get("/anime/sequels").list("out_now").objs().map { Media(it.obj("media")) } }
    private val genres = HashMap<String, Shelf>()
    fun genre(g: String) = genres.getOrPut(g) { Shelf { items("/anime/browse", "genres" to g, "sort" to "trending", "on_list" to if (AniList.connected) "0" else null) } }

    /** The two you finish most of. */
    fun yours(): List<String> = most
    private val most by derivedStateOf(structuralEqualityPolicy()) { mostOf() }
    private fun mostOf() = (Desk.shelf("COMPLETED") + Desk.shelf("CURRENT")).flatMap { it.media.genres }.groupingBy { it }.eachCount().entries.sortedByDescending { it.value }.take(2).map { it.key }

    fun again() {
        listOf(season, trending).forEach { it.ask(true) }
        if (AniList.connected) sequels.ask(true)
        genres.clear()
    }
}
