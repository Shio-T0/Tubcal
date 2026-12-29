package tubcal.films

import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.time.LocalDate
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonArray
import tubcal.R
import tubcal.core.Core
import tubcal.core.Entry
import tubcal.core.Fmt
import tubcal.core.Modules
import tubcal.core.Nav
import tubcal.core.Pages
import tubcal.core.Say
import tubcal.core.asList
import tubcal.core.i
import tubcal.core.list
import tubcal.core.text
import tubcal.core.texts
import tubcal.core.words
import tubcal.ui.Breathing
import tubcal.ui.Button
import tubcal.ui.Chip
import tubcal.ui.Choose
import tubcal.ui.Empty
import tubcal.ui.Field
import tubcal.ui.Flow
import tubcal.ui.Gap
import tubcal.ui.Ghost
import tubcal.ui.Group
import tubcal.ui.Kind
import tubcal.ui.More
import tubcal.ui.Page
import tubcal.ui.Picture
import tubcal.ui.RoundButton
import tubcal.ui.Search
import tubcal.ui.Setting
import tubcal.ui.Stage
import tubcal.ui.Switch
import tubcal.ui.Title
import tubcal.ui.TopBar
import tubcal.ui.Trouble
import tubcal.ui.Turning
import tubcal.ui.Type
import tubcal.ui.Viewer
import tubcal.ui.Window
import tubcal.ui.ink
import tubcal.ui.press

/** Films that go on, forty at a time, three to a row. */
private fun films(e: Entry, name: String, what: String, vararg p: Pair<String, Any?>): Pages<Film> = e.keep(name) { scope ->
    Pages(scope, { it.id }) { after ->
        val s = Lib.here(what, *p, "from" to (after ?: 0L)).to<Slice>()
        s.items to s.next
    }
}

private fun LazyListScope.sleeves(p: Pages<Film>, none: String) {
    items(p.items.chunked(3), { r -> r.joinToString { "${it.id}" } }) { row ->
        Row(Modifier.padding(horizontal = Gap.edge).padding(top = 16.dp), Arrangement.spacedBy(14.dp)) {
            row.forEach { Sleeve(it, Modifier.weight(1f)) }
            repeat(3 - row.size) { Box(Modifier.weight(1f)) }
        }
    }
    if (p.trouble != null) item("bad") { Trouble(p.trouble!!, Modifier.padding(Gap.edge)) { p.more() } }
    else if (p.items.isEmpty() && p.ended) item("none") { Empty(none, icon = R.drawable.ic_film) }
    else if (p.items.isEmpty()) item("wait") {
        Row(Modifier.padding(horizontal = Gap.edge).padding(top = 16.dp), Arrangement.spacedBy(14.dp)) { repeat(3) { Ghost(Modifier.weight(1f).aspectRatio(2f / 3f), Square) } }
    } else if (p.busy) item("more") { Box(Modifier.fillMaxWidth().padding(24.dp), Alignment.Center) { Turning() } }
}

private val orders = listOf("known" to "Best known", "az" to "A to Z", "random" to "Any of them")

@Composable
private fun Orders(on: String, of: List<Pair<String, String>> = orders, does: (String) -> Unit) = Row(
    Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = Gap.edge), Arrangement.spacedBy(8.dp),
) { of.forEach { (k, n) -> Chip(n, on == k, icon = if (k == "random") R.drawable.ic_shuffle else null) { does(k) } } }

// ── a decade ────────────────────────────────────────────────────────────────

