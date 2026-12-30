// How pages are laid out. A room has a large heading that scrolls away and its tabs,
// which stay; you go between tabs by a press or a swipe. A page further in has a slim
// bar with Back, and its title once the heading has gone under it.
package tubcal.ui

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.animateScrollBy
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyGridScope
import androidx.compose.foundation.lazy.grid.LazyGridState
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.PagerState
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Text
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.material3.pulltorefresh.PullToRefreshState
import androidx.compose.material3.pulltorefresh.rememberPullToRefreshState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInParent
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.util.lerp
import kotlin.math.roundToInt
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.launch
import tubcal.R
import tubcal.core.Entry
import tubcal.core.Nav

class Tab(val name: String, val note: String = "")

/** How far a heading has gone, for the page under it. */
@OptIn(ExperimentalMaterial3Api::class)
class Fold {
    var gone by mutableFloatStateOf(0f)
    var whole by mutableFloatStateOf(1f)
    val part: Float get() = if (whole > 0) gone / whole else 0f

    /** The ring that's pulled out over a list, if any: it goes back in before the heading folds. */
    internal val pulls = HashSet<PullToRefreshState>()

    val scroll = object : NestedScrollConnection {
        override fun onPreScroll(available: Offset, source: NestedScrollSource): Offset {
            if (available.y >= 0f || gone >= whole || pulls.any { it.distanceFraction > 0f }) return Offset.Zero
            val before = gone
            gone = (gone - available.y).coerceIn(0f, whole)
            return Offset(0f, before - gone)
        }

        override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset {
            if (available.y <= 0f || gone <= 0f) return Offset.Zero
            val before = gone
            gone = (gone - available.y).coerceIn(0f, whole)
            return Offset(0f, before - gone)
        }
    }
}

/** The heading over this page's list. */
private val LocalFold = staticCompositionLocalOf<Fold?> { null }

