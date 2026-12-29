package tubcal.films

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable
import java.time.LocalDate
import kotlin.math.absoluteValue
import tubcal.R
import tubcal.core.Core
import tubcal.core.Entry
import tubcal.core.Fmt
import tubcal.core.Nav
import tubcal.pages.RoomHead
import tubcal.ui.Breathing
import tubcal.ui.Button
import tubcal.ui.Chip
import tubcal.ui.Empty
import tubcal.ui.Facts
import tubcal.ui.Flow
import tubcal.ui.Gap
import tubcal.ui.Ghost
import tubcal.ui.Glyph
import tubcal.ui.Kicker
import tubcal.ui.Kind
import tubcal.ui.RoomPage
import tubcal.ui.RoundButton
import tubcal.ui.Tab
import tubcal.ui.Title
import tubcal.ui.Trouble
import tubcal.ui.Type
import tubcal.ui.ink
import tubcal.ui.press

@OptIn(ExperimentalFoundationApi::class)
@Composable
fun Room(e: Entry) {
    val tabs = listOf(Tab("Tonight"), Tab("Calendar"), Tab("Decades"), Tab("Your films"))
    RoomPage(e, "Films", "", tabs, actions = { RoundButton(R.drawable.ic_search, "Find films, people and series") { Nav.open("films-find") } }) { tab ->
        when (tab) {
            0 -> TonightPage()
            1 -> CalendarPage(e)
            2 -> DecadesPage(e)
            else -> YourFilms(e)
        }
    }
}

// ── tonight ─────────────────────────────────────────────────────────────────

@Composable
private fun TonightPage() {
    val p = Tonight.page
    LaunchedEffect(Unit) { Core.scope.launch { Tonight.look(false) } }
    Flow(null, busy = Tonight.busy, again = { Core.scope.launch { Tonight.look(true) } }) {
        if (p == null || p.features.isEmpty() && Tonight.busy) item("wait") {
            Column(Modifier.padding(Gap.edge), Arrangement.spacedBy(14.dp)) {
                Ghost(Modifier.fillMaxWidth().aspectRatio(2f), Square)
                Ghost(Modifier.fillMaxWidth(0.7f).height(34.dp), Square)
                Ghost(Modifier.fillMaxWidth().height(170.dp), Square)
            }
        }
        if (Tonight.trouble.isNotEmpty()) item("bad") { Trouble(Tonight.trouble, Modifier.padding(Gap.edge)) { Core.scope.launch { Tonight.look(true) } } }
        if (p == null) return@Flow
        if (p.features.isNotEmpty()) item("feature") { Feature(p) }
        shelf("going", "Going on", p.going.filter { it.id in Mine.places }) { Fmt.left(it.left) }
        shelf("listed", "Your watchlist", p.listed.filter { it.id in Mine.listed && it.id !in Mine.watched })
        shelf("yours", "From your folders", p.yours)
        if (p.free.isNotEmpty()) {
            shelf("free", "Free to watch", p.free, "In the public domain, or given to everyone by their makers. The Internet Archive has a copy.")
        } else if (Tonight.freeing) item("freeing") {
            Part("Free to watch")
            Breathing("Looking up which films may be shown freely", Modifier.padding(horizontal = Gap.edge))
        }
        shelf("lately", p.lately_title, p.lately)
        if (p.chart.isNotEmpty()) {
            item("charth") { Part("Most read about this week", "By how often their Wikipedia articles were opened.") }
            item("chart") { Shelf(p.chart, true) }
        }
    }
}

private fun LazyListScope.shelf(key: String, title: String, films: List<Film>, words: String = "", note: (Film) -> String = { it.note }) {
    if (films.isEmpty()) return
    item("$key-h") { Part(title, words) }
    item(key) { Shelf(films, note = note) }
}

