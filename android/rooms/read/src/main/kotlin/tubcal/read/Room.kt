package tubcal.read

import androidx.compose.foundation.border
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import tubcal.R
import tubcal.anilist.AniList
import tubcal.anilist.Invitation
import tubcal.core.*
import tubcal.core.Entry
import tubcal.ui.*
import tubcal.ui.Trouble

@Composable
fun Room(e: Entry) {
    val fresh = Desk.fresh.size
    val tabs = listOf(Tab("Your desk", if (fresh > 0) "$fresh" else ""), Tab("Find"), Tab("AniList"))
    LaunchedEffect(AniList.turn, AniList.connected) { Core.scope.launch { Lists.load() } }
    RoomPage(e, "Read", "", tabs, actions = { RoundButton(R.drawable.ic_search, "Find a book on every site") { Nav.open("read-find") } }) { tab ->
        when (tab) {
            0 -> OnDesk()
            1 -> SitesTab(e)
            else -> YourList()
        }
    }
}

// ── your desk ───────────────────────────────────────────────────────────────

private val shelves = listOf("manga" to "Manga", "webtoon" to "Webtoons", "novel" to "Light novels", "webnovel" to "Web novels")

@Composable
private fun OnDesk() {
    val going = Desk.going
    val books = Desk.books
    val anilist = Lists.reading
    Flow(null, busy = Desk.busy, again = Desk::again) {
        item("top") {
            when {
                !Desk.laid -> Ghost(Modifier.padding(Gap.edge).fillMaxWidth().height(190.dp), RoundedCornerShape(Round.l))
                going.isNotEmpty() -> OpenBook(going.first())
                books.isEmpty() && anilist.isEmpty() -> Empty(
                    "Nothing on your desk yet",
                    "A book lands here when you start reading it, with your place in it. Look under Find: manga, webtoons and novels that their publishers and authors give away.", R.drawable.ic_book_open,
                )
                else -> Spacer(Modifier.height(1.dp))
            }
        }
        if (going.size > 1) {
            item("goingh") { Heading("Going on") }
            items(going.drop(1).take(6), { "g${it.key}" }) { b -> BookLine(b, straight = true) }
        }
        val fresh = Desk.fresh.filter { f -> going.none { it.key == f.key } }
        if (fresh.isNotEmpty()) {
            item("freshh") { Heading("New chapters") }
            item("fresh") { OnShelf(fresh) { if (it.fresh == 1) "A new chapter" else "${it.fresh} new chapters" } }
        }
        shelves.forEach { (kind, name) ->
            val here = books.filter { it.kind == kind }.sortedByDescending { maxOf(it.at, it.added) }
            val all = here + anilist.filter { b -> b.kind == kind && here.none { it.key == b.key } }
            if (all.isNotEmpty()) {
                item("h$kind") { Heading(name, note = "${all.size}") }
                item(kind) { OnShelf(all) }
            }
        }
    }
}

/** The book you were last in, open on the desk. */
@Composable
private fun OpenBook(b: Book) {
    val shape = RoundedCornerShape(Round.l)
    Column(Modifier.padding(horizontal = Gap.edge).padding(top = 18.dp).fillMaxWidth().background(ink.panel, shape).border(1.dp, ink.rule, shape).press(shape) { b.on() }.padding(18.dp), Arrangement.spacedBy(18.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(18.dp)) {
            Cover(b, Modifier.width(112.dp).shadow(10.dp, Board), large = true)
            Column(Modifier.weight(1f).heightIn(min = 160.dp), Arrangement.spacedBy(7.dp)) {
                Kicker(b.origin, lines = 2)
                Title(b.title, Type.name.copy(fontSize = 22.sp, lineHeight = 27.sp), lines = 4)
                Facts(b.author)
                Spacer(Modifier.weight(1f))
                Text(b.note, color = ink.ink2, style = Type.small)
                if (b.progress > 0f) Progress(b.progress, Modifier, ink.ink2, ink.rule, 2.dp)
            }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Button(if (b.chapter.isNotEmpty()) "Read on" else if (b.fresh > 0) "New chapters" else "What comes next", Modifier.weight(1f), R.drawable.ic_book_open) { b.on() }
            RoundButton(R.drawable.ic_list, "Its contents", kind = Kind.Line, size = 48.dp) { b.open() }
        }
    }
}

// ── the sites and their lists ───────────────────────────────────────────────

private object Sites {
    var all by mutableStateOf<List<Site>>(emptyList())
    suspend fun look() {
        if (all.isEmpty()) all = Lib.ask("sources").to()
    }

