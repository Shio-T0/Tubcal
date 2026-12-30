// What plays, by itself: the whole screen is the sea. The horizon is the episode from
// its beginning to its end, and the moon stands over the moment you're at; drag either.
package tubcal.podcasts

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.gestures.horizontalDrag
import androidx.compose.foundation.interaction.collectIsDraggedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.sin
import kotlinx.coroutines.launch
import tubcal.R
import tubcal.core.Core
import tubcal.core.Fmt
import tubcal.core.Nav
import tubcal.core.Say
import tubcal.core.asList
import tubcal.core.objs
import tubcal.core.to
import tubcal.player.Engine
import tubcal.player.Sleep
import tubcal.player.Stage
import tubcal.player.Stops
import tubcal.ui.BlockView
import tubcal.ui.Breathing
import tubcal.ui.Gap
import tubcal.ui.Glyph
import tubcal.ui.Kicker
import tubcal.ui.Kind
import tubcal.ui.LocalStill
import tubcal.ui.Picture
import tubcal.ui.Round
import tubcal.ui.RoundButton
import tubcal.ui.Search
import tubcal.ui.Setting
import tubcal.ui.Sheet
import tubcal.ui.SheetTitle
import tubcal.ui.Slide
import tubcal.ui.Switch
import tubcal.ui.Title
import tubcal.ui.Trouble
import tubcal.ui.Turning
import tubcal.ui.Type
import tubcal.ui.Window
import tubcal.ui.ink
import tubcal.ui.press

