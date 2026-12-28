package tubcal.news

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.decodeFromJsonElement
import tubcal.R
import tubcal.core.Entry
import tubcal.core.Fmt
import tubcal.core.Loose
import tubcal.core.Modules
import tubcal.core.Nav
import tubcal.core.asObj
import tubcal.core.int
import tubcal.core.list
import tubcal.core.objs
import tubcal.core.of
import tubcal.core.s
import tubcal.pages.SaveButton
import tubcal.ui.Viewer
import tubcal.ui.BlockView
import tubcal.ui.Button
import tubcal.ui.Facts
import tubcal.ui.Flow
import tubcal.ui.Gap
import tubcal.ui.Ghost
import tubcal.ui.Glyph
import tubcal.ui.Kicker
import tubcal.ui.Kind
import tubcal.ui.Line
import tubcal.ui.Pick
import tubcal.ui.Picture
import tubcal.ui.Round
import tubcal.ui.RoundButton
import tubcal.ui.Sheet
import tubcal.ui.SheetTitle
import tubcal.ui.Title
import tubcal.ui.TopBar
import tubcal.ui.Trouble
import tubcal.ui.Type
import tubcal.ui.Window
import tubcal.ui.ink
import tubcal.ui.press
import tubcal.ui.scrolled

/** A story, whole: the feed's words of it, or its page cut down to what's to read. */
// "By Emily Buder December 23, 2026": the day has its own place
private val DATED = Regex("[\\s,|·]*(?:January|February|March|April|May|June|July|August|September|October|November|December) \\d{1,2}, \\d{4}\\s*$")