    val on get() = all.filter { it.id !in Set.off }
}

@Composable
private fun SitesTab(e: Entry) {
    LaunchedEffect(Unit) { Sites.look() }
    val sites = Sites.on
    var site by rememberSaveable { mutableStateOf("") }
    var list by rememberSaveable { mutableStateOf("") }
    if (Sites.all.isEmpty()) return
    if (sites.isEmpty()) return Empty("Every site is switched off", "Settings, Read, has the list of them.", R.drawable.ic_library, action = "Open Settings") { Nav.open("settings:read") }
    val at = sites.firstOrNull { it.id == site } ?: sites.first()
    val from = at.lists.firstOrNull { it.id == list } ?: at.lists.first()
    val books = e.load("${at.id} ${from.id}") { Lib.ask("browse", "site" to at.id, "list" to from.id).to<List<Book>>() }
    val shown = books.value.orEmpty().filter { Set.adult || !it.adult }
    val hidden = books.value.orEmpty().size - shown.size
    Flow(null, busy = books.busy, again = books::again) {
        item("sites") {
            LazyRow(contentPadding = PaddingValues(horizontal = Gap.edge, vertical = 16.dp), horizontalArrangement = Arrangement.spacedBy(18.dp)) {
                items(sites, { it.id }) { s ->
                    Column(Modifier.width(66.dp).press(RoundedCornerShape(Round.s), role = androidx.compose.ui.semantics.Role.Tab) { site = s.id; list = "" }, Arrangement.spacedBy(7.dp), Alignment.CenterHorizontally) {
                        Seal(s.seal, size = 52.dp, on = s == at)
                        Text(if (s.id == "ao3") "AO3" else s.name, color = if (s == at) ink.ink else ink.ink3, style = Type.tiny.copy(fontWeight = FontWeight.W600), maxLines = 1, softWrap = false)
                    }
                }
            }
        }
        item("about") { Text(at.about, Modifier.padding(horizontal = Gap.edge), ink.ink2, style = Type.small) }
        item("lists") { Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = Gap.edge, vertical = 14.dp), Arrangement.spacedBy(8.dp)) { at.lists.forEach { l -> Chip(l.name, l == from) { list = l.id } } } }
        if (books.trouble != null) item("bad") { Trouble(books.trouble!!, Modifier.padding(horizontal = Gap.edge), does = books::again) }
        if (books.value == null && books.trouble == null) items(6) { Ghosts() }
        // a site that says what its books are about has them in lines; one with covers alone, on a wall
        if (shown.any { it.summary.isNotEmpty() }) items(shown, { it.key }) { b -> BookLine(b, about = true) }
        else items(shown.chunked(3), { it.first().key }) { row -> Wall(row) }
        if (hidden > 0) item("hidden") { Text(left(hidden), Modifier.padding(Gap.edge), ink.ink3, style = Type.small) }
        if (books.value?.isEmpty() == true) item("none") { Text("The site's list is empty right now.", Modifier.padding(Gap.edge), ink.ink3, style = Type.small) }
    }
}

private fun left(n: Int) = if (n == 1) "One work marked for adults is left out. Settings has the choice." else "$n works marked for adults are left out. Settings has the choice."

@Composable
private fun Ghosts() = Row(Modifier.padding(horizontal = Gap.edge, vertical = 10.dp), Arrangement.spacedBy(16.dp)) {
    Ghost(Modifier.width(72.dp).aspectRatio(0.7f), Board)
    Column(Modifier.weight(1f), Arrangement.spacedBy(9.dp)) {
        Ghost(Modifier.fillMaxWidth(0.8f).height(18.dp))
        Ghost(Modifier.fillMaxWidth(0.4f).height(13.dp))
        Ghost(Modifier.fillMaxWidth().height(13.dp))
        Ghost(Modifier.fillMaxWidth(0.9f).height(13.dp))
    }
}

// ── every site at once ──────────────────────────────────────────────────────

private class Answers(val site: Site) {
    var books by mutableStateOf<List<Book>?>(null)
    var trouble by mutableStateOf<String?>(null)
}

