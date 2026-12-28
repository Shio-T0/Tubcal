package tubcal.anime

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.time.LocalDate
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject
import tubcal.R
import tubcal.anilist.AniList
import tubcal.core.of
import tubcal.core.Modules
import tubcal.core.*
import tubcal.player.Engine
import tubcal.ui.*
import tubcal.ui.Trouble

/** The prequels and sequels of a title, followed both ways until there are no more (the desktop's `title/seasons.rs`). */
internal class Series(private val scope: kotlinx.coroutines.CoroutineScope, private val first: suspend () -> Media) {
    var titles by mutableStateOf<List<Media>>(emptyList())
        private set
    var busy by mutableStateOf(true)
        private set
    var trouble by mutableStateOf<String?>(null)
        private set
    private val all = LinkedHashMap<Long, Media>()
    private val asked = HashSet<Long>()

    init {
        go()
    }

    private fun add(edges: List<JsonObject>) = edges.filter { it.s("relation") in setOf("PREQUEL", "SEQUEL") }.map { Media(it.obj("media")) }
        .filter { it.id > 0 && it.anime && it.format != "MUSIC" }.forEach { all.putIfAbsent(it.id, Desk.meet(it)) }

    fun go() = scope.launch {
        busy = true
        trouble = null
        try {
            if (all.isEmpty()) first().let {
                all[it.id] = it
                asked += it.id
                add(it.raw.list("relations").objs())
            }
            while (true) {
                titles = all.values.sortedBy(::order)
                val next = all.keys.filter { it !in asked }.take(25)
                if (next.isEmpty()) break
                add(AniList.get("/anime/relations", "ids" to next.joinToString(",")).list("relations").objs())
                asked += next
            }
        } catch (e: Exception) {
            if (e is kotlinx.coroutines.CancellationException) throw e
            trouble = "The order may not be complete. ${e.words()}"
        } finally {
            busy = false
        }
    }.let {}

    private fun order(m: Media): String {
        val d = m.raw.s("start_date").split('-')
        val month = if (m.raw.b("start_month") && d.size == 3) d[1] else when (m.season) {
            "WINTER" -> "01"
            "SPRING" -> "04"
            "SUMMER" -> "07"
            "FALL" -> "10"
            else -> "13"
        }
        return "%05d-%s-%s-%09d".format(m.raw.i("start_year") ?: m.year ?: 99999, month, if (m.raw.b("start_exact") && d.size == 3) d[2] else "32", m.id)
    }
}

@Composable
fun TitlePage(e: Entry) {
    val id = e.arg.toLongOrNull() ?: return
    val l = e.load("whole") { Desk.whole(id, it) }
    val m = Desk.media(id) ?: l.value
    val state = rememberLazyListState()
    if (m == null) return Column {
        TopBar("")
        Await(l)
    }
    LaunchedEffect(l.value) { if (l.value != null && m.status != "NOT_YET_RELEASED") Core.scope.launch { runCatching { Desk.episodes(m) } } }
    val w = Desk.where(m)
    val single = m.format == "MOVIE" || m.episodes == 1
    val tabs = listOfNotNull(if (single) null else "Episodes", "About", "Cast", "Order", "Talk")
    var tab by rememberSaveable { mutableStateOf(tabs.first()) }
    // the list below runs again as soon as `tab` changes, before what the new one needs is there
    val on = tab
    val series = if (on == "Order") e.keep("series") { Series(it) { Desk.whole(id) } } else null
    val talk = if (on == "Talk") e.keep("talk") { threads(it, "media_id" to id) } else null
    val high = 196.dp
    Box(Modifier.fillMaxSize()) {
        Flow(null, state = state, busy = l.busy, again = l::again) {
            item("top") { Head(m, w, high) { if (state.firstVisibleItemIndex == 0) state.firstVisibleItemScrollOffset * 0.35f else 0f } }
            item("do") { Doing(m, w) }
            if (l.trouble != null) item("bad") { Trouble(l.trouble!!, Modifier.padding(horizontal = Gap.edge).padding(top = 14.dp), does = l::again) }
            item("tabs") { Tabs(tabs.map { Tab(it) }, tabs.indexOf(tab).coerceAtLeast(0), modifier = Modifier.padding(top = 10.dp)) { tab = tabs[it] } }
            when (on) {
                "Episodes" -> episodes(e, m, w)
                "About" -> about(m)
                "Cast" -> cast(m)
                "Order" -> order(series!!, id)
                "Talk" -> talk(talk!!, m)
            }
        }
        Held(state, if (l.trouble != null) 3 else 2, tabs.map { Tab(it) }, tabs.indexOf(tab).coerceAtLeast(0)) { tab = tabs[it] }
        TopBar(m.title, scrolled(state, 60.dp, high - 90.dp), over = true) {
            val shown = scrolled(state, 60.dp, high - 90.dp) > 0.6f
            val tint = if (shown) null else Color.White
            if (AniList.connected && m.whole) {
                var liked by remember(m) { mutableStateOf(m.raw.b("is_favourite")) }
                Clear(!shown) {
                    RoundButton(if (liked) R.drawable.ic_heart_fill else R.drawable.ic_heart, if (liked) "A favourite" else "Make it a favourite", tint = if (liked) (if (shown) ink.shu else Color(0xFFF0A48E)) else tint) {
                        liked = !liked
                        favourite("anime", id, m.title, liked) { ok -> if (ok) Desk.meet(Media(m.raw.with("is_favourite" to liked))) else liked = !liked }
                    }
                }
            }
            val kept = Saved.has("anime:$id")
            Clear(!shown) { RoundButton(if (kept) R.drawable.ic_bookmark_check else R.drawable.ic_bookmark, if (kept) "Take it off Saved" else "Save", tint = tint) { Core.scope.launch { Saved.toggle(Anime.saved(m)) } } }
            Clear(!shown) { RoundButton(R.drawable.ic_share, "Share", tint = tint) { Window.share("https://anilist.co/anime/$id", m.title) } }
        }
    }
}