/**
 * A room: its heading, its tabs, and a page for each. The tab you're on is kept while
 * the room is open. `head` can be drawn by the room itself instead (News' masthead).
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun RoomPage(
    entry: Entry, title: String, kicker: String, tabs: List<Tab>, modifier: Modifier = Modifier,
    actions: @Composable RowScope.() -> Unit = {}, head: (@Composable () -> Unit)? = null, pager: PagerState = rememberPagerState { tabs.size },
    ground: (@Composable BoxScope.() -> Unit)? = null, page: @Composable (Int) -> Unit,
) {
    val fold = remember { Fold() }
    val scope = rememberCoroutineScope()
    // pressed again: to the first tab's top
    Again(entry) {
        fold.gone = 0f
        if (pager.currentPage != 0) pager.animateScrollToPage(0)
    }
    val wanted = Nav.tab
    LaunchedEffect(wanted, tabs.size) {
        if (wanted?.first != entry.page) return@LaunchedEffect
        val i = tabs.indexOfFirst { it.name == wanted.second }
        if (i >= 0) pager.scrollToPage(i)
        Nav.tab = null
    }
    Box(modifier.fillMaxSize()) {
        ground?.invoke(this)
        Column(Modifier.fillMaxSize().nestedScroll(fold.scroll)) {
            Spacer(Modifier.statusBarsPadding())
            Box(
                Modifier.fillMaxWidth().layout { m, c ->
                    val p = m.measure(c)
                    fold.whole = p.height.toFloat()
                    val h = (p.height - fold.gone).roundToInt().coerceAtLeast(0)
                    layout(p.width, h) { p.place(0, h - p.height) }
                }.graphicsLayer { alpha = 1f - (fold.part * 1.3f).coerceAtMost(1f) },
            ) {
                if (head != null) head() else Row(Modifier.fillMaxWidth().padding(start = Gap.edge, end = 8.dp, top = 14.dp, bottom = 6.dp), verticalAlignment = Alignment.Bottom) {
                    Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
                        if (kicker.isNotEmpty()) Kicker(kicker)
                        Text(title, Modifier.semantics { heading() }, ink.ink, style = Type.h1, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                    actions()
                }
            }
            if (tabs.size > 1) Tabs(tabs, pager.currentPage, { pager.currentPage + pager.currentPageOffsetFraction }) { scope.launch { pager.animateScrollToPage(it) } }
            else Box(Modifier.fillMaxWidth().height(1.dp).graphicsLayer { alpha = fold.part }.background(ink.rule))
            HorizontalPager(pager, Modifier.weight(1f).fillMaxWidth(), beyondViewportPageCount = 0, key = { it }) { CompositionLocalProvider(LocalFold provides fold) { page(it) } }
        }
    }
}

/** The tabs, in a row that scrolls, with a stroke that glides under the one you're on. */
@Composable
fun Tabs(tabs: List<Tab>, on: Int, at: () -> Float = { on.toFloat() }, modifier: Modifier = Modifier, does: (Int) -> Unit) {
    val scroll = rememberScrollState()
    val spots = remember(tabs.size) { mutableStateListOf<Pair<Float, Float>>().apply { repeat(tabs.size) { add(0f to 0f) } } }
    val density = LocalDensity.current
    LaunchedEffect(on, spots.getOrNull(on)) {
        val (x, w) = spots.getOrNull(on) ?: return@LaunchedEffect
        val left = with(density) { 60.dp.toPx() }
        if (x - left < scroll.value || x + w + left > scroll.value + scroll.viewportSize) scroll.animateScrollTo((x - left).roundToInt().coerceAtLeast(0))
    }
    val stroke = ink.ink
    val rule = ink.rule
    Box(modifier.fillMaxWidth().drawBehind { drawRect(rule, Offset(0f, size.height - 1.dp.toPx()), Size(size.width, 1.dp.toPx())) }) {
        Row(Modifier.horizontalScroll(scroll).drawBehind {
            val p = at().coerceIn(0f, (tabs.size - 1).toFloat())
            val a = spots.getOrNull(p.toInt()) ?: return@drawBehind
            val b = spots.getOrNull((p.toInt() + 1).coerceAtMost(tabs.size - 1)) ?: a
            val f = p - p.toInt()
            val pad = 12.dp.toPx()
            drawRect(stroke, Offset(lerp(a.first, b.first, f) + pad, size.height - 2.dp.toPx()), Size((lerp(a.second, b.second, f) - 2 * pad).coerceAtLeast(0f), 2.dp.toPx()))
        }.padding(horizontal = Gap.edge - 12.dp)) {
            tabs.forEachIndexed { i, t ->
                Row(
                    Modifier.height(46.dp).onGloballyPositioned { spots[i] = it.positionInParent().x + with(density) { (Gap.edge - 12.dp).toPx() } to it.size.width.toFloat() }
                        .press(role = Role.Tab) { does(i) }.padding(horizontal = 12.dp),
                    Arrangement.spacedBy(6.dp), Alignment.CenterVertically,
                ) {
                    Text(t.name, color = if (i == on) ink.ink else ink.ink3, style = Type.body.copy(fontWeight = if (i == on) FontWeight.W600 else FontWeight.W500), maxLines = 1)
                    if (t.note.isNotEmpty()) Pill(t.note)
                }
            }
        }
    }
}

/** A page's list. Pull it down to ask again; press the room again to go to its top. */
@Composable
fun Flow(
    entry: Entry?, modifier: Modifier = Modifier, state: LazyListState = rememberLazyListState(), busy: Boolean = false, again: (() -> Unit)? = null,
    pad: PaddingValues = PaddingValues(bottom = 28.dp), gap: Dp = 0.dp, content: LazyListScope.() -> Unit,
) {
    if (entry != null) Again(entry) { state.animateScrollToItem(0) }
    if (again == null) return LazyColumn(modifier.fillMaxSize(), state, pad, verticalArrangement = Arrangement.spacedBy(gap), content = content)
    Pull(busy, again, modifier) { LazyColumn(Modifier.fillMaxSize(), state, pad, verticalArrangement = Arrangement.spacedBy(gap), content = content) }
}