@Composable
fun YearsPage(e: Entry) {
    val decade = e.arg.substringBefore('/').toIntOrNull() ?: return
    var year by rememberSaveable { mutableIntStateOf(e.arg.substringAfter('/', "").toIntOrNull() ?: 0) }
    var sort by rememberSaveable { mutableStateOf("known") }
    var turn by rememberSaveable { mutableIntStateOf(0) }
    val last = minOf(decade + 9, LocalDate.now().year + 1)
    val state = rememberLazyListState()
    val p = films(e, "$year $sort $turn", "years", "decade" to decade, "year" to year, "sort" to sort)
    More(state) { p.more() }
    Page(if (year > 0) "$year" else "${decade}s") {
        Flow(null, state = state) {
            item("years") {
                Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = Gap.edge).padding(top = 14.dp, bottom = 10.dp), Arrangement.spacedBy(8.dp)) {
                    Chip("All of it", year == 0) { year = 0 }
                    (decade..last).forEach { y -> Chip("$y", year == y) { year = y } }
                }
            }
            item("sort") { Orders(sort) { if (it == "random" && sort == it) turn++ else sort = it } }
            sleeves(p, "Wikipedia has no films from then")
        }
    }
}

// ── finding ─────────────────────────────────────────────────────────────────

@Composable
fun FindPage(e: Entry) {
    var words by rememberSaveable { mutableStateOf(e.arg) }
    var asked by rememberSaveable { mutableStateOf(e.arg) }
    var kind by rememberSaveable { mutableStateOf("films") }
    var genre by rememberSaveable { mutableStateOf("") }
    var decade by rememberSaveable { mutableIntStateOf(0) }
    var sort by rememberSaveable { mutableStateOf("known") }
    var turn by rememberSaveable { mutableIntStateOf(0) }
    LaunchedEffect(words) {
        if (words.trim() == asked) return@LaunchedEffect
        if (words.isNotBlank()) delay(450)
        asked = words.trim()
    }
    val genres = e.load("genres") { Lib.ask("genres").asList.map { (it as JsonArray)[0].text() to it[1].text() } }.value.orEmpty()
    Column {
        TopBar("Find a film", 1f)
        Search(words, { words = it }, if (kind == "people") "Somebody's name" else if (kind == "series") "A series' name" else "A film's title", Modifier.padding(horizontal = Gap.edge).padding(top = 12.dp, bottom = 10.dp), open = e.arg.isEmpty()) { asked = words.trim() }
        Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = Gap.edge).padding(bottom = 6.dp), Arrangement.spacedBy(8.dp)) {
            listOf("films" to "Films", "people" to "People", "series" to "Series").forEach { (k, n) -> Chip(n, kind == k) { kind = k } }
        }
        key(kind, asked) {
            val state = rememberLazyListState()
            if (kind == "films") {
                val p = films(e, "f $asked ${if (asked.isEmpty()) "$genre $decade $sort $turn" else ""}", "find", "kind" to "films", "words" to asked, "genres" to listOf(genre).filter { it.isNotEmpty() }, "decade" to decade, "sort" to sort)
                More(state) { p.more() }
                Flow(null, state = state) {
                    if (asked.isEmpty()) item("through") {
                        Column(Modifier.padding(top = 10.dp), Arrangement.spacedBy(10.dp)) {
                            Text("Or look through them all", Modifier.padding(horizontal = Gap.edge), ink.ink3, style = Type.small)
                            Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = Gap.edge), Arrangement.spacedBy(8.dp)) {
                                Chip("Every kind", genre.isEmpty()) { genre = "" }
                                genres.forEach { (k, n) -> Chip(n, genre == k) { genre = k } }
                            }
                            Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = Gap.edge), Arrangement.spacedBy(8.dp)) {
                                Chip("Any year", decade == 0) { decade = 0 }
                                (LocalDate.now().year / 10 * 10 downTo 1890 step 10).forEach { d -> Chip("${d}s", decade == d) { decade = d } }
                            }
                            Orders(sort, orders - orders[1]) { if (it == "random" && sort == it) turn++ else sort = it }
                        }
                    }
                    sleeves(p, if (asked.isEmpty()) "None of that kind from then" else "No film called “$asked”")
                }
            } else if (asked.isEmpty()) Text(if (kind == "people") "Actors, directors, writers: everybody with a page on Wikipedia." else "James Bond, Studio Ghibli's, the ones that go on.", Modifier.padding(Gap.edge), ink.ink3, style = Type.small)
            else {
                val p = e.keep("$kind $asked") { scope ->
                    Pages<Person>(scope, { it.id }) { after ->
                        val r = Lib.ask("find", "kind" to kind, "words" to asked, "from" to (after ?: 0L))
                        r.list("items").to<List<Person>>() to r.i("next")
                    }
                }
                More(state) { p.more() }
                Flow(null, state = state) {
                    items(p.items, { it.id }) { x ->
                        if (kind == "people") PersonRow(x)
                        else tubcal.ui.Line(x.name, note = x.role, end = { if (x.face.isNotEmpty()) Picture(x.face, Modifier.width(40.dp).aspectRatio(2f / 3f), Square, ground = Stage.back) }) { Nav.open("film-set:series:${x.id}") }
                    }
                    if (p.trouble != null) item("bad") { Trouble(p.trouble!!, Modifier.padding(Gap.edge)) { p.more() } }
                    else if (p.items.isEmpty()) item("wait") { if (p.ended) Empty("Nobody found".takeIf { kind == "people" } ?: "No series found", icon = R.drawable.ic_search) else Breathing("Asking Wikipedia", Modifier.padding(Gap.edge)) }
                }
            }
        }
    }
}

