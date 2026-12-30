package tubcal.chat

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.io.File
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.JsonArray
import tubcal.R
import tubcal.core.*
import tubcal.core.Entry
import tubcal.ui.*

@Composable
fun TalkPage(e: Entry) {
    val t = e.keep("talk") { Talking(e.arg, it) }
    val h = t.head
    val state = e.keep("list") { LazyListState() }
    val scope = rememberCoroutineScope()
    var held by remember { mutableStateOf<Said?>(null) }
    var marks by remember { mutableStateOf<Said?>(null) }
    var odd by remember { mutableStateOf<Pair<String, String>?>(null) }
    var finding by remember { mutableStateOf(false) }
    LaunchedEffect(Core.shown) { if (Core.shown) t.open() }
    // what another app gave goes in the pen, and nowhere by itself
    LaunchedEffect(t.state) {
        val g = Given.it ?: return@LaunchedEffect
        if (t.state != "open") return@LaunchedEffect
        Given.it = null
        if (g.text.isNotEmpty()) t.put(g.text)
        if (g.files.isNotEmpty()) t.add { g.files.map { Parcel.take(it) } }
    }
    val lines = t.lines.orEmpty()
    fun at(key: String) = t.lines.orEmpty().indexOfFirst { it.key == key }.let { if (it < 0) -1 else t.lines.orEmpty().size - it }

    /** How high the list is, once it's laid out. */
    suspend fun height() = snapshotFlow { state.layoutInfo.viewportSize.height }.first { it > 0 }

    /** Brings a line to the middle of the page. */
    suspend fun bring(key: String, stays: Boolean = false) {
        withTimeoutOrNull(3_000) { snapshotFlow { at(key) }.first { it >= 0 } } ?: return
        state.scrollToItem(at(key), -(height() * 0.45f).toInt())
        if (stays) return
        delay(2_400)
        Lib.ask("light", "line" to "")
    }

    fun seek(event: String): Unit = scope.launch {
        val k = try {
            Lib.ask("seek", "event" to event).text()
        } catch (x: tubcal.core.Trouble) {
            return@launch Say.it(x.message ?: "")
        }
        if (k.isNotEmpty()) bring(k)
    }.let {}

    // it opens where what's new begins, or where somebody asked to go
    LaunchedEffect(t.state, Talking.seek) {
        if (t.state != "open") return@LaunchedEffect
        val to = Talking.seek
        val fresh = e.keep("been") { booleanArrayOf(false) }
        if (to.isNotEmpty()) {
            Talking.seek = ""
            fresh[0] = true
            seek(to)
            return@LaunchedEffect
        }
        if (fresh[0]) return@LaunchedEffect
        withTimeoutOrNull(8_000) { snapshotFlow { t.lines?.size ?: 0 }.first { it > 1 } } ?: return@LaunchedEffect
        fresh[0] = true
        val new = t.lines.orEmpty().indexOfLast { it.kind == "new" }
        if (new >= 0 && t.lines!!.size - new > 6) (t.lines!!.size - new).let { state.scrollToItem(it, -(height() * 0.76f).toInt()) }
    }
    val low by remember { derivedStateOf { state.firstVisibleItemIndex == 0 && state.firstVisibleItemScrollOffset < 80 } }
    // read once it was in front of you for a moment
    LaunchedEffect(lines.lastOrNull()?.key, low, Core.shown, t.state) {
        if (!low || !Core.shown || t.state != "open") return@LaunchedEffect
        delay(500)
        t.seen()
        Chat.gone(t.key)
    }
    LaunchedEffect(state) {
        snapshotFlow { state.layoutInfo.let { i -> (i.visibleItemsInfo.lastOrNull()?.index ?: 0) >= i.totalItemsCount - 12 && t.more && !t.loading } }.distinctUntilChanged().collect { if (it) t.earlier() }
    }
    val hands = remember(t) {
        object : Hands {
            override fun hold(l: Said) { held = l }
            override fun marks(l: Said) { marks = l }
            override fun seek(event: String) = seek(event)
            override fun answer(l: Said) = t.answer(l)
            override fun person(l: Said) = Nav.open("chat-person:${t.key}\u001f${l.user}")
            override fun link(l: Said, to: String): Unit = scope.launch {
                val v = Lib.ask("link", "line" to l.key, "to" to to)
                when (v.s("kind")) {
                    "words" -> Lib.ask("reveal", "line" to l.key)
                    "person" -> Nav.open("chat-person:${t.key}\u001f${v.s("id")}")
                    "room" -> Desk.goes(to, t.key)
                    else -> if (v.s("odd").isNotEmpty()) odd = v.s("url") to v.s("odd") else Window.follow(v.s("url"))
                }
            }.let {}

            override fun open(l: Said) = opened(l)
        }
    }
    Box(Modifier.fillMaxSize()) {
        Pond(lines.isNotEmpty())
        Column(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.navigationBars.union(WindowInsets.ime).union(WindowInsets.displayCutout).only(WindowInsetsSides.Horizontal + WindowInsetsSides.Bottom))) {
            if (finding) FindBar({ finding = false; Desk.act("light", "line" to "") }) { k -> scope.launch { Lib.ask("light", "line" to k); bring(k, stays = true) } }
            else Top(t, h) { finding = true }
            Box(Modifier.weight(1f).fillMaxWidth()) {
                when {
                    h != null && h.asked.isNotEmpty() -> Invited(t, h)
                    t.trouble.isNotEmpty() -> Trouble(t.trouble, Modifier.align(Alignment.Center).padding(Gap.edge)) { t.open() }
                    t.state == "wait" || t.lines == null -> Box(Modifier.fillMaxSize(), Alignment.Center) { Breathing(if (t.state == "wait") "Joining" else "Opening") }
                    else -> LazyColumn(Modifier.fillMaxSize(), state, PaddingValues(top = 12.dp, bottom = 6.dp), reverseLayout = true) {
                        item("foot") { Spacer(Modifier.height(1.dp)) }
                        items(lines.asReversed(), { it.key }, { if (it.kind == "said") if (it.pictured) "pictured" else "said" else it.kind }) { l ->
                            LineView(l, t, h?.column == true, hands, if (LocalStill.current) Modifier else Modifier.animateItem(tween(220), tween(200), tween(120)))
                        }
                        if (t.more) item("more") { Box(Modifier.fillMaxWidth().height(56.dp), Alignment.Center) { Turning(18.dp) } }
                    }
                }
                Down(state, low, Desk.all.rows.find { it.key == t.key }?.unread ?: 0) { scope.launch { if (state.firstVisibleItemIndex > 30) state.scrollToItem(0) else state.animateScrollToItem(0) } }
            }
            if (h != null && h.asked.isEmpty() && t.state == "open") Foot(t, h) { scope.launch { state.scrollToItem(0) } }
        }
    }
    held?.let { l -> HeldSheet(l, t, hands) { held = null } }
    marks?.let { l -> MarksSheet(l) { marks = null } }
    odd?.let { (says, to) -> OddSheet(says, to) { odd = null } }
}

