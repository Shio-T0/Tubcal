// What's over the picture: its buttons, the line of where it is, and the fingers on it.
package tubcal.player

import android.content.Context
import android.media.AudioManager
import android.text.Spanned
import android.text.style.StyleSpan
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shadow
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coil3.compose.rememberAsyncImagePainter
import kotlin.math.roundToInt
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import tubcal.R
import tubcal.core.Fmt
import tubcal.core.Saved
import tubcal.ui.Button
import tubcal.ui.Glyph
import tubcal.ui.Kicker
import tubcal.ui.Kind
import tubcal.ui.Round
import tubcal.ui.RoundButton
import tubcal.ui.Title
import tubcal.ui.Turning
import tubcal.ui.Type
import tubcal.ui.Window
import tubcal.ui.press
import tubcal.ui.Stage as Dark

private val white = Color(0xFFF3EFE6)
private val veil = Color(0x8C000000)

@Composable
internal fun Controls(p: Play, whole: Boolean, modifier: Modifier, fill: (Boolean) -> Unit, pulled: (Float) -> Unit, letGo: (Float) -> Unit) {
    val scope = rememberCoroutineScope()
    val haptic = LocalHapticFeedback.current
    val context = LocalContext.current
    var up by remember { mutableStateOf(true) }
    var touched by remember { mutableIntStateOf(0) }
    var menu by remember { mutableStateOf("") }
    var finding by remember { mutableStateOf(false) }
    // a double tap's jump, adding up while you go on tapping
    var jumped by remember { mutableIntStateOf(0) }
    var hurried by remember { mutableStateOf(false) }
    var level by remember { mutableStateOf<Pair<Int, Float>?>(null) }
    val broken = Engine.trouble
    val stays = Engine.paused && !Engine.waiting || Engine.over || broken != null || finding || menu.isNotEmpty()

    LaunchedEffect(up, touched, stays) {
        if (up && !stays) {
            delay(3200)
            up = false
        }
    }
    LaunchedEffect(jumped) {
        if (jumped != 0) {
            delay(750)
            jumped = 0
        }
    }
    LaunchedEffect(level) {
        if (level != null) {
            delay(900)
            level = null
        }
    }

    // where only the window's brightness could be changed, the shade's slider has to work again
    val seen = LocalWindowInfo.current.isWindowFocused
    LaunchedEffect(seen) { if (!seen && menu.isEmpty()) Light.free() }
    DisposableEffect(whole) { onDispose { Light.free() } }

    val pull by rememberUpdatedState(pulled)
    val done by rememberUpdatedState(letGo)
    // Pulled down, the picture shrinks and moves under the finger. So nothing here may start again when its size
    // changes (that dropped the drag, and left the picture hanging), and how fast you pull is added up from
    // the steps: its own coordinates move with it. On the whole of it, so that a drag can begin on a button.
    Box(
        modifier.pointerInput(whole) {
            val v = VelocityTracker()
            var side = 0
            val sound = context.getSystemService(Context.AUDIO_SERVICE) as AudioManager
            val most = sound.getStreamMaxVolume(AudioManager.STREAM_MUSIC)
            var now = 0f
            var far = 0f
            detectVerticalDragGestures(
                onDragStart = {
                    v.resetTracking()
                    far = 0f
                    side = if (!whole) 0 else if (it.x < size.width * 0.3f) -1 else if (it.x > size.width * 0.7f) 1 else 0
                    now = if (side == 1) sound.getStreamVolume(AudioManager.STREAM_MUSIC) / most.toFloat() else if (side == -1) Light.now() else 0f
                },
                onDragEnd = {
                    val y = v.calculateVelocity().y
                    if (side == 0) if (whole) { if (y > 700) leaveWhole() } else if (y < -900 && far < 0 && Engine.shape >= 1f) Stage.wide = true else done(y)
                    // asked about once, where you'd miss it
                    if (side == -1 && !Set.askedLight && !Light.allowed) {
                        Set.askedLight = true
                        menu = "light"
                    }
                },
                onDragCancel = { if (side == 0 && !whole) done(0f) },
            ) { c, d ->
                c.consume()
                far += d
                v.addPosition(c.uptimeMillis, Offset(0f, far))
                if (side == 0) {
                    if (!whole) pull(d)
                } else {
                    // in the phone's own steps, so that it says what the phone says
                    val steps = if (side == 1) most else 100
                    val was = (now * steps).roundToInt()
                    now = (now - d / (size.height * 0.7f)).coerceIn(0f, 1f)
                    val to = (now * steps).roundToInt()
                    level = side to to / steps.toFloat()
                    if (to != was) if (side == 1) sound.setStreamVolume(AudioManager.STREAM_MUSIC, to, 0) else Light.set(to / 100f)
                }
            }
        },
    ) {
        Box(
            Modifier.fillMaxSize()
                .pointerInput(whole) {
                    // two fingers apart: the picture fills the screen; together: all of it shows
                    if (whole) awaitEachGesture {
                        awaitFirstDown(requireUnconsumed = false)
                        var z = 1f
                        do {
                            val e = awaitPointerEvent()
                            if (e.changes.size > 1) {
                                z *= e.calculateZoom()
                                e.changes.forEach { it.consume() }
                                if (z > 1.12f) fill(true) else if (z < 0.9f) fill(false)
                            }
                        } while (e.changes.any { it.pressed })
                    }
                }
                .pointerInput(Unit) {
                    detectTapGestures(
                        onPress = {
                            tryAwaitRelease()
                            if (hurried) {
                                hurried = false
                                Engine.hurry(false)
                            }
                        },
                        onLongPress = {
                            if (!Engine.paused && Engine.stream?.live != true) {
                                haptic.performHapticFeedback(HapticFeedbackType.LongPress)
                                hurried = true
                                up = false
                                Engine.hurry(true)
                            }
                        },
                        onDoubleTap = {
                            val dir = if (it.x < size.width * 0.38f) -1 else if (it.x > size.width * 0.62f) 1 else 0
                            if (dir == 0) Engine.toggle()
                            else {
                                Engine.jump((dir * Set.jump).toDouble())
                                jumped = if (jumped * dir > 0) jumped + dir * Set.jump else dir * Set.jump
                            }
                        },
                        onTap = {
                            // while it's jumping, one more tap is one more jump
                            if (jumped != 0 && (it.x < size.width * 0.38f) == (jumped < 0) && (it.x < size.width * 0.38f || it.x > size.width * 0.62f)) {
                                val dir = if (jumped < 0) -1 else 1
                                Engine.jump((dir * Set.jump).toDouble())
                                jumped += dir * Set.jump
                            } else {
                                up = !up
                                touched++
                            }
                        },
                    )
                }.semantics { contentDescription = "Video. Tap for the controls" },
        )

        Jumped(jumped)
        if (hurried) Note("2×", R.drawable.ic_forward_10)
        level?.let { (s, v) -> Note(if (s == 1) "Volume ${(v * 100).roundToInt()}%" else "Brightness ${(v * 100).roundToInt()}%", if (s == 1) R.drawable.ic_volume_2 else R.drawable.ic_sun) }

        val shown = (up || stays) && jumped == 0 && !hurried && Stage.counting == 0
        SideEffect { Stage.buttons = shown }
        AnimatedVisibility(shown, enter = fadeIn(tween(160)), exit = fadeOut(tween(260))) {
            Box(Modifier.fillMaxSize().background(if (finding) Color(0x40000000) else veil)) {
                val inset = if (whole) Modifier.windowInsetsPadding(WindowInsets.displayCutout) else Modifier
                if (!finding) {
                    Top(p, whole, inset.align(Alignment.TopCenter)) {
                        touched++
                        menu = it
                    }
                    if (broken != null) Broken(broken) else Middle(p, whole) { touched++ }
                }
                Foot(whole, inset.align(Alignment.BottomCenter), finding, { finding = it }) {
                    if (whole) leaveWhole() else Stage.wide = true
                }
            }
        }
        if (Engine.waiting && broken == null && !shown) Turning(34.dp, white, Modifier.align(Alignment.Center))
        val patience = Engine.now?.patience ?: ""
        if (patience.isNotEmpty() && Engine.waiting && Engine.duration <= 0 && broken == null) Text(patience, Modifier.align(Alignment.BottomCenter).padding(horizontal = 30.dp, vertical = 16.dp), white, style = Type.small, textAlign = TextAlign.Center)
        Skipping(whole, shown)
        if (Stage.counting > 0) Next(whole)
    }
    if (menu.isNotEmpty()) PlayerSheet(p, menu) {
        menu = ""
        touched++
    }
}

