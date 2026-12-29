// Further in: a channel, a playlist, and searching.
package tubcal.videos

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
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
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import tubcal.R
import tubcal.core.Entry
import tubcal.core.Fmt
import tubcal.core.Nav
import tubcal.core.Pages
import tubcal.core.Prefs
import tubcal.core.Say
import tubcal.core.b
import tubcal.core.of
import tubcal.core.s
import tubcal.core.texts
import tubcal.pages.SaveButton
import tubcal.ui.Breathing
import tubcal.ui.Button
import tubcal.ui.Face
import tubcal.ui.Facts
import tubcal.ui.Flow
import tubcal.ui.Gap
import tubcal.ui.Kind
import tubcal.ui.Line
import tubcal.ui.More
import tubcal.ui.Picture
import tubcal.ui.RoundButton
import tubcal.ui.Search
import tubcal.ui.Tab
import tubcal.ui.Tabs
import tubcal.ui.Title
import tubcal.ui.TopBar
import tubcal.ui.Trouble
import tubcal.ui.Type
import tubcal.ui.Window
import tubcal.ui.ink
import tubcal.ui.press
import tubcal.ui.scrolled
import tubcal.ui.statusHeight

private val tabs = listOf("videos" to "Videos", "shorts" to "Shorts", "livestreams" to "Live", "playlists" to "Playlists")

// (another name once there are rows: the list holds on to what's at its top, and would open at its end)
private fun LazyListScope.foot(list: Pages<JsonObject>, none: String) = item(if (list.items.isEmpty()) "wait" else "foot") {
    val bad = list.trouble
    if (list.busy) Breathing(modifier = Modifier.padding(Gap.edge))
    else if (bad != null) Trouble(bad, Modifier.padding(Gap.edge)) { list.more() }
    else if (list.items.isEmpty()) Text(none, Modifier.padding(Gap.edge), ink.ink3, style = Type.body)
}

private val LINES = Regex("\\s*\\n\\s*")

@Composable
fun ChannelPage(e: Entry) {
    val mine = Follows.find(e.arg)
    val info = e.load("info") { Tube.channel(e.arg) }
    val c = info.value
    val name = c?.name ?: mine?.s("title") ?: ""
    var tab by rememberSaveable { mutableStateOf("videos") }
    val state = rememberLazyListState()
    val list = e.keep("t$tab") { scope -> Pages<JsonObject>(scope, { it.s("id") }) { after -> Tube.tab(e.arg, name, tab, after).let { it.items to it.next } } }
    More(state) { if (list.items.isNotEmpty()) list.more() }
    val face = c?.avatars?.let { Tube.best(it, 200) } ?: mine?.s("thumbnail")
    val url = "https://www.youtube.com/channel/${e.arg}"
    LaunchedEffect(c) { c?.avatars?.let { Follows.face(e.arg, Tube.best(it, 200)) } }
    Column {
        TopBar(name, scrolled(state, 40.dp, 40.dp)) {
            if (name.isNotEmpty()) SaveButton(of("id" to "yt:channel:${e.arg}", "platform" to "youtube", "title" to name, "url" to url, "thumbnail" to face, "extra" to of("kind" to "ytchannel", "channel_id" to e.arg)))
            RoundButton(R.drawable.ic_share, "Share") { Window.share(url, name) }
        }
        Flow(e, state = state) {
            item("head") {
                Column(Modifier.fillMaxWidth()) {
                    val banner = c?.banners?.let { Tube.best(it, 1000) }.orEmpty()
                    if (banner.isNotEmpty()) Picture(banner, Modifier.padding(horizontal = Gap.edge).padding(bottom = 16.dp).fillMaxWidth().aspectRatio(5.2f))
                    Row(Modifier.padding(horizontal = Gap.edge), Arrangement.spacedBy(16.dp), Alignment.CenterVertically) {
                        Face(face, name, 68.dp)
                        Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
                            Title(name, Type.name, lines = 2)
                            Facts(c?.subscriberCount?.takeIf { it > 0 }?.let { "${Fmt.count(it)} subscribers" })
                        }
                    }
                    var open by remember { mutableStateOf(false) }
                    val words = c?.description.orEmpty().trim()
                    if (words.isNotEmpty()) Text(if (open) words else words.replace(LINES, " "), Modifier.padding(top = 12.dp).press(role = null) { open = !open }.padding(horizontal = Gap.edge), ink.ink2, style = Type.small, maxLines = if (open) Int.MAX_VALUE else 3, overflow = TextOverflow.Ellipsis)
                    Row(Modifier.padding(horizontal = Gap.edge).padding(top = 14.dp, bottom = 6.dp), Arrangement.spacedBy(10.dp)) {
                        Button(if (mine != null) "Following" else "Follow", Modifier.weight(1f), kind = if (mine != null) Kind.Line else Kind.Paper, on = name.isNotEmpty(), caps = false) {
                            if (mine != null) Follows.drop(e.arg) else Follows.follow(e.arg, name, face ?: "")
                        }
                        if (mine != null) RoundButton(R.drawable.ic_bell, "Notify me about new videos", size = 48.dp, kind = if (mine.b("tell")) Kind.Paper else Kind.Line) {
                            if (mine.b("tell")) Follows.tell(e.arg, false) else Window.notices {
                                Follows.tell(e.arg, true)
                                Say.it("You'll get a notification for each new video")
                            }
                        }
                    }
                    Tabs(tabs.map { Tab(it.second) }, tabs.indexOfFirst { it.first == tab }) { tab = tabs[it].first }
                }
            }
            items(list.items, { it.s("id") }) { x -> if (x.s("kind") == "playlist") ListRow(x) else VideoRow(x, by = false) }
            foot(list, "Nothing here")
        }
    }
}