/** On or off your favourites at AniList. */
internal fun favourite(kind: String, id: Long, name: String, on: Boolean, done: (Boolean) -> Unit) = Core.scope.launch {
    try {
        AniList.post("/anime/favourite", "kind" to kind, "id" to id)
        Say.it(if (on) "$name is a favourite" else "$name isn't a favourite any more")
        done(true)
    } catch (e: Exception) {
        Say.failed(e)
        done(false)
    }
}.let {}

@Composable
private fun Head(m: Media, w: Where, high: androidx.compose.ui.unit.Dp, drift: () -> Float) {
    val bg = ink.bg
    val wide = m.banner.ifEmpty { m.large }
    Box(Modifier.fillMaxWidth()) {
        Box(Modifier.fillMaxWidth().height(high + statusHeight()).graphicsLayer { translationY = drift() }.melt(0.6f)) {
            Picture(wide, Modifier.fillMaxSize().press { Viewer.show(wide, m.title) }, RoundedCornerShape(0.dp), align = if (m.banner.isEmpty()) Alignment.TopCenter else Alignment.Center, ground = m.tint ?: ink.sunken)
            Box(Modifier.fillMaxSize().background(Brush.verticalGradient(0f to Color(0x66000000), 0.4f to Color.Transparent)))
        }
        Row(Modifier.fillMaxWidth().padding(start = Gap.edge, end = Gap.edge, top = high + statusHeight() - 74.dp), Arrangement.spacedBy(18.dp), Alignment.Bottom) {
            Cover(m, Modifier.width(116.dp).shadow(12.dp, Sleeve).background(bg).press(Sleeve) { Viewer.show(m.large, m.title) }, large = true)
            Column(Modifier.weight(1f), Arrangement.spacedBy(6.dp)) {
                Kicker(listOf(m.whenOut, Terms.status(m.status)).filter { it.isNotEmpty() }.joinToString("  ·  "), lines = 2)
                Title(m.title, Type.h2.copy(fontSize = 26.sp, lineHeight = 31.sp), lines = 4)
                Facts(*m.facts.toTypedArray(), m.studio, lines = 2)
            }
        }
    }
}

/** What you do here: go on, and where you are with it. */
@Composable
private fun Doing(m: Media, w: Where) = Column(Modifier.padding(horizontal = Gap.edge).padding(top = 20.dp), Arrangement.spacedBy(14.dp)) {
    val k = Desk.mine[m.id]
    val again = w.next == 0 && w.watched > 0 && w.watched >= w.aired && w.aired > 0
    Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
        when {
            w.next > 0 -> Button(if (w.part > 0) (if (w.total == 1) "Resume" else "Resume episode ${w.next}") else if (w.total == 1) "Play" else "Play episode ${w.next}", Modifier.weight(1f), R.drawable.ic_play_fill) { Desk.next(m) }
            again && k?.status == "COMPLETED" -> Button("Watch it again", Modifier.weight(1f), R.drawable.ic_rotate_ccw, Kind.Line) { Desk.play(m, 1) }
            else -> Column(Modifier.weight(1f).padding(vertical = 6.dp)) {
                Text(w.words(m), style = Type.strong)
                if (w.airsAt > 0) Text(Fmt.until(w.airsAt).replaceFirstChar(Char::uppercase), color = ink.ink3, style = Type.small)
            }
        }
        if (AniList.connected) {
            if (k == null) RoundButton(R.drawable.ic_bookmark_plus, "Put it on your plan", kind = Kind.Line, size = 48.dp) { Desk.status(m, "PLANNING") }
            else if (w.bump && w.next > 0) RoundButton(R.drawable.ic_check, "Mark episode ${w.next} as seen", kind = Kind.Line, size = 48.dp) { Desk.bump(m, 1) }
        }
    }
    if (w.part > 0) Text("${Fmt.left(w.long - w.at)}, until ${Fmt.clock(Fmt.now() + (w.long - w.at).toLong())}", color = ink.ink3, style = Type.small)
    if (k != null || w.seen > 0) Row(Modifier.fillMaxWidth().border(1.dp, ink.rule, RoundedCornerShape(Round.l)).background(ink.panel, RoundedCornerShape(Round.l)).padding(start = 16.dp, end = 6.dp, top = 12.dp, bottom = 12.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
        Column(Modifier.weight(1f), Arrangement.spacedBy(7.dp)) {
            val score = Terms.score(AniList.me?.format ?: "", k?.score ?: 0.0)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(if (k != null) Terms.shelf(k.status) else "Seen here", style = Type.strong)
                Text("${w.seen}" + if (w.total > 0) " of ${w.total}" else "", color = ink.ink2, style = Type.small)
                if (score.isNotEmpty()) {
                    Glyph(R.drawable.ic_star_fill, 12.dp, ink.gold)
                    Text(score, color = ink.ink2, style = Type.small)
                }
            }
            Tape(w)
            val dates = if (k == null) "" else listOf(k.raw.s("started_at").let { if (it.isEmpty()) "" else "Started ${Terms.date(it)}" }, k.raw.s("completed_at").let { if (it.isEmpty()) "" else "finished ${Terms.date(it)}" }, k.raw.int("repeat").let { if (it == 0) "" else if (it == 1) "seen twice" else "seen ${it + 1} times" }).filter { it.isNotEmpty() }.joinToString(", ")
            if (dates.isNotEmpty()) Text(dates.replaceFirstChar(Char::uppercase), color = ink.ink3, style = Type.tiny)
        }
        if (k != null) Button("Edit", kind = Kind.Quiet, small = true, icon = R.drawable.ic_pencil) { Nav.open("title-mark:${m.id}") }
    }
}

// ── episodes ────────────────────────────────────────────────────────────────

private const val SHEET = 50