@Composable
internal fun Listening(t: Track) = BoxWithConstraints(Modifier.fillMaxSize()) {
    val c = ink
    val long = if (Engine.duration > 0) Engine.duration else t.e.duration
    // where a finger has it, while it's being moved
    var held by remember { mutableStateOf<Float?>(null) }
    val part = held ?: if (long > 0) (Engine.position / long).toFloat().coerceIn(0f, 1f) else 0f
    val wide = maxWidth.value
    val horizon = maxHeight * 0.56f
    var sheet by remember { mutableStateOf("") }
    Window.LightBars(c.dark, foot = true)

    Sea(Modifier.fillMaxSize(), horizon, 0.36f) {
        // it rises, stands high in the middle and sets, always over the moment you're at
        Sky(24 + (wide - 48) * part, horizon.value * (0.93f - 0.33f * sin(part * PI.toFloat())), 25f, if (Engine.paused) 0.55f else 1f)
    }
    // the words above and the buttons below are read on more of the paper
    Box(Modifier.fillMaxWidth().height(horizon * 0.62f).background(Brush.verticalGradient(listOf(c.bg.copy(alpha = 0.72f), c.bg.copy(alpha = 0.5f), Color.Transparent))))
    Box(Modifier.align(Alignment.BottomCenter).fillMaxWidth().height(maxHeight * 0.3f).background(Brush.verticalGradient(listOf(Color.Transparent, c.bg.copy(alpha = 0.62f)))))

    Column(Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding()) {
        Row(Modifier.fillMaxWidth().height(54.dp).padding(horizontal = 6.dp).pull(), verticalAlignment = Alignment.CenterVertically) {
            RoundButton(R.drawable.ic_chevron_down, "Minimize", tint = c.ink) { Stage.down() }
            Spacer(Modifier.weight(1f))
            RoundButton(R.drawable.ic_list_plus, "Queue") { go("podcasts-queue") }
            RoundButton(R.drawable.ic_ellipsis, "More") { sheet = "more" }
        }
        Column(Modifier.fillMaxWidth().padding(horizontal = 24.dp).padding(top = 10.dp).pull(), Arrangement.spacedBy(14.dp)) {
            Row(Modifier.press(RoundedCornerShape(Round.s), label = "Open the show") { go("podcast:${t.show.id}") }, Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                Picture(t.e.image, Modifier.size(46.dp), RoundedCornerShape(Round.s))
                Column(Modifier.weight(1f), Arrangement.spacedBy(1.dp)) {
                    Text(t.e.show, style = Type.small.copy(fontWeight = FontWeight.W600), maxLines = 1, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis)
                    Text(listOf(t.e.label, Fmt.date(t.e.at)).filter { it.isNotEmpty() }.joinToString("  ·  "), color = c.ink2, style = Type.small, maxLines = 1)
                }
            }
            Title(t.e.title, Type.h2, lines = 4)
            val chapter = Engine.stream?.marks?.lastOrNull { it.at <= Engine.position + 0.25 }
            if (Engine.trouble != null) Trouble(Engine.trouble ?: "") { Engine.again() }
            else if (chapter != null) Text(chapter.title, Modifier.press(RoundedCornerShape(Round.s)) { sheet = "chapters" }, c.ink2, style = Type.body, maxLines = 2)
        }
    }

    // from the horizon down
    Column(Modifier.offset(y = horizon - 26.dp).fillMaxWidth().height(maxHeight - horizon + 26.dp).navigationBarsPadding()) {
        Horizon(part, long, t, { held = it }) {
            Engine.seek(it * long)
            held = null
        }
        Row(Modifier.fillMaxWidth().padding(horizontal = 24.dp)) {
            Text(Fmt.clockOf(part * long), Modifier.weight(1f), style = Type.small.copy(fontWeight = FontWeight.W600))
            Text(if (long > 0) "−" + Fmt.clockOf((long - part * long).coerceAtLeast(0.0)) else "", color = c.ink2, style = Type.small)
        }
        Spacer(Modifier.weight(1f))
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(26.dp, Alignment.CenterHorizontally), Alignment.CenterVertically) {
            Leap(Set.back, false) { Engine.jump(-Set.back.toDouble()) }
            Box(Modifier.size(80.dp).background(c.paper, CircleShape).press(CircleShape, label = Engine.does) { Engine.toggle() }, Alignment.Center) {
                if (Engine.waiting && !Engine.paused) Turning(26.dp, c.paperInk)
                else Glyph(if (Engine.over) R.drawable.ic_rotate_ccw else if (Engine.paused) R.drawable.ic_play_fill else R.drawable.ic_pause_fill, 30.dp, c.paperInk, label = Engine.does)
            }
            Leap(Set.ahead, true) { Engine.jump(Set.ahead.toDouble()) }
        }
        Spacer(Modifier.weight(1f))
        Row(Modifier.fillMaxWidth().padding(horizontal = 18.dp), Arrangement.SpaceBetween, Alignment.CenterVertically) {
            Word(speedName(t.speed), "Speed and sound", t.show.own) { sheet = "sound" }
            Mark { Track.mark() }
            val sleeps = Sleep.on
            Word(if (Sleep.after) "At the end" else if (Sleep.at > 0) Fmt.clock(Sleep.at / 1000) else "Sleep", "Sleep timer", sleeps, R.drawable.ic_moon) { sheet = "sleep" }
        }
        Spacer(Modifier.weight(0.6f))
        Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp).padding(bottom = 6.dp), Arrangement.SpaceEvenly) {
            Plain("About") { sheet = "about" }
            if (Engine.stream?.marks?.isNotEmpty() == true) Plain("Chapters") { sheet = "chapters" }
            if (t.e.transcript) Plain("Transcript") { sheet = "transcript" }
            Plain("Moments") { sheet = "moments" }
        }
    }

    when (sheet) {
        "about" -> Sheet({ sheet = "" }, tall = true, scroll = false) { Notes(t.e) }
        "chapters" -> Sheet({ sheet = "" }, tall = true, scroll = false) { close -> Chapters(t) { at -> close { Engine.seek(at); Engine.resume() } } }
        "transcript" -> Sheet({ sheet = "" }, tall = true, scroll = false) { Transcript(t) }
        "moments" -> Sheet({ sheet = "" }, tall = true, scroll = false) { Moments(t) }
        "sound" -> Sheet({ sheet = "" }) { SoundSheet(t) }
        "sleep" -> Stops { sheet = "" }
        "more" -> EpisodeSheet(Desk.started.find { it.id == t.e.id } ?: t.e) { sheet = "" }
    }
}

/** To a page of the rooms, and this one goes down to its strip. */
private fun go(route: String) {
    Stage.down()
    Nav.open(route)
}

/** Pulled down, the page goes back to its strip. */
@Composable
private fun Modifier.pull(): Modifier {
    var by by remember { mutableStateOf(0f) }
    return pointerInput(Unit) {
        detectVerticalDragGestures(onDragStart = { by = 0f }) { p, d ->
            by += d
            if (by > 60.dp.toPx()) {
                p.consume()
                Stage.down()
            }
        }
    }
}

