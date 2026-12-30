// The Videos room: the YouTube channels you follow, search, live streams.
package tubcal.videos

import android.content.Intent
import androidx.compose.runtime.Composable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.referentialEqualityPolicy
import androidx.compose.runtime.setValue
import androidx.compose.runtime.structuralEqualityPolicy
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import tubcal.core.Choices
import tubcal.core.Core
import tubcal.core.Drawer
import tubcal.core.Entry
import tubcal.core.Fmt
import tubcal.core.Found
import tubcal.core.Module
import tubcal.core.Nav
import tubcal.core.Notices
import tubcal.core.Places
import tubcal.core.Resume
import tubcal.core.Say
import tubcal.core.Shared
import tubcal.core.Trouble
import tubcal.core.Waiting
import tubcal.core.asList
import tubcal.core.b
import tubcal.core.i
import tubcal.core.io
import tubcal.core.json
import tubcal.core.main
import tubcal.core.obj
import tubcal.core.objs
import tubcal.core.of
import tubcal.core.s
import tubcal.core.with
import tubcal.player.Engine

object Set {
    private val c = Choices("videos")
    var shorts by c("shorts", true)

    /** When the room was last looked at: what came after is new. */
    var seen by c("seen", 0L)
    var words by c("words", JsonArray(emptyList()))
}

val JsonObject.vid get() = obj("extra").s("video_id").ifEmpty { s("id").removePrefix("yt:") }
val JsonObject.channel get() = obj("extra").s("channel_id")
val JsonObject.live get() = obj("extra").s("live_status")

internal fun List<JsonObject>.days(at: (JsonObject) -> Long): List<Pair<String, List<JsonObject>>> = groupBy { Fmt.dayLabel(at(it)) }.toList()

/** The channels you follow, and what's new from them. */
object Follows : Shared {
    private val drawer by lazy { Drawer("videos", "channels") }
    private val copy by lazy { Drawer("videos", "feed", cache = true) }

    /** {id, title, thumbnail, at, tell} by name. */
    var all by mutableStateOf<List<JsonObject>>(emptyList())
        private set
    var ready by mutableStateOf(false)
        private set
    private var whole by mutableStateOf<List<JsonObject>?>(null, referentialEqualityPolicy())
    val feed by derivedStateOf { whole?.let { l -> if (Set.shorts) l else l.filter { !it.obj("extra").b("short") } } }

    /** Under the days they came out. */
    val days by derivedStateOf { Core.today; feed.orEmpty().days { it.i("published_at") ?: 0 } }

    /** Each channel's newest. */
    val last by derivedStateOf { feed.orEmpty().groupBy { it.channel }.mapValues { it.value.first() } }

    /** How many came since the room was last looked at. */
    val new by derivedStateOf(structuralEqualityPolicy()) { Set.seen.let { seen -> if (seen > 0) feed.orEmpty().count { (it.i("published_at") ?: 0) > seen } else 0 } }

    /** From the last two days, and not watched. */
    val fresh by derivedStateOf {
        val since = Core.minute * 60 - 2 * 86_400
        feed.orEmpty().filter { (it.i("published_at") ?: 0) > since && Places[it.s("id")] == null && it.live != "is_upcoming" }
    }
    private val byId by derivedStateOf { all.associateBy { it.s("id") } }
    var live by mutableStateOf<List<JsonObject>?>(null)
        private set
    var busy by mutableStateOf(false)
        private set
    private var looked = 0L
    private var lookedLive = 0L

    fun has(id: String) = id in byId
    fun find(id: String) = byId[id]

    suspend fun start() {
        val kept = drawer.read()?.asList?.objs().orEmpty()
        val old = copy.read()?.asList?.objs()
        main {
            all = kept
            if (whole == null) whole = old
            ready = true
        }
    }

    private fun put(list: List<JsonObject>) {
        all = list.distinctBy { it.s("id") }.sortedBy { it.s("title").lowercase() }
        drawer.write(json(all))
    }

    fun follow(id: String, title: String, picture: String) {
        if (has(id)) return
        put(all + of("id" to id, "title" to title, "thumbnail" to picture, "at" to Fmt.now()))
        Core.scope.launch { look(true) }
    }

    fun drop(id: String) {
        val old = find(id) ?: return
        put(all.filter { it.s("id") != id })
        whole = whole?.filter { it.channel != id }
        Say.offer("Unfollowed ${old.s("title")}", "Undo") {
            put(all + old)
            Core.scope.launch { look(true) }
        }
    }

    /** The picture of one that came without: from the computer, or by its address. */
    fun face(id: String, picture: String) {
        if (picture.isNotEmpty() && find(id)?.s("thumbnail") == "") put(all.map { if (it.s("id") == id) it.with("thumbnail" to picture) else it })
    }

    private val faced = HashSet<String>()

