// The window: the page you're on, the bar at its foot, what plays above the bar, and
// what lies over everything.
package tubcal.ui

import androidx.activity.compose.PredictiveBackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.ContentTransform
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.SizeTransform
import androidx.compose.animation.core.SeekableTransitionState
import androidx.compose.animation.core.animate
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.rememberTransition
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.slideOutVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import java.util.concurrent.CancellationException
import kotlinx.coroutines.launch
import tubcal.R
import tubcal.core.Catalogue
import tubcal.core.Entry
import tubcal.core.Fmt
import tubcal.core.Modules
import tubcal.core.Nav
import tubcal.core.Prefs
import tubcal.core.Say
import tubcal.pages.Chooser
import tubcal.pages.OwnPage

@Composable
fun Shell() {
    if (!Prefs.chosen && Modules.here.isEmpty()) {
        Box(Modifier.fillMaxSize().paper()) {
            Chooser(first = true)
            Line(Modifier.align(Alignment.BottomCenter).navigationBarsPadding().padding(16.dp))
        }
        return
    }
    var rooms by remember { mutableStateOf(false) }
    Box(Modifier.fillMaxSize().paper()) {
        val top = Nav.top
        val full = Modules.ofPage(top.page)?.full(top) == true
        val covered = Viewer.open || Modules.all.any { it.over && it.covers }
        // held wide, the camera and Android's buttons are at the sides
        val sides = Modifier.windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal))
        Column(Modifier.fillMaxSize()) {
            Box(Modifier.weight(1f).fillMaxWidth().then(if (full) Modifier else sides)) {
                Host(!covered)
                if (!covered) Line(Modifier.align(Alignment.BottomCenter).then(if (full) Modifier.windowInsetsPadding(WindowInsets.navigationBars.union(WindowInsets.ime)) else Modifier).padding(horizontal = 16.dp, vertical = 12.dp).padding(bottom = Window.foot))
            }
            // while you type, the keyboard has the bar's place
            AnimatedVisibility(!full && !typing(), enter = expandVertically(Calm.easy()) + fadeIn(), exit = shrinkVertically(Calm.quick()) + fadeOut(tween(80))) {
                Column(Modifier.background(ink.side).then(sides)) {
                    Modules.all.forEach { m -> if (m.strip) key(m.id) { m.Strip() } }
                    Bar { rooms = true }
                }
            }
        }
        Modules.all.forEach { m -> key(m.id) { if (m.over) m.Over() } }
        ViewerPage()
        if (covered) Line(Modifier.align(Alignment.BottomCenter).navigationBarsPadding().padding(horizontal = 16.dp, vertical = 12.dp))
    }
    if (rooms) RoomsSheet { rooms = false }
}

@OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)
@Composable
private fun typing() = WindowInsets.isImeVisible

// ── the page ────────────────────────────────────────────────────────────────

@Composable
private fun Host(mine: Boolean) {
    val holder = rememberSaveableStateHolder()
    val top = Nav.top
    val before = Nav.before
    val state = remember { SeekableTransitionState(top) }
    var pulling by remember { mutableStateOf(false) }
    val still = LocalStill.current

    PredictiveBackHandler(mine && before != null) { pull ->
        try {
            pull.collect {
                pulling = true
                if (before != null) state.seekTo(it.progress * 0.6f, before)
            }
            pulling = false
            Nav.back()
        } catch (_: CancellationException) {
            pulling = false
        }
    }
    LaunchedEffect(top.id, pulling) {
        if (pulling) return@LaunchedEffect
        if (still) state.snapTo(top)
        else if (state.currentState.id != top.id) state.animateTo(top)
        else if (state.targetState.id != top.id) {
            // let go halfway: it comes back
            animate(state.fraction, 0f, animationSpec = tween(180)) { v, _ -> this@LaunchedEffect.launch { if (v > 0f) state.seekTo(v) else state.snapTo(top) } }
        }
    }
    val t = rememberTransition(state, "page")
    t.AnimatedContent(
        Modifier.fillMaxSize(),
        transitionSpec = { (step(pulling || !Nav.forward, Nav.across && !pulling) using SizeTransform(clip = false)).apply { targetContentZIndex = if (pulling || !Nav.forward) -1f else 1f } },
        contentKey = Entry::id,
    ) { e ->
        holder.SaveableStateProvider(e.id) {
            Box(Modifier.fillMaxSize().paper()) {
                val m = Modules.ofPage(e.page)
                if (m != null) m.Page(e) else OwnPage(e)
            }
        }
    }
}

