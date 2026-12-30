// The room's own page: your desk, AniList to search and your list on it, what's
// downloaded, and the sources the chapters come from.
package tubcal.read

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyGridScope
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable
import tubcal.R
import tubcal.anilist.AniList
import tubcal.anilist.Invitation
import tubcal.core.*
import tubcal.core.Entry
import tubcal.ui.*
import tubcal.ui.Line
import tubcal.ui.Sheet
import tubcal.ui.Trouble

@Composable
fun Room(e: Entry) {
    val fresh = Desk.fresh.size
    val tabs = listOf(Tab("Your desk", if (fresh > 0) "$fresh" else ""), Tab("Search"), Tab("Your list"), Tab("Downloads"), Tab("Sources"))
    LaunchedEffect(AniList.turn, AniList.connected) { Core.scope.launch { Lists.load() } }
    RoomPage(e, "Read", "", tabs) { tab ->
        when (tab) {
            0 -> OnDesk()
            1 -> Finder(e)
            2 -> YourList()
            3 -> Loads()
            else -> Stock(e)
        }
    }
}

private fun LazyGridScope.line(key: String, content: @Composable () -> Unit) = item(key, { GridItemSpan(maxLineSpan) }) { content() }

/** Titles three beside each other on a phone: two when the text is large, more where there's room. */
private val Beside @Composable get() = GridCells.Adaptive(least())

// ── your desk ───────────────────────────────────────────────────────────────

@Composable
private fun OnDesk() {
    val going = Desk.going
    val books = Desk.books
    val fresh = Desk.fresh.filter { f -> going.none { it.key == f.key } }
    val rest = books.filter { b -> going.none { it.key == b.key } && b.fresh == 0 }.sortedWith(compareBy({ it.done }, { -maxOf(it.at, it.added) }))
    val anilist = Lists.reading.filter { b -> books.none { it.key == b.key } }
    val files = Own.books.orEmpty().filter { Set.adult || !it.adult }
    LaunchedEffect(Unit) { Core.scope.launch { Own.look() } }
    Flow(null, busy = Desk.busy, again = Desk::again) {
        item("top") {
            when {
                !Desk.laid -> Ghost(Modifier.padding(Gap.edge).fillMaxWidth().height(190.dp), RoundedCornerShape(Round.l))
                going.isNotEmpty() -> InHand(going.first())
                books.isEmpty() && anilist.isEmpty() && files.isEmpty() -> Empty(
                    "Nothing on your desk yet", "Titles you start appear here, with your place in them." + if (Sources.bare) " Chapters come from sources you add." else "", R.drawable.ic_book_open, action = "Find a title",
                ) { Nav.tab("read", "Search") }
                else -> Spacer(Modifier.height(1.dp))
            }
        }
        if (Sources.bare && (books.isNotEmpty() || anilist.isNotEmpty())) item("bare") {
            Column(Modifier.padding(horizontal = Gap.edge).padding(top = 22.dp), Arrangement.spacedBy(10.dp)) {
                Text("There are no sources yet, so there’s nothing to read from.", color = ink.ink2, style = Type.small)
                Button("Add a source", icon = R.drawable.ic_plus, kind = Kind.Line, small = true, caps = false) { Nav.tab("read", "Sources") }
            }
        }
        if (going.size > 1) {
            item("goingh") { Heading("Also reading") }
            items(going.drop(1).take(6), { "g${it.key}" }) { b -> BookLine(b, straight = true) }
        }
        if (fresh.isNotEmpty()) {
            item("freshh") { Heading("New chapters") }
            item("fresh") { OnShelf(fresh) { fresh(it.fresh) } }
        }
        if (rest.isNotEmpty() || going.size > 7) {
            item("resth") { Heading(if (going.isEmpty()) "On your desk" else "Also on your desk") }
            item("rest") { OnShelf(going.drop(7) + rest) }
        }
        if (anilist.isNotEmpty()) {
            item("listh") { Heading("Reading on AniList", more = "Your list") { Nav.tab("read", "Your list") } }
            item("list") { OnShelf(anilist.take(24)) }
        }
        if (files.isNotEmpty()) {
            item("filesh") { Heading("Your files", more = "All of them") { Nav.open("read-files") } }
            item("files") { OnShelf(files.take(24)) }
        }
    }
}

/** The title you were last in, open on the desk. */
@Composable
private fun InHand(b: Book) = Column(Modifier.padding(horizontal = Gap.edge).padding(top = 22.dp).fillMaxWidth(), Arrangement.spacedBy(20.dp)) {
    Row(Modifier.press(Board, label = "Open its page") { b.open() }, Arrangement.spacedBy(20.dp)) {
        Cover(b.key, b.title, b.author, b.cover, Modifier.width(118.dp).shadow(8.dp, Board), large = true)
        Column(Modifier.weight(1f).heightIn(min = 172.dp), Arrangement.spacedBy(6.dp)) {
            Title(b.title, Type.name.copy(fontSize = 22.sp, lineHeight = 27.sp), lines = 4)
            if (b.author.isNotEmpty()) Text(b.author, color = ink.ink3, style = Type.small, maxLines = 2, overflow = TextOverflow.Ellipsis)
            Spacer(Modifier.weight(1f))
            Text(b.note, color = ink.ink2, style = Type.small)
            if (b.progress > 0f) Progress(b.progress, Modifier.padding(top = 4.dp), ink.ink2, ink.rule, 2.dp)
        }
    }
    Button(if (b.chapter.isEmpty() && b.fresh > 0) "New chapters" else if (b.chapter.isEmpty()) "Its chapters" else "Continue", Modifier.fillMaxWidth(), R.drawable.ic_book_open) { b.on() }
}

