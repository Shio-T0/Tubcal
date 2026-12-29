package tubcal.anime

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.launch
import tubcal.R
import tubcal.anilist.AniList
import tubcal.core.*
import tubcal.ui.*
import tubcal.ui.Trouble

internal val Sleeve = RoundedCornerShape(Round.s)

/** A title's cover, on its own colour until it's there. */
@Composable
internal fun Cover(m: Media, modifier: Modifier = Modifier, large: Boolean = false, content: @Composable BoxScope.() -> Unit = {}) =
    Picture(if (large) m.large else m.cover, modifier.aspectRatio(0.7f), Sleeve, ground = (m.tint ?: ink.sunken).copy(alpha = if (m.tint == null) 1f else 0.28f)) {
        if (m.cover.isEmpty()) Text(m.title, Modifier.align(Alignment.Center).padding(8.dp), ink.ink2, style = Type.tiny, textAlign = TextAlign.Center, maxLines = 5, overflow = TextOverflow.Ellipsis)
        content()
    }

/** A few words at a cover's foot, on a shade. */
@Composable
private fun BoxScope.Foot(text: String, tint: Color = Color.White) = Box(
    Modifier.align(Alignment.BottomStart).fillMaxWidth().background(Brush.verticalGradient(listOf(Color.Transparent, Color(0xCC000000)))).padding(start = 8.dp, end = 8.dp, top = 18.dp, bottom = 7.dp),
) { Text(text, color = tint, style = Type.tiny.copy(fontWeight = FontWeight.W600, fontSize = 11.5.sp), maxLines = 1, overflow = TextOverflow.Ellipsis) }

/** What a cover says about you and the title: how many wait, that you've seen it, that it's planned. */
@Composable
internal fun BoxScope.Yours(m: Media) {
    val k = Desk.mine[m.id] ?: return
    val w = Desk.where(m)
    when {
        k.status == "COMPLETED" -> Badge(R.drawable.ic_check, "Seen", Color(0xFFC9D3B6))
        k.status == "PLANNING" -> Badge(R.drawable.ic_bookmark_fill, "Planned", Color.White)
        w.left > 0 && k.status != "DROPPED" -> Box(Modifier.align(Alignment.TopEnd).padding(5.dp).background(Color(0xE0A8472E), CircleShape).padding(horizontal = 7.dp, vertical = 2.dp)) {
            Text("${w.left}", color = Color.White, style = Type.tiny.copy(fontWeight = FontWeight.W700))
        }
    }
    if (w.part > 0) Progress(w.part, Modifier.align(Alignment.BottomStart))
}

@Composable
private fun BoxScope.Badge(icon: Int, label: String, tint: Color) = Box(Modifier.align(Alignment.TopEnd).padding(5.dp).background(Color(0xA6000000), CircleShape).padding(6.dp)) { Glyph(icon, 11.dp, tint, label = label) }