/** The films for tonight, one at a time: a still as wide as a cinema's screen, and a ticket that says when it would end. */
@Composable
private fun Feature(p: Tonight.Page) {
    val pager = rememberPagerState { p.features.size }
    val f = p.features[pager.currentPage.coerceAtMost(p.features.size - 1)]
    Column {
        HorizontalPager(pager, key = { p.features.getOrNull(it)?.id ?: it }) { i ->
            val x = p.features[i]
            Frame(x.still.ifEmpty { if (x.poster.isEmpty()) "" else "wide:${x.poster}" }, Modifier.fillMaxWidth().aspectRatio(1.85f).press { Nav.open("film:${x.id}") }, RoundedCornerShape(0.dp))
        }
        Row(Modifier.fillMaxWidth().padding(horizontal = Gap.edge).padding(top = 16.dp), Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
            Kicker(if (p.own) "Tonight, from your watchlist" else "Tonight", Modifier.weight(1f))
            if (p.features.size > 1) repeat(p.features.size) { i ->
                val near = (1f - ((pager.currentPage - i) + pager.currentPageOffsetFraction).absoluteValue).coerceIn(0f, 1f)
                Box(Modifier.size(width = (6 + 10 * near).dp, height = 6.dp).background(if (near > 0.5f) ink.ink else ink.ruleStrong, CircleShape))
            }
        }
        Column(Modifier.fillMaxWidth().press { Nav.open("film:${f.id}") }.padding(horizontal = Gap.edge).padding(top = 8.dp, bottom = 18.dp), Arrangement.spacedBy(8.dp)) {
            Title(f.title, Type.h1.copy(fontSize = 33.sp, lineHeight = 39.sp), lines = 3)
            if (f.caps.isNotEmpty()) Caps(f.caps)
            if (f.with.isNotEmpty()) Text("With ${f.with}", color = ink.ink2, style = lead)
            if (f.words.isNotEmpty()) Text(f.words, color = ink.ink2, style = Type.body, maxLines = 4, overflow = TextOverflow.Ellipsis)
        }
        val part = Mine.places[f.id] ?: 0f
        Ticket(Modifier.padding(horizontal = Gap.edge), foot = {
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
                if (f.plays) TicketButton(if (part > 0) "Resume" else "Play", R.drawable.ic_play_fill, Modifier.weight(1f)) { Films.resume(f) }
                else TicketButton("Open the film", null, Modifier.weight(1f)) { Nav.open("film:${f.id}") }
                val on = f.id in Mine.listed
                TicketRound(if (on) R.drawable.ic_bookmark_fill else R.drawable.ic_bookmark_plus, if (on) "Take it off your watchlist" else "Put it on your watchlist") { Mine.list(f.id, f.title) }
            }
        }) {
            Caps(if (f.minutes <= 0) "How long it runs" else if (part > 0) "Go on now, and it ends at" else "Start now, and it ends at", color = ink.paperInk2)
            Text(f.ends.ifEmpty { "Not known" }, color = ink.paperInk, style = Type.figure.copy(fontSize = if (f.ends.length > 6) 32.sp else 44.sp, lineHeight = 50.sp))
            Reel(f.minutes, part, ink.paperInk, ink.paperRule)
            if (f.minutes > 0) Text(if (part > 0) (if (f.left < f.minutes * 60) "${Fmt.left(f.left)} of ${Fmt.span(f.minutes * 60.0)}" else Fmt.left(f.left)) else Fmt.span(f.minutes * 60.0), color = ink.paperInk2, style = Type.small)
        }
    }
}

/** On the Today page. */
@Composable
internal fun Slip(f: Film, own: Boolean) {
    RoomHead("films", if (own) "From your watchlist" else "")
    Row(Modifier.fillMaxWidth().press { Nav.open("film:${f.id}") }.padding(horizontal = Gap.edge, vertical = 4.dp), Arrangement.spacedBy(16.dp)) {
        tubcal.ui.Picture(f.poster, Modifier.width(92.dp).aspectRatio(2f / 3f), Square)
        Column(Modifier.weight(1f).padding(top = 2.dp), Arrangement.spacedBy(6.dp)) {
            Title(f.title, Type.h3, lines = 3)
            Caps(f.caps, lines = 2)
            if (f.words.isNotEmpty()) Text(f.words, color = ink.ink2, style = Type.small, maxLines = 3, overflow = TextOverflow.Ellipsis)
            if (f.ends.isNotEmpty()) Text("Start now, and it ends at ${f.ends}", color = ink.ink3, style = Type.small)
        }
    }
}

// ── the calendar ────────────────────────────────────────────────────────────

@Serializable
private data class Day(val day: Int, val weekday: String, val month: String, val today: Boolean = false, val past: Boolean = false, val films: List<Film> = emptyList())

@Serializable
private data class Weeks(val span: String, val place: String, val days: List<Day>)