@Composable
private fun On(icon: Int, label: String, size: Dp = 46.dp, glyph: Dp = 21.dp, on: Boolean = true, does: () -> Unit) =
    RoundButton(icon, label, size = size, glyph = glyph, on = on, tint = if (on) white else white.copy(alpha = 0.3f), does = does)

@Composable
private fun Top(p: Play, whole: Boolean, modifier: Modifier, open: (String) -> Unit) = Row(
    modifier.fillMaxWidth().padding(horizontal = if (whole) 14.dp else 4.dp, vertical = if (whole) 10.dp else 2.dp), verticalAlignment = Alignment.CenterVertically,
) {
    On(R.drawable.ic_chevron_down, if (whole) "Leave full screen" else "Minimize") { if (whole) leaveWhole() else Stage.down() }
    if (whole) Column(Modifier.weight(1f).padding(horizontal = 10.dp)) {
        Title(p.title, Type.title.copy(fontSize = 16.sp, lineHeight = 21.sp), white, lines = 1)
        Text(p.by, color = white.copy(alpha = 0.65f), style = Type.tiny, maxLines = 1)
    } else Spacer(Modifier.weight(1f))
    if (p.voices.size > 1) Text(
        p.voices.find { it.first == p.voice }?.second ?: "", Modifier.padding(end = 4.dp).height(34.dp).border(1.dp, white.copy(alpha = 0.35f), CircleShape).press(CircleShape) { open("voice") }.padding(horizontal = 13.dp, vertical = 7.dp),
        white, style = Type.small.copy(fontWeight = FontWeight.W600),
    )
    if (Engine.words.isNotEmpty()) On(R.drawable.ic_captions, "Subtitles") { open("words") }
    On(R.drawable.ic_settings, "Playback options") { open("all") }
}

