package tubcal.videos

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import tubcal.R
import tubcal.core.Core
import tubcal.core.Entry
import tubcal.core.Fmt
import tubcal.core.Nav
import tubcal.core.Places
import tubcal.core.Say
import tubcal.core.b
import tubcal.core.i
import tubcal.core.s
import tubcal.core.words
import tubcal.pages.RoomHead
import tubcal.ui.Breathing
import tubcal.ui.Button
import tubcal.ui.Chip
import tubcal.ui.Empty
import tubcal.ui.Face
import tubcal.ui.Field
import tubcal.ui.Flow
import tubcal.ui.Gap
import tubcal.ui.Ghost
import tubcal.ui.Glyph
import tubcal.ui.Group
import tubcal.ui.LinksHere
import tubcal.ui.Heading
import tubcal.ui.Kicker
import tubcal.ui.RoomPage
import tubcal.ui.RoundButton
import tubcal.ui.Setting
import tubcal.ui.Sheet
import tubcal.ui.SheetTitle
import tubcal.ui.Sure
import tubcal.ui.Switch
import tubcal.ui.Tab
import tubcal.ui.Type
import tubcal.ui.Window
import tubcal.ui.ink
import tubcal.ui.press

@Composable
fun Room(e: Entry) {
    // from a notice: the video itself
    LaunchedEffect(e) { if (e.arg.length == 11) Videos.play(Follows.feed?.find { it.vid == e.arg } ?: Tube.item(e.arg, "", "", "")) }
    var adding by remember { mutableStateOf(false) }
    RoomPage(e, "Videos", "", listOf(Tab("Today"), Tab("Latest"), Tab("Live"), Tab("Channels"), Tab("Watched")), actions = {
        RoundButton(R.drawable.ic_search, "Search YouTube") { Nav.open("videos-search") }
        RoundButton(R.drawable.ic_plus, "Follow a channel") { adding = true }
    }) { tab ->
        when (tab) {
            0 -> Now { adding = true }
            1 -> Latest { adding = true }
            2 -> Live()
            3 -> Channels { adding = true }
            else -> Watched()
        }
    }
    if (adding) AddSheet { adding = false }
}

private fun again() {
    Core.scope.launch { Follows.look(true) }
}

private fun LazyListScope.nobody(add: () -> Unit) = item("nobody") {
    Empty("You don't follow anyone yet", "Follow the channels you like, without an account. Their new videos come here.", R.drawable.ic_monitor_play, action = "Follow a channel", does = add)
}

private fun going() = Places.of("videos").filter { !it.done && it.part > 0.02f && it.position > 20 }.take(12)

@Composable
private fun Now(add: () -> Unit) {
    val feed = Follows.feed
    val fresh by remember { derivedStateOf { Videos.fresh() } }
    val going by remember { derivedStateOf { going() } }
    // once you've had a look, what's here isn't new any more
    LaunchedEffect(Unit) {
        delay(4000)
        Set.seen = Fmt.now()
    }
    Flow(null, busy = Follows.busy, again = ::again) {
        if (Follows.ready && Follows.all.isEmpty()) nobody(add)
        else if (feed?.isEmpty() == true) item("none") { Empty("Nothing to show yet", "The channels you follow haven't put anything up, or couldn't be reached.", R.drawable.ic_monitor_play, action = "Look again", does = ::again) }
        else if (feed == null) item("wait") { Ghost(Modifier.padding(Gap.edge).fillMaxWidth().aspectRatio(16f / 9f)) }
        val lead = fresh.firstOrNull() ?: feed?.firstOrNull()
        if (lead != null) item("lead") { VideoCard(lead, Modifier.padding(horizontal = Gap.edge).padding(top = 18.dp)) }
        if (going.isNotEmpty()) {
            item("gh") { Heading("Where you left off") }
            item("g") { LazyRow(contentPadding = PaddingValues(horizontal = Gap.edge), horizontalArrangement = Arrangement.spacedBy(14.dp)) { items(going, { it.id }) { SmallCard(it.item) } } }
        }
        val rest = (if (fresh.size > 1) fresh else feed.orEmpty().take(12)).filter { it.s("id") != lead?.s("id") }
        if (rest.isNotEmpty()) {
            item("nh") { Heading(if (fresh.size > 1) "New in the last two days" else "Lately") }
            items(rest.take(20), { it.s("id") }) { VideoRow(it) }
        }
    }
}

@Composable
private fun Latest(add: () -> Unit) {
    var hide by rememberSaveable { mutableStateOf(false) }
    Flow(null, busy = Follows.busy, again = ::again) {
        if (Follows.ready && Follows.all.isEmpty()) return@Flow nobody(add)
        val all = Follows.feed ?: return@Flow
        item("which") { Row(Modifier.padding(horizontal = Gap.edge).padding(top = 14.dp)) { Chip("Hide what I've watched", hide) { hide = !hide } } }
        days(all.filter { !hide || Places[it.s("id")]?.done != true }) { it.i("published_at") ?: 0 }
    }
}

private fun LazyListScope.days(all: List<JsonObject>, at: (JsonObject) -> Long) = all.groupBy { Fmt.dayLabel(at(it)) }.forEach { (day, list) ->
    item("d$day") { Kicker(day, Modifier.padding(horizontal = Gap.edge).padding(top = 22.dp, bottom = 6.dp)) }
    items(list, { it.s("id") }) { VideoRow(it) }
}

