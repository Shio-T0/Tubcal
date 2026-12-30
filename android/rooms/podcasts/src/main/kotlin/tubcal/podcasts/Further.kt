// Further in: a show, an episode, finding shows, and the room's settings.
package tubcal.podcasts

import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonPrimitive
import tubcal.R
import tubcal.core.Core
import tubcal.core.Entry
import tubcal.core.Fmt
import tubcal.core.Nav
import tubcal.core.Pages
import tubcal.core.Say
import tubcal.core.Saved
import tubcal.core.asList
import tubcal.core.int
import tubcal.core.io
import tubcal.core.list
import tubcal.core.objs
import tubcal.core.text
import tubcal.core.texts
import tubcal.core.words
import tubcal.core.to
import tubcal.player.Engine
import tubcal.player.Mark as Chapter
import tubcal.player.Stage
import tubcal.ui.BlockView
import tubcal.ui.Breathing
import tubcal.ui.Button
import tubcal.ui.Chip
import tubcal.ui.Choose
import tubcal.ui.Empty
import tubcal.ui.Facts
import tubcal.ui.Flow
import tubcal.ui.Gap
import tubcal.ui.Group
import tubcal.ui.Heading
import tubcal.ui.Kicker
import tubcal.ui.Kind
import tubcal.ui.Line
import tubcal.ui.MarkedText
import tubcal.ui.More
import tubcal.ui.Picture
import tubcal.ui.Round
import tubcal.ui.RoundButton
import tubcal.ui.Search
import tubcal.ui.Setting
import tubcal.ui.Sheet
import tubcal.ui.SheetTitle
import tubcal.ui.Slide
import tubcal.ui.Sure
import tubcal.ui.Switch
import tubcal.ui.Title
import tubcal.ui.TopBar
import tubcal.ui.Trouble
import tubcal.ui.Turning
import tubcal.ui.Type
import tubcal.ui.Window
import tubcal.ui.ink
import tubcal.ui.press
import tubcal.ui.scrolled

// ── a show ──────────────────────────────────────────────────────────────────

@Composable
fun ShowPage(e: Entry) {
    val id = e.arg.toLongOrNull() ?: 0
    val load = e.load("show") { Lib.ask("show", "id" to id).to<Show>() }
    LaunchedEffect(Desk.turn) { if (Desk.turn > 0) load.again() }
    val show = load.value
    var words by rememberSaveable { mutableStateOf("") }
    var unheard by rememberSaveable { mutableStateOf(false) }
    var asked by remember { mutableStateOf("") }
    LaunchedEffect(words) {
        if (words.isNotEmpty()) delay(300)
        asked = words
    }
    val state = rememberLazyListState()
    var settings by remember { mutableStateOf(false) }
    val list = if (show == null) null else e.keep("list $asked $unheard ${show.oldest_first}") { scope ->
        Pages<Episode>(scope, { it.id }) { after ->
            val from = after as? Int ?: 0
            val r = Lib.ask("of_show", "id" to id, "words" to asked, "unheard" to unheard, "oldest" to show.oldest_first, "from" to from, "count" to 60)
            val l = r.list("items").to<List<Episode>>()
            l to (from + l.size).takeIf { l.isNotEmpty() && it < r.int("whole") }
        }
    }
    // what changed about an episode elsewhere shows here too
    LaunchedEffect(Desk.turn, list) {
        if (list == null || list.items.isEmpty() || Desk.turn == 0) return@LaunchedEffect
        val now = Lib.ask("episodes", "ids" to list.items.map { it.id }).to<List<Episode>>().associateBy { it.id }
        for (i in list.items.indices) now[list.items[i].id]?.let { if (it != list.items[i]) list.items[i] = it }
    }
    Column {
        TopBar(show?.title ?: "", scrolled(state, 90.dp, 40.dp)) {
            if (show != null) {
                if (show.followed) RoundButton(if (show.feed in Set.tell.texts()) R.drawable.ic_bell else R.drawable.ic_sliders_horizontal, "Show settings") { settings = true }
            }
        }
        if (load.trouble != null && show == null) return@Column Trouble(load.trouble ?: "", Modifier.padding(Gap.edge)) { load.again() }
        if (show == null) return@Column Breathing("", Modifier.padding(Gap.edge))
        if (list != null) More(state) { list.more() }
        // pictures only when the episodes have some of their own
        val arts = list?.items.orEmpty().any { it.image != show.image }
        Flow(e, state = state, busy = Desk.busy, again = {
            Core.scope.launch {
                Lib.ask("look_at", "id" to id)
                Desk.lay()
                list?.again()
            }
        }) {
            item("head") { ShowHead(show) }
            item("find") {
                Column(Modifier.padding(top = 20.dp), Arrangement.spacedBy(12.dp)) {
                    if (show.episodes > 12) Search(words, { words = it }, "Search ${Fmt.many(show.episodes, "episode")}", Modifier.padding(horizontal = Gap.edge))
                    Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = Gap.edge).padding(bottom = 6.dp), Arrangement.spacedBy(8.dp)) {
                        Chip("Unplayed", unheard) { unheard = !unheard }
                        Chip("Oldest first", show.oldest_first) { choose(show, "oldest_first", !show.oldest_first) }
                    }
                }
            }
            items(list?.items.orEmpty(), { it.id }) { EpisodeRow(it, art = arts, show = false) }
            if (list?.trouble != null) item("bad") { Trouble(list.trouble ?: "", Modifier.padding(Gap.edge)) { list.again() } }
            else if (list?.busy == true) item("busy") { Breathing("", Modifier.padding(Gap.edge)) }
            else if (list?.items?.isEmpty() == true) item("none") { Text(if (words.isNotEmpty()) "No episodes found." else "No unplayed episodes.", Modifier.padding(Gap.edge), ink.ink3) }
        }
    }
    if (settings && show != null) ShowSheet(show) { settings = false }
}