/** A cover to press, its name under it. Held, it says what you can do. */
@Composable
internal fun Poster(m: Media, modifier: Modifier = Modifier, note: String = "", foot: String = "", rank: Int = 0) {
    var held by remember { mutableStateOf(false) }
    Column(modifier.press(Sleeve, long = { held = true }) { Nav.open("title:${m.id}") }, Arrangement.spacedBy(7.dp)) {
        Cover(m, Modifier.fillMaxWidth(), large = true) {
            if (foot.isNotEmpty()) Foot(foot)
            Yours(m)
            if (rank > 0) Box(Modifier.background(Color(0xC2000000), RoundedCornerShape(bottomEnd = Round.s)).padding(horizontal = 9.dp, vertical = 4.dp)) { Text("$rank", color = Color.White, style = Type.h3.copy(fontSize = 17.sp, lineHeight = 20.sp)) }
        }
        Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Title(m.title, Type.title.copy(fontSize = 14.5.sp, lineHeight = 18.sp))
            if (note.isNotEmpty()) Text(note, color = ink.ink3, style = Type.tiny, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
    }
    if (held) Quick(m) { held = false }
}

/** Covers beside each other. */
@Composable
internal fun Covers(l: List<Media>, ranked: Boolean = false, wide: Dp = 118.dp, note: (Media) -> String = { listOf(Terms.format(it.format), it.year?.toString() ?: "").filter(String::isNotEmpty).joinToString(" · ") }, foot: (Media) -> String = { "" }) =
    LazyRow(contentPadding = PaddingValues(horizontal = Gap.edge), horizontalArrangement = Arrangement.spacedBy(14.dp)) {
        itemsIndexed(l, { _, m -> m.id }) { i, m -> Poster(m, Modifier.width(wide), note(m), foot(m), if (ranked) i + 1 else 0) }
    }

/** A title on one line. */
@Composable
internal fun TitleLine(m: Media, note: String = "", modifier: Modifier = Modifier, tape: Boolean = false, end: @Composable () -> Unit = {}) {
    var held by remember { mutableStateOf(false) }
    Row(modifier.fillMaxWidth().press(long = { held = true }) { Nav.open("title:${m.id}") }.padding(horizontal = Gap.edge, vertical = 9.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
        Cover(m, Modifier.width(52.dp))
        Column(Modifier.weight(1f), Arrangement.spacedBy(4.dp)) {
            Title(m.title, Type.title.copy(fontSize = 16.5.sp, lineHeight = 21.sp))
            if (note.isNotEmpty()) Text(note, color = ink.ink3, style = Type.small, maxLines = 2, overflow = TextOverflow.Ellipsis)
            if (tape) Tape(Desk.where(m), Modifier.padding(top = 3.dp))
        }
        end()
    }
    if (held) Quick(m) { held = false }
}

/**
 * A season as a strip of film: a frame an episode. The ones you've seen are filled,
 * the next has a red edge and fills as you watch, those that haven't aired are faint.
 * Long ones are one strip with a mark where you are.
 */
@Composable
internal fun Tape(w: Where, modifier: Modifier = Modifier, high: Dp = 7.dp, limit: Int = 30) {
    val all = maxOf(w.total, w.aired, w.watched)
    if (all <= 1) return
    val c = ink
    val words = "${w.seen} of ${if (w.total > 0) w.total else "$all so far"} seen"
    Canvas(modifier.fillMaxWidth().height(high).clearAndSetSemantics { contentDescription = words }) {
        val r = CornerRadius(1.5.dp.toPx())
        if (all > limit) {
            drawRoundRect(c.rule, size = size, cornerRadius = r)
            drawRoundRect(c.ink4.copy(alpha = 0.55f), size = Size(size.width * w.aired / all, size.height), cornerRadius = r)
            drawRoundRect(c.ink2, size = Size(size.width * w.watched / all, size.height), cornerRadius = r)
            if (w.next > 0) drawRect(c.shu, Offset((size.width * w.watched / all).coerceAtMost(size.width - 2.dp.toPx()), -2.dp.toPx()), Size(2.dp.toPx(), size.height + 4.dp.toPx()))
            return@Canvas
        }
        // a short season's frames don't stretch over the whole width
        val gap = 2.5.dp.toPx()
        val wide = ((size.width + gap) / all - gap).coerceAtMost(17.dp.toPx())
        val hair = 1.dp.toPx()
        for (i in 1..all) {
            val at = Offset((i - 1) * (wide + gap), 0f)
            val s = Size(wide, size.height)
            when {
                w.saw(i) -> drawRoundRect(c.ink2, at, s, r)
                i == w.next -> {
                    if (w.part > 0) drawRoundRect(c.shu.copy(alpha = 0.5f), at, Size(wide * w.part, size.height), r)
                    drawRoundRect(c.shu, at + Offset(hair / 2, hair / 2), Size(wide - hair, size.height - hair), r, Stroke(hair))
                }
                i <= w.aired -> drawRoundRect(c.ink3, at + Offset(hair / 2, hair / 2), Size(wide - hair, size.height - hair), r, Stroke(hair))
                else -> drawRoundRect(c.rule, at, s, r)
            }
        }
    }
}

/** "Episode 5, 3 waiting". */
internal fun Where.words(m: Media): String = when {
    next > 0 && part > 0 -> "Episode $next, ${Fmt.left(long - at)}"
    next > 0 && total == 1 -> Fmt.span(each * 60.0)
    next > 0 && left > 1 -> "Episode $next, and ${left - 1} more after it"
    next > 0 -> "Episode $next"
    airsAt > 0 -> "Episode $airs airs ${Terms.airs(airsAt)}"
    status == "COMPLETED" -> "You've seen it all"
    m.status == "NOT_YET_RELEASED" -> if (m.whenOut.isEmpty()) "Not out yet" else "Comes ${m.whenOut}"
    else -> Terms.status(m.status)
}

/** What can be done with a title without opening it. */
@Composable
internal fun Quick(m: Media, away: () -> Unit) = Sheet(away) { close ->
    val w = Desk.where(m)
    val k = Desk.mine[m.id]
    Row(Modifier.fillMaxWidth().padding(horizontal = Gap.edge).padding(bottom = 12.dp), Arrangement.spacedBy(16.dp)) {
        Cover(m, Modifier.width(76.dp))
        Column(Modifier.weight(1f), Arrangement.spacedBy(5.dp)) {
            if (k != null) Kicker(Terms.shelf(k.status))
            Title(m.title, Type.h3, lines = 3)
            Facts(*m.facts.toTypedArray(), m.whenOut, lines = 2)
            if (k != null) Tape(w, Modifier.padding(top = 4.dp))
        }
    }
    if (w.next > 0) Line(if (w.part > 0) "Resume episode ${w.next}" else if (w.total == 1) "Play" else "Play episode ${w.next}", R.drawable.ic_play, if (w.part > 0) Fmt.left(w.long - w.at) else "") { close { Desk.next(m) } }
    if (AniList.connected) {
        if (w.next > 0 && (k?.status ?: "") != "PLANNING") Line("Mark episode ${w.next} as seen", R.drawable.ic_check) { close { Desk.bump(m, 1) } }
        if (k == null) Line("Put it on your plan", R.drawable.ic_bookmark_plus) { close { Desk.status(m, "PLANNING") } }
        Line(if (k == null) "Add it with more" else "Edit on your list", R.drawable.ic_pencil, if (k == null) "A shelf, a score, dates" else listOf(Terms.score(AniList.me?.format ?: "", k.score), if (k.progress > 0) "${k.progress} seen" else "").filter { it.isNotEmpty() }.joinToString(" · ")) { close { Nav.open("title-mark:${m.id}") } }
    }
    val kept = Saved.has("anime:${m.id}")
    Line(if (kept) "Take it off Saved" else "Save", if (kept) R.drawable.ic_bookmark_check else R.drawable.ic_bookmark) { close { Core.scope.launch { Saved.toggle(Anime.saved(m)) } } }
    Line("Open its page", R.drawable.ic_arrow_right) { close { Nav.open("title:${m.id}") } }
}

/** One more seen, right in the list. */
@Composable
internal fun Bump(m: Media) {
    val w = Desk.where(m)
    if (w.bump && w.next > 0 && AniList.connected) RoundButton(R.drawable.ic_check, "Mark episode ${w.next} as seen", kind = Kind.Line, size = 44.dp, glyph = 16.dp) { Desk.bump(m, 1) }
}

@Composable
internal fun PlayRound(m: Media) = RoundButton(R.drawable.ic_play_fill, "Play episode ${Desk.where(m).next}", kind = Kind.Paper, size = 44.dp, glyph = 15.dp) { Desk.next(m) }

/** A shelf that's asked for when it comes in sight. */
@Composable
internal fun Rack(title: String, shelf: Shelves.Shelf, ranked: Boolean = false, note: String = "", more: String = "", does: (() -> Unit)? = null) {
    LaunchedEffect(shelf) { shelf.ask() }
    if (shelf.value.isEmpty() && !shelf.busy && shelf.trouble == null) return
    Column {
        Heading(title, note = note, more = more, does = does)
        when {
            shelf.value.isNotEmpty() -> Covers(shelf.value, ranked)
            shelf.trouble != null -> Trouble(shelf.trouble!!, Modifier.padding(horizontal = Gap.edge)) { shelf.ask(true) }
            else -> Row(Modifier.padding(horizontal = Gap.edge), Arrangement.spacedBy(14.dp)) { repeat(3) { Ghost(Modifier.width(118.dp).aspectRatio(0.7f), Sleeve) } }
        }
    }
}

/** Somebody drawn or real: a portrait, a name and what they are here. */
@Composable
internal fun Portrait(picture: String, name: String, note: String, modifier: Modifier = Modifier, does: () -> Unit) = Column(modifier.press(Sleeve, does = does), Arrangement.spacedBy(6.dp)) {
    Picture(picture, Modifier.fillMaxWidth().aspectRatio(0.78f), Sleeve, align = Alignment.TopCenter)
    Text(name, color = ink.ink, style = Type.small.copy(fontWeight = FontWeight.W600, lineHeight = 17.sp), maxLines = 2, overflow = TextOverflow.Ellipsis)
    if (note.isNotEmpty()) Text(note, color = ink.ink3, style = Type.tiny, maxLines = 2, overflow = TextOverflow.Ellipsis)
}

/** Waiting for something, or why it isn't there. */
@Composable
internal fun <T> Await(l: Load<T>, words: String = "Asking AniList") {
    if (l.trouble != null) Trouble(l.trouble!!, Modifier.padding(Gap.edge), does = l::again) else Breathing(words, Modifier.padding(horizontal = Gap.edge, vertical = 28.dp))
}

/** A figure with what it counts under it. */
@Composable
internal fun Figure(value: String, label: String, modifier: Modifier = Modifier, does: (() -> Unit)? = null) = Column(if (does != null) modifier.press(Sleeve, does = does).padding(vertical = 4.dp) else modifier) {
    Text(value, color = ink.ink, style = Type.figure.copy(fontSize = 25.sp, lineHeight = 30.sp), maxLines = 1)
    Text(label, color = ink.ink3, style = Type.tiny, maxLines = 2)
}

/** A bar in a list of them: a name, how much, and a word at its end. */
@Composable
internal fun Bar(name: String, part: Float, end: String, tint: Color = ink.ink2, does: (() -> Unit)? = null) = Column(
    Modifier.fillMaxWidth().then(if (does != null) Modifier.press(does = does) else Modifier).padding(horizontal = Gap.edge, vertical = 7.dp), Arrangement.spacedBy(6.dp),
) {
    Row {
        Text(name, Modifier.weight(1f), ink.ink, style = Type.small.copy(fontWeight = FontWeight.W600), maxLines = 1, overflow = TextOverflow.Ellipsis)
        Text(end, color = ink.ink3, style = Type.small, maxLines = 1)
    }
    Box(Modifier.fillMaxWidth().height(4.dp).background(ink.rule, CircleShape)) { Box(Modifier.fillMaxWidth(part.coerceIn(0.01f, 1f)).height(4.dp).background(tint, CircleShape)) }
}

/** A chip's outline without the switch: something to go to. */
@Composable
internal fun Tag(text: String, note: String = "", does: () -> Unit) = Row(
    Modifier.height(34.dp).border(1.dp, ink.rule, CircleShape).press(CircleShape, does = does).padding(horizontal = 13.dp), Arrangement.spacedBy(6.dp), Alignment.CenterVertically,
) {
    Text(text, color = ink.ink2, style = Type.small, maxLines = 1)
    if (note.isNotEmpty()) Text(note, color = ink.ink4, style = Type.tiny)
}