@Composable
private fun CalendarPage(e: Entry) {
    var at by rememberSaveable { mutableIntStateOf(0) }
    val l = e.load("cal $at ${Set.anywhere}") { Lib.here("calendar", "offset" to at, "anywhere" to Set.anywhere).to<Weeks>() }
    val w = l.value
    Flow(null, busy = l.busy, again = l::again) {
        item("head") {
            Column(Modifier.padding(start = Gap.edge, end = 10.dp, top = 16.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
                        Caps(if (at == 0) "These two weeks" else if (at == 1) "The two weeks after" else if (at == -1) "The two weeks before" else "Two weeks")
                        Text(w?.span ?: " ", color = ink.ink, style = Type.h3)
                    }
                    RoundButton(R.drawable.ic_chevron_left, "Two weeks back") { at-- }
                    if (at != 0) RoundButton(R.drawable.ic_calendar_check, "Today") { at = 0 }
                    RoundButton(R.drawable.ic_chevron_right, "Two weeks on") { at++ }
                }
                Row(Modifier.padding(top = 10.dp, bottom = 4.dp), Arrangement.spacedBy(8.dp)) {
                    Chip(w?.place?.takeIf { it.isNotEmpty() }?.replaceFirstChar { it.uppercase() } ?: "Where you are", !Set.anywhere) { Set.anywhere = false }
                    Chip("Anywhere", Set.anywhere) { Set.anywhere = true }
                }
            }
        }
        if (w == null) item("wait") { if (l.trouble != null) Trouble(l.trouble!!, Modifier.padding(Gap.edge), does = l::again) else Breathing("Asking Wikidata", Modifier.padding(Gap.edge)) }
        else if (w.days.isEmpty()) item("none") {
            Empty("Nothing written down", if (Set.anywhere) "Wikidata has no release dates in these two weeks." else "Wikidata has no release dates for ${w.place} in these two weeks. It may have some for other places.", R.drawable.ic_calendar, action = if (Set.anywhere) "" else "Look anywhere") { Set.anywhere = true }
        }
        w?.days?.forEach { d ->
            item("d${d.day}${d.month}") {
                Row(Modifier.padding(horizontal = Gap.edge).padding(top = 24.dp, bottom = 4.dp).graphicsLayer { alpha = if (d.past) 0.6f else 1f }, Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                    Text("${d.day}", color = if (d.today) ink.shu else ink.ink, style = Type.figure)
                    Column {
                        Text(if (d.today) "Today" else d.weekday, color = ink.ink, style = Type.small.copy(fontWeight = FontWeight.W600))
                        Caps(d.month)
                    }
                }
            }
            items(d.films, { "${d.month}${d.day} ${it.id}" }) { FilmRow(it) }
        }
    }
}

// ── the decades ─────────────────────────────────────────────────────────────

@Composable
private fun DecadesPage(e: Entry) {
    val now = LocalDate.now().year / 10 * 10
    Flow(null) {
        item("words") { Text("The best known of each decade. Open one to look through all of it, a year at a time if you like.", Modifier.padding(horizontal = Gap.edge).padding(top = 18.dp), ink.ink3, style = Type.small) }
        items((now downTo 1890 step 10).toList(), { it }) { d ->
            // each is asked for when it comes in sight
            val l = e.load("decade $d") { Lib.here("years", "decade" to d, "sort" to "known", "from" to 0).let { it.to<Slice>() }.items.filter { f -> f.poster.isNotEmpty() }.take(12) }
            Column {
                Part("${d}s", more = "All of it") { Nav.open("films-years:$d") }
                val films = l.value
                when {
                    films == null && l.trouble != null -> Trouble(l.trouble!!, Modifier.padding(horizontal = Gap.edge), does = l::again)
                    films == null -> Row(Modifier.padding(horizontal = Gap.edge), Arrangement.spacedBy(16.dp)) { repeat(3) { Ghost(Modifier.width(104.dp).aspectRatio(2f / 3f), Square) } }
                    films.isEmpty() -> Text("Wikipedia has no pictures for these.", Modifier.padding(horizontal = Gap.edge), ink.ink3, style = Type.small)
                    else -> Shelf(films, wide = 104.dp)
                }
            }
        }
    }
}

@Serializable
internal data class Slice(val items: List<Film> = emptyList(), val next: Long? = null, val whole: Long = 0)

// ── your films ──────────────────────────────────────────────────────────────

@Serializable
private data class Line(val at: Long, val again: Boolean = false, val film: Film)

@Serializable
private data class Filed(val path: String, val words: String = "", val title: String = "", val film: Film? = null)

@Serializable
private data class Bar(val name: String, val n: Int)

@Serializable
private data class Numbers(
    val films: Int = 0, val again: Int = 0, val hours: Long = 0, val average: Double = 0.0, val decades: List<Bar> = emptyList(), val kinds: List<Bar> = emptyList(),
    val makers: List<Bar> = emptyList(), val months: List<Bar> = emptyList(), val ratings: List<Bar> = emptyList(),
)