private fun LazyListScope.episodes(e: Entry, m: Media, w: Where) {
    val known = Desk.found[m.id]
    item("epstate") {
        val going = Desk.finding.containsKey(m.id)
        val lost = Desk.lost[m.id]
        val now = Set.audioOf(m.id)
        Column(Modifier.padding(horizontal = Gap.edge).padding(top = 14.dp, bottom = 6.dp), Arrangement.spacedBy(12.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    when {
                        going -> "Finding where they play"
                        w.left > 1 && w.status != "COMPLETED" -> "${w.left} you haven't seen, ${Fmt.span(w.left * w.each * 60.0)}"
                        w.left == 1 && w.status != "COMPLETED" -> "One you haven't seen"
                        w.aired > 0 -> Fmt.many(w.aired, "episode")
                        else -> "None are out yet"
                    }, Modifier.weight(1f), ink.ink2, style = Type.small,
                )
                if (going) Turning(16.dp)
            }
            if (lost != null && !going) Trouble(lost) { Core.scope.launch { runCatching { Desk.episodes(m, true) } } }
            Row(Modifier.horizontalScroll(rememberScrollState()), Arrangement.spacedBy(8.dp)) {
                Chip("Subtitled", now == "sub") { Set.audioOf(m.id, "sub") }
                Chip("Dubbed", now == "dub") { Set.audioOf(m.id, "dub") }
            }
        }
    }
    item("eps") { Eps(e, m, w, known) }
}

@Composable
private fun Eps(e: Entry, m: Media, w: Where, known: List<Ep>?) {
    val listed = e.load("listing ${m.whole}") { Desk.listing(m) }.value
    val eps = known ?: listed ?: emptyList()
    val byN = eps.associateBy { it.n }
    val count = maxOf(eps.lastOrNull()?.n ?: 0, if (w.airsAt > 0) w.airs else 0)
    val mine = if (w.next > 0) w.next else w.watched.coerceAtLeast(1)
    var page by rememberSaveable { mutableIntStateOf(-1) }
    val at = if (count <= SHEET) 0 else if (page >= 0) page else (mine - 1) / SHEET
    var held by remember { mutableStateOf<Int?>(null) }
    Column {
        if (count > SHEET) {
            val scroll = rememberScrollState()
            Row(Modifier.horizontalScroll(scroll).padding(horizontal = Gap.edge, vertical = 6.dp), Arrangement.spacedBy(8.dp)) {
                for (i in 0..(count - 1) / SHEET) Chip("${i * SHEET + 1}–${minOf((i + 1) * SHEET, count)}", i == at) { page = i }
            }
        }
        val here = at * SHEET + 1..minOf((at + 1) * SHEET, count)
        for (n in here) EpRow(m, w, byN[n], n, mine, known == null || byN[n]?.key?.isNotEmpty() == true) { held = n }
    }
    held?.let { n -> EpSheet(m, w, n) { held = null } }
}

@Composable
private fun EpRow(m: Media, w: Where, ep: Ep?, n: Int, mine: Int, there: Boolean, hold: () -> Unit) {
    val seen = w.saw(n)
    val aired = n <= w.aired || w.aired == 0 && ep?.key?.isNotEmpty() == true
    val veiled = Set.veil && n > mine && !w.saw(n)
    // those ahead of you have only their number, and are small
    val wide = ep?.still?.isNotEmpty() == true && !veiled
    val p = Places["anime:${m.id}:$n"]?.takeIf { !seen && it.part > 0.02f && !it.done }
    val playing = Engine.now?.id == "anime:${m.id}:$n"
    Row(
        Modifier.fillMaxWidth().press(on = aired, long = hold) { if (playing) tubcal.player.Stage.open() else Desk.play(m, n) }.padding(horizontal = Gap.edge, vertical = 8.dp).dim(!aired, 0.55f),
        Arrangement.spacedBy(14.dp), Alignment.CenterVertically,
    ) {
        val still = ep?.still.orEmpty()
        Box(Modifier.width(if (wide) 118.dp else 66.dp).aspectRatio(if (wide) 16f / 9f else 1.35f)) {
            if (wide) Picture(still, Modifier.fillMaxSize(), Sleeve) else Box(Modifier.fillMaxSize().background(ink.sunken, Sleeve).border(1.dp, ink.rule, Sleeve), Alignment.Center) { Text("$n", color = if (n == w.next) ink.ink2 else ink.ink4, style = Type.figure) }
            if (seen) Box(Modifier.align(Alignment.BottomEnd).padding(5.dp).background(Color(0xB3000000), CircleShape).padding(5.dp)) { Glyph(R.drawable.ic_check, 11.dp, Color(0xFFC9D3B6), label = "Seen") }
            if (p != null) Progress(p.part, Modifier.align(Alignment.BottomStart).padding(horizontal = 5.dp, vertical = 5.dp))
        }
        Column(Modifier.weight(1f), Arrangement.spacedBy(3.dp)) {
            val name = if (veiled) "" else ep?.title.orEmpty()
            if (playing || n == w.next || name.isNotEmpty()) Kicker(if (playing) "Playing" else if (n == w.next) "Next" else "Episode $n", color = if (playing || n == w.next) ink.shu else ink.ink3)
            Title(name.ifEmpty { "Episode $n" }, Type.title.copy(fontSize = 15.5.sp, lineHeight = 20.sp), if (seen) ink.ink2 else ink.ink, lines = 2)
            val note = when {
                !aired && n == w.airs && w.airsAt > 0 -> "Airs ${Terms.airs(w.airsAt)}"
                !aired -> "Not out yet"
                p != null -> Fmt.left(p.duration - p.position)
                !there -> "No source has it yet"
                else -> ""
            }
            if (note.isNotEmpty()) Text(note, color = ink.ink3, style = Type.tiny)
        }
    }
}

