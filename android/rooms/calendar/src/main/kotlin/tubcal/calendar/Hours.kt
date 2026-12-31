// Days beside each other, by the hour. The hours stand still at the left while the days
// are turned; the days' names and what lasts all day go along with them over it.
//
// Something is moved in three steps, so that nothing changes by accident: held, it's
// lifted; then it's drawn to another time, or its ends are; and "Save" puts it there.
package tubcal.calendar

import androidx.compose.animation.core.animateDpAsState
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.PagerDefaults
import androidx.compose.foundation.pager.PagerState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.AwaitPointerEventScope
import androidx.compose.ui.input.pointer.PointerEvent
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerId
import androidx.compose.ui.input.pointer.PointerInputScope
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChanged
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.time.Duration
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.LocalTime
import java.time.format.DateTimeFormatter
import java.time.temporal.ChronoUnit
import java.util.Locale
import kotlin.math.abs
import kotlin.math.floor
import kotlin.math.roundToInt
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject
import tubcal.R
import tubcal.core.Core
import tubcal.core.s
import tubcal.ui.*

// ── something that's lifted ─────────────────────────────────────────────────

internal class Lifted(val slip: Slip, val was: Pair<LocalDateTime, LocalDateTime>) {
    var from by mutableStateOf(was.first)
    var to by mutableStateOf(was.second)

    /** It went on its way: only shown until the page has it. */
    var gone by mutableStateOf(false)
    val changed get() = from != was.first || to != was.second
    val words: String get() {
        val day = from.format(DateTimeFormatter.ofPattern("EEE d MMM", Locale.UK))
        return "$day, ${hour(from.toLocalTime())} – ${hour(to.toLocalTime())}"
    }
}

/** An hour as you have them written: 15:00, or 3 pm. */
internal fun hour(t: LocalTime): String = if (!Where.twelve) "%d:%02d".format(Locale.ROOT, t.hour, t.minute) else {
    val h = (t.hour + 11) % 12 + 1
    (if (t.minute == 0) "$h" else "%d:%02d".format(Locale.ROOT, h, t.minute)) + if (t.hour < 12) " am" else " pm"
}

internal object Moving {
    var now by mutableStateOf<Lifted?>(null)

    /** An empty place that was pressed: pressed again, something new begins there. */
    var hole by mutableStateOf<LocalDateTime?>(null)

    fun stop() {
        now = null
        hole = null
    }

    fun save() {
        val l = now ?: return
        if (!l.changed) return stop()
        l.gone = true
        Hands.send {
            Lib.ask("shift", "key" to l.slip.id, "from" to l.from.withNano(0), "to" to l.to.withNano(0), "whole" to false)
        }
        // the page comes with it in its new place, or a question is asked first
        Core.scope.launch {
            delay(500)
            if (now === l) now = null
        }
    }
}

@Composable
internal fun MoveBar() {
    val l = Moving.now
    // while the bar goes away its words stay
    var words by remember { mutableStateOf("") }
    if (l != null) words = if (l.changed) l.words else "Drag it, or one of its ends"
    val shape = RoundedCornerShape(Round.l)
    Row(
        Modifier.fillMaxWidth().shadow(12.dp, shape).background(ink.raised, shape).border(1.dp, ink.ruleStrong, shape).padding(start = 6.dp, end = 10.dp, top = 7.dp, bottom = 7.dp),
        Arrangement.spacedBy(4.dp), Alignment.CenterVertically,
    ) {
        RoundButton(R.drawable.ic_x, "Cancel") { Moving.stop() }
        Text(words, Modifier.weight(1f), style = Type.small.copy(fontWeight = FontWeight.W500), maxLines = 2)
        RoundButton(R.drawable.ic_ellipsis, "More") { l?.let { Moving.stop(); Desk.menu(it.slip.id) } }
        Button("Save", small = true, on = l?.changed == true) { Moving.save() }
    }
}

// ── the page ────────────────────────────────────────────────────────────────

private const val QUARTER = 15

/** Which part of what's lifted is held: all of it, its beginning or its end. */
private enum class Grip { All, From, To }

