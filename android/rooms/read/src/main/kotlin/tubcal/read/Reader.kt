package tubcal.read

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.focusable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateCentroid
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.PagerState
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChanged
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import coil3.compose.AsyncImage
import coil3.request.ImageRequest
import coil3.request.crossfade
import java.io.File
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject
import tubcal.R
import tubcal.core.*
import tubcal.core.Entry
import tubcal.ui.*
import tubcal.ui.Line
import tubcal.ui.Trouble

/** The paper you read on, whatever the rest of Tubcal looks like. */
class Paper(val dark: Boolean, val ground: Color, val pages: Color, val ink: Color, val ink2: Color, val ink3: Color, val rule: Color)

private val night = Paper(true, Color(0xFF141312), Color(0xFF0E0D0D), Color(0xFFD9D3C7), Color(0xFFA29C91), Color(0xFF7D776E), Color(0xFF2A2826))
private val sepia = Paper(false, Color(0xFFECE0C8), Color(0xFFE3D6BD), Color(0xFF3A3024), Color(0xFF6A5C48), Color(0xFF85755D), Color(0xFFD6C7AA))
private val paper = Paper(false, Color(0xFFF2EDE3), Color(0xFFE9E4DA), Color(0xFF26241F), Color(0xFF5D5951), Color(0xFF7C776D), Color(0xFFDBD4C6))

@Composable
private fun tone(name: String = Set.tone): Paper = when (name) {
    "night" -> night
    "sepia" -> sepia
    "paper" -> paper
    else -> if (ink.dark) night else paper
}

/** The bars' height, whether or not Android's own are showing: nothing jumps as they go. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun top() = WindowInsets.statusBarsIgnoringVisibility.asPaddingValues().calculateTopPadding()

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun foot() = WindowInsets.navigationBarsIgnoringVisibility.asPaddingValues().calculateBottomPadding()

/** Clear of the camera and of Android's buttons, held wide. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Modifier.sides() = windowInsetsPadding(WindowInsets.navigationBarsIgnoringVisibility.union(WindowInsets.displayCutout).only(WindowInsetsSides.Horizontal))

/** What turns pages from outside them: the volume keys, the line at the foot. */
private class Hands {
    var turn: (Int) -> Unit = {}
    var go: (Float) -> Unit = {}
}

@Composable
fun Reader(e: Entry) {
    val (site, book, id) = e.arg.split(':', limit = 3).let { Triple(it.getOrElse(0) { "" }, it.getOrElse(1) { "" }, it.getOrElse(2) { "" }) }
    val key = "$site:$book"
    val r = e.keep("reading") { Reading(key, id, it) }
    val p = tone()
    val t = r.told
    val hands = remember { Hands() }
    var set by remember { mutableStateOf(false) }

    Window.OwnBars(p.dark)
    LaunchedEffect(r.bars) { Window.hideBars(!r.bars) }
    DisposableEffect(Unit) { onDispose { Window.hideBars(false) } }
    if (Set.awake) DisposableEffect(Unit) {
        Window.stayAwake(true)
        onDispose { Window.stayAwake(false) }
    }
    // the bars go once you've seen them
    LaunchedEffect(t != null) {
        if (t == null) return@LaunchedEffect
        delay(2400)
        if (!set) r.bars = false
    }
    val focus = remember { FocusRequester() }
    LaunchedEffect(Set.keys) { if (Set.keys) runCatching { focus.requestFocus() } }

    CompositionLocalProvider(LocalInk provides (if (p.dark) Evening else Day), LocalContentColor provides p.ink) {
        Box(
            Modifier.fillMaxSize().background(if (t?.mode == "text") p.ground else p.pages).focusRequester(focus).focusable(Set.keys).onPreviewKeyEvent { k ->
                val by = if (k.key == Key.VolumeDown) 1 else if (k.key == Key.VolumeUp) -1 else 0
                if (!Set.keys || by == 0) return@onPreviewKeyEvent false
                if (k.type == KeyEventType.KeyDown) hands.turn(by)
                true
            },
        ) {
            when {
                t == null && r.trouble != null -> Column(Modifier.align(Alignment.Center).padding(horizontal = 30.dp), Arrangement.spacedBy(14.dp), Alignment.CenterHorizontally) {
                    Text(r.trouble!!, color = p.ink, style = Type.body, textAlign = TextAlign.Center)
                    Button("Try again", kind = Kind.Line, caps = false) { r.load() }
                    if (r.head.url.isNotEmpty()) Button("Open it on its site", kind = Kind.Quiet, small = true) { Window.web(r.head.url) }
                }
                t == null -> Breathing(modifier = Modifier.align(Alignment.Center), tint = p.ink3)
                t.mode == "pages" && Set.turn != "down" -> Leaves(r, t, p, hands)
                t.mode == "text" -> Text(r, t, p, hands)
                else -> Strip(r, t, p, hands)
            }
            AnimatedVisibility(r.bars, Modifier.align(Alignment.TopCenter), slideInVertically(Calm.easy()) { -it } + fadeIn(), slideOutVertically(Calm.easy()) { -it } + fadeOut()) { Top(r, p) { set = true } }
            AnimatedVisibility(r.bars && t != null, Modifier.align(Alignment.BottomCenter), slideInVertically(Calm.easy()) { it } + fadeIn(), slideOutVertically(Calm.easy()) { it } + fadeOut()) { Bottom(r, t, p, hands) }
        }
    }
    if (set) How(t?.mode ?: "text") { set = false }
}