@Composable
fun PlaylistPage(e: Entry) {
    val info = e.load("info") { Tube.playlist(e.arg) }
    val c = info.value
    val state = rememberLazyListState()
    val url = "https://www.youtube.com/playlist?list=${e.arg}"
    Column {
        TopBar(c?.name ?: "", scrolled(state, 40.dp, 20.dp)) {
            if (c != null) SaveButton(of("id" to "yt:playlist:${e.arg}", "platform" to "youtube", "title" to c.name, "source" to c.uploaderName, "url" to url, "thumbnail" to Tube.best(c.thumbnails, 300), "extra" to of("kind" to "playlist", "playlist_id" to e.arg)))
            RoundButton(R.drawable.ic_share, "Share") { Window.share(url, c?.name ?: "") }
        }
        if (c == null) {
            val bad = info.trouble
            if (bad != null) Trouble(bad, Modifier.padding(Gap.edge)) { info.again() } else Breathing("Loading the playlist", Modifier.padding(Gap.edge))
            return@Column
        }
        val list = e.keep("list") { scope ->
            Pages<JsonObject>(scope, { it.s("id") }) { after -> if (after == null) c.relatedItems.mapNotNull { Tube.item(it) } to c.nextPage else Tube.playlist(e.arg, after).let { it.items to it.next } }
        }
        More(state) { list.more() }
        Flow(e, state = state) {
            item("head") {
                Column(Modifier.padding(horizontal = Gap.edge).padding(bottom = 12.dp), Arrangement.spacedBy(8.dp)) {
                    Title(c.name, Type.name, lines = 4)
                    Facts(c.uploaderName, c.streamCount.takeIf { it > 0 }?.let { Fmt.many(it, "video") })
                    Row(Modifier.padding(top = 6.dp), Arrangement.spacedBy(10.dp)) {
                        Button("Play all", Modifier.weight(1f), R.drawable.ic_play_fill, on = list.items.isNotEmpty(), caps = false) { Videos.play(list.items.first(), list.items.toList()) }
                        Button("Shuffle", Modifier.weight(1f), R.drawable.ic_shuffle, Kind.Line, on = list.items.size > 1, caps = false) { list.items.shuffled().let { Videos.play(it.first(), it) } }
                    }
                }
            }
            items(list.items, { it.s("id") }) { x -> VideoRow(x) { Videos.play(x, list.items.toList()) } }
            foot(list, "This playlist is empty")
        }
    }
}

private fun words(list: List<String>) {
    Set.words = JsonArray(list.map(::JsonPrimitive))
}

@Composable
fun SearchPage(e: Entry) {
    var text by rememberSaveable { mutableStateOf(e.arg) }
    var asked by rememberSaveable { mutableStateOf(e.arg) }
    var kind by rememberSaveable { mutableStateOf("all") }
    var ideas by remember { mutableStateOf<List<String>>(emptyList()) }
    val state = rememberLazyListState()
    LaunchedEffect(text, asked) {
        if (text.isBlank() || text == asked) ideas = emptyList()
        else {
            delay(220)
            ideas = runCatching { Tube.suggest(text) }.getOrDefault(emptyList())
        }
    }
    fun ask(w: String) {
        val q = w.trim()
        if (q.isEmpty()) return
        text = q
        // an address goes where it leads
        if (q.startsWith("http") && Videos.go(q)) return
        asked = q
        if (!Prefs.private) words((listOf(q) + Set.words.texts().filter { it != q }).take(12))
    }
    Column {
        Row(Modifier.padding(top = statusHeight() + 6.dp, start = 6.dp, end = 14.dp, bottom = 6.dp), Arrangement.spacedBy(4.dp), Alignment.CenterVertically) {
            RoundButton(R.drawable.ic_arrow_left, "Back", tint = ink.ink) { Nav.back() }
            Search(text, { text = it }, "Search YouTube", Modifier.weight(1f), open = asked.isEmpty()) { ask(text) }
        }
        if (asked.isEmpty() || text != asked) {
            val before = Set.words.texts().filter { text.isBlank() || it.startsWith(text, true) }.take(if (text.isBlank()) 12 else 3)
            Flow(null, Modifier.imePadding()) {
                items(before, { "b$it" }) { w ->
                    Line(w, R.drawable.ic_history, end = { RoundButton(R.drawable.ic_x, "Remove", glyph = 15.dp) { words(Set.words.texts().filter { it != w }) } }) { ask(w) }
                }
                items(ideas.filter { it !in before }.distinct(), { "i$it" }) { w -> Line(w, R.drawable.ic_search) { ask(w) } }
            }
            return@Column
        }
        val list = e.keep("$kind:$asked") { scope -> Pages<JsonObject>(scope, { it.s("kind") + it.s("id") }) { after -> Tube.search(asked, kind, after).let { it.items to it.next } } }
        More(state) { if (list.items.isNotEmpty()) list.more() }
        val kinds = listOf("all" to "All", "videos" to "Videos", "channels" to "Channels", "playlists" to "Playlists")
        Tabs(kinds.map { Tab(it.second) }, kinds.indexOfFirst { it.first == kind }) { kind = kinds[it].first }
        Flow(e, state = state) {
            items(list.items, { it.s("kind") + it.s("id") }) { x ->
                when (x.s("kind")) {
                    "ytchannel" -> FoundChannel(x)
                    "playlist" -> ListRow(x)
                    else -> VideoRow(x)
                }
            }
            foot(list, "Nothing found")
        }
    }
}
