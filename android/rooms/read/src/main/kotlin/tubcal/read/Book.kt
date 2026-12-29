package tubcal.read

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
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
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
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
import tubcal.ui.Trouble

/** Chapters to a stretch of the contents. */
private const val STRETCH = 100

/** A book, as its first pages are: the title page, then what's in it. */
@Composable
fun BookPage(e: Entry) {
    val key = e.arg
    val l = e.load("book") { again -> Lib.ask("book", "key" to key, "force" to again, "seen" to (e.keep("seen") { longArrayOf(0) }[0])).to<Contents>().also { e.keep("seen") { longArrayOf(0) }[0] = it.seen } }
    val known = Desk.books.firstOrNull { it.key == key }
    // a chapter read or marked meanwhile
    val turn = Desk.turn
    var read by remember { mutableIntStateOf(turn) }
    LaunchedEffect(turn) {
        val b = l.value
        if (turn == read || b == null) return@LaunchedEffect
        read = turn
        l.value = Lib.ask("page", "key" to key, "seen" to b.seen).to<Contents>()
    }
    val b = l.value
    val anilist = if (b != null && AniList.connected) e.load("anilist ${AniList.turn}") { Lists.match(b) } else null
    LaunchedEffect(b != null) { if (b != null) Desk.lay() }
    val state = rememberLazyListState()
    var newest by rememberSaveable { mutableStateOf(false) }
    val order = remember(b?.chapters, newest) { b?.chapters.orEmpty().let { if (newest) it.reversed() else it } }
    val at = remember(order, b?.start) { order.indexOfFirst { it.id == b?.start?.id }.coerceAtLeast(0) }
    var stretch by rememberSaveable { mutableIntStateOf(-1) }
    // it opens on the stretch you're in
    val here = if (stretch < 0) at / STRETCH else stretch.coerceAtMost((order.size - 1).coerceAtLeast(0) / STRETCH)
    val scope = rememberCoroutineScope()
    var held by remember { mutableStateOf<Chapter?>(null) }
    var shelf by remember { mutableStateOf(false) }

    Box(Modifier.fillMaxSize()) {
        Flow(null, state = state, busy = l.busy, again = l::again) {
            item("top") {
                Column(Modifier.statusBarsPadding().padding(top = 54.dp)) {
                    if (b != null) Front(b.key, b.title, b.native, b.author, b.cover, listOf(b.word, b.site), listOf(b.state, b.stats))
                    else Front(key, known?.title ?: "", known?.native ?: "", known?.author ?: "", known?.cover ?: "", listOf(known?.word ?: "", known?.site ?: ""), emptyList())
                }
            }
            if (l.trouble != null) item("bad") { Trouble(l.trouble!!, Modifier.padding(horizontal = Gap.edge).padding(top = 20.dp), does = l::again) }
            if (b == null) {
                if (l.trouble == null) item("wait") { Breathing(if (known == null) "" else "Reading its contents", Modifier.padding(Gap.edge).padding(top = 14.dp)) }
                return@Flow
            }
            item("do") { Doing(b) }
            if (anilist != null) item("anilist") { Listed(b, anilist.value, anilist.busy) { shelf = true } }
            if (b.summary.isNotEmpty() || b.tags.isNotEmpty() || b.about.isNotEmpty()) item("about") { About(b.summary, b.about, b.tags) }
            item("contents") {
                Column {
                    Row(Modifier.fillMaxWidth().padding(start = Gap.edge, end = 8.dp, top = 28.dp, bottom = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                        Text("Contents", style = Type.h2)
                        Text(Fmt.many(b.open, if (b.kind == "webtoon") "episode" else "chapter"), Modifier.weight(1f).padding(start = 12.dp, top = 5.dp), ink.ink3, style = Type.small)
                        if (b.chapters.size > 1) Button(if (newest) "Newest first" else "Oldest first", icon = if (newest) R.drawable.ic_chevron_up else R.drawable.ic_chevron_down, kind = Kind.Quiet, small = true) { newest = !newest; stretch = -1 }
                    }
                    if (b.locked.isNotEmpty()) Text(b.locked, Modifier.padding(horizontal = Gap.edge).padding(bottom = 10.dp), ink.ink3, style = Type.small)
                    if (order.size > STRETCH) Stretches(order, here) { stretch = it }
                }
            }
            chapters(order.drop(here * STRETCH).take(STRETCH), b, { held = it })
            if (order.size > (here + 1) * STRETCH) item("more") {
                Button("The next ${minOf(STRETCH, order.size - (here + 1) * STRETCH)}", Modifier.padding(horizontal = Gap.edge, vertical = 16.dp).fillMaxWidth(), kind = Kind.Line, caps = false) {
                    stretch = here + 1
                    scope.launch { state.scrollToItem(state.layoutInfo.totalItemsCount.coerceAtMost(1 + listOfNotNull(l.trouble, 1, anilist, 1).size)) }
                }
            }
        }
        val shown = scrolled(state, 70.dp, 210.dp)
        TopBar(b?.title ?: known?.title ?: "", shown) {
            if (b != null) {
                SaveButton(b.item())
                RoundButton(R.drawable.ic_share, "Share") { Window.share(b.url, b.title) }
            }
        }
    }
    held?.let { c -> b?.let { Held(it, c, order) { held = null } } }
    if (shelf && b != null && anilist?.value != null) ShelfSheet(anilist.value!!) { shelf = false }
}

/** The title page: the book in the middle, its name and who made it under it. */
@Composable
private fun Front(key: String, title: String, native: String, author: String, cover: String, what: List<String>, facts: List<String>) = Column(
    Modifier.fillMaxWidth().padding(horizontal = 30.dp).padding(top = 6.dp), Arrangement.spacedBy(8.dp), Alignment.CenterHorizontally,
) {
    if (title.isNotEmpty() || cover.isNotEmpty()) Cover(key, title, author, cover, Modifier.width(168.dp).shadow(18.dp, Board).then(if (cover.isNotEmpty()) Modifier.press(Board, label = "See the cover") { Viewer.show(cover, title, referer(cover)) } else Modifier), large = true)
    else Ghost(Modifier.width(168.dp).aspectRatio(0.7f), Board)
    Spacer(Modifier.height(12.dp))
    Text(origin(what[0], what[1]).uppercase(), color = ink.ink3, style = Type.kicker, textAlign = TextAlign.Center)
    Title(title, if (title.length > 44) Type.name.copy(fontSize = 22.sp, lineHeight = 28.sp) else Type.name.copy(fontSize = 28.sp, lineHeight = 34.sp), lines = 6, align = TextAlign.Center)
    if (native.isNotEmpty()) Title(native, Type.title, ink.ink3, lines = 2, align = TextAlign.Center)
    if (author.isNotEmpty()) Text(author, color = ink.ink2, style = Type.body, textAlign = TextAlign.Center)
    val f = facts.filter { it.isNotEmpty() }.joinToString("  ·  ")
    if (f.isNotEmpty()) Text(f, Modifier.padding(top = 2.dp), ink.ink3, style = Type.small, textAlign = TextAlign.Center)
}

/** The way in, and whether it's on your desk. */
@Composable
private fun Doing(b: Contents) = Column(Modifier.padding(horizontal = Gap.edge).padding(top = 24.dp), Arrangement.spacedBy(9.dp), Alignment.CenterHorizontally) {
    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        val s = b.start
        if (s != null) Button(s.label, Modifier.weight(1f), R.drawable.ic_book_open) { Nav.open("reading:${b.key}:${s.id}") }
        else Text("None of its chapters can be read here now.", Modifier.weight(1f).align(Alignment.CenterVertically), ink.ink2, style = Type.small)
        RoundButton(if (b.kept) R.drawable.ic_check else R.drawable.ic_plus, if (b.kept) "On your desk. Take it off" else "Put it on your desk", kind = if (b.kept) Kind.Soft else Kind.Line, size = 48.dp) { Desk.keep(b.key, !b.kept) }
    }
    if (!b.start?.note.isNullOrEmpty()) Text(b.start!!.note, color = ink.ink3, style = Type.small, textAlign = TextAlign.Center, maxLines = 2, overflow = TextOverflow.Ellipsis)
}