/** On and in: the new page comes over from the right a little way. Between rooms, one fades into the other. */
private fun step(back: Boolean, across: Boolean): ContentTransform {
    val t = tween<Float>(Calm.EASY, easing = Calm.ease)
    return when {
        across -> (fadeIn(tween(200, 60)) + scaleIn(tween(Calm.EASY, 60, Calm.ease), 0.985f)) togetherWith fadeOut(tween(90))
        back -> (EnterTransition.None + fadeIn(tween(1))) togetherWith (slideOutHorizontally(tween(Calm.EASY, easing = Calm.ease)) { it / 3 } + fadeOut(tween(200)))
        else -> (slideInHorizontally(tween(340, easing = Calm.ease)) { it / 5 } + fadeIn(t)) togetherWith (ExitTransition.None + fadeOut(tween(300, 40)))
    }
}

// ── the bar ─────────────────────────────────────────────────────────────────

/** The sky's hour: Today's mark. */
fun hourIcon(): Int = when (Fmt.partOfDay()) {
    "Morning" -> R.drawable.ic_sunrise
    "Afternoon" -> R.drawable.ic_sun
    "Evening" -> R.drawable.ic_sunset
    else -> R.drawable.ic_moon_star
}

@Composable
private fun Bar(more: () -> Unit) {
    val c = ink
    val bar = Modules.bar
    val room = Nav.room
    // a room that isn't on the bar shows itself in the last place while you're in it
    val guest = Catalogue.of(room)?.takeIf { g -> bar.none { it.id == g.id } }
    val at = when {
        room == Nav.TODAY -> 0
        guest != null -> bar.size + 1
        else -> bar.indexOfFirst { it.id == room } + 1
    }
    Column(Modifier.fillMaxWidth().background(c.side)) {
        Rule()
        BoxWithConstraints(Modifier.fillMaxWidth().navigationBarsPadding().height(62.dp)) {
            val slot = maxWidth / (bar.size + 2)
            val x by animateDpAsState(slot * at + slot / 2 - 11.dp, Calm.easy(), label = "stroke")
            Box(Modifier.offset { IntOffset(x.roundToPx(), 0) }.size(22.dp, 2.5.dp).background(c.ink, RoundedCornerShape(bottomStart = 3.dp, bottomEnd = 3.dp)))
            Row(Modifier.fillMaxSize()) {
                Slot("Today", hourIcon(), at == 0, "", Modifier.weight(1f)) { Nav.go(Nav.TODAY) }
                bar.forEachIndexed { i, r -> Slot(r.short, r.icon, at == i + 1, Modules.find(r.id)?.note.orEmpty(), Modifier.weight(1f)) { Nav.go(r.id) } }
                val waits = Modules.rooms.any { r -> bar.none { it.id == r.id } && r.id != guest?.id && Modules.find(r.id)?.note?.isNotEmpty() == true }
                Slot(guest?.short ?: "Rooms", guest?.icon ?: R.drawable.ic_layout_grid, guest != null, if (guest != null) Modules.find(guest.id)?.note ?: "" else if (waits) "·" else "", Modifier.weight(1f), more)
            }
        }
    }
}

@Composable
private fun Slot(name: String, icon: Int, on: Boolean, note: String, modifier: Modifier, does: () -> Unit) = Box(modifier.fillMaxHeight().press(RoundedCornerShape(Round.l), role = Role.Tab, does = does), Alignment.Center) {
    val tint = if (on) ink.ink else ink.ink3
    Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(5.dp)) {
        Box {
            Glyph(icon, 22.dp, tint)
            if (note == "·") Dot(modifier = Modifier.align(Alignment.TopEnd).offset(4.dp, (-2).dp))
            else if (note.isNotEmpty()) Box(Modifier.align(Alignment.TopEnd).offset(15.dp, (-7).dp).background(ink.side, CircleShape).padding(1.dp)) { Pill(note) }
        }
        Text(name, color = tint, style = Type.tiny.copy(fontWeight = if (on) FontWeight.W600 else FontWeight.W500), maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

/** A word on what just happened, over the page's foot. */
@Composable
private fun Line(modifier: Modifier) {
    val now = Say.line
    var last by remember { mutableStateOf(now) }
    if (now != null) last = now
    AnimatedVisibility(now != null, modifier, enter = slideInVertically(Calm.easy()) { it / 2 } + fadeIn(), exit = fadeOut()) {
        val l = last ?: return@AnimatedVisibility
        val shape = RoundedCornerShape(14.dp)
        Row(
            Modifier.widthIn(max = 520.dp).clip(shape).background(ink.paper).padding(start = 18.dp, end = if (l.does != null) 6.dp else 18.dp, top = 6.dp, bottom = 6.dp).semantics { liveRegion = LiveRegionMode.Polite },
            Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
        ) {
            if (l.bad) Glyph(R.drawable.ic_triangle_alert, 17.dp, if (ink.dark) Day.shu else Evening.shu)
            Text(l.text, Modifier.weight(1f, false).padding(vertical = 9.dp), ink.paperInk, style = Type.small.copy(fontWeight = FontWeight.W500), maxLines = 4)
            if (l.does != null) Button(l.action, small = true, kind = Kind.Quiet, inverted = true) {
                l.does.invoke()
                Say.gone()
            }
        }
    }
}