@Composable
private fun EpSheet(m: Media, w: Where, n: Int, away: () -> Unit) = Sheet(away) { close ->
    SheetTitle("Episode $n", m.title)
    val p = Places["anime:${m.id}:$n"]
    if (p != null && p.part > 0.02f && !p.done) Line("Go on from ${Fmt.clockOf(p.position)}", R.drawable.ic_play) { close { Desk.play(m, n) } }
    Line("Play from the start", R.drawable.ic_rotate_ccw) { close { Desk.play(m, n, 0.0) } }
    if (AniList.connected) {
        if (n > w.watched) Line(if (n == w.watched + 1) "I've seen this one" else "I've seen up to here", R.drawable.ic_check_check) { close { Desk.change(m, "Seen up to episode $n", "progress" to n, "status" to if (n == m.episodes) "COMPLETED" else if (w.status.isEmpty() || w.status == "PLANNING") "CURRENT" else w.status) } }
        else Line("I haven't seen this one", R.drawable.ic_undo_2, if (n < w.watched) "Nor those after it" else "") { close { Desk.change(m, "Back to episode $n", "progress" to n - 1, "status" to if (w.status == "COMPLETED") "CURRENT" else w.status) } }
    }
    if (p != null) Line("Forget where I was in it", R.drawable.ic_x) { close { Places.drop(p.id) } }
}

// ── about ───────────────────────────────────────────────────────────────────

private fun LazyListScope.about(m: Media) {
    item("words") {
        val words by produceState("", m.raw.s("description")) { value = if (m.raw.s("description").isEmpty()) "" else Lib.ask("plain", "text" to m.raw.s("description")).text() }
        var whole by rememberSaveable { mutableStateOf(false) }
        if (words.isNotEmpty()) Text(
            words, Modifier.press { whole = !whole }.padding(horizontal = Gap.edge, vertical = 18.dp), ink.ink, style = Type.reading.copy(fontSize = 16.5.sp, lineHeight = 26.sp), maxLines = if (whole) Int.MAX_VALUE else 9, overflow = TextOverflow.Ellipsis,
        )
    }
    item("tags") {
        FlowRow(Modifier.padding(horizontal = Gap.edge), Arrangement.spacedBy(8.dp), Arrangement.spacedBy(8.dp)) {
            m.genres.forEach { g -> Tag(g) { Nav.open("anime-browse:genres=$g") } }
            m.raw.list("tags").objs().filter { it.int("rank") >= 60 }.take(8).forEach { t -> Tag(t.s("name"), "${t.int("rank")}%") { Nav.open("anime-browse:tags=${t.s("name")}") } }
        }
    }
    val rel = m.raw.list("relations").objs().filter { it.obj("media").s("type") == "ANIME" && it.obj("media").s("format") != "MUSIC" && it.s("relation") !in setOf("ADAPTATION", "SOURCE", "OTHER") }
    if (rel.isNotEmpty()) {
        item("relh") { Heading("Belongs with it") }
        item("rel") {
            val order = listOf("PREQUEL", "SEQUEL", "PARENT", "SIDE_STORY", "SPIN_OFF")
            val words = rel.associate { it.obj("media").i("id") to Terms.relation(it.s("relation")) }
            Covers(rel.sortedBy { r -> order.indexOf(r.s("relation")).let { if (it < 0) 9 else it } }.map { Media(it.obj("media")) }, note = { listOf(words[it.id] ?: "", it.year?.toString() ?: "").filter(String::isNotEmpty).joinToString(" · ") })
        }
    }
    val read = m.raw.list("relations").objs().filter { it.obj("media").s("type") == "MANGA" && it.s("relation") in setOf("ADAPTATION", "SOURCE") }
    if (read.isNotEmpty() && Modules.has("read")) item("read") {
        Column {
            Heading("What it was made from")
            read.take(3).forEach { r -> val b = r.obj("media"); Line(b.s("title"), R.drawable.ic_book_open, "Read it in Tubcal") { Nav.open("book:anilist:${b.s("id")}") } }
        }
    }
    val like = m.raw.list("recommendations").objs().map { Media(it.obj("media")) }.filter { it.id > 0 }
    if (like.isNotEmpty()) {
        item("likeh") { Heading("People who liked it liked") }
        item("like") { Covers(like.take(20)) }
    }
    item("facts") {
        Column {
            Heading("Its record")
            fun date(k: String) = m.raw.s(k)
            Fact("Format", Terms.format(m.format))
            Fact("Episodes", if (m.episodes > 0) "${m.episodes}" + (if (m.minutes > 0) ", ${m.minutes} min each" else "") else "")
            Fact("Aired", when {
                date("start_date").isEmpty() -> ""
                date("end_date").isEmpty() -> "From ${Terms.date(date("start_date"))}"
                date("end_date") == date("start_date") -> Terms.date(date("start_date"))
                else -> "${Terms.date(date("start_date"))} to ${Terms.date(date("end_date"))}"
            })
            m.raw.list("studio_refs").objs().take(3).forEachIndexed { i, s -> Fact(if (i == 0) "Studio" else "", s.s("name")) { Nav.open("studio:${s.s("id")}") } }
            Fact("Source", Terms.plain(m.raw.s("source")))
            Fact("Mean score", if (m.score > 0) "${m.score}%" else "")
            Fact("On lists", m.raw.i("popularity")?.takeIf { it > 0 }?.let(Fmt::grouped) ?: "")
            Fact("Favourite of", m.raw.i("favourites")?.takeIf { it > 0 }?.let { Fmt.many(it, "person", "people") } ?: "")
            Fact("Romaji", m.raw.s("title_romaji").takeIf { it != m.title } ?: "")
            Fact("Original", m.raw.s("title_native"))
            m.raw.list("rankings").objs().filter { it.b("allTime") }.take(2).forEach { r -> Fact(if (r.s("type") == "RATED") "Rated" else "Popular", "Number ${r.int("rank")} of all time") }
            m.raw.list("streams").objs().take(4).forEachIndexed { i, s -> Fact(if (i == 0) "Officially on" else "", s.s("site")) { Window.web(s.s("url")) } }
            val trailer = m.raw.obj("trailer")
            if (trailer.s("site") == "youtube" && trailer.s("id").isNotEmpty()) Fact("Trailer", "Watch it") {
                val url = "https://www.youtube.com/watch?v=${trailer.s("id")}"
                if (!Modules.openSaved(of("id" to "yt:${trailer.s("id")}", "platform" to "youtube", "title" to "${m.title}, the trailer", "url" to url))) Window.web(url)
            }
            Fact("On AniList", "anilist.co/anime/${m.id}") { Window.web("https://anilist.co/anime/${m.id}") }
        }
    }
}