private class Table(val pager: PagerState, val scroll: ScrollState, val view: String) {
    val leaves = mutableStateMapOf<Int, Leaf>()
    var size by mutableStateOf(IntSize.Zero)
    var gutter = 0f
    /** Pixels an hour takes. */
    var tall = 1f

    /** Where the finger is, while it holds something. */
    var finger by mutableStateOf<Offset?>(null)
    private var grip = Grip.All
    private var start = Offset.Zero
    private var startDay = 0L
    private var from = LocalDateTime.MIN
    private var to = LocalDateTime.MIN

    val days get() = leaves[pager.currentPage]?.days?.mapNotNull { date(it.key) }.orEmpty()
    private val wide get() = (size.width - gutter) / days.size.coerceAtLeast(1)

    fun day(x: Float): LocalDate? = days.let { d -> d.getOrNull(floor((x - gutter) / wide).toInt().coerceIn(0, (d.size - 1).coerceAtLeast(0))) }
    fun minutes(y: Float) = y / tall * 60

    /** Where something lies on the page you see. */
    fun place(l: Lifted): Rect? {
        val i = days.indexOf(l.from.toLocalDate())
        if (i < 0) return null
        val top = l.from.toLocalTime().toSecondOfDay() / 3600f
        val long = (Duration.between(l.from, l.to).toMinutes() / 60f).coerceIn(0.25f, 24f - top)
        return Rect(Offset(gutter + i * wide, top * tall), Size(wide, long * tall))
    }

    fun hit(p: Offset): Slip? {
        if (p.x < gutter) return null
        val x = (p.x - gutter) / wide
        val y = p.y / tall
        return leaves[pager.currentPage]?.slips?.lastOrNull { x >= it.x && x < it.x + it.w && y >= it.y && y < it.y + it.h }
    }

    fun gripAt(p: Offset, near: Float): Grip? {
        val r = Moving.now?.takeIf { !it.gone }?.let(::place) ?: return null
        val x = p.x > r.left - near / 2 && p.x < r.right + near / 2
        return when {
            !x -> null
            abs(p.y - r.bottom) < near && p.y > r.center.y -> Grip.To
            abs(p.y - r.top) < near && p.y < r.center.y -> Grip.From
            r.contains(p) -> Grip.All
            else -> null
        }
    }

    fun take(p: Offset, g: Grip) {
        val l = Moving.now ?: return
        grip = g
        start = p
        startDay = day(p.x)?.toEpochDay() ?: return
        from = l.from
        to = l.to
        finger = p
    }

    /** The finger is there now, or the page has moved under it. */
    fun follow() {
        val l = Moving.now ?: return
        val p = finger ?: return
        val days = (day(p.x) ?: return).toEpochDay() - startDay
        val by = minutes(p.y - start.y).roundToInt()
        fun snap(t: LocalDateTime): LocalDateTime = t.toLocalDate().atStartOfDay().plusMinutes((((t.hour * 60 + t.minute + by) / QUARTER.toFloat()).roundToInt() * QUARTER).coerceIn(0, 24 * 60 - QUARTER).toLong())
        when (grip) {
            Grip.All -> {
                val long = Duration.between(from, to)
                // one that wasn't moved up or down keeps its odd minute
                l.from = (if (abs(by) < QUARTER / 2) from else snap(from)).plusDays(days)
                l.to = l.from + long
            }
            Grip.From -> l.from = minOf(snap(from).plusDays(days), l.to.minusMinutes(QUARTER.toLong()))
            Grip.To -> {
                val end = to.toLocalDate().atStartOfDay().plusMinutes((((to.hour * 60 + to.minute + by) / QUARTER.toFloat()).roundToInt() * QUARTER).coerceIn(0, 24 * 60).toLong()).plusDays(days)
                l.to = maxOf(end, l.from.plusMinutes(QUARTER.toLong()))
            }
        }
    }

    fun leave() {
        finger = null
    }
}