@Composable
private fun ShowHead(s: Show) = Column(Modifier.padding(horizontal = Gap.edge).padding(top = 6.dp), Arrangement.spacedBy(18.dp)) {
    var all by rememberSaveable { mutableStateOf(false) }
    Row(horizontalArrangement = Arrangement.spacedBy(18.dp), verticalAlignment = Alignment.CenterVertically) {
        Picture(s.image, Modifier.size(116.dp), RoundedCornerShape(Round.m))
        Column(Modifier.weight(1f), Arrangement.spacedBy(5.dp)) {
            Title(s.title, Type.name, lines = 4)
            if (s.author.isNotEmpty() && s.author != s.title) Text(s.author, color = ink.ink2, style = Type.small, maxLines = 2)
            Facts(Fmt.many(s.episodes, "episode"), if (s.explicit) "Explicit" else null)
        }
    }
    if (s.about.isNotEmpty()) Text(if (all) s.about else s.about.replace('\n', ' '), Modifier.press { all = !all }, ink.ink2, style = Type.body, maxLines = if (all) 60 else 3, overflow = TextOverflow.Ellipsis)
    if (s.error.isNotEmpty()) Text("The feed didn't answer: ${s.error}", color = ink.shu, style = Type.small)
    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        Button(if (s.followed) "Following" else "Follow", icon = if (s.followed) R.drawable.ic_check else R.drawable.ic_plus, kind = if (s.followed) Kind.Line else Kind.Paper, caps = !s.followed) { Desk.follow(s, !s.followed) }
        if (s.site.startsWith("http")) RoundButton(R.drawable.ic_globe, "Website", size = 48.dp, kind = Kind.Line) { Window.web(s.site) }
        RoundButton(R.drawable.ic_share, "Share", size = 48.dp, kind = Kind.Line) { Window.share(s.site.ifEmpty { s.feed }, s.title) }
    }
}

private fun choose(s: Show, key: String, v: Any?) = Core.scope.launch {
    Lib.ask("choose", "id" to s.id, "key" to key, "value" to v)
    Track.now?.takeIf { it.show.id == s.id }?.let {
        it.show = Lib.ask("show", "id" to s.id).to()
        Engine.ways()
    }
    Desk.lay()
    if (key == "keep_newest") Keeper.newest()
}.let {}

