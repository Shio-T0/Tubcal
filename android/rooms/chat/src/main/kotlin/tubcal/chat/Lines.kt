package tubcal.chat

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.spring
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject
import tubcal.R
import tubcal.core.*
import tubcal.ui.*

/** The colours of what's written on a slip. */
private class Slips(val theirs: Color, val theirsEdge: Color, val mine: Color, val mineEdge: Color)

private val evening = Slips(Color(0xFF282A2E), Color(0xFF33353A), Color(0xFF37393E), Color(0xFF45484E))
private val day = Slips(Color(0xFFF8F6F1), Color(0xFFDDD6CA), Color(0xFFE1DACD), Color(0xFFCFC6B6))

/** What can be done with a line, from wherever it's drawn. */
internal interface Hands {
    fun hold(l: Said)
    fun link(l: Said, to: String)
    fun open(l: Said)
    fun seek(event: String)
    fun answer(l: Said)
    fun marks(l: Said)
    fun person(l: Said)
}

@Composable
internal fun LineView(l: Said, t: Talking, column: Boolean, h: Hands, modifier: Modifier = Modifier) = when (l.kind) {
    "day" -> Day(l.words, modifier)
    "new" -> New(modifier)
    "start" -> Start(t.head, modifier)
    "note" -> Text(l.words, modifier.fillMaxWidth().padding(horizontal = 40.dp, vertical = 7.dp), ink.ink3, style = Type.tiny, textAlign = TextAlign.Center)
    else -> if (column) InColumn(l, t, h, modifier) else InSlips(l, t, h, modifier)
}

