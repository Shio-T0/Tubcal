package tubcal.films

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
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyGridScope
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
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
import androidx.compose.ui.layout.layout
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable
import tubcal.R
import tubcal.core.Core
import tubcal.core.Entry
import tubcal.core.Nav
import tubcal.core.words
import tubcal.core.to
import tubcal.pages.RoomHead
import tubcal.ui.Breathing
import tubcal.ui.Button
import tubcal.ui.Chip
import tubcal.ui.Empty
import tubcal.ui.Flow
import tubcal.ui.Gap
import tubcal.ui.Ghost
import tubcal.ui.Grid
import tubcal.ui.Heading
import tubcal.ui.Kind
import tubcal.ui.Line
import tubcal.ui.RoomPage
import tubcal.ui.RoundButton
import tubcal.ui.Sheet
import tubcal.ui.SheetTitle
import tubcal.ui.Tab
import tubcal.ui.Title
import tubcal.ui.Trouble
import tubcal.ui.Type
import tubcal.ui.ink
import tubcal.ui.press

@Composable
fun Room(e: Entry) {
    val tabs = listOf(Tab("Home"), Tab("Discover"), Tab("Library"), Tab("Calendar"))
    RoomPage(e, "Films & Series", "", tabs, actions = {
        RoundButton(R.drawable.ic_layers, "Add-ons") { Nav.open("films-addons") }
        RoundButton(R.drawable.ic_search, "Search") { Nav.open("films-search") }
    }) { tab ->
        when (tab) {
            0 -> HomePage()
            1 -> DiscoverPage(e)
            2 -> LibraryPage(e)
            else -> CalendarPage(e)
        }
    }
}

// ── home ────────────────────────────────────────────────────────────────────

@Composable
private fun HomePage() {
    val p = Front.page
    LaunchedEffect(Unit) { Core.scope.launch { Front.look(false) } }
    Flow(null, busy = Front.busy, again = { Core.scope.launch { Front.look(true) } }) {
        if (Front.trouble.isNotEmpty()) item("bad") { Trouble(Front.trouble, Modifier.padding(horizontal = Gap.edge).padding(top = 16.dp)) { Core.scope.launch { Front.look(true) } } }
        val lead = p?.lead
        if (lead != null) item("lead") { First(lead) }
        else if (p == null || Front.busy) item("wait") {
            Column(Modifier.padding(Gap.edge), Arrangement.spacedBy(16.dp)) {
                Ghost(Modifier.fillMaxWidth().height(216.dp), Square)
                Ghost(Modifier.fillMaxWidth(0.6f).height(30.dp), Square)
            }
        } else if (Front.shelves.isEmpty() && Front.trouble.isEmpty()) item("none") {
            Empty("Nothing to show yet", "Turn on an add-on with a catalogue, or add your own folder in Settings.", R.drawable.ic_film, action = "Add-ons") { Nav.open("films-addons") }
        }
        val going = p?.going.orEmpty()
        if (going.isNotEmpty()) {
            item("going-h") { Heading("Continue watching") }
            item("going") {
                LazyRow(contentPadding = PaddingValues(horizontal = Gap.edge), horizontalArrangement = Arrangement.spacedBy(14.dp)) { items(going, { it.plays }) { Going(it, Modifier.width(212.dp)) } }
            }
        }
        val listed = p?.listed.orEmpty()
        if (listed.isNotEmpty()) {
            item("listed-h") {
                Heading("To watch", more = "All") {
                    Set.list = "watchlist"
                    Nav.tab("films", "Library")
                }
            }
            item("listed") { Shelf(listed) }
        }
        Front.shelves.forEachIndexed { i, s ->
            item("h$i") {
                if (s.key.isEmpty()) Heading(s.title) else Heading(s.title, more = "All") {
                    Discover.want = s.key
                    Nav.tab("films", "Discover")
                }
            }
            item("s$i") { Shelf(s.items) }
        }
    }
}

