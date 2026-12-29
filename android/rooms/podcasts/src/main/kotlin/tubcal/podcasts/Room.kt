package tubcal.podcasts

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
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
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlin.math.PI
import kotlin.math.sin
import java.time.LocalDateTime
import tubcal.R
import tubcal.core.Entry
import tubcal.core.Fmt
import tubcal.core.Nav
import tubcal.core.words
import tubcal.pages.RoomHead
import tubcal.player.Engine
import tubcal.player.Stage
import tubcal.ui.Button
import tubcal.ui.Chip
import tubcal.ui.Empty
import tubcal.ui.Facts
import tubcal.ui.Flow
import tubcal.ui.Gap
import tubcal.ui.Ghost
import tubcal.ui.Heading
import tubcal.ui.Kicker
import tubcal.ui.Kind
import tubcal.ui.Picture
import tubcal.ui.Reorder
import tubcal.ui.RoomPage
import tubcal.ui.Round
import tubcal.ui.RoundButton
import tubcal.ui.Search
import tubcal.ui.Tab
import tubcal.ui.Title
import tubcal.ui.TopBar
import tubcal.ui.Type
import tubcal.ui.ink
import tubcal.ui.press

@OptIn(ExperimentalFoundationApi::class)
@Composable
fun Room(e: Entry) {
    val tabs = listOf(Tab("Listen", Desk.fresh.size.takeIf { it > 0 }?.toString() ?: ""), Tab("Shows"), Tab("Moments"), Tab("On this phone"))
    val pager = rememberPagerState(if (e.arg == "kept") 3 else 0) { tabs.size }
    RoomPage(
        e, "Podcasts", "", tabs, pager = pager,
        actions = {
            RoundButton(R.drawable.ic_search, "Find shows") { Nav.open("podcasts-find") }
            RoundButton(R.drawable.ic_list_plus, "The queue") { Nav.open("podcasts-queue") }
        },
        ground = {
            // the bay the room looks out on: the sun or the moon where it stands at this hour
            Sea(Modifier.fillMaxWidth().height(350.dp), 168.dp, 0.4f, fade = true) { hourly() }
        },
    ) { tab ->
        when (tab) {
            0 -> Listen()
            1 -> Shows()
            2 -> MomentsPage()
            else -> Kept()
        }
    }
}

private fun hourly(): Sky {
    val now = LocalDateTime.now()
    val hour = now.hour + now.minute / 60f
    val sun = hour in 6f..19f
    val part = if (sun) (hour - 6f) / 13f else ((hour + 5f) % 24f) / 11f
    return Sky(60f + 270f * part, 138f - 62f * sin(part * PI.toFloat()), 19f, 0.9f)
}

@Composable
private fun Listen() {
    val live = Track.now?.e
    val hero by remember(live) { derivedStateOf { live ?: Desk.started.firstOrNull { !it.heard } ?: Desk.fresh.firstOrNull() ?: Desk.queue.firstOrNull() } }
    Flow(null, busy = Desk.busy, again = Desk::again) {
        val h = hero
        if (!Desk.ready) item("wait") { Ghost(Modifier.padding(Gap.edge).fillMaxWidth().height(170.dp)) }
        else if (h == null && Desk.shows.isEmpty()) item("none") {
            Empty("You don't follow any shows yet", "Find one by its name, or add a feed's address. If you use another podcast app, its shows can come over in one file: Settings, Podcasts.", R.drawable.ic_waves, action = "Find a show") { Nav.open("podcasts-find") }
        }
        if (h != null) item("hero") { Hero(h) }
        if (Desk.queue.isNotEmpty()) {
            val left = Desk.queue.sumOf { (it.duration - it.position).coerceAtLeast(0.0) }
            item("qh") { Heading("Up next", note = if (left > 60) Fmt.span(left) else "", more = "All") { Nav.open("podcasts-queue") } }
            items(Desk.queue.take(3), { "q${it.id}" }) { EpisodeRow(it) }
        }
        val going = Desk.started.filter { it.id != h?.id && !it.heard }.take(10)
        if (going.isNotEmpty()) {
            item("gh") { Heading("Part way through") }
            item("g") { LazyRow(contentPadding = PaddingValues(horizontal = Gap.edge), horizontalArrangement = Arrangement.spacedBy(14.dp)) { items(going, { it.id }) { Half(it) } } }
        }
        val all = Desk.fresh.filter { it.id != h?.id }
        if (all.isNotEmpty()) {
            item("nh") { Heading("New", more = "Set aside") { Desk.aside(all) } }
            item("time") {
                Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = Gap.edge).padding(bottom = 6.dp), Arrangement.spacedBy(8.dp)) {
                    listOf(0 to "Any length", 20 to "Under 20 min", 40 to "Under 40 min", 60 to "Under an hour").forEach { (n, name) -> Chip(name, Set.longest == n) { Set.longest = n } }
                }
            }
            val most = if (Set.longest == 0) Double.MAX_VALUE else Set.longest * 60 + 59.0
            val fit = all.filter { most == Double.MAX_VALUE || it.duration > 0 && it.duration <= most }.take(120)
            if (fit.isEmpty()) item("short") { Text("Nothing new is that short.", Modifier.padding(Gap.edge), ink.ink3) }
            fit.groupBy { Fmt.dayLabel(it.at) }.forEach { (day, list) ->
                item("d$day") { Kicker(day, Modifier.padding(horizontal = Gap.edge).padding(top = 18.dp, bottom = 4.dp)) }
                items(list, { it.id }) { EpisodeRow(it) }
            }
        } else if (Desk.ready && Desk.shows.isNotEmpty() && Desk.fresh.isEmpty()) item("quiet") {
            Text("Nothing new since you last listened.", Modifier.padding(horizontal = Gap.edge, vertical = 26.dp), ink.ink3)
        }
    }
}