    /** A few at a time, once each while Tubcal runs. */
    private suspend fun faces() {
        for (c in all.filter { it.s("thumbnail").isEmpty() && faced.add(it.s("id")) }.take(12))
            runCatching { face(c.s("id"), Tube.best(Tube.channel(c.s("id")).avatars, 200)) }
    }

    fun tell(id: String, on: Boolean) = put(all.map { if (it.s("id") == id) it.with("tell" to on) else it })

    /** Every channel's newest, a few channels at a time. One that doesn't answer doesn't hide the others. */
    suspend fun look(force: Boolean): List<JsonObject> = main {
        if (busy || all.isEmpty() || !force && Fmt.now() - looked < 600) return@main emptyList()
        busy = true
        try {
            val had = whole.orEmpty()
            val lane = Semaphore(8)
            var bad: Throwable? = null
            val got = coroutineScope {
                all.map { c ->
                    async {
                        lane.withPermit {
                            runCatching { Tube.newest(c.s("id")).map { if (it.s("source").isEmpty()) it.with("source" to c.s("title")) else it } }.getOrElse {
                                bad = it
                                had.filter { h -> h.channel == c.s("id") }
                            }
                        }
                    }
                }.flatMap { it.await() }
            }
            if (got.isEmpty() && bad != null) throw bad!!
            // one video can be on two channels
            val new = io { got.distinctBy { it.s("id") }.sortedByDescending { it.i("published_at") }.take(300) }
            val known = had.mapTo(HashSet()) { it.s("id") }
            if (io { new != whole }) whole = new
            copy.write(json(new))
            looked = Fmt.now()
            Core.scope.launch { faces() }
            if (known.isEmpty()) emptyList() else new.filter { it.s("id") !in known && (Set.shorts || !it.obj("extra").b("short")) }
        } finally {
            busy = false
        }
    }

    suspend fun lookLive(force: Boolean) {
        if (all.isEmpty()) {
            live = emptyList()
            return
        }
        if (!force && live != null && Fmt.now() - lookedLive < 240) return
        lookedLive = Fmt.now()
        val lane = Semaphore(4)
        live = coroutineScope {
            all.map { c -> async { lane.withPermit { runCatching { Tube.tab(c.s("id"), c.s("title"), "livestreams", null).items.filter { it.live.isNotEmpty() } }.getOrDefault(emptyList()) } } }.flatMap { it.await() }
        }.sortedWith(compareBy({ it.live != "is_live" }, { it.i("published_at") }))
    }

    override val kind = "videos.channels"
    override suspend fun all() = all.associate { it.s("id") to it.with("tell" to null) }
    override suspend fun take(changes: Map<String, JsonObject?>) {
        main {
            put(all.filter { it.s("id") !in changes } + changes.mapNotNull { (id, c) -> c?.with("id" to id, "tell" to find(id)?.b("tell")) })
        }
        look(true)
    }
}

object Videos : Module {
    override val id = "videos"
    override val pages = setOf("videos", "channel", "playlist", "videos-search")
    override val note: String
        get() = Follows.new.let { if (it > 99) "99" else if (it > 0) "$it" else "" }

    override suspend fun start() {
        Follows.start()
        Notices.channel("videos", "New videos")
        runCatching { Follows.look(false) }.onFailure { android.util.Log.w("tubcal", "videos", it) }
    }

    override suspend fun check() {
        val new = Follows.look(true)
        for (i in new.filter { Follows.find(it.channel)?.b("tell") == true }.take(6))
            Notices.show("video:${i.s("id")}", Notices.make("videos", i.s("source"), i.s("title"), "videos:${i.vid}").build())
    }

    @Composable
    override fun Page(entry: Entry) = when (entry.page) {
        "channel" -> ChannelPage(entry)
        "playlist" -> PlaylistPage(entry)
        "videos-search" -> SearchPage(entry)
        else -> Room(entry)
    }

    @Composable override fun Settings() = VideosSettings()

    override fun today(): Waiting? {
        val new = Follows.fresh.take(5)
        if (new.isEmpty()) return null
        return Waiting(1) { Slip(new) }
    }

    override fun resumes(): List<Resume> = Places.of(id).filter { !it.done && it.part > 0.02f && it.position > 20 }.take(6).map { p ->
        Resume(id, p.item.s("source"), p.item.s("title"), Fmt.left(p.duration - p.position), p.item.s("thumbnail"), p.part, p.at) { play(p.item) }
    }

    override suspend fun find(words: String): List<Found> {
        val w = words.lowercase()
        val mine = Follows.all.filter { w in it.s("title").lowercase() }.map { Found(it.s("title"), "A channel you follow", it.s("thumbnail"), round = true, sure = 1.4f) { Nav.open("channel:${it.s("id")}") } }
        val rest = Tube.search(words, "videos", null).items.take(5).map { Found(it.s("title"), it.s("source"), it.s("thumbnail")) { play(it) } }
        return mine + rest
    }

