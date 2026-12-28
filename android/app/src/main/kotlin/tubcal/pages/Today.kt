// What's waiting: where you stopped, and what's new in each room. A room says for
// itself what it has (Module.today); the ones where somebody waits for you come first.
package tubcal.pages

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.snapping.rememberSnapFlingBehavior
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import tubcal.R
import tubcal.core.Entry
import tubcal.core.Fmt
import tubcal.core.Installer
import tubcal.core.Modules
import tubcal.core.Nav
import tubcal.core.Places
import tubcal.core.Prefs
import tubcal.core.Releases
import tubcal.core.Resume
import tubcal.core.Say
import tubcal.ui.Again
import tubcal.ui.Button
import tubcal.ui.Empty
import tubcal.ui.Facts
import tubcal.ui.Gap
import tubcal.ui.Glyph
import tubcal.ui.Heading
import tubcal.ui.Kicker
import tubcal.ui.Kind
import tubcal.ui.Picture
import tubcal.ui.Progress
import tubcal.ui.Round
import tubcal.ui.RoundButton
import tubcal.ui.Title
import tubcal.ui.Type
import tubcal.ui.Window
import tubcal.ui.ink
import tubcal.ui.press

@Composable
fun TodayPage(e: Entry) {
    val state = rememberLazyListState()
    Again(e) { state.animateScrollToItem(0) }
    // Lower ranks first; the bar's order among equals
    val rooms = Modules.rooms
    val slips by remember(rooms) { derivedStateOf { Modules.all.mapNotNull { m -> m.today()?.let { m.id to it } }.sortedBy { it.second.rank } } }
    val going by remember(rooms) { derivedStateOf { if (Places.ready) Modules.all.flatMap { it.resumes() }.sortedByDescending { it.at }.take(12) else emptyList() } }
    Box {
        LazyColumn(Modifier.fillMaxSize(), state, PaddingValues(bottom = 30.dp)) {
            item("head") { Head { if (state.firstVisibleItemIndex == 0) state.firstVisibleItemScrollOffset.toFloat() else 0f } }
            item("version") { NewVersion() }
            if (going.isNotEmpty()) item("going") { GoingOn(going) }
            items(slips, { it.first }) { (id, w) -> key(id) { Column(Modifier.animateItem()) { w.content() } } }
            if (going.isEmpty() && slips.isEmpty()) item("quiet") {
                Empty(
                    if (rooms.isEmpty()) "Nothing's in yet" else "Nothing's waiting",
                    if (rooms.isEmpty()) "Choose the rooms you'd like on this phone." else "What you start in a room, and what's new there, shows up here.",
                    if (rooms.isEmpty()) R.drawable.ic_package else R.drawable.ic_leaf, action = if (rooms.isEmpty()) "Choose rooms" else "",
                ) { Nav.open("modules") }
            }
        }
        // the paper behind the clock, once something has scrolled up to it
        val c = ink
        Box(Modifier.fillMaxWidth().height(tubcal.ui.statusHeight()).drawBehind { drawRect(c.bg.copy(alpha = if (state.firstVisibleItemIndex > 0) 0.94f else ((state.firstVisibleItemScrollOffset - 90.dp.toPx()) / 60.dp.toPx()).coerceIn(0f, 0.94f))) })
    }
}

@Composable
private fun Head(scroll: () -> Float) = Box(Modifier.fillMaxWidth().height(262.dp)) {
    Hills(Modifier.fillMaxSize(), scroll)
    Row(Modifier.statusBarsPadding().fillMaxWidth().padding(start = Gap.edge, end = 8.dp, top = 18.dp), verticalAlignment = Alignment.Top) {
        Column(Modifier.weight(1f), Arrangement.spacedBy(3.dp)) {
            Kicker(Fmt.dayMonth(), color = ink.ink2)
            Text(Fmt.weekday(), Modifier.semantics { heading() }, ink.ink, style = Type.h1)
        }
        RoundButton(R.drawable.ic_search, "Find") { Nav.open("find") }
        RoundButton(R.drawable.ic_bookmark, "Saved") { Nav.open("saved") }
    }
}

/** A newer Tubcal is on the phone: put it in now, or it goes in by itself later. */
@Composable
private fun NewVersion() {
    val r = Releases.ready ?: return
    val shape = RoundedCornerShape(Round.l)
    Row(
        Modifier.padding(horizontal = 14.dp).fillMaxWidth().background(ink.panel, shape).border(1.dp, ink.rule, shape).padding(start = 18.dp, end = 10.dp, top = 10.dp, bottom = 10.dp),
        Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text("Tubcal ${r.version} is here", style = Type.strong)
            Text(if (Installer.silent && Installer.allowed) "It goes in by itself once you've closed Tubcal. If you put it in now, Tubcal closes and a notice says when it's ready." else "Android asks you before it goes in.", color = ink.ink3, style = Type.small)
        }
        Button("Put in", kind = Kind.Line, small = true) {
            if (Installer.allowed) Window.notices { Releases.putIn() } else Nav.open("settings:updates")
        }
    }
}

// ── where you stopped ───────────────────────────────────────────────────────

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun GoingOn(all: List<Resume>) = Column {
    val state = rememberLazyListState()
    Heading("Go on")
    LazyRow(state = state, contentPadding = PaddingValues(horizontal = Gap.edge), horizontalArrangement = Arrangement.spacedBy(12.dp), flingBehavior = rememberSnapFlingBehavior(state)) {
        items(all, { it.module + it.title + it.kicker }) { r -> ResumeCard(r, if (all.size == 1) Modifier.fillParentMaxWidth() else Modifier.width(296.dp)) }
    }
}

@Composable
private fun ResumeCard(r: Resume, modifier: Modifier) {
    val shape = RoundedCornerShape(Round.l)
    Row(modifier.height(112.dp).background(ink.panel, shape).border(1.dp, ink.rule, shape).press(shape, label = r.verb, does = r.open)) {
        Picture(r.picture, Modifier.fillMaxHeight().then(if (r.tall) Modifier.width(76.dp) else Modifier.width(126.dp)), RoundedCornerShape(topStart = Round.l, bottomStart = Round.l), referer = r.referer) {
            if (r.picture.isNullOrEmpty()) Modules.here.find { it.id == r.module }?.let { Glyph(it.icon, 24.dp, ink.ink4, Modifier.align(Alignment.Center)) }
            if (r.verb == "Play") Box(Modifier.align(Alignment.Center).size(38.dp).background(Color(0x8C000000), CircleShape), Alignment.Center) { Glyph(R.drawable.ic_play_fill, 15.dp, Color.White) }
            if (r.progress > 0f) Progress(r.progress, Modifier.align(Alignment.BottomCenter))
        }
        Column(Modifier.weight(1f).fillMaxHeight().padding(horizontal = 14.dp, vertical = 12.dp)) {
            Kicker(r.kicker)
            Spacer(Modifier.height(5.dp))
            Title(r.title, lines = 2)
            Spacer(Modifier.weight(1f))
            Text(r.note, color = ink.ink3, style = Type.small, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
    }
}

// ── a room's part ───────────────────────────────────────────────────────────

/** How a room heads its part of Today: its mark, its name, a word, and a way in. */
@Composable
fun RoomHead(id: String, note: String = "", route: String = id) {
    val r = tubcal.core.Catalogue.of(id) ?: return
    Heading(r.name, note = note) { Nav.open(route) }
}
