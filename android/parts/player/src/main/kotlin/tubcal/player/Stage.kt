// Where it's watched. The picture is one surface all along: it slides between the
// strip over the bar and the top of its page, and fills the screen when it's held
// sideways, without starting anew.
package tubcal.player

import android.content.pm.ActivityInfo
import android.content.res.Configuration
import android.view.OrientationEventListener
import androidx.activity.compose.BackHandler
import androidx.annotation.OptIn
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.windowInsetsBottomHeight
import androidx.compose.foundation.layout.tappableElement
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.media3.common.util.UnstableApi
import androidx.media3.ui.compose.PlayerSurface
import kotlin.math.roundToInt
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import tubcal.R
import tubcal.core.Core
import tubcal.ui.Calm
import tubcal.ui.LocalStill
import tubcal.ui.Picture
import tubcal.ui.RoundButton
import tubcal.ui.Round
import tubcal.ui.Rule
import tubcal.ui.TubcalTheme
import tubcal.ui.Type
import tubcal.ui.Window
import tubcal.ui.ink
import tubcal.ui.paper
import tubcal.ui.press
import tubcal.ui.statusHeight
import tubcal.ui.Stage as Dark

object Stage {
    /** The buttons over the picture are showing. */
    var buttons by mutableStateOf(false)
    /** "Skip the opening" is up. */
    internal var cue by mutableStateOf(false)
    /** Its page is up. */
    var shown by mutableStateOf(false)
        private set

    /** You asked for the whole screen. */
    var wide by mutableStateOf(false)

    /** Seconds until the next one starts. */
    var counting by mutableIntStateOf(0)
        private set
    private var job: Job? = null

    /** Where the strip keeps a place for the picture. */
    internal var slot by mutableStateOf<Rect?>(null)

    /** Where the picture is, for Android to start from when it goes into a corner. */
    internal var at by mutableStateOf<android.graphics.Rect?>(null)

    fun open() {
        shown = true
    }

    fun down() {
        shown = false
        wide = false
    }

    internal fun closed() {
        stay()
        down()
    }

    /** The next one, unless you'd rather not. */
    internal fun count() {
        job?.cancel()
        job = Core.scope.launch {
            for (n in 8 downTo 1) {
                counting = n
                delay(1000)
            }
            counting = 0
            Engine.goNext()
        }
    }

    fun stay() {
        job?.cancel()
        counting = 0
    }
}

@Composable
internal fun Theatre() {
    val p = Engine.now ?: return
    if (p.sound) {
        BackHandler(Stage.shown) { Stage.down() }
        val still = LocalStill.current
        AnimatedVisibility(
            Stage.shown, Modifier.fillMaxSize(),
            enter = if (still) fadeIn(tween(0)) else slideInVertically(tween(Calm.SLOW, easing = Calm.ease)) { it } + fadeIn(tween(200)),
            exit = if (still) fadeOut(tween(0)) else slideOutVertically(tween(320, easing = Calm.ease)) { it } + fadeOut(tween(300)),
        ) { Box(Modifier.fillMaxSize().paper().press { }) { p.Below() } }
        return
    }
    Film(p)
}

private fun mix(a: Float, b: Float, t: Float) = a + (b - a) * t

