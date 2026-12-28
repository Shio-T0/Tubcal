package tubcal.films

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.DatePicker
import androidx.compose.material3.DatePickerDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.SelectableDates
import androidx.compose.material3.Text
import androidx.compose.material3.rememberDatePickerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableDoubleStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.time.Instant
import kotlinx.serialization.Serializable
import java.time.LocalDate
import java.time.ZoneOffset
import tubcal.R
import tubcal.core.of
import tubcal.core.Entry
import tubcal.core.Fmt
import tubcal.core.Load
import tubcal.core.Modules
import tubcal.core.Nav
import tubcal.core.Saved
import tubcal.core.b
import tubcal.core.list
import tubcal.core.obj
import tubcal.core.text
import tubcal.core.texts
import tubcal.player.Engine
import tubcal.ui.Breathing
import tubcal.ui.Button
import tubcal.ui.Clear
import tubcal.ui.Face
import tubcal.ui.Facts
import tubcal.ui.Flow
import tubcal.ui.Gap
import tubcal.ui.Glyph
import tubcal.ui.Kind
import tubcal.ui.Line
import tubcal.ui.Page
import tubcal.ui.Picture
import tubcal.ui.RoundButton
import tubcal.ui.Rule
import tubcal.ui.Sheet
import tubcal.ui.SheetTitle
import tubcal.ui.Stage
import tubcal.ui.Title
import tubcal.ui.TopBar
import tubcal.ui.Trouble
import tubcal.ui.Type
import tubcal.ui.Shot
import tubcal.ui.Viewer
import tubcal.ui.Window
import tubcal.ui.ink
import tubcal.ui.melt
import tubcal.ui.press
import tubcal.ui.scrolled
import tubcal.ui.statusHeight

/** Everything a film's page asks for: the record first, then what takes longer. */
private class Pages(e: Entry, val id: Long) {
    val about: Load<Details> = e.load("about") { Lib.here("page", "id" to id).to<Details>().also { Mine.lay() } }
    private val real get() = about.value?.real ?: id
    val pictures = e.load("pictures") {
        while (about.value == null && about.trouble == null) kotlinx.coroutines.delay(60)
        val r = Lib.ask("pictures", "id" to id)
        r.obj("faces").mapValues { it.value.text() } to r.list("stills").texts()
    }
    val copy = e.load("copy") {
        while (about.value == null && about.trouble == null) kotlinx.coroutines.delay(60)
        Lib.ask("free_copy", "id" to id).let { if (it is kotlinx.serialization.json.JsonObject) it.to<Copy>() else null } to Unit
    }
    val like = e.load("like") {
        while (about.value == null && about.trouble == null) kotlinx.coroutines.delay(60)
        Lib.ask("like", "id" to real).to<List<Film>>()
    }
    val streams = Asked(e)

    /** The add-on is asked only when you want to watch. */
    inner class Asked(private val e: Entry) {
        var load by mutableStateOf<Load<List<Offer>>?>(null)
        fun go() {
            load = Load(e.scope) { Lib.ask("streams", "id" to id).to() }
        }
    }
}

