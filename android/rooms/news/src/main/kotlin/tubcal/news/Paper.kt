package tubcal.news

import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.time.LocalDate
import java.time.format.DateTimeFormatter
import java.util.Locale
import kotlinx.coroutines.launch
import kotlinx.serialization.json.decodeFromJsonElement
import tubcal.R
import tubcal.core.Core
import tubcal.core.Entry
import tubcal.core.Fmt
import tubcal.core.Loose
import tubcal.core.Nav
import tubcal.core.Saved
import tubcal.pages.RoomHead
import tubcal.ui.Breathing
import tubcal.ui.Chip
import tubcal.ui.Dot
import tubcal.ui.Empty
import tubcal.ui.Facts
import tubcal.ui.Flow
import tubcal.ui.Gap
import tubcal.ui.Ghost
import tubcal.ui.Glyph
import tubcal.ui.Heading
import tubcal.ui.Kicker
import tubcal.ui.Line
import tubcal.ui.Picture
import tubcal.ui.Pill
import tubcal.ui.RoomPage
import tubcal.ui.Round
import tubcal.ui.RoundButton
import tubcal.ui.Rule
import tubcal.ui.Sheet
import tubcal.ui.SheetTitle
import tubcal.ui.Tab
import tubcal.ui.Title
import tubcal.ui.TopBar
import tubcal.ui.Type
import tubcal.ui.Window
import tubcal.ui.dim
import tubcal.ui.ink
import tubcal.ui.press
import tubcal.ui.scrolled

@Composable
fun Room(e: Entry) {
    val p = Desk.paper
    var adding by remember { mutableStateOf(false) }
    RoomPage(e, "News", "", listOf(Tab("Front page"), Tab("Latest"), Tab("Feeds")), head = { Masthead(p) }) { tab ->
        when (tab) {
            0 -> Front(p) { adding = true }
            1 -> Latest("") { adding = true }
            else -> Feeds(p) { adding = true }
        }
    }
    if (adding) AddSheet { adding = false }
}

private fun nameplate() = when (Fmt.partOfDay()) {
    "Morning" -> "The Morning Paper"
    "Afternoon" -> "The Afternoon Paper"
    "Evening" -> "The Evening Paper"
    else -> "The Late Paper"
}