// ── search ──────────────────────────────────────────────────────────────────

@Serializable
private data class Walls(val walls: List<Listing> = emptyList(), val genres: List<String> = emptyList())

/** AniList by a name, and what it has without one. `first`: words, or "genre=Drama". */
@Composable
private fun Finder(e: Entry, first: String = "") {
    var typed by rememberSaveable { mutableStateOf(first.takeIf { !it.startsWith("genre=") } ?: "") }
    var asked by rememberSaveable { mutableStateOf(typed) }
    var wall by rememberSaveable { mutableStateOf("trending") }
    var genre by rememberSaveable { mutableStateOf(first.substringAfter("genre=", "")) }
    var choosing by remember { mutableStateOf(false) }
    LaunchedEffect(typed) {
        if (typed.trim() == asked) return@LaunchedEffect
        // AniList is asked once you've stopped
        delay(if (typed.isBlank()) 0 else 650)
        asked = typed.trim()
    }
    val all = e.load("walls") { Lib.ask("walls").to<Walls>() }.value ?: Walls()
    val p = e.keep(if (asked.isEmpty()) "wall $wall $genre" else "words $asked") { scope ->
        Pages(scope, Book::key) { after ->
            val n = after as? Int ?: 1
            val (books, more) = Lists.wall(wall, asked, if (asked.isEmpty()) genre else "", n)
            books to if (more && books.isNotEmpty()) n + 1 else null
        }
    }
    val state = rememberLazyGridState()
    LaunchedEffect(p) { snapshotFlow { state.layoutInfo.let { (it.visibleItemsInfo.lastOrNull()?.index ?: 0) >= it.totalItemsCount - 9 } to p.items.size }.collect { if (it.first && p.items.size > 0) p.more() } }
    val shown = p.items.filter { Set.adult || !it.adult }
    Grid(Beside, state = state, busy = p.busy, again = p::again, across = 14.dp, down = 20.dp) {
        line("box") { Search(typed, { typed = it }, "A title, in any language", Modifier.padding(top = 6.dp)) { asked = typed.trim() } }
        if (asked.isEmpty()) line("walls") {
            Row(Modifier.horizontalScroll(rememberScrollState()), Arrangement.spacedBy(8.dp)) {
                Chip(genre.ifEmpty { "Every genre" }, genre.isNotEmpty(), icon = R.drawable.ic_chevron_down) { choosing = true }
                all.walls.forEach { w -> Chip(w.name, w.id == wall) { wall = w.id } }
            }
        }
        items(shown, { it.key }) { b -> Tile(b) }
        line("foot") {
            when {
                p.trouble != null -> Trouble(p.trouble!!, does = p::more)
                p.busy && p.items.isEmpty() -> Ghosts()
                p.busy -> Breathing("", Modifier.padding(vertical = 14.dp))
                p.items.isEmpty() -> Empty("Nothing found", if (asked.isNotEmpty()) "AniList has no manga by that name." else "", R.drawable.ic_search)
                p.ended && shown.size < p.items.size -> Text(left(p.items.size - shown.size), color = ink.ink3, style = Type.small)
            }
        }
    }
    if (choosing) Sheet({ choosing = false }) { close ->
        SheetTitle("Genre")
        Line("Every genre", chosen = genre.isEmpty()) { close { genre = "" } }
        all.genres.forEach { g -> Line(g, chosen = g == genre) { close { genre = g } } }
    }
}

@Composable
fun FindPage(e: Entry) = Page("Search") { Finder(e, e.arg) }

// ── your list ───────────────────────────────────────────────────────────────

@Composable
private fun YourList() {
    var on by rememberSaveable { mutableStateOf("CURRENT") }
    if (!AniList.connected) return Flow(null) {
        if (AniList.known) item { Invitation("Your manga list appears here, and chapters you finish move your progress on. You can also read without an account.", Modifier.padding(Gap.edge)) }
    }
    val there = Lists.words.filter { (s, _) -> s == "CURRENT" || Lists.of(s).isNotEmpty() }
    val books = Lists.of(on).sortedByDescending { it.at }
    Grid(Beside, busy = Lists.busy, again = { Core.scope.launch { Lists.load(true) } }, across = 14.dp, down = 20.dp) {
        line("shelves") { Row(Modifier.horizontalScroll(rememberScrollState()).padding(top = 6.dp), Arrangement.spacedBy(8.dp)) { there.forEach { (s, name) -> Chip(name, s == on, note = "${Lists.of(s).size}") { on = s } } } }
        if (Lists.trouble != null) line("bad") { Trouble(Lists.trouble!!) { Core.scope.launch { Lists.load(true) } } }
        items(books, { it.key }) { b -> Tile(b) }
        if (books.isEmpty() && Lists.trouble == null) line("none") { if (Lists.shelves.isEmpty() && Lists.busy) Ghosts() else Text("Nothing on this shelf.", color = ink.ink3, style = Type.body) }
    }
}