@Composable
internal fun Hours(view: String, pager: PagerState) {
    val density = LocalDensity.current
    // hours are as tall as you pull them, and never too low for their letters
    val big = density.fontScale.coerceIn(1f, 1.5f)
    val gutter = (40 * big).dp
    val clocks = if (view == "week") emptyList() else leaf(view, Where.day(pager.currentPage, view), least = least(view))?.clocks.orEmpty()
    val left = gutter + (38 * big).dp * clocks.size
    // the same hours whichever way you look at them, and on coming back
    val scroll = remember { ScrollState(with(density) { (Where.top * Where.hour).dp.roundToPx() }) }
    LaunchedEffect(scroll) { snapshotFlow { scroll.value }.collect { Where.top = with(density) { it.toDp().value } / Where.hour } }
    val table = remember(pager) { Table(pager, scroll, view) }
    var tall by remember { mutableFloatStateOf(Where.hour) }
    var seen by remember { mutableIntStateOf(0) }
    SideEffect {
        table.gutter = with(density) { left.toPx() }
        table.tall = with(density) { tall.dp.toPx() }
    }
    val haptic = LocalHapticFeedback.current
    val scope = rememberCoroutineScope()

    fun lift(p: Offset) {
        val s = table.hit(p) ?: return
        haptic.performHapticFeedback(HapticFeedbackType.LongPress)
        table.finger = p
        scope.launch {
            val t = Lib.ask("times", "key" to s.id) as? JsonObject
            // a task, or what's only to be read: what else can be done with it
            if (t == null) return@launch Desk.menu(s.id)
            Moving.hole = null
            Moving.now = Lifted(s, LocalDateTime.parse(t.s("from")) to LocalDateTime.parse(t.s("to")))
            // the finger may have gone on meanwhile, or let go
            table.finger?.let { f ->
                table.take(p, Grip.All)
                table.finger = f
                table.follow()
            }
        }
    }

    // at an edge the days are turned, and the hours go on
    LaunchedEffect(table.finger != null) {
        var waited = 0
        while (table.finger != null) {
            delay(16)
            val p = table.finger ?: break
            if (Moving.now == null) continue
            val edge = with(density) { 44.dp.toPx() }
            val y = p.y - scroll.value
            val by = if (y < edge) (y - edge) / 6 else if (y > seen - edge) (y - seen + edge) / 6 else 0f
            if (by != 0f) {
                val went = scroll.scrollBy(by.coerceIn(-22f, 22f))
                table.finger = table.finger?.plus(Offset(0f, went))
                table.follow()
            }
            val side = with(density) { 14.dp.toPx() }
            val turn = if (p.x < table.gutter + side) -1 else if (p.x > table.size.width - side) 1 else 0
            waited = if (turn == 0) 0 else waited + 16
            if (waited > 520) {
                waited = -260
                pager.animateScrollToPage(pager.currentPage + turn)
                table.follow()
            }
        }
    }

    Column(Modifier.fillMaxSize()) {
        DayNames(view, pager, left, clocks.map { it.town }, table, big)
        Box(Modifier.weight(1f).fillMaxWidth().onSizeChanged { seen = it.height }.verticalScroll(scroll)) {
            Box(
                Modifier.fillMaxWidth().height((tall * 24).dp + 84.dp).onSizeChanged { table.size = it }.pointerInput(table) {
                    hands(
                        grip = { p -> table.gripAt(p, 26.dp.toPx()) },
                        take = table::take, lift = ::lift, hit = { table.hit(it) != null },
                        drag = { p -> table.finger = p; table.follow() }, leave = table::leave,
                        pinch = { by, mid ->
                            val new = (tall * by).coerceIn(30f, 150f)
                            val real = new / tall
                            tall = new
                            Where.hour = new
                            // the hour between your fingers stays there
                            scroll.dispatchRawDelta(mid * (real - 1))
                        },
                    )
                },
            ) {
                Gutter(gutter, tall, table, clocks)
                HorizontalPager(pager, Modifier.fillMaxSize().padding(start = left), beyondViewportPageCount = 1, key = { it }, flingBehavior = PagerDefaults.flingBehavior(pager)) { i -> Leafed(pager, i) { HoursPage(view, i, table, tall) } }
            }
        }
    }
}