/** What you'd most likely go on with. */
@Composable
private fun Hero(e: Episode) {
    val live = Track.now?.e?.id == e.id
    val at = if (live && Engine.position > 0) Engine.position else e.position
    val long = if (live && Engine.duration > 0) Engine.duration else e.duration
    val c = ink
    val shape = RoundedCornerShape(Round.l)
    Column(
        Modifier.padding(horizontal = 14.dp).padding(top = 92.dp).fillMaxWidth().background(c.panel.copy(alpha = 0.9f), shape).border(1.dp, c.rule, shape)
            .press(shape) { if (live) Stage.open() else Nav.open("episode:${e.id}") }.padding(18.dp),
        Arrangement.spacedBy(14.dp),
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(16.dp)) {
            Picture(e.image, Modifier.size(84.dp), RoundedCornerShape(Round.m))
            Column(Modifier.weight(1f), Arrangement.spacedBy(4.dp)) {
                Kicker(if (live) (if (Engine.paused) "Paused" else "Playing") else if (e.begun) "You stopped ${stopped(e.played)}" else if (e.fresh) "New ${Fmt.ago(e.at)}" else "Next in your queue")
                Title(e.title, Type.title, lines = 3)
                Facts(e.show)
            }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(16.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f), Arrangement.spacedBy(6.dp)) {
                Wave(if (long > 0) (at / long).toFloat() else 0f)
                Text(if (long <= 0) "" else if (at >= 5) Fmt.left(long - at) else Fmt.span(long), color = c.ink2, style = Type.small)
            }
            PlayDot(live, 54.dp) { Desk.press(e) }
        }
    }
}

private fun stopped(at: Long): String = when {
    Fmt.now() - at < 6 * 3600 -> Fmt.ago(at)
    Fmt.dayLabel(at) == "Today" -> "at ${Fmt.clock(at)}"
    Fmt.dayLabel(at) == "Yesterday" -> "yesterday"
    else -> Fmt.ago(at)
}

@Composable
private fun Half(e: Episode) = Column(Modifier.width(148.dp).press(RoundedCornerShape(Round.m)) { Nav.open("episode:${e.id}") }, Arrangement.spacedBy(8.dp)) {
    Box {
        Picture(e.image, Modifier.size(148.dp), RoundedCornerShape(Round.m))
        Box(Modifier.align(Alignment.BottomEnd).padding(8.dp)) { PlayDot(true, 40.dp) { Desk.press(e) } }
    }
    Wave(e.part)
    Title(e.title, Type.small.copy(fontWeight = androidx.compose.ui.text.font.FontWeight.W600))
    Facts(Fmt.left(e.duration - e.position), style = Type.tiny)
}

// ── shows ───────────────────────────────────────────────────────────────────

@Composable
private fun Shows() {
    val shows = if (Set.order == "name") Desk.shows else Desk.shows.sortedByDescending { it.latest }
    if (Desk.ready && shows.isEmpty()) return Flow(null) {
        item { Empty("No shows yet", "Look one up by name, or add it by its feed's address.", R.drawable.ic_waves, action = "Find a show") { Nav.open("podcasts-find") } }
    }
    tubcal.ui.Grid(GridCells.Adaptive(150.dp), busy = Desk.busy, again = Desk::again) {
        item(key = "order", span = { androidx.compose.foundation.lazy.grid.GridItemSpan(maxLineSpan) }) {
            Row(Modifier.padding(top = 8.dp), Arrangement.spacedBy(8.dp)) {
                Chip("Newest first", Set.order != "name") { Set.order = "recent" }
                Chip("By name", Set.order == "name") { Set.order = "name" }
            }
        }
        items(shows.size, { shows[it].id }) { i -> ShowTile(shows[i]) }
    }
}

