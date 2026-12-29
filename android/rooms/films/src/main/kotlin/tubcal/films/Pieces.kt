package tubcal.films

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.blur
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Outline
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.PathOperation
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import kotlin.math.ceil
import kotlin.math.roundToInt
import tubcal.R
import tubcal.core.Nav
import tubcal.ui.dim
import tubcal.ui.Face
import tubcal.ui.Gap
import tubcal.ui.Glyph
import tubcal.ui.Picture
import tubcal.ui.Stage
import tubcal.ui.Title
import tubcal.ui.Type
import tubcal.ui.ink
import tubcal.ui.press

internal val Square = RoundedCornerShape(2.dp)

/** Small spaced capitals, as under a picture in a cinema's programme. */
@Composable
internal fun Caps(text: String, modifier: Modifier = Modifier, color: Color = ink.ink3, lines: Int = 1, align: TextAlign? = null) =
    Text(text.uppercase(), modifier, color, style = Type.kicker.copy(fontSize = 10.sp, letterSpacing = 0.11.em, lineHeight = 14.sp), maxLines = lines, overflow = TextOverflow.Ellipsis, textAlign = align)

/** A picture in a dark square frame. One that's upright stands on a blurred copy of itself. */
@Composable
internal fun Frame(url: String, modifier: Modifier = Modifier, shape: Shape = Square, content: @Composable BoxScope.() -> Unit = {}) {
    val poster = url.startsWith("wide:")
    val at = url.removePrefix("wide:")
    Picture(at, modifier, shape, align = if (poster) Alignment.Center else Alignment.TopCenter, ground = Stage.back) {
        if (poster && at.isNotEmpty()) {
            Picture(at, Modifier.matchParentSize().blur(28.dp), Square)
            Box(Modifier.matchParentSize().background(Color(0x73000000)))
            Picture(at, Modifier.matchParentSize().padding(vertical = 14.dp), RoundedCornerShape(0.dp), ContentScale.Fit, ground = Color.Transparent)
        }
        content()
    }
}

/** A word on a picture's corner. */
@Composable
internal fun Mark(text: String, icon: Int, modifier: Modifier = Modifier, tint: Color = Color(0xFFECE7DD)) = Row(
    modifier.background(Color(0xC2000000), Square).padding(horizontal = 7.dp, vertical = 4.dp), Arrangement.spacedBy(5.dp), Alignment.CenterVertically,
) {
    Glyph(icon, 11.dp, tint)
    Text(text.uppercase(), color = tint, style = Type.kicker.copy(fontSize = 9.sp, letterSpacing = 0.1.em, lineHeight = 11.sp, fontWeight = FontWeight.W700), maxLines = 1)
}