@Composable
private fun Live() {
    val scope = rememberCoroutineScope()
    var busy by remember { mutableStateOf(false) }
    fun look(force: Boolean) = scope.launch {
        busy = true
        try {
            Follows.lookLive(force)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            Say.failed(e)
        } finally {
            busy = false
        }
    }
    LaunchedEffect(Follows.ready) { if (Follows.ready) look(false) }
    Flow(null, busy = busy, again = { look(true) }) {
        val live = Follows.live
        if (live == null || live.isEmpty() && busy) {
            item("wait") { Breathing("Asking your channels", Modifier.padding(Gap.edge)) }
            return@Flow
        }
        if (live.isEmpty()) item("none") { Empty("Nobody's live", "Streams from the channels you follow show up here, and the ones that are planned.", R.drawable.ic_radio) }
        val (on, soon) = live.partition { it.live == "is_live" }
        items(on, { it.s("id") }) { VideoCard(it, Modifier.padding(horizontal = Gap.edge).padding(top = 18.dp)) }
        if (soon.isNotEmpty()) item("sh") { Heading("Planned") }
        items(soon, { it.s("id") }) { VideoRow(it) }
    }
}

@Composable
private fun Channels(add: () -> Unit) {
    val last by remember { derivedStateOf { Follows.feed.orEmpty().groupBy { it.channel }.mapValues { it.value.first() } } }
    Flow(null) {
        if (Follows.ready && Follows.all.isEmpty()) return@Flow nobody(add)
        item("n") { Text(Fmt.many(Follows.all.size, "channel"), Modifier.padding(horizontal = Gap.edge).padding(top = 16.dp, bottom = 6.dp), ink.ink3, style = Type.small) }
        items(Follows.all, { it.s("id") }) { c ->
            val v = last[c.s("id")]
            Row(Modifier.fillMaxWidth().press { Nav.open("channel:${c.s("id")}") }.padding(horizontal = Gap.edge, vertical = 9.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
                Face(c.s("thumbnail"), c.s("title"), 44.dp)
                Column(Modifier.weight(1f), Arrangement.spacedBy(1.dp)) {
                    Text(c.s("title"), style = Type.strong, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    if (v != null) Text("${Fmt.ago(v.i("published_at") ?: 0)}  ·  ${v.s("title")}", color = ink.ink3, style = Type.small, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
                if (c.b("tell")) Glyph(R.drawable.ic_bell, 15.dp, ink.ink3)
            }
        }
    }
}

@Composable
private fun Watched() {
    val all by remember { derivedStateOf { Places.of("videos").take(300) } }
    Flow(null) {
        if (all.isEmpty()) item("none") { Empty("Nothing watched yet", "What you play is listed here, on this phone, with your place in it.", R.drawable.ic_history) }
        val at = all.associate { it.id to it.at }
        days(all.map { it.item }) { at[it.s("id")] ?: 0 }
    }
}

@Composable
private fun AddSheet(away: () -> Unit) = Sheet(away) { close ->
    var what by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var said by remember { mutableStateOf("") }
    val scope = rememberCoroutineScope()
    fun add() {
        val w = what.trim()
        if (w.isEmpty() || busy) return
        if (!w.startsWith("@") && "://" !in w && !(w.startsWith("UC") && w.length == 24)) return close { Nav.open("videos-search:$w") }
        busy = true
        said = ""
        scope.launch {
            try {
                Videos.add(w)
                close {}
            } catch (e: Exception) {
                said = e.words()
            } finally {
                busy = false
            }
        }
    }
    SheetTitle("Follow a channel", note = "Its address, its @name, or some words to search for.")
    Column(Modifier.imePadding().padding(horizontal = Gap.edge), Arrangement.spacedBy(12.dp)) {
        Field(what, { what = it }, hint = "@name", type = KeyboardType.Uri, icon = R.drawable.ic_user_plus, open = true) { add() }
        if (said.isNotEmpty()) Text(said, color = ink.shu, style = Type.small)
        Button("Follow", Modifier.fillMaxWidth(), on = what.isNotBlank(), busy = busy) { add() }
    }
}

// ── on Today, and in Settings ───────────────────────────────────────────────

@Composable
internal fun Slip(new: List<JsonObject>) = Column {
    RoomHead("videos", Fmt.many(new.size, "new video"))
    LazyRow(contentPadding = PaddingValues(horizontal = Gap.edge), horizontalArrangement = Arrangement.spacedBy(14.dp)) { items(new, { it.s("id") }) { SmallCard(it) } }
}

@Composable
internal fun VideosSettings() = Column {
    var sure by remember { mutableStateOf(false) }
    Group("Your channels") {
        Switch("Shorts among them", "", Set.shorts) { Set.shorts = it }
    }
    LinksHere("Open YouTube's links here", Videos.links)
    Group("History") {
        Setting("Clear what you've watched", "And your place in each video", R.drawable.ic_history, does = { sure = true })
        Setting("Clear what you've searched for", "", R.drawable.ic_search, does = {
            Set.words = JsonArray(emptyList())
            Say.it("Cleared")
        })
    }
    if (sure) Sure("Clear your history?", "What you've watched on this phone, and your place in each. If it's linked, on the computer too.", "Clear it", { sure = false }) { Places.forget("videos") }
}
