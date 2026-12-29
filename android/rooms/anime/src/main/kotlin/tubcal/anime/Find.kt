package tubcal.anime

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import java.time.LocalDate
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.serialization.json.JsonObject
import tubcal.R
import tubcal.anilist.AniList
import tubcal.core.*
import tubcal.ui.*
import tubcal.ui.Trouble

/** A list of AniList's that comes in pages. */
internal fun <T> paged(scope: CoroutineScope, path: String, vararg q: Pair<String, Any?>, key: (T) -> Any, make: (JsonObject) -> T): Pages<T> = Pages(scope, key) { after ->
    val page = after as? Int ?: 1
    val v = AniList.get(path, *q, "page" to page)
    v.list("items").objs().map(make) to if (v.b("has_next")) page + 1 else null
}

// ── by name ─────────────────────────────────────────────────────────────────

private val faces = listOf("titles" to "Titles", "characters" to "Characters", "staff" to "People", "studios" to "Studios", "users" to "Members")

@Composable
fun FindPage(e: Entry) {
    // "staff", or "titles/Mushishi" with a name to look for
    val first = e.arg.substringAfter('/', "")
    var typed by rememberSaveable { mutableStateOf(first) }
    var asked by rememberSaveable { mutableStateOf(first) }
    var kind by rememberSaveable { mutableStateOf(e.arg.substringBefore('/').takeIf { a -> faces.any { it.first == a } } ?: "titles") }
    LaunchedEffect(typed) {
        if (typed.trim() != asked) {
            delay(if (typed.isBlank()) 0 else 420)
            asked = typed.trim()
        }
    }
    Page("Find") {
        Column {
            Search(typed, { typed = it }, "A name", Modifier.padding(horizontal = Gap.edge).padding(top = 12.dp), open = e.arg.isEmpty()) { asked = typed.trim() }
            Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = Gap.edge, vertical = 11.dp), Arrangement.spacedBy(8.dp)) { faces.forEach { (k, name) -> Chip(name, k == kind) { kind = k } } }
            Rule()
            if (kind == "titles") {
                if (asked.isEmpty()) return@Column Hint("Titles in any spelling: English, romaji or the original.")
                val p = e.keep("titles $asked") { paged(it, "/anime/search", "q" to asked, key = Media::id) { x -> Desk.meet(Media(x)) } }
                Tiles(p, none = "AniList has no title like that.")
            } else {
                if (asked.isEmpty() && kind == "users") return@Column Hint("People on AniList, by the name they go by.")
                val p = e.keep("$kind $asked") { paged(it, "/anime/people", "kind" to kind, "q" to asked, key = { x -> x.s("id") }) { x -> x } }
                if (kind == "characters" || kind == "staff") Portraits(p, kind) else Rows(p, kind)
            }
        }
    }
}

@Composable
private fun Hint(words: String) = Text(words, Modifier.padding(Gap.edge), ink.ink3, style = Type.small)

@Composable
private fun Portraits(p: Pages<JsonObject>, kind: String) {
    val state = rememberLazyGridState()
    LaunchedEffect(p) { snapshotFlow { state.layoutInfo.let { (it.visibleItemsInfo.lastOrNull()?.index ?: 0) >= it.totalItemsCount - 9 } to p.items.size }.collect { if (it.first) p.more() } }
    Grid(GridCells.Adaptive(96.dp), state = state, across = 14.dp, down = 18.dp) {
        items(p.items, { it.s("id") }) { x ->
            val note = if (kind == "characters") x.obj("from").s("title") else x.list("occupations").texts().firstOrNull() ?: ""
            Portrait(x.s("image"), x.s("name"), note) { Nav.open((if (kind == "characters") "character:" else "person:") + x.s("id")) }
        }
        item(span = { GridItemSpan(maxLineSpan) }) { Foot(p) }
    }
}