// ── a person ────────────────────────────────────────────────────────────────

@Serializable
private data class Work(val name: String, val films: List<Film>)

@Serializable
private data class Who(
    val name: String = "", val face: String = "", val life: List<String> = emptyList(), val jobs: String = "", val bio: String = "", val article: String = "", val films: Int = 0, val seen: Int = 0,
    val known: List<Film> = emptyList(), val work: List<Work> = emptyList(),
)

@Composable
fun PersonPage(e: Entry) {
    val id = e.arg.toLongOrNull() ?: return
    val l = e.load { Lib.ask("who", "id" to id).to<Who>() }
    var dept by rememberSaveable { mutableIntStateOf(0) }
    var whole by rememberSaveable { mutableStateOf(false) }
    val w = l.value
    Page(w?.name ?: "") {
        if (w == null) return@Page if (l.trouble != null) Trouble(l.trouble!!, Modifier.padding(Gap.edge), does = l::again) else Breathing("Reading their record", Modifier.padding(Gap.edge))
        Flow(null) {
            item("head") {
                Row(Modifier.padding(horizontal = Gap.edge).padding(top = 20.dp), Arrangement.spacedBy(18.dp), Alignment.Bottom) {
                    if (w.face.isNotEmpty()) Picture(w.face, Modifier.width(118.dp).aspectRatio(0.8f).press { Viewer.show(w.face, w.name) }, Square, ground = Stage.back, align = Alignment.TopCenter)
                    Column(Modifier.weight(1f), Arrangement.spacedBy(6.dp)) {
                        if (w.jobs.isNotEmpty()) Caps(w.jobs, lines = 2)
                        Title(w.name, Type.h2.copy(fontSize = 29.sp, lineHeight = 34.sp), lines = 4)
                        w.life.forEach { Text(it, color = ink.ink3, style = Type.small) }
                    }
                }
            }
            if (w.bio.isNotEmpty()) item("bio") {
                Column(Modifier.padding(horizontal = Gap.edge).padding(top = 20.dp), Arrangement.spacedBy(8.dp)) {
                    Text(w.bio, color = ink.ink2, style = Type.reading.copy(fontSize = 16.5.sp, lineHeight = 26.sp), maxLines = if (whole) Int.MAX_VALUE else 6, overflow = TextOverflow.Ellipsis)
                    if (!whole && w.bio.length > 330) Button("Read all of it", kind = Kind.Quiet, small = true) { whole = true }
                }
            }
            if (w.known.isNotEmpty()) {
                item("knownh") { Part("Best known for") }
                item("known") { Shelf(w.known) }
            }
            if (w.work.isNotEmpty()) item("workh") {
                Column {
                    Part("All their films", if (w.films == 0) "" else Fmt.many(w.films, "film") + if (w.seen > 0) ", ${w.seen} of them in your diary" else "")
                    if (w.work.size > 1) Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = Gap.edge).padding(bottom = 6.dp), Arrangement.spacedBy(8.dp)) {
                        w.work.forEachIndexed { i, x -> Chip(x.name, i == dept, note = "${x.films.size}") { dept = i } }
                    }
                }
            } else item("none") { Text("Wikidata links no films to them.", Modifier.padding(Gap.edge), ink.ink3, style = Type.small) }
            items(w.work.getOrNull(dept)?.films.orEmpty(), { "$dept ${it.id}" }) { FilmRow(it) }
            item("credit") { Credit(w.article) }
        }
    }
}