@Composable
private fun BoxScope.Middle(p: Play, whole: Boolean, touch: () -> Unit) = Row(Modifier.align(Alignment.Center), Arrangement.spacedBy(if (whole) 34.dp else 18.dp), Alignment.CenterVertically) {
    // some know their neighbours only once they've begun
    val before = remember(p, Engine.stream) { p.before() }
    val next = Engine.queue.firstOrNull() ?: remember(p, Engine.stream) { p.next() }
    if (before != null || next != null) On(R.drawable.ic_skip_back, "Previous", on = before != null) { before?.let { Engine.play(it, show = false) } }
    Box(Modifier.size(64.dp).background(Color(0x59000000), CircleShape).press(CircleShape, label = Engine.does) { Engine.toggle(); touch() }, Alignment.Center) {
        if (Engine.waiting) Turning(30.dp, white)
        else Glyph(if (Engine.over) R.drawable.ic_rotate_ccw else if (Engine.paused) R.drawable.ic_play_fill else R.drawable.ic_pause_fill, 26.dp, white, label = Engine.does)
    }
    if (before != null || next != null) On(R.drawable.ic_skip_forward, "Next", on = next != null) { Engine.goNext() }
}

@Composable
private fun BoxScope.Broken(words: String) = Column(Modifier.align(Alignment.Center).padding(horizontal = 40.dp), Arrangement.spacedBy(12.dp), Alignment.CenterHorizontally) {
    Text(words, color = white, style = Type.body, textAlign = TextAlign.Center, maxLines = 4)
    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        Button("Try again", small = true, icon = R.drawable.ic_rotate_cw, caps = false) { Engine.again() }
        Engine.now?.elsewhere?.let { (says, url) -> Button(says, small = true, icon = R.drawable.ic_external_link, kind = Kind.Soft, caps = false) { Window.web(url) } }
    }
}

