package tubcal.podcasts

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlin.math.PI
import kotlin.math.sin
import kotlinx.coroutines.launch
import tubcal.R
import tubcal.core.Core
import tubcal.core.Fmt
import tubcal.core.Nav
import tubcal.core.Saved
import tubcal.player.Engine
import tubcal.ui.Button
import tubcal.ui.Dot
import tubcal.ui.Facts
import tubcal.ui.Field
import tubcal.ui.Gap
import tubcal.ui.Glyph
import tubcal.ui.Kicker
import tubcal.ui.Kind
import tubcal.ui.Line
import tubcal.ui.LocalStill
import tubcal.ui.Painted
import tubcal.ui.Picture
import tubcal.ui.Round
import tubcal.ui.Sheet
import tubcal.ui.SheetTitle
import tubcal.ui.Title
import tubcal.ui.Turning
import tubcal.ui.Type
import tubcal.ui.Window
import tubcal.ui.ink
import tubcal.ui.press

/** Where the moon stands, and how strong its light is. */
class Sky(val x: Float, val y: Float, val r: Float, val glow: Float)

/**
 * The room's sea, the desktop's own painting of it: it swells while something plays and
 * nearly rests when nothing does. `horizon` is in dp from the top; the page's paper lies
 * over the water, part see-through. With `fade` it's gone before its lower edge.
 */
@Composable
fun Sea(modifier: Modifier, horizon: Dp, paper: Float = 0.42f, fade: Boolean = false, sky: () -> Sky) {
    val c = ink
    val plays = Track.now != null && !Engine.paused
    val pace by animateFloatAsState(if (plays) 1f else 0.1f, tween(2600), label = "sea")
    val still = LocalStill.current || !Set.moving
    val gone = if (!fade) Modifier else Modifier.graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }.drawWithContent {
        drawContent()
        drawRect(Brush.verticalGradient(0.5f to Color.Black, 1f to Color.Transparent), blendMode = BlendMode.DstIn)
    }
    Box(modifier.then(gone)) {
        Painted("sea.frag", Modifier.fillMaxSize(), every = if (still) 0 else if (plays) 40 else 90, pace = { pace }, tune = { t ->
            val s = sky()
            set("u_time", 20f + t)
            set("u_drift", 30f + t * 0.8f)
            set("u_horizon", horizon.value)
            set("u_moon", s.x, s.y, s.r)
            set("u_glow", s.glow)
            set("u_dark", if (c.dark) 1f else 0f)
            set("u_swell", 0.45f + 0.55f * pace)
        }) {
            // without shaders: an evening or a morning, a horizon and the moon
            val s = sky()
            val h = horizon.toPx()
            drawRect(Brush.verticalGradient(if (c.dark) listOf(Color(0xFF0D0D0D), Color(0xFF373737)) else listOf(Color(0xFFC9C9C9), Color(0xFFE9E9E9)), 0f, h), size = Size(size.width, h))
            drawRect(Brush.verticalGradient(if (c.dark) listOf(Color(0xFF2C2C2C), Color(0xFF101010)) else listOf(Color(0xFFC4C4C4), Color(0xFF9C9C9C)), h, size.height), Offset(0f, h))
            drawCircle((if (c.dark) Color(0xFFF4F4F4) else Color.White).copy(alpha = 0.3f + 0.7f * s.glow), s.r.dp.toPx(), Offset(s.x.dp.toPx(), s.y.dp.toPx()))
        }
        Box(Modifier.fillMaxSize().background(c.bg.copy(alpha = paper)))
    }
}

/** How far you are, as one stroke of water: what's been heard has waves in it. */
@Composable
fun Wave(part: Float, modifier: Modifier = Modifier, tint: Color = ink.ink2) {
    val rest = ink.ruleStrong
    Canvas(modifier.fillMaxWidth().height(8.dp)) {
        val x = size.width * part.coerceIn(0f, 1f)
        val y = size.height / 2
        drawLine(rest, Offset(x, y), Offset(size.width, y), 1.dp.toPx())
        if (x <= 0) return@Canvas
        val long = 13.dp.toPx()
        val high = 1.9.dp.toPx()
        val p = Path().apply { moveTo(0f, y) }
        var at = 0f
        while (at < x) {
            at = (at + 2f).coerceAtMost(x)
            // it runs out flat into the line that's left
            p.lineTo(at, y + sin(at / long * 2 * PI.toFloat()) * high * ((x - at) / long).coerceIn(0f, 1f))
        }
        drawPath(p, tint, style = Stroke(1.6.dp.toPx(), cap = StrokeCap.Round))
    }
}