@Composable
fun FindPage(e: Entry) {
    var typed by rememberSaveable { mutableStateOf(e.arg) }
    var asked by rememberSaveable { mutableStateOf(e.arg) }
    LaunchedEffect(typed) {
        if (typed.trim() != asked) {
            // six sites are asked: only once you've stopped
            delay(if (typed.isBlank()) 0 else 800)
            asked = typed.trim()
        }
    }
    LaunchedEffect(Unit) { Sites.look() }
    Page("Find a book") {
        Column {
            Search(typed, { typed = it }, "A title or an author", Modifier.padding(horizontal = Gap.edge, vertical = 12.dp), open = e.arg.isEmpty()) { asked = typed.trim() }
            Rule()
            if (asked.isEmpty() || Sites.all.isEmpty()) return@Column Text(
                "Every site you have on is asked: ${Sites.on.joinToString(", ") { it.name }}. The two Japanese ones know titles in Japanese.", Modifier.padding(Gap.edge), ink.ink3, style = Type.small,
            )
            val all = e.keep("find $asked") { scope ->
                Sites.on.map { s ->
                    Answers(s).also { a ->
                        scope.launch {
                            try {
                                a.books = Lib.ask("search", "site" to s.id, "q" to asked).to<List<Book>>()
                            } catch (x: Exception) {
                                if (x is kotlinx.coroutines.CancellationException) throw x
                                a.trouble = x.words()
                                a.books = emptyList()
                            }
                        }
                    }
                }
            }
            val waiting = all.filter { it.books == null }
            val hidden = all.sumOf { a -> a.books.orEmpty().count { it.adult && !Set.adult } }
            Flow(e) {
                // the list holds on to what's first on screen: with this first, a site that answers late is seen above the others
                item("top") { Spacer(Modifier.height(1.dp)) }
                all.forEach { a ->
                    val books = a.books.orEmpty().filter { Set.adult || !it.adult }
                    if (books.isNotEmpty()) {
                        item("h${a.site.id}") {
                            Row(Modifier.padding(horizontal = Gap.edge).padding(top = 28.dp, bottom = 12.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                                Seal(a.site.seal)
                                Text(a.site.name, Modifier.weight(1f), style = Type.h3)
                                Text(if (books.size > 12) "the first 12" else "${books.size}", color = ink.ink3, style = Type.small)
                            }
                        }
                        item(a.site.id) { OnShelf(books.take(12)) { b -> b.note.ifEmpty { b.line.ifEmpty { b.author } } } }
                    }
                }
                item("foot") {
                    Column(Modifier.padding(Gap.edge), Arrangement.spacedBy(10.dp)) {
                        when {
                            waiting.isNotEmpty() -> Breathing(if (waiting.size == 1) "Asking ${waiting[0].site.name}" else "Asking ${waiting.size} sites")
                            all.all { it.books.orEmpty().isEmpty() } -> Text("None of the sites has a book by that name.", color = ink.ink3, style = Type.small)
                        }
                        if (hidden > 0) Text(left(hidden), color = ink.ink3, style = Type.small)
                        all.filter { it.trouble != null }.forEach { Text("${it.site.name}: ${it.trouble}", color = ink.ink3, style = Type.small) }
                    }
                }
            }
        }
    }
}

// ── your AniList ────────────────────────────────────────────────────────────

@Composable
private fun YourList() {
    var on by rememberSaveable { mutableStateOf("CURRENT") }
    if (!AniList.connected) return Flow(null) {
        if (AniList.known) item { Invitation("Connect it to have your manga and novels here, and chapters you finish counted on your list. Books are read without it too.", Modifier.padding(Gap.edge)) }
    }
    val there = Lists.words.filter { (s, _) -> s == "CURRENT" || Lists.of(s).isNotEmpty() }
    val books = Lists.of(on).sortedByDescending { it.at }
    Flow(null, busy = Lists.busy, again = { Core.scope.launch { Lists.load(true) } }) {
        item("shelves") { Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = Gap.edge, vertical = 14.dp), Arrangement.spacedBy(8.dp)) { there.forEach { (s, name) -> Chip(name, s == on, note = "${Lists.of(s).size}") { on = s } } } }
        if (Lists.trouble != null) item("bad") { Trouble(Lists.trouble!!, Modifier.padding(horizontal = Gap.edge)) { Core.scope.launch { Lists.load(true) } } }
        if (books.isEmpty() && Lists.shelves.isEmpty() && Lists.busy) items(5) { Ghosts() }
        else if (books.isEmpty() && Lists.trouble == null) item("none") { Empty("Nothing on this shelf", "What you put on it at AniList shows up here.") }
        items(books, { "${it.media}" }) { b -> BookLine(b, listOf(b.word, b.note).filter { it.isNotEmpty() }.joinToString(" · ")) }
    }
}