@Composable
fun FilmPage(e: Entry) {
    val id = e.arg.toLongOrNull() ?: return
    val p = e.keep("page") { Pages(e, id) }
    val first = e.load("first") { Lib.ask("film", "id" to id).obj("film").to<Film>() }
    val you = e.load("you ${Mine.turn}") { Lib.ask("you", "id" to id).to<You>() }
    var yours by remember { mutableStateOf(You()) }
    you.value?.let { yours = it }
    val d = p.about.value
    val f = d?.film ?: first.value ?: Film(id)
    val state = rememberLazyListState()
    var rating by remember { mutableStateOf(false) }
    var diary by remember { mutableStateOf(false) }
    val high = 236.dp
    val stills = p.pictures.value?.second.orEmpty()
    val faces = p.pictures.value?.first.orEmpty()
    Box(Modifier.fillMaxSize()) {
        Flow(null, state = state) {
            item("top") {
                val wide = f.still.ifEmpty { stills.firstOrNull() ?: "" }.ifEmpty { d?.wide ?: "" }.ifEmpty { if (f.poster.isEmpty()) "" else "wide:${f.poster}" }
                Box(Modifier.fillMaxWidth()) {
                    Box(Modifier.fillMaxWidth().height(high + statusHeight()).graphicsLayer { translationY = if (state.firstVisibleItemIndex == 0) state.firstVisibleItemScrollOffset * 0.35f else 0f }.melt(0.64f)) {
                        Frame(wide, Modifier.fillMaxSize().press { if (stills.isNotEmpty()) Viewer.show(stills.map { Shot(it, f.title) }) }, RoundedCornerShape(0.dp))
                        Box(Modifier.fillMaxSize().background(Brush.verticalGradient(0f to Color(0x66000000), 0.4f to Color.Transparent)))
                    }
                    Row(Modifier.fillMaxWidth().padding(start = Gap.edge, end = Gap.edge, top = high + statusHeight() - 62.dp), Arrangement.spacedBy(18.dp), Alignment.Bottom) {
                        Picture(
                            f.poster, Modifier.width(112.dp).aspectRatio(2f / 3f).shadow(10.dp, Square).background(Stage.back).press { if (f.poster.isNotEmpty()) Viewer.show(f.poster, f.title) }, Square,
                        )
                        Column(Modifier.weight(1f).padding(bottom = 2.dp), Arrangement.spacedBy(6.dp)) {
                            Caps(d?.kicker?.ifEmpty { f.caps } ?: f.caps, lines = 3)
                            Title(f.title.ifEmpty { " " }, Type.h2.copy(fontSize = 28.sp, lineHeight = 33.sp), lines = 4)
                            if (d != null && d.original.isNotEmpty() && d.original != f.title) Title(d.original, Type.small, ink.ink3)
                        }
                    }
                }
            }
            if (d == null) {
                item("wait") { if (p.about.trouble != null) Trouble(p.about.trouble!!, Modifier.padding(Gap.edge), does = p.about::again) else Breathing("Reading its record", Modifier.padding(horizontal = Gap.edge, vertical = 28.dp)) }
                return@Flow
            }
            item("by") {
                val by = listOf(if (d.directed.isNotEmpty()) "Directed by ${d.directed}" else "", if (d.with.isNotEmpty()) "with ${d.with}" else "").filter { it.isNotEmpty() }.joinToString(", ").replaceFirstChar { it.uppercase() }
                if (by.isNotEmpty()) Text("$by.", Modifier.padding(horizontal = Gap.edge).padding(top = 20.dp), ink.ink2, style = lead)
            }
            item("ticket") { Stub(p, d, yours, { rating = true }, { diary = true }) }
            if (d.overview.isNotEmpty()) item("overview") {
                Column(Modifier.padding(horizontal = Gap.edge).padding(top = 26.dp), Arrangement.spacedBy(12.dp)) {
                    Text(d.overview, color = ink.ink, style = Type.reading.copy(fontSize = 17.sp, lineHeight = 27.sp))
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        if (d.story.isNotEmpty()) Button("The whole story", kind = Kind.Line, small = true) { Nav.open("film-story:$id:story") }
                        if (d.reception.isNotEmpty() || d.scores.isNotEmpty()) Button("How it was received", kind = Kind.Line, small = true) { Nav.open("film-story:$id:reception") }
                    }
                }
            }
            if (d.cast.isNotEmpty()) {
                item("casth") { Part("Cast", more = "All") { Nav.open("film-people:$id") } }
                item("cast") {
                    LazyRow(contentPadding = PaddingValues(horizontal = Gap.edge), horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                        items(d.cast.take(16)) { x -> Actor(x, faces[x.wiki] ?: x.face) }
                    }
                }
            }
            item("watchh") { Part("Where to watch it") }
            ways(p, d, yours)
            if (d.series.isNotEmpty()) items(d.series, { "s${it.id}" }) { s -> SeriesShelf(e, s) }
            val like = p.like.value.orEmpty()
            if (like.isNotEmpty()) {
                item("likeh") { Part("Something like it") }
                item("like") { Shelf(like) }
            }
            if (stills.size > 1) {
                item("stillsh") { Part("Pictures") }
                item("stills") {
                    LazyRow(contentPadding = PaddingValues(horizontal = Gap.edge), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        itemsIndexed(stills) { i, u -> Picture(u, Modifier.height(132.dp).aspectRatio(1.5f).press { Viewer.show(stills.map { Shot(it, f.title) }, i) }, Square, ground = Stage.back) }
                    }
                }
            }
            item("facts") { Details(d) }
        }
        TopBar(f.title, scrolled(state, 60.dp, high - 70.dp), over = true) {
            val shown = scrolled(state, 60.dp, high - 70.dp) > 0.6f
            val liked = id in Mine.favourites
            Clear(!shown) { RoundButton(if (liked) R.drawable.ic_heart_fill else R.drawable.ic_heart, if (liked) "A favourite" else "Make it a favourite", tint = if (liked) (if (shown) ink.shu else Color(0xFFF0A48E)) else if (shown) null else Color.White) { Mine.favourite(id, f.title) } }
            val kept = Saved.has(Films.savedId(id))
            Clear(!shown) { RoundButton(if (kept) R.drawable.ic_bookmark_check else R.drawable.ic_bookmark, if (kept) "Take it off Saved" else "Save", tint = if (shown) null else Color.White) { Films.save(id) } }
        }
    }
    if (rating) RateSheet(f, yours.rating) { rating = false }
    if (diary) DiarySheet(f, yours.times) { diary = false }
}