/** A film's poster, standing like a sleeve on a shelf. Held, it goes on your watchlist or comes off. */
@Composable
internal fun Sleeve(f: Film, modifier: Modifier = Modifier, rank: Int = 0, note: String = f.note) {
    val seen = f.id in Mine.watched
    val listed = f.id in Mine.listed
    val part = Mine.places[f.id] ?: 0f
    Column(modifier.press(Square, long = { Mine.list(f.id, f.title) }) { Nav.open("film:${f.id}") }, Arrangement.spacedBy(9.dp)) {
        Box(Modifier.fillMaxWidth().aspectRatio(2f / 3f).shadow(5.dp, Square, spotColor = ink.shadow)) {
            Picture(f.poster, Modifier.fillMaxSize(), Square, ground = Stage.back) {
                if (f.poster.isEmpty()) Text(
                    f.title, Modifier.align(Alignment.Center).padding(12.dp), Stage.ink2, style = Type.title.copy(fontFamily = Face.displayOf(f.title)), textAlign = TextAlign.Center, maxLines = 6, overflow = TextOverflow.Ellipsis,
                )
                if (seen) Box(Modifier.matchParentSize().background(Color(0x59000000)))
                val stars = Mine.stars[f.id]
                if (seen) Mark(if (stars != null) starred(stars) else "Watched", R.drawable.ic_check, Modifier.align(Alignment.BottomStart).padding(7.dp), Color(0xFFC9D3B6))
                else if (f.plays) Mark("Plays here", R.drawable.ic_play_fill, Modifier.align(Alignment.BottomStart).padding(7.dp).padding(bottom = if (part > 0) 3.dp else 0.dp))
                if (part > 0 && !seen) tubcal.ui.Progress(part, Modifier.align(Alignment.BottomStart))
                if (rank > 0) Box(Modifier.background(Color(0xC2000000)).padding(horizontal = 9.dp, vertical = 5.dp)) { Text("$rank", color = Color.White, style = Type.h3.copy(fontSize = 17.sp, lineHeight = 20.sp)) }
                if (listed) Box(Modifier.align(Alignment.TopEnd).padding(6.dp).background(Color(0x8C000000), RoundedCornerShape(50)).padding(6.dp)) { Glyph(R.drawable.ic_bookmark_fill, 13.dp, Color.White, label = "On your watchlist") }
            }
        }
        Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
            Title(f.title, Type.title.copy(fontFamily = Face.displayOf(f.title), fontSize = 15.5.sp, lineHeight = 19.sp), if (seen) ink.ink2 else ink.ink)
            if (f.caps.isNotEmpty()) Caps(f.caps, lines = 2)
            if (note.isNotEmpty()) Text(note, color = ink.ink3, style = Type.tiny, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
    }
}

internal fun starred(v: Double) = (v / 2).let { if (it % 1.0 == 0.0) "${it.toInt()} of 5" else "$it of 5" }

/** Sleeves beside each other. */
@Composable
internal fun Shelf(films: List<Film>, ranked: Boolean = false, wide: Dp = 128.dp, note: (Film) -> String = { it.note }) =
    LazyRow(contentPadding = PaddingValues(horizontal = Gap.edge), horizontalArrangement = Arrangement.spacedBy(16.dp)) {
        itemsIndexed(films, { _, f -> f.id }) { i, f -> Sleeve(f, Modifier.width(wide), if (ranked) i + 1 else 0, note(f)) }
    }

/** A film on one line: its poster small, and what's asked about it. */
@Composable
internal fun FilmRow(f: Film, note: String = f.note, end: @Composable () -> Unit = {}) = Row(
    Modifier.fillMaxWidth().press(long = { Mine.list(f.id, f.title) }) { Nav.open("film:${f.id}") }.padding(horizontal = Gap.edge, vertical = 9.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically,
) {
    Picture(f.poster, Modifier.width(46.dp).aspectRatio(2f / 3f), Square, ground = Stage.back)
    Column(Modifier.weight(1f), Arrangement.spacedBy(3.dp)) {
        Title(f.title, Type.title.copy(fontFamily = Face.displayOf(f.title), fontSize = 17.sp, lineHeight = 21.sp))
        if (note.isNotEmpty() && !f.caps.startsWith(note)) Text(note, color = ink.ink2, style = Type.small, maxLines = 2, overflow = TextOverflow.Ellipsis)
        if (f.caps.isNotEmpty()) Caps(f.caps)
    }
    if (f.id in Mine.watched) Glyph(R.drawable.ic_check, 16.dp, ink.moss, label = "Watched")
    else if (f.id in Mine.listed) Glyph(R.drawable.ic_bookmark_fill, 14.dp, ink.ink3, label = "On your watchlist")
    end()
}

/** A film's length as a line against four hours, filled as far as you got. */
@Composable
internal fun Reel(minutes: Int, part: Float, tint: Color, track: Color, modifier: Modifier = Modifier) {
    if (minutes > 0) Canvas(modifier.fillMaxWidth().height(3.dp)) {
        val long = size.width * (minutes / 240f).coerceAtMost(1f)
        val round = CornerRadius(size.height / 2)
        drawRoundRect(track, size = Size(long, size.height), cornerRadius = round)
        // a tick at each hour
        for (h in 1..3) if (h * 60 < minutes) drawRect(track, Offset(size.width * h / 4f - 0.5.dp.toPx(), -3.dp.toPx()), Size(1.dp.toPx(), 9.dp.toPx()))
        if (part > 0) drawRoundRect(tint, size = Size(long * part.coerceIn(0f, 1f), size.height), cornerRadius = round)
    }
}

/** A ticket's outline: a bite out of each side where the stub tears off. */
internal class TicketShape(private val at: Dp, private val bite: Dp = 8.dp) : Shape {
    override fun createOutline(size: Size, layoutDirection: LayoutDirection, density: Density): Outline = with(density) {
        val y = size.height - at.toPx()
        val r = bite.toPx()
        val whole = Path().apply { addRoundRect(RoundRect(0f, 0f, size.width, size.height, CornerRadius(5.dp.toPx()))) }
        val bites = Path().apply {
            addOval(Rect(Offset(0f, y), r))
            addOval(Rect(Offset(size.width, y), r))
        }
        Outline.Generic(Path().apply { op(whole, bites, PathOperation.Difference) })
    }
}

/** A cinema ticket on the page's inverted paper: what it's for, and a stub with what you can do. */
@Composable
internal fun Ticket(modifier: Modifier = Modifier, stub: Dp = 68.dp, foot: @Composable () -> Unit, body: @Composable ColumnScope.() -> Unit) {
    val c = ink
    Column(modifier.fillMaxWidth().background(c.paper, TicketShape(stub)).drawWithContent {
        drawContent()
        val y = size.height - stub.toPx()
        drawLine(c.paperInk2.copy(alpha = 0.55f), Offset(16.dp.toPx(), y), Offset(size.width - 16.dp.toPx(), y), 1.5.dp.toPx(), pathEffect = PathEffect.dashPathEffect(floatArrayOf(1.5.dp.toPx(), 5.dp.toPx())))
    }) {
        Column(Modifier.fillMaxWidth().padding(start = 22.dp, end = 22.dp, top = 20.dp, bottom = 18.dp), Arrangement.spacedBy(8.dp), content = body)
        Box(Modifier.fillMaxWidth().height(stub).padding(horizontal = 14.dp), Alignment.Center) { foot() }
    }
}

/** The ticket's main button, in the paper's own ink. */
@Composable
internal fun TicketButton(text: String, icon: Int?, modifier: Modifier = Modifier, on: Boolean = true, does: () -> Unit) = Row(
    modifier.height(44.dp).dim(!on, 0.6f).background(ink.paperInk, RoundedCornerShape(50)).press(RoundedCornerShape(50), on = on, does = does).padding(horizontal = 20.dp), Arrangement.spacedBy(9.dp, Alignment.CenterHorizontally), Alignment.CenterVertically,
) {
    if (icon != null) Glyph(icon, 15.dp, ink.paper)
    Text(text, color = ink.paper, style = Type.strong, maxLines = 1, overflow = TextOverflow.Ellipsis)
}

@Composable
internal fun TicketRound(icon: Int, label: String, does: () -> Unit) = Box(
    Modifier.size(44.dp).border(1.dp, ink.paperRule, RoundedCornerShape(50)).press(RoundedCornerShape(50), does = does), Alignment.Center,
) { Glyph(icon, 17.dp, ink.paperInk, label = label) }

/** Five stars, by halves: 1 to 10. With `rated` they can be set, by a tap or a slide. */
@Composable
internal fun Stars(value: Double, size: Dp = 16.dp, tint: Color = ink.gold, off: Color = ink.ruleStrong, modifier: Modifier = Modifier, rated: ((Double) -> Unit)? = null) {
    val gap = size / 4
    fun at(x: Float, wide: Float) = ceil(x / wide * 10).toDouble().coerceIn(1.0, 10.0)
    val m = if (rated == null) modifier.semantics { contentDescription = starred(value) } else modifier
        .semantics {
            contentDescription = "Your rating"
            progressBarRangeInfo = ProgressBarRangeInfo(value.toFloat(), 0f..10f, 9)
            setProgress { rated(it.roundToInt().toDouble()); true }
        }
        .pointerInput(Unit) { detectTapGestures { rated(at(it.x, this.size.width.toFloat())) } }
        .pointerInput(Unit) { detectHorizontalDragGestures { p, _ -> rated(at(p.position.x, this.size.width.toFloat())) } }
    Row(m, Arrangement.spacedBy(gap)) {
        for (n in 1..5) {
            val part = ((value - (n - 1) * 2) / 2).coerceIn(0.0, 1.0).toFloat()
            Box(Modifier.size(size)) {
                Glyph(R.drawable.ic_star_fill, size, off)
                if (part > 0) Glyph(R.drawable.ic_star_fill, size, tint, Modifier.drawWithContent { drawContext.canvas.save(); drawContext.canvas.clipRect(0f, 0f, this.size.width * part, this.size.height); drawContent(); drawContext.canvas.restore() })
            }
        }
    }
}

/** A heading in the programme's hand, with a rule under it. */
@Composable
internal fun Part(text: String, words: String = "", modifier: Modifier = Modifier, more: String = "", does: (() -> Unit)? = null) {
    tubcal.ui.Heading(text, modifier, more = more, does = does)
    if (words.isNotEmpty()) Text(words, Modifier.padding(horizontal = Gap.edge).padding(bottom = 12.dp), ink.ink3, style = Type.small)
}

internal val lead: TextStyle get() = Type.lead.copy(fontFamily = Face.display, fontSize = 18.sp, lineHeight = 26.sp)