@Composable
internal fun Fact(label: String, value: String, does: (() -> Unit)? = null) {
    if (value.isEmpty()) return
    Row(Modifier.fillMaxWidth().then(if (does != null) Modifier.press(does = does) else Modifier).padding(horizontal = Gap.edge, vertical = 8.dp), Arrangement.spacedBy(14.dp)) {
        Text(label, Modifier.width(104.dp), ink.ink3, style = Type.small)
        Title(value, Type.small.copy(fontSize = 14.5.sp), modifier = Modifier.weight(1f), lines = 4)
        if (does != null) Glyph(R.drawable.ic_chevron_right, 15.dp, ink.ink3)
    }
}

// ── cast ────────────────────────────────────────────────────────────────────

private fun LazyListScope.cast(m: Media) {
    val all = m.raw.list("characters").objs()
    if (all.isEmpty()) return item("nocast") { if (m.whole) Text("AniList doesn't list anyone yet.", Modifier.padding(Gap.edge), ink.ink3, style = Type.small) else Breathing("", Modifier.padding(Gap.edge)) }
    val lang = if (Set.audioOf(m.id) == "dub") "English" else "Japanese"
    items(all.sortedBy { if (it.s("role") == "MAIN") 0 else 1 }.take(16), { "c${it.s("id")}" }) { c -> Role(c, lang) }
    item("allcast") { Button("Everyone in it and behind it", Modifier.padding(horizontal = Gap.edge, vertical = 14.dp), kind = Kind.Line, small = true) { Nav.open("title-cast:${m.id}") } }
}

/** A character and whoever speaks for them, face to face. */
@Composable
private fun Role(c: JsonObject, lang: String) {
    val v = c.list("voices").objs().let { l -> l.firstOrNull { it.s("language") == lang } ?: l.firstOrNull() }
    Row(Modifier.fillMaxWidth().padding(horizontal = Gap.edge, vertical = 6.dp).height(IntrinsicSize.Min), Arrangement.spacedBy(10.dp)) {
        Row(Modifier.weight(1f).press(Sleeve) { Nav.open("character:${c.s("id")}") }, Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
            Picture(c.s("image"), Modifier.width(50.dp).aspectRatio(0.76f), Sleeve, align = Alignment.TopCenter)
            Column(Modifier.weight(1f)) {
                Text(c.s("name"), style = Type.small.copy(fontWeight = FontWeight.W600), maxLines = 2)
                Text(Terms.plain(c.s("role")), color = ink.ink3, style = Type.tiny)
            }
        }
        if (v != null) Row(Modifier.weight(1f).press(Sleeve) { Nav.open("person:${v.s("id")}") }, Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
            Column(Modifier.weight(1f), horizontalAlignment = Alignment.End) {
                Text(v.s("name"), style = Type.small.copy(fontWeight = FontWeight.W600), maxLines = 2, textAlign = androidx.compose.ui.text.style.TextAlign.End)
                Text(v.s("language"), color = ink.ink3, style = Type.tiny)
            }
            Picture(v.s("image"), Modifier.width(50.dp).aspectRatio(0.76f), Sleeve, align = Alignment.TopCenter)
        }
    }
}

@Composable
fun CastPage(e: Entry) {
    val id = e.arg.toLongOrNull() ?: return
    val l = e.load { Desk.whole(id) }
    val crew = e.load("crew") { AniList.get("/anime/crew/$id").list("staff").objs() }
    val langs = l.value?.raw?.list("characters")?.objs().orEmpty().flatMap { c -> c.list("voices").objs().map { it.s("language") } }.filter { it.isNotEmpty() }.distinct()
    var lang by rememberSaveable { mutableStateOf(if (Set.audioOf(id) == "dub") "English" else "Japanese") }
    Page("Cast and staff") {
        val m = l.value ?: return@Page Await(l)
        Flow(null) {
            item { Title(m.title, Type.h2, modifier = Modifier.padding(horizontal = Gap.edge).padding(top = 18.dp, bottom = 12.dp)) }
            if (langs.size > 1) item { Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = Gap.edge).padding(bottom = 10.dp), Arrangement.spacedBy(8.dp)) { langs.forEach { x -> Chip(x, x == lang) { lang = x } } } }
            items(m.raw.list("characters").objs()) { c -> Role(c, lang) }
            item { Heading("Behind it") }
            if (crew.value == null) item { Await(crew, "") }
            items(crew.value.orEmpty()) { s ->
                Row(Modifier.fillMaxWidth().press { Nav.open("person:${s.s("id")}") }.padding(horizontal = Gap.edge, vertical = 9.dp)) {
                    Text(s.s("name"), Modifier.weight(1f), style = Type.strong, maxLines = 2)
                    Text(s.s("role"), Modifier.weight(1f), ink.ink3, style = Type.small, maxLines = 3)
                }
            }
        }
    }
}

// ── the order to watch it in ────────────────────────────────────────────────