@Composable
private fun ShowTile(s: Show) = Column(Modifier.press(RoundedCornerShape(Round.m)) { Nav.open("podcast:${s.id}") }, Arrangement.spacedBy(8.dp)) {
    Picture(s.image, Modifier.fillMaxWidth().aspectRatio(1f), RoundedCornerShape(Round.m))
    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Text(s.title, style = Type.strong, maxLines = 1, overflow = TextOverflow.Ellipsis)
        if (s.error.isNotEmpty()) Text("Its feed doesn't answer", color = ink.shu, style = Type.small, maxLines = 1)
        else if (s.fresh > 0) News(s.fresh)
        else Text(if (s.latest > 0) Fmt.ago(s.latest) else "No episodes", color = ink.ink3, style = Type.small, maxLines = 1)
    }
}

// ── moments, and what's on the phone ────────────────────────────────────────

@Composable
private fun MomentsPage() {
    var words by rememberSaveable { mutableStateOf("") }
    val all = Desk.marks.orEmpty()
    val w = words.lowercase().split(' ').filter { it.isNotBlank() }
    val shown = all.filter { m -> val x = "${m.said} ${m.note} ${m.title} ${m.show}".lowercase(); w.all { it in x } }.sortedByDescending { it.made }
    Flow(null) {
        if (all.isEmpty()) item("none") { Empty("Nothing marked yet", "While you listen, press Mark. The moment starts a few seconds back, so what you just heard is in it, and you can write a note to it.", R.drawable.ic_bookmark) }
        else item("find") { Search(words, { words = it }, "What was said, or what you wrote", Modifier.padding(horizontal = Gap.edge).padding(top = 14.dp, bottom = 8.dp)) }
        if (all.isNotEmpty() && shown.isEmpty()) item("no") { Text("No marked moment has those words.", Modifier.padding(Gap.edge), ink.ink3) }
        items(shown, { it.id }) { MomentCard(it) }
    }
}

@Composable
private fun Kept() {
    Flow(null) {
        val coming = (Desk.fresh + Desk.started + Desk.queue).distinctBy { it.id }.filter { it.id in Keeper.going && !it.kept }
        if (Desk.kept.isEmpty() && Keeper.going.isEmpty()) item("none") { Empty("Nothing kept yet", "Episodes stream as you listen. Keep one and it plays without a connection. A show's page can keep its newest episodes for you.", R.drawable.ic_smartphone) }
        else item("n") { Text(listOf(if (Desk.kept.isEmpty()) "" else "${Fmt.many(Desk.kept.size, "episode")}, ${Fmt.size(Desk.kept.sumOf { it.bytes })}", if (Keeper.going.isEmpty()) "" else "${Keeper.going.size} on the way").filter { it.isNotEmpty() }.joinToString("  ·  "), Modifier.padding(horizontal = Gap.edge).padding(top = 16.dp, bottom = 6.dp), ink.ink3, style = Type.small) }
        items(coming, { "c${it.id}" }) { EpisodeRow(it) }
        items(Desk.kept, { it.id }) { EpisodeRow(it) }
    }
}

// ── the queue ───────────────────────────────────────────────────────────────

@Composable
fun QueuePage(e: Entry) = Column {
    TopBar("Up next") { if (Desk.queue.isNotEmpty()) Small("Clear", kind = Kind.Quiet) { Desk.clearQueue() } }
    Flow(e) {
        if (Desk.queue.isEmpty()) item("none") { Empty("The queue is empty", "Hold an episode and put it in the queue. It plays when the one before it ends.", R.drawable.ic_list_plus) }
        else item("q") {
            Reorder(Desk.queue, { it.id }, 78.dp, Desk::order) { x ->
                Row(Modifier.fillMaxWidth().press { Nav.open("episode:${x.id}") }.padding(start = Gap.edge), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
                    Picture(x.image, Modifier.size(50.dp), RoundedCornerShape(Round.s))
                    Column(Modifier.weight(1f)) {
                        Title(x.title, Type.strong, lines = 1)
                        Facts(x.show, x.long)
                    }
                    RoundButton(R.drawable.ic_x, "Take it out", glyph = 16.dp) { Desk.queue(x) }
                }
            }
        }
    }
}

// ── on Today ────────────────────────────────────────────────────────────────

@Composable
internal fun Slip(new: List<Episode>, all: Int) = Column {
    RoomHead("podcasts", Fmt.many(all, "new episode"))
    new.take(3).forEach { EpisodeRow(it) }
}