/** Where it stands on your AniList. */
@Composable
private fun Listed(b: Contents, m: JsonObject?, busy: Boolean, choose: () -> Unit) {
    val shape = RoundedCornerShape(Round.m)
    // what's changed since: a chapter finished, another shelf
    val now = m?.i("id")?.let { Desk.turn.let { _ -> Lists.known(it) } } ?: m
    val words = when {
        m == null -> if (busy) "Looking for it on AniList" else "AniList has no title by this name, so chapters aren't counted there."
        now.obj("entry").s("status").isEmpty() -> "Not on your AniList list"
        else -> {
            val n = now.obj("entry").i("progress") ?: 0
            Lists.word(now.obj("entry").s("status")) + if (n > 0) ", chapter $n" + (m.i("chapters")?.let { " of $it" } ?: "") else ""
        }
    }
    Row(
        Modifier.padding(horizontal = Gap.edge).padding(top = 18.dp).fillMaxWidth().border(1.dp, ink.rule, shape).then(if (m != null) Modifier.press(shape, does = choose) else Modifier).padding(horizontal = 14.dp, vertical = 12.dp),
        Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
    ) {
        Seal("AL", size = 28.dp)
        Text(words, Modifier.weight(1f), if (m == null) ink.ink3 else ink.ink, style = Type.small)
        if (m != null) Glyph(R.drawable.ic_chevron_right, 16.dp, ink.ink3)
    }
}