@Composable
private fun Day(words: String, modifier: Modifier) {
    val line = ink.ruleStrong
    Row(modifier.fillMaxWidth().padding(horizontal = 26.dp).padding(top = 22.dp, bottom = 12.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
        Box(Modifier.weight(1f).height(1.dp).background(Brush.horizontalGradient(listOf(Color.Transparent, line))))
        Text(words, color = ink.ink2, style = Type.small.copy(fontFamily = Face.serif))
        Box(Modifier.weight(1f).height(1.dp).background(Brush.horizontalGradient(listOf(line, Color.Transparent))))
    }
}

@Composable
private fun New(modifier: Modifier) = Row(modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 10.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
    Box(Modifier.weight(1f).height(1.dp).background(ink.shu.copy(alpha = 0.45f)))
    Kicker("New", color = ink.shu)
    Box(Modifier.weight(1f).height(1.dp).background(ink.shu.copy(alpha = 0.45f)))
}

@Composable
private fun Start(h: Head?, modifier: Modifier) {
    if (h == null) return
    Column(modifier.fillMaxWidth().padding(horizontal = 40.dp).padding(top = 46.dp, bottom = 20.dp), Arrangement.spacedBy(6.dp), Alignment.CenterHorizontally) {
        Who(h.face, h.crest, 76.dp, tile = !h.direct)
        Text(h.name, Modifier.padding(top = 8.dp), style = Type.h3, textAlign = TextAlign.Center)
        Text(if (h.direct) "The beginning of your conversation." else "The beginning of this room.", color = ink.ink3, style = Type.small, textAlign = TextAlign.Center)
        Text(h.lock_note, Modifier.padding(top = 4.dp), ink.ink3, style = Type.tiny, textAlign = TextAlign.Center)
    }
}

/** Held, a line says what can be done with it; drawn aside, you answer it. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun Modifier.held(l: Said, h: Hands): Modifier {
    val feel = LocalHapticFeedback.current
    return combinedClickable(
        remember { MutableInteractionSource() }, null, onLongClickLabel = "What can be done with it",
        onLongClick = {
            feel.performHapticFeedback(HapticFeedbackType.LongPress)
            h.hold(l)
        },
    ) {}
}

@Composable
private fun Aside(l: Said, h: Hands, content: @Composable BoxScope.() -> Unit) {
    if (!l.can_reply) return Box(Modifier.fillMaxWidth(), content = content)
    val x = remember { Animatable(0f) }
    val scope = rememberCoroutineScope()
    val feel = LocalHapticFeedback.current
    val now by rememberUpdatedState(l)
    Box(
        Modifier.fillMaxWidth().pointerInput(Unit) {
            val far = 58.dp.toPx()
            var there = false
            detectHorizontalDragGestures(
                onDragEnd = {
                    if (there) h.answer(now)
                    there = false
                    scope.launch { x.animateTo(0f, spring(0.75f, 500f)) }
                },
                onDragCancel = { there = false; scope.launch { x.animateTo(0f) } },
            ) { c, by ->
                // it goes to the right, and ever harder
                val to = (x.value + by * (1f - (x.value / (far * 1.7f)).coerceIn(0f, 0.92f))).coerceAtLeast(0f)
                if (to > 0) c.consume()
                scope.launch { x.snapTo(to) }
                if (to >= far != there) {
                    there = to >= far
                    if (there) feel.performHapticFeedback(HapticFeedbackType.GestureThresholdActivate)
                }
            }
        },
    ) {
        // the arrow is taller than a short line, which mustn't grow for it
        Box(Modifier.matchParentSize().wrapContentHeight(unbounded = true).padding(start = 14.dp)) {
            Box(Modifier.size(32.dp).graphicsLayer {
                val on = (x.value / 58.dp.toPx()).coerceIn(0f, 1f)
                alpha = on
                scaleX = 0.7f + 0.3f * on
                scaleY = scaleX
            }.background(ink.soft, CircleShape), Alignment.Center) { Glyph(R.drawable.ic_reply, 16.dp, ink.ink2) }
        }
        Box(Modifier.fillMaxWidth().graphicsLayer { translationX = x.value }, content = content)
    }
}

/** A line you were brought to stands out for a moment. */
@Composable
private fun lit(l: Said) = animateColorAsState(if (l.lit) ink.gold.copy(alpha = 0.16f) else Color.Transparent, label = "lit").value

// ── two people: slips of paper on the water ─────────────────────────────────

@Composable
private fun InSlips(l: Said, t: Talking, h: Hands, modifier: Modifier) = Box(modifier.fillMaxWidth().background(lit(l))) {
    Aside(l, h) {
        BoxWithConstraints(Modifier.fillMaxWidth().padding(horizontal = 12.dp)) {
            val most = if (maxWidth > 620.dp) 460.dp else maxWidth * 0.8f
            Column(Modifier.align(if (l.mine) Alignment.CenterEnd else Alignment.CenterStart).widthIn(max = most).padding(top = if (l.first) 7.dp else 2.dp, bottom = if (l.last) 3.dp else 0.dp), horizontalAlignment = if (l.mine) Alignment.End else Alignment.Start) {
                val c = if (ink.dark) evening else day
                val b = l.body
                val bare = b.kind == "picture" && b.sticker || b.kind == "text" && b.big && l.reply == null
                val big = 14.dp
                val small = 4.dp
                val shape = RoundedCornerShape(
                    topStart = if (!l.mine && !l.first) small else big, topEnd = if (l.mine && !l.first) small else big,
                    bottomEnd = if (l.mine && !l.last) small else big, bottomStart = if (!l.mine && !l.last) small else big,
                )
                val pad = if (l.pictured) PaddingValues(5.dp) else PaddingValues(start = 13.dp, end = 13.dp, top = 8.dp, bottom = 9.dp)
                Column(
                    Modifier.alpha(if (l.state == 1) 0.72f else 1f).then(
                        if (bare) Modifier.held(l, h)
                        else Modifier.clip(shape).background(if (l.mine) c.mine else c.theirs).border(1.dp, if (l.state == 2) ink.shu.copy(alpha = 0.6f) else if (l.mine) c.mineEdge else c.theirsEdge, shape).held(l, h).padding(pad),
                    ),
                    Arrangement.spacedBy(6.dp),
                ) {
                    l.reply?.let { Quoted(it, Modifier.padding(horizontal = if (l.pictured) 6.dp else 0.dp).padding(top = if (l.pictured) 4.dp else 0.dp)) { h.seek(it.event) } }
                    Told(l, t, h)
                }
                Marks(l, h)
                After(l, l.last)
            }
        }
    }
}

/** Under the last of several: when, and how it's going. */
@Composable
private fun After(l: Said, last: Boolean) {
    if (l.state == 2) return Failed(l)
    val words = listOfNotNull(
        l.time.takeIf { last && l.state == 0 }, "edited".takeIf { l.edited },
        when { l.state != 1 -> null; l.waits -> "Waiting for the connection"; (l.progress ?: 0f) > 0f -> "Sending, ${(l.progress!! * 100).toInt()}%"; else -> "Sending" },
        l.readers_text.takeIf { it.isNotEmpty() && l.readers.isEmpty() },
    )
    if (words.isEmpty() && l.shield == null) return
    Row(Modifier.padding(horizontal = 6.dp).padding(top = 3.dp), Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
        l.shield?.let { s -> Glyph(R.drawable.ic_shield_alert, 13.dp, if (l.red) ink.shu else ink.ink3, Modifier.press(CircleShape) { Say.it(s) }, label = s) }
        if (words.isNotEmpty()) Text(words.joinToString(" · "), color = ink.ink3, style = Type.tiny.copy(fontSize = 11.sp))
    }
}

@Composable
private fun Failed(l: Said) = Column(Modifier.padding(top = 5.dp), Arrangement.spacedBy(6.dp), Alignment.End) {
    Text(l.stuck.ifEmpty { "It wasn't sent." }, color = ink.shu, style = Type.tiny)
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Button("Delete", kind = Kind.Quiet, small = true) { Desk.act("drop", "line" to l.key) }
        Button("Send again", kind = Kind.Line, small = true) { Desk.act("again", "line" to l.key) }
    }
}

