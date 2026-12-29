package tubcal.mail

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.abs
import kotlinx.coroutines.launch
import tubcal.R
import tubcal.core.*
import tubcal.ui.*

/** Eight quiet inks, one per sender, so somebody is known at a glance. The desktop's own. */
@Composable
internal fun hue(i: Int): Color = when (i) {
    0 -> ink.shu
    1 -> ink.moss
    2 -> ink.mist
    3 -> ink.gold
    4 -> if (ink.dark) Color(0xFFB39AB4) else Color(0xFF7D5F80)
    5 -> if (ink.dark) Color(0xFF8FB5B1) else Color(0xFF4B7470)
    6 -> if (ink.dark) Color(0xFFC79A7C) else Color(0xFF8F6046)
    else -> if (ink.dark) Color(0xFFA5A7B8) else Color(0xFF5D6078)
}

/** A sender: their initial on their own ink. Picked, it's a tick. */
@Composable
internal fun Mark(initial: String, tint: Int, size: Dp = 40.dp, faint: Boolean = false, picked: Boolean = false, does: (() -> Unit)? = null) {
    val h = hue(tint)
    Box(
        Modifier.size(size).background(if (picked) ink.paper else h.copy(alpha = if (faint) 0.12f else 0.2f), CircleShape)
            .then(if (does != null) Modifier.press(CircleShape, label = if (picked) "Selected" else "Select", does = does) else Modifier),
        Alignment.Center,
    ) {
        if (picked) Glyph(R.drawable.ic_check, size * 0.45f, ink.paperInk)
        // what waits to be sent, and what isn't finished
        else if (initial == "→") Glyph(R.drawable.ic_send, size * 0.42f, h)
        else if (initial == "✎") Glyph(R.drawable.ic_pencil, size * 0.42f, h)
        else Text(initial, color = h, style = Type.strong.copy(fontSize = (size.value * 0.4f).sp, lineHeight = (size.value * 0.5f).sp))
    }
}

