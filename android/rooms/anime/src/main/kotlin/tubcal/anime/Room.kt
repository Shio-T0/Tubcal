package tubcal.anime

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.time.LocalDate
import java.time.ZoneId
import kotlin.math.absoluteValue
import kotlinx.coroutines.launch
import tubcal.R
import tubcal.anilist.AniList
import tubcal.anilist.Invitation
import tubcal.core.*
import tubcal.pages.RoomHead
import tubcal.ui.*
import tubcal.ui.Trouble

@OptIn(ExperimentalFoundationApi::class)
@Composable
fun Room(e: Entry) {
    val waiting = Desk.ready().first.size
    val tabs = listOf(Tab("Watching", if (waiting > 0) "$waiting" else ""), Tab("Week"), Tab("Season"), Tab("Your list"), Tab("Browse"), Tab("Social"))
    LaunchedEffect(Unit) { Core.scope.launch { Desk.lists() } }
    RoomPage(e, "Anime", "", tabs, actions = { RoundButton(R.drawable.ic_search, "Search titles, people and studios") { Nav.open("anime-find") } }) { tab ->
        when (tab) {
            0 -> Watching()
            1 -> Week(e)
            2 -> Season(e)
            3 -> YourList(e)
            4 -> Browse(e)
            else -> SocialTab(e)
        }
    }
}

// ── watching ────────────────────────────────────────────────────────────────

@Composable
private fun Watching() {
    val (ready, dusty) = Desk.ready()
    val coming = Desk.coming()
    val planned = Desk.shelf("PLANNING")
    val plan = remember(planned) { planned.filter { it.media.status != "NOT_YET_RELEASED" }.sortedByDescending { it.created }.take(20).map { it.media } }
    val signed = AniList.connected
    // without a list, what you were watching here
    val here = if (signed) emptyList() else Places.of("anime").mapNotNull { p -> p.item.obj("extra").i("anilist_id")?.let { id -> Desk.media(id) ?: Media(of("id" to id, "title" to p.item.obj("extra").s("show"), "cover" to p.item.obj("extra").s("cover"), "cover_xl" to p.item.obj("extra").s("cover"))) } }.distinctBy { it.id }
    val season = Shelves.season
    LaunchedEffect(Unit) { season.ask() }
    val first = ready.take(3) + season.value.filter { m -> ready.none { it.id == m.id } && Desk.mine[m.id].let { it == null || it.status == "PLANNING" } }.take(if (ready.isEmpty()) 5 else 2)
    Flow(null, busy = Desk.busy || season.busy, again = {
        Core.scope.launch { Desk.lists(true) }
        Shelves.again()
    }) {
        // one item whatever is in it, or what arrives late lands above the page's top
        item("feature") {
            if (first.isNotEmpty()) Feature(first)
            else if (season.busy || Desk.busy) Ghost(Modifier.fillMaxWidth().aspectRatio(0.98f), RoundedCornerShape(0.dp))
            else Spacer(Modifier.height(1.dp))
        }
        if (Desk.trouble.isNotEmpty() || season.trouble != null && first.isEmpty()) item("bad") { Trouble(Desk.trouble.ifEmpty { season.trouble!! }, Modifier.padding(Gap.edge)) { Core.scope.launch { Desk.lists(true) }; season.ask(true) } }
        if (AniList.known && !signed) item("in") { Invitation("See your list, progress and scores here. Episodes also play without an account.", Modifier.padding(horizontal = Gap.edge).padding(top = 22.dp)) }
        if (here.isNotEmpty()) {
            item("hereh") { Heading("Continue watching") }
            items(here, { "h${it.id}" }) { m -> Going(m) }
        }
        if (ready.isNotEmpty()) {
            item("readyh") { Heading("Ready to watch", note = Fmt.span(ready.sumOf { val w = Desk.where(it); w.left * w.each } * 60.0)) }
            items(ready, { "r${it.id}" }) { m -> Going(m) }
        }
        if (coming.isNotEmpty()) {
            item("comingh") { Heading("Upcoming episodes") }
            item("coming") { Covers(coming, note = { "Episode ${it.nextEpisode}" }, foot = { Terms.airs(it.nextAt).replaceFirstChar(Char::uppercase) }) }
        }
        if (signed && Desk.listed) item("sequels") { Rack("Sequels to titles you finished", Shelves.sequels) }
        item("season") { Rack("This season", season, ranked = true) }
        item("trending") { Rack("Trending", Shelves.trending) }
        if (plan.isNotEmpty()) {
            item("planh") { Heading("Planning") }
            item("plan") { Covers(plan) }
        }
        items(Shelves.yours(), { "g$it" }) { g -> Rack("Because you watch $g", Shelves.genre(g), more = "All") { Nav.open("anime-browse:genres=$g") } }
        if (dusty.isNotEmpty()) {
            item("dustyh") { Heading("Not watched for a while") }
            items(dusty.take(8), { "d${it.id}" }) { m -> Going(m) }
        }
    }
}