@Composable
private fun ShelfSheet(m: JsonObject, away: () -> Unit) = Sheet(away) { close ->
    val id = m.i("id") ?: 0
    val now = Lists.spot(id)?.status ?: ""
    SheetTitle(m.s("title"), "On your AniList")
    Lists.words.forEach { (s, name) ->
        Line(name, chosen = s == now) {
            close {
                if (s != now) Core.scope.launch {
                    Lists.put(id, s)
                    Desk.lay()
                    Say.it("$name on AniList")
                }
            }
        }
    }
    Rule(Modifier.padding(vertical = 6.dp))
    Line("Open it on AniList", R.drawable.ic_external_link) { close { Window.web("https://anilist.co/manga/$id") } }
}

/** What it's about: a few lines, then all of it. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun About(summary: String, about: String, tags: List<String>) {
    var whole by rememberSaveable { mutableStateOf(false) }
    var long by remember { mutableStateOf(false) }
    Column(Modifier.padding(horizontal = Gap.edge).padding(top = 24.dp), Arrangement.spacedBy(12.dp)) {
        if (summary.isNotEmpty()) Column(Modifier.then(if (long && !whole) Modifier.touch { whole = true } else Modifier), Arrangement.spacedBy(6.dp)) {
            val cjk = remember(summary) { Face.cjk(summary) }
            Text(
                summary, color = ink.ink, style = Type.reading.copy(fontSize = 16.5.sp, lineHeight = 26.sp, fontFamily = Face.serifOf(summary), localeList = if (cjk) Face.japanese else null),
                maxLines = if (whole) Int.MAX_VALUE else 6, overflow = TextOverflow.Ellipsis, onTextLayout = { if (!whole) long = it.hasVisualOverflow },
            )
            if (long && !whole) Text("Read all of it", color = ink.ink2, style = Type.small.copy(fontWeight = FontWeight.W600))
        }
        if (about.isNotEmpty()) Text(about, color = ink.ink3, style = Type.small)
        if (tags.isNotEmpty()) Text(tags.joinToString("  ·  "), color = ink.ink3, style = Type.small)
    }
}

/** A long book's chapters, a hundred at a time. */
@Composable
private fun Stretches(order: List<Chapter>, on: Int, does: (Int) -> Unit) {
    val n = (order.size + STRETCH - 1) / STRETCH
    val scroll = rememberScrollState()
    val density = androidx.compose.ui.platform.LocalDensity.current
    LaunchedEffect(on) { scroll.scrollTo(with(density) { ((on - 1).coerceAtLeast(0) * 104).dp.roundToPx() }) }
    Row(Modifier.horizontalScroll(scroll).padding(horizontal = Gap.edge, vertical = 8.dp), Arrangement.spacedBy(8.dp)) {
        repeat(n) { i ->
            val part = order.subList(i * STRETCH, minOf(order.size, (i + 1) * STRETCH))
            val (a, z) = part.first().number to part.last().number
            Chip(if (a.isNotEmpty() && z.isNotEmpty()) "$a–$z" else "${i * STRETCH + 1}–${i * STRETCH + part.size}", i == on) { does(i) }
        }
    }
}