@OptIn(UnstableApi::class)
@Composable
private fun Film(p: Play) = BoxWithConstraints(Modifier.fillMaxSize()) {
    val w = constraints.maxWidth.toFloat()
    val h = constraints.maxHeight.toFloat()
    val density = LocalDensity.current
    val still = LocalStill.current
    val scope = rememberCoroutineScope()
    val top = with(density) { statusHeight().toPx() }
    val up = remember { Animatable(0f) }
    val sideways = LocalConfiguration.current.let { it.orientation == Configuration.ORIENTATION_LANDSCAPE && it.smallestScreenWidthDp < 600 }
    val whole = Stage.shown && (Stage.wide || sideways)
    val small = Window.small
    val high = if (Engine.shape < 1f) minOf(w / Engine.shape, h * 0.62f) else minOf(w / maxOf(Engine.shape, 1.6f), h * 0.5f)

    LaunchedEffect(Stage.shown, whole) { if (still) up.snapTo(if (Stage.shown) 1f else 0f) else up.animateTo(if (Stage.shown) 1f else 0f, tween(if (Stage.shown) 420 else 340, easing = Calm.ease)) }
    BackHandler(Stage.shown) { if (whole) leaveWhole() else Stage.down() }
    Turned(whole)

    // the page under the picture
    val some by remember { derivedStateOf { up.value > 0f } }
    val most by remember { derivedStateOf { up.value > 0.5f } }
    if (!small && !whole && (Stage.shown || some)) {
        Window.LightBars(most, foot = true)
        Box(Modifier.fillMaxSize().graphicsLayer {
            translationY = (1f - up.value) * (Stage.slot?.top ?: h)
            alpha = (up.value * 4f).coerceAtMost(1f)
        }.background(Dark.back)) {
            TubcalTheme(true, still) {
                Column(Modifier.fillMaxSize()) {
                    Spacer(Modifier.height(with(density) { (top + high).toDp() }))
                    Box(Modifier.weight(1f).fillMaxWidth().background(Dark.back).press { }) {
                        p.Below()
                        // Android's three buttons, where there are any, need something behind them
                        Box(Modifier.align(Alignment.BottomCenter).fillMaxWidth().background(Dark.back.copy(alpha = 0.94f)).windowInsetsBottomHeight(WindowInsets.tappableElement))
                    }
                }
            }
        }
    }
    if (whole || small) {
        Window.LightBars(foot = true)
        Box(Modifier.fillMaxSize().background(Color.Black))
    }

    val slot = Stage.slot
    if (Stage.shown || some || slot != null || small) Box(
        Modifier.layout { m, c ->
            val t = up.value
            val r = when {
                whole || small -> Rect(0f, 0f, w, h)
                else -> {
                    val s = slot ?: Rect(0f, h, w * 0.3f, h + w * 0.3f / 1.78f)
                    Rect(mix(s.left, 0f, t), mix(s.top, top, t), mix(s.right, w, t), mix(s.bottom, top + high, t))
                }
            }
            val q = m.measure(Constraints.fixed(r.width.roundToInt().coerceAtLeast(1), r.height.roundToInt().coerceAtLeast(1)))
            layout(c.maxWidth, c.maxHeight) { q.place(r.left.roundToInt(), r.top.roundToInt()) }
        }.onGloballyPositioned { x -> x.boundsInRoot().let { Stage.at = android.graphics.Rect(it.left.roundToInt(), it.top.roundToInt(), it.right.roundToInt(), it.bottom.roundToInt()) } },
        Alignment.Center,
    ) {
        Box(Modifier.fillMaxSize().background(Color.Black))
        var fill by remember(p.id) { mutableStateOf(false) }
        PlayerSurface(Engine.exo, Modifier.layout { m, c ->
            // the whole picture, or, pinched open, the whole screen
            val box = c.maxWidth.toFloat() / c.maxHeight
            val s = Engine.shape
            val byHeight = (s < box) != (fill && whole)
            val pw = if (byHeight) c.maxHeight * s else c.maxWidth.toFloat()
            val ph = if (byHeight) c.maxHeight.toFloat() else c.maxWidth / s
            val q = m.measure(Constraints.fixed(pw.roundToInt().coerceAtLeast(1), ph.roundToInt().coerceAtLeast(1)))
            layout(c.maxWidth, c.maxHeight) { q.place((c.maxWidth - q.width) / 2, (c.maxHeight - q.height) / 2) }
        })
        if (Engine.stream == null || Engine.duration <= 0 && Engine.waiting) p.picture?.let { Picture(it, Modifier.fillMaxSize().graphicsLayer { alpha = 0.55f }, RoundedCornerShape(0.dp)) }
        if (!small) Cues(whole, Modifier.fillMaxSize().graphicsLayer { alpha = if (up.value > 0.9f) 1f else 0f })
        if (Stage.shown && !small) TubcalTheme(true, still) {
            Controls(
                p, whole, Modifier.fillMaxSize(), fill = { fill = it },
                // as far as the finger went: the way from its place up here to the strip's
                pulled = { d -> scope.launch { up.snapTo((up.value - d / ((slot?.top ?: h) - top).coerceAtLeast(1f)).coerceIn(0f, 1f)) } },
                // a flick, or a fifth of the way, unless you were pushing it back up
                letGo = { v ->
                    if (v > 900 || up.value < 0.8f && v > -900) Stage.down()
                    else scope.launch { up.animateTo(1f, tween(220, easing = Calm.ease)) }
                },
            )
        }
    }
}