/** How a show plays, and what's done for you when it has something new. */
@Composable
private fun ShowSheet(s: Show, away: () -> Unit) = Sheet(away) { close ->
    SheetTitle(s.title, note = "Settings for this show only")
    Slide("Speed", s.speed ?: Set.speed, 0.6f..2.6f, 0.1f, ::speedName) { choose(s, "speed", it) }
    Switch("Shorten silences", value = s.trim ?: Set.trim, about = "Plays long pauses at three times the speed.") { choose(s, "trim", it) }
    Switch("Even out voices", value = s.even ?: Set.even, about = "Raises quiet voices. It raises music too, so leave it off for music shows.") { choose(s, "even", it) }
    val skips = listOf(0, 10, 20, 30, 45, 60, 90, 120, 180).map { it.toDouble() to if (it == 0) "None" else Fmt.clockOf(it.toDouble()) }
    Choose("Skip at the start", "", skips, s.skip_start) { choose(s, "skip_start", it) }
    Choose("Skip at the end", "", skips, s.skip_end) { choose(s, "skip_end", it) }
    Choose("Download the newest", "", listOf(0 to "None", 1 to "1", 2 to "2", 3 to "3", 5 to "5", 10 to "10"), s.keep_newest) { choose(s, "keep_newest", it) }
    val tell = Set.tell.texts()
    Switch("Notify me about new episodes", "", s.feed in tell) { on ->
        fun put() = JsonArray((if (on) tell + s.feed else tell - s.feed).map(::JsonPrimitive)).let { Set.tell = it }
        if (on) Window.notices { put() } else put()
    }
    Line("Mark all as played", R.drawable.ic_check_check) {
        close {
            Core.scope.launch {
                val r = Lib.ask("of_show", "id" to s.id, "unheard" to true, "count" to 100_000).list("items").to<List<Episode>>()
                if (r.isEmpty()) Say.it("All episodes are already played") else Desk.heard(r, true)
            }
        }
    }
    Line("Copy feed address", R.drawable.ic_rss) { close { Window.copy(s.feed) } }
}

// ── an episode ──────────────────────────────────────────────────────────────

@Composable
fun EpisodePage(e: Entry) {
    val id = e.arg.toLongOrNull() ?: 0
    val load = e.load("episode") { Lib.ask("episode", "id" to id).to<Episode>() }
    LaunchedEffect(Desk.turn) { if (Desk.turn > 0) load.again() }
    val notes = e.load("notes") { Lib.ask("notes", "id" to id).asList.objs() }
    val chapters = e.load("chapters") { Lib.ask("chapters", "id" to id).asList.objs().map { Chapter(it.s("at"), it.t("title")) } }
    val state = rememberLazyListState()
    var menu by remember { mutableStateOf(false) }
    val x = load.value
    Column {
        TopBar(x?.title ?: "", scrolled(state, 60.dp, 40.dp)) { if (x != null) RoundButton(R.drawable.ic_ellipsis, "More") { menu = true } }
        if (load.trouble != null && x == null) return@Column Trouble(load.trouble ?: "", Modifier.padding(Gap.edge)) { load.again() }
        if (x == null) return@Column
        Flow(e, state = state) {
            item("head") { EpisodeHead(x) }
            val mine = Desk.marks.orEmpty().filter { it.episode == id }.sortedBy { it.at }
            if (mine.isNotEmpty()) {
                item("mh") { Heading("Moments") }
                items(mine, { "m${it.id}" }) { MomentCard(it, where = false) }
            }
            item("nh") { Heading("About") }
            val n = notes.value
            if (n == null) item("nb") { Breathing("", Modifier.padding(Gap.edge)) }
            else if (n.isEmpty()) item("nn") { Text("No show notes.", Modifier.padding(horizontal = Gap.edge), ink.ink3) }
            else items(n) { BlockView(it, 0.92f, link = { l -> link(l, id) }) }
            val c = chapters.value.orEmpty()
            if (c.isNotEmpty()) {
                item("ch") { Heading("Chapters") }
                itemsIndexed(c) { _, m -> ChapterLine(Fmt.clockOf(m.at), m.title, false) { Desk.play(id, m.at) } }
            }
        }
    }
    if (menu && x != null) EpisodeSheet(x) { menu = false }
}

private fun kotlinx.serialization.json.JsonObject.s(k: String) = this[k].text().toDoubleOrNull() ?: 0.0
private fun kotlinx.serialization.json.JsonObject.t(k: String) = this[k].text()