// ── downloads ───────────────────────────────────────────────────────────────

/** A title with chapters on this phone, or on their way. */
@Serializable
internal data class Loaded(val from: String, val key: String = "", val title: String = "", val cover: String = "", val done: Int = 0, val waiting: Int = 0, val failed: Int = 0) {
    val line get() = listOfNotNull(if (done > 0) Fmt.many(done, "chapter") else null, if (waiting > 0) "$waiting on the way" else null, if (failed > 0) "$failed didn’t arrive" else null).joinToString(" · ")
}

@Composable
private fun Loads() {
    var all by remember { mutableStateOf<List<Loaded>?>(null) }
    var trouble by remember { mutableStateOf<String?>(null) }
    var turn by remember { mutableIntStateOf(0) }
    var gone by remember { mutableStateOf<Loaded?>(null) }
    // looked at again while something is coming
    LaunchedEffect(turn) {
        while (true) {
            try {
                all = Lib.ask("downloads").to<List<Loaded>>()
                trouble = null
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                trouble = e.words()
                break
            }
            if (all.orEmpty().none { it.waiting > 0 }) break
            delay(1500)
        }
    }
    fun change(what: String, l: Loaded) = Core.scope.launch {
        try {
            Lib.ask(what, "from" to l.from)
        } catch (e: Exception) {
            Say.bad(e.words())
        }
        main { turn++ }
    }
    Flow(null, busy = all == null && trouble == null, again = { turn++ }) {
        item("top") { Spacer(Modifier.height(8.dp)) }
        if (trouble != null) item("bad") { Trouble(trouble!!, Modifier.padding(Gap.edge)) { turn++ } }
        if (all?.isEmpty() == true) item("none") { Empty("No downloads", "Download a title’s chapters on its page, to read them without the internet.", R.drawable.ic_download) }
        items(all.orEmpty(), { it.from }) { l ->
            Row(Modifier.fillMaxWidth().press { Nav.open("book:${l.key.ifEmpty { l.from }}") }.padding(start = Gap.edge, end = 8.dp, top = 10.dp, bottom = 10.dp), Arrangement.spacedBy(16.dp), Alignment.CenterVertically) {
                Cover(l.key, l.title, "", l.cover, Modifier.width(48.dp))
                Column(Modifier.weight(1f), Arrangement.spacedBy(5.dp)) {
                    Title(l.title, Type.title.copy(fontSize = 16.5.sp, lineHeight = 21.sp))
                    Text(l.line, color = if (l.failed > 0 && l.waiting == 0) ink.shu else ink.ink3, style = Type.small)
                    if (l.waiting > 0) Progress(l.done / (l.done + l.waiting).toFloat(), Modifier.padding(top = 2.dp), ink.ink2, ink.rule, 2.dp)
                    if (l.failed > 0 && l.waiting == 0) Button("Try again", Modifier.padding(top = 4.dp), kind = Kind.Line, small = true) { change("download_again", l) }
                }
                RoundButton(R.drawable.ic_trash_2, "Delete the downloads of ${l.title}") { gone = l }
            }
        }
    }
    gone?.let { l -> Sure("Delete these downloads?", "${l.title} stays on your desk, with your place in it.", "Delete", { gone = null }) { change("undownload_all", l) } }
}

// ── your own files ──────────────────────────────────────────────────────────

/** The titles among the files you gave it. */
object Own {
    var books by mutableStateOf<List<Book>?>(null)
        private set
    var trouble by mutableStateOf<String?>(null)
        private set
    private var busy = false

    /** What's there; `again` reads the folders themselves once more. */
    suspend fun look(again: Boolean = false) {
        if (busy) return
        busy = true
        try {
            if (again) Lib.ask("files_scan")
            do {
                val v = Lib.ask("files")
                val now = v.list("books").to<List<Book>>()
                main {
                    books = now
                    trouble = null
                }
                val more = v.b("scanning")
                if (more) delay(1200)
            } while (more)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            main { trouble = e.words() }
        } finally {
            busy = false
        }
    }
}

@Composable
fun FilesPage(e: Entry) = Page("Your files") {
    val books = Own.books?.filter { Set.adult || !it.adult }
    val l = e.load("files") { Own.look(it) }
    Grid(Beside, busy = l.busy, again = l::again, across = 14.dp, down = 20.dp) {
        if (Own.trouble != null) line("bad") { Trouble(Own.trouble!!, does = l::again) }
        items(books.orEmpty(), { it.key }) { b -> Tile(b) }
        if (books == null && Own.trouble == null) line("wait") { Ghosts() }
        if (books?.isEmpty() == true) line("none") { Empty("No files", "Add files of your own under Sources: CBZ, ZIP and EPUB.", R.drawable.ic_folder, action = "Sources") { Nav.tab("read", "Sources") } }
    }
}