// ── a series, a studio, a kind, a subject ───────────────────────────────────

@Serializable
private data class Head(val name: String = "", val line: String = "", val words: String = "", val logo: String = "")

@Serializable
private data class Parts(val films: List<Film> = emptyList(), val span: String = "")

@Composable
fun SetPage(e: Entry) {
    val kind = e.arg.substringBefore(':')
    val id = e.arg.substringAfter(':').toLongOrNull() ?: return
    val head = e.load("head") { Lib.ask("set", "kind" to kind, "id" to id).to<Head>() }
    var sort by rememberSaveable { mutableStateOf("known") }
    var turn by rememberSaveable { mutableIntStateOf(0) }
    val h = head.value
    val state = rememberLazyListState()
    val series = if (kind == "series") e.load("series") { Lib.ask("series", "id" to id).to<Parts>() } else null
    val all = if (kind != "series") films(e, "$sort $turn", "set_films", "kind" to kind, "id" to id, "sort" to sort) else null
    if (all != null) More(state) { all.more() }
    Page(h?.name ?: "") {
        Flow(null, state = state) {
            item("head") {
                Column(Modifier.padding(horizontal = Gap.edge).padding(top = 20.dp, bottom = 12.dp), Arrangement.spacedBy(10.dp)) {
                    if (h != null) {
                        val line = series?.value?.let { s -> listOf(Fmt.many(s.films.size, "film"), s.span).filter { it.isNotEmpty() }.joinToString(" · ") } ?: h.line
                        if (line.isNotEmpty()) Caps(line)
                        Title(h.name, Type.h1.copy(fontSize = 31.sp, lineHeight = 37.sp), lines = 4)
                        if (h.logo.isNotEmpty()) Picture(h.logo, Modifier.width(150.dp).height(64.dp), fit = androidx.compose.ui.layout.ContentScale.Fit)
                        if (h.words.isNotEmpty()) Text(h.words, color = ink.ink2, style = Type.reading.copy(fontSize = 16.5.sp, lineHeight = 26.sp), maxLines = 8, overflow = TextOverflow.Ellipsis)
                    } else if (head.trouble != null) Trouble(head.trouble!!, does = head::again) else Breathing("")
                }
            }
            if (series != null) {
                val s = series.value
                if (s == null) item("wait") { if (series.trouble != null) Trouble(series.trouble!!, Modifier.padding(Gap.edge), does = series::again) else Breathing("Putting them in order", Modifier.padding(Gap.edge)) }
                else {
                    val seen = s.films.count { it.id in Mine.watched }
                    if (seen > 0) item("seen") { Text(if (seen == s.films.size) "You've seen them all." else "You've seen $seen of ${s.films.size}.", Modifier.padding(horizontal = Gap.edge).padding(bottom = 6.dp), ink.ink3, style = Type.small) }
                    items(s.films, { it.id }) { FilmRow(it) }
                }
            }
            if (all != null) {
                item("sort") { Orders(sort) { if (it == "random" && sort == it) turn++ else sort = it } }
                sleeves(all, "Wikidata links no films to it")
            }
        }
    }
}