    fun play(item: JsonObject, list: List<JsonObject> = emptyList(), from: Double? = null) = Engine.play(Video(item, list), from)

    override fun openSaved(item: JsonObject): Boolean {
        if (item.s("platform") != "youtube") return false
        val x = item.obj("extra")
        when (x.s("kind")) {
            "ytchannel" -> Nav.open("channel:${x.s("channel_id").ifEmpty { item.s("id").substringAfterLast(':') }}")
            "playlist" -> Nav.open("playlist:${x.s("playlist_id").ifEmpty { item.s("id").substringAfterLast(':') }}")
            else -> {
                val v = Tube.videoOf(item.s("url")) ?: item.vid
                if (v.length != 11) return false
                play(item.with("id" to "yt:$v"), from = x.i("t")?.toDouble())
            }
        }
        return true
    }

    override fun shows(page: String, words: String): Boolean {
        when (page) {
            "Today" -> Nav.tab(id, "Today")
            "Latest videos" -> Nav.tab(id, "Latest")
            "Live videos" -> Nav.tab(id, "Live")
            "Watch history" -> Nav.tab(id, "Watched")
            "Search YouTube" -> Nav.open(if (words.isBlank()) "videos-search" else "videos-search:$words")
            else -> return false
        }
        return true
    }

    override suspend fun play(item: JsonObject, episode: Int?): String? {
        val route = item.s("route")
        val (v, of) = when {
            route.startsWith("channel:") -> Tube.tab(route.substringAfter(':'), "", "videos", null).items.firstOrNull() to "the channel's newest video"
            route.startsWith("playlist:") -> Tube.playlist(route.substringAfter(':')).relatedItems.firstNotNullOfOrNull { Tube.item(it) } to "the first of the playlist"
            item.s("platform") == "youtube" && item.obj("extra").s("kind").isEmpty() && item.vid.length == 11 -> item.with("id" to "yt:${item.vid}") to ""
            else -> return null
        }
        if (v == null) throw Trouble("There's nothing to play in it.")
        val there = Engine.begin(Video(v, emptyList()))
        val name = "\"${v.s("title").ifEmpty { Engine.now?.title.orEmpty() }}\"" + (if (v.s("source").isEmpty()) "" else " by ${v.s("source")}") + if (of.isEmpty()) "" else ", $of,"
        return if (there) "$name is playing." else "$name is still loading, and plays by itself once it's there."
    }

    /** From another app: a video, a channel or a playlist. */
    override fun link(intent: Intent): Boolean {
        val given = intent.action == Intent.ACTION_SEND
        // other rooms take shared things too
        if (given && intent.component?.className != "tubcal.videos.Given") return false
        val text = (if (given) intent.getStringExtra(Intent.EXTRA_TEXT) else intent.dataString) ?: return false
        val url = Regex("https?://\\S+").find(text)?.value ?: return false
        if (!ours(url)) {
            if (given) Say.bad("That isn't a YouTube link.")
            return given
        }
        return go(url)
    }

    private fun ours(url: String) = Fmt.host(url).removePrefix("m.").removePrefix("music.") in setOf("youtube.com", "youtu.be", "youtube-nocookie.com")
    override fun address(url: String) = ours(url) && go(url)

    fun go(url: String): Boolean {
        val v = Tube.videoOf(url)
        val list = Regex("[?&]list=([\\w-]+)").find(url)?.groupValues?.get(1)
        val path = runCatching { java.net.URI(url).path }.getOrNull().orEmpty()
        when {
            v != null -> play(Tube.item(v, "", "", ""), from = Regex("[?&]t=(\\d+)").find(url)?.groupValues?.get(1)?.toDoubleOrNull())
            list != null -> Nav.open("playlist:$list")
            Tube.channelOf(url).isNotEmpty() -> Nav.open("channel:${Tube.channelOf(url)}")
            path.startsWith("/@") || path.startsWith("/c/") || path.startsWith("/user/") -> Core.scope.launch {
                val c = Tube.channel("https://www.youtube.com$path")
                Nav.open("channel:${idOf(c)}")
            }
            else -> return false
        }
        return true
    }

    private fun idOf(c: org.schabi.newpipe.extractor.channel.ChannelInfo) = Tube.channelOf(c.url).ifEmpty { c.id.substringAfterLast('/') }

    /** Whether Android offers Tubcal for YouTube's links. */
    val links by lazy { tubcal.ui.Links("tubcal.videos.Links") }

    suspend fun add(what: String) {
        val c = Tube.channel(what)
        val id = idOf(c)
        if (Follows.has(id)) throw Trouble("You already follow ${c.name}.")
        Follows.follow(id, c.name, Tube.best(c.avatars))
        Say.it("Following ${c.name}")
    }

    override suspend fun forget() = Places.forget(id)
    private val places = Places.Of("videos", "videos.places")
    override val shares: List<Shared> get() = listOf(Follows, places)
}