@Composable
private fun Going(m: Media) = TitleLine(m, Desk.where(m).words(m), tape = true) { if (Desk.where(m).next > 0) PlayRound(m) }

/** What you'd most likely open the room for, large. */
@Composable
private fun Feature(l: List<Media>) {
    val pager = rememberPagerState { l.size }
    Column {
        HorizontalPager(pager, key = { l.getOrNull(it)?.id ?: it }) { i ->
            // the list can be shorter than the pager still thinks
            val m = l.getOrNull(i) ?: return@HorizontalPager
            val w = Desk.where(m)
            val yours = Desk.mine[m.id]?.status.let { it != null && it != "PLANNING" }
            Box(Modifier.fillMaxWidth().press { Nav.open("title:${m.id}") }) {
                val off = { ((pager.currentPage - i) + pager.currentPageOffsetFraction) }
                Picture(m.large, Modifier.fillMaxWidth().aspectRatio(0.98f).graphicsLayer { translationX = off() * size.width * 0.18f }.melt(0.36f, 0.9f), RoundedCornerShape(0.dp), align = Alignment.TopCenter)
                Column(Modifier.align(Alignment.BottomStart).padding(horizontal = Gap.edge).padding(top = 150.dp), Arrangement.spacedBy(9.dp)) {
                    val rank = Shelves.season.value.indexOfFirst { it.id == m.id }
                    Kicker(if (yours) (if (w.total > 0) "Episode ${w.next} of ${w.total}" else "Episode ${w.next}") else if (rank >= 0) "#${rank + 1} this season" else m.whenOut, color = ink.ink)
                    Title(m.title, Type.h1.copy(fontSize = 31.sp, lineHeight = 36.sp), lines = 3)
                    if (yours) Tape(w, Modifier.padding(vertical = 3.dp)) else Facts(Terms.format(m.format), m.studio, m.genres.take(2).joinToString(", "), color = ink.ink2)
                    Row(Modifier.padding(top = 3.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
                        if (w.next > 0) Button(if (w.part > 0) "Resume" else if (yours) "Play" else "Play episode 1", icon = R.drawable.ic_play_fill) { Desk.next(m) }
                        if (yours) Bump(m) else if (AniList.connected && m.id !in Desk.mine) RoundButton(R.drawable.ic_bookmark_plus, "Add to Planning", kind = Kind.Line, size = 48.dp) { Desk.status(m, "PLANNING") }
                        if (w.part > 0) Text(Fmt.left(w.long - w.at), color = ink.ink2, style = Type.small)
                        else if (yours && w.left > 1) Text("${w.left} waiting", color = ink.ink2, style = Type.small)
                    }
                }
            }
        }
        if (l.size > 1) Row(Modifier.fillMaxWidth().padding(horizontal = Gap.edge).padding(top = 18.dp), Arrangement.spacedBy(6.dp)) {
            repeat(l.size) { i ->
                val near = (1f - ((pager.currentPage - i) + pager.currentPageOffsetFraction).absoluteValue).coerceIn(0f, 1f)
                Box(Modifier.size(width = (6 + 12 * near).dp, height = 5.dp).background(if (near > 0.5f) ink.ink else ink.ruleStrong, CircleShape))
            }
        }
    }
}

// ── on the Today page ───────────────────────────────────────────────────────

@Composable
internal fun TodaySlip(ready: List<Media>, coming: List<Media>) {
    RoomHead("anime", if (ready.size > 3) "${ready.size} shows to watch" else "")
    ready.take(3).forEach { Going(it) }
    if (coming.isNotEmpty()) coming.take(3).forEach { m ->
        Row(Modifier.fillMaxWidth().press { Nav.open("title:${m.id}") }.padding(horizontal = Gap.edge, vertical = 7.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
            Text(Fmt.clock(m.nextAt), Modifier.width(52.dp), ink.mist, style = Type.strong)
            Title(m.title, modifier = Modifier.weight(1f), lines = 1)
            Text("Episode ${m.nextEpisode}", color = ink.ink3, style = Type.small)
        }
    }
}

@Composable
internal fun SeasonSlip(l: List<Media>) {
    RoomHead("anime", "This season")
    Covers(l.take(10), ranked = true, wide = 104.dp)
}

// ── the week ────────────────────────────────────────────────────────────────

private class Airing(val at: Long, val n: Int, val m: Media) {
    val day: LocalDate = Fmt.day(at)
}

private suspend fun week(): List<Airing> {
    val from = LocalDate.now().atStartOfDay(ZoneId.systemDefault())
    val v = AniList.get("/anime/schedule", "start" to from.toEpochSecond(), "end" to from.plusDays(7).toEpochSecond())
    val l = io { v.list("items").objs().map { Airing(it.i("airing_at") ?: 0, it.int("episode"), Media(it.obj("media"))) }.filter { it.m.id > 0 }.sortedBy { it.at } }
    main { Desk.meet(l.map { it.m }) }
    return l
}

/** Seven days from today, one under the other: what airs, and when. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun Week(e: Entry) {
    val l = e.load("week") { if (it) AniList.forget(); week() }
    val scope = rememberCoroutineScope()
    val state = rememberLazyListState()
    fun yours(m: Media) = Desk.mine[m.id]?.status in setOf("CURRENT", "REPEATING", "PLANNING")
    val only = Set.weekMine && AniList.connected
    val today = LocalDate.now()
    val all by remember { derivedStateOf { l.value.orEmpty().let { a -> if (Set.weekMine && AniList.connected) a.filter { yours(it.m) } else a }.groupBy { it.day } } }
    // how many of yours there are on each
    val dots by remember { derivedStateOf(structuralEqualityPolicy()) { l.value.orEmpty().filter { yours(it.m) }.groupingBy { it.day }.eachCount() } }
    val days = (0L..6L).map { today.plusDays(it) }
    var now by remember { mutableLongStateOf(Fmt.now()) }
    LaunchedEffect(Unit) { while (true) { kotlinx.coroutines.delay(30_000); now = Fmt.now() } }
    // where each day's heading stands in the list
    val heads = remember(all, l.busy) { var i = 0; days.associateWith { d -> i.also { i += 1 + maxOf(1, all[d].orEmpty().size) } } }
    val at by remember(heads) { derivedStateOf { days.lastOrNull { heads.getValue(it) <= state.firstVisibleItemIndex } ?: today } }
    // it opens where the day has got to
    var there by rememberSaveable { mutableStateOf(false) }
    LaunchedEffect(l.value != null) {
        if (there || l.value == null) return@LaunchedEffect
        there = true
        val next = all[today].orEmpty().indexOfFirst { it.at > now }
        if (next > 2) state.scrollToItem(next - 1)
    }
    Column(Modifier.fillMaxSize()) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp).padding(top = 10.dp, bottom = 8.dp), Arrangement.SpaceBetween) {
            days.forEach { d ->
                val on = d == at
                Column(
                    Modifier.weight(1f).background(if (on) ink.paper else Color.Transparent, RoundedCornerShape(Round.m)).press(RoundedCornerShape(Round.m), label = Fmt.weekday(d)) { scope.launch { state.animateScrollToItem(heads.getValue(d)) } }.padding(vertical = 7.dp),
                    Arrangement.spacedBy(1.dp), Alignment.CenterHorizontally,
                ) {
                    Text(Fmt.weekday(d).take(3).uppercase(), color = if (on) ink.paperInk2 else ink.ink3, style = Type.kicker.copy(fontSize = 9.5.sp))
                    Text("${d.dayOfMonth}", color = if (on) ink.paperInk else ink.ink, style = Type.h3.copy(fontSize = 19.sp, lineHeight = 23.sp))
                    Row(Modifier.height(5.dp), Arrangement.spacedBy(2.dp)) { repeat((dots[d] ?: 0).coerceAtMost(4)) { Dot(if (on) ink.paperInk2 else ink.shu, size = 4.dp) } }
                }
            }
        }
        if (AniList.connected) Row(Modifier.padding(horizontal = Gap.edge).padding(bottom = 4.dp), Arrangement.spacedBy(8.dp)) {
            Chip("Everything", !Set.weekMine) { Set.weekMine = false }
            Chip("On your list", Set.weekMine) { Set.weekMine = true }
        }
        Rule()
        if (l.value == null) Await(l, "Loading the schedule")
        else Flow(null, state = state, busy = l.busy, again = l::again) {
            days.forEach { d ->
                val rows = all[d].orEmpty()
                item("d$d") {
                    Row(Modifier.padding(horizontal = Gap.edge).padding(top = 22.dp, bottom = 6.dp), Arrangement.spacedBy(10.dp), Alignment.Bottom) {
                        Text(if (d == today) "Today" else Fmt.weekday(d), color = ink.ink, style = Type.h3)
                        Text(Fmt.dayMonth(d), color = ink.ink3, style = Type.small)
                    }
                }
                if (rows.isEmpty()) item("n$d") { Text(if (only) "Nothing from your list" else "Nothing scheduled", Modifier.padding(horizontal = Gap.edge, vertical = 6.dp), ink.ink4, style = Type.small) }
                items(rows, { "a${it.m.id} ${it.n} ${it.at}" }) { a ->
                    // the line that says it's now stands over the first one still to come
                    val line = d == today && a === rows.firstOrNull { it.at > now } && a !== rows.first()
                    Slot(a, now, yours(a.m), line)
                }
            }
        }
    }
}

@Composable
private fun Slot(a: Airing, now: Long, yours: Boolean, line: Boolean) {
    var held by remember { mutableStateOf(false) }
    val past = a.at < now
    val shu = ink.shu
    Row(
        Modifier.fillMaxWidth().then(if (line) Modifier.drawBehind {
            drawLine(shu, Offset(Gap.edge.toPx(), 0f), Offset(size.width, 0f), 1.dp.toPx())
            drawCircle(shu, 3.dp.toPx(), Offset(Gap.edge.toPx(), 0f))
        } else Modifier).press(long = { held = true }) { Nav.open("title:${a.m.id}") }.padding(horizontal = Gap.edge, vertical = 7.dp).graphicsLayer { alpha = if (past && !yours) 0.62f else 1f },
        Arrangement.spacedBy(14.dp), Alignment.CenterVertically,
    ) {
        Text(Fmt.clock(a.at), Modifier.width(44.dp), if (past) ink.ink3 else ink.ink, style = Type.small.copy(fontWeight = FontWeight.W600, fontSize = 14.5.sp))
        Cover(a.m, Modifier.width(38.dp))
        Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
            Title(a.m.title, Type.title.copy(fontSize = 15.5.sp, lineHeight = 20.sp, fontWeight = if (yours) FontWeight.W600 else FontWeight.W500))
            Text(listOf("Episode ${a.n}" + if (a.m.episodes > 0) " of ${a.m.episodes}" else "", a.m.studio).filter { it.isNotEmpty() }.joinToString(" · "), color = ink.ink3, style = Type.tiny, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        if (yours) Glyph(if (Desk.mine[a.m.id]?.status == "PLANNING") R.drawable.ic_bookmark_fill else R.drawable.ic_eye, 14.dp, if (past) ink.ink3 else ink.shu, label = "On your list")
    }
    if (held) Quick(a.m) { held = false }
}

// ── the season ──────────────────────────────────────────────────────────────

private val kinds = listOf("" to "Everything", "TV" to "TV", "MOVIE" to "Films", "TV_SHORT" to "Shorts", "ONA" to "Online", "OVA" to "OVA", "SPECIAL" to "Specials")

private class Months(val items: List<Media>, val left: List<Media>, val partial: Boolean)

@Composable
private fun Season(e: Entry) {
    var by by rememberSaveable { mutableIntStateOf(0) }
    val wanted = Shelves.wanted
    LaunchedEffect(wanted) {
        by = wanted ?: return@LaunchedEffect
        Shelves.wanted = null
    }
    var kind by rememberSaveable { mutableStateOf("") }
    var sort by rememberSaveable { mutableStateOf("popular") }
    val s = Terms.step(Terms.now(), by)
    val l = e.load("season $by") {
        if (it) AniList.forget()
        val v = AniList.get("/anime/season", "season" to s.first, "year" to s.second)
        io { Months(v.list("items").objs().map(::Media), v.list("leftovers").objs().map(::Media), v.b("partial")) }.also { m -> main { Desk.meet(m.items + m.left) } }
    }
    val all = l.value
    fun sorted(x: List<Media>) = x.filter { kind.isEmpty() || it.format == kind }.let {
        when (sort) {
            "score" -> it.sortedByDescending(Media::score)
            "airing" -> it.sortedBy { m -> if (m.nextAt > 0) m.nextAt else Long.MAX_VALUE }
            "title" -> it.sortedBy { m -> m.title.lowercase() }
            else -> it.sortedByDescending { m -> m.raw.i("popularity") ?: 0 }
        }
    }
    val rows = remember(all, kind, sort) { sorted(all?.items.orEmpty()) }
    val left = remember(all, kind, sort) { sorted(all?.left.orEmpty()) }
    var sorting by remember { mutableStateOf(false) }
    Grid(GridCells.Adaptive(104.dp), busy = l.busy, again = l::again, across = 14.dp, down = 20.dp) {
        item(span = { GridItemSpan(maxLineSpan) }) {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Row(Modifier.padding(top = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Kicker(if (by == 0) "This season" else if (by == 1) "Next season" else if (by < 0) "Past season" else "Upcoming season")
                        Text("${Terms.season(s.first)} ${s.second}", style = Type.h2)
                    }
                    RoundButton(R.drawable.ic_chevron_left, "Previous season") { by-- }
                    if (by != 0) RoundButton(R.drawable.ic_calendar_check, "This season") { by = 0 }
                    RoundButton(R.drawable.ic_chevron_right, "Next season") { by++ }
                }
                Row(Modifier.horizontalScroll(rememberScrollState()), Arrangement.spacedBy(8.dp)) {
                    Chip(mapOf("popular" to "Most popular", "score" to "Highest scored", "airing" to "Next to air", "title" to "Title").getValue(sort), false, icon = R.drawable.ic_sliders_horizontal) { sorting = true }
                    kinds.filter { k -> k.first.isEmpty() || all?.items.orEmpty().any { it.format == k.first } }.forEach { (k, name) -> Chip(name, kind == k) { kind = k } }
                }
            }
        }
        if (all == null) item(span = { GridItemSpan(maxLineSpan) }) { Await(l, "Loading the season") }
        items(rows, { it.id }) { m -> Poster(m, note = m.studio.ifEmpty { Terms.format(m.format) }, foot = if (m.nextAt > Fmt.now()) "${m.nextEpisode} · ${Terms.airs(m.nextAt)}" else if (sort == "score" && m.score > 0) "${m.score}%" else "") }
        if (left.isNotEmpty()) {
            item(span = { GridItemSpan(maxLineSpan) }) { Text("Continuing from earlier seasons", Modifier.padding(top = 14.dp), style = Type.h3) }
            items(left, { "l${it.id}" }) { m -> Poster(m, note = m.whenOut, foot = if (m.nextAt > Fmt.now()) "${m.nextEpisode} · ${Terms.airs(m.nextAt)}" else "") }
        }
        if (all?.partial == true) item(span = { GridItemSpan(maxLineSpan) }) { Trouble("AniList stopped answering, so this season is incomplete.", does = l::again) }
    }
    if (sorting) SortSheet(listOf("popular" to "Most popular", "score" to "Highest scored", "airing" to "Next to air", "title" to "Title"), sort, { sorting = false }) { sort = it }
}

@Composable
internal fun SortSheet(of: List<Pair<String, String>>, on: String, away: () -> Unit, does: (String) -> Unit) = Sheet(away) { close ->
    SheetTitle("Sort by")
    of.forEach { (k, name) -> Line(name, chosen = k == on) { close { does(k) } } }
}

// ── your list ───────────────────────────────────────────────────────────────

private val sorts = listOf("recent" to "Last updated", "title" to "Title", "score" to "Your score", "left" to "Least left to watch", "added" to "Last added", "year" to "Newest", "airing" to "Next to air")

@Composable
private fun YourList(e: Entry) {
    if (AniList.known && !AniList.connected) return Flow(null) {
        item { Invitation("See your list, scores and notes here.", Modifier.padding(Gap.edge)) }
    }
    var typed by rememberSaveable { mutableStateOf("") }
    var genres by rememberSaveable { mutableStateOf(listOf<String>()) }
    var sorting by remember { mutableStateOf(false) }
    var filtering by remember { mutableStateOf(false) }
    val format = AniList.me?.format ?: "POINT_10"
    fun fits(k: Kept) = (typed.isBlank() || listOf(k.media.title, k.media.raw.s("title_romaji"), k.media.raw.s("title_native")).any { it.contains(typed.trim(), true) }) && genres.all { it in k.media.genres }
    val shelf = Desk.shelf(Set.shelf)
    val rows = remember(shelf, typed, genres, Set.sort, Core.minute) { shelf.filter(::fits).let { l ->
        when (Set.sort) {
            "title" -> l.sortedBy { it.media.title.lowercase() }
            "score" -> l.sortedByDescending { it.score }
            "left" -> l.sortedBy { Desk.where(it.media).let { w -> if (w.left > 0) w.left * w.each else Int.MAX_VALUE } }
            "added" -> l.sortedByDescending { it.created }
            "year" -> l.sortedByDescending { it.media.raw.s("start_date") }
            "airing" -> l.sortedBy { if (it.media.nextAt > Fmt.now()) it.media.nextAt else Long.MAX_VALUE }
            else -> l.sortedByDescending { it.updated }
        }
    } }
    val cells = if (Set.rows) GridCells.Fixed(1) else GridCells.Adaptive(104.dp)
    Grid(cells, busy = Desk.busy, again = { Core.scope.launch { Desk.lists(true) } }, pad = PaddingValues(start = if (Set.rows) 0.dp else Gap.edge, end = if (Set.rows) 0.dp else Gap.edge, top = 10.dp, bottom = 28.dp), across = 14.dp, down = if (Set.rows) 0.dp else 20.dp) {
        item(span = { GridItemSpan(maxLineSpan) }) {
            Column(Modifier.padding(horizontal = if (Set.rows) Gap.edge else 0.dp).padding(bottom = 6.dp), Arrangement.spacedBy(11.dp)) {
                Row(Modifier.horizontalScroll(rememberScrollState()), Arrangement.spacedBy(8.dp)) {
                    Terms.shelves.forEach { (k, name) ->
                        val n = Desk.shelf(k).size
                        if (n > 0 || k in setOf("CURRENT", "PLANNING", "COMPLETED")) Chip(name, Set.shelf == k, note = "$n") { Set.shelf = k }
                    }
                }
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Search(typed, { typed = it }, "Search ${Terms.shelf(Set.shelf)}", Modifier.weight(1f))
                    RoundButton(R.drawable.ic_tag, "Genres", lit = genres.isNotEmpty()) { filtering = true }
                    RoundButton(R.drawable.ic_sliders_horizontal, "Sort") { sorting = true }
                    RoundButton(if (Set.rows) R.drawable.ic_layout_grid else R.drawable.ic_rows_3, if (Set.rows) "Show as covers" else "Show as a list") { Set.rows = !Set.rows }
                }
            }
        }
        if (!Desk.listed) item(span = { GridItemSpan(maxLineSpan) }) { if (Desk.trouble.isNotEmpty()) Trouble(Desk.trouble, Modifier.padding(vertical = 10.dp)) { Core.scope.launch { Desk.lists(true) } } else Breathing("Loading your list", Modifier.padding(vertical = 20.dp)) }
        else if (rows.isEmpty()) item(span = { GridItemSpan(maxLineSpan) }) {
            val else_ = Terms.shelves.filter { it.first != Set.shelf }.map { (k, name) -> Triple(k, name, Desk.shelf(k).count(::fits)) }.filter { it.third > 0 }
            if (typed.isBlank() && genres.isEmpty()) Empty("Nothing on ${Terms.shelf(Set.shelf)}", "Touch and hold a title to add it to your list.", R.drawable.ic_list)
            else Column(horizontalAlignment = Alignment.CenterHorizontally) {
                Empty("Not on ${Terms.shelf(Set.shelf)}", if (else_.isEmpty()) "No matches on your list." else "", R.drawable.ic_search)
                else_.forEach { (k, name, n) -> Button("$n on $name", kind = Kind.Line, small = true) { Set.shelf = k } }
            }
        }
        if (Set.rows) items(rows, { it.media.id }) { k ->
            val m = Desk.media(k.media.id) ?: k.media
            val w = Desk.where(m)
            TitleLine(m, if (k.status == "COMPLETED") listOf(m.whenOut, Terms.score(format, k.score)).filter { it.isNotEmpty() }.joinToString(" · ") else w.words(m), tape = k.status != "COMPLETED") { if (w.next > 0 && k.status != "PLANNING") PlayRound(m) else if (k.score > 0) Text(Terms.score(format, k.score), color = ink.ink2, style = Type.h3) }
        }
        else items(rows, { it.media.id }) { k ->
            val m = Desk.media(k.media.id) ?: k.media
            val w = Desk.where(m)
            Poster(m, note = when {
                k.score > 0 && k.status == "COMPLETED" -> "You: ${Terms.score(format, k.score)}"
                k.status == "PLANNING" -> listOf(Terms.format(m.format), m.whenOut).filter { it.isNotEmpty() }.joinToString(" · ")
                w.total > 0 -> "${w.seen} of ${w.total}"
                else -> "${w.seen} seen"
            }, foot = if (w.next == 0 && w.airsAt > 0) Terms.airs(w.airsAt).replaceFirstChar(Char::uppercase) else "")
        }
    }
    if (sorting) SortSheet(sorts, Set.sort, { sorting = false }) { Set.sort = it }
    if (filtering) Sheet({ filtering = false }) { close ->
        SheetTitle("Genres", note = "Titles must match every genre you pick.")
        val counts = shelf.flatMap { it.media.genres }.groupingBy { it }.eachCount().entries.sortedByDescending { it.value }
        FlowRow(Modifier.padding(horizontal = Gap.edge), Arrangement.spacedBy(8.dp), Arrangement.spacedBy(8.dp)) {
            counts.forEach { (g, n) -> Chip(g, g in genres, note = "$n") { genres = if (g in genres) genres - g else genres + g } }
        }
        Row(Modifier.padding(horizontal = Gap.edge).padding(top = 18.dp), Arrangement.spacedBy(10.dp)) {
            if (genres.isNotEmpty()) Button("Clear", kind = Kind.Line, caps = false) { genres = emptyList() }
            Button("Show ${shelf.count(::fits)}", Modifier.weight(1f), caps = false) { close {} }
        }
    }
}

// ── browse ──────────────────────────────────────────────────────────────────

/** AniList's genres, as doors; and what everybody thinks well of. */
@Composable
private fun Browse(e: Entry) {
    val g = e.load("genres") { genres() }
    Flow(null) {
        item {
            Row(Modifier.fillMaxWidth().padding(horizontal = Gap.edge).padding(top = 14.dp).height(46.dp).background(ink.sunken, CircleShape).border(1.dp, ink.rule, CircleShape).press(CircleShape) { Nav.open("anime-find") }.padding(horizontal = 16.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                Glyph(R.drawable.ic_search, 17.dp, ink.ink3)
                Text("A title, a character, a person, a studio", color = ink.ink3, style = Type.body, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
        item { Heading("By genre", more = "All filters") { Nav.open("anime-browse") } }
        item {
            FlowRow(Modifier.padding(horizontal = Gap.edge), Arrangement.spacedBy(8.dp), Arrangement.spacedBy(8.dp)) {
                g.value?.first?.forEach { x -> Tag(x) { Nav.open("anime-browse:genres=$x") } } ?: if (g.trouble != null) Trouble(g.trouble!!, does = g::again) else repeat(9) { Ghost(Modifier.size((70 + it * 13 % 40).dp, 34.dp), CircleShape) }
            }
        }
        item { Rack("Trending", Shelves.trending, more = "All") { Nav.open("anime-browse:sort=trending") } }
        item { Rack("Highest scored", Shelves.best, ranked = true, more = "All") { Nav.open("anime-browse:sort=score") } }
        item { Rack("Most popular", Shelves.loved, more = "All") { Nav.open("anime-browse:sort=popular") } }
        item {
            val b = e.load("birthdays") { AniList.get("/anime/birthdays").list("characters").objs() }.value.orEmpty()
            if (b.isNotEmpty()) Column {
                Heading("Birthdays today")
                People(b.map { Triple(it, it.obj("from").s("title"), "character:${it.s("id")}") })
            }
        }
        item {
            Heading("Browse by")
            Line("Characters", R.drawable.ic_heart) { Nav.open("anime-find:characters") }
            Line("Staff and voice actors", R.drawable.ic_mic) { Nav.open("anime-find:staff") }
            Line("Studios", R.drawable.ic_building) { Nav.open("anime-find:studios") }
        }
    }
}

/** AniList's genres and its tags, which hardly ever change. */
private var known: Pair<List<String>, List<AniTag>>? = null

internal class AniTag(val name: String, val words: String, val group: String)

internal suspend fun genres(): Pair<List<String>, List<AniTag>> = known ?: AniList.get("/anime/genres").let { v ->
    (v.list("genres").texts() to v.list("tags").objs().map { AniTag(it.s("name"), it.s("description"), it.s("category")) }).also { known = it }
}

@Composable
internal fun People(l: List<Triple<kotlinx.serialization.json.JsonObject, String, String>>) = androidx.compose.foundation.lazy.LazyRow(contentPadding = PaddingValues(horizontal = Gap.edge), horizontalArrangement = Arrangement.spacedBy(14.dp)) {
    items(l) { (p, note, to) -> Portrait(p.s("image"), p.s("name"), note, Modifier.width(92.dp)) { Nav.open(to) } }
}

/** Pages of titles in a grid, for every list that goes on. */
@Composable
internal fun Tiles(p: Pages<Media>, head: @Composable () -> Unit = {}, note: (Media) -> String = { listOf(Terms.format(it.format), it.year?.toString() ?: "").filter(String::isNotEmpty).joinToString(" · ") }, foot: (Media) -> String = { "" }, none: String = "Try removing a filter.") {
    val state = androidx.compose.foundation.lazy.grid.rememberLazyGridState()
    LaunchedEffect(p) { snapshotFlow { state.layoutInfo.let { (it.visibleItemsInfo.lastOrNull()?.index ?: 0) >= it.totalItemsCount - 9 } to p.items.size }.collect { if (it.first) p.more() } }
    Grid(GridCells.Adaptive(104.dp), state = state, busy = p.busy, again = p::again, across = 14.dp, down = 20.dp) {
        item(span = { GridItemSpan(maxLineSpan) }) { head() }
        items(p.items, { it.id }) { m -> Poster(m, note = note(m), foot = foot(m)) }
        item(span = { GridItemSpan(maxLineSpan) }) {
            when {
                p.trouble != null -> Trouble(p.trouble!!, does = p::more)
                p.busy -> Breathing("", Modifier.padding(vertical = 18.dp))
                p.items.isEmpty() -> Empty("Nothing found", none, R.drawable.ic_search)
            }
        }
    }
}