/** What the page opens with: what you're in the middle of, else one for today. */
@Composable
private fun First(l: Lead) = Column {
    Column(Modifier.press { Nav.open("film:${l.key}") }) {
        Still(l.still, l.band, l.series)
        Column(Modifier.padding(horizontal = Gap.edge).padding(top = 18.dp), Arrangement.spacedBy(6.dp)) {
            Title(l.title, Type.h2, lines = 3)
            if (l.label.isNotEmpty()) Text(l.label, color = ink.ink2, style = Type.body)
            if (l.words.isNotEmpty()) Text(l.words, color = ink.ink2, style = Type.small, maxLines = 3, overflow = TextOverflow.Ellipsis)
        }
    }
    Row(Modifier.padding(horizontal = Gap.edge).padding(top = 16.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
        Button(if (l.left > 0) "Resume" else "Play", Modifier.weight(1f), R.drawable.ic_play_fill) { Films.play(l.card, l.plays) }
        if (l.left <= 0 && l.key !in Mine.listed) Button("To watch", Modifier.weight(1f), R.drawable.ic_plus, Kind.Line, caps = false) { Mine.list(l.key) }
    }
    if (l.`when`.isNotEmpty()) Text(l.`when`, Modifier.padding(horizontal = Gap.edge).padding(top = 9.dp), ink.ink3, style = Type.small)
}

/** On the Today page. */
@Composable
internal fun Slip(l: Lead) = Column {
    RoomHead("films")
    Row(Modifier.fillMaxWidth().press { Nav.open("film:${l.key}") }.padding(horizontal = Gap.edge, vertical = 4.dp), Arrangement.spacedBy(16.dp)) {
        tubcal.ui.Picture(l.poster, Modifier.width(88.dp).aspectRatio(2f / 3f), Square)
        Column(Modifier.weight(1f).padding(top = 2.dp), Arrangement.spacedBy(5.dp)) {
            Title(l.title, Type.h3, lines = 3)
            val line = l.label.ifEmpty { l.card.line }
            if (line.isNotEmpty()) Text(line, color = ink.ink2, style = Type.small)
            if (l.words.isNotEmpty()) Text(l.words, color = ink.ink2, style = Type.small, maxLines = 3, overflow = TextOverflow.Ellipsis)
            if (l.`when`.isNotEmpty()) Text(l.`when`, color = ink.ink3, style = Type.small)
        }
    }
}

// ── discover ────────────────────────────────────────────────────────────────

/** The catalogue another page asked for. */
internal object Discover {
    var want by mutableStateOf("")
}

@Serializable
private data class Catalogue(val key: String, val kind: String = "", val title: String = "", val addon: String = "", val genres: List<String> = emptyList(), val needs_genre: Boolean = false)

@Serializable
private data class Slice(val items: List<Card> = emptyList(), val next: Long? = null)

/** A catalogue as far as you've scrolled it. */
private class Through(private val scope: CoroutineScope, private val shelf: String, private val genre: String) {
    var items by mutableStateOf<List<Card>>(emptyList())
    var trouble by mutableStateOf("")
    var busy by mutableStateOf(false)
    var done by mutableStateOf(false)
    private var from = 0L

    fun more() {
        if (busy || done) return
        busy = true
        trouble = ""
        scope.launch {
            try {
                val s = Lib.ask("catalogue", "shelf" to shelf, "genre" to genre, "from" to from).to<Slice>()
                val had = items.mapTo(HashSet()) { it.key }
                items = items + s.items.filter { had.add(it.key) }
                done = s.next == null
                from = s.next ?: from
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (e: Exception) {
                trouble = e.words()
            } finally {
                busy = false
            }
        }
    }
}

private val across = GridCells.Adaptive(94.dp)

private fun LazyGridScope.whole(key: String, content: @Composable () -> Unit) = item(key, { GridItemSpan(maxLineSpan) }) { content() }

/** As wide as the page itself, inside the grid's margins. */
private fun Modifier.wide() = layout { m, c ->
    val edge = Gap.edge.roundToPx()
    val p = m.measure(c.copy(minWidth = c.maxWidth + 2 * edge, maxWidth = c.maxWidth + 2 * edge))
    layout(c.maxWidth, p.height) { p.place(-edge, 0) }
}

@Composable
private fun DiscoverPage(e: Entry) {
    val l = e.load("shelves") { again -> Lib.ask("shelves", "again" to again).to<List<Catalogue>>() }
    var kind by rememberSaveable { mutableStateOf("movie") }
    var at by rememberSaveable { mutableStateOf("") }
    var genre by rememberSaveable { mutableStateOf("") }
    var choosing by remember { mutableStateOf("") }
    val all = l.value.orEmpty()
    LaunchedEffect(Discover.want, all.size) {
        all.find { it.key == Discover.want }?.let {
            kind = it.kind
            at = it.key
            genre = ""
            Discover.want = ""
        }
    }
    val some = all.filter { it.kind == kind }
    val on = some.find { it.key == at } ?: some.firstOrNull()
    val of = genre.ifEmpty { if (on?.needs_genre == true) on.genres.firstOrNull() ?: "" else "" }
    val t = on?.let { e.keep("through ${it.key} $of") { scope -> Through(scope, it.key, of) } }
    key(on?.key, of) {
        Grid(across, across = 14.dp, down = 18.dp) {
            whole("what") {
                Row(Modifier.wide().horizontalScroll(rememberScrollState()).padding(horizontal = Gap.edge).padding(top = 6.dp), Arrangement.spacedBy(8.dp)) {
                    listOf("movie" to "Films", "series" to "Series").forEach { (k, n) ->
                        Chip(n, kind == k) {
                            kind = k
                            genre = ""
                        }
                    }
                    if (some.size > 1 && on != null) Chip(on.title, false, icon = R.drawable.ic_chevron_down) { choosing = "shelf" }
                    if (on != null && on.genres.isNotEmpty()) Chip(of.ifEmpty { "All genres" }, false, icon = R.drawable.ic_chevron_down) { choosing = "genre" }
                }
            }
            if (t != null) {
                items(t.items, { it.key }) { Sleeve(it) }
                whole("more ${t.items.size}") {
                    LaunchedEffect(Unit) { t.more() }
                    if (t.trouble.isNotEmpty()) Trouble(t.trouble) { t.more() }
                    else if (!t.done) Breathing("", Modifier.padding(vertical = 18.dp))
                    else if (t.items.isEmpty()) Text("Nothing in this catalogue.", color = ink.ink2, style = Type.body)
                }
            } else whole("none") {
                if (l.trouble != null) Trouble(l.trouble!!, does = l::again)
                else if (l.busy) Breathing("Asking your add-ons")
                else Empty("No catalogue to look through", "Cinemeta has one, and other add-ons do too.", R.drawable.ic_layers, action = "Add-ons") { Nav.open("films-addons") }
            }
        }
    }
    if (choosing.isNotEmpty() && on != null) Sheet({ choosing = "" }) { close ->
        SheetTitle(if (choosing == "shelf") "Catalogue" else "Genre")
        if (choosing == "shelf") some.forEach { x ->
            Line(x.title, note = x.addon, chosen = x.key == on.key) {
                close {
                    at = x.key
                    genre = ""
                }
            }
        } else {
            if (!on.needs_genre) Line("All genres", chosen = of.isEmpty()) { close { genre = "" } }
            on.genres.forEach { g -> Line(g, chosen = g == of) { close { genre = g } } }
        }
    }
}

// ── your library ────────────────────────────────────────────────────────────

@Serializable
private data class Named(val key: String, val name: String)

@Serializable
private data class Kept(val shelves: List<Named> = emptyList(), val items: List<Card> = emptyList())

@Composable
private fun LibraryPage(e: Entry) {
    val which = Set.list
    val l = e.load("list $which ${Mine.turn}") { Lib.ask("list", "which" to which).to<Kept>() }
    // while the next copy of a list is read, the one before stays
    var shown by remember { mutableStateOf<Pair<String, Kept>?>(null) }
    l.value?.let { shown = which to it }
    LaunchedEffect(which, Mine.turn) { if (Lib.ask("fill", "which" to which).to<Int>() > 0) Mine.lay() }
    val kept = shown?.second
    Grid(across, across = 14.dp, down = 18.dp) {
        if (kept == null) return@Grid
        if (kept.shelves.size > 1) whole("which") {
            Row(Modifier.wide().horizontalScroll(rememberScrollState()).padding(horizontal = Gap.edge).padding(top = 6.dp), Arrangement.spacedBy(8.dp)) { kept.shelves.forEach { s -> Chip(s.name, s.key == which) { Set.list = s.key } } }
        }
        if (shown?.first != which) return@Grid
        items(kept.items, { it.key }) { Sleeve(it) }
        if (which == "files") whole("add") { Row { Button("Add a folder", icon = R.drawable.ic_folder, kind = Kind.Line, caps = false) { Folders.add() } } }
        else if (kept.items.isEmpty()) whole("none") { Empty("Nothing here yet", "Tap “To watch” on a title’s page to keep it here.", R.drawable.ic_library) }
    }
}

// ── the calendar ────────────────────────────────────────────────────────────

@Serializable
private data class Coming(val key: String, val plays: String = "", val title: String = "", val label: String = "", val still: String = "")

@Serializable
private data class Day(val day: String, val items: List<Coming> = emptyList())

@Composable
private fun CalendarPage(e: Entry) {
    val l = e.load("calendar ${Mine.turn}") { Lib.ask("calendar").to<List<Day>>() }
    var shown by remember { mutableStateOf<List<Day>?>(null) }
    l.value?.let { shown = it }
    val days = shown
    Flow(null, busy = l.busy, again = l::again) {
        if (days == null) item("wait") { if (l.trouble != null) Trouble(l.trouble!!, Modifier.padding(Gap.edge), does = l::again) else Breathing("", Modifier.padding(Gap.edge)) }
        else if (days.isEmpty()) item("none") { Empty("Nothing coming up", "New episodes of your series show here, and films on your list that aren’t out yet.", R.drawable.ic_calendar) }
        days?.forEach { d ->
            item(d.day) { Heading(d.day) }
            items(d.items, { it.plays }) { x ->
                Row(Modifier.fillMaxWidth().press { Nav.open("film:${x.key}") }.padding(horizontal = Gap.edge, vertical = 7.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
                    Box(Modifier.width(96.dp)) { Frame(x.still, Modifier.fillMaxWidth().aspectRatio(16f / 9f)) }
                    Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
                        Title(x.title, Type.title, lines = 1)
                        if (x.label.isNotEmpty()) Text(x.label, color = ink.ink3, style = Type.small, maxLines = 2, overflow = TextOverflow.Ellipsis)
                    }
                }
            }
        }
    }
}