private fun LazyListScope.order(s: Series, here: Long) {
    if (s.titles.size == 1 && !s.busy) item("alone") { Text("AniList knows of nothing before or after it.", Modifier.padding(Gap.edge), ink.ink3, style = Type.small) }
    items(s.titles, { "o${it.id}" }) { m0 ->
        val m = Desk.media(m0.id) ?: m0
        val on = m.id == here
        val last = s.titles.last().id == m0.id
        val first = s.titles.first().id == m0.id
        val c = ink
        val seen = Desk.mine[m.id]?.status == "COMPLETED"
        Row(Modifier.fillMaxWidth().press(on = !on) { Nav.open("title:${m.id}") }.drawBehind {
            // the line they hang on, and a knot for each
            val x = Gap.edge.toPx() + 7.dp.toPx()
            val y = 34.dp.toPx()
            drawLine(c.ruleStrong, Offset(x, if (first) y else 0f), Offset(x, if (last && !s.busy) y else size.height), 1.dp.toPx())
            drawCircle(c.bg, 7.dp.toPx(), Offset(x, y))
            drawCircle(if (on) c.shu else if (seen) c.ink2 else c.ruleStrong, 5.dp.toPx(), Offset(x, y))
        }.padding(start = Gap.edge + 30.dp, end = Gap.edge, top = 10.dp, bottom = 10.dp), Arrangement.spacedBy(14.dp)) {
            Cover(m, Modifier.width(62.dp)) { Yours(m) }
            Column(Modifier.weight(1f).padding(top = 2.dp), Arrangement.spacedBy(4.dp)) {
                val d = m.raw.s("start_date")
                Kicker(if (m.raw.b("start_exact") && d.isNotEmpty()) Fmt.dayMonth(LocalDate.parse(d)) + " " + d.take(4) else m.whenOut.ifEmpty { "Date not known" }, color = if (on) ink.shu else ink.ink3)
                Title(m.title, lines = 3)
                Facts(*m.facts.toTypedArray(), lines = 2)
                if (on) Text("You're here", color = ink.ink3, style = Type.tiny)
            }
        }
    }
    if (s.busy) item("ob") { Breathing("Following it both ways", Modifier.padding(Gap.edge)) }
    if (s.trouble != null) item("ot") { Trouble(s.trouble!!, Modifier.padding(Gap.edge), does = { s.go() }) }
}

// ── talk ────────────────────────────────────────────────────────────────────

private fun LazyListScope.talk(p: Pages<Thread>, m: Media) {
    if (AniList.connected) item("start") { Button("Start a discussion", Modifier.padding(horizontal = Gap.edge).padding(top = 16.dp), icon = R.drawable.ic_square_pen, kind = Kind.Line, small = true) { Nav.open("anime-write:thread:${m.id}") } }
    items(p.items, { "t${it.id}" }) { ThreadRow(it, tagged = false) }
    item("talkend") {
        when {
            p.trouble != null -> Trouble(p.trouble!!, Modifier.padding(Gap.edge), does = p::more)
            p.busy -> Breathing("", Modifier.padding(Gap.edge))
            p.items.isEmpty() -> Text("Nobody has started one yet.", Modifier.padding(Gap.edge), ink.ink3, style = Type.small)
            !p.ended -> Button("More", Modifier.padding(horizontal = Gap.edge, vertical = 12.dp), kind = Kind.Line, small = true) { p.more() }
        }
    }
}

// ── your mark on it ─────────────────────────────────────────────────────────

