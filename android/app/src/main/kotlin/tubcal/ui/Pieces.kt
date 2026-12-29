// The small pieces every page is made of.
package tubcal.ui

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.ImageShader
import androidx.compose.ui.graphics.ShaderBrush
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.TileMode
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.imageResource
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import coil3.compose.AsyncImage
import coil3.request.ImageRequest
import coil3.request.crossfade
import kotlin.math.PI
import kotlin.math.sin
import tubcal.R

// ── words ───────────────────────────────────────────────────────────────────

/** Words, in one line unless told otherwise. */
@Composable
fun Words(
    text: String, style: TextStyle = Type.body, color: Color = LocalContentColor.current, modifier: Modifier = Modifier,
    lines: Int = Int.MAX_VALUE, align: TextAlign? = null, weight: FontWeight? = null,
) = Text(text, modifier, color, style = style, maxLines = lines, overflow = TextOverflow.Ellipsis, textAlign = align, fontWeight = weight)

/** A thing's title: in the serif, or the phone's own when it's Japanese. */
@Composable
fun Title(text: String, style: TextStyle = Type.title, color: Color = LocalContentColor.current, modifier: Modifier = Modifier, lines: Int = 2, align: TextAlign? = null) {
    val cjk = remember(text) { Face.cjk(text) }
    val s = if (cjk) style.copy(fontFamily = if (style.fontFamily == Face.sans) Face.sans else Face.serifOf(text), localeList = Face.japanese) else style
    Text(text, modifier, color, style = s, maxLines = lines, overflow = TextOverflow.Ellipsis, textAlign = align)
}

/** A small line in capitals, spaced out: what a thing is, above its name. */
@Composable
fun Kicker(text: String, modifier: Modifier = Modifier, color: Color = ink.ink3, lines: Int = 1) =
    Text(text.uppercase(), modifier, color, style = Type.kicker, maxLines = lines, overflow = TextOverflow.Ellipsis)

/** Facts beside each other, with a small dot between. */
@Composable
fun Facts(vararg facts: String?, modifier: Modifier = Modifier, style: TextStyle = Type.small, color: Color = ink.ink3, lines: Int = 1) {
    val text = facts.filter { !it.isNullOrBlank() }.joinToString("  ·  ")
    if (text.isNotEmpty()) Text(text, modifier, color, style = style, maxLines = lines, overflow = TextOverflow.Ellipsis)
}

@Composable
fun Glyph(icon: Int, size: Dp = 20.dp, tint: Color = LocalContentColor.current, modifier: Modifier = Modifier, label: String? = null) =
    Icon(painterResource(icon), label, modifier.size(size), tint)

/** A count, in a small rounded box. */
@Composable
fun Pill(text: String, modifier: Modifier = Modifier, tint: Color = ink.shu, fill: Color = ink.shuSoft) = Box(
    modifier.defaultMinSize(20.dp, 20.dp).background(fill, CircleShape).padding(horizontal = 6.dp),
    Alignment.Center,
) { Text(text, color = tint, style = Type.tiny.copy(fontWeight = FontWeight.W600), maxLines = 1) }

@Composable
fun Dot(tint: Color = ink.shu, modifier: Modifier = Modifier, size: Dp = 6.dp) = Box(modifier.size(size).background(tint, CircleShape))

@Composable
fun Rule(modifier: Modifier = Modifier, color: Color = ink.rule) = Box(modifier.fillMaxWidth().height(1.dp).background(color))

// ── paper ───────────────────────────────────────────────────────────────────

/** The page's own ground, with the paper's grain in it. */
@Composable
fun Modifier.paper(color: Color = ink.bg): Modifier {
    val grain = imageResource()
    val c = ink
    val brush = remember(grain) { ShaderBrush(ImageShader(grain, TileMode.Repeated, TileMode.Repeated)) }
    return drawBehind {
        drawRect(color)
        drawRect(brush, alpha = c.grainAmount, colorFilter = ColorFilter.tint(c.grain, BlendMode.SrcIn))
    }
}

@Composable
private fun imageResource() = androidx.compose.ui.graphics.ImageBitmap.imageResource(R.drawable.grain)