@Composable
private fun Top(t: Talking, h: Head?, find: () -> Unit) = Row(Modifier.fillMaxWidth().background(ink.bg.copy(alpha = 0.86f)).statusBarsPadding().padding(start = 4.dp, end = 4.dp).height(60.dp), verticalAlignment = Alignment.CenterVertically) {
    RoundButton(R.drawable.ic_arrow_left, "Back") { Nav.back() }
    if (h == null) return@Row
    Row(Modifier.weight(1f).press(RoundedCornerShape(Round.m), label = "About ${h.name}") { if (h.asked.isEmpty()) Nav.open("chat-about:${t.key}") }.padding(horizontal = 6.dp, vertical = 6.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
        Who(h.face, h.crest, 38.dp, tile = !h.direct)
        Column(Modifier.weight(1f)) {
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(h.name, Modifier.weight(1f, fill = false), style = Type.title, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Sure(h.sure)
            }
            val said = t.typing.ifEmpty { h.line.ifEmpty { h.under } }
            Text(said, color = if (!h.encrypted && t.typing.isEmpty() && h.line.isEmpty()) ink.shu else ink.ink3, style = Type.tiny, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
    }
    if (h.asked.isEmpty()) RoundButton(R.drawable.ic_search, "Search this conversation", does = find)
}

@Composable
private fun FindBar(away: () -> Unit, go: (String) -> Unit) {
    var words by remember { mutableStateOf("") }
    var found by remember { mutableStateOf(emptyList<String>()) }
    var at by remember { mutableIntStateOf(0) }
    BackHandler { away() }
    LaunchedEffect(words) {
        delay(250)
        found = Lib.ask("find", "words" to words).asList.texts()
        at = found.lastIndex
        found.lastOrNull()?.let(go)
    }
    fun step(by: Int) {
        if (found.isEmpty()) return
        at = (at + by + found.size) % found.size
        go(found[at])
    }
    Row(Modifier.fillMaxWidth().background(ink.bg.copy(alpha = 0.92f)).statusBarsPadding().padding(horizontal = 4.dp).height(60.dp), verticalAlignment = Alignment.CenterVertically) {
        RoundButton(R.drawable.ic_x, "Close", does = away)
        Search(words, { words = it }, "Search loaded messages", Modifier.weight(1f), open = true)
        if (words.trim().length > 1) Text(if (found.isEmpty()) "None" else "${at + 1}/${found.size}", Modifier.padding(start = 10.dp), ink.ink3, style = Type.tiny)
        RoundButton(R.drawable.ic_chevron_up, "Previous", on = found.isNotEmpty()) { step(-1) }
        RoundButton(R.drawable.ic_chevron_down, "Next", on = found.isNotEmpty()) { step(1) }
    }
}

@Composable
private fun BoxScope.Down(state: LazyListState, low: Boolean, new: Int, does: () -> Unit) = AnimatedVisibility(!low && state.layoutInfo.totalItemsCount > 1, Modifier.align(Alignment.BottomEnd).padding(14.dp), enter = fadeIn() + scaleIn(initialScale = 0.8f), exit = fadeOut() + scaleOut(targetScale = 0.8f)) {
    Row(Modifier.shadow(6.dp, CircleShape).background(ink.raised, CircleShape).border(1.dp, ink.rule, CircleShape).press(CircleShape, label = "Go to the last message", does = does).height(44.dp).widthIn(min = 44.dp).padding(horizontal = 12.dp), Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally), Alignment.CenterVertically) {
        if (new > 0) Text(if (new > 99) "99+" else "$new new", color = ink.shu, style = Type.small.copy(fontWeight = FontWeight.W600))
        Glyph(R.drawable.ic_chevron_down, 20.dp, ink.ink2, label = "Go to the last message")
    }
}

/** You've been asked in. Nobody's told that you've seen it until you answer. */
@Composable
private fun Invited(t: Talking, h: Head) = Column(Modifier.fillMaxSize().padding(horizontal = 32.dp), Arrangement.Center, Alignment.CenterHorizontally) {
    Who(h.face, h.crest, 92.dp, tile = !h.direct)
    Text(h.name, Modifier.padding(top = 18.dp), style = Type.h2, textAlign = TextAlign.Center)
    Text(h.asked, Modifier.padding(top = 6.dp), ink.ink2, style = Type.body, textAlign = TextAlign.Center)
    if (h.topic.isNotEmpty()) Text(h.topic, Modifier.padding(top = 10.dp), ink.ink3, style = Type.small, textAlign = TextAlign.Center, maxLines = 5, overflow = TextOverflow.Ellipsis)
    Row(Modifier.padding(top = 26.dp).widthIn(max = 360.dp), Arrangement.spacedBy(10.dp)) { Answers(t.key) { if (h.space) Nav.replace("chat-inside:${t.key}") else t.open() } }
    Text("They won't know you've seen this until you answer.", Modifier.padding(top = 16.dp), ink.ink3, style = Type.tiny, textAlign = TextAlign.Center)
}

/** Where you write, or why you can't. */
@Composable
private fun Foot(t: Talking, h: Head, sent: () -> Unit) = Column(Modifier.background(ink.bg.copy(alpha = 0.86f))) {
    if (h.call.isNotEmpty()) Row(Modifier.padding(horizontal = 12.dp, vertical = 8.dp).fillMaxWidth().background(ink.panel, RoundedCornerShape(Round.m)).padding(horizontal = 14.dp, vertical = 11.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
        Glyph(R.drawable.ic_phone, 17.dp, ink.moss)
        Text("${h.call}. Join on your computer.", Modifier.weight(1f), style = Type.small)
    }
    if (h.warning.isNotEmpty()) Row(Modifier.padding(horizontal = 12.dp, vertical = 8.dp).fillMaxWidth().background(ink.shuSoft, RoundedCornerShape(Round.m)).padding(start = 14.dp, end = 8.dp, top = 9.dp, bottom = 9.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
        Glyph(R.drawable.ic_shield_alert, 18.dp, ink.shu)
        Text(h.warning, Modifier.weight(1f), style = Type.small)
        Button(if (h.warning_act == "look") "Review" else "Confirm", kind = Kind.Soft, small = true) { if (h.warning_act == "look") Nav.open("chat-person:${t.key}\u001f${h.other}") else Proof.device(h.account) }
    }
    if (h.closed.isNotEmpty()) Row(Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 16.dp), Arrangement.spacedBy(12.dp, Alignment.CenterHorizontally), Alignment.CenterVertically) {
        Text(h.closed, Modifier.weight(1f, fill = false), ink.ink2, style = Type.small, textAlign = TextAlign.Center)
        if (h.closed_act.isNotEmpty() && h.moved != null) Button(h.closed_act, small = true) { Desk.goes(h.moved, t.key) }
    } else Pen(t, h, sent)
}

// ── a line, held ────────────────────────────────────────────────────────────

private val usual = listOf("👍", "❤️", "😂", "😮", "😢", "🙏")

@Composable
private fun HeldSheet(l: Said, t: Talking, h: Hands, away: () -> Unit) {
    var step by remember { mutableStateOf("") }
    val words by produceState("") { value = runCatching { Lib.ask("words", "line" to l.key).s("text") }.getOrDefault("") }
    if (step == "signs") return SignsSheet(away) { s -> Desk.act("react", "line" to l.key, "sign" to s) }
    if (step == "part") return Sheet(away) {
        SheetTitle("Select text", note = "Touch and hold a word to start.")
        SelectionContainer(Modifier.padding(horizontal = Gap.edge)) { Text(words, style = Type.body) }
    }
    if (step == "delete") return Sure("Delete this message?", "This deletes it for everyone. Someone may have read it already.", "Delete", away) { Desk.act("remove", "line" to l.key) }
    Sheet(away) { close ->
        if (l.event != null && l.body.kind != "gone") Row(Modifier.fillMaxWidth().padding(horizontal = 14.dp).padding(bottom = 10.dp), Arrangement.SpaceBetween, Alignment.CenterVertically) {
            usual.forEach { s ->
                val on = l.marks.any { it.mine && it.key.trimEnd('\uFE0F') == s.trimEnd('\uFE0F') }
                Box(Modifier.size(46.dp).background(if (on) ink.shuSoft else ink.soft, CircleShape).press(CircleShape, label = s) { close { Desk.act("react", "line" to l.key, "sign" to s) } }, Alignment.Center) { Text(s, style = Type.body.copy(fontSize = 22.sp)) }
            }
            RoundButton(R.drawable.ic_smile, "More reactions") { step = "signs" }
        }
        if (l.can_reply) Line("Reply", R.drawable.ic_reply) { close { h.answer(l) } }
        if (words.isNotEmpty()) {
            Line("Copy", R.drawable.ic_copy) { close { Window.copy(words) } }
            if (words.length > 40) Line("Select text", R.drawable.ic_a_large_small) { step = "part" }
        }
        if (l.can_edit) Line("Edit", R.drawable.ic_pencil) { close { t.change(l) } }
        if (l.file) {
            Line("Save to Downloads", R.drawable.ic_download) { close { file(l) { f, n -> Files.keep(f, n, l.body.mime); Say.it("Saved to Downloads") } } }
            Line("Share", R.drawable.ic_share) { close { file(l) { f, n -> Files.share(f, n, l.body.mime) } } }
        }
        if (l.shield != null) Row(Modifier.padding(horizontal = Gap.edge, vertical = 10.dp), Arrangement.spacedBy(12.dp)) {
            Glyph(R.drawable.ic_shield_alert, 18.dp, if (l.red) ink.shu else ink.ink3)
            Text(l.shield, color = ink.ink2, style = Type.small)
        }
        if (l.can_remove) Line("Delete for everyone", R.drawable.ic_trash_2, danger = true) { step = "delete" }
        Text(if (l.edited) "${l.`when`} · edited" else l.`when`, Modifier.padding(horizontal = Gap.edge, vertical = 12.dp), ink.ink3, style = Type.tiny)
    }
}

/** Whose signs they are. Yours is added or taken back here. */
@Composable
private fun MarksSheet(l: Said, away: () -> Unit) = Sheet(away) { close ->
    l.marks.forEach { m ->
        Row(Modifier.fillMaxWidth().padding(start = Gap.edge, end = 14.dp).heightIn(min = 58.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
            Text(m.sign, style = Type.h2, maxLines = 1)
            Text(m.who, Modifier.weight(1f), ink.ink2, style = Type.small, maxLines = 3, overflow = TextOverflow.Ellipsis)
            Button(if (m.mine) "Remove yours" else "Add yours", kind = Kind.Soft, small = true) { close { Desk.act("react", "line" to l.key, "sign" to m.key) } }
        }
    }
}

/** A link that says one place and leads to another. */
@Composable
private fun OddSheet(url: String, to: String, away: () -> Unit) = Sheet(away) { close ->
    SheetTitle("This link goes to $to", note = "Its text shows a different address.")
    Text(url, Modifier.padding(horizontal = Gap.edge).padding(bottom = 16.dp), ink.ink2, style = Type.small, maxLines = 5, overflow = TextOverflow.Ellipsis)
    Row(Modifier.padding(horizontal = Gap.edge), Arrangement.spacedBy(10.dp)) {
        Button("Cancel", Modifier.weight(1f), caps = false) { close {} }
        Button("Open anyway", Modifier.weight(1f), kind = Kind.Line, caps = false) { close { Window.follow(url) } }
    }
}

private val drawable = android.graphics.Paint()

@Composable
internal fun SignsSheet(away: () -> Unit, pick: (String) -> Unit) = Sheet(away, scroll = false) { close ->
    var words by remember { mutableStateOf("") }
    val got by produceState<List<Pair<String, List<Pair<String, String>>>>>(emptyList(), words) {
        // a sign newer than this phone's font would come out blank, or in two pieces
        fun List<kotlinx.serialization.json.JsonElement>.signs() = map { (it as JsonArray)[0].text() to it[1].text() }.filter { drawable.hasGlyph(it.first) }
        val v = Lib.ask("emoji", "find" to words)
        value = if (v.has("found")) listOf("" to v.list("found").signs()) else v.list("groups").objs().map { it.s("name") to it.list("all").signs() }.filter { it.second.isNotEmpty() }
    }
    Search(words, { words = it }, "Search emoji", Modifier.padding(horizontal = Gap.edge).padding(bottom = 10.dp))
    LazyVerticalGrid(GridCells.Adaptive(46.dp), Modifier.fillMaxWidth().height(380.dp), contentPadding = PaddingValues(horizontal = 14.dp)) {
        got.forEach { (name, all) ->
            if (name.isNotEmpty()) item("g $name", { GridItemSpan(maxLineSpan) }) { Kicker(name, Modifier.padding(start = 6.dp, top = 14.dp, bottom = 6.dp)) }
            items(all, { "$name ${it.first}" }) { (s, n) -> Box(Modifier.size(46.dp).press(CircleShape, label = n) { close { pick(s) } }, Alignment.Center) { Text(s, style = Type.body.copy(fontSize = 25.sp)) } }
        }
        if (got.size == 1 && got[0].second.isEmpty()) item("none", { GridItemSpan(maxLineSpan) }) { Text("No emoji found", Modifier.padding(20.dp), ink.ink3, style = Type.small, textAlign = TextAlign.Center) }
    }
}

// ── files ───────────────────────────────────────────────────────────────────

/** Fetches a line's file, opened, and does something with it. */
private fun file(l: Said, does: suspend (File, String) -> Unit): Unit = Core.scope.launch {
    val v = Lib.ask("file", "line" to l.key, "into" to Chat.parts.path)
    does(File(v.s("path")), v.s("name"))
}.let {}

private fun opened(l: Said) {
    when (l.body.kind) {
        "picture" -> Core.scope.launch {
            val all = Lib.ask("pictures").asList.objs()
            val shots = all.map { x -> Shot(Art(x.s("full").ifEmpty { x.s("url") }), x.s("from"), name = x.s("name")) { Drawn.bytes(x.s("full").ifEmpty { x.s("url") }) } }
            val at = all.indexOfFirst { it.s("line") == l.key }
            if (at >= 0) Viewer.show(shots, at)
        }
        "video" -> file(l) { f, n ->
            Clip.file = f
            Clip.name = n
            Nav.open("chat-video")
        }
        "file", "sound" -> {
            // a program or a page never runs from a message; it can be kept or handed on
            if (Files.runs(l.body.name, l.body.mime)) Say.offer("This kind of file can run code, so Tubcal won't open it.", "Save") { file(l) { f, n -> Files.keep(f, n, l.body.mime); Say.it("Saved to Downloads") } }
            else file(l) { f, n -> Files.open(f, n, l.body.mime) }
        }
    }
}