@Composable
fun Reader(e: Entry) {
    val first = remember { Desk.among.find { it.id == e.arg } }
    val story = e.load("story") { first ?: Loose.decodeFromJsonElement<Story>(Lib.ask("story", "id" to e.arg)) }
    val s = story.value ?: return TopBar("")
    val text = e.load("text") { Lib.ask("article", "id" to s.id, "link" to s.link, "title" to s.title, "whole" to Set.whole).asObj }
    val among = e.keep("among") { Desk.among }
    LaunchedEffect(s.id) { if (!Desk.isRead(s)) Desk.mark(s, true) }
    val state = rememberLazyListState()
    var menu by remember { mutableStateOf(false) }
    val far by remember { derivedStateOf { state.layoutInfo.let { l -> if (l.totalItemsCount < 4) 0f else ((l.visibleItemsInfo.lastOrNull()?.index ?: 0) + 1f) / l.totalItemsCount } } }
    val a = text.value
    val blocks = a?.list("blocks")?.objs().orEmpty()
    // the page's picture on top, unless the article starts with it
    val picture = s.image.ifEmpty { a?.s("image") ?: "" }.takeIf { it.isNotEmpty() && blocks.take(3).none { b -> b.s("k") == "Picture" } }
    val next = among.indexOfFirst { it.id == s.id }.let { i -> among.drop(i + 1).firstOrNull { !Desk.isRead(it) } ?: among.getOrNull(i + 1) }

    Column(Modifier.fillMaxSize()) {
        TopBar(s.title, scrolled(state, 60.dp, 60.dp)) {
            if (s.link.isNotEmpty()) SaveButton(s.item())
            RoundButton(R.drawable.ic_a_large_small, "How it reads") { menu = true }
        }
        val c = ink
        Box(Modifier.fillMaxWidth().height(2.dp).drawBehind { drawRect(c.ink3, size = size.copy(width = size.width * far)) })
        Flow(e, state = state) {
            item("head") {
                Column(Modifier.padding(horizontal = Gap.edge).padding(top = 10.dp, bottom = 16.dp), Arrangement.spacedBy(10.dp)) {
                    Kicker(s.source.ifEmpty { Fmt.host(s.link) })
                    Title(s.title, Type.name.copy(fontSize = 29.sp, lineHeight = 36.sp), lines = 12)
                    Facts(
                        a?.s("byline")?.replace(DATED, "")?.trim()?.ifEmpty { null }?.let { if (it.lowercase().startsWith("by ")) it else "By $it" } ?: s.author.ifEmpty { null }?.let { "By $it" },
                        Fmt.dayLabel(s.at) + (if (Fmt.dayLabel(s.at) in listOf("Today", "Yesterday")) ", ${Fmt.clock(s.at)}" else ""),
                        a?.int("minutes")?.takeIf { it > 0 }?.let { "$it min" }, lines = 2,
                    )
                }
            }
            if (picture != null) item("picture") { Picture(picture, Modifier.padding(bottom = 10.dp).fillMaxWidth().aspectRatio(1.6f).press(label = "See the picture") { Viewer.show(picture, s.title) }, RoundedCornerShape(0.dp)) }
            when {
                text.trouble != null && a == null -> item("trouble") {
                    Column(Modifier.padding(horizontal = Gap.edge), Arrangement.spacedBy(16.dp)) {
                        if (s.dek.isNotEmpty()) Text(s.dek, style = Type.reading)
                        Trouble(text.trouble!!) { text.again() }
                        if (s.link.isNotEmpty()) Button("Open the page", icon = R.drawable.ic_external_link, kind = Kind.Line, caps = false) { Window.web(s.link) }
                    }
                }
                a == null -> items(5) { Ghost(Modifier.padding(horizontal = Gap.edge, vertical = 7.dp).fillMaxWidth(if (it == 4) 0.6f else 1f).height(18.dp)) }
                else -> {
                    items(blocks) { b -> BlockView(b, Set.size, video = { id -> if (!Modules.openSaved(of("id" to "yt:$id", "platform" to "youtube", "title" to s.title, "url" to "https://www.youtube.com/watch?v=$id"))) Window.web("https://www.youtube.com/watch?v=$id") }) }
                    if (blocks.isEmpty()) item("empty") { Text("There's no text here to show. It may be a picture, a video, or a page that only works in a browser.", Modifier.padding(horizontal = Gap.edge), ink.ink2, style = Type.body) }
                    if (a.s("from") == "feed" && s.link.isNotEmpty() && Set.whole != "never" && a.int("words") in 1..149) item("note") {
                        Text("This is what the feed carries. The whole article is where it was published.", Modifier.padding(horizontal = Gap.edge, vertical = 12.dp), ink.ink3, style = Type.small)
                    }
                }
            }
            if (a != null || text.trouble != null) item("end") { End(s, next) }
        }
    }
    if (menu) Sheet({ menu = false }) { close ->
        SheetTitle("How it reads")
        Pick(listOf(0.88f to "Small", 1f to "Usual", 1.14f to "Large", 1.3f to "Larger"), Set.size, Modifier.padding(horizontal = Gap.edge).padding(bottom = 10.dp)) { Set.size = it }
        if (s.link.isNotEmpty()) {
            Line("Share", R.drawable.ic_share) { close { Window.share(s.link, s.title) } }
            Line("Open where it was published", R.drawable.ic_external_link, Fmt.host(s.link)) { close { Window.web(s.link) } }
        }
        if (s.comments.isNotEmpty() && s.comments != s.link) Line("Read the comments", R.drawable.ic_message_square, Fmt.host(s.comments)) { close { Window.web(s.comments) } }
        Line("Mark as not read", R.drawable.ic_eye_off) { close { Desk.mark(s, false); Nav.back() } }
    }
}

@Composable
private fun End(s: Story, next: Story?) = Column(Modifier.padding(horizontal = Gap.edge).padding(top = 30.dp), Arrangement.spacedBy(12.dp)) {
    if (s.comments.isNotEmpty() && s.comments != s.link) Button("Comments", Modifier.fillMaxWidth(), R.drawable.ic_message_square, Kind.Line, caps = false) { Window.web(s.comments) }
    if (next != null) {
        val shape = RoundedCornerShape(Round.l)
        Row(Modifier.fillMaxWidth().background(ink.panel, shape).border(1.dp, ink.rule, shape).press(shape) { Nav.replace("story:${next.id}") }.padding(18.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
            Column(Modifier.weight(1f), Arrangement.spacedBy(5.dp)) {
                Kicker("Next")
                Title(next.title, lines = 3)
                Facts(next.source, Fmt.ago(next.at))
            }
            Glyph(R.drawable.ic_arrow_right, 20.dp, ink.ink3)
        }
    }
}