@Composable
internal fun Quoted(q: Answered, modifier: Modifier = Modifier, does: () -> Unit) = Row(modifier.clip(RoundedCornerShape(Round.s)).press(RoundedCornerShape(Round.s), does = does).height(IntrinsicSize.Min), Arrangement.spacedBy(9.dp)) {
    Box(Modifier.width(2.dp).fillMaxHeight().background(ink.ink3))
    Column(Modifier.padding(vertical = 1.dp)) {
        Text(q.who, color = ink.ink2, style = Type.tiny.copy(fontWeight = FontWeight.W600), maxLines = 1, overflow = TextOverflow.Ellipsis)
        Text(q.words, color = ink.ink3, style = Type.small, maxLines = 2, overflow = TextOverflow.Ellipsis)
    }
}

/** The signs others put under it. Pressed, it says whose they are. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Marks(l: Said, h: Hands) {
    if (l.marks.isEmpty()) return
    FlowRow(Modifier.padding(top = 4.dp), Arrangement.spacedBy(5.dp), Arrangement.spacedBy(5.dp)) {
        l.marks.forEach { m ->
            Row(
                Modifier.background(if (m.mine) ink.shuSoft else ink.soft, CircleShape).border(1.dp, if (m.mine) ink.shu.copy(alpha = 0.4f) else ink.rule, CircleShape).press(CircleShape, label = "${m.sign}, ${m.who}") { h.marks(l) }.padding(horizontal = 9.dp, vertical = 4.dp),
                Arrangement.spacedBy(5.dp), Alignment.CenterVertically,
            ) {
                Text(m.sign, style = Type.small, maxLines = 1)
                if (m.count > 1) Text("${m.count}", color = ink.ink2, style = Type.tiny)
            }
        }
    }
}

// ── a room: one column, a thread down its side ──────────────────────────────

@Composable
private fun InColumn(l: Said, t: Talking, h: Hands, modifier: Modifier) {
    val thread = ink.rule
    val edge = if (l.loud) ink.shu else Color.Transparent
    Box(modifier.fillMaxWidth().background(lit(l)).drawBehind {
        val x = 29.dp.toPx()
        drawLine(thread, Offset(x, if (l.first) 22.dp.toPx() else 0f), Offset(x, if (l.last) size.height - 6.dp.toPx() else size.height), 1.dp.toPx())
        if (l.loud) drawRoundRect(edge, Offset(0f, 4.dp.toPx()), Size(3.dp.toPx(), size.height - 8.dp.toPx()), CornerRadius(2.dp.toPx()))
    }) {
        Aside(l, h) {
            Row(Modifier.fillMaxWidth().held(l, h).padding(start = 15.dp, end = Gap.edge, top = if (l.first) 12.dp else 3.dp, bottom = 2.dp), Arrangement.spacedBy(13.dp)) {
                Box(Modifier.width(28.dp)) { if (l.first) Who(l.face, l.user, 28.dp, Modifier.press(CircleShape, label = l.who) { h.person(l) }) }
                Column(Modifier.weight(1f)) {
                    if (l.first) Row(Modifier.padding(bottom = 3.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
                        Text(l.who, Modifier.weight(1f, fill = false), style = Type.small.copy(fontFamily = Face.serif, fontWeight = FontWeight.W600, fontSize = 14.5.sp), maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Text(l.time, color = ink.ink3, style = Type.tiny.copy(fontSize = 11.sp))
                    }
                    Column(Modifier.alpha(if (l.state == 1) 0.72f else 1f), Arrangement.spacedBy(6.dp)) {
                        l.reply?.let { Quoted(it) { h.seek(it.event) } }
                        Told(l, t, h)
                    }
                    Marks(l, h)
                    After(l, false)
                    if (l.readers.isNotEmpty()) Row(Modifier.fillMaxWidth().padding(top = 4.dp), Arrangement.spacedBy((-5).dp, Alignment.End), Alignment.CenterVertically) {
                        l.readers.forEach { Who(it.face, it.id, 17.dp) }
                        if (l.readers_text.isNotEmpty()) Text(l.readers_text, Modifier.padding(start = 11.dp), ink.ink3, style = Type.tiny.copy(fontSize = 11.sp))
                    }
                }
            }
        }
    }
}

// ── what it says ────────────────────────────────────────────────────────────

/** Paragraphs, lists, quotes and code, close together as in a letter. */
@Composable
internal fun Paras(all: List<JsonObject>, style: TextStyle, color: Color = ink.ink, link: (String) -> Unit) = Column(verticalArrangement = Arrangement.spacedBy((style.lineHeight.value * 0.3f).dp)) {
    all.forEach { b ->
        when (b.s("k")) {
            "Text" -> MarkedText(b.s("md"), style, color = color, link = link)
            "Head" -> Text(b.s("text"), color = color, style = style.copy(fontWeight = FontWeight.W700, fontSize = style.fontSize * if (b.int("level") <= 2) 1.2f else 1.08f, lineHeight = style.lineHeight * 1.15f))
            "Quote" -> Row(Modifier.height(IntrinsicSize.Min), Arrangement.spacedBy(10.dp)) {
                Box(Modifier.width(2.dp).fillMaxHeight().background(ink.ruleStrong))
                MarkedText(b.s("md"), style, color = ink.ink2, link = link)
            }
            "Code" -> Box(Modifier.clip(RoundedCornerShape(Round.s)).background(ink.sunken).border(1.dp, ink.rule, RoundedCornerShape(Round.s)).horizontalScroll(rememberScrollState()).padding(horizontal = 11.dp, vertical = 9.dp)) {
                Text(b.s("text"), color = ink.ink, style = style.copy(fontFamily = Face.mono, fontSize = style.fontSize * 0.86f, lineHeight = style.lineHeight * 0.88f), softWrap = false)
            }
            "Rule" -> Rule(Modifier.width(60.dp), ink.ruleStrong)
        }
    }
}