/** A card: a step above the page. `paper` is the inverted one, for the one that matters. */
@Composable
fun Slip(
    modifier: Modifier = Modifier, paper: Boolean = false, shape: Shape = RoundedCornerShape(Round.l), pad: PaddingValues = PaddingValues(18.dp),
    long: (() -> Unit)? = null, does: (() -> Unit)? = null, content: @Composable ColumnScope.() -> Unit,
) {
    val c = ink
    var m = modifier.clip(shape).background(if (paper) c.paper else c.panel)
    if (!paper) m = m.border(1.dp, c.rule, shape)
    if (does != null) m = m.press(shape, long = long, does = does)
    Column(m.padding(pad)) {
        if (paper) androidx.compose.runtime.CompositionLocalProvider(LocalContentColor provides c.paperInk) { content() } else content()
    }
}

// ── buttons ─────────────────────────────────────────────────────────────────

enum class Kind { Paper, Soft, Line, Quiet, Danger }

/** A button: `Paper` for the one to press first. */
@Composable
fun Button(
    text: String, modifier: Modifier = Modifier, icon: Int? = null, kind: Kind = Kind.Paper, on: Boolean = true, busy: Boolean = false,
    small: Boolean = false, caps: Boolean = kind == Kind.Paper, inverted: Boolean = false, does: () -> Unit,
) {
    val c = ink
    val fill = when (kind) {
        Kind.Paper -> if (!on) c.rule else if (inverted) c.paperInk else c.paper
        Kind.Soft -> c.panel2
        else -> Color.Transparent
    }
    val fg = when {
        !on -> c.ink4
        kind == Kind.Paper -> if (inverted) c.paper else c.paperInk
        kind == Kind.Danger -> c.shu
        inverted -> c.paperInk
        kind == Kind.Quiet -> c.ink2
        else -> c.ink
    }
    val line = when (kind) {
        Kind.Line -> if (inverted) c.paperRule else c.ruleStrong
        Kind.Danger -> c.shu.copy(alpha = 0.45f)
        Kind.Soft -> c.rule
        else -> null
    }
    Row(
        modifier.height(if (small) 38.dp else 48.dp).clip(CircleShape).background(fill)
            .then(if (line != null) Modifier.border(1.dp, line, CircleShape) else Modifier)
            .press(CircleShape, on && !busy, does = does)
            .padding(horizontal = if (small) 15.dp else 22.dp),
        Arrangement.Center, Alignment.CenterVertically,
    ) {
        if (busy) Turning(17.dp, fg) else if (icon != null) Glyph(icon, if (small) 16.dp else 18.dp, fg)
        if ((busy || icon != null) && text.isNotEmpty()) Spacer(Modifier.width(if (small) 7.dp else 10.dp))
        if (text.isNotEmpty()) Text(if (caps) text.uppercase() else text, color = fg, style = if (caps) Type.caps else if (small) Type.small.copy(fontWeight = FontWeight.W600) else Type.strong, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

/** A round button with one icon. The target is never under 44 dp, however it looks. */
@Composable
fun RoundButton(
    icon: Int, label: String, modifier: Modifier = Modifier, size: Dp = 44.dp, glyph: Dp = 20.dp, kind: Kind = Kind.Quiet, on: Boolean = true,
    lit: Boolean = false, tint: Color? = null, long: (() -> Unit)? = null, does: () -> Unit,
) {
    val c = ink
    val fill = when (kind) {
        Kind.Paper -> if (on) c.paper else c.rule
        Kind.Soft -> c.panel2
        else -> if (lit) c.soft else Color.Transparent
    }
    Box(
        modifier.size(size).clip(CircleShape).background(fill)
            .then(if (kind == Kind.Line) Modifier.border(1.dp, c.ruleStrong, CircleShape) else Modifier)
            .press(CircleShape, on, long = long, does = does).semantics { contentDescription = label },
        Alignment.Center,
    ) {
        Glyph(icon, glyph, tint ?: when {
            !on -> c.ink4
            kind == Kind.Paper -> c.paperInk
            lit -> c.ink
            else -> c.ink2
        })
    }
}

/** A choice you can switch on, in a row of them. */
@Composable
fun Chip(text: String, on: Boolean, modifier: Modifier = Modifier, icon: Int? = null, note: String = "", long: (() -> Unit)? = null, does: () -> Unit) {
    val c = ink
    val fill by animateColorAsState(if (on) c.paper else Color.Transparent, Calm.quick(), label = "chip")
    val fg by animateColorAsState(if (on) c.paperInk else c.ink2, Calm.quick(), label = "chip")
    Row(
        modifier.height(36.dp).clip(CircleShape).background(fill).border(1.dp, if (on) c.paper else c.ruleStrong, CircleShape)
            .press(CircleShape, role = Role.Checkbox, long = long, does = does).padding(horizontal = 14.dp),
        Arrangement.spacedBy(7.dp), Alignment.CenterVertically,
    ) {
        if (icon != null) Glyph(icon, 15.dp, fg)
        Text(text, color = fg, style = Type.small.copy(fontWeight = FontWeight.W600), maxLines = 1)
        if (note.isNotEmpty()) Text(note, color = fg.copy(alpha = 0.6f), style = Type.tiny, maxLines = 1)
    }
}

// ── pictures ────────────────────────────────────────────────────────────────

/** Asks the picture's own site for it. Some want to know which page it's on. */
fun picture(context: android.content.Context, url: Any?, referer: String? = null): ImageRequest =
    ImageRequest.Builder(context).data(url).crossfade(Calm.EASY).apply { if (referer != null) extras.set(tubcal.core.Referer, referer) }.build()

/** YouTube's still comes with a black bar above and below: the box is filled by what's between them. */
private object Barred : ContentScale {
    override fun computeScaleFactor(srcSize: androidx.compose.ui.geometry.Size, dstSize: androidx.compose.ui.geometry.Size) =
        maxOf(dstSize.width / srcSize.width, dstSize.height / (srcSize.height * 0.75f)).let { androidx.compose.ui.layout.ScaleFactor(it, it) }
}

/** A picture that fills its box, a quiet block until it's here. */
@Composable
fun Picture(
    url: Any?, modifier: Modifier = Modifier, shape: Shape = RoundedCornerShape(Round.m), fit: ContentScale = ContentScale.Crop, label: String? = null,
    referer: String? = null, align: Alignment = Alignment.Center, ground: Color = ink.sunken, content: (@Composable BoxScope.() -> Unit)? = null,
) {
    val context = LocalContext.current
    Box(modifier.clip(shape).background(ground)) {
        if (url != null && url != "") AsyncImage(remember(url, referer) { picture(context, url, referer) }, label, Modifier.matchParentSize(), contentScale = if (fit == ContentScale.Crop && url is String && url.endsWith("/hqdefault.jpg")) Barred else fit, alignment = align)
        content?.invoke(this)
    }
}

/** A face, or the first letter of a name. */
@Composable
fun Face(url: String?, name: String, size: Dp = 36.dp, modifier: Modifier = Modifier, ring: Color? = null) {
    var here by remember(url) { mutableStateOf(false) }
    val context = LocalContext.current
    Box(modifier.size(size).clip(CircleShape).background(ink.sunken).then(if (ring != null) Modifier.border(1.5.dp, ring, CircleShape) else Modifier), Alignment.Center) {
        if (!here) Text(name.trim().take(1).uppercase().ifEmpty { "·" }, color = ink.ink3, style = Type.h3.copy(fontSize = androidx.compose.ui.unit.TextUnit(size.value * 0.42f, androidx.compose.ui.unit.TextUnitType.Sp)))
        if (!url.isNullOrEmpty()) AsyncImage(remember(url) { picture(context, url) }, name, Modifier.fillMaxSize().clip(CircleShape), contentScale = ContentScale.Crop, onSuccess = { here = true })
    }
}

/** How much of it you've seen. On a picture it's bone on a dark track, whatever the colours. */
@Composable
fun Progress(value: Float, modifier: Modifier = Modifier, tint: Color = Color(0xFFECE7DD), track: Color = Color(0x59000000), height: Dp = 3.dp) =
    Box(modifier.fillMaxWidth().height(height).background(track)) {
        Box(Modifier.fillMaxWidth(value.coerceIn(0.02f, 1f)).height(height).background(tint))
    }

/** Shade at a picture's foot, for words over it. */
fun Modifier.shade(from: Float = 0.35f, to: Color = Color(0xCC000000)) = drawWithCache {
    val b = Brush.verticalGradient(from to Color.Transparent, 1f to to)
    onDrawWithContent { drawContent(); drawRect(b) }
}

// ── waiting, and nothing ────────────────────────────────────────────────────

/** A quiet "working on it": an open ring, turning. */
@Composable
fun Turning(size: Dp = 22.dp, tint: Color = ink.ink3, modifier: Modifier = Modifier) {
    val still = LocalStill.current
    val turn by rememberInfiniteTransition(label = "turning").animateFloat(0f, 360f, infiniteRepeatable(tween(1400, easing = androidx.compose.animation.core.LinearEasing)), label = "turn")
    Canvas(modifier.size(size)) {
        val w = this.size.minDimension * 0.09f
        drawArc(tint, if (still) -60f else turn - 60f, 285f, false, Offset(w, w), Size(this.size.width - 2 * w, this.size.height - 2 * w), style = Stroke(w, cap = StrokeCap.Round))
    }
}

/** Three dots breathing in turn, with a word on what's awaited. */
@Composable
fun Breathing(label: String = "", modifier: Modifier = Modifier, tint: Color = ink.ink3) {
    val still = LocalStill.current
    val t by rememberInfiniteTransition(label = "breath").animateFloat(0f, 1f, infiniteRepeatable(tween(1600, easing = androidx.compose.animation.core.LinearEasing)), label = "t")
    Row(modifier, Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
        repeat(3) { i ->
            Box(Modifier.size(6.dp).graphicsLayer { alpha = if (still) 0.6f else 0.25f + 0.75f * (0.5f + 0.5f * sin(t * 2 * PI.toFloat() - i * 0.87f)) }.background(tint, CircleShape))
        }
        if (label.isNotEmpty()) Text(label, Modifier.padding(start = 8.dp), tint, style = Type.small)
    }
}

/** Where something will be: a soft block that breathes while it loads. */
@Composable
fun Ghost(modifier: Modifier = Modifier, shape: Shape = RoundedCornerShape(Round.m)) {
    val still = LocalStill.current
    val a by rememberInfiniteTransition(label = "ghost").animateFloat(0.45f, 0.8f, infiniteRepeatable(tween(1200), RepeatMode.Reverse), label = "a")
    Box(modifier.graphicsLayer { alpha = if (still) 0.7f else a }.background(ink.sunken, shape))
}

/** Something didn't come: what happened, and a way to ask again. */
@Composable
fun Trouble(message: String, modifier: Modifier = Modifier, action: String = "Try again", does: (() -> Unit)? = null) = Row(
    modifier.fillMaxWidth().background(ink.shuSoft, RoundedCornerShape(Round.m)).border(1.dp, ink.shu.copy(alpha = 0.3f), RoundedCornerShape(Round.m)).padding(start = 14.dp, end = 6.dp, top = 6.dp, bottom = 6.dp).heightIn(min = 40.dp),
    Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
) {
    Glyph(R.drawable.ic_triangle_alert, 18.dp, ink.shu)
    Text(message, Modifier.weight(1f).padding(vertical = 6.dp), ink.ink, style = Type.small)
    if (does != null) Button(action, kind = Kind.Quiet, small = true, does = does)
}

/** Nothing here yet: a mark, a heading, a sentence, perhaps one thing to do. */
@Composable
fun Empty(title: String, words: String = "", icon: Int? = null, modifier: Modifier = Modifier, action: String = "", does: () -> Unit = {}) = Column(
    modifier.fillMaxWidth().padding(horizontal = 36.dp, vertical = 56.dp), Arrangement.spacedBy(10.dp), Alignment.CenterHorizontally,
) {
    if (icon != null) Box(Modifier.padding(bottom = 8.dp).size(64.dp).border(1.dp, ink.ruleStrong, CircleShape), Alignment.Center) { Glyph(icon, 24.dp, ink.ink3) }
    Text(title, color = ink.ink, style = Type.h3, textAlign = TextAlign.Center)
    if (words.isNotEmpty()) Text(words, color = ink.ink2, style = Type.small, textAlign = TextAlign.Center)
    if (action.isNotEmpty()) Button(action, Modifier.padding(top = 12.dp), kind = Kind.Line, caps = false, does = does)
}

// ── headings ────────────────────────────────────────────────────────────────

/** A part of a page: its name, a word on it, and where the rest is. */
@Composable
fun Heading(text: String, modifier: Modifier = Modifier, note: String = "", more: String = "", does: (() -> Unit)? = null) = Row(
    modifier.fillMaxWidth().then(if (does != null) Modifier.touch(does = does) else Modifier).padding(horizontal = Gap.edge).padding(top = 30.dp, bottom = 12.dp),
    Arrangement.spacedBy(10.dp), Alignment.Bottom,
) {
    Text(text, Modifier.semantics { heading() }, ink.ink, style = Type.h3, maxLines = 1)
    Text(note, Modifier.weight(1f).padding(bottom = 2.dp), ink.ink3, style = Type.small, maxLines = 1, overflow = TextOverflow.Ellipsis)
    if (does != null) Row(Modifier.padding(bottom = 1.dp), Arrangement.spacedBy(2.dp), Alignment.CenterVertically) {
        if (more.isNotEmpty()) Text(more, color = ink.ink2, style = Type.small.copy(fontWeight = FontWeight.W600))
        Glyph(R.drawable.ic_chevron_right, 16.dp, ink.ink3)
    }
}