@Composable
private fun EpisodeHead(x: Episode) = Column(Modifier.padding(horizontal = Gap.edge).padding(top = 6.dp), Arrangement.spacedBy(16.dp)) {
    val live = Track.now?.e?.id == x.id
    Row(Modifier.press(RoundedCornerShape(Round.s), label = "Open the show") { Nav.open("podcast:${x.show_id}") }, Arrangement.spacedBy(13.dp), Alignment.CenterVertically) {
        Picture(x.image, Modifier.size(56.dp), RoundedCornerShape(Round.s))
        Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
            Text(x.show, style = Type.strong, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Facts(x.label, Fmt.longDate(x.at))
        }
    }
    Title(x.title, Type.h2, lines = 8)
    val at = if (live && Engine.position > 0) Engine.position else x.position
    val long = if (live && Engine.duration > 0) Engine.duration else x.duration
    if (!x.heard && at >= 5 && long > 0) Row(horizontalArrangement = Arrangement.spacedBy(14.dp), verticalAlignment = Alignment.CenterVertically) {
        Wave((at / long).toFloat(), Modifier.weight(1f))
        Text(Fmt.left(long - at), color = ink.ink2, style = Type.small)
    } else Facts(if (x.heard) "Played" else null, if (long > 0) Fmt.span(long) else null, color = ink.ink2)
    Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
        val plays = live && !Engine.paused
        Button(if (plays) "Pause" else if (live || x.begun && !x.heard) "Resume" else if (x.heard) "Play again" else "Play", icon = if (plays) R.drawable.ic_pause_fill else R.drawable.ic_play_fill) {
            if (plays) Engine.pause() else if (live) { Engine.resume(); Stage.open() } else Desk.play(x.id)
        }
        val going = Keeper.going[x.id]
        if (going != null) Button("${(going * 100).toInt()}%", kind = Kind.Line, icon = R.drawable.ic_x) { Keeper.press(x) }
        else RoundButton(if (x.kept) R.drawable.ic_smartphone else R.drawable.ic_download, if (x.kept) "Delete download" else "Download", size = 48.dp, kind = Kind.Line, tint = if (x.kept) ink.moss else null) { Keeper.press(x) }
        RoundButton(R.drawable.ic_list_plus, if (Desk.queue.any { it.id == x.id }) "Remove from queue" else "Add to queue", size = 48.dp, kind = Kind.Line, tint = if (Desk.queue.any { it.id == x.id }) ink.moss else null) { Desk.queue(x) }
        val saved = Saved.has(Desk.savedId(x.id))
        RoundButton(if (saved) R.drawable.ic_bookmark_fill else R.drawable.ic_bookmark, "Save", size = 48.dp, kind = Kind.Line) { Core.scope.launch { Desk.save(x) } }
    }
}

// ── finding shows ───────────────────────────────────────────────────────────

/** A feed's or a show's own address, not some words. */
private fun address(text: String): String? {
    val t = text.trim()
    if (t.isEmpty() || t.any { it.isWhitespace() }) return null
    if (listOf("http://", "https://", "feed:", "pcast://", "podcast://", "itpc://").any { t.lowercase().startsWith(it) }) return t
    val (host, path) = t.split('/', limit = 2).takeIf { it.size == 2 } ?: return null
    return "https://$t".takeIf { '.' in host && !host.startsWith('.') && !host.endsWith('.') && path.isNotEmpty() }
}

@Composable
fun FindPage(e: Entry) {
    var words by rememberSaveable { mutableStateOf(e.arg) }
    var asked by remember { mutableStateOf(e.arg) }
    var episodes by rememberSaveable { mutableStateOf(false) }
    var genre by rememberSaveable { mutableStateOf(0) }
    LaunchedEffect(words) {
        if (words.isNotBlank()) delay(450)
        asked = words.trim()
    }
    val typed = address(asked)
    val genres = e.load("genres") { Lib.ask("genres").asList.map { (it as JsonArray)[0].text().toInt() to it[1].text() } }.value.orEmpty()
    val country = Set.country()
    Column {
        TopBar("Search podcasts", 1f)
        Search(words, { words = it }, "A name, a subject, or a feed's address", Modifier.padding(horizontal = Gap.edge).padding(top = 12.dp, bottom = 10.dp), open = e.arg.isEmpty()) { asked = words.trim() }
        if (typed != null) return@Column Address(typed)
        Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = Gap.edge).padding(bottom = 6.dp), Arrangement.spacedBy(8.dp)) {
            if (asked.isEmpty()) {
                Chip("All", genre == 0) { genre = 0 }
                genres.forEach { (id, name) -> Chip(name, genre == id) { genre = id } }
            } else {
                Chip("Shows", !episodes) { episodes = false }
                Chip("Episodes", episodes) { episodes = true }
            }
        }
        key(asked, episodes, genre, country) {
            if (asked.isNotEmpty() && episodes) {
                val l = e.load("e $asked $country") { Lib.ask("search_episodes", "words" to asked, "country" to country.lowercase()).to<List<EpisodeHit>>() }
                Answers(l.value, l.trouble, l::again, "No episodes for “$asked”") { all -> items(all) { EpisodeHitRow(it) } }
            } else {
                val l = e.load("s $asked $genre $country") {
                    if (asked.isEmpty()) Lib.ask("top", "country" to country.lowercase(), "genre" to genre).to<List<Hit>>() else Lib.ask("search", "words" to asked, "country" to country.lowercase()).to()
                }
                Answers(l.value, l.trouble, l::again, "No shows for “$asked”") { all ->
                    if (asked.isEmpty()) item { Kicker("Popular in ${java.util.Locale("", country).getDisplayCountry(java.util.Locale.UK)}", Modifier.padding(horizontal = Gap.edge).padding(top = 14.dp, bottom = 6.dp)) }
                    itemsIndexed(all) { i, h -> HitRow(h, if (asked.isEmpty()) i + 1 else 0) }
                }
            }
        }
    }
}