@Composable
private fun Rows(p: Pages<JsonObject>, kind: String) {
    val state = androidx.compose.foundation.lazy.rememberLazyListState()
    More(state) { p.more() }
    Flow(null, state = state) {
        items(p.items.size, { p.items[it].s("id") }) { i ->
            val x = p.items[i]
            if (kind == "users") Someone(Person(x)) else Column {
                Row(Modifier.fillMaxWidth().press { Nav.open("studio:${x.s("id")}") }.padding(horizontal = Gap.edge).padding(top = 18.dp, bottom = 10.dp), verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text(x.s("name"), style = Type.h3)
                        val n = x.i("favourites") ?: 0
                        if (n > 0) Text("A favourite of ${Fmt.many(n, "person", "people")}", color = ink.ink3, style = Type.small)
                    }
                    Glyph(R.drawable.ic_chevron_right, 16.dp, ink.ink3)
                }
                Covers(x.list("works").objs().map(::Media), wide = 82.dp, note = { "" })
            }
        }
        item { Foot(p, Modifier.padding(horizontal = Gap.edge)) }
    }
}

/** What stands at the end of a list that comes in pages. */
@Composable
internal fun <T> Foot(p: Pages<T>, modifier: Modifier = Modifier, none: String = "AniList has nothing by that name.") = when {
    p.trouble != null -> Trouble(p.trouble!!, modifier, does = p::more)
    p.busy -> Breathing("", modifier.padding(vertical = 18.dp))
    p.items.isEmpty() -> Text(none, modifier.padding(vertical = 18.dp), ink.ink3, style = Type.small)
    else -> Spacer(Modifier.height(1.dp))
}

// ── by what it's like ───────────────────────────────────────────────────────

private val formats = listOf("TV" to "TV", "MOVIE" to "Film", "TV_SHORT" to "TV short", "ONA" to "Online", "OVA" to "OVA", "SPECIAL" to "Special", "MUSIC" to "Music video")
private val statuses = listOf("RELEASING" to "Airing now", "FINISHED" to "Finished", "NOT_YET_RELEASED" to "Not out yet", "HIATUS" to "On a break", "CANCELLED" to "Cancelled")
private val lengths = listOf(Triple("One episode, or a film", 0, 1), Triple("Up to 13 episodes", 2, 13), Triple("14 to 26 episodes", 14, 26), Triple("27 or more", 27, 0))
private val countries = listOf("JP" to "Japan", "CN" to "China", "KR" to "South Korea", "TW" to "Taiwan")
private val orders = listOf("popular" to "Most popular", "trending" to "Trending now", "score" to "Highest scored", "favourites" to "Most loved", "newest" to "Newest first", "oldest" to "Oldest first", "title" to "By title", "match" to "Closest to the tags")

/** What to look for, as it's written in the page's address: "genres=Drama&year_to=1999". */
internal class Wanted(val all: Map<String, String>) {
    constructor(arg: String) : this(arg.split('&').filter { '=' in it }.associate { it.substringBefore('=') to it.substringAfter('=') })

    operator fun get(k: String) = all[k].orEmpty()
    fun many(k: String) = get(k).split(',').filter { it.isNotEmpty() }
    fun with(vararg to: Pair<String, String>) = Wanted((all + to).filterValues { it.isNotEmpty() && it != "0" || false })
    fun flip(k: String, v: String) = with(k to many(k).let { if (v in it) it - v else it + v }.joinToString(","))
    val order get() = get("sort").ifEmpty { "popular" }

    /** Everything but the order, as chips that take it off again. */
    fun said(): List<Pair<String, Wanted>> = buildList {
        many("genres").forEach { add(it to flip("genres", it)) }
        many("tags").forEach { add(it to flip("tags", it)) }
        many("formats").forEach { f -> add((formats.firstOrNull { it.first == f }?.second ?: f) to flip("formats", f)) }
        many("statuses").forEach { f -> add((statuses.firstOrNull { it.first == f }?.second ?: f) to flip("statuses", f)) }
        if (get("season").isNotEmpty()) add(Terms.season(get("season")) to with("season" to ""))
        val (from, to) = get("year_from") to get("year_to")
        if (from.isNotEmpty() || to.isNotEmpty()) add((if (from == to) from else if (from.isEmpty()) "Up to $to" else if (to.isEmpty()) "From $from" else "$from–$to") to with("year_from" to "", "year_to" to ""))
        lengths.firstOrNull { "${it.second}" == get("episodes_min").ifEmpty { "0" } && "${it.third}" == get("episodes_max").ifEmpty { "0" } && (it.second > 0 || it.third > 0) }?.let { add(it.first to with("episodes_min" to "", "episodes_max" to "")) }
        if (get("score_min").isNotEmpty()) add("${get("score_min")}% and up" to with("score_min" to ""))
        countries.firstOrNull { it.first == get("country") }?.let { add(it.second to with("country" to "")) }
        when (get("list")) {
            "out" -> add("Not on your list" to with("list" to ""))
            "in" -> add("On your list" to with("list" to ""))
        }
    }

