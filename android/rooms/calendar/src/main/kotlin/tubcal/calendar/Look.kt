// What every page of the calendar draws with: the calendars' colours, the month's
// painted leaf, a ring to tick, a line of a list.
package tubcal.calendar

import android.graphics.BitmapFactory
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import tubcal.R
import tubcal.core.Core
import tubcal.ui.*

// ── the twelve colours, as the desktop has them (modules/calendar/ui/tints.slint) ──

/** `mark` for a line or a dot, `fill` behind words and `more` when it's chosen, `ink` the words on them. */
internal class Tint(val mark: Color, val fill: Color, val more: Color, val ink: Color)

private fun tints(mark: String, fill: String, more: String, inks: String): List<Tint> {
    fun of(s: String) = s.split(' ').map { Color(0xFF000000 or it.toLong(16)) }
    val (a, b, c, d) = listOf(of(mark), of(fill), of(more), of(inks))
    return a.indices.map { Tint(a[it], b[it], c[it], d[it]) }
}

private val evening = tints(
    "7aa1d2 8fa96c e87c5e c69537 a594ca 6cae9c d57fa7 d9884d 6ba8c5 bf947a 8f96e6 a19e98",
    "2b3340 2f352b 412b27 3a311a 33313e 273635 3d2c37 3e2e23 27353d 39312e 2f3144 333334",
    "334052 3a4330 56332b 4c3c16 413c50 2d4441 503544 523725 2d424e 493c35 3a3c59 3f3f3f",
    "bfd7f4 c9dab5 ffc0ae ecce9e d8cef0 b7dcd1 f7c1d8 f9c7a6 b6d9ea e9cebe cad0ff d6d4d0",
)
private val day = tints(
    "5177a5 667e43 b85034 9a6a00 7b6a9e 418372 a7557c ab5d1e 407d99 926a51 666bb8 77746f",
    "cfd5d9 d4d6c2 e7ccbf e0d2b0 d9d2d8 cbd7cd e3cdd0 e4cfba cbd6d6 ded2c5 d4d2de d8d4cc",
    "bec9d4 c5ccb1 e3bbab d8c495 cdc4d2 b8cdc2 ddbdc6 dfc0a4 b8cbd0 d6c4b6 c6c5dc ccc8c1",
    "25384f 2f3c1e 592516 4a3200 3b334d 1d3e36 52283c 522b0c 1c3b49 473326 31335a 393835",
)

internal val tintNames = listOf("Indigo", "Moss", "Vermilion", "Yamabuki", "Wisteria", "Celadon", "Plum", "Persimmon", "Sky", "Chestnut", "Kikyō", "Ash")

@Composable
@ReadOnlyComposable
internal fun tint(n: Int): Tint = (if (ink.dark) evening else day)[n.coerceIn(1, 12) - 1]

// ── the month's leaf ────────────────────────────────────────────────────────

/** The last few months' pictures: the ink, and the one red thing in it. */
private object Leaves {
    private val all = object : LinkedHashMap<Int, Pair<ImageBitmap, ImageBitmap>>(6, 0.75f, true) {
        override fun removeEldestEntry(e: MutableMap.MutableEntry<Int, Pair<ImageBitmap, ImageBitmap>>?) = size > 4
    }

    @Synchronized fun here(n: Int) = all[n]

    suspend fun of(n: Int): Pair<ImageBitmap, ImageBitmap> = here(n) ?: withContext(Dispatchers.IO) {
        fun read(part: String) = Core.app.assets.open("m%02d-$part.png".format(java.util.Locale.ROOT, n)).use { BitmapFactory.decodeStream(it)!!.asImageBitmap() }
        (read("ink") to read("red")).also { synchronized(this@Leaves) { all[n] = it } }
    }
}

/** What the month has: pine and berries in January, a stone lantern in December. Its left is empty, for words. */
@Composable
internal fun Art(month: Int, modifier: Modifier = Modifier, strength: Float = 1f) {
    val got by produceState(Leaves.here(month), month) { value = Leaves.of(month) }
    // it comes up out of the paper
    val dry by animateFloatAsState(if (got == null) 0f else 1f, Calm.slow(), label = "leaf")
    val c = ink
    Box(modifier.graphicsLayer { alpha = dry * strength }) {
        got?.let { (black, red) ->
            Image(black, null, Modifier.fillMaxSize(), Alignment.CenterEnd, ContentScale.Fit, if (c.dark) 0.78f else 0.9f, ColorFilter.tint(c.ink))
            Image(red, null, Modifier.fillMaxSize(), Alignment.CenterEnd, ContentScale.Fit, 0.92f, ColorFilter.tint(c.shu))
        }
    }
}

// ── small things ────────────────────────────────────────────────────────────

/** A day's number. Today's stands in a brushed ring. */
@Composable
internal fun Number(number: String, today: Boolean, color: Color, size: Dp = 34.dp, modifier: Modifier = Modifier) = Box(modifier.size(size), Alignment.Center) {
    if (today) Glyph(R.drawable.ic_enso, size, ink.shu)
    Text(number, color = color, style = Type.h3.copy(fontSize = (size.value * if (today) 0.5f else 0.6f).sp, lineHeight = (size.value * 0.7f).sp), maxLines = 1, softWrap = false)
}