@Composable
private fun BoxScope.Jumped(by: Int) {
    var last by remember { mutableIntStateOf(0) }
    if (by != 0) last = by
    AnimatedVisibility(by != 0, Modifier.align(if (last < 0) Alignment.CenterStart else Alignment.CenterEnd), enter = fadeIn(tween(90)), exit = fadeOut(tween(260))) {
        Column(Modifier.fillMaxHeight().width(130.dp).background(Color(0x33000000), if (last < 0) RoundedCornerShape(topEndPercent = 50, bottomEndPercent = 50) else RoundedCornerShape(topStartPercent = 50, bottomStartPercent = 50)), Arrangement.Center, Alignment.CenterHorizontally) {
            Glyph(if (last < 0) R.drawable.ic_rotate_ccw else R.drawable.ic_rotate_cw, 24.dp, white)
            Spacer(Modifier.height(6.dp))
            Text("${kotlin.math.abs(last)} s", color = white, style = Type.small.copy(fontWeight = FontWeight.W600))
        }
    }
}

@Composable
private fun BoxScope.Note(text: String, icon: Int) = Row(
    Modifier.align(Alignment.TopCenter).padding(top = 16.dp).background(Color(0xB3000000), CircleShape).padding(horizontal = 16.dp, vertical = 8.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically,
) {
    Glyph(icon, 16.dp, white)
    Text(text, color = white, style = Type.small.copy(fontWeight = FontWeight.W600))
}

/** "Skip the opening", while there's one to skip. */
@Composable
private fun BoxScope.Skipping(whole: Boolean, shown: Boolean) {
    val at = Engine.position
    val s = Engine.stream?.skips?.find { at >= it.from && at < it.to - 2 }
    val up = s != null && !Set.skip && Stage.counting == 0
    SideEffect { Stage.cue = up }
    DisposableEffect(Unit) { onDispose { Stage.cue = false } }
    AnimatedVisibility(up, Modifier.align(Alignment.BottomEnd).padding(end = if (whole) 34.dp else 12.dp, bottom = if (whole) 92.dp else if (shown) 60.dp else 14.dp), enter = fadeIn(), exit = fadeOut()) {
        var last by remember { mutableStateOf(s) }
        if (s != null) last = s
        Button(last?.words ?: "", icon = R.drawable.ic_skip_forward, small = true, caps = false) { last?.let { Engine.seek(it.to) } }
    }
}

/** It's over, and the next one is about to start. */
@Composable
private fun BoxScope.Next(whole: Boolean) {
    val n = Engine.next() ?: return
    Box(Modifier.fillMaxSize().background(Color(0xD9000000)), Alignment.Center) {
        Column(Modifier.widthIn(max = 420.dp).padding(horizontal = 28.dp), Arrangement.spacedBy(if (whole) 14.dp else 9.dp), Alignment.CenterHorizontally) {
            Kicker("Next in ${Stage.counting}", color = white.copy(alpha = 0.6f))
            Title(n.title, Type.title, white, lines = 2, align = TextAlign.Center)
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Button("Cancel", small = true, kind = Kind.Line, caps = false) { Stage.stay() }
                Button("Play now", small = true, caps = false, icon = R.drawable.ic_play_fill) {
                    Stage.stay()
                    Engine.goNext()
                }
            }
        }
    }
}

// ── the line ────────────────────────────────────────────────────────────────