/** The same, in columns: covers and tiles. */
@Composable
fun Grid(
    cells: GridCells, modifier: Modifier = Modifier, state: LazyGridState = rememberLazyGridState(), busy: Boolean = false, again: (() -> Unit)? = null,
    pad: PaddingValues = PaddingValues(start = Gap.edge, end = Gap.edge, top = 10.dp, bottom = 28.dp), across: Dp = 16.dp, down: Dp = 22.dp, content: LazyGridScope.() -> Unit,
) {
    @Composable
    fun grid(m: Modifier) = LazyVerticalGrid(cells, m.fillMaxSize(), state, pad, verticalArrangement = Arrangement.spacedBy(down), horizontalArrangement = Arrangement.spacedBy(across), content = content)
    if (again == null) grid(modifier) else Pull(busy, again, modifier) { grid(Modifier) }
}

/** Pulled down, it asks again; the ring shows only when you pulled for it. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun Pull(busy: Boolean, again: () -> Unit, modifier: Modifier, content: @Composable () -> Unit) {
    var pulled by remember { mutableStateOf(false) }
    LaunchedEffect(busy) { if (!busy) pulled = false }
    val pull = rememberPullToRefreshState()
    // The box takes whatever a list at its top leaves of a drag, so the heading has to be asked first,
    // between the two: else a folded one never comes back.
    val fold = LocalFold.current
    val asking = pulled && busy
    if (fold != null) DisposableEffect(fold, pull, asking) {
        if (!asking) fold.pulls += pull
        onDispose { fold.pulls -= pull }
    }
    // only while it's seen: the ring turns for as long as it's there, and a hidden one kept every page drawing
    val seen by remember(pull) { derivedStateOf { pull.distanceFraction > 0f } }
    PullToRefreshBox(asking, { pulled = true; again() }, modifier.fillMaxSize(), pull, indicator = {
        if (seen) Box(Modifier.align(Alignment.TopCenter).graphicsLayer {
            val d = pull.distanceFraction.coerceIn(0f, 1.4f)
            translationY = d * 46.dp.toPx() - 34.dp.toPx()
            alpha = d.coerceAtMost(1f)
        }.size(34.dp).background(ink.raised, androidx.compose.foundation.shape.CircleShape), Alignment.Center) { Turning(18.dp, ink.ink2) }
    }) { if (fold == null) content() else Box(Modifier.fillMaxSize().nestedScroll(fold.scroll)) { content() } }
}

/** The room's button was pressed while you're in it. */
@Composable
fun Again(entry: Entry, does: suspend () -> Unit) {
    var seen by remember { mutableStateOf(Nav.again.second) }
    val now = Nav.again
    LaunchedEffect(now) {
        if (now.second != seen && now.first == entry.id) does()
        seen = now.second
    }
}

/** Near the list's end: time for the next slice. */
@Composable
fun More(state: LazyListState, ahead: Int = 6, does: () -> Unit) = LaunchedEffect(state) {
    snapshotFlow { state.layoutInfo.let { l -> (l.visibleItemsInfo.lastOrNull()?.index ?: 0) >= l.totalItemsCount - ahead && l.totalItemsCount > 0 } to state.layoutInfo.totalItemsCount }
        .distinctUntilChanged().filter { it.first }.collect { does() }
}

// ── a page further in ───────────────────────────────────────────────────────