/** Out of the whole screen, to its page. */
internal fun leaveWhole() {
    Stage.wide = false
    if (Engine.shape >= 1f) Window.hold(ActivityInfo.SCREEN_ORIENTATION_SENSOR_PORTRAIT)
}

/** Holds the screen the way the picture wants while you asked for it, and lets go once the phone is held so. */
@Composable
private fun Turned(whole: Boolean) {
    val context = LocalContext.current
    LaunchedEffect(Stage.wide) { if (Stage.wide && Engine.shape >= 1f) Window.hold(ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE) }
    LaunchedEffect(whole) { Window.hideBars(whole) }
    LaunchedEffect(Engine.paused, Stage.shown) { Window.stayAwake(!Engine.paused && Stage.shown) }
    DisposableEffect(Unit) {
        val ear = object : OrientationEventListener(context) {
            override fun onOrientationChanged(o: Int) {
                if (o < 0 || android.provider.Settings.System.getInt(context.contentResolver, android.provider.Settings.System.ACCELEROMETER_ROTATION, 0) == 0) return
                val flat = o in 60..120 || o in 240..300
                val upright = o < 25 || o > 335
                if (Stage.wide && flat && Engine.shape >= 1f) {
                    // held sideways: turning it back leaves the whole screen
                    Stage.wide = false
                    Window.hold()
                } else if (!Stage.wide && upright) Window.hold()
            }
        }
        if (ear.canDetectOrientation()) ear.enable()
        onDispose {
            ear.disable()
            Window.hold()
            Window.hideBars(false)
            Window.stayAwake(false)
        }
    }
    LaunchedEffect(Stage.shown) { if (!Stage.shown) Window.hold() }
}

// ── over the bar ────────────────────────────────────────────────────────────

@Composable
internal fun StripLine() {
    val p = Engine.now ?: return
    val c = ink
    DisposableEffect(Unit) { onDispose { Stage.slot = null } }
    Column(Modifier.fillMaxWidth().background(c.panel)) {
        Rule()
        Box(Modifier.fillMaxWidth().height(2.dp).drawBehind { if (Engine.duration > 0) drawRect(c.ink3, size = Size((size.width * Engine.position / Engine.duration).toFloat(), size.height)) })
        Row(Modifier.fillMaxWidth().height(58.dp).press(label = "Open the player") { Stage.open() }, verticalAlignment = Alignment.CenterVertically) {
            if (p.sound) Picture(p.picture, Modifier.padding(start = 10.dp).size(42.dp), RoundedCornerShape(Round.s))
            else {
                if (Stage.slot != null) LaunchedEffect(p.id) { }
                Box(Modifier.fillMaxHeight().aspectRatio(16f / 9f).onGloballyPositioned { Stage.slot = it.boundsInRoot() })
            }
            Column(Modifier.weight(1f).padding(horizontal = 13.dp), Arrangement.spacedBy(1.dp)) {
                Text(p.title, style = Type.small.copy(fontWeight = FontWeight.W600), maxLines = 1, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis)
                Text(Engine.trouble ?: p.by, color = if (Engine.trouble != null) c.shu else c.ink3, style = Type.tiny, maxLines = 1, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis)
            }
            RoundButton(if (Engine.over) R.drawable.ic_rotate_ccw else if (Engine.paused) R.drawable.ic_play_fill else R.drawable.ic_pause_fill, Engine.does, tint = c.ink) { Engine.toggle() }
            RoundButton(R.drawable.ic_x, "Stop", glyph = 18.dp) { Engine.close() }
            Spacer(Modifier.width(6.dp))
        }
    }
}