/** The episode from its beginning to its end. A press goes there; a drag moves the moon. */
@Composable
private fun Horizon(part: Float, long: Double, t: Track, move: (Float) -> Unit, done: (Float) -> Unit) {
    val c = ink
    val feel = LocalHapticFeedback.current
    val marks = Engine.stream?.marks.orEmpty()
    val mine = Desk.marks.orEmpty().filter { it.episode == t.e.id }
    var on by remember { mutableStateOf(false) }
    Canvas(
        Modifier.fillMaxWidth().height(52.dp).semantics {
            contentDescription = "Position"
            progressBarRangeInfo = ProgressBarRangeInfo(part, 0f..1f)
            setProgress { done(it); true }
        }.pointerInput(long) {
            val edge = 24.dp.toPx()
            fun at(x: Float) = ((x - edge) / (size.width - 2 * edge)).coerceIn(0f, 1f)
            awaitEachGesture {
                val d = awaitFirstDown()
                if (long <= 0) return@awaitEachGesture
                on = true
                feel.performHapticFeedback(HapticFeedbackType.SegmentTick)
                var p = at(d.position.x)
                move(p)
                horizontalDrag(d.id) {
                    it.consume()
                    p = at(it.position.x)
                    move(p)
                }
                on = false
                done(p)
            }
        },
    ) {
        val edge = 24.dp.toPx()
        val w = size.width - 2 * edge
        val y = 26.dp.toPx()
        fun x(at: Double) = edge + w * (at / long).toFloat().coerceIn(0f, 1f)
        drawLine(c.ink.copy(alpha = 0.26f), Offset(edge, y), Offset(edge + w, y), 1.5.dp.toPx())
        if (long > 0) {
            drawLine(c.ink.copy(alpha = 0.4f), Offset(edge, y), Offset(x(Engine.loaded), y), 1.5.dp.toPx())
            marks.forEach { if (it.at > 1) drawLine(c.ink.copy(alpha = if (it.at / long <= part) 0.95f else 0.45f), Offset(x(it.at), y - 7.dp.toPx()), Offset(x(it.at), y), 1.2.dp.toPx()) }
            mine.forEach {
                val o = Offset(x(it.at), y + 12.dp.toPx())
                drawCircle(Brush.radialGradient(listOf(c.shu.copy(alpha = 0.5f), Color.Transparent), o, 9.dp.toPx()), 9.dp.toPx(), o)
                drawCircle(c.shu, 2.5.dp.toPx(), o)
            }
        }
        val here = edge + w * part
        drawLine(c.ink, Offset(edge, y), Offset(here, y), 2.5.dp.toPx())
        drawCircle(c.ink, (if (on) 10 else 6).dp.toPx(), Offset(here, y))
    }
}

@Composable
private fun Leap(by: Int, on: Boolean, does: () -> Unit) = Box(Modifier.size(62.dp).press(CircleShape, label = if (on) "Forward $by seconds" else "Back $by seconds", does = does), Alignment.Center) {
    Glyph(if (on) R.drawable.ic_forward_10 else R.drawable.ic_rewind_10, 38.dp, ink.ink, label = if (on) "Forward" else "Back")
    Text("$by", style = Type.tiny.copy(fontWeight = FontWeight.W700, fontSize = Type.kicker.fontSize), modifier = Modifier.padding(top = 1.dp))
}

@Composable
private fun Word(text: String, label: String, on: Boolean, icon: Int? = null, does: () -> Unit) = Row(
    Modifier.height(44.dp).press(CircleShape, label = label, does = does).padding(horizontal = 14.dp), Arrangement.spacedBy(7.dp), Alignment.CenterVertically,
) {
    if (icon != null) Glyph(icon, 17.dp, if (on) ink.ink else ink.ink2)
    Text(text, color = if (on) ink.ink else ink.ink2, style = Type.strong)
}

@Composable
private fun Mark(does: () -> Unit) {
    val feel = LocalHapticFeedback.current
    Row(
        Modifier.height(44.dp).background(ink.bg.copy(alpha = 0.55f), CircleShape).press(CircleShape, label = "Mark this moment") {
            feel.performHapticFeedback(HapticFeedbackType.Confirm)
            does()
        }.padding(horizontal = 18.dp),
        Arrangement.spacedBy(8.dp), Alignment.CenterVertically,
    ) {
        Glyph(R.drawable.ic_bookmark, 17.dp, ink.ink)
        Text("Mark", style = Type.strong)
    }
}