@Composable
private fun YourFilms(e: Entry) {
    val which = Set.list
    val turn = Mine.turn
    val films = e.load("list $which $turn") { if (which in setOf("watchlist", "favourites", "rated")) Lib.ask("list", "which" to which).to<List<Film>>() else emptyList() }
    val diary = e.load("diary $which $turn") { if (which == "diary") Lib.ask("list", "which" to "diary").to<List<Line>>() else emptyList() }
    val files = e.load("files $which $turn ${Tonight.page?.yours?.size}") { if (which == "files") Lib.ask("list", "which" to "files").to<List<Filed>>() else emptyList() }
    val numbers = e.load("numbers $which $turn") { if (which == "numbers") Lib.ask("numbers").to<Numbers>() else Numbers() }
    // while the next copy of a list is read, the one before stays
    var shown by remember(which) { mutableStateOf<List<Film>?>(null) }
    films.value?.let { shown = it }
    Flow(null) {
        item("which") {
            Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = Gap.edge).padding(top = 16.dp, bottom = 10.dp), Arrangement.spacedBy(8.dp)) {
                listOf("watchlist" to "Watchlist", "diary" to "Diary", "rated" to "Rated", "favourites" to "Favourites", "numbers" to "In numbers", "files" to "Your files").forEach { (k, n) ->
                    Chip(n, which == k, note = if (k == "watchlist" && Mine.listed.isNotEmpty()) "${Mine.listed.size}" else "") { Set.list = k }
                }
            }
        }
        when (which) {
            "diary" -> diary.value?.let { all ->
                if (all.isEmpty()) item("none") { Empty("Your diary is empty", "A film goes in once you've watched most of it here, or when you mark it as watched on its page.", R.drawable.ic_book_open) }
                all.groupBy { Fmt.day(it.at).withDayOfMonth(1) }.forEach { (month, lines) ->
                    item("m$month") {
                        Row(Modifier.fillMaxWidth().padding(horizontal = Gap.edge).padding(top = 22.dp, bottom = 6.dp), verticalAlignment = Alignment.Bottom) {
                            Text(month.format(java.time.format.DateTimeFormatter.ofPattern("MMMM yyyy", java.util.Locale.UK)), Modifier.weight(1f), ink.ink, style = Type.h3)
                            Text(Fmt.many(lines.size, "film"), color = ink.ink3, style = Type.small)
                        }
                    }
                    items(lines, { "${it.film.id} ${it.at}" }) { l ->
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Text("${Fmt.day(l.at).dayOfMonth}", Modifier.padding(start = Gap.edge).width(34.dp), ink.ink2, style = Type.h3)
                            Box(Modifier.weight(1f)) { FilmRow(l.film, if (l.again) "Seen again" else "") { Mine.stars[l.film.id]?.let { Stars(it, 11.dp) } } }
                        }
                    }
                }
            }
            "numbers" -> numbers.value?.let { n -> if (n.films == 0) item("none") { Empty("Nothing to count yet", "Once there are films in your diary, their hours, decades and kinds are added up here.", R.drawable.ic_chart_bar) } else item("n") { InNumbers(n) } }
            "files" -> files.value?.let { all ->
                if (all.isEmpty()) item("none") {
                    Empty("No film files yet", "Give Tubcal a folder with your own films, on this phone or its card. Each is matched to its film by the title and year in its name.", R.drawable.ic_folder, action = "Choose a folder") { Folders.add() }
                }
                items(all, { it.path }) { f ->
                    if (f.film != null) FilmRow(f.film, f.words)
                    else Row(Modifier.fillMaxWidth().press { Nav.open("films-find:${f.title}") }.padding(horizontal = Gap.edge, vertical = 12.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
                        Box(Modifier.width(46.dp).aspectRatio(2f / 3f).background(ink.sunken, Square), Alignment.Center) { Glyph(R.drawable.ic_film, 18.dp, ink.ink3) }
                        Column(Modifier.weight(1f)) {
                            Text(f.title.ifEmpty { "A film of yours" }, style = Type.strong, maxLines = 2)
                            Text("Wikipedia doesn't know it by this name", color = ink.ink3, style = Type.small)
                        }
                    }
                }
                if (all.isNotEmpty()) item("more") { Button("Another folder", Modifier.padding(Gap.edge), R.drawable.ic_folder, Kind.Line, caps = false) { Folders.add() } }
            }
            else -> {
                val all = shown
                if (all == null) item("wait") { Breathing("", Modifier.padding(Gap.edge)) }
                else if (all.isEmpty()) item("none") {
                    when (which) {
                        "rated" -> Empty("Nothing rated yet", "A film's page has five stars for it.", R.drawable.ic_star)
                        "favourites" -> Empty("No favourites yet", "Press the heart on a film's page.", R.drawable.ic_heart)
                        else -> Empty("Your watchlist is empty", "Hold a poster anywhere to put it here, or press the bookmark with the plus on its page.", R.drawable.ic_bookmark, action = "Find a film") { Nav.open("films-find") }
                    }
                } else items(all.chunked(3), { r -> r.joinToString { "${it.id}" } }) { row ->
                    Row(Modifier.padding(horizontal = Gap.edge).padding(top = 14.dp), Arrangement.spacedBy(14.dp)) {
                        row.forEach { f -> Sleeve(f, Modifier.weight(1f), note = if (which == "rated") starred(Mine.stars[f.id] ?: 0.0) else "") }
                        repeat(3 - row.size) { Box(Modifier.weight(1f)) }
                    }
                }
            }
        }
    }
}