// ── the bars ────────────────────────────────────────────────────────────────

@Composable
private fun Top(r: Reading, p: Paper, set: () -> Unit) = Column(Modifier.fillMaxWidth().background(p.ground).pointerInput(Unit) { detectTapGestures { } }) {
    Row(Modifier.padding(top = top()).fillMaxWidth().sides().height(58.dp).padding(horizontal = 6.dp), Arrangement.spacedBy(2.dp), Alignment.CenterVertically) {
        RoundButton(R.drawable.ic_arrow_left, "Back", tint = p.ink) { Nav.back() }
        Column(Modifier.weight(1f).padding(horizontal = 6.dp)) {
            Title(r.head.name, Type.strong.copy(fontSize = 15.sp, lineHeight = 19.sp), p.ink, lines = 1)
            Text(listOf(r.head.book, r.head.of).filter { it.isNotEmpty() }.joinToString("  ·  "), color = p.ink3, style = Type.tiny, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        RoundButton(R.drawable.ic_list, "Contents", tint = p.ink2) { contents(r.key) }
        RoundButton(R.drawable.ic_a_large_small, "How it reads", tint = p.ink2, does = set)
    }
    Box(Modifier.fillMaxWidth().height(1.dp).background(p.rule))
}

/** The book's contents: the page under this one, if that's what it is. */
private fun contents(key: String) = if (Nav.before?.route == "book:$key") Nav.back().let {} else Nav.replace("book:$key")

@Composable
private fun Bottom(r: Reading, t: Told?, p: Paper, hands: Hands) = Column(Modifier.fillMaxWidth().background(p.ground).pointerInput(Unit) { detectTapGestures { } }) {
    Box(Modifier.fillMaxWidth().height(1.dp).background(p.rule))
    val paged = t?.mode == "pages" && Set.turn != "down"
    // the line goes the way the pages do
    val back = paged && Set.turn == "rtl"
    Row(Modifier.fillMaxWidth().sides().height(62.dp).padding(horizontal = 6.dp), Arrangement.spacedBy(4.dp), Alignment.CenterVertically) {
        val prev: @Composable () -> Unit = { RoundButton(if (back) R.drawable.ic_skip_forward else R.drawable.ic_skip_back, "The chapter before", on = r.head.prev != null, tint = if (r.head.prev != null) p.ink2 else p.rule) { r.step(-1) } }
        val next: @Composable () -> Unit = { RoundButton(if (back) R.drawable.ic_skip_back else R.drawable.ic_skip_forward, "The next chapter", on = r.head.next != null, tint = if (r.head.next != null) p.ink2 else p.rule) { r.step(1) } }
        if (back) next() else prev()
        val n = t?.pages?.size ?: 0
        val at = if (paged) (if (n > 1) r.page / (n - 1f) else 1f) else r.part
        Scrub(at, back, p, Modifier.weight(1f), { v -> if (paged) "Page ${(v * (n - 1)).roundToInt() + 1} of $n" else "${(v * 100).roundToInt()}%" }) { hands.go(it) }
        if (back) prev() else next()
    }
    Spacer(Modifier.height(foot()))
}

/** Where you are in the chapter, along a line. Moved, it says where it would take you, and goes when you let go. */
@Composable
private fun Scrub(value: Float, back: Boolean, p: Paper, modifier: Modifier, say: (Float) -> String, go: (Float) -> Unit) {
    var held by remember { mutableStateOf<Float?>(null) }
    val now = held ?: value
    val tell by rememberUpdatedState(go)
    fun at(x: Float, w: Int) = (x / w).coerceIn(0f, 1f).let { if (back) 1f - it else it }
    Column(modifier.padding(horizontal = 6.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        Text(say(now), color = if (held != null) p.ink else p.ink3, style = Type.tiny.copy(fontWeight = FontWeight.W600))
        Canvas(
            Modifier.fillMaxWidth().height(30.dp).semantics { contentDescription = "Where you are"; stateDescription = say(now) }
                .pointerInput(back) { detectTapGestures { tell(at(it.x, size.width)) } }
                .pointerInput(back) { detectHorizontalDragGestures({ held = at(it.x, size.width) }, { held?.let(tell); held = null }, { held = null }) { c, _ -> c.consume(); held = at(c.position.x, size.width) } },
        ) {
            val y = size.height / 2
            val h = 3.dp.toPx()
            val rad = 7.dp.toPx()
            val x = rad + (size.width - 2 * rad) * (if (back) 1f - now else now)
            drawRoundRect(p.rule, Offset(0f, y - h / 2), Size(size.width, h), CornerRadius(h))
            if (back) drawRoundRect(p.ink2, Offset(x, y - h / 2), Size(size.width - x, h), CornerRadius(h)) else drawRoundRect(p.ink2, Offset(0f, y - h / 2), Size(x, h), CornerRadius(h))
            drawCircle(p.ink, if (held != null) rad * 1.3f else rad, Offset(x, y))
        }
    }
}

// ── pages ───────────────────────────────────────────────────────────────────

@Composable
private fun Leaves(r: Reading, t: Told, p: Paper, hands: Hands) = BoxWithConstraints(Modifier.fillMaxSize()) {
    val upright = t.pages.count { !it.wide } * 2 > t.pages.size
    val two = Set.layout == "double" || Set.layout == "auto" && maxWidth > maxHeight && upright
    val groups = if (two && t.spreads.isNotEmpty()) t.spreads else t.pages.indices.map { listOf(it) }
    // turned on its side, the phone shows the same page
    key(two) {
        val pager = rememberPagerState(groups.indexOfFirst { r.page in it }.coerceAtLeast(0)) { groups.size + 1 }
        Turning(r, t, p, hands, groups, pager)
    }
}

@Composable
private fun Turning(r: Reading, t: Told, p: Paper, hands: Hands, groups: List<List<Int>>, pager: PagerState) {
    val scope = rememberCoroutineScope()
    val still = LocalStill.current
    val back = Set.turn == "rtl"
    var close by remember { mutableFloatStateOf(1f) }
    fun to(i: Int) = scope.launch { if (still) pager.scrollToPage(i) else pager.animateScrollToPage(i, animationSpec = tween(240, easing = Calm.ease)) }
    fun turn(by: Int) {
        val i = pager.targetPage + by
        when {
            i > groups.size -> r.step(1)
            i < 0 -> r.step(-1)
            else -> to(i)
        }
    }
    DisposableEffect(pager) {
        hands.turn = ::turn
        hands.go = { v -> scope.launch { pager.scrollToPage(groups.indexOfFirst { (v * (t.pages.size - 1)).roundToInt() in it }.coerceAtLeast(0)) } }
        onDispose { }
    }
    LaunchedEffect(pager) {
        var first = true
        snapshotFlow { pager.settledPage }.collectLatest { i ->
            if (!first) r.bars = i == groups.size
            first = false
            val shown = groups.getOrNull(i)
            if (shown == null) return@collectLatest r.finished()
            r.at(shown.first(), if (t.pages.size > 1) shown.last() / (t.pages.size - 1f) else 1f)
            groups.drop(i + 1).take(4).flatten().forEach { runCatching { Pictures.file(t.pages[it].url) }.onFailure { x -> if (x is CancellationException) throw x } }
            // the last page, read and not only passed
            if (i == groups.lastIndex) {
                delay(1800)
                r.finished()
            }
        }
    }
    HorizontalPager(pager, Modifier.fillMaxSize(), reverseLayout = back, beyondViewportPageCount = 1, userScrollEnabled = close <= 1.01f, pageSpacing = 16.dp, key = { it }) { i ->
        val shown = groups.getOrNull(i) ?: return@HorizontalPager Box(Modifier.fillMaxSize().pointerInput(Unit) { detectTapGestures { r.bars = !r.bars } }, Alignment.Center) { End(r, p, Modifier.verticalScroll(rememberScrollState()).padding(top = top() + 74.dp, bottom = foot() + 78.dp)) }
        Closer(i == pager.settledPage, { close = it }, side = { left -> turn(if (left == back) 1 else -1) }, middle = { r.bars = !r.bars }, long = { x -> show(t, if (shown.size == 1) shown[0] else if ((x < 0.5f) == back) shown[1] else shown[0]) }) {
            Row(Modifier.fillMaxSize(), Arrangement.Center, Alignment.CenterVertically) {
                val order = if (back) shown.reversed() else shown
                order.forEachIndexed { n, page ->
                    Leaf(t.pages[page], p, Modifier.weight(1f).fillMaxHeight(), "Page ${page + 1}", if (order.size == 1) Alignment.Center else if (n == 0) Alignment.CenterEnd else Alignment.CenterStart)
                }
            }
        }
    }
}

/** A page by itself, to come closer to, keep or share. */
private fun show(t: Told, page: Int) = Core.scope.launch {
    val all = t.pages.map { it.url }
    val f = Pictures.file(all[page])
    Viewer.show(listOf(Shot(if (f.startsWith("/")) File(f) else f, name = "Page ${page + 1}")))
}.let {}

/** One picture of the chapter: its place until it's here, and a way to ask again when it didn't come. */
@Composable
private fun Leaf(l: Leaf, p: Paper, modifier: Modifier, label: String, align: Alignment = Alignment.Center, fit: ContentScale = ContentScale.Fit) {
    var file by remember(l.url) { mutableStateOf(Pictures.known(l.url)) }
    var bad by remember(l.url) { mutableStateOf<String?>(null) }
    var tries by remember(l.url) { mutableIntStateOf(0) }
    var drawn by remember(l.url) { mutableStateOf(false) }
    val context = LocalContext.current
    LaunchedEffect(l.url, tries) {
        if (file != null) return@LaunchedEffect
        bad = null
        try {
            file = Pictures.file(l.url)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            bad = e.words()
        }
    }
    Box(modifier, Alignment.Center) {
        val f = file
        if (f != null) AsyncImage(
            // whole, so that it's still sharp when you come closer
            remember(f, tries) { ImageRequest.Builder(context).data(if (f.startsWith("/")) File(f) else f).size(coil3.size.Size.ORIGINAL).crossfade(160).build() }, label, Modifier.fillMaxSize(), contentScale = fit, alignment = align,
            onSuccess = { drawn = true },
            onError = {
                // a file Android cleared away, or one cut short: once more from the site
                Pictures.forget(l.url)
                if (f.startsWith("/")) File(f).delete()
                file = null
                if (tries == 0) tries = 1 else bad = "This picture couldn't be read."
            },
        )
        if (bad != null) Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Text(bad!!, color = p.ink2, style = Type.small, textAlign = TextAlign.Center)
            Button("Try again", kind = Kind.Line, small = true, caps = false) { tries++ }
        } else if (!drawn) Breathing(tint = p.ink3)
    }
}

/**
 * A page that comes closer under two fingers or two taps. A tap at either side turns
 * at once; in the middle it waits a moment, in case another follows.
 */
@Composable
private fun Closer(here: Boolean, told: (Float) -> Unit, side: (left: Boolean) -> Unit, middle: () -> Unit, long: (Float) -> Unit, content: @Composable () -> Unit) {
    val scope = rememberCoroutineScope()
    var scale by remember { mutableFloatStateOf(1f) }
    var at by remember { mutableStateOf(Offset.Zero) }
    val turn by rememberUpdatedState(side)
    val hold by rememberUpdatedState(long)
    LaunchedEffect(here) {
        if (here) told(scale) else {
            scale = 1f
            at = Offset.Zero
        }
    }
    Box(
        Modifier.fillMaxSize().pointerInput(Unit) {
            fun zoom(p: Offset) {
                val from = scale
                val start = at
                val to = if (scale > 1.2f) 1f else 2.2f
                val end = if (to == 1f) Offset.Zero else (Offset(size.width / 2f, size.height / 2f) - p) * (to - 1f)
                scope.launch {
                    Animatable(0f).animateTo(1f, tween(240, easing = Calm.ease)) {
                        scale = from + (to - from) * value
                        at = start + (end - start) * value
                    }
                    told(to)
                }
            }
            awaitEachGesture {
                val down = awaitFirstDown(requireUnconsumed = false)
                val lifted = try {
                    withTimeout(viewConfiguration.longPressTimeoutMillis) { waitForUpOrCancellation() }
                } catch (_: androidx.compose.ui.input.pointer.PointerEventTimeoutCancellationException) {
                    if (currentEvent.changes.count { it.pressed } == 1 && (currentEvent.changes[0].position - down.position).getDistance() < viewConfiguration.touchSlop) {
                        hold(down.position.x / size.width)
                        // the rest of this press isn't a tap
                        do { val e = awaitPointerEvent() } while (e.changes.any { it.pressed })
                    }
                    return@awaitEachGesture
                } ?: return@awaitEachGesture
                if ((lifted.position - down.position).getDistance() > viewConfiguration.touchSlop) return@awaitEachGesture
                val x = lifted.position.x / size.width
                if (scale <= 1.01f && (x < 0.27f || x > 0.73f)) return@awaitEachGesture turn(x < 0.5f)
                val again = withTimeoutOrNull(viewConfiguration.doubleTapTimeoutMillis) { awaitFirstDown() }
                if (again == null) middle() else {
                    waitForUpOrCancellation()
                    zoom(again.position)
                }
            }
        }.pointerInput(Unit) {
            awaitEachGesture {
                awaitFirstDown(requireUnconsumed = false)
                do {
                    val e = awaitPointerEvent()
                    val fingers = e.changes.count { it.pressed }
                    if (fingers > 1 || scale > 1.01f) {
                        val new = (scale * e.calculateZoom()).coerceIn(1f, 5f)
                        val c = if (fingers > 1) e.calculateCentroid(false) - Offset(size.width / 2f, size.height / 2f) else Offset.Zero
                        val room = Offset(size.width * (new - 1) / 2, size.height * (new - 1) / 2)
                        val to = (at - c) * (new / scale) + c + e.calculatePan()
                        at = Offset(to.x.coerceIn(-room.x, room.x), to.y.coerceIn(-room.y, room.y))
                        scale = new
                        told(new)
                        e.changes.forEach { if (it.positionChanged()) it.consume() }
                    }
                } while (e.changes.any { it.pressed })
            }
        }.graphicsLayer {
            scaleX = scale
            scaleY = scale
            translationX = at.x
            translationY = at.y
        },
    ) { content() }
}

// ── a strip, and words ──────────────────────────────────────────────────────

/** What stands above the first line on screen, and how much is on it, by what each piece weighs. */
private class Along(weights: List<Float>, private val lead: Int) {
    private val tops = FloatArray(weights.size + 1).also { a -> weights.forEachIndexed { i, w -> a[i + 1] = a[i] + w } }
    val whole = tops.last().coerceAtLeast(0.0001f)
    val count = weights.size

    private fun mark(i: Int, part: Float) = if (i < 0) 0f else if (i >= count) whole else tops[i] + (tops[i + 1] - tops[i]) * part.coerceIn(0f, 1f)

    /** What's on screen, from and to. */
    fun span(s: LazyListState): Pair<Float, Float> {
        val l = s.layoutInfo
        val a = l.visibleItemsInfo.firstOrNull() ?: return 0f to 0f
        val z = l.visibleItemsInfo.last()
        return mark(a.index - lead, -a.offset / a.size.coerceAtLeast(1).toFloat()) to mark(z.index - lead, (l.viewportSize.height - z.offset) / z.size.coerceAtLeast(1).toFloat())
    }

    /** Down from 0 to 1, as the desktop counts it: 1 with the last line at the foot. */
    fun part(s: LazyListState): Float {
        val (a, z) = span(s)
        return if (z >= whole) 1f else (a / (whole - (z - a)).coerceAtLeast(0.0001f)).coerceIn(0f, 1f)
    }

    fun at(mark: Float): Pair<Int, Float> {
        val i = tops.indexOfLast { it <= mark }.coerceIn(0, (count - 1).coerceAtLeast(0))
        val w = tops[i + 1] - tops[i]
        return i to if (w > 0) (mark - tops[i]) / w else 0f
    }

    suspend fun go(s: LazyListState, part: Float) {
        if (part <= 0.001f) return s.scrollToItem(0)
        // near it first; then, with what a screen holds known, to it
        repeat(3) {
            val (a, z) = span(s)
            val (i, f) = at(part * (whole - (z - a)))
            s.scrollToItem(i + lead)
            val size = s.layoutInfo.visibleItemsInfo.firstOrNull { it.index == i + lead }?.size ?: 0
            s.scrollBy(size * f)
        }
    }
}

/** Follows a list: where you are, its end, and what moves it. */
@Composable
private fun Follow(r: Reading, s: LazyListState, along: Along, hands: Hands) {
    val scope = rememberCoroutineScope()
    val still = LocalStill.current
    var ready by remember { mutableStateOf(false) }
    DisposableEffect(along) {
        hands.go = { v -> scope.launch { along.go(s, v) } }
        hands.turn = { by ->
            scope.launch {
                val far = s.layoutInfo.viewportSize.height * 0.86f * by
                if (by > 0 && !s.canScrollForward) r.step(1) else if (still) s.scrollBy(far) else s.animateScroll(far)
            }
        }
        onDispose { }
    }
    LaunchedEffect(along) {
        along.go(s, r.part)
        ready = true
        snapshotFlow { along.part(s) }.collect { v ->
            r.at(0, v)
            if (v >= 1f) r.finished()
        }
    }
    LaunchedEffect(s, ready) {
        // reading on puts the bars away; at the chapter's end they're back
        if (ready) snapshotFlow { s.isScrollInProgress to s.canScrollForward }.collect { (moving, more) -> if (moving && more) r.bars = false }
    }
}

private suspend fun LazyListState.animateScroll(by: Float) {
    scroll {
        var had = 0f
        androidx.compose.animation.core.animate(0f, by, animationSpec = tween(300, easing = Calm.ease)) { v, _ -> had += scrollBy(v - had) }
    }
}

/** Pictures one under another, as a webtoon is drawn. */
@Composable
private fun Strip(r: Reading, t: Told, p: Paper, hands: Hands) {
    val s = rememberLazyListState()
    val along = remember(t) { Along(t.pages.map { 1f / it.shape }, 0) }
    val gap = if (t.mode == "pages") 10.dp else 0.dp
    Follow(r, s, along, hands)
    LaunchedEffect(t) {
        snapshotFlow { s.layoutInfo.visibleItemsInfo.lastOrNull()?.index ?: 0 }.collectLatest { i -> (i + 1..i + 5).mapNotNull(t.pages::getOrNull).forEach { runCatching { Pictures.file(it.url) }.onFailure { x -> if (x is CancellationException) throw x } } }
    }
    LazyColumn(Modifier.fillMaxSize().pointerInput(t) { detectTapGestures(onTap = { r.bars = !r.bars }, onLongPress = { at -> s.layoutInfo.visibleItemsInfo.firstOrNull { at.y >= it.offset && at.y < it.offset + it.size }?.index?.let { if (it < t.pages.size) show(t, it) } }) }, s, horizontalAlignment = Alignment.CenterHorizontally) {
        itemsIndexed(t.pages, { i, _ -> i }) { i, l -> Leaf(l, p, Modifier.widthIn(max = 760.dp).fillMaxWidth().aspectRatio(l.shape).then(if (gap > 0.dp) Modifier.padding(bottom = gap) else Modifier), "Picture ${i + 1}", fit = ContentScale.FillWidth) }
        item("end") { End(r, p, Modifier.padding(top = 60.dp, bottom = 60.dp + foot() + 62.dp)) }
    }
}

private val sizes = listOf(15.5f, 18f, 20.5f, 23.5f)
private val margins = listOf(14, 24, 40)
private const val OPEN = '\uE000'
private const val SHUT = '\uE001'

/** The small readings over Japanese words, after them in brackets or left out. */
private fun ruby(s: String, show: Boolean): String = if (OPEN !in s) s else if (show) s.replace(OPEN, '（').replace(SHUT, '）') else s.replace(Regex("$OPEN[^$SHUT]*$SHUT?"), "")

@Composable
private fun Text(r: Reading, t: Told, p: Paper, hands: Hands) {
    val s = rememberLazyListState()
    val ja = r.head.lang == "ja"
    val along = remember(t) { Along(t.blocks.map { b -> maxOf(b.s("plain").length, b.s("text").length).let { if (it > 0) it + 30f else if (b.s("k") == "Picture") 400f else 20f } }, 1) }
    Follow(r, s, along, hands)
    val size = sizes[Set.size.coerceIn(0, 3)]
    val style = TextStyle(
        fontFamily = if (ja) (if (Set.serif) FontFamily.Serif else FontFamily.SansSerif) else if (Set.serif) Face.serif else Face.sans, fontSize = size.sp, lineHeight = (size * if (ja) 1.9f else 1.62f).sp,
        // Japanese lines follow each other with nothing between them, so each takes its full height
        lineHeightStyle = if (ja) LineHeightStyle(LineHeightStyle.Alignment.Center, LineHeightStyle.Trim.None) else null,
        localeList = if (ja) Face.japanese else null, lineBreak = androidx.compose.ui.text.style.LineBreak.Paragraph, color = p.ink,
    )
    val show = Set.ruby == "after"
    val side = Modifier.sides().widthIn(max = 720.dp).fillMaxWidth().padding(horizontal = margins[Set.margin.coerceIn(0, 2)].dp)
    // the lines keep clear of the clock, and go under it only as they leave
    Box(Modifier.fillMaxSize().pointerInput(Unit) { detectTapGestures { r.bars = !r.bars } }) {
        SelectionContainer {
            LazyColumn(Modifier.fillMaxSize(), s, PaddingValues(top = top()), horizontalAlignment = Alignment.CenterHorizontally) {
                item("name") {
                    Column(side.padding(top = 74.dp, bottom = 34.dp), Arrangement.spacedBy(12.dp)) {
                        Text(r.head.book.uppercase(), color = p.ink3, style = Type.kicker, maxLines = 2, overflow = TextOverflow.Ellipsis)
                        Title(r.head.name, Type.h1.copy(fontSize = 30.sp, lineHeight = 37.sp), p.ink, lines = 6)
                        Facts(r.head.of, if (t.minutes < 1) null else if (t.minutes == 1) "about a minute" else "about ${t.minutes} minutes", color = p.ink3)
                        Box(Modifier.padding(top = 10.dp).size(34.dp, 1.dp).background(p.ink3))
                    }
                }
                itemsIndexed(t.blocks, { i, _ -> i }) { _, b -> Block(b, p, style, show, ja, side) }
                item("end") { androidx.compose.foundation.text.selection.DisableSelection { End(r, p, Modifier.padding(top = 60.dp, bottom = 60.dp + foot() + 62.dp)) } }
            }
        }
    }
}

@Composable
private fun Block(b: JsonObject, p: Paper, style: TextStyle, show: Boolean, ja: Boolean, side: Modifier) {
    val gap = if (ja) 0.dp else (style.fontSize.value * 0.72f).dp
    when (b.s("k")) {
        "P" -> if (b.s("md").isNotEmpty()) MarkedText(remember(b, show) { ruby(b.s("md"), show) }, style, side.padding(bottom = gap), p.ink, tint = if (p.dark) Evening.shu else Day.shu) else Text(ruby(b.s("plain"), show), side.padding(bottom = gap), style = style)
        "Gap" -> Spacer(Modifier.height((style.lineHeight.value).dp))
        "Head" -> Text(ruby(b.s("text"), show), side.padding(top = 26.dp, bottom = 12.dp), style = style.copy(fontSize = style.fontSize * 1.2f, lineHeight = style.lineHeight * 1.12f, fontWeight = FontWeight.W600))
        "Rule" -> Text("＊", side.padding(vertical = 18.dp), p.ink3, style = style, textAlign = TextAlign.Center)
        "Note" -> Box(side.padding(bottom = 22.dp)) {
            Column(Modifier.fillMaxWidth().border(1.dp, p.rule, RoundedCornerShape(Round.m)).padding(14.dp), Arrangement.spacedBy(6.dp)) {
                Text("FROM THE AUTHOR", color = p.ink3, style = Type.kicker)
                Text(ruby(b.s("plain"), show), color = p.ink2, style = style.copy(fontSize = style.fontSize * 0.84f, lineHeight = style.lineHeight * 0.84f))
            }
        }
        "Picture" -> Leaf(Leaf(b.s("url")), p, side.padding(vertical = 16.dp).heightIn(min = 120.dp, max = 620.dp), "Picture")
    }
}

// ── the end of it ───────────────────────────────────────────────────────────

@Composable
private fun End(r: Reading, p: Paper, modifier: Modifier = Modifier) = Column(modifier.widthIn(max = 460.dp).fillMaxWidth().padding(horizontal = 34.dp), Arrangement.spacedBy(10.dp), Alignment.CenterHorizontally) {
    val h = r.head
    Text("THE END OF", color = p.ink3, style = Type.kicker)
    Title(h.name, Type.name, p.ink, lines = 4, align = TextAlign.Center)
    if (r.note.isNotEmpty()) Text(r.note, color = p.ink3, style = Type.small, textAlign = TextAlign.Center)
    Box(Modifier.padding(vertical = 16.dp).size(34.dp, 1.dp).background(p.ink3))
    val next = h.next
    if (next != null) {
        Text("NEXT", color = p.ink3, style = Type.kicker)
        Title(next.name, Type.title, p.ink, lines = 3, align = TextAlign.Center)
        if (h.skipped.isNotEmpty()) Text(h.skipped, color = p.ink3, style = Type.small, textAlign = TextAlign.Center)
        Button("Read on", Modifier.padding(top = 12.dp).fillMaxWidth(), R.drawable.ic_book_open) { r.step(1) }
    } else Text(if (h.of.isEmpty()) "That was all of it." else if (h.complete) "That was the last chapter of ${h.book}." else "That's everything that's out. New chapters show up on your desk.", color = p.ink2, style = Type.body, textAlign = TextAlign.Center)
    Button("Contents", Modifier.fillMaxWidth(), R.drawable.ic_list, Kind.Line, caps = false) { contents(r.key) }
}

// ── how it reads ────────────────────────────────────────────────────────────

@Composable
private fun How(mode: String, away: () -> Unit) = Sheet(away) {
    SheetTitle("How it reads")
    val side = Modifier.padding(horizontal = Gap.edge).padding(bottom = 16.dp)
    @Composable
    fun name(s: String) = Text(s, Modifier.padding(horizontal = Gap.edge).padding(bottom = 8.dp), ink.ink2, style = Type.small.copy(fontWeight = FontWeight.W600))
    name("Paper")
    Row(side.fillMaxWidth(), Arrangement.spacedBy(10.dp)) { listOf("auto" to "Auto", "paper" to "Paper", "sepia" to "Sepia", "night" to "Night").forEach { (k, n) -> Swatch(n, tone(k), k == Set.tone, Modifier.weight(1f)) { Set.tone = k } } }
    if (mode == "text") {
        name("Size")
        Pick(listOf(0 to "Small", 1 to "Usual", 2 to "Large", 3 to "Larger"), Set.size, side) { Set.size = it }
        name("Letters")
        Pick(listOf(true to "Serif", false to "Sans"), Set.serif, side) { Set.serif = it }
        name("Margins")
        Pick(listOf(0 to "Narrow", 1 to "Usual", 2 to "Wide"), Set.margin, side) { Set.margin = it }
        name("Readings of Japanese words")
        Pick(listOf("after" to "In brackets", "hide" to "Left out"), Set.ruby, side) { Set.ruby = it }
    }
    if (mode == "pages") {
        name("Pages turn")
        Pick(listOf("rtl" to "Right to left", "ltr" to "Left to right", "down" to "Down"), Set.turn, side) { Set.turn = it }
        if (Set.turn != "down") {
            name("Two pages side by side")
            Pick(listOf("auto" to "Held wide", "double" to "Always", "single" to "Never"), Set.layout, side) { Set.layout = it }
        }
    }
    Column(Modifier.padding(horizontal = 2.dp)) {
        Switch("Volume keys turn pages", value = Set.keys) { Set.keys = it }
        Switch("Keep the screen on", value = Set.awake) { Set.awake = it }
    }
}

@Composable
private fun Swatch(name: String, p: Paper, on: Boolean, modifier: Modifier, does: () -> Unit) = Column(modifier.press(RoundedCornerShape(Round.m), role = androidx.compose.ui.semantics.Role.RadioButton, does = does), Arrangement.spacedBy(7.dp), Alignment.CenterHorizontally) {
    Box(Modifier.fillMaxWidth().height(52.dp).background(p.ground, RoundedCornerShape(Round.m)).border(if (on) 2.dp else 1.dp, if (on) ink.ink else ink.ruleStrong, RoundedCornerShape(Round.m)), Alignment.Center) { Text("Aa", color = p.ink, style = Type.title) }
    Text(name, color = if (on) ink.ink else ink.ink3, style = Type.tiny.copy(fontWeight = FontWeight.W600))
}