@Composable
private fun Plain(text: String, does: () -> Unit) = Box(Modifier.height(46.dp).press(CircleShape, does = does).padding(horizontal = 11.dp), Alignment.Center) { Text(text, color = ink.ink2, style = Type.small.copy(fontWeight = FontWeight.W600)) }

fun speedName(v: Float) = if (v == 1f) "1×" else "%s×".format(java.util.Locale.UK, "%.2f".format(java.util.Locale.UK, v).trimEnd('0').trimEnd('.'))

// ── what's under it, in sheets ──────────────────────────────────────────────

private val foot = PaddingValues(bottom = 24.dp)

@Composable
private fun Notes(e: Episode) {
    val blocks = remember(e.id) { mutableStateOf<List<kotlinx.serialization.json.JsonObject>?>(null) }
    LaunchedEffect(e.id) { blocks.value = runCatching { Lib.ask("notes", "id" to e.id).asList.objs() }.getOrDefault(emptyList()) }
    LazyColumn(contentPadding = foot) {
        item { SheetTitle(e.title, e.show, listOf(Fmt.longDate(e.at), if (e.duration > 0) Fmt.span(e.duration) else "").filter { it.isNotEmpty() }.joinToString("  ·  ")) }
        val b = blocks.value
        if (b == null) item { Breathing("", Modifier.padding(Gap.edge)) }
        else if (b.isEmpty()) item { Text("No show notes.", Modifier.padding(Gap.edge), ink.ink3) }
        else items(b) { BlockView(it, 0.9f, link = ::link) }
    }
}

/** A time in the notes goes there; anything else is a link. */
internal fun link(url: String, id: Long? = null) {
    val at = url.removePrefix("t:").toDoubleOrNull()
    if (!url.startsWith("t:") || at == null) Window.follow(url)
    else if (id != null) Desk.play(id, at, show = false)
    else {
        Engine.seek(at)
        Engine.resume()
    }
}

private fun link(url: String) = link(url, null)

@Composable
private fun Chapters(t: Track, go: (Double) -> Unit) {
    val marks = Engine.stream?.marks.orEmpty()
    val on by remember { derivedStateOf { marks.indexOfLast { it.at <= Engine.position + 0.25 } } }
    LazyColumn(state = rememberLazyListState((on - 2).coerceAtLeast(0)), contentPadding = foot) {
        item { SheetTitle("Chapters", t.e.title) }
        itemsIndexed(marks) { i, m -> ChapterLine(Fmt.clockOf(m.at), m.title, i == on) { go(m.at) } }
    }
}

@Composable
internal fun ChapterLine(at: String, title: String, on: Boolean, does: () -> Unit) = Row(Modifier.fillMaxWidth().press(does = does).padding(horizontal = Gap.edge, vertical = 13.dp), Arrangement.spacedBy(16.dp), Alignment.CenterVertically) {
    Text(at, Modifier.size(58.dp, 20.dp), if (on) ink.ink else ink.ink3, style = Type.small, maxLines = 1)
    Text(title, Modifier.weight(1f), if (on) ink.ink else ink.ink2, style = if (on) Type.strong else Type.body)
}