@Composable
private fun InNumbers(n: Numbers) = Column {
    Row(Modifier.fillMaxWidth().padding(horizontal = Gap.edge).padding(top = 12.dp), Arrangement.spacedBy(12.dp)) {
        listOf(
            Fmt.grouped(n.films.toLong()) to (if (n.films == 1) "film" else "films"), Fmt.grouped(n.hours) to (if (n.hours == 1L) "hour" else "hours"),
            (if (n.average > 0) "%.1f".format(java.util.Locale.UK, n.average / 2) else "0") to "stars, on average",
        ).forEachIndexed { i, (v, w) ->
            if (i < 2 || n.average > 0) Column(Modifier.weight(1f)) {
                Text(v, color = ink.ink, style = Type.figure.copy(fontSize = 36.sp, lineHeight = 42.sp))
                Facts(w)
            }
        }
    }
    Columns("Month by month", n.months)
    if (n.ratings.any { it.n > 0 }) Columns("Your ratings, in half stars", n.ratings)
    if (n.decades.size > 1) Bars("Decades", n.decades)
    Bars("Kinds", n.kinds)
    Bars("Directors you came back to", n.makers)
    if (n.again > 0) Text("${Fmt.many(n.again, "time")} you watched one again.", Modifier.padding(horizontal = Gap.edge).padding(top = 20.dp), ink.ink3, style = Type.small)
}

/** Upright bars side by side, each with its count over it. */
@Composable
private fun Columns(title: String, bars: List<Bar>) {
    Part(title)
    val most = bars.maxOfOrNull { it.n }?.coerceAtLeast(1) ?: return
    Row(Modifier.fillMaxWidth().height(118.dp).padding(horizontal = Gap.edge), Arrangement.spacedBy(5.dp), Alignment.Bottom) {
        bars.forEach { b ->
            Column(Modifier.weight(1f), Arrangement.spacedBy(5.dp), Alignment.CenterHorizontally) {
                Text(if (b.n > 0) "${b.n}" else "", color = ink.ink2, style = Type.tiny, maxLines = 1)
                Box(Modifier.fillMaxWidth().height((2 + 66f * b.n / most).dp).background(if (b.n > 0) ink.ink2 else ink.rule, RoundedCornerShape(topStart = 2.dp, topEnd = 2.dp)))
                Text(b.name, color = ink.ink3, style = Type.tiny.copy(fontSize = 10.sp), maxLines = 1, softWrap = false)
            }
        }
    }
}

@Composable
private fun Bars(title: String, bars: List<Bar>) {
    if (bars.isEmpty()) return
    Part(title)
    val most = bars.maxOf { it.n }.coerceAtLeast(1)
    Column(Modifier.padding(horizontal = Gap.edge), Arrangement.spacedBy(9.dp)) {
        bars.forEach { b ->
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(b.name, Modifier.width(124.dp), ink.ink, style = Type.small, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Box(Modifier.weight(1f)) { Box(Modifier.fillMaxWidth((b.n.toFloat() / most).coerceAtLeast(0.01f)).height(8.dp).background(ink.ink2, RoundedCornerShape(topEnd = 2.dp, bottomEnd = 2.dp))) }
                Text("${b.n}", Modifier.padding(start = 10.dp).width(28.dp), ink.ink3, style = Type.small)
            }
        }
    }
}