/** A conversation in a list. */
@Composable
internal fun RowLine(r: Row, picking: Boolean, picked: Boolean, alone: Boolean, pick: (() -> Unit)?, open: () -> Unit) = Row(
    Modifier.fillMaxWidth().then(if (picked) Modifier.background(ink.soft) else Modifier)
        .press(long = pick, does = { if (picking && pick != null) pick() else open() }).padding(horizontal = Gap.edge, vertical = 13.dp),
    Arrangement.spacedBy(14.dp),
) {
    Mark(r.initial, r.tint, faint = !r.unread, picked = picked, does = pick)
    Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(7.dp)) {
            Row(Modifier.weight(1f), Arrangement.spacedBy(7.dp), Alignment.CenterVertically) {
                Text(
                    r.who, Modifier.weight(1f, fill = false), if (r.unread) ink.ink else ink.ink2,
                    style = Type.body.copy(fontWeight = if (r.unread) FontWeight.W700 else FontWeight.W500), maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
                if (r.count > 0) Text("${r.count}", color = ink.ink3, style = Type.tiny)
            }
            if (r.answered) Glyph(R.drawable.ic_reply, 13.dp, ink.ink4, label = "Replied")
            if (r.files) Glyph(R.drawable.ic_paperclip, 13.dp, ink.ink3, label = "Has attachments")
            if (r.starred) Glyph(R.drawable.ic_star_fill, 13.dp, ink.gold, label = "Starred")
            Text(r.time, color = if (r.unread) ink.shu else ink.ink3, style = Type.tiny.copy(fontWeight = if (r.unread) FontWeight.W600 else null), maxLines = 1)
        }
        Title(r.subject, Type.title.copy(fontSize = 16.sp, lineHeight = 21.sp, fontWeight = if (r.unread) FontWeight.W600 else FontWeight.W400), if (r.unread) ink.ink else ink.ink2, lines = 1)
        if (r.note.isNotEmpty()) Text(r.note, color = if (r.bad) ink.shu else ink.mist, style = Type.small, maxLines = 2, overflow = TextOverflow.Ellipsis)
        else if (r.snippet.isNotEmpty()) Text(r.snippet, color = ink.ink3, style = Type.small, maxLines = 1, overflow = TextOverflow.Ellipsis)
        if (!alone && r.of.isNotEmpty()) Row(Modifier.padding(top = 3.dp), Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
            Dot(hue(r.tone), size = 5.dp)
            Text(r.of, color = ink.ink3, style = Type.tiny, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
    }
}

/** Pushed aside far enough and let go: archived to the right, the bin to the left. Only when Settings says so. */
@Composable
internal fun Aside(on: Boolean, right: () -> Unit, left: () -> Unit, content: @Composable () -> Unit) {
    if (!on) return content()
    val x = remember { Animatable(0f) }
    val scope = rememberCoroutineScope()
    val far = with(LocalDensity.current) { 96.dp.toPx() }
    val feel = LocalHapticFeedback.current
    var past by remember { mutableStateOf(false) }
    Box(Modifier.fillMaxWidth().height(IntrinsicSize.Min)) {
        val over = x.value > 0
        if (x.value != 0f) Row(
            Modifier.fillMaxSize().background(if (over) ink.mossSoft else ink.shuSoft).padding(horizontal = 26.dp), if (over) Arrangement.Start else Arrangement.End, Alignment.CenterVertically,
        ) {
            Glyph(if (over) R.drawable.ic_archive else R.drawable.ic_trash_2, 21.dp, if (over) ink.moss else ink.shu, Modifier.alpha((abs(x.value) / far).coerceIn(0.3f, 1f)))
        }
        Box(
            Modifier.graphicsLayer { translationX = x.value }.background(if (x.value != 0f) ink.bg else Color.Transparent).pointerInput(Unit) {
                detectHorizontalDragGestures(
                    onDragEnd = {
                        val gone = abs(x.value) > far
                        val way = x.value > 0
                        scope.launch {
                            if (gone) {
                                x.animateTo(if (way) size.width.toFloat() else -size.width.toFloat(), tween(180))
                                if (way) right() else left()
                                // still here when it couldn't be done
                                kotlinx.coroutines.delay(900)
                            }
                            x.animateTo(0f, tween(200))
                        }
                    },
                    onDragCancel = { scope.launch { x.animateTo(0f, tween(200)) } },
                ) { p, d ->
                    p.consume()
                    scope.launch { x.snapTo(x.value + d) }
                    val now = abs(x.value) > far
                    if (now != past) {
                        past = now
                        if (now) feel.performHapticFeedback(HapticFeedbackType.GestureThresholdActivate)
                    }
                }
            },
        ) { content() }
    }
}

/** "Today", over a day's first mail. */
@Composable
internal fun DayLine(text: String) = Kicker(text, Modifier.fillMaxWidth().padding(horizontal = Gap.edge).padding(top = 18.dp, bottom = 4.dp).semantics { contentDescription = text })

/** What went wrong with an account, over the list. */
@Composable
internal fun Troubled(s: Status) = Row(
    Modifier.padding(horizontal = 14.dp, vertical = 8.dp).fillMaxWidth().background(ink.shuSoft, androidx.compose.foundation.shape.RoundedCornerShape(Round.m)).press { Nav.open("mail-account:${s.id}") }.padding(14.dp),
    Arrangement.spacedBy(12.dp),
) {
    Glyph(R.drawable.ic_unplug, 18.dp, ink.shu)
    Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
        Text(s.name, style = Type.small.copy(fontWeight = FontWeight.W600))
        Text(s.trouble, color = ink.ink2, style = Type.small)
    }
}

/** On the Today page: what people wrote to you. */
@Composable
internal fun OnToday() = Column {
    tubcal.pages.RoomHead("mail", if (Desk.unread == 1) "1 unread" else "${Desk.unread} unread")
    val shape = androidx.compose.foundation.shape.RoundedCornerShape(Round.l)
    Column(Modifier.padding(horizontal = 14.dp).fillMaxWidth().background(ink.panel, shape).border(1.dp, ink.rule, shape).padding(vertical = 4.dp)) {
        Desk.waiting.take(3).forEachIndexed { i, r ->
            if (i > 0) Rule(Modifier.padding(start = 66.dp, end = 18.dp))
            Row(Modifier.fillMaxWidth().press { r.open() }.padding(horizontal = 14.dp, vertical = 11.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                Mark(r.initial, r.tint, 38.dp)
                Column(Modifier.weight(1f), Arrangement.spacedBy(1.dp)) {
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                        Text(r.who, Modifier.weight(1f), style = Type.small.copy(fontWeight = FontWeight.W700), maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Text(r.time, color = ink.ink3, style = Type.tiny)
                    }
                    Title(r.subject, Type.title.copy(fontSize = 15.5.sp, lineHeight = 20.sp), ink.ink2, lines = 1)
                }
            }
        }
        if (Desk.unread > 3) Text("${Fmt.many(Desk.unread - 3, "more")} waiting".replace("mores", "more"), Modifier.fillMaxWidth().press { Nav.open("mail") }.padding(horizontal = 18.dp, vertical = 12.dp), ink.ink3, style = Type.small)
    }
}
