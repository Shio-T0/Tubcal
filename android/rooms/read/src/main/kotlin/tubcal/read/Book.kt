// A title's page. What it is, from AniList: its cover, its own name upright beside it like
// on a book's spine, who made it and what it's about. Under that its chapters, from the
// source that has it, and the facts, the characters and what belongs to it.
package tubcal.read

import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject
import tubcal.R
import tubcal.anilist.AniList
import tubcal.core.*
import tubcal.core.Entry
import tubcal.pages.SaveButton
import tubcal.ui.*
import tubcal.ui.Line
import tubcal.ui.Sheet
import tubcal.ui.Trouble

private const val STRETCH = 100

@Composable
fun BookPage(e: Entry) {
    val o = e.keep("opening") { Opening(e.arg, it) }
    val turn = Desk.turn
    LaunchedEffect(turn) { o.refresh() }
    LaunchedEffect(o.moved) { o.moved?.let { Nav.replace("book:$it") } }
    val a = o.about
    val b = o.book
    val state = rememberLazyListState()
    val related = a?.related.orEmpty().filter { Set.adult || !it.adult }
    val liked = a?.liked.orEmpty().filter { Set.adult || !it.adult }
    val tabs = listOfNotNull("Chapters", "Details".takeIf { a != null }, "Characters".takeIf { a?.characters?.isNotEmpty() == true }, "Related".takeIf { related.isNotEmpty() || liked.isNotEmpty() })
    var tab by rememberSaveable { mutableStateOf("Chapters") }
    val on = tab.takeIf { it in tabs } ?: "Chapters"
    var newest by rememberSaveable { mutableStateOf(false) }
    var stretch by rememberSaveable { mutableIntStateOf(-1) }
    var held by remember { mutableStateOf<Chapter?>(null) }
    var sheet by remember { mutableStateOf("") }
    val title = a?.title ?: o.known?.title ?: b?.title ?: ""

    val order = remember(b?.chapters, newest) { b?.chapters.orEmpty().let { if (newest) it.reversed() else it } }
    // it opens on the stretch you're in
    val at = remember(order, b?.start) { order.indexOfFirst { it.id == b?.start?.id }.coerceAtLeast(0) }
    val here = if (stretch < 0) at / STRETCH else stretch.coerceAtMost((order.size - 1).coerceAtLeast(0) / STRETCH)
    val scope = rememberCoroutineScope()

    BoxWithConstraints(Modifier.fillMaxSize()) {
        val n = ((maxWidth - Gap.edge * 2 + 14.dp) / (least() + 14.dp)).toInt().coerceIn(2, 8)
        Flow(null, state = state, busy = o.busy, again = o::again) {
            item("top") {
                Column(Modifier.statusBarsPadding().padding(top = 58.dp, bottom = 18.dp)) {
                    if (o.trouble != null) Trouble(o.trouble!!, Modifier.padding(horizontal = Gap.edge), does = o::again)
                    if (o.trouble == null || title.isNotEmpty()) Front(o, title)
                    if (title.isNotEmpty()) Doing(o) { sheet = "shelf" }
                    (a?.summary?.ifEmpty { null } ?: b?.summary)?.takeIf { it.isNotEmpty() }?.let { Summary(it) }
                    if (a == null && o.quiet != null && o.trouble == null) Trouble(o.quiet!!, Modifier.padding(horizontal = Gap.edge).padding(top = 18.dp), does = o::ask)
                    if (!o.titled && a != null) Row(Modifier.padding(start = Gap.edge, end = 8.dp, top = 14.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
                        Text("From your own files. The details are AniList’s.", Modifier.weight(1f), ink.ink3, style = Type.small)
                        Button("Another title?", kind = Kind.Quiet, small = true) { sheet = "another" }
                    }
                }
            }
            if (title.isEmpty()) return@Flow
            item("tabs") { Tabs(tabs.map { Tab(it) }, tabs.indexOf(on)) { tab = tabs[it] } }
            when (on) {
                "Chapters" -> if (b == null) item("nowhere") { Nowhere(o) { sheet = "naming" } } else {
                    item("from") { From(o, b, newest, { sheet = "sources" }, { sheet = "downloads" }) { newest = !newest; stretch = -1 } }
                    if (order.size > STRETCH) item("stretches") { Stretches(order, here) { stretch = it } }
                    chapters(order.drop(here * STRETCH).take(STRETCH), b) { held = it }
                    if (order.size > (here + 1) * STRETCH) item("more") {
                        Button("Show ${minOf(STRETCH, order.size - (here + 1) * STRETCH)} more", Modifier.padding(horizontal = Gap.edge, vertical = 16.dp).fillMaxWidth(), kind = Kind.Line, caps = false) {
                            stretch = here + 1
                            scope.launch { state.scrollToItem(2) }
                        }
                    }
                }
                "Details" -> details(a!!)
                "Characters" -> characters(a!!, n)
                "Related" -> {
                    if (related.isNotEmpty()) wall("Same series", related, n)
                    if (liked.isNotEmpty()) wall("Readers also like", liked, n)
                }
            }
        }
        if (title.isNotEmpty()) Held(state, 1, tabs.map { Tab(it) }, tabs.indexOf(on)) { tab = tabs[it] }
        TopBar(title, scrolled(state, 6.dp, 60.dp)) {
            if (title.isNotEmpty()) SaveButton(item(o, title))
            val site = a?.site ?: b?.url?.takeIf { it.startsWith("https://") }
            if (!site.isNullOrEmpty()) RoundButton(R.drawable.ic_share, "Share") { Window.share(site, title) }
        }
    }

    held?.let { c -> b?.let { ChapterSheet(o, it, c) { held = null } } }
    when (sheet) {
        "shelf" -> ShelfSheet(o.media, title) { sheet = "" }
        "sources" -> if (b != null) SourceSheet(o, b, { sheet = "" }) { sheet = "naming" }
        "naming" -> Naming(o) { sheet = "" }
        "downloads" -> if (b != null) DownloadSheet(o, b, { sheet = "" }) { sheet = "delete" }
        "delete" -> Sure("Delete what’s downloaded?", "The chapters stay listed, and your place in them stays.", "Delete", { sheet = "" }) { o.download("delete") }
        "another" -> Sure("Is it another title?", "What AniList says goes from this page. The file and your place in it stay.", "Yes", { sheet = "" }, danger = false) { o.another() }
    }
}

/** As Saved keeps it, here and on the computer. */
private fun item(o: Opening, title: String): JsonObject {
    val author = o.about?.makers?.firstOrNull()?.name ?: o.known?.author ?: o.book?.author ?: ""
    val words = o.about?.summary ?: o.book?.summary ?: ""
    return of(
        "id" to "read:${o.key}", "platform" to "read", "title" to title, "url" to (o.about?.site ?: ""), "thumbnail" to (o.about?.cover ?: o.known?.cover)?.takeIf { it.startsWith("http") }, "source" to author,
        "summary" to if (words.length <= 300) words else words.take(300).substringBeforeLast(' ') + "…",
        "extra" to of("kind" to "book", "key" to o.key, "book_kind" to (o.known?.kind ?: o.book?.kind ?: "manga"), "author" to author, "native" to (o.about?.native ?: "")),
    )
}

// ── what it is ──────────────────────────────────────────────────────────────

private val tall = 198.dp

/** The cover, and beside it its own title upright with its seal; a title that can't stand has its name there. */
@Composable
private fun Front(o: Opening, title: String) {
    val a = o.about
    val cover = a?.cover?.ifEmpty { null } ?: o.known?.cover?.ifEmpty { null } ?: o.book?.cover ?: ""
    val author = o.known?.author ?: o.book?.author ?: ""
    val stands = a?.signs?.isNotEmpty() == true
    Row(Modifier.padding(horizontal = Gap.edge), Arrangement.spacedBy(20.dp)) {
        val shape = Modifier.height(tall).aspectRatio(0.68f)
        if (title.isEmpty()) Ghost(shape, Board)
        else Cover(o.key, title, author, cover, shape.shadow(10.dp, Board).then(if (cover.isNotEmpty()) Modifier.press(Board, label = "View cover") { viewCover(cover, title) } else Modifier), large = true)
        if (stands) Box(Modifier.weight(1f).height(tall), Alignment.TopEnd) { Spine(a) }
        else Column(Modifier.weight(1f).heightIn(min = tall), Arrangement.spacedBy(6.dp, Alignment.CenterVertically)) { Name(o, title) }
    }
    Column(Modifier.padding(horizontal = Gap.edge).padding(top = if (stands) 22.dp else 14.dp), Arrangement.spacedBy(6.dp)) {
        if (stands) Name(o, title)
        Names(o)
    }
}

@Composable
private fun Spine(a: About) {
    // a long one takes two lines, read from the right
    val each = if (a.signs.size > 9) (a.signs.size + 1) / 2 else a.signs.size
    val size = minOf(24.dp, tall / (each * 1.13f))
    Row(Modifier.height(tall).clearAndSetSemantics { contentDescription = a.native }, Arrangement.spacedBy(10.dp)) {
        if (a.stamp.isNotEmpty()) Column(Modifier.align(Alignment.Bottom).border(1.dp, ink.shu, RoundedCornerShape(3.dp)).padding(horizontal = 4.dp, vertical = 5.dp)) { a.stamp.forEach { Sign(it.toString(), 12.5.dp, ink.shu, FontWeight.W600) } }
        a.signs.chunked(each).reversed().forEach { line -> Column { line.forEach { Sign(it, size, ink.ink2, FontWeight.W500) } } }
    }
}

/** One sign in a square of its own; it doesn't grow with the text, it has its place on the page. */
@Composable
private fun Sign(s: String, size: Dp, tint: Color, weight: FontWeight) = Box(Modifier.size(size * 1.13f), Alignment.Center) {
    val sp = with(LocalDensity.current) { size.toSp() }
    // a sign is as large as its square: nothing of it is to be cut off
    Text(s, Modifier.wrapContentSize(unbounded = true), tint, overflow = TextOverflow.Visible, style = Type.title.copy(fontFamily = FontFamily.Serif, fontSize = sp, lineHeight = sp * 1.13f, fontWeight = weight, letterSpacing = 0.sp, localeList = Face.japanese), softWrap = false)
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Name(o: Opening, title: String) {
    val a = o.about
    val state = a?.status ?: o.book?.state ?: ""
    FlowRow(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        if (a?.over?.isNotEmpty() == true) Kicker(a.over, lines = 2)
        if (state.isNotEmpty()) Kicker(state, color = ink.shu)
        if (a?.adult == true) Kicker("18+", color = ink.shu)
    }
    Title(title, if (title.length > 44) Type.name.copy(fontSize = 21.sp, lineHeight = 27.sp) else Type.name, lines = 6)
}

/** Its other names, and who made it. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Names(o: Opening) {
    val a = o.about
    if (a?.romaji?.isNotEmpty() == true) Text(a.romaji, color = ink.ink3, style = Type.small)
    if (a?.native?.isNotEmpty() == true && a.signs.isEmpty()) Text(a.native, color = ink.ink3, style = Type.small.copy(fontFamily = Face.serifOf(a.native)))
    val author = o.known?.author ?: o.book?.author ?: ""
    if (a?.makers?.isNotEmpty() == true) FlowRow(Modifier.padding(top = 6.dp), Arrangement.spacedBy(22.dp), Arrangement.spacedBy(6.dp)) {
        a.makers.forEach { p ->
            Column(Modifier.press(RoundedCornerShape(4.dp)) { person("person", "staff", p.id) }) {
                Text(p.name, color = ink.ink2, style = Type.body)
                if (p.role.isNotEmpty()) Text(p.role, color = ink.ink3, style = Type.tiny)
            }
        }
    } else if (author.isNotEmpty()) Text(author, Modifier.padding(top = 4.dp), ink.ink2, style = Type.body)
}

/** A page of the Anime room, else AniList's own. */
private fun person(page: String, there: String, id: Long) = if (Modules.has("anime")) Nav.open("$page:$id") else Window.web("https://anilist.co/$there/$id")

/** The way in, and where it stands with you. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Doing(o: Opening, shelf: () -> Unit) = Column(Modifier.padding(horizontal = Gap.edge).padding(top = 22.dp), Arrangement.spacedBy(10.dp)) {
    val s = o.book?.start
    val spot = Lists.spot(o.media)
    val listed = AniList.connected && o.media > 0 && Lists.known(o.media) != null
    if (s != null) Button(s.label, Modifier.fillMaxWidth(), R.drawable.ic_book_open) { Nav.open("reading:${o.key}:${s.id}") }
    else if (o.looking || o.opened == null && o.trouble == null) Button("Start reading", Modifier.fillMaxWidth(), busy = true) {}
    val words = listOf(s?.note ?: "", if (listed && (spot?.progress ?: 0) > 0) "AniList: chapter ${spot!!.progress}" else "").filter { it.isNotEmpty() }
    if (words.isNotEmpty()) Text(words.joinToString("  ·  "), color = ink.ink3, style = Type.small, maxLines = 2, overflow = TextOverflow.Ellipsis)
    FlowRow(Modifier.padding(top = 2.dp), Arrangement.spacedBy(8.dp), Arrangement.spacedBy(8.dp)) {
        val kept = Desk.books.any { it.key == o.key }
        Button(if (kept) "On your desk" else "Keep on desk", icon = if (kept) R.drawable.ic_check else R.drawable.ic_plus, kind = if (kept) Kind.Soft else Kind.Line, small = true, caps = false) { Desk.keep(o.key, !kept) }
        if (listed) Button(spot?.let { Lists.word(it.status) }?.ifEmpty { null } ?: "Add to AniList", icon = if (spot != null) R.drawable.ic_list else R.drawable.ic_plus, kind = if (spot != null) Kind.Soft else Kind.Line, small = true, caps = false, does = shelf)
    }
}

@Composable
private fun ShelfSheet(id: Long, title: String, away: () -> Unit) = Sheet(away) { close ->
    val now = Lists.spot(id)?.status ?: ""
    SheetTitle(title, "On your AniList")
    Lists.words.forEach { (s, name) ->
        Line(name, chosen = s == now) {
            close {
                if (s != now) Core.scope.launch {
                    try {
                        Lists.put(id, s)
                        Say.it("Changed to $name on AniList")
                    } catch (e: Exception) {
                        Say.bad(e.words())
                    }
                }
            }
        }
    }
}

/** What it's about: a few lines, then all of it. */
@Composable
private fun Summary(words: String) {
    var whole by rememberSaveable { mutableStateOf(false) }
    var long by remember { mutableStateOf(false) }
    Column(Modifier.padding(horizontal = Gap.edge).padding(top = 22.dp).then(if (long) Modifier.touch { whole = !whole } else Modifier), Arrangement.spacedBy(6.dp)) {
        Text(if (whole) words else remember(words) { words.replace(Regex("\\s+"), " ") }, color = ink.ink2, style = Type.body.copy(lineHeight = 24.sp), maxLines = if (whole) Int.MAX_VALUE else 4, overflow = TextOverflow.Ellipsis, onTextLayout = { if (!whole) long = it.hasVisualOverflow })
        if (long) Text(if (whole) "Less" else "More", color = ink.ink3, style = Type.small.copy(fontWeight = FontWeight.W600))
    }
}

// ── the chapters ────────────────────────────────────────────────────────────

private fun silent(l: List<String>) = when {
    l.isEmpty() -> ""
    l.size == 1 -> "${l[0]} didn’t answer."
    l.size > 4 -> "${l.size} of them didn’t answer."
    else -> "${l.dropLast(1).joinToString(", ")} and ${l.last()} didn’t answer."
}

/** Nothing to read yet: it's being looked for, or why there's nothing. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Nowhere(o: Opening, naming: () -> Unit) = Column(Modifier.padding(horizontal = Gap.edge).padding(top = 26.dp), Arrangement.spacedBy(12.dp)) {
    val now = o.opened
    val n = Sources.count ?: 0
    if (now == null || o.looking) return@Column Breathing(if (!o.titled) "Reading its chapters" else if (n > 1) "Looking in your $n sources" else "Looking for its chapters")
    Text(when (now.state) { "none" -> "Not in your sources"; "bare" -> "No sources yet"; "novel" -> "A novel"; else -> "Its source didn’t answer" }, style = Type.h3)
    if (now.said.isNotEmpty()) Text(now.said, color = ink.ink2, style = Type.body)
    if (now.silent.isNotEmpty()) Text(silent(now.silent), color = ink.ink2, style = Type.body)
    if (now.state != "novel") FlowRow(Modifier.padding(top = 4.dp), Arrangement.spacedBy(8.dp), Arrangement.spacedBy(8.dp)) {
        if (now.state != "bare") {
            Button("Search under another name", icon = R.drawable.ic_search, kind = Kind.Line, small = true, does = naming)
            Button("Look again", icon = R.drawable.ic_refresh_cw, kind = Kind.Line, small = true) { o.search() }
        }
        Button(if (now.state == "bare") "Add a source" else "Sources", icon = R.drawable.ic_layers, kind = Kind.Line, small = true) { Nav.open("read-sources") }
    }
}

/** Which source they're from, how many there are, and what can be done with them all. */
@Composable
private fun From(o: Opening, b: Contents, newest: Boolean, sources: () -> Unit, downloads: () -> Unit, turn: () -> Unit) = Column(Modifier.padding(top = 10.dp, bottom = 4.dp)) {
    Row(Modifier.fillMaxWidth().padding(end = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f).then(if (o.titled) Modifier.press(label = "Choose another source", does = sources) else Modifier).padding(start = Gap.edge, top = 8.dp, bottom = 8.dp), Arrangement.spacedBy(2.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(b.source, Modifier.weight(1f, false), style = Type.strong, maxLines = 1, overflow = TextOverflow.Ellipsis)
                if (o.titled) Glyph(R.drawable.ic_chevron_down, 15.dp, ink.ink3)
                if (o.seeking) Turning(12.dp)
            }
            Text(listOf(Fmt.many(b.open, "chapter"), o.coming.ifEmpty { b.latest }).filter { it.isNotEmpty() }.joinToString("  ·  "), color = ink.ink3, style = Type.small)
        }
        if (b.downloads.isNotEmpty()) RoundButton(R.drawable.ic_download, "Download", does = downloads)
        if (b.chapters.size > 1) RoundButton(R.drawable.ic_list_ordered, if (newest) "Oldest first" else "Newest first", lit = newest, does = turn)
    }
    if (b.locked.isNotEmpty()) Text(b.locked, Modifier.padding(horizontal = Gap.edge).padding(top = 4.dp, bottom = 6.dp), ink.ink3, style = Type.small)
}

/** Every source that has it. */
@Composable
private fun SourceSheet(o: Opening, b: Contents, away: () -> Unit, naming: () -> Unit) = Sheet(away) { close ->
    val offers = o.opened?.offers.orEmpty().filter { it.chapters > 0 || it.from == b.from }
    SheetTitle("Read from", note = silent(o.opened?.silent.orEmpty()))
    if (offers.none { it.from == b.from }) Line(b.source, note = Fmt.many(b.open, "chapter"), chosen = true) { close {} }
    offers.forEach { x -> Line(x.source, note = x.line, chosen = x.from == b.from) { close { o.choose(x.from) } } }
    Rule(Modifier.padding(vertical = 6.dp))
    Line("Search again", R.drawable.ic_refresh_cw) { close { o.search() } }
    Line("Search under another name", R.drawable.ic_search) { close(naming) }
}

/** Looked for by a name of yours, when the sources call it something else. */
@Composable
private fun Naming(o: Opening, away: () -> Unit) = Sheet(away, tall = true) { close ->
    var name by rememberSaveable { mutableStateOf("") }
    var found by remember { mutableStateOf<Late?>(null) }
    var busy by remember { mutableStateOf(false) }
    var bad by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    fun go() {
        if (busy || name.isBlank()) return
        busy = true
        bad = null
        scope.launch {
            try {
                found = Lib.ask("by_name", "q" to name.trim()).to<Late>()
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                bad = e.words()
            } finally {
                busy = false
            }
        }
    }
    SheetTitle("Search under another name")
    Search(name, { name = it }, "Its name in your sources", Modifier.padding(horizontal = Gap.edge).padding(bottom = 10.dp), open = true) { go() }
    if (busy) Breathing("Looking in your sources", Modifier.padding(horizontal = Gap.edge, vertical = 14.dp))
    bad?.let { Trouble(it, Modifier.padding(horizontal = Gap.edge)) }
    val f = found
    if (busy || f == null) return@Sheet
    f.offers.forEach { x ->
        Row(Modifier.fillMaxWidth().press { close { o.choose(x.from) } }.padding(horizontal = Gap.edge, vertical = 9.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
            Cover(x.from, x.title, "", x.cover, Modifier.width(42.dp))
            Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
                Title(x.title)
                Text(listOf(x.source, x.author).filter { it.isNotEmpty() }.joinToString(" · "), color = ink.ink3, style = Type.small, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
    }
    val words = listOf(if (f.offers.isEmpty()) "Nothing found." else "", silent(f.silent)).filter { it.isNotEmpty() }
    if (words.isNotEmpty()) Text(words.joinToString(" "), Modifier.padding(horizontal = Gap.edge, vertical = 8.dp), ink.ink3, style = Type.small)
}

@Composable
private fun DownloadSheet(o: Opening, b: Contents, away: () -> Unit, delete: () -> Unit) = Sheet(away) { close ->
    SheetTitle("Download", note = o.coming)
    b.downloads.forEach { d ->
        if (d.id == "delete") Line(d.name, R.drawable.ic_trash_2, danger = true) { close(delete) }
        else Line(d.name, R.drawable.ic_download) { close { o.download(d.id) } }
    }
}

/** A long title's chapters, a hundred at a time. */
@Composable
private fun Stretches(order: List<Chapter>, on: Int, does: (Int) -> Unit) {
    val n = (order.size + STRETCH - 1) / STRETCH
    val scroll = rememberScrollState()
    val density = LocalDensity.current
    LaunchedEffect(on) { scroll.scrollTo(with(density) { ((on - 1).coerceAtLeast(0) * 104).dp.roundToPx() }) }
    Row(Modifier.horizontalScroll(scroll).padding(horizontal = Gap.edge, vertical = 8.dp), Arrangement.spacedBy(8.dp)) {
        repeat(n) { i ->
            val part = order.subList(i * STRETCH, minOf(order.size, (i + 1) * STRETCH))
            val (a, z) = part.first().number to part.last().number
            Chip(if (a.isNotEmpty() && z.isNotEmpty()) "$a – $z" else "${i * STRETCH + 1} – ${i * STRETCH + part.size}", i == on) { does(i) }
        }
    }
}

private fun LazyListScope.chapters(l: List<Chapter>, b: Contents, hold: (Chapter) -> Unit) {
    // "Chapter 12" says its number itself, where no chapter has a name
    val named = b.chapters.any { it.number.isEmpty() || it.title != "Chapter ${it.number}" && it.title != "Episode ${it.number}" }
    itemsIndexed(l, { _, c -> c.id }) { i, c ->
        Column {
            if (c.part.isNotEmpty() && (i == 0 || l[i - 1].part != c.part)) Text(c.part, Modifier.padding(horizontal = Gap.edge).padding(top = 22.dp, bottom = 6.dp), ink.ink3, style = Type.small.copy(fontWeight = FontWeight.W600))
            ChapterLine(c, named, c.id == b.here, { hold(c) }) { if (c.locked) Say.it("This chapter is locked on the site it comes from") else Nav.open("reading:${b.key}:${c.id}") }
        }
    }
}

/** A line of the contents: its number, its name, and a row of dots to the day it came out. */
@Composable
private fun ChapterLine(c: Chapter, named: Boolean, here: Boolean, hold: () -> Unit, does: () -> Unit) {
    val i = ink
    val fg = if (c.locked) i.ink4 else if (c.read) i.ink3 else i.ink
    Row(
        Modifier.fillMaxWidth().drawBehind { if (here) drawRect(i.shu, Offset.Zero, size.copy(width = 3.dp.toPx())) }.press(long = if (c.locked) null else hold, does = does).heightIn(min = 50.dp).padding(horizontal = Gap.edge, vertical = 9.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (named && c.number.isNotEmpty()) Text(c.number, Modifier.widthIn(min = 42.dp).padding(end = 8.dp), if (c.locked) i.ink4 else i.ink3, style = Type.h3.copy(fontSize = 16.sp, lineHeight = 20.sp), maxLines = 1)
        Leader(Modifier.weight(1f), i.ruleStrong, { Title(if (named) c.short else c.title, Type.title.copy(fontSize = 15.5.sp, lineHeight = 20.sp, fontWeight = if (c.read || c.locked) FontWeight.W400 else FontWeight.W500), fg) }) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                if (c.locked) return@Row Glyph(R.drawable.ic_lock, 14.dp, i.ink4, label = "Locked")
                if (c.fresh) Dot(modifier = Modifier.padding(end = 7.dp))
                if (c.at > 0) Text(Fmt.brief(c.at), color = i.ink3, style = Type.tiny, maxLines = 1)
                if (c.here) Glyph(R.drawable.ic_download, 13.dp, i.ink3, Modifier.padding(start = 7.dp), label = "Downloaded")
                if (c.read) Glyph(R.drawable.ic_check, 14.dp, i.moss, Modifier.padding(start = 7.dp), label = "Read")
            }
        }
    }
}

/** What's named, what's at the line's end, and dots over all that's left between. */
@Composable
private fun Leader(modifier: Modifier, tint: Color, name: @Composable () -> Unit, end: @Composable () -> Unit) = Layout(
    listOf(name, {
        Box(Modifier.drawBehind {
            val y = size.height * 0.72f
            drawLine(tint, Offset(9.dp.toPx(), y), Offset(size.width - 9.dp.toPx(), y), 1.5.dp.toPx(), StrokeCap.Round, PathEffect.dashPathEffect(floatArrayOf(0.1f, 5.dp.toPx())))
        })
    }, end), modifier,
) { (names, dots, ends), c ->
    val loose = c.copy(minWidth = 0, minHeight = 0)
    val e = ends.firstOrNull()?.measure(loose)
    val used = e?.width ?: 0
    val n = names.first().measure(loose.copy(maxWidth = (c.maxWidth - used - 30.dp.roundToPx()).coerceAtLeast(0)))
    val d = dots.first().measure(Constraints.fixed((c.maxWidth - used - n.width).coerceAtLeast(0), 20.dp.roundToPx()))
    val h = maxOf(n.height, e?.height ?: 0, d.height)
    layout(c.maxWidth, h) {
        n.place(0, (h - n.height) / 2)
        // on the last line of a long name
        if (d.width > 44.dp.roundToPx()) d.place(n.width, (h + n.height) / 2 - d.height)
        e?.place(c.maxWidth - used, (h - (e.height)) / 2)
    }
}

@Composable
private fun ChapterSheet(o: Opening, b: Contents, c: Chapter, away: () -> Unit) = Sheet(away) { close ->
    SheetTitle(c.title, b.title)
    Line("Read", R.drawable.ic_book_open) { close { Nav.open("reading:${b.key}:${c.id}") } }
    Line(if (c.read) "Mark as unread" else "Mark as read", if (c.read) R.drawable.ic_eye_off else R.drawable.ic_check) { close { Desk.mark(b.key, listOf(c.id), !c.read, say = true) } }
    val upTo = b.chapters.takeWhile { it.id != c.id }.filter { !it.locked && !it.read }.map { it.id } + listOfNotNull(c.id.takeIf { !c.read })
    if (upTo.size > 1) Line("Mark all up to here as read", R.drawable.ic_check_check, Fmt.many(upTo.size, "chapter")) { close { Desk.mark(b.key, upTo, true, say = true) } }
    if (c.here) Line("Delete the download", R.drawable.ic_trash_2) { close { o.undownload(listOf(c.id)) } }
    else if (b.downloads.isNotEmpty()) Line("Download", R.drawable.ic_download) { close { o.download("", listOf(c.id)) } }
}

// ── the rest AniList has ────────────────────────────────────────────────────

@OptIn(ExperimentalLayoutApi::class)
private fun LazyListScope.details(a: About) {
    item("facts") {
        Column(Modifier.padding(horizontal = Gap.edge).padding(top = 10.dp)) {
            a.facts.forEachIndexed { i, f ->
                if (i > 0) Rule()
                Row(Modifier.padding(vertical = 12.dp), Arrangement.spacedBy(14.dp)) {
                    Text(f.label, Modifier.weight(0.34f).padding(top = 1.dp), ink.ink3, style = Type.small)
                    Column(Modifier.weight(0.66f), Arrangement.spacedBy(2.dp)) {
                        Text(f.value, style = Type.body)
                        if (f.sub.isNotEmpty()) Text(f.sub, color = ink.ink3, style = Type.small)
                    }
                }
            }
        }
    }
    if (a.genres.isNotEmpty()) item("genres") { Labelled("Genres") { FlowRow(Modifier.padding(top = 4.dp), Arrangement.spacedBy(8.dp), Arrangement.spacedBy(8.dp)) { a.genres.forEach { g -> Chip(g, false) { Nav.open("read-find:genre=$g") } } } } }
    if (a.themes.isNotEmpty()) item("themes") { Labelled("Themes") { Text(a.themes.joinToString(", "), color = ink.ink2, style = Type.body) } }
    if (a.aka.isNotEmpty()) item("aka") { Labelled("Also known as") { a.aka.forEach { Text(it, color = ink.ink2, style = Type.body) } } }
    item("web") { Labelled("On the web") { FlowRow(Modifier.padding(top = 4.dp), Arrangement.spacedBy(8.dp), Arrangement.spacedBy(8.dp)) { (listOf(Web("AniList", a.site)) + a.links).forEach { w -> Chip(w.name, false, icon = R.drawable.ic_external_link) { Window.web(w.url) } } } } }
}

@Composable
private fun Labelled(label: String, content: @Composable ColumnScope.() -> Unit) = Column(Modifier.padding(horizontal = Gap.edge).padding(top = 22.dp), Arrangement.spacedBy(6.dp)) {
    Text(label, color = ink.ink3, style = Type.small)
    content()
}

private fun LazyListScope.characters(a: About, n: Int) {
    val rows = a.characters.chunked(n)
    item("chead") { Spacer(Modifier.height(18.dp)) }
    itemsIndexed(rows, { i, _ -> "c$i" }) { _, row ->
        Row(Modifier.padding(horizontal = Gap.edge).padding(bottom = 20.dp), Arrangement.spacedBy(14.dp)) {
            row.forEach { p ->
                Column(Modifier.weight(1f).press(Board) { person("character", "character", p.id) }, Arrangement.spacedBy(2.dp)) {
                    Picture(p.image, Modifier.fillMaxWidth().aspectRatio(0.72f), Board)
                    Text(p.name, Modifier.padding(top = 7.dp), ink.ink, style = Type.small.copy(fontWeight = FontWeight.W600), maxLines = 2, overflow = TextOverflow.Ellipsis)
                    if (p.native.isNotEmpty()) Text(p.native, color = ink.ink3, style = Type.tiny.copy(fontFamily = Face.serifOf(p.native)), maxLines = 1, overflow = TextOverflow.Ellipsis)
                    if (p.role.isNotEmpty()) Text(p.role, color = ink.ink3, style = Type.tiny)
                }
            }
            repeat(n - row.size) { Spacer(Modifier.weight(1f)) }
        }
    }
}

private fun LazyListScope.wall(name: String, all: List<Neighbour>, n: Int) {
    item(name) { Heading(name) }
    itemsIndexed(all.chunked(n), { i, _ -> "$name $i" }) { _, row ->
        Row(Modifier.padding(horizontal = Gap.edge).padding(bottom = 20.dp), Arrangement.spacedBy(14.dp)) {
            row.forEach { x ->
                Column(Modifier.weight(1f).press(Board) { there(x) }, Arrangement.spacedBy(2.dp)) {
                    Cover(x.key, x.title, "", x.cover, Modifier.fillMaxWidth())
                    if (x.relation.isNotEmpty()) Text(x.relation, Modifier.padding(top = 7.dp), ink.ink3, style = Type.tiny, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Title(x.title, Type.title.copy(fontSize = 14.sp, lineHeight = 18.sp), modifier = Modifier.padding(top = if (x.relation.isEmpty()) 7.dp else 0.dp))
                    Text(x.line, color = ink.ink3, style = Type.tiny, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
            repeat(n - row.size) { Spacer(Modifier.weight(1f)) }
        }
    }
}

private fun there(n: Neighbour) {
    val id = n.key.substringAfter(':')
    when {
        n.key.startsWith("anilist:") -> Nav.open("book:${n.key}")
        n.key.startsWith("anime:") -> if (Modules.has("anime")) Nav.open("title:$id") else Window.web("https://anilist.co/anime/$id")
        else -> Window.web(n.key)
    }
}