/** What's said, following the voice until you scroll away from it. A press goes there. */
@Composable
private fun Transcript(t: Track) {
    val scope = rememberCoroutineScope()
    LaunchedEffect(t) { t.read() }
    val lines = t.lines
    val state = rememberLazyListState()
    val still = LocalStill.current
    var follows by remember { mutableStateOf(true) }
    var words by remember { mutableStateOf("") }
    val on by remember(lines) { derivedStateOf { t.saidAt(Engine.position) } }
    val shown = remember(lines, words) {
        val w = words.lowercase().split(' ').filter { it.isNotBlank() }
        lines.orEmpty().withIndex().filter { (_, l) -> w.isEmpty() || l.text.lowercase().let { x -> w.all { it in x } } }
    }
    // a finger on the list lets go of the voice
    val dragged by state.interactionSource.collectIsDraggedAsState()
    LaunchedEffect(dragged) { if (dragged) follows = false }
    LaunchedEffect(on, follows, lines, words) {
        if (!follows || on < 0 || words.isNotEmpty()) return@LaunchedEffect
        if (still || abs(state.firstVisibleItemIndex - on) > 30) state.scrollToItem(on, -260) else state.animateScrollToItem(on, -260)
    }
    Column(Modifier.fillMaxWidth()) {
        SheetTitle("Transcript", t.e.title)
        if (!lines.isNullOrEmpty()) Search(words, { words = it }, "Search the transcript", Modifier.padding(horizontal = Gap.edge).padding(bottom = 8.dp))
        when {
            t.noLines.isNotEmpty() -> Trouble(t.noLines, Modifier.padding(Gap.edge)) { scope.launch { t.read() } }
            lines == null -> Breathing("Loading the transcript", Modifier.padding(Gap.edge))
            lines.isEmpty() -> Text("The transcript is empty.", Modifier.padding(Gap.edge), ink.ink3)
            shown.isEmpty() -> Text("Nothing found.", Modifier.padding(Gap.edge), ink.ink3)
            else -> Box(Modifier.fillMaxHeight()) {
                LazyColumn(state = state, contentPadding = PaddingValues(bottom = 90.dp)) {
                    items(shown, { it.index }) { (i, l) ->
                        val here = i == on
                        val timed = l.at >= 0
                        Column(
                            Modifier.fillMaxWidth().then(if (timed) Modifier.press { Engine.seek(l.at); Engine.resume(); follows = true } else Modifier)
                                .padding(horizontal = Gap.edge, vertical = 7.dp),
                            Arrangement.spacedBy(3.dp),
                        ) {
                            if (l.who.isNotEmpty()) Kicker(l.who, Modifier.padding(top = 12.dp))
                            Text(l.text, color = if (here) ink.ink else if (timed && i < on) ink.ink3 else ink.ink2, style = Type.reading.copy(fontWeight = if (here) FontWeight.W500 else null))
                        }
                    }
                }
                if (!follows && on >= 0 && words.isEmpty()) tubcal.ui.Button("Follow along", Modifier.align(Alignment.BottomCenter).padding(bottom = 22.dp), icon = R.drawable.ic_waves, small = true, caps = false) { follows = true }
            }
        }
    }
}

@Composable
private fun Moments(t: Track) {
    val mine = Desk.marks.orEmpty().filter { it.episode == t.e.id }.sortedBy { it.at }
    LazyColumn(contentPadding = foot) {
        item { SheetTitle("Moments", t.e.title) }
        if (mine.isEmpty()) item { Text("Tap Mark while listening to mark a moment. It starts a few seconds back, and you can add a note.", Modifier.padding(horizontal = Gap.edge), ink.ink2) }
        items(mine, { it.id }) { MomentCard(it, where = false) { Engine.seek(it.at); Engine.resume() } }
    }
}

/** How this show plays. It's remembered for it; the usual ways are in Settings. */
@Composable
private fun SoundSheet(t: Track) {
    fun choose(key: String, v: Any?) = Core.scope.launch {
        Lib.ask("choose", "id" to t.show.id, "key" to key, "value" to v)
        t.show = Lib.ask("show", "id" to t.show.id).to()
        Engine.ways()
        Desk.lay()
    }.let {}
    SheetTitle("Speed and sound", note = "For ${t.show.title} only")
    Slide("Speed", t.speed ?: 1f, 0.6f..2.6f, 0.1f, ::speedName) { choose("speed", it) }
    Switch("Shorten silences", value = t.quiet, about = "Plays long pauses at three times the speed.") { choose("trim", it) }
    Switch("Even out voices", value = t.even, about = "Raises quiet voices. It raises music too, so leave it off for music shows.") { choose("even", it) }
    if (t.show.own) Setting("Reset", "Use the same settings as your other shows", R.drawable.ic_undo_2, does = {
        Core.scope.launch {
            for (k in listOf("speed", "trim", "even")) Lib.ask("choose", "id" to t.show.id, "key" to k, "value" to null)
            t.show = Lib.ask("show", "id" to t.show.id).to()
            Engine.ways()
            Desk.lay()
            Say.it("Settings reset")
        }
    })
}