private fun LazyListScope.chapters(l: List<Chapter>, b: Contents, hold: (Chapter) -> Unit) = itemsIndexed(l, { _, c -> c.id }) { i, c ->
    Column {
        if (c.part.isNotEmpty() && (i == 0 || l[i - 1].part != c.part)) Title(c.part, Type.title.copy(fontSize = 18.sp), ink.ink2, Modifier.padding(horizontal = Gap.edge).padding(top = 24.dp, bottom = 8.dp), lines = 2)
        ChapterLine(c, c.id == b.here, { hold(c) }) { if (c.locked) Say.it("${b.site} doesn't have this one free to read") else Nav.open("reading:${b.key}:${c.id}") }
    }
}

/** A line of the contents: its number, its name, and a row of dots to the day it came out. */
@Composable
private fun ChapterLine(c: Chapter, here: Boolean, hold: () -> Unit, does: () -> Unit) {
    val i = ink
    val fg = if (c.locked) i.ink4 else if (c.read) i.ink3 else i.ink
    Row(
        Modifier.fillMaxWidth().drawBehind { if (here) drawRect(i.shu, Offset.Zero, size.copy(width = 3.dp.toPx())) }.press(long = if (c.locked) null else hold, does = does).heightIn(min = 50.dp).padding(horizontal = Gap.edge, vertical = 9.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (c.number.isNotEmpty()) Text(c.number, Modifier.widthIn(min = 44.dp).padding(end = 8.dp), if (c.locked) i.ink4 else i.ink3, style = Type.h3.copy(fontSize = 16.sp, lineHeight = 20.sp), maxLines = 1)
        Leader(Modifier.weight(1f), i.ruleStrong, { Title(c.short, Type.title.copy(fontSize = 15.5.sp, lineHeight = 20.sp, fontWeight = if (c.read || c.locked) FontWeight.W400 else FontWeight.W500), fg) }) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                if (c.locked) return@Row Glyph(R.drawable.ic_lock, 14.dp, i.ink4, label = "Not free")
                if (c.fresh) Dot(modifier = Modifier.padding(end = 7.dp))
                if (c.at > 0) Text(Fmt.brief(c.at), color = i.ink3, style = Type.tiny, maxLines = 1)
                if (c.read) Glyph(R.drawable.ic_check, 14.dp, i.moss, Modifier.padding(start = 7.dp), label = "Read")
            }
        }
    }
}