/** The finger has something until it's lifted. */
private suspend fun AwaitPointerEventScope.hold(id: PointerId, drag: (Offset) -> Unit, leave: () -> Unit) {
    try {
        while (true) {
            val e = awaitPointerEvent(PointerEventPass.Initial)
            val c = e.changes.find { it.id == id } ?: break
            if (!c.pressed) {
                c.consume()
                break
            }
            if (c.positionChanged()) drag(c.position)
            e.changes.forEach { it.consume() }
        }
    } finally {
        leave()
    }
}

/** What fingers do on the page before the pager and the scrolling have a say: they hold what's lifted, lift, and pull the hours apart. */
private suspend fun PointerInputScope.hands(
    grip: (Offset) -> Grip?, take: (Offset, Grip) -> Unit, lift: (Offset) -> Unit, hit: (Offset) -> Boolean, drag: (Offset) -> Unit, leave: () -> Unit, pinch: (Float, Float) -> Unit,
) = awaitEachGesture {
    val first = PointerEventPass.Initial
    val down = awaitFirstDown(false, first)

    val g = grip(down.position)
    if (g != null) {
        down.consume()
        take(down.position, g)
        hold(down.id, drag, leave)
        return@awaitEachGesture
    }
    var waits = Moving.now == null && hit(down.position)
    var pulled = false
    var apart = 0f
    val until = down.uptimeMillis + viewConfiguration.longPressTimeoutMillis
    var last = down.uptimeMillis
    while (true) {
        val e: PointerEvent? = if (waits) withTimeoutOrNull((until - last).coerceAtLeast(1)) { awaitPointerEvent(first) } else awaitPointerEvent(first)
        if (e == null) {
            lift(down.position)
            hold(down.id, drag, leave)
            return@awaitEachGesture
        }
        val on = e.changes.filter { it.pressed }
        last = e.changes.maxOf { it.uptimeMillis }
        if (on.isEmpty()) {
            if (pulled) e.changes.forEach { it.consume() }
            return@awaitEachGesture
        }
        if (on.size >= 2) {
            waits = false
            val d = abs(on[0].position.y - on[1].position.y)
            if (apart > 0 && d > 0 && (pulled || abs(d - apart) > 6)) {
                pinch(d / apart, (on[0].position.y + on[1].position.y) / 2)
                pulled = true
                // it's measured on the page, which has just grown
                apart = 0f
            } else if (apart == 0f) apart = d
            if (pulled) e.changes.forEach { it.consume() }
        } else {
            if (pulled) e.changes.forEach { it.consume() }
            apart = 0f
            if ((on[0].position - down.position).getDistance() > viewConfiguration.touchSlop) waits = false
        }
    }
}

// ── the hours at the left ───────────────────────────────────────────────────

@Composable
private fun Gutter(wide: Dp, tall: Float, table: Table, clocks: List<Clock>) {
    val today = Core.today
    val here = table.days.contains(today)
    val now = Core.minute.let { LocalTime.now() }
    Row {
        Box(Modifier.width(wide).fillMaxHeight()) {
            for (h in 1..23) {
                // the hour it is takes the place of the one beside it
                if (here && abs(now.toSecondOfDay() / 3600f - h) < 0.28f) continue
                Text(if (Where.twelve) hour(LocalTime.of(h, 0)) else "$h", Modifier.fillMaxWidth().offset(y = (tall * h).dp - 8.dp).padding(end = 7.dp), ink.ink3, style = Type.tiny, textAlign = TextAlign.End, maxLines = 1, softWrap = false)
            }
            if (here) Text(
                "%d:%02d".format(Locale.ROOT, if (Where.twelve) (now.hour + 11) % 12 + 1 else now.hour, now.minute), Modifier.fillMaxWidth().offset(y = (tall * now.toSecondOfDay() / 3600f).dp - 8.dp).padding(end = 7.dp),
                ink.shu, style = Type.tiny.copy(fontWeight = FontWeight.W700), textAlign = TextAlign.End, maxLines = 1, softWrap = false,
            )
        }
        clocks.forEach { c ->
            Box(Modifier.width(wide - 2.dp).fillMaxHeight()) {
                c.hours.forEachIndexed { h, t -> if (h > 0) Text(t, Modifier.fillMaxWidth().offset(y = (tall * h).dp - 8.dp).padding(end = 7.dp), ink.ink4, style = Type.tiny, textAlign = TextAlign.End, maxLines = 1, softWrap = false) }
            }
        }
    }
}