/** An episode in a list. Its round button plays it where you are; the line opens its page. */
@Composable
fun EpisodeRow(e: Episode, modifier: Modifier = Modifier, art: Boolean = true, show: Boolean = true) {
    var menu by remember { mutableStateOf(false) }
    val live = Track.now?.e?.id == e.id
    val at = if (live && Engine.position > 0) Engine.position else e.position
    val long = if (live && Engine.duration > 0) Engine.duration else e.duration
    val going = Keeper.going[e.id]
    Row(modifier.fillMaxWidth().press(long = { menu = true }) { Nav.open("episode:${e.id}") }.padding(start = Gap.edge, end = 10.dp, top = 11.dp, bottom = 11.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
        if (art) Picture(e.image, Modifier.size(58.dp), RoundedCornerShape(Round.s))
        Column(Modifier.weight(1f), Arrangement.spacedBy(3.dp)) {
            Title(e.title, Type.title.copy(fontSize = Type.body.fontSize, lineHeight = Type.body.lineHeight), if (e.heard) ink.ink3 else ink.ink)
            Row(horizontalArrangement = Arrangement.spacedBy(7.dp), verticalAlignment = Alignment.CenterVertically) {
                if (e.kept) Glyph(R.drawable.ic_smartphone, 13.dp, ink.moss, label = "On this phone")
                if (e.marks > 0) Glyph(R.drawable.ic_bookmark, 13.dp, ink.ink3, label = "With moments you marked")
                Facts(e.show.takeIf { show }, if (going != null) "Fetching ${(going * 100).toInt()}%" else if (e.heard) "Heard" else Fmt.ago(e.at), e.long.takeIf { !e.heard || !show }, modifier = Modifier.weight(1f, false))
            }
            if (!e.heard && (at >= 5 || live) && long > 0) Wave((at / long).toFloat(), Modifier.padding(top = 2.dp, end = 12.dp), if (live) ink.ink else ink.ink3)
        }
        PlayDot(live, 44.dp) { Desk.press(e) }
    }
    if (menu) EpisodeSheet(e) { menu = false }
}

@Composable
fun PlayDot(live: Boolean, size: Dp, does: () -> Unit) {
    val plays = live && !Engine.paused
    Box(Modifier.size(size).background(if (live) ink.paper else ink.soft, androidx.compose.foundation.shape.CircleShape).press(androidx.compose.foundation.shape.CircleShape, label = if (plays) "Pause" else "Play", does = does), Alignment.Center) {
        val tint = if (live) ink.paperInk else ink.ink
        if (live && Engine.waiting && plays) Turning(size * 0.42f, tint) else Glyph(if (plays) R.drawable.ic_pause_fill else R.drawable.ic_play_fill, size * 0.4f, tint, label = if (plays) "Pause" else "Play")
    }
}

/** What can be done with an episode. */
@Composable
fun EpisodeSheet(e: Episode, page: Boolean = false, away: () -> Unit) = Sheet(away) { close ->
    SheetTitle(e.title, e.show)
    val queued = Desk.queue.any { it.id == e.id }
    if (!queued) Line("Play next", R.drawable.ic_clock_arrow_up) { close { Desk.playNext(e) } }
    Line(if (queued) "Take it out of the queue" else "Put it in the queue", R.drawable.ic_list_plus) { close { Desk.queue(e) } }
    if (!page) Line(if (e.id in Keeper.going) "Stop fetching it" else if (e.kept) "Take it off this phone" else "Keep it on this phone", R.drawable.ic_download, note = if (e.kept) Fmt.size(e.bytes) else "") { close { Keeper.press(e) } }
    Line(if (e.heard) "Mark as not heard" else "Mark as heard", R.drawable.ic_check) { close { Desk.heard(listOf(e), !e.heard) } }
    if (e.fresh) Line("Set aside", R.drawable.ic_eye_off, note = "It leaves the new ones") { close { Desk.aside(listOf(e)) } }
    val saved = Saved.has(Desk.savedId(e.id))
    Line(if (saved) "Take it off Saved" else "Save", if (saved) R.drawable.ic_bookmark_fill else R.drawable.ic_bookmark_plus) { close { Core.scope.launch { Desk.save(e) } } }
    if (!page) Line("The show", R.drawable.ic_waves) { close { Nav.open("podcast:${e.show_id}") } }
    if (e.link.startsWith("http")) {
        Line("Its page on the web", R.drawable.ic_external_link) { close { Window.web(e.link) } }
        Line("Share", R.drawable.ic_share) { close { Window.share(e.link, e.title) } }
    }
}

/** A moment you marked: what was said, what you wrote, and where. */
@Composable
fun MomentCard(m: Moment, modifier: Modifier = Modifier, where: Boolean = true, does: () -> Unit = { Desk.play(m.episode, m.at) }) {
    var menu by remember { mutableStateOf(false) }
    Row(modifier.fillMaxWidth().press(long = { menu = true }, does = does).padding(horizontal = Gap.edge, vertical = 13.dp), Arrangement.spacedBy(16.dp)) {
        Column(Modifier.width(58.dp), Arrangement.spacedBy(8.dp), Alignment.CenterHorizontally) {
            Text(Fmt.clockOf(m.at), style = Type.strong, maxLines = 1)
            if (where) Picture(m.image, Modifier.size(44.dp), RoundedCornerShape(Round.s))
        }
        Column(Modifier.weight(1f), Arrangement.spacedBy(6.dp)) {
            if (m.said.isNotEmpty()) Text("“${m.said}”", color = if (m.note.isEmpty()) ink.ink else ink.ink2, style = Type.title.copy(fontStyle = FontStyle.Italic, fontWeight = null), maxLines = 6, overflow = TextOverflow.Ellipsis)
            if (m.note.isNotEmpty()) Text(m.note, style = Type.body)
            if (m.said.isEmpty() && m.note.isEmpty()) Text("Marked ${Fmt.ago(m.made)}", color = ink.ink2, style = Type.body)
            if (where) Facts(m.title, m.show, lines = 2)
        }
    }
    if (menu) Sheet({ menu = false }) { close ->
        SheetTitle(Fmt.clockOf(m.at), m.title)
        Line("Play from here", R.drawable.ic_play) { close { Desk.play(m.episode, m.at) } }
        Line(if (m.note.isEmpty()) "Write a note" else "Change the note", R.drawable.ic_pencil) { close { Writing.of = m } }
        val words = listOf(m.said, m.note).filter { it.isNotEmpty() }.joinToString("\n\n")
        Line("Copy", R.drawable.ic_copy) { close { Window.copy("${words.ifEmpty { "A moment" }}\n\n${m.title}, ${m.show}, at ${Fmt.clockOf(m.at)}") } }
        Line("Remove", R.drawable.ic_trash_2, danger = true) { close { Desk.drop(m) } }
    }
}

/** Where a note is written. */
@Composable
fun NoteSheet() {
    val m = Writing.of ?: return
    Sheet({ Writing.of = null }) { close ->
        var words by remember(m.id) { mutableStateOf(m.note) }
        SheetTitle("The moment at ${Fmt.clockOf(m.at)}", m.title)
        Column(Modifier.padding(horizontal = Gap.edge), Arrangement.spacedBy(14.dp)) {
            if (m.said.isNotEmpty()) Text("“${m.said}”", color = ink.ink2, style = Type.title.copy(fontStyle = FontStyle.Italic, fontWeight = null))
            Field(words, { words = it }, hint = "What you want to remember of it", lines = 4, open = true)
            Button("Keep the note", Modifier.fillMaxWidth()) { close { Desk.note(m, words.trim()) } }
        }
    }
}

/** A plain word you can switch on, in a row of them. */
@Composable
fun Small(text: String, icon: Int? = null, kind: Kind = Kind.Line, busy: Boolean = false, does: () -> Unit) = Button(text, icon = icon, kind = kind, small = true, caps = false, busy = busy, does = does)

@Composable
fun News(n: Int) = Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
    Dot(size = 5.dp)
    Kicker("$n new", color = ink.shu)
}