    fun asked(): Array<Pair<String, Any?>> {
        val q = listOf("genres", "tags", "formats", "statuses", "season", "year_from", "year_to", "episodes_min", "episodes_max", "score_min", "country").map { it to (get(it).ifEmpty { null } as Any?) }.toMutableList()
        q += "sort" to if (order == "match" && many("tags").isEmpty()) "popular" else order
        if (get("list").isNotEmpty()) q += "on_list" to if (get("list") == "in") "1" else "0"
        if (get("rare").isEmpty()) q += "popularity_min" to 1000
        return q.toTypedArray()
    }

    override fun toString() = all.entries.sortedBy { it.key }.joinToString("&") { "${it.key}=${it.value}" }
}

private val ideas = listOf(
    "Quiet and gentle" to "genres=Slice of Life&tags=Iyashikei",
    "For one evening" to "formats=MOVIE&score_min=75",
    "Short, and finished" to "episodes_min=2&episodes_max=13&statuses=FINISHED&score_min=75",
    "Coming soon" to "statuses=NOT_YET_RELEASED",
    "Older favourites" to "year_to=1999&score_min=75&sort=score",
    "Well liked, and new to you" to "score_min=80&list=out&sort=score",
)

@Composable
fun BrowsePage(e: Entry) {
    var said by rememberSaveable { mutableStateOf(e.arg) }
    val w = remember(said) { Wanted(said) }
    var filtering by remember { mutableStateOf(e.arg.isEmpty()) }
    var sorting by remember { mutableStateOf(false) }
    val p = e.keep("browse $said") { paged(it, "/anime/discover", *w.asked(), key = Media::id) { x -> Desk.meet(Media(x)).let { m -> if (x.has("tag_match")) Media(x) else m } } }
    Page("Browse", actions = {
        RoundButton(R.drawable.ic_sliders_horizontal, "Order") { sorting = true }
        RoundButton(R.drawable.ic_tag, "What to look for", lit = w.said().isNotEmpty()) { filtering = true }
    }) {
        Tiles(p, head = {
            Column(Modifier.padding(top = 6.dp, bottom = 4.dp), Arrangement.spacedBy(12.dp)) {
                Text(w.many("genres").firstOrNull() ?: w.many("tags").firstOrNull() ?: orders.first { it.first == w.order }.second, style = Type.h1)
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    w.said().forEach { (name, without) -> Chip(name, true, icon = R.drawable.ic_x) { said = "$without" } }
                    if (w.said().isEmpty()) ideas.filter { AniList.connected || "list=" !in it.second }.forEach { (name, to) -> Tag(name) { said = to } }
                    else Chip("Add", false, icon = R.drawable.ic_plus) { filtering = true }
                }
                Text(orders.first { it.first == w.order }.second, Modifier.press { sorting = true }.padding(vertical = 2.dp), ink.ink3, style = Type.small)
            }
        }, foot = { m -> val t = m.raw.obj("tag_match").i("min"); if (t != null) "$t% match" else if (w.order == "score" && m.score > 0) "${m.score}%" else "" })
    }
    if (sorting) SortSheet(orders.filter { it.first != "match" || w.many("tags").isNotEmpty() }, w.order, { sorting = false }) { said = "${w.with("sort" to it)}" }
    if (filtering) Filters(e, w, { filtering = false }) { said = "$it" }
}

@Composable
private fun Part(title: String, content: @Composable () -> Unit) = Column(Modifier.padding(horizontal = Gap.edge).padding(bottom = 22.dp), Arrangement.spacedBy(11.dp)) {
    Text(title, style = Type.strong)
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) { content() }
}