/** The ticket: how long it runs, when it would end, what starts it, and what's yours about it. */
@Composable
private fun Stub(p: Pages, d: Details, y: You, rate: () -> Unit, diary: () -> Unit) {
    val f = d.film
    val part = if (y.dur > 0) (y.pos / y.dur).toFloat() else 0f
    val copy = p.copy.value?.first?.takeIf { it.rungs.isNotEmpty() }
    val own = y.files.firstOrNull()
    val on = f.id in Mine.listed
    Column(Modifier.padding(horizontal = Gap.edge).padding(top = 22.dp), Arrangement.spacedBy(12.dp)) {
        Ticket(foot = {
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
                when {
                    own != null -> TicketButton(if (part > 0) "Resume" else "Play", R.drawable.ic_play_fill, Modifier.weight(1f)) { Engine.play(Showing(f, Source.File(own))) }
                    copy != null -> TicketButton(if (part > 0) "Resume" else "Play", R.drawable.ic_play_fill, Modifier.weight(1f)) { Engine.play(Showing(f, Source.Archive(copy))) }
                    // until the Archive has answered: a button isn't to become another under your finger
                    p.copy.value == null && p.copy.trouble == null -> TicketButton("Looking for a copy", R.drawable.ic_search, Modifier.weight(1f), on = false) {}
                    d.trailer.isNotEmpty() -> TicketButton("Watch the trailer", R.drawable.ic_play_fill, Modifier.weight(1f)) { trailer(d) }
                    d.elsewhere.isNotEmpty() -> TicketButton("Look it up on JustWatch", R.drawable.ic_external_link, Modifier.weight(1f)) { Window.web(d.elsewhere) }
                }
                TicketRound(if (on) R.drawable.ic_bookmark_fill else R.drawable.ic_bookmark_plus, if (on) "Take it off your watchlist" else "Put it on your watchlist") { Mine.list(f.id, f.title) }
            }
        }) {
            Row {
                Column(Modifier.weight(1f), Arrangement.spacedBy(3.dp)) {
                    Caps("Runs", color = ink.paperInk2)
                    Text(if (f.minutes > 0) Fmt.span(f.minutes * 60.0) else "Not known", color = ink.paperInk, style = Type.figure.copy(fontSize = 25.sp))
                }
                if (y.ends.isNotEmpty()) Column(verticalArrangement = Arrangement.spacedBy(3.dp), horizontalAlignment = Alignment.End) {
                    Caps(if (part > 0) "Go on now, ends" else "Start now, ends", color = ink.paperInk2)
                    Text(y.ends, color = ink.paperInk, style = Type.figure.copy(fontSize = 25.sp))
                }
            }
            Box(Modifier.padding(vertical = 6.dp)) { Reel(f.minutes, part, ink.paperInk, ink.paperRule) }
            if (part > 0) Text("You stopped at ${Fmt.clockOf(y.pos)}, ${Fmt.ago(y.stopped)}", color = ink.paperInk2, style = Type.small)
            else if (copy != null && own == null) Text("Free from the Internet Archive. ${d.free}.", color = ink.paperInk2, style = Type.small)
        }
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Own("Your rating", Modifier.weight(1f), rate) { if (y.rating > 0) Stars(y.rating, 15.dp) else Text("Not rated", color = ink.ink2, style = Type.small) }
            Own("Your diary", Modifier.weight(1f), diary) {
                Text(if (y.times.isEmpty()) "Not watched yet" else if (y.times.size == 1) "Seen ${Fmt.date(y.times.last())}" else "Seen ${y.times.size} times", color = ink.ink2, style = Type.small, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
    }
}

/** What's yours: it opens a sheet, so nothing changes by a touch in passing. */
@Composable
private fun Own(title: String, modifier: Modifier, does: () -> Unit, content: @Composable () -> Unit) = Column(
    modifier.border(1.dp, ink.rule, RoundedCornerShape(5.dp)).press(RoundedCornerShape(5.dp), does = does).padding(horizontal = 14.dp, vertical = 12.dp).heightIn(min = 38.dp), Arrangement.spacedBy(7.dp),
) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Caps(title, Modifier.weight(1f))
        Glyph(R.drawable.ic_pencil, 12.dp, ink.ink3)
    }
    content()
}