/** What's named, what's at the line's end, and dots over all that's left between. */
@Composable
private fun Leader(modifier: Modifier, tint: androidx.compose.ui.graphics.Color, name: @Composable () -> Unit, end: @Composable () -> Unit) = Layout(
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
private fun Held(b: Contents, c: Chapter, order: List<Chapter>, away: () -> Unit) = Sheet(away) { close ->
    SheetTitle(c.title, b.title)
    Line("Read it", R.drawable.ic_book_open) { close { Nav.open("reading:${b.key}:${c.id}") } }
    Line(if (c.read) "Mark it not read" else "Mark it read", if (c.read) R.drawable.ic_eye_off else R.drawable.ic_check) { close { Desk.mark(b.key, listOf(c.id), !c.read, say = true) } }
    val upTo = b.chapters.takeWhile { it.id != c.id }.filter { !it.locked && !it.read }.map { it.id } + listOfNotNull(c.id.takeIf { !c.read })
    if (upTo.size > 1) Line("Mark everything up to it read", R.drawable.ic_check_check, Fmt.many(upTo.size, "chapter")) { close { Desk.mark(b.key, upTo, true, say = true) } }
}

// ── a title that's only on AniList ──────────────────────────────────────────

@Composable
fun TitlePage(e: Entry) {
    val id = e.arg.removePrefix("anilist:").toLongOrNull() ?: return
    val l = e.load("title") { Lib.ask("title", "media" to ((if (it) null else Lists.known(id)) ?: Lists.title(id))).to<Contents>() }
    val b = l.value
    val where = if (b != null) e.load("where") { Lib.ask("elsewhere", "media" to Lists.known(id), "off" to Set.off).to<List<Book>>() } else null
    val state = rememberLazyListState()
    var shelf by remember { mutableStateOf(false) }
    val m = Desk.turn.let { _ -> Lists.known(id) }
    Box(Modifier.fillMaxSize()) {
        Flow(null, state = state, busy = l.busy, again = l::again) {
            item("top") { Column(Modifier.statusBarsPadding().padding(top = 54.dp)) { Front(e.arg, b?.title ?: "", b?.native ?: "", b?.author ?: "", b?.cover ?: "", listOf(b?.word ?: "", "AniList"), listOf(b?.state ?: "", b?.stats ?: "")) } }
            if (l.trouble != null) item("bad") { Trouble(l.trouble!!, Modifier.padding(horizontal = Gap.edge).padding(top = 20.dp), does = l::again) }
            if (b == null) return@Flow
            if (AniList.connected) item("anilist") { Listed(b, m, false) { shelf = true } }
            item("whereh") { Heading("Where to read it") }
            val found = where?.value.orEmpty()
            when {
                where?.trouble != null -> item("whereb") { Trouble(where.trouble!!, Modifier.padding(horizontal = Gap.edge), does = where::again) }
                where?.value == null -> item("wherew") { Breathing("Asking the sites Read knows", Modifier.padding(horizontal = Gap.edge)) }
                found.isEmpty() -> item("whereno") { Text("None of the sites Read knows has it to read for free." + if (b.about.isNotEmpty()) " ${b.about}" else "", Modifier.padding(horizontal = Gap.edge), ink.ink2, style = Type.small) }
                else -> items(found, { it.key }) { x -> Column(Modifier.fillMaxWidth()) { There(x, id) } }
            }
            item("about") { About(b.summary, if (found.isEmpty()) "" else b.about, b.tags) }
        }
        TopBar(b?.title ?: "", scrolled(state, 70.dp, 210.dp)) {
            if (b != null) {
                SaveButton(b.item())
                RoundButton(R.drawable.ic_share, "Share") { Window.share(b.url, b.title) }
            }
        }
    }
    if (shelf && m != null) ShelfSheet(m) { shelf = false }
}

/** Opened from here, the site's book is this title from then on. */
@Composable
private fun There(b: Book, title: Long) = Row(
    Modifier.fillMaxWidth().press {
        Core.scope.launch {
            Lib.ask("link", "media" to title, "key" to b.key)
            Nav.open("book:${b.key}")
        }
    }.padding(horizontal = Gap.edge, vertical = 10.dp), Arrangement.spacedBy(16.dp), Alignment.CenterVertically,
) {
    Seal(b.seal, size = 40.dp)
    Column(Modifier.weight(1f)) {
        Title(b.title, lines = 1)
        Facts(b.site, b.line)
    }
    Glyph(R.drawable.ic_chevron_right, 16.dp, ink.ink3)
}