// ── settings ────────────────────────────────────────────────────────────────

@Serializable
private data class Choices(val region: String = "", val archive: Boolean = true, val off_watchlist: Boolean = true, val p2p_off: Boolean = false, val addon: String = "")

@Composable
internal fun FilmSettings() = Column {
    var c by remember { mutableStateOf<Choices?>(null) }
    var regions by remember { mutableStateOf<List<Pair<String, String>>>(emptyList()) }
    LaunchedEffect(Unit) {
        regions = listOf("" to "Where this phone is") + Lib.ask("regions").asList.map { (it as JsonArray)[0].text() to it[1].text() }
        c = Lib.ask("choices").to()
    }
    val now = c ?: return@Column Breathing("", Modifier.padding(Gap.edge))
    fun choose(key: String, value: Any, new: Choices) {
        c = new
        Core.scope.launch { Lib.ask("choose", "key" to key, "value" to value); Tonight.lay() }
    }
    Group("Your own films") {
        Set.folders.texts().forEach { f -> Setting(Folders.name(f), "Looked through whenever Tubcal opens", R.drawable.ic_folder) { RoundButton(R.drawable.ic_x, "Stop looking in it") { Folders.drop(f) } } }
        Setting("Add a folder", "Tubcal sees what's in the folders you choose, and nothing else. Files under 150 MB are left out.", R.drawable.ic_plus, does = { Folders.add() })
    }
    Group("Watching") {
        Switch("Films from the Internet Archive", "Only the ones that are in the public domain, or that their makers gave away.", now.archive) { choose("archive", it, now.copy(archive = it)) }
        Switch("A film you've seen leaves your watchlist", "", now.off_watchlist) { choose("off_watchlist", it, now.copy(off_watchlist = it)) }
        if (Modules.all.any { it.peers != null }) {
            Switch("Films from other people's computers", "They can see your IP address while one plays. Only stream what you may watch.", !now.p2p_off) { choose("p2p_off", !it, now.copy(p2p_off = !it)) }
            Switch("Those on mobile data, too", "A whole film is often more than a gigabyte.", Set.peersAnywhere, !now.p2p_off) { Set.peersAnywhere = it }
        }
    }
    Group("Stremio add-on") {
        var at by remember { mutableStateOf(now.addon) }
        var said by remember { mutableStateOf("") }
        var busy by remember { mutableStateOf(false) }
        Column(Modifier.padding(horizontal = 16.dp, vertical = 14.dp), Arrangement.spacedBy(12.dp)) {
            Text("Asked for a film only when you press it on the film's page. Empty is Stremio's own Public Domain Movies.", color = ink.ink3, style = Type.small)
            Field(at, { at = it; said = "" }, Modifier.fillMaxWidth(), "https://…/manifest.json", type = androidx.compose.ui.text.input.KeyboardType.Uri)
            if (said.isNotEmpty()) Text(said, color = ink.shu, style = Type.small)
            if (at.trim() != now.addon) Button("Use it", busy = busy) {
                busy = true
                Core.scope.launch {
                    try {
                        Lib.ask("choose", "key" to "addon", "value" to at.trim())
                        c = now.copy(addon = at.trim())
                        Say.it(if (at.isBlank()) "Back to Public Domain Movies" else "The add-on answers")
                    } catch (x: Exception) {
                        said = x.words()
                    } finally {
                        busy = false
                    }
                }
            }
        }
    }
    Group("The catalogue") {
        Choose("Release days and certificates for", "", regions, now.region) { choose("region", it, now.copy(region = it)) }
        Setting("Where it comes from", "Films, people and dates are Wikidata's (CC0). Words and pictures are English Wikipedia's (CC BY-SA 4.0).", R.drawable.ic_info)
    }
}