@Composable
private fun Told(l: Said, t: Talking, h: Hands) {
    Says(l, t, h)
    // an invitation to a game, say: the room that wrote it opens it
    val r = Post.reader
    if (l.letter != null && r != null) r.label(l.letter)?.let { words ->
        Button(words, Modifier.padding(top = 2.dp), kind = Kind.Line, small = true) {
            r.open(of("talk" to t.key, "who" to l.user, "name" to l.who, "mine" to l.mine, "at" to l.at, "body" to l.letter))
        }
    }
}

@Composable
private fun Says(l: Said, t: Talking, h: Hands) {
    val b = l.body
    val style = Type.body.copy(fontSize = 15.5.sp * Set.scale, lineHeight = 21.5.sp * Set.scale)
    val link = { to: String -> h.link(l, to) }
    val caption: @Composable () -> Unit = { if (b.caption.isNotEmpty()) Box(Modifier.padding(horizontal = if (l.pictured) 8.dp else 0.dp, vertical = if (l.pictured) 3.dp else 0.dp)) { Paras(b.caption, style, link = link) } }
    when (b.kind) {
        "text" -> Paras(
            b.paras, if (b.big) style.copy(fontSize = 40.sp, lineHeight = 48.sp) else if (b.emote) style.copy(fontStyle = FontStyle.Italic) else style, if (b.faint) ink.ink2 else ink.ink, link,
        )
        "picture" -> {
            Shown(l, if (b.sticker) 150.dp else 330.dp, h)
            caption()
        }
        "video" -> {
            Shown(l, 330.dp, h)
            caption()
        }
        "voice", "sound" -> {
            Sounding(l, t)
            caption()
        }
        "file" -> {
            Row(Modifier.clip(RoundedCornerShape(Round.m)).press(RoundedCornerShape(Round.m), label = "Open ${b.name}") { h.open(l) }.padding(vertical = 3.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                Box(Modifier.size(40.dp).background(ink.soft, RoundedCornerShape(Round.m)), Alignment.Center) { if (b.busy) Turning(18.dp) else Glyph(R.drawable.ic_file, 19.dp, ink.ink2) }
                Column(Modifier.weight(1f, fill = false)) {
                    Text(b.name, style = Type.body, maxLines = 2, overflow = TextOverflow.Ellipsis)
                    Text(b.note, color = ink.ink3, style = Type.tiny)
                }
            }
            caption()
        }
        "place" -> Row(Modifier.press(RoundedCornerShape(Round.m), label = "Show it on a map") { Window.start(android.content.Intent(android.content.Intent.ACTION_VIEW, android.net.Uri.parse("geo:${b.note}?q=${b.note}"))) }.padding(vertical = 3.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
            Glyph(R.drawable.ic_map_pin, 20.dp, ink.ink2)
            Column {
                Text(b.name, style = Type.body)
                Text(b.note, color = ink.ink3, style = Type.tiny)
            }
        }
        "poll" -> Poll(l)
        else -> Row(horizontalArrangement = Arrangement.spacedBy(9.dp), verticalAlignment = Alignment.CenterVertically) {
            Glyph(if (b.kind == "gone") R.drawable.ic_trash_2 else if (b.kind == "shut") R.drawable.ic_lock else R.drawable.ic_circle_help, 15.dp, ink.ink3)
            Text(b.note, color = ink.ink3, style = Type.small.copy(fontStyle = FontStyle.Italic))
        }
    }
}

/** A picture, in the size it will have, before it's there. */
@Composable
private fun Shown(l: Said, tall: Dp, h: Hands) {
    val b = l.body
    val ratio = if (b.w > 0 && b.h > 0) (b.w.toFloat() / b.h).coerceIn(0.4f, 3.2f) else 1.3f
    val shape = RoundedCornerShape(10.dp)
    val wide = minOf(tall * ratio, 380.dp)
    Box(Modifier.widthIn(max = wide).aspectRatio(ratio).clip(shape).pointerInput(l.key) { detectTapGestures(onLongPress = { h.hold(l) }) { h.open(l) } }) {
        if (b.url.isNotEmpty()) Picture(remember(b.url) { Art(b.url) }, Modifier.fillMaxSize(), shape, if (b.sticker) ContentScale.Fit else ContentScale.Crop, b.name.ifEmpty { "Picture" }) {}
        else Box(Modifier.fillMaxSize().background(ink.sunken))
        if (b.kind == "video") {
            Box(Modifier.align(Alignment.Center).size(52.dp).background(Color(0xA6000000), CircleShape), Alignment.Center) { if (b.busy) Turning(22.dp, Color.White) else Glyph(R.drawable.ic_play_fill, 19.dp, Color.White) }
            if (b.note.isNotEmpty()) Text(b.note, Modifier.align(Alignment.BottomStart).padding(8.dp).background(Color(0x99000000), CircleShape).padding(horizontal = 8.dp, vertical = 3.dp), Color.White, style = Type.tiny)
        } else if (b.busy) Box(Modifier.align(Alignment.Center).size(44.dp).background(Color(0x99000000), CircleShape), Alignment.Center) { Turning(20.dp, Color.White) }
    }
}

/** A voice message: its shape, pressed anywhere to go there. */
@Composable
private fun Sounding(l: Said, t: Talking) {
    val b = l.body
    val mine = Voice.line == l.key
    val on = mine && Voice.on
    val far = if (mine && b.secs > 0) (Voice.at / b.secs).toFloat().coerceIn(0f, 1f) else 0f
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        if (b.kind == "sound") Text(b.name, style = Type.small.copy(fontWeight = FontWeight.W600), maxLines = 1, overflow = TextOverflow.Ellipsis)
        Row(horizontalArrangement = Arrangement.spacedBy(11.dp), verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.size(40.dp).background(ink.paper, CircleShape).press(CircleShape, label = if (on) "Pause" else "Play") { Voice.press(t.key, l) }, Alignment.Center) {
                if (mine && Voice.busy) Turning(18.dp, ink.paperInk) else Glyph(if (on) R.drawable.ic_pause_fill else R.drawable.ic_play_fill, 15.dp, ink.paperInk, label = if (on) "Pause" else "Play")
            }
            val bar = ink.ink4
            val done = ink.ink
            Box(Modifier.weight(1f, fill = false).widthIn(min = 120.dp, max = 210.dp).fillMaxWidth().height(34.dp).pointerInput(l.key) { detectTapGestures { if (Voice.line == l.key) Voice.seek((it.x / size.width) * b.secs) else Voice.press(t.key, l) } }.drawBehind {
                val w = b.wave.ifEmpty { List(32) { 0.12f } }
                val step = size.width / w.size
                w.forEachIndexed { i, v ->
                    val tall = (v.coerceIn(0.08f, 1f) * size.height)
                    drawRoundRect(if ((i + 0.5f) / w.size <= far) done else bar, Offset(i * step + step * 0.2f, (size.height - tall) / 2), Size(step * 0.55f, tall), CornerRadius(step))
                }
            })
            Column(Modifier.width(38.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                Text(if (mine && Voice.at > 0) Fmt.length(Voice.at) else if (b.kind == "voice") b.note else b.length, color = ink.ink3, style = Type.tiny, maxLines = 1)
                if (mine) Text(if (Voice.speed == 1f) "1×" else if (Voice.speed == 2f) "2×" else "1.5×", Modifier.press(CircleShape, label = "Speed") { Voice.faster() }.padding(horizontal = 6.dp, vertical = 2.dp), ink.ink2, style = Type.tiny.copy(fontWeight = FontWeight.W700))
            }
        }
    }
}

/** You choose, and then you vote: a finger that slips says nothing. */
@Composable
private fun Poll(l: Said) = Column(Modifier.widthIn(min = 230.dp), Arrangement.spacedBy(8.dp)) {
    val b = l.body
    val was = remember(b.answers) { b.answers.filter { it.mine }.map { it.id }.toSet() }
    var now by remember(was) { mutableStateOf(was) }
    Text(b.name, style = Type.title)
    b.answers.forEach { a ->
        val on = a.id in now
        Column(Modifier.fillMaxWidth().press(RoundedCornerShape(Round.s), on = !b.over) { now = if (on) now - a.id else if (b.many) now + a.id else setOf(a.id) }.padding(vertical = 5.dp), Arrangement.spacedBy(6.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.size(19.dp).background(if (on) ink.paper else Color.Transparent, if (b.many) RoundedCornerShape(5.dp) else CircleShape).border(1.5.dp, if (on) ink.paper else ink.ink3, if (b.many) RoundedCornerShape(5.dp) else CircleShape), Alignment.Center) { if (on) Glyph(R.drawable.ic_check, 12.dp, ink.paperInk) }
                Text(a.text, Modifier.weight(1f), style = Type.body)
                if (a.votes > 0) Text("${a.votes}", color = ink.ink3, style = Type.small)
            }
            if (a.share > 0) Progress(a.share, Modifier.fillMaxWidth(), ink.ink3, ink.soft) else Box(Modifier.fillMaxWidth().height(3.dp).background(ink.soft))
        }
    }
    Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween, Alignment.CenterVertically) {
        Text(b.note, color = ink.ink3, style = Type.tiny)
        if (now != was && !b.over) Button("Vote", small = true) { Desk.act("vote", "line" to l.key, "answers" to now.toList()) }
    }
}