// ── the days' names, and what lasts all day ─────────────────────────────────

/** The most lines for whole days. */
@Composable
private fun most() = if (low()) 2 else 3

@Composable
private fun DayNames(view: String, pager: PagerState, left: Dp, towns: List<String>, table: Table, big: Float) {
    val line = (22 * big).dp
    val tops = ((if (low()) 34 else 54) * big).dp
    val most = most()
    val here = table.leaves[pager.currentPage]
    val lines = (here?.bar_lines ?: 0).coerceAtMost(most)
    val h by animateDpAsState(tops + line * lines + if (lines > 0) 6.dp else 0.dp, Calm.easy(), label = "all day")
    val rule = ink.rule
    Row(Modifier.fillMaxWidth().height(h).clipToBounds()) {
        Row(Modifier.width(left).fillMaxHeight(), verticalAlignment = Alignment.Bottom) {
            towns.forEachIndexed { i, t ->
                if (i == 0) Spacer(Modifier.weight(1f))
                Text(t, Modifier.weight(1f).padding(end = 5.dp, bottom = 5.dp), ink.ink4, style = Type.tiny.copy(fontSize = 10.sp), textAlign = TextAlign.End, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
        BoxWithConstraints(Modifier.weight(1f).fillMaxHeight().clipToBounds()) {
            val wide = constraints.maxWidth
            val on by remember(pager) { derivedStateOf { pager.currentPage } }
            for (p in on - 1..on + 1) key(p) {
                val l = leaf(view, asked(view, Where.day(p, view)), least = least(view))
                Column(Modifier.fillMaxSize().graphicsLayer { translationX = (p - pager.currentPage - pager.currentPageOffsetFraction) * wide }) {
                    if (l != null) {
                        Row(Modifier.fillMaxWidth().height(tops)) { l.days.forEach { DayName(it, l.days.size, Modifier.weight(1f)) } }
                        Bars(l, line, most)
                    }
                }
            }
        }
    }
    Rule(color = rule)
}

@Composable
private fun DayName(d: DayTop, of: Int, modifier: Modifier) {
    val m = modifier.fillMaxHeight().press(RoundedCornerShape(Round.m), on = of > 1) { date(d.key)?.let { Where.go("day", it) } }
        .semantics(true) { contentDescription = date(d.key)?.format(DateTimeFormatter.ofPattern("EEEE d MMMM", Locale.UK)) ?: "" }.padding(start = if (of == 1) 8.dp else 0.dp, top = 3.dp)
    val short = of > 5 && !low()
    val label = if (of == 1) date(d.key)?.format(DateTimeFormatter.ofPattern("EEEE", Locale.UK))?.uppercase() ?: d.label else if (short) d.label.take(1) else d.label
    val both = @Composable {
        Text(label, color = if (d.today) ink.shu else ink.ink3, style = Type.kicker.copy(fontSize = 10.sp, letterSpacing = if (short) 0.sp else 1.sp), maxLines = 1, softWrap = false)
        Number(d.number, d.today, if (d.past) ink.ink3 else if (d.rest && !d.today) ink.ink2 else ink.ink)
    }
    if (low()) Row(m, Arrangement.spacedBy(6.dp, if (of == 1) Alignment.Start else Alignment.CenterHorizontally), Alignment.CenterVertically) { both() }
    else Column(m, horizontalAlignment = if (of == 1) Alignment.Start else Alignment.CenterHorizontally) { both() }
}

@Composable
private fun Bars(l: Leaf, line: Dp, most: Int) {
    // more than fit: the last line only says how many
    val over = l.bar_lines > most
    val shown = if (over) l.bars.filter { it.y < most - 1 } else l.bars
    Box(Modifier.fillMaxWidth()) {
        Placed(shown, l.days.size, { line.roundToPx() }, 2.dp) { s ->
            val c = tint(s.tint)
            val shape = RoundedCornerShape(topStart = if (s.begun) 0.dp else 5.dp, bottomStart = if (s.begun) 0.dp else 5.dp, topEnd = if (s.goes_on) 0.dp else 5.dp, bottomEnd = if (s.goes_on) 0.dp else 5.dp)
            Row(Modifier.fillMaxSize().padding(bottom = 2.dp).graphicsLayer { alpha = if (s.past) 0.62f else 1f }.background(c.fill, shape).press(shape, long = { Desk.menu(s.id) }) { Desk.open(s.id) }.padding(horizontal = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(s.title, color = c.ink, style = Type.tiny.copy(fontSize = 11.5.sp, fontWeight = FontWeight.W500), maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
        if (over) Row(Modifier.fillMaxWidth().offset(y = line * (most - 1)).height(line)) {
            l.days.forEachIndexed { i, d ->
                val n = l.bars.count { it.y >= most - 1 && i >= it.x && i < it.x + it.w }
                Box(Modifier.weight(1f).fillMaxHeight().then(if (n > 0) Modifier.press(RoundedCornerShape(Round.s)) { date(d.key)?.let { Showing.day = it } } else Modifier), Alignment.CenterStart) {
                    if (n > 0) Text("+$n", Modifier.padding(start = 6.dp), ink.ink3, style = Type.tiny)
                }
            }
        }
    }
}

/** Slips where they belong: `x` and `w` are days, `y` and `h` times `unit`. */
@Composable
internal fun Placed(slips: List<Slip>, days: Int, unit: androidx.compose.ui.unit.Density.() -> Int, gap: Dp, modifier: Modifier = Modifier, slip: @Composable (Slip) -> Unit) = Layout({ slips.forEach { s -> key(s.id, s.x) { slip(s) } } }, modifier.fillMaxWidth()) { ms, c ->
    val one = unit()
    val wide = c.maxWidth.toFloat() / days.coerceAtLeast(1)
    val between = gap.roundToPx()
    val all = ms.mapIndexed { i, m ->
        val s = slips[i]
        m.measure(Constraints.fixed(((s.x + s.w) * wide - s.x * wide).roundToInt().minus(between).coerceAtLeast(1), (s.h * one).roundToInt().coerceAtLeast(1)))
    }
    val tall = if (c.hasFixedHeight) c.maxHeight else slips.maxOfOrNull { ((it.y + it.h) * one).roundToInt() } ?: 0
    layout(c.maxWidth, tall) { all.forEachIndexed { i, p -> p.place((slips[i].x * wide).roundToInt(), (slips[i].y * one).roundToInt()) } }
}

// ── the days ────────────────────────────────────────────────────────────────

@Composable
private fun HoursPage(view: String, page: Int, table: Table, tall: Float) {
    val l = leaf(view, asked(view, Where.day(page, view)), least = least(view)) ?: return
    DisposableEffect(page) { onDispose { table.leaves.remove(page) } }
    SideEffect { table.leaves[page] = l }
    val days = l.days.mapNotNull { date(it.key) }
    val today = Core.today
    val c = ink
    BoxWithConstraints(Modifier.fillMaxSize().pointerInput(days) {
        detectTapGestures { p ->
            if (Moving.now != null) return@detectTapGestures if (Moving.now?.changed == false) Moving.stop() else Unit
            val d = days.getOrNull((p.x / size.width * days.size).toInt()) ?: return@detectTapGestures
            val half = (p.y / tall.dp.toPx() * 2).toInt()
            Moving.hole = if (half > 47 || Moving.hole != null) null else d.atStartOfDay().plusMinutes(half * 30L)
        }
    }) {
        val wide = maxWidth / days.size.coerceAtLeast(1)
        Canvas(Modifier.fillMaxSize()) {
            val hour = tall.dp.toPx()
            val day = size.width / days.size
            // outside your day it's a little darker
            val night = c.sunken.copy(alpha = if (c.dark) 0.5f else 0.42f)
            drawRect(night, Offset.Zero, Size(size.width, l.begin * hour))
            drawRect(night, Offset(0f, l.till * hour), Size(size.width, (24 - l.till) * hour))
            for (h in 1..24) drawRect(c.rule.copy(alpha = 0.8f), Offset(0f, h * hour), Size(size.width, 1f))
            for (i in 0..days.size) drawRect(c.rule, Offset(i * day, 0f), Size(1f, 24 * hour))
        }
        Placed(l.slips, days.size, { tall.dp.roundToPx() }, 2.dp, Modifier.fillMaxSize()) { s -> HourSlip(s, wide * s.w, (tall * s.h).dp, Moving.now?.slip?.id == s.id) }
        val i = days.indexOf(today)
        if (i >= 0) {
            val at = Core.minute.let { LocalTime.now().toSecondOfDay() / 3600f }
            Canvas(Modifier.fillMaxSize()) {
                val y = at * tall.dp.toPx()
                val day = size.width / days.size
                drawRect(c.shu, Offset(i * day, y - 0.75.dp.toPx()), Size(day, 1.5.dp.toPx()))
                drawCircle(c.shu, 3.5.dp.toPx(), Offset(i * day, y))
            }
        }
        Moving.hole?.let { h ->
            val n = days.indexOf(h.toLocalDate())
            val top = h.toLocalTime().toSecondOfDay() / 3600f
            val shape = RoundedCornerShape(6.dp)
            if (n >= 0) Row(
                Modifier.offset(wide * n, (tall * top).dp).size(wide - 2.dp, (tall * (Where.long / 60f).coerceAtMost(24 - top)).dp.coerceAtLeast(26.dp)).clip(shape).background(c.panel2.copy(alpha = 0.94f)).border(1.dp, c.ruleStrong, shape)
                    .press(shape) { new(h) }.semantics(true) { contentDescription = "New event at ${hour(h.toLocalTime())}" },
                Arrangement.Center, Alignment.CenterVertically,
            ) {
                Glyph(R.drawable.ic_plus, 16.dp, c.ink2)
                if (wide > 84.dp) Text(hour(h.toLocalTime()), Modifier.padding(start = 5.dp), c.ink2, style = Type.small, maxLines = 1, softWrap = false)
            }
        }
        Moving.now?.let { Ghost(it, days, wide, tall) }
    }
}

private fun new(h: LocalDateTime) {
    Moving.hole = null
    Hands.send { Lib.ask("draw", "from" to h, "to" to h.plusMinutes(Where.long.toLong()), "whole" to false) }
}

@Composable
private fun HourSlip(s: Slip, wide: Dp, tall: Dp, held: Boolean) {
    val c = tint(s.tint)
    val shape = RoundedCornerShape(topStart = if (s.begun) 0.dp else 5.dp, topEnd = if (s.begun) 0.dp else 5.dp, bottomStart = if (s.goes_on) 0.dp else 5.dp, bottomEnd = if (s.goes_on) 0.dp else 5.dp)
    val off = s.look == 3
    val narrow = wide * s.clear.coerceIn(0.2f, 1f) < 64.dp
    Box(
        Modifier.fillMaxSize().padding(bottom = 1.dp).graphicsLayer { alpha = if (held) 0.35f else if (s.past) 0.66f else 1f }.clip(shape)
            .background(if (off) ink.bg.copy(alpha = 0.7f) else if (s.look > 0) c.fill.copy(alpha = 0.62f) else c.fill)
            .then(if (s.look == 1 || off) Modifier.border(1.dp, if (off) ink.ruleStrong else c.mark.copy(alpha = 0.6f), shape) else Modifier)
            .press(shape) { if (Moving.now == null) Desk.open(s.id) },
    ) {
        if (!off) Box(Modifier.width(3.dp).fillMaxHeight().background(c.mark))
        val fg = if (off) ink.ink3 else c.ink
        var style = Type.tiny.copy(fontSize = if (narrow) 10.5.sp else 12.sp, lineHeight = if (narrow) 13.sp else 15.sp)
        var title = s.title
        var cut = false
        if (narrow) {
            // a word that's nearly too long is a little smaller, and one that's longer is cut off rather than broken
            val measure = rememberTextMeasurer(4)
            val room = with(LocalDensity.current) { (wide * s.clear.coerceIn(0.2f, 1f) - 10.dp).toPx() }
            val share = remember(s.title, room, style) { room / measure.measure(s.title.split(' ').maxBy { it.length }, style.copy(fontWeight = FontWeight.W600), softWrap = false).size.width.coerceAtLeast(1) }
            if (share in 0.8f..1f) style = style.copy(fontSize = style.fontSize * (share * 0.98f))
            if (share < 0.8f) {
                title = s.title.replace(' ', '\n')
                cut = true
            }
        }
        val low = tall < 40.dp
        val line = with(LocalDensity.current) { style.lineHeight.toDp() }
        val words = buildAnnotatedString {
            withStyle(SpanStyle(fontWeight = FontWeight.W600, textDecoration = if (off || s.done) androidx.compose.ui.text.style.TextDecoration.LineThrough else null)) { append(if (s.task) "○ $title" else title) }
            if (low) append("  ${s.hours}") else {
                // in a narrow one only when it begins, if there's room for that
                if (!narrow || wide * s.clear > 40.dp && tall > line * 4) append("\n" + if (narrow) s.hours.substringBefore(" –") else s.hours)
                if (s.place.isNotEmpty() && !narrow && tall > line * 4) append("\n${s.place}")
            }
        }
        // its name stays clear of what lies over it
        Text(
            words, Modifier.fillMaxWidth(s.clear.coerceIn(0.2f, 1f)).align(if (low) Alignment.CenterStart else Alignment.TopStart).padding(start = if (narrow) 6.dp else 9.dp, end = if (narrow) 1.dp else 3.dp, top = if (low) 0.dp else 4.dp), fg, style = style,
            maxLines = if (low) 1 else ((tall - 5.dp) / line).toInt().coerceAtLeast(1), overflow = if (narrow) TextOverflow.Clip else TextOverflow.Ellipsis, softWrap = !cut,
        )
        if (!narrow && !low && (s.trouble || s.call)) Glyph(if (s.trouble) R.drawable.ic_triangle_alert else R.drawable.ic_video, 13.dp, if (s.trouble) ink.shu else fg, Modifier.align(Alignment.BottomEnd).padding(end = 5.dp, bottom = 5.dp))
    }
}

/** What's lifted, where it would go. Its ends have a grip each. */
@Composable
private fun Ghost(l: Lifted, days: List<LocalDate>, wide: Dp, tall: Float) {
    val i = days.indexOf(l.from.toLocalDate())
    if (i < 0) return
    val c = tint(l.slip.tint)
    val top = l.from.toLocalTime().toSecondOfDay() / 3600f
    val long = (ChronoUnit.MINUTES.between(l.from, l.to) / 60f).coerceIn(0.25f, 24f - top)
    val shape = RoundedCornerShape(5.dp)
    Box(Modifier.offset(wide * i, (tall * top).dp - 6.dp).size(wide - 2.dp, (tall * long).dp + 12.dp)) {
        Column(Modifier.fillMaxSize().padding(vertical = 6.dp).shadow(8.dp, shape).background(c.more, shape).border(1.5.dp, c.mark, shape).padding(horizontal = 7.dp, vertical = 6.dp)) {
            Text(l.slip.title, color = c.ink, style = Type.tiny.copy(fontWeight = FontWeight.W600, lineHeight = 14.sp), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(hour(l.from.toLocalTime()), color = c.ink, style = Type.tiny.copy(lineHeight = 14.sp), maxLines = 1, softWrap = false)
        }
        if (!l.gone) {
            Box(Modifier.align(Alignment.TopStart).padding(start = 10.dp).size(12.dp).background(ink.bg, CircleShape).border(2.dp, c.mark, CircleShape))
            Box(Modifier.align(Alignment.BottomEnd).padding(end = 10.dp).size(12.dp).background(ink.bg, CircleShape).border(2.dp, c.mark, CircleShape))
        }
    }
}