/** The paper's own head: its name between two rules, as papers have it. */
@Composable
private fun Masthead(p: Paper?) = Column(Modifier.fillMaxWidth().padding(horizontal = Gap.edge).padding(top = 16.dp, bottom = 8.dp), horizontalAlignment = Alignment.CenterHorizontally) {
    Text(nameplate(), style = Type.h1.copy(fontSize = 34.sp, lineHeight = 40.sp), textAlign = TextAlign.Center, maxLines = 1)
    Spacer(Modifier.height(10.dp))
    Rule(color = ink.ink2)
    Spacer(Modifier.height(2.dp))
    Rule(color = ink.ruleStrong)
    Row(Modifier.fillMaxWidth().padding(top = 8.dp, bottom = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(LocalDate.now().format(DateTimeFormatter.ofPattern("EEEE, d MMMM yyyy", Locale.UK)), Modifier.weight(1f), ink.ink2, style = Type.small)
        if (Desk.busy.isNotEmpty()) Breathing(Desk.busy)
        else if (p != null && p.feeds.isNotEmpty()) Text(if (p.unread == 0) "All read" else "${p.unread} new", color = ink.ink2, style = Type.small)
    }
}

@Composable
private fun none(add: () -> Unit) = Empty("No feeds yet", "Add the sites you read, by their address. Most news sites and blogs have a feed.", R.drawable.ic_rss, action = "Add a feed", does = add)

// ── the front page ──────────────────────────────────────────────────────────

@Composable
private fun Front(p: Paper?, add: () -> Unit) = Flow(null, busy = Desk.busy.isNotEmpty(), again = Desk::again) {
    if (p == null) {
        item { Ghost(Modifier.padding(Gap.edge).fillMaxWidth().aspectRatio(1.6f)) }
        return@Flow
    }
    if (p.feeds.isEmpty()) {
        item { none(add) }
        return@Flow
    }
    val all = listOfNotNull(p.lede) + p.brief + p.parts.flatMap { listOfNotNull(it.lead) + it.rest + it.under }
    if (all.isEmpty()) item { if (Desk.busy.isNotEmpty()) Breathing(Desk.busy, Modifier.padding(Gap.edge)) else Empty("Nothing to print", "Your feeds have no stories at the moment.", R.drawable.ic_newspaper) }
    if (p.lede != null) item("lede") { Lede(p.lede, all) }
    if (p.brief.isNotEmpty()) {
        item("briefhead") { Heading("In brief") }
        items(p.brief.withIndex().toList(), { "b" + it.value.id }) { (i, s) -> Brief(i + 1, s, all) }
    }
    p.parts.forEach { part ->
        item("h" + part.feed.id) { Heading(part.feed.name, note = if (part.feed.unread > 0) "${part.feed.unread} new" else "") { Nav.open("feed:${part.feed.id}") } }
        if (part.lead != null) item("l" + part.lead.id) { Lead(part.lead, all) }
        items(part.rest + part.under, { "s" + it.id }) { s -> StoryRow(s, all, source = false) }
    }
}

private fun Modifier.story(s: Story, among: List<Story>, more: () -> Unit) = this.press(long = more) { News.open(s, among) }

@Composable
private fun Lede(s: Story, all: List<Story>) = WithMenu(s) { more ->
    Column(Modifier.fillMaxWidth().story(s, all, more).dim(Desk.isRead(s), 0.62f).padding(bottom = 10.dp)) {
        if (s.image.isNotEmpty() && !s.small) Picture(s.image, Modifier.fillMaxWidth().aspectRatio(1.62f), RoundedCornerShape(0.dp))
        Column(Modifier.padding(horizontal = Gap.edge).padding(top = 18.dp), Arrangement.spacedBy(9.dp)) {
            Title(s.title, Type.name.copy(fontSize = 28.sp, lineHeight = 34.sp), lines = 6)
            if (s.dek.isNotEmpty()) Text(s.dek, color = ink.ink2, style = Type.lead, maxLines = 5, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis)
            By(s)
        }
    }
}

@Composable
private fun By(s: Story, source: Boolean = true, modifier: Modifier = Modifier) = Row(modifier, Arrangement.spacedBy(7.dp), Alignment.CenterVertically) {
    if (!Desk.isRead(s)) Dot()
    Facts(if (source) s.source else null, Fmt.ago(s.at), s.counts.ifEmpty { null }, modifier = Modifier.weight(1f, false))
    if (Saved.has(s.id)) Glyph(R.drawable.ic_bookmark_fill, 12.dp, ink.ink3)
}

@Composable
private fun Brief(n: Int, s: Story, all: List<Story>) = WithMenu(s) { more ->
    Row(Modifier.fillMaxWidth().story(s, all, more).dim(Desk.isRead(s), 0.62f).padding(horizontal = Gap.edge, vertical = 9.dp), Arrangement.spacedBy(14.dp)) {
        Text("$n", Modifier.widthIn(min = 18.dp).padding(top = 1.dp), ink.ink3, style = Type.h3, textAlign = TextAlign.Center)
        Column(Modifier.weight(1f), Arrangement.spacedBy(4.dp)) {
            Title(s.title, lines = 3)
            By(s)
        }
    }
}

@Composable
private fun Lead(s: Story, all: List<Story>) = WithMenu(s) { more ->
    Column(Modifier.fillMaxWidth().story(s, all, more).dim(Desk.isRead(s), 0.62f).padding(horizontal = Gap.edge).padding(bottom = 12.dp), Arrangement.spacedBy(10.dp)) {
        Picture(s.image, Modifier.fillMaxWidth().aspectRatio(1.9f))
        Title(s.title, Type.name.copy(fontSize = 22.sp, lineHeight = 28.sp), lines = 4)
        By(s, source = false)
    }
}

@Composable
fun StoryRow(s: Story, all: List<Story>, source: Boolean = true) = WithMenu(s) { more ->
    Row(Modifier.fillMaxWidth().story(s, all, more).dim(Desk.isRead(s), 0.62f).padding(horizontal = Gap.edge, vertical = 11.dp), Arrangement.spacedBy(14.dp)) {
        Column(Modifier.weight(1f), Arrangement.spacedBy(5.dp)) {
            Title(s.title, lines = 3)
            By(s, source)
        }
        if (s.image.isNotEmpty()) Picture(s.image, Modifier.size(84.dp, 64.dp), RoundedCornerShape(Round.s))
    }
}

/** What else there is to do with a story, when it's held. */
@Composable
private fun WithMenu(s: Story, content: @Composable (() -> Unit) -> Unit) {
    var open by remember { mutableStateOf(false) }
    content { open = true }
    if (open) Sheet({ open = false }) { close ->
        SheetTitle(s.title, s.source, Fmt.ago(s.at))
        val read = Desk.isRead(s)
        Line(if (read) "Mark as not read" else "Mark as read", if (read) R.drawable.ic_eye_off else R.drawable.ic_eye) { close { Desk.mark(s, !read) } }
        if (s.link.isNotEmpty()) {
            Line(if (Saved.has(s.id)) "Take it off Saved" else "Save", R.drawable.ic_bookmark) { close { Saved.toggle(s.item()) } }
            Line("Share", R.drawable.ic_share) { close { Window.share(s.link, s.title) } }
            Line("Open where it was published", R.drawable.ic_external_link, Fmt.host(s.link)) { close { Window.web(s.link) } }
        }
        if (s.comments.isNotEmpty() && s.comments != s.link) Line("Read the comments", R.drawable.ic_message_square, Fmt.host(s.comments)) { close { Window.web(s.comments) } }
    }
}

// ── the latest, and one feed ────────────────────────────────────────────────

@Composable
private fun Latest(feed: String, add: () -> Unit = {}) {
    var unread by rememberSaveable { mutableStateOf(false) }
    var all by remember { mutableStateOf<List<Story>?>(null) }
    LaunchedEffect(Desk.turn, unread) { all = Loose.decodeFromJsonElement(Lib.ask("list", "feed" to feed, "unread" to unread)) }
    val list = all
    Flow(null, busy = Desk.busy.isNotEmpty(), again = Desk::again) { stories(list, unread, feed, add) { unread = it } }
}

private fun androidx.compose.foundation.lazy.LazyListScope.stories(list: List<Story>?, unread: Boolean, feed: String, add: () -> Unit, change: (Boolean) -> Unit) {
    if (Desk.paper?.feeds?.isEmpty() == true) {
        item { none(add) }
        return
    }
    item("which") {
        Row(Modifier.fillMaxWidth().padding(horizontal = Gap.edge).padding(top = 14.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
            Chip("Only what's new", unread) { change(!unread) }
            Spacer(Modifier.weight(1f))
            RoundButton(R.drawable.ic_check_check, "Mark all as read") { Desk.markAll(feed) }
        }
    }
    if (list == null) return
    if (list.isEmpty()) item("none") { Empty(if (unread) "All read" else "Nothing here", icon = R.drawable.ic_leaf) }
    list.groupBy { Fmt.dayLabel(it.at) }.forEach { (day, of) ->
        item("d$day") { Kicker(day, Modifier.padding(horizontal = Gap.edge).padding(top = 22.dp, bottom = 6.dp)) }
        items(of, { it.id }) { StoryRow(it, list, source = feed.isEmpty()) }
    }
}

@Composable
fun FeedPage(e: Entry) {
    val f = Desk.paper?.feeds?.find { it.id == e.arg }
    var unread by rememberSaveable { mutableStateOf(false) }
    var all by remember { mutableStateOf<List<Story>?>(null) }
    var menu by remember { mutableStateOf(false) }
    LaunchedEffect(Desk.turn, unread) { all = Loose.decodeFromJsonElement(Lib.ask("list", "feed" to e.arg, "unread" to unread)) }
    val state = rememberLazyListState()
    Column {
        TopBar(f?.name ?: "", scrolled(state, 40.dp)) { RoundButton(R.drawable.ic_ellipsis, "More") { menu = true } }
        Flow(e, state = state, busy = Desk.busy.isNotEmpty(), again = Desk::again) {
            item("head") {
                Column(Modifier.padding(horizontal = Gap.edge).padding(bottom = 4.dp), Arrangement.spacedBy(4.dp)) {
                    Text(f?.name ?: "", style = Type.h2)
                    Facts(f?.site?.let(Fmt::host), f?.let { Fmt.many(it.stories, "story", "stories") })
                    if (!f?.error.isNullOrEmpty()) Text(f!!.error, color = ink.shu, style = Type.small)
                }
            }
            stories(all, unread, e.arg, {}) { unread = it }
        }
    }
    if (menu && f != null) FeedSheet(f, { menu = false }) { Nav.back() }
}

// ── the feeds ───────────────────────────────────────────────────────────────

@Composable
private fun Feeds(p: Paper?, add: () -> Unit) = Flow(null) {
    if (p == null) return@Flow
    if (p.feeds.isEmpty()) {
        item { none(add) }
        return@Flow
    }
    item("add") { Line("Add a feed", R.drawable.ic_plus, "By its address, or its site's", Modifier.padding(top = 6.dp), does = add) }
    items(p.feeds, { it.id }) { f ->
        var menu by remember { mutableStateOf(false) }
        Line(f.name, R.drawable.ic_rss, f.error.ifEmpty { Fmt.host(f.site.ifEmpty { f.url }) }, Modifier.animateItem(), end = { if (f.unread > 0) Pill("${f.unread}", tint = ink.ink2, fill = ink.sunken) }, long = { menu = true }) { Nav.open("feed:${f.id}") }
        if (menu) FeedSheet(f, { menu = false }) {}
    }
}

// ── on Today ────────────────────────────────────────────────────────────────

@Composable
internal fun Slip(p: Paper) = Column {
    val all = listOfNotNull(p.lede) + p.brief
    RoomHead("news", "${p.unread} new")
    val s = p.lede ?: return@Column
    WithMenu(s) { more ->
        Row(Modifier.fillMaxWidth().story(s, all, more).dim(Desk.isRead(s), 0.62f).padding(horizontal = Gap.edge, vertical = 6.dp), Arrangement.spacedBy(16.dp)) {
            Column(Modifier.weight(1f), Arrangement.spacedBy(6.dp)) {
                Title(s.title, Type.name.copy(fontSize = 21.sp, lineHeight = 27.sp), lines = 4)
                By(s)
            }
            if (s.image.isNotEmpty()) Picture(s.image, Modifier.size(108.dp, 108.dp))
        }
    }
    p.brief.take(2).forEachIndexed { i, b -> Brief(i + 2, b, all) }
}