/** Everything AniList keeps of you and a title. Nothing changes until Save. */
@Composable
fun MarkPage(e: Entry) {
    val id = e.arg.toLongOrNull() ?: return
    val m = Desk.media(id) ?: e.load { Desk.whole(id) }.value ?: return Page("Your list") { Breathing("", Modifier.padding(Gap.edge)) }
    val k = Desk.mine[id]
    val me = AniList.me
    val format = me?.format ?: "POINT_10"
    var status by rememberSaveable { mutableStateOf(k?.status ?: "CURRENT") }
    var progress by rememberSaveable { mutableIntStateOf(k?.progress ?: 0) }
    var score by rememberSaveable { mutableDoubleStateOf(k?.score ?: 0.0) }
    var repeat by rememberSaveable { mutableIntStateOf(k?.raw?.int("repeat") ?: 0) }
    var started by rememberSaveable { mutableStateOf(k?.raw?.s("started_at") ?: "") }
    var ended by rememberSaveable { mutableStateOf(k?.raw?.s("completed_at") ?: "") }
    var notes by rememberSaveable { mutableStateOf(k?.raw?.s("notes") ?: "") }
    var private by rememberSaveable { mutableStateOf(k?.raw?.b("private") ?: false) }
    var hidden by rememberSaveable { mutableStateOf(k?.raw?.b("hidden") ?: false) }
    var lists by rememberSaveable { mutableStateOf(k?.raw?.list("custom_lists")?.texts() ?: emptyList()) }
    val parts = me?.all?.list("advanced_scoring")?.texts().orEmpty()
    var marks by rememberSaveable { mutableStateOf(parts.map { k?.raw?.obj("advanced_scores")?.f(it) ?: 0.0 }) }
    val now = buildList<Pair<String, Any?>> {
        if (k == null || status != k.status) add("status" to status)
        if (progress != (k?.progress ?: 0)) add("progress" to progress)
        if (score != (k?.score ?: 0.0)) add("score" to score)
        if (repeat != (k?.raw?.int("repeat") ?: 0)) add("repeat" to repeat)
        if (started != (k?.raw?.s("started_at") ?: "")) add("started_at" to started)
        if (ended != (k?.raw?.s("completed_at") ?: "")) add("completed_at" to ended)
        if (notes != (k?.raw?.s("notes") ?: "")) add("notes" to notes)
        if (private != (k?.raw?.b("private") ?: false)) add("private" to private)
        if (hidden != (k?.raw?.b("hidden") ?: false)) add("hidden" to hidden)
        if (lists.toSet() != (k?.raw?.list("custom_lists")?.texts() ?: emptyList()).toSet()) add("custom_lists" to lists)
        if (marks != parts.map { k?.raw?.obj("advanced_scores")?.f(it) ?: 0.0 }) add("advanced_scores" to of(*parts.zip(marks).toTypedArray()))
    }
    var leaving by remember { mutableStateOf(false) }
    var removing by remember { mutableStateOf(false) }
    BackHandler(now.isNotEmpty() && k != null) { leaving = true }
    Page(if (k == null) "Add to your list" else "Your list", actions = {
        Button("Save", Modifier.padding(end = 8.dp), on = now.isNotEmpty(), small = true, caps = false) {
            Desk.change(m, if (k == null) "${m.title} is on your list" else "Saved", *now.toTypedArray())
            Nav.back()
        }
    }) {
        Flow(null) {
            item {
                Row(Modifier.padding(horizontal = Gap.edge).padding(top = 18.dp, bottom = 4.dp), Arrangement.spacedBy(16.dp), Alignment.CenterVertically) {
                    Cover(m, Modifier.width(64.dp))
                    Column(Modifier.weight(1f), Arrangement.spacedBy(4.dp)) {
                        Title(m.title, Type.h3, lines = 3)
                        Facts(*m.facts.toTypedArray(), lines = 2)
                    }
                }
            }
            item {
                Heading("Shelf")
                FlowRow(Modifier.padding(horizontal = Gap.edge), Arrangement.spacedBy(8.dp), Arrangement.spacedBy(8.dp)) {
                    Terms.shelves.forEach { (s, name) ->
                        Chip(name, status == s) {
                            status = s
                            if (s == "COMPLETED") {
                                if (m.episodes > 0) progress = m.episodes
                                if (ended.isEmpty()) ended = LocalDate.now().toString()
                            }
                            if (s == "CURRENT" && started.isEmpty()) started = LocalDate.now().toString()
                            if (s == "REPEATING" && k?.status == "COMPLETED") progress = 0
                        }
                    }
                }
            }
            if (m.format != "MOVIE" || m.episodes != 1) item {
                Heading("Episodes seen")
                Count(progress, m.episodes.takeIf { it > 0 }) { progress = it }
            }
            item {
                Heading("Your score", note = Terms.score(format, score).ifEmpty { "None yet" })
                Score(format, score) { score = it }
            }
            if (parts.isNotEmpty()) item {
                Heading("Part by part", note = "AniList works your score out from these")
                parts.forEachIndexed { i, p ->
                    Slide(p, marks.getOrElse(i) { 0.0 }.toFloat(), 0f..(if (format == "POINT_100") 100f else 10f), if (format == "POINT_10_DECIMAL") 0.1f else 1f, { if (it <= 0f) "None" else Terms.score(if (format == "POINT_10_DECIMAL") format else "POINT_100", it.toDouble()) }) { v ->
                        marks = marks.toMutableList().also { it[i] = Math.round(v * 10) / 10.0 }
                        val given = marks.filter { it > 0 }
                        if (given.isNotEmpty()) score = Math.round(given.average() * 10) / 10.0
                    }
                }
            }
            item {
                Heading("When")
                DateLine("Started", started) { started = it }
                DateLine("Finished", ended) { ended = it }
                Row(Modifier.padding(horizontal = Gap.edge, vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text("Seen again", Modifier.weight(1f), style = Type.body)
                    Steps(repeat, null) { repeat = it }
                }
            }
            item {
                Heading("Notes")
                Field(notes, { notes = it }, Modifier.padding(horizontal = Gap.edge), hint = "Only as private as your list is", lines = 4)
            }
            val custom = me?.all?.list("custom_lists")?.texts().orEmpty()
            if (custom.isNotEmpty()) item {
                Heading("Your own lists")
                FlowRow(Modifier.padding(horizontal = Gap.edge), Arrangement.spacedBy(8.dp), Arrangement.spacedBy(8.dp)) { custom.forEach { c -> Chip(c, c in lists) { lists = if (c in lists) lists - c else lists + c } } }
            }
            item {
                Group("Who sees it") {
                    Switch("Private", "Nobody but you sees it on your list.", private) { private = it }
                    Switch("Only on your own lists", "It isn't shown on the shelf it's on.", hidden) { hidden = it }
                }
            }
            if (k != null) item { Button("Take it off your list", Modifier.padding(horizontal = Gap.edge, vertical = 24.dp), kind = Kind.Danger, caps = false) { removing = true } }
        }
    }
    if (leaving) Sure("Leave without saving?", "What you changed here goes back to how it was.", "Leave", { leaving = false }, danger = false) { Nav.back() }
    if (removing) Sure("Take ${m.title} off your list?", "Your score, notes and dates for it go too.", "Take it off", { removing = false }) {
        Desk.remove(m)
        Nav.back()
    }
}

/** A number with a step to each side. */
@Composable
private fun Steps(n: Int, most: Int?, change: (Int) -> Unit) = Row(verticalAlignment = Alignment.CenterVertically) {
    RoundButton(R.drawable.ic_minus, "One less", on = n > 0) { change(n - 1) }
    Text("$n", Modifier.widthIn(min = 34.dp), style = Type.h3, textAlign = androidx.compose.ui.text.style.TextAlign.Center)
    RoundButton(R.drawable.ic_plus, "One more", on = most == null || n < most) { change(n + 1) }
}

@Composable
private fun Count(n: Int, of: Int?, change: (Int) -> Unit) = Row(Modifier.padding(horizontal = Gap.edge), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
    RoundButton(R.drawable.ic_minus, "One less", kind = Kind.Line, size = 48.dp, on = n > 0) { change(n - 1) }
    Field("$n", { v -> change((v.filter(Char::isDigit).take(5).toIntOrNull() ?: 0).let { if (of != null) it.coerceAtMost(of) else it }) }, Modifier.width(96.dp), type = KeyboardType.Number)
    if (of != null) Text("of $of", color = ink.ink2, style = Type.body)
    Spacer(Modifier.weight(1f))
    RoundButton(R.drawable.ic_plus, "One more", kind = Kind.Line, size = 48.dp, on = of == null || n < of) { change(n + 1) }
}

/** Your score, the way your account writes it. */
@Composable
internal fun Score(format: String, v: Double, change: (Double) -> Unit) = when (format) {
    "POINT_3" -> Row(Modifier.padding(horizontal = Gap.edge), Arrangement.spacedBy(8.dp)) { listOf("Not for me", "Fine", "Loved it").forEachIndexed { i, s -> Chip(s, v.toInt() == i + 1) { change(if (v.toInt() == i + 1) 0.0 else i + 1.0) } } }
    "POINT_5" -> Row(Modifier.padding(horizontal = 10.dp)) { (1..5).forEach { n -> RoundButton(if (n <= v) R.drawable.ic_star_fill else R.drawable.ic_star, "$n of 5", tint = if (n <= v) ink.gold else ink.ink4, size = 52.dp, glyph = 26.dp) { change(if (v.toInt() == n) 0.0 else n.toDouble()) } } }
    "POINT_10" -> Row(Modifier.fillMaxWidth().padding(horizontal = Gap.edge), Arrangement.spacedBy(4.dp)) {
        (1..10).forEach { n ->
            val on = n <= v
            Box(Modifier.weight(1f).height(46.dp).background(if (on) ink.paper else ink.sunken, RoundedCornerShape(5.dp)).press(RoundedCornerShape(5.dp), label = "$n of 10") { change(if (v.toInt() == n) 0.0 else n.toDouble()) }, Alignment.Center) { Text("$n", color = if (on) ink.paperInk else ink.ink3, style = Type.small.copy(fontWeight = FontWeight.W600)) }
        }
    }
    else -> Slide("", v.toFloat(), 0f..(if (format == "POINT_100") 100f else 10f), if (format == "POINT_100") 1f else 0.1f, { if (it <= 0) "None" else Terms.score(format, it.toDouble()) }) { change(Math.round(it * 10) / 10.0) }
}

@OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)
@Composable
private fun DateLine(name: String, d: String, change: (String) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Row(Modifier.fillMaxWidth().press { open = true }.padding(start = Gap.edge, end = 8.dp).height(50.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(name, Modifier.weight(1f), style = Type.body)
        Text(if (d.isEmpty()) "Not set" else Terms.date(d), color = if (d.isEmpty()) ink.ink3 else ink.ink, style = Type.body)
        if (d.isNotEmpty()) RoundButton(R.drawable.ic_x, "No date", glyph = 15.dp) { change("") } else Spacer(Modifier.width(12.dp))
    }
    if (open) {
        val s = androidx.compose.material3.rememberDatePickerState((runCatching { LocalDate.parse(d) }.getOrNull() ?: LocalDate.now()).toEpochDay() * 86400_000)
        androidx.compose.material3.DatePickerDialog({ open = false }, confirmButton = {
            Button("Set", kind = Kind.Quiet, small = true) {
                s.selectedDateMillis?.let { change(LocalDate.ofEpochDay(it / 86400_000).toString()) }
                open = false
            }
        }, dismissButton = { Button("Not now", kind = Kind.Quiet, small = true) { open = false } }) { androidx.compose.material3.DatePicker(s, title = null) }
    }
}

// ── under the picture while an episode plays ────────────────────────────────

@Composable
internal fun Beside(p: Episode) {
    val m = p.media
    val w = Desk.where(m)
    val eps = Desk.found[m.id].orEmpty()
    val state = rememberLazyListState(if (p.n > 3 && eps.isNotEmpty()) p.n - 1 else 0)
    Flow(null, state = state) {
        item("what") {
            Column(Modifier.padding(horizontal = Gap.edge).padding(top = 16.dp, bottom = 10.dp), Arrangement.spacedBy(8.dp)) {
                Title(if (m.format == "MOVIE") m.title else p.title, Type.h3, lines = 3)
                Row(Modifier.press {
                    tubcal.player.Stage.down()
                    Nav.open("title:${m.id}")
                }.padding(vertical = 4.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                    Cover(m, Modifier.width(38.dp))
                    Column(Modifier.weight(1f)) {
                        Title(m.title, lines = 1)
                        Text(if (w.total > 0) "Episode ${p.n} of ${w.total}" else "Episode ${p.n}", color = ink.ink3, style = Type.small)
                    }
                    Glyph(R.drawable.ic_chevron_right, 16.dp, ink.ink3)
                }
                Tape(w)
            }
        }
        items(eps, { it.n }) { ep ->
            val on = ep.n == p.n
            val veiled = Set.veil && ep.n > maxOf(w.next, p.n)
            val aired = ep.key.isNotEmpty()
            Row(Modifier.fillMaxWidth().background(if (on) ink.panel2 else Color.Transparent).press(on = aired && !on) { Engine.play(Episode(m, ep.n, p.voice)) }.padding(horizontal = Gap.edge, vertical = 11.dp).dim(!aired), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
                Text("${ep.n}", Modifier.width(34.dp), if (on) ink.shu else ink.ink3, style = Type.h3.copy(fontSize = 18.sp))
                Title(if (veiled || ep.title.isEmpty()) "Episode ${ep.n}" else ep.title, Type.title.copy(fontSize = 15.5.sp, lineHeight = 20.sp), if (w.saw(ep.n) && !on) ink.ink3 else ink.ink, Modifier.weight(1f))
                val pl = Places["anime:${m.id}:${ep.n}"]
                if (on) Text("Playing", color = ink.shu, style = Type.tiny) else if (w.saw(ep.n)) Glyph(R.drawable.ic_check, 14.dp, ink.moss, label = "Seen") else if (pl != null && !pl.done) Text(Fmt.left(pl.duration - pl.position), color = ink.ink3, style = Type.tiny)
            }
        }
    }
}