@Composable
private fun Foot(whole: Boolean, modifier: Modifier, finding: Boolean, find: (Boolean) -> Unit, turn: () -> Unit) = Column(modifier.fillMaxWidth().padding(horizontal = if (whole) 20.dp else 0.dp).padding(bottom = if (whole) 12.dp else 0.dp)) {
    val live = Engine.stream?.live == true
    var to by remember { mutableFloatStateOf(0f) }
    val at = if (finding) to.toDouble() * Engine.duration else Engine.position
    if (!finding || whole) Row(Modifier.fillMaxWidth().padding(start = 14.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        if (live) Text("Live", color = white, style = Type.small.copy(fontWeight = FontWeight.W600))
        else if (Engine.duration > 0) {
            Text(Fmt.clockOf(at), color = white, style = Type.small.copy(fontWeight = FontWeight.W600))
            Text("  /  " + Fmt.clockOf(Engine.duration), color = white.copy(alpha = 0.6f), style = Type.small)
        }
        val m = Engine.stream?.marks?.lastOrNull { it.at <= at }
        Text(if (m != null) "  ·  ${m.title}" else "", Modifier.weight(1f), white.copy(alpha = 0.75f), style = Type.small, maxLines = 1, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis)
        On(if (whole) R.drawable.ic_minimize else R.drawable.ic_maximize, if (whole) "Leave full screen" else "Full screen", glyph = 19.dp, does = turn)
    }
    if (!live) Timeline(finding, { on, v ->
        to = v
        find(on)
    }) else Spacer(Modifier.height(14.dp))
}

/** Where it is, with its chapters. Under a finger it shows the picture there; letting go goes there. */
@Composable
fun Timeline(finding: Boolean, find: (Boolean, Float) -> Unit, modifier: Modifier = Modifier, back: Color = white.copy(alpha = 0.28f), fore: Color = Dark.shu, bed: Color = white.copy(alpha = 0.3f)) = BoxWithConstraints(modifier.fillMaxWidth()) {
    val w = constraints.maxWidth.toFloat()
    val long = Engine.duration
    var x by remember { mutableFloatStateOf(0f) }
    val thick by animateDpAsState(if (finding) 6.dp else 3.dp, tween(120), label = "line")
    val haptic = LocalHapticFeedback.current
    val marks = Engine.stream?.marks.orEmpty()
    val frames = Engine.stream?.frames
    val density = LocalDensity.current
    if (finding && long > 0) {
        val t = x * long
        val m = marks.lastOrNull { it.at <= t }
        LaunchedEffect(m) { haptic.performHapticFeedback(HapticFeedbackType.SegmentFrequentTick) }
        Column(
            Modifier.align(Alignment.BottomStart).padding(bottom = 30.dp).offset {
                val half = 85.dp.toPx()
                IntOffset((x * w - half).coerceIn(8.dp.toPx(), (w - 2 * half - 8.dp.toPx()).coerceAtLeast(8.dp.toPx())).roundToInt(), 0)
            }.width(170.dp), Arrangement.spacedBy(5.dp), Alignment.CenterHorizontally,
        ) {
            if (frames != null) Frame(frames, t)
            Text((if (m != null) m.title + "  ·  " else "") + Fmt.clockOf(t), Modifier.background(Color(0xB3000000), CircleShape).padding(horizontal = 11.dp, vertical = 4.dp), white, style = Type.small.copy(fontWeight = FontWeight.W600), maxLines = 1, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis)
        }
    }
    Canvas(
        Modifier.align(Alignment.BottomStart).fillMaxWidth().height(24.dp)
            .semantics {
                contentDescription = "Position"
                progressBarRangeInfo = ProgressBarRangeInfo((if (long > 0) Engine.position / long else 0.0).toFloat(), 0f..1f)
                setProgress { Engine.seek(it * long); true }
            }
            .pointerInput(w, long) { detectTapGestures { if (long > 0) Engine.seek((it.x / w).coerceIn(0f, 1f) * long) } }
            .pointerInput(w, long) {
                detectHorizontalDragGestures(
                    onDragStart = {
                        x = (it.x / w).coerceIn(0f, 1f)
                        find(true, x)
                    },
                    onDragEnd = {
                        Engine.seek(x * long)
                        find(false, x)
                    },
                    onDragCancel = { find(false, x) },
                ) { c, _ ->
                    c.consume()
                    x = (c.position.x / w).coerceIn(0f, 1f)
                    find(true, x)
                }
            },
    ) {
        val h = with(density) { thick.toPx() }
        val y = size.height - h - (if (finding) 1.dp.toPx() else 0f)
        val now = if (finding) x else if (long > 0) (Engine.position / long).toFloat().coerceIn(0f, 1f) else 0f
        drawRect(back, Offset(0f, y), Size(w, h))
        if (long > 0) {
            drawRect(bed, Offset(0f, y), Size(w * (Engine.loaded / long).toFloat().coerceIn(0f, 1f), h))
            drawRect(fore, Offset(0f, y), Size(w * now, h))
            marks.forEach { if (it.at > 1) drawRect(Color(0xE6000000), Offset((w * it.at / long).toFloat() - 1.dp.toPx(), y), Size(2.dp.toPx(), h)) }
            Engine.stream?.skips?.forEach { drawRect(white.copy(alpha = 0.5f), Offset((w * it.from / long).toFloat(), y - 3.dp.toPx()), Size((w * (it.to - it.from) / long).toFloat(), 1.5.dp.toPx())) }
            val r = if (finding) 9.dp.toPx() else 6.dp.toPx()
            drawCircle(fore, r, Offset((w * now).coerceIn(r, w - r), y + h / 2))
        }
    }
}

/** One small picture, cut from the sheet it's on. */
@Composable
private fun Frame(f: Frames, t: Double) {
    val n = (t / f.each).toInt().coerceIn(0, f.count - 1)
    val per = f.across * f.down
    val sheet = f.sheets.getOrNull(n / per) ?: return
    val painter = rememberAsyncImagePainter(sheet)
    val i = n % per
    val shape = RoundedCornerShape(Round.s)
    Canvas(Modifier.width(170.dp).height((170f * f.height / f.width).dp).clip(shape).background(Color.Black).border(1.dp, white.copy(alpha = 0.35f), shape)) {
        clipRect {
            translate(-(i % f.across) * size.width, -(i / f.across) * size.height) { with(painter) { draw(Size(size.width * f.across, size.height * f.down)) } }
        }
    }
}

// ── subtitles ───────────────────────────────────────────────────────────────

@Composable
internal fun Cues(whole: Boolean, modifier: Modifier) = BoxWithConstraints(modifier) {
    val cues = Engine.cues
    if (cues.isEmpty()) return@BoxWithConstraints
    val (over, under) = cues.filter { !it.text.isNullOrBlank() }.partition { it.lineType == androidx.media3.common.text.Cue.LINE_TYPE_FRACTION && it.line in 0f..0.45f || it.lineType == androidx.media3.common.text.Cue.LINE_TYPE_NUMBER && it.line in 0f..5f }
    val size = (if (whole) maxHeight.value * 0.056f else maxHeight.value * 0.074f).coerceIn(12f, 30f) * Set.wordsSize
    val shadow = Set.wordsBack != "none"
    @Composable
    fun lines(list: List<androidx.media3.common.text.Cue>, at: Alignment, pad: PaddingValues) = Column(Modifier.align(at).padding(pad).widthIn(max = maxWidth * 0.86f), Arrangement.spacedBy(2.dp), Alignment.CenterHorizontally) {
        list.forEach {
            Text(
                words(it.text!!), if (Set.wordsBack == "box") Modifier.background(Color(0xBF000000), RoundedCornerShape(4.dp)).padding(horizontal = 9.dp, vertical = 2.dp) else Modifier, Color(0xFFFBF8F1),
                style = Type.body.copy(fontSize = size.sp, lineHeight = (size * 1.28f).sp, fontWeight = FontWeight.W600, textAlign = TextAlign.Center, shadow = if (shadow) Shadow(Color(0xF2000000), Offset(0f, 1.5f), 7f) else null),
            )
        }
    }
    // out of the way of the buttons while they show
    val lift by animateDpAsState(if (Stage.cue && !whole) (if (Stage.buttons) 106.dp else 62.dp) else if (!Stage.buttons) 0.dp else if (whole) 52.dp else 46.dp, tween(180), label = "captions")
    if (over.isNotEmpty()) lines(over, Alignment.TopCenter, PaddingValues(top = (if (whole) 24.dp else 10.dp) + lift))
    if (under.isNotEmpty()) lines(under, Alignment.BottomCenter, PaddingValues(bottom = (if (whole) 34.dp else 14.dp) + lift))
}

private fun words(t: CharSequence): AnnotatedString {
    val text = t.toString().trimEnd()
    if (t !is Spanned) return AnnotatedString(text)
    return AnnotatedString(text, t.getSpans(0, t.length, StyleSpan::class.java).mapNotNull { s ->
        val a = t.getSpanStart(s).coerceAtMost(text.length)
        val b = t.getSpanEnd(s).coerceAtMost(text.length)
        if (a >= b) null else AnnotatedString.Range(SpanStyle(fontStyle = if (s.style and 2 != 0) FontStyle.Italic else null, fontWeight = if (s.style and 1 != 0) FontWeight.W700 else null), a, b)
    })
}