/** Back, the page's title, and what can be done with it. Over a picture it's clear until you scroll. */
@Composable
fun TopBar(title: String, shown: Float = 1f, modifier: Modifier = Modifier, over: Boolean = false, back: () -> Unit = { Nav.back() }, actions: @Composable RowScope.() -> Unit = {}) {
    val c = ink
    val light = over && shown < 0.6f
    if (over) Window.LightBars(light)
    Column(modifier.fillMaxWidth().drawBehind { drawRect(c.bg.copy(alpha = shown.coerceIn(0f, 1f))) }) {
        Row(Modifier.statusBarsPadding().fillMaxWidth().height(54.dp).padding(horizontal = 6.dp), Arrangement.spacedBy(2.dp), Alignment.CenterVertically) {
            Clear(light) { RoundButton(R.drawable.ic_arrow_left, "Back", tint = if (light) Color.White else c.ink, does = back) }
            Title(title, Type.strong, modifier = Modifier.weight(1f).padding(horizontal = 6.dp).graphicsLayer { alpha = ((shown - 0.5f) * 2).coerceIn(0f, 1f) }, lines = 1)
            actions()
        }
        Box(Modifier.fillMaxWidth().height(1.dp).drawBehind { drawRect(c.rule.copy(alpha = c.rule.alpha * shown.coerceIn(0f, 1f))) })
    }
}

/** A dark round behind a button that's over a picture. */
@Composable
fun Clear(on: Boolean, content: @Composable () -> Unit) = Box(if (on) Modifier.background(Color(0x66000000), androidx.compose.foundation.shape.CircleShape) else Modifier) { content() }

/** A picture at a page's top: it goes over into the paper from `from` of its height down. */
fun Modifier.melt(from: Float = 0.5f, to: Float = 1f) = graphicsLayer { compositingStrategy = androidx.compose.ui.graphics.CompositingStrategy.Offscreen }.drawWithContent {
    drawContent()
    drawRect(androidx.compose.ui.graphics.Brush.verticalGradient(from to Color.Black, to to Color.Transparent), blendMode = androidx.compose.ui.graphics.BlendMode.DstIn)
}

/** A page's tabs, that stay under its bar once they'd go past it. `at` is their own place in the list, where `tabs` stands too. */
@Composable
fun BoxScope.Held(state: LazyListState, at: Int, tabs: List<Tab>, on: Int, does: (Int) -> Unit) {
    val scope = rememberCoroutineScope()
    val status = statusHeight()
    val bar = with(LocalDensity.current) { (status + 54.dp).roundToPx() }
    val held by remember(state, at, bar) { derivedStateOf { state.firstVisibleItemIndex > at || (state.layoutInfo.visibleItemsInfo.firstOrNull { it.index == at }?.offset ?: Int.MAX_VALUE) < bar } }
    if (held) Tabs(tabs, on, modifier = Modifier.align(Alignment.TopStart).padding(top = status + 54.dp).background(ink.bg)) {
        does(it)
        scope.launch { state.scrollToItem(at, -bar) }
    }
}

/** How far a page's first item has scrolled under the bar: 0 at the top, 1 once `over` has gone. */
@Composable
fun scrolled(state: LazyListState, over: Dp = 60.dp, from: Dp = 0.dp): Float {
    val d = LocalDensity.current
    val v by remember(state, over, from) {
        derivedStateOf {
            if (state.firstVisibleItemIndex > 0) 1f
            else with(d) { ((state.firstVisibleItemScrollOffset - from.toPx()) / over.toPx()).coerceIn(0f, 1f) }
        }
    }
    return v
}

/** A plain page further in: the bar, and what's under it. */
@Composable
fun Page(title: String, modifier: Modifier = Modifier, actions: @Composable RowScope.() -> Unit = {}, content: @Composable () -> Unit) = Column(modifier.fillMaxSize()) {
    TopBar(title, actions = actions)
    Box(Modifier.weight(1f).fillMaxWidth().imePadding()) { content() }
}

@Composable
fun statusHeight(): Dp = WindowInsets.statusBars.asPaddingValues().calculateTopPadding()