@Composable
private fun RateSheet(f: Film, was: Double, away: () -> Unit) = Sheet(away) { close ->
    var now by remember { mutableDoubleStateOf(was) }
    SheetTitle(f.title, "Your rating")
    Column(Modifier.fillMaxWidth().padding(vertical = 14.dp), Arrangement.spacedBy(14.dp), Alignment.CenterHorizontally) {
        Stars(now, 44.dp) { now = it }
        Text(if (now > 0) starred(now) + " stars" else "Tap a star, or slide along them for halves", color = ink.ink2, style = Type.small)
    }
    Row(Modifier.padding(horizontal = Gap.edge).padding(top = 8.dp), Arrangement.spacedBy(10.dp)) {
        if (was > 0) Button("Take it back", Modifier.weight(1f), kind = Kind.Line, caps = false) { close { Mine.rate(f.id, 0.0) } }
        Button("Save", Modifier.weight(1f), on = now > 0 && now != was) { close { Mine.rate(f.id, now) } }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun DiarySheet(f: Film, times: List<Long>, away: () -> Unit) = Sheet(away) { close ->
    var other by remember { mutableStateOf(false) }
    SheetTitle(if (other) "Which day?" else f.title, if (other) "" else "Your diary")
    if (other) {
        val today = LocalDate.now()
        val state = rememberDatePickerState(today.toEpochDay() * 86_400_000, selectableDates = object : SelectableDates {
            override fun isSelectableDate(utcTimeMillis: Long) = utcTimeMillis <= today.toEpochDay() * 86_400_000
            override fun isSelectableYear(year: Int) = year <= today.year
        })
        DatePicker(state, title = null, headline = null, showModeToggle = false, colors = DatePickerDefaults.colors(containerColor = ink.surface))
        Button("Seen that day", Modifier.padding(horizontal = Gap.edge).fillMaxWidth(), on = state.selectedDateMillis != null) {
            val day = Instant.ofEpochMilli(state.selectedDateMillis!!).atZone(ZoneOffset.UTC).toLocalDate()
            close { Mine.watched(f.id, if (day == today) Fmt.now() else Fmt.time(day.atTime(21, 0))) }
        }
        return@Sheet
    }
    Line(if (times.isEmpty()) "Seen today" else "Seen again today", R.drawable.ic_check) { close { Mine.watched(f.id, Fmt.now()) } }
    Line("Seen on another day", R.drawable.ic_calendar) { other = true }
    if (times.isNotEmpty()) Rule(Modifier.padding(horizontal = Gap.edge, vertical = 8.dp))
    times.sortedDescending().forEach { t -> Line(Fmt.longDate(t), R.drawable.ic_book_open, Fmt.ago(t), end = { RoundButton(R.drawable.ic_x, "Take this day out") { close { Mine.notWatched(f.id, t) } } }) }
}

@Composable
private fun Actor(p: Person, face: String) = Column(Modifier.width(88.dp).press(Square, on = p.id > 0) { Nav.open("film-person:${p.id}") }, Arrangement.spacedBy(7.dp)) {
    Box(Modifier.fillMaxWidth().aspectRatio(0.82f).background(Stage.back, Square), Alignment.Center) {
        Text(p.name.split(' ').mapNotNull { it.firstOrNull() }.let { it.take(1) + it.drop(1).takeLast(1) }.joinToString(""), color = Stage.ink3, style = Type.h3)
        if (face.isNotEmpty()) Picture(face, Modifier.matchParentSize(), Square, align = Alignment.TopCenter)
    }
    Column {
        Text(p.name, color = ink.ink, style = Type.small.copy(fontWeight = FontWeight.W600, lineHeight = 17.sp), maxLines = 2, overflow = TextOverflow.Ellipsis)
        if (p.role.isNotEmpty()) Text(p.role, color = ink.ink3, style = Type.tiny, maxLines = 2, overflow = TextOverflow.Ellipsis)
    }
}

private fun trailer(d: Details) {
    val url = "https://www.youtube.com/watch?v=${d.trailer}"
    // its name comes along, for when YouTube won't say it
    if (!Modules.openSaved(of("id" to "yt:${d.trailer}", "platform" to "youtube", "title" to "${d.film.title}, the trailer", "url" to url))) Window.web(url)
}

/** Each way to watch it, the nearest first. */
private fun androidx.compose.foundation.lazy.LazyListScope.ways(p: Pages, d: Details, y: You) {
    val f = d.film
    items(y.files, { it.path }) { x -> Line("From your folders", R.drawable.ic_folder, x.words) { Engine.play(Showing(f, Source.File(x))) } }
    item("archive") {
        val c = p.copy.value?.first
        if (c != null && c.rungs.isNotEmpty()) Line("Free from the Internet Archive", R.drawable.ic_library, listOf(d.free, "${c.rungs.first().height}p", c.rungs.first().note).filter { it.isNotEmpty() }.joinToString(" · ")) { Engine.play(Showing(f, Source.Archive(c))) }
        else if (d.free.isNotEmpty() && p.copy.busy) Breathing("Asking the Internet Archive", Modifier.padding(horizontal = Gap.edge, vertical = 12.dp))
    }
    if (d.imdb) item("streams") {
        val l = p.streams.load
        val found = l?.value
        when {
            l == null -> Line("Ask your Stremio add-on", R.drawable.ic_layers, "It's told which film you want. Set yours in Settings, Films.") { p.streams.go() }
            found != null -> Column { found.forEachIndexed { i, s -> Line(s.title, if (s.p2p) R.drawable.ic_layers else R.drawable.ic_play, listOf(s.choice, s.note, if (s.p2p) "from other people's computers" else "").filter { it.isNotEmpty() }.joinToString(" · ")) { play(f, i, s) } } }
            l.trouble != null -> Trouble(l.trouble!!, Modifier.padding(horizontal = Gap.edge, vertical = 6.dp), "Ask again") { p.streams.go() }
            else -> Breathing("Asking the add-on", Modifier.padding(horizontal = Gap.edge, vertical = 12.dp))
        }
    }
    if (d.trailer.isNotEmpty()) item("trailer") { Line("Trailer", R.drawable.ic_circle_play, if (Modules.all.any { it.id == "videos" }) "On YouTube, in Tubcal's player" else "On YouTube") { trailer(d) } }
    if (d.elsewhere.isNotEmpty()) item("elsewhere") { Line("Look it up on JustWatch", R.drawable.ic_external_link, "It lists what streams, rents or sells it where you are") { Window.web(d.elsewhere) } }
}

private fun play(f: Film, i: Int, s: Offer) {
    if (s.p2p && Modules.all.none { it.peers != null }) return tubcal.core.Say.offer("It comes from other people's computers, which needs the P2P module", "Add it") { Nav.open("settings:modules") }
    Engine.play(Showing(f, Source.Found(i, s)))
}

@Serializable
private data class Series(val films: List<Film> = emptyList(), val span: String = "")

@Composable
private fun SeriesShelf(e: Entry, s: Named) {
    val l = e.load("series ${s.id}") { Lib.ask("series", "id" to s.id).to<Series>() }
    val films = l.value?.films.orEmpty()
    if (films.size < 2) return
    Column {
        Part(s.name, "${Fmt.many(films.size, "film")}, ${l.value?.span}", more = "All") { Nav.open("film-set:series:${s.id}") }
        Shelf(films, wide = 112.dp)
    }
}

/** What's known about it, in lines; where it can be read about; and whose words these are. */
@Composable
private fun Details(d: Details) = Column {
    Part("Details")
    // a fact with several answers has its name on the first; many of them stand side by side
    val groups = ArrayList<MutableList<Fact>>()
    d.facts.forEach { f -> if (f.label.isEmpty() && groups.isNotEmpty()) groups.last() += f else groups += mutableListOf(f) }
    groups.forEach { g ->
        if (g.size < 4 || g.any { route(it.link) == null }) g.forEach { FactLine(it) }
        else Row(Modifier.padding(horizontal = Gap.edge, vertical = 9.dp), Arrangement.spacedBy(14.dp)) {
            Text(g[0].label, Modifier.width(112.dp).padding(top = 8.dp), ink.ink3, style = Type.small)
            androidx.compose.foundation.layout.FlowRow(Modifier.weight(1f), Arrangement.spacedBy(8.dp), Arrangement.spacedBy(8.dp)) { g.forEach { x -> tubcal.ui.Chip(x.value, false) { route(x.link)?.invoke() } } }
        }
    }
    if (d.subjects.isNotEmpty()) Column(Modifier.padding(horizontal = Gap.edge).padding(top = 14.dp), Arrangement.spacedBy(8.dp)) {
        Caps("What it's about")
        androidx.compose.foundation.layout.FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            d.subjects.take(14).forEach { s -> tubcal.ui.Chip(s.name, false) { Nav.open("film-set:about:${s.id}") } }
        }
    }
    if (d.releases.isNotEmpty()) {
        var all by remember { mutableStateOf(false) }
        Part("How it came out")
        (if (all) d.releases else d.releases.take(4)).forEach { FactLine(it) }
        if (d.releases.size > 4 && !all) Button("All ${d.releases.size} days", Modifier.padding(horizontal = 12.dp), kind = Kind.Quiet, small = true) { all = true }
    }
    if (d.links.isNotEmpty()) {
        Part("Elsewhere on the web")
        d.links.forEach { x -> Line(x.label, R.drawable.ic_external_link, x.value) { Window.web(x.link) } }
    }
    Credit(d.article)
}

@Composable
internal fun Credit(article: String) = Text(
    "Facts from Wikidata. Words and pictures from Wikipedia, CC BY-SA 4.0.", Modifier.padding(horizontal = 8.dp).padding(top = 24.dp).press(Square, on = article.isNotEmpty()) { Window.web(article) }.padding(horizontal = 12.dp, vertical = 8.dp),
    ink.ink4, style = Type.tiny,
)

/** A fact, and where it leads: a page here, or nowhere. */
@Composable
private fun FactLine(f: Fact) {
    val to = route(f.link)
    Row(Modifier.fillMaxWidth().press(on = to != null) { to?.invoke() }.padding(horizontal = Gap.edge, vertical = 9.dp), Arrangement.spacedBy(14.dp)) {
        Text(f.label, Modifier.width(112.dp), ink.ink3, style = Type.small)
        Text(f.value, Modifier.weight(1f), ink.ink, style = Type.small.copy(fontSize = 14.5.sp))
        if (to != null) Glyph(R.drawable.ic_chevron_right, 15.dp, ink.ink3, Modifier.offset(y = 2.dp))
    }
}

private fun route(link: String): (() -> Unit)? = when {
    link.isEmpty() -> null
    link.startsWith("http") -> ({ Window.web(link) })
    link.startsWith("film-") || link.startsWith("film:") -> ({ Nav.open(link) })
    else -> null
}

// ── the whole cast, and the article's long parts ────────────────────────────

@Composable
fun PeoplePage(e: Entry) {
    val id = e.arg.toLongOrNull() ?: return
    val l = e.load { Lib.here("page", "id" to id).to<Details>() }
    val faces = e.load("faces") {
        while (l.value == null && l.trouble == null) kotlinx.coroutines.delay(60)
        Lib.ask("pictures", "id" to id).obj("faces").mapValues { it.value.text() }
    }.value.orEmpty()
    Page("Who made it") {
        val d = l.value ?: return@Page if (l.trouble != null) Trouble(l.trouble!!, Modifier.padding(Gap.edge), does = l::again) else Breathing("", Modifier.padding(Gap.edge))
        Flow(null) {
            item { Title(d.film.title, Type.h2, modifier = Modifier.padding(horizontal = Gap.edge).padding(top = 18.dp, bottom = 4.dp)) }
            if (d.cast.isNotEmpty()) item { Part("Cast") }
            items(d.cast) { PersonRow(it, faces[it.wiki] ?: it.face) }
            d.crew.forEach { c ->
                item { Part(c.role) }
                items(c.people) { PersonRow(it, faces[it.wiki] ?: it.face) }
            }
        }
    }
}

@Composable
internal fun PersonRow(p: Person, face: String = p.face, round: Boolean = true) = Row(
    Modifier.fillMaxWidth().press(on = p.id > 0) { Nav.open("film-person:${p.id}") }.padding(horizontal = Gap.edge, vertical = 9.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically,
) {
    if (round) Face(face, p.name, 46.dp) else Picture(face, Modifier.width(46.dp).aspectRatio(2f / 3f), Square, ground = Stage.back)
    Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
        Text(p.name, color = ink.ink, style = Type.strong, maxLines = 2)
        Facts(p.role, lines = 2)
    }
}

/** The article's own small headings stand in it as lines by themselves. */
private fun heads(l: String) = l.length < 60 && l.last().let { it.isLetterOrDigit() || it == ')' } && l.first().isUpperCase()

/** The plot, or how it was received, to read. */
@Composable
fun StoryPage(e: Entry) {
    val (id, what) = e.arg.split(':').let { (it.first().toLongOrNull() ?: return) to it.last() }
    val l = e.load { Lib.here("page", "id" to id).to<Details>() }
    Page(l.value?.film?.title ?: "") {
        val d = l.value ?: return@Page if (l.trouble != null) Trouble(l.trouble!!, Modifier.padding(Gap.edge), does = l::again) else Breathing("", Modifier.padding(Gap.edge))
        Flow(null) {
            item {
                Column(Modifier.padding(horizontal = Gap.edge).padding(top = 22.dp, bottom = 14.dp), Arrangement.spacedBy(6.dp)) {
                    Title(if (what == "story") "The whole story" else "How it was received", Type.h2)
                    if (what == "story") Text("From beginning to end, the ending included.", color = ink.ink3, style = Type.small)
                }
            }
            if (what != "story" && d.scores.isNotEmpty()) item {
                androidx.compose.foundation.layout.FlowRow(Modifier.padding(horizontal = Gap.edge).padding(bottom = 18.dp), Arrangement.spacedBy(26.dp), Arrangement.spacedBy(14.dp)) {
                    d.scores.forEach { s ->
                        Column {
                            Text(s.value, color = ink.ink, style = Type.figure)
                            Caps(s.label)
                        }
                    }
                }
            }
            items((if (what == "story") d.story else d.reception).split("\n").filter { it.isNotBlank() }) {
                if (heads(it)) Text(it, Modifier.padding(horizontal = Gap.edge).padding(top = 14.dp, bottom = 8.dp), style = Type.h3)
                else Text(it, Modifier.padding(horizontal = Gap.edge).padding(bottom = 16.dp), ink.ink, style = Type.reading)
            }
            item { Credit(d.article) }
        }
    }
}

/** Under the picture while it plays. */
@Composable
internal fun Under(s: Showing) {
    val f = s.film
    val scope = androidx.compose.runtime.rememberCoroutineScope()
    val about = remember(f.id) { Load(scope) { Lib.here("page", "id" to f.id).to<Details>() } }
    val faces = remember(f.id) { Load(scope) { while (about.value == null && about.trouble == null) kotlinx.coroutines.delay(60); Lib.ask("pictures", "id" to f.id).obj("faces").mapValues { it.value.text() } } }.value.orEmpty()
    val d = about.value
    Flow(null) {
        item {
            Column(Modifier.padding(horizontal = Gap.edge).padding(top = 18.dp), Arrangement.spacedBy(8.dp)) {
                Title(f.title, Type.h2, lines = 3)
                Caps(d?.kicker?.ifEmpty { f.caps } ?: f.caps, lines = 2)
                if (Engine.duration > 0) Text("It ends at ${Fmt.clock(Fmt.now() + ((Engine.duration - Engine.position) / tubcal.player.Set.speed).toLong())}", color = ink.ink2, style = Type.small)
            }
        }
        if (d != null) {
            item { Text(listOf(if (d.directed.isNotEmpty()) "Directed by ${d.directed}" else "", if (d.with.isNotEmpty()) "with ${d.with}" else "").filter { it.isNotEmpty() }.joinToString(", "), Modifier.padding(horizontal = Gap.edge).padding(top = 16.dp), ink.ink2, style = lead) }
            if (d.overview.isNotEmpty()) item { Text(d.overview, Modifier.padding(horizontal = Gap.edge).padding(top = 14.dp), ink.ink2, style = Type.body) }
            if (d.cast.isNotEmpty()) {
                item { Part("Cast") }
                items(d.cast.take(20)) { p ->
                    Row(Modifier.fillMaxWidth().press(on = p.id > 0) { tubcal.player.Stage.down(); Nav.open("film-person:${p.id}") }.padding(horizontal = Gap.edge, vertical = 7.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
                        Face(faces[p.wiki] ?: p.face, p.name, 40.dp)
                        Column(Modifier.weight(1f)) {
                            Text(p.name, color = ink.ink, style = Type.small.copy(fontWeight = FontWeight.W600))
                            Facts(p.role)
                        }
                    }
                }
            }
        }
        item { Button("The film's page", Modifier.padding(Gap.edge), kind = Kind.Line, caps = false) { tubcal.player.Stage.down(); Nav.open("film:${f.id}") } }
    }
}