/** Done, or not yet. */
@Composable
internal fun TickRing(on: Boolean, n: Int, modifier: Modifier = Modifier, does: () -> Unit) {
    val c = tint(n)
    Box(modifier.size(44.dp).press(CircleShape, role = Role.Checkbox, does = does).semantics { contentDescription = "Done"; stateDescription = if (on) "Ticked" else "Not ticked" }, Alignment.Center) {
        Box(Modifier.size(21.dp).background(if (on) c.mark else Color.Transparent, CircleShape).border(1.5.dp, c.mark, CircleShape), Alignment.Center) {
            if (on) Glyph(R.drawable.ic_check, 13.dp, ink.bg)
        }
    }
}

/** The colours to choose from. With `plain`, the calendar's own comes first, as 0. */
@OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)
@Composable
internal fun Palette(on: Int, plain: Boolean = false, calendar: Int = 1, modifier: Modifier = Modifier, does: (Int) -> Unit) = androidx.compose.foundation.layout.FlowRow(modifier) {
    for (n in (if (plain) 0 else 1)..12) Box(
        Modifier.size(44.dp).press(CircleShape, role = Role.RadioButton) { does(n) }.semantics { contentDescription = if (n == 0) "The calendar's colour" else tintNames[n - 1]; stateDescription = if (n == on) "Chosen" else "" },
        Alignment.Center,
    ) {
        if (n == on) Box(Modifier.size(32.dp).border(1.dp, ink.ink3, CircleShape))
        Box(Modifier.size(22.dp).background(tint(if (n == 0) calendar else n).mark, CircleShape), Alignment.Center) {
            if (n == 0) Box(Modifier.size(12.dp).background(ink.panel, CircleShape)) else if (n == on) Glyph(R.drawable.ic_check, 13.dp, ink.bg)
        }
    }
}

/** An event or a task in a list: its hours and place under its name. */
@Composable
internal fun SlipRow(s: Slip, modifier: Modifier = Modifier) = Row(
    modifier.fillMaxWidth().press(RoundedCornerShape(Round.m), long = { Desk.menu(s.id) }) { Desk.open(s.id) }.heightIn(min = 52.dp).height(IntrinsicSize.Min).padding(start = if (s.task) 0.dp else 10.dp, end = 10.dp)
        .graphicsLayer { alpha = if (s.past) 0.62f else 1f },
    Arrangement.spacedBy(if (s.task) 2.dp else 12.dp), Alignment.CenterVertically,
) {
    val c = tint(s.tint)
    if (s.task) TickRing(s.done, s.tint) { Desk.does("tick", s.id) }
    else Box(Modifier.padding(vertical = 8.dp).width(3.dp).fillMaxHeight().background(c.mark.copy(alpha = if (s.look == 0) 1f else 0.45f), CircleShape))
    Column(Modifier.weight(1f).padding(vertical = 7.dp), Arrangement.spacedBy(1.dp)) {
        val off = s.look == 3 || s.done
        Text(s.title, color = if (off) ink.ink3 else ink.ink, style = Type.body.copy(fontWeight = FontWeight.W500, textDecoration = if (off) TextDecoration.LineThrough else null), maxLines = 2, overflow = TextOverflow.Ellipsis)
        Facts(s.hours, s.place)
    }
    if (s.trouble) Glyph(R.drawable.ic_triangle_alert, 15.dp, ink.shu, label = "Didn't go through")
    if (s.call) Glyph(R.drawable.ic_video, 15.dp, ink.ink3, label = "With a call")
    if (s.repeats) Glyph(R.drawable.ic_repeat, 13.dp, ink.ink4, label = "Repeats")
}

// ── what's typed ────────────────────────────────────────────────────────────

/**
 * A field whose words Rust has too. What's typed is here at once; what comes back is only
 * taken when it's something else than what was sent.
 */
internal class Typed(first: String, private val tell: (String) -> Unit) {
    var text by mutableStateOf(first)
        private set
    private val sent = ArrayDeque<String>()

    fun type(t: String) {
        text = t
        sent.addLast(t)
        if (sent.size > 80) sent.removeFirst()
        tell(t)
    }

    fun heard(t: String) {
        val i = sent.indexOf(t)
        if (i >= 0) return repeat(i + 1) { sent.removeFirst() }
        sent.clear()
        text = t
    }
}

@Composable
internal fun typed(said: String, tell: (String) -> Unit): Typed {
    val t = remember { Typed(said, tell) }
    LaunchedEffect(said) { t.heard(said) }
    return t
}

internal fun Modifier.ring(c: Color) = border(1.5.dp, c, RoundedCornerShape(Round.s))

internal fun androidx.compose.ui.semantics.SemanticsPropertyReceiver.stateDescriptionOf(on: Boolean) {
    stateDescription = if (on) "Shown" else "Hidden"
}