@Composable
private fun <T> Answers(all: List<T>?, trouble: String?, again: () -> Unit, none: String, rows: androidx.compose.foundation.lazy.LazyListScope.(List<T>) -> Unit) = when {
    trouble != null && all == null -> Trouble(trouble, Modifier.padding(Gap.edge), does = again)
    all == null -> Breathing("Searching", Modifier.padding(Gap.edge))
    all.isEmpty() -> Empty(none, "Try other words, or enter a feed address.", R.drawable.ic_search)
    else -> Flow(null) { rows(all) }
}

@Composable
private fun HitRow(h: Hit, rank: Int) {
    var busy by remember { mutableStateOf(false) }
    val mine = Desk.shows.find { it.feed == h.feed }
    Row(Modifier.fillMaxWidth().press { if (mine != null) Nav.open("podcast:${mine.id}") else h.open() }.padding(start = Gap.edge, end = 12.dp, top = 9.dp, bottom = 9.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
        if (rank > 0) Text("$rank", Modifier.width(24.dp), ink.ink3, style = Type.h3.copy(fontSize = Type.title.fontSize), maxLines = 1)
        Picture(h.image, Modifier.size(58.dp), RoundedCornerShape(Round.s))
        Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
            Text(h.title, style = Type.strong, maxLines = 2, overflow = TextOverflow.Ellipsis)
            Facts(h.author)
            Facts(h.genre, if (h.latest > 0 && Fmt.now() - h.latest > 200 * 86_400) "last episode ${Fmt.date(h.latest)}" else null, style = Type.tiny)
        }
        if (busy) Box(Modifier.size(44.dp), Alignment.Center) { Turning() }
        else RoundButton(if (mine != null) R.drawable.ic_check else R.drawable.ic_plus, if (mine != null) "Following" else "Follow", kind = if (mine != null) Kind.Quiet else Kind.Line, tint = if (mine != null) ink.moss else null) {
            if (mine != null) return@RoundButton Desk.follow(mine, false)
            busy = true
            Core.scope.launch {
                try {
                    val id = Lib.ask("open", "url" to h.feed).text().toLong()
                    Desk.follow(Lib.ask("show", "id" to id).to(), true)
                } finally {
                    busy = false
                }
            }
        }
    }
}