@Composable
private fun Filters(e: Entry, w: Wanted, away: () -> Unit, change: (Wanted) -> Unit) = Sheet(away, tall = true) { close ->
    val g = e.load("genres") { genres() }
    var typed by remember { mutableStateOf("") }
    SheetTitle("What to look for")
    Part("Genres") {
        g.value?.first?.forEach { x -> Chip(x, x in w.many("genres")) { change(w.flip("genres", x)) } } ?: Turning()
    }
    Part("Tags") {
        val all = g.value?.second.orEmpty()
        val on = w.many("tags")
        on.forEach { t -> Chip(t, true) { change(w.flip("tags", t)) } }
        Search(typed, { typed = it }, "Find one of ${all.size}", Modifier.fillMaxWidth())
        val suggested = setOf("Iyashikei", "Coming of Age", "Found Family", "Food", "Travel", "Time Manipulation", "Ensemble Cast", "Rural", "Episodic", "Female Protagonist")
        (if (typed.isBlank()) all.filter { it.name in suggested } else all.filter { it.name.contains(typed.trim(), true) || it.words.contains(typed.trim(), true) }.sortedBy { !it.name.contains(typed.trim(), true) }.take(16)).filter { it.name !in on }.forEach { t -> Chip(t.name, false) { change(w.flip("tags", t.name)) } }
    }
    Part("Kind") { formats.forEach { (k, name) -> Chip(name, k in w.many("formats")) { change(w.flip("formats", k)) } } }
    Part("Where it stands") { statuses.forEach { (k, name) -> Chip(name, k in w.many("statuses")) { change(w.flip("statuses", k)) } } }
    Part("When") {
        val now = LocalDate.now().year
        val from = w["year_from"].toIntOrNull()
        val to = w["year_to"].toIntOrNull()
        listOf(Triple("This year", now, now), Triple("Last five years", now - 5, 0), Triple("2010s", 2010, 2019), Triple("2000s", 2000, 2009), Triple("1990s", 1990, 1999), Triple("Before 1990", 0, 1989)).forEach { (name, a, b) ->
            val on = (from ?: 0) == a && (to ?: 0) == b
            Chip(name, on) { change(if (on) w.with("year_from" to "", "year_to" to "") else w.with("year_from" to "$a", "year_to" to "$b")) }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            val number = androidx.compose.ui.text.input.KeyboardType.Number
            Field(w["year_from"], { v -> change(w.with("year_from" to v.filter(Char::isDigit).take(4))) }, Modifier.weight(1f), hint = "From year", type = number)
            Field(w["year_to"], { v -> change(w.with("year_to" to v.filter(Char::isDigit).take(4))) }, Modifier.weight(1f), hint = "To year", type = number)
        }
        Terms.seasons.forEach { s -> Chip(Terms.season(s), w["season"] == s) { change(w.with("season" to if (w["season"] == s) "" else s)) } }
    }
    Part("How long") {
        lengths.forEach { (name, a, b) ->
            val on = w["episodes_min"].ifEmpty { "0" } == "$a" && w["episodes_max"].ifEmpty { "0" } == "$b"
            Chip(name, on) { change(if (on) w.with("episodes_min" to "", "episodes_max" to "") else w.with("episodes_min" to "$a", "episodes_max" to "$b")) }
        }
    }
    Part("Mean score") { listOf(60, 70, 75, 80, 85).forEach { s -> Chip("$s% and up", w["score_min"] == "$s") { change(w.with("score_min" to if (w["score_min"] == "$s") "" else "$s")) } } }
    Part("From") { countries.forEach { (k, name) -> Chip(name, w["country"] == k) { change(w.with("country" to if (w["country"] == k) "" else k)) } } }
    if (AniList.connected) Part("Your list") {
        Chip("Leave out what's on it", w["list"] == "out") { change(w.with("list" to if (w["list"] == "out") "" else "out")) }
        Chip("Only what's on it", w["list"] == "in") { change(w.with("list" to if (w["list"] == "in") "" else "in")) }
    }
    Switch("Little-known titles too", "Those on fewer than a thousand people's lists.", w["rare"].isNotEmpty()) { change(w.with("rare" to if (it) "1" else "")) }
    Row(Modifier.padding(horizontal = Gap.edge).padding(top = 18.dp), Arrangement.spacedBy(10.dp)) {
        if (w.said().isNotEmpty()) Button("Clear", kind = Kind.Line, caps = false) { change(Wanted(mapOf("sort" to w.order))) }
        Button("Show", Modifier.weight(1f), caps = false) { close {} }
    }
}