@Composable
private fun EpisodeHitRow(h: EpisodeHit) {
    var busy by remember { mutableStateOf(false) }
    Row(Modifier.fillMaxWidth().press {
        busy = true
        Core.scope.launch { try { Podcasts.goTo(h.feed, h.guid) } finally { busy = false } }
    }.padding(horizontal = Gap.edge, vertical = 10.dp), Arrangement.spacedBy(14.dp)) {
        Picture(h.image, Modifier.size(58.dp), RoundedCornerShape(Round.s)) { if (busy) Box(Modifier.align(Alignment.Center)) { Turning(tint = androidx.compose.ui.graphics.Color.White) } }
        Column(Modifier.weight(1f), Arrangement.spacedBy(3.dp)) {
            Title(h.title, Type.strong)
            Facts(h.show, Fmt.ago(h.at), if (h.duration > 0) Fmt.span(h.duration) else null)
            if (h.about.isNotEmpty()) Text(h.about, color = ink.ink2, style = Type.small, maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
    }
}

@Composable
private fun Address(url: String) = Column(Modifier.padding(Gap.edge), Arrangement.spacedBy(14.dp)) {
    var busy by remember { mutableStateOf(false) }
    var said by remember(url) { mutableStateOf("") }
    Text("Open this feed", style = Type.h3)
    Text(url, color = ink.ink2, style = Type.small)
    if (said.isNotEmpty()) Text(said, color = ink.shu, style = Type.small)
    Button("Open", busy = busy) {
        busy = true
        said = ""
        Core.scope.launch {
            try {
                Nav.open("podcast:${Lib.ask("open", "url" to url, "typed" to true).text()}")
            } catch (x: Exception) {
                said = x.words()
            } finally {
                busy = false
            }
        }
    }
}

// ── settings ────────────────────────────────────────────────────────────────

@Composable
internal fun PodcastSettings() = Column {
    var sure by remember { mutableStateOf(false) }
    Group("Playback") {
        Slide("Speed", Set.speed, 0.6f..2.6f, 0.1f, ::speedName) { Set.speed = it; ways() }
        Switch("Shorten silences", value = Set.trim, about = "Plays long pauses at three times the speed.") { Set.trim = it; ways() }
        Switch("Even out voices", value = Set.even, about = "Raises quiet voices. It raises music too, so leave it off for music shows.") { Set.even = it; ways() }
        Choose("Skip back", "", listOf(10, 15, 30).map { it to "$it seconds" }, Set.back) { Set.back = it; ways() }
        Choose("Skip forward", "", listOf(15, 30, 45, 60).map { it to "$it seconds" }, Set.ahead) { Set.ahead = it; ways() }
        Choose("After an episode", "", listOf("queue" to "Play the queue", "show" to "Play the queue, then the show's next episode", "stop" to "Stop"), Set.after) { Set.after = it }
    }
    Group("New episodes") {
        Choose("Check feeds", "", listOf(30 to "Every 30 minutes", 60 to "Every hour", 180 to "Every 3 hours", 720 to "Twice a day", 0 to "Manually"), Set.every, "Android may check less often while Tubcal is closed.") { Set.every = it }
        Switch("Automatic downloads on mobile data", value = Set.mobile, about = "For shows set to download their newest episodes. Episodes you download yourself always use any connection.") { Set.mobile = it }
        Switch("Delete after listening", value = Set.dropHeard, about = "Deletes the download. You can still stream the episode.") { Set.dropHeard = it }
    }
    Group("Podcasts") {
        Switch("Animated sea", "", Set.moving) { Set.moving = it }
        val places = remember { mutableStateOf<List<Pair<String, String>>>(emptyList()) }
        LaunchedEffect(Unit) { places.value = listOf("" to "Same as this phone") + Lib.ask("regions").asList.map { (it as JsonArray)[0].text() to it[1].text() } }
        Choose("Directory country", "", places.value, Set.country, "Sets which popular shows and search results you see.") { Set.country = it }
    }
    Group("Your shows") {
        Setting("Import shows", "From an OPML file", R.drawable.ic_folder_input, does = { bring() })
        Setting("Export shows", "As an OPML file", R.drawable.ic_download, does = {
            Window.ask(ActivityResultContracts.CreateDocument("text/x-opml"), "tubcal-podcasts.opml") { uri ->
                if (uri != null) Core.scope.launch {
                    val text = Lib.ask("opml").text()
                    io { Core.app.contentResolver.openOutputStream(uri)!!.use { it.write(text.toByteArray()) } }
                    Say.it("Shows exported")
                }
            }
        })
        Setting("Clear listening history", "", R.drawable.ic_history, does = { sure = true })
    }
    if (sure) Sure("Clear listening history?", "All episodes are marked as unplayed and your place in each is cleared. Your shows, queue and marked moments stay.", "Clear", { sure = false }) { Desk.act("forget") { Say.it("Listening history cleared") } }
}

private fun ways() = Engine.ways()

/** The shows of another app, a few at a time: each feed has to be read once. */
private fun bring() = Window.ask(ActivityResultContracts.OpenDocument(), arrayOf("*/*")) { uri ->
    if (uri != null) Core.scope.launch {
        val text = io { Core.app.contentResolver.openInputStream(uri)!!.use { it.readNBytes(8_000_000).decodeToString() } }
        val mine = Desk.shows.map { it.feed }.toSet()
        val feeds = Lib.ask("opml_feeds", "text" to text).asList.texts().filter { it !in mine }
        if (feeds.isEmpty()) return@launch Say.it("You already follow every show in that file")
        var bad = 0
        feeds.forEachIndexed { i, f ->
            Say.it("Importing ${i + 1} of ${feeds.size}")
            runCatching { Lib.ask("follow", "id" to Lib.ask("open", "url" to f, "typed" to true).text().toLong(), "on" to true) }.onFailure { bad++ }
        }
        Desk.lay()
        Say.it("Added ${Fmt.many(feeds.size - bad, "show")}" + if (bad > 0) ". ${Fmt.many(bad, "feed")} didn't answer" else "")
    }
}
